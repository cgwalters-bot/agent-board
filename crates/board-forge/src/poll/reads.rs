//! The pass's GETs and what it reads of runs, failures and stacks.

use super::*;

/// An optional evidence read may fail without deciding the PR, but must
/// still honor transport and budget stops for the rest of the walk.
pub(super) fn optional_run_evidence(error: &anyhow::Error) -> bool {
    !crate::pass::budget_spent(error)
        && !error.is::<crate::github::RateLimited>()
        && !error.is::<crate::github::RestExhausted>()
        && !error.is::<ReadTransportExhausted>()
        && !error.is::<crate::github::AuthenticationRequired>()
}

/// A paginated read stopped before the requests reserved for recovery. It is
/// a failure, not [`crate::pass::ShareSpent`]: it can interrupt a write under
/// way, as a claim's read-back ([`super::walk::ClaimReadBudget`]).
#[derive(Debug)]
pub(super) struct PageReserve;

impl std::fmt::Display for PageReserve {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("pagination reached the poll's reserved requests")
    }
}

impl std::error::Error for PageReserve {}

impl<'a, R: Rest, G: Transport> Pass<'a, R, G> {
    /// One conditional GET, or a plain one where `fresh`; `slim` is applied to
    /// a fresh body before it is kept.
    pub(super) fn get_url(
        &mut self,
        url: &str,
        slim: fn(&Value) -> Value,
        fresh: bool,
    ) -> Result<(Value, Option<String>)> {
        self.spend()?;
        let cached = (!fresh)
            .then(|| self.used.get(url).or(self.previous.get(url)).cloned())
            .flatten();
        let validator = cached.as_ref().and_then(|c| {
            c["etag"]
                .as_str()
                .map(|v| ("If-None-Match", v))
                .or(c["last_modified"]
                    .as_str()
                    .map(|v| ("If-Modified-Since", v)))
        });
        let response = if fresh {
            self.rest.get_fresh(url)?
        } else {
            self.rest.get(url, validator)?
        };
        let entry = match (response.status, cached) {
            // The ETag covers the body only: a list that grew past this page
            // answers 304 with a new `Link`. Without one, the cached pages stand.
            (304, Some(mut cached)) => {
                self.rest.revalidated_listing(url, &cached["body"]);
                if let Some(link) = response.link {
                    cached["next"] = next_link(&link).into();
                }
                cached
            }
            (304, None) => bail!("GET {url}: 304 for a request that was not conditional"),
            _ => json!({
                "etag": response.etag,
                "last_modified": response.last_modified,
                "next": response.link.as_deref().and_then(next_link),
                "body": slim(&response.body),
            }),
        };
        let entry = crate::pass::cache::seal(entry);
        self.used.insert(url.to_owned(), entry.clone());
        self.evicted +=
            crate::pass::cache::bound(&mut self.used, crate::pass::cache::LEGACY_MAX_BYTES)
                .evicted
                .len();
        Ok((
            entry["body"].clone(),
            entry["next"].as_str().map(str::to_owned),
        ))
    }

    pub(super) fn get(&mut self, path: &str) -> Result<Value> {
        Ok(self
            .get_url(&format!("{API_ROOT}{path}"), Value::clone, false)?
            .0)
    }

    /// Every page of a list, following `Link` within the API only; read
    /// without the cache where `fresh`.
    pub(super) fn paged(&mut self, path: &str, fresh: bool) -> Result<Vec<Value>> {
        self.paged_reserved(path, fresh, 0)
    }

    /// A paginated read must not spend writes reserved for recovery. A partial
    /// list is never returned, including when the next page would use the reserve.
    pub(super) fn paged_reserved(
        &mut self,
        path: &str,
        fresh: bool,
        reserve: usize,
    ) -> Result<Vec<Value>> {
        let mut url = Some(format!("{API_ROOT}{path}"));
        let mut all = Vec::new();
        while let Some(page) = url {
            ensure!(reserve == 0 || self.remaining > reserve, PageReserve);
            ensure!(
                page.starts_with(API_ROOT),
                "pagination left the API: {page}"
            );
            let (body, next) = self.get_url(&page, Value::clone, fresh)?;
            all.extend(
                body.as_array()
                    .context("GitHub list is not an array")?
                    .iter()
                    .cloned(),
            );
            url = next;
        }
        Ok(all)
    }

    /// The windows of `brokerOutage`'s issues, read once a pass. A read that
    /// fails or fills its page leaves none, so the run is charged as without
    /// the setting, and says why.
    pub(super) fn outages(&mut self) -> Outages {
        let Some(outage) = &self.config.policy.broker_outage else {
            return Outages::Off;
        };
        if let Some(read) = &self.outages {
            return read.clone();
        }
        let since = (self.now - time::Duration::seconds(OUTAGE_CLOSED_SECONDS))
            .replace_nanosecond(0)
            .ok()
            .and_then(|at| at.format(&Rfc3339).ok())
            .unwrap_or_default();
        let base = format!(
            "{API_ROOT}repos/{}/issues?labels={OUTAGE_LABEL}&per_page={OUTAGE_ISSUE_LIMIT}",
            outage.repository
        );
        let mut issues = Vec::new();
        let mut read = || -> Result<()> {
            for url in [
                format!("{base}&state=open"),
                format!("{base}&state=closed&since={since}"),
            ] {
                let (body, next) = self.get_url(&url, slim_outage, false)?;
                ensure!(
                    next.is_none(),
                    "more than {OUTAGE_ISSUE_LIMIT} outage issues"
                );
                issues.extend(
                    body.as_array()
                        .context("outage issues are not an array")?
                        .iter()
                        .cloned(),
                );
            }
            Ok(())
        };
        let read = match read() {
            Ok(()) => Outages::Read(outage_windows(&issues, outage, self.now)),
            Err(error) => Outages::Unread(format!("{error:#}")),
        };
        self.outages = Some(read.clone());
        read
    }

    /// The operator's and the bot's activity since the last pass, oldest first.
    /// New is what the previous pass's page did not have, rather than what is
    /// past the newest id it had: GitHub publishes some events late, under an
    /// older id.
    pub(super) fn activity(&mut self, repo: &str, lines: &mut Vec<String>) -> Result<usize> {
        let url = events_url(repo);
        let seen: Option<BTreeSet<u64>> = self
            .previous
            .get(&url)
            .map(|entry| nodes(entry, "/body").iter().filter_map(event_id).collect());
        let (body, _) = self.get_url(
            &url,
            |body| {
                Value::Array(
                    body.as_array()
                        .map(|e| e.iter().map(slim_event).collect())
                        .unwrap_or_default(),
                )
            },
            false,
        )?;
        let events = body.as_array().context("GitHub events are not an array")?;
        let fresh: Vec<_> = events
            .iter()
            .filter(|e| {
                event_id(e).is_some_and(|id| seen.as_ref().is_none_or(|seen| !seen.contains(&id)))
            })
            .collect();
        if let Some(seen) = &seen
            && !seen.is_empty()
            && events.len() >= EVENTS_PAGE
            && fresh.len() == events.len()
        {
            lines.push(format!("{repo} activity: more than {EVENTS_PAGE} events since the last pass; older ones were not read"));
        }
        let mut count = 0;
        for event in fresh.iter().rev() {
            if !ACTIVITY_EVENTS.contains(&text(event, "/type")) {
                continue;
            }
            if let Some(line) = describe(repo, event, self.config) {
                lines.push(line);
                count += 1;
            }
        }
        Ok(count)
    }

    pub(super) fn flake_recovery(
        &mut self,
        repo: &str,
        pull: &Value,
        state: &mut QueueState,
    ) -> Result<Option<Removal>> {
        let latest = nodes(pull, "/timelineItems/nodes").last();
        // A full list may have been cut at its bound, now or in a marker
        // written before; a failed job left out of it is not known to be
        // the flake.
        if state.flake_retried
            || state.jobs.is_empty()
            || state.jobs.len() >= QUEUE_JOBS_LIMIT
            || (state.failed.is_none()
                && state.tries < self.config.policy.merge_queue.unwrap_or(QUEUE_TRIES))
            || !latest.is_some_and(|e| {
                text(e, "/id") == state.seen
                    && matches!(text(e, "/reason"), "failed_checks" | "checks_timed_out")
            })
        {
            return Ok(None);
        }
        for fix in self.config.policy.fixed_flakes.clone() {
            if fix.repository != repo || !state.jobs.iter().all(|j| fix.jobs.contains(j)) {
                continue;
            }
            let merged = self.get(&format!("repos/{repo}/pulls/{}", fix.number))?;
            let after = timestamp(merged["merged_at"].as_str())
                .zip(timestamp(state.since.as_deref()))
                .is_some_and(|(merged, removed)| merged > removed);
            if merged["merged"] == true
                && after
                && text(&merged, "/base/ref") == text(pull, "/baseRefName")
            {
                state.flake_retried = true;
                state.failed = None;
                state.tries = 0;
                state.jobs.clear();
                return Ok(Some(Removal::Retry(format!(
                    "known flake fix {repo}#{} merged",
                    fix.number
                ))));
            }
            if merged["merged"] != true && text(&merged, "/state") == "open" {
                return Ok(Some(Removal::Wait(format!(
                    "known flaky jobs wait for {repo}#{} to merge",
                    fix.number
                ))));
            }
        }
        Ok(None)
    }

