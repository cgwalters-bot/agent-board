//! The supervisor requests once per head; the poll alone admits and starts it.
use super::*;

pub(crate) const ACTION: &str = "refresh_review";
const REQUEST: &str = "agent-board-review-refresh";
const STALE: time::Duration = time::Duration::days(1);
const LIFETIME: time::Duration = time::Duration::days(1);
const WORKFLOW: &str = "review.yml";
pub(crate) const GATES: [&str; 2] = ["REVIEW_EXACT_HEAD_DISPATCH", "AGENT_REAL_REVIEWS"];

pub(crate) fn enabled(mut read: impl FnMut(&str) -> Result<Value>) -> Result<bool> {
    for gate in GATES {
        match read(gate) {
            Ok(value) if value["value"] == "true" => (),
            Ok(_) => return Ok(false),
            Err(error) if error.is::<crate::github::NotFound>() => return Ok(false),
            Err(error) => return Err(error),
        }
    }
    Ok(true)
}

pub(crate) fn sha(head: &str) -> bool {
    head.len() == 40 && head.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn receipt(pull: &Value, run: u64, submitted: &str, footer: &crate::Footer) -> String {
    let evidence = json!({"head": pull["headRefOid"], "base": pull["baseRefName"],
        "run": run, "submitted": submitted});
    format!(
        "<!-- {REQUEST}: {evidence} -->\nThe supervisor requested one fresh review of this head.\n\n{footer}"
    )
}

fn requests<'a>(comments: &'a [Value], bot: &'a str) -> impl Iterator<Item = (&'a Value, Value)> {
    comments.iter().filter_map(move |c| {
        (text(c, "/user/login") == bot)
            .then(|| parse_marker(REQUEST, text(c, "/body")))
            .flatten()
            .map(|marker| (c, marker))
    })
}

pub(crate) fn requested(comments: &[Value], bot: &str, head: &str) -> bool {
    requests(comments, bot).any(|(_, m)| m["head"] == head)
}

// Require a whole snapshot before spending the supervisor's cap.
pub(crate) fn whole_comments(pull: &Value) -> Option<Vec<Value>> {
    if pull.pointer("/comments/pageInfo/hasPreviousPage") != Some(&Value::Bool(false)) {
        return None;
    }
    pull["comments"]["nodes"]
        .as_array()?
        .iter()
        .map(rest_comment)
        .collect::<Result<_>>()
        .ok()
}

pub(crate) fn verdict<'a>(
    cfg: &Config,
    repo: &str,
    pull: &'a Value,
    now: OffsetDateTime,
) -> Option<(u64, &'a str)> {
    let default = text(pull, "/baseRepository/defaultBranchRef/name");
    if cfg.policy.review_pools.is_empty()
        || review_workflow(cfg, repo) != Some(WORKFLOW)
        || !cfg.ours(repo)
        || cfg.held_in(repo).is_some()
        || !from_fork(pull, &cfg.bot)
        || !sha(text(pull, "/headRefOid"))
        || text(pull, "/baseRepository/nameWithOwner") != repo
        || pull["baseRepository"]["isPrivate"] != false
        || pull["state"] != "OPEN"
        || pull["isDraft"] != false
        || pull["mergeable"] != "MERGEABLE"
        || !pull["mergeQueueEntry"].is_null()
        || !pull["autoMergeRequest"].is_null()
        || default.is_empty()
        || pull["baseRefName"] != default
        || !stall_labels_clear(pull)
        || needs_operator_approval(pull)
        || review_hold(cfg, pull).is_some()
        || !truncated(pull).is_empty()
        || !matches!(checkpoint(pull), Ok(None))
    {
        return None;
    }
    let (None, Some((Review::ChangesRequested, review))) = verdicts(pull, cfg) else {
        return None;
    };
    let submitted = review["submittedAt"].as_str()?;
    let (base, run) = cited_run(text(review, "/body"))?;
    (base == repo && run > 0 && now - timestamp(Some(submitted))? > STALE)
        .then_some((run, submitted))
}

pub(crate) fn verified(cfg: &Config, pull: &Value, run: &Value) -> bool {
    matches!(
        head_verdict(pull, cfg, Some(run)),
        Some((Review::ChangesRequested, _))
    ) && reviewed_on_base(pull, cfg, Some(run))
}

pub(crate) fn round_clear(
    cfg: &Config,
    pull: &Value,
    comments: &[Value],
    mut completed: impl FnMut(u64) -> Result<bool>,
) -> Result<bool> {
    let marker = find_marker(comments, &cfg.bot);
    if marker.answering
        || recovery::pending(&marker)
        || earliest_claim(comments, &cfg.bot, &claim_from(&marker)).is_some()
        || dependencies::unreleased(comments, &cfg.bot)?
    {
        return Ok(false);
    }
    // A round already recorded on this head owns its disposition. On a
    // previous head, require completion rather than guessing from its age.
    if !marker.stopped && marker.sha.is_some() {
        return match marker.run {
            Some(id) if marker.sha.as_deref() != pull["headRefOid"].as_str() => completed(id),
            _ => Ok(false),
        };
    }
    Ok(true)
}

