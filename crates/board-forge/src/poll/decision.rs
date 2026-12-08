//! The decision for one pull request and what a pass reports of it.

use super::*;

#[derive(Debug, PartialEq)]
pub struct Decision {
    /// skip, wait, continue, fix, rebase, refund, retitle, merge, update,
    /// needs-human, answer (the operator's answer to `needs-human`,
    /// [`comments`]), review rerun or run rerun.
    pub action: &'static str,
    pub reason: String,
    pub round: Option<u64>,
    /// The merge queue state the step records in the marker when it is taken.
    pub queue: Option<QueueState>,
    /// Who advances a wait, and when the followed work began, where known.
    pub waiting: WaitReason,
    /// Controller-owned category, never inferred from diagnostic prose.
    pub infrastructure: Option<crate::stop::Cause>,
    /// A stop because the marker's completed run left the head unchanged,
    /// whose reason [`PollPolicy::stop_reasons`] quotes. A step that replaces
    /// the stop, such as a broken stack's, does not carry it.
    pub empty_run: bool,
    /// A fix round counted after the marker's completed run left the head
    /// unchanged ([`next_round`]), which [`PollPolicy::run_reports`] can hold.
    pub counted: bool,
    /// This decision came from exhausting the ordinary fix-round budget, or
    /// from [`PollPolicy::stop_repeated_empty`] ending it early.
    pub fix_limit: bool,
    /// Exhaustion of a review fix, not of a rebase, continuation or queue retry.
    pub(super) fix_exhausted: bool,
}

/// Wait semantics decided by the poll, independent of diagnostic wording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitReason {
    Person,
    Unreviewed,
    Followed {
        since: Option<OffsetDateTime>,
    },
    /// A known, overlapping entry in this repository's merge queue.
    Queue {
        blocker: u64,
    },
}

impl Decision {
    pub(super) fn infrastructure(mut self, cause: crate::stop::Cause) -> Self {
        self.infrastructure = Some(cause);
        self
    }

    /// An empty round is infrastructure only when the poll started it on its
    /// own. An operator's answer or comments that pushed nothing is theirs,
    /// whatever ended the run; so is a stale stop's round, whose close
    /// ([`stale`]) needs the operator's label to stay on.
    pub(super) fn empty_round(mut self, config: &Config, marker: &Marker) -> Self {
        // Classify the exhausted no-new-head stop wherever the run was checked.
        self.fix_limit =
            !marker.answering && !marker.continuing && !marker.rebasing && marker.fix_limit(config);
        if marker.answering || !marker.comments.is_empty() {
            self
        } else {
            self.infrastructure(crate::stop::Cause::EmptyFix)
        }
    }

    pub(super) fn empty_run(mut self) -> Self {
        self.empty_run = true;
        self
    }

    pub(super) fn followed(mut self, since: Option<OffsetDateTime>) -> Self {
        self.waiting = WaitReason::Followed { since };
        self
    }
}

pub(super) fn unreviewed(reason: impl Into<String>) -> Decision {
    Decision {
        waiting: WaitReason::Unreviewed,
        ..step("wait", reason)
    }
}

/// What taking a decision's step spends of a capped pass ([`caps`]), or
/// none for a step that writes nothing (skip, wait). Any other step is a
/// write, an action added later included, so that a cap fails safe: it is
/// checked against `--max-writes` before its first write, never left out.
pub(super) fn step_kind(action: &str) -> Option<Kind> {
    match action {
        "skip" | "wait" => None,
        "fix" | "continue" | "rebase" | "answer" | "triage" | RUN_RERUN | REVIEW => {
            Some(Kind::Dispatch)
        }
        // merge, update, refund, needs-human, retitle and a review rerun.
        _ => Some(Kind::Write),
    }
}

pub(super) fn step(action: &'static str, reason: impl Into<String>) -> Decision {
    Decision {
        action,
        reason: reason.into(),
        round: None,
        queue: None,
        waiting: WaitReason::Person,
        infrastructure: None,
        empty_run: false,
        counted: false,
        fix_limit: false,
        fix_exhausted: false,
    }
}

/// What a removal from the merge queue asks of the poll; see [`Pass::removal`].
#[derive(Debug, PartialEq)]
pub enum Removal {
    /// A trusted known flake waits for its named fix, not for a person.
    Wait(String),
    /// None that the marker has not seen, or one that needs nothing (a merge,
    /// or the head's own failure, which is a failed check).
    None,
    /// Not the head's own failure: it goes back in, within the tries.
    Retry(String),
    /// A reason the poll does not know, such as a person's removal.
    Stop(String),
}

/// [`decide`]'s step for a pull request whose merge queue the poll owns: an
/// approved green head that a removal took out goes back in (counted, with
/// why) until `tries` are used, and then to a human. A merge, fix or stop
/// records `state` too, so the removal it saw is not read as new by the next
/// pass, and a merge records the head it queues.
pub fn queue_step(
    decision: Decision,
    removal: Removal,
    mut state: QueueState,
    tries: u64,
) -> Decision {
    let stop = |reason: String, state: QueueState| Decision {
        queue: Some(state),
        ..step("needs-human", reason)
    };
    match (decision.action, removal) {
        (_, Removal::Wait(why)) => Decision {
            queue: Some(state),
            ..step("wait", why).followed(None)
        },
        ("merge", Removal::Retry(why)) if state.tries >= tries => {
            state.reasons.push(why);
            let reasons = state.reasons.join("; ");
            stop(
                format!(
                    "removed from the merge queue {} times at {} ({reasons})",
                    state.reasons.len(),
                    short(&state.head)
                ),
                state,
            )
        }
        ("merge", Removal::Retry(why)) => {
            state.tries += 1;
            let reason = format!(
                "{}; re-queue {} of {tries}, after {why}",
                decision.reason, state.tries
            );
            state.reasons.push(why);
            state.queued = Some(state.head.clone());
            Decision {
                reason,
                queue: Some(state),
                ..decision
            }
        }
        // The first enqueue is recorded too, so that its removal is charged
        // to this head ([`Pass::removal`]).
        ("merge", Removal::None) => {
            state.queued = Some(state.head.clone());
            Decision {
                queue: Some(state),
                ..decision
            }
        }
        // Before a fix too: a person's removal is not answered by a fix round,
        // which would leave the removal seen and so the queue to the poll.
        (
            "merge" | "fix" | "rebase" | "continue" | "triage" | "triage-grant",
            Removal::Stop(why),
        ) => stop(format!("{why}, which the poll does not retry"), state),
        // Nor by a supervisor hold: any unrecognised removal, not only a
        // person's, would be left seen by its release, and so queued again
        // without the operator. Only the cause is cleared: the stop keeps what
        // it records of the round, such as a stalled head's receipt.
        ("needs-human", Removal::Stop(why)) if decision.infrastructure.is_some() => Decision {
            reason: format!("{}; {why}, which the poll does not retry", decision.reason),
            queue: Some(state),
            infrastructure: None,
            ..decision
        },
        ("fix" | "rebase" | "needs-human" | "triage", _) => Decision {
            queue: Some(state),
            ..decision
        },
        _ => decision,
    }
}

/// A rerun keeps its creation time but starts a new attempt. Missing or invalid
/// attempt timestamps fall back to creation, never to this pass's clock.
pub(super) fn run_wait_since(run: &Value) -> Option<OffsetDateTime> {
    timestamp(run["created_at"].as_str()).max(timestamp(run["run_started_at"].as_str()))
}

pub(super) fn supervisor_text(cause: crate::stop::Cause, reason: &str) -> String {
    format!(
        "{}[{}] {reason}; tracking pending.",
        crate::stop::SUPERVISOR_PREFIX,
        cause.name()
    )
}

