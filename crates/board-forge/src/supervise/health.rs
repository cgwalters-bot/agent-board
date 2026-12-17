//! The health pass: observations read with a read-only token ([`collect`]),
//! then judged by fixed thresholds ([`evaluate`]). No actor is called here;
//! in particular, never `poll --apply` to gather facts. Signature excerpts are
//! bounded untrusted data, not instructions; other checks publish only links.
use super::{Api, HOUR_MS, Limits, Release, Settings, encode, iso, millis, run_title, word_repo};
use crate::plan::DISPATCH_MARKER;
use crate::poll::author_login as login;
use anyhow::{Context, Result, bail, ensure};
use board_core::NEEDS_HUMAN_LABEL as HOLD;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

mod diagnostics;
pub mod measure;
mod signatures;

/// Each check, in report order, with what to do when it fails.
pub const CHECKS: &[(&str, &str)] = &[
    (
        "signatures",
        "File one bug for each recurring failure signature without an open bug.",
    ),
    (
        "stranded",
        "Inspect grouped pass holds and needs-human origins.",
    ),
    (
        "main",
        "Inspect failing default-branch checks in followed repositories.",
    ),
    (
        "needs-you",
        "Inspect missing questions and omitted needs-you asks.",
    ),
    ("poll", "Inspect consecutive failed poll runs."),
    (
        "pass-errors",
        "File one owning-repository bug per recurring pass error and request a fix.",
    ),
    (
        "needs-supervisor",
        "Inspect the per-item handoffs skipped by the newest pass; repair their source links before retrying promotion.",
    ),
    (
        "runs",
        "Inspect the timeout and cancel only after checking the run.",
    ),
    ("broker", "Inspect the broker probe and connectivity."),
    (
        "epics",
        "Inspect the pass's epic records and planning run before retrying planning.",
    ),
    (
        "dispatch",
        "Inspect the dispatch target before cancelling duplicate work.",
    ),
    ("queue", "Inspect queue removal events and failed checks."),
    (
        "queue-aged",
        "Inspect queue residence, state and the matching merge-group run; report recovery to the operator.",
    ),
    (
        "reviews",
        "Inspect the current head's missing review and its cancelled or failed runs.",
    ),
    (
        "apply-failures",
        "Inspect agent-success/apply-failure attempts grouped by their first apply error.",
    ),
    (
        "stalls",
        "Inspect time-correlated stall failures before blaming or replanning individual items.",
    ),
    (
        "approved",
        "Inspect merge requirements for the approved head.",
    ),
    (
        "infrastructure",
        "Confirm an infrastructure outage before clearing needs-human.",
    ),
    ("dependabot", "Inspect dependency queue failures."),
    ("decisions", "Read and answer the outstanding decisions."),
    (
        "release",
        "Review the release before updating the wrapper pin.",
    ),
    (
        "idle",
        "Read the scheduler passes for why nothing starts with slots free.",
    ),
    (
        "stuck",
        "Inspect plans skipped as dispatched already whose run has ended.",
    ),
    (
        "pace",
        "Compare the pool's usage with the pace of its window.",
    ),
    (
        "capacity",
        "Start from the blockers the pass names for why the pool is under capacity.",
    ),
    (
        "failures",
        "Inspect agent runs that failed for a reason that recurs.",
    ),
    (
        "held",
        "Read the reason for the needs-human hold on the bot's pull request.",
    ),
    (
        "unqueued",
        "Inspect approved, clean pull requests that are not in the merge queue.",
    ),
    (
        "unclosed",
        "Inspect issues left open after their implement pull request merged.",
    ),
    (
        "scheduled",
        "Read the failing job of the scheduled workflow that keeps failing.",
    ),
    (measure::OPTION, ""),
    (
        "unset",
        "Set each listed option in the caller's config, or confirm it is meant to stay off.",
    ),
];

/// The checks whose settings may be left out, reported "Not configured.".
const OPTIONAL_CHECKS: &[&str] = &["release", "idle", "stuck", "capacity", "needs-supervisor"];
/// The checks that only warn: the agent reads them on the sweep.
const WARN_ONLY: &[&str] = &["infrastructure", "unset", "capacity"];
/// A run still listed as unfinished after this long is left out of the runs
/// check: GitHub has refused both cancel and force-cancel on such runs, so
/// nothing can clear them and they would keep the check red for ever.
const ABANDONED_RUN_HOURS: f64 = 7.0 * 24.0;
/// The broker check's reason when the probe is switched off.
const PROBE_OFF: &str = "Not observed: every listed probe run was skipped, so the probe is off.";
/// The usage snapshot comment (`pass`'s stage 1, or tracker's usage.yml) and its JSON's schema.
pub(crate) const USAGE_MARKER: &str = "<!-- bot-usage v1 -->";
pub(crate) const USAGE_SCHEMA: &str = "bot-usage/v1";
/// The last line of agentic-job's status comment on a run's target.
pub(crate) const STATUS_MARKER: &str = "<!-- agentic-job-status -->";
/// agentic-job's status comment on a run's target ends with this.
pub(crate) fn status_end(run: u64) -> String {
    format!("\n\n<!-- agentic-job-run: {run} -->\n\n{STATUS_MARKER}")
}
const STATUS_REASON: &str = " Its reason:";

/// Whether `body` is agentic-job's status comment without a hand-back
/// reason, which the run's agent wrote: it says only how a run ended.
pub(crate) fn is_bare_status(body: &str) -> bool {
    body.ends_with(STATUS_MARKER) && !body.contains(STATUS_REASON)
}
/// agentic-job's policy step refusing a request outside the caller's bounds,
/// such as a fix on a branch its fix bounds do not name: misdirected work.
const BOUNDS_REFUSAL: &str = "is not within the bounds";
const RUNNING: &[&str] = &["in_progress", "queued", "waiting", "pending"];
/// The census of epics reads at most this many, in pages of a hundred.
const MAX_EPICS: usize = 50;
const REST_PAGES: usize = 20;
const COMMENT_PAGES: usize = 20;
/// A scheduled workflow fails the check once this many of its runs in the
/// lookback ended and every one failed: one failure may be a flake.
const SCHEDULED_FAILURES: u64 = 2;
/// The scheduler's passes are looked for in at most this many completed poll
/// runs, newest first: a burst of runs cancelled before their pass is skipped
/// over, but a listing of nothing else costs a bounded number of reads.
const PASS_RUNS: usize = 20;
/// Conclusions that count as a failed run; cancelled and skipped runs
/// neither pass nor fail.
const FAILED: &[&str] = &["failure", "timed_out", "startup_failure"];

/// Each check's items, or `None` where they could not be read whole.
pub type Observations = BTreeMap<String, Option<Vec<Value>>>;

