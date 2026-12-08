//! `staleReviewReruns` (agent-board#1258): a fresh review of the bot's fork
//! PR whose review job asked for changes long ago, before that change request
//! is charged a fix round or a stop.
//!
//! What it stops is one old verdict spending rounds or a person's attention
//! on a head nobody looked at again. The fresh review is the head's own: on
//! the legacy route the verdict's `pull_request_target` run is re-run whole,
//! so the base-owned workflow reviews the same head again, as the base had
//! it at the run's first event, and [`within`] binds a verdict to the run's
//! latest attempt, so the old one stops counting; with `reviewPools` the job
//! is started again for the head from the default branch as it is now
//! ([`Pass::review_start`]). Only a counted change request of the job's is
//! refreshed, never an approval or the operator's verdict, and only once a
//! head: the request is claimed and reserved before it is sent, so one whose
//! answer was lost is not sent again. Once re-run, a head whose new attempt
//! ends with no review waits for one as any unreviewed head does.
//!
//! Not implemented: refreshing only a verdict that predates the repository's
//! current review task. There is no trusted read of the task's revision.
use super::*;
use comments::stamp;

/// What a reservation of a fresh review with `reviewPools` adds to the head
/// in its `review_head`, apart from the head's first start.
const STALE_KEY: &str = "stale";