/// Unicode bidirectional formatting characters, which `char::is_control`
/// misses: in a run's excerpt they could visually reorder the bot's text.
pub(super) fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// A run can explain its stop, but must not mint poll markers, mentions or
/// Markdown links in the bot's comment, or reorder its text. The excerpt,
/// with its ellipsis, takes at most `bytes`.
pub(super) fn fix_reason_excerpt(message: &str, bytes: usize) -> Option<String> {
    use std::fmt::Write as _;

    const ELLIPSIS: &str = "…";
    let limit = bytes.saturating_sub(ELLIPSIS.len());
    let mut excerpt = String::new();
    for c in message
        .split_whitespace()
        .flat_map(|word| word.chars().chain([' ']))
    {
        if c.is_control() || is_bidi_control(c) {
            continue;
        }
        let before = excerpt.len();
        if c == '@' {
            excerpt.push('＠');
        } else if c.is_ascii_punctuation() && !matches!(c, ',' | '-' | '/' | '(' | ')' | '\'') {
            let _ = write!(excerpt, "&#{};", u32::from(c));
        } else {
            excerpt.push(c);
        }
        if excerpt.len() > limit {
            excerpt.truncate(before);
            excerpt.push_str(ELLIPSIS);
            break;
        }
    }
    let excerpt = excerpt.trim_end();
    (limit > 0 && !excerpt.is_empty()).then(|| excerpt.to_owned())
}

/// The step for a head the marker's run was started for, fix or continuation:
/// wait for it, or hand a run that is over and left the head as it was to a
/// human. Only one that succeeded gets the grace for its push to show.
///
/// A run that failed while a broker outage was open (`outages`) is not the
/// pull request's failure: it waits out the outage, then its round is given
/// back (`refund`) for the next pass to start again. An open outage that
/// covers the run comes first, so its round does not start again while that
/// outage lasts; a later, separate outage is not waited for.
pub(super) fn started(
    config: &Config,
    marker: &Marker,
    (fix_run, outages): (Option<&Value>, &Outages),
    head: &str,
    why: &str,
    now: OffsetDateTime,
) -> Decision {
    let round = marker.round_name();
    let since = timestamp(marker.at.as_deref()).max(fix_run.and_then(run_wait_since));
    if let Some(run) = fix_run.filter(|r| r["status"] == "completed") {
        let conclusion = run["conclusion"].as_str().unwrap_or("null");
        let url = format!(
            "https://github.com/{}/actions/runs/{}",
            config.dispatch_repo,
            marker.run.unwrap_or_default()
        );
        let mut charged = String::new();
        if conclusion != "success" {
            match outages {
                Outages::Read(windows) => {
                    let at = timestamp(run["updated_at"].as_str());
                    let mut covering: Vec<&Window> = windows
                        .iter()
                        .filter(|w| {
                            at.is_some_and(|at| w.from <= at && w.to.is_none_or(|to| at <= to))
                        })
                        .collect();
                    covering.sort_by_key(|w| w.to.is_some());
                    // The operator's comments a round was started on stay
                    // handled ([`comments`]), so its retry would not be theirs.
                    if !marker.comments.is_empty() && !covering.is_empty() {
                        charged =
                            "; a round on the operator's comments is not given back for an outage"
                                .into();
                    } else if let Some(window) = covering.first() {
                        let ended = format!(
                            "{round}'s run {url} ended ({conclusion}) during the broker outage {}",
                            window.issue
                        );
                        return match window.to {
                            None => step("wait", format!("{ended}{OUTAGE_OPEN}"))
                                .followed(since.max(Some(window.from))),
                            Some(_) => {
                                step("refund", format!("{ended}, so the round is given back"))
                            }
                        };
                    }
                }
                Outages::Unread(error) => {
                    charged = format!("; the broker outages could not be read ({error})");
                }
                Outages::Off => {}
            }
            // Its first attempt only, so a run that fails again is the
            // person's ([`PollPolicy::reruns`]).
            if config.policy.reruns
                && !(config.policy.unstall && marker.rebasing)
                && conclusion == RERUN_CONCLUSION
                && run["run_attempt"].as_u64() == Some(1)
                && rerun_window(now, run)
            {
                return step(
                    RUN_RERUN,
                    format!(
                        "{round}'s run {url} ended ({conclusion}) and pushed no new head for {}, so its failed jobs run once more ({why})",
                        short(head)
                    ),
                );
            }
        }
        if conclusion != "success"
            || older_than(now, run["updated_at"].as_str(), FIX_RUN_GRACE_SECONDS)
        {
            // A missing replacement is still rebase work, not a review fix.
            // Retry only within the same configured rebase budget.
            if config.policy.unstall
                && marker.rebasing
                && !marker.answering
                && marker.rebased < config.policy.rebase_rounds
            {
                let round = marker.rebased + 1;
                return Decision {
                    round: Some(round),
                    ..step(
                        "rebase",
                        format!("{round} after {url} pushed no new head; fresh rebase run"),
                    )
                };
            }
            let again = match run["run_attempt"].as_u64() {
                Some(attempt) if attempt > 1 => " again after a rerun",
                _ => "",
            };
            return step(
                "needs-human",
                format!(
                    "{round} is blocked: its run {url} ended ({conclusion}){again} and pushed no new head for {} ({why}){charged}",
                    short(head)
                ),
            )
            .empty_round(config, marker)
            .empty_run();
        }
    }
    if marker.run.is_none() && older_than(now, marker.at.as_deref(), FIX_RUN_TIMEOUT_SECONDS) {
        return step(
            "needs-human",
            format!(
                "the run of {round} for {} ended without changing the head ({why})",
                short(head)
            ),
        )
        .empty_round(config, marker);
    }
    step("wait", format!("{round}{RUNNING}{}", short(head))).followed(since)
}

pub(super) fn recoverable_auto_merge(config: &Config, pull: &Value) -> bool {
    config.policy.recover_auto_merge_queue
        && config.ours(text(pull, "/baseRepository/nameWithOwner"))
        && pull["state"] == "OPEN"
        && pull["isDraft"] == false
        && pull["mergeStateStatus"] == "CLEAN"
        // A removal during this auto-merge request means GitHub did queue
        // it. Do not turn first admission into a retry on every pass.
        && timestamp(pull["autoMergeRequest"]["enabledAt"].as_str()).is_some_and(|enabled| {
            pull["timelineItems"]["nodes"].as_array().is_some_and(|events| {
                events.last().is_none_or(|event| {
                    timestamp(event["createdAt"].as_str()).is_some_and(|removed| removed < enabled)
                })
            })
        })
        && pull.get("mergeQueueEntry").is_some_and(Value::is_null)
        && !text(pull, "/headRefOid").is_empty()
}

/// The skip of a pull request auto-merge has left out of the merge queue for
/// longer than [`AUTO_MERGE_STALL_SECONDS`], since it was enabled and since
/// the head's last commit or review; [`decide`] says it only where the pass
/// would merge the pull request itself. A read-only diagnostic: the pass
/// still leaves auto-merge to GitHub.
fn stalled_auto_merge(pull: &Value, now: OffsetDateTime) -> Option<String> {
    let enabled = timestamp(pull["autoMergeRequest"]["enabledAt"].as_str())?;
    let since = moved_at(pull).map_or(enabled, |moved| moved.max(enabled));
    if (now - since).whole_seconds() <= AUTO_MERGE_STALL_SECONDS
        || !pull["mergeQueueEntry"].is_null()
    {
        return None;
    }
    let mut reason = format!(
        "{AUTO_MERGE_STALLED}{}m but not queued: head {}, mergeStateStatus {}",
        (now - enabled).whole_minutes(),
        short(text(pull, "/headRefOid")),
        text(pull, "/mergeStateStatus")
    );
    // Only a removal during this auto-merge request says GitHub queued it.
    if let Some(removal) = nodes(pull, "/timelineItems/nodes")
        .last()
        .filter(|r| timestamp(r["createdAt"].as_str()).is_some_and(|at| at >= enabled))
    {
        let why = text(removal, "/reason");
        reason.push_str(&format!(
            ", last removed from the merge queue: {}",
            if why.is_empty() {
                "no reason given"
            } else {
                why
            }
        ));
        let commit = text(removal, "/beforeCommit/oid");
        if !commit.is_empty() {
            reason.push_str(&format!(" at {}", short(commit)));
        }
    }
    Some(reason)
}

