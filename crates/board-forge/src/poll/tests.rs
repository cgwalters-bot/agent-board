use super::*;
use bounds::{FixBounds, FixBoundsSet};
use std::cell::Cell;
use std::cell::RefCell;

include!("reviews_tests.rs");
include!("review_refresh_tests.rs");
include!("drafts_tests.rs");
include!("dependencies_tests.rs");
include!("report_tests.rs");
include!("recovery_tests.rs");
include!("recurring_blockers_tests.rs");
include!("recommendations_tests.rs");
include!("publication_tests.rs");

/// A marker as a pass with the default attribution posts it.
pub(super) fn marker_body(state: &Value, text: &str) -> String {
    super::marker_body(state, text, &Footer::default())
}

const BOT: &str = "cgwalters-bot";
const HEAD: &str = "488f45ebacd03a8bc88dceb3d703a5322850ce77";

fn config() -> Config {
    Config {
        operator: "cgwalters".into(),
        bot: BOT.into(),
        dispatch_repo: "cgwalters-forge/tracker".into(),
        tracking_repo: "cgwalters-forge/tracker".into(),
        review_workflow: Some("review.yml".into()),
        policy: PollPolicy::default(),
    }
}

fn now() -> OffsetDateTime {
    OffsetDateTime::parse("2026-10-12T02:00:00Z", &Rfc3339).unwrap()
}

// Recorded by the tracker's poll (cgwalters-forge/tracker .github/poll/testdata):
// pull-470 is a dispatch run's pull request from the bot's fork, approved and
// green; pull-143 a draft on a branch of the repository itself whose `ci`
// failed; pull-511 one of a run cut off before it wrote a message.
fn fixture(name: &str) -> Value {
    serde_json::from_str(match name {
        "pull-470" => include_str!("../../../../fixtures/poll/pull-470.json"),
        "pull-143" => include_str!("../../../../fixtures/poll/pull-143.json"),
        "pull-511" => include_str!("../../../../fixtures/poll/pull-511.json"),
        "rules" => include_str!("../../../../fixtures/poll/rules-agentic-job.json"),
        "comments-470" => include_str!("../../../../fixtures/poll/comments-470.json"),
        _ => unreachable!("{name}"),
    })
    .unwrap()
}

fn required() -> Vec<Value> {
    required_checks(&fixture("rules"), &json!({"protected": false})).unwrap()
}

/// A branch whose classic protection requires `checks`.
fn protected(checks: Value) -> Value {
    json!({"protected": true, "protection": {"enabled": true, "required_status_checks": {
            "enforcement_level": "non_admins", "checks": checks}}})
}

/// A review; the review job's carries the marker of its run, [`REVIEW_RUN`].
fn review(state: &str, author: Value, oid: &str, body: &str) -> Value {
    let body = if author == job() {
        format!(
            "{body}\n\n<!-- gh-aw-agentic-workflow: review, id: {REVIEW_RUN}, workflow_id: agentic-job, run: https://github.com/{REPO}/actions/runs/{REVIEW_RUN} -->"
        )
    } else {
        body.to_owned()
    };
    json!({"state": state, "body": body, "submittedAt": "2026-10-12T01:00:00Z", "author": author, "commit": {"oid": oid}})
}

/// A review submitted half an hour after [`review`]'s.
fn later(mut review: Value) -> Value {
    review["submittedAt"] = "2026-10-12T01:30:00Z".into();
    review
}

/// The review job's author as GraphQL returns `github-actions[bot]`.
fn job() -> Value {
    bot("github-actions", ACTIONS_BOT_ID)
}

fn bot(login: &str, id: u64) -> Value {
    json!({"__typename": "Bot", "login": login, "databaseId": id})
}

fn user(login: &str) -> Value {
    json!({"__typename": "User", "login": login})
}

/// The run of the review job its reviews name.
const REVIEW_RUN: u64 = 38545967203;

/// The review job's run of `head` as a pass keeps it: finished after the
/// reviews [`review`] and [`later`] submit.
fn job_run(head: &Value) -> Value {
    json!({"id": REVIEW_RUN, "path": ".github/workflows/review.yml", "event": "pull_request_target",
            "head_sha": head, "status": "completed", "run_started_at": "2026-10-12T00:50:00Z",
            "updated_at": "2026-10-12T01:45:00Z", "repository": {"full_name": REPO}})
}

/// The run a pass reads for `p`, as the review job's run of its head is.
fn review_run(p: &Value) -> Option<Value> {
    review_run_id(p, &config()).map(|id| {
        let mut run = job_run(&p["headRefOid"]);
        run["id"] = id.into();
        run
    })
}

/// A recorded pull request with fields replaced and some of its head's
/// contexts changed (null removes one). Mergeable on main unless a case
/// says otherwise. The recordings predate real reviews, so unless a case
/// gives `reviews`, the recorded `review` status becomes the review job's
/// review of the head. They predate `pageInfo` too: each of [`CONNECTIONS`] is
/// complete unless `truncated` sets its flag (null removes it).
fn pull(name: &str, change: Value) -> Value {
    let mut p = fixture(name);
    p["mergeable"] = "MERGEABLE".into();
    p["mergeStateStatus"] = "CLEAN".into();
    // The recordings predate `baseRepository`; the forge is public.
    p["baseRepository"] = json!({"nameWithOwner": REPO, "isPrivate": false,
            "defaultBranchRef": {"name": "main"}});
    p["baseRefName"] = "main".into();
    // And `state`: they were recorded open.
    p["state"] = "OPEN".into();
    p["reviewRequests"] = json!({"nodes": [], "pageInfo": {"hasNextPage": false}});
    let mut change = change.as_object().cloned().unwrap_or_default();
    let contexts = change.remove("contexts");
    let truncated = change.remove("truncated");
    let explicit = change.contains_key("reviews");
    for (key, value) in change {
        p[key] = value;
    }
    let list = p
        .pointer_mut("/commits/nodes/0/commit/statusCheckRollup/contexts/nodes")
        .and_then(Value::as_array_mut)
        .unwrap();
    for check in list.iter_mut() {
        if check["__typename"] == "CheckRun" {
            check["checkSuite"] = json!({"app": {"databaseId": 15368}});
        }
    }
    for (key, value) in contexts
        .as_ref()
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let index = list
            .iter()
            .position(|n| n["name"] == *key || n["context"] == *key)
            .unwrap_or_else(|| panic!("fixture has no context {key}"));
        if value.is_null() {
            list.remove(index);
        } else {
            for (field, v) in value.as_object().unwrap() {
                list[index][field] = v.clone();
            }
        }
    }
    if !explicit {
        let status = list
            .iter()
            .find(|n| n["context"] == REVIEW_CONTEXT)
            .map(|n| text(n, "/state").to_owned());
        let head = text(&p, "/headRefOid").to_owned();
        p["reviews"] = json!({"nodes": match status.as_deref() {
            Some("SUCCESS") => vec![review("APPROVED", job(), &head, "VERDICT: APPROVE")],
            Some("FAILURE") => vec![review("CHANGES_REQUESTED", job(), &head, "VERDICT: CHANGES")],
            _ => vec![],
        }});
    }
    if p.get("series").is_none() {
        p["series"] = json!({"nodes": []});
    }
    // And `closingIssuesReferences`: they close none unless a case says so.
    if p.get("closingIssuesReferences").is_none() {
        p["closingIssuesReferences"] = json!({"nodes": []});
    }
    for (pointer, what) in CONNECTIONS {
        let (connection, flag) = pointer.rsplit_once("/pageInfo/").unwrap();
        let info = p.pointer_mut(connection).unwrap().as_object_mut().unwrap();
        match truncated.as_ref().and_then(|t| t.get(what)) {
            Some(Value::Null) => {
                info.remove("pageInfo");
            }
            Some(value) => {
                info.insert("pageInfo".into(), json!({flag: value}));
            }
            None => {
                info.entry("pageInfo").or_insert(json!({flag: false}));
            }
        }
    }
    p
}

/// A marker as the bot's comment carries it.
fn marker(state: Value) -> Marker {
    let comment =
        json!({"id": 1, "user": {"login": BOT}, "body": marker_body(&state, "Fix round.")});
    let marker = find_marker(&[comment], BOT);
    assert_eq!(marker.rounds, state["rounds"].as_u64().unwrap(), "{state}");
    marker
}

/// A body that ends at a checkpoint, as agentic-job opens a draft.
fn checkpointed(reason: &str) -> String {
    format!(
        "Wrote the parser.\n\n{CHECKPOINT_FENCE}\n{}\n```\n",
        json!({"reason": reason, "done": "the parser", "left": "its tests", "next": "add tests"})
    )
}