    /// The newest removal of `pull` from the merge queue that its marker has
    /// not seen, read for what it asks (#91), with the queue state to record,
    /// and the URL and annotations of a job that failed the head twice.
    ///
    /// GitHub gives the reason as a lowercase word. `stack_invalidated` is the
    /// cascade: an entry ahead failed and the queue rebuilt. `merge_conflict`
    /// is retried where the head no longer conflicts and is otherwise a rebase
    /// fix round, as a conflict always was. On `failed_checks` and
    /// `checks_timed_out` the entry's merge-group run is read: one that is gone
    /// or that failed before its own steps is the cascade or the runner, and is
    /// retried; a job that fails twice for this head is its own failure.
    ///
    /// A job that also failed for other entries in the same window is not read
    /// as shared: the groups behind an entry carry its change, so its own
    /// failure fails them too, and it would be retried rather than fixed.
    pub(super) fn removal(
        &mut self,
        repo: &str,
        pull: &Value,
        marker: &Marker,
    ) -> Result<(Removal, QueueState, Option<Log>)> {
        let head = text(pull, "/headRefOid");
        let mut state = marker.queue.clone().unwrap_or_default();
        let new_head = state.head != head;
        if new_head || marker.stopped {
            state = QueueState {
                head: head.to_owned(),
                seen: state.seen,
                queued: state.queued,
                ..QueueState::default()
            };
        }
        let latest = nodes(pull, "/timelineItems/nodes").last();
        if let Some(recovery) = self.flake_recovery(repo, pull, &mut state)? {
            return Ok((recovery, state, None));
        }
        let id = latest.map(|r| plain(text(r, "/id"))).unwrap_or_default();
        let Some(latest) = latest.filter(|_| !id.is_empty() && id != state.seen) else {
            return Ok((Removal::None, state, None));
        };
        state.seen = id;
        let removed_at = text(latest, "/createdAt");
        // Attribute the removal to the head the poll recorded enqueuing, not a
        // commit's committer-controlled date: GitHub's `beforeCommit` is the
        // merge-group commit, which is the head only where it was the group
        // (agent-board#254). Only a record of another head, on a head the
        // marker has not tracked, and a `beforeCommit` that is not this head,
        // makes it an old head's; missing attribution must retain the stop
        // (#203), as a head queued before enqueues were recorded, or by a
        // person, has none, and a missing `beforeCommit` may be a person's
        // removal of this head after the record. A fix round tracks the new
        // head with the old head's record kept, so a later removal is this head's.
        let removed_head = text(latest, "/beforeCommit/oid");
        let old = state.queued.as_deref().is_some_and(|q| q != head);
        if !removed_head.is_empty() && removed_head != head && new_head && old {
            return Ok((Removal::None, state, None));
        }
        let since = state.since.replace(plain(removed_at));
        let removal = match text(latest, "/reason") {
            "merged" => Removal::None,
            "merge_conflict" if self.config.policy.agent_recovery => {
                state.failed = Some(recovery::QUEUE_CONFLICT.into());
                Removal::None
            }
            "merge_conflict" => Removal::Retry("a merge conflict".into()),
            "stack_invalidated" => Removal::Retry("the queue rebuilt around it".into()),
            "failed_checks" | "checks_timed_out" => {
                let consumed = state.group.as_deref();
                match self.group_failure(repo, pull, (since.as_deref(), removed_at), consumed)? {
                    Group::Infra(why) => Removal::Retry(why),
                    Group::Job { run, jobs } => {
                        // A job failing at the same step for this head again
                        // is the same failure; a second one is not re-queued
                        // (agentic-job#777 went back three times). Every failed
                        // job is compared, not the first listed: with several
                        // failing, the listing's order changes between runs
                        // (agentic-job#1177 went back three times). A failure
                        // elsewhere starts the count again. Compared as the
                        // marker keeps them, cut to their bounds.
                        state.group = Some(run.to_string());
                        if let Some(same) =
                            jobs.iter().find(|j| state.jobs.contains(&plain(&j.what)))
                        {
                            state.failed = Some(format!("merge queue {}", same.what));
                            state.jobs = jobs
                                .iter()
                                .map(|j| plain(&j.what))
                                .take(QUEUE_JOBS_LIMIT)
                                .collect();
                            if let Some(recovery) = self.flake_recovery(repo, pull, &mut state)? {
                                return Ok((recovery, state, None));
                            }
                            let log = self.annotations(repo, same.check_run)?;
                            return Ok((Removal::None, state, Some((same.url.clone(), log))));
                        }
                        state.jobs = jobs
                            .iter()
                            .map(|j| plain(&j.what))
                            .take(QUEUE_JOBS_LIMIT)
                            .collect();
                        let first = jobs.first().map_or("", |j| j.what.as_str());
                        Removal::Retry(match jobs.len().saturating_sub(1) {
                            0 => format!("{first}, once"),
                            more => format!("{first} (and {more} more jobs), once"),
                        })
                    }
                }
            }
            other => Removal::Stop(format!("removed from the merge queue ({})", plain(other))),
        };
        if let Some(recovery) = self.flake_recovery(repo, pull, &mut state)? {
            return Ok((recovery, state, None));
        }
        Ok((removal, state, None))
    }

    /// What failed the merge-group run of `pull`'s entry that the removal at
    /// `removed_at` ended: the newest group branch of the pull request before
    /// it, among the repository's newest merge-group runs.
    ///
    /// Only a run of this head's entry is evidence: one created after its head
    /// commit and after `since`, the removal before this one, and not the
    /// `consumed` run a removal was already read from. A run that is missing
    /// from the page, or has not appeared yet, is then no run, not an older
    /// group's failure counted again. The run is named by its id, not its
    /// group's branch: re-queued onto an unchanged base, the next group of the
    /// same head has the same branch, and its failure is new.
    pub(super) fn group_failure(
        &mut self,
        repo: &str,
        pull: &Value,
        (since, removed_at): (Option<&str>, &str),
        consumed: Option<&str>,
    ) -> Result<Group> {
        let Some(committed) = timestamp(
            pull.pointer("/commits/nodes/0/commit/committedDate")
                .and_then(Value::as_str),
        ) else {
            return Ok(Group::Infra(
                "its head's commit time was not given, so no run could be tied to it".into(),
            ));
        };
        let since = timestamp(since);
        let number = pull["number"].as_u64().unwrap_or_default();
        let prefix = format!(
            "{QUEUE_BRANCH_PREFIX}{}/pr-{number}-",
            text(pull, "/baseRefName")
        );
        let list = self.get(&format!(
            "repos/{repo}/actions/runs?event=merge_group&per_page={QUEUE_RUNS_PAGE}"
        ))?;
        let removed = timestamp(Some(removed_at));
        let created = |run: &Value| timestamp(run["created_at"].as_str());
        let entry: Vec<&Value> = nodes(&list, "/workflow_runs")
            .iter()
            .filter(|r| text(r, "/head_branch").starts_with(&prefix))
            .filter(|r| consumed != r["id"].as_u64().map(|id| id.to_string()).as_deref())
            .filter(|r| {
                created(r).zip(removed).is_some_and(|(c, r)| {
                    committed <= c && c <= r && since.is_none_or(|since| since < c)
                })
            })
            .collect();
        let Some(group) = entry
            .iter()
            .max_by_key(|r| created(r))
            .map(|r| text(r, "/head_branch"))
        else {
            return Ok(Group::Infra(
                "no merge-group run of it was found, as when the queue deleted its branch".into(),
            ));
        };
        let runs: Vec<&Value> = entry
            .iter()
            .copied()
            .filter(|r| text(r, "/head_branch") == group)
            .collect();
        let failed: Vec<u64> = runs
            .iter()
            .filter(|r| FAILED_RUNS.contains(&text(r, "/conclusion")))
            .filter_map(|r| r["id"].as_u64())
            .take(QUEUE_RUN_READS)
            .collect();
        if failed.is_empty() {
            let ended: BTreeSet<String> = runs
                .iter()
                .map(|r| plain(r["conclusion"].as_str().unwrap_or("unfinished")))
                .collect();
            return Ok(Group::Infra(format!(
                "its merge-group run ended {}, not failed",
                ended.into_iter().collect::<Vec<_>>().join(", ")
            )));
        }
        let mut early = None;
        for run in failed {
            let jobs = self.get(&format!(
                "repos/{repo}/actions/runs/{run}/jobs?per_page=100"
            ))?;
            // Keyed by what failed, so the order is not the listing's and a
            // job listed twice is kept once.
            let mut own = BTreeMap::new();
            for job in nodes(&jobs, "/jobs") {
                if !FAILED_RUNS.contains(&text(job, "/conclusion")) {
                    continue;
                }
                let name = plain(text(job, "/name"));
                match failed_step(job) {
                    Some(step) if !before_own_steps(&step) => {
                        let what = format!("job {name} failed at step {step}");
                        own.entry(what.clone()).or_insert_with(|| FailedJob {
                            what,
                            check_run: check_run_id(repo, job),
                            url: job["html_url"].as_str().map(str::to_owned),
                        });
                    }
                    step => {
                        early.get_or_insert(format!(
                            "job {name} failed before its own steps (at {})",
                            step.unwrap_or_else(|| "no step".into())
                        ));
                    }
                }
            }
            if !own.is_empty() {
                let jobs = own.into_values().collect();
                return Ok(Group::Job { run, jobs });
            }
        }
        Ok(Group::Infra(early.unwrap_or_else(|| {
            "its merge-group run failed in no job".into()
        })))
    }