/// A fix round the poll started whose run failed or pushed no new head is
/// charged to the fix budget and followed by the next fix round rather than
/// stopped for the operator (agent-board#1294): the failure is usually
/// mechanical, such as a hand-back its check refused. Only a spent budget
/// stops, as do the diagnostic round, a round an operator directed, whose
/// empty result is theirs to judge, and a cancelled run, as cancelling is how
/// a person stops one. Rebase rounds keep their own rules.
pub(super) fn next_round(
    config: &Config,
    marker: &Marker,
    fix_run: Option<&Value>,
    decision: Decision,
) -> Decision {
    let round = marker.rounds + 1;
    let rounds = config.policy.fix_rounds();
    if decision.action != "needs-human"
        || !decision.empty_run
        || fix_run.is_none_or(|run| run["conclusion"] == "cancelled")
        || marker.rebasing
        || marker.diagnosed
        || marker.answering
        || marker.continuing
        || !marker.comments.is_empty()
        || round > rounds
    {
        return decision;
    }
    // With `stopRepeatedEmpty`, a second empty round on one head ends the
    // rounds as a spent budget does, so that the stalled-head receipt and
    // recovery triage take it (agent-board#1169).
    if let Some(before) = marker
        .empty_before
        .filter(|_| config.policy.stop_repeated_empty)
    {
        return Decision {
            fix_limit: true,
            reason: format!(
                "{}; fix round {}'s run https://github.com/{}/actions/runs/{before} pushed nothing for it either, so no more rounds on this head",
                decision.reason,
                marker.rounds.saturating_sub(1),
                config.dispatch_repo
            ),
            ..decision
        };
    }
    Decision {
        round: Some(round),
        counted: true,
        ..step(
            "fix",
            format!(
                "{}; counted, so fix round {round} of {rounds}",
                decision.reason
            ),
        )
    }
}

/// The one step for a pull request, as poll.cjs's `decide`, except that the
/// verdict is the review of the head rather than a status and a comment.
/// `fix_run` is the marker's run when the marker names one for this head;
/// `review_run` the run of [`review_run_id`]; `outages` what the pass read of
/// the broker's outages, where `fix_run` failed.
pub fn decide(
    config: &Config,
    pull: &Value,
    checks: &Checks,
    marker: &Marker,
    (fix_run, review_run): (Option<&Value>, Option<&Value>),
    outages: &Outages,
    now: OffsetDateTime,
) -> Decision {
    if labelled(pull) {
        return step("skip", format!("labelled {LABEL}"));
    }
    if !pull["mergeQueueEntry"].is_null() {
        return step("skip", QUEUED).followed(None);
    }
    let auto_merge = !pull["autoMergeRequest"].is_null();
    // Auto-merge does not refresh a branch. Only action-first own-space
    // maintenance may look past it, on a freshly approved behind/dirty head.
    let auto_refresh = auto_merge
        && config.policy.action_first
        && config.ours(text(pull, "/baseRepository/nameWithOwner"))
        && matches!(text(pull, "/mergeStateStatus"), BEHIND | "DIRTY")
        && review_at_head(pull, config, review_run) == Some(Review::Approved);
    let recover = recoverable_auto_merge(config, pull);
    if auto_merge && !auto_refresh && !recover {
        let reason = stalled_auto_merge(pull, now)
            .filter(|_| {
                decide_followup(
                    config,
                    pull,
                    checks,
                    marker,
                    (fix_run, review_run),
                    outages,
                    now,
                )
                .action
                    == "merge"
            })
            .unwrap_or_else(|| AUTO_MERGE.into());
        return step("skip", reason).followed(None);
    }
    let mut decision = decide_followup(
        config,
        pull,
        checks,
        marker,
        (fix_run, review_run),
        outages,
        now,
    );
    if recover {
        // Auto-merge is already on: recover admission, not the PR itself.
        if decision.action != "merge" {
            return step("skip", AUTO_MERGE).followed(None);
        }
        decision.reason.push_str("; auto-merge has not queued it");
    }
    decision
}

