//! `staleDays` (agent-board#325): a pull request of the bot's that the poll
//! stopped at, labelled `needs-human`, holds every board item that overlaps
//! it for as long as it stays open. Where it conflicts with its base or has
//! changes requested, and the operator has not acted on it for that many
//! days since the stop, the poll acts instead: fix round 1 where no fix round
//! ran before the stop, started and recorded as a round on the operator's
//! answer is ([`Pass::stop_round`]); else it closes the pull request.
//!
//! What it stops is a stale pull request holding its overlapping items
//! indefinitely, and only that: the operator acting at all keeps it theirs.
//! The operator acted where they commented or submitted any review since
//! the stop, a bare approval included, pushed (the head is not the one
//! stopped at) or put the label on themselves (its newest `labeled` event is
//! not the bot's). The round's
//! marker counts it, so a stop after it is a close: one round per pull
//! request, unless a person resets it. The close posts a stop first, so a
//! pull request someone reopens is not closed again for that many days.
//!
//! `needs-human` cannot tell a stop no one looked at from one that waits on
//! a decision, so a pull request also labelled [`HOLD_LABEL`] is never acted
//! on here, however long it waits (agent-board#562).
//!
//! A stop that requested the operator's review instead of the label
//! (`assignHolds`) holds the same, and is closed the same way
//! ([`Pass::requested_stale`], agent-board#1390). The close's stop is not
//! one that requested it, so reopened, it waits on that review; pushed to,
//! [`Pass::stop_lapse`] releases it as it would the stop it closed for.
use super::*;
use comments::stamp;

/// The most days `staleDays` may be.
pub const STALE_DAYS_LIMIT: u64 = 30;

/// What a stale stop's round needs: its brief, and the bot's `labeled` event
/// it takes the label off by.
pub(super) struct Stale {
    pub(super) brief: String,
    pub(super) labelled: Value,
}

pub(super) enum RequestedClose {
    Capped(String),
    /// Not closed, and whether the close's fresh reads still found the
    /// review request holding it, open on the stop's head.
    Declined(String, bool),
    Closed(String),
    Preview,
}

