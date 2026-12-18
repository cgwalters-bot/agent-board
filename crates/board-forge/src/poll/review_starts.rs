//! Review job re-runs, dispatches and reservations.

use super::*;

const REVIEW_AGENT_JOB: &str = "agent / agent";

fn review_agent_job(job: &Value) -> bool {
    text(job, "/name")
        .strip_suffix(REVIEW_AGENT_JOB)
        .is_some_and(|prefix| prefix.is_empty() || prefix.ends_with(" / "))
}

pub(super) fn review_agent_failed(job: &Value) -> bool {
    job["conclusion"] == RERUN_CONCLUSION && review_agent_job(job)
}

/// A publisher that ran may have written even if its job later failed.
/// Match the wrapper's job names through reusable-workflow prefixes.
fn review_publisher_ran(job: &Value) -> bool {
    job["conclusion"] != "skipped"
        && text(job, "/name").split(" / ").any(|part| {
            matches!(part, "submit" | "apply" | "prose-apply" | "refusal")
                || part == drafts::RESULT_JOB
        })
}

fn review_cites_run(pull: &Value, repo: &str, id: u64) -> bool {
    let head = text(pull, "/headRefOid");
    nodes(pull, "/reviews/nodes").iter().any(|r| {
        text(r, "/commit/oid") == head
            && cited_run(text(r, "/body")).is_some_and(|(at, cited)| at == repo && cited == id)
    })
}

/// The pool a review `run` of `pull` the pass dispatched names in its
/// title ([`review_title`]); none for a run that names none, such as a
/// `pull_request_target` run, whose workflow picks its own.
pub(super) fn review_run_pool(pull: &Value, run: &Value) -> Option<String> {
    text(run, "/display_title")
        .strip_prefix(&review_title(pull))
        .and_then(|p| p.strip_prefix(" (")?.strip_suffix(')'))
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
}

impl<'a, R: Rest, G: Transport> Pass<'a, R, G> {
    /// Only the configured base-owned review workflow can expand a
    /// failed-job retry, even if branch CI names a job like the review agent.
    pub(super) fn review_run_can_restart(
        &self,
        repo: &str,
        pull: &Value,
        run: &Value,
        id: u64,
    ) -> bool {
        reviews_head(pull, run, self.config)
            && created_since_base(pull, run)
            && !review_cites_run(pull, repo, id)
    }

    /// Return the jobs only if the attempt was read completely and no
    /// publisher may have written.
    pub(super) fn unpublished_review_attempt(
        &mut self,
        repo: &str,
        id: u64,
        attempt: u8,
    ) -> Result<Option<Value>> {
        let limit = drafts::MAX_REVIEW_JOBS;
        let (page, next) = match self.get_url(
            &format!(
                "{API_ROOT}repos/{repo}/actions/runs/{id}/attempts/{attempt}/jobs?per_page={limit}"
            ),
            Value::clone,
            false,
        ) {
            Ok(page) => page,
            Err(error) if reads::optional_run_evidence(&error) => return Ok(None),
            Err(error) => return Err(error),
        };
        let jobs = nodes(&page, "/jobs");
        Ok((next.is_none()
            && !jobs.is_empty()
            && jobs.len() <= limit
            && page["total_count"].as_u64() == Some(jobs.len() as u64)
            && !jobs.iter().any(review_publisher_ran))
        .then_some(page))
    }

    /// The rollup can still link the first attempt's job. Read the failed
    /// rerun's jobs for positive evidence that the agent was skipped or refused
    /// to start, and rule out publication in either attempt before replaying.
    pub(super) fn rerun_before_agent(&mut self, repo: &str, id: u64) -> Result<bool> {
        let Some(page) = self.unpublished_review_attempt(repo, id, 2)? else {
            return Ok(false);
        };
        // A failed-jobs rerun need not include a publisher that ran earlier.
        Ok(
            self.review_agent_never_started(repo, id, nodes(&page, "/jobs"))?
                && self.unpublished_review_attempt(repo, id, 1)?.is_some(),
        )
    }

    fn review_agent_never_started(&mut self, repo: &str, id: u64, jobs: &[Value]) -> Result<bool> {
        use crate::pass::starts::{AGENT_STEP, not_started};

        let mut agents = jobs.iter().filter(|job| review_agent_job(job));
        let Some(job) = agents
            .next()
            .filter(|job| job["run_id"].as_u64() == Some(id) && job["run_attempt"] == 2)
        else {
            return Ok(false);
        };
        if agents.next().is_some() {
            return Ok(false);
        }
        if job["conclusion"] == "skipped" {
            return Ok(true);
        }
        if job["conclusion"] != RERUN_CONCLUSION {
            return Ok(false);
        }
        let agent = nodes(job, "/steps")
            .iter()
            .find(|step| step["name"] == AGENT_STEP);
        match agent.map(|step| text(step, "/conclusion")) {
            Some("skipped") => Ok(true),
            Some(RERUN_CONCLUSION) => {
                let Some(check) = check_run_id(repo, job) else {
                    return Ok(false);
                };
                let limit = 100;
                let (notes, next) = match self.get_url(
                    &format!(
                        "{API_ROOT}repos/{repo}/check-runs/{check}/annotations?per_page={limit}"
                    ),
                    Value::clone,
                    false,
                ) {
                    Ok(page) => page,
                    Err(error) if reads::optional_run_evidence(&error) => return Ok(false),
                    Err(error) => return Err(error),
                };
                Ok(next.is_none()
                    && nodes(&notes, "").iter().any(|note| {
                        note["annotation_level"] == "failure" && not_started(text(note, "/message"))
                    }))
            }
            _ => Ok(false),
        }
    }