pub(super) fn decide_followup(
    config: &Config,
    pull: &Value,
    checks: &Checks,
    marker: &Marker,
    (fix_run, review_run): (Option<&Value>, Option<&Value>),
    outages: &Outages,
    now: OffsetDateTime,
) -> Decision {
    let head = text(pull, "/headRefOid");
    let base = text(pull, "/baseRefName");
    let auto_merge = !pull["autoMergeRequest"].is_null();
    let partial = truncated(pull);
    if !partial.is_empty() {
        return step(
            "wait",
            format!(
                "more {} than one query reads; not decided on part of them",
                partial.join(", ")
            ),
        );
    }
    if let Some(hold) = review_hold(config, pull) {
        return step("skip", hold.reason(pull, marker));
    }
    // `stopped` is what needs-human wrote next to the label, so with the label
    // gone someone took it off: that asks for fresh rounds, on this head too.
    // Only the bot's own marker is read, and taking a label off needs triage
    // access, so it is not a visitor's to ask for.
    let reset = marker.stopped;
    let fresh = marker.reset();
    let marker = if reset { &fresh } else { marker };
    let continued_here = marker.continued_here();
    // The answer may say to close this PR. Its old green head is not evidence
    // that the instruction was carried out. Even a changed head must wait for
    // the recorded run to succeed; no run id waits until timeout, then stops.
    // A successful answer with no new head deliberately returns to a person.
    // A stale stop's round ([`stale`]) is held to the same, on no comments.
    if marker.answering
        && !(marker.sha.as_deref().is_some_and(|sha| sha != head)
            && fix_run.is_some_and(|r| r["status"] == "completed" && r["conclusion"] == "success"))
    {
        let why = if marker.comments.is_empty() {
            "the stale stop's round pending"
        } else {
            "operator answer pending"
        };
        return started(config, marker, (fix_run, outages), head, why, now);
    }
    let merge_only = config
        .policy
        .merge_authors
        .iter()
        .any(|a| a == text(pull, "/author/login"));
    let harness = !merge_only && is_harness(pull, config);
    let not_ours = "not a pull request from the bot's fork, left to its author";
    let review = review_at_head(pull, config, review_run);
    let mut failing = Vec::new();
    if review == Some(Review::ChangesRequested) {
        failing.push("review requested changes".to_owned());
    }
    let [before, after] = FAILED_CHECK;
    failing.extend(
        checks
            .failed
            .iter()
            .map(|(name, _)| format!("{before}{name}{after}")),
    );
    if pull["mergeable"] == CONFLICTING || (auto_merge && pull["mergeStateStatus"] == "DIRTY") {
        failing.push(format!("conflicts with {base}"));
    }
    if placeholder_commits(pull) {
        failing.push("a commit subject is the harness placeholder".into());
    }
    // A draft is a checkpoint now that agentic-job opens complete work ready
    // (agentic-job#691): it is continued before anything else, as its checks
    // and review are of unfinished work. Green checks are not evidence of
    // completion and do not authorize taking a draft out of draft.
    let draft = pull["isDraft"].as_bool().unwrap_or(false);
    let midstream = harness && draft && no_merge(config, pull);
    if harness && draft {
        match checkpoint(pull) {
            // Only the outermost message, which is ours: the JSON error under
            // it quotes the agent's text, which is not for the bot to post.
            Err(error) => {
                return step(
                    "needs-human",
                    format!("a draft whose checkpoint is unreadable ({error})"),
                );
            }
            Ok(None) => {}
            Ok(Some(at)) => {
                let why = format!("its checkpoint says {}", at.reason);
                let rounds = config.policy.continuation.rounds;
                // With `unstall`, one fresh round on another pool before a
                // person is asked to take the draft over (#666); it counts as
                // the round past the last, so it is given once.
                let refit = |stuck: &str| Decision {
                    action: "continue",
                    reason: format!("{stuck}, so a fresh continuation round on another pool"),
                    round: Some(rounds + 1),
                    queue: None,
                    waiting: WaitReason::Person,
                    infrastructure: None,
                    empty_run: false,
                    counted: false,
                    fix_limit: false,
                    fix_exhausted: false,
                };
                let refits = !config.policy.agent_recovery
                    && config.policy.unstall
                    && rounds > 0
                    && marker.continued <= rounds;
                if marker.sha.as_deref() == Some(head) {
                    let decision = started(config, marker, (fix_run, outages), head, &why, now);
                    if refits && marker.continuing && decision.action == "needs-human" {
                        return refit(&decision.reason);
                    }
                    return decision;
                }
                if refits && marker.continued == rounds {
                    return refit(&format!(
                        "{rounds} of {rounds} continuation rounds used and {} is still a draft ({why})",
                        short(head)
                    ));
                }
                let used = if config.policy.agent_recovery {
                    marker.checkpoint_rounds_used()
                } else {
                    marker.continued
                };
                if used >= rounds {
                    return recovery::exhausted(
                        config,
                        format!(
                            "{used} of {rounds} continuation rounds used and {} is still a draft ({why})",
                            short(head)
                        ),
                    );
                }
                let round = marker.continued + 1;
                return Decision {
                    action: "continue",
                    reason: format!("continuing (round {round}): {why}"),
                    round: Some(round),
                    queue: None,
                    waiting: WaitReason::Person,
                    infrastructure: None,
                    empty_run: false,
                    counted: false,
                    fix_limit: false,
                    fix_exhausted: false,
                };
            }
        }
    }
    let unfinished = undescribed(pull);
    let completed = (marker.continuing || marker.rounds > 0)
        && !marker.rebasing
        && marker.sha.as_deref().is_some_and(|sha| sha != head);
    if config.policy.unstall && harness && !unfinished.is_empty() && !completed {
        if marker.sha.as_deref() == Some(head) {
            let decision = started(
                config,
                marker,
                (fix_run, outages),
                head,
                "unfinished work",
                now,
            );
            if decision.action != "needs-human" || !marker.continuing {
                return decision;
            }
        }
        if marker.continued < config.policy.continuation.rounds {
            return Decision {
                round: Some(marker.continued + 1),
                ..step(
                    "continue",
                    format!(
                        "{}; finish the work and write its title and description",
                        unfinished.join(" and ")
                    ),
                )
            };
        }
    }
    if !failing.is_empty() {
        let why = failing.join(", ");
        if !harness {
            return step("skip", format!("{why}; {not_ours}"));
        }
        if marker.sha.as_deref() == Some(head) {
            let decision = started(config, marker, (fix_run, outages), head, &why, now);
            return next_round(config, marker, fix_run, decision);
        }
        // A conflict alone is mechanical, even before review. Keep it out of
        // the review-fix budget, but never retry beyond its own bounded budget.
        let rebases = config.policy.rebase_rounds;
        let conflict_only = failing.len() == 1 && pull["mergeable"] == CONFLICTING;
        let approved = if review == Some(Review::Approved) {
            "approved"
        } else if midstream {
            "a midstream draft"
        } else {
            "not approved"
        };
        if conflict_only && rebases > 0 {
            if marker.rebased >= rebases {
                return recovery::exhausted(
                    config,
                    format!(
                        "{rebases} rebase rounds used and {} still conflicts with {base}",
                        short(head)
                    ),
                )
                .infrastructure(crate::stop::Cause::StaleBase);
            }
            let round = marker.rebased + 1;
            return Decision {
                action: "rebase",
                reason: format!("{why}; {approved}, so rebase round {round} of {rebases}"),
                round: Some(round),
                queue: None,
                waiting: WaitReason::Person,
                infrastructure: None,
                empty_run: false,
                counted: false,
                fix_limit: false,
                fix_exhausted: false,
            };
        }
        // The diagnostic round is one more, counted in `rounds` as the next
        // fix round, so it is claimed and recorded like one and runs once;
        // it ends the rounds whatever their budget became since.
        let (pool, rounds) = (&config.policy.diagnostic_pool, config.policy.fix_rounds());
        if !config.policy.agent_recovery
            && marker.rounds == rounds
            && !marker.diagnosed
            && !pool.is_empty()
        {
            return Decision {
                action: "fix",
                reason: format!("{why}; {rounds} fix rounds used, so a diagnostic round on {pool}"),
                round: Some(rounds + 1),
                queue: None,
                waiting: WaitReason::Person,
                infrastructure: None,
                empty_run: false,
                counted: false,
                fix_limit: false,
                fix_exhausted: false,
            };
        }
        if marker.rounds >= rounds || marker.diagnosed {
            let used = if marker.diagnosed {
                format!(
                    "{} fix rounds and a diagnostic round",
                    marker.rounds.saturating_sub(1)
                )
            } else {
                format!("{} fix rounds", marker.rounds)
            };
            return Decision {
                fix_limit: marker.fix_limit(config),
                fix_exhausted: review == Some(Review::ChangesRequested),
                ..recovery::exhausted(
                    config,
                    format!("{used} used and {} still fails ({why})", short(head)),
                )
            };
        }
        return Decision {
            action: "fix",
            reason: if reset {
                if config.policy.assign_holds {
                    format!("{why}; the operator hold was released, so the rounds start again")
                } else {
                    format!("{why}; {LABEL} was removed, so the rounds start again")
                }
            } else {
                why
            },
            round: Some(marker.rounds + 1),
            queue: None,
            waiting: WaitReason::Person,
            infrastructure: None,
            empty_run: false,
            counted: false,
            fix_limit: false,
            fix_exhausted: false,
        };
    }
    let unwritten = undescribed(pull);
    if !unwritten.is_empty() {
        let what = unwritten.join(" and ");
        // Do not replace an author's description from an unreviewed or
        // unchanged head. Both continuations and fixes can finish partial
        // work; a rebase alone is not evidence that the work was completed.
        let completed = (marker.continuing || marker.rounds > 0)
            && !marker.rebasing
            && marker.sha.as_deref().is_some_and(|sha| sha != head);
        if harness
            && (config.policy.continuation.retitle || config.policy.unstall)
            && completed
            && !draft
            && head_description(pull).is_some()
        {
            if review != Some(Review::Approved) || !checks.pending.is_empty() {
                return step(
                    "wait",
                    format!("{what}; waiting for approval and green checks before retitling"),
                );
            }
            return step(
                "retitle",
                format!(
                    "{what}; a later round completed it, so its approved head commit's message is its title and description"
                ),
            );
        }
        return if harness {
            step(
                "needs-human",
                format!(
                    "{what}; write the title and description (and see that the work is whole) before removing the label"
                ),
            )
        } else {
            step("skip", format!("{what}; {not_ours}"))
        };
    }
    // On a midstream fork every pull request stays a draft, and only the
    // operator promotes it; its rounds above run as anywhere else, and a
    // clean, green one waits for that promotion rather than a label, which
    // would stop its later rounds (agent-board#628). One that says it is
    // unfinished or untested is not ready to promote: with
    // `continuation.untested` it is continued, as a checkpoint draft is,
    // within the same rounds; without, it waits for the operator.
    if midstream {
        if let Some(why) = untested(pull, continued_here) {
            if config.policy.continuation.untested.is_none() {
                return step("wait", UNTESTED_WAIT);
            }
            if marker.sha.as_deref() == Some(head) {
                return started(config, marker, (fix_run, outages), head, &why, now);
            }
            let rounds = config.policy.continuation.rounds;
            if marker.continued >= rounds {
                return recovery::exhausted(
                    config,
                    format!(
                        "{why}; {} of {rounds} continuation rounds used",
                        marker.continued
                    ),
                );
            }
            let round = marker.continued + 1;
            return Decision {
                round: Some(round),
                ..step(
                    "continue",
                    format!("{why}, so continuation round {round} of {rounds}"),
                )
            };
        }
        return if !checks.pending.is_empty() {
            checks.pending_decision()
        } else if pull["mergeable"] != "MERGEABLE" {
            step("wait", format!("{MERGEABILITY}{base} not known yet")).followed(None)
        } else {
            step("wait", PROMOTE_WAIT)
        };
    }
    // agentic-job marks complete work ready itself, so a draft of ours with
    // no checkpoint says nothing of how to go on: a person marks it ready or
    // continues it. Marking it ready on green checks, as before, would send
    // unfinished work to review and the merge queue.
    // `readyFirstPartyDrafts` only replaces this fallback, after every
    // recovery path above has passed it by; what it refuses stays here.
    if draft {
        return if !checks.runner_timeouts.is_empty() {
            checks.pending_decision()
        } else if harness && first_party_draft(config, pull) && !placeholder_commits(pull) {
            match draft_readiness_hold(pull) {
                Some(why) => draft_handoff(why),
                None if marker.sha.as_deref() == Some(head)
                    && fix_run.is_none_or(|run| run["conclusion"] != "success") =>
                {
                    draft_handoff(UNSUCCESSFUL_DRAFT_ROUND)
                }
                None => step("ready", "first-party bot draft has no checkpoint").followed(None),
            }
        } else if harness {
            step(
                "needs-human",
                "a draft with no checkpoint; mark it ready if the work is complete",
            )
        } else {
            step("skip", format!("draft, {not_ours}"))
        };
    }
    // The bot's own pull request from a branch of the base repository, or
    // of a fork it does not own: only the operator's review counts there,
    // and it gets no fix round, so no verdict of the review job's moves it.
    // Waiting as for a verdict hid that (tracker#968, whose job requested
    // changes); it is left to a person, as its failures are.
    if !harness && !merge_only && review.is_none() {
        let why = match job_verdict(pull) {
            Some((Review::ChangesRequested, _)) => {
                "the review job's change request does not count".to_owned()
            }
            _ => format!("only {}'s counts", config.operator),
        };
        return step("skip", format!("{NO_REVIEW}, and {why}: {not_ours}"));
    }
    match review {
        Some(Review::Approved) => {}
        Some(Review::Withheld) => return step("wait", WITHHELD_WAIT),
        _ => return unreviewed(NO_REVIEW),
    }
    // Every merge and re-queue ([`queue_step`]) is this step's, so none passes
    // the label on the review job's approval alone.
    let operator_approved = matches!(verdicts(pull, config).0, Some((Review::Approved, _)));
    if needs_operator_approval(pull) && !operator_approved {
        return step(
            "wait",
            format!(
                "labelled {OPERATOR_APPROVAL_LABEL} (it or an issue it closes); it needs {}'s approval of the head",
                config.operator
            ),
        );
    }
    if let Some(touched) = operator_paths(config, pull)
        && !operator_approved
    {
        return step(
            "wait",
            format!(
                "{OPERATOR_PATHS_WAIT}{touched}; it needs {}'s approval of the head",
                config.operator
            ),
        );
    }
    if !checks.pending.is_empty() {
        return checks.pending_decision();
    }
    // GitHub works mergeability out again after every push to either side; an
    // answer that is not in yet is neither a conflict nor a go-ahead.
    if pull["mergeable"] != "MERGEABLE" {
        return step("wait", format!("{MERGEABILITY}{base} not known yet")).followed(None);
    }
    // A stacked pull request merged into its lower one's branch would carry
    // its change into that one's unreviewed head; it waits to be retargeted
    // ([`Pass::stacked`]). An unread default branch is not the base either.
    let default = text(pull, "/baseRepository/defaultBranchRef/name");
    if default.is_empty() {
        return step(
            "wait",
            "the default branch is not known; merged only into it",
        );
    }
    if base != default {
        return step(
            "wait",
            format!("its base {base} is not the default branch {default}; merged only into that"),
        );
    }
    if auto_merge && pull["mergeStateStatus"] == BEHIND {
        return if no_merge(config, pull) {
            step(
                "wait",
                "pr.noMerge: merging into this base repository is disabled",
            )
        } else if harness
            || (merge_only && config.policy.unstall && pull["isCrossRepository"] == false)
        {
            step(
                "update",
                "behind auto-merge PR; refresh its branch before auto-merge can proceed",
            )
        } else {
            step("skip", format!("behind {base}, left to its author"))
        };
    }
    // With `reruns`, a head behind its new base, as a stacked one is once the
    // one below it merged, is rebased onto it ([`UPDATE`]), and the new head's
    // push asks the review job for a review against it. Otherwise nothing
    // asks it to run again. Route a stale job approval separately from an
    // operator verdict, which the supervisor cannot renew on their behalf.
    if !reviewed_on_base(pull, config, review_run) {
        let why =
            format!("approved before its base became {base}; the head needs a review against it");
        if harness && config.policy.reruns && pull["mergeStateStatus"] == BEHIND {
            return step("update", format!("{why}, so it is rebased onto {base}"));
        }
        if harness
            && config.policy.supervisor_holds
            && !operator_approved
            && base_changed(pull).flatten().is_some()
        {
            return step(
                "needs-human",
                "automated approval is for an earlier base; the head needs a new review",
            )
            .infrastructure(crate::stop::Cause::StaleReview);
        }
        return step(if harness { "needs-human" } else { "wait" }, why);
    }
    // Approval on a midstream fork can mean consent to promote upstream,
    // not to land on the fork. Keep this after rounds and review holds, and
    // before the single merge decision that also feeds queue retries.
    if no_merge(config, pull) {
        return step(
            "wait",
            "pr.noMerge: merging into this base repository is disabled",
        );
    }
    if harness && matches!(verdicts(pull, config).0, Some((Review::Approved, _))) {
        step("merge", format!("approved by the operator at {head}"))
    } else {
        step("merge", "review approved and checks green")
    }
}