    /// The failure annotations of a job's check run, as an excerpt of its
    /// log: the API serves the log itself only from a redirect off the API.
    pub(super) fn annotations(&mut self, repo: &str, check_run: Option<u64>) -> Result<String> {
        let Some(check_run) = check_run else {
            return Ok("Its check run was not named; read its log.".into());
        };
        let list = self.get(&format!(
            "repos/{repo}/check-runs/{check_run}/annotations?per_page=50"
        ))?;
        let lines: Vec<String> = list
            .as_array()
            .context("annotations are not an array")?
            .iter()
            .filter(|a| a["annotation_level"] == "failure")
            .map(|a| match a["path"].as_str().filter(|p| !p.is_empty()) {
                Some(path) => format!(
                    "{path}:{}: {}",
                    a["start_line"].as_u64().unwrap_or_default(),
                    text(a, "/message")
                ),
                None => text(a, "/message").to_owned(),
            })
            .collect();
        // The last of them: an error is reported last, after what led to it.
        let all = lines.join("\n");
        let cut = all.chars().count().saturating_sub(QUEUE_LOG_LIMIT);
        Ok(if lines.is_empty() {
            "It left no failure annotations; read its log.".into()
        } else {
            all.chars().skip(cut).collect()
        })
    }

    /// Best effort evidence for a stop already classified as EmptyFix, or any
    /// stop on the head the run left ([`PollPolicy::stop_reasons`]): the
    /// reason of the report's one `noop` or `missing_data`. An
    /// attempt-scoped artifact is not available from this API, so do not
    /// attribute a run-scoped report to a rerun. Never read patches or logs.
    /// Only a public caller's report is quoted: its artifacts are already
    /// readable by anyone who can read the pull request.
    pub(super) fn empty_fix_reason(&mut self, id: u64, run: &Value) -> Result<Option<String>> {
        let repo = self.config.dispatch_repo.clone();
        let workflow = self.apply.as_ref().map(|a| a.workflow.as_str()).or(self
            .config
            .policy
            .fix_caller_workflow
            .as_deref());
        // As `dispatch` started the run.
        let git_ref = self.apply.as_ref().and_then(|a| a.git_ref.as_deref());
        let git_ref = git_ref.unwrap_or(DISPATCH_REF);
        if run["id"].as_u64() != Some(id)
            || run["repository"]["full_name"] != repo
            || run["repository"]["private"] != false
            || run["event"] != DISPATCH_EVENT
            || run["head_branch"] != git_ref.strip_prefix("refs/heads/").unwrap_or(git_ref)
            || !workflow.is_some_and(|w| run["path"] == format!("{WORKFLOWS_DIR}{w}"))
            || run["status"] != "completed"
            || run["run_attempt"].as_u64() != Some(1)
            // Leave room for the rest of the pass.
            || self.remaining < PULL_SHARE_MARGIN
            || self.rest.share_left().is_some_and(|left| left < PULL_SHARE_MARGIN)
        {
            return Ok(None);
        }
        let (list, next) = self.get_url(
            &format!("{API_ROOT}repos/{repo}/actions/runs/{id}/artifacts?name={FIX_CHECKED_OUTPUTS}&per_page=2"),
            Value::clone,
            true,
        )?;
        let Some([artifact]) = list["artifacts"].as_array().map(Vec::as_slice) else {
            return Ok(None);
        };
        if next.is_some()
            || list["total_count"].as_u64() != Some(1)
            || artifact["name"] != FIX_CHECKED_OUTPUTS
            || artifact["workflow_run"]["id"].as_u64() != Some(id)
            || artifact["expired"] != false
            || artifact["size_in_bytes"]
                .as_u64()
                .is_none_or(|size| size > FIX_REPORT_BYTES)
        {
            return Ok(None);
        }
        let artifact = artifact["id"]
            .as_u64()
            .context("checked output artifact ID")?;
        self.spend()?;
        let archive = self.rest.download(
            &format!("{API_ROOT}repos/{repo}/actions/artifacts/{artifact}/zip"),
            FIX_REPORT_BYTES,
        )?;
        let bytes = crate::cost::unzip(&archive, "report.json", FIX_REPORT_BYTES)?;
        let report: Value = serde_json::from_slice(&bytes).context("decode checked fix report")?;
        let Some([item]) = report["items"].as_array().map(Vec::as_slice) else {
            return Ok(None);
        };
        if report["ok"] != true || report.get("patch") != Some(&Value::Null) {
            return Ok(None);
        }
        // A rerun started since the run was read may have replaced the
        // artifact; quote only what the unchanged first attempt left.
        let (now, _) = self.get_url(
            &format!("{API_ROOT}repos/{repo}/actions/runs/{id}"),
            Value::clone,
            true,
        )?;
        if now["status"] != "completed"
            || now["run_attempt"].as_u64() != Some(1)
            || now["updated_at"] != run["updated_at"]
        {
            return Ok(None);
        }
        Ok(match item["type"].as_str() {
            Some("noop") => item["message"].as_str(),
            Some("missing_data") if self.config.policy.stop_reasons => item["reason"].as_str(),
            _ => None,
        }
        .map(str::to_owned))
    }

    /// [`Self::empty_fix_reason`] of the marker's run `id`, then that of the
    /// earlier round's run on the same head that pushed nothing too, where
    /// [`PollPolicy::stop_repeated_empty`] recorded one, each named by its
    /// round. The current reason goes first, so the excerpt's bound cuts the
    /// earlier one, and an earlier run that cannot be read only leaves it out.
    pub(super) fn empty_fix_reasons(
        &mut self,
        marker: &Marker,
        id: u64,
        run: &Value,
    ) -> Result<Option<String>> {
        let last = self.empty_fix_reason(id, run)?;
        let Some(before) = marker
            .empty_before
            .filter(|_| self.config.policy.stop_repeated_empty)
        else {
            return Ok(last);
        };
        let first = if self.remaining < PULL_SHARE_MARGIN
            || self
                .rest
                .share_left()
                .is_some_and(|left| left < PULL_SHARE_MARGIN)
        {
            None
        } else {
            let url = format!(
                "{API_ROOT}repos/{}/actions/runs/{before}",
                self.config.dispatch_repo
            );
            self.get_url(&url, Value::clone, true)
                .and_then(|(earlier, _)| self.empty_fix_reason(before, &earlier))
                .ok()
                .flatten()
        };
        let round = marker.rounds;
        let named = |round: u64, reason: Option<String>| {
            reason.map(|reason| format!("(fix round {round}) {reason}"))
        };
        Ok(
            match (named(round, last), named(round.saturating_sub(1), first)) {
                (Some(last), Some(first)) => Some(format!("{last} {first}")),
                (last, first) => last.or(first),
            },
        )
    }

    /// The stop for a counted round ([`next_round`]) whose run succeeded and
    /// left the head unchanged, and whose checked hand-back says why
    /// ([`PollPolicy::run_reports`]), with that reason; `None` keeps the
    /// round. The report is the exact recorded run's, read as
    /// [`Self::empty_fix_reason`] reads it, never a comment or the PR body:
    /// it only withholds a round, and routes, releases or grants nothing.
    pub(super) fn reported_empty_round(
        &mut self,
        marker: &Marker,
        fix_run: Option<&Value>,
        head: &str,
        decision: &Decision,
    ) -> Result<Option<(Decision, String)>> {
        let (Some(id), Some(run)) = (marker.run, fix_run) else {
            return Ok(None);
        };
        if !self.config.policy.run_reports
            || !decision.counted
            || marker.sha.as_deref() != Some(head)
            || run["conclusion"] != "success"
        {
            return Ok(None);
        }
        let Some(message) = self.empty_fix_reason(id, run)? else {
            return Ok(None);
        };
        let stop = step(
            "needs-human",
            format!(
                "{} reported nothing it could fix: its run https://github.com/{}/actions/runs/{id} pushed no new head for {}, so no further round starts on it",
                marker.round_name(),
                self.config.dispatch_repo,
                short(head)
            ),
        )
        .empty_round(self.config, marker)
        .empty_run();
        Ok(Some((stop, message)))
    }