    /// With [`PollPolicy::reruns`], for the bot's `pull` that waits for a
    /// review ([`NO_REVIEW`]): the step for the review job's newest run on
    /// `pull_request_target` for its head, where that ended in failure or
    /// was cancelled, was created in the last [`RERUN_WINDOW_SECONDS`] and
    /// no review cites it, and the run. It is re-run once a head: where one
    /// of the head's runs read was re-run already, at any age, or a full
    /// read may have left one out, it is a person's. None where there is no
    /// such run, or it started before the base last changed: re-run, it would
    /// run the old base's workflow ([`reviewed_on_base`]). None too where
    /// the repository has no such workflow, whose runs answer 404: there is
    /// no review job's verdict, only the operator's (agent-board#1088).
    pub(super) fn review_rerun(
        &mut self,
        repo: &str,
        pull: &Value,
        comments: &[Value],
    ) -> Result<Option<(Decision, u64)>> {
        let Some((runs, whole)) = self.review_head_runs(repo, pull)? else {
            return Ok(None);
        };
        if let Some(run) = runs
            .first()
            .filter(|r| r["status"] != "completed" && reviews_head(pull, r, self.config))
            && let (Some(id), Some(stop)) =
                (run["id"].as_u64(), self.queued_review(repo, pull, run)?)
        {
            // A wait: the run is not re-run ([`REVIEW_RERUN`] alone takes it).
            return Ok(Some((stop, id)));
        }
        self.review_rerun_of(repo, pull, &runs, whole, comments)
    }

    /// With [`PollPolicy::expire_queued_reviews`], the step for a head that
    /// waits on `run` of `repo`, the review job's newest run for it, where
    /// GitHub never started that run: still queued with no jobs past the run
    /// timeout ([`Self::queued_without_jobs`]). None where the run was
    /// created before the base last changed, conservatively, as a rerun is
    /// refused then. The step is a wait only a person moves, which writes
    /// nothing: the run, a dispatched run's slot, and the review the head
    /// needs are kept, and each pass decides again, so a run that starts or
    /// a review that counts ends it.
    pub(super) fn queued_review(
        &mut self,
        repo: &str,
        pull: &Value,
        run: &Value,
    ) -> Result<Option<Decision>> {
        let Some(id) = run["id"].as_u64() else {
            return Ok(None);
        };
        if !self.config.policy.expire_queued_reviews
            || !created_since_base(pull, run)
            || !self.queued_without_jobs(repo, id, run)?
        {
            return Ok(None);
        }
        let mut stop = step(
            "wait",
            format!(
                "the review job's run https://github.com/{repo}/actions/runs/{id} for {}{REVIEW_QUEUED_WITHOUT_JOBS}",
                short(text(pull, "/headRefOid"))
            ),
        );
        stop.waiting = WaitReason::Person;
        Ok(Some(stop))
    }

    /// The review job's `pull_request_target` runs of `pull`'s head, newest
    /// first, and whether they are all of them; none without the workflow.
    pub(super) fn review_head_runs(
        &mut self,
        repo: &str,
        pull: &Value,
    ) -> Result<Option<(Vec<Value>, bool)>> {
        self.review_head_page(repo, pull, false)
    }

