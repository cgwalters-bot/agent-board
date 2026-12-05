//! The typed `review` action on a pull request the pass parked because its
//! review run failed or was cancelled. It only posts a retry receipt of the
//! stop and releases it: the pass takes a stop released after its receipt as
//! a request for a fresh review of the head and starts it itself, under its own admission, pacing, claim and reservation
//! ([`crate::poll`]). Each check here is on the pull request's current pass
//! stop, with the operator's review request the pass made at it, so that a
//! prompt-injected agent cannot take the hold off a pull request the pass did
//! not stop, nor one the operator has held, reviewed or commented on since;
//! and the release gives back no counts, which is the operator's call.
use super::*;
use crate::poll::{ACTIONS_BOT_ID, Marker, REVIEW_RETRY, REVIEW_RUN_ENDED, STOPPED, find_marker};

/// The actions, which each release the stop they act on.
pub(super) const ACTIONS: &[&str] = &["review"];
/// The review job's conclusions the pass stops on ([`crate::poll`]).
const REVIEW_FAILED: &[&str] = &["failure", "cancelled"];

/// The pass's current stop on a pull request, as read now.
struct Park {
    stop: Marker,
    /// The stop's reason, as the pass wrote it after [`STOPPED`].
    reason: String,
    /// Whether the stop kept the counts it spent ([`crate::poll::stop_counted`]).
    counted: bool,
    /// Whether a comment holds the supervisor note ([`crate::input`]).
    noted: bool,
}

fn is(login: &Value, name: &str) -> bool {
    login.as_str().is_some_and(|l| l.eq_ignore_ascii_case(name))
}

/// The bot's open, unheld pull request `item` in a public repository, whose
/// newest pass marker is an unedited stop on its current head, held by the
/// operator's review request that the bot made no later than the stop, and
/// that the operator has neither reviewed nor commented on since.
fn parked(api: &dyn Api, p: &Policy, repo: &str, item: u64) -> Result<Park> {
    let pull = api.get(&format!("/repos/{repo}/pulls/{item}"))?;
    let (bot, operator) = (&p.settings.bot, &p.settings.operator);
    ensure!(
        pull["state"] == "open" && pull["draft"] == false && is(&pull["user"]["login"], bot),
        "Not an open pull request of the bot's"
    );
    // As the pass admits a run: never on a held pull request, and only where
    // the repository is confirmed public.
    let labels = pull["labels"].as_array().context("Missing labels")?;
    ensure!(!crate::poll::holds(labels), "The pull request is held");
    ensure!(
        pull["base"]["repo"]["private"] == false,
        "The repository is not confirmed public"
    );
    let head = pull["head"]["sha"]
        .as_str()
        .filter(|s| !s.is_empty())
        .context("Missing head")?;
    let requested = pull["requested_reviewers"]
        .as_array()
        .context("Missing review requests")?
        .iter()
        .any(|r| is(&r["login"], operator));
    ensure!(requested, "The operator's review is not requested");
    let comments = paged(api, repo, item, "comments")?;
    let stop = find_marker(&comments, bot);
    let id = stop
        .id
        .filter(|_| stop.stopped)
        .context("No current pass stop")?;
    let comment = comments
        .iter()
        .find(|c| c["id"].as_u64() == Some(id))
        .context("No current pass stop")?;
    ensure!(
        comment["created_at"].is_string() && comment["created_at"] == comment["updated_at"],
        "No unedited pass stop"
    );
    ensure!(
        stop.sha.as_deref() == Some(head),
        "The head moved since the stop"
    );
    // A missing-data stop is released only explicitly, by a person.
    ensure!(
        stop.missing_data_run.is_none(),
        "A missing-data stop is the operator's to release"
    );
    let at = millis(&comment["created_at"]).context("Stop timestamp")?;
    let reason = comment["body"]
        .as_str()
        .unwrap_or_default()
        .lines()
        .find_map(|l| l.strip_prefix(STOPPED))
        .context("Not a stop held by review")?
        .to_owned();
    let counted = crate::poll::stop_counted(comment["body"].as_str().unwrap_or_default());
    // The request the stop made: a person's later request, or a request
    // re-made after one was removed, is not the pass's to release.
    let mut request = None;
    for e in paged(api, repo, item, "events")? {
        if e["event"] == "review_requested" && is(&e["requested_reviewer"]["login"], operator) {
            let t = millis(&e["created_at"]).context("Review request timestamp")?;
            let id = e["id"].as_u64().context("Review request event ID")?;
            let by = e["actor"]["login"].as_str().unwrap_or_default().to_owned();
            request = request.max(Some((t, id, by)));
        }
    }
    let (requested_at, _, by) = request.context("No review request provenance")?;
    ensure!(
        by.eq_ignore_ascii_case(bot) && requested_at <= at,
        "The review request is not the pass's at its stop"
    );
    // A missing time, or the stop's own second, counts as since.
    let since = |c: &Value, user: &str, time: &str| {
        is(&c[user]["login"], operator) && millis(&c[time]).is_none_or(|t| t >= at)
    };
    ensure!(
        !comments.iter().any(|c| since(c, "user", "created_at")),
        "The operator has commented since the stop"
    );
    let reviews = pages(api, &format!("/repos/{repo}/pulls/{item}/reviews"))?;
    ensure!(
        !reviews.iter().any(|r| since(r, "user", "submitted_at")),
        "The operator has reviewed since the stop"
    );
    // A reply on an older inline thread is no review and no issue comment.
    let inline = pages(api, &format!("/repos/{repo}/pulls/{item}/comments"))?;
    ensure!(
        !inline.iter().any(|c| since(c, "user", "created_at")),
        "The operator has commented inline since the stop"
    );
    let noted = comments.iter().any(|c| {
        c["body"]
            .as_str()
            .is_some_and(crate::input::is_supervisor_note)
    });
    Ok(Park {
        stop,
        reason,
        counted,
        noted,
    })
}