/// The fields of an event the pass reads; the rest is not kept in the state.
pub(super) fn slim_event(event: &Value) -> Value {
    let payload = &event["payload"];
    json!({
        "id": event["id"],
        "type": event["type"],
        "actor": {"login": event["actor"]["login"]},
        "payload": {
            "action": payload["action"],
            "ref": payload["ref"],
            "number": payload["issue"]["number"].as_u64().or(payload["pull_request"]["number"].as_u64()),
            "review": payload["review"]["state"],
            "label": payload["label"]["name"],
        },
    })
}

/// The fields of a review job's run that [`review_run_matches`] reads.
pub(super) fn slim_run(run: &Value) -> Value {
    json!({
        "id": run["id"],
        "path": run["path"],
        "event": run["event"],
        "head_sha": run["head_sha"],
        "head_branch": run["head_branch"],
        "display_title": run["display_title"],
        "status": run["status"],
        "run_started_at": run["run_started_at"],
        "updated_at": run["updated_at"],
        "repository": {"full_name": run["repository"]["full_name"]},
    })
}

/// A run list's runs, each [`slim_run`] and what [`Pass::review_rerun`]
/// reads besides.
pub(super) fn slim_runs(list: &Value) -> Value {
    let runs = list["workflow_runs"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let slim = |run: &Value| {
        let mut slim = slim_run(run);
        for key in ["conclusion", "run_attempt", "created_at", "workflow_id"] {
            slim[key] = run[key].clone();
        }
        slim
    };
    json!({"workflow_runs": runs.iter().map(slim).collect::<Vec<_>>()})
}

/// A repository's comments, each with what [`Pass::review_reservations`]
/// reads.
pub(super) fn slim_reservations(list: &Value) -> Value {
    let comments = list.as_array().map_or(&[][..], Vec::as_slice);
    let slim = |c: &Value| {
        json!({
            "user": {"login": c["user"]["login"]},
            "issue_url": c["issue_url"],
            "created_at": c["created_at"],
            "body": c["body"],
        })
    };
    comments.iter().map(slim).collect()
}

pub(super) fn events_url(repo: &str) -> String {
    format!("{API_ROOT}repos/{repo}/events?per_page={EVENTS_PAGE}")
}

pub(super) fn event_id(event: &Value) -> Option<u64> {
    event["id"].as_str()?.parse().ok()
}

/// One activity line, or none for an event that is not activity.
pub(super) fn describe(repo: &str, event: &Value, config: &Config) -> Option<String> {
    let login = text(event, "/actor/login");
    let role = if login == config.operator {
        "direction"
    } else if login == config.bot {
        "state"
    } else {
        return None;
    };
    let payload = &event["payload"];
    let kind = text(event, "/type");
    let what = match kind {
        "IssueCommentEvent" => "commented".to_owned(),
        "PullRequestReviewCommentEvent" => "commented on the diff".to_owned(),
        "PullRequestReviewEvent" => format!(
            "reviewed ({})",
            payload["review"]
                .as_str()
                .unwrap_or("unknown")
                .to_lowercase()
        ),
        "IssuesEvent" | "PullRequestEvent" => match payload["label"].as_str() {
            Some(label) => format!("{} {label}", text(payload, "/action")),
            None => text(payload, "/action").to_owned(),
        },
        "PushEvent" => {
            return Some(format!(
                "{repo} activity: {login} pushed {} ({role})",
                text(payload, "/ref")
            ));
        }
        _ => return None,
    };
    let number = payload["number"].as_u64()?;
    Some(format!("{repo}#{number} activity: {login} {what} ({role})"))
}

/// Read-only backpressure observations shared by the pass's poll phases.
#[derive(Clone, Default)]
pub(super) struct Pressure {
    pub(super) recovery: BTreeMap<String, overlap_recovery::Observations>,
    /// Cap waiters whose round scope the overlap diagnostic has yet to check.
    pub(super) scope_checks: Vec<(String, (String, String, u64), Value)>,
    /// Repositories this pass merged or queued a pull request in, or a
    /// preview would have: their census predates the base it leaves.
    pub(super) landed: BTreeSet<String>,
    /// The repairs this pass started, in any turn, and the head branches a
    /// run or branch update can push: a census naming either predates them.
    /// Judged only by the final census, so no later observation hides one.
    pub(super) started: Starts,
    /// The head branch of the pull request [`Pass::pull`] read last.
    pub(super) read: Option<Branch>,
    pub(super) open: BTreeMap<String, Vec<Value>>,
    pub(super) files: BTreeMap<(String, u64), Option<BTreeSet<String>>>,
    pub(super) stopped: BTreeMap<(String, u64), bool>,
    pub(super) landing: BTreeMap<(String, u64), Landing>,
}

/// With `pr.landableFirst`, how close an older bot PR is to landing.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Landing {
    Approved,
    /// Not approved, after at most one fix round: the next can approve it.
    OneRound,
    /// Its read failed: it still holds, as it would without the option.
    Unread,
    /// It cannot land soon, and why.
    Not(String),
}