    pub(super) fn review_head_page(
        &mut self,
        repo: &str,
        pull: &Value,
        fresh: bool,
    ) -> Result<Option<(Vec<Value>, bool)>> {
        let Some(workflow) = &self.config.review_workflow else {
            return Ok(None);
        };
        if self.no_review_workflow.contains(&repo.to_ascii_lowercase()) {
            return Ok(None);
        }
        let head = text(pull, "/headRefOid");
        let url = format!(
            "{API_ROOT}repos/{repo}/actions/workflows/{workflow}/runs?head_sha={head}&event={REVIEW_EVENT}&per_page={REVIEW_RUN_READS}"
        );
        let (list, next) = match self.get_url(&url, slim_runs, fresh) {
            Ok(page) => page,
            Err(error) if error.is::<crate::github::NotFound>() => {
                self.no_review_workflow.insert(repo.to_ascii_lowercase());
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let runs = nodes(&list, "/workflow_runs").to_vec();
        // A full read may leave out an older run that was re-run.
        let whole = next.is_none() && (runs.len() as u64) < REVIEW_RUN_READS;
        Ok(Some((runs, whole)))
    }

    /// With [`PollPolicy::review_failure_reruns`], for the bot's `pull`
    /// that would wait for its review but for failed `checks`, each of them
    /// a job of the review job's `pull_request_target` run of its head
    /// ([`review_failures_only`]): that run's [`Pass::review_rerun`] step,
    /// or a wait while the head's newest such run is still going. None
    /// leaves the failures to the step they would get, as where another
    /// check failed too: a branch's own CI failure is never hidden.
    pub(super) fn review_failure(
        &mut self,
        repo: &str,
        pull: &Value,
        checks: &Checks,
        comments: &[Value],
    ) -> Result<Option<(Decision, Option<u64>)>> {
        let Some((runs, whole)) = self.review_head_runs(repo, pull)? else {
            return Ok(None);
        };
        let Some(run) = runs.first().filter(|r| reviews_head(pull, r, self.config)) else {
            return Ok(None);
        };
        let (Some(id), Some(workflow)) = (run["id"].as_u64(), run["workflow_id"].as_u64()) else {
            return Ok(None);
        };
        let repository = text(run, "/repository/full_name");
        let path = format!("/{repository}/actions/runs/{id}");
        if !review_failures_only(pull, &checks.failed, &path, workflow) {
            return Ok(None);
        }
        if run["status"] != "completed" {
            if let Some(stop) = self.queued_review(repo, pull, run)? {
                return Ok(Some((stop, None)));
            }
            let why = format!(
                "the review job's run https://github.com/{repo}/actions/runs/{id}{REVIEWS_THE_HEAD}"
            );
            return Ok(Some((
                step("wait", why).follow_run(run_active(run), run_wait_since(run)),
                None,
            )));
        }
        Ok(self
            .review_rerun_of(repo, pull, &runs, whole, comments)?
            .map(|(step, run)| (step, Some(run))))
    }

    /// [`Pass::review_rerun`] of the head's runs `runs`, newest first, all
    /// of them where `whole`.
    pub(super) fn review_rerun_of(
        &mut self,
        repo: &str,
        pull: &Value,
        runs: &[Value],
        whole: bool,
        comments: &[Value],
    ) -> Result<Option<(Decision, u64)>> {
        let head = text(pull, "/headRefOid");
        let Some(run) = runs.first() else {
            return Ok(None);
        };
        let reruns = runs
            .iter()
            .filter(|r| reviews_head(pull, r, self.config) && r["run_attempt"].as_u64() != Some(1))
            .count();
        let conclusion = text(run, "/conclusion");
        let id = run["id"].as_u64().context("review run has no id")?;
        if run["status"] != "completed"
            || !REVIEW_RERUN_CONCLUSIONS.contains(&conclusion)
            || !reviews_head(pull, run, self.config)
            || review_cites_run(pull, repo, id)
            || !created_since_base(pull, run)
        {
            return Ok(None);
        }
        let url = format!("https://github.com/{repo}/actions/runs/{id}");
        let ended = format!("the review job's run {url} ended ({conclusion})");
        let unread = !whole;
        let window = rerun_window(self.now, run);
        // The check path owns a reserved run, including while its POST
        // is not yet visible. Do not send the same rerun here too.
        let reserved = comments.iter().any(|comment| {
            text(comment, "/user/login") == self.config.bot
                && parse_marker(MARKER, text(comment, "/body")).is_some_and(|m| {
                    m["checks_rerun"] == head
                        && runs.iter().any(|r| {
                            reviews_head(pull, r, self.config)
                                && nodes(&m, "/checks_runs").contains(&r["id"])
                        })
                })
        });
        let recover = !reserved
            && whole
            && window
            && reruns == 1
            && conclusion == RERUN_CONCLUSION
            && run["run_attempt"] == 2
            && self.rerun_before_agent(repo, id)?;
        let decision = if (reruns > 0 || reserved) && !recover {
            step(
                "needs-human",
                format!(
                    "{ended} again after a rerun, with no review of {}; re-run or review it",
                    short(head)
                ),
            )
        } else if window && unread {
            step(
                "needs-human",
                format!(
                    "{ended} with no review of {}, which has more runs than the {REVIEW_RUN_READS} read for an earlier rerun; re-run or review it",
                    short(head)
                ),
            )
        } else if window {
            step(
                REVIEW_RERUN,
                format!("{ended} with no review of the head, so all its jobs run once more"),
            )
        } else if self.config.policy.unstall {
            // Too old to re-run, it would otherwise wait for good, unseen
            // (agent-board#666).
            step(
                "needs-human",
                format!(
                    "{ended} with no review of {}, too long ago to re-run; re-run or review it",
                    short(head)
                ),
            )
        } else {
            return Ok(None);
        };
        Ok(Some((decision, id)))
    }

    /// With [`PollPolicy::review_pools`], for the bot's `pull` that waits for
    /// a review ([`NO_REVIEW`]): the step for its head among the review job's
    /// runs the pass started ([`reviews_head`]). With none, the job starts
    /// ([`REVIEW`]); while the newest runs, the head waits for it, which is
    /// counted in flight; one that ended with no review is re-run once with
    /// [`PollPolicy::reruns`] ([`Pass::review_rerun`]), and its run and the
    /// pool its title names come with the step. None leaves the wait as it
    /// is. Where the runs were not all read, the head waits rather than get
    /// a second review. With no run listed, a start already reserved for the
    /// head is never sent again ([`Pass::review_unlisted`]). In a repository
    /// not known to be public the job's verdict never counts ([`verdicts`]),
    /// so none is started.
    pub(super) fn review_dispatch(
        &mut self,
        repo: &str,
        pull: &Value,
        comments: &[Value],
    ) -> Result<Option<ReviewStep>> {
        if review_workflow(self.config, repo).is_none() {
            return Ok(None);
        }
        if pull["baseRepository"]["isPrivate"] != false {
            return Ok(None);
        }
        let Some(runs) = self.review_runs(repo)? else {
            let why = format!(
                "{NO_REVIEW}, and the review job has more runs since yesterday than the {REVIEW_DISPATCH_READS} read"
            );
            return Ok(Some((unreviewed(why), None)));
        };
        let mine: Vec<Value> = runs
            .into_iter()
            .filter(|r| reviews_head(pull, r, self.config))
            .filter(|r| r["status"] != "completed" || reviews::after_request(pull, r))
            .collect();
        let Some(newest) = mine.first() else {
            return Ok(Some((self.review_unlisted(pull, comments), None)));
        };
        let id = newest["id"].as_u64().context("review run has no id")?;
        // Counted with the repository's runs already ([`Self::review_runs`]).
        if newest["status"] != "completed" {
            if let Some(stop) = self.queued_review(repo, pull, newest)? {
                return Ok(Some((stop, None)));
            }
            let why = format!(
                "the review job's run https://github.com/{repo}/actions/runs/{id}{REVIEWS_THE_HEAD}"
            );
            return Ok(Some((
                step("wait", why).follow_run(run_active(newest), run_wait_since(newest)),
                None,
            )));
        }
        if !self.config.policy.reruns && !self.config.policy.unstall {
            return Ok(ordinary_reviews(self.config, repo).then(|| {
                (
                    step(
                        "needs-human",
                        "the review run completed without a verified verdict; inspect it",
                    ),
                    None,
                )
            }));
        }
        let pool = review_run_pool(pull, newest);
        let retry = self
            .review_rerun_of(repo, pull, &mine, true, comments)?
            .map(|(step, id)| (step, Some((id, pool))));
        Ok(retry.or_else(|| {
            ordinary_reviews(self.config, repo).then(|| {
                (
                    step(
                        "needs-human",
                        "the review run completed without a verified verdict; inspect it",
                    ),
                    None,
                )
            })
        }))
    }

    pub(super) fn review_dispatch_page(
        &mut self,
        repo: &str,
        fresh: bool,
    ) -> Result<(Vec<Value>, bool)> {
        let workflow =
            review_workflow(self.config, repo).context("review runs without a review workflow")?;
        let since = (self.now - time::Duration::days(1)).date();
        let url = format!(
            "{API_ROOT}repos/{repo}/actions/workflows/{workflow}/runs?event={DISPATCH_EVENT}&created=%3E%3D{since}&per_page={REVIEW_DISPATCH_READS}"
        );
        let (list, next) = self.get_url(&url, slim_runs, fresh)?;
        Ok((nodes(&list, "/workflow_runs").to_vec(), next.is_none()))
    }

    /// The review job's runs on `workflow_dispatch` in `repo` since the start
    /// of the previous day (UTC), one page read once a pass; none where they
    /// fill more than it. Each listed run of the job that names a pull
    /// request of `repo` in its title and has not completed is counted
    /// toward `wip` ([`Outcome::reviewing`]), whatever head it reviews: a
    /// superseded head's run holds its slot until it stops.
    pub(super) fn review_runs(&mut self, repo: &str) -> Result<Option<Vec<Value>>> {
        if let Some(runs) = self.review_runs.get(repo) {
            return Ok(runs.clone());
        }
        let workflow =
            review_workflow(self.config, repo).context("review runs without a review workflow")?;
        let (page, whole) = self.review_dispatch_page(repo, false)?;
        let (path, title) = (
            format!("{WORKFLOWS_DIR}{workflow}"),
            format!("{REVIEW} {repo}#").to_ascii_lowercase(),
        );
        let counted_by_caller = repo.eq_ignore_ascii_case(&self.config.dispatch_repo)
            && Some(workflow) == self.config.policy.review_caller_workflow.as_deref()
            && self.config.policy.wip.is_some();
        let reserved = match self.reservations_counted() {
            true => self.review_reservations(repo, &page)?,
            false => 0,
        };
        self.reviewing += reserved;
        self.reviewing += page
            .iter()
            .filter(|r| {
                !counted_by_caller
                    && r["status"] != "completed"
                    && text(r, "/event") == DISPATCH_EVENT
                    && text(r, "/path") == path
                    && text(r, "/repository/full_name").eq_ignore_ascii_case(repo)
                    && (text(r, "/display_title").to_ascii_lowercase()).starts_with(&title)
            })
            .count();
        let runs = whole.then_some(page);
        if runs.is_none() {
            self.review_unread.get_or_insert(format!(
                "the review job has more runs in {repo} since yesterday than the {REVIEW_DISPATCH_READS} read"
            ));
        }
        self.review_runs.insert(repo.to_owned(), runs.clone());
        Ok(runs)
    }

    /// Whether reserved review starts are counted with their repository's
    /// runs ([`Self::review_reservations`]) rather than as the walk finds
    /// them: where they count toward `wip` ([`Self::admits`]).
    pub(super) fn reservations_counted(&self) -> bool {
        self.config.policy.wip.is_some() && !self.config.policy.review_pools.is_empty()
    }

    /// With [`PollPolicy::wip`], the review starts reserved in `repo` within
    /// [`REVIEW_START_SECONDS`] ([`Self::review_unlisted`]) with no run of
    /// the job for their head in `runs` created since: read with the runs,
    /// before any start, as one found only when the walk reaches its pull
    /// request would come after starts that took its slot. One for a head
    /// the pull request has moved on from counts too, until it ages out.
    pub(super) fn review_reservations(&mut self, repo: &str, runs: &[Value]) -> Result<usize> {
        let since = (self.now - time::Duration::seconds(REVIEW_START_SECONDS))
            .replace_nanosecond(0)
            .context("review reservations since")?
            .format(&Rfc3339)
            .context("review reservations since")?;
        let url = format!(
            "{API_ROOT}repos/{repo}/issues/comments?since={since}&per_page={REVIEW_RESERVATION_READS}"
        );
        let (list, next) = self.get_url(&url, slim_reservations, false)?;
        if next.is_some() {
            self.review_unread.get_or_insert(format!(
                "{repo} has more comments since {since} than the {REVIEW_RESERVATION_READS} read for review reservations"
            ));
        }
        let mut reserved = BTreeSet::new();
        for comment in nodes(&list, "").iter() {
            if text(comment, "/user/login") != self.config.bot {
                continue;
            }
            let body = text(comment, "/body");
            let (head, at) = match (parse_marker(MARKER, body), parse_marker(CLAIM, body)) {
                (Some(marker), _) => (
                    text(&marker, "/review_head").to_owned(),
                    marker["review_at"].as_str().map(str::to_owned),
                ),
                (_, Some(claim)) => match text(&claim, "/from").strip_prefix(&format!("{REVIEW}:"))
                {
                    Some(key) => (
                        key.to_owned(),
                        comment["created_at"].as_str().map(str::to_owned),
                    ),
                    None => continue,
                },
                _ => continue,
            };
            let head = head.split('/').next().unwrap_or_default();
            let number = text(comment, "/issue_url")
                .rsplit('/')
                .next()
                .unwrap_or_default();
            let Some(at) = timestamp(at.as_deref()) else {
                continue;
            };
            if head.is_empty() || (self.now - at).whole_seconds() >= REVIEW_START_SECONDS {
                continue;
            }
            let title = format!("{REVIEW} {repo}#{number} {head}").to_ascii_lowercase();
            let listed = runs.iter().any(|r| {
                (text(r, "/display_title").to_ascii_lowercase()).starts_with(&title)
                    && timestamp(r["created_at"].as_str()).is_some_and(|created| created >= at)
            });
            if !listed {
                reserved.insert((number.to_owned(), head.to_owned()));
            }
        }
        Ok(reserved.len())
    }

    /// The step for `pull`'s head where no run of the review job for it is
    /// listed: a start ([`REVIEW`]), unless one was reserved for the head
    /// already ([`Self::review_start`]), by its marker or, where the pass
    /// that claimed it died before the marker, its claim. That start may
    /// have run, its answer lost, so it is never sent again: the head waits
    /// for its run for [`REVIEW_START_SECONDS`], counted toward `wip`, and
    /// then is a person's. So too once the run is older than the list.
    pub(super) fn review_unlisted(&mut self, pull: &Value, comments: &[Value]) -> Decision {
        let head = text(pull, "/headRefOid");
        let bot = &self.config.bot;
        let receipt = comments
            .iter()
            .filter(|c| text(c, "/user/login") == bot)
            .filter_map(|c| parse_marker(MARKER, text(c, "/body")))
            .find(|m| review_reserves(m, pull));
        let (at, waiting, stop) = match receipt {
            Some(receipt) => (
                receipt["review_at"].as_str().map(str::to_owned),
                step("wait", REVIEW_RESERVED),
                format!(
                    "the review job was started for {} and no run of it for the head is listed; inspect its runs, or review it",
                    short(head)
                ),
            ),
            None => {
                match earliest_claim(comments, bot, &format!("{REVIEW}:{}", review_key(pull))) {
                    Some((_, at)) => (
                        at,
                        step("wait", REVIEW_CLAIMED),
                        format!(
                            "a review start for {} was claimed and never recorded; inspect the review job's runs before starting another",
                            short(head)
                        ),
                    ),
                    None => {
                        let why = "no run of the review job for the head, so it starts";
                        return step(REVIEW, why);
                    }
                }
            }
        };
        let age = timestamp(at.as_deref()).map(|at| (self.now - at).whole_seconds());
        if age.is_some_and(|age| age < REVIEW_START_SECONDS) {
            if !self.reservations_counted() {
                self.reviewing += 1;
            }
            waiting.followed(timestamp(at.as_deref()))
        } else {
            step("needs-human", stop)
        }
    }

    /// Whether one more start or rerun fits, of any round, triage or review:
    /// with [`PollPolicy::wip`], within the pass's `wip`, counting the runs
    /// active besides, with `reviewPools` the review job's
    /// ([`Outcome::reviewing`]), and every run this pass started, as its
    /// `--max-dispatch` and pacing bound them too; without, as a standalone
    /// poll or a pass with no work to schedule, within
    /// [`POLL_DISPATCH_LIMIT`]. Else why not.
    pub(crate) fn admits(&self) -> std::result::Result<(), String> {
        let started = self.dispatched + self.planned;
        let Some(wip) = &self.config.policy.wip else {
            if started >= POLL_DISPATCH_LIMIT {
                return Err(format!(
                    "this pass started {POLL_DISPATCH_LIMIT} runs already"
                ));
            }
            return Ok(());
        };
        // The review job's runs count only where the pass starts them, with
        // `reviewPools`; else they are the job's own, outside `wip`.
        let reviews = !self.config.policy.review_pools.is_empty();
        let (reviewing, unread) = match reviews {
            true => (self.reviewing, self.review_unread.as_ref()),
            false => (0, None),
        };
        if let Some(why) = wip.held.as_ref().or(unread) {
            return Err(why.clone());
        }
        let active = wip.active + reviewing + started;
        if active >= wip.wip {
            return Err(format!("wip: {active} of {} runs active", wip.wip));
        }
        Ok(())
    }

    /// Takes the review starts and reruns deferred while the followed pull
    /// requests were decided, best Priority rank first, then by repository
    /// and number, and completes their lines and steps in `outcome`.
    pub(super) fn start_reviews(&mut self, outcome: &mut Outcome) {
        let mut deferred = std::mem::take(&mut self.deferred);
        deferred.sort_by_key(|d| (d.rank, d.repo.to_ascii_lowercase(), d.number));
        let mut failed = BTreeSet::new();
        for review in deferred {
            let (line, stepped) = review.at;
            match self.take_review(&review) {
                Ok((done, ran)) => {
                    let done = done.map(|d| format!(" -> {d}")).unwrap_or_default();
                    outcome.lines[line] = format!("{}{done}", review.line);
                    if let Some(stepped) = stepped {
                        outcome.steps[stepped].ran = ran;
                    }
                }
                Err(error) => {
                    let item = format!("{}#{}", review.repo, review.number);
                    outcome.undecided.insert(review.repo.to_ascii_lowercase());
                    outcome.lines[line] = if error.is::<ReadTransportExhausted>() {
                        // Unread is not idle: the poll keeps its pace.
                        outcome.activity += 1;
                        format!("{item} skipped: {error:#}; try next pass")
                    } else {
                        outcome.error(&item, &error);
                        if crate::pass::budget_spent(&error) {
                            format!("{item} deferred: budget")
                        } else {
                            format!("{item} error: {error:#}")
                        }
                    };
                    failed.extend(stepped);
                }
            }
        }
        let mut index = 0..;
        outcome
            .steps
            .retain(|_| index.next().is_none_or(|i| !failed.contains(&i)));
    }

    /// One deferred review start or rerun, a dispatch step within the caps,
    /// admitted ([`Self::admits`]) before anything is written: what came of
    /// it, and whether it was taken, or in a preview would be.
    pub(super) fn take_review(&mut self, review: &Deferred) -> Result<(Option<String>, bool)> {
        let refresh = review.pull["reviewRequest"]["refresh"] == true;
        self.rest.start_kind(review.action);
        if let Some(apply) = &self.apply {
            apply.dispatcher.start_kind(review.action);
        }
        if let Some(held) = self.caps.and_then(|caps| caps.check(Kind::Dispatch)) {
            return Ok((Some(held), false));
        }
        if refresh && let Some(held) = self.caps.and_then(|caps| caps.check(Kind::Write)) {
            return Ok((Some(held), false));
        }
        if let Err(why) = self.admits() {
            let verb = if review.action == REVIEW {
                "started"
            } else {
                "re-run"
            };
            return Ok((Some(format!("not {verb}: {why}")), false));
        }
        let before = self.writes;
        let (repo, pull) = (review.repo.as_str(), &review.pull);
        let mut fresh_comments = None;
        let stack_guard =
            self.config.policy.stack_recovery && text(pull, "/author/login") == self.config.bot;
        if refresh
            || stack_guard
            || ordinary_reviews(self.config, repo)
            || self.config.policy.hold_dependencies
        {
            let (owner, name) = repo.split_once('/').context("review repository")?;
            let current = self.read_pull(owner, name, review.number)?;
            if let Some(why) = self.stack_admission(pull, &current) {
                return Ok((Some(format!("not started: {why}")), false));
            }
            if current["state"] != "OPEN"
                || (current["isDraft"] != false && !drafts::eligible(self.config, repo, &current))
                || current["headRefOid"] != pull["headRefOid"]
                || current["baseRefName"] != pull["baseRefName"]
                || is_held(&current)
                || labelled(&current)
            {
                return Ok((
                    Some("not started: pull request changed or is held".into()),
                    false,
                ));
            }
            if (ordinary_reviews(self.config, repo) || self.config.policy.hold_dependencies)
                && let Some(why) = self.dependency_work_hold(repo, &current)?
            {
                return Ok((Some(format!("not started: {why}")), false));
            }
            if refresh {
                let Some(comments) = self.refresh_current(repo, pull, &current)? else {
                    return Ok((
                        Some("not started: fresh-review evidence changed".into()),
                        false,
                    ));
                };
                let current_marker = find_marker(&comments, &self.config.bot);
                if current_marker != review.marker
                    || self.review_unlisted(pull, &comments).action != REVIEW
                {
                    return Ok((
                        Some(
                            "not started: another pass changed the review or round reservation"
                                .into(),
                        ),
                        false,
                    ));
                }
                if !self.refresh_runs_clear(repo, pull)? {
                    return Ok((
                        Some("not started: another review or incomplete run history".into()),
                        false,
                    ));
                }
                fresh_comments = Some(comments);
            }
        }
        let done = match &self.apply {
            None => {
                self.planned += 1;
                Ok(None)
            }
            Some(_) if review.action == REVIEW_RERUN => {
                let (run, pool) = review
                    .run
                    .clone()
                    .context("a review rerun without its run")?;
                let (rest, pools) = (self.rest, self.review_rerun_pools());
                let done = self.rerun(rest, (repo, run), pool, &pools, RerunJobs::All);
                // Counted once asked for, as a start is: an answer lost on
                // the way may still have re-run it.
                let asked = match &done {
                    Ok(done) => done == RE_RUN,
                    Err(_) => self.writes > before,
                };
                self.dispatched += usize::from(asked);
                done.map(Some)
            }
            Some(_) => self
                .review_start(
                    repo,
                    pull,
                    (
                        &review.marker,
                        fresh_comments.as_ref().unwrap_or(&review.comments),
                    ),
                )
                .map(Some),
        };
        if let Some(caps) = self.caps
            && (self.apply.is_none() || self.writes > before)
        {
            caps.count(Kind::Dispatch);
            // A refresh adds coordination writes to an already-reviewed PR.
            if refresh {
                caps.count(Kind::Write);
            }
        }
        let done = done?;
        let ran = done.as_ref().is_none_or(|d| !d.starts_with("not "));
        Ok((done, ran))
    }

    /// Starts the review job of `pull`'s head as the bot, from the base
    /// repository's default branch, on a pool paced among
    /// [`PollPolicy::review_pools`] as a fix round's is among its pools. The
    /// workflow's `run-name` gives the run [`review_title`], by which later
    /// passes find it. The start is claimed and reserved for the head first,
    /// as a check rerun is ([`Self::rerun_checks`]): an overlapping pass
    /// that read the same comments loses the claim, and one that reads them
    /// later finds the reservation ([`Self::review_unlisted`]), so a start
    /// whose answer was lost is never sent again.
    pub(super) fn review_start(
        &mut self,
        repo: &str,
        pull: &Value,
        (marker, read): (&Marker, &[Value]),
    ) -> Result<String> {
        let workflow = review_workflow(self.config, repo)
            .map(str::to_owned)
            .context("a review start without a review workflow")?;
        let policy = &self.config.policy;
        let pools = pace::expand(&policy.tiers, &policy.review_pools);
        let pool = match self.paced(pools.first().cloned(), &pools) {
            Ok(Some(pool)) => pool,
            Ok(None) => bail!("no review pool"),
            Err(why) => return Ok(format!("not started: {why}")),
        };
        let number = pull["number"]
            .as_u64()
            .context("pull request has no number")?;
        let default = text(pull, "/baseRepository/defaultBranchRef/name");
        ensure!(
            !default.is_empty(),
            "the default branch of {repo} was not read"
        );
        let head = text(pull, "/headRefOid");
        let state = json!({"from": format!("{REVIEW}:{}", review_key(pull))});
        let claim = match self.claim(repo, number, marker, read, (state, REVIEW_START))? {
            Ok(claim) => claim,
            Err((id, _)) => {
                return Ok(format!(
                    "not started: another pass claimed it in comment {id}"
                ));
            }
        };
        let mut reserved = Marker {
            review_head: Some(review_key(pull)),
            review_at: Some(self.now.format(&Rfc3339)?),
            ..marker.clone()
        };
        let text = format!(
            "Review: the review job starts for this head on {pool}; no later pass starts it again."
        );
        self.mark_claim(repo, claim, &mut reserved, &text, (marker, read))?;
        let inputs = if ordinary_reviews(self.config, repo) {
            let task = if drafts::eligible(self.config, repo, pull) {
                drafts::REVIEW_TASK
            } else {
                "Review the pinned pull request head using the base-owned review task and bounds."
            };
            json!({"kind": REVIEW, "repo": repo, "item": number.to_string(),
                "head": head, "pool": pool, "task": task})
        } else {
            json!({"pr": number.to_string(), "head": head, "pool": pool})
        };
        // Counted once asked for, whatever follows: an answer lost on the
        // way may still have started it.
        self.dispatched += 1;
        let rest = self.rest;
        self.send(
            rest,
            "POST",
            &format!("repos/{repo}/actions/workflows/{workflow}/dispatches"),
            json!({"ref": default, "inputs": inputs}),
            0,
        )?;
        Ok(format!("started on {pool}"))
    }

    /// The pools a dedicated review rerun is paced on where its run names
    /// none ([`Self::rerun`]): [`PollPolicy::review_pools`], or without them
    /// the rounds' fix pools, as a write step; a preview reads those from
    /// [`PollPolicy::fix_pools`] to decide as apply would. A full restart of
    /// a failed review run ([`Self::check_reruns`]) waits on the same answer.
    pub(super) fn review_rerun_pools(&self) -> Vec<String> {
        let policy = &self.config.policy;
        if !policy.review_pools.is_empty() {
            return policy.review_pools.clone();
        }
        self.apply
            .as_ref()
            .map_or(&policy.fix_pools, |a| &a.pools)
            .clone()
    }

    /// The pool a rerun goes to ([`Self::rerun`]): `pool`, or where it
    /// names none, the fix pools of `fix`, paced as a round; or why it
    /// waits.
    pub(super) fn rerun_pool(
        &mut self,
        pool: Option<String>,
        fix: &[String],
    ) -> std::result::Result<Option<String>, String> {
        let candidates = match &pool {
            Some(pool) => vec![pool.clone()],
            None => fix_pools(fix, self.config),
        };
        self.paced(pool, &candidates)
    }

    /// Reruns `repo`'s run `id` as `client`, paced
    /// as a round on `pool`, or where it names none, on the fix pools. A
    /// refusal, such as of a run too old to re-run, is said on its line and
    /// asked again only within [`RERUN_WINDOW_SECONDS`].
    pub(super) fn rerun(
        &mut self,
        client: &R,
        (repo, id): (&str, u64),
        pool: Option<String>,
        fix: &[String],
        jobs: RerunJobs,
    ) -> Result<String> {
        let pool = match self.rerun_pool(pool, fix) {
            Ok(pool) => pool,
            Err(why) => return Ok(format!("not re-run: {why}")),
        };
        if self.apply.is_none() {
            if let Some(pool) = &pool {
                self.rest.preview_pool_start(pool);
            }
            return Ok(RE_RUN.into());
        }
        self.writable(&format!("repos/{repo}/"))?;
        self.spend_write()?;
        let url = format!(
            "{API_ROOT}repos/{repo}/actions/runs/{id}/{}",
            jobs.endpoint()
        );
        if let Some(pool) = &pool {
            self.rest.preview_pool_start(pool);
        }
        let (status, body) = client.send("POST", &url, &json!({}))?;
        if !(200..300).contains(&status) {
            let message = body["message"].as_str().unwrap_or("message unavailable");
            return Ok(format!(
                "not re-run: GitHub HTTP status {status}: {message}"
            ));
        }
        Ok(RE_RUN.into())
    }
}
