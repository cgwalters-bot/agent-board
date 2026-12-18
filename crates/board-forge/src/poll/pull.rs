//! Deciding one pull request and following a repository.

use super::*;

impl<'a, R: Rest, G: Transport> Pass<'a, R, G> {
    /// One pull request's decision line, and whether it is in flight.
    pub(super) fn pull(
        &mut self,
        repo: &str,
        number: u64,
        (merge_only, priority): (bool, Option<PriorityTurn>),
        required: &mut BTreeMap<String, (Vec<Value>, bool)>,
        observations: &mut PullObservations,
    ) -> Result<(String, bool, Option<Wait>, Option<Stepped>)> {
        let (owner, name) = repo.split_once('/').context("repository")?;
        let red_only = priority == Some(PriorityTurn::RedCheck);
        let review_only = priority == Some(PriorityTurn::Review);
        // The marker decides what is written, so a pass that applies reads it
        // whole and as it is, not from cached pages a 304 may leave standing.
        // A stop must be read before the label: needs-human labels before it
        // adds its stop, so a stop read first was labelled before the query
        // after it, and no label there means a person took it off, not that
        // another pass is between its two writes. The comments come with the
        // labels here, or after them, so a new stop with no label reads them
        // again; an older one's label would have shown ([`STOP_WRITES_SECONDS`]).
        let mut pull = self.read_pull(owner, name, number)?;
        let observe_overlap = self.config.policy.overlap_recovery_hours.is_some()
            && self.config.ours(repo)
            && !merge_only;
        if observe_overlap {
            // Even when the decision exits early, do not fall back to a REST
            // draft or label that this whole read may have contradicted.
            self.observe_overlap(repo, number, overlap_recovery::Observation::parked(&pull));
        }
        self.pressure.read = Some(head_branch(&pull));
        if priority.is_some() && text(&pull, "/author/login") != self.config.bot {
            return Err(PrioritySkip("fresh PR author is not the configured bot").into());
        }
        if review_only {
            self.review_turn_candidate(repo, number, &pull)?;
        }
        let terminal = matches!(pull["state"].as_str(), Some("CLOSED" | "MERGED"));
        if terminal {
            self.terminal.insert((repo.to_ascii_lowercase(), number));
        }
        if pull["state"] == "OPEN"
            && let Some(why) = self.stack_hold(&pull)
        {
            return Ok(self.person_skip(repo, number, merge_only, &pull, &why));
        }
        if self.config.policy.pull.is_some()
            && (is_held(&pull) || labelled(&pull) || review_hold(self.config, &pull).is_some())
        {
            let reason = "explicit selection does not release a hold";
            let (_, _, _, stepped) = self.person_skip(
                repo,
                number,
                merge_only || pull["state"] != "OPEN",
                &pull,
                reason,
            );
            return Ok((
                format!("{repo}#{number} skip: {reason}"),
                false,
                None,
                stepped,
            ));
        }
        if nodes(&pull, "/labels/nodes")
            .iter()
            .any(|l| text(l, "/name").eq_ignore_ascii_case(crate::stop::SUPERVISOR_LABEL))
        {
            let label = if labelled(&pull) {
                LABEL
            } else {
                crate::stop::SUPERVISOR_LABEL
            };
            return Ok(self.labelled_skip(repo, number, merge_only, (&pull, label)));
        }
        if self.config.policy.fix_plans
            && !self.config.ours(repo)
            && let Some(why) = self.planned_upstream(repo, number, &pull)
        {
            return Ok((format!("{repo}#{number} skip: {why}"), false, None, None));
        }
        let mut intake =
            ordinary_reviews(self.config, repo) && self.review_intake.pulls < reviews::INTAKE_PULLS;
        if intake && priority.is_none() {
            self.review_intake.pulls += 1;
        }
        let mut comments = if merge_only {
            if intake {
                // These PRs previously needed no comment reads. Never follow
                // an untrusted thread through unbounded REST pagination, nor
                // dispatch from a partial history (which could omit a claim).
                match self.review_comments(repo, number, &pull)? {
                    Some(comments) => comments,
                    None => {
                        intake = false;
                        Vec::new()
                    }
                }
            } else {
                Vec::new()
            }
        } else {
            self.pull_comments(repo, number, &pull)?
        };
        let mut marker = find_marker(&comments, &self.config.bot);
        if marker.stopped
            && !labelled(&pull)
            && stale::stopped_at(&marker, &comments)
                .is_none_or(|at| self.now - at < time::Duration::seconds(STOP_WRITES_SECONDS))
        {
            let fresh = self.read_pull(owner, name, number)?;
            if observe_overlap {
                self.observe_overlap(repo, number, overlap_recovery::Observation::parked(&fresh));
            }
            if review_only {
                if fresh["headRefOid"] != pull["headRefOid"] {
                    return Err(
                        PrioritySkip("PR head changed while reading the round ledger").into(),
                    );
                }
                self.review_turn_candidate(repo, number, &fresh)?;
            }
            pull = fresh;
        }
        // The open list was read at the start of the repository's walk, which
        // can be minutes ago: a pull request merged or closed since then gets
        // no round, label or merge (#208). Anything but OPEN, a missing state
        // included, is skipped. This narrows the window to the reads between
        // here and the write; it does not close it.
        if pull["state"] != "OPEN" {
            if !terminal && matches!(pull["state"].as_str(), Some("CLOSED" | "MERGED")) {
                self.terminal.insert((repo.to_ascii_lowercase(), number));
            }
            if observe_overlap {
                self.observe_overlap(repo, number, overlap_recovery::Observation::Unread);
            }
            return Ok((
                format!("{repo}#{number} skip: closed since the list was read"),
                false,
                None,
                None,
            ));
        }
        if terminal {
            // The fresh read of a stopped pull can supersede the first read.
            self.terminal.remove(&(repo.to_ascii_lowercase(), number));
        }
        if let Some(why) = self.stack_hold(&pull) {
            return Ok(self.person_skip(repo, number, merge_only, &pull, &why));
        }
        // A search hit can be stale. Check the ledger before the
        // ordinary decision path does anything (including draft/review work).
        if priority.is_some() {
            let head = text(&pull, "/headRefOid");
            if head.is_empty()
                || !text(&pull, "/baseRepository/nameWithOwner").eq_ignore_ascii_case(repo)
                || pull["number"].as_u64() != Some(number)
                || text(&pull, "/author/login") != self.config.bot
            {
                return Err(PrioritySkip("fresh PR identity does not match search result").into());
            }
            // Removing the stop label resets the rounds even on this head.
            // Keep the marker's identity for claims made from that reset.
            if marker.sha.as_deref() == Some(head) && (!marker.stopped || labelled(&pull)) {
                return Err(PrioritySkip("current head already has a round marker").into());
            }
            if earliest_claim(&comments, &self.config.bot, &claim_from(&marker)).is_some() {
                return Err(PrioritySkip("an existing round claim holds this PR").into());
            }
            if review_only
                && !marker.stopped
                && (marker.diagnosed || marker.rounds >= self.config.policy.fix_rounds())
            {
                return Err(PrioritySkip("fix rounds exhausted").into());
            }
            if let Some((why, _)) = self.prior_fix_running(&marker, head)? {
                return Err(PrioritySkip(why).into());
            }
        }
        let priority_review_run = if review_only {
            Some(self.pull_review_run(repo, &pull)?)
        } else {
            None
        };
        let priority_review = if let Some(run) = &priority_review_run {
            Some(self.review_turn_verdict(&pull, run.as_ref())?)
        } else {
            None
        };
        // Keep the evidence independently of the mutable PR enrichment below.
        let priority_review = priority_review.cloned();
        if red_only {
            self.more_checks(owner, name, number, &mut pull)?;
            if !truncated(&pull).is_empty() {
                return Err(PrioritySkip("fresh PR facts are incomplete").into());
            }
            let (base_required, queued) = self.base_checks(repo, &pull, required)?;
            if self
                .head_checks(&pull, base_required, *queued)
                .failed
                .is_empty()
            {
                return Err(PrioritySkip("no current failed or overdue pending check").into());
            }
            if intake {
                self.review_intake.pulls += 1;
            }
        }
        // Before a priority turn's hold too: one held there counts as decided.
        // A review turn's candidate check turned away a PR under a review
        // hold already, so its lapse is left to the ordinary walk.
        if !merge_only && !review_only {
            self.stop_lapse(repo, number, &mut pull, (&marker, &comments), observations)?;
        }
        if text(&pull, "/author/login") == self.config.bot
            && let Some(hold) = review_hold(self.config, &pull)
        {
            if observe_overlap && matches!(hold, ReviewHold::Pending) {
                self.observe_overlap(repo, number, overlap_recovery::Observation::excluded(&pull));
            }
            return Ok(self.person_skip(
                repo,
                number,
                merge_only,
                &pull,
                &hold.reason(&pull, &marker),
            ));
        }
        if let Some(result) = self.dependency_step(repo, number, &pull, &comments, review_only)? {
            return Ok(result);
        }
        let publication_checks = match (!merge_only && !labelled(&pull))
            .then(|| self.publication_checks(repo, number, &pull, &comments))
            .transpose()?
            .flatten()
        {
            Some(publication::Promoted::Upstream(upstream)) => {
                return self.hand_over(repo, &pull, merge_only, &upstream);
            }
            Some(publication::Promoted::Checks(checks)) => Some(checks),
            None => None,
        };
        if publication_checks.is_none() && drafts::eligible(self.config, repo, &pull) {
            return self.draft_review(repo, &mut pull, &comments, &marker, intake);
        }
        if publication_checks.is_none()
            && intake
            && let Some(result) =
                self.ordinary_review(repo, &pull, &comments, &marker, review_only)?
        {
            return Ok(result);
        }
        if !(text(&pull, "/author/login") == self.config.bot
            || self
                .config
                .policy
                .merge_authors
                .iter()
                .any(|a| a == text(&pull, "/author/login")))
        {
            return Ok((
                format!("{repo}#{number} skip: pull request author is not followed"),
                false,
                None,
                None,
            ));
        }
        // A person's hold, which nothing here takes off: no round, reset,
        // stale step, merge or other write (agent-board#562).
        if is_held(&pull) {
            return Ok(self.labelled_skip(repo, number, merge_only, (&pull, HOLD_LABEL)));
        }
        if text(&pull, "/author/login") != self.config.bot {
            marker = Marker::default();
        }
        if !red_only {
            self.more_checks(owner, name, number, &mut pull)?;
        }
        self.operator_keys(&mut pull);
        let stacked = if merge_only {
            None
        } else {
            self.stacked(repo, &pull)?
        };
        let base = text(&pull, "/baseRefName").to_owned();
        let (base_required, queued) = self.base_checks(repo, &pull, required)?;
        // Without a merge queue the poll's own merge is the last gate, so
        // every check on the head holds it, required or not (#163).
        let promoted = publication_checks.is_some();
        let mut checks = if let Some(checks) = publication_checks {
            checks
        } else {
            self.head_checks(&pull, base_required, *queued)
        };
        let head = text(&pull, "/headRefOid");
        // Keep the head's CI evidence separate from later synthetic failures
        // (such as merge-group failures), which are not in the head rollup.
        let head_failures = if !promoted
            && !labelled(&pull)
            && !checks.failed.is_empty()
            && self.check_timeout(&pull).is_some()
        {
            let mut failed = checks.failed.clone();
            failed.sort_unstable();
            Some(failed)
        } else {
            None
        };
        let runner_timeouts = if !promoted && !merge_only {
            self.runner_timeouts(repo, &pull, &checks.failed)?
        } else {
            BTreeSet::new()
        };
        if !runner_timeouts.is_empty() {
            checks = judge_checks(
                &pull,
                base_required,
                !*queued,
                self.check_timeout(&pull).map(|red| (red, self.now)),
                &runner_timeouts,
            );
        }
        // A fix can push a new head before it finishes. The ordinary walk
        // must not use a timeout to start another fix in that window.
        if !red_only
            && !promoted
            && !merge_only
            && self.config.policy.red_checks.is_some()
            && !labelled(&pull)
            && !checks.failed.is_empty()
        {
            let untimed = judge_checks(&pull, base_required, !*queued, None, &runner_timeouts);
            if checks.failed.len() > untimed.failed.len()
                && let Some((why, active)) = self.prior_fix_running(&marker, head)?
            {
                let decision = step("wait", why).follow_run(active, None);
                if self.config.policy.maintainer_report.is_some() {
                    self.report_pulls.insert(
                        (repo.to_owned(), number),
                        report::Pull::observed(repo, number, &pull, &decision, false),
                    );
                }
                return Ok((
                    format!("{repo}#{number} {} wait: {why}", short(head)),
                    true,
                    None,
                    Some(Stepped {
                        repository: repo.to_owned(),
                        number,
                        head: head.to_owned(),
                        action: decision.action,
                        reason: decision.reason,
                        ran: false,
                        moved_at: moved_at(&pull),
                        waiting: decision.waiting,
                        blocked_by: None,
                    }),
                ));
            }
        }
        // Removals are read only for the bot's own pull requests from its fork,
        // whose marker can count them; out of the queue and not handed to a
        // human. A head that failed twice in the queue fails like a check.
        let tries = self.config.policy.merge_queue;
        let removal = match tries {
            Some(_)
                if !merge_only
                    && is_harness(&pull, self.config)
                    && !labelled(&pull)
                    && pull["mergeQueueEntry"].is_null() =>
            {
                let (removal, state, log) = self.removal(repo, &pull, &marker)?;
                if let Some(failed) = &state.failed {
                    let (url, log) = log.unzip();
                    checks.failed.push((failed.clone(), url.flatten()));
                    checks.queue_log = log;
                }
                Some((removal, state))
            }
            _ => None,
        };
        let queue_stop = removal
            .as_ref()
            .is_some_and(|(removal, _)| matches!(removal, Removal::Stop(_)));
        let queue_repair = !matches!(&removal, None | Some((Removal::None, _)));
        // Not for a labelled pull request or a stop, which do not read it: an
        // unreadable run must not keep a person from taking the label off.
        let fix_run = match marker.run {
            Some(run)
                if (marker.answering || marker.sha.as_deref() == Some(head))
                    && !marker.stopped
                    && !labelled(&pull) =>
            {
                Some(self.get(&format!(
                    "repos/{}/actions/runs/{run}",
                    self.config.dispatch_repo
                ))?)
            }
            _ => None,
        };
        let expired_recorded_fix = self.config.policy.expire_queued_fixes
            && !marker.stopped
            && marker.run.is_some()
            && marker.rounds > 0
            && !marker.continuing
            && !marker.rebasing
            && !marker.answering
            && marker.comments.is_empty()
            && older_than(self.now, marker.at.as_deref(), FIX_RUN_TIMEOUT_SECONDS);
        // Kept to the fields the check reads: the cache is kept between passes.
        // Not read for a labelled pull request, as the fix run is not.
        let review_run = match priority_review_run {
            Some(run) => run,
            None => self.pull_review_run(repo, &pull)?,
        };
        // A stale fix run ([`stale_run_seconds`]) has ended: it is decided
        // as a run that pushed nothing, charged with no outage refund. Its
        // jobs are read only where the step would wait on it, and that read,
        // if any, also serves `expireQueuedFixes` below.
        let jobless = match (marker.run, &fix_run) {
            (Some(id), Some(run))
                if decide(
                    self.config,
                    &pull,
                    &checks,
                    &marker,
                    (Some(run), review_run.as_ref()),
                    &Outages::Off,
                    self.now,
                )
                .reason
                    == running_fix_reason(&marker, head) =>
            {
                self.stale_fix_run(id, run)
            }
            _ => None,
        };
        let stale_fix_run = jobless == Some(true);
        let fix_run = fix_run.map(|mut run| {
            if stale_fix_run {
                run["status"] = "completed".into();
                run["conclusion"] = STALE_CONCLUSION.into();
            }
            run
        });
        let failed = !stale_fix_run
            && fix_run
                .as_ref()
                .is_some_and(|r| r["status"] == "completed" && r["conclusion"] != "success");
        let outages = if failed { self.outages() } else { Outages::Off };
        let missing_data = self.config.policy.hold_missing_data
            && !merge_only
            && is_harness(&pull, self.config)
            && marker.sha.as_deref() == Some(head)
            && !marker.stopped
            && !marker.answering
            && !marker.rebasing
            && (marker.continuing || marker.rounds > 0)
            && match fix_run.as_ref() {
                Some(run) if failed => self.missing_data(&marker, run)?,
                _ => false,
            };
        if missing_data {
            marker.missing_data_run = marker.run;
        }
        // Only where the label is the poll's own stop, the newest marker: a
        // label a person put on is theirs, and a stop already reset is not
        // waiting for anyone.
        if self.config.policy.operator_answers
            && !merge_only
            && self.apply.is_some()
            && labelled(&pull)
            && is_harness(&pull, self.config)
            && let Some(stop) = self.recover_answer_stop(repo, number, &comments, &marker)?
        {
            comments.push(stop);
            marker = find_marker(&comments, &self.config.bot);
        }
        let (mut answer, labelled_by) = if self.config.policy.operator_answers
            && !merge_only
            && marker.stopped
            && labelled(&pull)
            && is_harness(&pull, self.config)
        {
            self.answer(repo, number, &comments, &marker)?
        } else {
            (Vec::new(), Value::Null)
        };
        // An answer comes first: the operator acted.
        let (stale_decision, stale) = if answer.is_empty() && !merge_only && !missing_data {
            self.stale(repo, &pull, &checks, (&marker, &comments))?
                .unzip()
        } else {
            (None, None)
        };
        let decision = if missing_data && answer.is_empty() {
            step(
                "needs-human",
                format!(
                    "recorded run https://github.com/{}/actions/runs/{} handed back missing required data and pushed no new head for {}; automatic recovery is held",
                    self.config.dispatch_repo,
                    marker.run.unwrap_or_default(),
                    short(head)
                ),
            )
            .empty_run()
        } else if let Some(decision) = stale_decision {
            decision
        } else if answer.is_empty() {
            decide(
                self.config,
                &pull,
                &checks,
                &marker,
                (fix_run.as_ref(), review_run.as_ref()),
                &outages,
                self.now,
            )
        } else {
            Decision {
                round: Some(1),
                ..step(
                    "answer",
                    format!(
                        "{} answered after it was labelled {LABEL} ({}), so the label comes off and the rounds start again",
                        self.config.operator,
                        answer
                            .iter()
                            .map(|s| s.key.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                )
            }
        };
        let mut decision = match (tries, removal) {
            (Some(tries), Some((removal, state))) => {
                let exhausted = self.config.policy.agent_recovery
                    && decision.action == "merge"
                    && matches!(removal, Removal::Retry(_))
                    && state.tries >= tries;
                let mut decision = queue_step(decision, removal, state, tries);
                if exhausted {
                    decision.action = "triage";
                }
                decision
            }
            _ => decision,
        };
        // A run that said why it had nothing to fix is not followed by
        // another round on the head it left (agent-board#1301).
        // Best effort, as the stop's own evidence read: a report that cannot
        // be read, such as a broken archive, keeps the round it would withhold.
        let (mut reported, mut report_error) = (None, None);
        if decision.action == "fix" {
            match self.reported_empty_round(&marker, fix_run.as_ref(), head, &decision) {
                Ok(Some((stop, message))) => {
                    decision = Decision {
                        queue: decision.queue.take(),
                        ..stop
                    };
                    reported = Some(message);
                }
                Ok(None) => {}
                Err(error) => report_error = Some(error),
            }
        }
        // Nor is a round started again on that head when its stop comes off.
        if let Some(why) = self.reported_head(&pull, (&marker, &comments), &decision) {
            decision = Decision {
                queue: decision.queue.take(),
                ..step("wait", why)
            };
        }
        if decision.action == "ready" {
            // Without the option this draft goes to the operator, so what
            // readiness cannot read or confirm goes there too.
            let claim = earliest_claim(&comments, &self.config.bot, &claim_from(&marker));
            // A round's claim precedes its marker; the same check runs again
            // before the write, but a preview must not plan one either. One
            // never recorded is the operator's, as when a round is started.
            if let Some((id, at)) = claim {
                decision = if older_than(self.now, at.as_deref(), FIX_RUN_TIMEOUT_SECONDS) {
                    draft_handoff(&format!(
                        "draft round was claimed in comment {id} and never recorded"
                    ))
                } else {
                    step("wait", "draft has an unresolved round claim").followed(None)
                };
            } else if dependencies::unreleased(&comments, &self.config.bot).unwrap_or(true) {
                // Only `holdDependencies` releases the hold by itself.
                decision = if self.config.policy.hold_dependencies {
                    step("wait", "draft has an unreleased dependency hold")
                } else {
                    draft_handoff("draft has an unreleased or unreadable dependency hold")
                };
            } else if !marker.stopped && marker.sha.as_deref().is_some_and(|sha| sha != head) {
                // A round may push its new head before it finishes applying
                // its hand-back. Only a known successful run releases this
                // gate; a dispatch without a run ID needs a person to check.
                let run = marker.run.and_then(|run| {
                    self.get(&format!(
                        "repos/{}/actions/runs/{run}",
                        self.config.dispatch_repo
                    ))
                    .ok()
                });
                match run {
                    None => {
                        decision = draft_handoff(
                            "draft round on the previous head has no readable run; verify it before marking ready",
                        );
                    }
                    Some(run) if run["status"] != "completed" => {
                        decision = step("wait", "draft round pending on the previous head")
                            .follow_run(run_active(&run), None);
                    }
                    Some(run) if run["conclusion"] != "success" => {
                        decision = draft_handoff(UNSUCCESSFUL_DRAFT_ROUND);
                    }
                    Some(_) => {}
                }
            }
        }
        if decision.action == "merge" && !queued {
            if pull["autoMergeRequest"].is_object() {
                decision = step("wait", AUTO_MERGE_QUEUE_REQUIRED);
            } else if queue_only(&self.config.policy, repo) {
                decision = step(
                    "wait",
                    "queueOnlyRepository requires a merge queue on the base",
                );
            }
        }
        // A conflict can wait for an earlier change to land. An approved,
        // clean head must be enqueued now: GitHub owns queue ordering and
        // merge-group revalidation, not a file-overlap guess by this pass.
        let rebase = matches!(decision.action, "fix" | "rebase")
            && (pull["mergeable"] == CONFLICTING
                || checks
                    .failed
                    .iter()
                    .any(|(name, _)| name == recovery::QUEUE_CONFLICT));
        if tries.is_some()
            && (rebase
                || ((self.config.policy.agent_recovery
                    || self.config.policy.cap_for(repo).is_some())
                    && decision.action == "merge"))
            && let Some((blocker, ahead)) = self.ahead(repo, &pull)?
        {
            decision = Decision {
                waiting: blocker.map_or(WaitReason::Followed { since: None }, |blocker| {
                    WaitReason::Queue { blocker }
                }),
                ..step(
                    "wait",
                    format!(
                        "{ahead}{AHEAD_IN_QUEUE}{} after it",
                        if rebase { "rebased" } else { "queued" }
                    ),
                )
            };
        }
        // GitHub refuses to merge it directly (#273), and the branch is its
        // author's to update; the bot's own is updated where it is taken,
        // and with `unstall` so is this one where its head is a branch of
        // the base repository, which the bot can push to (#666).
        let updatable = self.config.policy.unstall && pull["isCrossRepository"] == false;
        if merge_only
            && !updatable
            && decision.action == "merge"
            && !*queued
            && pull["mergeStateStatus"] == BEHIND
        {
            decision = step("skip", format!("behind {base}, left to its author"));
        }
        // Whatever its checks say of the old base, a broken or moved stack
        // comes first: a round started against a merged branch is wasted.
        let mut retarget = None;
        let stack_step = stacked.is_some();
        if !missing_data && let Some((step, onto)) = stacked {
            // A removal the queue step saw is still recorded with a stop.
            decision = Decision {
                queue: decision.queue.take(),
                ..step
            };
            retarget = onto;
        }
        // Read only where the head waits for its review and nothing else,
        // and only from the bot's fork, the one head whose review job verdict
        // counts: a `headOwners` head waits for the operator's.
        let mut review_rerun = None;
        let unreviewed = !ordinary_reviews(self.config, repo)
            && !merge_only
            && retarget.is_none()
            && decision.action == "wait"
            && decision.reason == NO_REVIEW
            && from_fork(&pull, &self.config.bot);
        let review_step = if unreviewed && !self.config.policy.review_pools.is_empty() {
            self.review_dispatch(repo, &pull, &comments)?
        } else if unreviewed && (self.config.policy.reruns || self.config.policy.unstall) {
            self.review_rerun(repo, &pull, &comments)?
                .map(|(step, run)| (step, Some((run, None))))
        } else {
            None
        };
        let review_step_taken = review_step.is_some();
        if let Some((step, run)) = review_step {
            review_rerun = run;
            decision = Decision {
                queue: decision.queue.take(),
                ..step
            };
        }
        // A failure of the review job's own run alone is not the branch's to
        // fix (agent-board#1119): where the head would otherwise wait for its
        // review, that run is re-run once as an unreviewed head's is, not
        // charged a fix round. Not on the head of a round of its own.
        if self.config.policy.review_failure_reruns
            && !review_step_taken
            && self.config.policy.review_pools.is_empty()
            && !ordinary_reviews(self.config, repo)
            && !merge_only
            && !promoted
            && !missing_data
            && !stack_step
            && !queue_stop
            && stale.is_none()
            && answer.is_empty()
            && !recovery::pending(&marker)
            && marker.sha.as_deref() != Some(head)
            && matches!(decision.action, "fix" | "needs-human" | "triage")
            && !checks.failed.is_empty()
            // Branch CI still to report may yet fail and need the round.
            && !checks.still_running()
            && from_fork(&pull, &self.config.bot)
        {
            let passed = Checks {
                every: checks.every,
                ..Checks::default()
            };
            let otherwise = decide(
                self.config,
                &pull,
                &passed,
                &marker,
                (fix_run.as_ref(), review_run.as_ref()),
                &outages,
                self.now,
            );
            if otherwise.action == "wait"
                && otherwise.reason == NO_REVIEW
                && let Some((step, run)) = self.review_failure(repo, &pull, &checks, &comments)?
            {
                review_rerun = run.map(|run| (run, None));
                decision = Decision {
                    queue: decision.queue.take(),
                    ..step
                };
            }
        }
        // Retry CI before charging a fix round or stopping, but never replace
        // a stack operation, an operator answer, or an in-flight round.
        let retry_scope = (self.config.policy.reruns || self.config.policy.check_reruns)
            && !promoted
            && !missing_data
            && !recovery::pending(&marker)
            && !merge_only
            && !stack_step
            && !queue_stop
            && answer.is_empty()
            && !labelled(&pull)
            && is_harness(&pull, self.config);
        let retry_wait = if retry_scope
            && (checks.runner_timeouts.is_empty() || !checks.failed.is_empty())
            && matches!(
                decision.action,
                "fix" | "needs-human" | "triage" | "merge" | "wait"
            ) {
            self.check_retry_wait(repo, head, &comments, &checks)?
        } else {
            None
        };
        let check_reruns = if retry_scope
            && retry_wait.is_none()
            && matches!(decision.action, "fix" | "needs-human" | "triage")
        {
            self.check_reruns(repo, &pull, &checks, &comments)?
        } else {
            CheckPlan::default()
        };
        if let Some(wait) = retry_wait {
            decision = Decision {
                queue: decision.queue.take(),
                ..wait
            };
        }
        let restart_hold = check_reruns
            .held
            .as_ref()
            .map(|(r, why)| format!("review run {} waits: {why}", r.run));
        if !check_reruns.runs.is_empty() {
            decision = Decision {
                queue: decision.queue.take(),
                ..step(
                    CHECK_RERUN,
                    format!(
                        "failed jobs {} at head {head}, so {} before a fix round or stop{}",
                        check_reruns
                            .runs
                            .iter()
                            .flat_map(|(run, retry)| retry
                                .checks
                                .values()
                                .map(move |job| format!("{job} (run {run})")))
                            .collect::<Vec<_>>()
                            .join(", "),
                        if check_reruns
                            .runs
                            .values()
                            .any(|retry| retry.restart.is_some())
                        {
                            "review runs with failed agents restart all jobs, and other runs retry only failed jobs"
                        } else {
                            "their failed jobs run once more"
                        },
                        restart_hold.map_or_else(String::new, |why| format!("; {why}"))
                    ),
                )
            };
        } else if let Some(why) = restart_hold {
            decision = Decision {
                queue: decision.queue.take(),
                ..step("wait", why).followed(None)
            };
        }
        // A check the tip of the base fails too is not the head's to fix
        // (agent-board#1312): where every failed check is one, and nothing
        // else would take a round or a stop, the head waits for its base.
        // After the reruns above: a flaky failure the base's tip shares is
        // still run once more first. Unlike a review failure, also on the head of a round of its own:
        // a round that could not fix the base's failure is not stopped for it.
        if self.config.policy.base_failures
            && is_harness(&pull, self.config)
            && !labelled(&pull)
            && !merge_only
            && !promoted
            && !missing_data
            && !stack_step
            && !queue_stop
            && stale.is_none()
            && answer.is_empty()
            && !recovery::pending(&marker)
            && matches!(decision.action, "fix" | "needs-human" | "triage")
            && !checks.failed.is_empty()
            && !checks.still_running()
            && checks.queue_log.is_none()
        {
            let passed = Checks {
                every: checks.every,
                ..Checks::default()
            };
            let otherwise = decide(
                self.config,
                &pull,
                &passed,
                &marker,
                (fix_run.as_ref(), review_run.as_ref()),
                &outages,
                self.now,
            );
            if !matches!(
                otherwise.action,
                "fix" | "needs-human" | "triage" | "triage-grant" | "rebase"
            ) && let Some(failures) = self.failing_on_base(repo, &pull, &checks.failed)?
            {
                let said: Vec<String> = failures
                    .iter()
                    .map(|(check, at)| format!("{} ({})", plain(check), plain(at)))
                    .collect();
                decision = Decision {
                    queue: decision.queue.take(),
                    ..step(
                        "wait",
                        format!("{}{}", base_failures::PRE_EXISTING, said.join(", ")),
                    )
                    // The poll decides it again each pass; the head needs no one.
                    .followed(None)
                };
            }
        }
        // Recovery can replace an exhausted fix with a fresh decision. Keep
        // its origin until the pass has planned and scoped that next step.
        let fix_exhausted = decision.fix_exhausted;
        // A reported stop is a hold, as a missing-data one: triage would
        // spend another run on what the run already said it could not fix.
        // A stale round on the operator's answer or comments is theirs too.
        let operator_stale = stale_fix_run && (marker.answering || !marker.comments.is_empty());
        if self.config.policy.agent_recovery
            && !missing_data
            && !operator_stale
            && reported.is_none()
            && !queue_stop
            && is_harness(&pull, self.config)
            && !labelled(&pull)
            && !is_held(&pull)
            && review_hold(self.config, &pull).is_none()
        {
            decision = self.recovery_step(repo, &pull, &marker, &comments, decision)?;
        }
        // A ready head merges past older overlapping work, which then rebases
        // onto it; only work that would fight the older PR waits (#1035).
        let conflict_repair =
            pull["mergeable"] == CONFLICTING && matches!(decision.action, "fix" | "rebase");
        let pressure_blocker = if matches!(
            decision.action,
            "fix" | "rebase" | "continue" | "update" | RUN_RERUN
        ) {
            self.pressure_ahead(repo, &pull)?
        } else {
            None
        };
        let pressure_blocker = pressure_blocker.map(|(older, reason)| {
            decision = Decision {
                blocked_by: Some(older),
                ..step("wait", reason)
            };
            older
        });
        // A fix can push its new head before it finishes, and a verdict on
        // that head can come first: another round would push the same branch.
        // A run is timed out past the round's timeout, so an older one is not
        // read: its record may be gone, which would fail the pull request.
        // Expired queue waits keep the same receipt, including if the run
        // starts late and pushes a new head before finishing.
        let retain_live_receipt = expired_recorded_fix
            && matches!(
                decision.action,
                "fix" | "continue" | "rebase" | "triage" | "triage-grant" | "needs-human"
            );
        let check_prior_fix = (self.config.policy.wait_prior_fix
            && matches!(decision.action, "fix" | "continue" | "rebase")
            && !older_than(self.now, marker.at.as_deref(), FIX_RUN_TIMEOUT_SECONDS))
            || retain_live_receipt;
        if retain_live_receipt
            && let Some(run) = fix_run.as_ref().filter(|r| r["status"] != "completed")
        {
            // A stack stop, for example, can replace the decision to wait
            // even on the current head. It must not erase a live receipt.
            decision = step("wait", running_fix_reason(&marker, head)).follow_run(
                run_active(run),
                timestamp(marker.at.as_deref()).max(run_wait_since(run)),
            );
        } else if check_prior_fix
            && let Some((why, active)) = self.prior_fix_running(&marker, head)?
        {
            decision = step("wait", why).follow_run(active, None);
        }
        // Repairs and their triage share the fix scope checks here. The caller
        // independently checks each dispatched kind against its own bounds.
        // A fork PR's hand-over asks the same of its upstream PR
        // ([`publication`]), and a push here is what it must come before.
        // A reported stop replaced a fix round, and is admitted as that round
        // would have been: a head outside the bounds is left, not labelled.
        let round = reported.is_some()
            || matches!(
                decision.action,
                "fix" | "continue" | "rebase" | "answer" | "triage" | "triage-grant" | RUN_RERUN
            );
        let scope = round.then(|| self.round_scope(repo, (owner, name, number), &pull));
        let scope_unread = matches!(scope, Some(RoundScope::Unread(_)));
        let mut left = scope.and_then(RoundScope::refusal);
        let updates = decision.action == "update"
            || (decision.action == "merge" && !queued && pull["mergeStateStatus"] == BEHIND);
        if left.is_none() && (round || updates) {
            left = self.unhanded_publication(repo, number, &pull);
        }
        if left.is_none() && updates {
            left = self.handover_shared_head(repo, number);
        }
        if let Some(why) = &left {
            answer.clear();
            decision = step("skip", format!("{LEFT_TO_OPERATOR}{why}"));
        }
        // Keep the original wait until the optional update is taken.
        let before_stale_update = if self.config.policy.rebase_behind > 0
            && !promoted
            && !review_only
            && !missing_data
            && !stack_step
            && answer.is_empty()
            && retarget.is_none()
            && let Some(wait @ ("promote" | "approve" | "withheld")) =
                operator_wait(self.config, &pull, &decision)
            && (wait == "promote" || self.config.ours(repo))
            && earliest_claim(&comments, &self.config.bot, &claim_from(&marker)).is_none()
            && !fix_run
                .as_ref()
                .is_some_and(|run| run["status"] != "completed")
            && matches!(self.prior_fix_running(&marker, head), Ok(None))
            // A round marked on this head before its run was named may
            // still be dispatching; wait out the same timeout as above.
            && !(marker.run.is_none()
                && !marker.stopped
                && marker.sha.as_deref() == Some(head)
                && timestamp(marker.at.as_deref())
                    .is_some_and(|at| (self.now - at).whole_seconds() <= FIX_RUN_TIMEOUT_SECONDS))
            && let Some(update) = self.stale_for_operator(repo, &pull, &checks, base_required)
        {
            Some(std::mem::replace(&mut decision, update))
        } else {
            None
        };
        if self.config.policy.hold_recurring_blockers
            && (decision.action == "fix"
                || fix_exhausted
                    && match decision.action {
                        "triage" | "triage-grant" => true,
                        "needs-human" => !self.config.policy.agent_recovery,
                        _ => false,
                    })
            && checks.failed.is_empty()
            && pull["mergeable"] == "MERGEABLE"
            && pull["mergeStateStatus"] != "DIRTY"
            && !placeholder_commits(&pull)
            && !queue_repair
            && !promoted
            && self.config.held_in(repo).is_none()
            && let Some(reason) = self.recurring_blocker(repo, &pull, &marker, review_run.as_ref())
        {
            decision = step("wait", reason);
        }
        if decision.action == "update"
            && self
                .updated
                .iter()
                .any(|(r, _)| r.eq_ignore_ascii_case(repo))
        {
            decision = step(
                "wait",
                "another pull request was brought up to date in this repository this pass",
            );
        }
        // With `ownSpaceOnly`, every step that writes outside our own space,
        // a stop included, is the operator's, and with `fixPlans` every one
        // upstream ([`Config::held_in`]). Its `needs-human` wait is the
        // hold, in the pass's own state and inbox, decided again each pass.
        // But on the bot's own pull request, its runs, their markers and its
        // edits of what it authored are its own to make ([`AUTHORED_STEPS`]).
        let writes = step_kind(decision.action).is_some() || !answer.is_empty();
        let action = match answer.is_empty() {
            true => decision.action,
            false => "answer",
        };
        let authored = self.config.authored(text(&pull, "/author/login"))
            && (!writes || AUTHORED_STEPS.contains(&action));
        let held = (self.config.held_in(repo)).filter(|_| writes || retarget.is_some());
        match held {
            Some(_) if authored => {
                self.authored.insert((repo.to_ascii_lowercase(), number));
            }
            Some(why) => {
                answer.clear();
                retarget = None;
                decision = step(
                    "skip",
                    format!(
                        "{LEFT_TO_OPERATOR}{repo} {why} ({}: {})",
                        decision.action, decision.reason
                    ),
                );
            }
            None => {}
        }
        let refreshable_followup = !merge_only
            && !promoted
            && !missing_data
            && !stack_step
            && !queue_repair
            && reported.is_none()
            && stale.is_none()
            && retarget.is_none()
            && answer.is_empty()
            // A fix prompted by red CI still includes the stale findings.
            && review_refresh::conflicts(decision.action)
            && review_refresh::verdict(self.config, repo, &pull, self.now).is_some();
        if refreshable_followup
            && let Some(refresh) =
                self.refresh_review(repo, &mut pull, &comments, review_run.as_ref())?
        {
            decision = refresh;
        }
        let head = text(&pull, "/headRefOid");
        // Read only for a diagnostic round that starts, or the stop after
        // one, and only where the step is taken. A read that fails is said
        // in its place, so that it cannot hold the round or the stop.
        let fix_rounds = self.config.policy.fix_rounds();
        if review_only && (decision.action != "fix" || decision.round > Some(fix_rounds)) {
            return Err(PrioritySkip("no ordinary fix round eligible").into());
        }
        let mut expired_queue_wait = false;
        if expired_recorded_fix
            && decision.action == "wait"
            && decision.reason == running_fix_reason(&marker, head)
            && let (Some(id), Some(run)) = (marker.run, fix_run.as_ref())
            && match jobless {
                Some(jobless) => jobless,
                None => self.queued_fix_without_jobs(id, run)?,
            }
        {
            // Report the already-charged round without a resettable stop or a
            // stalled-head diagnosis receipt. The original run still owns it.
            // Leave the action as a wait so the poll's cadence stays the same.
            expired_queue_wait = true;
            let dispatch = &self.config.dispatch_repo;
            decision.waiting = WaitReason::Person;
            decision.reason = format!(
                "{} remains charged ({} of {fix_rounds} fix rounds used): https://github.com/{dispatch}/actions/runs/{id} is still queued without jobs past the fix timeout; no replacement while it can still start",
                marker.round_name(),
                marker.ordinary_rounds()
            );
        }
        let diagnostic = match decision.action {
            "fix" => decision.round > Some(fix_rounds),
            "needs-human" => marker.diagnosed && !marker.stopped,
            _ => false,
        };
        if self.apply.is_some() && diagnostic {
            checks.diagnosis = self.diagnose(repo, &checks).unwrap_or_else(|error| {
                Some(format!("Its failing job could not be read ({error})."))
            });
        }
        // A capped pass checks the step before its first write, and counts
        // it once it wrote, or once a preview plans it.
        let kind = match (answer.is_empty(), &retarget) {
            (false, _) => Some(Kind::Dispatch),
            (true, Some(_)) => Some(Kind::Write),
            (true, None) => step_kind(decision.action),
        };
        // With `reviewPools` a review start or rerun is a dispatch, taken
        // once every pull request is decided, in Priority order.
        let deferred = answer.is_empty()
            && retarget.is_none()
            && !self.config.policy.review_pools.is_empty()
            && matches!(decision.action, REVIEW | REVIEW_RERUN);
        let caps = self.caps.zip(kind).filter(|_| !deferred);
        if review_only && caps.is_some_and(|(caps, kind)| caps.full(kind)) {
            return Err(PrioritySkip("dispatch capped").into());
        }
        let held = caps.and_then(|(caps, kind)| caps.check(kind));
        let (capped, before) = (held.is_some(), self.writes);
        let supervisor_empty_fix = self.config.policy.supervisor_holds
            && self.config.held_in(repo).is_none()
            && decision.action == "needs-human"
            && decision.infrastructure == Some(crate::stop::Cause::EmptyFix);
        // With `stopReasons`, a stop because a completed run of the marker's
        // left the head unchanged quotes that run's reason, whoever directed
        // the round: an operator's too, which has no infrastructure cause.
        // A stop for another cause, such as a broken stack, keeps its own.
        // With `runReports`, the stop it made quotes the reason it read.
        let quoted_stop = (self.config.policy.stop_reasons || reported.is_some())
            && self.config.held_in(repo).is_none()
            && answer.is_empty()
            && retarget.is_none()
            && decision.action == "needs-human"
            && decision.empty_run
            && !marker.stopped;
        // A step that replaced the stale one, such as the fix bounds' skip,
        // takes none of its writes.
        let stale = stale.filter(|_| matches!(decision.action, "fix" | "close"));
        let deferred_run = review_rerun.clone().filter(|_| deferred);
        self.rest.start_kind(decision.action);
        if let Some(apply) = &self.apply {
            apply.dispatcher.start_kind(decision.action);
        }
        let writing = self.apply.is_some() && kind.is_some() && !capped && !deferred;
        // Best effort, before the hold read and the stop's one post: an
        // evidence read that fails cannot keep the stop from being made, and
        // the poll never rewrites a stop the supervisor may have linked.
        self.empty_fix_message = None;
        let mut evidence_error = None;
        if writing
            && (supervisor_empty_fix || quoted_stop)
            && marker.sha.as_deref() == Some(head)
            && let (Some(id), Some(run)) = (marker.run, &fix_run)
        {
            let read = match reported {
                Some(message) => Ok(Some(message)),
                None => self.empty_fix_reasons(&marker, id, run),
            };
            match read {
                Ok(message) => self.empty_fix_message = message,
                Err(error) => evidence_error = Some(error),
            }
        }
        // The hold is read again just before the step's first write: one put
        // on since the read above stops it too. A quoted reason is the head's,
        // and so is a stop whose reason could not be read.
        let stale_review = decision.infrastructure == Some(crate::stop::Cause::StaleReview);
        let revalidate_stop = supervisor_empty_fix || quoted_stop || stale_review;
        let mut receipt_reread = !writing;
        let stale_update = before_stale_update.is_some() && decision.action == "update";
        // Admit an optional update once, in preview as well as apply. In
        // apply, leave the fresh pull read until after dependency admission.
        let update_hold = if stale_update && !capped {
            // Unlike an approved update, this must pass the round's branch
            // admission: fix bounds, owner branches, unfollowed and
            // handed-over PRs sharing the head.
            match self
                .round_scope(repo, (owner, name, number), &pull)
                .refusal()
            {
                Some(why) => Ok(Some(why)),
                None => self.dependency_work_hold(repo, &pull),
            }
        } else {
            Ok(None)
        };
        let hold = if !matches!(update_hold, Ok(None)) {
            update_hold
        } else if writing && decision.action == "ready" {
            // GitHub has no compare-and-set for readiness. Revalidate the
            // identity, draft evidence and holds after dependency admission.
            (|| {
                if let Some(why) = self.dependency_work_hold(repo, &pull)? {
                    return Ok(Some(why));
                }
                let mut p = self.read_pull(owner, name, number)?;
                let comments = self.pull_comments(repo, number, &p)?;
                if dependencies::unreleased(&comments, &self.config.bot)? {
                    return Ok(Some("draft has an unreleased dependency hold".into()));
                }
                if find_marker(&comments, &self.config.bot) != marker {
                    return Ok(Some("draft round marker changed".into()));
                }
                // A round's claim precedes its marker: one already posted may
                // start a continuation of the checkpoint this read no longer sees.
                if earliest_claim(&comments, &self.config.bot, &claim_from(&marker)).is_some() {
                    return Ok(Some("draft has an unresolved round claim".into()));
                }
                // A paginated comment read may have taken several requests.
                // Check the draft again, using its updated time to bind it to
                // the preceding snapshot and comment read.
                if p.pointer("/comments/pageInfo/hasPreviousPage") != Some(&Value::Bool(false)) {
                    let fresh = self.read_pull(owner, name, number)?;
                    if !p["updatedAt"].is_string()
                        || fresh["updatedAt"] != p["updatedAt"]
                        || fresh["comments"] != p["comments"]
                    {
                        return Ok(Some("draft changed during the comment read".into()));
                    }
                    p = fresh;
                }
                if !first_party_draft(self.config, &p)
                    || !text(&p, "/baseRepository/nameWithOwner").eq_ignore_ascii_case(repo)
                    || p["number"] != number
                    || !p["id"].is_string()
                    || p["id"] != pull["id"]
                    || p["state"] != "OPEN"
                    || p["headRefOid"] != head
                    || p["title"] != pull["title"]
                    || p["body"] != pull["body"]
                    || p["baseRefName"] != pull["baseRefName"]
                    || draft_readiness_hold(&p).is_some()
                    || !matches!(checkpoint(&p), Ok(None))
                {
                    return Ok(Some(
                        "draft changed, acquired a hold or could not be read whole".into(),
                    ));
                }
                if let Some(hold) = review_hold(self.config, &p) {
                    return Ok(Some(hold.reason(&p, &marker)));
                }
                Ok(self.stack_admission(&pull, &p))
            })()
        } else if writing {
            self.read_pull(owner, name, number).and_then(|mut p| {
                if stale_update {
                    if text(&p, "/commits/nodes/0/commit/oid") != head {
                        return Ok(Some("update checks are not for the current head".into()));
                    }
                    let first_page = p["commits"].clone();
                    let paginated = truncated(&p).contains(&"checks");
                    if paginated {
                        self.more_checks(owner, name, number, &mut p)?;
                    }
                    let fresh = self.head_checks(&p, base_required, false);
                    if !truncated(&p).is_empty()
                        || !fresh.pending.is_empty()
                        || !fresh.failed.is_empty()
                    {
                        return Ok(Some("update checks changed or are incomplete".into()));
                    }
                    if paginated {
                        // Auto-merge and holds may change during check paging.
                        p = self.read_pull(owner, name, number)?;
                        if p["commits"] != first_page {
                            return Ok(Some("update checks changed during pagination".into()));
                        }
                        if truncated(&p).into_iter().any(|part| part != "checks") {
                            return Ok(Some("pull request is incomplete before the update".into()));
                        }
                    }
                }
                receipt_reread = p["state"] == "OPEN"
                    && p["headRefOid"] == head
                    && p["baseRepository"]["isPrivate"] == false
                    && stall_labels_clear(&p);
                if let Some(review) = &priority_review {
                    self.review_turn_candidate(repo, number, &p)?;
                    if p["headRefOid"] != head || p["baseRefName"] != base {
                        return Err(PrioritySkip("PR head or base changed before the fix").into());
                    }
                    let run = self.pull_review_run(repo, &p)?;
                    if self.review_turn_verdict(&p, run.as_ref())? != review {
                        return Err(PrioritySkip("formal review changed before the fix").into());
                    }
                }
                if is_held(&p) {
                    return Ok(Some(format!("labelled {HOLD_LABEL}")));
                }
                if let Some(why) = self.stack_admission(&pull, &p) {
                    return Ok(Some(why));
                }
                if revalidate_stop
                    && (p["state"] != "OPEN"
                        || p["headRefOid"] != head
                        || labelled(&p)
                        || p.pointer("/labels/pageInfo/hasNextPage") != Some(&Value::Bool(false)))
                {
                    return Ok(Some(
                        "pull request closed, changed head, acquired a hold or has unread labels"
                            .into(),
                    ));
                }
                if stale_review
                    && (p["baseRefName"] != base
                        || base_changed(&p) != base_changed(&pull)
                        || p["reviews"] != pull["reviews"])
                {
                    return Ok(Some(
                        "base or review evidence changed before the stop".into(),
                    ));
                }
                if let Some(hold) = review_hold(self.config, &p) {
                    return Ok(Some(hold.reason(&p, &marker)));
                }
                if refreshable_followup
                    && p["comments"] != pull["comments"]
                    && p["headRefOid"] == head
                    && !review_refresh::requested(&comments, &self.config.bot, head)
                    && review_refresh::verdict(self.config, repo, &p, self.now).is_some()
                {
                    let fresh = self.pull_comments(repo, number, &p)?;
                    if review_refresh::current_request(self.config, repo, &p, &fresh, self.now)
                        .is_some()
                    {
                        return Ok(Some("a fresh review was requested during this pass".into()));
                    }
                }
                if stale_update
                    && (p["state"] != "OPEN"
                        || p["id"] != pull["id"]
                        || p["headRefOid"] != head
                        || p["baseRefName"] != base
                        || p["isDraft"] != pull["isDraft"]
                        || p["mergeable"] != "MERGEABLE"
                        || p.get("autoMergeRequest") != Some(&Value::Null)
                        || !p["mergeQueueEntry"].is_null()
                        || labelled(&p))
                {
                    return Ok(Some("pull request changed before the update".into()));
                }
                if stale_update && self.config.policy.hold_dependencies {
                    // Admission already read the full history. Check the
                    // latest window for a hold posted since that read.
                    let comments = p["comments"]["nodes"]
                        .as_array()
                        .context("missing comments before the update")?
                        .iter()
                        .map(rest_comment)
                        .collect::<Result<Vec<_>>>()?;
                    if dependencies::unreleased(&comments, &self.config.bot)? {
                        return Ok(Some("unreleased dependency hold before the update".into()));
                    }
                }
                if stale_update && p["comments"] != pull["comments"] {
                    // A fix can claim a round before it records its marker.
                    return Ok(Some(
                        "pull request comments changed before the update".into(),
                    ));
                }
                if decision.action == "merge" && pull["autoMergeRequest"].is_object() {
                    // Same head alone would miss a withdrawn approval or
                    // auto-merge request, a retarget, or a new queue entry.
                    if !recoverable_auto_merge(self.config, &p)
                        || p["mergeable"] != "MERGEABLE"
                        || p["number"] != number
                        || base_changed(&p) != base_changed(&pull)
                        || [
                            "id",
                            "headRefOid",
                            "baseRefName",
                            "baseRefOid",
                            "baseRepository",
                            "autoMergeRequest",
                            "author",
                            "reviews",
                            "title",
                            "body",
                            "labels",
                            "closingIssuesReferences",
                        ]
                        .into_iter()
                        .any(|field| p[field] != pull[field])
                    {
                        return Ok(Some("auto-merge admission evidence changed".into()));
                    }
                    self.more_checks(owner, name, number, &mut p)?;
                    let fresh = self.head_checks(&p, base_required, true);
                    if !truncated(&p).is_empty()
                        || !fresh.failed.is_empty()
                        || !fresh.pending.is_empty()
                    {
                        return Ok(Some("auto-merge checks changed or are incomplete".into()));
                    }
                }
                if decision.action == "continue"
                    && self.config.policy.agent_recovery
                    && !marker.stopped
                    && recovery::capped_checkpoint(self.config, &p, &marker)
                {
                    return Ok(Some("draft is at its checkpoint continuation cap".into()));
                }
                // A failing or overdue check can recover without a push.
                // Don't claim a round or stop on evidence the fresh read no
                // longer supports; let the next pass decide from scratch.
                if let Some(failed) = &head_failures
                    && matches!(
                        decision.action,
                        "fix" | "needs-human" | "triage" | CHECK_RERUN
                    )
                {
                    if p["state"] != "OPEN"
                        || p["headRefOid"] != head
                        || p["baseRefName"] != base
                        || p.pointer("/commits/nodes/0/commit/oid")
                            .and_then(Value::as_str)
                            != Some(head)
                        || labelled(&p)
                        || p["mergeQueueEntry"] != pull["mergeQueueEntry"]
                        || p["autoMergeRequest"] != pull["autoMergeRequest"]
                    {
                        return Ok(Some(
                            "pull request changed before the CI decision could be taken".into(),
                        ));
                    }
                    self.more_checks(owner, name, number, &mut p)?;
                    let mut fresh = self.head_checks(&p, base_required, *queued).failed;
                    fresh.sort_unstable();
                    if !truncated(&p).is_empty() || fresh != *failed {
                        return Ok(Some("CI evidence changed or is incomplete".into()));
                    }
                }
                Ok(None)
            })
        } else {
            Ok(None)
        };
        let no_late_hold = matches!(&hold, Ok(None));
        let dispatched_before = self.dispatched;
        let done = match (&self.apply, &retarget, &stale) {
            _ if capped || deferred => Ok(held),
            _ if stale_update => {
                // A refused or unread admission must not hide the wait.
                match hold {
                    Ok(None) if self.apply.is_some() => self
                        .update_branch(repo, &pull, "not rebased: ")
                        .map(Some)
                        .or_else(|error| Ok(Some(format!("not rebased: {error:#}")))),
                    Ok(None) => Ok(None),
                    Ok(Some(why)) => Ok(Some(format!("not rebased: {why}"))),
                    Err(_) => Ok(Some("not rebased: admission could not be read".into())),
                }
            }
            _ if !matches!(hold, Ok(None)) => {
                hold.map(|reason| reason.map(|reason| format!("not taken: {reason}")))
            }
            (Some(_), _, _) if !answer.is_empty() => self
                .answer_round(repo, &pull, (&marker, &comments), (&answer, &labelled_by))
                .map(Some),
            (Some(_), _, Some(stale)) if decision.action == "close" => self
                .close(repo, &pull, (&marker, &decision.reason), &stale.labelled)
                .map(Some),
            (Some(_), _, Some(stale)) => {
                let on = format!(
                    "on a stop no one acted on for {} days",
                    self.config.policy.stale_days
                );
                self.stop_round(
                    repo,
                    &pull,
                    (&marker, &comments),
                    (Vec::new(), &stale.brief, &on),
                    &stale.labelled,
                )
                .map(Some)
            }
            // The bot's own pull request, so its token may edit it. The head is
            // unchanged, so its approval stands, and the next pass reads how it
            // fares against the new base.
            (Some(_), Some(onto), _) => {
                let rest = self.rest;
                self.send(
                    rest,
                    "PATCH",
                    &format!("repos/{repo}/pulls/{number}"),
                    json!({"base": onto}),
                    0,
                )
                .map(|_| Some(format!("retargeted to {onto}")))
            }
            // The review job runs in the pull request's repository, and the
            // round's run in the caller's, as each was started. Without
            // `reviewPools`, a review rerun is a write step on the fix pools.
            (Some(apply), None, _) if decision.action == REVIEW_RERUN => {
                let (rest, pools) = (self.rest, apply.pools.clone());
                let (run, pool) = review_rerun.context("a review rerun without its run")?;
                self.rerun(rest, (repo, run), pool, &pools, RerunJobs::All)
                    .map(Some)
            }
            (Some(_), None, _) if decision.action == REVIEW => {
                bail!("a review start without reviewPools")
            }
            (Some(_), None, _) if decision.action == CHECK_RERUN => self
                .rerun_checks(repo, &pull, &marker, &comments, &check_reruns)
                .map(Some),
            (None, None, _) if decision.action == CHECK_RERUN => {
                for pool in check_reruns.runs.values().filter_map(|r| r.pool.as_deref()) {
                    self.rest.preview_pool_start(pool);
                }
                Ok(None)
            }
            (_, None, _)
                if decision.action == RUN_RERUN
                    && (self.apply.is_some() || self.config.policy.pull.is_some()) =>
            {
                let (dispatcher, fix) = match &self.apply {
                    Some(apply) => (apply.dispatcher, apply.pools.clone()),
                    None => (
                        self.rest,
                        self.config
                            .policy
                            .preview_fix_pools
                            .clone()
                            .unwrap_or_default(),
                    ),
                };
                let run = marker.run.context("a run rerun without its run")?;
                let caller = self.config.dispatch_repo.clone();
                let pool = marker.pool.clone().filter(|p| !p.is_empty());
                if let Err(why) = self.admits() {
                    Ok(Some(format!("not re-run: {why}")))
                } else {
                    // Only failed jobs: a full rerun evaluates policy again
                    // and could pin a newer head than this run's instructions
                    // were written for. Full reruns wait for the run to carry
                    // its head (cgwalters-forge/tracker#2191).
                    let done =
                        self.rerun(dispatcher, (&caller, run), pool, &fix, RerunJobs::Failed)?;
                    if done == RE_RUN {
                        self.dispatched += 1;
                        self.repair_started(repo, number, Some(head_branch(&pull)));
                    }
                    Ok(Some(done))
                }
            }
            (Some(_), None, _) => self.take(
                repo,
                &pull,
                &checks,
                (&marker, &comments),
                &decision,
                review_run.as_ref(),
            ),
            (None, None, None) if decision.action == "triage" => self
                .start_triage(repo, &pull, (&marker, &comments), &decision.reason)
                .map(Some),
            (None, None, None)
                if self.config.policy.preview_fix_pools.is_some()
                    && matches!(decision.action, "fix" | "continue" | "rebase") =>
            {
                self.start_fix(
                    repo,
                    &pull,
                    &checks,
                    (&marker, &comments),
                    decision.round.unwrap_or(1),
                    decision.action,
                    review_run.as_ref(),
                )
                .map(Some)
            }
            (None, _, _) => Ok(None),
        };
        // A declined optional update is neither a preview write nor an
        // applied one, and does not consume a write slot in the preview.
        let declined_stale_update = before_stale_update.is_some()
            && (!stale_update
                || done.as_ref().is_ok_and(|result| {
                    result.as_ref().is_some_and(|text| text.starts_with("not "))
                }));
        let selection_refused = self.config.policy.pull.is_some()
            && done
                .as_ref()
                .ok()
                .and_then(Option::as_ref)
                .is_some_and(|d| d.starts_with("not "));
        if review_only
            && self.writes == before
            && done
                .as_ref()
                .is_ok_and(|done| done.as_ref().is_some_and(|d| d.starts_with("not ")))
        {
            return Err(PrioritySkip("fix was not started").into());
        }
        // A sent update can fail without telling us whether it landed.
        // Count the attempt even when we keep the operator's wait.
        let count = if self.apply.is_some() {
            self.writes > before && (stale_update || !selection_refused)
        } else {
            !selection_refused && !declined_stale_update
        };
        if let Some((caps, kind)) = caps
            && !capped
            && count
        {
            caps.count(kind);
        }
        let done = done?;
        // Taken, or in a preview to be taken: not held, nor turned down.
        let ran = !capped
            && !selection_refused
            && !declined_stale_update
            && match (&self.apply, &done) {
                (None, _) => true,
                (Some(_), Some(done)) => !done.starts_with("not "),
                (Some(_), None) => false,
            };
        if let Some(wait) = before_stale_update {
            if ran {
                decision.queue = wait.queue;
            } else {
                decision = wait;
            }
        }
        if observe_overlap
            // Keep a typed dependency hold from the fresh work admission,
            // rather than inferring eligibility from the rendered result.
            && !self.pressure.recovery.get(&repo.to_ascii_lowercase()).is_some_and(|seen| {
                matches!(seen.get(&number), Some(overlap_recovery::Observation::DependencyHold(_)))
            })
        {
            let repair = conflict_repair
                && (pressure_blocker.is_some() || matches!(decision.action, "fix" | "rebase"))
                && !stack_step
                && self.writes == before
                && self.dispatched == dispatched_before
                && no_late_hold
                && answer.is_empty()
                && !marker.stopped
                // A claim can predate its run marker. Check the same evidence
                // the repair uses rather than guessing from its report string.
                && earliest_claim(&comments, &self.config.bot, &claim_from(&marker)).is_none()
                && !recovery::pending(&marker)
                && fix_run.as_ref().is_none_or(|r| r["status"] == "completed")
                && review_run
                    .as_ref()
                    .is_none_or(|r| r["status"] == "completed");
            let observation = if conflict_repair && scope_unread {
                overlap_recovery::Observation::Unread
            } else {
                overlap_recovery::observe(
                    repo,
                    &pull,
                    self.config,
                    review_run.as_ref(),
                    repair,
                    pressure_blocker,
                )
            };
            // The ordinary decision remains a cap wait. An observation also
            // needs the scope evidence that taking the repair would require,
            // which costs reads. Defer them until all ordinary forge work
            // has finished, not just the PR walk in a hosted pass.
            if pressure_blocker.is_some()
                && matches!(observation, overlap_recovery::Observation::Candidate(_))
            {
                self.pressure.scope_checks.push((
                    repo.into(),
                    (owner.into(), name.into(), number),
                    pull.clone(),
                ));
            }
            self.observe_overlap(repo, number, observation);
        }
        self.empty_fix_message = None;
        let mut done = done.map(|d| format!(" -> {d}")).unwrap_or_default();
        if let Some(error) = evidence_error.filter(|_| ran) {
            done.push_str(&format!("; run reason not added: {error:#}"));
        }
        if let Some(error) = report_error {
            done.push_str(&format!(
                "; run report not read, so the round counts: {error:#}"
            ));
        }
        // Give a log consumer an exact head and run to investigate without
        // parsing stop prose. This neither reads evidence nor reserves work.
        let reports = self.caps.map_or(self.stalled_heads_reported, |caps| {
            caps.stalled_head_reports.get()
        });
        let report_limit = self.config.policy.stalled_head_reports;
        let receipt = if reports < report_limit.min(STALLED_HEAD_REPORT_LIMIT)
            && ran
            && decision.action == "needs-human"
            && decision.fix_limit
            && receipt_reread
            && stall_labels_clear(&pull)
            && pull["baseRepository"]["isPrivate"] == false
            && !merge_only
            && self.config.policy.pull.is_none()
            && self.config.ours(repo)
            && self.config.held_in(repo).is_none()
            && is_harness(&pull, self.config)
            && answer.is_empty()
            && retarget.is_none()
            && stale.is_none()
        {
            if let Some(caps) = self.caps {
                caps.stalled_head_reports.set(reports + 1);
            } else {
                self.stalled_heads_reported += 1;
            }
            let failed: Vec<_> = (checks.failed.iter())
                .map(|(name, url)| json!({"name": name, "untrusted_reported_url": url}))
                .collect();
            Some(json!({
                "kind": "fix-round-limit", "repository": repo, "pull": number,
                "mode": if self.apply.is_some() { "apply" } else { "preview" },
                "head": head, "rounds_used": marker.ordinary_rounds(),
                "round_limit": fix_rounds, "diagnosed": marker.diagnosed,
                "recorded_run": marker.run, "failed_checks": failed,
                "linked_issue": linked_issue(&pull, repo),
            }))
        } else {
            None
        };
        // As in `stop`, which labels nothing where the operator takes it.
        let supervisor = self.config.policy.supervisor_holds
            && decision.action == "needs-human"
            && decision.infrastructure.is_some()
            && self.config.held_in(repo).is_none();
        let (action, reason) = (
            if supervisor {
                crate::stop::SUPERVISOR_LABEL
            } else {
                decision.action
            },
            &decision.reason,
        );
        // Report only: nothing above or below reads it. It goes before `done`
        // so that a started run's ` -> URL` still ends the line.
        let note = (self.config.policy.fix_recommendations
            && !merge_only
            && text(&pull, "/author/login") == self.config.bot)
            .then(|| {
                recommendations::report(self.config, &pull, &comments, &marker, fix_run.as_ref())
            })
            .flatten()
            .map(|note| format!(" [{note}]"))
            .unwrap_or_default();
        let review_note = (action == "wait" && reason.starts_with(NO_REVIEW))
            .then(|| uncounted_head_review(&pull, review_run.as_ref(), self.config))
            .flatten()
            .map(|why| format!(" [head review not counted: {why}]"))
            .unwrap_or_default();
        let done = format!("{review_note}{note}{done}");
        // A rerun's line leads with it, `review rerun OWNER/REPO#N …`.
        let line = if action == "merge" && reason.starts_with("approved by the operator at ") {
            format!("merge {repo}#{number}: {reason}{done}")
        } else if matches!(action, REVIEW | REVIEW_RERUN | RUN_RERUN | CHECK_RERUN) {
            format!("{action} {repo}#{number} {}: {reason}{done}", short(head))
        } else {
            format!("{repo}#{number} {} {action}: {reason}{done}", short(head))
        };
        // Publication only: a controller PR still cannot merge on a job's
        // approval. Its operator decision must not disappear behind a skip.
        // Read display provenance only after deciding that this PR otherwise
        // takes no step. A missing historical job cannot block an operator-
        // authorized merge or another independently authorized operation.
        let display_run_id = (decision.action == "skip"
            && decision.reason.starts_with(NO_REVIEW)
            && self.config.review_workflow.is_some())
        .then(|| job_verdict(&pull))
        .flatten()
        .filter(|(verdict, _)| *verdict == Review::Approved)
        .and_then(|(_, review)| cited_run(text(review, "/body")))
        .filter(|(base, _)| *base == repo)
        .map(|(_, run)| run);
        let display_run = match display_run_id {
            Some(run) => Some(
                self.get_url(
                    &format!("{API_ROOT}repos/{repo}/actions/runs/{run}"),
                    slim_run,
                    false,
                )?
                .0,
            ),
            None => None,
        };
        let approval_only = decision.action == "skip"
            && decision.reason.starts_with(NO_REVIEW)
            && approval_only(
                &pull,
                &classify_all_checks(&pull, base_required),
                review_run.as_ref().or(display_run.as_ref()),
                self.config,
            );
        let wait = operator_wait(self.config, &pull, &decision)
            .or_else(|| {
                // So too a review run never started ([`Pass::queued_review`]).
                let queued_review = decision.action == "wait"
                    && decision.reason.ends_with(REVIEW_QUEUED_WITHOUT_JOBS);
                (expired_queue_wait || queued_review).then_some("needs-human")
            })
            .or_else(|| approval_only.then_some("approve"))
            .map(|kind| Wait {
                review_bucket: None,
                approval: (kind == "approve").then(|| {
                    let run = review_run.as_ref().or(display_run.as_ref());
                    approval::evidence(&pull, base_required, run, self.config)
                }),
                repository: repo.to_owned(),
                number,
                head: head.to_owned(),
                kind: if supervisor {
                    crate::stop::SUPERVISOR_LABEL
                } else {
                    kind
                },
                reason: if approval_only {
                    "The review agent approved and checks are green; approve this head?".into()
                } else {
                    needs_you_reason(&pull, &decision.reason)
                },
            });
        if self.apply.is_none() && ran && decision.action == "merge" {
            self.preview_merges += 1;
        }
        if ran && decision.action == "merge" {
            self.pressure.landed.insert(repo.to_ascii_lowercase());
        }
        if self.apply.is_none() && ran && decision.action == "update" {
            self.updated.insert((repo.to_owned(), base.to_owned()));
        }
        let stepped = (text(&pull, "/author/login") == self.config.bot).then(|| Stepped {
            repository: repo.to_owned(),
            number,
            head: head.to_owned(),
            action,
            reason: decision.reason.clone(),
            ran,
            moved_at: moved_at(&pull),
            waiting: decision.waiting,
            blocked_by: decision.blocked_by.map(|older| format!("{repo}#{older}")),
        });
        if self.config.policy.maintainer_report.is_some() {
            self.report_pulls.insert(
                (repo.to_owned(), number),
                report::Pull::observed(repo, number, &pull, &decision, ran),
            );
        }
        if deferred {
            // A pull request inherits the best rank of the board issues it
            // closes; one that closes none on the board goes last.
            let rank = nodes(&pull, "/closingIssuesReferences/nodes")
                .iter()
                .filter_map(|issue| {
                    let at = text(issue, "/repository/nameWithOwner");
                    let key = format!("{at}#{}", issue["number"].as_u64()?);
                    (self.config.policy.review_ranks)
                        .get(&key.to_ascii_lowercase())
                        .copied()
                })
                .min()
                .unwrap_or(usize::MAX);
            self.deferring = Some(Deferred {
                rank,
                repo: repo.to_owned(),
                number,
                pull: pull.clone(),
                marker: marker.clone(),
                comments: comments.clone(),
                action: decision.action,
                run: deferred_run,
                line: line.clone(),
                at: (0, None),
            });
        }
        observations.stalled_head = receipt;
        observations.queue = match (action, decision.waiting) {
            ("wait", WaitReason::Queue { blocker }) => Some(QueueObservation::Waiting(blocker)),
            ("merge", _) if !ran => Some(QueueObservation::HeldMerge),
            _ => None,
        };
        // Where a base move can change the step: a wait behind a merge-queue
        // entry, and under actionFirst an auto-merge skip, which a behind or
        // conflicting base refreshes, only in our own space.
        let auto_merge = !pull["autoMergeRequest"].is_null()
            && pull["mergeQueueEntry"].is_null()
            && self
                .config
                .ours(text(&pull, "/baseRepository/nameWithOwner"));
        observations.base = match (action, decision.waiting) {
            ("wait", WaitReason::Queue { .. }) => true,
            ("skip", WaitReason::Followed { .. }) => auto_merge && self.config.policy.action_first,
            _ => false,
        }
        .then(|| BaseObservation {
            base: base.clone(),
            oid: text(&pull, "/baseRefOid").to_owned(),
        });
        Ok((
            line,
            text(&pull, "/author/login") == self.config.bot
                && left.is_none()
                && (in_flight(&pull, self.config, decision.action)
                    || stale.is_some() && decision.action == "fix"),
            wait,
            stepped,
        ))
    }

    #[cfg(test)]
    pub(super) fn follow(&mut self, repo: &str, outcome: &mut Outcome) -> Result<()> {
        self.follow_turn(repo, Turn::All, outcome)
    }

    /// The pull requests of `repo` that `turn` takes, each decided.
    pub(super) fn follow_turn(
        &mut self,
        repo: &str,
        turn: Turn,
        outcome: &mut Outcome,
    ) -> Result<()> {
        // The envelope is the bound, not the loop that walks it: a step in a
        // repository outside it is refused here, before anything is read.
        ensure!(
            self.envelope.as_ref().is_none_or(|e| e.admits(repo)),
            "{repo} is outside this pass's envelope"
        );
        let first = match turn {
            Turn::From(n) | Turn::Only(n) => Some(n),
            Turn::All | Turn::Before(_) => None,
        };
        if !self.share_allows(repo, first) {
            return Ok(());
        }
        let capped = self.config.policy.cap_for(repo).is_some();
        let open = if capped {
            self.pressure_open(repo)?
        } else {
            self.paged(
                &format!("repos/{repo}/pulls?state=open&per_page=100"),
                false,
            )?
        };
        if capped {
            let count = crate::pass::pressure::census(&open, &self.config.bot)?;
            outcome
                .open_pr_counts
                .insert(repo.to_ascii_lowercase(), count);
        }
        let open: Vec<Value> = (open.into_iter())
            .filter(|p| p["number"].as_u64().is_some_and(|n| turn.takes(n)))
            .collect();
        if let Turn::Only(number) = turn {
            ensure!(
                open.len() == 1,
                "{repo}#{number} is not a known open pull request (unknown, closed, or an issue)"
            );
        }
        self.follow_open(repo, open, outcome)
    }

    /// Under pressure, an older open bot PR owns shared paths until it lands,
    /// and the wait's reason. Number order is creation order within a GitHub
    /// repository. Reading all older heads also preserves this order across
    /// the poll's resume cursor. With `pr.landableFirst`, only one that can
    /// land soon ([`Pass::landing`]) holds: the oldest approved one, else the
    /// oldest within a round of approval; registry files are no overlap.
    pub(super) fn pressure_ahead(
        &mut self,
        repo: &str,
        pull: &Value,
    ) -> Result<Option<(u64, String)>> {
        if !self.config.policy.landable_first {
            return Ok(self.pressure_older(repo, pull)?.map(|older| {
                (
                    older,
                    format!("open-pr-cap: land {repo}#{older} first; overlapping paths"),
                )
            }));
        }
        let mut held = None;
        let mut passed = Vec::new();
        let mut at = 0;
        while let Some((older, truncated, next)) = self.pressure_older_from(repo, pull, at)? {
            // Older work past the scan's bound holds, as without the option.
            if truncated {
                held.get_or_insert((older, Landing::Unread));
                break;
            }
            match self.landing(repo, older) {
                Landing::Not(why) => passed.push(format!("#{older} ({why})")),
                Landing::Approved => {
                    held = Some((older, Landing::Approved));
                    break;
                }
                landing => {
                    held.get_or_insert((older, landing));
                }
            }
            at = next;
        }
        Ok(held.map(|(older, landing)| {
            let mut reason = format!(
                "open-pr-cap: land {repo}#{older} first ({}); overlapping paths",
                landing.why()
            );
            if !passed.is_empty() {
                reason += &format!("; passed over {}", passed.join(", "));
            }
            (older, reason)
        }))
    }

    /// With `pr.landableFirst`, how close older bot PR `number` is to landing,
    /// from one whole read of it: a draft, a conflict with its base, a stop or
    /// a second fix round without approval at its head keeps it from landing
    /// soon. Approval is the operator's newest verdict at its head, else the
    /// review job's where it may count.
    fn landing(&mut self, repo: &str, number: u64) -> Landing {
        let key = (repo.to_ascii_lowercase(), number);
        if let Some(landing) = self.pressure.landing.get(&key) {
            return landing.clone();
        }
        let judged = (|| -> Result<Landing> {
            let (owner, name) = repo.split_once('/').context("repository")?;
            let pull = self.read_pull(owner, name, number)?;
            let comments = self.pull_comments(repo, number, &pull)?;
            let marker = find_marker(&comments, &self.config.bot);
            // As the poll decides it: the operator's verdict over the job's.
            let (operator, job) = verdicts(&pull, self.config);
            let verdict = operator.or(job);
            Ok(if pull["isDraft"] != false {
                Landing::Not("draft".into())
            } else if pull["mergeable"] == CONFLICTING {
                Landing::Not("conflicts with its base".into())
            } else if marker.stopped {
                Landing::Not("stopped".into())
            } else if matches!(verdict, Some((Review::Approved, _))) {
                Landing::Approved
            } else if marker.rounds <= 1 {
                Landing::OneRound
            } else {
                Landing::Not(format!("{} fix rounds", marker.rounds))
            })
        })();
        let landing = judged.unwrap_or(Landing::Unread);
        self.pressure.landing.insert(key, landing.clone());
        landing
    }

    fn pressure_older(&mut self, repo: &str, pull: &Value) -> Result<Option<u64>> {
        Ok(self
            .pressure_older_from(repo, pull, 0)?
            .map(|(older, _, _)| older))
    }

    /// From the `at`th older open bot PR on, the first that is not parked
    /// and whose paths overlap `pull`'s, whether the scan stopped at
    /// [`crate::pass::pressure::OLDER_LIMIT`] there, and where to resume.
    fn pressure_older_from(
        &mut self,
        repo: &str,
        pull: &Value,
        from: usize,
    ) -> Result<Option<(u64, bool, usize)>> {
        let Some(cap) = self.config.policy.cap_for(repo) else {
            return Ok(None);
        };
        let open = self.pressure_open(repo)?;
        let mut bot: Vec<u64> = open
            .iter()
            .filter(|p| text(p, "/user/login").eq_ignore_ascii_case(&self.config.bot))
            .filter_map(|p| p["number"].as_u64())
            .collect();
        if bot.len() < cap {
            return Ok(None);
        }
        bot.sort_unstable();
        let number = pull["number"].as_u64().context("pull has no number")?;
        let registry = self.config.policy.landable_first;
        let unregistered = |paths: &BTreeSet<String>| -> BTreeSet<String> {
            (paths.iter())
                .filter(|p| {
                    !(registry && crate::pass::pressure::REGISTRY_PATHS.contains(&p.as_str()))
                })
                .cloned()
                .collect()
        };
        let mine = changed(pull).map(|paths| unregistered(&paths));
        for (at, older) in bot.into_iter().filter(|n| *n < number).enumerate() {
            if at < from {
                continue;
            }
            if at >= crate::pass::pressure::OLDER_LIMIT {
                return Ok(Some((older, true, at + 1)));
            }
            if self.pressure_parked(repo, &open, older) {
                continue;
            }
            let key = (repo.to_ascii_lowercase(), older);
            if !self.pressure.files.contains_key(&key) {
                let files = self.paged(
                    &format!("repos/{repo}/pulls/{older}/files?per_page=100"),
                    false,
                )?;
                // GitHub silently truncates a PR's REST files at 3000.
                let paths = if files.len() >= crate::pass::pressure::FILE_LIMIT {
                    None
                } else {
                    files
                        .iter()
                        .map(|f| f["filename"].as_str().map(str::to_owned))
                        .collect()
                };
                self.pressure.files.insert(key.clone(), paths);
            }
            if match (&mine, &self.pressure.files[&key]) {
                (Some(mine), Some(theirs)) => !mine.is_disjoint(&unregistered(theirs)),
                _ => true,
            } {
                return Ok(Some((older, false, at + 1)));
            }
        }
        Ok(None)
    }

    /// Whether the older bot PR `number` waits on a person, so it does not
    /// hold younger work's paths: labelled [`HOLD_LABEL`] or [`LABEL`], or
    /// the poll's newest marker is a stop still held by the operator's review
    /// request (without that hold, a stop reads as reset). A draft whose
    /// newest marker is a stop is parked without a hold: it cannot merge and
    /// only a person moves it, until it is ready or its newest marker is no
    /// longer a stop. Releasing the hold puts a non-draft back in the order.
    /// A failed read is not parked. An operator review requested without a
    /// stop still holds, though the poll skips it.
    pub(super) fn pressure_parked(&mut self, repo: &str, open: &[Value], number: u64) -> bool {
        let Some(pull) = open.iter().find(|p| p["number"].as_u64() == Some(number)) else {
            return false;
        };
        let labels = nodes(pull, "/labels");
        if holds(labels)
            || labels
                .iter()
                .any(|l| text(l, "/name").eq_ignore_ascii_case(LABEL))
        {
            return true;
        }
        let requested = self.config.policy.assign_holds
            && nodes(pull, "/requested_reviewers")
                .iter()
                .any(|r| text(r, "/login").eq_ignore_ascii_case(&self.config.operator));
        if !requested && pull["draft"].as_bool() != Some(true) {
            return false;
        }
        let key = (repo.to_ascii_lowercase(), number);
        if !self.pressure.stopped.contains_key(&key) {
            let stopped = self
                .paged(
                    &format!("repos/{repo}/issues/{number}/comments?per_page=100"),
                    false,
                )
                .is_ok_and(|comments| find_marker(&comments, &self.config.bot).stopped);
            self.pressure.stopped.insert(key.clone(), stopped);
        }
        self.pressure.stopped[&key]
    }

    pub(super) fn pressure_open(&mut self, repo: &str) -> Result<Vec<Value>> {
        let key = repo.to_ascii_lowercase();
        if !self.pressure.open.contains_key(&key) {
            let open = self.paged(
                &format!("repos/{repo}/pulls?state=open&per_page=100"),
                false,
            )?;
            crate::pass::pressure::census(&open, &self.config.bot)?;
            self.pressure.open.insert(key.clone(), open);
        }
        Ok(self.pressure.open[&key].clone())
    }

    pub(super) fn follow_open(
        &mut self,
        repo: &str,
        open: Vec<Value>,
        outcome: &mut Outcome,
    ) -> Result<()> {
        self.follow_candidates(repo, open, None, outcome)
    }

    pub(super) fn follow_candidates(
        &mut self,
        repo: &str,
        open: Vec<Value>,
        priority: Option<(PriorityTurn, usize)>,
        outcome: &mut Outcome,
    ) -> Result<()> {
        let kind = priority.map(|(turn, _)| turn.name());
        let repo_key = repo.to_ascii_lowercase();
        if priority.is_none() && self.config.policy.maintainer_report.is_some() {
            for p in &open {
                if let Some(number) = p["number"].as_u64()
                    && !outcome.decided.contains(&(repo_key.clone(), number))
                {
                    self.report_pulls.insert(
                        (repo.to_owned(), number),
                        report::Pull {
                            repository: repo.to_owned(),
                            number,
                            head: text(p, "/head/sha").to_owned(),
                            action: "unobserved".into(),
                            reason: "pull request not decided this pass".into(),
                            ran: false,
                            queue_event: None,
                        },
                    );
                }
            }
        }
        let policy = &self.config.policy;
        let bot_only = (policy.bot_only.iter()).any(|r| r.eq_ignore_ascii_case(repo));
        let mut numbers: Vec<(u64, bool)> = open
            .iter()
            .filter(|p| {
                let managed = text(p, "/user/login") == self.config.bot
                    || !bot_only
                        && (policy.merge_authors.iter()).any(|a| a == text(p, "/user/login"));
                let extra = !managed
                    && ordinary_reviews(self.config, repo)
                    && self.review_intake.extra_pulls < reviews::INTAKE_PULLS;
                if extra {
                    self.review_intake.extra_pulls += 1;
                }
                let followed = managed || extra;
                if !followed && let Some(number) = p["number"].as_u64() {
                    if let Some(p) = self.report_pulls.get_mut(&(repo.to_owned(), number)) {
                        p.action = "skip".into();
                        p.reason = "pull request author is not followed".into();
                    }
                    outcome.lines.push(format!(
                        "{repo}#{number} skip: pull request author is not followed"
                    ));
                }
                followed
            })
            .filter_map(|p| {
                p["number"]
                    .as_u64()
                    .map(|n| (n, text(p, "/user/login") != self.config.bot))
            })
            .collect();
        numbers.sort_unstable();
        if let Some((_, rotation)) =
            (self.rotation.as_ref()).filter(|(at, _)| at.eq_ignore_ascii_case(repo))
            && let Some(len) = u64::try_from(numbers.len()).ok().filter(|len| *len > 0)
        {
            numbers.rotate_left(usize::try_from(rotation % len).unwrap_or(0));
        }
        // Read whether or not a head waits for a review: a run of a head
        // pushed over since, or of a pull request closed, still takes a slot.
        if priority.is_none() {
            self.count_reviews(repo, outcome);
        }
        let mut required = BTreeMap::new();
        // The labelled listing has no stack history or pending merge data.
        let left = if policy.stack_recovery {
            BTreeMap::new()
        } else {
            self.left_labelled(repo, &open)
        };
        let on_hold: BTreeSet<u64> = open
            .iter()
            .filter(|p| p["labels"].as_array().is_some_and(|l| holds(l)))
            .filter_map(|p| p["number"].as_u64())
            .collect();
        let listings: BTreeMap<u64, &Value> = open
            .iter()
            .filter_map(|p| Some((p["number"].as_u64()?, p)))
            .collect();
        let config = self.config;
        let changed = config.policy.changed.get(&repo.to_ascii_lowercase());
        for (number, merge_only) in numbers {
            if outcome
                .decided
                .contains(&(repo.to_ascii_lowercase(), number))
            {
                continue;
            }
            if priority.is_none() && changed.is_some_and(|changed| !changed.contains(&number)) {
                *outcome
                    .unchanged
                    .entry(repo.to_ascii_lowercase())
                    .or_default() += 1;
                continue;
            }
            // Decided from its listing, it costs no share.
            let quiet = (priority.is_none()
                && !config.policy.stack_recovery
                && !merge_only
                && !left.contains_key(&number))
            .then(|| self.quiet_replay(repo, number, listings.get(&number).copied()))
            .flatten();
            if let Some((turn, floor)) = priority
                && self.remaining.saturating_sub(floor) < PULL_SHARE_MARGIN
            {
                outcome.lines.push(format!(
                    "{repo}#{number} {} skip: request share spent",
                    turn.name()
                ));
                continue;
            }
            if quiet.is_none() && !self.share_allows(repo, Some(number)) {
                if let Some(kind) = kind {
                    outcome
                        .lines
                        .push(format!("{repo}#{number} {kind} skip: request share spent"));
                    continue;
                }
                break;
            }
            self.deferring = None;
            let label = if on_hold.contains(&number) {
                HOLD_LABEL
            } else {
                LABEL
            };
            let mut observations = PullObservations::default();
            let read = match (left.get(&number), quiet) {
                (Some(listed), _) => {
                    Ok(self.labelled_skip(repo, number, merge_only, (listed, label)))
                }
                (None, Some(quiet)) => {
                    if self.config.policy.overlap_recovery_hours.is_some()
                        && let Some(listed) = listings.get(&number)
                    {
                        self.observe_overlap(
                            repo,
                            number,
                            overlap_recovery::Observation::quiet(listed),
                        );
                    }
                    Ok(quiet)
                }
                (None, None) => {
                    let moves = (self.dispatched, self.writes, self.updated.len());
                    self.pressure.read = None;
                    self.turn_floor = priority.map(|(_, floor)| floor);
                    let read = self.pull(
                        repo,
                        number,
                        (merge_only, priority.map(|(turn, _)| turn)),
                        &mut required,
                        &mut observations,
                    );
                    self.turn_floor = None;
                    // A run started here, or a branch update (a preview's
                    // too), can move a branch other followed pull requests
                    // share, observed before or after this one.
                    if (self.dispatched, self.writes, self.updated.len()) != moves
                        && let Some(branch) = self.pressure.read.take()
                    {
                        self.pressure.started.branches.insert(branch);
                    }
                    if priority.is_none() {
                        self.quiet_record(repo, number, listings.get(&number).copied(), &read);
                    }
                    read
                }
            };
            // A round's claim made its reads under way ([`Self::claim`]).
            self.rest.under_way(false);
            // Written whatever the PR then came to.
            outcome.lines.extend(observations.stop_lapse.take());
            if observations.stop_lapse_held {
                outcome
                    .lapses_held
                    .insert((repo.to_ascii_lowercase(), number));
            }
            match read {
                Ok((line, _, _, ref stepped))
                    if priority.is_some_and(|(turn, _)| turn == PriorityTurn::Review)
                        && stepped.as_ref().is_none_or(|step| step.action != "fix") =>
                {
                    outcome
                        .lines
                        .push(format!("{repo}#{number} review-turn skip: {line}"));
                }
                Ok((line, flying, wait, stepped)) => {
                    outcome.decided.insert((repo.to_ascii_lowercase(), number));
                    if let Some(p) = self.report_pulls.get_mut(&(repo.to_owned(), number))
                        && let Some(listed) = left.get(&number)
                    {
                        p.action = "skip".into();
                        p.reason = format!("labelled {label}");
                        p.head = text(listed, "/headRefOid").to_owned();
                    }
                    if let Some(mut review) = self.deferring.take() {
                        let step = stepped.as_ref().map(|_| outcome.steps.len());
                        review.at = (outcome.lines.len(), step);
                        self.deferred.push(review);
                    }
                    if let Some(receipt) = observations.stalled_head {
                        outcome.stalled_heads.insert(outcome.lines.len(), receipt);
                    }
                    if let Some(queue) = observations.queue {
                        outcome
                            .queue_observations
                            .insert((repo.to_ascii_lowercase(), number), queue);
                    }
                    if let Some(base) = observations.base {
                        outcome
                            .base_observations
                            .insert((repo.to_ascii_lowercase(), number), base);
                    }
                    outcome.lines.push(line);
                    outcome.in_flight += usize::from(flying);
                    outcome.waits.extend(wait);
                    outcome.steps.extend(stepped);
                }
                Err(error) if crate::pass::budget_spent(&error) => {
                    self.stop_at(repo, Some(number));
                    if let Some(kind) = kind {
                        outcome
                            .lines
                            .push(format!("{repo}#{number} {kind} skip: {error:#}"));
                        continue;
                    }
                    break;
                }
                Err(error) if error.is::<PrioritySkip>() => {
                    let kind = kind.unwrap_or("priority");
                    outcome
                        .lines
                        .push(format!("{repo}#{number} {kind} skip: {error}"));
                }
                Err(error) => {
                    outcome.undecided.insert(repo.to_ascii_lowercase());
                    if error.is::<ReadTransportExhausted>() {
                        // Unread is not idle: the poll keeps its pace.
                        outcome.activity += 1;
                        outcome
                            .lines
                            .push(format!("{repo}#{number} skipped: {error:#}; try next pass"));
                    } else {
                        outcome.error(&format!("{repo}#{number}"), &error);
                    }
                }
            }
        }
        Ok(())
    }
}