    /// The wait for a step that would start a round again on the head whose
    /// stop quoted its run's report ([`Marker::reported_run`]), once that
    /// stop's label or review request is off; `None` keeps the step. Only
    /// the operator's answer (read while labelled), their review of the head
    /// since the stop, or a new head starts it again; nothing is read for it.
    /// A rebase round is not held: it is for the base, and leaves a new head.
    pub(super) fn reported_head(
        &self,
        pull: &Value,
        (marker, comments): (&Marker, &[Value]),
        decision: &Decision,
    ) -> Option<String> {
        let run = marker.reported_run?;
        let head = text(pull, "/headRefOid");
        if !self.config.policy.run_reports
            || !marker.stopped
            || labelled(pull)
            || !is_harness(pull, self.config)
            || marker.sha.as_deref() != Some(head)
            || !matches!(decision.action, "fix" | "continue" | RUN_RERUN)
        {
            return None;
        }
        // A stop whose time is unread is released by no review.
        let stopped = stale::stopped_at(marker, comments);
        let reviewed = reviews_at_head(pull).iter().any(|review| {
            text(review, "/author/__typename") != "Bot"
                && text(review, "/author/login").eq_ignore_ascii_case(&self.config.operator)
                && stopped
                    .zip(timestamp(review["submittedAt"].as_str()))
                    .is_some_and(|(stopped, at)| at > stopped)
        });
        (!reviewed).then(|| {
            format!(
                "run https://github.com/{}/actions/runs/{run} reported nothing it could fix on {} before its stop was released; waiting for a new head, or {}'s answer or review of this one",
                self.config.dispatch_repo,
                short(head),
                self.config.operator
            )
        })
    }

    /// Two bounded fresh reads, only for an unchanged head's recorded failed
    /// run. The bot-owned marker binds the PR head to the caller run; its
    /// workflow SHA is the caller's, not the PR's. No comment text is evidence.
    pub(super) fn missing_data(&mut self, marker: &Marker, run: &Value) -> Result<bool> {
        let Some(id) = marker.run else {
            return Ok(false);
        };
        let repo = self.config.dispatch_repo.clone();
        let workflow = self.apply.as_ref().map(|a| a.workflow.as_str()).or(self
            .config
            .policy
            .fix_caller_workflow
            .as_deref());
        if run["id"].as_u64() != Some(id)
            || run["repository"]["full_name"] != repo
            || run["event"] != DISPATCH_EVENT
            || run["head_branch"] != DISPATCH_REF
            || !workflow.is_some_and(|w| run["path"] == format!("{WORKFLOWS_DIR}{w}"))
            || run["status"] != "completed"
            || run["conclusion"] != "failure"
        {
            return Ok(false);
        }
        let attempt = run["run_attempt"]
            .as_u64()
            .context("missing-data run attempt")?;
        ensure!(attempt > 0, "invalid missing-data run attempt");
        let (jobs, next) = self.get_url(
            &format!("{API_ROOT}repos/{repo}/actions/runs/{id}/attempts/{attempt}/jobs?per_page={MISSING_DATA_PAGE_LIMIT}"),
            Value::clone,
            true,
        )?;
        let jobs_list = jobs["jobs"]
            .as_array()
            .context("missing-data jobs are not an array")?;
        ensure!(
            next.is_none()
                && jobs_list.len() <= MISSING_DATA_PAGE_LIMIT
                && jobs["total_count"].as_u64() == Some(jobs_list.len() as u64),
            "incomplete missing-data jobs"
        );
        let apply: Vec<_> = jobs_list
            .iter()
            .filter(|job| job["name"] == "run / apply / apply")
            .collect();
        let [job] = apply.as_slice() else {
            return Ok(false);
        };
        if job["run_id"].as_u64() != Some(id)
            || job["run_attempt"].as_u64() != Some(attempt)
            || job["conclusion"] != "failure"
        {
            return Ok(false);
        }
        let Some(check) = check_run_id(&repo, job) else {
            return Ok(false);
        };
        let (annotations, next) = self.get_url(
            &format!("{API_ROOT}repos/{repo}/check-runs/{check}/annotations?per_page={MISSING_DATA_PAGE_LIMIT}"),
            Value::clone,
            true,
        )?;
        let annotations = annotations
            .as_array()
            .context("missing-data annotations are not an array")?;
        ensure!(
            next.is_none() && annotations.len() < MISSING_DATA_PAGE_LIMIT,
            "incomplete missing-data annotations"
        );
        Ok(annotations
            .iter()
            .any(|a| a["annotation_level"] == "failure" && a["message"] == MISSING_DATA_ANNOTATION))
    }

    /// What a diagnostic round is told of the failure, and the stop after it
    /// shows: the first failed check that is an Actions job of `repo`, the
    /// step it failed at and the end of its failure annotations. Two reads,
    /// at most once a round. The merge queue's own failure was read already.
    pub(super) fn diagnose(&mut self, repo: &str, checks: &Checks) -> Result<Option<String>> {
        if let Some(log) = &checks.queue_log {
            let name = checks.failed.last().map_or("", |(name, _)| name.as_str());
            return Ok(Some(format!("Check {}:\n{log}", plain(name))));
        }
        let Some((name, id)) = checks
            .failed
            .iter()
            .find_map(|(name, url)| Some((name, job_id(repo, url.as_deref()?)?)))
        else {
            return Ok(None);
        };
        let job = self.get(&format!("repos/{repo}/actions/jobs/{id}"))?;
        let step = failed_step(&job).unwrap_or_else(|| "no step".into());
        let log = self.annotations(repo, check_run_id(repo, &job))?;
        Ok(Some(format!(
            "Check {} failed at step {step}:\n{log}",
            plain(name)
        )))
    }

    /// An entry of the base branch's merge queue that changes a file `pull`
    /// changes: an approved pull request goes in after it, and a conflicting
    /// one is rebased after it, rather than racing it (#88/#89). Paths are
    /// compared as the API gives them, not as `dispatch --bot` reads them from
    /// text; an entry or a file list not read whole is taken to overlap.
    pub(super) fn ahead(
        &mut self,
        repo: &str,
        pull: &Value,
    ) -> Result<Option<(Option<u64>, String)>> {
        let key = (repo.to_owned(), text(pull, "/baseRefName").to_owned());
        if !self.queues.contains_key(&key) {
            let (owner, name) = repo.split_once('/').context("repository")?;
            self.spend()?;
            let data = self.graphql.graphql(
                QUEUE_QUERY,
                json!({"owner": owner, "name": name, "branch": key.1, "entries": QUEUE_READS, "files": overlap::FILE_READS}),
            )?;
            // A branch with no queue has a null one, which is empty and whole.
            let queue = data
                .pointer("/repository/mergeQueue")
                .context("merge queue not given")?;
            let whole = queue.is_null()
                || queue.pointer("/entries/pageInfo/hasNextPage") == Some(&Value::Bool(false));
            let entries = nodes(queue, "/entries/nodes")
                .iter()
                .filter_map(|e| {
                    let pull = &e["pullRequest"];
                    Some((pull["number"].as_u64()?, changed(pull)))
                })
                .collect();
            self.queues.insert(key.clone(), (whole, entries));
        }
        let number = pull["number"].as_u64();
        let mine = changed(pull);
        let (whole, entries) = &self.queues[&key];
        let found =
            entries
                .iter()
                .filter(|(n, _)| Some(*n) != number)
                .find_map(|(n, theirs)| match (&mine, theirs) {
                    (Some(mine), Some(theirs)) => {
                        let shared: Vec<String> =
                            mine.intersection(theirs).map(|p| plain(p)).collect();
                        (!shared.is_empty()).then(|| {
                            (
                                Some(*n),
                                format!("{repo}#{n} changes {}", overlap::shown(&shared)),
                            )
                        })
                    }
                    _ => Some((
                        Some(*n),
                        format!("{repo}#{n} may change the same files, as not all were read,"),
                    )),
                });
        Ok(found.or_else(|| {
            (!whole).then(|| {
                (
                    None,
                    format!(
                        "an entry past the first {QUEUE_READS} read may change the same files,"
                    ),
                )
            })
        }))
    }

