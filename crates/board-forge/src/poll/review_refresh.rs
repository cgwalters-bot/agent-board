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

fn requests<'a>(
    comments: &'a [Value],
    bot: &'a str,
    head: &'a str,
) -> impl Iterator<Item = (&'a Value, Value)> {
    comments.iter().filter_map(move |c| {
        let marker =
            (text(c, "/user/login") == bot).then(|| parse_marker(REQUEST, text(c, "/body")))??;
        (marker["head"] == head).then_some((c, marker))
    })
}

pub(crate) fn requested(comments: &[Value], bot: &str, head: &str) -> bool {
    requests(comments, bot, head).next().is_some()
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
        || pull.get("mergeQueueEntry") != Some(&Value::Null)
        || pull.get("autoMergeRequest") != Some(&Value::Null)
        || default.is_empty()
        || pull["baseRefName"] != default
        || !stall_labels_clear(pull)
        || needs_operator_approval(pull)
        || pull.pointer("/reviewRequests/pageInfo/hasNextPage") != Some(&Value::Bool(false))
        || !pull["reviewRequests"]["nodes"]
            .as_array()
            .is_some_and(|requests| {
                requests.iter().all(|r| {
                    !text(r, "/requestedReviewer/login").eq_ignore_ascii_case(&cfg.operator)
                })
            })
        || !truncated(pull).is_empty()
        || !matches!(checkpoint(pull), Ok(None))
        || reviews_at_head(pull).iter().any(|r| {
            text(r, "/author/__typename") == "User"
                && matches!(text(r, "/state"), "APPROVED" | "CHANGES_REQUESTED")
        })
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
    // A round on this head owns its disposition. On a previous head,
    // require completion rather than guessing from its age.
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
    let mut matching = requests(comments, &cfg.bot, text(pull, "/headRefOid"));
    let (comment, evidence) = matching.next()?;
    let (run, submitted) = verdict(cfg, repo, pull, now)?;
    let at = timestamp(comment["created_at"].as_str())?;
    let id = comment["id"].as_u64().filter(|id| *id > 0)?;
    // Use GitHub's creation time, not the poll's snapshot time, as the
    // lower edge. A receipt seen on the final reread can postdate the snapshot.
    if now - at >= LIFETIME
        || at <= timestamp(Some(submitted))?
        || matching.next().is_some()
        || evidence["base"] != pull["baseRefName"]
        || evidence["run"].as_u64() != Some(run)
        || evidence["submitted"] != submitted
    {
        return None;
    }
    Some(json!({"id": id, "reserved_at": comment["created_at"], "refresh": true}))
}

pub(super) fn conflicts(action: &str) -> bool {
    matches!(action, "fix" | "needs-human" | "triage" | "triage-grant")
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
        // A live receipt is covered by the ordinary one-page census. Never
        // search older history or extend the receipt because the page is full.
        let Some(runs) = self.review_runs(repo)? else {
            return Ok(Some(wait(
                "fresh review requested; dispatch history incomplete",
            )));
        };
        let matching = || runs.iter().filter(|r| reviews_head(pull, r, self.config));
        if matching().any(|run| run["status"] != "completed") {
            return Ok(Some(wait("fresh review requested; a review is in flight")));
        }
        if matching().any(|run| reviews::after_request(pull, run)) {
            return Ok(None);
        }
        let decision = self.review_unlisted(pull, comments);
        if decision.action == "needs-human" {
            // Refused, or no run became visible in the normal start grace.
            // Do not retry or replace the ordinary follow-up with a new stop.
            return Ok(None);
        }
        if decision.action != REVIEW {
            return Ok(Some(decision));
        }
        if !self.refresh_enabled(repo)? {
            return Ok(None);
        }
        if !self.refresh_event_clear(repo, pull, false)? {
            return Ok(Some(wait(
                "fresh review requested; event review active or unread",
            )));
        }
        Ok(Some(step(
            REVIEW,
            "the supervisor requested a fresh review of this head",
        )))
    }

    fn refresh_event_clear(&mut self, repo: &str, pull: &Value, fresh: bool) -> Result<bool> {
        Ok(
            matches!(self.review_head_page(repo, pull, fresh)?, Some((runs, true))
            if !runs.iter().any(|run| reviews_head(pull, run, self.config) && run["status"] != "completed")),
        )
    }

    fn refresh_enabled(&mut self, repo: &str) -> Result<bool> {
        enabled(|gate| self.get(&format!("repos/{repo}/actions/variables/{gate}")))
    }

    pub(super) fn refresh_runs_clear(&mut self, repo: &str, pull: &Value) -> Result<bool> {
        let (runs, whole) = self.review_dispatch_page(repo, true)?;
        Ok(whole
            && !runs.iter().any(|run| {
                reviews_head(pull, run, self.config)
                    && (run["status"] != "completed" || reviews::after_request(pull, run))
            })
            && self.refresh_event_clear(repo, pull, true)?)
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
    ) -> Result<Option<Vec<Value>>> {
        let number = current["number"].as_u64().context("missing pull number")?;
        let comments = self.pull_comments(repo, number, current)?;
        if current_request(self.config, repo, current, &comments, self.now).as_ref()
            != Some(&planned["reviewRequest"])
            || !self.refresh_round_clear(current, &comments)?
        {
            return Ok(None);
        }
        let Some(id) = review_run_id(current, self.config) else {
            return Ok(None);
        };
        if !self.refresh_enabled(repo)? {
            return Ok(None);
        }
        let run = self.get(&format!("repos/{repo}/actions/runs/{id}"))?;
        Ok(verified(self.config, current, &run).then_some(comments))
    }
}