/// Whether `issue` is a pull request `review` may act on, the bot's own with
/// the action enabled, so that [`reviewing`] reads only those comments: one
/// past the pages it reads would otherwise refuse every comment's batch.
pub(super) fn retryable(p: &Policy, issue: &Value) -> bool {
    issue["pull_request"].is_object()
        && is(&issue["user"]["login"], &p.settings.bot)
        && cap(p, "review") > 0
}

/// Whether the pass has a fresh review of pull request `item` pending or
/// running for a stop `review` released: its run reads the conversation, so
/// a comment then would brief it around the closed brief, as a release
/// refuses. A stop still held by the operator's review request or the stop
/// label has none pending; a reserved start's run may be running whatever
/// holds follow, until the review job has reviewed the head since.
pub(super) fn reviewing(api: &dyn Api, p: &Policy, repo: &str, item: u64) -> Result<bool> {
    let pull = api.get(&format!("/repos/{repo}/pulls/{item}"))?;
    let head = pull["head"]["sha"].as_str().context("Missing head")?;
    let comments = paged(api, repo, item, "comments")?;
    let Some(request) = crate::poll::released_review(&comments, &p.settings.bot, head) else {
        return Ok(false);
    };
    let Some(reserved_at) = request.get("reserved_at") else {
        let requested = pull["requested_reviewers"]
            .as_array()
            .context("Missing review requests")?
            .iter()
            .any(|r| is(&r["login"], &p.settings.operator));
        return Ok(!requested && !has_label(&pull, NEEDS_HUMAN));
    };
    // With no time read, the run is taken to be reviewing still.
    let Some(at) = millis(reserved_at) else {
        return Ok(true);
    };
    let reviews = pages(api, &format!("/repos/{repo}/pulls/{item}/reviews"))?;
    let reviewed = reviews.iter().any(|r| {
        r["user"]["type"] == "Bot"
            && r["user"]["id"].as_u64() == Some(ACTIONS_BOT_ID)
            && r["commit_id"].as_str() == Some(head)
            && millis(&r["submitted_at"]).is_some_and(|t| t >= at)
    });
    Ok(!reviewed)
}