    /// Reads the rest of the head's checks onto `pull`, at most [`CHECK_PAGES`]
    /// in all. The rollup's `hasNextPage` is left as the last page read gives
    /// it, so a head with more checks than that, or one that moved between
    /// pages (whose checks would be another commit's), still waits.
    pub(super) fn more_checks(
        &mut self,
        owner: &str,
        name: &str,
        number: u64,
        pull: &mut Value,
    ) -> Result<()> {
        const COMMIT: &str = "/commits/nodes/0/commit";
        const CONTEXTS: &str = "/commits/nodes/0/commit/statusCheckRollup/contexts";
        let head = text(pull, &format!("{COMMIT}/oid")).to_owned();
        let total = pull
            .pointer(&format!("{CONTEXTS}/totalCount"))
            .and_then(Value::as_u64);
        let mut paged = false;
        for _ in 1..CHECK_PAGES {
            let Some(contexts) = pull.pointer(CONTEXTS) else {
                break;
            };
            let (Some(true), Some(after)) = (
                contexts
                    .pointer("/pageInfo/hasNextPage")
                    .and_then(Value::as_bool),
                contexts
                    .pointer("/pageInfo/endCursor")
                    .and_then(Value::as_str),
            ) else {
                break;
            };
            let after = after.to_owned();
            self.spend()?;
            let query = if self.config.policy.red_checks.is_some() {
                TIMED_CHECKS_QUERY
            } else {
                CHECKS_QUERY
            };
            let data = self.graphql.graphql(
                &review_failure_query(query, self.config.policy.review_failure_reruns),
                json!({"owner": owner, "name": name, "number": number, "after": after}),
            )?;
            let commit = data
                .pointer(&format!("/repository/pullRequest{COMMIT}"))
                .context("checks page has no head commit")?;
            let page = commit
                .pointer("/statusCheckRollup/contexts")
                .context("checks page has no checks")?;
            if head.is_empty()
                || text(commit, "/oid") != head
                || total.is_none()
                || page["totalCount"].as_u64() != total
            {
                break;
            }
            paged = true;
            let more = page["nodes"]
                .as_array()
                .context("checks page has no checks")?;
            let Some(contexts) = pull.pointer_mut(CONTEXTS) else {
                break;
            };
            let Some(list) = contexts.get_mut("nodes").and_then(Value::as_array_mut) else {
                break;
            };
            list.extend(more.iter().cloned());
            // `nodes` was found, so `contexts` is an object.
            contexts["pageInfo"] = page["pageInfo"].clone();
        }
        // Cursors are offsets into a list GitHub may reorder as runs arrive: a
        // check that slipped back past a cursor would go unread, leaving an
        // older passing run of it to decide. With the count unchanged, that
        // reads another check twice, so the distinct checks fall short of it.
        if paged {
            let ids: BTreeSet<&str> = nodes(pull, &format!("{CONTEXTS}/nodes"))
                .iter()
                .filter_map(|c| c["id"].as_str())
                .collect();
            if Some(ids.len() as u64) != total
                && let Some(info) = pull
                    .pointer_mut(&format!("{CONTEXTS}/pageInfo"))
                    .and_then(Value::as_object_mut)
            {
                info.insert("hasNextPage".into(), true.into());
            }
        }
        Ok(())
    }

    /// A retarget event cannot prove which commits the upper PR inherited
    /// from the branch it left. The opt-in policy leaves a PR moved off a
    /// stack branch, or whose history is incomplete, to the operator until
    /// they review its head after the move. A push does not clear it: a fix
    /// round started before the move can still push the inherited commits.
    /// A force-push of the stack branch below, such as the lower PR's own
    /// rebase, leaves its old commits in this one the same way; a branch
    /// GitHub no longer names counts as one, and so do force-pushes GitHub
    /// left out of their window, which are no newer than the oldest one
    /// read, unless complete retarget history shows no stack base by then
    /// (see [`stack_base_until`]). Otherwise a
    /// current stack follows [`Self::stacked`] as without the option.
    pub(super) fn stack_hold(&self, pull: &Value) -> Option<String> {
        if !self.config.policy.stack_recovery || text(pull, "/author/login") != self.config.bot {
            return None;
        }
        let default = text(pull, "/baseRepository/defaultBranchRef/name");
        let incomplete = |window: &str| {
            pull.pointer(&format!("/{window}/pageInfo/hasPreviousPage"))
                != Some(&Value::Bool(false))
                || !pull[window]["nodes"].is_array()
        };
        let mut moves = Vec::new();
        if let Some(event) = stack_rewrites(pull).last() {
            let rewritten = match text(event, "/ref/name") {
                "" => "an unnamed base branch".to_owned(),
                name => format!("stack branch {name}"),
            };
            moves.push((
                format!(
                    "{rewritten} was force-pushed; verify the inherited work, then review the head"
                ),
                timestamp(event["createdAt"].as_str()),
            ));
        } else if incomplete("stackRewrite") {
            let oldest = nodes(pull, "/stackRewrite/nodes")
                .iter()
                .map(|event| timestamp(event["createdAt"].as_str()))
                .min_by_key(|at| (at.is_none(), *at))
                .flatten();
            if stack_base_until(pull, oldest) {
                moves.push((
                    "base force-push history is incomplete; verify whether this pull request inherited stack work, then review the head".into(),
                    oldest,
                ));
            }
        }
        let from_lower = nodes(pull, "/stackChange/nodes")
            .iter()
            .rev()
            .find_map(|event| {
                let from = retarget_from(event)?;
                stack_base(from, default).then_some((from, event))
            });
        if let Some((from, event)) = from_lower {
            moves.push((
                format!(
                    "retargeted from stack branch {from}; verify the inherited work, then review the head"
                ),
                timestamp(event["createdAt"].as_str()),
            ));
        } else if incomplete("stackChange") {
            moves.push((
                "base retarget history is incomplete; verify whether this pull request inherited stack work, then review the head".into(),
                base_changed(pull).flatten(),
            ));
        }
        // The latest move counts, and a time that cannot be read is newest.
        let (reason, moved) = moves
            .into_iter()
            .max_by_key(|(_, at)| (at.is_none(), *at))?;
        // A time that cannot be read is newer than any review.
        let reviewed = verdicts(pull, self.config).0.is_some_and(|(_, r)| {
            moved
                .zip(timestamp(r["submittedAt"].as_str()))
                .is_some_and(|(moved, at)| at > moved)
        });
        if reviewed {
            return None;
        }
        Some(
            if !pull["autoMergeRequest"].is_null() || !pull["mergeQueueEntry"].is_null() {
                format!("cancel the pending merge on GitHub first; {reason}")
            } else {
                reason
            },
        )
    }

    /// Recheck stack evidence on the same fresh read as other admission
    /// checks. A rewrite or a trip away and back can leave the base name
    /// unchanged, and the base tip can move between the decision's read and
    /// this one before the timeline shows it.
    pub(super) fn stack_admission(&self, decided: &Value, current: &Value) -> Option<String> {
        self.stack_hold(current).or_else(|| {
            if !self.config.policy.stack_recovery
                || text(decided, "/author/login") != self.config.bot
            {
                return None;
            }
            if stack_rewrites(current).ne(stack_rewrites(decided)) {
                return Some("base force-push history changed after the decision".into());
            }
            if current["baseRefName"] != decided["baseRefName"]
                || current["stackChange"] != decided["stackChange"]
            {
                return Some("base retarget history changed after the decision".into());
            }
            if ![decided, current].into_iter().any(|pull| {
                stack_base(
                    text(pull, "/baseRefName"),
                    text(pull, "/baseRepository/defaultBranchRef/name"),
                )
            }) {
                return None;
            }
            // GitHub retains baseRefOid even when the live ref has been deleted.
            let before = text(decided, "/baseRef/target/oid");
            let after = text(current, "/baseRef/target/oid");
            if before.is_empty() || after.is_empty() {
                return Some("stack base commit is unread".into());
            }
            (before != after).then(|| "stack base commit changed after the decision".into())
        })
    }

    pub(super) fn planned_stack_hold(&self, pull: &Value, head: &str) -> Option<String> {
        if !self.config.policy.stack_recovery {
            return None;
        }
        if text(pull, "/headRefOid") != head || text(pull, "/author/login") != self.config.bot {
            return Some("planned fix PR head or author changed".into());
        }
        if is_held(pull)
            || labelled(pull)
            || pull.pointer("/labels/pageInfo/hasNextPage") != Some(&Value::Bool(false))
        {
            return Some("planned fix PR acquired a hold or its labels are unread".into());
        }
        // A closed round ledger, such as a promoted midstream PR, keeps its
        // rounds but not its old retarget: no review on it can clear that.
        // The open target is checked for its own retarget, and promotion
        // checks a named `stacks_on` parent; a closed ledger's move off a
        // stack branch outside a plan is not carried to its target.
        if pull["state"] != "OPEN" {
            return None;
        }
        self.stack_hold(pull)
    }

    pub(super) fn planned_target_hold(
        &mut self,
        repo: &str,
        number: u64,
        head: &str,
    ) -> Result<Option<String>> {
        if !self.config.policy.stack_recovery {
            return Ok(None);
        }
        let (owner, name) = repo
            .split_once('/')
            .context("planned fix target repository")?;
        let pull = self.read_pull(owner, name, number)?;
        if pull["state"] != "OPEN" {
            return Ok(Some("planned fix PR is no longer open".into()));
        }
        Ok(self.planned_stack_hold(&pull, head))
    }

    /// Planned fixes and the poll share the same round ledger and holds.
    pub(super) fn planned_ledger_hold(
        &mut self,
        repo: &str,
        number: u64,
        head: &str,
    ) -> Result<Option<String>> {
        if !self.config.policy.stack_recovery && !self.config.policy.hold_dependencies {
            return Ok(None);
        }
        let (owner, name) = repo.split_once('/').context("round ledger repository")?;
        let pull = self.read_pull(owner, name, number)?;
        if let Some(why) = self.planned_stack_hold(&pull, head) {
            return Ok(Some(why));
        }
        self.dependency_work_hold(repo, &pull)
    }

