//! Report a blocked fix run's recommendation (agent-board#1189), as the
//! tracker's fix profile writes it: one comment with a plain sentence and one
//! fenced [`FENCE`] block, posted through agentic-job's apply.
//!
//! This only reports. A recommendation grants no authority: nothing here
//! rewrites, splits, closes, rebases, changes bounds or asks the operator,
//! and the decision is unchanged.
//!
//! A bot login is not provenance, since the poll posts as the bot too. A
//! comment counts as the run's only where the run is the one the poll's own
//! marker recorded for the current head, read here as completed; the comment
//! is the bot's, ends with apply's footer naming that run and attempt, and
//! was posted and last edited while that attempt ran. Apply appends its
//! footer after the agent's text, so an agent cannot end its text with another
//! run's. Whoever holds the bot's token is trusted not to forge one.

use super::*;
use crate::promote::{Placement, applied_footer};

pub(super) const FENCE: &str = "agent-board-recommendation";

pub(super) const SCHEMA: &str = "agent-board/recommendation/v1";

/// The fix profile's actions, in its order.
const ACTIONS: &[&str] = &[
    "narrow_text",
    "split",
    "close_superseded",
    "rebase",
    "needs_permission",
    "operator_question",
];

/// Bounds on what a block may carry; longer is refused, not cut.
const BLOCK_BYTES: usize = 4096;

const REASON_BYTES: usize = 500;

/// The excerpt of an accepted reason the report shows.
const SHOWN_BYTES: usize = 200;

/// Comments the report names; it counts the rest.
const SHOWN_NOTES: usize = 3;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Recommendation {
    schema: String,
    pr: u64,
    head: String,
    action: String,
    reason: String,
    #[allow(dead_code)]
    detail: serde_json::Map<String, Value>,
}

/// The report for `pull`'s recommendations, or none where no comment since
/// the marker's round carries a block. `fix_run` is the marker's run where
/// the pass read it, which it does only for the head the marker names.
pub(super) fn report(
    config: &Config,
    pull: &Value,
    comments: &[Value],
    marker: &Marker,
    fix_run: Option<&Value>,
) -> Option<String> {
    let since = timestamp(marker.at.as_deref());
    // Anyone else's block is not reported at all, so it cannot add to the line.
    let candidates: Vec<&Value> = comments
        .iter()
        .filter(|c| text(c, "/user/login") == config.bot && has_block(text(c, "/body")))
        .filter(|c| since.is_none_or(|since| timestamp(c["created_at"].as_str()) >= Some(since)))
        .collect();
    if candidates.is_empty() {
        return None;
    }
    // The comments are read whole; the rest of the pull request may not be,
    // and its decision then waits, so the report does too.
    let partial = truncated(pull);
    if !partial.is_empty() {
        return Some(format!(
            "recommendation not read: more {} than one query reads",
            partial.join(", ")
        ));
    }
    // An operator answer's run is read for an older head too.
    let here = marker.sha.as_deref() == Some(text(pull, "/headRefOid"));
    let (Some(id), Some(run), true) = (marker.run, fix_run, here) else {
        return Some(
            "recommendation ignored: unsupported provenance, no recorded fix run for this head was read"
                .into(),
        );
    };
    if run["id"].as_u64() != Some(id) {
        return Some(format!(
            "recommendation ignored: the run read is not recorded run {id}"
        ));
    }
    if run["status"] != "completed" {
        return Some(format!(
            "recommendation not read: recorded run {id} has not completed"
        ));
    }
    let repo = text(pull, "/baseRepository/nameWithOwner");
    let mut notes = Vec::new();
    let mut claims = Vec::new();
    for comment in candidates {
        let at = comment["id"].as_u64().unwrap_or_default();
        match provenance(repo, comment, id, run) {
            Ok(author) => claims.push((at, author)),
            Err(why) => notes.push(format!("comment {at} ignored: {why}")),
        }
    }
    match claims.as_slice() {
        [] => {}
        [(at, author)] => notes.insert(
            0,
            match recommendation(pull, author) {
                // The poll's log is public; a private repository's agent
                // text stays out of it.
                Ok(r) if pull["baseRepository"]["isPrivate"] != false => format!(
                    "recommendation from run {id} (advisory, not acted on): {} (reason not shown: private repository)",
                    r.action
                ),
                Ok(r) => format!(
                    "recommendation from run {id} (advisory, not acted on): {} ({})",
                    r.action,
                    fix_reason_excerpt(&r.reason, SHOWN_BYTES).unwrap_or_default()
                ),
                Err(why) => format!("comment {at} from run {id} ignored: {why}"),
            },
        ),
        more => notes.insert(
            0,
            format!(
                "{} comments from run {id} recommend; none is taken",
                more.len()
            ),
        ),
    }
    let more = notes.len().saturating_sub(SHOWN_NOTES);
    notes.truncate(SHOWN_NOTES);
    if more > 0 {
        notes.push(format!("{more} more ignored"));
    }
    Some(notes.join("; "))
}

/// Whether a line of `body` opens a [`FENCE`] block.
fn has_block(body: &str) -> bool {
    body.lines().any(opens)
}

fn opens(line: &str) -> bool {
    line.trim_end().strip_prefix("```") == Some(FENCE)
}

/// The text of the bot's `comment` before apply's footer, where the comment
/// is the recorded run's (see the module docs); else why not.
fn provenance<'a>(repo: &str, comment: &'a Value, id: u64, run: &Value) -> Result<&'a str, String> {
    let footer = applied_footer(repo, text(comment, "/body"), Placement::Comment)
        .ok_or("unsupported provenance, no apply footer naming one run")?;
    if footer.run != id {
        return Err(format!("from run {}, not recorded run {id}", footer.run));
    }
    if run["run_attempt"].as_u64() != Some(footer.attempt)
        || !ran_during(comment["created_at"].as_str(), run)
        || !ran_during(comment["updated_at"].as_str(), run)
    {
        return Err(format!("not posted while run {id}'s latest attempt ran"));
    }
    Ok(footer.author)
}

/// The one block in `author`, for `pull`'s number and current head; else why not.
fn recommendation(pull: &Value, author: &str) -> Result<Recommendation, &'static str> {
    let mut blocks = Vec::new();
    let mut open: Option<Vec<&str>> = None;
    for line in author.lines() {
        match open.as_mut() {
            Some(lines) if line.trim_end() == "```" => {
                blocks.push(lines.join("\n"));
                open = None;
            }
            Some(lines) => lines.push(line),
            None if opens(line) => open = Some(Vec::new()),
            None => {}
        }
    }
    let ([block], None) = (blocks.as_slice(), open) else {
        return Err("not exactly one closed block");
    };
    if block.len() > BLOCK_BYTES {
        return Err("block too long");
    }
    let r: Recommendation =
        serde_json::from_str(block).map_err(|_| "malformed block or unknown field")?;
    let head = text(pull, "/headRefOid");
    if r.schema != SCHEMA {
        Err("unsupported schema")
    } else if pull["number"].as_u64() != Some(r.pr) {
        Err("names another pull request")
    } else if r.head.len() != 40
        || !r
            .head
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        Err("head is not a full commit id")
    } else if r.head != head {
        Err("stale: names another head")
    } else if !ACTIONS.contains(&r.action.as_str()) {
        Err("unknown action")
    } else if r.reason.trim().is_empty() || r.reason.len() > REASON_BYTES {
        Err("reason empty or too long")
    } else {
        Ok(r)
    }
}