/// What `collect` read, by check id: `None` where the observation was
/// unavailable or incomplete. `previous` is the last pass's report.
#[derive(Debug, Default)]
pub struct Snapshot {
    pub observations: Observations,
    pub previous: Option<Vec<Value>>,
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// Probe runs that observed the broker: completed and neither skipped nor
/// cancelled. A run still in progress, or cancelled waiting on its
/// concurrency group, has not observed anything, so the newest completed
/// probe decides; one that hangs, or is cancelled at its timeout, is caught
/// by the newest completed probe going stale (`probe_stale_minutes`). A
/// probe that is switched off leaves skipped runs, said as [`PROBE_OFF`]
/// once they are all that is listed.
fn probes(items: &[Value]) -> Vec<&Value> {
    items
        .iter()
        .filter(|r| {
            r["status"] == "completed"
                && r["conclusion"] != "skipped"
                && r["conclusion"] != "cancelled"
        })
        .collect()
}

/// An observation missing for an hour is a blind spot, not a transient: it
/// fails, so the agent runs and says which access it lacks. Since when is
/// carried from the previous pass's report.
fn unavailable(
    id: &str,
    action: &str,
    previous: Option<&[Value]>,
    now: i64,
    limits: &Limits,
) -> Value {
    let carried = previous
        .unwrap_or_default()
        .iter()
        .find(|c| c["id"] == id)
        .and_then(|c| millis(&c["unavailable_since"]))
        .filter(|at| *at <= now)
        .unwrap_or(now);
    let lasted = (now - carried) as f64 >= limits.unavailable_fail_hours * HOUR_MS as f64;
    json!({
        "id": id,
        "status": if lasted { "fail" } else { "warn" },
        "evidence": [],
        "unavailable_since": iso(carried),
        "suggested_action": format!("Observation unavailable or incomplete; {action}"),
    })
}

/// The report: one entry for each of [`CHECKS`], `ok`, `warn` or `fail`.
pub fn evaluate(snapshot: &Snapshot, now: i64, limits: &Limits) -> Vec<Value> {
    let age = |v: &Value| millis(v).map(|at| (now - at) as f64 / HOUR_MS as f64);
    let older = |v: &Value, hours: f64| age(v).is_some_and(|a| a > hours);
    CHECKS
        .iter()
        .filter(|(id, _)| *id != measure::OPTION || snapshot.observations.contains_key(*id))
        .map(|&(id, action)| {
            if id == measure::OPTION {
                let measurement = snapshot.observations.get(id).and_then(|v| v.as_ref()).and_then(|items| items.first());
                let complete = measurement.and_then(|m| m["incomplete"].as_array()).is_some_and(Vec::is_empty);
                // Only the sweep reads the measurement: missing it starts no run.
                return json!({"id": id, "status": if complete { "ok" } else { "warn" },
                    "evidence": [], "measurement": measurement});
            }
            let Some(Some(items)) = snapshot.observations.get(id) else {
                return unavailable(id, action, snapshot.previous.as_deref(), now, limits);
            };
            // Only checks with optional settings honour the marker: others'
            // items carry remote data, such as an epic's records,
            // that must not switch a check off.
            if OPTIONAL_CHECKS.contains(&id) && items.iter().any(|i| i["configured"] == false) {
                return json!({
                    "id": id,
                    "status": "ok",
                    "evidence": [],
                    "suggested_action": "Not configured.",
                });
            }
            // A probe switched off by its job's condition leaves only skipped
            // runs: nothing observes the broker, and no request here can
            // change that, so it is said rather than failed for ever.
            if id == "broker"
                && !items.is_empty()
                && items
                    .iter()
                    .all(|r| r["status"] == "completed" && r["conclusion"] == "skipped")
            {
                return json!({
                    "id": id,
                    "status": "ok",
                    "evidence": [],
                    "suggested_action": PROBE_OFF,
                });
            }
            if id == "broker" && probes(items).is_empty() {
                return unavailable(id, action, snapshot.previous.as_deref(), now, limits);
            }
            let bad: Vec<&Value> = match id {
                "poll" => {
                    // Cancelled and skipped runs are no verdict and are passed
                    // over: counting a run cancelled while it waited for a slow
                    // pass as a pass would hide the streak exactly when the
                    // poll is slow enough to cause such cancellations.
                    let failures: Vec<&Value> = items
                        .iter()
                        .filter(|r| {
                            r["status"] == "completed"
                                && r["conclusion"] != "cancelled"
                                && r["conclusion"] != "skipped"
                        })
                        .take(limits.poll_failures)
                        .collect();
                    let all = failures.len() == limits.poll_failures
                        && failures
                            .iter()
                            .all(|r| FAILED.iter().any(|c| r["conclusion"] == *c));
                    if all { failures } else { vec![] }
                }
                "runs" => items
                    .iter()
                    .filter(|r| {
                        let started = if truthy(&r["run_started_at"]) {
                            &r["run_started_at"]
                        } else {
                            &r["created_at"]
                        };
                        r["status"] != "completed"
                            && older(started, limits.run_timeout_minutes / 60.0)
                            && !older(started, ABANDONED_RUN_HOURS)
                    })
                    .collect(),
                "broker" => probes(items)
                    .into_iter()
                    .take(1)
                    .filter(|r| {
                        r["conclusion"] != "success"
                            || older(&r["updated_at"], limits.probe_stale_minutes / 60.0)
                    })
                    .collect(),
                "epics" => items
                    .iter()
                    .filter(|e| {
                        truthy(&e["missing"])
                            || e["failures"]
                                .as_f64()
                                .is_some_and(|f| f >= limits.epic_failures)
                            || e["loops"]
                                .as_f64()
                                .is_some_and(|f| f >= limits.epic_failures)
                            || (truthy(&e["pending"])
                                && older(&e["pending"]["at"], limits.epic_stale_hours))
                    })
                    .collect(),
                "dispatch" => items
                    .iter()
                    .filter(|i| {
                        i["state"] == "closed" || truthy(&i["hasPR"]) || truthy(&i["umbrella"])
                    })
                    .collect(),
                "queue" | "dependabot" => items
                    .iter()
                    .filter(|e| {
                        e["event"] == "removed_from_merge_queue"
                            && age(&e["created_at"])
                                .is_some_and(|a| a <= limits.event_lookback_hours)
                    })
                    .collect(),
                "approved" => items
                    .iter()
                    .filter(|p| older(&p["approvedAt"], limits.approved_wait_hours))
                    .collect(),
                "infrastructure" => items
                    .iter()
                    .filter(|p| truthy(&p["infrastructure"]))
                    .collect(),
                "decisions" => items
                    .iter()
                    .filter(|i| older(&i["created_at"], limits.decision_wait_hours))
                    .collect(),
                // The pin lags the latest release, or a due release has
                // waited past the threshold with no train run since.
                "release" => items
                    .iter()
                    .filter(|i| {
                        if i.get("due_since").is_some() {
                            !truthy(&i["ran"])
                                && older(&i["due_since"], limits.release_overdue_hours)
                        } else {
                            i["latest"] != i["pin"]
                        }
                    })
                    .collect(),
                // The newest scheduler passes, each idle or not: all of them idle.
                "idle" => {
                    let newest: Vec<&Value> = items.iter().take(limits.idle_passes).collect();
                    if newest.len() == limits.idle_passes
                        && newest.iter().all(|p| truthy(&p["idle"]))
                    {
                        newest
                    } else {
                        vec![]
                    }
                }
                // The scheduler skips a recorded plan for ever (retries off):
                // once its run ended with its PR merged, or with none,
                // nothing will start it.
                "stuck" => items
                    .iter()
                    .filter(|s| {
                        truthy(&s["ended"]) && (s["pull"] == "merged" || s["pull"] == "none")
                    })
                    .collect(),
                // Used share of the window against the share of it elapsed, in
                // points. A pool under a pace override is shown, and only warns.
                "pace" => items
                    .iter()
                    .filter(|p| {
                        if truthy(&p["override"]) {
                            return true;
                        }
                        let speed = p["speed"].as_f64().unwrap_or(1.0);
                        let elapsed = time::OffsetDateTime::from_unix_timestamp_nanos(now as i128 * 1_000_000)
                            .ok().and_then(|now| crate::poll::pace::allowance(p, now, speed)).unwrap_or(f64::NAN);
                        let used = p["used_percent"].as_f64().unwrap_or(f64::NAN);
                        (used - elapsed).abs() > limits.pace_margin_percent
                    })
                    .collect(),
                "failures" => items.iter().filter(|r| truthy(&r["reason"])).collect(),
                // Under capacity by the margin while the newest passes go
                // idle; the blockers they name come first, as what holds the work.
                "capacity" => {
                    // Unset, nothing is read, so no pool is under it.
                    let margin = limits.capacity_margin_percent.unwrap_or(f64::INFINITY);
                    let kind = |k: &'static str| move |i: &&Value| i["kind"] == k;
                    let under: Vec<&Value> = items
                        .iter()
                        .filter(kind("pool"))
                        .filter(|p| {
                            let allowed = p["allowed_percent"].as_f64().unwrap_or(f64::NAN);
                            let used = p["used_percent"].as_f64().unwrap_or(f64::NAN);
                            allowed - used > margin
                        })
                        .collect();
                    let idle: Vec<&Value> = items
                        .iter()
                        .filter(kind("pass"))
                        .filter(|p| truthy(&p["idle"]))
                        .collect();
                    if under.is_empty() || idle.is_empty() {
                        vec![]
                    } else {
                        items
                            .iter()
                            .filter(kind("blocker"))
                            .chain(under)
                            .chain(idle)
                            .collect()
                    }
                }
                // A hold whose time is not known has lasted at least as long
                // as we can see. A draft where merging is off (`pr.noMerge`)
                // waits in the operator's promote queue, not on the hold.
                "held" => items
                    .iter()
                    .filter(|p| {
                        !truthy(&p["promote"])
                            && (!truthy(&p["labeledAt"])
                                || older(&p["labeledAt"], limits.hold_wait_hours))
                    })
                    .collect(),
                "unqueued" => items
                    .iter()
                    .filter(|p| {
                        truthy(&p["clean"])
                            && !truthy(&p["queued"])
                            && older(&p["approvedAt"], limits.unqueued_wait_hours)
                    })
                    .collect(),
                "unclosed" => items
                    .iter()
                    .filter(|p| {
                        p["issueState"] == "open"
                            && older(&p["mergedAt"], limits.unclosed_wait_hours)
                    })
                    .collect(),
                "scheduled" => items
                    .iter()
                    .filter(|w| {
                        w["runs"].as_u64().is_some_and(|n| n >= SCHEDULED_FAILURES)
                            && w["failed"] == w["runs"]
                    })
                    .collect(),
                // A feature merged off stays off until its option is named
                // (tracker#733): each one left unset is shown, and only warns.
                "unset" => items.iter().collect(),
                "pass-errors" => items.iter().filter(|i| i["count"].as_u64().is_some_and(|n| n >= limits.poll_failures as u64)).collect(),
                "signatures" | "stranded" | "main" | "needs-you" | "queue-aged" | "reviews"
                | "apply-failures" | "stalls" | "needs-supervisor" => {
                    items.iter().filter(|i| i["problem"] != false).collect()
                }
                _ => vec![],
            };
            // Bounded, so the agent's task stays inside the wrapper's limit.
            let mut evidence: Vec<&str> = vec![];
            for item in &bad {
                for url in item["examples"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    if !evidence.contains(&url) {
                        evidence.push(url);
                    }
                }
                for key in [
                    "html_url",
                    "reason_url",
                    "issue_url",
                    "run_url",
                    "option",
                    "override",
                ] {
                    if let Some(url) = item[key].as_str().filter(|u| !u.is_empty())
                        && !evidence.contains(&url)
                    {
                        evidence.push(url);
                    }
                }
            }
            evidence.truncate(limits.max_evidence);
            let status = if bad.is_empty() {
                "ok"
            } else if WARN_ONLY.contains(&id)
                || bad
                    .iter()
                    .all(|i| truthy(&i["missing"]) || truthy(&i["override"]))
            {
                "warn"
            } else {
                "fail"
            };
            let mut check = json!({
                "id": id,
                "status": status,
                "evidence": evidence,
                "suggested_action": if bad.is_empty() { "None." } else { action },
            });
            if id == "epics" && bad.is_empty() && items.iter().any(|i| i["ledger_required"] == true) {
                check["status"] = "warn".into();
                check["evidence"] = json!(items.iter().filter(|i| i["ledger_required"] == true).filter_map(|i| i["html_url"].as_str()).collect::<Vec<_>>());
                check["suggested_action"] = "Epic health is unavailable for living-status issues without the caller's durable pass ledger; inspect the pass report.".into();
            }
            if [
                "signatures",
                "pass-errors",
                "needs-supervisor",
                "stranded",
                "main",
                "needs-you",
                "queue-aged",
                "reviews",
                "apply-failures",
                "stalls",
            ]
            .contains(&id)
            {
                check["signatures"] = json!(items);
            }
            check
        })
        .collect()
}

const OPEN_PULLS: &str = r#"query($owner: String!, $name: String!) { repository(owner: $owner, name: $name) {
  pullRequests(states: OPEN, first: 100) { pageInfo { hasNextPage } nodes {
    url number updatedAt headRefOid isInMergeQueue isDraft mergeStateStatus author { __typename login } baseRepository { nameWithOwner defaultBranchRef { name } }
    mergeQueueEntry { enqueuedAt state headCommit { oid } }
    labels(first: 30) { nodes { name } }
    timelineItems(itemTypes: [LABELED_EVENT], last: 50) { nodes { ... on LabeledEvent { createdAt label { name } } } }
    comments(last: 10) { totalCount nodes { databaseId url body createdAt updatedAt author { login } } }
  } }
} }"#;