impl Landing {
    pub(super) fn why(&self) -> &str {
        match self {
            Self::Approved => "approved",
            Self::OneRound => "at most one fix round in",
            Self::Unread => "unread",
            Self::Not(why) => why,
        }
    }
}

/// A pull request's head branch: its lowercased repository and ref.
pub(crate) type Branch = (String, String);

pub(crate) fn head_branch(pull: &Value) -> Branch {
    (
        text(pull, "/headRepository/nameWithOwner").to_ascii_lowercase(),
        text(pull, "/headRefName").to_owned(),
    )
}

/// The runs a pass started, or a preview would have: the items each went
/// out for and, where its start read them, the head branches each can push.
#[derive(Clone, Default)]
pub(crate) struct Starts {
    pub(crate) items: BTreeSet<(String, u64)>,
    pub(crate) branches: BTreeSet<Branch>,
}

impl Pressure {
    /// Runs started on pull requests after their observation, by this poll
    /// or the enclosing pass: that evidence no longer says a repair stalls.
    pub(super) fn started(&mut self, started: &Starts) {
        self.started.items.extend(
            started
                .items
                .iter()
                .map(|(repo, number)| (repo.to_ascii_lowercase(), *number)),
        );
        self.started
            .branches
            .extend(started.branches.iter().cloned());
    }
}

/// The result of one pass.
#[derive(Clone, Default)]
pub struct Outcome {
    pub(super) pressure: Pressure,
    pub(crate) overlap: Option<PendingOverlap>,
    pub(crate) open_pr_counts: BTreeMap<String, usize>,
    pub(crate) approved_read: bool,
    pub(crate) decided: BTreeSet<(String, u64)>,
    pub(crate) preview_merges: usize,
    pub(super) updated: BTreeSet<(String, String)>,
    pub(super) deferred: Vec<Deferred>,
    pub(super) review_intake: reviews::Intake,
    pub(super) supplemental_retry: Option<comments::SupplementalRetry>,
    // Transfer the census and its accounting together: re-reading runs cannot
    // recover slots reserved by claims whose runs are not listed yet.
    pub(super) review_runs: BTreeMap<String, Option<Vec<Value>>>,
    pub(super) review_unread: Option<String>,
    pub(crate) approved_cut: Option<String>,
    /// Fenced maintainer report, printed verbatim by the CLI in a dry run.
    pub maintainer_report: Option<String>,
    pub lines: Vec<String>,
    /// Receipt data keyed by its decision line's index in `lines`.
    pub stalled_heads: BTreeMap<usize, Value>,
    pub errors: usize,
    pub failed_operations: Vec<String>,
    pub activity: usize,
    pub in_flight: usize,
    /// The runs this pass started, which a caller counts against its capacity.
    pub dispatched: usize,
    /// The pull requests this pass merged or added to a merge queue.
    pub merged: usize,
    /// The review job's runs an earlier pass started that still run, outside
    /// the caller's workflow, which a caller counts against its capacity too:
    /// every one listed, a superseded head's included, and each start
    /// reserved whose run is not listed yet ([`Pass::review_runs`]).
    pub reviewing: usize,
    /// The followed pull requests whose step waits on the operator
    /// ([`operator_wait`]).
    pub waits: Vec<Wait>,
    /// The step this pass decided for each followed pull request of the
    /// bot it decided one for.
    pub steps: Vec<Stepped>,
    /// The pull requests, repository lower case, whose stop lapse
    /// `--max-writes` or `stopLapses` held back: a held step, though their
    /// own step waits on the operator ([`Pass::stop_lapse`]).
    pub(crate) lapses_held: BTreeSet<(String, u64)>,
    /// Merge-queue decisions for the pass, including non-bot merge authors.
    pub(crate) queue_observations: BTreeMap<(String, u64), QueueObservation>,
    /// The base of each wait or skip a base push can change.
    pub(crate) base_observations: BTreeMap<(String, u64), BaseObservation>,
    /// The followed repositories, lower case, of which this pass decided no
    /// step for some pull request: outside its envelope, or a read that
    /// failed. Any of those may wait on the operator too.
    pub undecided: BTreeSet<String>,
    /// The followed repositories, lower case, whose walk the request share
    /// cut off before it began: each gets a line saying it was not reached
    /// unless the pass decided a step for one of its pull requests after all.
    pub(crate) unreached: BTreeSet<String>,
    /// The followed repositories, lower case, and how many of their pull
    /// requests this pass left unvisited as unchanged
    /// ([`PollPolicy::changed`]); unlike `undecided`, their walk finished.
    pub unchanged: BTreeMap<String, usize>,
    /// The state to keep for the next pass; its interval is the next gap.
    pub state: State,
}

/// A hosted poll's census, awaiting checks that may use only the resources
/// left after the enclosing pass has finished ordinary forge work.
#[derive(Clone)]
pub(crate) struct PendingOverlap {
    pub(super) pressure: Pressure,
    pub(super) history: overlap_recovery::History,
    pub(super) followed: BTreeSet<String>,
}

impl PendingOverlap {
    pub(crate) fn finish<R: Rest, G: Transport>(
        self,
        (rest, graphql): (&R, &G),
        config: &Config,
        now: OffsetDateTime,
        (undecided, started): (&BTreeSet<String>, &Starts),
        lines: &mut Vec<String>,
    ) -> overlap_recovery::History {
        let Some(hours) = config.policy.overlap_recovery_hours else {
            return BTreeMap::new();
        };
        let mut pass = Pass::new(rest, graphql, config, now);
        pass.pressure = self.pressure;
        pass.followed = self.followed;
        // The enclosing pass's final stage owns the remaining budget. A cut
        // in the PR stage affects only the repositories it left undecided.
        pass.remaining = usize::MAX;
        pass.check_overlap_scope(undecided, lines);
        pass.pressure.started(started);
        overlap_recovery::advance(
            &pass.pressure,
            &self.history,
            (undecided, lines),
            (&config.dispatch_repo, &config.operator, &config.bot),
            hours,
            now,
        )
    }
}

impl Outcome {
    pub(super) fn failure(&mut self, reason: String) {
        self.errors += 1;
        self.failed_operations.push(reason.clone());
        self.lines.push(reason);
    }

    pub(super) fn error(&mut self, operation: &str, error: &anyhow::Error) {
        self.error_line(operation, error, format!("{operation} error: {error:#}"));
    }