pub(super) fn current_request(
    cfg: &Config,
    repo: &str,
    pull: &Value,
    comments: &[Value],
    now: OffsetDateTime,
) -> Option<Value> {
    let mut matching =
        requests(comments, &cfg.bot).filter(|(_, m)| m["head"] == pull["headRefOid"]);
    let (comment, evidence) = matching.next()?;
    let (run, submitted) = verdict(cfg, repo, pull, now)?;
    let at = timestamp(comment["created_at"].as_str())?;
    let id = comment["id"].as_u64().filter(|id| *id > 0)?;
    if matching.next().is_some()
        || evidence["base"] != pull["baseRefName"]
        || evidence["run"].as_u64() != Some(run)
        || evidence["submitted"] != submitted
        || at > now
    {
        return None;
    }
    Some(json!({"id": id, "reserved_at": comment["created_at"], "refresh": true}))
}

pub(super) fn unexpired(request: &Value, now: OffsetDateTime) -> bool {
    timestamp(request["reserved_at"].as_str()).is_some_and(|at| now - at < LIFETIME)
}

impl<R: Rest, G: Transport> Pass<'_, R, G> {
    pub(super) fn refresh_review(
        &mut self,
        repo: &str,
        pull: &mut Value,
        comments: &[Value],
        review_run: Option<&Value>,
    ) -> Result<Option<Decision>> {
        let Some(request) = current_request(self.config, repo, pull, comments, self.now) else {
            return Ok(None);
        };
        if !review_run.is_some_and(|run| verified(self.config, pull, run))
            || !self.refresh_round_clear(pull, comments)?
        {
            return Ok(None);
        }
        pull["reviewRequest"] = request;
        let at = timestamp(pull["reviewRequest"]["reserved_at"].as_str());
        let wait = |why| step("wait", why).followed(at);
        let expired = !unexpired(&pull["reviewRequest"], self.now);
        let runs = if expired {
            if self.review_unlisted(pull, comments).action == REVIEW {
                return Ok(None);
            }
            // An admitted start can outlive both its receipt and the usual
            // run census window. Look back to the receipt for this check only.
            let at = at.context("fresh-review receipt timestamp")?;
            // No new start is admitted after expiry. Include the following
            // day for runs that only appeared after their dispatch call.
            let until = at + LIFETIME + time::Duration::days(1);
            self.review_dispatch_history(repo, WORKFLOW, at.date(), until.date())?
        } else {
            self.review_runs(repo)?
        };
        let Some(runs) = runs else {
            return Ok(Some(wait(
                "fresh review requested; dispatch history incomplete",
            )));
        };
        let matching = |run: &&Value| reviews_head(pull, run, self.config);
        if runs.iter().filter(matching).any(|run| {
            run["status"] != "completed" && (!expired || reviews::after_request(pull, run))
        }) {
            return Ok(Some(wait("fresh review requested; a review is in flight")));
        }
        if runs
            .iter()
            .filter(matching)
            .any(|run| reviews::after_request(pull, run))
        {
            // The replacement ended. Whatever it published, resume the
            // ordinary decision without rerunning it or spending again.
            return Ok(None);
        }
        if expired {
            return Ok(None);
        }
        if !matches!(self.review_head_runs(repo, pull)?, Some((runs, true)) if !runs.iter().any(|run| reviews_head(pull, run, self.config) && run["status"] != "completed"))
        {
            return Ok(Some(wait(
                "fresh review requested; event review active or unread",
            )));
        }
        let decision = self.review_unlisted(pull, comments);
        Ok(Some(if decision.action == REVIEW {
            step(
                REVIEW,
                "the supervisor requested a fresh review of this head",
            )
        } else {
            decision
        }))
    }

    fn refresh_round_clear(&mut self, pull: &Value, comments: &[Value]) -> Result<bool> {
        round_clear(self.config, pull, comments, |id| {
            let run = self.get(&format!(
                "repos/{}/actions/runs/{id}",
                self.config.dispatch_repo
            ))?;
            Ok(run["id"].as_u64() == Some(id) && run["status"] == "completed")
        })
    }

    pub(super) fn refresh_current(
        &mut self,
        repo: &str,
        planned: &Value,
        current: &Value,
    ) -> Result<bool> {
        let number = current["number"].as_u64().context("missing pull number")?;
        let comments = self.pull_comments(repo, number, current)?;
        if !unexpired(&planned["reviewRequest"], self.now)
            || current_request(self.config, repo, current, &comments, self.now).as_ref()
                != Some(&planned["reviewRequest"])
            || !self.refresh_round_clear(current, &comments)?
        {
            return Ok(false);
        }
        let Some(id) = review_run_id(current, self.config) else {
            return Ok(false);
        };
        if !enabled(|gate| self.get(&format!("repos/{repo}/actions/variables/{gate}")))? {
            return Ok(false);
        }
        let run = self.get(&format!("repos/{repo}/actions/runs/{id}"))?;
        Ok(verified(self.config, current, &run))
    }
}