const RECENT_PULLS: &str = r#"query($owner: String!, $name: String!, $after: String) { repository(owner: $owner, name: $name) {
  pullRequests(first: 50, after: $after, orderBy: {field: UPDATED_AT, direction: DESC}) { pageInfo { hasNextPage endCursor } nodes {
    url updatedAt mergedAt headRefName body author { __typename login }
    timelineItems(itemTypes: [REMOVED_FROM_MERGE_QUEUE_EVENT], last: 10) { nodes { ... on RemovedFromMergeQueueEvent { createdAt reason } } }
  } }
} }"#;

/// REST does not say who last edited a comment; GraphQL does.
const COMMENTS_QUERY: &str = r#"query($owner: String!, $name: String!, $number: Int!, $cursor: String) {
  repository(owner: $owner, name: $name) { issue(number: $number) {
    comments(first: 100, after: $cursor) {
      nodes { databaseId url createdAt updatedAt lastEditedAt body author { login } editor { login } }
      pageInfo { hasNextPage endCursor }
    }
  } }
}"#;

/// The comments that are `who`'s, by agent-board's rule for plans: written
/// by them and, if edited at all, last edited by them, as GitHub lets anyone
/// with write access edit a comment. `comments` are GraphQL nodes.
pub(crate) fn own_comments<'a>(comments: &'a [Value], who: &str) -> Vec<&'a Value> {
    let is = |actor: &Value| {
        actor["login"]
            .as_str()
            .is_some_and(|l| l.eq_ignore_ascii_case(who))
    };
    comments
        .iter()
        .filter(|c| {
            is(&c["author"])
                && !((truthy(&c["lastEditedAt"]) || truthy(&c["editor"])) && !is(&c["editor"]))
        })
        .collect()
}

pub(crate) fn issue_comments(
    api: &dyn Api,
    repo: &str,
    number: u64,
    pages: usize,
) -> Result<Vec<Value>> {
    let (owner, name) = repo.split_once('/').context("repository")?;
    let mut all = vec![];
    let mut cursor = Value::Null;
    for _ in 0..pages {
        let data = api.graphql(
            COMMENTS_QUERY,
            json!({"owner": owner, "name": name, "number": number, "cursor": cursor}),
        )?;
        let comments = &data["repository"]["issue"]["comments"];
        all.extend(
            comments["nodes"]
                .as_array()
                .context("comments not readable")?
                .iter()
                .cloned(),
        );
        match comments["pageInfo"]["hasNextPage"].as_bool() {
            Some(false) => return Ok(all),
            Some(true) => {
                let next = &comments["pageInfo"]["endCursor"];
                ensure!(
                    next.as_str().is_some() && next != &cursor,
                    "invalid comment cursor"
                );
                cursor = next.clone();
            }
            None => bail!("comment pagination not readable"),
        }
    }
    bail!("more than {} comments", pages * 100)
}

/// The JSON of the usage snapshot comment, if it holds one of its schema.
pub(crate) fn usage_snapshot(body: &str) -> Option<Value> {
    json_block(body).filter(|snap| snap["schema"] == USAGE_SCHEMA)
}

/// The JSON of a snapshot comment's ```` ```json ```` block.
pub(crate) fn json_block(body: &str) -> Option<Value> {
    let start = if body.starts_with("```json\n") {
        0
    } else {
        body.find("\n```json\n")? + 1
    };
    let rest = &body[start + "```json\n".len()..];
    let mut from = 0;
    let json = loop {
        let at = from + rest[from..].find("\n```")?;
        let after = &rest[at + 4..];
        if after.is_empty() || after.starts_with('\n') {
            break &rest[..at];
        }
        from = at + 1;
    };
    serde_json::from_str(json).ok()
}

/// The scheduler's line after the runner's timestamp: `^\S+Z (\[dry-run\] )?(.*)$`.
pub(crate) fn log_line(line: &str) -> Option<&str> {
    let (stamp, rest) = line.split_once(' ')?;
    if stamp.len() < 2 || !stamp.ends_with('Z') || stamp.contains(char::is_whitespace) {
        return None;
    }
    let rest = rest.strip_prefix("[dry-run] ").unwrap_or(rest);
    (!rest.is_empty()).then_some(rest)
}

pub(crate) fn strip_colours(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("\x1b[") {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 2..];
        let len = tail
            .find(|c: char| !(c.is_ascii_digit() || c == ';'))
            .unwrap_or(tail.len());
        if tail[len..].starts_with('m') {
            rest = &tail[len + 1..];
        } else {
            out.push_str("\x1b[");
            rest = tail;
        }
    }
    out.push_str(rest);
    out
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
}

/// `idle: N slot(s) free and nothing started...`
fn idle_line(line: &str) -> bool {
    line.strip_prefix("idle: ")
        .and_then(|rest| rest.split_once(' '))
        .is_some_and(|(n, rest)| digits(n) && rest.starts_with("slot(s) free and nothing started"))
}

/// The pull request a pass's blocker line names: `blocker O/R#N: reason...`.
fn blocker_line(line: &str) -> Option<(&str, u64)> {
    let (target, _) = line.strip_prefix("blocker ")?.split_once(": ")?;
    let (repo, number) = target.split_once('#')?;
    // Strictly, as the report links it.
    if crate::poll::validate_repository(repo).is_err() || !digits(number) {
        return None;
    }
    Some((repo, number.parse().ok()?))
}

/// The record a scheduler skip names: `O/R#N (epic ...) skip: plan URL was
/// dispatched already, https://github.com/O/R/issues/N#issuecomment-ID`.
fn skip_line(line: &str) -> Option<(&str, u64)> {
    let (target, rest) = line.split_once(' ')?;
    let (repo, number) = target.split_once('#')?;
    if !word_repo(repo) || !digits(number) {
        return None;
    }
    let rest = rest.strip_prefix("(epic ")?;
    let (_, rest) = rest.split_once(')')?;
    let rest = rest.strip_prefix(" skip: plan https://")?;
    let (url, rest) = rest.split_once(' ')?;
    if url.is_empty() {
        return None;
    }
    let rest = rest.strip_prefix("was dispatched already, https://github.com/")?;
    let (record_repo, rest) = rest.split_once("/issues/")?;
    let (issue, id) = rest.split_once("#issuecomment-")?;
    if !word_repo(record_repo) || !digits(issue) || !digits(id) {
        return None;
    }
    Some((record_repo, id.parse().ok()?))
}

/// Whether the cross-referencing pull request `pr`, from an issue timeline,
/// implements issue `number` of `repo`: its description closes or is part of
/// it. A bare mention, such as one naming the issue as another's
/// prerequisite, does not. A null body is an empty description; a missing
/// body or repository is unread, which does not rule the pull request out.
fn implements(pr: &Value, repo: &str, number: u64) -> bool {
    let from = pr["repository_url"]
        .as_str()
        .and_then(|u| u.strip_prefix(&format!("{}repos/", crate::github::API_ROOT)))
        .filter(|r| word_repo(r));
    match (pr.get("body"), from) {
        (Some(Value::Null), Some(_)) => false,
        (Some(Value::String(body)), Some(from)) => crate::stack::links(body, from, repo, number),
        _ => true,
    }
}

/// The last `https://github.com/{repo}/actions/runs/ID` in `text`.
fn last_run_link(text: &str, repo: &str) -> Option<u64> {
    let needle = format!("https://github.com/{repo}/actions/runs/");
    text.match_indices(&needle)
        .filter_map(|(at, _)| {
            let tail = &text[at + needle.len()..];
            let len = tail
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(tail.len());
            tail[..len].parse().ok()
        })
        .last()
}