impl<R: Rest, G: Transport> Pass<'_, R, G> {
    /// The stale step for `pull`, whose newest marker is `stop`, or none: a
    /// decision, `fix` (round 1) or `close`. Nothing is read before the stop
    /// is old enough.
    pub(super) fn stale(
        &mut self,
        repo: &str,
        pull: &Value,
        checks: &Checks,
        (stop, comments): (&Marker, &[Value]),
    ) -> Result<Option<(Decision, Stale)>> {
        let days = self.config.policy.stale_days;
        let head = text(pull, "/headRefOid");
        let Some(at) = stopped_at(stop, comments) else {
            return Ok(None);
        };
        // A partial read is left alone, as `decide` waits on one: a review
        // past those read, such as the operator's approval, could outweigh
        // the change request the read ends on. A hold is a person's
        // (agent-board#562): silence there is not leave to act.
        if days == 0
            || stop.missing_data_run.is_some()
            || (self.config.policy.run_reports && stop.reported_run.is_some())
            || !stop.stopped
            || !labelled(pull)
            || is_held(pull)
            || !is_harness(pull, self.config)
            || stop.sha.as_deref() != Some(head)
            || self.now - at < time::Duration::days(days as i64)
            || !truncated(pull).is_empty()
        {
            return Ok(None);
        }
        let Some((why, review)) = self.stale_why(repo, pull, false)? else {
            return Ok(None);
        };
        let number = pull["number"]
            .as_u64()
            .context("pull request has no number")?;
        if !self
            .said_or_reviewed(repo, number, comments, true, at)?
            .is_empty()
        {
            return Ok(None);
        }
        let labelled = self.labelled(repo, number, false)?;
        if text(&labelled, "/actor/login") != self.config.bot {
            return Ok(None);
        }
        let since = format!(
            "{why}, and {} has not acted on it in the {days} days since the poll stopped on {}",
            self.config.operator,
            stamp(at)?
        );
        let decision = if stop.rounds > 0 {
            step(
                "close",
                format!("{since}, after a fix round, so it is closed"),
            )
        } else {
            Decision {
                round: Some(1),
                ..step("fix", format!("{since}, so it gets a fix round"))
            }
        };
        Ok(Some((
            decision,
            Stale {
                brief: fix_task(
                    repo,
                    pull,
                    checks,
                    review,
                    (1, self.config.policy.fix_rounds()),
                ),
                labelled: labelled["id"].clone(),
            },
        )))
    }

    /// Why `pull` is stale where it is, and the review job's change request
    /// for its brief: it conflicts with its base or has changes requested.
    /// `on_base`, a change request counts only where it was given against
    /// the current base ([`reviewed_on_base`]).
    fn stale_why<'p>(
        &mut self,
        repo: &str,
        pull: &'p Value,
        on_base: bool,
    ) -> Result<Option<(String, Option<&'p str>)>> {
        // The review job's verdict counts only by its run, which a held
        // pull request's decision does not read.
        let review_run = match review_run_id(pull, self.config) {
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
        let review = match head_review(pull, self.config, review_run.as_ref()) {
            Some((Review::ChangesRequested, body))
                if !on_base || reviewed_on_base(pull, self.config, review_run.as_ref()) =>
            {
                Some(body)
            }
            _ => None,
        };
        let base = text(pull, "/baseRefName");
        let why = match (pull["mergeable"] == CONFLICTING, review) {
            (true, Some(_)) => format!("conflicts with {base} and review requested changes"),
            (true, None) => format!("conflicts with {base}"),
            (false, Some(_)) => "review requested changes".into(),
            (false, None) => return Ok(None),
        };
        Ok(Some((why, review)))
    }

    /// The stale step for `pull` where its newest marker, `stop`, requested
    /// the operator's review instead of labelling it (`assignHolds`), which
    /// holds it before [`Self::stale`] is reached: the close and its outcome,
    /// or none. The request must still be
    /// the bot's, as [`Self::stop_lapse`] checks it, with the same gates as
    /// a labelled stop's otherwise, but changes requested must be on the
    /// current base. It gets no fix round: one would need the
    /// request off, which releases the stop with fresh rounds instead. One
    /// `--max-writes` step.
    ///
    /// A close whose stop was written but not the close itself (the stop's
    /// `requested_close`) is finished on a later pass within `staleDays` of
    /// that stop, with the same gates read from it, where the pull request
    /// was not closed since (and so reopened by a person).
    pub(super) fn requested_stale(
        &mut self,
        repo: &str,
        pull: &Value,
        (stop, comments): (&Marker, &[Value]),
    ) -> Result<Option<(Decision, RequestedClose)>> {
        let days = self.config.policy.stale_days;
        let head = text(pull, "/headRefOid");
        let operator = self.config.operator.clone();
        let Some(at) = stopped_at(stop, comments) else {
            return Ok(None);
        };
        let requested = comments
            .iter()
            .find(|c| c["id"].as_u64() == stop.id)
            .is_some_and(|c| text(c, "/body").contains(&format!("{operator}{REQUESTED_STOP}")));
        let resumed = stop.requested_close;
        if days == 0
            || !(requested || resumed)
            || stop.missing_data_run.is_some()
            || (self.config.policy.run_reports && stop.reported_run.is_some())
            || !stop.stopped
            || pull["isDraft"] != false
            || !stall_labels_clear(pull)
            || !is_harness(pull, self.config)
            || !self.config.writes_in(repo)
            || self.config.held_in(repo).is_some()
            || stop.sha.as_deref() != Some(head)
            || resumed != (self.now - at < time::Duration::days(days as i64))
            || review_hold(self.config, pull) != Some(ReviewHold::Pending)
        {
            return Ok(None);
        }
        let number = pull["number"]
            .as_u64()
            .context("pull request has no number")?;
        // Checks past the first page are read as a labelled stop's are.
        let (owner, name) = repo.split_once('/').context("repository")?;
        let mut pull = pull.clone();
        self.more_checks(owner, name, number, &mut pull)?;
        let pull = &pull;
        if !truncated(pull).is_empty() {
            return Ok(None);
        }
        // A change request from before a retarget says nothing of the new
        // base, where the pull request may be clean.
        let Some((why, _)) = self.stale_why(repo, pull, true)? else {
            return Ok(None);
        };
        if !self
            .said_or_reviewed(repo, number, comments, true, at)?
            .is_empty()
            || !self.requested_by_bot(repo, number, at)?
        {
            return Ok(None);
        }
        let reason = if resumed {
            let events = self.paged(
                &format!("repos/{repo}/issues/{number}/events?per_page=100"),
                true,
            )?;
            if events.iter().any(|e| {
                matches!(e["event"].as_str(), Some("closed" | "reopened"))
                    && timestamp(e["created_at"].as_str()).is_none_or(|t| t >= at)
            }) {
                return Ok(None);
            }
            format!(
                "{why}, and the poll stopped on {} to close it, so it is closed",
                stamp(at)?
            )
        } else {
            let after = if stop.rounds > 0 {
                ", after a fix round"
            } else {
                ""
            };
            format!(
                "{why}, and {operator} has not reviewed it in the {days} days since the poll stopped on {} and requested their review{after}, so it is closed",
                stamp(at)?
            )
        };
        // A claim already on the stop makes the close decline, so neither
        // mode plans it. One older than a run whose marker never came is
        // a person's to clear: the poll does not take it as abandoned.
        if let Some((id, at)) = earliest_claim(comments, &self.config.bot, &claim_from(stop)) {
            let done = if older_than(self.now, at.as_deref(), FIX_RUN_TIMEOUT_SECONDS) {
                format!(
                    "not closed: comment {id} claimed it and was never recorded; delete that comment to let the poll close it"
                )
            } else {
                format!("not closed: another pass went first, in comment {id}")
            };
            return Ok(Some((
                step("close", reason),
                RequestedClose::Declined(done, true),
            )));
        }
        if let Some(held) = self.caps.and_then(|caps| caps.check(Kind::Write)) {
            return Ok(Some((step("close", reason), RequestedClose::Capped(held))));
        }
        let before = self.writes;
        let done = self
            .apply
            .is_some()
            .then(|| self.close(repo, pull, (stop, &reason), None, resumed));
        // Counted before an error goes on, as the labelled step's are: a
        // close whose stop was written counts though its close failed.
        if let Some(caps) = self.caps
            && (self.apply.is_none() || self.writes > before)
        {
            caps.count(Kind::Write);
        }
        let outcome = match done.transpose()? {
            Some((done, held)) if done.starts_with("not ") => RequestedClose::Declined(done, held),
            Some((done, _)) => RequestedClose::Closed(done),
            None => RequestedClose::Preview,
        };
        Ok(Some((step("close", reason), outcome)))
    }

    /// Close `pull`, a stale stop's, after a stop that says why: reopened, it
    /// is `staleDays` from that stop before the poll acts on it again.
    ///
    /// The close is claimed from the stop, as a reset's or an answer's round
    /// is, so of those one goes on: a round claimed first keeps it open.
    /// Before the claim it reads again what the operator acts by: the hold
    /// ([`HOLD_LABEL`]) and the label,
    /// still on and last put on by the bot (`labelled`), and the comments,
    /// both without the cache; the head, the newest marker and what they said
    /// since the stop, reviews without text included. A stop that requested
    /// the operator's review, with no `labelled` event, needs the request
    /// still pending and still the bot's instead of the label. GitHub
    /// has no conditional write, so one who acts between those reads and the
    /// close is not seen. `resumed`, `stop` is the close's own, so only the
    /// close is written. With what it did, whether it declined after those
    /// reads found the label or request still holding it.
    pub(super) fn close(
        &mut self,
        repo: &str,
        pull: &Value,
        (stop, reason): (&Marker, &str),
        labelled: Option<&Value>,
        resumed: bool,
    ) -> Result<(String, bool)> {
        let number = pull["number"]
            .as_u64()
            .context("pull request has no number")?;
        let head = stop.sha.clone().context("the stop has no head")?;
        if let Some(labelled) = labelled {
            let events = self.paged(
                &format!("repos/{repo}/issues/{number}/events?per_page=100"),
                true,
            )?;
            let label = events.iter().rfind(|e| {
                matches!(e["event"].as_str(), Some("labeled" | "unlabeled"))
                    && e["label"]["name"] == LABEL
            });
            if labelled.is_null()
                || label.is_none_or(|e| e["event"] != "labeled" || e["id"] != *labelled)
            {
                return Ok((
                    format!("not closed: {LABEL} was taken off or put on again"),
                    false,
                ));
            }
        }
        let fresh = self.get(&format!("repos/{repo}/pulls/{number}"))?;
        if fresh["state"] != "open" || text(&fresh, "/head/sha") != head {
            return Ok((
                "not closed: it was pushed to or closed meanwhile".into(),
                false,
            ));
        }
        if fresh["labels"].as_array().is_some_and(|l| holds(l)) {
            return Ok((format!("not closed: labelled {HOLD_LABEL}"), false));
        }
        let operator = self.config.operator.clone();
        let requested = || {
            nodes(&fresh, "/requested_reviewers")
                .iter()
                .any(|r| text(r, "/login").eq_ignore_ascii_case(&operator))
        };
        if labelled.is_none() && !requested() {
            return Ok((
                format!("not closed: {operator}'s review request was removed meanwhile"),
                false,
            ));
        }
        let comments = self.paged(
            &format!("repos/{repo}/issues/{number}/comments?per_page=100"),
            true,
        )?;
        let at = stopped_at(stop, &comments).context("the stop is not among the comments")?;
        if find_marker(&comments, &self.config.bot).id != stop.id
            || !self
                .said_or_reviewed(repo, number, &comments, true, at)?
                .is_empty()
            || labelled.is_none() && !self.requested_by_bot(repo, number, at)?
        {
            return Ok((
                format!(
                    "not closed: {} or another pass acted on it meanwhile",
                    self.config.operator
                ),
                true,
            ));
        }
        if resumed {
            return Ok((self.patch_closed(repo, number)?, false));
        }
        // The marker over the claim and the close are kept from the budget.
        let state = json!({"from": claim_from(stop), "close": true, "sha": head});
        let of = format!("Stale close of `{}`", short(&head));
        let claim = match self.claim_reserved(repo, number, stop, &comments, (state, &of, 2))? {
            Ok(claim) => claim,
            Err((id, _)) => {
                return Ok((
                    format!("not closed: another pass went first, in comment {id}"),
                    true,
                ));
            }
        };
        let mut closed = Marker {
            rounds: stop.rounds,
            sha: stop.sha.clone(),
            stopped: true,
            queue: stop.queue.clone(),
            continued_before: stop.continued_here(),
            requested_close: labelled.is_none(),
            ..Marker::default()
        };
        self.mark_claim(
            repo,
            claim,
            &mut closed,
            &format!(
                "The poll closed this pull request: {reason}. Its overlapping items are no longer held by it. {}",
                match labelled {
                    Some(_) => format!(
                        "Reopen it to keep it: the poll leaves it to a person for another {} days.",
                        self.config.policy.stale_days
                    ),
                    None => format!(
                        "Reopen it to keep it: the poll leaves it to {operator}'s requested review."
                    ),
                }
            ),
            (stop, &comments),
        )?;
        Ok((self.patch_closed(repo, number)?, false))
    }

    fn patch_closed(&mut self, repo: &str, number: u64) -> Result<String> {
        let rest = self.rest;
        self.send(
            rest,
            "PATCH",
            &format!("repos/{repo}/pulls/{number}"),
            json!({"state": "closed"}),
            0,
        )?;
        Ok("closed".into())
    }
}

/// When `stop` was posted, where it is among `comments`.
pub(super) fn stopped_at(stop: &Marker, comments: &[Value]) -> Option<OffsetDateTime> {
    comments
        .iter()
        .find(|c| c["id"].as_u64() == stop.id)
        .and_then(|c| timestamp(c["created_at"].as_str()))
}