    /// For the bot's pull request stacked on another's `dispatch/` branch
    /// ([`crate::stack`]): once the pull request below it merged, the step that
    /// retargets it to the branch that one merged into, and that branch, so its
    /// review and merge go on there; a conflict that leaves is then a rebase
    /// or fix round as any other. With no pull request of the bot from its base
    /// open or merged, the stack is broken, which is a person's to mend. `None`
    /// while the one below is open, or for a pull request not stacked.
    pub(super) fn stacked(
        &mut self,
        repo: &str,
        pull: &Value,
    ) -> Result<Option<(Decision, Option<String>)>> {
        let base = text(pull, "/baseRefName");
        let default = text(pull, "/baseRepository/defaultBranchRef/name");
        if default.is_empty()
            || !stack_base(base, default)
            || labelled(pull)
            || !is_harness(pull, self.config)
        {
            return Ok(None);
        }
        let (owner, name) = repo.split_once('/').context("repository")?;
        self.spend()?;
        let data = self.graphql.graphql(
            LOWER_QUERY,
            json!({"owner": owner, "name": name, "branch": base, "pulls": LOWER_READS}),
        )?;
        // The base is a branch of the repository: a fork's branch of the same
        // name is another branch, whose pull request says nothing of it.
        let bots: Vec<&Value> = data
            .pointer("/repository/pullRequests/nodes")
            .and_then(Value::as_array)
            .context("pull requests have no nodes")?
            .iter()
            .filter(|p| {
                text(p, "/author/login") == self.config.bot && p["isCrossRepository"] == false
            })
            .collect();
        if bots.iter().any(|p| p["state"] == "OPEN") {
            return Ok(None);
        }
        // The newest, so that an abandoned pull request from a reused branch
        // does not lend an older one's merge to the commits it left there.
        let Some(lower) = bots.first().filter(|p| p["state"] == "MERGED") else {
            return Ok(Some((
                step(
                    "needs-human",
                    format!(
                        "stacked on {base}, whose newest pull request of {} is not open or merged",
                        self.config.bot
                    ),
                ),
                None,
            )));
        };
        let number = lower["number"].as_u64().unwrap_or_default();
        let onto = text(lower, "/baseRefName");
        // Only where a stack may lead: down it, or to the default branch.
        if onto != default && crate::stack::validate_branch(onto).is_err() {
            return Ok(Some((
                step(
                    "needs-human",
                    format!(
                        "stacked on {base}, whose pull request #{number} merged into {onto}, which is not the default branch or a stacked one"
                    ),
                ),
                None,
            )));
        }
        Ok(Some((
            step(
                "retarget",
                format!("stacked on {base}, whose pull request #{number} merged into {onto}"),
            ),
            Some(onto.to_owned()),
        )))
    }

    /// One pull request as [`PULL_QUERY`] reads it. Its author is named as
    /// the REST list and `mergeAuthors` name it, so a listed app such as
    /// `dependabot[bot]` is still followed here; read raw, GraphQL's
    /// `dependabot` was never one of them. Only a Bot gets the suffix, which
    /// GitHub's user logins cannot carry, so a user cannot pass as a listed
    /// app, nor an app as the bot.
    pub(super) fn read_pull(&mut self, owner: &str, name: &str, number: u64) -> Result<Value> {
        self.spend()?;
        let draft_origin = self.config.policy.ready_first_party_drafts
            && self.config.ours(&format!("{owner}/{name}"));
        let query = match (
            self.config.policy.stack_recovery,
            draft_origin,
            self.config.policy.red_checks.is_some(),
        ) {
            (false, false, false) => PULL_QUERY,
            (false, false, true) => TIMED_PULL_QUERY,
            (true, false, false) => STACK_PULL_QUERY,
            (true, false, true) => TIMED_STACK_PULL_QUERY,
            (false, true, false) => DRAFT_ORIGIN_QUERY,
            (false, true, true) => TIMED_DRAFT_ORIGIN_QUERY,
            (true, true, false) => STACK_DRAFT_ORIGIN_QUERY,
            (true, true, true) => TIMED_STACK_DRAFT_ORIGIN_QUERY,
        };
        let data = self.graphql.graphql(
            &review_failure_query(query, self.config.policy.review_failure_reruns),
            json!({"owner": owner, "name": name, "number": number}),
        )?;
        let mut pull = data
            .pointer("/repository/pullRequest")
            .filter(|p| p.is_object())
            .context("pull request not found")?
            .clone();
        if pull["author"].is_object() {
            pull["author"]["login"] = author_login(&pull["author"]).into();
        }
        Ok(pull)
    }

    /// `pull`'s comments, as the REST list has them: those [`PULL_QUERY`]
    /// read where that is all of them, which saves a request for nearly every
    /// pull request; else the list, without the cache where a pass applies.
    pub(super) fn pull_comments(
        &mut self,
        repo: &str,
        number: u64,
        pull: &Value,
    ) -> Result<Vec<Value>> {
        if pull.pointer("/comments/pageInfo/hasPreviousPage") == Some(&Value::Bool(false)) {
            return nodes(pull, "/comments/nodes")
                .iter()
                .map(rest_comment)
                .collect();
        }
        self.paged(
            &format!("repos/{repo}/issues/{number}/comments?per_page=100"),
            self.apply.is_some(),
        )
    }

    /// The pull requests of `open`, by number, labelled [`LABEL`] that the
    /// pass would only skip, which one list query says: `decide` skips a
    /// labelled pull request whatever it reads, and only [`stale`] or
    /// `operatorAnswers` acts on one. A stale stop needs a conflict or a
    /// change request, so one with either is read whole. A query that fails,
    /// or a pull request past its page, is read whole too.
    pub(super) fn left_labelled(&mut self, repo: &str, open: &[Value]) -> BTreeMap<u64, Value> {
        let listed = open.iter().any(|p| {
            p["labels"]
                .as_array()
                .is_some_and(|labels| labels.iter().any(|l| l["name"] == LABEL))
        });
        if !listed || self.config.policy.operator_answers {
            return BTreeMap::new();
        }
        let Some((owner, name)) = repo.split_once('/') else {
            return BTreeMap::new();
        };
        if self.spend().is_err() {
            return BTreeMap::new();
        }
        let variables =
            json!({"owner": owner, "name": name, "label": LABEL, "pulls": LABELLED_READS});
        let Ok(data) = self.graphql.graphql(LABELLED_QUERY, variables) else {
            return BTreeMap::new();
        };
        let stale_days = self.config.policy.stale_days;
        nodes(&data, "/repository/pullRequests/nodes")
            .iter()
            .filter(|p| stale_days == 0 || !may_be_stale(p))
            .filter_map(|p| Some((p["number"].as_u64()?, p.clone())))
            .collect()
    }

    /// What [`Pass::pull`] comes to for a pull request of [`Pass::left_labelled`],
    /// or one held ([`HOLD_LABEL`]): skipped for `label`.
    pub(super) fn labelled_skip(
        &self,
        repo: &str,
        number: u64,
        merge_only: bool,
        (listed, label): (&Value, &str),
    ) -> (String, bool, Option<Wait>, Option<Stepped>) {
        let reason = format!("labelled {label}");
        self.person_skip(repo, number, merge_only, listed, &reason)
    }

    /// What [`Pass::pull`] last came to for a pull request unchanged in its
    /// `listing` since, with `quietWaits` ([`quiet`]).
    pub(super) fn quiet_replay(
        &mut self,
        repo: &str,
        number: u64,
        listing: Option<&Value>,
    ) -> Option<(String, bool, Option<Wait>, Option<Stepped>)> {
        let quiet = self.quiet.get(&quiet::key(repo, number))?;
        let read = quiet.replay((repo, number), listing?, self.now, self.apply.is_none())?;
        if let Some(p) = self.report_pulls.get_mut(&(repo.to_owned(), number))
            && let Some(stepped) = &read.3
        {
            p.action = stepped.action.into();
            p.reason = stepped.reason.clone();
            p.ran = stepped.ran;
        }
        self.quiet_replayed += 1;
        Some(read)
    }

    /// Keeps, with `quietWaits`, what a whole read of a pull request came to
    /// where it waits on the operator alone ([`quiet::Quiet::record`]); forgets it
    /// otherwise.
    pub(super) fn quiet_record(
        &mut self,
        repo: &str,
        number: u64,
        listing: Option<&Value>,
        read: &Result<(String, bool, Option<Wait>, Option<Stepped>)>,
    ) {
        if !self.config.policy.quiet_waits {
            return;
        }
        let key = quiet::key(repo, number);
        self.quiet.remove(&key);
        // A deferred review start is a step the listing cannot repeat.
        let recorded = match (listing, read) {
            (Some(listing), Ok(read)) if self.deferring.is_none() => {
                quiet::Quiet::record(listing, self.now, read)
            }
            _ => None,
        };
        if let Some(quiet) = recorded
            && self.quiet.len() < quiet::QUIET_LIMIT
        {
            self.quiet.insert(key, quiet);
        }
    }