    pub(super) fn error_line(&mut self, operation: &str, error: &anyhow::Error, line: String) {
        if crate::pass::budget_spent(error) {
            self.lines.push(format!("{operation} deferred: budget"));
        } else {
            self.failure(line);
        }
    }

    /// Pending reviews have not passed the full census/WIP admission yet.
    pub(crate) fn hold_deferred_reviews(&mut self) {
        for review in &self.deferred {
            if let Some(step) = review.at.1.and_then(|i| self.steps.get_mut(i)) {
                step.ran = false;
            }
            if let Some(line) = self.lines.get_mut(review.at.0) {
                *line = format!("{}; held: ordinary review census not reached", review.line);
            }
        }
    }
}

/// A followed pull request that waits on the operator, at the head the
/// pass read: `approve` (its approval of the head, under
/// [`OPERATOR_APPROVAL_LABEL`]), `withheld` (the review job withheld its
/// approval), `promote` (a clean, green midstream draft, [`PROMOTE_WAIT`]),
/// `untested` (a midstream draft that says it is untested, [`UNTESTED_WAIT`])
/// or `needs-human` (labelled so, stopped by this step, or a round outside
/// the fix bounds left to the operator).
#[derive(Clone, Debug, PartialEq)]
pub struct Wait {
    pub repository: String,
    pub number: u64,
    pub head: String,
    pub kind: &'static str,
    /// The step's reason.
    pub reason: String,
    pub review_bucket: Option<drafts::Assessment>,
    /// For an `approve` wait, what the pass read of it at `head`.
    pub approval: Option<approval::Evidence>,
}

/// The step a pass decided for a followed pull request of the bot, at the
/// head it read: what a caller reads to tell whether the pull request moves
/// by itself (the pass's blockers, agent-board#482).
#[derive(Clone, Debug, PartialEq)]
pub struct Stepped {
    pub repository: String,
    pub number: u64,
    pub head: String,
    /// [`Decision::action`] and its reason.
    pub action: &'static str,
    pub reason: String,
    /// Whether the step was taken, or in a preview would be: not held by
    /// `--max-dispatch` or `--max-writes`, nor turned down where it was
    /// taken (pacing, the poll's dispatch limit, a merge GitHub refused,
    /// another pass first: `not …`). A wait or a skip takes nothing.
    pub ran: bool,
    /// When the head was committed or last reviewed, the later, where
    /// either reads.
    pub moved_at: Option<OffsetDateTime>,
    /// The decision's typed wait semantics, including its start clock.
    pub waiting: WaitReason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QueueObservation {
    Waiting(u64),
    HeldMerge,
}

/// The base branch of a wait or skip a base push can change without moving
/// the pull request's `updated_at` (agent-board#1075), and the pull
/// request's `baseRefOid`: a snapshot from its last head push, not the
/// branch's tip, which the pass prefers where it read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BaseObservation {
    pub(crate) base: String,
    pub(crate) oid: String,
}

#[derive(Default)]
pub(super) struct PullObservations {
    pub(super) stalled_head: Option<Value>,
    pub(super) queue: Option<QueueObservation>,
    pub(super) base: Option<BaseObservation>,
    /// The line of a stop [`Pass::stop_lapse`] released, before the PR's own.
    pub(super) stop_lapse: Option<String>,
    /// Whether a cap held that lapse back ([`Outcome::lapses_held`]).
    pub(super) stop_lapse_held: bool,
}

/// How a [`Stepped`] pull request goes on, as one that waits on it sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Its step was taken this pass: it moved.
    Moving,
    /// It waits on what the poll follows by itself: a round's run, checks,
    /// mergeability, the merge queue, an outage, a check rerun or the
    /// review job's run. Such a wait may still last, which a caller bounds.
    Waiting,
    /// Its step was not taken this pass: held by a cap or turned down.
    Held,
    /// Its head waits for a review the poll does not start ([`NO_REVIEW`]).
    Unreviewed,
    /// Only a person moves it: it is stopped or labelled, left to its
    /// author or the operator, waits on the operator's approval, or waits
    /// for anything the poll does not follow by itself.
    Person,
}

impl Stepped {
    pub fn progress(&self) -> Progress {
        match self.action {
            crate::stop::SUPERVISOR_LABEL => Progress::Waiting,
            "needs-human" => Progress::Person,
            "blocked" => Progress::Waiting,
            "skip" | "wait" => match self.waiting {
                WaitReason::Followed { .. } | WaitReason::Queue { .. } => Progress::Waiting,
                WaitReason::Unreviewed => Progress::Unreviewed,
                WaitReason::Person => Progress::Person,
            },
            _ if self.ran => Progress::Moving,
            _ => Progress::Held,
        }
    }

    /// A new round/claim on an old head is not already a stale wait.
    pub fn waiting_since(&self) -> Option<OffsetDateTime> {
        match self.waiting {
            WaitReason::Followed { since } => self.moved_at.max(since),
            _ => self.moved_at,
        }
    }
}

/// When `pull`'s head was committed or last reviewed, the later.
pub(super) fn moved_at(pull: &Value) -> Option<OffsetDateTime> {
    let committed = timestamp(pull["commits"]["nodes"][0]["commit"]["committedDate"].as_str());
    let reviewed = nodes(pull, "/reviews/nodes")
        .iter()
        .filter_map(|r| timestamp(r["submittedAt"].as_str()))
        .max();
    committed.max(reviewed)
}

/// Whether a labelled pull request as [`LABELLED_QUERY`] read it could be one
/// [`Pass::stale`] acts on: it conflicts, or may, or has a change request.
pub(super) fn may_be_stale(listed: &Value) -> bool {
    listed["mergeable"] != "MERGEABLE"
        || listed.pointer("/reviews/pageInfo/hasPreviousPage") != Some(&Value::Bool(false))
        || nodes(listed, "/reviews/nodes")
            .iter()
            .any(|r| r["state"] == "CHANGES_REQUESTED")
}

/// A comment [`PULL_QUERY`] read, as the REST list has it.
pub(super) fn rest_comment(node: &Value) -> Result<Value> {
    let id: u64 = text(node, "/fullDatabaseId")
        .parse()
        .context("a pull request comment has no id")?;
    Ok(json!({
        "id": id,
        "node_id": node["id"],
        "user": {"login": author_login(&node["author"]), "type": node["author"]["__typename"]},
        "body": node["body"],
        "created_at": node["createdAt"],
        "updated_at": node["updatedAt"],
    }))
}

/// What, if anything, `decision` for `pull` leaves waiting on the operator.
/// What the pass resolves by itself is not: a run, check, review or rerun
/// it waits for, a queue, or an answer it already acts on.
pub(super) fn operator_wait(
    config: &Config,
    pull: &Value,
    decision: &Decision,
) -> Option<&'static str> {
    let approval = format!("labelled {OPERATOR_APPROVAL_LABEL} ");
    match decision.action {
        "needs-human" => Some("needs-human"),
        "skip"
            if labelled(pull)
                || decision.reason.starts_with(LEFT_TO_OPERATOR)
                || (decision.waiting == WaitReason::Person
                    && review_hold(config, pull) == Some(ReviewHold::Pending)) =>
        {
            Some("needs-human")
        }
        "wait" if decision.reason == WITHHELD_WAIT => Some("withheld"),
        "wait"
            if decision.reason.starts_with(&approval)
                || decision.reason.starts_with(OPERATOR_PATHS_WAIT) =>
        {
            Some("approve")
        }
        "wait" if decision.reason == PROMOTE_WAIT => Some("promote"),
        "wait" if decision.reason == UNTESTED_WAIT => Some("untested"),
        "wait" if decision.reason.starts_with(recurring_blockers::WAIT_PREFIX) => {
            Some("needs-human")
        }
        _ => None,
    }
}

/// A review request holds all poll paths, including queue and stack recovery.
/// Missing or partial reads cannot release it and reset the fix budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReviewHold {
    Incomplete,
    Pending,
}