/// The conclusion in `rest`, `URL ended (CONCLUSION)...`, where the URL is a
/// run under `runs`.
fn ended<'a>(rest: &'a str, runs: &str) -> Option<&'a str> {
    let rest = rest.strip_prefix(runs)?;
    let digits = rest.find(|c: char| !c.is_ascii_digit())?;
    let rest = rest[digits..]
        .strip_prefix(" ended (")
        .filter(|_| digits > 0)?;
    rest.split_once(')').map(|(conclusion, _)| conclusion)
}

/// The pass's `pr` section, from the caller's `agent.passConfig`.
fn pass_pr(p: &Policy) -> Result<crate::pass::Pr> {
    let path = p
        .agent
        .pass_config
        .as_deref()
        .context("No configured pass configuration")?;
    let text = std::fs::read_to_string(path).with_context(|| format!("read {path}"))?;
    Ok(crate::pass::Config::parse(&text)
        .with_context(|| path.to_owned())?
        .pr)
}

/// The pull request `w` names.
fn named(w: &Write) -> Result<(&str, u64)> {
    match w {
        Write::Review { repository, item } => Ok((repository, *item)),
        _ => bail!("Not a stop action"),
    }
}

/// Checks `w` against the pull request's current stop, whose comment ID it
/// returns.
pub(super) fn ready(api: &dyn Api, p: &Policy, w: &Write) -> Result<u64> {
    let (repo, item) = named(w)?;
    let park = parked(api, p, repo, item)?;
    // The run the pass starts reads the conversation: the agent's own text
    // there would brief it around the closed brief, as a dispatch refuses.
    ensure!(
        !park.noted,
        "The pull request holds the supervisor agent's text"
    );
    let conclusion = park
        .reason
        .strip_prefix(REVIEW_RUN_ENDED)
        .and_then(|rest| ended(rest, &format!("https://github.com/{repo}/actions/runs/")));
    ensure!(
        conclusion.is_some_and(|c| REVIEW_FAILED.contains(&c)),
        "The stop is not on a failed or cancelled review run"
    );
    // The pass starts fresh counts on the released stop: a reset that is the
    // operator's to give, unless there is nothing to reset.
    ensure!(
        park.counted && park.stop.fresh(),
        "The stop holds counts its release would reset"
    );
    // Only where the pass starts the review job's runs itself, with
    // `reviewPools` and outside ordinary review intake, does a released stop
    // get a fresh one.
    let pr = pass_pr(p)?;
    let routed =
        (pr.poll.review_dispatch_repositories.iter()).any(|r| r.eq_ignore_ascii_case(repo));
    ensure!(
        !pr.poll.review_pools.is_empty() && pr.review_workflow.is_some() && !routed,
        "The pass starts no review run for the repository"
    );
    park.stop.id.context("No current pass stop")
}

/// Checks `w` again, then posts the retry receipt of the stop and removes
/// the operator's review request, after which the pass follows the pull
/// request again and starts its review. A stop released without the receipt
/// gets none, so a person's release keeps the head's earlier runs, claims
/// and reservations counting.
pub(super) fn apply(api: &dyn Api, p: &Policy, w: &Write) -> Result<Value> {
    let (repo, item) = named(w)?;
    let stop = ready(api, p, w)?;
    let receipt = format!(
        "<!-- {REVIEW_RETRY}: {} -->\nReview: the review job's run ended with no review; the poll starts a fresh review of this head once its stop is released.",
        json!({ "stop": stop })
    );
    api.send(
        "POST",
        &format!("/repos/{repo}/issues/{item}/comments"),
        &json!({"body": signed(&receipt, None, &p.settings.footer)}),
    )?;
    api.send(
        "DELETE",
        &format!("/repos/{repo}/pulls/{item}/requested_reviewers"),
        &json!({"reviewers": [p.settings.operator]}),
    )?;
    Ok(json!({}))
}

#[cfg(test)]
mod tests;