    pub(super) fn person_skip(
        &self,
        repo: &str,
        number: u64,
        merge_only: bool,
        listed: &Value,
        reason: &str,
    ) -> (String, bool, Option<Wait>, Option<Stepped>) {
        let head = text(listed, "/headRefOid");
        let wait = Wait {
            repository: repo.to_owned(),
            number,
            head: head.to_owned(),
            kind: if reason == format!("labelled {}", crate::stop::SUPERVISOR_LABEL) {
                crate::stop::SUPERVISOR_LABEL
            } else {
                "needs-human"
            },
            reason: needs_you_reason(listed, reason),
            review_bucket: None,
            approval: None,
        };
        let stepped = (!merge_only).then(|| Stepped {
            repository: repo.to_owned(),
            number,
            head: head.to_owned(),
            action: if wait.kind == crate::stop::SUPERVISOR_LABEL {
                crate::stop::SUPERVISOR_LABEL
            } else {
                "skip"
            },
            reason: reason.to_owned(),
            ran: self.apply.is_none(),
            moved_at: moved_at(listed),
            waiting: WaitReason::Person,
            blocked_by: None,
        });
        let line = format!("{repo}#{number} {} skip: {reason}", short(head));
        (line, false, Some(wait), stepped)
    }

    /// Why agentic-job's apply would refuse to push a round's commit to a
    /// pull request's head in repository `head`, unless it is the bot's own
    /// fork (`own`): its default branch has no [`OWNER_BRANCHES`] naming it.
    /// A read that fails is said too, as [`Self::shared_head`] says its own.
    /// The decoder is looser than apply's, which can only let a round start
    /// that apply then refuses. The fix bounds file the caller runs the pull
    /// request (`pull`, its repository and head branch) with can accept
    /// `head` instead, unread, as apply reads that file's `own-branch-repos`
    /// first (agent-board#1305).
    pub(super) fn owner_branches(
        &mut self,
        head: &str,
        own: bool,
        pull: (&str, &str),
    ) -> RoundScope {
        if own
            || self
                .config
                .policy
                .fix_bounds
                .accepts_own_branches(pull, head)
        {
            return RoundScope::Allowed;
        }
        // The name goes into a path: GitHub's, but checked as any other is.
        if validate_repository(head).is_err() {
            return RoundScope::Unread("its head repository could not be read".into());
        }
        let refusal = || {
            format!(
                "its head is a branch of {head}, not the bot's fork, and apply pushes there only once {head}'s default branch has {OWNER_BRANCHES} naming it"
            )
        };
        let file = match self.get(&format!("repos/{head}/contents/{OWNER_BRANCHES}")) {
            Ok(file) => file,
            Err(error) if error.is::<crate::github::NotFound>() => {
                return RoundScope::Excluded(refusal());
            }
            Err(error) => {
                return RoundScope::Unread(format!(
                    "{head}'s {OWNER_BRANCHES} could not be read ({error:#})"
                ));
            }
        };
        let content = file["content"].as_str().filter(|_| {
            file["type"] == "file"
                && file["encoding"] == "base64"
                && file["size"]
                    .as_u64()
                    .is_some_and(|size| size <= OWNER_BRANCHES_MAX as u64)
        });
        let Some(bytes) = content.and_then(|c| crate::supervise::health::base64_decode(c).ok())
        else {
            return RoundScope::Unread(refusal());
        };
        if bytes.len() <= OWNER_BRANCHES_MAX
            && String::from_utf8_lossy(&bytes)
                .split('\n')
                .any(|line| line.trim().eq_ignore_ascii_case(head))
        {
            RoundScope::Allowed
        } else {
            RoundScope::Excluded(refusal())
        }
    }

    /// Why `pull` gets no round, if its head ref is also the head of an open
    /// pull request in a repository this pass does not follow, which the
    /// round's push would change too, such as an upstream's that only an
    /// approved promote may push to (agent-board#562); or if those could not
    /// all be read, which counts the same.
    pub(super) fn shared_head(&mut self, owner: &str, name: &str, number: u64) -> RoundScope {
        let pulls = match self.shared_pulls(owner, name, number) {
            Ok(pulls) => pulls,
            Err(why) => return RoundScope::Unread(why),
        };
        pulls
            .iter()
            .map(|p| (text(p, "/repository/nameWithOwner"), p["number"].as_u64()))
            .find(|(at, _)| {
                self.config.policy.handed_over(at)
                    || !self.followed.contains(&at.to_ascii_lowercase())
            })
            .map_or(RoundScope::Allowed, |(at, n)| {
                let why = if self.config.policy.handed_over(at) {
                    "was handed over to its own maintainer"
                } else {
                    "this pass does not follow"
                };
                let refusal = format!(
                    "its head is also the head of {at}#{}, which {why}",
                    n.unwrap_or_default()
                );
                if validate_repository(at).is_ok() && n.is_some_and(|n| n > 0) {
                    RoundScope::Excluded(refusal)
                } else {
                    RoundScope::Unread(refusal)
                }
            })
    }

    /// Reuse the round's branch admission even when the cap masks its action.
    pub(super) fn round_scope(
        &mut self,
        repo: &str,
        (owner, name, number): (&str, &str, u64),
        pull: &Value,
    ) -> RoundScope {
        let author = text(pull, "/author/login");
        if let Some(why) =
            self.config
                .policy
                .fix_bounds
                .refusal(repo, author, text(pull, "/headRefName"))
        {
            return RoundScope::Excluded(why);
        }
        if self.config.policy.owner_branches {
            let cross = pull["isCrossRepository"].as_bool().unwrap_or(false);
            let own = cross
                && text(pull, "/headRepositoryOwner/login").eq_ignore_ascii_case(&self.config.bot);
            let head = if cross {
                text(pull, "/headRepository/nameWithOwner")
            } else {
                repo
            };
            let scope = self.owner_branches(head, own, (repo, text(pull, "/headRefName")));
            if !matches!(scope, RoundScope::Allowed) {
                return scope;
            }
        }
        self.shared_head(owner, name, number)
    }

    /// A branch update on a managed PR can also advance a handed-over PR.
    /// Do not expand the read or change the decision without a handover.
    pub(super) fn handover_shared_head(&mut self, repo: &str, number: u64) -> Option<String> {
        if self.config.policy.maintainers.is_empty() {
            return None;
        }
        let Some((owner, name)) = repo.split_once('/') else {
            return Some("its repository has no owner".into());
        };
        match self.shared_pulls(owner, name, number) {
            Err(why) => Some(why),
            Ok(pulls) => pulls.iter().find_map(|pr| {
                let at = text(pr, "/repository/nameWithOwner");
                self.config.policy.handed_over(at).then(|| {
                    format!("its head is also the head of a handed-over pull request in {at}")
                })
            }),
        }
    }

    /// Why stage 2 leaves `repo`'s pull request `number`, outside our own
    /// space, to [`PollPolicy::fix_plans`]: [`FIX_PLANS_UPSTREAM`] unless it
    /// is the bot's own with no midstream pull request
    /// ([`Self::midstream_pulls`]). The bot may always work on what it
    /// authored, so stage 2 takes [`AUTHORED_STEPS`] there ([`Config::held_in`]).
    /// A promoted one's midstream pull request is the round ledger fix plans
    /// charge ([`planned_fix_control`]), and the two never share a pull
    /// request: a round of stage 2's here would split that ledger, and its
    /// marker hold the plans for migration.
    pub(super) fn planned_upstream(
        &mut self,
        repo: &str,
        number: u64,
        pull: &Value,
    ) -> Option<String> {
        if !self.config.authored(text(pull, "/author/login")) {
            return Some(FIX_PLANS_UPSTREAM.into());
        }
        match self.midstream_pulls(repo, number, pull) {
            Ok(midstream) => midstream
                .first()
                .map(|(at, n)| format!("{FIX_PLANS_UPSTREAM} {at}#{n}")),
            Err(why) => Some(format!("{FIX_PLANS_UPSTREAM}, and {why}")),
        }
    }

    /// The pull requests, any state, that share the head of `repo`'s pull
    /// request `number`, `pull`, in its head repository where that is in our
    /// own space: its midstream pull requests, one of which
    /// is the round ledger of [`PollPolicy::fix_plans`] (a promotion closes
    /// it, and its comments remain the ledger).
    pub(super) fn midstream_pulls(
        &mut self,
        repo: &str,
        number: u64,
        pull: &Value,
    ) -> std::result::Result<Vec<(String, u64)>, String> {
        let head_repo = text(pull, "/headRepository/nameWithOwner");
        if !self.config.ours(head_repo) {
            return Ok(Vec::new());
        }
        let (owner, name) = repo.split_once('/').ok_or("its repository has no owner")?;
        let shared = self.associated_pulls(owner, name, number, CONTROL_HEAD_QUERY)?;
        shared
            .iter()
            .filter(|p| text(p, "/repository/nameWithOwner").eq_ignore_ascii_case(head_repo))
            .map(|p| {
                let n = p["number"].as_u64().filter(|n| *n > 0);
                n.map(|n| (head_repo.to_owned(), n))
                    .ok_or_else(|| "its midstream pull request number could not be read".into())
            })
            .collect()
    }

    pub(super) fn shared_pulls(
        &mut self,
        owner: &str,
        name: &str,
        number: u64,
    ) -> std::result::Result<Vec<Value>, String> {
        self.associated_pulls(owner, name, number, SHARED_HEAD_QUERY)
    }