/// Issues and pull requests a text links: `https://github.com/O/R/(issues|pull)/N`.
fn item_links(text: &str) -> Vec<(String, u64)> {
    let needle = "https://github.com/";
    text.match_indices(needle)
        .filter_map(|(at, _)| {
            let tail = &text[at + needle.len()..];
            let end = tail
                .find(|c: char| !(c.is_ascii_alphanumeric() || "_.-/".contains(c)))
                .unwrap_or(tail.len());
            let parts: Vec<&str> = tail[..end].splitn(5, '/').collect();
            let [owner, name, kind, number, ..] = parts[..] else {
                return None;
            };
            let repo = format!("{owner}/{name}");
            (word_repo(&repo) && ["issues", "pull"].contains(&kind) && digits(number))
                .then(|| Some((repo, number.parse().ok()?)))
                .flatten()
        })
        .collect()
}

/// `\bE\d{3}\b`: an apply refusal code such as E008.
fn refusal_code(text: &str) -> bool {
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let b = text.as_bytes();
    (0..b.len()).any(|i| {
        b[i] == b'E'
            && (i == 0 || !word(b[i - 1]))
            && b.len() >= i + 4
            && b[i + 1..i + 4].iter().all(u8::is_ascii_digit)
            && (b.len() == i + 4 || !word(b[i + 4]))
    })
}

/// `^\s*part of\b`, on any line, in any case.
fn says_part_of(body: &str) -> bool {
    body.lines()
        .any(|line| crate::stack::after_part_of(line).is_some())
}

/// Release tags on policy/check/apply calls: `@vX.Y.Z` or `@<full commit> # vX.Y.Z`.
/// The comment is a version label for reporting, not verification of the commit.
fn wrapper_pins(text: &str, release: &str) -> Vec<String> {
    let needle = format!("uses: {release}/.github/workflows/");
    text.match_indices(&needle)
        .filter_map(|(at, _)| {
            let tail = text[at + needle.len()..].lines().next()?;
            let tail = ["policy", "check", "apply"]
                .iter()
                .find_map(|n| tail.strip_prefix(n))?
                .strip_prefix(".yml@")?;
            let mut words = tail.split_whitespace();
            let pin = words.next()?;
            let version = if pin.len() == 40 && pin.bytes().all(|b| b.is_ascii_hexdigit()) {
                // Stay on this call's line: another job's comment is not its version.
                let comment = words.next()?.strip_prefix('#')?;
                if comment.is_empty() {
                    words.next()?
                } else {
                    comment
                }
            } else {
                pin
            };
            let parts: Vec<_> = version.strip_prefix('v')?.split('.').collect();
            (parts.len() == 3 && parts.iter().all(|p| digits(p))).then(|| version.to_owned())
        })
        .collect()
}

pub(crate) fn base64_decode(text: &str) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace()) {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => bail!("invalid base64"),
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Ok(out)
}

struct Collector<'a> {
    api: &'a dyn Api,
    s: &'a Settings,
    branch: String,
    now: i64,
    root: String,
    /// Reads shared by checks, failures included, so one failing read is
    /// not repeated for every check that needs it.
    cache: RefCell<HashMap<String, Result<Value, String>>>,
}