#[test]
fn decide_table() {
    let failed_run = json!({"status": "completed", "conclusion": "failure", "updated_at": "2026-10-12T01:59:30Z"});
    let running = json!({"status": "in_progress", "updated_at": "2026-10-12T01:00:00Z"});
    let reworded = json!({"nodes": [{"commit": {"oid": "f".repeat(40), "messageHeadline": "check: Say why"}}]});
    let partial_title = "[partial: stopped at a limit] Wrote the first half";
    let partial_body = "**Partial work.** The run was stopped at its timeout before the task was done; this is what it handed back.\n\nrest";
    let ci_failed = json!({"ci": {"conclusion": "FAILURE"}});
    let changes = json!({"review": {"state": "FAILURE"}});
    let label = json!({"nodes": [{"name": LABEL}]});
    let approval_label = json!({"nodes": [{"name": OPERATOR_APPROVAL_LABEL}]});
    // A closed issue with `labels`, read whole unless `more` is set.
    let closes = |labels: &[&str], more: bool| {
        json!({"nodes": [{"labels": {"nodes": labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>(),
                "pageInfo": {"hasNextPage": more}}}]})
    };
    let operator_approved = |oid: &str| json!({"nodes": [review("APPROVED", job(), HEAD, ""), later(review("APPROVED", user("cgwalters"), oid, ""))]});
    let someone = json!({"login": "someone"});
    let head_511 = text(&fixture("pull-511"), "/headRefOid").to_owned();
    let none = Value::Null;
    let described = "docs: Explain the exemption\n\nThe review relies on it.";
    let continued = json!({"rounds": 0, "continued": 1, "continuing": true, "sha": "older"});
    let retitle = json!({"continuation": {"retitle": true}});
    let diagnostic = json!({"diagnosticPool": "large"});
    let rebase = json!({"rebaseRounds": 2});
    // An outage issue as tracker's broker.cjs opens it, and the policy
    // that reads them with a ten-minute lead.
    let outage = |lead: u64| json!({"brokerOutage": {"repository": "cgwalters-forge/tracker", "author": BOT, "leadSeconds": lead}});
    let issue = |created: &str, closed: Option<&str>| {
        json!({"number": 9, "state": if closed.is_some() { "closed" } else { "open" },
            "created_at": created, "closed_at": closed, "user": {"login": BOT},
            "body": format!("{OUTAGE_MARKER}\nBroker unreachable from the dispatch tailnet path.")})
    };
    let closed = issue("2026-10-12T01:50:00Z", Some("2026-10-12T01:59:50Z"));
    let open = issue("2026-10-12T01:50:00Z", None);
    let changed = |key: &str, value: Value| {
        let mut changed = closed.clone();
        changed[key] = value;
        changed
    };
    let refunded = json!({"rounds": 0, "pool": "claude"});
    // A run's attempt `n`, created an hour ago unless it says when.
    let attempt = |run: &Value, n: u64| {
        let mut run = run.clone();
        run["run_attempt"] = n.into();
        if run.get("created_at").is_none() {
            run["created_at"] = "2026-10-12T01:00:00Z".into();
        }
        run
    };
    #[rustfmt::skip]
        // Name, fixture, change (with the head commit's `message`, the
        // `policy`, and the `outage` issues read or why they were not), marker,
        // fix run, action and round.
        type Case<'a> = (&'a str, &'a str, Value, Value, Value, &'a str, Option<u64>);
    let cases: Vec<Case> = vec![
        (
            "a green approved answer waits while queued",
            "pull-470",
            json!({}),
            json!({"rounds": 1, "sha": HEAD, "run": 7, "answering": true}),
            json!({"status": "queued"}),
            "wait",
            None,
        ),
        (
            "a green approved answer waits while running even after a push",
            "pull-470",
            json!({}),
            json!({"rounds": 1, "sha": "older", "run": 7, "answering": true}),
            running.clone(),
            "wait",
            None,
        ),
        (
            "a green approved answer with a failed run stops",
            "pull-470",
            json!({}),
            json!({"rounds": 1, "sha": HEAD, "run": 7, "answering": true}),
            failed_run.clone(),
            "needs-human",
            None,
        ),
        (
            "an answer without a run id waits even after a push",
            "pull-470",
            json!({}),
            json!({"rounds": 1, "sha": "older", "answering": true, "at": "2026-10-12T01:59:30Z"}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "an answer without a run id eventually stops",
            "pull-470",
            json!({}),
            json!({"rounds": 1, "sha": "older", "answering": true, "at": "2026-10-01T01:59:30Z"}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "a successful answer with no change eventually stops",
            "pull-470",
            json!({}),
            json!({"rounds": 1, "sha": HEAD, "run": 7, "answering": true}),
            json!({"status": "completed", "conclusion": "success", "updated_at": "2026-10-01T01:59:30Z"}),
            "needs-human",
            None,
        ),
        (
            "a successful answer with a new head releases the hold",
            "pull-470",
            json!({}),
            json!({"rounds": 1, "sha": "older", "run": 7, "answering": true}),
            json!({"status": "completed", "conclusion": "success"}),
            "merge",
            None,
        ),
        (
            "approved and green merges",
            "pull-470",
            json!({}),
            json!({"rounds": 0}),
            none.clone(),
            "merge",
            None,
        ),
        (
            "approved with auto-merge on is left alone",
            "pull-470",
            json!({"autoMergeRequest": {"enabledAt": "x"}}),
            json!({"rounds": 0}),
            none.clone(),
            "skip",
            None,
        ),
        (
            "approved and queued is left alone",
            "pull-470",
            json!({"mergeQueueEntry": {"state": "QUEUED"}}),
            json!({"rounds": 0}),
            none.clone(),
            "skip",
            None,
        ),
        (
            "approved but conflicting gets a fix",
            "pull-470",
            json!({"mergeable": CONFLICTING}),
            json!({"rounds": 0}),
            none.clone(),
            "fix",
            Some(1),
        ),
        (
            "conflicting with no verdict yet gets a fix",
            "pull-470",
            json!({"mergeable": CONFLICTING, "contexts": {"review": null}}),
            json!({"rounds": 0}),
            none.clone(),
            "fix",
            Some(1),
        ),
        (
            "a conflict with a fix running for this head waits",
            "pull-470",
            json!({"mergeable": CONFLICTING}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            running.clone(),
            "wait",
            None,
        ),
        (
            "a conflict with the rounds exhausted goes to a human",
            "pull-470",
            json!({"mergeable": CONFLICTING}),
            json!({"rounds": FIX_ROUNDS, "sha": "older"}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "an approved conflict past its fix rounds is rebased apart from them",
            "pull-470",
            json!({"mergeable": CONFLICTING, "policy": rebase.clone()}),
            json!({"rounds": FIX_ROUNDS, "sha": "older"}),
            none.clone(),
            "rebase",
            Some(1),
        ),
        // With `pr.noMerge` too (below): a midstream draft is followed.
        (
            "an approved draft with no checkpoint that conflicts is rebased",
            "pull-470",
            json!({"isDraft": true, "mergeable": CONFLICTING, "policy": rebase.clone()}),
            json!({"rounds": 0}),
            none.clone(),
            "rebase",
            Some(1),
        ),
        (
            "the next rebase round counts on from the marker",
            "pull-470",
            json!({"mergeable": CONFLICTING, "policy": rebase.clone()}),
            json!({"rounds": 1, "rebased": 1, "sha": "older"}),
            none.clone(),
            "rebase",
            Some(2),
        ),
        (
            "rebase rounds used, an approved conflict stops without spending fix rounds",
            "pull-470",
            json!({"mergeable": CONFLICTING, "policy": rebase.clone()}),
            json!({"rounds": 0, "rebased": 2, "sha": "older"}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "a marker's rebase count past the cap reads as the cap",
            "pull-470",
            json!({"mergeable": CONFLICTING, "policy": {"rebaseRounds": REBASE_ROUNDS_LIMIT}}),
            json!({"rounds": FIX_ROUNDS, "rebased": 99, "sha": "older"}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "both kinds of rounds used goes to a human",
            "pull-470",
            json!({"mergeable": CONFLICTING, "policy": rebase.clone()}),
            json!({"rounds": FIX_ROUNDS, "rebased": 2, "sha": "older"}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "a conflict with no verdict is a rebase round",
            "pull-470",
            json!({"mergeable": CONFLICTING, "contexts": {"review": null}, "policy": rebase.clone()}),
            json!({"rounds": 0}),
            none.clone(),
            "rebase",
            Some(1),
        ),
        (
            "a conflict with a failed check is not a rebase round",
            "pull-470",
            json!({"mergeable": CONFLICTING, "contexts": ci_failed.clone(), "policy": rebase.clone()}),
            json!({"rounds": FIX_ROUNDS, "sha": "older"}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "a rebase round running for this head waits",
            "pull-470",
            json!({"mergeable": CONFLICTING, "policy": rebase.clone()}),
            json!({"rounds": FIX_ROUNDS, "rebased": 1, "rebasing": true, "sha": HEAD, "run": 7}),
            running.clone(),
            "wait",
            None,
        ),
        (
            "a rebase round that failed goes to a human",
            "pull-470",
            json!({"mergeable": CONFLICTING, "policy": rebase.clone()}),
            json!({"rounds": 0, "rebased": 1, "rebasing": true, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "needs-human",
            None,
        ),
        (
            "a failed rebase round is not counted as a fix round",
            "pull-470",
            json!({"mergeable": CONFLICTING, "contexts": ci_failed.clone(), "policy": rebase.clone()}),
            json!({"rounds": 0, "rebased": 1, "rebasing": true, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "needs-human",
            None,
        ),
        (
            "the bot's release-train conflict is rebased as a dispatch one is",
            "pull-470",
            json!({"mergeable": CONFLICTING, "headRefName": "release-train/v1.2.3", "policy": rebase.clone()}),
            json!({"rounds": FIX_ROUNDS, "sha": "older"}),
            none.clone(),
            "rebase",
            Some(1),
        ),
        (
            "the bot's release-train branch gets a fix round as a dispatch one does",
            "pull-470",
            json!({"headRefName": "release-train/v1.2.3", "contexts": ci_failed.clone()}),
            json!({"rounds": 0}),
            none.clone(),
            "fix",
            Some(1),
        ),
        (
            "another fork's conflicting branch gets no fix",
            "pull-470",
            json!({"mergeable": CONFLICTING, "headRepositoryOwner": someone}),
            json!({"rounds": 0}),
            none.clone(),
            "skip",
            None,
        ),
        (
            "approved with mergeability unknown waits",
            "pull-470",
            json!({"mergeable": "UNKNOWN"}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "approved with ci running waits",
            "pull-470",
            json!({"contexts": {"ci": {"status": "IN_PROGRESS", "conclusion": null}}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "approved with ci not reported waits",
            "pull-470",
            json!({"contexts": {"ci": null}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "no review waits",
            "pull-470",
            json!({"contexts": {"review": null}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "pending review waits",
            "pull-470",
            json!({"contexts": {"review": {"state": "PENDING"}}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "a draft with no checkpoint is not marked ready on its checks",
            "pull-470",
            json!({"isDraft": true, "contexts": {"review": null, "ci": {"status": "QUEUED", "conclusion": null}}}),
            json!({"rounds": 0}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "a green draft with no checkpoint is not marked ready either",
            "pull-470",
            json!({"isDraft": true}),
            json!({"rounds": 0}),
            none.clone(),
            "needs-human",
            None,
        ),
        // A draft is a checkpoint (agentic-job#691): it is continued.
        (
            "a checkpoint draft gets a continuation",
            "pull-470",
            json!({"isDraft": true, "body": checkpointed("budget"), "contexts": {"review": null}}),
            json!({"rounds": 0}),
            none.clone(),
            "continue",
            Some(1),
        ),
        (
            "a checkpoint draft with failed ci is continued, not fixed",
            "pull-470",
            json!({"isDraft": true, "body": checkpointed("runtime"), "contexts": ci_failed}),
            json!({"rounds": 0}),
            none.clone(),
            "continue",
            Some(1),
        ),
        (
            "continuation rounds are counted apart from fix rounds",
            "pull-470",
            json!({"isDraft": true, "body": checkpointed("cap")}),
            json!({"rounds": FIX_ROUNDS, "continued": 1, "sha": "older"}),
            none.clone(),
            "continue",
            Some(2),
        ),
        (
            "a continuation running for this head waits",
            "pull-470",
            json!({"isDraft": true, "body": checkpointed("budget")}),
            json!({"rounds": 0, "continued": 1, "continuing": true, "sha": HEAD, "run": 7}),
            running.clone(),
            "wait",
            None,
        ),
        (
            "a continuation that failed without a push goes to a human",
            "pull-470",
            json!({"isDraft": true, "body": checkpointed("budget")}),
            json!({"rounds": 0, "continued": 1, "continuing": true, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "needs-human",
            None,
        ),
        (
            "continuation rounds used up go to a human",
            "pull-470",
            json!({"isDraft": true, "body": checkpointed("budget")}),
            json!({"rounds": 0, "continued": 2, "sha": "older"}),
            none.clone(),
            "needs-human",
            None,
        ),
        // With `unstall`, a held draft gets one fresh round first (#666).
        (
            "unstall: continuation rounds used up get a fresh round",
            "pull-470",
            json!({"isDraft": true, "body": checkpointed("budget"), "unstall": true}),
            json!({"rounds": 0, "continued": 2, "sha": "older"}),
            none.clone(),
            "continue",
            Some(3),
        ),
        (
            "unstall: no fresh round where continuations are off",
            "pull-470",
            json!({"isDraft": true, "body": checkpointed("budget"), "unstall": true, "policy": {"continuation": {"rounds": 0}}}),
            json!({"rounds": 0}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "unstall: a failed continuation gets a fresh round",
            "pull-470",
            json!({"isDraft": true, "body": checkpointed("budget"), "unstall": true}),
            json!({"rounds": 0, "continued": 1, "continuing": true, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "continue",
            Some(3),
        ),
        (
            "unstall: a running fresh round waits",
            "pull-470",
            json!({"isDraft": true, "body": checkpointed("budget"), "unstall": true}),
            json!({"rounds": 0, "continued": 3, "continuing": true, "sha": HEAD, "run": 7}),
            running.clone(),
            "wait",
            None,
        ),
        (
            "unstall: a failed fresh round goes to a human",
            "pull-470",
            json!({"isDraft": true, "body": checkpointed("budget"), "unstall": true}),
            json!({"rounds": 0, "continued": 3, "continuing": true, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "needs-human",
            None,
        ),
        (
            "unstall: a fresh round that left a draft goes to a human",
            "pull-470",
            json!({"isDraft": true, "body": checkpointed("budget"), "unstall": true}),
            json!({"rounds": 0, "continued": 3, "sha": "older"}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "removing needs-human gives continuation rounds back",
            "pull-470",
            json!({"isDraft": true, "body": checkpointed("budget")}),
            json!({"stopped": true, "rounds": 0, "continued": 2, "sha": "older"}),
            none.clone(),
            "continue",
            Some(1),
        ),
        (
            "a draft with an unreadable checkpoint goes to a human",
            "pull-470",
            json!({"isDraft": true, "body": format!("{}{}", checkpointed("budget"), checkpointed("cap"))}),
            json!({"rounds": 0}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "another fork's checkpoint draft is left alone",
            "pull-470",
            json!({"isDraft": true, "body": checkpointed("budget"), "headRepositoryOwner": someone}),
            json!({"rounds": 0}),
            none.clone(),
            "skip",
            None,
        ),
        (
            "a checkpoint draft on our own branch is its author's",
            "pull-143",
            json!({"body": checkpointed("budget")}),
            json!({"rounds": 0}),
            none.clone(),
            "skip",
            None,
        ),
        (
            "a ready pull request merges past a failed continuation on the current head",
            "pull-470",
            json!({"isDraft": false, "body": checkpointed("incomplete")}),
            json!({"rounds": 0, "continued": 1, "continuing": true, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "merge",
            None,
        ),
        (
            "a ready pull request merges past a continuation marker on an older head",
            "pull-470",
            json!({"isDraft": false, "body": checkpointed("incomplete")}),
            json!({"rounds": 0, "continued": 1, "continuing": true, "sha": "older", "run": 7}),
            // The poll does not read a continuation run for an older head.
            none.clone(),
            "merge",
            None,
        ),
        (
            "a draft with failed ci gets a fix, not ready",
            "pull-470",
            json!({"isDraft": true, "contexts": ci_failed}),
            json!({"rounds": 0}),
            none.clone(),
            "fix",
            Some(1),
        ),
        (
            "changes requested starts round 1",
            "pull-470",
            json!({"contexts": changes}),
            json!({"rounds": 0}),
            none.clone(),
            "fix",
            Some(1),
        ),
        (
            "failed required check starts round 2 on a new head",
            "pull-470",
            json!({"contexts": ci_failed}),
            json!({"rounds": 1, "sha": "older"}),
            none.clone(),
            "fix",
            Some(2),
        ),
        (
            "a failed check that is not required is ignored",
            "pull-470",
            json!({"contexts": {"rust": {"conclusion": "FAILURE"}}}),
            json!({"rounds": 0}),
            none.clone(),
            "merge",
            None,
        ),
        (
            "a fix already started for this head waits",
            "pull-470",
            json!({"contexts": changes}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            running.clone(),
            "wait",
            None,
        ),
        (
            "a fix that just succeeded gets time to show its push",
            "pull-470",
            json!({"contexts": changes}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            json!({"status": "completed", "conclusion": "success", "updated_at": "2026-10-12T01:58:00Z"}),
            "wait",
            None,
        ),
        (
            "a fix that succeeded without a push is counted and the next round starts",
            "pull-470",
            json!({"contexts": changes}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            json!({"status": "completed", "conclusion": "success", "updated_at": "2026-10-12T01:00:00Z"}),
            "fix",
            Some(2),
        ),
        (
            "the last fix round that succeeded without a push goes to a human",
            "pull-470",
            json!({"contexts": changes}),
            json!({"rounds": FIX_ROUNDS, "sha": HEAD, "run": 7}),
            json!({"status": "completed", "conclusion": "success", "updated_at": "2026-10-12T01:00:00Z"}),
            "needs-human",
            None,
        ),
        (
            "a fix run that just failed is counted at once, with a round left",
            "pull-470",
            json!({"contexts": changes}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "fix",
            Some(2),
        ),
        (
            "a failed fix run with no round left goes to a human",
            "pull-470",
            json!({"contexts": changes}),
            json!({"rounds": FIX_ROUNDS, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "needs-human",
            None,
        ),
        (
            "a failed diagnostic round goes to a human",
            "pull-470",
            json!({"contexts": changes}),
            json!({"rounds": 1, "diagnosed": true, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "needs-human",
            None,
        ),
        (
            "a cancelled fix run for a conflict is blocked at once",
            "pull-470",
            json!({"mergeable": CONFLICTING}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            json!({"status": "completed", "conclusion": "cancelled", "updated_at": "2026-10-12T01:59:30Z"}),
            "needs-human",
            None,
        ),
        (
            "a failed fix run whose push shows is the next head's business",
            "pull-470",
            json!({"contexts": changes}),
            json!({"rounds": 1, "sha": "older", "run": 7}),
            failed_run.clone(),
            "fix",
            Some(2),
        ),
        (
            "a fix with no run id times out to a human",
            "pull-470",
            json!({"contexts": changes}),
            json!({"rounds": 1, "sha": HEAD, "at": "2026-10-11T12:00:00Z"}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "rounds exhausted goes to a human",
            "pull-470",
            json!({"contexts": changes}),
            json!({"rounds": FIX_ROUNDS, "sha": "older"}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "needs-human is never touched again",
            "pull-470",
            json!({"labels": label, "contexts": changes}),
            json!({"rounds": 0}),
            none.clone(),
            "skip",
            None,
        ),
        // The markers needs-human leaves, once the label is gone again (tracker#511).
        (
            "removing needs-human starts again on the head the fix did not change",
            "pull-470",
            json!({"contexts": changes}),
            json!({"stopped": true, "rounds": 1, "sha": HEAD, "run": 7}),
            json!({"status": "completed", "updated_at": "2026-10-12T01:00:00Z"}),
            "fix",
            Some(1),
        ),
        (
            "removing needs-human gives used-up rounds back",
            "pull-470",
            json!({"contexts": changes}),
            json!({"stopped": true, "rounds": FIX_ROUNDS, "sha": "older"}),
            none.clone(),
            "fix",
            Some(1),
        ),
        (
            "removing needs-human retries a fix run that could not be started",
            "pull-470",
            json!({"contexts": changes}),
            json!({"stopped": true, "rounds": 1, "sha": HEAD, "at": "2026-10-12T01:59:00Z"}),
            none.clone(),
            "fix",
            Some(1),
        ),
        (
            "removing needs-human on a conflicting head rebases it",
            "pull-470",
            json!({"mergeable": CONFLICTING}),
            json!({"stopped": true, "rounds": FIX_ROUNDS, "sha": HEAD, "run": 7}),
            json!({"status": "completed", "updated_at": "2026-10-12T01:00:00Z"}),
            "fix",
            Some(1),
        ),
        (
            "a stopped pull request still labelled stays stopped",
            "pull-470",
            json!({"labels": label, "contexts": changes}),
            json!({"stopped": true, "rounds": FIX_ROUNDS, "sha": HEAD}),
            none.clone(),
            "skip",
            None,
        ),
        (
            "a stopped pull request that is approved and green merges",
            "pull-470",
            json!({}),
            json!({"stopped": true, "rounds": FIX_ROUNDS, "sha": HEAD}),
            none.clone(),
            "merge",
            None,
        ),
        (
            "a failing draft on our own branch is its author's",
            "pull-143",
            json!({}),
            json!({"rounds": 0}),
            none.clone(),
            "skip",
            None,
        ),
        (
            "a green draft on our own branch is its author's",
            "pull-143",
            json!({"contexts": {"ci": {"conclusion": "SUCCESS"}}}),
            json!({"rounds": 0}),
            none.clone(),
            "skip",
            None,
        ),
        (
            "another fork's dispatch/ branch gets no fix",
            "pull-470",
            json!({"headRepositoryOwner": someone, "reviews": {"nodes": [review("CHANGES_REQUESTED", user("cgwalters"), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "skip",
            None,
        ),
        // A head the bot may push to outside its fork is its own only
        // where `headOwners` names that head's owner: the promoted
        // upstream pull request from the midstream organization's fork,
        // and a `bot/` branch within that fork.
        (
            "an operator-approved ready headOwners branch merges by default",
            "pull-470",
            json!({"isCrossRepository": false, "headRepositoryOwner": {"login": "cgwalters-forge"},
                    "headRefName": "bot/lint-erofs", "headOwners": ["cgwalters-forge"],
                    "reviews": {"nodes": [review("APPROVED", user("cgwalters"), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "merge",
            None,
        ),
        (
            "a head in a headOwners fork gets a fix",
            "pull-470",
            json!({"headRepositoryOwner": {"login": "cgwalters-forge"}, "headRefName": "bot/fsck-layout",
                    "reviews": {"nodes": [review("CHANGES_REQUESTED", user("cgwalters"), HEAD, "")]},
                    "headOwners": ["cgwalters-bot", "cgwalters-forge"]}),
            json!({"rounds": 0}),
            none.clone(),
            "fix",
            Some(1),
        ),
        (
            "a head in that fork gets no fix without headOwners",
            "pull-470",
            json!({"headRepositoryOwner": {"login": "cgwalters-forge"}, "headRefName": "bot/fsck-layout",
                    "reviews": {"nodes": [review("CHANGES_REQUESTED", user("cgwalters"), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "skip",
            None,
        ),
        (
            "a bot/ branch within a headOwners repository gets a fix",
            "pull-470",
            json!({"isCrossRepository": false, "headRepositoryOwner": {"login": "cgwalters-forge"}, "headRefName": "bot/lint-erofs",
                    "reviews": {"nodes": [review("CHANGES_REQUESTED", user("cgwalters"), HEAD, "")]},
                    "headOwners": ["cgwalters-forge"]}),
            json!({"rounds": 0}),
            none.clone(),
            "fix",
            Some(1),
        ),
        (
            "another author's head in a headOwners fork gets no fix",
            "pull-470",
            json!({"author": {"login": "someone"}, "headRepositoryOwner": {"login": "cgwalters-forge"},
                    "reviews": {"nodes": [review("CHANGES_REQUESTED", user("cgwalters"), HEAD, "")]},
                    "headOwners": ["cgwalters-forge"]}),
            json!({"rounds": 0}),
            none.clone(),
            "skip",
            None,
        ),
        // The review job's approval counts from the bot's fork alone:
        // a branch of the repository could approve itself.
        (
            "a headOwners branch of the repository approving itself is not merged",
            "pull-470",
            json!({"isCrossRepository": false, "headRepositoryOwner": {"login": "cgwalters-forge"},
                    "headOwners": ["cgwalters-forge"]}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "an approved and green placeholder gets a fix for its messages, not a merge",
            "pull-511",
            json!({}),
            json!({"rounds": 0}),
            none.clone(),
            "fix",
            Some(1),
        ),
        (
            "a placeholder draft gets a fix, not ready",
            "pull-511",
            json!({"isDraft": true, "contexts": {"review": null}}),
            json!({"rounds": 0}),
            none.clone(),
            "fix",
            Some(1),
        ),
        (
            "a placeholder with a fix running waits",
            "pull-511",
            json!({}),
            json!({"rounds": 1, "sha": head_511, "run": 7}),
            running.clone(),
            "wait",
            None,
        ),
        (
            "a placeholder with the rounds used up goes to a human",
            "pull-511",
            json!({}),
            json!({"rounds": FIX_ROUNDS, "sha": "older"}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "a placeholder title over reworded commits goes to a human",
            "pull-511",
            json!({"series": reworded}),
            json!({"rounds": 1, "sha": "older"}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "a placeholder title on a draft is not marked ready",
            "pull-511",
            json!({"series": reworded, "isDraft": true}),
            json!({"rounds": 0}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "a title the author wrote over reworded commits merges",
            "pull-511",
            json!({"series": reworded, "title": "check: Say why"}),
            json!({"rounds": 0}),
            none.clone(),
            "merge",
            None,
        ),
        (
            "a title that only mentions an agent run merges",
            "pull-470",
            json!({"title": "docs: Explain what Agent run 12 printed"}),
            json!({"rounds": 0}),
            none.clone(),
            "merge",
            None,
        ),
        (
            "a partial title is not merged",
            "pull-470",
            json!({"title": partial_title}),
            json!({"rounds": 0}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "a partial description is not merged",
            "pull-470",
            json!({"body": partial_body}),
            json!({"rounds": 0}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "a partial draft is not marked ready",
            "pull-470",
            json!({"title": partial_title, "body": partial_body, "isDraft": true, "contexts": {"review": null}}),
            json!({"rounds": 0}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "a partial pull request with failed ci gets its fix first",
            "pull-470",
            json!({"title": partial_title, "contexts": ci_failed}),
            json!({"rounds": 0}),
            none.clone(),
            "fix",
            Some(1),
        ),
        (
            "another fork's placeholder is left alone",
            "pull-511",
            json!({"headRepositoryOwner": someone}),
            json!({"rounds": 0}),
            none.clone(),
            "skip",
            None,
        ),
        (
            "our own branch marked partial is its author's",
            "pull-143",
            json!({"title": partial_title, "isDraft": false, "contexts": {"ci": {"conclusion": "SUCCESS"}}}),
            json!({"rounds": 0}),
            none.clone(),
            "skip",
            None,
        ),
        // A continuation that completed partial work; `retitle` is off by default.
        (
            "a continued partial pull request is retitled from its head commit",
            "pull-470",
            json!({"title": partial_title, "body": partial_body, "message": described, "policy": retitle}),
            continued.clone(),
            none.clone(),
            "retitle",
            None,
        ),
        (
            "it is left to a human without retitle",
            "pull-470",
            json!({"title": partial_title, "message": described}),
            continued.clone(),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "or where no continuation ran",
            "pull-470",
            json!({"title": partial_title, "message": described, "policy": retitle}),
            json!({"rounds": 0}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "a fix round after the continuation can complete it too",
            "pull-470",
            json!({"title": partial_title, "message": described, "policy": retitle}),
            json!({"rounds": 1, "continued": 1, "sha": "older"}),
            none.clone(),
            "retitle",
            None,
        ),
        (
            "or where the continuation pushed nothing",
            "pull-470",
            json!({"title": partial_title, "message": described, "policy": retitle}),
            json!({"rounds": 0, "continued": 1, "continuing": true, "sha": HEAD}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "or where it is still a draft",
            "pull-470",
            json!({"title": partial_title, "isDraft": true, "message": described, "policy": retitle, "contexts": {"review": null}}),
            continued.clone(),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "or where the head commit is the partial run's own",
            "pull-470",
            json!({"title": partial_title, "message": format!("{partial_title}\n\n{partial_body}"), "policy": retitle}),
            continued.clone(),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "or has no body to describe it",
            "pull-470",
            json!({"title": partial_title, "message": "docs: Explain the exemption", "policy": retitle}),
            continued.clone(),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "or carries a checkpoint",
            "pull-470",
            json!({"title": partial_title, "message": format!("{described}\n\n{}", checkpointed("budget")), "policy": retitle}),
            continued.clone(),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "or a subject longer than a title may be",
            "pull-470",
            json!({"title": partial_title, "message": format!("{}\n\nWhy.", "a".repeat(TITLE_LIMIT + 1)), "policy": retitle}),
            continued.clone(),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "failures are fixed before it is retitled",
            "pull-470",
            json!({"title": partial_title, "message": described, "policy": retitle, "contexts": ci_failed}),
            continued.clone(),
            none.clone(),
            "fix",
            Some(1),
        ),
        // The diagnostic round: one more after the fix rounds, where a pool is set.
        (
            "fix rounds used up get a diagnostic round where a pool is set",
            "pull-470",
            json!({"contexts": ci_failed, "policy": diagnostic}),
            json!({"rounds": FIX_ROUNDS, "sha": "older"}),
            none.clone(),
            "fix",
            Some(FIX_ROUNDS + 1),
        ),
        (
            "a review's change request gets one too",
            "pull-470",
            json!({"contexts": changes, "policy": diagnostic}),
            json!({"rounds": FIX_ROUNDS, "sha": "older"}),
            none.clone(),
            "fix",
            Some(FIX_ROUNDS + 1),
        ),
        (
            "the diagnostic round running waits",
            "pull-470",
            json!({"contexts": ci_failed, "policy": diagnostic}),
            json!({"rounds": FIX_ROUNDS + 1, "sha": HEAD, "run": 7}),
            running.clone(),
            "wait",
            None,
        ),
        (
            "a diagnostic round that failed goes to a human",
            "pull-470",
            json!({"contexts": ci_failed, "policy": diagnostic}),
            json!({"rounds": FIX_ROUNDS + 1, "sha": "older"}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "and one whose run ended with the head as it was",
            "pull-470",
            json!({"contexts": ci_failed, "policy": diagnostic}),
            json!({"rounds": FIX_ROUNDS + 1, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "needs-human",
            None,
        ),
        (
            "removing needs-human gives fix rounds back first",
            "pull-470",
            json!({"contexts": ci_failed, "policy": diagnostic}),
            json!({"rounds": FIX_ROUNDS + 1, "sha": "older", "stopped": true}),
            none.clone(),
            "fix",
            Some(1),
        ),
        // The verdict is a review of the head by the operator or the review job.
        (
            "an approval of an older head waits for one of this head",
            "pull-470",
            json!({"reviews": {"nodes": [review("APPROVED", job(), "older", "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "a change request of an older head spends no round",
            "pull-470",
            json!({"reviews": {"nodes": [review("CHANGES_REQUESTED", job(), "older", "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "a visitor's approval does not merge",
            "pull-470",
            json!({"reviews": {"nodes": [review("APPROVED", user("someone"), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "a visitor's change request spends no round",
            "pull-470",
            json!({"reviews": {"nodes": [review("APPROVED", job(), HEAD, ""), review("CHANGES_REQUESTED", user("someone"), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "merge",
            None,
        ),
        (
            "the operator's approval of the head merges, with no review status or VERDICT comment",
            "pull-470",
            json!({"contexts": {"review": null}, "reviews": {"nodes": [review("APPROVED", user("cgwalters"), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "merge",
            None,
        ),
        (
            "the operator's approval after a change request merges",
            "pull-470",
            json!({"reviews": {"nodes": [review("CHANGES_REQUESTED", job(), HEAD, ""), review("APPROVED", user("cgwalters"), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "merge",
            None,
        ),
        (
            "the operator's change request after an approval gets a fix",
            "pull-470",
            json!({"reviews": {"nodes": [review("APPROVED", job(), HEAD, ""), review("CHANGES_REQUESTED", user("cgwalters"), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "fix",
            Some(1),
        ),
        (
            "a withheld approval waits for a human",
            "pull-470",
            json!({"reviews": {"nodes": [review("COMMENTED", job(), HEAD, &format!("{WITHHELD}\n\nVERDICT: APPROVE"))]}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "the operator's approval over a withheld one merges",
            "pull-470",
            json!({"reviews": {"nodes": [review("COMMENTED", job(), HEAD, WITHHELD), review("APPROVED", user("cgwalters"), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "merge",
            None,
        ),
        (
            "a dismissed approval counts for nothing",
            "pull-470",
            json!({"reviews": {"nodes": [review("DISMISSED", job(), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        // The review job is the Actions bot by its id; a login proves nothing.
        (
            "the review job's approval of the head merges",
            "pull-470",
            json!({"reviews": {"nodes": [review("APPROVED", job(), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "merge",
            None,
        ),
        (
            "the review job's change request of the head gets a fix",
            "pull-470",
            json!({"reviews": {"nodes": [review("CHANGES_REQUESTED", job(), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "fix",
            Some(1),
        ),
        // A branch of the repository could add a workflow that approves it.
        (
            "an Actions approval of a green branch of the repository itself is left to a person",
            "pull-143",
            json!({"isDraft": false, "headRefOid": HEAD, "contexts": {"ci": {"conclusion": "SUCCESS"}}, "reviews": {"nodes": [review("APPROVED", job(), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "skip",
            None,
        ),
        (
            "the review job's approval in a private repository waits",
            "pull-470",
            json!({"baseRepository": {"nameWithOwner": REPO, "isPrivate": true, "defaultBranchRef": {"name": "main"}}, "reviews": {"nodes": [review("APPROVED", job(), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "the review job's approval where privacy is unknown waits",
            "pull-470",
            json!({"baseRepository": {"nameWithOwner": REPO, "isPrivate": null, "defaultBranchRef": {"name": "main"}}, "reviews": {"nodes": [review("APPROVED", job(), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "the operator's approval of a branch of the repository itself merges",
            "pull-143",
            json!({"isDraft": false, "headRefOid": HEAD, "contexts": {"ci": {"conclusion": "SUCCESS"}}, "reviews": {"nodes": [review("APPROVED", user("cgwalters"), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "merge",
            None,
        ),
        (
            "the operator's change request outranks the job's later approval",
            "pull-470",
            json!({"reviews": {"nodes": [review("CHANGES_REQUESTED", user("cgwalters"), HEAD, ""), later(review("APPROVED", job(), HEAD, ""))]}}),
            json!({"rounds": 0}),
            none.clone(),
            "fix",
            Some(1),
        ),
        (
            "the operator's approval outranks the job's later change request",
            "pull-470",
            json!({"reviews": {"nodes": [review("APPROVED", user("cgwalters"), HEAD, ""), later(review("CHANGES_REQUESTED", job(), HEAD, ""))]}}),
            json!({"rounds": 0}),
            none.clone(),
            "merge",
            None,
        ),
        (
            "an Actions login without the bot's id waits",
            "pull-470",
            json!({"reviews": {"nodes": [review("APPROVED", json!({"__typename": "Bot", "login": "github-actions"}), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "another app named like the review job does not merge",
            "pull-470",
            json!({"reviews": {"nodes": [review("APPROVED", bot("github-actions", 1), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "a user carrying the bot's id does not merge",
            "pull-470",
            json!({"reviews": {"nodes": [review("APPROVED", json!({"__typename": "User", "login": "github-actions", "databaseId": ACTIONS_BOT_ID}), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "the operator's withheld-approval text is no verdict over the job's",
            "pull-470",
            json!({"reviews": {"nodes": [review("APPROVED", job(), HEAD, ""), review("COMMENTED", user("cgwalters"), HEAD, WITHHELD)]}}),
            json!({"rounds": 0}),
            none.clone(),
            "merge",
            None,
        ),
        (
            "a user named like the review job does not merge",
            "pull-470",
            json!({"reviews": {"nodes": [review("APPROVED", user("github-actions"), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "an app named like the operator does not merge",
            "pull-470",
            json!({"reviews": {"nodes": [review("APPROVED", json!({"__typename": "Bot", "login": "cgwalters"}), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "another bot's change request spends no round",
            "pull-470",
            json!({"reviews": {"nodes": [review("APPROVED", job(), HEAD, ""), review("CHANGES_REQUESTED", bot("dependabot", 49699333), HEAD, "")]}}),
            json!({"rounds": 0}),
            none.clone(),
            "merge",
            None,
        ),
        // What a query did not read whole is not decided on (approved and green otherwise).
        (
            "a needs-human label past the labels read waits",
            "pull-470",
            json!({"truncated": {"labels": true}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "a change request before the reviews read waits",
            "pull-470",
            json!({"truncated": {"reviews": true}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "a placeholder subject past the commits read waits",
            "pull-470",
            json!({"truncated": {"commits": true}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "a failed check past the checks read waits",
            "pull-470",
            json!({"truncated": {"checks": true}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "a connection without pageInfo is not known whole",
            "pull-470",
            json!({"truncated": {"checks": null}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "a truncated draft is not marked ready",
            "pull-470",
            json!({"isDraft": true, "contexts": {"review": null}, "truncated": {"checks": true}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "a truncated pull request labelled needs-human is still left alone",
            "pull-470",
            json!({"labels": label, "truncated": {"labels": true}}),
            json!({"rounds": 0}),
            none.clone(),
            "skip",
            None,
        ),
        // The operator's approval label (approved by the job and green otherwise).
        (
            "the operator-approval label waits on the job's approval alone",
            "pull-470",
            json!({"labels": approval_label}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "the operator-approval label merges on the operator's approval of the head",
            "pull-470",
            json!({"labels": approval_label, "reviews": operator_approved(HEAD)}),
            json!({"rounds": 0}),
            none.clone(),
            "merge",
            None,
        ),
        (
            "the operator's approval of an older head does not lift the label",
            "pull-470",
            json!({"labels": approval_label, "reviews": operator_approved("older")}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "the operator-approval label in another case still waits",
            "pull-470",
            json!({"labels": {"nodes": [{"name": "Needs-Operator-Approval"}]}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "the operator-approval label on a closed issue waits on the job's approval alone",
            "pull-470",
            json!({"closingIssuesReferences": closes(&["bug", OPERATOR_APPROVAL_LABEL], false)}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "a closed issue without the label merges",
            "pull-470",
            json!({"closingIssuesReferences": closes(&["bug"], false)}),
            json!({"rounds": 0}),
            none.clone(),
            "merge",
            None,
        ),
        (
            "closed issues past those read wait",
            "pull-470",
            json!({"truncated": {"closed issues": true}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "closed issues without pageInfo wait",
            "pull-470",
            json!({"truncated": {"closed issues": null}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "a closed issue's labels without pageInfo wait",
            "pull-470",
            json!({"closingIssuesReferences": {"nodes": [{"labels": {"nodes": []}}]}}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "the operator's approval of the head lifts a closed issue's label",
            "pull-470",
            json!({"closingIssuesReferences": closes(&[OPERATOR_APPROVAL_LABEL], false), "reviews": operator_approved(HEAD)}),
            json!({"rounds": 0}),
            none.clone(),
            "merge",
            None,
        ),
        (
            "a closed issue's labels past those read wait",
            "pull-470",
            json!({"closingIssuesReferences": closes(&["bug"], true)}),
            json!({"rounds": 0}),
            none.clone(),
            "wait",
            None,
        ),
        (
            "a fix run that failed during a closed broker outage gets its round back",
            "pull-470",
            json!({"contexts": changes, "policy": outage(600), "outage": [closed]}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "refund",
            None,
        ),
        (
            "a continuation that failed during a closed broker outage gets its round back",
            "pull-470",
            json!({"isDraft": true, "body": checkpointed("budget"), "policy": outage(600), "outage": [closed]}),
            json!({"rounds": 0, "continued": 1, "continuing": true, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "refund",
            None,
        ),
        (
            "a fix run that failed during an open broker outage waits it out",
            "pull-470",
            json!({"contexts": changes, "policy": outage(600), "outage": [open]}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "wait",
            None,
        ),
        (
            "an open outage is waited out before a closed one gives the round back",
            "pull-470",
            json!({"contexts": changes, "policy": outage(600), "outage": [closed, open]}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "wait",
            None,
        ),
        (
            "the lead covers a run that failed just before the outage issue was opened",
            "pull-470",
            json!({"contexts": changes, "policy": outage(600), "outage": [issue("2026-10-12T01:59:50Z", None)]}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "wait",
            None,
        ),
        (
            "without the lead, a run that failed before the outage issue is charged",
            "pull-470",
            json!({"contexts": changes, "policy": outage(0), "outage": [issue("2026-10-12T01:59:50Z", None)]}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "fix",
            Some(2),
        ),
        (
            "a fix run that failed outside every broker outage is charged",
            "pull-470",
            json!({"contexts": changes, "policy": outage(600), "outage": [issue("2026-10-12T01:00:00Z", Some("2026-10-12T01:30:00Z"))]}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "fix",
            Some(2),
        ),
        (
            "an outage closed before the recent period is not read as one",
            "pull-470",
            json!({"contexts": changes, "policy": outage(600), "outage": [issue("2026-10-09T00:00:00Z", Some("2026-10-09T01:00:00Z"))]}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            json!({"status": "completed", "conclusion": "failure", "updated_at": "2026-10-09T00:30:00Z"}),
            "fix",
            Some(2),
        ),
        (
            "an outage issue someone else opened gives nothing back",
            "pull-470",
            json!({"contexts": changes, "policy": outage(600), "outage": [changed("user", json!({"login": "someone"}))]}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "fix",
            Some(2),
        ),
        (
            "an outage issue without tracker's marker line gives nothing back",
            "pull-470",
            json!({"contexts": changes, "policy": outage(600), "outage": [changed("body", json!("Broker unreachable."))]}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "fix",
            Some(2),
        ),
        (
            "an outage issue is not read without brokerOutage",
            "pull-470",
            json!({"contexts": changes, "outage": [closed]}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "fix",
            Some(2),
        ),
        (
            "outages that could not be read give nothing back",
            "pull-470",
            json!({"contexts": changes, "policy": outage(600), "outage": "more than 30 outage issues"}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            failed_run.clone(),
            "fix",
            Some(2),
        ),
        (
            "a run that succeeded without a push is charged during an outage too",
            "pull-470",
            json!({"contexts": changes, "policy": outage(600), "outage": [open]}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            json!({"status": "completed", "conclusion": "success", "updated_at": "2026-10-12T01:52:00Z"}),
            "fix",
            Some(2),
        ),
        (
            "a round with no run id times out to a human during an outage too",
            "pull-470",
            json!({"contexts": changes, "policy": outage(600), "outage": [open]}),
            json!({"rounds": 1, "sha": HEAD, "at": "2026-10-11T12:00:00Z"}),
            none.clone(),
            "needs-human",
            None,
        ),
        (
            "a round on the operator's comments is charged during an outage",
            "pull-470",
            json!({"contexts": changes, "policy": outage(600), "outage": [closed]}),
            json!({"rounds": 1, "sha": HEAD, "run": 7, "comments": ["issuecomment-100"]}),
            failed_run.clone(),
            "needs-human",
            None,
        ),
        (
            "a round given back starts again, and its run is not read again",
            "pull-470",
            json!({"contexts": changes, "policy": outage(600), "outage": [closed]}),
            refunded.clone(),
            failed_run.clone(),
            "fix",
            Some(1),
        ),
        // With the pass's `reruns`, a round's run that failed or was
        // cancelled on its first attempt runs its failed jobs once more.
        (
            "a round's failed run is re-run once",
            "pull-470",
            json!({"contexts": changes, "reruns": true}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            attempt(&failed_run, 1),
            RUN_RERUN,
            None,
        ),
        // Cancelling is how a person stops a run.
        (
            "a round's cancelled run is not re-run",
            "pull-470",
            json!({"contexts": changes, "reruns": true}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            attempt(
                &json!({"status": "completed", "conclusion": "cancelled", "updated_at": "2026-10-12T01:59:30Z"}),
                1,
            ),
            "needs-human",
            None,
        ),
        (
            "a round's run that failed over a day ago is not re-run",
            "pull-470",
            json!({"contexts": changes, "reruns": true}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            attempt(
                &json!({"status": "completed", "conclusion": "failure", "created_at": "2026-10-11T01:00:00Z", "updated_at": "2026-10-11T01:59:30Z"}),
                1,
            ),
            "fix",
            Some(2),
        ),
        // Re-run, it would run a workflow over a day old.
        (
            "a round's run created over a day ago that failed just now is not re-run",
            "pull-470",
            json!({"contexts": changes, "reruns": true}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            attempt(
                &json!({"status": "completed", "conclusion": "failure", "created_at": "2026-10-11T01:59:59Z", "updated_at": "2026-10-12T01:59:30Z"}),
                1,
            ),
            "fix",
            Some(2),
        ),
        (
            "a round's run created just within a day is re-run",
            "pull-470",
            json!({"contexts": changes, "reruns": true}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            attempt(
                &json!({"status": "completed", "conclusion": "failure", "created_at": "2026-10-11T02:00:00Z", "updated_at": "2026-10-12T01:59:30Z"}),
                1,
            ),
            RUN_RERUN,
            None,
        ),
        (
            "a round's run that failed again after its rerun is counted",
            "pull-470",
            json!({"contexts": changes, "reruns": true}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            attempt(&failed_run, 2),
            "fix",
            Some(2),
        ),
        (
            "a round's run that timed out is not re-run",
            "pull-470",
            json!({"contexts": changes, "reruns": true}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            attempt(
                &json!({"status": "completed", "conclusion": "timed_out", "updated_at": "2026-10-12T01:59:30Z"}),
                1,
            ),
            "fix",
            Some(2),
        ),
        (
            "without reruns a round's failed run is counted",
            "pull-470",
            json!({"contexts": changes}),
            json!({"rounds": 1, "sha": HEAD, "run": 7}),
            attempt(&failed_run, 1),
            "fix",
            Some(2),
        ),
        (
            "a last round's run that failed again after its rerun goes to a human",
            "pull-470",
            json!({"contexts": changes, "reruns": true}),
            json!({"rounds": FIX_ROUNDS, "sha": HEAD, "run": 7}),
            attempt(&failed_run, 2),
            "needs-human",
            None,
        ),
        // With `reruns`, a stacked pull request retargeted after its
        // approval, and behind its new base, is rebased onto it for a new
        // review.
        (
            "a head approved before its base changed and behind it is rebased",
            "pull-470",
            json!({"baseChange": {"nodes": [{"createdAt": "2026-10-12T00:55:00Z"}]}, "mergeStateStatus": BEHIND, "reruns": true}),
            json!({"rounds": 0}),
            none.clone(),
            "update",
            None,
        ),
    ];
    for (name, fixture, mut change, state, fix_run, action, round) in cases {
        let mut cfg = config();
        let fields = change.as_object_mut().unwrap();
        if let Some(policy) = fields.remove("policy") {
            cfg.policy = PollPolicy::from_json(&policy).unwrap();
        }
        cfg.policy.reruns = fields.remove("reruns").is_some();
        cfg.policy.unstall = fields.remove("unstall").is_some();
        // Check-only must not affect any agent recovery or stack decision.
        cfg.policy.check_reruns = true;
        if let Some(owners) = fields.remove("headOwners") {
            cfg.policy.head_owners = serde_json::from_value(owners).unwrap();
        }
        let message = fields.remove("message");
        let outages = match (fields.remove("outage"), &cfg.policy.broker_outage) {
            (Some(Value::String(error)), Some(_)) => Outages::Unread(error),
            (Some(issues), Some(outage)) => Outages::Read(outage_windows(
                nodes(&slim_outage(&issues), ""),
                outage,
                now(),
            )),
            _ => Outages::Off,
        };
        let mut p = pull(fixture, change);
        if let Some(message) = message {
            p["commits"]["nodes"][0]["commit"]["message"] = message;
        }
        let got = decide(
            &cfg,
            &p,
            &classify_checks(&p, &required()),
            &marker(state.clone()),
            (
                Some(&fix_run).filter(|r| !r.is_null()),
                review_run(&p).as_ref(),
            ),
            &outages,
            now(),
        );
        assert_eq!(
            (got.action, got.round),
            (action, round),
            "{name}: {}",
            got.reason
        );
        // The same scenarios with merge suppression must retain rounds,
        // review requirements and human holds. Only merge-ready heads wait.
        // An unrelated base entry must behave exactly like an absent option,
        // even though the head is unchanged (as on an upstream PR).
        for repository in [
            "unlisted/repository".to_owned(),
            text(&p, "/baseRepository/nameWithOwner").to_ascii_uppercase(),
        ] {
            let listed = repository != "unlisted/repository";
            cfg.policy.no_merge = vec![repository];
            let suppressed = decide(
                &cfg,
                &p,
                &classify_checks(&p, &required()),
                &marker(state.clone()),
                (
                    Some(&fix_run).filter(|r| !r.is_null()),
                    review_run(&p).as_ref(),
                ),
                &outages,
                now(),
            );
            if listed && action == "merge" {
                assert_eq!(suppressed.action, "wait", "{name}");
                assert_eq!(
                    suppressed.reason, "pr.noMerge: merging into this base repository is disabled",
                    "{name}"
                );
                // Neither a retry nor its exhausted tries may turn this
                // wait into an enqueue or a policy-only needs-human stop.
                for tries in [0, QUEUE_TRIES] {
                    let queued = queue_step(
                        step(suppressed.action, &suppressed.reason),
                        Removal::Retry("stack invalidated".into()),
                        QueueState {
                            tries,
                            ..QueueState::default()
                        },
                        QUEUE_TRIES,
                    );
                    assert_eq!(queued, suppressed, "{name}");
                }
            } else if listed && got.reason.starts_with("a draft with no checkpoint") {
                // A draft is the finished state on a midstream fork: it
                // waits for its checks, then for promotion, unlabelled.
                let pending = classify_checks(&p, &required()).pending;
                let reason = if pending.is_empty() {
                    PROMOTE_WAIT.to_owned()
                } else {
                    format!("{CHECKS_PENDING}{}", pending.join(", "))
                };
                assert_eq!(
                    (suppressed.action, suppressed.reason.as_str()),
                    ("wait", reason.as_str()),
                    "{name}"
                );
            } else {
                assert_eq!(suppressed, got, "{name}");
            }
        }
    }
}

#[test]
fn in_flight_table() {
    let changes = json!({"contexts": {"review": {"state": "FAILURE"}}});
    for (name, fixture, change, action, expected) in [
        (
            "a dispatch pull request that waits",
            "pull-470",
            json!({}),
            "wait",
            true,
        ),
        (
            "one a fix was just started for",
            "pull-470",
            changes.clone(),
            "fix",
            true,
        ),
        (
            "one with auto-merge on, until it has merged",
            "pull-470",
            json!({"autoMergeRequest": {"enabledAt": "x"}}),
            "skip",
            true,
        ),
        (
            "one this pass handed to a human",
            "pull-470",
            changes,
            "needs-human",
            false,
        ),
        (
            "one labelled needs-human",
            "pull-470",
            json!({"labels": {"nodes": [{"name": LABEL}]}}),
            "skip",
            false,
        ),
        (
            "the bot's pull request from another branch of its fork",
            "pull-470",
            json!({"headRefName": "release-train/v1.2.3"}),
            "wait",
            true,
        ),
        (
            "another fork's dispatch/ branch",
            "pull-470",
            json!({"headRepositoryOwner": {"login": "someone"}}),
            "skip",
            false,
        ),
        (
            "a branch of the repository itself",
            "pull-143",
            json!({}),
            "skip",
            false,
        ),
        (
            "the bot's own pull request being merged",
            "pull-143",
            json!({"isDraft": false}),
            "merge",
            false,
        ),
    ] {
        assert_eq!(
            in_flight(&pull(fixture, change.clone()), &config(), action),
            expected,
            "{name}"
        );
        // A head in a `headOwners` fork is in flight as the bot's own
        // fork's is, once that owner is named.
        let mut forked = pull(fixture, change);
        if !from_fork(&forked, BOT) {
            continue;
        }
        forked["isCrossRepository"] = true.into();
        forked["headRepositoryOwner"] = json!({"login": "cgwalters-forge"});
        let mut cfg = config();
        assert!(!in_flight(&forked, &cfg, action), "{name}");
        cfg.policy.head_owners = vec!["cgwalters-forge".into()];
        assert_eq!(in_flight(&forked, &cfg, action), expected, "{name}");
    }
}

#[test]
fn required_checks_come_from_the_rules_as_well_as_is_required() {
    // Recorded: GitHub reports isRequired false for `ci` on this draft.
    let p = pull("pull-143", json!({}));
    let names = |checks: Checks| {
        checks
            .failed
            .into_iter()
            .map(|(n, _)| n)
            .collect::<Vec<_>>()
    };
    assert_eq!(names(classify_checks(&p, &required())), ["ci"]);
    // With no rule and no flag, every check counts.
    assert!(classify_checks(&p, &[]).failed.len() > 1);
    // The review status is not a check: the review of the head is read instead.
    let p = pull(
        "pull-470",
        json!({"contexts": {"review": {"state": "FAILURE"}}}),
    );
    assert_eq!(classify_checks(&p, &[]), Checks::default());
    assert_eq!(
        classify_all_checks(&p, &[]),
        Checks {
            every: true,
            ..Checks::default()
        }
    );
    // A direct merge judges every check, and still waits for a required
    // one that has not reported.
    let p = pull(
        "pull-470",
        json!({"contexts": {"docs": {"conclusion": "FAILURE"}, "ci": null}}),
    );
    assert!(classify_checks(&p, &required()).failed.is_empty());
    assert_eq!(classify_all_checks(&p, &required()).pending, ["ci"]);
    assert_eq!(names(classify_all_checks(&p, &required())), ["docs"]);
    // Only the review status is left to the review: a check run of its
    // name is an ordinary check.
    let p = pull(
        "pull-470",
        json!({"contexts": {"docs": {"name": "review", "conclusion": "FAILURE"}}}),
    );
    assert!(classify_checks(&p, &required()).failed.is_empty());
    assert_eq!(names(classify_all_checks(&p, &required())), ["review"]);
}

#[test]
fn required_review_status_is_independent_of_operator_approval() {
    for (state, failed, pending) in [
        (json!("FAILURE"), true, false),
        (json!("PENDING"), false, true),
        (Value::Null, false, true),
        (json!("SUCCESS"), false, false),
    ] {
        let status = if state.is_null() {
            Value::Null
        } else {
            json!({"state": state})
        };
        let p = pull(
            "pull-470",
            json!({
                "contexts": {"review": status},
                "reviews": {"nodes": [review("APPROVED", job(), HEAD, "")]}
            }),
        );
        assert_eq!(
            review_at_head(&p, &config(), review_run(&p).as_ref()),
            Some(Review::Approved)
        );
        for requirement in [
            json!("review"),
            json!({"context": "review", "integration_id": null}),
        ] {
            let checks = classify_checks(&p, &[requirement]);
            assert_eq!(!checks.failed.is_empty(), failed, "{state}");
            assert_eq!(!checks.pending.is_empty(), pending, "{state}");
            let decision = decide(
                &config(),
                &p,
                &checks,
                &Marker::default(),
                (None, review_run(&p).as_ref()),
                &Outages::Off,
                now(),
            );
            assert_eq!(decision.action == "merge", !failed && !pending, "{state}");
        }
        // A status without app provenance cannot satisfy a bound requirement,
        // even when both the status and the operator's review are successful.
        let checks = classify_checks(&p, &[json!({"context": "review", "integration_id": 15368})]);
        assert_eq!(checks.pending, ["review"]);
        assert_ne!(
            decide(
                &config(),
                &p,
                &checks,
                &Marker::default(),
                (None, review_run(&p).as_ref()),
                &Outages::Off,
                now()
            )
            .action,
            "merge"
        );
    }
}

#[test]
fn required_checks_table() {
    let ruleset = json!({"context": "ci", "integration_id": 15368});
    let classic = |rest: Value| {
        let mut b = protected(json!(null));
        b["protection"]["required_status_checks"] = rest;
        b
    };
    for (name, branch, expected) in [
        (
            "unprotected",
            json!({"protected": false}),
            Some(vec![ruleset.clone()]),
        ),
        (
            "classic checks are added to the rulesets'",
            protected(
                json!([{"context": "build", "app_id": 15368}, {"context": "lint", "app_id": null}]),
            ),
            Some(vec![
                ruleset.clone(),
                json!({"context": "build", "integration_id": 15368}),
                json!({"context": "lint", "integration_id": null}),
            ]),
        ),
        (
            "contexts without checks bind no app",
            classic(json!({"enforcement_level": "everyone", "contexts": ["build"]})),
            Some(vec![ruleset.clone(), json!({"context": "build"})]),
        ),
        (
            "enforcement off",
            classic(json!({"enforcement_level": "off", "contexts": ["build"]})),
            Some(vec![ruleset.clone()]),
        ),
        (
            "protection disabled",
            json!({"protected": true, "protection": {"enabled": false}}),
            Some(vec![ruleset.clone()]),
        ),
        ("protection not reported", json!({"protected": true}), None),
        ("requirements not reported", classic(json!(null)), None),
        (
            "required list not reported",
            classic(json!({"enforcement_level": "everyone"})),
            None,
        ),
        ("protected unknown", json!({"name": "main"}), None),
    ] {
        assert_eq!(
            required_checks(&fixture("rules"), &branch).ok(),
            expected,
            "{name}"
        );
    }
}

#[test]
fn an_absent_classic_required_check_holds_an_approved_head() {
    // Every check that reported passed, `ci` included; `build` never reported.
    let p = pull("pull-470", json!({}));
    for (name, rules, branch) in [
        (
            "no ruleset",
            json!([]),
            protected(json!([{"context": "build", "app_id": null}])),
        ),
        (
            "beside a ruleset's passed check",
            fixture("rules"),
            protected(json!([{"context": "build", "app_id": 15368}])),
        ),
    ] {
        let checks = classify_checks(&p, &required_checks(&rules, &branch).unwrap());
        assert_eq!(checks.pending, ["build"], "{name}");
        let got = decide(
            &config(),
            &p,
            &checks,
            &Marker::default(),
            (None, review_run(&p).as_ref()),
            &Outages::Off,
            now(),
        );
        assert_eq!(got.action, "wait", "{name}: {}", got.reason);
    }
    // Even with a null rollup.
    let mut p = p;
    p["commits"]["nodes"][0]["commit"]["statusCheckRollup"] = Value::Null;
    let checks = classify_checks(
        &p,
        &required_checks(
            &json!([]),
            &protected(json!([{"context": "build", "app_id": null}])),
        )
        .unwrap(),
    );
    assert_eq!(checks.pending, ["build"]);
}

#[test]
fn wrong_integration_cannot_supply_required_check() {
    let p = pull(
        "pull-143",
        json!({"contexts": {"ci": {
            "conclusion": "SUCCESS", "isRequired": false,
            "checkSuite": {"app": {"databaseId": 999}}
        }}}),
    );
    let checks = classify_checks(&p, &required());
    assert_eq!(checks.pending, ["ci"]);
    assert!(checks.failed.is_empty());
}

#[test]
fn verdicts_follow_submission_not_creation_order() {
    let mut later = review("CHANGES_REQUESTED", job(), HEAD, "");
    later["submittedAt"] = json!("2026-10-12T01:30:00Z");
    let earlier = review("APPROVED", job(), HEAD, "");
    for reviews in [json!([later, earlier]), json!([earlier, later])] {
        let p = pull("pull-470", json!({"reviews": {"nodes": reviews}}));
        assert_eq!(
            review_at_head(&p, &config(), review_run(&p).as_ref()),
            Some(Review::ChangesRequested)
        );
        let checks = classify_checks(&p, &required());
        assert_eq!(
            decide(
                &config(),
                &p,
                &checks,
                &Marker::default(),
                (None, review_run(&p).as_ref()),
                &Outages::Off,
                now()
            )
            .action,
            "fix"
        );
    }
}

#[test]
fn only_the_actions_bot_by_id_is_the_job() {
    let impostors = [
        json!({"__typename": "Bot", "login": "github-actions"}),
        json!({"__typename": "Bot", "login": "github-actions", "databaseId": null}),
        json!({"__typename": "Bot", "login": "github-actions", "databaseId": ACTIONS_BOT_ID.to_string()}),
        bot("github-actions", ACTIONS_BOT_ID + 1),
        bot("dependabot", 49699333),
        user("github-actions"),
        json!({"__typename": "User", "login": "github-actions", "databaseId": ACTIONS_BOT_ID}),
    ];
    for author in impostors {
        for (state, body) in [
            ("APPROVED", "VERDICT: APPROVE"),
            ("CHANGES_REQUESTED", "VERDICT: CHANGES"),
            ("COMMENTED", WITHHELD),
        ] {
            let p = pull(
                "pull-470",
                json!({"reviews": {"nodes": [review(state, author.clone(), HEAD, body)]}}),
            );
            assert_eq!(
                review_at_head(&p, &config(), review_run(&p).as_ref()),
                None,
                "{author} {state}"
            );
        }
    }
    let p = pull(
        "pull-470",
        json!({"reviews": {"nodes": [review("COMMENTED", job(), HEAD, WITHHELD)]}}),
    );
    assert_eq!(
        review_at_head(&p, &config(), review_run(&p).as_ref()),
        Some(Review::Withheld)
    );
    // Where both request changes, the fix carries the operator's text.
    let p = pull(
        "pull-470",
        json!({"reviews": {"nodes": [
            review("CHANGES_REQUESTED", user("cgwalters"), HEAD, "operator"),
            later(review("CHANGES_REQUESTED", job(), HEAD, "job")),
        ]}}),
    );
    assert_eq!(
        head_review(&p, &config(), review_run(&p).as_ref()),
        Some((Review::ChangesRequested, "operator"))
    );
}

#[test]
fn prose_after_the_reviewed_head_does_not_change_its_identity() {
    for (state, verdict, line, expected) in [
        (
            "CHANGES_REQUESTED",
            Review::ChangesRequested,
            format!(
                "Reviewed head `{HEAD}` against merge base `df1da18b8ea9444fb71800bea5f0a7a29ab645eb`. No earlier verdict or review-history IDs were available."
            ),
            " against merge base",
        ),
        (
            "APPROVED",
            Review::Approved,
            format!(
                "Reviewed head: `{HEAD}`. The three pins match upstream `v2.90.10`; the action entry point, installer, and checksum-pinned `just@1.58.0` manifest are unchanged."
            ),
            ". The three pins",
        ),
    ] {
        let body = format!("VERDICT: {state}\n\n{line}");
        let (oid, suffix) = body.lines().find_map(reviewed_head_line).unwrap();
        assert_eq!(oid, HEAD);
        assert!(suffix.starts_with(expected), "{suffix}");
        let p = pull(
            "pull-470",
            json!({"reviews": {"nodes": [review(state, job(), HEAD, &body)]}}),
        );
        assert_eq!(
            review_at_head(&p, &config(), review_run(&p).as_ref()),
            Some(verdict)
        );
        let old = "a".repeat(40);
        for (attached, names_head, other_comment) in [
            (old.as_str(), true, false),
            ("", true, false),
            (old.as_str(), false, false),
            (old.as_str(), true, true),
        ] {
            let body = if names_head {
                body.clone()
            } else {
                body.replace(HEAD, &old)
            };
            let mut r = review(state, job(), attached, &body);
            if attached.is_empty() {
                r["commit"] = Value::Null;
            }
            let mut reviews = vec![r];
            if other_comment {
                reviews.push(review(
                    "COMMENTED",
                    user("another-user"),
                    HEAD,
                    "A comment.",
                ));
            }
            let mut fake = github();
            fake.pulls.insert(
                470,
                pull("pull-470", json!({"reviews": {"nodes": reviews}})),
            );
            let outcome = run(
                &fake,
                &fake,
                &config(),
                State::default(),
                &[],
                &[REPO.into()],
                None,
                now(),
            )
            .unwrap();
            assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
            let wait = format!("wait: {NO_REVIEW}");
            let why = " [head review not counted: review body names this head but GitHub did not attach it to this commit]";
            let expected = if names_head {
                format!("{wait}{why}")
            } else {
                wait
            };
            assert!(
                outcome.lines.iter().any(|line| line.ends_with(&expected)),
                "{:?}",
                outcome.lines
            );
        }
    }
    assert_eq!(
        reviewed_head_line(&format!(
            "Reviewed admitted head {HEAD} (diff against merge-base abcdef0 on main)"
        ))
        .map(|(oid, _)| oid == HEAD),
        Some(true)
    );
    for malformed in [
        format!("Reviewed head: {HEAD}a. Too long."),
        format!("Reviewed head: `{HEAD}. No closing backtick."),
        format!("Reviewed head: `{}`. Abbreviated.", &HEAD[..7]),
    ] {
        assert_eq!(reviewed_head_line(&malformed), None, "{malformed}");
    }
}

#[test]
fn poll_logs_why_a_head_review_was_not_counted() {
    let mut fake = github();
    let mut r = review("CHANGES_REQUESTED", job(), HEAD, "VERDICT: CHANGES");
    r["body"] =
        format!("VERDICT: CHANGES\nReviewed head `{HEAD}`. Do not echo this review body.").into();
    fake.pulls
        .insert(470, pull("pull-470", json!({"reviews": {"nodes": [r]}})));
    let outcome = run(
        &fake,
        &fake,
        &config(),
        State::default(),
        &[],
        &[REPO.into()],
        None,
        now(),
    )
    .unwrap();
    assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
    assert!(
        outcome.lines.iter().any(|line| line.contains(&format!(
            "wait: {NO_REVIEW} [head review not counted: no unambiguous run citation]"
        ))),
        "{:?}",
        outcome.lines
    );
    assert!(
        !outcome
            .lines
            .iter()
            .any(|line| line.contains("Do not echo"))
    );
}

/// The Actions bot's approval of a green head merges only as the review
/// workflow's own run, on `pull_request_target`, of a dispatch pull request
/// from the bot's fork into a public repository. Every other workflow of
/// the repository, a branch's own among them, reviews as the same bot.
#[test]
fn the_job_verdict_needs_its_runs_provenance() {
    let approval = |body: &str| {
        json!({"nodes": [{"state": "APPROVED", "body": body, "submittedAt": "2026-10-12T01:00:00Z",
                "author": job(), "commit": {"oid": HEAD}}]})
    };
    let marker = |repo: &str, id: u64| {
        format!(
            "<!-- gh-aw-agentic-workflow: review, id: {id}, workflow_id: agentic-job, run: https://github.com/{repo}/actions/runs/{id} -->"
        )
    };
    let ours = marker(REPO, REVIEW_RUN);
    let two = format!("{ours}\n{}", marker(REPO, REVIEW_RUN + 1));
    let elsewhere = marker("someone/agentic-job", REVIEW_RUN);
    let unclosed = ours.trim_end_matches(" -->").to_owned();
    let none = Value::Null;
    // (case, pull request change, run fields changed (null: no run read),
    // review workflow, action)
    for (name, change, run, workflow, action) in [
        (
            "the review workflow's run of the head merges",
            json!({}),
            json!({}),
            Some("review.yml"),
            "merge",
        ),
        (
            "without a review workflow only the operator counts",
            json!({}),
            json!({}),
            None,
            "wait",
        ),
        (
            "a run not read",
            json!({}),
            none.clone(),
            Some("review.yml"),
            "wait",
        ),
        (
            "another workflow's run",
            json!({}),
            json!({"path": ".github/workflows/triage.yml"}),
            Some("review.yml"),
            "wait",
        ),
        (
            "a workflow of that name elsewhere",
            json!({}),
            json!({"path": "review.yml"}),
            Some("review.yml"),
            "wait",
        ),
        (
            "a run on pull_request, from the branch's own copy of the workflow",
            json!({}),
            json!({"event": "pull_request"}),
            Some("review.yml"),
            "wait",
        ),
        (
            "a run on push, from a branch's copy of the workflow",
            json!({}),
            json!({"event": "push"}),
            Some("review.yml"),
            "wait",
        ),
        (
            "a /review comment's run, which names no head",
            json!({}),
            json!({"event": "issue_comment", "head_sha": "f".repeat(40)}),
            Some("review.yml"),
            "wait",
        ),
        (
            "a run of an older head",
            json!({}),
            json!({"head_sha": "f".repeat(40)}),
            Some("review.yml"),
            "wait",
        ),
        (
            "a run of another repository",
            json!({}),
            json!({"repository": {"full_name": "someone/agentic-job"}}),
            Some("review.yml"),
            "wait",
        ),
        (
            "a run not finished yet",
            json!({}),
            json!({"status": "in_progress"}),
            Some("review.yml"),
            "wait",
        ),
        // Another workflow copying the marker onto its own approval.
        (
            "a review submitted after the run it names finished",
            json!({}),
            json!({"updated_at": "2026-10-12T00:59:59Z"}),
            Some("review.yml"),
            "wait",
        ),
        (
            "a review from an earlier attempt of the run it names",
            json!({}),
            json!({"run_started_at": "2026-10-12T01:00:01Z"}),
            Some("review.yml"),
            "wait",
        ),
        (
            "a run with no times",
            json!({}),
            json!({"run_started_at": null}),
            Some("review.yml"),
            "wait",
        ),
        (
            "a run other than the one named",
            json!({}),
            json!({"id": REVIEW_RUN + 1}),
            Some("review.yml"),
            "wait",
        ),
        (
            "a review that names no run",
            json!({"reviews": approval("VERDICT: APPROVE")}),
            json!({}),
            Some("review.yml"),
            "wait",
        ),
        (
            "a review that names two runs",
            json!({"reviews": approval(&two)}),
            json!({}),
            Some("review.yml"),
            "wait",
        ),
        (
            "a review whose marker is not closed",
            json!({"reviews": approval(&unclosed)}),
            json!({}),
            Some("review.yml"),
            "wait",
        ),
        (
            "a review that names another repository's run",
            json!({"reviews": approval(&elsewhere)}),
            json!({}),
            Some("review.yml"),
            "wait",
        ),
        // A branch of the repository runs its own workflows with a token
        // that can review: its approval of itself is the bot's too.
        (
            "a dispatch branch of the repository itself approving itself",
            json!({"isCrossRepository": false, "headRepositoryOwner": {"login": "cgwalters-forge"}}),
            json!({}),
            Some("review.yml"),
            "skip",
        ),
        // The bot's other branches, such as the release train's bumps,
        // are its own as much as a dispatch run's (agent-board#142).
        (
            "the review of a release-train branch of the bot's fork merges",
            json!({"headRefName": "release-train/v1.2.3"}),
            json!({}),
            Some("review.yml"),
            "merge",
        ),
        (
            "the bot's branch of a fork it does not own",
            json!({"headRefName": "release-train/v1.2.3", "headRepositoryOwner": {"login": "someone"}}),
            json!({}),
            Some("review.yml"),
            "skip",
        ),
        (
            "a private repository",
            json!({"baseRepository": {"nameWithOwner": REPO, "isPrivate": true, "defaultBranchRef": {"name": "main"}}}),
            json!({}),
            Some("review.yml"),
            "wait",
        ),
    ] {
        let p = pull("pull-470", change);
        let run = run.as_object().map(|fields| {
            let mut run = job_run(&HEAD.into());
            for (field, value) in fields {
                run[field] = value.clone();
            }
            run
        });
        let config = Config {
            review_workflow: workflow.map(str::to_owned),
            ..config()
        };
        let got = decide(
            &config,
            &p,
            &classify_checks(&p, &required()),
            &Marker::default(),
            (None, run.as_ref()),
            &Outages::Off,
            now(),
        );
        assert_eq!(got.action, action, "{name}: {}", got.reason);
        assert_eq!(
            uncounted_head_review(&p, run.as_ref(), &config).is_some(),
            action != "merge",
            "{name}"
        );
    }
    // The bot's pull request from a branch of the base repository gets no
    // fix round, so neither the job's verdict nor its absence is waited
    // on (tracker#968): it is left to a person, and says why.
    let not_ours = "not a pull request from the bot's fork, left to its author";
    for (reviews, says) in [
        (
            vec![review("CHANGES_REQUESTED", job(), HEAD, "VERDICT: CHANGES")],
            format!("{NO_REVIEW}, and the review job's change request does not count: {not_ours}"),
        ),
        (
            vec![],
            format!("{NO_REVIEW}, and only cgwalters's counts: {not_ours}"),
        ),
    ] {
        let config = Config {
            review_workflow: Some("review.yml".into()),
            ..config()
        };
        let p = pull(
            "pull-470",
            json!({"isCrossRepository": false, "headRepositoryOwner": {"login": "cgwalters-forge"},
                    "reviews": {"nodes": reviews}}),
        );
        let got = decide(
            &config,
            &p,
            &classify_checks(&p, &required()),
            &Marker::default(),
            (None, None),
            &Outages::Off,
            now(),
        );
        assert_eq!((got.action, got.reason), ("skip", says));
    }
    // A run the pass started (`reviewPools`): from the default branch,
    // so its `head_sha` is that branch's, and named for the head by its
    // title.
    let title = format!("review {REPO}#470 {HEAD}");
    for (name, pools, run, action) in [
        (
            "the pass's run of the head merges",
            true,
            json!({}),
            "merge",
        ),
        (
            "so does one whose title names no pool",
            true,
            json!({"display_title": title}),
            "merge",
        ),
        (
            "without reviewPools it does not count",
            false,
            json!({}),
            "wait",
        ),
        (
            "a run from another branch",
            true,
            json!({"head_branch": "other"}),
            "wait",
        ),
        (
            "a run of an older head",
            true,
            json!({"display_title": format!("review {REPO}#470 {} (claude)", "f".repeat(40))}),
            "wait",
        ),
        (
            "a run of another pull request with the head",
            true,
            json!({"display_title": format!("review {REPO}#47 {HEAD} (claude)")}),
            "wait",
        ),
        (
            "a title that only starts with the head",
            true,
            json!({"display_title": format!("{title}0 (claude)")}),
            "wait",
        ),
        (
            "a run of another workflow",
            true,
            json!({"path": ".github/workflows/triage.yml"}),
            "wait",
        ),
    ] {
        let mut job = job_run(&HEAD.into());
        job["event"] = DISPATCH_EVENT.into();
        job["head_sha"] = "a".repeat(40).into();
        job["head_branch"] = "main".into();
        job["display_title"] = format!("{title} (claude)").into();
        for (field, value) in run.as_object().unwrap() {
            job[field] = value.clone();
        }
        let mut config = config();
        if pools {
            config.policy.review_pools = vec!["claude".into()];
        }
        let p = pull("pull-470", json!({}));
        let got = decide(
            &config,
            &p,
            &classify_checks(&p, &required()),
            &Marker::default(),
            (None, Some(&job)),
            &Outages::Off,
            now(),
        );
        assert_eq!(got.action, action, "{name}: {}", got.reason);
    }
    // A pass reads the run only where the job's verdict could count.
    for (change, read) in [
        (json!({}), Some(REVIEW_RUN)),
        (json!({"reviews": approval(&elsewhere)}), None),
        (json!({"isCrossRepository": false}), None),
        (
            json!({"reviews": {"nodes": [
                review("APPROVED", job(), HEAD, ""),
                review("APPROVED", user("cgwalters"), HEAD, ""),
            ]}}),
            None,
        ),
    ] {
        assert_eq!(
            review_run_id(&pull("pull-470", change.clone()), &config()),
            read,
            "{change}"
        );
    }
    let off = Config {
        review_workflow: None,
        ..config()
    };
    assert_eq!(review_run_id(&pull("pull-470", json!({})), &off), None);
}

#[test]
fn a_pull_request_not_read_whole_waits() {
    let mut p = pull("pull-470", json!({}));
    assert!(truncated(&p).is_empty());
    p["commits"]["nodes"][0]["commit"]["statusCheckRollup"] = Value::Null;
    assert!(truncated(&p).is_empty());
    // A missing rollup is not a null one.
    p["commits"]["nodes"][0]["commit"]
        .as_object_mut()
        .unwrap()
        .remove("statusCheckRollup");
    assert_eq!(truncated(&p), ["checks"]);
    // With nothing required, 100 green checks over a 101st that failed
    // do not merge.
    let mut p = pull("pull-470", json!({"truncated": {"checks": true}}));
    let contexts = p
        .pointer_mut("/commits/nodes/0/commit/statusCheckRollup/contexts/nodes")
        .unwrap();
    *contexts = (0..100)
            .map(|i| json!({"__typename": "CheckRun", "name": format!("c{i}"), "status": "COMPLETED", "conclusion": "SUCCESS", "isRequired": false}))
            .collect();
    let got = decide(
        &config(),
        &p,
        &classify_checks(&p, &[]),
        &Marker::default(),
        (None, review_run(&p).as_ref()),
        &Outages::Off,
        now(),
    );
    assert_eq!(got.action, "wait", "{}", got.reason);
}

/// A check run of Actions (app 15368) from workflow 7 on pull_request.
fn check_run(id: Option<u64>, name: &str, conclusion: &str) -> Value {
    json!({"__typename": "CheckRun", "id": id.map(|i| format!("CR_{i}")), "databaseId": id,
            "name": name, "status": "COMPLETED", "conclusion": conclusion, "isRequired": false,
            "checkSuite": {"app": {"databaseId": 15368},
                "workflowRun": {"event": "pull_request", "workflow": {"databaseId": 7}}}})
}

#[test]
fn only_the_newest_run_of_a_check_is_decided_on() {
    let other_app = |mut r: Value| {
        r["checkSuite"]["app"]["databaseId"] = 99.into();
        r
    };
    let other_workflow = |mut r: Value| {
        r["checkSuite"]["workflowRun"]["workflow"]["databaseId"] = 8.into();
        r
    };
    for (what, runs, failed) in [
        (
            "an older failure, re-run green",
            vec![
                check_run(Some(1), "ci", "FAILURE"),
                check_run(Some(2), "ci", "SUCCESS"),
            ],
            false,
        ),
        (
            "a re-run that failed, listed first",
            vec![
                check_run(Some(2), "ci", "FAILURE"),
                check_run(Some(1), "ci", "SUCCESS"),
            ],
            true,
        ),
        (
            "another app's newer run",
            vec![
                check_run(Some(1), "ci", "FAILURE"),
                other_app(check_run(Some(2), "ci", "SUCCESS")),
            ],
            true,
        ),
        (
            "another workflow's newer run",
            vec![
                check_run(Some(1), "ci", "FAILURE"),
                other_workflow(check_run(Some(2), "ci", "SUCCESS")),
            ],
            true,
        ),
        (
            "a newer run of the workflow on another event",
            vec![check_run(Some(1), "ci", "FAILURE"), {
                let mut r = check_run(Some(2), "ci", "SUCCESS");
                r["checkSuite"]["workflowRun"]["event"] = "push".into();
                r
            }],
            true,
        ),
        (
            "runs without ids",
            vec![
                check_run(None, "ci", "FAILURE"),
                check_run(Some(2), "ci", "SUCCESS"),
            ],
            true,
        ),
        (
            "runs with one id",
            vec![
                check_run(Some(2), "ci", "FAILURE"),
                check_run(Some(2), "ci", "SUCCESS"),
            ],
            true,
        ),
    ] {
        let mut p = pull("pull-470", json!({}));
        *p.pointer_mut("/commits/nodes/0/commit/statusCheckRollup/contexts/nodes")
            .unwrap() = runs.into();
        let checks = classify_checks(&p, &[json!({"context": "ci", "integration_id": 15368})]);
        assert_eq!(!checks.failed.is_empty(), failed, "{what}");
        assert!(checks.pending.is_empty(), "{what}");
    }
}

#[test]
fn a_pass_pages_through_checks() {
    // A page of 100 green checks, the last of them the required `ci` with
    // `ci`'s conclusion, if given.
    let page = |n: u64, ci: Option<&str>| -> Value {
        let from = 1000 * n;
        let mut nodes: Vec<Value> = (from..from + 100)
            .map(|i| check_run(Some(i), &format!("c{i}"), "SUCCESS"))
            .collect();
        if let Some(conclusion) = ci {
            nodes[99] = check_run(Some(from + 99), "ci", conclusion);
        }
        nodes.into()
    };
    let decided = |fake: &mut Fake, pages: Vec<Value>| {
        let p = fake.pulls.get_mut(&470).unwrap();
        let contexts = p
            .pointer_mut("/commits/nodes/0/commit/statusCheckRollup/contexts")
            .unwrap();
        contexts["nodes"] = page(1, None);
        contexts["totalCount"] = (100 * (1 + pages.len())).into();
        contexts["pageInfo"] = json!({"hasNextPage": true, "endCursor": "p1"});
        fake.check_pages = pages;
        *fake.check_page_reads.borrow_mut() = 0;
        let line = pass(fake, State::default(), &[], &[REPO])
            .lines
            .pop()
            .unwrap();
        line.split_once(' ')
            .unwrap()
            .1
            .split_once(' ')
            .unwrap()
            .1
            .to_owned()
    };
    let mut fake = github();
    let merge = "merge: review approved and checks green";
    // Read on the third page, a re-run's green `ci` stands over the
    // failed run on the second.
    assert_eq!(
        decided(
            &mut fake,
            vec![page(2, Some("FAILURE")), page(3, Some("SUCCESS"))]
        ),
        merge
    );
    // A failure on a later page is seen.
    assert!(decided(&mut fake, vec![page(2, Some("FAILURE"))]).starts_with("fix:"));
    // Up to the bound on pages, all are read; past it, the pull request waits.
    let wait = "wait: more checks than one query reads; not decided on part of them";
    let mut pages: Vec<Value> = (2..CHECK_PAGES as u64).map(|n| page(n, None)).collect();
    pages.push(page(CHECK_PAGES as u64, Some("SUCCESS")));
    assert_eq!(decided(&mut fake, pages.clone()), merge);
    pages.push(page(CHECK_PAGES as u64 + 1, None));
    assert_eq!(decided(&mut fake, pages.clone()), wait);
    assert_eq!(*fake.check_page_reads.borrow(), CHECK_PAGES - 1);
    pages.pop();
    // A check read twice means another slipped past a cursor unread.
    let mut twice = pages.clone();
    twice[0][0] = page(1, None)[0].clone();
    assert_eq!(decided(&mut fake, twice), wait);
    // Nor are pages read on once the checks are counted differently.
    fake.check_pages_total = Some(100 * CHECK_PAGES as u64 + 1);
    assert_eq!(decided(&mut fake, pages.clone()), wait);
    assert_eq!(*fake.check_page_reads.borrow(), 1);
    fake.check_pages_total = None;
    // Pages of a head pushed after the first are not read as this one's.
    fake.check_pages_head = Some("f".repeat(40));
    assert_eq!(decided(&mut fake, pages), wait);
}

#[test]
fn only_the_bots_marker_counts() {
    let state = json!({"rounds": 1, "sha": HEAD, "run": 42});
    let mine =
        json!({"id": 2, "user": {"login": BOT}, "body": marker_body(&state, "Fix round 1 of 2.")});
    let forged = json!({"id": 1, "user": {"login": "visitor"}, "body": marker_body(&json!({"rounds": 0}), "reset")});
    let expected = Marker {
        id: Some(2),
        rounds: 1,
        sha: Some(HEAD.into()),
        run: Some(42),
        ..Marker::default()
    };
    assert_eq!(find_marker(&[forged.clone(), mine.clone()], BOT), expected);
    assert_eq!(find_marker(&[forged], BOT), Marker::default());
    let recorded = fixture("comments-470");
    assert_eq!(
        find_marker(recorded.as_array().unwrap(), BOT),
        Marker::default()
    );
    // Malformed markers are not ours after all; a later valid one is.
    for body in [
        marker_body(&json!({"rounds": -1}), ""),
        marker_body(&json!({"rounds": "1"}), ""),
        marker_body(&json!({"rounds": 1u64 << 53}), ""),
        format!("<!-- {MARKER}: {{\"rounds\": 1 -->"),
        format!("<!-- {MARKER}: {{\"rounds\":\n1}} -->"),
        // Only the marker opening a comment is read, not a later one.
        format!(
            "<!-- {MARKER}: {{rounds: 1}} -->\n{}",
            marker_body(&json!({"rounds": 0}), "")
        ),
        // A fix run's comment posts as the bot too; a marker it quotes in
        // code, or anywhere but the body's start, is not the poll's.
        format!("Done.\n\n```\n<!-- {MARKER}: {{\"rounds\":0}} -->\n```"),
        format!("Done: `<!-- {MARKER}: {{\"rounds\":0,\"stopped\":true}} -->`"),
        format!(" {}", marker_body(&json!({"rounds": 0}), "")),
    ] {
        let bad = json!({"id": 3, "user": {"login": BOT}, "body": body});
        assert_eq!(
            find_marker(std::slice::from_ref(&bad), BOT),
            Marker::default(),
            "{body}"
        );
        assert_eq!(find_marker(&[bad, mine.clone()], BOT), expected, "{body}");
    }
}

#[test]
fn only_a_claim_opening_the_bots_comment_counts() {
    let state = json!({"from": "2", "round": 2, "sha": HEAD});
    let claim = |id: u64, body: String| json!({"id": id, "user": {"login": BOT}, "body": body});
    let real = claim(
        9,
        format!("<!-- {CLAIM}: {state} -->\nFix round 2: claimed."),
    );
    assert_eq!(
        earliest_claim(std::slice::from_ref(&real), BOT, "2"),
        Some((9, None))
    );
    // A fix run's comment, posted as the bot, quoting an earlier claim.
    for body in [
        format!("Done.\n\n```\n<!-- {CLAIM}: {state} -->\n```"),
        format!("Done: `<!-- {CLAIM}: {state} -->`"),
        format!(" <!-- {CLAIM}: {state} -->\nFix round 2: claimed."),
    ] {
        assert_eq!(
            earliest_claim(&[claim(3, body.clone()), real.clone()], BOT, "2"),
            Some((9, None)),
            "{body}"
        );
    }
}

#[test]
fn a_blocked_fix_run_is_named_in_the_reason() {
    let p = pull(
        "pull-470",
        json!({"contexts": {"review": {"state": "FAILURE"}}}),
    );
    let run = json!({"status": "completed", "conclusion": "failure", "updated_at": "2026-10-12T01:59:30Z"});
    // A round left counts the run and starts the next; the last stops.
    for (rounds, action, end) in [
        (1, "fix", Some("; counted, so fix round 2 of 2")),
        (FIX_ROUNDS, "needs-human", None),
    ] {
        let got = decide(
            &config(),
            &p,
            &classify_checks(&p, &required()),
            &marker(json!({"rounds": rounds, "sha": HEAD, "run": 7})),
            (Some(&run), review_run(&p).as_ref()),
            &Outages::Off,
            now(),
        );
        assert_eq!(got.action, action, "{}", got.reason);
        assert_eq!(got.empty_run, end.is_none(), "{}", got.reason);
        assert!(
            got.reason
                .starts_with(&format!("fix round {rounds} is blocked: ")),
            "{}",
            got.reason
        );
        assert!(
            got.reason.contains(
                "https://github.com/cgwalters-forge/tracker/actions/runs/7 ended (failure)"
            ),
            "{}",
            got.reason
        );
        assert_eq!(
            end.is_some_and(|end| got.reason.ends_with(end)),
            end.is_some(),
            "{}",
            got.reason
        );
    }
    // With `stopRepeatedEmpty`, a failed run is empty too: the second on
    // the head stops with a round left and is classified as the fix limit,
    // so that the stalled-head receipt and recovery triage take it.
    let mut cfg = config();
    cfg.policy.stop_repeated_empty = true;
    cfg.policy.fix_rounds = Some(3);
    let got = decide(
        &cfg,
        &p,
        &classify_checks(&p, &required()),
        &marker(json!({"rounds": 2, "sha": HEAD, "run": 7, "empty_before": 6})),
        (Some(&run), review_run(&p).as_ref()),
        &Outages::Off,
        now(),
    );
    assert_eq!(
        (got.action, got.empty_run, got.fix_limit),
        ("needs-human", true, true),
        "{}",
        got.reason
    );
    assert!(
        got.reason
            .ends_with("runs/6 pushed nothing for it either, so no more rounds on this head"),
        "{}",
        got.reason
    );
}

#[test]
fn idle_backoff_doubles_to_four_passes_a_day() {
    let mut interval = MIN_INTERVAL_SECONDS;
    let mut seen = vec![];
    for _ in 0..9 {
        interval = next_interval(interval, false);
        seen.push(interval);
    }
    assert_eq!(
        seen,
        [600, 1200, 2400, 4800, 9600, 19200, 21600, 21600, 21600]
    );
    assert_eq!(
        next_interval(MAX_INTERVAL_SECONDS, true),
        MIN_INTERVAL_SECONDS
    );
    assert_eq!(MAX_INTERVAL_SECONDS * 4, 24 * 60 * 60);
}

#[test]
fn repository_and_link_table() {
    for (repo, valid) in [
        ("cgwalters-forge/agent-board", true),
        ("containers/bootc", true),
        ("o/.github", true),
        ("o/..", false),
        ("o/r/issues", false),
        ("o/r?x=1", false),
        ("-o/r", false),
        ("o", false),
        ("o/", false),
    ] {
        assert_eq!(validate_repository(repo).is_ok(), valid, "{repo}");
    }
    let link = r#"<https://api.github.com/x?page=2>; rel="next", <https://api.github.com/x?page=5>; rel="last""#;
    assert_eq!(
        next_link(link).as_deref(),
        Some("https://api.github.com/x?page=2")
    );
    assert_eq!(
        next_link(r#"<https://api.github.com/x?page=1>; rel="prev""#),
        None
    );
}

#[test]
fn state_table() {
    let good = json!({"schema": POLL_STATE_SCHEMA, "interval_seconds": 600,
            "responses": {"https://api.github.com/repos/o/r/events?per_page=100": {"etag": "\"a\"", "body": []}}});
    let state = State::from_json(&good).unwrap();
    assert_eq!(state.to_json(), good);
    assert_eq!(state.follow_cursor, None);
    let mut with_cursor = good.clone();
    with_cursor["follow_cursor"] = json!("o/r");
    with_cursor["authored_cursor"] = json!("u/r");
    with_cursor["scan_cursor"] = json!("o/r#12");
    with_cursor["carried_holds"] = json!({
            "o/r#12": {"facts": "a".repeat(64), "until": "2026-10-16T11:50:00Z",
                "kind": "triage-cooldown", "reason": "triaged again from then"},
            "o/r#13": {"facts": "b".repeat(64), "until": "2026-10-16T11:50:00Z",
                "kind": "open-pr-cap", "repository": "o/s"}});
    let state = State::from_json(&with_cursor).unwrap();
    assert_eq!(state.carried_holds.len(), 2);
    assert_eq!(state.follow_cursor.as_deref(), Some("o/r"));
    assert_eq!(state.authored_cursor.as_deref(), Some("u/r"));
    assert_eq!(state.scan_cursor.as_deref(), Some("o/r#12"));
    assert_eq!(state.to_json(), with_cursor);
    let mut seeded = with_cursor.clone();
    seeded["scan_seed"] = json!(0);
    let state = State::from_json(&seeded).unwrap();
    assert_eq!(state.scan_seed, Some(0));
    assert_eq!(state.to_json(), seeded);
    seeded["scan_seed"] = json!("0");
    assert!(State::from_json(&seeded).is_err());
    // An older cache's `authored_priority` is accepted and dropped.
    let mut older = with_cursor.clone();
    older["authored_priority"] = json!(["u/p", "u/r"]);
    assert_eq!(State::from_json(&older).unwrap().to_json(), with_cursor);
    let mut with_notify = good.clone();
    with_notify["notify_since"] = json!("2026-10-16T11:50:00Z");
    with_notify["notify_before"] = json!("2026-10-16T08:00:00Z");
    let state = State::from_json(&with_notify).unwrap();
    assert_eq!(
        (
            state.notify_since.as_deref(),
            state.notify_before.as_deref()
        ),
        (Some("2026-10-16T11:50:00Z"), Some("2026-10-16T08:00:00Z"))
    );
    assert_eq!(state.to_json(), with_notify);
    let mut with_maintain = good.clone();
    let day = json!({"from": "2026-10-16T09:00:00Z", "repos": ["o/r"], "done": true});
    with_maintain["maintain"] = day.clone();
    let state = State::from_json(&with_maintain).unwrap();
    assert_eq!(state.maintain.as_ref().map(|d| d.done), Some(true));
    assert_eq!(state.to_json(), with_maintain);
    // `item`'s carried hold of `kind`, with `field` set to `value`.
    let carried = |item: &str, kind: &str, field: &str, value: Value| {
        let mut entry = json!({"facts": "a".repeat(64), "until": "2026-10-16T11:50:00Z",
                "kind": kind});
        match kind {
            "open-pr-cap" => entry["repository"] = json!("o/s"),
            _ => entry["reason"] = json!("why"),
        }
        entry[field] = value;
        Value::Object(serde_json::Map::from_iter([(item.to_owned(), entry)]))
    };
    for (field, value) in [
        ("schema", json!("agent-board/poll-state/v0")),
        ("follow_cursor", json!("not a repository")),
        ("follow_cursor", json!(1)),
        ("authored_cursor", json!("not a repository")),
        ("scan_cursor", json!("o/r")),
        ("scan_cursor", json!("o/r#0")),
        ("scan_seed", json!(0)),
        ("carried_holds", json!([])),
        (
            "carried_holds",
            carried("O/r#1", "triage-cooldown", "kind", json!("triage-cooldown")),
        ),
        (
            "carried_holds",
            carried("o/r", "triage-cooldown", "kind", json!("triage-cooldown")),
        ),
        (
            "carried_holds",
            carried("o/r#0", "triage-cooldown", "kind", json!("triage-cooldown")),
        ),
        (
            "carried_holds",
            carried("o/r#1", "pr-open", "kind", json!("pr-open")),
        ),
        (
            "carried_holds",
            carried("o/r#1", "triage-cooldown", "repository", json!("o/s")),
        ),
        (
            "carried_holds",
            carried("o/r#1", "triage-cooldown", "reason", json!("")),
        ),
        (
            "carried_holds",
            carried(
                "o/r#1",
                "triage-cooldown",
                "reason",
                json!("x".repeat(1001)),
            ),
        ),
        (
            "carried_holds",
            carried("o/r#1", "open-pr-cap", "repository", json!("o")),
        ),
        (
            "carried_holds",
            carried("o/r#1", "open-pr-cap", "reason", json!("why")),
        ),
        (
            "carried_holds",
            carried("o/r#1", "open-pr-cap", "secret", json!("o/s")),
        ),
        (
            "carried_holds",
            carried("o/r#1", "triage-cooldown", "facts", json!("ab")),
        ),
        (
            "carried_holds",
            carried("o/r#1", "triage-cooldown", "until", json!("later")),
        ),
        (
            "carried_holds",
            Value::Object(
                (1..=crate::pass::lean::CARRY_LIMIT + 1)
                    .map(|n| {
                        let kind = json!("triage-cooldown");
                        let one = carried("o/r#1", "triage-cooldown", "kind", kind);
                        (format!("o/r#{n}"), one["o/r#1"].clone())
                    })
                    .collect(),
            ),
        ),
        ("notify_since", json!("yesterday")),
        ("notify_since", json!(1)),
        ("notify_before", json!(true)),
        ("notify_before", json!("yesterday")),
        ("notify_more", json!(true)),
        (
            "maintain",
            json!({"from": "today", "repos": [], "done": true}),
        ),
        (
            "maintain",
            json!({"from": "2026-10-16T09:00:00Z", "repos": ["o"], "done": true}),
        ),
        (
            "maintain",
            json!({"from": "2026-10-16T09:00:00Z", "repos": []}),
        ),
        ("interval_seconds", json!(60)),
        ("interval_seconds", json!(MAX_INTERVAL_SECONDS + 1)),
        ("unknown", json!(1)),
    ] {
        let mut bad = good.clone();
        bad[field] = value;
        assert!(State::from_json(&bad).is_err(), "{field}");
    }
    for responses in [
        Value::Null,
        json!({"https://evil.example/": {"body": []}}),
        json!({"https://api.github.com/x": {"etag": "\"a\""}}),
    ] {
        let mut disposable = good.clone();
        disposable["responses"] = responses;
        assert!(State::from_json(&disposable).unwrap().responses.is_empty());
    }
}

type Page = (
    Option<&'static str>,
    Option<&'static str>,
    Option<String>,
    Value,
);

/// GitHub as far as a pass reads it: conditional GETs by URL, and the
/// pull request query. It records each URL and the validator sent.
#[derive(Default)]
struct Fake {
    /// ETag, Last-Modified, next page and body, by URL.
    rest: BTreeMap<String, Page>,
    /// Uncached REST races, in response order, then the ordinary page.
    read_answers: RefCell<BTreeMap<String, Vec<Value>>>,
    /// URLs GitHub answers 404 for.
    missing: Vec<String>,
    /// URLs GitHub answers 500 for.
    failing: Vec<String>,
    /// A REST read whose transport retries are exhausted.
    exhausted_read: Option<String>,
    downloads: BTreeMap<String, Vec<u8>>,
    pulls: BTreeMap<u64, Value>,
    pull_read_error: Option<(u64, bool)>,
    /// Leave `Link` out of 304s, as a response without metadata may.
    bare_304: bool,
    sent: RefCell<Vec<(String, Option<String>)>>,
    /// Writes in order: method and URL, or the mutation, and the body.
    writes: RefCell<Vec<(String, Value)>>,
    /// Model a single remaining start on each routed pool in the pacing cases.
    routed_starts: Option<RefCell<Vec<String>>>,
    refuse_after_receipt: std::cell::Cell<bool>,
    /// Answers to writes by URL, in turn; past them, 201 with a new id.
    answers: RefCell<BTreeMap<String, Vec<(u16, Value)>>>,
    /// Mutations GitHub refuses.
    refused: Vec<&'static str>,
    /// A pull request's head as pushed after the pass read it.
    pushed: Option<(u64, String)>,
    /// A URL whose GET is followed by another pass's needs-human label,
    /// and whether that has happened.
    labelled_after: Option<String>,
    labelled: RefCell<bool>,
    /// Comments another pass posts on #470 while this one posts its own:
    /// its first page shows them only after this pass's first post there.
    late: Vec<Value>,
    /// Events on #470 after this pass's first write: a person putting
    /// `needs-human` back while it starts a round.
    relabel: Vec<Value>,
    /// Events on #470 after this pass's DELETE of the label: a person
    /// put it back after the pass last read the events, before the DELETE.
    relabel_raced: Vec<Value>,
    /// The base branch's merge queue entries, as its query gives them.
    queue: Vec<Value>,
    /// The head's checks past its first page, a list of nodes a page, read
    /// after cursors `p1`, `p2`, …; and the head those pages are of, if
    /// it moved after the first. Each page counts the checks as the first
    /// does unless `check_pages_total` says otherwise.
    check_pages: Vec<Value>,
    check_pages_head: Option<String>,
    check_pages_total: Option<u64>,
    check_page_reads: RefCell<usize>,
    run_path_reads: RefCell<Vec<bool>>,
    /// The base branch's `ref` that `BASE_CHECKS_QUERY` gives, none a
    /// null one, and the branches it was asked for.
    base_ref: Option<Value>,
    base_check_reads: RefCell<Vec<Value>>,
    /// The pull requests from a stacked pull request's base branch, as
    /// `LOWER_QUERY` gives them, and the branches it was asked for.
    lower: Vec<Value>,
    lower_reads: RefCell<Vec<Value>>,
    /// The pull request `SHARED_HEAD_QUERY` gives, null for a read that
    /// fails; none gives a head no other pull request shares.
    shared_head: Option<Value>,
    shared_reads: RefCell<usize>,
    /// How many reads of `PULL_QUERY` come before a person puts the hold
    /// on, if one does.
    hold_after: Option<usize>,
    late_review_requests: Option<Value>,
    /// The events `STOP_REQUEST_QUERY` gives; none gives the bot's request
    /// of the operator's review, made as `stop_lapses_release_a_stop_on_an_older_head`'s
    /// stop was posted.
    review_request_events: Option<Value>,
    /// Fields that change on a second read of the fixture PR at #470.
    late_pull_fields: Option<Value>,
    /// A pull request's number, how many times `PULL_QUERY` was read
    /// before its fields change, and those fields.
    changed_after: Option<(u64, usize, Value)>,
    pull_reads: RefCell<usize>,
    /// The `mergeQueue` the report's query gives, null for a read that
    /// fails; none gives a repository without a merge queue.
    report_queue: Option<Value>,
    report_visibility: BTreeMap<String, Value>,
}

impl Fake {
    fn page(
        &mut self,
        path: &str,
        etag: Option<&'static str>,
        modified: Option<&'static str>,
        body: Value,
    ) {
        self.rest
            .insert(format!("{API_ROOT}{path}"), (etag, modified, None, body));
    }

    /// `repo`'s comments read for its reserved review starts
    /// ([`Pass::review_reservations`]) at [`now`].
    pub(in crate::poll) fn reservations(&mut self, repo: &str, comments: Value) {
        let since = (now() - time::Duration::seconds(REVIEW_START_SECONDS))
            .format(&Rfc3339)
            .unwrap();
        self.page(
            &format!(
                "repos/{repo}/issues/comments?since={since}&per_page={REVIEW_RESERVATION_READS}"
            ),
            None,
            None,
            comments,
        );
    }
}

impl Rest for Fake {
    fn route_pool(&self, rooms: Vec<(String, f64)>) -> Option<Result<String, String>> {
        let starts = self.routed_starts.as_ref()?.borrow();
        Some(
            rooms
                .into_iter()
                .map(|(name, _)| name)
                .find(|name| !starts.contains(name))
                .ok_or_else(|| "pool is full".to_owned()),
        )
    }

    fn preview_pool_start(&self, pool: &str) {
        if let Some(starts) = &self.routed_starts {
            starts.borrow_mut().push(pool.into());
        }
    }

    fn check_request_admission(&self) -> Result<()> {
        ensure!(
            !self
                .writes
                .borrow()
                .last()
                .is_some_and(|(w, _)| w.starts_with("PATCH"))
                || !self.refuse_after_receipt.replace(false),
            "request cap reached"
        );
        Ok(())
    }

    fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<RestResponse> {
        self.sent
            .borrow_mut()
            .push((url.into(), validator.map(|(n, v)| format!("{n}: {v}"))));
        if self.labelled_after.as_deref() == Some(url) {
            *self.labelled.borrow_mut() = true;
        }
        if self.missing.iter().any(|m| m == url) {
            return Err(anyhow::Error::from(crate::github::NotFound)
                .context(format!("GET {url}: GitHub HTTP status 404")));
        }
        if self.failing.iter().any(|m| m == url) {
            bail!("GET {url}: GitHub HTTP status 500: boom");
        }
        if self.exhausted_read.as_deref() == Some(url) {
            return Err(ReadTransportExhausted.into());
        }
        let (etag, modified, next, body) = self
            .rest
            .get(url)
            .with_context(|| format!("unexpected GET {url}"))?;
        let fresh = match validator {
            Some(("If-None-Match", v)) => Some(v) != *etag,
            Some(("If-Modified-Since", v)) => Some(v) != *modified,
            _ => true,
        };
        let mut body = body.clone();
        if let Some(answers) = self.read_answers.borrow_mut().get_mut(url)
            && !answers.is_empty()
        {
            body = answers.remove(0);
        }
        let posted = format!("POST {API_ROOT}repos/{REPO}/issues/470/comments");
        if url.ends_with("issues/470/comments?per_page=100")
            && self.writes.borrow().iter().any(|(w, _)| *w == posted)
            && let Some(list) = body.as_array_mut()
        {
            list.extend(self.late.iter().cloned());
        }
        if url.ends_with("issues/470/events?per_page=100")
            && !self.writes.borrow().is_empty()
            && let Some(list) = body.as_array_mut()
        {
            list.extend(self.relabel.iter().cloned());
        }
        if url.ends_with("issues/470/events?per_page=100")
            && self
                .writes
                .borrow()
                .iter()
                .any(|(w, _)| w.starts_with("DELETE "))
            && let Some(list) = body.as_array_mut()
        {
            list.extend(self.relabel_raced.iter().cloned());
        }
        Ok(RestResponse {
            status: if fresh { 200 } else { 304 },
            etag: etag.map(str::to_owned),
            last_modified: modified.map(str::to_owned),
            link: next
                .as_ref()
                .filter(|_| fresh || !self.bare_304)
                .map(|n| format!("<{n}>; rel=\"next\"")),
            body: if fresh { body } else { Value::Null },
        })
    }

    fn download(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
        self.sent.borrow_mut().push((url.into(), None));
        let bytes = self.downloads.get(url).context("unexpected download")?;
        ensure!(bytes.len() as u64 <= limit, "download exceeded limit");
        Ok(bytes.clone())
    }

    fn send(&self, method: &str, url: &str, body: &Value) -> Result<(u16, Value)> {
        self.writes
            .borrow_mut()
            .push((format!("{method} {url}"), body.clone()));
        let mut answers = self.answers.borrow_mut();
        match answers.get_mut(url).filter(|a| !a.is_empty()) {
            Some(queue) => Ok(queue.remove(0)),
            None => Ok((201, json!({"id": 99}))),
        }
    }
}

impl Transport for Fake {
    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        if query == action_first::SCREEN || query == action_first::screen_query(true) {
            let nodes: Vec<Value> = self
                .pulls
                .iter()
                .map(|(number, pull)| {
                    let mut pull = pull.clone();
                    pull["number"] = json!(number);
                    if query == action_first::SCREEN {
                        // The ordinary GraphQL selection does not read this field.
                        pull.as_object_mut().unwrap().remove("baseRefOid");
                    }
                    pull
                })
                .collect();
            return Ok(json!({"repository": {"pullRequests": {
                "nodes": nodes, "pageInfo": {"hasNextPage": false}
            }}}));
        }
        if query.starts_with("mutation") {
            self.writes
                .borrow_mut()
                .push((query.into(), variables.clone()));
            ensure!(!self.refused.contains(&query), "GraphQL: refused");
            if let Some((number, head)) = &self.pushed {
                let id = &self.pulls[number]["id"];
                ensure!(
                    variables["id"] != *id || variables["head"] == *head,
                    "GraphQL: head moved"
                );
            }
            return Ok(json!({}));
        }
        if query == QUEUE_QUERY {
            let whole = !self.queue.iter().any(|e| e["past"] == true);
            return Ok(json!({"repository": {"mergeQueue": {"entries": {
                "nodes": self.queue, "pageInfo": {"hasNextPage": !whole},
            }}}}));
        }
        let run_path = query.contains("workflowRun { resourcePath event");
        let normal_query;
        let query = if run_path {
            normal_query = query.replace("workflowRun { resourcePath event", "workflowRun { event");
            normal_query.as_str()
        } else {
            query
        };
        if matches!(query, CHECKS_QUERY | TIMED_CHECKS_QUERY) {
            self.run_path_reads.borrow_mut().push(run_path);
            let after = variables["after"].as_str().unwrap();
            let index: usize = after.strip_prefix('p').unwrap().parse().unwrap();
            let number = variables["number"].as_u64().unwrap();
            *self.check_page_reads.borrow_mut() += 1;
            let first = &self.pulls[&number]["commits"]["nodes"][0]["commit"];
            let head = self
                .check_pages_head
                .clone()
                .unwrap_or_else(|| text(first, "/oid").to_owned());
            let total = self
                .check_pages_total
                .or(first["statusCheckRollup"]["contexts"]["totalCount"].as_u64());
            return Ok(
                json!({"repository": {"pullRequest": {"commits": {"nodes": [{"commit": {
                    "oid": head,
                    "statusCheckRollup": {"contexts": {
                        "totalCount": total,
                        "nodes": self.check_pages[index - 1],
                        "pageInfo": {"hasNextPage": index < self.check_pages.len(), "endCursor": format!("p{}", index + 1)},
                    }},
                }}]}}}}),
            );
        }
        if query == base_failures::BASE_CHECKS_QUERY {
            self.base_check_reads
                .borrow_mut()
                .push(variables["branch"].clone());
            return Ok(json!({"repository": {"ref": self.base_ref}}));
        }
        if query == STOP_REQUEST_QUERY {
            let events = self.review_request_events.clone().unwrap_or_else(|| {
                json!([{"__typename": "ReviewRequestedEvent", "actor": {"login": BOT},
                    "createdAt": "2026-10-11T00:00:00Z", "requestedReviewer": {"login": "cgwalters"}}])
            });
            return Ok(
                json!({"repository": {"pullRequest": {"timelineItems": {"nodes": events}}}}),
            );
        }
        if query == LOWER_QUERY {
            self.lower_reads
                .borrow_mut()
                .push(variables["branch"].clone());
            return Ok(json!({"repository": {"pullRequests": {"nodes": self.lower}}}));
        }
        // The midstream pull request a `fixPlans` ledger is, any state,
        // reads the same pull requests here.
        if query == SHARED_HEAD_QUERY || query == CONTROL_HEAD_QUERY {
            *self.shared_reads.borrow_mut() += 1;
            let pull = self.shared_head.clone().unwrap_or_else(|| {
                json!({"headRef": {"associatedPullRequests": {
                        "nodes": [], "pageInfo": {"hasNextPage": false}}}})
            });
            ensure!(!pull.is_null(), "GraphQL: unavailable");
            return Ok(json!({"repository": {"pullRequest": pull}}));
        }
        if query == report::QUEUE_QUERY {
            let queue = self.report_queue.clone().unwrap_or_default();
            ensure!(
                self.report_queue.is_none() || !queue.is_null(),
                "GraphQL: unavailable"
            );
            let repo = format!(
                "{}/{}",
                text(&variables, "/owner"),
                text(&variables, "/name")
            );
            return Ok(
                json!({"repository": {"visibility": self.report_visibility.get(&repo), "mergeQueue": queue}}),
            );
        }
        let stack = matches!(
            query,
            STACK_PULL_QUERY
                | TIMED_STACK_PULL_QUERY
                | STACK_DRAFT_ORIGIN_QUERY
                | TIMED_STACK_DRAFT_ORIGIN_QUERY
        );
        let draft_origin = matches!(
            query,
            DRAFT_ORIGIN_QUERY
                | TIMED_DRAFT_ORIGIN_QUERY
                | STACK_DRAFT_ORIGIN_QUERY
                | TIMED_STACK_DRAFT_ORIGIN_QUERY
        );
        assert!(
            stack || draft_origin || matches!(query, PULL_QUERY | TIMED_PULL_QUERY),
            "{query}"
        );
        self.run_path_reads.borrow_mut().push(run_path);
        let number = variables["number"].as_u64().unwrap();
        if let Some((unread, transport)) = self.pull_read_error
            && unread == number
        {
            return Err(if transport {
                ReadTransportExhausted.into()
            } else {
                crate::github::AuthenticationRequired.into()
            });
        }
        let mut pull = self.pulls[&number].clone();
        if *self.labelled.borrow() {
            pull["labels"]["nodes"] = json!([{"name": LABEL}]);
        }
        *self.pull_reads.borrow_mut() += 1;
        if self
            .hold_after
            .is_some_and(|n| *self.pull_reads.borrow() > n)
            && let Some(labels) = pull["labels"]["nodes"].as_array_mut()
        {
            labels.push(json!({"name": "Hold"}));
        }
        if let Some((n, after, fields)) = &self.changed_after
            && *n == number
            && *self.pull_reads.borrow() > *after
            && let Some(fields) = fields.as_object()
        {
            for (key, value) in fields {
                pull[key] = value.clone();
            }
        }
        if *self.pull_reads.borrow() > 1
            && let Some(requests) = &self.late_review_requests
        {
            pull["reviewRequests"] = requests.clone();
        }
        if number == 470
            && *self.pull_reads.borrow() > 1
            && let Some(fields) = self.late_pull_fields.as_ref().and_then(Value::as_object)
        {
            for (key, value) in fields {
                pull[key] = value.clone();
            }
        }
        if !query
            .split('{')
            .any(|prefix| prefix.split_whitespace().last() == Some("baseRef"))
        {
            pull.as_object_mut().unwrap().remove("baseRef");
        }
        if !stack {
            pull.as_object_mut().unwrap().remove("stackChange");
            pull.as_object_mut().unwrap().remove("stackRewrite");
        } else {
            for window in ["stackChange", "stackRewrite"] {
                if pull.get(window).is_none() {
                    pull[window] = json!({"nodes": [], "pageInfo": {"hasPreviousPage": false}});
                }
            }
        }
        if !draft_origin {
            pull.as_object_mut().unwrap().remove("redrafts");
        }
        Ok(json!({"repository": {"pullRequest": pull}}))
    }
}

fn event(id: u64, kind: &str, login: &str, payload: Value) -> Value {
    json!({"id": id.to_string(), "type": kind, "actor": {"login": login, "avatar_url": "x"}, "payload": payload, "created_at": "2026-10-12T01:00:00Z"})
}

const REPO: &str = "cgwalters-forge/agentic-job";

fn github() -> Fake {
    let mut fake = Fake::default();
    fake.page(
        &format!("repos/{REPO}"),
        None,
        None,
        json!({"allow_rebase_merge": true}),
    );
    fake.page(
            &format!("repos/{REPO}/events?per_page=100"),
            Some("\"e1\""),
            None,
            json!([
                event(12, "PushEvent", BOT, json!({"ref": "refs/heads/dispatch/x", "commits": [{"sha": "a"}]})),
                event(11, "PullRequestReviewEvent", "cgwalters", json!({"action": "created", "review": {"state": "approved"}, "pull_request": {"number": 537}})),
                event(10, "IssueCommentEvent", "someone", json!({"action": "created", "issue": {"number": 40}})),
                event(9, "WatchEvent", "cgwalters", json!({"action": "started"})),
                event(8, "IssuesEvent", BOT, json!({"action": "labeled", "label": {"name": LABEL}, "issue": {"number": 40}})),
            ]),
        );
    fake.page(
            &format!("repos/{REPO}/pulls?state=open&per_page=100"),
            Some("\"p1\""),
            None,
            json!([{"number": 470, "user": {"login": BOT}}, {"number": 5, "user": {"login": "someone"}}]),
        );
    // Without an ETag, the pass falls back to Last-Modified.
    fake.page(
        &format!("repos/{REPO}/rules/branches/main"),
        None,
        Some("Mon, 12 Oct 2026 00:00:00 GMT"),
        fixture("rules"),
    );
    fake.page(
        &format!("repos/{REPO}/branches/main"),
        Some("\"b1\""),
        None,
        json!({"name": "main", "protected": false}),
    );
    let comments = format!("{API_ROOT}repos/{REPO}/issues/470/comments?per_page=100");
    fake.rest.insert(
        comments.clone(),
        (
            Some("\"c1\""),
            None,
            Some(format!("{comments}&page=2")),
            fixture("comments-470"),
        ),
    );
    fake.page(
        &format!("repos/{REPO}/issues/470/comments?per_page=100&page=2"),
        Some("\"c2\""),
        None,
        json!([]),
    );
    // The review job's run, as the API gives it: what the check does not read
    // is not kept.
    fake.page(
        &format!("repos/{REPO}/actions/runs/{REVIEW_RUN}"),
        Some("\"r1\""),
        None,
        {
            let mut run = job_run(&HEAD.into());
            run["name"] = "review".into();
            run["conclusion"] = "success".into();
            run["head_branch"] = "dispatch/implement/agent-run-38180063797".into();
            run["repository"]["private"] = false.into();
            run
        },
    );
    fake.page("user", Some("\"u1\""), None, json!({"login": BOT}));
    fake.pulls.insert(470, pull("pull-470", json!({})));
    fake
}

fn pass(fake: &Fake, state: State, watch: &[&str], follow: &[&str]) -> Outcome {
    configured_pass(fake, &config(), state, watch, follow)
}

fn configured_pass(
    fake: &Fake,
    config: &Config,
    state: State,
    watch: &[&str],
    follow: &[&str],
) -> Outcome {
    let owned = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let outcome = run(
        fake,
        fake,
        config,
        state,
        &owned(watch),
        &owned(follow),
        None,
        now(),
    )
    .unwrap();
    assert!(fake.writes.borrow().is_empty(), "a preview wrote");
    outcome
}

#[test]
fn exhausted_pull_read_defers_only_that_item() {
    for transport in [true, false] {
        let mut fake = github();
        fake.page(
            &format!("repos/{REPO}/pulls?state=open&per_page=100"),
            None,
            None,
            json!([{"number": 469, "user": {"login": BOT}},
                   {"number": 470, "user": {"login": BOT}}]),
        );
        fake.pull_read_error = Some((469, transport));
        let outcome = pass(&fake, State::default(), &[], &[REPO]);
        assert_eq!(
            outcome.errors,
            usize::from(!transport),
            "{:?}",
            outcome.lines
        );
        assert!(outcome.undecided.contains(REPO));
        assert!(!outcome.decided.contains(&(REPO.into(), 469)));
        assert!(outcome.decided.contains(&(REPO.into(), 470)));
        if transport {
            assert!(
                outcome
                    .lines
                    .iter()
                    .any(|line| line.starts_with(&format!("{REPO}#469 skipped:")))
            );
        }
    }
}

/// With `waitPriorFix`, a change request on a head that the previous
/// head's fix pushed starts no round while that fix may still run.
#[test]
fn wait_prior_fix_table() {
    let fresh = "2026-10-12T01:00:00Z";
    let old = "2026-10-11T00:00:00Z";
    let running = " wait: a recorded fix run is still in flight";
    for (case, wait, run, at, expected) in [
        ("off", false, Some("in_progress"), fresh, " fix: "),
        ("running", true, Some("in_progress"), fresh, running),
        ("rebase", true, Some("in_progress"), fresh, running),
        ("finished", true, Some("completed"), fresh, " fix: "),
        ("timed out", true, Some("in_progress"), old, " fix: "),
        ("stopped", true, Some("in_progress"), fresh, " fix: "),
        (
            "unnamed",
            true,
            None,
            fresh,
            " wait: an unnamed fix run may still be in flight",
        ),
        ("unnamed timed out", true, None, old, " fix: "),
    ] {
        let mut fake = github();
        let change = if case == "rebase" {
            json!({"mergeable": CONFLICTING})
        } else {
            json!({"reviews": {"nodes": [review("CHANGES_REQUESTED", job(), HEAD, "VERDICT: CHANGES")]}})
        };
        fake.pulls.insert(470, pull("pull-470", change));
        let mut cfg = config();
        cfg.policy =
            PollPolicy::from_json(&json!({"waitPriorFix": wait, "rebaseRounds": 1})).unwrap();
        let mut state = json!({"rounds": 1, "sha": "older", "at": at});
        if case == "stopped" {
            state["stopped"] = true.into();
        }
        if let Some(status) = run {
            state["run"] = 7.into();
            fake.page(
                &format!("repos/{}/actions/runs/7", cfg.dispatch_repo),
                None,
                None,
                json!({"status": status, "conclusion": "success"}),
            );
        }
        fake.page(
            &format!("repos/{REPO}/issues/470/comments?per_page=100"),
            None,
            None,
            json!([{"id": 5, "user": {"login": BOT}, "body": marker_body(&state, "Fix round.")}]),
        );
        let outcome = configured_pass(&fake, &cfg, State::default(), &[], &[REPO]);
        assert_eq!(outcome.errors, 0, "{case}: {:?}", outcome.lines);
        assert!(
            outcome
                .lines
                .iter()
                .any(|l| l.starts_with(&format!("{REPO}#470 ")) && l.contains(expected)),
            "{case}: {:?}",
            outcome.lines
        );
    }
}

/// A pass says which followed pull requests wait on the operator, each
/// at the head it read, and not those it goes on with by itself; and
/// which repositories it decided nothing in, whose waits are unknown.
#[test]
fn a_pass_says_what_waits_on_the_operator() {
    let labels = |name: &str| json!({"labels": {"nodes": [{"name": name}]}});
    let cases = [
        ("approved and green", json!({}), None),
        (
            "controller approved and green",
            json!({"isCrossRepository": false}),
            Some("approve"),
        ),
        (
            "controller without approval",
            json!({"isCrossRepository": false, "reviews": {"nodes": []}}),
            None,
        ),
        (
            "controller with failing checks",
            json!({"isCrossRepository": false, "contexts": {"ci": {"conclusion": "FAILURE"}}}),
            None,
        ),
        (
            "for the operator's approval",
            labels(OPERATOR_APPROVAL_LABEL),
            Some("approve"),
        ),
        ("stopped", labels(LABEL), Some("needs-human")),
        (
            "a draft to mark ready",
            json!({"isDraft": true}),
            Some("needs-human"),
        ),
        ("no review yet", json!({"reviews": {"nodes": []}}), None),
    ];
    for (name, change, kind) in cases {
        let mut fake = github();
        fake.pulls.insert(470, pull("pull-470", change));
        let outcome = pass(&fake, State::default(), &[], &[REPO]);
        let waits: Vec<(&str, &str, u64)> = (outcome.waits.iter())
            .map(|w| (w.kind, w.head.as_str(), w.number))
            .collect();
        let expected: Vec<(&str, &str, u64)> = kind.map(|k| (k, HEAD, 470)).into_iter().collect();
        assert_eq!(waits, expected, "{name}: {:?}", outcome.lines);
        assert!(outcome.undecided.is_empty(), "{name}");
    }
    let outcome = pass(&github(), State::default(), &[], &["o/missing"]);
    assert_eq!(outcome.undecided, ["o/missing".to_owned()].into());
    assert!(outcome.waits.is_empty());
    // The operator's governing verdict needs no agent run. An irrelevant
    // job lookup must not turn its unavailable history into a merge hold.
    let mut fake = github();
    fake.pulls.insert(
        470,
        pull(
            "pull-470",
            json!({"reviews":{"nodes":[
                review("APPROVED", job(), HEAD, "approved"),
                later(review("APPROVED", user("cgwalters"), HEAD, "approved"))
            ]}}),
        ),
    );
    fake.rest
        .remove(&format!("{API_ROOT}repos/{REPO}/actions/runs/{REVIEW_RUN}"));
    let outcome = pass(&fake, State::default(), &[], &[REPO]);
    assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
    assert!(outcome.waits.is_empty());
    assert!(
        outcome
            .lines
            .iter()
            .any(|line| line.contains(" merge:") || line.starts_with("merge ")),
        "{:?}",
        outcome.lines
    );
}

/// An approve wait carries what the pass read of it at the wait's head:
/// its line counts where the read gave them, its checks, and the review
/// job's verdict only where its run is verified. Labels say nothing.
#[test]
fn approve_waits_carry_head_bound_evidence() {
    use approval::{CiState, Diff, Unavailable, Verdict};
    let labelled = |change: Value| {
        let mut change = change;
        change["labels"] = json!({"nodes": [{"name": OPERATOR_APPROVAL_LABEL}]});
        change
    };
    let lines = Diff::Lines {
        additions: 12,
        deletions: 3,
    };
    let unavailable = Diff::Unavailable(Unavailable::Unavailable);
    let reviewed = Some((Verdict::Approved, "2026-10-12T01:00:00Z"));
    let cases = [
        (
            "controller approved and green",
            json!({"isCrossRepository": false, "additions": 12, "deletions": 3}),
            (lines.clone(), CiState::Green, true, reviewed),
        ),
        (
            "labelled, with the job's verified approval",
            labelled(json!({})),
            (unavailable.clone(), CiState::Green, true, reviewed),
        ),
        (
            "labelled, a check still running",
            labelled(json!({"additions": 12, "deletions": 3,
                    "contexts": {"ci": {"status": "IN_PROGRESS", "conclusion": null}}})),
            (lines.clone(), CiState::Pending, true, reviewed),
        ),
    ];
    for (name, change, (diff, state, complete, review)) in cases {
        let mut fake = github();
        fake.pulls.insert(470, pull("pull-470", change));
        let outcome = pass(&fake, State::default(), &[], &[REPO]);
        assert_eq!(outcome.waits.len(), 1, "{name}: {:?}", outcome.lines);
        let wait = &outcome.waits[0];
        assert_eq!(wait.kind, "approve", "{name}");
        let evidence = wait.approval.as_ref().expect(name);
        assert_eq!(evidence.assessed_head, wait.head, "{name}");
        assert_eq!(evidence.diff, diff, "{name}");
        assert_eq!(
            (evidence.ci.state, evidence.ci.complete),
            (state, complete),
            "{name}"
        );
        let got = (evidence.review.as_ref()).map(|r| (r.verdict, r.at.as_str()));
        assert_eq!(got, review, "{name}");
    }
    // Other waits carry none.
    let mut fake = github();
    let stopped = json!({"labels": {"nodes": [{"name": LABEL}]}});
    fake.pulls.insert(470, pull("pull-470", stopped));
    let outcome = pass(&fake, State::default(), &[], &[REPO]);
    assert_eq!(outcome.waits[0].kind, "needs-human");
    assert!(outcome.waits[0].approval.is_none());
}

/// Checks not read whole, or of another commit than the head, are no
/// green: a failure seen still fails.
#[test]
fn approval_evidence_never_calls_partial_checks_green() {
    use approval::CiState;
    let contexts = "/commits/nodes/0/commit/statusCheckRollup/contexts";
    let failing = json!({"contexts": {"ci": {"conclusion": "FAILURE"}}});
    let partial = |change: Value| {
        let mut p = pull("pull-470", change);
        p.pointer_mut(contexts).unwrap()["pageInfo"] =
            json!({"hasNextPage": true, "endCursor": "c"});
        p
    };
    let moved = |change: Value| {
        let mut p = pull("pull-470", change);
        p["commits"]["nodes"][0]["commit"]["oid"] = "f".repeat(40).into();
        p
    };
    for (name, p, state, complete) in [
        ("whole", pull("pull-470", json!({})), CiState::Green, true),
        (
            "past the pages read",
            partial(json!({})),
            CiState::Unknown,
            false,
        ),
        (
            "another commit's",
            moved(json!({})),
            CiState::Unknown,
            false,
        ),
        (
            "another commit's failure",
            moved(failing.clone()),
            CiState::Unknown,
            false,
        ),
        (
            "failing",
            pull("pull-470", failing.clone()),
            CiState::Failing,
            true,
        ),
        (
            "failing, partly read",
            partial(failing),
            CiState::Failing,
            false,
        ),
    ] {
        let ci = approval::evidence(&p, &[], Some(&job_run(&p["headRefOid"])), &config()).ci;
        assert_eq!((ci.state, ci.complete), (state, complete), "{name}");
    }
    // Without the run its marker names, the job's verdict is unverified.
    let p = pull("pull-470", json!({}));
    assert!(
        approval::evidence(&p, &[], None, &config())
            .review
            .is_none()
    );
    assert!(
        approval::evidence(&p, &[], Some(&job_run(&p["headRefOid"])), &config())
            .review
            .is_some()
    );
}

/// A pull request changing a `pr.operatorPaths` entry is one approve row
/// naming the paths until the operator approves its head, the review
/// job's approval notwithstanding; then it merges (agent-board#683).
#[test]
fn operator_paths_merge_only_on_the_operators_approval() {
    let mut cfg = config();
    cfg.policy.operator_paths = vec![".github/pass.json".into(), ".github/agentic-job/".into()];
    let files = json!({"nodes": [{"path": ".github/agentic-job/midstream.toml", "changeType": "MODIFIED"},
            {"path": ".github/pass.json", "changeType": "MODIFIED"}, {"path": "README.md", "changeType": "MODIFIED"}], "pageInfo": {"hasNextPage": false}});
    let job_only = json!({"nodes": [review("APPROVED", job(), HEAD, "approved")]});
    let operator = json!({"nodes": [review("APPROVED", job(), HEAD, "approved"),
            later(review("APPROVED", user("cgwalters"), HEAD, "approved"))]});
    let older = json!({"nodes": [review("APPROVED", job(), HEAD, "approved"),
            later(review("APPROVED", user("cgwalters"), "older", "approved"))]});
    // A preview's merge line: the review job's approval or the operator's.
    let merges = |outcome: &Outcome| {
        (outcome.lines.iter()).any(|l| l.contains(" merge:") || l.starts_with("merge "))
    };
    let held = "pr.operatorPaths: it changes .github/agentic-job/midstream.toml, .github/pass.json; it needs cgwalters's approval of the head";
    for (name, reviews, wait) in [
        ("the review job's approval alone", job_only, Some(held)),
        (
            "the operator's approval of an older head",
            older,
            Some(held),
        ),
        ("the operator's approval of the head", operator, None),
    ] {
        let mut fake = github();
        fake.pulls.insert(
            470,
            pull("pull-470", json!({"files": files, "reviews": reviews})),
        );
        let outcome = configured_pass(&fake, &cfg, State::default(), &[], &[REPO]);
        assert_eq!(outcome.errors, 0, "{name}: {:?}", outcome.lines);
        let waits: Vec<(&str, &str, &str)> = (outcome.waits.iter())
            .map(|w| (w.kind, w.head.as_str(), w.reason.as_str()))
            .collect();
        let expected: Vec<(&str, &str, &str)> =
            wait.map(|r| ("approve", HEAD, r)).into_iter().collect();
        assert_eq!(waits, expected, "{name}");
        let merged = merges(&outcome);
        assert_eq!(merged, wait.is_none(), "{name}: {:?}", outcome.lines);
    }
    // A change elsewhere, a name that only starts like a listed
    // directory, merges as before; files past those read are held.
    for (name, files, merged) in [
        (
            "elsewhere",
            json!({"nodes": [{"path": ".github/agentic-jobs/x", "changeType": "ADDED"}, {"path": ".github/pass.json.old", "changeType": "DELETED"}], "pageInfo": {"hasNextPage": false}}),
            true,
        ),
        (
            "not all read",
            json!({"nodes": [{"path": "README.md"}], "pageInfo": {"hasNextPage": true}}),
            false,
        ),
    ] {
        let mut fake = github();
        fake.pulls
            .insert(470, pull("pull-470", json!({"files": files})));
        let outcome = configured_pass(&fake, &cfg, State::default(), &[], &[REPO]);
        let got = merges(&outcome);
        assert_eq!(got, merged, "{name}: {:?}", outcome.lines);
        assert_eq!(outcome.waits.len(), usize::from(!merged), "{name}");
    }
}

mod action_first_walk;
mod brief;
mod fix_rounds;
mod merges;
mod pass_walk;
mod repositories;
mod reruns;
pub(crate) use fix_rounds::conflict_stop_fixture;
use fix_rounds::*;
use merges::*;
use pass_walk::*;
use repositories::*;
use reruns::*;