impl ReviewHold {
    pub(super) fn reason(self, pull: &Value, marker: &Marker) -> String {
        if self == Self::Incomplete {
            return "operator review requests not read whole".into();
        }
        // A bot-owned stop records what the pass did, not who requested the
        // review. In particular, the reviewer login is not requester evidence.
        let mut reason = "operator review pending; requester unknown".to_owned();
        if marker.stopped {
            let head = match marker.sha.as_deref() {
                Some(sha) if sha == text(pull, "/headRefOid") => "current head".to_owned(),
                Some(sha) => format!("older head {}", short(sha)),
                None => "unknown head".to_owned(),
            };
            reason.push_str(&format!("; pass stop recorded for {head}"));
            if let Some(id) = marker.id
                && let Some(url) = pull["url"].as_str().filter(|url| !url.is_empty())
            {
                reason.push_str(&format!(" ({url}#issuecomment-{id})"));
            }
        }
        reason
    }
}

pub(super) fn review_hold(config: &Config, pull: &Value) -> Option<ReviewHold> {
    if !config.policy.assign_holds {
        return None;
    }
    if pull.pointer("/reviewRequests/pageInfo/hasNextPage") != Some(&Value::Bool(false))
        || pull
            .pointer("/reviewRequests/nodes")
            .and_then(Value::as_array)
            .is_none()
    {
        return Some(ReviewHold::Incomplete);
    }
    nodes(pull, "/reviewRequests/nodes")
        .iter()
        .any(|request| {
            text(request, "/requestedReviewer/login").eq_ignore_ascii_case(&config.operator)
        })
        .then_some(ReviewHold::Pending)
}

pub(super) fn approval_only(
    pull: &Value,
    checks: &Checks,
    run: Option<&Value>,
    config: &Config,
) -> bool {
    truncated(pull).is_empty()
        && pull["state"] == "OPEN"
        && pull["isDraft"] == false
        && pull["mergeable"] == "MERGEABLE"
        && !is_held(pull)
        && checks.failed.is_empty()
        && checks.pending.is_empty()
        && matches!(job_verdict(pull), Some((Review::Approved, _)))
        && reviews_at_head(pull).iter().any(|review| {
            review["state"] == "APPROVED" && review_run_matches(pull, review, run, config)
        })
}

/// `task` with the midstream sentences where `repo` is a midstream fork the
/// pass read: what a fix run writes there is promoted unchanged.
pub(crate) fn midstream_task(policy: &PollPolicy, repo: &str, task: String) -> String {
    match policy
        .midstreams
        .iter()
        .any(|r| r.eq_ignore_ascii_case(repo))
    {
        true => task + &crate::promote::midstream_brief(repo, None),
        false => task,
    }
}

/// Whether merging into `pull`'s base repository is disabled.
pub(super) fn no_merge(config: &Config, pull: &Value) -> bool {
    let repository = text(pull, "/baseRepository/nameWithOwner");
    config
        .policy
        .no_merge
        .iter()
        .any(|r| r.eq_ignore_ascii_case(repository))
        // Publication approval authorizes upstream repair, not a fork merge.
        // This includes legacy promote.forks targets absent from pr.noMerge:
        // substituted upstream checks may describe a different rebased head.
        || config
            .policy
            .publication_forks
            .keys()
            .any(|r| r.eq_ignore_ascii_case(repository))
}

pub(super) fn first_party_draft(config: &Config, pull: &Value) -> bool {
    let repo = text(pull, "/baseRepository/nameWithOwner");
    config.policy.ready_first_party_drafts
        && pull["isDraft"] == true
        && is_harness(pull, config)
        && !config.policy.merge_authors.contains(&config.bot)
        && config.ours(repo)
        && !no_merge(config, pull)
        && !config
            .policy
            .midstreams
            .iter()
            .any(|r| r.eq_ignore_ascii_case(repo))
}

pub(super) const UNSUCCESSFUL_DRAFT_ROUND: &str =
    "draft round did not complete successfully; verify its hand-back before marking ready";

/// A first-party draft that readiness cannot release, short of a live round,
/// goes to the operator as it would without `readyFirstPartyDrafts`: a plain
/// wait would publish no ask for it.
pub(super) fn draft_handoff(why: &str) -> Decision {
    step(
        "needs-human",
        format!("a draft with no checkpoint, not marked ready: {why}"),
    )
}

/// Evidence needed on both the decision read and the final pre-write read.
pub(super) fn draft_readiness_hold(pull: &Value) -> Option<&'static str> {
    // The rule recovers drafts opened as drafts, not PRs deliberately taken
    // out of review. Even one conversion suffices; no actor attribution or
    // full timeline traversal is needed. Missing history cannot authorize it.
    if !pull["redrafts"]["nodes"]
        .as_array()
        .is_some_and(Vec::is_empty)
        || pull.pointer("/redrafts/pageInfo/hasPreviousPage") != Some(&Value::Bool(false))
    {
        return Some("pull request was converted to draft or its draft origin is unreadable");
    }
    let head = text(pull, "/headRefOid");
    let commit = &pull["commits"]["nodes"][0]["commit"];
    if head.is_empty()
        || commit["oid"] != head
        || !commit["message"].is_string()
        || !pull["title"].is_string()
        || !pull["body"].is_string()
    {
        return Some("draft checkpoint evidence was not read whole");
    }
    let message = text(commit, "/message");
    let (subject, body) = message.split_once('\n').unwrap_or((message, ""));
    if is_placeholder(subject.trim())
        || partial_handback(subject, body)
        || [text(pull, "/title"), text(pull, "/body"), message]
            .iter()
            .any(|text| says_untested(text).is_some())
    {
        return Some("draft hand-back says the work is unfinished or unverified");
    }
    if pull.pointer("/labels/pageInfo/hasNextPage") != Some(&Value::Bool(false))
        || !pull["labels"]["nodes"].is_array()
        || !pull.get("autoMergeRequest").is_some_and(Value::is_null)
        || !pull.get("mergeQueueEntry").is_some_and(Value::is_null)
        || is_held(pull)
        || dependencies::draft_hold_label(pull)
    {
        return Some("draft is held or its hold evidence was not read whole");
    }
    None
}

pub(super) fn queue_only(policy: &PollPolicy, repository: &str) -> bool {
    policy
        .queue_only_repository
        .as_deref()
        .is_some_and(|r| r.eq_ignore_ascii_case(repository))
}

/// Which of `pr.operatorPaths` `pull` changes, named for its wait: none
/// where it changes none of them. Changed files past those read may be any,
/// so they count as one. GraphQL gives no previous filename for a rename;
/// conservatively hold every rename because its source could be protected.
pub(super) fn operator_paths(config: &Config, pull: &Value) -> Option<String> {
    let protected = &config.policy.operator_paths;
    if protected.is_empty() {
        return None;
    }
    let Some(changed) = changed(pull) else {
        return Some("its changed files were not all read".into());
    };
    for file in nodes(pull, "/files/nodes") {
        match file["changeType"].as_str() {
            Some("ADDED" | "MODIFIED" | "DELETED" | "COPIED" | "CHANGED" | "UNCHANGED") => {}
            Some("RENAMED") => {
                return Some("it renames a file whose previous path is unknown".into());
            }
            _ => return Some("its file change types were not all read".into()),
        }
    }
    let covers = |gate: &str, path: &str| match gate.strip_suffix('/') {
        Some(dir) => path.strip_prefix(dir).is_some_and(|r| r.starts_with('/')),
        None => path == gate,
    };
    let mut touched = BTreeSet::new();
    for path in &changed {
        for entry in protected {
            // Every entry keeps its literal path meaning, so a gate on a path
            // containing `#/` that predates exemptions only gains a gate.
            if covers(entry, path) {
                touched.insert(path.as_str());
            }
            let (file, pointer) = operator_keys::selector(entry);
            if pointer.is_some()
                && covers(file, path)
                && pull[operator_keys::UNCHANGED][file] != true
            {
                touched.insert(path.as_str());
            }
        }
    }
    (!touched.is_empty()).then(|| {
        format!(
            "it changes {}",
            touched.into_iter().collect::<Vec<_>>().join(", ")
        )
    })
}

/// Keep draft housekeeping distinct even on the labelled-list shortcut.
pub(super) fn needs_you_reason(pull: &Value, reason: &str) -> String {
    if pull["isDraft"] == true && reason == "labelled needs-human" {
        "a stranded draft; inspect its checkpoint and promote if complete".into()
    } else {
        reason.into()
    }
}