impl Collector<'_> {
    fn once(&self, key: &str, read: impl FnOnce() -> Result<Value>) -> Result<Value> {
        if let Some(cached) = self.cache.borrow().get(key) {
            return cached.clone().map_err(anyhow::Error::msg);
        }
        let result = read().map_err(|e| format!("{e:#}"));
        self.cache
            .borrow_mut()
            .insert(key.to_owned(), result.clone());
        result.map_err(anyhow::Error::msg)
    }

    fn lookback(&self) -> i64 {
        self.now - (self.s.limits.event_lookback_hours * HOUR_MS as f64) as i64
    }

    /// One page of a list. Unless `sample`, a full page is a truncated
    /// snapshot, not a complete one.
    fn list(&self, path: &str, sample: bool) -> Result<Vec<Value>> {
        let page = self.s.limits.page_size;
        let sep = if path.contains('?') { '&' } else { '?' };
        let data = self.api.get(&format!("{path}{sep}per_page={page}"))?;
        let items = match &data {
            Value::Array(items) => items.clone(),
            _ => data["workflow_runs"]
                .as_array()
                .cloned()
                .context("not a list")?,
        };
        ensure!(sample || (items.len() as u64) < page, "snapshot truncated");
        Ok(items)
    }

    fn cached_list(&self, path: &str) -> Result<Vec<Value>> {
        let value = self.once(&format!("list {path}"), || {
            Ok(Value::Array(self.list(path, false)?))
        })?;
        Ok(value.as_array().cloned().unwrap_or_default())
    }

    fn cached_get(&self, path: &str) -> Result<Value> {
        self.once(&format!("get {path}"), || self.api.get(path))
    }

    /// Every page of a REST list in pages of a hundred, up to `pages`.
    fn paged(&self, path: &str, pages: usize) -> Result<Vec<Value>> {
        let sep = if path.contains('?') { '&' } else { '?' };
        let mut all = vec![];
        for page in 1..=pages {
            let items = self
                .api
                .get(&format!("{path}{sep}per_page=100&page={page}"))?;
            let items = items.as_array().context("not a list")?;
            all.extend(items.iter().cloned());
            if items.len() < 100 {
                return Ok(all);
            }
        }
        bail!("{path}: more than {} entries", pages * 100)
    }

    fn query(&self, text: &str, variables: Value) -> Result<Value> {
        let data = self.api.graphql(text, variables)?;
        ensure!(data.is_object(), "GraphQL error");
        Ok(data)
    }

    fn comments(&self, repo: &str, number: u64) -> Result<Vec<Value>> {
        issue_comments(self.api, repo, number, COMMENT_PAGES)
    }

    /// The bot's open pull requests in the followed repositories, one
    /// query a repository for their queue, merge state, labels and latest
    /// comments, instead of a request per pull request.
    fn open_pull_page(&self, repo: &str) -> Result<Value> {
        let read = || {
            let (owner, name) = repo.split_once('/').context("repository")?;
            let data = self.query(OPEN_PULLS, json!({"owner": owner, "name": name}))?;
            Ok(data["repository"]["pullRequests"].clone())
        };
        if self.s.effectiveness {
            self.once(&format!("open pulls {repo}"), read)
        } else {
            read()
        }
    }

    fn open_pulls(&self) -> Result<Vec<Value>> {
        let value = self.once("open pulls", || {
            let mut all = vec![];
            for repo in &self.s.follow {
                let pulls = self.open_pull_page(repo)?;
                ensure!(
                    pulls["pageInfo"]["hasNextPage"] == false,
                    "open PRs truncated"
                );
                all.extend(
                    pulls["nodes"]
                        .as_array()
                        .context("open PRs")?
                        .iter()
                        .cloned(),
                );
            }
            Ok(Value::Array(all))
        })?;
        Ok(value.as_array().cloned().unwrap_or_default())
    }

    fn recent_pull_page(&self, repo: &str, after: &Value) -> Result<Value> {
        let read = || {
            let (owner, name) = repo.split_once('/').context("repository")?;
            let data = self.query(
                RECENT_PULLS,
                json!({"owner": owner, "name": name, "after": after}),
            )?;
            Ok(data["repository"]["pullRequests"].clone())
        };
        if self.s.effectiveness {
            self.once(&format!("recent pulls {repo} {after}"), read)
        } else {
            read()
        }
    }

    /// Pull requests updated within the lookback, newest first, read in pages
    /// until one reaches past it. More than maxPages of them is incomplete.
    fn recent_pulls(&self) -> Result<Vec<Value>> {
        let value = self.once("recent pulls", || {
            let mut all = vec![];
            for repo in &self.s.follow {
                let mut after = Value::Null;
                for page in 0.. {
                    ensure!(page < self.s.limits.max_pages, "recent PRs truncated");
                    let pulls = self.recent_pull_page(repo, &after)?;
                    let nodes = pulls["nodes"].as_array().context("recent PRs")?;
                    let recent: Vec<&Value> = nodes
                        .iter()
                        .filter(|p| millis(&p["updatedAt"]).is_some_and(|at| at >= self.lookback()))
                        .collect();
                    all.extend(recent.iter().copied().cloned());
                    if pulls["pageInfo"]["hasNextPage"] != true || recent.len() < nodes.len() {
                        break;
                    }
                    after = pulls["pageInfo"]["endCursor"].clone();
                }
            }
            Ok(Value::Array(all))
        })?;
        Ok(value.as_array().cloned().unwrap_or_default())
    }

    /// The open pull requests of the followed repositories, as REST lists them.
    fn rest_pulls(&self) -> Result<Vec<(String, Value)>> {
        let mut all = vec![];
        for repo in &self.s.follow {
            for p in self.cached_list(&format!(
                "/repos/{repo}/pulls?state=open&sort=updated&direction=desc"
            ))? {
                all.push((repo.clone(), p));
            }
        }
        Ok(all)
    }

    /// The scheduler's newest `idle_passes` passes: the job's log of each
    /// completed poll run whose scheduler job succeeded or failed, colour
    /// codes taken out, looked for in at most `PASS_RUNS` runs. A run cancelled
    /// while waiting for the previous pass ran no scheduler and is passed over
    /// without using up the window; a run cancelled after its pass (a later
    /// job's concurrency group) still counts, so cancelled runs' jobs are read.
    /// A skipped run ran no jobs and is dropped unread.
    fn passes(&self, poll: Option<&Vec<Value>>) -> Result<Vec<Value>> {
        let poll = poll.context("poll runs unavailable")?;
        let scheduler_job = self
            .s
            .scheduler_job
            .as_deref()
            .context("no scheduler job configured")?;
        let value = self.once("passes", || {
            let mut result = vec![];
            let limits = &self.s.limits;
            for run in poll
                .iter()
                .filter(|r| r["status"] == "completed" && r["conclusion"] != "skipped")
                .take(PASS_RUNS)
            {
                let id = run["id"].as_u64().context("run id")?;
                let jobs = self.api.get(&format!(
                    "{}/actions/runs/{id}/jobs?per_page=100",
                    self.root
                ))?;
                let Some(job) = jobs["jobs"].as_array().and_then(|jobs| {
                    jobs.iter().find(|j| {
                        j["name"] == scheduler_job
                            && j["status"] == "completed"
                            && (j["conclusion"] == "success" || j["conclusion"] == "failure")
                    })
                }) else {
                    continue;
                };
                let job = job["id"].as_u64().context("job id")?;
                let log = self.api.download(
                    &format!("{}/actions/jobs/{job}/logs", self.root),
                    limits.max_download_bytes,
                )?;
                let text = strip_colours(&String::from_utf8_lossy(&log));
                let lines: Vec<&str> = text
                    .split('\n')
                    .filter_map(|l| log_line(l.trim_end()))
                    .collect();
                result.push(json!({"html_url": run["html_url"], "lines": lines}));
                if result.len() == limits.idle_passes {
                    break;
                }
            }
            Ok(Value::Array(result))
        })?;
        Ok(value.as_array().cloned().unwrap_or_default())
    }

    /// dispatch.yml's runs started within the lookback, newest first: a
    /// hundred a day or more, so read in pages, at most maxPages of them.
    fn dispatch_runs(&self) -> Result<Vec<Value>> {
        let value = self.once("dispatch runs", || {
            let since = encode(&format!(">={}", iso(self.lookback())));
            Ok(Value::Array(self.run_pages(
                &format!(
                    "{}/actions/workflows/{}/runs?created={since}",
                    self.root, self.s.dispatch_workflow
                ),
                "dispatch runs",
            )?))
        })?;
        Ok(value.as_array().cloned().unwrap_or_default())
    }

    /// Every page of a run listing, up to maxPages; more is truncated.
    fn run_pages(&self, path: &str, what: &str) -> Result<Vec<Value>> {
        let mut all = vec![];
        for page in 1..=self.s.limits.max_pages {
            let runs = self.list(&format!("{path}&page={page}"), true)?;
            let full = runs.len() as u64 >= self.s.limits.page_size;
            all.extend(runs);
            if !full {
                return Ok(all);
            }
        }
        bail!("{what} truncated")
    }

    fn removals(pulls: &[Value]) -> Vec<Value> {
        // A pull request the queue merged is removed from it too, for that reason.
        pulls
            .iter()
            .flat_map(|p| {
                p["timelineItems"]["nodes"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|e| !e["reason"].as_str().unwrap_or_default().eq_ignore_ascii_case("merged"))
                    .map(|e| json!({"event": "removed_from_merge_queue", "created_at": e["createdAt"], "html_url": p["url"]}))
            })
            .collect()
    }

    fn epics(&self) -> Result<Vec<Value>> {
        let repo = &self.s.epics_repository;
        let mut open: Vec<Value> = self
            .paged(
                &format!("/repos/{repo}/issues?state=open&labels=epic"),
                REST_PAGES,
            )?
            .into_iter()
            .filter(|i| i.get("pull_request").is_none_or(Value::is_null))
            .collect();
        ensure!(open.len() <= MAX_EPICS, "incomplete census");
        open.sort_by_key(|i| i["number"].as_u64());
        let mut result = vec![];
        for epic in open {
            let number = epic["number"].as_u64().context("epic number")?;
            // Live only if the operator applied the label, as the newest
            // labeled or unlabeled event for it says: anyone who can triage
            // can label an issue, and the coordinator plans only from live
            // epics. The census's board read is left out: these records do
            // not depend on it.
            let timeline = self.paged(
                &format!("/repos/{repo}/issues/{number}/timeline"),
                REST_PAGES,
            )?;
            let last = timeline.iter().rfind(|e| {
                (e["event"] == "labeled" || e["event"] == "unlabeled")
                    && e["label"]["name"]
                        .as_str()
                        .is_some_and(|n| n.eq_ignore_ascii_case("epic"))
            });
            let live = last.is_some_and(|e| {
                e["event"] == "labeled"
                    && e["actor"]["login"]
                        .as_str()
                        .is_some_and(|l| l.eq_ignore_ascii_case(&self.s.operator))
            });
            if !live {
                continue;
            }
            let comments = self
                .comments(repo, number)?
                .iter()
                .map(crate::plan::comment)
                .collect::<Result<Vec<_>>>()?;
            let (mut item, runs) =
                crate::pass::epics::health(&comments, &self.s.operator, &self.s.bot)?;
            for run in runs {
                let path = format!("{}/actions/runs/{run}", self.root);
                let run = self.cached_get(&path)?;
                item["run_url"] = run["html_url"].clone();
                if run["status"] == "completed" && FAILED.iter().any(|c| run["conclusion"] == *c) {
                    item["failures"] = json!(item["failures"].as_u64().unwrap_or(0) + 1);
                    if item["failures"]
                        .as_f64()
                        .is_some_and(|n| n >= self.s.limits.epic_failures)
                    {
                        break;
                    }
                } else {
                    break;
                }
            }
            item["html_url"] = format!("https://github.com/{repo}/issues/{number}").into();
            result.push(item);
        }
        Ok(result)
    }

    fn approved(&self) -> Result<Vec<Value>> {
        let mut result = vec![];
        for (repo, p) in self.rest_pulls()? {
            let number = p["number"].as_u64().context("pull number")?;
            let reviews = self.cached_list(&format!("/repos/{repo}/pulls/{number}/reviews"))?;
            // COMMENTED does not revoke approval. A newer request for changes does.
            let mut latest: BTreeMap<&str, &Value> = BTreeMap::new();
            for r in &reviews {
                let Some(user) = r["user"]["login"].as_str() else {
                    continue;
                };
                if [self.s.operator.as_str(), self.s.bot.as_str()].contains(&user)
                    && ["APPROVED", "CHANGES_REQUESTED", "DISMISSED"]
                        .iter()
                        .any(|s| r["state"] == *s)
                {
                    latest.insert(user, r);
                }
            }
            let approval = latest
                .values()
                .find(|r| r["state"] == "APPROVED" && r["commit_id"] == p["head"]["sha"]);
            result.push(json!({
                "html_url": p["html_url"],
                "approvedAt": approval.map_or(Value::Null, |r| r["submitted_at"].clone()),
            }));
        }
        Ok(result)
    }

    /// Temporal correlation is evidence to inspect, not proof of causation.
    /// Never classify an outage from issue or log prose someone can edit.
    fn infrastructure(&self, broker: Option<&Vec<Value>>) -> Result<Vec<Value>> {
        let broker = broker.context("probe unavailable")?;
        let mut result = vec![];
        for (repo, p) in self.rest_pulls()? {
            let held = p["labels"]
                .as_array()
                .is_some_and(|l| l.iter().any(|l| l["name"] == HOLD));
            if !held {
                continue;
            }
            let number = p["number"].as_u64().context("pull number")?;
            let events = self.cached_list(&format!("/repos/{repo}/issues/{number}/timeline"))?;
            let infrastructure = events.iter().any(|e| {
                let Some(at) = millis(&e["created_at"]) else {
                    return false;
                };
                e["event"] == "labeled"
                    && e["label"]["name"] == HOLD
                    && broker.iter().any(|r| {
                        r["conclusion"] == "failure"
                            && millis(&r["created_at"]).is_some_and(|c| c <= at)
                            && millis(&r["updated_at"]).is_some_and(|u| u >= at)
                    })
            });
            result.push(json!({"html_url": p["html_url"], "infrastructure": infrastructure}));
        }
        Ok(result)
    }

    fn dispatch(&self) -> Result<Vec<Value>> {
        let runs = self.list(
            &format!(
                "{}/actions/workflows/{}/runs?status=in_progress",
                self.root, self.s.dispatch_workflow
            ),
            false,
        )?;
        let mut result = vec![];
        for run in runs {
            let Some(("implement", repo, number)) =
                run_title(run["display_title"].as_str().unwrap_or_default())
            else {
                continue;
            };
            if !self.s.schedule_repositories.iter().any(|r| r == repo) {
                continue;
            }
            let issue = self.api.get(&format!("/repos/{repo}/issues/{number}"))?;
            let subs = self.list(&format!("/repos/{repo}/issues/{number}/sub_issues"), false)?;
            let timeline = self.list(&format!("/repos/{repo}/issues/{number}/timeline"), false)?;
            let labelled = issue["labels"].as_array().is_some_and(|l| {
                l.iter()
                    .any(|l| l["name"] == "epic" || l["name"] == "question")
            });
            // The run's own pull request names this issue and opens before
            // the run completes, so only one that predates the run is
            // duplicate work. An undated one still counts. `created_at`, not
            // `run_started_at`, which a re-run moves past its own pull request.
            let started = millis(&run["created_at"]);
            let has_pr = timeline.iter().any(|e| {
                let pr = &e["source"]["issue"];
                truthy(&pr["pull_request"])
                    && pr["state"] == "open"
                    && millis(&pr["created_at"])
                        .zip(started)
                        .is_none_or(|(created, started)| created < started)
                    && implements(pr, repo, number)
            });
            result.push(json!({
                "state": issue["state"],
                "umbrella": !subs.is_empty() || labelled,
                "hasPR": has_pr,
                "html_url": run["html_url"],
            }));
        }
        Ok(result)
    }

    fn decisions(&self) -> Result<Vec<Value>> {
        let repo = &self.s.epics_repository;
        let issues = self.list(
            &format!(
                "/repos/{repo}/issues?state=open&labels=question&assignee={}",
                encode(&self.s.operator)
            ),
            false,
        )?;
        let mut unanswered = vec![];
        for issue in issues
            .iter()
            .filter(|i| i.get("pull_request").is_none_or(Value::is_null))
        {
            let number = issue["number"].as_u64().context("issue number")?;
            if own_comments(&self.comments(repo, number)?, &self.s.operator).is_empty() {
                unanswered.push(
                    json!({"created_at": issue["created_at"], "html_url": issue["html_url"]}),
                );
            }
        }
        Ok(unanswered)
    }

    fn release(&self, release: &Release) -> Result<Vec<Value>> {
        let s = self.s;
        let latest = self
            .api
            .get(&format!("/repos/{}/releases/latest", release.repository))?;
        let file = self.api.get(&format!(
            "/repos/{}/contents/{}",
            release.wrapper_repository, release.wrapper_path
        ))?;
        let text = base64_decode(file["content"].as_str().context("wrapper content")?)?;
        let pins = wrapper_pins(&String::from_utf8_lossy(&text), &release.repository);
        let tag = latest["tag_name"].as_str().context("release tag_name")?;
        let pin = pins
            .first()
            .filter(|first| pins.len() == 3 && pins.iter().all(|p| p == *first));
        let mut item = json!({"pin": pin, "latest": tag, "html_url": latest["html_url"]});
        if pin.is_none() {
            // The wrapper was read, but its version cannot be compared. Report
            // a failure with evidence instead of hiding it as a failed read.
            item["reason"] = json!("Wrapper versions are missing, unrecognized or mismatched.");
            item["reason_url"] = json!(format!(
                "https://github.com/{}/blob/HEAD/{}",
                release.wrapper_repository, release.wrapper_path
            ));
        }
        let mut items = vec![item];
        if let Some(workflow) = &s.release_train_workflow {
            items.extend(self.release_train(release, &latest, workflow)?);
        }
        Ok(items)
    }

    /// Whether the release train has run since a release became due: the
    /// latest release is older than the interval and pull requests merged
    /// since it. A train whose cron is starved leaves a due release waiting
    /// unseen; nothing else notices. One item while due, none otherwise.
    fn release_train(
        &self,
        release: &Release,
        latest: &Value,
        workflow: &str,
    ) -> Result<Option<Value>> {
        let s = self.s;
        let published = millis(&latest["published_at"]).context("release published_at")?;
        let interval = published + (s.limits.release_interval_hours * HOUR_MS as f64) as i64;
        if interval > self.now {
            return Ok(None);
        }
        // Closed pull requests, most recently updated first: one merged
        // after the release was updated after it too, so it is on this page
        // unless a hundred newer updates crowd it out, which is incomplete.
        let pulls = self.list(
            &format!(
                "/repos/{}/pulls?state=closed&sort=updated&direction=desc",
                release.repository
            ),
            true,
        )?;
        let merged: Vec<i64> = pulls
            .iter()
            .filter_map(|p| millis(&p["merged_at"]))
            .filter(|at| *at > published)
            .collect();
        let crowded = pulls.len() as u64 >= s.limits.page_size
            && pulls
                .last()
                .and_then(|p| millis(&p["updated_at"]))
                .is_some_and(|at| at > published);
        ensure!(!crowded, "merged pull requests truncated");
        let Some(first) = merged.iter().min() else {
            return Ok(None);
        };
        // Due once both hold.
        let due = interval.max(*first);
        let runs = self.list(
            &format!(
                "{}/actions/workflows/{workflow}/runs?created={}",
                self.root,
                encode(&format!(">={}", iso(due)))
            ),
            true,
        )?;
        let runs_page = format!(
            "https://github.com/{}/actions/workflows/{workflow}",
            s.dispatch_repo
        );
        Ok(Some(json!({
            "due_since": iso(due),
            "ran": !runs.is_empty(),
            "html_url": latest["html_url"],
            "run_url": runs_page,
        })))
    }

    /// A recorded plan's run, as the scheduler finds it: the run the bot's
    /// record links last; its pull request is the branch agentic-job names
    /// after it.
    fn stuck(&self, poll: Option<&Vec<Value>>) -> Result<Vec<Value>> {
        let passes = self.passes(poll)?;
        let pass = passes.first().context("no scheduler pass")?;
        let lines: Vec<&str> = pass["lines"]
            .as_array()
            .map(|l| l.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let skips: Vec<(&str, u64)> = lines.iter().filter_map(|l| skip_line(l)).collect();
        ensure!(skips.len() <= self.s.limits.max_items, "too many skips");
        let mut result = vec![];
        let record = format!("<!-- {DISPATCH_MARKER}: ");
        for (repo, id) in skips {
            let comment = self
                .api
                .get(&format!("/repos/{repo}/issues/comments/{id}"))?;
            let body = comment["body"].as_str().unwrap_or_default();
            if comment["user"]["login"] != self.s.bot.as_str() || !body.starts_with(&record) {
                continue;
            }
            let Some(run_id) = last_run_link(body, &self.s.dispatch_repo) else {
                continue;
            };
            let run = self.cached_get(&format!("{}/actions/runs/{run_id}", self.root))?;
            let Some(("implement", target, _)) =
                run_title(run["display_title"].as_str().unwrap_or_default())
            else {
                continue;
            };
            let ended = run["status"] == "completed";
            let pull = if ended {
                let owner = target.split('/').next().unwrap_or_default();
                let head = encode(&format!(
                    "{owner}:{}{run_id}",
                    self.s.implement_branch_prefix
                ));
                let pulls = self
                    .api
                    .get(&format!("/repos/{target}/pulls?state=all&head={head}"))?;
                let first = pulls.as_array().and_then(|p| p.first()).cloned();
                match first {
                    None => "none".into(),
                    Some(p) if truthy(&p["merged_at"]) => "merged".into(),
                    Some(p) => p["state"].clone(),
                }
            } else {
                Value::Null
            };
            result.push(json!({"ended": ended, "pull": pull, "html_url": comment["html_url"], "run_url": run["html_url"]}));
        }
        Ok(result)
    }

    /// The fresh usage snapshot from the private repository its config
    /// names, and its comment's link, as `{"snap", "url"}`.
    fn usage(&self) -> Result<Value> {
        self.once("usage", || {
            let usage = self
                .s
                .usage
                .as_ref()
                .context("no usage snapshot configured")?;
            let comments = self.list(
                &format!(
                    "/repos/{}/issues/{}/comments",
                    usage.issue.repository, usage.issue.issue
                ),
                true,
            )?;
            let comment = comments.iter().find(|c| {
                c["user"]["login"] == usage.bot.as_str()
                    && c["body"]
                        .as_str()
                        .is_some_and(|b| b.starts_with(USAGE_MARKER))
            });
            let snap = comment.and_then(|c| usage_snapshot(c["body"].as_str()?));
            let fresh = self.now - (self.s.limits.usage_stale_minutes * 60_000.0) as i64;
            let Some(snap) =
                snap.filter(|s| millis(&s["updated_at"]).is_some_and(|at| at >= fresh))
            else {
                bail!("no fresh usage snapshot");
            };
            let url = comment.map_or(Value::Null, |c| c["html_url"].clone());
            Ok(json!({"snap": snap, "url": url}))
        })
    }

    /// The pools of the usage snapshot. Only links reach the report, never
    /// the numbers.
    fn pace(&self) -> Result<Vec<Value>> {
        let usage = self.usage()?;
        let (snap, url) = (&usage["snap"], &usage["url"]);
        // An override in force says why a pool runs off its pace.
        let overridden = |pool: &str| {
            self.s
                .pace_overrides
                .iter()
                .find(|o| {
                    o.pool == pool
                        && (o.until.unix_timestamp_nanos() / 1_000_000) as i64 > self.now
                        && !matches!(o.mode, crate::poll::pace::OverrideMode::Speed(_))
                })
                .map_or(Value::Null, |o| {
                    format!("pace override: {}", o.describe()).into()
                })
        };
        let speed = |pool: &str| {
            self.s
                .pace_overrides
                .iter()
                .find(|o| {
                    o.pool == pool && (o.until.unix_timestamp_nanos() / 1_000_000) as i64 > self.now
                })
                .and_then(|o| match o.mode {
                    crate::poll::pace::OverrideMode::Speed(factor) => Some(factor),
                    _ => None,
                })
                .unwrap_or(self.s.pace_speed)
        };
        Ok(snap["pools"]
            .as_object()
            .map(|pools| {
                pools
                    .iter()
                    .filter(|(_, p)| truthy(p))
                    .map(|(pool, p)| json!({"used_percent": p["used_percent"], "window_minutes": p["window_minutes"], "resets_at": p["resets_at"], "html_url": url, "override": overridden(pool), "speed": speed(pool)}))
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Each pool's allowed and used percent from the usage snapshot, then
    /// each of the scheduler's newest passes, whether it went idle, and the
    /// pull requests its blocker lines name, as links built from the
    /// parsed repository and number.
    fn capacity(&self, poll: Option<&Vec<Value>>) -> Result<Vec<Value>> {
        let usage = self.usage()?;
        let mut items: Vec<Value> = usage["snap"]["pools"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(_, p)| truthy(p))
            .map(|(_, p)| json!({"kind": "pool", "allowed_percent": p["allowed_percent"], "used_percent": p["used_percent"], "html_url": usage["url"]}))
            .collect();
        for pass in self.passes(poll)? {
            let lines: Vec<&str> = pass["lines"]
                .as_array()
                .map(|l| l.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let idle = lines.iter().any(|l| idle_line(l));
            items.push(json!({"kind": "pass", "idle": idle, "html_url": pass["html_url"]}));
            let blockers: Vec<(&str, u64)> = lines.iter().filter_map(|l| blocker_line(l)).collect();
            ensure!(
                blockers.len() <= self.s.limits.max_items,
                "too many blockers"
            );
            items.extend(blockers.into_iter().map(|(repo, number)| {
                json!({"kind": "blocker", "html_url": format!("https://github.com/{repo}/pull/{number}")})
            }));
        }
        Ok(items)
    }

    /// The newest run of each kind and target that failed, when its failed
    /// jobs' annotations say why in a way that recurs on a run started again
    /// unchanged. A newer run of the same kind and target supersedes it.
    fn failures(&self) -> Result<Vec<Value>> {
        let runs = self.dispatch_runs()?;
        let mut seen = std::collections::HashSet::new();
        let mut failed = vec![];
        for run in &runs {
            // By kind and target: the run name has a pool suffix only when one was given.
            let Some((kind, repo, number)) =
                run_title(run["display_title"].as_str().unwrap_or_default())
            else {
                continue;
            };
            if seen.insert(format!("{kind} {repo}#{number}")) && run["conclusion"] == "failure" {
                failed.push((run, repo, number));
            }
        }
        ensure!(
            failed.len() <= self.s.limits.max_items,
            "too many failed runs"
        );
        let mut result = vec![];
        for (run, repo, number) in failed {
            let id = run["id"].as_u64().context("run id")?;
            let jobs = self.api.get(&format!(
                "{}/actions/runs/{id}/jobs?per_page=100",
                self.root
            ))?;
            let mut messages = vec![];
            for job in jobs["jobs"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|j| j["conclusion"] == "failure")
            {
                let job = job["id"].as_u64().context("job id")?;
                for a in self.list(
                    &format!("{}/check-runs/{job}/annotations", self.root),
                    false,
                )? {
                    messages.push(match &a["message"] {
                        Value::String(m) => m.clone(),
                        other => other.to_string(),
                    });
                }
            }
            let text = messages.join("\n");
            let reason = if text.to_ascii_lowercase().contains("secret-shaped") {
                Some("secret")
            } else if refusal_code(&text) {
                Some("refused")
            } else if text.contains(BOUNDS_REFUSAL) {
                Some("bounds")
            } else if text.contains("required data was missing")
                && self.closed_blocker(run, id, repo, number)?
            {
                Some("blocker")
            } else {
                None
            };
            result.push(json!({"reason": reason, "html_url": run["html_url"]}));
        }
        Ok(result)
    }

    /// Whether the reason of a run that handed back missing data names an
    /// issue or pull request in a followed repository that is closed now:
    /// the agentic-job status comment for the run, by who could have written it.
    fn closed_blocker(&self, run: &Value, id: u64, repo: &str, number: u64) -> Result<bool> {
        let since = encode(run["created_at"].as_str().unwrap_or_default());
        let comments = self.list(
            &format!("/repos/{repo}/issues/{number}/comments?since={since}"),
            false,
        )?;
        let end = status_end(id);
        let status = comments.iter().find(|c| {
            (c["user"]["login"] == self.s.bot.as_str()
                || c["user"]["login"] == "github-actions[bot]")
                && c["body"].as_str().is_some_and(|b| b.ends_with(&end))
        });
        let body = status.and_then(|c| c["body"].as_str()).unwrap_or_default();
        let Some(cut) = body.find(STATUS_REASON) else {
            return Ok(false);
        };
        let named: Vec<(String, u64)> = item_links(&body[cut..])
            .into_iter()
            .filter(|(r, n)| self.s.follow.contains(r) && !(r == repo && *n == number))
            .take(3)
            .collect();
        for (r, n) in named {
            if self.cached_get(&format!("/repos/{r}/issues/{n}"))?["state"] == "closed" {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The pass config `agent.passConfig` names, if any.
    fn pass_config(&self) -> Result<Option<crate::pass::Config>> {
        let Some(path) = self.s.agent.as_ref().and_then(|a| a.pass_config.as_deref()) else {
            return Ok(None);
        };
        let text = std::fs::read_to_string(path).with_context(|| format!("read {path}"))?;
        let config = crate::pass::Config::parse(&text).with_context(|| path.to_owned())?;
        Ok(Some(config))
    }

    /// The pass config's `pr.noMerge`; none without one.
    fn no_merge(&self) -> Result<Vec<String>> {
        Ok(self
            .pass_config()?
            .map(|c| c.pr.poll.no_merge)
            .unwrap_or_default())
    }

    /// The pass config's `pr.reviewDispatchRepositories`, whose reviews the
    /// poll starts on `dispatch.yml`; none without one.
    fn review_routes(&self) -> Result<Vec<String>> {
        Ok(self
            .pass_config()?
            .map(|c| c.pr.poll.review_dispatch_repositories)
            .unwrap_or_default())
    }

    fn held(&self) -> Result<Vec<Value>> {
        let no_merge = self.no_merge()?;
        Ok(self
            .open_pulls()?
            .iter()
            .filter(|p| {
                login(&p["author"]) == self.s.bot
                    && p["labels"]["nodes"]
                        .as_array()
                        .is_some_and(|l| l.iter().any(|l| l["name"] == HOLD))
            })
            .map(|p| {
                let labelled = p["timelineItems"]["nodes"]
                    .as_array()
                    .and_then(|e| e.iter().rfind(|e| e["label"]["name"] == HOLD))
                    .map_or(Value::Null, |e| e["createdAt"].clone());
                let comments = p["comments"]["nodes"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                let reason = comments
                    .iter()
                    .rfind(|c| c["author"]["login"] == self.s.bot.as_str())
                    .or(comments.last())
                    .map_or(Value::Null, |c| c["url"].clone());
                let base = p["baseRepository"]["nameWithOwner"].as_str();
                let promote = p["isDraft"] == true && base.is_some_and(|b| no_merge.iter().any(|r| r.eq_ignore_ascii_case(b)));
                json!({"labeledAt": labelled, "promote": promote, "html_url": p["url"], "reason_url": reason})
            })
            .collect())
    }

    fn unqueued(&self, approved: Option<&Vec<Value>>) -> Result<Vec<Value>> {
        let approved = approved.context("approvals unavailable")?;
        let open: HashMap<String, Value> = self
            .open_pulls()?
            .into_iter()
            .filter_map(|p| Some((p["url"].as_str()?.to_owned(), p)))
            .collect();
        Ok(approved
            .iter()
            .filter_map(|p| {
                let pull = open.get(p["html_url"].as_str()?)?;
                truthy(&p["approvedAt"]).then(|| {
                    json!({
                        "approvedAt": p["approvedAt"],
                        "clean": pull["mergeStateStatus"] == "CLEAN",
                        "queued": pull["isInMergeQueue"],
                        "html_url": p["html_url"],
                    })
                })
            })
            .collect())
    }

    /// The bot's implement pull requests merged within the lookback, by the
    /// branch agentic-job names after the run, whose run names the issue.
    /// One that says it is part of the issue may leave it open; the
    /// scheduler asks a triage run about those.
    fn unclosed(&self) -> Result<Vec<Value>> {
        let prefix = &self.s.implement_branch_prefix;
        let run_of = |head: &str| {
            head.strip_prefix(prefix.as_str())
                .filter(|id| digits(id))
                .map(str::to_owned)
        };
        let merged: Vec<Value> = self
            .recent_pulls()?
            .into_iter()
            .filter(|p| {
                login(&p["author"]) == self.s.bot
                    && truthy(&p["mergedAt"])
                    && p["headRefName"].as_str().and_then(run_of).is_some()
                    && !says_part_of(p["body"].as_str().unwrap_or_default())
            })
            .collect();
        let runs: HashMap<String, Value> = self
            .dispatch_runs()?
            .into_iter()
            .filter_map(|r| Some((r["id"].as_u64()?.to_string(), r)))
            .collect();
        let mut found = vec![];
        for p in merged {
            let id = p["headRefName"]
                .as_str()
                .and_then(run_of)
                .unwrap_or_default();
            // A run started before the lookback is read by itself.
            let run = match runs.get(&id) {
                Some(run) => run.clone(),
                None => self.cached_get(&format!("{}/actions/runs/{id}", self.root))?,
            };
            if let Some(("implement", repo, number)) =
                run_title(run["display_title"].as_str().unwrap_or_default())
            {
                found.push((p, repo.to_owned(), number));
            }
        }
        // The issues' states, fifty to a query rather than a request each.
        let mut result = vec![];
        for chunk in found.chunks(50) {
            let params: Vec<String> = (0..chunk.len())
                .map(|k| format!("$o{k}: String!, $n{k}: String!, $i{k}: Int!"))
                .collect();
            let fields: String = (0..chunk.len())
                .map(|k| format!(" r{k}: repository(owner: $o{k}, name: $n{k}) {{ issue(number: $i{k}) {{ state url }} }}"))
                .collect();
            let mut variables = serde_json::Map::new();
            for (k, (_, repo, number)) in chunk.iter().enumerate() {
                let (owner, name) = repo.split_once('/').context("repository")?;
                variables.insert(format!("o{k}"), owner.into());
                variables.insert(format!("n{k}"), name.into());
                variables.insert(format!("i{k}"), (*number).into());
            }
            let data = self.query(
                &format!("query({}) {{{} }}", params.join(", "), fields),
                Value::Object(variables),
            )?;
            for (k, (p, _, _)) in chunk.iter().enumerate() {
                let issue = &data[format!("r{k}")]["issue"];
                if issue.is_object() {
                    result.push(json!({
                        "mergedAt": p["mergedAt"],
                        "issueState": issue["state"].as_str().unwrap_or_default().to_ascii_lowercase(),
                        "html_url": p["url"],
                        "issue_url": issue["url"],
                    }));
                }
            }
        }
        Ok(result)
    }

    /// Each workflow's runs started by `schedule` within the lookback, in the
    /// followed repositories and the dispatch repository, read in pages of at
    /// most maxPages a repository. GitHub runs a schedule only on the default
    /// branch, so the event alone selects it. The report's links are built
    /// from the configured repository, the run's numeric id and a checked
    /// workflow file name, never from a run's title.
    fn scheduled(&self) -> Result<Vec<Value>> {
        let since = encode(&format!(">={}", iso(self.lookback())));
        let repos: BTreeSet<&String> = self
            .s
            .follow
            .iter()
            .chain([&self.s.dispatch_repo])
            .collect();
        let mut result = vec![];
        for repo in repos {
            // By workflow id: runs ended, runs failed, newest failed run, file.
            let mut workflows: BTreeMap<u64, (u64, u64, Option<u64>, Option<String>)> =
                BTreeMap::new();
            for page in 1.. {
                ensure!(page <= self.s.limits.max_pages, "scheduled runs truncated");
                let runs = self.list(
                    &format!(
                        "/repos/{repo}/actions/runs?event=schedule&created={since}&page={page}"
                    ),
                    true,
                )?;
                let full = runs.len() as u64 >= self.s.limits.page_size;
                for run in &runs {
                    let (Some(workflow), Some(id)) =
                        (run["workflow_id"].as_u64(), run["id"].as_u64())
                    else {
                        continue;
                    };
                    let entry = workflows.entry(workflow).or_default();
                    if entry.3.is_none() {
                        entry.3 = run["path"]
                            .as_str()
                            .and_then(|p| p.strip_prefix(".github/workflows/"))
                            .filter(|f| {
                                !f.is_empty()
                                    && f.bytes()
                                        .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
                            })
                            .map(str::to_owned);
                    }
                    if run["status"] != "completed"
                        || run["conclusion"] == "cancelled"
                        || run["conclusion"] == "skipped"
                    {
                        continue;
                    }
                    entry.0 += 1;
                    if FAILED.iter().any(|c| run["conclusion"] == *c) {
                        entry.1 += 1;
                        entry.2 = entry.2.max(Some(id));
                    }
                }
                if !full {
                    break;
                }
            }
            for (ended, failed, newest, file) in workflows.into_values() {
                let page = match file {
                    Some(file) => format!("https://github.com/{repo}/actions/workflows/{file}"),
                    None => format!("https://github.com/{repo}/actions"),
                };
                let run = newest.map(|id| format!("https://github.com/{repo}/actions/runs/{id}"));
                result.push(
                    json!({"runs": ended, "failed": failed, "html_url": page, "run_url": run}),
                );
            }
        }
        Ok(result)
    }
}

/// Reads every observation. A read that fails, or that would be incomplete,
/// leaves its observation unavailable rather than failing the pass. `api`
/// is expected to be [`super::Bounded`]; `branch` is the caller's default
/// branch, whose poll and probe runs count.
pub fn collect(
    api: &dyn Api,
    s: &Settings,
    branch: &str,
    now: i64,
    previous: Option<Vec<Value>>,
) -> Snapshot {
    let measured = s
        .effectiveness
        .then(|| measure::previous(previous.as_deref()))
        .flatten()
        .cloned();
    let c = Collector {
        api,
        s,
        branch: encode(branch),
        now,
        root: format!("/repos/{}", s.dispatch_repo),
        cache: RefCell::new(HashMap::new()),
    };
    let mut snapshot = Snapshot {
        observations: BTreeMap::new(),
        previous,
    };
    let mut capture = |id: &str, read: &dyn Fn(&Observations) -> Result<Vec<Value>>| {
        let items = read(&snapshot.observations).ok();
        snapshot.observations.insert(id.to_owned(), items);
    };
    let root = &c.root;
    let got = |o: &Observations, id: &str| o.get(id).cloned().flatten();
    capture("poll", &|_| {
        c.list(
            &format!(
                "{root}/actions/workflows/{}/runs?branch={}",
                s.poll_workflow, c.branch
            ),
            true,
        )
    });
    capture("pass-errors", &|o| {
        c.pass_error_signatures(got(o, "poll").as_deref())
    });
    capture("needs-supervisor", &|o| {
        let passes = c.passes(got(o, "poll").as_ref())?;
        let notices: Vec<Value> = passes.first().and_then(|p| p["lines"].as_array())
            .into_iter().flatten().filter_map(Value::as_str)
            .filter(|line| line.starts_with("needs-supervisor: promotion handoff "))
            .map(|line| json!({"cause":"needs-supervisor", "reason":line, "html_url":passes[0]["html_url"]}))
            .collect();
        ensure!(
            notices.len() <= s.limits.max_items,
            "handoff notices truncated"
        );
        Ok(notices)
    });
    capture("runs", &|_| {
        let mut all = vec![];
        for status in RUNNING {
            all.extend(c.list(&format!("{root}/actions/runs?status={status}"), false)?);
        }
        Ok(all)
    });
    capture("broker", &|_| {
        c.list(
            &format!(
                "{root}/actions/workflows/{}/runs?branch={}",
                s.probe_workflow, c.branch
            ),
            true,
        )
    });
    capture("epics", &|_| c.epics());
    capture("queue", &|_| Ok(Collector::removals(&c.recent_pulls()?)));
    capture("dependabot", &|_| {
        let pulls: Vec<Value> = c
            .recent_pulls()?
            .into_iter()
            .filter(|p| s.merge_authors.contains(&login(&p["author"])))
            .collect();
        Ok(Collector::removals(&pulls))
    });
    capture("approved", &|_| c.approved());
    capture("infrastructure", &|o| {
        c.infrastructure(got(o, "broker").as_ref())
    });
    capture("dispatch", &|_| c.dispatch());
    capture("decisions", &|_| c.decisions());
    // A check whose optional settings are left out (an organization without
    // tracker's release train or scheduler job) reads nothing and reports ok,
    // saying it is not configured, rather than a blind spot that comes to fail.
    let unconfigured = || Ok(vec![json!({"configured": false})]);
    capture("release", &|_| match &s.release {
        Some(release) => c.release(release),
        None => unconfigured(),
    });
    capture("idle", &|o| {
        if s.scheduler_job.is_none() {
            return unconfigured();
        }
        Ok(c.passes(got(o, "poll").as_ref())?
            .iter()
            .map(|p| {
                let idle = p["lines"]
                    .as_array()
                    .is_some_and(|l| l.iter().filter_map(Value::as_str).any(idle_line));
                json!({"idle": idle, "html_url": p["html_url"]})
            })
            .collect())
    });
    capture("stuck", &|o| match &s.scheduler_job {
        Some(_) => c.stuck(got(o, "poll").as_ref()),
        None => unconfigured(),
    });
    capture("pace", &|_| c.pace());
    capture("capacity", &|o| match s.limits.capacity_margin_percent {
        Some(_) => c.capacity(got(o, "poll").as_ref()),
        None => unconfigured(),
    });
    capture("failures", &|_| c.failures());
    capture("held", &|_| c.held());
    capture("unqueued", &|o| c.unqueued(got(o, "approved").as_ref()));
    capture("unclosed", &|_| c.unclosed());
    capture("scheduled", &|_| c.scheduled());
    capture("signatures", &|_| c.failure_signatures());
    capture("queue-aged", &|_| c.aged_queue());
    capture("reviews", &|_| c.lost_reviews());
    capture("apply-failures", &|_| c.apply_failures());
    capture("stalls", &|_| c.stall_groups());
    capture("stranded", &|_| c.hold_signatures(false));
    capture("needs-you", &|_| c.hold_signatures(true));
    capture("main", &|_| c.main_signatures());
    // From the settings already read: no request.
    capture("unset", &|_| {
        Ok(s.unset.iter().map(|o| json!({"option": o})).collect())
    });
    if s.effectiveness {
        capture(measure::OPTION, &|_| {
            Ok(vec![c.effectiveness(measured.as_ref())?])
        });
    }
    snapshot
}

#[cfg(test)]
mod tests;