    pub(super) fn associated_pulls(
        &mut self,
        owner: &str,
        name: &str,
        number: u64,
        query: &str,
    ) -> std::result::Result<Vec<Value>, String> {
        let variables =
            json!({"owner": owner, "name": name, "number": number, "pulls": SHARED_HEAD_READS});
        let read = self
            .spend()
            .and_then(|()| self.graphql.graphql(query, variables));
        let data = match read {
            Ok(data) => data,
            Err(error) => {
                return Err(format!(
                    "the pull requests that share its head could not be read ({error:#})"
                ));
            }
        };
        let list = data.pointer("/repository/pullRequest/headRef/associatedPullRequests");
        let Some(pulls) = list.and_then(|l| l["nodes"].as_array()) else {
            return Err("the pull requests that share its head could not be read".into());
        };
        if list.and_then(|l| l.pointer("/pageInfo/hasNextPage")) != Some(&Value::Bool(false)) {
            return Err(format!(
                "more than the {SHARED_HEAD_READS} pull requests read share its head"
            ));
        }
        Ok(pulls.clone())
    }

    pub(super) fn base_checks<'r>(
        &mut self,
        repo: &str,
        pull: &Value,
        required: &'r mut BTreeMap<String, (Vec<Value>, bool)>,
    ) -> Result<&'r (Vec<Value>, bool)> {
        use std::collections::btree_map::Entry;
        let base = text(pull, "/baseRefName");
        Ok(match required.entry(base.to_owned()) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let encoded: String =
                    url::form_urlencoded::byte_serialize(base.as_bytes()).collect();
                let rules = self.get(&format!("repos/{repo}/rules/branches/{encoded}"))?;
                let branch = self.get(&format!("repos/{repo}/branches/{encoded}"))?;
                entry.insert((required_checks(&rules, &branch)?, merge_queued(&rules)?))
            }
        })
    }

    pub(super) fn check_timeout(&self, pull: &Value) -> Option<RedChecks> {
        self.config.policy.red_checks.filter(|_| {
            text(pull, "/author/login") == self.config.bot
                && self
                    .config
                    .ours(text(pull, "/baseRepository/nameWithOwner"))
        })
    }

    pub(super) fn head_checks(&self, pull: &Value, required: &[Value], queued: bool) -> Checks {
        let timeout = self.check_timeout(pull);
        judge_checks(
            pull,
            required,
            !queued,
            timeout.map(|red| (red, self.now)),
            &BTreeSet::new(),
        )
    }

    /// A cancellation by itself says nothing about the availability of runners.
    /// Corroborate the exact scheduler diagnostic with the same Actions job:
    /// a workflow can write annotations of its own once it has a runner.
    pub(super) fn runner_timeouts(
        &mut self,
        repo: &str,
        pull: &Value,
        failed: &[(String, Option<String>)],
    ) -> Result<BTreeSet<u64>> {
        let mut confirmed = BTreeSet::new();
        if !self.config.policy.wait_runner_timeouts
            || failed.is_empty()
            || !self.config.ours(repo)
            || !is_harness(pull, self.config)
            || labelled(pull)
            || !truncated(pull).is_empty()
        {
            return Ok(confirmed);
        }
        let candidates = current_check_contexts(pull).filter_map(|check| {
            (check["__typename"] == "CheckRun"
                && check["status"] == "COMPLETED"
                && check["conclusion"] == "CANCELLED"
                && check
                    .pointer("/checkSuite/app/databaseId")
                    .and_then(Value::as_u64)
                    == Some(GITHUB_ACTIONS_APP_ID)
                && failed.iter().any(|(name, url)| {
                    check["name"] == *name && check["detailsUrl"].as_str() == url.as_deref()
                }))
            .then(|| {
                Some((
                    check["databaseId"].as_u64().filter(|&id| id > 0)?,
                    job_id(repo, check["detailsUrl"].as_str()?).filter(|&id| id > 0)?,
                ))
            })
            .flatten()
        });
        for (check, id) in candidates.take(RUNNER_TIMEOUT_CHECK_LIMIT) {
            let job = self.runner_timeout_evidence(&format!("repos/{repo}/actions/jobs/{id}"))?;
            if job["id"].as_u64() != Some(id)
                || check_run_id(repo, &job) != Some(check)
                || job["head_sha"] != pull["headRefOid"]
                || job["status"] != "completed"
                || job["conclusion"] != "cancelled"
                || job["runner_id"].as_u64() != Some(0)
                || !job["steps"].as_array().is_some_and(Vec::is_empty)
            {
                continue;
            }
            let annotations = self.runner_timeout_evidence(&format!(
                "repos/{repo}/check-runs/{check}/annotations?per_page=1"
            ))?;
            if annotations
                .as_array()
                .and_then(|a| a.first())
                .is_some_and(|a| {
                    a["annotation_level"] == "failure" && a["message"] == RUNNER_TIMEOUT_ANNOTATION
                })
            {
                confirmed.insert(check);
            }
        }
        Ok(confirmed)
    }

    /// Missing evidence leaves the cancellation red. Preserve the poll's
    /// deferral on exhausted transport retries and its other read stops.
    fn runner_timeout_evidence(&mut self, path: &str) -> Result<Value> {
        match self.get(path) {
            Err(e) if optional_run_evidence(&e) => Ok(Value::Null),
            result => result,
        }
    }

    /// A single jobs page is enough only when GitHub confirms there are none.
    /// An unsuccessful read is not evidence that the dispatch never started.
    pub(super) fn queued_fix_without_jobs(&mut self, id: u64, run: &Value) -> Result<bool> {
        let repo = self.config.dispatch_repo.clone();
        self.queued_without_jobs(&repo, id, run)
    }

    /// Whether the recorded fix `run`, run `id`, is stale ([`stale_run_seconds`]):
    /// None where it is not queued past `staleRunHours`, so its jobs are not
    /// read, or where they cannot be read, so it stays in flight as before;
    /// otherwise [`Self::queued_fix_without_jobs`], which the shorter fix
    /// timeout then reuses. A stale run is kept for [`Pass::start_fix`] to
    /// read again.
    pub(super) fn stale_fix_run(&mut self, id: u64, run: &Value) -> Option<bool> {
        let seconds = stale_run_seconds(self.config.policy.stale_run_hours);
        let stale = queued_past(self.now, run, seconds)
            .then(|| self.queued_fix_without_jobs(id, run).ok())
            .flatten();
        if stale == Some(true) {
            self.stale_fix = Some(id);
        }
        stale
    }

    /// [`Self::queued_fix_without_jobs`] for run `id` of `repo`.
    pub(super) fn queued_without_jobs(&mut self, repo: &str, id: u64, run: &Value) -> Result<bool> {
        if run["id"].as_u64() != Some(id) || !queued_past(self.now, run, FIX_RUN_TIMEOUT_SECONDS) {
            return Ok(false);
        }
        match self.get_url(&jobs_probe_url(repo, id), Value::clone, true) {
            Ok((body, next)) => Ok(next.is_none() && no_jobs(&body)),
            Err(e) if optional_run_evidence(&e) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Why a fix started for an earlier head may still be running: it can
    /// push before it finishes. A dispatch without a run id waits out the
    /// same window [`started`] gives it, from the marker's time. A stop is
    /// not a dispatch; any new round claimed from it has its own receipt.
    /// A recorded run that answers 404 is deleted (GitHub deletes only
    /// finished runs) when this token can list the dispatch repository's
    /// runs; otherwise it may be a live run hidden from the token, which
    /// holds the PR with no time limit. A stale run has ended.
    pub(super) fn prior_fix_running(
        &mut self,
        marker: &Marker,
        head: &str,
    ) -> Result<Option<(&'static str, bool)>> {
        if marker.stopped || marker.sha.is_none() || marker.sha.as_deref() == Some(head) {
            return Ok(None);
        }
        let Some(run) = marker.run else {
            // A legacy marker without a time has no window to wait out.
            return Ok(timestamp(marker.at.as_deref())
                .is_some_and(|at| (self.now - at).whole_seconds() <= FIX_RUN_TIMEOUT_SECONDS)
                .then_some(("an unnamed fix run may still be in flight", false)));
        };
        let repo = self.config.dispatch_repo.clone();
        let error = match self.get(&format!("repos/{repo}/actions/runs/{run}")) {
            Ok(found) => {
                let ended =
                    found["status"] == "completed" || self.stale_fix_run(run, &found) == Some(true);
                return Ok((!ended)
                    .then_some(("a recorded fix run is still in flight", run_active(&found))));
            }
            Err(error) if error.is::<crate::github::NotFound>() => error,
            Err(error) => return Err(error),
        };
        // Only whether the list answers matters, so nothing of it is cached.
        let list = format!("{API_ROOT}repos/{repo}/actions/runs?per_page=1");
        match self.get_url(&list, |_| Value::Null, false) {
            Ok(_) => Ok(None),
            Err(probe) if probe.is::<crate::github::NotFound>() => Ok(Some((
                "a recorded fix run is hidden from this token and may still be in flight",
                false,
            ))),
            Err(probe) => Err(probe.context(format!(
                "telling a deleted fix run from a hidden one after: {error:#}"
            ))),
        }
    }
}