impl<R: Rest, G: Transport> Pass<'_, R, G> {
    /// With [`PollPolicy::stale_review_reruns`], for the bot's fork PR
    /// `pull`, whose `decision` is a fix round, triage or stop, unheld, with
    /// no fix round in flight: where the verdict driving it is the review
    /// job's change request, counted by `review_run`, submitted more than
    /// `staleReviewHours` ago, `decision` becomes a fresh review
    /// ([`RE_REVIEW`]) of that run, which is returned; the pass's cap is
    /// counted where it is taken ([`Self::take_review`]). Once one was
    /// reserved for the head, it waits for that review a while, and then
    /// the superseded verdict no longer counts: a fresh review is asked for
    /// once a head. A run too old for GitHub to re-run is said in
    /// `decision`'s reason and left, and one created before the base last
    /// changed is left as it is ([`created_since_base`]). Not in
    /// a repository whose writes are the operator's ([`Config::held_in`]),
    /// where the step would be held for good, nor for an infrastructure
    /// stop, which is the supervisor's.
    pub(super) fn stale_review(
        &mut self,
        repo: &str,
        pull: &Value,
        (marker, comments): (&Marker, &[Value]),
        review_run: Option<&Value>,
        decision: &mut Decision,
    ) -> Result<Option<u64>> {
        let policy = &self.config.policy;
        let hours = policy.stale_review_hours;
        let pools = !policy.review_pools.is_empty();
        if policy.stale_review_reruns == 0
            || decision.infrastructure.is_some()
            || self.config.held_in(repo).is_some()
            || ordinary_reviews(self.config, repo)
            || !from_fork(pull, &self.config.bot)
            || labelled(pull)
            || is_held(pull)
            || operator_review_request(self.config, pull).is_some()
            || !truncated(pull).is_empty()
        {
            return Ok(None);
        }
        let (operator, job) = verdicts(pull, self.config);
        let (None, Some((Review::ChangesRequested, review))) = (operator, job) else {
            return Ok(None);
        };
        let Some(run) =
            review_run.filter(|run| review_run_matches(pull, review, Some(run), self.config))
        else {
            return Ok(None);
        };
        let Some(submitted) = timestamp(review["submittedAt"].as_str()) else {
            return Ok(None);
        };
        let id = run["id"].as_u64().context("review run has no id")?;
        // Without `reviewPools` only a `pull_request_target` run reviews
        // the head again when re-run.
        if self.now - submitted < time::Duration::hours(hours as i64)
            || (!pools && text(run, "/event") != REVIEW_EVENT)
        {
            return Ok(None);
        }
        let head = text(pull, "/headRefOid");
        // A fix that pushed this head may still be running: read last, as
        // only a refresh it would take needs it.
        if !older_than(self.now, marker.at.as_deref(), FIX_RUN_TIMEOUT_SECONDS)
            && self.prior_fix_running(marker, head)?.is_some()
        {
            return Ok(None);
        }
        if let Some(at) = self.stale_reserved(pull, comments) {
            // A verdict submitted after the reservation is the fresh one.
            let Some(at) = at.filter(|at| submitted < *at) else {
                return Ok(None);
            };
            if self.stale_pending(repo, pull, at)? {
                let why = format!(
                    "a fresh review of {} was requested for the review job's stale change request",
                    short(head)
                );
                replace(decision, step("wait", why).followed(Some(at)));
            } else if pools {
                // The fresh review's run is not the verdict's, so the
                // superseded verdict still counts there unless set aside.
                let why = format!(
                    "the fresh review of {} requested for the review job's stale change request gave no verdict",
                    short(head)
                );
                replace(decision, unreviewed(why));
            }
            return Ok(None);
        }
        // A run kept before its creation time was would never show it.
        let read;
        let run = if !pools && run["created_at"].is_null() {
            let url = format!("{API_ROOT}repos/{repo}/actions/runs/{id}");
            read = self.get_url(&url, slim_run, true)?.0;
            &read
        } else {
            run
        };
        // A rerun runs the workflow as it was at the run's first event:
        // one created before the base last changed would review against the
        // old base, yet its new attempt would pass the merge gate.
        if !pools && !created_since_base(pull, run) {
            return Ok(None);
        }
        let url = format!("https://github.com/{repo}/actions/runs/{id}");
        let created = timestamp(run["created_at"].as_str());
        if !pools
            && created.is_none_or(|at| (self.now - at).whole_seconds() >= GITHUB_RERUN_SECONDS)
        {
            decision.reason.push_str(&format!(
                "; the review job's change request is stale, but its run {url} is too old for GitHub to re-run"
            ));
            return Ok(None);
        }
        let since = format!(
            "the review job's change request was submitted at {}, over {hours} hours ago",
            stamp(submitted)?
        );
        let then = if pools {
            "so the review job starts for the head once more".to_owned()
        } else {
            format!("so its run {url} reviews the head once more")
        };
        let why = format!("{since}, {then} before a fix round or stop");
        replace(decision, step(RE_REVIEW, why));
        Ok(Some(id))
    }

    /// Why one more fresh review does not fit the pass's
    /// `staleReviewReruns`, shared by its stages where [`Caps`] are, and
    /// counted there as a held step.
    pub(super) fn stale_full(&self) -> Option<String> {
        let limit = (self.config.policy.stale_review_reruns).min(STALE_REVIEW_RERUN_LIMIT);
        let asked = self.caps.map_or(self.stale_review_reruns, |caps| {
            caps.stale_review_reruns.get()
        });
        if asked < limit {
            return None;
        }
        if let Some(caps) = self.caps {
            caps.hold();
        }
        Some("held by pr.staleReviewReruns".to_owned())
    }

    /// Counts a fresh review taken, or in a preview planned.
    pub(super) fn stale_taken(&mut self) {
        match self.caps {
            Some(caps) => caps
                .stale_review_reruns
                .set(caps.stale_review_reruns.get() + 1),
            None => self.stale_review_reruns += 1,
        }
    }

    /// When a fresh review of `pull`'s head was reserved, by the bot's
    /// marker or, where the pass that claimed it died before the marker,
    /// its claim; none where none was.
    fn stale_reserved(&self, pull: &Value, comments: &[Value]) -> Option<Option<OffsetDateTime>> {
        let head = text(pull, "/headRefOid");
        let bot = &self.config.bot;
        let marked = comments
            .iter()
            .filter(|c| text(c, "/user/login") == bot)
            .filter_map(|c| parse_marker(MARKER, text(c, "/body")))
            .find(|m| m["re_review"] == head)
            .map(|m| timestamp(m["re_review_at"].as_str()));
        marked.or_else(|| {
            [stale_from(head, false), stale_from(head, true)]
                .iter()
                .filter_map(|from| earliest_claim(comments, bot, from))
                .min_by_key(|(id, _)| *id)
                .map(|(_, at)| timestamp(at.as_deref()))
        })
    }

    /// Whether the fresh review reserved at `at` for `pull`'s head may still
    /// come: within [`REVIEW_START_SECONDS`] of the reservation, or with
    /// `reviewPools` while a run of the job for the head created since runs.
    /// On the legacy route the run being re-run no longer counts the old
    /// verdict ([`within`]), so only a rerun not yet begun is waited for.
    fn stale_pending(&mut self, repo: &str, pull: &Value, at: OffsetDateTime) -> Result<bool> {
        if (self.now - at).whole_seconds() < REVIEW_START_SECONDS {
            return Ok(true);
        }
        if self.config.policy.review_pools.is_empty() {
            return Ok(false);
        }
        // Unread runs are waited for: the fresh review may be among them.
        let Some(runs) = self.review_runs(repo)? else {
            return Ok(true);
        };
        Ok(runs.iter().any(|r| {
            reviews_head(pull, r, self.config)
                && r["status"] != "completed"
                && timestamp(r["created_at"].as_str()).is_some_and(|created| created >= at)
        }))
    }

    /// Why a fresh review decided for `pull` is not taken, read again just
    /// before its first write: closed, pushed to, retargeted, labelled or
    /// held, or reviewed since. GitHub has no conditional write, so what
    /// changes between this read and the request is not seen.
    pub(super) fn stale_admission(
        &mut self,
        repo: &str,
        pull: &Value,
        number: u64,
    ) -> Result<Option<String>> {
        let (owner, name) = repo.split_once('/').context("review repository")?;
        let current = self.read_pull(owner, name, number)?;
        let changed = current["state"] != "OPEN"
            || current["headRefOid"] != pull["headRefOid"]
            || current["baseRefName"] != pull["baseRefName"]
            || current["reviews"] != pull["reviews"]
            || current.pointer("/labels/pageInfo/hasNextPage") != Some(&Value::Bool(false));
        Ok(if changed || is_held(&current) || labelled(&current) {
            Some("pull request changed, was reviewed or is held".into())
        } else {
            operator_review_request(self.config, &current)
                .map(|hold| hold.reason(&current, &Marker::default()))
        })
    }

    /// Counts toward `wip` ([`Self::admits`]) a fresh review's rerun of
    /// `pull`'s head, `review_run`, that is still going: without
    /// `reviewPools` the review job's runs are otherwise outside it. Counted
    /// as the walk finds it, so before the deferred starts it bounds.
    pub(super) fn stale_running(
        &mut self,
        pull: &Value,
        comments: &[Value],
        review_run: Option<&Value>,
    ) {
        let policy = &self.config.policy;
        if policy.stale_review_reruns == 0 || !policy.review_pools.is_empty() {
            return;
        }
        let running = review_run.is_some_and(|run| {
            run["status"] != "completed" && reviews_head(pull, run, self.config)
        });
        if running && self.stale_reserved(pull, comments).is_some() {
            self.re_reviewing += 1;
        }
    }

    /// Re-runs the review job's run `id` whole for `pull`'s head, paced as a
    /// review rerun is on the fix pools `fix`. Claimed and reserved first,
    /// as a check rerun is ([`Self::rerun_checks`]): an overlapping pass
    /// loses the claim, and a later one finds the reservation, so a rerun
    /// whose answer was lost, or that GitHub refused, is never asked again.
    pub(super) fn stale_rerun(
        &mut self,
        repo: &str,
        pull: &Value,
        (marker, read): (&Marker, &[Value]),
        id: u64,
        fix: &[String],
    ) -> Result<String> {
        let candidates = fix_pools(fix, self.config);
        let pool = match self.paced(None, &candidates) {
            Ok(pool) => pool,
            Err(why) => return Ok(format!("not re-run: {why}")),
        };
        let number = pull["number"]
            .as_u64()
            .context("pull request has no number")?;
        let head = text(pull, "/headRefOid");
        let state = json!({"from": stale_from(head, false)});
        let claim = match self.claim(repo, number, marker, read, (state, STALE_REVIEW_OF))? {
            Ok(claim) => claim,
            Err((id, _)) => {
                return Ok(format!(
                    "not re-run: another pass claimed it in comment {id}"
                ));
            }
        };
        let mut reserved = Marker {
            re_review: Some(head.to_owned()),
            re_review_at: Some(self.now.format(&Rfc3339)?),
            ..marker.clone()
        };
        let text = format!(
            "Stale review: the review job's run {id} reviews this head once more; no later pass asks for another."
        );
        self.mark_claim(repo, claim, &mut reserved, &text, (marker, read))?;
        // Counted once asked for, whatever follows: an answer lost on the
        // way may still have re-run it.
        self.dispatched += 1;
        if let Some(pool) = &pool {
            self.rest.preview_pool_start(pool);
        }
        let rest = self.rest;
        let rerun = format!(
            "repos/{repo}/actions/runs/{id}/{}",
            RerunJobs::All.endpoint()
        );
        match self.send(rest, "POST", &rerun, json!({}), 0) {
            Ok(_) => Ok(RE_RUN.into()),
            Err(error) => match error.downcast_ref::<Refused>() {
                Some(refused) => Ok(format!("not re-run: {}", refused.message)),
                None => Err(error),
            },
        }
    }
}

/// `decision` replaced by `by`, keeping what the queue step recorded.
fn replace(decision: &mut Decision, by: Decision) {
    *decision = Decision {
        queue: decision.queue.take(),
        ..by
    };
}

/// What a fresh review's claim is a claim of, as its comment says.
const STALE_REVIEW_OF: &str = "Stale review rerun";

/// What a fresh review of `head` claims: with `reviewPools` the review
/// start's own claim under its distinct key ([`stale_key`]).
fn stale_from(head: &str, pools: bool) -> String {
    match pools {
        true => format!("{REVIEW}:{}", stale_key(head)),
        false => format!("{RE_REVIEW}:{head}"),
    }
}

/// The `review_head` key of a fresh review start of `head`, apart from the
/// head's first start ([`review_key`]).
pub(super) fn stale_key(head: &str) -> String {
    format!("{head}/{STALE_KEY}")
}
