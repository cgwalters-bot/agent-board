//! Scenario edits of public observations, not claims of live authorization.
use super::*;
use crate::{pass::Replay, poll::RestResponse};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const FIXTURE: &str = include_str!("../../../../fixtures/promote/public-2026-11-04.json");
// https://github.com/cgwalters-forge/ostree/pull/10, after its source-line fix.
const OSTREE_BODY: &str = include_str!("../../../../fixtures/promote/ostree-10.md");
const CONFIG: &str = include_str!("../../../../fixtures/promote/config.json");
const REPO: &str = "cgwalters-forge/composefs-rs";
const HEAD: &str = "866b6ce9050782c50eb0fec1c08b37cebec93dc6";
const PUSH: &str = "2026-10-22T03:25:48Z";
/// The fork base was set before the head was pushed, so every review saw it.
const BASE_SET: &str = "2026-10-22T03:25:47Z";
/// After the head was pushed but before the approval and command.
const STALE: &str = "2026-10-22T12:00:00Z";
const COMMAND: &str = "2026-10-23T00:00:00Z";
/// Later than the recording's `now`, as for a comment posted during the pass.
const AFTER_NOW: &str = "2099-01-01T00:00:00Z";
const POLICY_FIXTURE: &str =
    include_str!("../../../../fixtures/promote/policy-public-2026-11-04.json");
const TRACKER: &str = "repos/cgwalters-forge/tracker";
const RECORD: &str =
    "repos/cgwalters-forge/tracker/contents/upstream-policy/composefs/composefs-rs.md";
/// The record's two recorded commits, oldest first.
const OLDER: &str = "220fbc83e8e46c5ea6614a285c3848ab253bd6db";
const NEWER: &str = "07834ad32644607d1cd79add4af025659c988104";
/// The scenario body: prose, then the canonical source line publication removes.
const SOURCED: &str =
    "Implement the slice.\n\nPart of https://github.com/cgwalters-forge/composefs-rs/issues/31";
/// What publication sends upstream for [`SOURCED`].
const PUBLISHED: &str = "Implement the slice.";

fn entry<'a>(replay: &'a mut Replay, needle: &str) -> &'a mut Value {
    replay
        .requests
        .iter_mut()
        .find(|e| {
            e["request"]["get"]
                .as_str()
                .is_some_and(|s| s.contains(needle))
        })
        .unwrap()
}

fn body<'a>(replay: &'a mut Replay, needle: &str) -> &'a mut Value {
    &mut entry(replay, needle)["answer"]["body"]
}

fn activity(replay: &mut Replay) -> &mut Value {
    body(
        replay,
        "activity?ref=refs%2Fheads%2Fdispatch%2Fimplement%2Fagent-run-39714560993",
    )
}
fn pull(replay: &mut Replay) -> &mut Value {
    &mut body(replay, "pulls?state=open")[0]
}
fn comments(replay: &mut Replay) -> &mut Value {
    body(replay, "/issues/34/comments?")
}

fn comment_metadata(replay: &mut Replay) -> &mut Value {
    &mut replay
        .requests
        .iter_mut()
        .find(|e| e["request"]["variables"]["number"] == 34)
        .unwrap()["answer"]["data"]["repository"]["pullRequest"]["comments"]["nodes"]
}

// Scenario edits must agree across both independent comment observations.
fn sync_metadata(replay: &mut Replay) {
    let nodes: Vec<_> = comments(replay).as_array().unwrap().iter().map(|c| json!({
        "url": format!("https://github.com/{REPO}/pull/34#issuecomment-{}", c["id"].as_u64().unwrap()),
        "author": {"login": c["user"]["login"]}, "createdAt": c["created_at"],
        "lastEditedAt": null, "editor": null
    })).collect();
    *comment_metadata(replay) = json!(nodes);
}
fn reviews(replay: &mut Replay) -> &mut Value {
    body(replay, "/pulls/34/reviews?")
}

/// The PR's issue timeline, read only for an approval trigger.
fn timeline(replay: &mut Replay, events: Value) {
    replay.requests.push(json!({
        "request": {"get": format!("https://api.github.com/repos/{REPO}/issues/34/timeline?per_page=100&page=1")},
        "answer": {"status": 200, "link": null, "body": events}
    }));
}

fn base_evidence(replay: &mut Replay, pull: &Value, set: &str, retargeted: Option<&str>) {
    let branch = &pull["base"]["ref"];
    let sha = &pull["base"]["sha"];
    let reference = format!("refs/heads/{}", branch.as_str().unwrap());
    let url = format!(
        "{API}repos/{REPO}/activity?ref={}&direction=desc&per_page=1",
        encode(&reference)
    );
    replay
        .requests
        .retain(|entry| entry["request"]["get"] != url);
    replay
        .requests
        .push(json!({"request":{"get":url},"answer":{"status":200,
        "body":[{"ref":reference,"after":sha,"timestamp":set}]}}));

    struct Answer(Value);
    impl Transport for Answer {
        fn graphql(&self, _: &str, _: Value) -> Result<Value> {
            Ok(self.0.clone())
        }
    }
    let nodes: Vec<_> = retargeted
        .into_iter()
        .map(|at| json!({"createdAt":at}))
        .collect();
    let answer = Answer(json!({"repository":{"nameWithOwner":REPO,"pullRequest":{
        "number":pull["number"],"baseRefName":branch,"baseRef":{"target":{"oid":sha}},
        "baseChange":{"nodes":nodes}}}}));
    let recorder = pass::Recorder::new(&answer);
    recorder
        .graphql(
            BASE_QUERY,
            json!({"owner":"cgwalters-forge","name":"composefs-rs","number":pull["number"]}),
        )
        .unwrap();
    let recorded =
        Replay::from_json(&serde_json::from_str(&recorder.fixture(replay.now).unwrap()).unwrap())
            .unwrap();
    for entry in recorded.requests {
        replay.requests.retain(|r| r["request"] != entry["request"]);
        replay.requests.push(entry);
    }
}

/// The fork comparison GitHub would answer for `url`, from the commit graph of
/// the recorded upstream comparison as the scenario last edited it: the rows
/// the head reaches and the fork base does not. A fork base outside those rows
/// is taken to reach none of them; [`explicit_fork_comparison`] answers others.
fn fork_comparison(replay: &Replay, url: &str) -> Option<Value> {
    let (base, head) = url
        .strip_prefix(&format!("{API}repos/{REPO}/compare/"))?
        .strip_suffix("?per_page=100&page=1")?
        .split_once("...")?;
    if !oid(base)
        || !oid(head)
        || replay
            .requests
            .iter()
            .any(|e| e["request"]["get"] == url && e["explicit"] == true)
    {
        return None;
    }
    let upstream = &replay.requests.iter().find(|e| {
        e["request"]["get"]
            .as_str()
            .is_some_and(|s| s.contains("repos/composefs/composefs-rs/compare/main..."))
    })?["answer"]["body"];
    let rows = upstream["commits"].as_array()?;
    let reach = |from: &str| {
        let mut seen = BTreeSet::new();
        let mut pending = vec![from.to_owned()];
        while let Some(sha) = pending.pop() {
            if let Some(row) = rows.iter().find(|c| c["sha"] == sha.as_str())
                && seen.insert(sha)
            {
                pending.extend(
                    row["parents"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|p| p["sha"].as_str().unwrap().to_owned()),
                );
            }
        }
        seen
    };
    let (ours, theirs) = (reach(head), reach(base));
    let own: Vec<_> = rows
        .iter()
        .filter(|c| {
            let sha = c["sha"].as_str().unwrap();
            ours.contains(sha) && !theirs.contains(sha)
        })
        .cloned()
        .collect();
    let mut compare = upstream.clone();
    compare["base_commit"] = json!({"sha": base});
    if !theirs.is_empty() {
        compare["merge_base_commit"] = json!({"sha": base});
    }
    compare["behind_by"] = json!(0);
    compare["ahead_by"] = json!(own.len());
    compare["total_commits"] = json!(own.len());
    compare["commits"] = json!(own);
    Some(compare)
}

/// A fork comparison the upstream rows cannot model, such as one at a fork
/// base off the head's history: `own` are the rows the head adds, on `parent`.
fn explicit_fork_comparison(replay: &mut Replay, base: &str, parent: &str, own: usize) {
    let mut compare = body(replay, "/compare/").clone();
    let rows = compare["commits"].as_array_mut().unwrap();
    rows.drain(..rows.len() - own);
    compare["base_commit"] = json!({"sha": base});
    compare["merge_base_commit"] = json!({"sha": parent});
    compare["behind_by"] = json!(1);
    compare["ahead_by"] = json!(own);
    compare["total_commits"] = json!(own);
    let url = format!("{API}repos/{REPO}/compare/{base}...{HEAD}?per_page=100&page=1");
    replay
        .requests
        .retain(|entry| entry["request"]["get"] != url);
    replay
        .requests
        .push(json!({"explicit": true, "request":{"get":url},
        "answer":{"status":200,"body":compare}}));
}

/// Record the fork comparison at the PR's base for clients that replay the
/// recording directly; the scenario forges answer it from the live graph.
fn record_fork_comparison(replay: &mut Replay) {
    let base = pull(replay)["base"]["sha"].as_str().unwrap().to_owned();
    let url = format!("{API}repos/{REPO}/compare/{base}...{HEAD}?per_page=100&page=1");
    let compare = fork_comparison(replay, &url).unwrap();
    replay
        .requests
        .retain(|entry| entry["request"]["get"] != url);
    replay
        .requests
        .push(json!({"request":{"get":url},"answer":{"status":200,"body":compare}}));
}

fn scenario() -> Replay {
    let mut replay = Replay::from_json(&serde_json::from_str(FIXTURE).unwrap()).unwrap();
    // Promotion metadata is a scenario fact, not part of the older recording.
    let metadata = body(&mut replay, &format!("repos/{REPO}"));
    metadata["topics"] = json!(["bot-midstream"]);
    metadata["custom_properties"] = json!({"origin":"fork"});
    // Keep one observed bot-fork PR; readiness and command are scenario edits.
    let selected = body(&mut replay, "pulls?state=open")
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["number"] == 34)
        .unwrap()
        .clone();
    *body(&mut replay, "pulls?state=open") = json!([selected]);
    pull(&mut replay)["draft"] = json!(false);
    pull(&mut replay)["labels"] = json!([]);
    *comments(&mut replay) = json!([{"id": 1, "user": {"login": "cgwalters"}, "created_at": COMMAND, "updated_at": COMMAND, "body": "/promote"}]);
    sync_metadata(&mut replay);
    let gates = Replay::from_json(
        &serde_json::from_str(include_str!(
            "../../../../fixtures/promote/gates-public-2026-11-04.json"
        ))
        .unwrap(),
    )
    .unwrap();
    replay.requests.extend(gates.requests);
    let policy = Replay::from_json(&serde_json::from_str(POLICY_FIXTURE).unwrap()).unwrap();
    replay.requests.extend(policy.requests);
    // Hypothetical fresh base, bot-authored unsigned commit and safe text.
    body(&mut replay, "/compare/")["behind_by"] = json!(0);
    body(&mut replay, "/compare/")["commits"][0]["commit"] =
        json!({"message":"Implement the slice"});
    body(&mut replay, "/compare/")["commits"][0]["author"]["login"] = json!("cgwalters-bot");
    pull(&mut replay)["body"] = json!(SOURCED);
    pull(&mut replay)["title"] = json!("Implement the slice");
    plan_comments(&mut replay, json!([]));
    replay.requests.push(json!({"request":{"get":format!("{API}repos/{REPO}/issues/31")},
        "answer":{"status":200,"body":{"number":31,"repository_url":format!("{API}repos/{REPO}"),"body":"A fork issue."}}}));
    replay.requests.push(json!({"request":{"get":format!("{API}repos/composefs/composefs-rs/issues/9")},
        "answer":{"status":200,"body":{"number":9,"repository_url":format!("{API}repos/composefs/composefs-rs")}}}));
    let selected = pull(&mut replay).clone();
    base_evidence(&mut replay, &selected, BASE_SET, None);
    record_fork_comparison(&mut replay);
    replay
}

/// Shared pass/standalone test scenario: all permission and gate changes are
/// hypothetical edits of the public observations described in the fixture README.
pub(crate) fn awaiting_scenario() -> (Replay, Config) {
    let mut replay = scenario();
    pull(&mut replay)["draft"] = json!(true);
    *comments(&mut replay) = json!([]);
    sync_metadata(&mut replay);
    *reviews(&mut replay) = json!([{"id":1,"user":{"login":"cgwalters"},"state":"APPROVED","commit_id":HEAD,"submitted_at":COMMAND}]);
    timeline(&mut replay, json!([]));
    // The list observation is not a detail endpoint; serve the same scenario
    // pull at the independently re-read detail URL.
    let detail = pull(&mut replay).clone();
    replay.requests.push(json!({"request":{"get":format!("{API}repos/{REPO}/pulls/34")},"answer":{"status":200,"link":null,"body":detail}}));
    let mut config: Value = serde_json::from_str(CONFIG).unwrap();
    config["promote"]["onApproval"] = json!(true);
    let config = Config::parse(&config.to_string()).unwrap();
    discovery(&mut replay, &config, |_| {});
    (replay, config)
}

pub(crate) fn awaiting_pull(replay: &mut Replay) -> &mut Value {
    &mut replay
        .requests
        .iter_mut()
        .find(|e| {
            e["request"]["get"]
                .as_str()
                .is_some_and(|s| s.ends_with("/pulls/34"))
        })
        .unwrap()["answer"]["body"]
}

pub(crate) fn command_awaiting(replay: &mut Replay, at: &str) {
    *comments(replay) = json!([{"id":1,"user":{"login":"cgwalters"},"created_at":at,"updated_at":at,"body":"/promote"}]);
    sync_metadata(replay);
}

pub(crate) fn awaiting_rewritten_receipt(replay: &mut Replay) {
    let (mut forge, config) = publication();
    body(&mut forge.replay, "/compare/")["behind_by"] = json!(1);
    let mut git = FakeRewrite::new(&forge);
    let lines = publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
    assert!(lines[0].starts_with("promoted "), "{lines:?}");
    let writes = forge.writes.take();
    keep_rewritten(&mut forge, &writes);
    *comments(replay) = json!([comments(&mut forge.replay)[1]]);
    sync_metadata(replay);
}

pub(crate) fn cancel_awaiting(replay: &mut Replay) {
    command_awaiting(replay, COMMAND);
    reviews(replay)[0]["state"] = json!("CHANGES_REQUESTED");
    reviews(replay)[0]["submitted_at"] = json!("2026-10-24T00:00:00Z");
}

pub(crate) fn discovery(replay: &mut Replay, config: &Config, edit: impl FnOnce(&mut Value)) {
    struct Answer(Value);
    impl Transport for Answer {
        fn graphql(&self, _: &str, _: Value) -> Result<Value> {
            Ok(self.0.clone())
        }
    }
    let mut answer: Value = serde_json::from_str(include_str!(
        "../../../../fixtures/promote/awaiting-public-2026-11-08.json"
    ))
    .unwrap();
    let p = &mut answer["repository"]["pullRequests"]["nodes"][0];
    p["number"] = json!(34);
    p["headRefOid"] = json!(HEAD);
    p["reviews"]["nodes"][0]["commit"]["oid"] = json!(HEAD);
    edit(&mut answer);
    let answer = Answer(answer);
    let recorder = crate::pass::Recorder::new(&answer);
    awaiting::candidates(&recorder, config, REPO).ok();
    let recorded =
        Replay::from_json(&serde_json::from_str(&recorder.fixture(replay.now).unwrap()).unwrap())
            .unwrap();
    for entry in recorded.requests {
        replay.requests.retain(|r| r["request"] != entry["request"]);
        replay.requests.push(entry);
    }
}

#[test]
fn awaiting_read_gates() {
    type Case = (&'static str, fn(&mut Replay), &'static str);
    for (name, edit, reason) in [
        (
            "behind",
            (|r: &mut Replay| body(r, "/compare/")["behind_by"] = json!(31)) as fn(&mut Replay),
            "needs publication rebase (behind_by=31)",
        ),
        (
            "needs-human",
            |r| awaiting_pull(r)["labels"] = json!([{"name":"needs-human"}]),
            "needs-human",
        ),
        (
            "policy missing",
            |r| {
                entry(r, RECORD)["answer"]["status"] = json!(404);
            },
            "policy missing",
        ),
        ("DCO", |_| {}, "DCO sign-off rewrite required"),
        (
            "bot fork",
            |r| {
                body(r, "/check-runs?")["check_runs"] = json!([]);
                body(r, "/check-runs?")["total_count"] = json!(0);
            },
            "bot-fork staging unverified",
        ),
    ] as [Case; 5]
    {
        let (mut replay, config) = awaiting_scenario();
        edit(&mut replay);
        assert_eq!(
            awaiting::candidates(&replay, &config, REPO).unwrap(),
            [34],
            "{name}"
        );
        let error = awaiting::Awaiting::new(&config)
            .reason(&replay, REPO, 34, replay.now)
            .unwrap_err();
        assert!(format!("{error:#}").contains(reason), "{name}: {error:#}");
    }
    let (mut replay, config) = awaiting_scenario();
    awaiting_ready(&mut replay);
    assert_eq!(
        awaiting::Awaiting::new(&config)
            .reason(&replay, REPO, 34, replay.now)
            .unwrap(),
        "ready to publish"
    );

    // Metadata discovery does not require the legacy map's sign-off identity.
    let mut config = config;
    let promotion = config.promote.as_mut().unwrap();
    body(&mut replay, &format!("repos/{REPO}"))["parent"]["default_branch"] =
        json!(promotion.forks[REPO].base);
    promotion.forks.clear();
    promotion.signoff = None;
    assert_eq!(
        awaiting::Awaiting::new(&config)
            .reason(&replay, REPO, 34, replay.now)
            .unwrap(),
        "ready to publish"
    );
}

pub(crate) fn awaiting_ready(replay: &mut Replay) {
    // Same-network midstream-owned head, no DCO: hypothetical ready candidate.
    body(replay, "/check-runs?")["check_runs"] = json!([]);
    body(replay, "/check-runs?")["total_count"] = json!(0);
    let old = format!("{API}repos/cgwalters-bot/composefs-rs/activity?");
    for e in &mut replay.requests {
        if let Some(url) = e["request"]["get"].as_str().filter(|s| s.starts_with(&old)) {
            e["request"]["get"] =
                json!(url.replace("repos/cgwalters-bot/", "repos/cgwalters-forge/"));
        }
    }
    awaiting_pull(replay)["head"]["repo"]["full_name"] = json!(REPO);
    awaiting_pull(replay)["head"]["repo"]["owner"]["login"] = json!("cgwalters-forge");
    for e in &mut replay.requests {
        if let Some(url) = e["request"]["get"]
            .as_str()
            .filter(|s| s.contains("/compare/") || s.contains("pulls?state=all&head="))
        {
            e["request"]["get"] = json!(url.replace("cgwalters-bot", "cgwalters-forge"));
        }
    }
}

#[test]
fn awaiting_discovery_is_not_permission() {
    let (mut replay, config) = awaiting_scenario();
    for (state, selected) in [
        ("APPROVED", true),
        ("CHANGES_REQUESTED", false),
        ("DISMISSED", false),
        ("COMMENTED", false),
    ] {
        discovery(&mut replay, &config, |data| {
            data["repository"]["pullRequests"]["nodes"][0]["reviews"]["nodes"][0]["state"] =
                json!(state)
        });
        assert_eq!(
            !awaiting::candidates(&replay, &config, REPO)
                .unwrap()
                .is_empty(),
            selected
        );
    }
    discovery(&mut replay, &config, |data| {
        data["repository"]["pullRequests"]["nodes"][0]["reviews"]["nodes"][0]["commit"]["oid"] =
            json!("0".repeat(40))
    });
    assert!(
        awaiting::candidates(&replay, &config, REPO)
            .unwrap()
            .is_empty()
    );
    discovery(&mut replay, &config, |data| {
        data["repository"]["pullRequests"]["pageInfo"]["hasNextPage"] = json!(true)
    });
    assert!(awaiting::candidates(&replay, &config, REPO).is_err());
}

#[test]
fn awaiting_cached_policy_read_failures_remain_failures() {
    let (mut replay, config) = awaiting_scenario();
    entry(&mut replay, RECORD)["answer"]["status"] = json!(502);
    let mut evaluator = awaiting::Awaiting::new(&config);
    for _ in 0..2 {
        let error = evaluator.reason(&replay, REPO, 34, replay.now).unwrap_err();
        assert!(error.is::<ReadFailure>(), "{error:#}");
        assert!(format!("{error:#}").contains("policy unreadable"));
    }
}

/// Evidence newer than the pass clock leaves the PR for the next pass; only
/// disorder within the evidence is a failure of the pass.
#[test]
fn awaiting_evidence_after_the_pass_clock_waits() {
    // Expected: None for the unedited outcome, else held or failed with a reason.
    type Case = (&'static str, fn(&mut Replay), Option<(bool, &'static str)>);
    for (name, edit, expected) in [
        (
            "late comment",
            |r| {
                *comments(r) = json!([{"id":1,"user":{"login":"cgwalters-bot"},"created_at":AFTER_NOW,"updated_at":AFTER_NOW,"body":"Rebased."}]);
                sync_metadata(r);
            },
            None,
        ),
        (
            "late visitor review",
            |r| {
                let review = json!({"id":2,"user":{"login":"visitor"},"state":"COMMENTED","submitted_at":AFTER_NOW});
                reviews(r).as_array_mut().unwrap().push(review);
            },
            None,
        ),
        (
            "late operator review",
            |r| {
                let review = json!({"id":2,"user":{"login":"cgwalters"},"state":"COMMENTED","submitted_at":AFTER_NOW});
                reviews(r).as_array_mut().unwrap().push(review);
            },
            Some((true, "review after the pass clock; next pass decides")),
        ),
        (
            "late push",
            |r| activity(r)[0]["timestamp"] = json!(AFTER_NOW),
            Some((true, "push after the pass clock; next pass decides")),
        ),
        (
            "out-of-order reviews",
            |r| {
                let mut early = reviews(r)[0].clone();
                early["id"] = json!(2);
                early["submitted_at"] = json!(PUSH);
                reviews(r).as_array_mut().unwrap().push(early);
            },
            Some((false, "out-of-order reviews")),
        ),
        (
            "late push behind malformed evidence",
            |r| {
                activity(r)[0]["timestamp"] = json!(AFTER_NOW);
                *comments(r) = json!([{"id":1,"user":{"login":"cgwalters"},"created_at":COMMAND,"updated_at":AFTER_NOW,"body":"/promote"}]);
            },
            Some((false, "incomplete comment edit evidence")),
        ),
    ] as [Case; 6]
    {
        let (mut replay, config) = awaiting_scenario();
        let unedited = awaiting::Awaiting::new(&config)
            .reason(&replay, REPO, 34, replay.now)
            .map_err(|e| format!("{e:#}"));
        edit(&mut replay);
        let result = awaiting::Awaiting::new(&config).reason(&replay, REPO, 34, replay.now);
        match expected {
            None => assert_eq!(result.map_err(|e| format!("{e:#}")), unedited, "{name}"),
            Some((held, reason)) => {
                let error = result.unwrap_err();
                assert_eq!(error.is::<Held>(), held, "{name}: {error:#}");
                assert_eq!(error.is::<ReadFailure>(), !held, "{name}: {error:#}");
                assert!(format!("{error:#}").contains(reason), "{name}: {error:#}");
            }
        }
    }
}

fn plan_comments(replay: &mut Replay, nodes: Value) {
    plan_comments_for(replay, 31, nodes);
}

fn plan_comments_for(replay: &mut Replay, number: u64, nodes: Value) {
    struct Answer(Value);
    impl Transport for Answer {
        fn graphql(&self, _: &str, _: Value) -> Result<Value> {
            Ok(self.0.clone())
        }
    }
    replay
        .requests
        .retain(|e| e["request"]["variables"]["number"] != number);
    let answer = Answer(
        json!({"repository":{"issue":{"comments":{"nodes":nodes,"pageInfo":{"hasNextPage":false,"endCursor":null}}}}}),
    );
    let recorder = crate::pass::Recorder::new(&answer);
    let issue = crate::parse_github_item(
        &format!("{REPO}#{number}"),
        None,
        crate::github::DEFAULT_HOST,
    )
    .unwrap();
    crate::plan::issue_comments(&recorder, &issue).unwrap();
    let recorded =
        Replay::from_json(&serde_json::from_str(&recorder.fixture(replay.now).unwrap()).unwrap())
            .unwrap();
    replay.requests.extend(recorded.requests);
}

#[test]
fn source_body_shapes_and_published_text() {
    for (text, source, hold, published) in [
        (
            format!("Part of https://github.com/{REPO}/issues/31"),
            Some(31),
            Some("empty body without its source line"),
            None,
        ),
        (
            "Summary.\n\nFixes #31".to_owned(),
            Some(31),
            Some("bare #N"),
            None,
        ),
        (
            format!("Summary.\n\nPart of https://github.com/{REPO}/issues/31"),
            Some(31),
            None,
            Some("Summary."),
        ),
        (
            format!("Summary.\n\nFixes https://github.com/{REPO}/issues/31"),
            Some(31),
            None,
            Some("Summary."),
        ),
        // Code and HTML outside the source line's context are approved text.
        (
            format!("Fix the `foo` parser.\n\nPart of https://github.com/{REPO}/issues/31"),
            Some(31),
            None,
            Some("Fix the `foo` parser."),
        ),
        (
            format!("```cargo test``` passes.\n\nPart of https://github.com/{REPO}/issues/31"),
            Some(31),
            None,
            Some("```cargo test``` passes."),
        ),
        (
            format!(
                "Example:\n\n~~~text\nfoo < bar\n~~~\n\nPart of https://github.com/{REPO}/issues/31\n\n<!-- marker -->"
            ),
            Some(31),
            None,
            Some("Example:\n\n~~~text\nfoo < bar\n~~~\n\n<!-- marker -->"),
        ),
        (
            format!("    indented example\n\nPart of https://github.com/{REPO}/issues/31"),
            Some(31),
            None,
            Some("    indented example"),
        ),
        (
            format!("Summary.\n\nPart of {REPO}#31"),
            Some(31),
            Some("inside the midstream"),
            None,
        ),
        (
            "Summary.".to_owned(),
            None,
            Some("cannot tie fork PR"),
            None,
        ),
        (
            format!(
                "Summary.\n\nFixes\nPart of https://github.com/{REPO}/issues/31\ncomposefs/composefs-rs#99"
            ),
            Some(31),
            Some("introduce a closing reference"),
            None,
        ),
        (
            format!(
                "Part of https://github.com/{REPO}/issues/31\nPart of https://github.com/{REPO}/issues/32"
            ),
            None,
            Some("cannot tie fork PR"),
            None,
        ),
        (
            format!(
                "Summary mentions https://github.com/{REPO}/issues/31\nPart of https://github.com/{REPO}/issues/31"
            ),
            Some(31),
            Some("inside the midstream"),
            None,
        ),
    ] {
        let mut replay = scenario();
        pull(&mut replay)["body"] = json!(text);
        let p = pull(&mut replay).clone();
        assert_eq!(
            source_issue(REPO, &p).ok().map(|s| s.number),
            source,
            "{text}"
        );
        let config = Config::parse(CONFIG).unwrap();
        let target = ("composefs/composefs-rs", "main");
        let result = gates(&replay, &config, REPO, &p, target, replay.now);
        if let Some(cause) = hold {
            assert!(
                format!("{:#}", result.err().unwrap()).contains(cause),
                "{text}"
            );
        } else {
            assert!(result.is_ok(), "{text}: {:?}", result.err());
            let actual = promotion_body(&replay, REPO, &p, "composefs/composefs-rs").unwrap();
            assert_eq!(actual, published.unwrap(), "{text}");
            assert!(!actual.contains(REPO));
        }
    }
}

#[test]
fn publication_drops_dispatch_footer_from_ostree_10() {
    const FORK: &str = "cgwalters-forge/ostree";
    const UPSTREAM: &str = "ostreedev/ostree";
    const TITLE: &str = "prepare-root: Fix build with Amazon Linux 2023 headers";
    let body = OSTREE_BODY;
    const RECEIPT: &str = "<!-- agentic-job-applied: 43755780244/0/0d41ee15c4bb76d5 -->";
    let (author, footer) = body.split_once("\n\n<!-- agentic-job-applied: ").unwrap();
    let footer = format!("<!-- agentic-job-applied: {footer}");
    let expected = author.replace(
        "\n\nPart of https://github.com/cgwalters-forge/ostree/issues/8",
        "",
    );
    let publish = |title: &str, body: &str| {
        publication_text(FORK, UPSTREAM, &json!({"title": title, "body": body}))
    };
    assert_eq!(publish(TITLE, body).unwrap(), expected);
    assert_eq!(
        publish(TITLE, &body.replace('\n', "\r\n")).unwrap(),
        expected.replace('\n', "\r\n")
    );

    for (title, body) in [
        ("See cgwalters-forge/tracker#12", body.to_owned()),
        (TITLE, format!("See cgwalters-forge/tracker#12.\n\n{body}")),
        (
            TITLE,
            format!("{author}\n\n<!-- See cgwalters-forge/tracker#12 -->\n\n{footer}"),
        ),
        (TITLE, format!("{body}\nMore author text")),
        (TITLE, body.replace(" · [◷]", " and see [◷]")),
        (TITLE, body.replace(&format!("{RECEIPT}\n\n"), "")),
        (
            TITLE,
            body.replace("applied: 43755780244/", "applied: 43755780245/"),
        ),
        (TITLE, body.replace("0d41ee15c4bb76d5", "0d41ee15c4bb76dx")),
        (
            TITLE,
            body.replace("\"repo_id\":\"1389152030\"", "\"repo_id\":\"1\""),
        ),
        (
            TITLE,
            body.replace(
                "\"version\":1",
                "\"note\":\"cgwalters-forge/tracker#12\",\"version\":1",
            ),
        ),
        (TITLE, format!("{author}\n\n```md\n\n{footer}")),
        (TITLE, format!("{author}\n\n```md\n```\u{a0}\n\n{footer}")),
    ] {
        let err = publish(title, &body).unwrap_err();
        assert!(
            err.to_string()
                .contains("text references cgwalters-forge/tracker"),
            "{err:#}: {body}"
        );
    }
    // Even a full wrapper-shaped suffix in a fence opened after a bare CR
    // must stay intact. Without a source line there is no other edit to hold.
    let example = format!("{expected}\n\n<!-->\r```md\r-->\n\n{footer}");
    assert_eq!(text::strip(FORK, &example, 8).unwrap(), example);
}

#[test]
fn publication_holds_source_metadata_in_code_or_html() {
    for example in [
        format!("```text\nPart of {REPO}#31\n```"),
        format!("~~~text\nPart of {REPO}#31\n~~~"),
        format!("    Part of {REPO}#31"),
        format!("\tPart of {REPO}#31"),
        format!("<pre>\nPart of {REPO}#31\n</pre>"),
        format!("<!--\nPart of {REPO}#31\n-->"),
        format!("<div>\nPart of {REPO}#31\n</div>"),
        format!("`\nPart of {REPO}#31\n`"),
        format!("````\n```\nPart of {REPO}#31\n````"),
        format!("<!-- a\n\nPart of {REPO}#31\n\n-->"),
        format!("Unclosed fence:\n\n```\nPart of {REPO}#31"),
        format!("- ```text\n  example\n\n  Part of {REPO}#31\n  ```"),
        format!("Ex:\n\n    ```\n\nReal:\n\n```\nPart of {REPO}#31\n```"),
        format!("```md\nx\n    ```\nPart of {REPO}#31\n```"),
        format!("- item\n\n  ```\n  code\n```\n\nPart of {REPO}#31"),
        format!("- <pre>\n\n  Part of {REPO}#31\n  </pre>"),
        format!("1. <!--\n\nPart of {REPO}#31\n-->"),
        format!("<code>\n\nPart of {REPO}#31\n\n</code>"),
        format!("<pre>\n\nPart of {REPO}#31\n\n</pre>"),
        format!("See <code>\n\nPart of {REPO}#31\n\n</code>"),
        format!("<details><pre>\n\nPart of {REPO}#31\n\n</pre></details>"),
        format!("x <!-- y\n\nPart of {REPO}#31\n\n-->"),
        // Markup that could fool a scan: a fence after text starting `<`, an
        // end tag in an attribute, a backtick in an attribute.
        format!("<3 love\n```\n\nPart of {REPO}#31\n```\n```"),
        format!("<code>\n<a title=\"</code>\"></a>\n\nPart of {REPO}#31\n\n</code>"),
        format!("<i title='`'><code>`</i>\n\nPart of {REPO}#31"),
        format!("| a |\n|---|\n| b |\nPart of {REPO}#31"),
        format!("[see\nPart of {REPO}#31\n](https://example.com)"),
    ] {
        let mut replay = scenario();
        let example = example.replace(
            &format!("{REPO}#31"),
            &format!("https://github.com/{REPO}/issues/31"),
        );
        let body =
            format!("Example input:\n\n{example}\n\nPart of https://github.com/{REPO}/issues/31");
        pull(&mut replay)["body"] = json!(body);
        let p = pull(&mut replay).clone();
        let config = Config::parse(CONFIG).unwrap();
        for result in [
            gates(
                &replay,
                &config,
                REPO,
                &p,
                ("composefs/composefs-rs", "main"),
                replay.now,
            )
            .map(|_| String::new()),
            promotion_body(&replay, REPO, &p, "composefs/composefs-rs"),
        ] {
            let error = result.unwrap_err();
            assert!(error.is::<Held>(), "{body}: {error:#}");
            assert!(
                error
                    .to_string()
                    .contains("source metadata in code or HTML"),
                "{body}: {error:#}"
            );
        }
        assert_eq!(p["body"], body, "approved example changed");
        assert!(matches!(
            text::repair(REPO, "composefs/composefs-rs", "Example", &body),
            text::Repair::Skip(why) if why.contains("source metadata in code or HTML")
        ));
    }
}

/// The supervisor's `record_decision` note, as it posts one on a midstream
/// draft's conversation: not a receipt of promotion's, and held were it in
/// the description, as its source link is an internal reference.
#[test]
fn a_decision_note_stays_out_of_promotion() {
    const SOURCE: &str = "https://github.com/cgwalters-forge/composefs-rs/issues/4#issuecomment-88";
    let note = format!(
        "<!-- agent-board-decision: 88 -->\nQuoted from `owner`'s comment {SOURCE}, as posted:\n\n```text\n> Keep the old syntax working.\n```"
    );
    let comment = json!({"user": {"login": "worker"}, "body": note});
    let found = handoff::receipt("worker", std::slice::from_ref(&comment)).unwrap();
    assert!(found.is_none());
    let body =
        format!("Accept trailing commas in lists.\n\nPart of https://github.com/{REPO}/issues/4");
    let pull = |body: &str| json!({"title": "parser: Accept trailing commas", "body": body});
    assert!(publication_text(REPO, "composefs/composefs-rs", &pull(&body)).is_ok());
    let appended = format!("{body}\n\n{note}");
    assert!(publication_text(REPO, "composefs/composefs-rs", &pull(&appended)).is_err());
}

#[test]
fn publication_holds_source_metadata_after_bare_cr() {
    let body = format!("<!-->\r```md\r-->\n\nPart of https://github.com/{REPO}/issues/31");
    let pull = json!({"title": "Example", "body": body});
    let error = publication_text(REPO, "composefs/composefs-rs", &pull).unwrap_err();
    assert!(error.is::<Held>(), "{error:#}");
    assert!(
        error
            .to_string()
            .contains("source metadata in code or HTML"),
        "{error:#}"
    );
    assert!(matches!(
        text::repair(REPO, "composefs/composefs-rs", "Example", &body),
        text::Repair::Skip(_)
    ));
}

#[test]
fn publication_and_repair_hold_new_closing_adjacency_without_writes() {
    for keyword in ["Fixes", "closes:", "(RESOLVED", "- Closes"] {
        for target in [
            "composefs/composefs-rs#99",
            "https://github.com/composefs/composefs-rs/issues/99",
        ] {
            for repair in [0, 1, 2] {
                let (mut forge, config) = publication();
                let source = if repair != 0 {
                    "#31".to_owned()
                } else {
                    format!("https://github.com/{REPO}/issues/31")
                };
                let text = format!("Summary.\n\n{keyword}\nPart of {source}\n{target}");
                assert!(!crate::stack::closes(&text, "composefs/composefs-rs", 99));
                forge.fresh["body"] = json!(text);
                if repair != 0 {
                    forge.fresh["draft"] = json!(true);
                }
                *pull(&mut forge.replay) = forge.fresh.clone();
                let lines = match repair {
                    1 => repair_drafts(&forge, &config, 1).unwrap(),
                    2 => super::repair(&forge, &config, Some(1)).unwrap(),
                    _ => apply(&forge, &config, forge.replay.now, 3).unwrap(),
                };
                assert!(
                    lines
                        .iter()
                        .any(|l| l.contains("introduce a closing reference")),
                    "repair={repair}: {text}: {lines:?}"
                );
                assert!(forge.writes.borrow().is_empty(), "{text}");
            }
        }
    }
}

#[test]
fn legacy_draft_repair_is_explicit_scoped_and_revalidated() {
    for case in [
        "preview",
        "apply",
        "ready",
        "other author",
        "other base",
        "ambiguous",
        "changed",
        "wrong writer",
        "oversized cap",
        "already repaired",
        "fence after bare CR",
        "numeric code",
        "numeric fragment",
        "fenced example",
        "HTML example",
        "multiline code",
        "HTML code",
        "HTML pre",
        "inline HTML code",
        "unclosed HTML",
        "unclosed comment",
        "end tag in indented code",
        "escaped end tag",
        "unpaired backticks",
        "fence after text starting <",
        "end tag in attribute",
        "backtick in attribute",
        "code elsewhere",
        "indented code",
        "inline reference",
        "empty body",
        "unknown source",
        "closing adjacency",
        "closing target in example",
    ] {
        let (mut forge, config) = publication();
        let mut p = forge.fresh.clone();
        p["draft"] = json!(true);
        p["body"] = json!("Summary.\n\nFixes #31\nRefs #99");
        match case {
            "ready" => p["draft"] = json!(false),
            "other author" => p["user"]["login"] = json!("visitor"),
            "other base" => p["base"]["repo"]["full_name"] = json!("elsewhere/repo"),
            "ambiguous" => p["body"] = json!("Fixes #31\nPart of #32"),
            "numeric code" => p["body"] = json!("Use `color: #123abc`.\n\nFixes #31"),
            "numeric fragment" => {
                p["body"] = json!("Read https://example.com/page#123\n\nFixes #31")
            }
            "fenced example" => p["body"] = json!("```text\nFixes #31\n```\n\nFixes #31"),
            "fence after bare CR" => p["body"] = json!("<!-->\r```md\r-->\n\nFixes #31"),
            "HTML example" => {
                p["body"] = json!("Summary.\n\n<pre>\nFixes #31\n</pre>\n\nPart of #31")
            }
            "multiline code" => p["body"] = json!("`\nFixes #31\n`\n\nPart of #31"),
            // An element stays open across blank lines until its closing tag.
            "HTML code" => {
                p["body"] = json!("Summary.\n\n<code>\n\nFixes #31\n\n</code>\n\nPart of #31")
            }
            "HTML pre" => {
                p["body"] = json!("Summary.\n\n<pre>\n\nFixes #31\n\n</pre>\n\nPart of #31")
            }
            "inline HTML code" => {
                p["body"] = json!("See <code>\n\nFixes #31\n\n</code>\n\nPart of #31")
            }
            // Ambiguous context anywhere holds the whole repair.
            "unclosed HTML" => p["body"] = json!("Summary.\n\nFixes #31\n\n<details>"),
            "unclosed comment" => p["body"] = json!("Fixes #31\n\nSummary. <!-- note"),
            // An end tag that may be text closes nothing.
            "end tag in indented code" => {
                p["body"] = json!("Summary <code>\n\n    </code>\n\nFixes #31\n\nmore")
            }
            "escaped end tag" => {
                p["body"] = json!("Summary <code>\n\n\\</code>\n\nFixes #31\n\nmore")
            }
            "unpaired backticks" => p["body"] = json!("a ``` <code> `\n\nFixes #31\n\n</code>"),
            "fence after text starting <" => {
                p["body"] = json!("Intro.\n\n<3 love\n```\nFixes #31\n```\n```\n\nPart of #31")
            }
            "end tag in attribute" => {
                p["body"] =
                    json!("<code>\n<a title=\"</code>\"></a>\n\nSee #7\n\n</code>\n\nFixes #31")
            }
            "backtick in attribute" => {
                p["body"] = json!("<i title='`'><code>`</i>\n\nFixes #31\n\nmore")
            }
            "code elsewhere" => {
                p["body"] = json!("Use `foo` with:\n\n```text\nfoo < bar\n```\n\nFixes #31")
            }
            "indented code" => p["body"] = json!("    example command\n\nFixes #31"),
            "inline reference" => p["body"] = json!("This fixes #31 in prose."),
            "empty body" => p["body"] = json!(null),
            "unknown source" => p["body"] = json!("Summary.\n\nFixes #77"),
            "closing adjacency" => {
                p["body"] = json!("Summary.\n\nFixes\nPart of #31\ncomposefs/composefs-rs#99")
            }
            // The same target in an example does not authorize a new one.
            "closing target in example" => {
                p["body"] = json!(
                    "Example:\n\n```text\nFixes composefs/composefs-rs#99\n```\n\nFixes\nRefs #99\ncomposefs/composefs-rs#99\n\nPart of #31"
                )
            }
            "already repaired" => {
                p["body"] = json!(format!(
                    "Summary.\n\nPart of https://github.com/{REPO}/issues/31"
                ))
            }
            _ => {}
        }
        *pull(&mut forge.replay) = p.clone();
        forge.fresh = p;
        if case == "changed" {
            forge.fresh["body"] = json!("Changed by someone else");
        }
        if case == "wrong writer" {
            forge.writer = "visitor".into();
        }
        let cap = match case {
            "preview" => 0,
            "oversized cap" => 11,
            _ => 1,
        };
        let result = repair_drafts(&forge, &config, cap);
        if matches!(case, "changed" | "wrong writer" | "oversized cap") {
            assert!(result.is_err(), "{case}");
        } else {
            let lines = result.unwrap();
            if matches!(case, "preview" | "apply") {
                assert!(
                    lines
                        .iter()
                        .any(|l| l.contains("replace/drop 2 bare reference(s)")),
                    "{case}: {lines:?}"
                );
            }
            if case == "ambiguous" {
                assert!(lines.iter().any(|l| l.contains("cannot tie fork PR")));
            }
            if case == "unknown source" {
                assert!(
                    lines.iter().any(|l| l.starts_with("hold repair")),
                    "{case}: {lines:?}"
                );
            }
            if matches!(case, "closing adjacency" | "closing target in example") {
                assert!(
                    lines
                        .iter()
                        .any(|l| l.contains("introduce a closing reference")),
                    "{case}: {lines:?}"
                );
            }
            if matches!(
                case,
                "numeric code"
                    | "numeric fragment"
                    | "fenced example"
                    | "fence after bare CR"
                    | "HTML example"
                    | "multiline code"
                    | "HTML code"
                    | "HTML pre"
                    | "inline HTML code"
                    | "unclosed HTML"
                    | "unclosed comment"
                    | "end tag in indented code"
                    | "escaped end tag"
                    | "unpaired backticks"
                    | "fence after text starting <"
                    | "end tag in attribute"
                    | "backtick in attribute"
                    | "inline reference"
            ) {
                assert!(
                    lines.iter().any(|l| l.contains("manual repair")),
                    "{case}: {lines:?}"
                );
            }
        }
        let writes = forge.writes.borrow();
        let kept = match case {
            "apply" => Some("Summary."),
            "code elsewhere" => Some("Use `foo` with:\n\n```text\nfoo < bar\n```"),
            "indented code" => Some("    example command"),
            _ => None,
        };
        if let Some(kept) = kept {
            assert_eq!(writes.len(), 1, "{case}");
            assert_eq!(writes[0].0, "PATCH");
            assert_eq!(writes[0].1, format!("{API}repos/{REPO}/pulls/34"));
            assert_eq!(
                writes[0].2,
                json!({"body":format!("{kept}\n\nFixes https://github.com/{REPO}/issues/31")}),
                "{case}"
            );
        } else {
            assert!(writes.is_empty(), "{case}");
        }
    }
}

#[test]
fn repair_caps_and_partial_failure_keep_completed_edit_logs() {
    for (cap, fail) in [(1, false), (2, true)] {
        let (mut forge, config) = publication();
        forge.fresh["draft"] = json!(true);
        forge.fresh["body"] = json!("Summary.\n\nFixes #31");
        *pull(&mut forge.replay) = forge.fresh.clone();
        with_second(&mut forge);
        if fail {
            forge.fail = Some(2);
        }
        let result = repair_drafts(&forge, &config, cap);
        if fail {
            let error = format!("{:#}", result.unwrap_err());
            assert!(error.contains(&format!("repaired {REPO}#34")), "{error}");
            assert!(error.contains("simulated lost response"));
        } else {
            assert!(
                result
                    .unwrap()
                    .iter()
                    .any(|l| l.contains("held by --max-writes"))
            );
        }
        assert_eq!(forge.writes.borrow().len(), cap);
    }
}

#[test]
fn repaired_published_text_reconciles_open_and_merged_handoffs() {
    use crate::pass::{Promotion, key};
    for closes in [false, true] {
        let (mut forge, config) = publication();
        let keyword = if closes { "Fixes" } else { "Part of" };
        forge.fresh["draft"] = json!(true);
        forge.fresh["body"] = json!(format!("Summary.\n\n{keyword} #31"));
        *pull(&mut forge.replay) = forge.fresh.clone();
        repair_drafts(&forge, &config, 1).unwrap();
        let repaired = forge.writes.borrow()[0].2["body"].clone();
        assert_eq!(
            repaired,
            format!("Summary.\n\n{keyword} https://github.com/{REPO}/issues/31")
        );
        forge.fresh["draft"] = json!(false);
        forge.fresh["body"] = repaired;
        *pull(&mut forge.replay) = forge.fresh.clone();
        forge.writes.borrow_mut().clear();
        let lines = apply(&forge, &config, forge.replay.now, 3).unwrap();
        assert!(lines[0].starts_with("promoted "), "{lines:?}");
        let writes = forge.writes.borrow();
        assert_eq!(writes[1].2["body"], "Summary.");
        let (mut replay, config) = handoff_scenario();
        exact(&mut replay, &format!("repos/{REPO}/pulls/34"))["answer"]["body"] =
            forge.fresh.clone();
        body(&mut replay, "/issues/34/comments?")[0]["body"] = writes[2].2["body"].clone();
        body(&mut replay, "/pulls/70")["body"] = writes[1].2["body"].clone();
        for merged in [false, true] {
            if merged {
                let upstream = body(&mut replay, "/pulls/70");
                upstream["state"] = json!("closed");
                upstream["merged"] = json!(true);
                upstream["merged_at"] = json!("2026-10-24T00:00:00Z");
            }
            let facts = crate::pass::Facts {
                issue: crate::parse_github_item(
                    &format!("{REPO}#31"),
                    None,
                    crate::github::DEFAULT_HOST,
                )
                .unwrap(),
                open: true,
                promotion: None,
                created: forge.replay.now,
                updated: None,
                author: None,
                labels: vec![],
                labels_complete: true,
                assignees: None,
                blocked_by: 0,
                pulls: vec![],
                pulls_complete: true,
                parent: None,
                priority: None,
                status: None,
                why: None,
            };
            let at = key(&facts.issue);
            let mut items = BTreeMap::from([(at.clone(), facts)]);
            let notices = handoff::enrich(&replay, &config, &mut items).unwrap();
            assert!(notices.is_empty(), "{notices:?}");
            if merged {
                assert_eq!(items[&at].promotion, closes.then_some(Promotion::Merged));
            } else {
                assert!(matches!(items[&at].promotion, Some(Promotion::Open(_))));
            }
        }
    }
}

#[test]
fn upstream_association_controls_only_the_derived_closing_line() {
    for (link, expected) in [
        ("No association", Ok(PUBLISHED.to_owned())),
        (
            "Upstream: #9",
            Ok(format!("{PUBLISHED}\n\nFixes composefs/composefs-rs#9")),
        ),
        ("Upstream: #1\nUpstream: #2", Err("ambiguous")),
        ("Upstream: other-org/project#9", Err("malformed")),
    ] {
        let mut replay = scenario();
        body(&mut replay, "/issues/31")["body"] = json!(link);
        let p = pull(&mut replay).clone();
        let result = promotion_body(&replay, REPO, &p, "composefs/composefs-rs");
        match expected {
            Ok(expected) => assert_eq!(result.unwrap(), expected),
            Err(cause) => assert!(format!("{:#}", result.unwrap_err()).contains(cause)),
        }
        // Neither the association nor the source line's removal changes the
        // fork PR's approved text.
        assert_eq!(p["body"], SOURCED);
    }
    let mut replay = scenario();
    body(&mut replay, "/issues/31")["body"] = json!("Upstream: #9");
    let p = pull(&mut replay).clone();
    assert!(
        format!(
            "{:#}",
            promotion_body(&replay, REPO, &p, "other/project").unwrap_err()
        )
        .contains("differs from configured target")
    );
}

fn source_evidence(replay: &mut Replay, actor: &str, changed: &str) {
    struct Answer(Value);
    impl Transport for Answer {
        fn graphql(&self, _: &str, _: Value) -> Result<Value> {
            Ok(self.0.clone())
        }
    }
    let text = body(replay, "/issues/31")["body"].clone();
    let answer = Answer(json!({"repository":{"issue":{"number":31,
        "url":format!("https://github.com/{REPO}/issues/31"),"body":text,
        "createdAt":PUSH,"author":{"login":"cgwalters-bot"},
        "lastEditedAt":changed,"editor":{"login":actor}}}}));
    let recorder = crate::pass::Recorder::new(&answer);
    recorder
        .graphql(
            SOURCE_TEXT_QUERY,
            json!({"owner":"cgwalters-forge","name":"composefs-rs","number":31}),
        )
        .unwrap();
    let recorded =
        Replay::from_json(&serde_json::from_str(&recorder.fixture(replay.now).unwrap()).unwrap())
            .unwrap();
    for entry in recorded.requests {
        replay.requests.retain(|r| r["request"] != entry["request"]);
        replay.requests.push(entry);
    }
}

#[test]
fn source_association_requires_trusted_text_before_the_command() {
    for (actor, changed, allowed) in [
        ("cgwalters-bot", PUSH, true),
        ("cgwalters", PUSH, true),
        ("visitor", PUSH, false),
        ("cgwalters", COMMAND, false),
        ("cgwalters-bot", "2026-11-01T00:00:00Z", false),
    ] {
        let (mut forge, config) = publication();
        body(&mut forge.replay, "/issues/31")["body"] = json!("Upstream: #9");
        source_evidence(&mut forge.replay, actor, changed);
        let result = apply(&forge, &config, forge.replay.now, 3);
        if allowed {
            assert!(result.is_ok(), "{result:?}");
            assert_eq!(forge.writes.borrow().len(), 3);
        } else {
            let lines = result.unwrap();
            assert!(
                lines
                    .iter()
                    .any(|line| line.contains("upstream link source")),
                "{actor} {changed}: {lines:?}"
            );
            assert!(forge.writes.borrow().is_empty());
        }
    }
}

#[test]
fn upstream_draft_is_marked_ready_only_at_the_approved_head() {
    use ReadyAnswer::*;
    const RACED: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    for (case, cap, preflight, answer, mutations, draft, reads) in [
        ("created", 5, None, None, 1, false, 2),
        ("cap", 3, None, None, 0, true, 0),
        ("one spare write", 4, None, Some(Moved(RACED)), 0, true, 0),
        ("preflight head moved", 5, Some(RACED), None, 0, true, 1),
        ("read-back 429", 5, None, None, 0, true, 1),
        ("mutation refused", 5, None, Some(Refused), 1, true, 2),
        ("response lost", 5, None, Some(Lost), 1, true, 2),
        (
            "response lost after write",
            5,
            None,
            Some(LostApplied),
            1,
            false,
            2,
        ),
        ("raced mutation", 5, None, Some(Moved(RACED)), 2, true, 2),
    ] {
        let (mut forge, config) = publication();
        let (baseline, _) = publication();
        apply(&baseline, &config, baseline.replay.now, 3).unwrap();
        forge.raced = preflight.map(str::to_owned);
        forge.ready_answer = answer;
        if case == "read-back 429" {
            forge.replay.requests.push(json!({
                "request":{"get":format!("{API}repos/composefs/composefs-rs/pulls/70")},
                "answer":{"status":429,"body":{"message":"secondary rate limit"}}
            }));
        }
        let lines = apply(&forge, &config, forge.replay.now, cap).unwrap();
        assert!(lines[0].starts_with("promoted "), "{case}: {lines:?}");
        let writes = forge.writes.borrow();
        assert_eq!(&writes[..2], &baseline.writes.borrow()[..2], "{case}");
        assert_eq!(writes.len(), 3 + mutations, "{case}: {writes:?}");
        assert!(writes.len() <= cap, "{case}");
        assert!(
            writes[3..]
                .iter()
                .all(|w| w.0 == "GRAPHQL" && w.2 == json!({"id":"PR_70"})),
            "{case}"
        );
        assert_eq!(
            forge.read_back_after_writes.borrow().as_slice(),
            &([3, 4][..reads]),
            "{case}"
        );
        assert_eq!(
            forge.created.borrow().as_ref().unwrap()["draft"],
            draft,
            "{case}"
        );
        if mutations == 2 {
            assert_eq!(
                forge.created.borrow().as_ref().unwrap()["head"]["sha"],
                RACED
            );
        }
    }
}

#[test]
fn publication_with_a_midstream_head_stays_draft() {
    let (mut forge, config) = publication();
    forge.replay.requests.push(json!({
        "request":{"get":format!("{API}repos/{REPO}/pulls/34")},
        "answer":{"status":200,"body":forge.fresh}
    }));
    awaiting_ready(&mut forge.replay);
    forge.fresh = awaiting_pull(&mut forge.replay).clone();
    *pull(&mut forge.replay) = forge.fresh.clone();
    let lines = apply(&forge, &config, forge.replay.now, 5).unwrap();
    assert_eq!(forge.writes.borrow().len(), 3, "{lines:?}");
    let created = forge.created.borrow();
    let pr = created.as_ref().unwrap();
    assert_eq!(pr["head"]["repo"]["full_name"], REPO);
    assert_eq!(pr["draft"], true);
    assert!(forge.read_back_after_writes.borrow().is_empty());
}

fn retain_readiness_receipt(forge: &mut PublishingForge) {
    let writes = forge.writes.take();
    let receipt = &writes
        .iter()
        .rev()
        .find(|w| w.1.ends_with("/issues/comments/99"))
        .unwrap()
        .2["body"];
    let existing = comments(&mut forge.replay).as_array_mut().unwrap();
    existing.retain(|c| c["id"] != 99);
    existing.push(json!({"id":99,"user":{"login":"cgwalters-bot"},"created_at":COMMAND,"updated_at":COMMAND,"body":receipt}));
    sync_metadata(&mut forge.replay);
    *upstream(&mut forge.replay) = json!([forge.created.borrow().clone().unwrap()]);
}

#[test]
fn promote_does_not_retry_readiness_skipped_for_budget() {
    let (mut forge, config) = publication();
    apply(&forge, &config, forge.replay.now, 4).unwrap();
    assert_eq!(forge.writes.borrow().len(), 3);
    assert_eq!(forge.created.borrow().as_ref().unwrap()["draft"], true);
    retain_readiness_receipt(&mut forge);
    forge.replay.requests.push(json!({
        "request":{"get":format!("{API}repos/composefs/composefs-rs/issues/70/timeline?per_page=100&page=1")},
        "answer":{"status":200,"link":null,"body":[]}
    }));
    let lines = apply(&forge, &config, forge.replay.now, 5).unwrap();
    assert!(forge.writes.borrow().is_empty(), "{lines:?}");
    assert!(forge.read_back_after_writes.borrow().is_empty());
    assert_eq!(forge.created.borrow().as_ref().unwrap()["draft"], true);
}

#[test]
fn readiness_reserves_race_recovery_before_spending_its_write() {
    // Walk the request share across the receipt and readiness boundaries.
    // The first share that permits readiness must also let it undo a race.
    let mut skipped_after_publication = false;
    for limit in 20..120 {
        let (mut forge, mut config) = publication();
        request_share(&mut forge.replay, &mut config, limit);
        forge.ready_answer = Some(ReadyAnswer::Moved(
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        ));
        let Ok(lines) = apply(&forge, &config, forge.replay.now, 5) else {
            continue;
        };
        if !lines.iter().any(|line| line.starts_with("promoted ")) {
            continue;
        }
        let writes = forge.writes.borrow().len();
        assert_eq!(
            forge.created.borrow().as_ref().unwrap()["draft"],
            true,
            "{limit}: {lines:?}"
        );
        match writes {
            3 => {
                skipped_after_publication = true;
                assert!(
                    forge.read_back_after_writes.borrow().is_empty(),
                    "{limit}: {lines:?}"
                );
            }
            5 => {
                assert!(skipped_after_publication);
                assert_eq!(*forge.read_back_after_writes.borrow(), [3, 4]);
                return;
            }
            _ => panic!("{limit}: unexpected write count {writes}: {lines:?}"),
        }
    }
    panic!("no request share admitted readiness");
}

#[test]
fn existing_upstream_drafts_are_not_marked_ready() {
    for (receipt, changed, cap, expected_writes) in [
        (false, false, 5, 3),
        (true, false, 5, 0),
        (true, true, 1, 1),
        (true, true, 5, 1),
    ] {
        let (mut forge, config) = publication();
        apply(&forge, &config, forge.replay.now, 5).unwrap();
        forge.read_back_after_writes.take();
        let writes = forge.writes.take();
        let mut pr = upstream_pr();
        pr["draft"] = json!(true);
        pr["node_id"] = json!("PR_70");
        pr["title"] = if changed {
            json!("older title")
        } else {
            writes[1].2["title"].clone()
        };
        pr["body"] = writes[1].2["body"].clone();
        if receipt {
            comments(&mut forge.replay).as_array_mut().unwrap().push(json!({"id":99,"user":{"login":"cgwalters-bot"},"created_at":COMMAND,"updated_at":COMMAND,"body":writes[2].2["body"]}));
        } else {
            pr["user"]["login"] = json!("another-author");
        }
        *upstream(&mut forge.replay) = json!([pr]);
        sync_metadata(&mut forge.replay);
        *forge.created.borrow_mut() = None;
        let lines = apply(&forge, &config, forge.replay.now, cap).unwrap();
        assert!(
            lines[0].starts_with(if expected_writes == 0 {
                "already promoted "
            } else {
                "promoted "
            }),
            "{lines:?}"
        );
        let writes = forge.writes.borrow();
        assert_eq!(writes.len(), expected_writes, "{lines:?}: {writes:?}");
        assert!(
            writes
                .iter()
                .all(|w| w.0 != "GRAPHQL" && w.2.get("draft").is_none())
        );
        assert!(forge.read_back_after_writes.borrow().is_empty());
    }
}

#[test]
fn confirmed_publication_cannot_retarget_from_a_later_source_edit() {
    let (mut forge, config) = publication();
    body(&mut forge.replay, "/issues/31")["body"] = json!("Upstream: #9");
    source_evidence(&mut forge.replay, "cgwalters-bot", PUSH);
    let first = apply(&forge, &config, forge.replay.now, 3).unwrap();
    assert!(first[0].starts_with("promoted "), "{first:?}");
    let writes = forge.writes.take();
    let mut published = upstream_pr();
    published["title"] = writes[1].2["title"].clone();
    published["body"] = writes[1].2["body"].clone();
    *upstream(&mut forge.replay) = json!([published]);
    comments(&mut forge.replay).as_array_mut().unwrap().push(json!({"id":99,"user":{"login":"cgwalters-bot"},"created_at":COMMAND,"updated_at":COMMAND,"body":writes[2].2["body"]}));
    sync_metadata(&mut forge.replay);
    let second = apply(&forge, &config, forge.replay.now, 3).unwrap();
    assert!(second[0].starts_with("already promoted "), "{second:?}");
    assert!(forge.writes.borrow().is_empty());
    let mut other = entry(&mut forge.replay, "composefs/composefs-rs/issues/9").clone();
    other["request"]["get"] = json!(format!("{API}repos/composefs/composefs-rs/issues/10"));
    other["answer"]["body"]["number"] = json!(10);
    forge.replay.requests.push(other);
    body(&mut forge.replay, "/issues/31")["body"] = json!("Upstream: #10");
    source_evidence(&mut forge.replay, "cgwalters", COMMAND);
    let third = apply(&forge, &config, forge.replay.now, 3).unwrap();
    assert!(
        third
            .iter()
            .any(|line| line.contains("fresh command required")),
        "{third:?}"
    );
    assert!(forge.writes.borrow().is_empty());
}

fn candidate(human: bool) -> String {
    format!(
        "would promote {REPO}#34 -> composefs/composefs-rs (sign-off on 1 of 1 commits) (policy bot-ok); preview only; publication revalidates approval and all gates; no upstream draft or readiness until the operator's latest review approves {HEAD}; stack=none (no plan); dco=required; head={HEAD} command=https://github.com/{REPO}/pull/34#issuecomment-1 at={COMMAND} human-text={human} push={PUSH}; staging verification required for bot-fork head"
    )
}

/// [`candidate`] once the operator's latest review approves the head.
fn approved_candidate() -> String {
    candidate(false).replace(
        &format!("no upstream draft or readiness until the operator's latest review approves {HEAD}"),
        "would try to mark a newly created bot-owned upstream draft ready for review only if two writes remain and it reads back at the approved publication head",
    )
}

fn policy_hold(reason: &str) -> String {
    format!("hold promote {REPO}#34 head={HEAD}: {reason}")
}

fn text_evidence(replay: &mut Replay) -> &mut Value {
    &mut replay
        .requests
        .iter_mut()
        .find(|e| {
            e["request"]["graphql"].as_str().is_some()
                && e["answer"]["data"]["repository"]["pullRequest"]["userContentEdits"].is_object()
        })
        .unwrap()["answer"]["data"]["repository"]["pullRequest"]
}

/// Public endpoint shape, with explicitly hypothetical operator edits/rename.
fn human_scenario() -> Replay {
    let mut replay = scenario();
    set_current(&mut replay, "human-text");
    set_verdict(&mut replay, Some(OLDER), "human-text");
    comments(&mut replay)[0]["body"] = json!("/promote --human-text");
    activity(&mut replay)[0]["actor"] = json!({"login":"cgwalters"});
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../fixtures/promote/provenance-public-2026-11-04.json"
    ))
    .unwrap();
    assert_eq!(fixture["query"], provenance::QUERY);
    let mut answer = fixture["answer"].clone();
    let p = &mut answer["repository"]["pullRequest"];
    p["number"] = json!(34);
    p["url"] = json!(format!("https://github.com/{REPO}/pull/34"));
    p["headRefOid"] = json!(HEAD);
    p["title"] = pull(&mut replay)["title"].clone();
    p["body"] = pull(&mut replay)["body"].clone();
    p["lastEditedAt"] = json!(PUSH);
    p["editor"] = json!({"login":"cgwalters"});
    p["userContentEdits"] = json!({"totalCount":1,"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[{"editedAt":PUSH,"deletedAt":null,"editor":{"login":"cgwalters"}}]});
    p["timelineItems"] = json!({"totalCount":14,"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[{"id":"rename-1","createdAt":PUSH,"previousTitle":"Bot title","currentTitle":p["title"],"actor":{"login":"cgwalters"}}]});
    struct Answer(Value);
    impl Transport for Answer {
        fn graphql(&self, _: &str, _: Value) -> Result<Value> {
            Ok(self.0.clone())
        }
    }
    let answer = Answer(answer);
    let recorder = crate::pass::Recorder::new(&answer);
    recorder
        .graphql(
            provenance::QUERY,
            json!({"owner":"cgwalters-forge","name":"composefs-rs","number":34}),
        )
        .unwrap();
    replay.requests.extend(
        Replay::from_json(&serde_json::from_str(&recorder.fixture(replay.now).unwrap()).unwrap())
            .unwrap()
            .requests,
    );
    replay
}

pub(crate) fn awaiting_human_scenario() -> (Replay, Config) {
    let mut replay = human_scenario();
    let detail = pull(&mut replay).clone();
    replay.requests.push(json!({"request":{"get":format!("{API}repos/{REPO}/pulls/34")},"answer":{"status":200,"link":null,"body":detail}}));
    let config = Config::parse(CONFIG).unwrap();
    discovery(&mut replay, &config, |d| {
        d["repository"]["pullRequests"]["nodes"][0]["comments"]["nodes"] =
            json!([{"author":{"login":"cgwalters"},"body":"/promote --human-text"}])
    });
    (replay, config)
}

#[test]
fn awaiting_invalid_plan_is_a_semantic_hold() {
    let (mut replay, cfg) = awaiting_scenario();
    plan_comments(
        &mut replay,
        json!([{
            "url":format!("https://github.com/{REPO}/issues/31#issuecomment-99"),
            "author":{"login":"cgwalters"},"createdAt":COMMAND,"lastEditedAt":null,"editor":null,
            "body":"```agent-board-plan\n{}\n```"
        }]),
    );
    let error = awaiting::Awaiting::new(&cfg)
        .reason(&replay, REPO, 34, replay.now)
        .unwrap_err();
    assert!(error.is::<Held>(), "{error:#}");
}

fn human_candidate() -> String {
    candidate(true).replace("policy bot-ok", "policy human-text; provenance verified")
}

#[test]
fn human_text_provenance() {
    type Case = (&'static str, fn(&mut Replay), &'static str);
    let cases: &[Case] = &[
        ("valid", |_| {}, ""),
        (
            "marker",
            |r| comments(r)[0]["body"] = json!("/promote"),
            "selected command lacks --human-text",
        ),
        (
            "pusher",
            |r| activity(r)[0]["actor"]["login"] = json!("cgwalters-bot"),
            "current-head pusher is not the operator or is missing",
        ),
        (
            "missing pusher",
            |r| activity(r)[0]["actor"] = Value::Null,
            "current-head pusher is not the operator or is missing",
        ),
        (
            "body editor",
            |r| text_evidence(r)["editor"]["login"] = json!("cgwalters-bot"),
            "last body editor is not the operator or is missing",
        ),
        (
            "history editor",
            |r| {
                text_evidence(r)["userContentEdits"]["nodes"][0]["editor"]["login"] =
                    json!("visitor")
            },
            "last body editor is not the operator or is missing",
        ),
        (
            "missing editor",
            |r| text_evidence(r)["editor"] = Value::Null,
            "last body editor is not the operator or is missing",
        ),
        (
            "missing history editor",
            |r| text_evidence(r)["userContentEdits"]["nodes"][0]["editor"] = Value::Null,
            "deleted, ambiguous or unverifiable body edit history",
        ),
        (
            "deleted edit",
            |r| text_evidence(r)["userContentEdits"]["nodes"][0]["deletedAt"] = json!(COMMAND),
            "deleted, ambiguous or unverifiable body edit history",
        ),
        (
            "title renamer",
            |r| text_evidence(r)["timelineItems"]["nodes"][0]["actor"]["login"] = json!("visitor"),
            "last title renamer is not the operator or is missing",
        ),
        (
            "missing renamer",
            |r| text_evidence(r)["timelineItems"]["nodes"][0]["actor"] = Value::Null,
            "last title renamer is not the operator or is missing",
        ),
        (
            "later body",
            |r| {
                let p = text_evidence(r);
                p["lastEditedAt"] = json!(COMMAND);
                p["userContentEdits"]["nodes"][0]["editedAt"] = json!(COMMAND);
            },
            "body edit does not predate command; fresh command required",
        ),
        (
            "later title",
            |r| {
                text_evidence(r)["timelineItems"]["nodes"][0]["createdAt"] =
                    json!("2026-10-24T00:00:00Z")
            },
            "title rename does not predate command; fresh command required",
        ),
        (
            "missing edits",
            |r| text_evidence(r)["userContentEdits"] = Value::Null,
            "missing body edit history",
        ),
        (
            "no edit",
            |r| {
                let e = &mut text_evidence(r)["userContentEdits"];
                e["nodes"] = json!([]);
                e["totalCount"] = json!(0);
            },
            "missing body edit proof",
        ),
        (
            "truncated edits",
            |r| text_evidence(r)["userContentEdits"]["pageInfo"]["hasNextPage"] = json!(true),
            "incomplete body edit history",
        ),
        (
            "full edit page",
            |r| {
                let row = text_evidence(r)["userContentEdits"]["nodes"][0].clone();
                text_evidence(r)["userContentEdits"]["nodes"] = json!(vec![row; PAGE_SIZE]);
            },
            "incomplete body edit history",
        ),
        (
            "ambiguous edits",
            |r| {
                let row = text_evidence(r)["userContentEdits"]["nodes"][0].clone();
                let e = &mut text_evidence(r)["userContentEdits"];
                e["nodes"] = json!([row, row]);
                e["totalCount"] = json!(2);
            },
            "deleted, ambiguous or unverifiable body edit history",
        ),
        (
            "edit count",
            |r| text_evidence(r)["userContentEdits"]["totalCount"] = json!(2),
            "incomplete body edit history",
        ),
        (
            "missing timeline",
            |r| text_evidence(r)["timelineItems"] = Value::Null,
            "missing title rename timeline",
        ),
        (
            "no rename",
            |r| text_evidence(r)["timelineItems"]["nodes"] = json!([]),
            "missing title rename proof",
        ),
        (
            "truncated timeline",
            |r| text_evidence(r)["timelineItems"]["pageInfo"]["hasNextPage"] = json!(true),
            "incomplete title rename timeline",
        ),
        (
            "full timeline",
            |r| {
                let row = text_evidence(r)["timelineItems"]["nodes"][0].clone();
                text_evidence(r)["timelineItems"]["nodes"] = json!(vec![row; PAGE_SIZE]);
            },
            "incomplete title rename timeline",
        ),
        (
            "ambiguous renames",
            |r| {
                let row = text_evidence(r)["timelineItems"]["nodes"][0].clone();
                text_evidence(r)["timelineItems"]["nodes"] = json!([row, row]);
            },
            "ambiguous title rename timeline",
        ),
        (
            "attribution",
            |r| {
                pull(r)["body"] = json!(format!(
                    "{SOURCED}\nGenerated-by: https://github.com/cgwalters/#llms"
                ))
            },
            "body still has Generated-by attribution",
        ),
        (
            "head disagreement",
            |r| text_evidence(r)["headRefOid"] = json!("a".repeat(40)),
            "REST/GraphQL PR/head/text disagreement",
        ),
        (
            "title disagreement",
            |r| text_evidence(r)["title"] = json!("Different"),
            "REST/GraphQL PR/head/text disagreement",
        ),
        (
            "body disagreement",
            |r| text_evidence(r)["body"] = json!("Different"),
            "REST/GraphQL PR/head/text disagreement",
        ),
        (
            "rename disagreement",
            |r| text_evidence(r)["timelineItems"]["nodes"][0]["currentTitle"] = json!("Different"),
            "title rename/current title disagreement",
        ),
        (
            "edit disagreement",
            |r| text_evidence(r)["lastEditedAt"] = Value::Null,
            "missing evidence time",
        ),
    ];
    let config = Config::parse(CONFIG).unwrap();
    for (name, edit, why) in cases {
        let mut replay = human_scenario();
        edit(&mut replay);
        let (lines, forge) = run(replay, &config);
        let expected = if why.is_empty() {
            human_candidate()
        } else {
            policy_hold(&format!("needs-text: {why}"))
        };
        assert_eq!(lines.unwrap(), [expected, REMAINING.into()], "{name}");
        assert_eq!(forge.writes.get(), 0, "{name}");
    }
}

fn exact<'a>(replay: &'a mut Replay, path: &str) -> &'a mut Value {
    let url = format!("{API}{path}");
    replay
        .requests
        .iter_mut()
        .find(|e| e["request"]["get"] == url)
        .unwrap()
}

/// The record as served now (None) or at a commit of its history.
fn record_path(at: Option<&str>) -> String {
    at.map_or(RECORD.into(), |sha| format!("{RECORD}?ref={sha}"))
}

fn edit_record(replay: &mut Replay, at: Option<&str>, edit: impl Fn(String) -> String) {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let file = &mut exact(replay, &record_path(at))["answer"]["body"];
    let text = String::from_utf8(
        STANDARD
            .decode(file["content"].as_str().unwrap().replace('\n', ""))
            .unwrap(),
    )
    .unwrap();
    let text = edit(text);
    file["size"] = json!(text.len());
    file["content"] = json!(STANDARD.encode(text));
}

fn set_verdict(replay: &mut Replay, at: Option<&str>, verdict: &'static str) {
    edit_record(replay, at, |t| {
        t.replacen("verdict: bot-ok", &format!("verdict: {verdict}"), 1)
    });
}

/// The newest version is the record served now; both change together.
fn set_current(replay: &mut Replay, verdict: &'static str) {
    set_verdict(replay, None, verdict);
    set_verdict(replay, Some(NEWER), verdict);
}

/// Scenario: the older version was stricter, so the newer one loosened it.
fn loosen(replay: &mut Replay) {
    set_verdict(replay, Some(OLDER), "human-only");
}

/// Scenario: NEWER authored by the operator, committed by `committer`.
fn operator_commit(replay: &mut Replay, verified: bool, committer: &str) {
    let commit = &mut exact(replay, &format!("{TRACKER}/commits/{NEWER}"))["answer"]["body"];
    commit["author"]["login"] = json!("cgwalters");
    commit["committer"]["login"] = json!(committer);
    commit["commit"]["verification"]["verified"] = json!(verified);
}

/// Scenario reads for a merged policy-repository PR whose head the operator
/// approved, merged as NEWER with `tree` (the approved head's tree is 'd's).
fn approved_pull(replay: &mut Replay, tree: char, review: &str) {
    let head = "c".repeat(40);
    let answer = |path: String, body: Value| json!({"request":{"get":format!("{API}{path}")},"answer":{"status":200,"link":null,"body":body}});
    *exact(
        replay,
        &format!("{TRACKER}/commits/{NEWER}/pulls?per_page=100&page=1"),
    )["answer"]["body"]
        .as_array_mut()
        .unwrap() = vec![
        json!({"number":7,"merged_at":COMMAND,"merge_commit_sha":NEWER,"base":{"ref":"main","repo":{"full_name":"cgwalters-forge/tracker"}},"head":{"sha":head}}),
    ];
    replay.requests.extend([
        answer(
            format!("{TRACKER}/pulls/7/reviews?per_page=100&page=1"),
            json!([
                {"user":{"login":"cgwalters"},"state":"APPROVED","commit_id":head},
                {"user":{"login":"cgwalters"},"state":review,"commit_id":head}
            ]),
        ),
        answer(
            format!("{TRACKER}/git/commits/{head}"),
            json!({"tree":{"sha":"d".repeat(40)}}),
        ),
        answer(
            format!("{TRACKER}/git/commits/{NEWER}"),
            json!({"tree":{"sha":tree.to_string().repeat(40)}}),
        ),
    ]);
}

/// The fixture's tree row for `tree`'s only entry: the record in the
/// invented leaf trees '2's (NEWER) and '4's (OLDER), a parent in the others.
fn tree_row<'a>(replay: &'a mut Replay, tree: &str) -> &'a mut Value {
    &mut exact(replay, &format!("{TRACKER}/git/trees/{tree}"))["answer"]["body"]["tree"][0]
}

/// Scenario: the record is a symlink in the leaf tree of '2's or '4's; the
/// contents API still serves its target's text as a file at the link's path.
fn symlink_at(replay: &mut Replay, leaf: char) {
    tree_row(replay, &leaf.to_string().repeat(40))["mode"] = json!("120000");
}

fn root_listing(replay: &mut Replay) -> &mut Vec<Value> {
    exact(replay, "repos/composefs/composefs-rs/contents")["answer"]["body"]
        .as_array_mut()
        .unwrap()
}

/// Two candidates for one upstream share one policy evaluation, pass or hold.
#[test]
fn policy_is_read_once_per_upstream() {
    let config = Config::parse(CONFIG).unwrap();
    for kind in ["bot-ok", "missing", "human-text"] {
        let missing = kind == "missing";
        let human = kind == "human-text";
        let mut replay = if human { human_scenario() } else { scenario() };
        // Scenario: #35 is a copy of #34 with its own comments and reviews.
        let mut second = pull(&mut replay).clone();
        second["number"] = json!(35);
        base_evidence(&mut replay, &second, BASE_SET, None);
        body(&mut replay, "pulls?state=open")
            .as_array_mut()
            .unwrap()
            .push(second);
        for needle in ["/issues/34/comments?", "/pulls/34/reviews?"] {
            let mut copy = entry(&mut replay, needle).clone();
            let url = copy["request"]["get"]
                .as_str()
                .unwrap()
                .replace("/34/", "/35/");
            copy["request"]["get"] = json!(url);
            replay.requests.push(copy);
        }
        let mut metadata = replay
            .requests
            .iter()
            .find(|e| e["request"]["variables"]["number"] == 34)
            .unwrap()
            .clone();
        metadata["request"]["variables"]["number"] = json!(35);
        let nodes =
            &mut metadata["answer"]["data"]["repository"]["pullRequest"]["comments"]["nodes"];
        nodes[0]["url"] = json!(format!("https://github.com/{REPO}/pull/35#issuecomment-1"));
        replay.requests.push(metadata);
        if human {
            // One upstream policy, but #35's last body editor is not operator.
            let mut evidence = replay
                .requests
                .iter()
                .find(|e| {
                    e["answer"]["data"]["repository"]["pullRequest"]["userContentEdits"].is_object()
                })
                .unwrap()
                .clone();
            evidence["request"]["variables"]["number"] = json!(35);
            let p = &mut evidence["answer"]["data"]["repository"]["pullRequest"];
            p["number"] = json!(35);
            p["url"] = json!(format!("https://github.com/{REPO}/pull/35"));
            p["editor"] = json!({"login":"visitor"});
            replay.requests.push(evidence);
        }
        if missing {
            exact(&mut replay, RECORD)["answer"] = json!({"status":404,"link":null,"body":null});
        }
        let (lines, forge) = run(replay, &config);
        let first = if missing {
            policy_hold(
                "policy missing: no record at cgwalters-forge/tracker:upstream-policy/composefs/composefs-rs.md",
            )
        } else if human {
            human_candidate()
        } else {
            candidate(false)
        };
        let second = if human {
            policy_hold("needs-text: last body editor is not the operator or is missing")
                .replace("#34", "#35")
        } else {
            first.replace("#34", "#35").replace("pull/34#", "pull/35#")
        };
        assert_eq!(lines.unwrap(), [first, second, REMAINING.into()]);
        let url = format!("{API}{RECORD}");
        assert_eq!(
            forge.reads.borrow().iter().filter(|u| **u == url).count(),
            1
        );
    }
}

#[test]
fn policy_gate() {
    type Case = (&'static str, fn(&mut Replay), String);
    let record = "cgwalters-forge/tracker:upstream-policy/composefs/composefs-rs.md";
    let sources = "composefs/composefs-rs:.claude, composefs/composefs-rs:.claude/CLAUDE.md, composefs/composefs-rs:.cursorrules, composefs/composefs-rs:.gemini, composefs/composefs-rs:AGENTS.md, composefs/composefs-rs:GOVERNANCE.md, composefs/composefs-rs:MAINTAINERS.md, composefs/composefs-rs:REVIEW.md, composefs/composefs-rs:SECURITY.md, bootc-dev/infra:common/AGENTS.md, bootc-dev/infra:common/REVIEW.md";
    let cases: Vec<Case> = vec![
        ("recorded bot-ok", |_| {}, candidate(false)),
        (
            "missing",
            |r| exact(r, RECORD)["answer"] = json!({"status":404,"link":null,"body":null}),
            policy_hold(&format!("policy missing: no record at {record}")),
        ),
        (
            "symlink",
            |r| symlink_at(r, '2'),
            policy_hold(&format!(
                "policy invalid: upstream-policy/composefs/composefs-rs.md has mode 120000 at {NEWER}, not a regular file"
            )),
        ),
        (
            // Its target's later edits, a tightening and loosening back
            // included, are outside the record's path history.
            "symlink in an earlier version",
            |r| symlink_at(r, '4'),
            policy_hold(&format!(
                "policy invalid: upstream-policy/composefs/composefs-rs.md has mode 120000 at {OLDER}, not a regular file"
            )),
        ),
        (
            "symlinked parent directory",
            |r| tree_row(r, &"1".repeat(40))["mode"] = json!("120000"),
            policy_hold(&format!(
                "policy history unreadable: upstream-policy/composefs/composefs-rs.md has a parent of mode 120000 at {NEWER}"
            )),
        ),
        (
            "version is not its tree's blob",
            |r| tree_row(r, &"2".repeat(40))["sha"] = json!("f".repeat(40)),
            policy_hold(&format!(
                "policy history unreadable: upstream-policy/composefs/composefs-rs.md at {NEWER} is not its tree's blob"
            )),
        ),
        (
            "directory",
            |r| exact(r, RECORD)["answer"]["body"] = json!([]),
            policy_hold(
                "policy invalid: upstream-policy/composefs/composefs-rs.md is not a regular file",
            ),
        ),
        (
            "unknown key",
            |r| {
                edit_record(r, None, |t| {
                    t.replacen("rebase: any", "rebase: any\nlicense: MIT", 1)
                })
            },
            policy_hold("policy invalid: unknown key \"license\""),
        ),
        (
            "unknown source key",
            |r| {
                edit_record(r, None, |t| {
                    t.replacen(
                        "    path: .claude\n",
                        "    path: .claude\n    ref: main\n",
                        1,
                    )
                })
            },
            policy_hold("policy invalid: unknown source key \"ref\""),
        ),
        (
            "no body",
            |r| edit_record(r, None, |t| t[..t.find("\n---\n").unwrap() + 5].into()),
            policy_hold("policy invalid: no body"),
        ),
        (
            "unknown verdict",
            |r| set_verdict(r, None, "bot-maybe"),
            policy_hold("policy invalid: unknown verdict \"bot-maybe\""),
        ),
        (
            "no front matter",
            |r| edit_record(r, None, |t| t.replacen("---\n", "", 1)),
            policy_hold("policy invalid: no front matter"),
        ),
        (
            "stale source sha",
            |r| {
                let agents = root_listing(r)
                    .iter_mut()
                    .find(|e| e["name"] == "AGENTS.md")
                    .unwrap();
                agents["sha"] = json!("0123456789abcdef0123456789abcdef01234567");
            },
            policy_hold(
                "policy stale: composefs/composefs-rs:AGENTS.md changed (61261301421a -> 0123456789ab)",
            ),
        ),
        (
            // Same id: a symlink's id is its target's name, not its text.
            "source became a symlink",
            |r| {
                root_listing(r)
                    .iter_mut()
                    .find(|e| e["name"] == "AGENTS.md")
                    .unwrap()["type"] = json!("symlink")
            },
            policy_hold(
                "policy stale: composefs/composefs-rs:AGENTS.md is a symlink, not a file or directory",
            ),
        ),
        (
            "source gone",
            |r| {
                *exact(r, "repos/bootc-dev/infra/contents/common")["answer"]["body"]
                    .as_array_mut()
                    .unwrap() = vec![]
            },
            policy_hold(
                "policy stale: bootc-dev/infra:common/AGENTS.md is gone, bootc-dev/infra:common/REVIEW.md is gone",
            ),
        ),
        (
            "unlisted new file",
            |r| {
                root_listing(r).push(json!({"name":"CONTRIBUTING.md","path":"CONTRIBUTING.md","sha":"a".repeat(40),"type":"file"}))
            },
            policy_hold(
                "policy stale: composefs/composefs-rs:CONTRIBUTING.md is not in the record",
            ),
        ),
        (
            "unlisted symlink",
            |r| {
                root_listing(r).push(json!({"name":"copilot-instructions.md","path":"copilot-instructions.md","sha":"a".repeat(40),"type":"symlink"}))
            },
            policy_hold(
                "policy stale: composefs/composefs-rs:copilot-instructions.md is not in the record",
            ),
        ),
        (
            "unlisted AI file in the owner's .github",
            |r| {
                exact(r, "repos/composefs/.github/contents")["answer"] = json!({"status":200,"link":null,"body":[{"name":"docs","path":"docs","sha":"b".repeat(40),"type":"dir"}]});
                r.requests.extend([".github", "doc"].map(|d| json!({"request":{"get":format!("{API}repos/composefs/.github/contents/{d}")},"answer":{"status":404,"link":null,"body":null}})));
                r.requests.push(json!({"request":{"get":format!("{API}repos/composefs/.github/contents/docs")},"answer":{"status":200,"link":null,"body":[{"name":"using-AI.md","path":"docs/using-AI.md","sha":"a".repeat(40),"type":"file"}]}}));
            },
            policy_hold("policy stale: composefs/.github:docs/using-AI.md is not in the record"),
        ),
        (
            "unreadable listing",
            |r| {
                exact(r, "repos/composefs/composefs-rs/contents/.github")["answer"]["status"] =
                    json!(403)
            },
            policy_hold(
                "policy unreadable: listing composefs/composefs-rs:.github: GET repos/composefs/composefs-rs/contents/.github: HTTP 403",
            ),
        ),
        (
            "truncated listing",
            |r| {
                let row = root_listing(r)[0].clone();
                *root_listing(r) = vec![row; 1000];
            },
            policy_hold(
                "policy unreadable: listing composefs/composefs-rs:: listing may be truncated",
            ),
        ),
        (
            "truncated commit list",
            |r| {
                let commits = exact(
                    r,
                    &format!(
                        "{TRACKER}/commits?path=upstream-policy%2Fcomposefs%2Fcomposefs-rs.md&per_page=100&page=1"
                    ),
                );
                let row = commits["answer"]["body"][0].clone();
                commits["answer"]["body"] = json!(vec![row; PAGE_SIZE]);
            },
            policy_hold("policy history unreadable: listing may be truncated"),
        ),
        (
            "loosened by a non-operator",
            loosen,
            policy_hold(&format!("policy loosened by cgwalters-bot at {NEWER}")),
        ),
        (
            "loosened by an unverified operator commit",
            |r| {
                loosen(r);
                operator_commit(r, false, "cgwalters");
            },
            policy_hold(&format!("policy loosened by cgwalters at {NEWER}")),
        ),
        (
            // The bot signs with its own key and sets the operator as author.
            "loosened by a verified commit with an operator author only",
            |r| {
                loosen(r);
                operator_commit(r, true, "cgwalters-bot");
            },
            policy_hold(&format!(
                "policy loosened by cgwalters-bot (author cgwalters) at {NEWER}"
            )),
        ),
        (
            "loosened by a verified operator commit",
            |r| {
                loosen(r);
                operator_commit(r, true, "cgwalters");
            },
            candidate(false),
        ),
        (
            "loosened through an operator-approved PR",
            |r| {
                loosen(r);
                approved_pull(r, 'd', "COMMENTED");
            },
            candidate(false),
        ),
        (
            "loosened through a PR merged with more than approved",
            |r| {
                loosen(r);
                approved_pull(r, 'e', "COMMENTED");
            },
            policy_hold(&format!("policy loosened by cgwalters-bot at {NEWER}")),
        ),
        (
            "loosened through a PR whose approval was withdrawn",
            |r| {
                loosen(r);
                approved_pull(r, 'd', "DISMISSED");
            },
            policy_hold(&format!("policy loosened by cgwalters-bot at {NEWER}")),
        ),
        (
            "human-only",
            |r| set_current(r, "human-only"),
            policy_hold(&format!(
                "policy human-only: the bot may not post there; sources: {sources}"
            )),
        ),
        (
            "human-text",
            |r| set_current(r, "human-text"),
            policy_hold("needs-text: selected command lacks --human-text"),
        ),
        (
            "no-go",
            |r| set_current(r, "no-go"),
            policy_hold(&format!(
                "policy no-go: the bot may not post there; sources: {sources}"
            )),
        ),
        (
            "changed during the read",
            |r| set_verdict(r, None, "no-go"),
            policy_hold("policy history unreadable: the record changed during the read"),
        ),
    ];
    let config = Config::parse(CONFIG).unwrap();
    for (name, edit, expected) in cases {
        let mut replay = scenario();
        edit(&mut replay);
        let (lines, forge) = run(replay, &config);
        assert_eq!(lines.unwrap(), [expected, REMAINING.into()], "{name}");
        // Each policy read happens at most once in a run.
        let reads = forge.reads.borrow();
        let policy: Vec<_> = reads
            .iter()
            .filter(|u| u.contains("/contents") || u.contains("cgwalters-forge/tracker"))
            .collect();
        assert_eq!(
            policy.len(),
            policy.iter().collect::<BTreeSet<_>>().len(),
            "{name}: {policy:?}"
        );
    }
}

fn hold(reason: &str) -> String {
    format!("hold promote {REPO}#34 head={HEAD} command=unverified: {reason}")
}

fn gate_hold(reason: &str) -> String {
    format!(
        "hold promote {REPO}#34 head={HEAD} command=https://github.com/{REPO}/pull/34#issuecomment-1 at={COMMAND} human-text=false push={PUSH}: {reason}"
    )
}

fn upstream(replay: &mut Replay) -> &mut Value {
    body(replay, "composefs/composefs-rs/pulls?state=all")
}

fn upstream_pr() -> Value {
    json!({"number":70,"state":"open","merged_at":null,"base":{"ref":"main","repo":{"full_name":"composefs/composefs-rs"}},"head":{"sha":HEAD,"ref":"dispatch/implement/agent-run-39714560993","repo":{"full_name":"cgwalters-bot/composefs-rs","owner":{"login":"cgwalters-bot"}}}})
}

fn signed_dag(replay: &mut Replay) {
    let c = body(replay, "/compare/");
    let base = c["merge_base_commit"]["sha"].clone();
    let commit = |sha: String, parents: Vec<Value>| json!({"sha":sha,"parents":parents,"author":{"login":"cgwalters-bot"},"commit":{"message":"Implement\n\nSigned-off-by: Preview fixture <preview@example.invalid>"}});
    c["ahead_by"] = json!(3);
    c["total_commits"] = json!(3);
    c["commits"] = json!([
        commit("a".repeat(40), vec![json!({"sha":base})]),
        commit("b".repeat(40), vec![json!({"sha":base})]),
        commit(
            HEAD.into(),
            vec![json!({"sha":"a".repeat(40)}), json!({"sha":"b".repeat(40)})]
        )
    ]);
}

fn plan_node(lower: Option<u64>) -> Value {
    let mut plan = json!({"schema":"agent-board/job-plan/v1","repo":REPO,"item":31,"kind":"implement","runner":"hosted","pool":"openai","brief":"Implement slice"});
    if let Some(lower) = lower {
        plan["stacks_on"] = json!(lower);
    }
    json!({"url":format!("https://github.com/{REPO}/issues/31#issuecomment-2"),"author":{"login":"cgwalters-bot"},"editor":null,"lastEditedAt":null,"createdAt":COMMAND,"body":format!("```agent-board-plan\n{plan}\n```")})
}

fn pr_fix_plan_node() -> Value {
    let plan = json!({"schema":"agent-board/job-plan/v1","repo":REPO,"item":34,"kind":"fix","runner":"hosted","pool":"openai","brief":"Repair the fork PR"});
    json!({"url":format!("https://github.com/{REPO}/issues/31#issuecomment-4"),"author":{"login":"cgwalters-bot"},"editor":null,"lastEditedAt":null,"createdAt":"2026-10-23T00:01:00Z","body":format!("```agent-board-plan\n{plan}\n```")})
}

#[test]
fn stack_plan_selection_ignores_a_later_pr_fix_plan() {
    let config = Config::parse(CONFIG).unwrap();
    let mut mismatch = plan_node(None);
    mismatch["url"] = json!(format!(
        "https://github.com/{REPO}/issues/31#issuecomment-3"
    ));
    mismatch["createdAt"] = json!("2026-10-23T00:00:30Z");
    mismatch["body"] = json!(
        mismatch["body"]
            .as_str()
            .unwrap()
            .replace("\"item\":31", "\"item\":34")
    );
    let mut foreign = pr_fix_plan_node();
    foreign["lastEditedAt"] = foreign["createdAt"].clone();
    foreign["editor"] = json!({"login":"visitor"});
    let mut invalid = pr_fix_plan_node();
    invalid["body"] = json!(
        invalid["body"]
            .as_str()
            .unwrap()
            .replace("\"item\":34", "\"item\":0")
    );
    // A members plan replacing a stacked one must not read as unstacked.
    let mut members = plan_node(None);
    members["url"] = json!(format!(
        "https://github.com/{REPO}/issues/31#issuecomment-5"
    ));
    members["createdAt"] = json!("2026-10-23T00:02:00Z");
    members["body"] = json!(
        members["body"]
            .as_str()
            .unwrap()
            .replace("\"item\":31", "\"item\":31,\"members\":[{\"pull\":35}]")
    );
    for (nodes, expected) in [
        (json!([pr_fix_plan_node()]), candidate(false)),
        (
            json!([plan_node(None), pr_fix_plan_node()]),
            candidate(false).replace("stack=none (no plan)", "stack=none"),
        ),
        (
            json!([plan_node(None), mismatch, pr_fix_plan_node()]),
            gate_hold("accepted plan issue mismatch"),
        ),
    ] {
        let mut replay = scenario();
        plan_comments(&mut replay, nodes);
        assert_eq!(
            run(replay, &config).0.unwrap(),
            [expected, REMAINING.into()]
        );
    }
    for (lower, node, reason) in [
        (None, foreign, "was last edited by visitor"),
        (None, invalid, "newest plan"),
        (Some(30), members, "plan names members"),
    ] {
        let mut replay = scenario();
        plan_comments(&mut replay, json!([plan_node(lower), node]));
        let lines = run(replay, &config).0.unwrap();
        assert!(
            lines[0].starts_with("hold promote") && lines[0].contains(reason),
            "{lines:?}"
        );
    }
}

#[test]
fn plan_absence_is_distinct_from_unreadable_or_invalid_plan() {
    let config = Config::parse(CONFIG).unwrap();
    for case in [
        "no stacks_on",
        "missing edit time",
        "missing editor",
        "foreign edit",
        "invalid plan",
        "missing pageInfo",
    ] {
        let mut replay = scenario();
        let mut node = plan_node(None);
        match case {
            "missing edit time" => {
                node.as_object_mut().unwrap().remove("lastEditedAt");
            }
            "missing editor" => {
                node.as_object_mut().unwrap().remove("editor");
            }
            "foreign edit" => {
                node["lastEditedAt"] = json!(COMMAND);
                node["editor"] = json!({"login":"visitor"});
            }
            "invalid plan" => {
                node["body"] = json!("```agent-board-plan\n{}\n```");
            }
            _ => {}
        }
        plan_comments(&mut replay, json!([node]));
        if case == "missing pageInfo" {
            replay
                .requests
                .iter_mut()
                .find(|e| e["request"]["variables"]["number"] == 31)
                .unwrap()["answer"]["data"]["repository"]["issue"]["comments"]["pageInfo"] =
                Value::Null;
        }
        let lines = run(replay, &config).0.unwrap();
        if case == "no stacks_on" {
            assert_eq!(
                lines,
                [
                    candidate(false).replace("stack=none (no plan)", "stack=none"),
                    REMAINING.into()
                ]
            );
        } else {
            assert!(lines[0].starts_with("hold promote"), "{case}: {lines:?}");
        }
    }
}

#[test]
fn candidate_read_gates() {
    type Case = (&'static str, fn(&mut Replay), String);
    let cases: Vec<Case> = vec![
        ("pass", |_| {}, candidate(false)),
        (
            "already promoted",
            |r| *upstream(r) = json!([upstream_pr()]),
            format!(
                "already promoted {REPO}#34 -> composefs/composefs-rs#70; head={HEAD} command=https://github.com/{REPO}/pull/34#issuecomment-1 at={COMMAND} human-text=false push={PUSH}; staging verification required for bot-fork head"
            ),
        ),
        (
            "already promoted draft",
            |r| {
                let mut p = upstream_pr();
                p["draft"] = json!(true);
                *upstream(r) = json!([p]);
            },
            format!(
                "already promoted {REPO}#34 -> composefs/composefs-rs#70; head={HEAD} command=https://github.com/{REPO}/pull/34#issuecomment-1 at={COMMAND} human-text=false push={PUSH}; staging verification required for bot-fork head"
            ),
        ),
        (
            "already promoted approved draft",
            |r| {
                let mut p = upstream_pr();
                p["draft"] = json!(true);
                *upstream(r) = json!([p]);
                *reviews(r) = json!([{"id":5,"user":{"login":"cgwalters"},"state":"APPROVED","submitted_at":COMMAND,"commit_id":HEAD}]);
            },
            format!(
                "already promoted {REPO}#34 -> composefs/composefs-rs#70; head={HEAD} command=https://github.com/{REPO}/pull/34#issuecomment-1 at={COMMAND} human-text=false push={PUSH}; staging verification required for bot-fork head"
            ),
        ),
        (
            "different head",
            |r| {
                let mut p = upstream_pr();
                p["head"]["sha"] = json!("a".repeat(40));
                *upstream(r) = json!([p]);
            },
            gate_hold("upstream composefs/composefs-rs#70 has a different head"),
        ),
        (
            "closed",
            |r| {
                let mut p = upstream_pr();
                p["state"] = json!("closed");
                *upstream(r) = json!([p]);
            },
            gate_hold("upstream composefs/composefs-rs#70 is closed/merged"),
        ),
        (
            "merged",
            |r| {
                let mut p = upstream_pr();
                p["state"] = json!("closed");
                p["merged_at"] = json!(COMMAND);
                *upstream(r) = json!([p]);
            },
            gate_hold("upstream composefs/composefs-rs#70 is closed/merged"),
        ),
        (
            "truncated upstream",
            |r| *upstream(r) = json!(vec![upstream_pr(); PAGE_SIZE]),
            gate_hold("listing may be truncated"),
        ),
        (
            "behind",
            |r| body(r, "/compare/")["behind_by"] = json!(1),
            candidate(false).replace(
                "dco=required;",
                "dco=required; publication rebase onto main (behind_by=1), held by --apply on conflict;",
            ),
        ),
        (
            "behind, another author",
            |r| {
                body(r, "/compare/")["behind_by"] = json!(1);
                body(r, "/compare/")["commits"][0]["author"]["login"] = json!("visitor");
            },
            gate_hold("promotion refuses another author's commit"),
        ),
        (
            "zero ahead",
            |r| {
                let c = body(r, "/compare/");
                c["ahead_by"] = json!(0);
                c["total_commits"] = json!(0);
                c["commits"] = json!([]);
            },
            gate_hold("already upstream (zero ahead)"),
        ),
        (
            "empty body",
            |r| pull(r)["body"] = json!(""),
            gate_hold("cannot tie fork PR to one issue deterministically: empty body"),
        ),
        (
            "ambiguous issue",
            |r| pull(r)["body"] = json!(format!("Part of {REPO}#31\nPart of {REPO}#32")),
            gate_hold("cannot tie fork PR to one issue deterministically"),
        ),
        (
            "bare title",
            |r| pull(r)["title"] = json!("Implement #31"),
            gate_hold("text has a bare #N reference that changes repository upstream"),
        ),
        (
            "bare body",
            |r| pull(r)["body"] = json!("Part of #31"),
            gate_hold("text has a bare #N reference that changes repository upstream"),
        ),
        (
            "closing title",
            |r| pull(r)["title"] = json!(format!("Fixes {REPO}#31")),
            gate_hold(&format!("text has a closing reference to {REPO}#31")),
        ),
        (
            "embedded closing body",
            |r| pull(r)["body"] = json!(format!("This closes https://github.com/{REPO}/issues/31")),
            gate_hold(&format!("text has a closing reference to {REPO}#31")),
        ),
        // Midstream body shapes (agent-board#1002): only a standalone full-URL
        // `Part of`/`Fixes` line is bookkeeping that publication removes.
        (
            "bare Fixes",
            |r| pull(r)["body"] = json!("Work.\n\nFixes #31"),
            gate_hold("text has a bare #N reference that changes repository upstream"),
        ),
        (
            "URL Fixes",
            |r| pull(r)["body"] = json!(SOURCED.replace("Part of", "Fixes")),
            candidate(false),
        ),
        (
            "upstream link kept",
            |r| pull(r)["body"] = json!(format!("See composefs/composefs-rs#9.\n\n{SOURCED}")),
            candidate(false),
        ),
        (
            "qualified repo#N",
            |r| pull(r)["body"] = json!(format!("Work.\n\nPart of {REPO}#31")),
            gate_hold(&format!(
                "text references {REPO}, inside the midstream, which upstream readers cannot follow"
            )),
        ),
        (
            "source line ending a sentence",
            |r| pull(r)["body"] = json!(format!("{SOURCED}.")),
            candidate(false),
        ),
        (
            "punctuated source line",
            |r| pull(r)["body"] = json!(format!("{SOURCED}!")),
            gate_hold(&format!(
                "source line not recognised; put `Part of https://github.com/{REPO}/issues/31` on a line of its own"
            )),
        ),
        (
            "tracker line",
            |r| {
                pull(r)["body"] = json!(format!("{SOURCED}\nPart of cgwalters-forge/tracker#12"))
            },
            gate_hold(
                "text references cgwalters-forge/tracker, inside the midstream, which upstream readers cannot follow",
            ),
        ),
        (
            "fork link in title",
            |r| pull(r)["title"] = json!(format!("Implement {REPO}#31")),
            gate_hold(&format!(
                "text references {REPO}, inside the midstream, which upstream readers cannot follow"
            )),
        ),
        (
            "no source",
            |r| pull(r)["body"] = json!("Work."),
            gate_hold("cannot tie fork PR to one issue deterministically"),
        ),
        (
            "two source issues",
            |r| {
                pull(r)["body"] = json!(format!(
                    "{SOURCED}\nPart of https://github.com/{REPO}/issues/32"
                ))
            },
            gate_hold("cannot tie fork PR to one issue deterministically"),
        ),
        (
            "duplicate source line",
            |r| {
                pull(r)["body"] = json!(format!(
                    "{SOURCED}\nPart of https://github.com/{REPO}/issues/31"
                ))
            },
            gate_hold(&format!(
                "text has 2 source lines; keep one `Part of https://github.com/{REPO}/issues/31`"
            )),
        ),
        (
            "only the source line",
            |r| pull(r)["body"] = json!(format!("Part of https://github.com/{REPO}/issues/31")),
            gate_hold("empty body without its source line"),
        ),
        (
            // Issues disabled: staged in the tracker, never an invented fork issue.
            "staged tracker source",
            |r| {
                pull(r)["body"] =
                    json!("Work.\n\nPart of https://github.com/cgwalters-forge/tracker/issues/12")
            },
            gate_hold("cannot tie fork PR to one issue deterministically"),
        ),
        (
            "third party",
            |r| body(r, "/compare/")["commits"][0]["author"]["login"] = json!("visitor"),
            gate_hold(&format!(
                "dco=required: missing sign-off on 1 of 1 commits: {HEAD} is by neither bot nor operator"
            )),
        ),
        (
            "merge commit",
            |r| {
                signed_dag(r);
                body(r, "/compare/")["commits"][2]["commit"]["message"] = json!("Unsigned merge");
            },
            gate_hold(&format!(
                "dco=required: missing sign-off on 1 of 3 commits: {HEAD} is a merge commit"
            )),
        ),
        (
            "fully signed merge DAG",
            signed_dag,
            candidate(false).replace("sign-off on 1 of 1", "sign-off on 0 of 3"),
        ),
        (
            "signed",
            |r| {
                body(r, "/compare/")["commits"][0]["commit"]["message"] =
                    json!("Implement\n\nSigned-off-by: Preview fixture <preview@example.invalid>")
            },
            candidate(false).replace("sign-off on 1 of 1", "sign-off on 0 of 1"),
        ),
        (
            "no DCO",
            |r| {
                body(r, "/check-runs?")["check_runs"]
                    .as_array_mut()
                    .unwrap()
                    .last_mut()
                    .unwrap()["name"] = json!("Other check");
            },
            candidate(false)
                .replace("sign-off on 1 of 1 commits", "no DCO")
                .replace("dco=required", "dco=not-required"),
        ),
        (
            "rule DCO",
            |r| {
                body(r, "/check-runs?")["check_runs"]
                    .as_array_mut()
                    .unwrap()
                    .last_mut()
                    .unwrap()["name"] = json!("Other check");
                body(r, "/rules/branches/")[2]["parameters"]["required_status_checks"][0]["context"] =
                    json!("DCO");
            },
            candidate(false),
        ),
    ];
    let config = Config::parse(CONFIG).unwrap();
    for (name, edit, expected) in cases {
        let mut replay = scenario();
        edit(&mut replay);
        let (lines, forge) = run(replay, &config);
        // The policy is read only for a candidate that passed every other gate.
        assert_eq!(
            forge.reads.borrow().iter().any(|u| u.contains(TRACKER)),
            expected.starts_with("would promote"),
            "{name}"
        );
        assert_eq!(lines.unwrap(), [expected, REMAINING.into()], "{name}");
    }
    for needle in [
        "composefs/composefs-rs/pulls?state=all",
        "/compare/",
        "/rules/branches/",
        "/branches/main",
        "/check-runs?",
    ] {
        let mut replay = scenario();
        entry(&mut replay, needle)["answer"]["status"] = json!(403);
        let lines = run(replay, &config).0.unwrap();
        assert!(
            lines[0].starts_with("hold promote") && lines[0].contains("HTTP 403"),
            "{needle}: {lines:?}"
        );
    }
    let mut replay = scenario();
    comments(&mut replay)[0]["body"] = json!("No command");
    sync_metadata(&mut replay);
    let (_, forge) = run(replay, &config);
    assert!(
        !forge
            .reads
            .borrow()
            .iter()
            .any(|s| s.contains("/compare/") || s.contains("state=all"))
    );
}

#[test]
fn accepted_plan_is_the_only_stack_source() {
    let config = Config::parse(CONFIG).unwrap();
    for state in [
        "open fork PR",
        "open upstream PR",
        "closed unmerged",
        "merged",
        "merged different base",
        "merged different head",
    ] {
        let mut replay = scenario();
        plan_comments(
            &mut replay,
            json!([plan_node(Some(30)), pr_fix_plan_node()]),
        );
        let mut parent = pull(&mut replay).clone();
        parent["number"] = json!(33);
        parent["body"] = json!("Part of #30");
        parent["head"]["ref"] = json!("dispatch/parent");
        parent["state"] = json!(if state == "closed unmerged" {
            "closed"
        } else {
            "open"
        });
        replay.requests.push(json!({"request":{"get":format!("{API}repos/{REPO}/pulls?state=all&sort=created&direction=asc&per_page=100&page=1")},"answer":{"status":200,"link":null,"body":[parent]}}));
        let prs = if state.starts_with("merged") || state == "open upstream PR" {
            let mut p = upstream_pr();
            p["head"]["ref"] = json!("dispatch/parent");
            if state.starts_with("merged") {
                p["state"] = json!("closed");
                p["merged_at"] = json!(COMMAND);
            }
            if state == "merged different base" {
                p["base"]["ref"] = json!("release");
            }
            if state == "merged different head" {
                p["head"]["sha"] = json!("a".repeat(40));
            }
            json!([p])
        } else {
            json!([])
        };
        replay.requests.push(json!({"request":{"get":format!("{API}repos/composefs/composefs-rs/pulls?state=all&head=cgwalters-bot%3Adispatch%2Fparent&per_page=100&page=1")},"answer":{"status":200,"link":null,"body":prs}}));
        replay.requests.push(json!({"request":{"get":format!("{API}repos/{REPO}/issues/33/comments?per_page=100&page=1")},"answer":{"status":200,"body":[]}}));
        let lines = run(replay, &config).0.unwrap();
        let expected = match state {
            "merged different base" => gate_hold(
                "stack parent composefs/composefs-rs#70: merged into a different base, not main",
            ),
            "merged different head" => gate_hold(&format!(
                "stack parent composefs/composefs-rs#70: merged head differs from fork parent {REPO}#33"
            )),
            "merged" => candidate(false).replace(
                "stack=none (no plan)",
                &format!("stack={REPO}#33 -> composefs/composefs-rs#70 merged"),
            ),
            "open upstream PR" => {
                gate_hold("stack parent composefs/composefs-rs#70: open upstream PR")
            }
            "closed unmerged" => gate_hold(&format!(
                "stack parent {REPO}#33: closed unmerged; rebase by hand"
            )),
            _ => gate_hold(&format!("stack parent {REPO}#33: open fork PR")),
        };
        assert_eq!(lines, [expected, REMAINING.into()], "{state}");
    }
}

struct Forge {
    replay: Replay,
    reads: RefCell<Vec<String>>,
    writes: Cell<usize>,
}

impl Rest for Forge {
    fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<RestResponse> {
        self.reads.borrow_mut().push(url.into());
        if let Some(body) = fork_comparison(&self.replay, url) {
            return Ok(RestResponse {
                status: 200,
                body,
                etag: None,
                last_modified: None,
                link: None,
            });
        }
        self.replay.get(url, validator)
    }
    fn send(&self, _: &str, _: &str, _: &Value) -> Result<(u16, Value)> {
        self.writes.set(self.writes.get() + 1);
        anyhow::bail!("mutation attempted")
    }
}

impl Transport for Forge {
    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        self.reads.borrow_mut().push(format!("{API}graphql"));
        self.replay.graphql(query, variables)
    }
}

fn run(replay: Replay, config: &Config) -> (Result<Vec<String>>, Forge) {
    let forge = Forge {
        replay,
        reads: RefCell::new(vec![]),
        writes: Cell::new(0),
    };
    let result = preview(&forge, config, forge.replay.now);
    assert_eq!(forge.writes.get(), 0);
    (result, forge)
}

// Publication scenarios edit the same public recording. None is live write or
// staging evidence. The fake records every attempted mutation in order.
struct PublishingForge {
    replay: Replay,
    reads: RefCell<Vec<String>>,
    writes: RefCell<Vec<(String, String, Value)>>,
    fresh: Value,
    moved: bool,
    upstream_rewind_after_writes: Option<usize>,
    legacy_upstream_tip: Rc<Cell<Option<char>>>,
    returned_head: bool,
    fail: Option<usize>,
    writer: String,
    returned_number: bool,
    /// Reviews answered from a point on, as if they changed then.
    late_reviews: Option<(Value, Late)>,
    /// The head repository's `bot/promote/*` branch: absent until a fake
    /// rewrite pushes it, or a scenario plants it.
    promote_ref: Rc<RefCell<Option<String>>>,
    /// The head commit's message on that branch, if not the approved one's.
    pushed_message: Option<String>,
    /// Upstream PRs listed for that branch.
    promoted: RefCell<Vec<Value>>,
    publication_checks: Value,
    checked_heads: RefCell<Vec<String>>,
    /// The upstream PR the last write returned, as a read-back answers it.
    created: RefCell<Option<Value>>,
    /// The head a read-back of the created PR shows, as if a push raced it.
    raced: Option<String>,
    ready_answer: Option<ReadyAnswer>,
    /// Number of writes already sent at each read-back.
    read_back_after_writes: RefCell<Vec<usize>>,
}

#[derive(Clone, Copy, Debug)]
enum ReadyAnswer {
    Refused,
    /// The response is lost and the PR stays a draft.
    Lost,
    /// The response is lost after GitHub marked the PR ready.
    LostApplied,
    /// The branch moved just as the mutation took effect.
    Moved(&'static str),
}

/// When [`PublishingForge::late_reviews`] starts answering.
#[derive(Clone, Copy, Debug)]
enum Late {
    /// Once preparation has read the receipt comments again.
    Preparing,
    /// Once the pending receipt is written.
    Receipt,
}

/// A rewrite whose head is a function of the upstream base alone, so a base
/// advance gives another head on the same branch, as the real replay does.
struct FakeRewrite {
    conflict: bool,
    legacy_tree_mismatch: bool,
    move_upstream_during_legacy_replay: Option<char>,
    legacy_upstream_tip: Rc<Cell<Option<char>>>,
    legacy_checks: usize,
    /// Every compare prepared: a rebuild is one Git run.
    prepared: Vec<Value>,
    /// Whether the outgoing commits after a fork base move change the patch.
    patch_changed: bool,
    /// If set, only simulate patch changes or conflicts on this base.
    patch_failure_base: Option<String>,
    /// Each patch check's base and optional exact replay head.
    rebased: Vec<(String, Option<String>)>,
    pushes: usize,
    pushed: Rc<RefCell<Option<String>>>,
}

impl FakeRewrite {
    fn new(forge: &PublishingForge) -> Self {
        FakeRewrite {
            conflict: false,
            legacy_tree_mismatch: false,
            move_upstream_during_legacy_replay: None,
            legacy_upstream_tip: Rc::clone(&forge.legacy_upstream_tip),
            legacy_checks: 0,
            prepared: vec![],
            patch_changed: false,
            patch_failure_base: None,
            rebased: vec![],
            pushes: 0,
            pushed: Rc::clone(&forge.promote_ref),
        }
    }

    fn head(base: &str) -> String {
        base[..1].repeat(40)
    }
}

impl rewrite::Rewrite for FakeRewrite {
    fn prepare(
        &mut self,
        _: &Config,
        _: &pass::promote::Fork,
        pull: &Value,
        commits: &rewrite::Commits,
        onto: &str,
    ) -> Result<(String, String)> {
        assert_eq!(pull["head"]["sha"], commits.head());
        self.prepared.push(commits.onto(onto));
        ensure!(!self.conflict, "rebase conflict");
        Ok((
            Self::head(onto),
            rewrite::branch(pull["head"]["sha"].as_str().unwrap()),
        ))
    }
    fn verify_replay(
        &mut self,
        _: &Config,
        _: &pass::promote::Fork,
        _: &Value,
        _: &rewrite::Commits,
        _: &str,
        _: &[String],
    ) -> Result<()> {
        self.legacy_checks += 1;
        self.legacy_upstream_tip
            .set(self.move_upstream_during_legacy_replay);
        ensure!(
            !self.legacy_tree_mismatch,
            "does not match the approved replay tree"
        );
        Ok(())
    }

    fn patch_unchanged(
        &mut self,
        _: &Config,
        _: &pass::promote::Fork,
        pull: &Value,
        commits: &rewrite::Commits,
        onto: &str,
        published: Option<&str>,
    ) -> Result<bool> {
        assert_eq!(pull["head"]["sha"], commits.head());
        self.rebased
            .push((onto.into(), published.map(str::to_owned)));
        let failing_base = self.patch_failure_base.as_deref().is_none_or(|b| b == onto);
        ensure!(!(failing_base && self.conflict), "rebase conflict");
        ensure!(
            published.is_none_or(|sha| sha == Self::head(onto)),
            "replay head mismatch"
        );
        Ok(!(failing_base && self.patch_changed))
    }

    fn publish(&mut self, _: &str, _: &str, head: &str, previous: Option<&str>) -> Result<()> {
        self.pushes += 1;
        let mut pushed = self.pushed.borrow_mut();
        if let Some(existing) = pushed.as_deref() {
            ensure!(
                existing == head || Some(existing) == previous,
                "promotion branch already exists at another head"
            );
        }
        *pushed = Some(head.to_owned());
        Ok(())
    }
}

impl Rest for PublishingForge {
    fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<RestResponse> {
        self.reads.borrow_mut().push(url.into());
        let value = if url == format!("{API}user") {
            Some(json!({"login":self.writer}))
        } else if url == format!("{API}repos/composefs/composefs-rs/branches/main")
            && let Some(tip) = self.legacy_upstream_tip.get().or_else(|| {
                self.upstream_rewind_after_writes
                    .filter(|n| self.writes.borrow().len() >= *n)
                    .map(|_| 'a')
            })
        {
            Some(json!({"commit":{"sha":tip.to_string().repeat(40)}}))
        } else if let Some((base, head)) = url
            .strip_prefix(&format!("{API}repos/composefs/composefs-rs/compare/"))
            .and_then(|s| s.strip_suffix("?per_page=100&page=1"))
            .and_then(|s| s.split_once("..."))
            .filter(|(base, head)| oid(base) && oid(head))
            // A test's own recorded comparison answers as recorded.
            .filter(|_| {
                !self
                    .replay
                    .requests
                    .iter()
                    .any(|r| r["request"]["get"] == url)
            })
        {
            let refname = encode(&format!(
                "{}:{}",
                self.fresh["head"]["repo"]["owner"]["login"]
                    .as_str()
                    .unwrap(),
                self.fresh["head"]["ref"].as_str().unwrap()
            ));
            let mut compare = self.replay.get(&format!("{API}repos/composefs/composefs-rs/compare/main...{refname}?per_page=100&page=1"), None)?.body;
            let last = compare["commits"]
                .as_array_mut()
                .unwrap()
                .last_mut()
                .unwrap();
            if self.promote_ref.borrow().as_deref() == Some(head) {
                // A pushed rewrite: the approved commits replayed on `base`.
                last["sha"] = json!(head);
                if let Some(message) = &self.pushed_message {
                    last["commit"]["message"] = json!(message);
                }
                compare["merge_base_commit"]["sha"] = json!(base);
            } else {
                assert_eq!(last["sha"], head);
                let branch = self
                    .replay
                    .get(
                        &format!("{API}repos/composefs/composefs-rs/branches/main"),
                        None,
                    )?
                    .body;
                assert_eq!(branch["commit"]["sha"], base);
            }
            compare["base_commit"]["sha"] = json!(base);
            Some(compare)
        } else if let Some(compare) = fork_comparison(&self.replay, url) {
            Some(compare)
        } else if url == format!("{API}repos/{REPO}/pulls/34") {
            Some(self.fresh.clone())
        } else if let Some((reviews, _)) = self.late_reviews.as_ref().filter(|(_, late)| {
            url.contains("/pulls/34/reviews?")
                && match late {
                    Late::Preparing => {
                        self.reads
                            .borrow()
                            .iter()
                            .filter(|url| url.contains("/issues/34/comments?"))
                            .count()
                            >= 3
                    }
                    Late::Receipt => !self.writes.borrow().is_empty(),
                }
        }) {
            Some(reviews.clone())
        } else if url == format!("{API}repos/composefs/composefs-rs/pulls/70")
            && self.promoted.borrow().is_empty()
            && let Some(mut pr) = self.created.borrow().clone()
        {
            self.read_back_after_writes
                .borrow_mut()
                .push(self.writes.borrow().len());
            if let Ok(recorded) = self.replay.get(url, validator)
                && recorded.status == 429
            {
                return Err(crate::github::RateLimited(format!("GET {url}: HTTP 429")).into());
            }
            if let Some(head) = &self.raced {
                pr["head"]["sha"] = json!(head);
            }
            Some(pr)
        } else if url == format!("{API}repos/composefs/composefs-rs/pulls/70")
            && !self.promoted.borrow().is_empty()
        {
            let mut pr = self.promoted.borrow()[0].clone();
            if pr["head"]["ref"]
                .as_str()
                .is_some_and(|r| r.starts_with("bot/promote/"))
            {
                pr["head"]["sha"] = json!(self.promote_ref.borrow().clone());
            }
            Some(pr)
        } else if url.starts_with(&format!("{API}repos/{REPO}/rules/branches/")) {
            Some(
                json!([{"type":"required_status_checks","parameters":{"required_status_checks":[{"context":"ci","integration_id":42}]}}]),
            )
        } else if url.starts_with(&format!("{API}repos/{REPO}/branches/")) {
            Some(json!({"protected":false}))
        } else if url == format!("{API}repos/{REPO}/pulls/35") {
            let mut replay = Replay {
                now: self.replay.now,
                requests: self.replay.requests.clone(),
            };
            Some(body(&mut replay, "pulls?state=open")[1].clone())
        } else if url.contains("/pulls?state=all&head=cgwalters-bot%3Abot%2Fpromote") {
            let on_branch = |p: &&Value| {
                p["head"]["ref"].as_str().is_some_and(|r| {
                    url.contains(&format!("head={}&", encode(&format!("cgwalters-bot:{r}"))))
                })
            };
            Some(json!(
                self.promoted
                    .borrow()
                    .iter()
                    .filter(on_branch)
                    .collect::<Vec<_>>()
            ))
        } else if url.contains("/git/ref/heads/bot%2Fpromote") {
            let Some(sha) = self.promote_ref.borrow().clone() else {
                return Err(anyhow::Error::from(crate::github::NotFound)
                    .context(format!("GET {url}: GitHub HTTP status 404")));
            };
            Some(json!({"object":{"sha":sha}}))
        } else if url.contains("/git/ref/heads/") {
            Some(
                json!({"object":{"sha":if self.moved { json!("a".repeat(40)) } else { self.fresh["head"]["sha"].clone() }}}),
            )
        } else {
            None
        };
        if let Some(body) = value {
            return Ok(RestResponse {
                status: 200,
                body,
                etag: None,
                last_modified: None,
                link: None,
            });
        }
        self.replay.get(url, validator)
    }

    fn send(&self, method: &str, url: &str, body: &Value) -> Result<(u16, Value)> {
        let mut writes = self.writes.borrow_mut();
        writes.push((method.into(), url.into(), body.clone()));
        if self.fail == Some(writes.len()) {
            anyhow::bail!("simulated lost response");
        }
        if url.contains("/pulls") {
            // An update answers with the PR it edits; a creation with a new one.
            let mut result = self
                .promoted
                .borrow()
                .iter()
                .find(|p| url.ends_with(&format!("/pulls/{}", p["number"])))
                .cloned()
                .or_else(|| {
                    let created = self.created.borrow().clone();
                    created.filter(|p| url.ends_with(&format!("/pulls/{}", p["number"])))
                })
                .unwrap_or_else(upstream_pr);
            result["base"] = json!({"ref":"main","repo":{"full_name":"composefs/composefs-rs"}});
            result["title"] = body["title"].clone();
            result["body"] = body["body"].clone();
            if let Some(head) = body["head"].as_str() {
                result["head"]["ref"] = json!(head.split_once(':').unwrap().1);
                result["head"]["repo"] = self.fresh["head"]["repo"].clone();
                if head.contains(":bot/promote") {
                    result["head"]["sha"] = json!(self.promote_ref.borrow().clone());
                }
            }
            if result["head"]["ref"]
                .as_str()
                .is_some_and(|r| r.starts_with("bot/promote/"))
            {
                result["head"]["sha"] = json!(self.promote_ref.borrow().clone());
            }
            if self.returned_head {
                result["head"]["sha"] = json!("b".repeat(40));
            }
            if self.returned_number {
                result["number"] = json!(71);
            }
            if body["draft"] == true {
                result["draft"] = json!(true);
                result["node_id"] = json!("PR_70");
                result["maintainer_can_modify"] = body["maintainer_can_modify"].clone();
            }
            *self.created.borrow_mut() = Some(result.clone());
            Ok((200, result))
        } else {
            Ok((200, json!({"id":99})))
        }
    }
}

impl Transport for PublishingForge {
    fn graphql_once(
        &self,
        query: &str,
        variables: &mut dyn FnMut() -> Result<Value>,
    ) -> Result<Value> {
        let variables = variables()?;
        self.writes
            .borrow_mut()
            .push(("GRAPHQL".into(), query.into(), variables));
        let mut created = self.created.borrow_mut();
        let pr = created.as_mut().context("mutation without a created PR")?;
        if query.contains("markPullRequestReadyForReview") {
            if !matches!(
                self.ready_answer,
                Some(ReadyAnswer::Refused | ReadyAnswer::Lost)
            ) {
                pr["draft"] = json!(false);
            }
            match self.ready_answer {
                None | Some(ReadyAnswer::Moved(_)) => {
                    if let Some(ReadyAnswer::Moved(head)) = self.ready_answer {
                        pr["head"]["sha"] = json!(head);
                    }
                    Ok(json!({"markPullRequestReadyForReview":{"pullRequest":{"isDraft":false}}}))
                }
                Some(ReadyAnswer::Refused) => anyhow::bail!("simulated ready-for-review refusal"),
                Some(ReadyAnswer::Lost | ReadyAnswer::LostApplied) => {
                    Err(crate::github::test_transport_failure())
                }
            }
        } else if query.contains("convertPullRequestToDraft") {
            pr["draft"] = json!(true);
            Ok(json!({"convertPullRequestToDraft":{"pullRequest":{"isDraft":true}}}))
        } else {
            anyhow::bail!("unexpected one-shot mutation")
        }
    }

    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        self.reads.borrow_mut().push(format!("{API}graphql"));
        if query.contains("object(expression:$head)") {
            let head = variables["head"].as_str().unwrap();
            self.checked_heads.borrow_mut().push(head.to_owned());
            let checks = &self.publication_checks;
            return Ok(json!({"repository":{"object":{"oid":head,"statusCheckRollup":checks}}}));
        }
        if query == awaiting::QUERY {
            let url = format!(
                "{API}repos/{REPO}/pulls?state=open&sort=created&direction=asc&per_page=100&page=1"
            );
            let pulls = self.replay.get(&url, None)?.body;
            let mut nodes = Vec::new();
            for pull in pulls.as_array().unwrap() {
                let number = pull["number"].as_u64().unwrap();
                let evidence = |path: &str| -> Result<Vec<Value>> {
                    Ok(self
                        .replay
                        .get(
                            &format!("{API}repos/{REPO}/{path}?per_page=100&page=1"),
                            None,
                        )?
                        .body
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|row| {
                            json!({
                                "author": {"login":row["user"]["login"]}, "state":row["state"],
                                "commit":{"oid":row["commit_id"]}, "body":row["body"]
                            })
                        })
                        .collect())
                };
                nodes.push(json!({"number":number, "headRefOid":pull["head"]["sha"], "isDraft":pull["draft"],
                    "author":{"login":pull["user"]["login"]},
                    "reviews":{"pageInfo":{"hasPreviousPage":false},"nodes":evidence(&format!("pulls/{number}/reviews"))?},
                    "comments":{"pageInfo":{"hasPreviousPage":false},"nodes":evidence(&format!("issues/{number}/comments"))?}}));
            }
            return Ok(
                json!({"repository":{"pullRequests":{"pageInfo":{"hasNextPage":false},"nodes":nodes}}}),
            );
        }
        self.replay.graphql(query, variables)
    }
}

fn publication() -> (PublishingForge, Config) {
    let mut replay = scenario();
    *reviews(&mut replay) = json!([{"id":5,"user":{"login":"cgwalters"},"state":"APPROVED","submitted_at":COMMAND,"commit_id":HEAD}]);
    body(&mut replay, "/compare/")["commits"][0]["commit"]["message"] =
        json!("Implement\n\nSigned-off-by: Preview fixture <preview@example.invalid>");
    let fresh = pull(&mut replay).clone();
    let forge = PublishingForge {
        replay,
        reads: RefCell::new(vec![]),
        fresh,
        writes: RefCell::new(vec![]),
        moved: false,
        upstream_rewind_after_writes: None,
        legacy_upstream_tip: Rc::new(Cell::new(None)),
        returned_head: false,
        fail: None,
        writer: "cgwalters-bot".into(),
        returned_number: false,
        late_reviews: None,
        promote_ref: Rc::new(RefCell::new(None)),
        pushed_message: None,
        promoted: RefCell::new(vec![]),
        publication_checks: json!({"contexts":{"totalCount":1,"nodes":[{
            "__typename":"CheckRun","databaseId":1,"name":"ci","status":"COMPLETED","conclusion":"SUCCESS",
            "checkSuite":{"app":{"databaseId":42},"workflowRun":{"event":"push","workflow":{"databaseId":7}}}
        }],"pageInfo":{"hasNextPage":false,"endCursor":null}}}),
        checked_heads: RefCell::new(vec![]),
        created: RefCell::new(None),
        raced: None,
        ready_answer: None,
        read_back_after_writes: RefCell::new(vec![]),
    };
    let mut config = Config::parse(CONFIG).unwrap();
    config.promote.as_mut().unwrap().publish = true;
    (forge, config)
}

fn keep_pending(forge: &mut PublishingForge, pending: Value) {
    assert!(publish::pending(pending.as_str().unwrap()).unwrap());
    comments(&mut forge.replay).as_array_mut().unwrap().push(json!({
        "id":99,"user":{"login":"cgwalters-bot"},"created_at":COMMAND,"updated_at":COMMAND,"body":pending
    }));
    sync_metadata(&mut forge.replay);
    forge.fail = None;
}

#[test]
fn metadata_only_preview_and_publication_use_the_parent_default() {
    let (mut forge, mut config) = publication();
    config.promote.as_mut().unwrap().forks.clear();
    config.midstream = Some(pass::midstream::Midstream {
        owner: "cgwalters-forge".into(),
        topic: "bot-midstream".into(),
    });
    let metadata = body(&mut forge.replay, &format!("repos/{REPO}"));
    metadata["parent"]["default_branch"] = json!("main");
    let metadata = metadata.clone();
    forge.replay.requests.push(json!({"request":{"get":format!("{API}orgs/cgwalters-forge/repos?type=public&per_page=100")},
        "answer":{"status":200,"link":null,"body":[metadata]}}));
    assert!(preview(&forge, &config, forge.replay.now).unwrap()[0].starts_with("would promote"));
    assert!(forge.writes.borrow().is_empty());
    assert!(apply(&forge, &config, forge.replay.now, 3).unwrap()[0].starts_with("promoted"));
    assert_eq!(forge.writes.borrow()[1].2["base"], "main");
}

/// agent-board#1504: each commit's message, as it would be published, holds
/// preview and publication alike on a fork-only reference, an internal
/// trailer or a run's fence or marker, naming the commit and line; ordinary
/// trailers, prose and URLs pass.
#[test]
fn commit_messages_hold_fork_only_text() {
    const SIGNOFF: &str = "Signed-off-by: Preview fixture <preview@example.invalid>";
    let trailers = "Co-authored-by: Someone <someone@example.invalid>\nReviewed-by: Other <other@example.invalid>\nAssisted-by: AI\nGenerated-by: https://github.com/cgwalters/#llms";
    for (message, held) in [
        (format!("Implement\n\nWork.\n\n{trailers}\n{SIGNOFF}"), None),
        ("Fix session handback".into(), None),
        ("Fix the handback validator".into(), None),
        // Run wording is ordinary prose; only a run's structure holds.
        (
            "Implement\n\nLeft undone: the second commit.\nThe history remains UNDONE.\nHandback validator passed; see the checkpoint.".into(),
            None,
        ),
        (
            format!(
                "Implement\n\nSee [the guide](https://example.org/guide(v2)#2026), <https://example.org/guide(v2)#2026> or guide=https://example.org/guide#2026.\nAlso https://example.org/a(b#2026) and (https://example.org/a(b#2026)).\n\n{trailers}"
            ),
            None,
        ),
        // Promote's sign-off is added, not counted as a problem.
        (format!("Implement\n\n{trailers}"), None),
        (
            "Implement\n\nPart of https://github.com/cgwalters-forge/tracker/issues/12".into(),
            Some(
                "line 3: text references cgwalters-forge/tracker, inside the midstream, which upstream readers cannot follow",
            ),
        ),
        (
            "Implement\n\nFixes: #236".into(),
            Some("line 3: text has a bare #N reference that changes repository upstream"),
        ),
        (
            format!("Implement\n\nWork.\n\nagent-RUN: https://example.invalid/runs/1\n{SIGNOFF}"),
            Some("line 5: internal trailer `Agent-run:`"),
        ),
        (
            "Implement\n\n```checkpoint\n{\"reason\": \"budget\"}\n```".into(),
            Some("line 3: run note fence `checkpoint`"),
        ),
        (
            "Implement\n\nWork.\n\n  ~~~~ agent-board-plan\n{}\n~~~~".into(),
            Some("line 5: run note fence `agent-board-plan`"),
        ),
        (
            "Implement\n\n```agent-board-recommendation\n{}\n```".into(),
            Some("line 3: run note fence `agent-board-recommendation`"),
        ),
        (
            "Implement\n\nWork. <!-- agentic-job-applied: 1/0/abc -->".into(),
            Some("line 3: run marker `<!-- agentic-job-`"),
        ),
        (
            "Implement\n\n<!-- gh-aw-workflow-id: agentic-job -->".into(),
            Some("line 3: run marker `<!-- gh-aw-`"),
        ),
    ] {
        let (mut forge, config) = publication();
        let compare = body(&mut forge.replay, "/compare/");
        let mut first = compare["commits"][0].clone();
        let mut second = first.clone();
        first["sha"] = json!("a".repeat(40));
        second["parents"] = json!([{"sha":first["sha"]}]);
        second["commit"]["message"] = json!(message);
        compare["commits"] = json!([first, second]);
        compare["ahead_by"] = json!(2);
        compare["total_commits"] = json!(2);
        let preview = preview(&forge, &config, forge.replay.now).unwrap();
        let mut git = FakeRewrite::new(&forge);
        let applied = publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
        let Some(held) = held else {
            assert!(
                preview[0].starts_with("would promote"),
                "{message}: {preview:?}"
            );
            assert!(applied[0].starts_with("promoted"), "{message}: {applied:?}");
            continue;
        };
        let reason = format!(
            ": commit {} (Implement), {held}; fix the message in the fork",
            &HEAD[..7]
        );
        for lines in [&preview, &applied] {
            assert!(
                lines[0].starts_with("hold promote") && lines[0].ends_with(&reason),
                "{message}: {lines:?}"
            );
        }
        assert!(forge.writes.borrow().is_empty(), "{message}");
    }
}

/// A second hypothetical PR on another branch, derived from exactly the
/// same scenario reads, as the next candidate after #34.
fn with_second(forge: &mut PublishingForge) {
    fn second(value: &mut Value) {
        match value {
            Value::String(text) => {
                *text = text
                    .replace("/34", "/35")
                    .replace("agent-run-39714560993", "agent-run-second")
            }
            Value::Array(values) => values.iter_mut().for_each(second),
            Value::Object(values) => {
                if values.get("number") == Some(&json!(34)) {
                    values.insert("number".into(), json!(35));
                }
                values.values_mut().for_each(second);
            }
            _ => {}
        }
    }
    let mut requests = forge.replay.requests.clone();
    requests.iter_mut().for_each(second);
    forge.replay.requests.extend(requests);
    let mut next = forge.fresh.clone();
    second(&mut next);
    body(&mut forge.replay, "pulls?state=open")
        .as_array_mut()
        .unwrap()
        .push(next);
}

fn request_share(replay: &mut Replay, config: &mut Config, limit: usize) {
    config.request_share = Some(50);
    replay
        .requests
        .push(json!({"request":{"get":format!("{API}rate_limit")},
        "answer":{"status":200,"body":{"resources":{
            "core":{"remaining":limit * 2,"reset":1800000000},
            "graphql":{"remaining":limit * 2,"reset":1800000000}
        }}}}));
}

#[test]
fn approved_draft_is_published_without_spending_reads_on_waiting_drafts() {
    let (mut forge, mut config) = publication();
    config.promote.as_mut().unwrap().on_approval = true;
    forge.fresh["draft"] = json!(true);
    *pull(&mut forge.replay) = forge.fresh.clone();
    *comments(&mut forge.replay) = json!([]);
    sync_metadata(&mut forge.replay);
    timeline(&mut forge.replay, json!([]));
    let approved = forge.fresh.clone();
    for number in 1..34 {
        let mut waiting = approved.clone();
        waiting["number"] = json!(number);
        body(&mut forge.replay, "pulls?state=open")
            .as_array_mut()
            .unwrap()
            .push(waiting);
        for path in [
            format!("pulls/{number}/reviews"),
            format!("issues/{number}/comments"),
        ] {
            forge.replay.requests.push(
                json!({"request":{"get":format!("{API}repos/{REPO}/{path}?per_page=100&page=1")},
                "answer":{"status":200,"body":[]}}),
            );
        }
    }
    // Enough for the approved candidate, not 33 candidates' full gates.
    request_share(&mut forge.replay, &mut config, 120);
    let lines = apply(&forge, &config, forge.replay.now, 3).unwrap();
    assert!(lines[0].starts_with("budget: requestShare"), "{lines:?}");
    assert!(
        lines[1].starts_with(&format!("promoted {REPO}#34")),
        "{lines:?}"
    );
    assert_eq!(forge.writes.borrow().len(), 3);
    assert!(forge.reads.borrow().len() < 120);
    for number in 1..34 {
        assert!(
            !forge
                .reads
                .borrow()
                .iter()
                .any(|url| url.contains(&format!("/issues/{number}/"))
                    || url.contains(&format!("/pulls/{number}/")))
        );
    }
}

/// A draft published on the operator's approval, rebuilt onto a moved
/// upstream base when `rewrite`.
fn approved_draft(rewrite: bool) -> (PublishingForge, Config) {
    let (mut forge, mut config) = publication();
    config.promote.as_mut().unwrap().on_approval = true;
    forge.fresh["draft"] = json!(true);
    *pull(&mut forge.replay) = forge.fresh.clone();
    *comments(&mut forge.replay) = json!([]);
    sync_metadata(&mut forge.replay);
    timeline(&mut forge.replay, json!([]));
    if rewrite {
        body(&mut forge.replay, "/compare/")["behind_by"] = json!(1);
    }
    (forge, config)
}

#[test]
fn review_change_before_publication_holds_only_when_it_decides() {
    let approved = json!({"id":5,"user":{"login":"cgwalters"},"state":"APPROVED",
        "submitted_at":COMMAND,"commit_id":HEAD});
    let mut dismissed = approved.clone();
    dismissed["state"] = json!("DISMISSED");
    let mut edited = approved.clone();
    edited["body"] = json!("edited later");
    let other = json!({"id":6,"user":{"login":"someone"},"state":"COMMENTED",
        "submitted_at":COMMAND,"commit_id":HEAD,"body":"unrelated"});
    let comment = json!({"id":7,"user":{"login":"cgwalters"},"state":"COMMENTED",
        "submitted_at":COMMAND,"commit_id":HEAD,"body":"looks good"});
    let mut changes = comment.clone();
    changes["state"] = json!("CHANGES_REQUESTED");
    for late in [Late::Preparing, Late::Receipt] {
        for (reviews, promoted) in [
            (json!([dismissed]), false),
            (json!([approved, changes]), false),
            (json!([edited, other, comment]), true),
        ] {
            for rewrite in [false, true] {
                let case = format!("{late:?} {reviews} rewrite={rewrite}");
                let (mut forge, config) = approved_draft(rewrite);
                forge.late_reviews = Some((reviews.clone(), late));
                let mut git = FakeRewrite::new(&forge);
                let lines =
                    publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
                if promoted {
                    assert!(lines[0].starts_with("promoted"), "{case}: {lines:?}");
                    continue;
                }
                assert!(
                    lines[0].contains("review evidence changed before publication"),
                    "{case}: {lines:?}"
                );
                // Neither the ref push nor the upstream PR follows a revoked
                // approval; a receipt already written says to retry.
                assert!(forge.promote_ref.borrow().is_none(), "{case}");
                let writes = forge.writes.borrow();
                assert!(
                    writes.iter().all(|(_, url, _)| !url.contains("/pulls")),
                    "{case}: {writes:?}"
                );
                match late {
                    Late::Preparing => assert!(writes.is_empty(), "{case}"),
                    Late::Receipt => {
                        assert_eq!(writes.len(), 2, "{case}");
                        let status = writes[1].2["body"].as_str().unwrap();
                        assert!(status.contains("was not confirmed"), "{case}: {status}");
                        assert!(publish::pending(status).unwrap(), "{case}");
                    }
                }
            }
        }
    }
}

#[test]
fn review_recheck_is_charged_before_the_first_write() {
    for rewrite in [false, true] {
        let run = |limit: Option<usize>| {
            let (mut forge, mut config) = approved_draft(rewrite);
            if let Some(limit) = limit {
                request_share(&mut forge.replay, &mut config, limit);
            }
            let mut git = FakeRewrite::new(&forge);
            let lines =
                publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
            let reviews = forge
                .reads
                .borrow()
                .iter()
                .filter(|url| url.contains("/pulls/34/reviews?"))
                .count();
            let writes = forge.writes.borrow().clone();
            (lines, reviews, writes)
        };
        // Two evaluations and the recheck before the first write, then one
        // at each upstream boundary: the push, if any, and the PR write.
        let (lines, reviews, writes) = run(None);
        assert!(lines[0].starts_with("promoted"), "{rewrite}: {lines:?}");
        assert_eq!(
            (reviews, !writes.is_empty()),
            (4 + usize::from(rewrite), true),
            "{rewrite}"
        );
        // The tightest share that defers the first recheck has written nothing.
        let tight = (1..200).find(|&limit| run(Some(limit)).1 >= 3).unwrap();
        let (lines, reviews, writes) = run(Some(tight - 1));
        assert_eq!((reviews, writes.len()), (2, 0), "{rewrite}: {lines:?}");
        assert!(
            lines.last().unwrap().starts_with("promote deferred:"),
            "{rewrite}: {lines:?}"
        );
        // A share spent at a later boundary leaves the receipt retryable.
        for limit in tight..tight + 200 {
            let (lines, _, writes) = run(Some(limit));
            if lines.last().unwrap().starts_with("promoted") {
                break;
            }
            let status = writes.last().unwrap().2["body"].as_str().unwrap();
            assert!(
                status.contains("was not confirmed") && publish::pending(status).unwrap(),
                "{rewrite} {limit}: {lines:?}"
            );
        }
    }
}

#[test]
fn publication_budget_defers_discovery_and_candidate_gates_without_failure() {
    for limit in [0, 1, 2, 20, 40, 120] {
        let (mut forge, mut config) = publication();
        request_share(&mut forge.replay, &mut config, limit);
        let lines = apply(&forge, &config, forge.replay.now, 3).unwrap();
        let deferred = lines
            .iter()
            .any(|line| line.starts_with("promote deferred:"));
        if limit < 40 {
            assert!(deferred, "{limit}: {lines:?}");
            assert!(forge.writes.borrow().is_empty());
        }
        if limit == 120 {
            assert!(!deferred, "{lines:?}");
            assert_eq!(forge.writes.borrow().len(), 3);
        }
        // The free rate-limit read is outside the pass envelope.
        assert!(
            forge.reads.borrow().len() - 1 + forge.writes.borrow().len() <= limit,
            "{limit}: {lines:?}"
        );
    }
}

#[test]
fn preview_budget_defers_at_each_read_boundary_and_records_its_share() {
    let (forge, _) = publication();
    let mut config = Config::parse(CONFIG).unwrap();
    for limit in 0..100 {
        let mut replay = Replay {
            now: forge.replay.now,
            requests: forge.replay.requests.clone(),
        };
        request_share(&mut replay, &mut config, limit);
        let recorder = pass::Recorder::new(&replay);
        let lines = preview(&recorder, &config, replay.now).unwrap();
        assert!(
            !lines
                .iter()
                .any(|line| line.starts_with("hold promote") && line.contains("budget")),
            "{limit}: {lines:?}"
        );
        if limit == 0 {
            assert!(
                lines.last().unwrap().starts_with("promote deferred:"),
                "{lines:?}"
            );
        }
        let recorded = Replay::from_json(
            &serde_json::from_str(&recording(&recorder.fixture(replay.now).unwrap()).unwrap())
                .unwrap(),
        )
        .unwrap();
        assert_eq!(preview(&recorded, &config, recorded.now).unwrap(), lines);
    }
}

/// The fork receipt and upstream PR the fake forge accepted from a rewritten
/// publication's writes, kept for the next invocation.
fn keep_rewritten(forge: &mut PublishingForge, writes: &[(String, String, Value)]) {
    let mut pr = upstream_pr();
    pr["head"]["sha"] = json!(forge.promote_ref.borrow().clone().unwrap());
    pr["head"]["ref"] = json!(rewrite::branch(HEAD));
    pr["title"] = writes[1].2["title"].clone();
    pr["body"] = writes[1].2["body"].clone();
    pr["base"] = json!({"ref":"main","repo":{"full_name":"composefs/composefs-rs"}});
    pr["user"] = json!({"login":"cgwalters-bot"});
    pr["merged"] = json!(false);
    forge.promoted.borrow_mut().push(pr);
    comments(&mut forge.replay).as_array_mut().unwrap().push(json!({"id":99,"user":{"login":"cgwalters-bot"},"created_at":COMMAND,"updated_at":COMMAND,"body":writes[2].2["body"]}));
    sync_metadata(&mut forge.replay);
}

/// Upstream's base advances: a rebuild today would give another head. The
/// new base commit's checks read as the old one's did.
fn advance_base(forge: &mut PublishingForge) {
    move_upstream_base(forge, false);
}

fn move_upstream_base(forge: &mut PublishingForge, rewind: bool) {
    let old = body(&mut forge.replay, "composefs-rs/branches/main")["commit"]["sha"]
        .as_str()
        .unwrap()
        .to_owned();
    let new = if rewind { "a" } else { "d" }.repeat(40);
    let mut checks = entry(&mut forge.replay, &format!("commits/{old}/check-runs")).clone();
    let key = checks["request"]["get"]
        .as_str()
        .unwrap()
        .replace(&old, &new);
    checks["request"]["get"] = json!(key);
    forge.replay.requests.push(checks);
    let merge_base = if rewind { &new } else { &old };
    forge.replay.requests.push(json!({"request":{"get":format!("{API}repos/composefs/composefs-rs/compare/{old}...{new}?per_page=1")},
        "answer":{"status":200,"body":{"base_commit":{"sha":old},"merge_base_commit":{"sha":merge_base},"behind_by":usize::from(rewind)}}}));
    body(&mut forge.replay, "composefs-rs/branches/main")["commit"]["sha"] = json!(new);
}

/// Scenario edits of recorded public responses: a hypothetical successful
/// publication followed by fork closure. This is not live promotion evidence.
pub(crate) fn handoff_scenario() -> (Replay, Config) {
    let mut replay = scenario();
    let mut fork = pull(&mut replay).clone();
    fork["state"] = json!("closed");
    fork["body"] = json!(format!("Closes {REPO}#31"));
    *pull(&mut replay) = fork.clone();
    replay.requests.push(json!({"request":{"get":format!("{API}repos/{REPO}/pulls/34")},"answer":{"status":200,"link":null,"body":fork.clone()}}));
    let receipt = handoff::success(REPO, &fork, &fork, "composefs/composefs-rs", 70, None).unwrap();
    *comments(&mut replay) = json!([{"id":99,"user":{"login":"cgwalters-bot"},"created_at":COMMAND,"updated_at":COMMAND,"body":receipt}]);
    sync_metadata(&mut replay);
    replay.requests.push(json!({"request":{"get":format!("{API}repos/{REPO}/issues/31/timeline?per_page=100&page=1")},"answer":{"status":200,"link":null,"body":[{"event":"cross-referenced","source":{"issue":{"html_url":format!("https://github.com/{REPO}/pull/34"),"pull_request":{}}}}]}}));
    let mut pr = upstream_pr();
    pr["base"] = json!({"ref":"main","repo":{"full_name":"composefs/composefs-rs"}});
    pr["user"] = json!({"login":"cgwalters-bot"});
    pr["body"] = fork["body"].clone();
    pr["merged"] = json!(false);
    pr["merged_at"] = Value::Null;
    replay.requests.push(json!({"request":{"get":format!("{API}repos/composefs/composefs-rs/pulls/70")},"answer":{"status":200,"link":null,"body":pr}}));
    let config = Config::parse(CONFIG).unwrap();
    discovery(&mut replay, &config, |answer| {
        answer["repository"]["pullRequests"]["nodes"] = json!([])
    });
    (replay, config)
}

#[test]
fn publish_creates_or_updates_exact_text_and_one_fork_receipt() {
    let (_, footer) = OSTREE_BODY
        .split_once("\n\n<!-- agentic-job-applied: ")
        .unwrap();
    let footer = footer.replace("%2Fostree+", "%2Fcomposefs-rs+");
    for (existing, linked, author_reference) in [
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (true, true, false),
        (false, false, true),
        (true, true, true),
    ] {
        let (mut forge, config) = publication();
        let prefix = if author_reference {
            "See cgwalters-forge/tracker#12.\n\n"
        } else {
            ""
        };
        let approved = format!("{prefix}{SOURCED}\n\n<!-- agentic-job-applied: {footer}");
        forge.fresh["body"] = json!(approved);
        *pull(&mut forge.replay) = forge.fresh.clone();
        if linked {
            body(&mut forge.replay, "/issues/31")["body"] = json!("Upstream: #9");
            source_evidence(&mut forge.replay, "cgwalters-bot", PUSH);
        }
        if existing {
            if !author_reference {
                body(&mut forge.replay, "/compare/")["commits"][0]["commit"]["message"] = json!(
                    "Implement\n\nFixes: #236\n\nSigned-off-by: Preview fixture <preview@example.invalid>"
                );
            }
            let mut pr = upstream_pr();
            pr["base"] = json!({"ref":"main","repo":{"full_name":"composefs/composefs-rs"}});
            *upstream(&mut forge.replay) = json!([pr]);
            comments(&mut forge.replay).as_array_mut().unwrap().push(json!({"id":99,"user":{"login":"cgwalters-bot"},"created_at":COMMAND,"updated_at":COMMAND,"body":"<!-- agent-board-promote-status -->"}));
            sync_metadata(&mut forge.replay);
        }
        let lines = apply(&forge, &config, forge.replay.now, 3).unwrap();
        if author_reference {
            assert!(
                lines
                    .iter()
                    .any(|line| line.contains("text references cgwalters-forge/tracker")),
                "{lines:?}"
            );
            assert!(forge.writes.borrow().is_empty());
            continue;
        }
        assert!(lines[0].starts_with(&format!(
            "promoted {REPO}#34 -> https://github.com/composefs/composefs-rs/pull/70 head={HEAD}"
        )));
        let writes = forge.writes.borrow();
        assert_eq!(writes.len(), 3);
        let publication = &writes[1];
        assert_eq!(publication.0, if existing { "PATCH" } else { "POST" });
        assert_eq!(
            publication.1,
            format!(
                "{API}repos/composefs/composefs-rs/pulls{}",
                if existing { "/70" } else { "" }
            )
        );
        assert_eq!(publication.2["title"], forge.fresh["title"]);
        // The fork keeps the body that the operator approved.
        assert_eq!(forge.fresh["body"], approved);
        let expected_body = if linked {
            format!("{PUBLISHED}\n\nFixes composefs/composefs-rs#9")
        } else {
            PUBLISHED.to_owned()
        };
        assert_eq!(publication.2["body"], expected_body);
        if existing {
            assert_eq!(publication.2.as_object().unwrap().len(), 2);
        } else {
            assert_eq!(publication.2["draft"], true);
            assert_eq!(publication.2["maintainer_can_modify"], false);
            assert_eq!(
                publication.2["head"],
                "cgwalters-bot:dispatch/implement/agent-run-39714560993"
            );
        }
        assert!(writes.last().unwrap().1.ends_with("/issues/comments/99"));
        assert!(
            writes.last().unwrap().2["body"]
                .as_str()
                .unwrap()
                .contains("Published approved head")
        );
        assert!(writes.iter().all(|(_, url, _)| !url.contains("/git/")));
        let receipt = writes.last().unwrap().2["body"].as_str().unwrap();
        let record = crate::plan::fenced_json(receipt, "agent-board-promoted")
            .unwrap()
            .unwrap();
        assert_eq!(record["schema"], "agent-board/promoted/v1");
        assert_eq!(record["fork_repository"], REPO);
        assert_eq!(record["fork_pr"], 34);
        assert_eq!(record["approved_oid"], HEAD);
        assert_eq!(record["upstream_repository"], "composefs/composefs-rs");
        assert_eq!(record["upstream_pr"], 70);
        assert_eq!(record["source_repository"], REPO);
        assert_eq!(record["source_issue"], 31);
    }
}

#[test]
fn interrupted_publication_never_emits_handoff_authority() {
    for case in [
        "lost response",
        "changed returned head",
        "receipt write failed",
    ] {
        let (mut forge, config) = publication();
        match case {
            "lost response" => forge.fail = Some(2),
            "changed returned head" => forge.returned_head = true,
            _ => forge.fail = Some(3),
        }
        assert!(
            apply(&forge, &config, forge.replay.now, 3).is_err(),
            "{case}"
        );
        let writes = forge.writes.borrow();
        if case != "receipt write failed" {
            assert!(
                writes.iter().all(|(_, _, payload)| !payload["body"]
                    .as_str()
                    .unwrap_or("")
                    .contains("```agent-board-promoted")),
                "{case}"
            );
        }
        // Even a failed final PATCH cannot make a pending comment authoritative.
        assert!(
            !writes[0].2["body"]
                .as_str()
                .unwrap()
                .contains("```agent-board-promoted")
        );
    }
}

#[test]
fn publication_rebases_and_signs_independently_of_dco() {
    for dco in [false, true] {
        for behind in [0, 1] {
            for conflict in [false, true] {
                let (mut forge, config) = publication();
                if !dco {
                    *body(&mut forge.replay, "/rules/branches/") = json!([]);
                    body(&mut forge.replay, "/check-runs")["check_runs"] = json!([]);
                    body(&mut forge.replay, "/check-runs")["total_count"] = json!(0);
                }
                let compare = body(&mut forge.replay, "/compare/");
                compare["behind_by"] = json!(behind);
                let mut first = compare["commits"][0].clone();
                first["sha"] = json!("a".repeat(40));
                first["commit"]["message"] = json!("First unsigned");
                let mut second = first.clone();
                second["sha"] = json!(HEAD);
                second["parents"] = json!([{"sha":"a".repeat(40)}]);
                compare["commits"] = json!([first, second]);
                compare["ahead_by"] = json!(2);
                compare["total_commits"] = json!(2);
                let mut git = FakeRewrite::new(&forge);
                git.conflict = conflict;
                let lines =
                    publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
                assert_eq!(git.prepared.len(), 1);
                assert_eq!(git.prepared[0]["commits"].as_array().unwrap().len(), 2);
                assert_eq!(forge.promote_ref.borrow().is_some(), !conflict, "{lines:?}");
                assert_eq!(forge.writes.borrow().len(), if conflict { 0 } else { 3 });
                assert!(
                    lines[0].starts_with(if conflict { "hold promote" } else { "promoted" }),
                    "{lines:?}"
                );
                if !conflict {
                    let (mut replay, config) = handoff_scenario();
                    let receipt = forge.writes.borrow().last().unwrap().2["body"].clone();
                    for entry in &mut replay.requests {
                        if entry["request"]["get"]
                            .as_str()
                            .is_some_and(|p| p.ends_with("/pulls/34"))
                        {
                            entry["answer"]["body"] = forge.fresh.clone();
                        }
                    }
                    comments(&mut replay)[0]["body"] = receipt;
                    sync_metadata(&mut replay);
                    let upstream = body(&mut replay, "/pulls/70");
                    upstream["body"] = forge.fresh["body"].clone();
                    upstream["head"]["sha"] = json!(forge.promote_ref.borrow().clone());
                    upstream["head"]["ref"] = json!(rewrite::branch(HEAD));
                    let facts = crate::pass::Facts {
                        issue: crate::parse_github_item(
                            &format!("{REPO}#31"),
                            None,
                            crate::github::DEFAULT_HOST,
                        )
                        .unwrap(),
                        open: true,
                        promotion: None,
                        created: replay.now,
                        updated: None,
                        author: Some(config.operator.clone()),
                        labels: vec![],
                        labels_complete: true,
                        assignees: Some(vec![]),
                        blocked_by: 0,
                        pulls: vec![],
                        pulls_complete: true,
                        parent: None,
                        priority: None,
                        status: None,
                        why: None,
                    };
                    let key = crate::pass::key(&facts.issue);
                    let mut items = BTreeMap::from([(key.clone(), facts)]);
                    handoff::enrich(&replay, &config, &mut items).unwrap();
                    assert!(matches!(
                        items[&key].promotion,
                        Some(crate::pass::Promotion::Open(_))
                    ));
                    // A subsequent change to the published head is still refused.
                    body(&mut replay, "/pulls/70")["head"]["sha"] = json!("d".repeat(40));
                    let notices = handoff::enrich(&replay, &config, &mut items).unwrap();
                    assert_eq!(notices.len(), 1);
                    assert!(notices[0].contains("live upstream handoff identity mismatch"));
                    assert_eq!(items[&key].promotion, Some(crate::pass::Promotion::Unknown));
                    // A receipt that records its hand-over under
                    // followUpstream (agent-board#1205), edited by the bot
                    // alone, lets the upstream PR's own rounds move its head
                    // on the recorded branch, but not off it nor off the
                    // published commits, even once the setting is off and
                    // someone closed the fork PR. Without that record, a
                    // closed fork PR still needs the published head.
                    for entry in &mut replay.requests {
                        if entry["request"]["get"]
                            .as_str()
                            .is_some_and(|p| p.ends_with("/pulls/34"))
                        {
                            entry["answer"]["body"]["state"] = json!("closed");
                        }
                    }
                    let receipt = comments(&mut replay)[0].clone();
                    let record = handoff::decode(receipt["body"].as_str().unwrap())
                        .unwrap()
                        .unwrap();
                    let head_repo = forge.fresh["head"]["repo"]["full_name"]
                        .as_str()
                        .unwrap()
                        .to_owned();
                    let compare = json!({"get": format!(
                        "{API}repos/{head_repo}/compare/{}...{}?per_page=1",
                        record.published_oid,
                        "d".repeat(40)
                    )});
                    let published = record.published_oid.clone();
                    let handed = handoff::Published {
                        upstream: Value::Null,
                        record,
                        receipt: 99,
                    }
                    .handover()
                    .unwrap()
                    .1;
                    const LATER: &str = "2026-10-23T01:00:00Z";
                    replay
                        .requests
                        .push(json!({"request": compare, "answer": {}}));
                    for (handed_over, branch, editor, status, open) in [
                        (true, rewrite::branch(HEAD), "cgwalters-bot", "ahead", true),
                        // The branch was replaced with unrelated commits.
                        (
                            true,
                            rewrite::branch(HEAD),
                            "cgwalters-bot",
                            "diverged",
                            false,
                        ),
                        (true, "other".into(), "cgwalters-bot", "ahead", false),
                        // Someone else wrote the record into the receipt.
                        (true, rewrite::branch(HEAD), "visitor", "ahead", false),
                        (
                            false,
                            rewrite::branch(HEAD),
                            "cgwalters-bot",
                            "ahead",
                            false,
                        ),
                    ] {
                        let entry = replay
                            .requests
                            .iter_mut()
                            .find(|e| e["request"] == compare)
                            .unwrap();
                        let base = if status == "ahead" { &published } else { HEAD };
                        entry["answer"] = json!({"status": 200, "body": {
                            "status": status,
                            "behind_by": if status == "ahead" { 0 } else { 1 },
                            "merge_base_commit": {"sha": base},
                        }});
                        let mut thread = receipt.clone();
                        if handed_over {
                            thread["body"] = json!(handed);
                            thread["updated_at"] = json!(LATER);
                        }
                        *comments(&mut replay) = json!([thread]);
                        sync_metadata(&mut replay);
                        if handed_over {
                            let node = &mut comment_metadata(&mut replay)[0];
                            node["lastEditedAt"] = json!(LATER);
                            node["editor"] = json!({"login": editor});
                        }
                        let config = handoff_scenario().1;
                        body(&mut replay, "/pulls/70")["head"]["ref"] = json!(branch);
                        items.get_mut(&key).unwrap().promotion = None;
                        let notices = handoff::enrich(&replay, &config, &mut items).unwrap();
                        assert_eq!(
                            notices.is_empty(),
                            open,
                            "{handed_over} {branch} {editor} {status}: {notices:?}"
                        );
                        assert_eq!(
                            matches!(&items[&key].promotion, Some(crate::pass::Promotion::Open(p)) if p.number == 70),
                            open,
                            "{handed_over} {branch} {editor} {status}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn publication_replays_and_signs_approved_drafts_with_configured_former_bot_authors() {
    const EMAIL: &str = "agentic-job@users.noreply.github.com";
    for (case, expected, dco) in [
        (
            "former composefs identity with existing sign-off",
            true,
            false,
        ),
        ("composefs-rs#50 unsigned commit", true, true),
        ("configured bot committer and null login", true, true),
        ("off by default", false, true),
        ("other email", false, false),
        ("different email case", false, true),
        ("unexpected committer", false, true),
        ("unmapped committer", false, false),
        ("another mapped author", false, true),
        ("missing author login", false, true),
        ("unsigned without DCO", true, false),
        ("missing approval", false, true),
    ] {
        let (mut forge, mut config) = publication();
        let promote = config.promote.as_mut().unwrap();
        promote.on_approval = true;
        if case != "off by default" {
            promote.bot_author_emails = vec![EMAIL.into()];
        }
        forge.fresh["draft"] = json!(true);
        *pull(&mut forge.replay) = forge.fresh.clone();
        *comments(&mut forge.replay) = json!([]);
        timeline(&mut forge.replay, json!([]));
        if !dco {
            *body(&mut forge.replay, "/rules/branches/") = json!([]);
            *body(&mut forge.replay, "/check-runs") = json!({"check_runs":[], "total_count":0});
        }
        let compare = body(&mut forge.replay, "/compare/");
        // For DCO refusals, reach the sign-off gate without first going
        // through the replay author gate.
        compare["behind_by"] = json!(if dco && !expected { 0 } else { 34 });
        let commit = &mut compare["commits"][0];
        commit["author"] = Value::Null;
        commit["commit"]["author"] = json!({"name":"agentic-job", "email":EMAIL});
        commit["committer"] = json!({"login":"github-actions[bot]"});
        if dco || case == "unsigned without DCO" {
            commit["commit"]["message"] = json!("Implement");
        }
        match case {
            "configured bot committer and null login" => {
                commit["author"] = json!({"login":null});
                commit["committer"]["login"] = json!(config.bot);
            }
            "other email" => commit["commit"]["author"]["email"] = json!("other@example.invalid"),
            "different email case" => {
                commit["commit"]["author"]["email"] = json!(EMAIL.to_uppercase())
            }
            "unexpected committer" => commit["committer"]["login"] = json!("visitor"),
            "unmapped committer" => commit["committer"] = Value::Null,
            "another mapped author" => commit["author"] = json!({"login":"visitor"}),
            "missing author login" => commit["author"] = json!({}),
            "missing approval" => *reviews(&mut forge.replay) = json!([]),
            _ => {}
        }
        sync_metadata(&mut forge.replay);
        if dco && expected {
            let preview = preview(&forge, &config, forge.replay.now).unwrap();
            assert!(
                preview[0].starts_with("would promote "),
                "{case}: {preview:?}"
            );
            assert!(
                preview[0].contains("sign-off on 1 of 1 commits"),
                "{case}: {preview:?}"
            );
        }
        let mut git = FakeRewrite::new(&forge);
        let lines = publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
        let writes = forge.writes.borrow();
        if expected {
            assert!(lines[0].starts_with("promoted "), "{case}: {lines:?}");
            assert_eq!(git.prepared.len(), 1, "{case}");
            assert_eq!(git.prepared[0]["commits"][0]["sha"], HEAD, "{case}");
            assert_eq!(
                writes[1].2["head"],
                format!("cgwalters-bot:{}", rewrite::branch(HEAD))
            );
            assert_eq!(writes[1].2["draft"], true);
        } else {
            assert!(writes.is_empty() && git.prepared.is_empty(), "{case}");
            let reason = match case {
                "missing approval" => None,
                _ if dco => Some("dco=required: missing sign-off"),
                _ => Some("promotion refuses another author's commit"),
            };
            if let Some(reason) = reason {
                assert!(lines[0].contains(reason), "{case}: {lines:?}");
            }
        }
    }
}

#[test]
fn former_bot_author_email_configuration_is_bounded() {
    let mut config: Value = serde_json::from_str(CONFIG).unwrap();
    assert!(
        Config::parse(CONFIG)
            .unwrap()
            .promote
            .unwrap()
            .bot_author_emails
            .is_empty()
    );
    config["promote"]["botAuthorEmails"] = json!(vec!["former@example.invalid"; 16]);
    assert_eq!(
        Config::parse(&config.to_string())
            .unwrap()
            .promote
            .unwrap()
            .bot_author_emails
            .len(),
        16
    );
    for (entries, reason) in [
        (
            json!(vec!["former@example.invalid"; 17]),
            "at most 16 entries",
        ),
        (json!([" "]), "must not be blank"),
    ] {
        config["promote"]["botAuthorEmails"] = entries;
        let err = Config::parse(&config.to_string()).unwrap_err();
        assert!(format!("{err:#}").contains(reason), "{err:#}");
    }
}

#[test]
fn publication_refusals_never_publish_an_unapproved_head() {
    for case in [
        "disabled",
        "cap",
        "no approval",
        "old approval",
        "change request",
        "draft",
        "needs human",
        "policy",
        "DCO rewrite",
        "stale command",
        "fresh text",
        "moved",
        "returned head",
        "write failure",
        "closed upstream",
        "different upstream head",
        "different head repository",
        "different returned number",
        "wrong writer",
    ] {
        let (mut forge, mut config) = publication();
        match case {
            "disabled" => config.promote.as_mut().unwrap().publish = false,
            "no approval" => *reviews(&mut forge.replay) = json!([]),
            "old approval" => reviews(&mut forge.replay)[0]["commit_id"] = json!("a".repeat(40)),
            "change request" => reviews(&mut forge.replay)[0]["state"] = json!("CHANGES_REQUESTED"),
            "draft" => pull(&mut forge.replay)["draft"] = json!(true),
            "needs human" => pull(&mut forge.replay)["labels"] = json!([{"name":"needs-human"}]),
            "policy" => set_verdict(&mut forge.replay, None, "no-go"),
            "DCO rewrite" => {
                body(&mut forge.replay, "/compare/")["commits"][0]["commit"]["message"] =
                    json!("Unsigned")
            }
            "stale command" => comments(&mut forge.replay)[0]["body"] = json!("No command"),
            "fresh text" => forge.fresh["title"] = json!("Changed after approval"),
            "moved" => forge.moved = true,
            "returned head" => forge.returned_head = true,
            "write failure" => forge.fail = Some(2),
            "wrong writer" => forge.writer = "cgwalters".into(),
            "different head repository" => {
                let mut pr = upstream_pr();
                pr["head"]["repo"]["full_name"] = json!("cgwalters-bot/another-fork");
                *upstream(&mut forge.replay) = json!([pr]);
            }
            "different returned number" => {
                forge.returned_number = true;
                *upstream(&mut forge.replay) = json!([upstream_pr()]);
            }
            "closed upstream" | "different upstream head" => {
                let mut pr = upstream_pr();
                if case == "closed upstream" {
                    pr["state"] = json!("closed");
                } else {
                    pr["head"]["sha"] = json!("a".repeat(40));
                }
                *upstream(&mut forge.replay) = json!([pr]);
            }
            _ => {}
        }
        let result = apply(
            &forge,
            &config,
            forge.replay.now,
            if case == "cap" { 2 } else { 3 },
        );
        assert!(
            result.is_err()
                || result
                    .as_ref()
                    .unwrap()
                    .iter()
                    .all(|l| !l.starts_with("promoted ")),
            "{case}: {result:?}"
        );
        let writes = forge.writes.borrow();
        assert_eq!(
            writes.len(),
            match case {
                "moved" => 2,
                "returned head" | "write failure" | "different returned number" => 3,
                _ => 0,
            },
            "{case}: {writes:?}"
        );
    }
}

#[test]
fn publication_human_text_requires_provenance_and_preserves_bytes() {
    for valid in [false, true] {
        let (mut forge, config) = publication();
        let approved = reviews(&mut forge.replay).clone();
        let signed = body(&mut forge.replay, "/compare/")["commits"].clone();
        forge.replay = human_scenario();
        *reviews(&mut forge.replay) = approved;
        body(&mut forge.replay, "/compare/")["commits"] = signed;
        if !valid {
            activity(&mut forge.replay)[0]["actor"]["login"] = json!("someone-else");
        }
        let result = apply(&forge, &config, forge.replay.now, 3).unwrap();
        if valid {
            assert!(result[0].starts_with("promoted "));
            let writes = forge.writes.borrow();
            // The operator's bytes, less only the source bookkeeping line.
            assert_eq!(forge.fresh["body"], SOURCED);
            assert_eq!(writes[1].2["body"], PUBLISHED);
            assert_eq!(writes[1].2["title"], forge.fresh["title"]);
        } else {
            assert!(result[0].contains("pusher"));
            assert!(forge.writes.borrow().is_empty());
        }
    }
}

#[test]
fn publication_caps_and_existing_receipt_are_bounded() {
    for cap in [0, 1, 2, 3, 4, 5, 100] {
        let (mut forge, config) = publication();
        comments(&mut forge.replay).as_array_mut().unwrap().push(json!({"id":99,"user":{"login":"cgwalters-bot"},"created_at":COMMAND,"updated_at":COMMAND,"body":"Previous attempt: outcome unknown. <!-- agent-board-promote-status -->"}));
        sync_metadata(&mut forge.replay);
        // The second candidate is never evaluated or published this invocation.
        with_second(&mut forge);
        let lines = apply(&forge, &config, forge.replay.now, cap).unwrap();
        assert_eq!(lines.len(), 1);
        if cap < 3 {
            assert!(lines[0].starts_with("held by --max-writes"));
            assert!(forge.writes.borrow().is_empty());
        } else {
            let ready = cap >= 5;
            assert_eq!(
                lines[0].ends_with("; marked ready for review"),
                ready,
                "{lines:?}"
            );
            let writes = forge.writes.borrow();
            assert_eq!(writes.len(), 3 + usize::from(ready));
            assert!(writes[0].1.ends_with("/issues/comments/99"));
            assert!(writes[1].1.ends_with("/pulls"));
            assert!(writes[2].1.ends_with("/issues/comments/99"));
            if ready {
                assert!(writes[3].1.contains("markPullRequestReadyForReview"));
                assert_eq!(writes[3].2, json!({"id":"PR_70"}));
            }
        }
    }
}

#[test]
fn confirmed_publication_does_not_starve_the_next_candidate() {
    // A ready or intentionally redrafted publication needs no further writes.
    for draft in [false, true] {
        let (mut forge, config) = publication();
        with_second(&mut forge);
        let first = apply(&forge, &config, forge.replay.now, 5).unwrap();
        assert!(first[0].contains("#34 ->"));
        // Retain what the fake forge accepted: upstream PR and final fork receipt.
        let writes = forge.writes.take();
        let mut published = upstream_pr();
        published["title"] = writes[1].2["title"].clone();
        published["body"] = writes[1].2["body"].clone();
        published["draft"] = json!(draft);
        *upstream(&mut forge.replay) = json!([published]);
        comments(&mut forge.replay).as_array_mut().unwrap().push(json!({"id":99,"user":{"login":"cgwalters-bot"},"created_at":COMMAND,"updated_at":COMMAND,"body":writes[2].2["body"]}));
        sync_metadata(&mut forge.replay);
        let second = apply(&forge, &config, forge.replay.now, 3).unwrap();
        assert_eq!(
            second[0],
            format!("already promoted {REPO}#34 -> composefs/composefs-rs#70 head={HEAD}"),
            "{draft}"
        );
        assert!(second[1].contains("#35 ->"), "{draft}: {second:?}");
        assert_eq!(forge.writes.borrow().len(), 3, "{draft}");
        assert!(forge.writes.borrow()[0].1.contains("/issues/35/comments"));
    }
}

#[test]
fn publication_never_waits_for_fork_ci() {
    for case in [
        "failed",
        "pending",
        "missing",
        "wrong app",
        "no rollup",
        "incomplete",
        "pagination",
        "malformed",
    ] {
        let (mut forge, config) = publication();
        body(&mut forge.replay, "/compare/")["behind_by"] = json!(33);
        let contexts = &mut forge.publication_checks["contexts"];
        match case {
            "failed" => contexts["nodes"][0]["conclusion"] = json!("FAILURE"),
            "pending" => contexts["nodes"][0]["status"] = json!("IN_PROGRESS"),
            "missing" => {
                contexts["nodes"] = json!([]);
                contexts["totalCount"] = json!(0);
            }
            "wrong app" => contexts["nodes"][0]["checkSuite"]["app"]["databaseId"] = json!(99),
            "no rollup" => forge.publication_checks = Value::Null,
            "incomplete" => contexts["totalCount"] = json!(2),
            "pagination" => contexts["pageInfo"] = json!({"hasNextPage":true,"endCursor":"same"}),
            "malformed" => contexts["nodes"][0]["name"] = Value::Null,
            _ => unreachable!(),
        }
        let mut git = FakeRewrite::new(&forge);
        let lines = publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
        assert!(lines[0].starts_with("promoted "), "{case}: {lines:?}");
        let published = forge.promote_ref.borrow().clone().unwrap();
        assert_ne!(published, HEAD);
        assert!(
            forge.checked_heads.borrow().is_empty(),
            "{case}: no fork check query"
        );
        assert!(
            !forge
                .reads
                .borrow()
                .iter()
                .any(|url| url.contains(&format!("repos/{REPO}/rules/branches/")))
        );
        assert_eq!(git.prepared.len(), 1);
        let writes = forge.writes.take();
        assert_eq!(
            writes.len(),
            3,
            "{case}: pending receipt, upstream PR, success receipt"
        );
        assert!(writes[1].1.ends_with("/pulls"));
        assert_eq!(writes[1].2["draft"], true);
        let receipt = writes.last().unwrap().2["body"].clone();
        let receipt = receipt.as_str().unwrap();
        assert!(receipt.contains("```agent-board-promoted"));
        assert!(receipt.contains(&format!("approval of {HEAD} carried over")));
        assert!(receipt.contains(&published));
        assert!(receipt.contains("upstream PR's CI"));
    }
}

/// A retained rewrite resumes on the messages read at its pushed head, and
/// holds, its branch kept, when one of them has a fork-only reference.
#[test]
fn retained_publication_without_checks_resumes_without_a_rebase() {
    for pushed in [
        None,
        Some(
            "Implement\n\nFixes: #236\n\nSigned-off-by: Preview fixture <preview@example.invalid>",
        ),
    ] {
        let (mut forge, config) = publication();
        body(&mut forge.replay, "/compare/")["behind_by"] = json!(1);
        forge.publication_checks = Value::Null;
        // A previous invocation pushed its branch but lost the upstream response.
        forge.fail = Some(2);
        let mut git = FakeRewrite::new(&forge);
        assert!(publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).is_err());
        let writes = forge.writes.take();
        assert_eq!(writes.len(), 3);
        comments(&mut forge.replay)
            .as_array_mut()
            .unwrap()
            .push(json!({
                "id":99,"user":{"login":"cgwalters-bot"},"created_at":COMMAND,"updated_at":COMMAND,
                "body":writes.last().unwrap().2["body"]
            }));
        sync_metadata(&mut forge.replay);
        forge.fail = None;
        forge.pushed_message = pushed.map(str::to_owned);
        let published = forge.promote_ref.borrow().clone().unwrap();
        let second = publish::apply_with(&forge, &config, forge.replay.now, 3, &mut git).unwrap();
        assert_eq!(second.len(), 1, "{second:?}");
        assert_eq!(git.prepared.len(), 1);
        assert_eq!(git.pushes, 1);
        assert_eq!(forge.promote_ref.borrow().as_ref(), Some(&published));
        assert!(forge.checked_heads.borrow().is_empty());
        let writes = forge.writes.borrow();
        if pushed.is_some() {
            assert_eq!(
                second[0],
                format!(
                    "hold promote {REPO}#34: commit {} (Implement), line 3: text has a bare #N reference that changes repository upstream; fix the message in the fork",
                    &published[..7]
                )
            );
            assert!(writes.is_empty());
        } else {
            assert!(
                second[0].starts_with(&format!("promoted {REPO}#34")),
                "{second:?}"
            );
            assert_eq!(writes.len(), 3);
            assert!(writes[0].1.ends_with("/issues/comments/99"));
        }
    }
}

/// The fork's own marker commit under the PR's, zero behind: the PR's base,
/// set by a push at `set`.
fn fork_marker(forge: &mut PublishingForge, set: &str) {
    let marker = "e".repeat(40);
    let compare = body(&mut forge.replay, "/compare/");
    let mut commit = compare["commits"][0].clone();
    commit["sha"] = json!(marker);
    commit["parents"] = json!([{"sha": compare["merge_base_commit"]["sha"]}]);
    compare["commits"][0]["parents"] = json!([{ "sha": marker }]);
    compare["commits"].as_array_mut().unwrap().insert(0, commit);
    compare["ahead_by"] = json!(2);
    compare["total_commits"] = json!(2);
    forge.fresh["base"]["sha"] = json!(marker);
    *pull(&mut forge.replay) = forge.fresh.clone();
    base_evidence(&mut forge.replay, &forge.fresh, set, None);
}

#[test]
fn fork_commits_are_cut_as_approved_even_from_a_pending_direct_publication() {
    for pending in [false, true] {
        let (mut forge, config) = publication();
        let mut git = FakeRewrite::new(&forge);
        if pending {
            // Before fork commits were cut, a direct publication lost its
            // upstream PR after recording its pending receipt.
            forge.fail = Some(2);
            assert!(publish::apply_with(&forge, &config, forge.replay.now, 3, &mut git).is_err());
            let body = forge.writes.take().last().unwrap().2["body"].clone();
            keep_pending(&mut forge, body);
        }
        fork_marker(&mut forge, BASE_SET);
        let held = publish::apply_with(&forge, &config, forge.replay.now, 3, &mut git).unwrap();
        assert_eq!(
            held,
            [format!("held by --max-writes: promote {REPO}#34 (needs 4)")],
            "{pending}"
        );
        assert!(forge.writes.borrow().is_empty() && git.prepared.is_empty());
        let lines = publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
        assert!(
            lines[0].starts_with(&format!("promoted {REPO}#34")),
            "{lines:?}"
        );
        assert_eq!(git.prepared.len(), 1);
        assert_eq!(git.prepared[0]["commits"].as_array().unwrap().len(), 1);
        assert_eq!(git.prepared[0]["commits"][0]["sha"], HEAD);
        let writes = forge.writes.borrow();
        assert_eq!(
            writes[1].2["head"],
            format!("cgwalters-bot:{}", rewrite::branch(HEAD))
        );
        assert_eq!(
            forge.promote_ref.borrow().as_deref(),
            Some(&*FakeRewrite::head("b41c"))
        );
    }
    // A fork base set after the head was pushed can differ from the diff its
    // approval was submitted from, even though it predates the approval.
    let (mut forge, config) = publication();
    fork_marker(&mut forge, STALE);
    let mut git = FakeRewrite::new(&forge);
    let lines = publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git);
    let lines = format!("{lines:?}");
    assert!(
        lines.contains("moved after the PR's head was pushed"),
        "{lines}"
    );
    assert!(forge.writes.borrow().is_empty() && git.prepared.is_empty());
}

#[test]
fn promotion_omits_an_already_upstream_prefix() {
    for behind in [0, 1] {
        let (mut forge, config) = publication();
        let base = forge.fresh["base"]["sha"].as_str().unwrap().to_owned();
        advance_base(&mut forge);
        let tip = body(&mut forge.replay, "composefs-rs/branches/main")["commit"]["sha"].clone();
        let integrated = if behind == 0 {
            tip.as_str().unwrap().to_owned()
        } else {
            "e".repeat(40)
        };
        let compare = body(&mut forge.replay, "/compare/");
        compare["commits"][0]["parents"] = json!([{"sha":integrated}]);
        let mut prefix = compare["commits"][0].clone();
        prefix["sha"] = json!(integrated);
        prefix["parents"] = json!([{"sha":base}]);
        prefix["author"]["login"] = json!("upstream-maintainer");
        prefix["commit"]["message"] = json!("Already upstream, not signed by the bot");
        compare["commits"].as_array_mut().unwrap().insert(0, prefix);
        explicit_fork_comparison(&mut forge.replay, &base, &base, 2);
        let compare = body(&mut forge.replay, "/compare/");
        compare["commits"].as_array_mut().unwrap().remove(0);
        compare["merge_base_commit"]["sha"] = json!(integrated);
        compare["behind_by"] = json!(behind);

        let lines = preview(&forge, &config, forge.replay.now).unwrap();
        assert!(lines[0].starts_with("would promote "), "{lines:?}");
        let mut git = FakeRewrite::new(&forge);
        let lines = publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
        assert!(lines[0].starts_with("promoted "), "{lines:?}");
        assert_eq!(git.prepared.len(), behind);
        if let Some(replay) = git.prepared.first() {
            assert_eq!(replay["merge_base_commit"]["sha"], integrated);
            assert_eq!(replay["commits"].as_array().unwrap().len(), 1);
            assert_eq!(replay["commits"][0]["sha"], HEAD);
        }
        let writes = forge.writes.borrow();
        let receipt = handoff::decode(writes[2].2["body"].as_str().unwrap())
            .unwrap()
            .unwrap();
        let cut = receipt.cut.unwrap();
        assert_eq!(cut.commits, [HEAD]);
        assert_eq!(cut.fork_base, base);
        assert_eq!(cut.onto, tip.as_str().unwrap());
    }
}

#[test]
fn approval_does_not_survive_base_retarget_or_reset() {
    // Before the approval, a review could still be submitted from a diff
    // loaded before the move; after it, the move changes the approved cut.
    for late in [STALE, "2026-10-23T00:00:01Z"] {
        for retarget in [true, false] {
            let (mut forge, config) = publication();
            fork_marker(&mut forge, BASE_SET);
            let reason = if retarget {
                // An existing branch at the marker was selected after the head
                // was pushed, without any activity on the newly selected branch.
                forge.fresh["base"]["ref"] = json!("existing");
                base_evidence(&mut forge.replay, &forge.fresh, BASE_SET, Some(late));
                "fork PR was retargeted"
            } else {
                // Resetting the original base erases the cut; the signed marker
                // would otherwise be published directly along with the PR.
                let current = body(&mut forge.replay, "/compare/")["merge_base_commit"]["sha"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                forge.fresh["base"]["sha"] = json!(current);
                base_evidence(&mut forge.replay, &forge.fresh, late, None);
                "moved after the PR's head was pushed"
            };
            *pull(&mut forge.replay) = forge.fresh.clone();
            let mut git = FakeRewrite::new(&forge);
            let lines =
                publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
            assert!(lines[0].contains(reason), "{late} {lines:?}");
            assert!(forge.writes.borrow().is_empty() && git.prepared.is_empty());
        }
    }
}

#[test]
fn fork_base_advance_after_the_head_push_holds_for_a_new_head() {
    let (mut forge, config) = publication();
    // Even an unrelated commit on the fork base is not proved harmless by a
    // second comparison: the PR's commits are cut once, at the reviewed base.
    // Approving again does not help: that review may predate the move too.
    let mut observed = forge.fresh.clone();
    observed["base"]["sha"] = json!("e".repeat(40));
    base_evidence(&mut forge.replay, &observed, STALE, None);
    let recorder = pass::Recorder::new(&forge);
    let lines = preview(&recorder, &config, forge.replay.now).unwrap();
    assert!(lines[0].contains("push a new head"), "{lines:?}");
    let fixture = recording(&recorder.fixture(forge.replay.now).unwrap()).unwrap();
    let recorded = Replay::from_json(&serde_json::from_str(&fixture).unwrap()).unwrap();
    assert_eq!(preview(&recorded, &config, recorded.now).unwrap(), lines);
    let applied = apply(&forge, &config, forge.replay.now, 3).unwrap();
    assert!(applied[0].contains("push a new head"), "{applied:?}");
    assert!(forge.writes.borrow().is_empty());
}

/// agent-board#1345: midstream sync moves the fork base after the approved
/// head was pushed. With `promote.carryRebasedApproval`, the cut stays at the
/// tip the head was pushed on, and the approval carries only if those commits
/// go out onto upstream with unchanged patch-ids.
#[test]
fn approval_carries_across_a_fork_base_move_only_with_an_unchanged_patch() {
    let moved = "e".repeat(40);
    let contained = "f".repeat(40);
    let behind = "9".repeat(40);
    // (case, moves since the head was pushed, patch changed, rebase
    // conflicts, how the history deviates, expected hold)
    for (case, moves, patch_changed, conflict, deviation, expected) in [
        ("not moved", 0, false, false, "", None),
        ("unchanged", 1, false, false, "", None),
        ("behind", 1, false, false, "behind", None),
        (
            "changed",
            1,
            true,
            false,
            "",
            Some("change the patch; push a new head"),
        ),
        ("conflict", 1, false, true, "", Some("rebase conflict")),
        (
            "beyond one page",
            PAGE_SIZE,
            false,
            false,
            "",
            Some("moved more than 100 times"),
        ),
        (
            "another ref",
            1,
            false,
            false,
            "foreign",
            Some("branch activity for another ref"),
        ),
        (
            "force push",
            1,
            false,
            false,
            "force",
            Some("was not fast-forwarded from"),
        ),
        // The tip took in the PR's first commit (and reverted it): a review
        // then showed only the rest, though every patch still matches.
        (
            "contains a PR commit",
            1,
            false,
            false,
            "contained",
            Some("contains some of the PR's commits"),
        ),
    ] {
        let (mut forge, mut config) = publication();
        config.promote.as_mut().unwrap().carry_rebased_approval = true;
        let approved = forge.fresh["base"]["sha"].as_str().unwrap().to_owned();
        if moves > 0 {
            let mut observed = forge.fresh.clone();
            observed["base"]["sha"] = json!(moved);
            base_evidence(&mut forge.replay, &observed, STALE, None);
            // The branch's newest pushes, newest first: the moves since the
            // head was pushed, then the push that set the approved tip, if on
            // the page.
            let reference = format!("refs/heads/{}", observed["base"]["ref"].as_str().unwrap());
            let kind = if deviation == "force" {
                "force_push"
            } else {
                "push"
            };
            let mut history: Vec<_> = (0..moves)
                .map(|n| {
                    let before = if n + 1 == moves { &approved } else { &moved };
                    json!({"ref": reference, "before": before, "after": moved,
                        "activity_type": kind, "timestamp": STALE})
                })
                .collect();
            if moves < PAGE_SIZE {
                let at = if deviation == "foreign" {
                    "refs/heads/other"
                } else {
                    &reference
                };
                history.push(json!({"ref": at, "after": approved, "timestamp": BASE_SET}));
            }
            forge.replay.requests.push(json!({"request":{"get":format!(
                "{API}repos/{REPO}/activity?ref={}&direction=desc&per_page={PAGE_SIZE}",
                encode(&reference)
            )},"answer":{"status":200,"body":history}}));
            // A head cut behind the approved tip has an older merge base.
            let reviewed = if deviation == "behind" {
                &behind
            } else {
                &approved
            };
            let live = if deviation == "contained" {
                &contained
            } else {
                reviewed
            };
            for (tip, merge_base) in [(&approved, reviewed), (&moved, live)] {
                forge.replay.requests.push(json!({"request":{"get":format!(
                    "{API}repos/{REPO}/compare/{tip}...{}?per_page=1",
                    forge.fresh["head"]["sha"].as_str().unwrap()
                )},"answer":{"status":200,"body":{"merge_base_commit":{"sha":merge_base}}}}));
            }
        }

        let recorder = pass::Recorder::new(&forge);
        let lines = preview(&recorder, &config, forge.replay.now).unwrap();
        if expected.is_none_or(|why| why.contains("patch") || why.contains("conflict")) {
            assert!(lines[0].starts_with("would promote "), "{case} {lines:?}");
            assert_eq!(
                lines[0].contains(&format!("fork base moved to {moved}")),
                moves > 0,
                "{case} {lines:?}"
            );
        }
        let fixture = recording(&recorder.fixture(forge.replay.now).unwrap()).unwrap();
        let recorded = Replay::from_json(&serde_json::from_str(&fixture).unwrap()).unwrap();
        assert_eq!(preview(&recorded, &config, recorded.now).unwrap(), lines);

        let mut git = FakeRewrite::new(&forge);
        git.patch_changed = patch_changed;
        git.conflict = conflict;
        let applied = publish::apply_with(&forge, &config, forge.replay.now, 3, &mut git).unwrap();
        match expected {
            None => {
                assert!(applied[0].starts_with("promoted "), "{case} {applied:?}");
                assert_eq!(
                    applied[0].contains(&format!(
                        "approval carried across fork base move to {moved} (rebased patch unchanged)"
                    )),
                    moves > 0,
                    "{case} {applied:?}"
                );
                let writes = forge.writes.borrow();
                let receipt = handoff::decode(writes[2].2["body"].as_str().unwrap())
                    .unwrap()
                    .unwrap();
                let cut = receipt.cut.unwrap();
                assert_eq!(cut.fork_base, approved, "{case}");
                // The outgoing commits are checked on their upstream base.
                let checked = if moves > 0 {
                    vec![(
                        cut.onto,
                        (!git.prepared.is_empty()).then_some(receipt.published_oid),
                    )]
                } else {
                    vec![]
                };
                assert_eq!(git.rebased, checked, "{case}");
            }
            Some(why) => {
                assert!(
                    applied[0].starts_with(&format!("hold promote {REPO}#34: "))
                        && applied[0].contains(why),
                    "{case} {applied:?}"
                );
                assert!(forge.writes.borrow().is_empty(), "{case}");
            }
        }
    }
}

#[test]
fn pending_carried_approval_checks_the_live_base_before_opening_a_draft() {
    for (patch_changed, conflict, existing) in [
        (true, false, false),
        (false, true, false),
        (false, false, false),
        (false, true, true),
    ] {
        let (mut forge, mut config) = publication();
        config.promote.as_mut().unwrap().carry_rebased_approval = true;
        let mut observed = forge.fresh.clone();
        let approved = observed["base"]["sha"].as_str().unwrap().to_owned();
        let moved = "e".repeat(40);
        observed["base"]["sha"] = json!(moved);
        base_evidence(&mut forge.replay, &observed, STALE, None);
        let reference = format!("refs/heads/{}", observed["base"]["ref"].as_str().unwrap());
        forge.replay.requests.push(json!({"request":{"get":format!(
            "{API}repos/{REPO}/activity?ref={}&direction=desc&per_page={PAGE_SIZE}", encode(&reference)
        )},"answer":{"status":200,"body":[
            {"ref":reference,"before":approved,"after":moved,"activity_type":"push","timestamp":STALE},
            {"ref":reference,"after":approved,"timestamp":BASE_SET}
        ]}}));
        for tip in [&approved, &moved] {
            forge.replay.requests.push(json!({"request":{"get":format!(
                "{API}repos/{REPO}/compare/{tip}...{HEAD}?per_page=1"
            )},"answer":{"status":200,"body":{"merge_base_commit":{"sha":approved}}}}));
        }
        body(&mut forge.replay, "/compare/")["behind_by"] = json!(1);

        // Fail either the draft creation or the final receipt write, after
        // the publication branch has been pushed.
        forge.fail = Some(if existing { 3 } else { 2 });
        let mut git = FakeRewrite::new(&forge);
        assert!(publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).is_err());
        let writes = forge.writes.take();
        assert_eq!(writes[1].0, "POST");
        assert!(writes[1].1.ends_with("/pulls"));
        assert_eq!(writes[1].2["draft"], true);
        let published = forge.promote_ref.borrow().clone().unwrap();
        let (onto, exact) = git.rebased.pop().unwrap();
        assert_eq!(exact.as_deref(), Some(published.as_str()));
        if existing {
            keep_rewritten(&mut forge, &writes);
            comments(&mut forge.replay)[1]["body"] = writes[0].2["body"].clone();
            sync_metadata(&mut forge.replay);
            forge.fail = None;
        } else {
            keep_pending(&mut forge, writes[2].2["body"].clone());
        }
        advance_base(&mut forge);
        let live = body(&mut forge.replay, "composefs-rs/branches/main")["commit"]["sha"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_ne!(FakeRewrite::head(&live), published);
        git.patch_failure_base = Some(live.clone());
        git.patch_changed = patch_changed;
        git.conflict = conflict;

        let lines = publish::apply_with(&forge, &config, forge.replay.now, 3, &mut git).unwrap();
        let mut checked = vec![(onto.clone(), Some(published.clone()))];
        if !existing {
            checked.push((live, None));
        }
        let writes = forge.writes.borrow();
        if !existing && (patch_changed || conflict) {
            let reason = if conflict {
                "rebase conflict"
            } else {
                "change the patch"
            };
            assert!(
                lines[0].starts_with("hold promote ") && lines[0].contains(reason),
                "{lines:?}"
            );
            assert!(writes.is_empty());
        } else {
            assert!(lines[0].starts_with("promoted "), "{lines:?}");
            assert_eq!(writes.len(), 3);
            if existing {
                assert_eq!(writes[1].0, "PATCH");
                assert!(writes[1].1.ends_with("/pulls/70"));
            } else {
                assert_eq!(writes[1].0, "POST");
                assert_eq!(writes[1].2["draft"], true);
            }
            let receipt = handoff::decode(writes[2].2["body"].as_str().unwrap())
                .unwrap()
                .unwrap();
            assert_eq!(receipt.published_oid, published);
            assert_eq!(receipt.cut.unwrap().onto, onto);
        }
        assert_eq!(git.rebased, checked);
        assert_eq!(git.prepared.len(), 1);
        assert_eq!(git.pushes, 1);
        assert_eq!(
            forge.promote_ref.borrow().as_deref(),
            Some(published.as_str())
        );
    }
}

#[test]
fn fork_comparison_must_answer_for_the_fork_base() {
    for valid in [true, false] {
        let (mut forge, config) = publication();
        // The fork base advanced off the head's history before approval.
        let base = "e".repeat(40);
        let mut observed = forge.fresh.clone();
        observed["base"]["sha"] = json!(base);
        // The REST PR can still report yesterday's SHA; live evidence and the
        // immutable fork comparison identify what was approved.
        base_evidence(&mut forge.replay, &observed, BASE_SET, None);
        let parent = body(&mut forge.replay, "/compare/")["merge_base_commit"]["sha"]
            .as_str()
            .unwrap()
            .to_owned();
        explicit_fork_comparison(&mut forge.replay, &base, &parent, 1);
        if !valid {
            body(&mut forge.replay, &format!("{REPO}/compare/{base}..."))["base_commit"]["sha"] =
                json!(HEAD);
        }
        let lines = apply(&forge, &config, forge.replay.now, 3).unwrap();
        if valid {
            assert!(lines[0].starts_with("promoted "), "{lines:?}");
            assert_eq!(forge.writes.borrow().len(), 3);
        } else {
            assert!(
                lines[0].contains("fork comparison base mismatch"),
                "{lines:?}"
            );
            assert!(forge.writes.borrow().is_empty());
        }
    }
}

#[test]
fn direct_publication_holds_if_upstream_rewinds_before_creating_the_draft() {
    let (mut forge, config) = publication();
    forge.upstream_rewind_after_writes = Some(1);
    // The signed direct head was compared against the old upstream tip.
    // The rewind can uncover commits not returned by that comparison.
    let lines = apply(&forge, &config, forge.replay.now, 3).unwrap();
    assert!(
        lines[0].contains("upstream base moved before publication"),
        "{lines:?}"
    );
    let writes = forge.writes.borrow();
    assert_eq!(writes.len(), 2);
    assert!(writes.iter().all(|(_, url, _)| !url.contains("/pulls")));
}

/// Rewind upstream once the PR write returns: the validated range's base
/// is gone, so the publication must stay unconfirmed.
fn rewind_during_pr_write(forge: &mut PublishingForge, writes_before: usize) {
    let tip = body(&mut forge.replay, "composefs-rs/branches/main").clone();
    move_upstream_base(forge, true);
    *body(&mut forge.replay, "composefs-rs/branches/main") = tip;
    forge.upstream_rewind_after_writes = Some(writes_before + 2);
}

#[test]
fn first_publication_stays_pending_if_upstream_rewinds_during_the_pr_write() {
    for (case, behind) in [("direct", 0), ("rewrite", 1)] {
        let (mut forge, config) = publication();
        body(&mut forge.replay, "/compare/")["behind_by"] = json!(behind);
        rewind_during_pr_write(&mut forge, 0);
        let mut git = FakeRewrite::new(&forge);
        let lines = publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
        assert!(
            lines[0].contains("upstream no longer contains"),
            "{case}: {lines:?}"
        );
        let writes = forge.writes.borrow();
        assert_eq!(writes.len(), 3, "{case}");
        assert_eq!(
            (writes[1].0.as_str(), writes[1].1.ends_with("/pulls")),
            ("POST", true),
            "{case}"
        );
        let status = writes[2].2["body"].as_str().unwrap();
        assert!(status.contains("was not confirmed"), "{case}: {status}");
        assert!(publish::pending(status).unwrap(), "{case}");
        assert_eq!(git.prepared.len(), behind, "{case}");
    }
}

#[test]
fn pending_direct_can_confirm_a_verified_pr_after_upstream_advances() {
    for rewind in [false, true] {
        let (mut forge, config) = publication();
        forge.fail = Some(3);
        assert!(apply(&forge, &config, forge.replay.now, 3).is_err());
        let writes = forge.writes.take();
        keep_pending(&mut forge, writes[0].2["body"].clone());
        let mut pr = upstream_pr();
        pr["user"]["login"] = json!(config.bot);
        pr["draft"] = json!(true);
        *upstream(&mut forge.replay) = json!([pr]);
        advance_base(&mut forge);
        let compare = body(&mut forge.replay, "/compare/");
        compare["behind_by"] = json!(1);
        // Model a draft published before the commit-message gate existed.
        compare["commits"][0]["commit"]["message"] = json!("Implement\n\nFixes: #236");
        if rewind {
            // The comparison that proved no fork-only commits must still
            // hold when the recovered draft is confirmed.
            rewind_during_pr_write(&mut forge, 0);
        }
        let mut git = FakeRewrite::new(&forge);
        let lines = publish::apply_with(&forge, &config, forge.replay.now, 3, &mut git).unwrap();
        let writes = forge.writes.borrow();
        assert_eq!(writes.len(), 3);
        assert_eq!(writes[1].0, "PATCH");
        assert!(writes[1].1.ends_with("/pulls/70"));
        assert!(git.prepared.is_empty());
        if rewind {
            assert!(
                lines[0].contains("upstream no longer contains"),
                "{lines:?}"
            );
            assert!(publish::pending(writes[2].2["body"].as_str().unwrap()).unwrap());
        } else {
            assert!(lines[0].starts_with("promoted "), "{lines:?}");
        }
    }
}

/// Drop a receipt's recorded commits, as an older receipt would lack them.
fn without_cut(receipt: &str) -> String {
    let start = receipt.find(",\n  \"cut\": {").unwrap();
    let end = start + receipt[start..].find("\n  }").unwrap() + "\n  }".len();
    format!("{}{}", &receipt[..start], &receipt[end..])
}

/// Record a confirmed rewritten publication on an older upstream base.
fn legacy_publication(forge: &mut PublishingForge, case: &str) {
    let tip = body(&mut forge.replay, "composefs-rs/branches/main")["commit"]["sha"]
        .as_str()
        .unwrap()
        .to_owned();
    let published = forge.promote_ref.borrow().clone().unwrap();
    // As for composefs-rs#66, upstream moved on from the replay's base.
    let onto = "9".repeat(40);
    let count = match case {
        "ten commits" => 10,
        "legacy forward" => 2,
        _ => 1,
    };
    let mut parent = onto.clone();
    let mut commits = Vec::new();
    for i in 1..=count {
        let sha = if i == count {
            published.clone()
        } else {
            format!("{:040x}", i + 100)
        };
        commits.push(json!({"sha": sha, "parents": [{"sha": parent}]}));
        parent = sha;
    }
    let dropped = "c".repeat(40);
    match case {
        // An upstream commit dropped since: the publication carries it too.
        "extra" => {
            commits[0]["parents"] = json!([{ "sha": dropped }]);
            commits.insert(0, json!({"sha": dropped, "parents": [{"sha": onto}]}));
        }
        // The one commit sits on a commit outside upstream.
        "chain" => commits[0]["parents"] = json!([{ "sha": dropped }]),
        _ => {}
    }
    let base = if case == "wrong base" { &dropped } else { &tip };
    let rewind = "a".repeat(40);
    forge.replay.requests.extend([
        json!({"request":{"get":format!("{API}repos/composefs/composefs-rs/compare/{tip}...{published}?per_page=100&page=1")},
            "answer":{"status":200,"body":{"base_commit":{"sha":base},"merge_base_commit":{"sha":onto},
                "ahead_by":commits.len(),"total_commits":commits.len(),"behind_by":1,"commits":commits}}}),
        json!({"request":{"get":format!("{API}repos/composefs/composefs-rs/compare/{onto}...{tip}?per_page=1")},
            "answer":{"status":200,"body":{"base_commit":{"sha":onto},"merge_base_commit":{"sha":onto},"behind_by":0}}}),
        json!({"request":{"get":format!("{API}repos/composefs/composefs-rs/compare/{onto}...{rewind}?per_page=1")},
            "answer":{"status":200,"body":{"base_commit":{"sha":onto},"merge_base_commit":{"sha":rewind},"behind_by":1}}}),
    ]);
    if case == "legacy forward" {
        // Upstream integrates the first approved commit but not its rewrite.
        // The same publication now has two commits against an approved suffix of one.
        let advance = "d".repeat(40);
        let mut suffix = body(&mut forge.replay, "/compare/").clone();
        suffix["base_commit"]["sha"] = json!(advance);
        suffix["merge_base_commit"]["sha"] = suffix["commits"][1]["sha"].clone();
        suffix["commits"] = json!([suffix["commits"][2]]);
        suffix["ahead_by"] = json!(1);
        suffix["total_commits"] = json!(1);
        forge.replay.requests.extend([
            json!({"request":{"get":format!("{API}repos/composefs/composefs-rs/compare/{onto}...{advance}?per_page=1")},
                "answer":{"status":200,"body":{"base_commit":{"sha":onto},"merge_base_commit":{"sha":onto},"behind_by":0}}}),
            json!({"request":{"get":format!("{API}repos/composefs/composefs-rs/compare/{advance}...{HEAD}?per_page=100&page=1")},
                "answer":{"status":200,"body":suffix}}),
            json!({"request":{"get":format!("{API}repos/composefs/composefs-rs/compare/{advance}...{published}?per_page=100&page=1")},
                "answer":{"status":200,"body":{"base_commit":{"sha":advance},"merge_base_commit":{"sha":onto},
                    "ahead_by":count,"total_commits":count,"behind_by":2,"commits":commits}}}),
        ]);
    }
}

#[test]
fn legacy_receipt_does_not_starve_new_publication_at_fixed_request_share() {
    let setup = |case| {
        let (mut forge, config) = publication();
        with_second(&mut forge);
        body(&mut forge.replay, "/compare/")["behind_by"] = json!(1);
        let mut git = FakeRewrite::new(&forge);
        let first = publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
        assert!(first[0].contains("#34 ->"), "{first:?}");
        let mut writes = forge.writes.take();
        writes[2].2["body"] = json!(without_cut(writes[2].2["body"].as_str().unwrap()));
        keep_rewritten(&mut forge, &writes);
        body(&mut forge.replay, "/compare/")["behind_by"] = json!(0);
        legacy_publication(&mut forge, case);
        forge.reads.take();
        (forge, config)
    };
    let (baseline, config) = setup("chain");
    let lines = apply(&baseline, &config, baseline.replay.now, 4).unwrap();
    assert!(
        lines.iter().any(|line| line.contains("#35 ->")),
        "{lines:?}"
    );
    // Fix the share at the requests needed to publish #35 without proving
    // the old receipt, including the four requests reserved for writes.
    let limit = baseline.reads.borrow().len() + baseline.writes.borrow().len() + 4;
    let (mut forge, mut config) = setup("legacy");
    request_share(&mut forge.replay, &mut config, limit);
    let mut git = FakeRewrite::new(&forge);
    let lines = publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
    assert!(
        lines.iter().any(|line| line.contains("#35 ->")),
        "{lines:?}"
    );
    let writes = forge.writes.borrow();
    assert_eq!(writes.len(), 3);
    assert!(writes[0].1.ends_with("/issues/35/comments"));
    assert_eq!(git.legacy_checks, 0);
}

#[test]
fn confirmed_publication_is_reused_only_while_it_carries_the_approved_commits() {
    for case in [
        "advanced",
        "reset",
        "rewound",
        "legacy",
        "unequal",
        "extra",
        "chain",
        "wrong base",
        "legacy rewind",
        "legacy forward",
        "legacy text rewind",
        "legacy text update",
        "ten commits",
        "eleven commits",
    ] {
        let (mut forge, config) = publication();
        fork_marker(&mut forge, BASE_SET);
        let marker = "e".repeat(40);
        let count = match case {
            "ten commits" => 10,
            "eleven commits" => 11,
            "legacy forward" => 2,
            _ => 1,
        };
        let compare = body(&mut forge.replay, "/compare/");
        let rows = compare["commits"].as_array_mut().unwrap();
        let template = rows[1].clone();
        let mut parent = marker.clone();
        let mut approved = Vec::new();
        for i in 1..count {
            let sha = format!("{i:040x}");
            let mut commit = template.clone();
            commit["sha"] = json!(sha);
            commit["parents"] = json!([{"sha":parent}]);
            rows.insert(i, commit);
            approved.push(sha.clone());
            parent = sha;
        }
        approved.push(HEAD.into());
        rows[count]["parents"] = json!([{"sha":parent}]);
        compare["ahead_by"] = json!(count + 1);
        compare["total_commits"] = json!(count + 1);
        let mut git = FakeRewrite::new(&forge);
        let lines = publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
        assert!(lines[0].starts_with("promoted "), "{lines:?}");
        let mut writes = forge.writes.take();
        let receipt = writes[2].2["body"].as_str().unwrap().to_owned();
        let record = handoff::decode(&receipt).unwrap().unwrap();
        let tip = body(&mut forge.replay, "composefs-rs/branches/main")["commit"]["sha"].clone();
        assert_eq!(
            serde_json::to_value(record.cut.unwrap()).unwrap(),
            json!({"fork_base": marker, "commits": approved, "onto": tip})
        );
        let legacy = !matches!(case, "advanced" | "reset" | "rewound");
        if legacy {
            writes[2].2["body"] = json!(without_cut(&receipt));
        }
        keep_rewritten(&mut forge, &writes);
        if legacy {
            legacy_publication(&mut forge, case);
        }
        git.legacy_tree_mismatch = case == "unequal";
        git.move_upstream_during_legacy_replay = match case {
            "legacy rewind" | "legacy text rewind" => Some('a'),
            "legacy forward" => Some('d'),
            _ => None,
        };
        if matches!(case, "legacy text rewind" | "legacy text update") {
            forge.promoted.borrow_mut()[0]["title"] = json!("Different upstream title");
        }
        let reason = match case {
            // A fork base that advanced off the head's history leaves the
            // PR's one commit; one reset below the marker adds the marker.
            "advanced" | "reset" => {
                let current = if case == "reset" {
                    body(&mut forge.replay, "/compare/")["merge_base_commit"]["sha"]
                        .as_str()
                        .unwrap()
                        .to_owned()
                } else {
                    "f".repeat(40)
                };
                forge.fresh["base"]["sha"] = json!(current);
                *pull(&mut forge.replay) = forge.fresh.clone();
                base_evidence(&mut forge.replay, &forge.fresh, BASE_SET, None);
                if case == "advanced" {
                    explicit_fork_comparison(&mut forge.replay, &current, &marker, 1);
                    None
                } else {
                    Some("publication does not record the approved commits")
                }
            }
            // Upstream drops the commit the publication was replayed on: the
            // open draft now carries that commit too.
            "rewound" => {
                move_upstream_base(&mut forge, true);
                Some("upstream no longer contains the publication's base")
            }
            // composefs-rs#66: replayed before receipts recorded a cut, its
            // one commit has the approved replay tree on an older base.
            "legacy" | "legacy text update" | "ten commits" => None,
            "unequal" => Some("does not match the approved replay tree"),
            "extra" => Some("carries 2 commits beyond upstream, not the PR's 1"),
            "wrong base" => Some("publication comparison base mismatch"),
            "legacy rewind" | "legacy text rewind" => Some("upstream no longer contains"),
            "legacy forward" => Some("upstream base moved during legacy verification"),
            "eleven commits" => Some("11 commits exceed the 10 a migration compares"),
            _ => Some("its commits are not one chain on upstream"),
        };
        let lines = publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
        match reason {
            Some(reason) => assert!(lines[0].contains(reason), "{case}: {lines:?}"),
            None if case == "legacy text update" => {
                assert!(lines[0].starts_with("promoted "), "{lines:?}");
                let writes = forge.writes.borrow();
                assert_eq!(writes.len(), 1);
                assert_eq!(writes[0].0, "PATCH");
                assert!(writes[0].1.ends_with("/pulls/70"));
            }
            None => assert!(lines[0].starts_with("already promoted "), "{lines:?}"),
        }
        if case != "legacy text update" {
            assert!(forge.writes.borrow().is_empty(), "{case}");
        }
        assert_eq!(git.prepared.len(), 1, "{case}");
        assert_eq!(
            git.legacy_checks,
            usize::from(matches!(
                case,
                "legacy"
                    | "unequal"
                    | "legacy rewind"
                    | "legacy forward"
                    | "legacy text rewind"
                    | "legacy text update"
                    | "ten commits"
            )),
            "{case}"
        );
        if case == "legacy forward" {
            forge.legacy_upstream_tip.set(None);
            advance_base(&mut forge);
            let lines =
                publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
            assert!(
                lines[0].contains("carries 2 commits beyond upstream, not the PR's 1"),
                "{lines:?}"
            );
            assert!(forge.writes.borrow().is_empty());
            assert_eq!(git.legacy_checks, 1);
        }
        if case == "rewound" {
            // Neither the handoff nor a stacked child takes it as current.
            let comments = comments(&mut forge.replay).as_array().unwrap().clone();
            let target = pass::promote::Fork {
                upstream: "composefs/composefs-rs".into(),
                base: "main".into(),
            };
            let error =
                handoff::published(&forge, &config.bot, REPO, &target, &forge.fresh, &comments)
                    .err()
                    .unwrap();
            assert!(
                format!("{error:#}").contains("upstream no longer contains"),
                "{error:#}"
            );
        }
    }
}

#[test]
fn legacy_pending_rewrite_cannot_open_an_upstream_pr() {
    let (mut forge, config) = publication();
    // A direct receipt less its commits has the same v1 wire format as a
    // legacy rewrite: it records the proposed head and branch, nothing more.
    forge.fail = Some(2);
    assert!(apply(&forge, &config, forge.replay.now, 3).is_err());
    let receipt = without_cut(forge.writes.take()[0].2["body"].as_str().unwrap());
    let published = FakeRewrite::head("b41c");
    let receipt = receipt
        .replace(
            &format!("\"published_oid\": \"{HEAD}\""),
            &format!("\"published_oid\": \"{published}\""),
        )
        .replace(
            "dispatch/implement/agent-run-39714560993",
            &rewrite::branch(HEAD),
        );
    keep_pending(&mut forge, json!(receipt));
    *forge.promote_ref.borrow_mut() = Some(published);
    fork_marker(&mut forge, BASE_SET);
    body(&mut forge.replay, "/compare/")["behind_by"] = json!(1);
    let mut git = FakeRewrite::new(&forge);
    let lines = publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
    assert!(
        lines[0].contains("publication does not record the approved commits"),
        "{lines:?}"
    );
    assert!(forge.writes.borrow().is_empty() && git.prepared.is_empty());
}

#[test]
fn stack_parent_can_merge_from_its_zero_behind_rewrite() {
    let (mut forge, config) = publication();
    fork_marker(&mut forge, BASE_SET);
    let mut git = FakeRewrite::new(&forge);
    let lines = publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
    assert!(lines[0].starts_with("promoted "), "{lines:?}");
    assert_eq!(git.prepared[0]["commits"][0]["sha"], HEAD);
    let writes = forge.writes.take();
    keep_rewritten(&mut forge, &writes);
    let parent = &mut forge.promoted.get_mut()[0];
    parent["state"] = json!("closed");
    parent["merged"] = json!(true);
    parent["merged_at"] = json!(COMMAND);

    let mut child = forge.fresh.clone();
    child["number"] = json!(35);
    child["body"] = json!(SOURCED.replace("/31", "/32"));
    let mut plan = plan_node(Some(31));
    for key in ["url", "body"] {
        plan[key] = json!(
            plan[key]
                .as_str()
                .unwrap()
                .replace("/31#", "/32#")
                .replace("\"item\":31", "\"item\":32")
        );
    }
    plan_comments_for(&mut forge.replay, 32, json!([plan]));
    forge.replay.requests.extend([
        json!({"request":{"get":format!("{API}repos/{REPO}/issues/32")},"answer":{"status":200,
            "body":{"number":32,"repository_url":format!("{API}repos/{REPO}"),"body":"Child issue."}}}),
        json!({"request":{"get":format!("{API}repos/{REPO}/pulls?state=all&sort=created&direction=asc&per_page=100&page=1")},
            "answer":{"status":200,"body":[forge.fresh]}}),
    ]);
    let gate = || {
        stack_gate(
            &forge,
            &config,
            REPO,
            &child,
            "composefs/composefs-rs",
            "main",
        )
    };
    assert_eq!(
        gate().unwrap(),
        format!("stack={REPO}#34 -> composefs/composefs-rs#70 merged")
    );
    *forge.promote_ref.borrow_mut() = Some("a".repeat(40));
    assert!(
        gate()
            .unwrap_err()
            .to_string()
            .contains("live upstream handoff identity mismatch")
    );
}

#[test]
fn unchanged_publication_does_not_wait_for_checks_either() {
    let (mut forge, config) = publication();
    forge.publication_checks = Value::Null;
    let lines = apply(&forge, &config, forge.replay.now, 3).unwrap();
    assert!(lines[0].starts_with("promoted "), "{lines:?}");
    assert!(forge.checked_heads.borrow().is_empty());
    assert_eq!(forge.writes.borrow().len(), 3);
}

#[test]
fn confirmed_rewritten_publication_is_not_rebuilt_after_an_upstream_advance() {
    let (mut forge, config) = publication();
    body(&mut forge.replay, "/compare/")["behind_by"] = json!(1);
    let mut git = FakeRewrite::new(&forge);
    let first = publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
    assert!(first[0].starts_with("promoted "), "{first:?}");
    let writes = forge.writes.take();
    keep_rewritten(&mut forge, &writes);
    advance_base(&mut forge);
    // The receipt decides: no rebuild, no writes, and the next candidate's turn.
    let second = publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
    assert_eq!(
        second,
        [format!(
            "already promoted {REPO}#34 -> composefs/composefs-rs#70 head={HEAD}"
        )]
    );
    assert_eq!(git.prepared.len(), 1);
    assert!(forge.writes.borrow().is_empty());
    // Changed fork text updates the published PR, still without a rebuild.
    let edited = json!(format!("{SOURCED}\n\nEdited after publication."));
    forge.fresh["body"] = edited.clone();
    pull(&mut forge.replay)["body"] = edited.clone();
    let edited = json!(format!("{PUBLISHED}\n\nEdited after publication."));
    forge.fail = Some(1);
    assert!(publish::apply_with(&forge, &config, forge.replay.now, 1, &mut git).is_err());
    let failed = forge.writes.take();
    assert_eq!(failed.len(), 1);
    assert!(failed[0].1.ends_with("/pulls/70"));
    forge.fail = None;
    let third = publish::apply_with(&forge, &config, forge.replay.now, 1, &mut git).unwrap();
    assert!(third[0].starts_with("promoted "), "{third:?}");
    assert_eq!(git.prepared.len(), 1);
    let writes = forge.writes.borrow();
    assert_eq!(writes.len(), 1);
    assert_eq!(
        (writes[0].0.as_str(), writes[0].1.as_str()),
        (
            "PATCH",
            &*format!("{API}repos/composefs/composefs-rs/pulls/70")
        )
    );
    assert_eq!(writes[0].2["body"], edited);
    let receipt = comments(&mut forge.replay)[1]["body"].as_str().unwrap();
    let record = crate::plan::fenced_json(receipt, "agent-board-promoted")
        .unwrap()
        .unwrap();
    assert_eq!(record["published_oid"], FakeRewrite::head("b41c"));
    assert_eq!(record["published_branch"], rewrite::branch(HEAD));
    drop(writes);
    // Upstream rewinding below the publication during a text update holds
    // this candidate alone and leaves the confirmed receipt as it was.
    let onto = record["cut"]["onto"].as_str().unwrap();
    let rewound = "a".repeat(40);
    forge.replay.requests.push(json!({"request":{"get":format!("{API}repos/composefs/composefs-rs/compare/{onto}...{rewound}?per_page=1")},
        "answer":{"status":200,"body":{"base_commit":{"sha":onto},"merge_base_commit":{"sha":rewound},"behind_by":1}}}));
    forge.writes.take();
    forge.upstream_rewind_after_writes = Some(1);
    let held = publish::apply_with(&forge, &config, forge.replay.now, 1, &mut git).unwrap();
    assert!(held[0].contains("upstream no longer contains"), "{held:?}");
    assert_eq!(forge.writes.borrow().len(), 1);
}

#[test]
fn repaired_heads_renew_the_same_rewritten_publication() {
    for interrupted in [false, true] {
        let (mut forge, config) = publication();
        body(&mut forge.replay, "/compare/")["behind_by"] = json!(1);
        let mut git = FakeRewrite::new(&forge);
        assert!(
            publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap()[0]
                .starts_with("promoted ")
        );
        let writes = forge.writes.take();
        keep_rewritten(&mut forge, &writes);
        let branch = rewrite::branch(HEAD);
        let mut old_head = HEAD.to_owned();
        // Two repaired heads must keep the original PR and publication branch.
        for head in ["e".repeat(40), "f".repeat(40)] {
            let receipt = comments(&mut forge.replay)[1].clone();
            forge.replay.requests = serde_json::from_str(
                &serde_json::to_string(&forge.replay.requests)
                    .unwrap()
                    .replace(&old_head, &head),
            )
            .unwrap();
            comments(&mut forge.replay)[1] = receipt;
            forge.fresh = pull(&mut forge.replay).clone();
            sync_metadata(&mut forge.replay);
            let target = &config.promote.as_ref().unwrap().forks[REPO];
            let rows = comments(&mut forge.replay).as_array().unwrap().clone();
            assert!(matches!(
                handoff::published(&forge, &config.bot, REPO, target, &forge.fresh, &rows).unwrap(),
                Some(handoff::Publication::AwaitingApproval)
            ));
            // Old-head approval cannot publish the repair.
            reviews(&mut forge.replay)[0]["commit_id"] = json!(old_head);
            let held = publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
            assert!(held[0].starts_with("hold promote"), "{held:?}");
            assert!(forge.writes.borrow().is_empty());
            reviews(&mut forge.replay)[0]["commit_id"] = json!(head);
            advance_base(&mut forge);
            if interrupted {
                // The branch moved but the PR update's response was lost.
                forge.fail = Some(2);
                assert!(
                    publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).is_err()
                );
                let writes = forge.writes.take();
                comments(&mut forge.replay)[1]["body"] = writes.last().unwrap().2["body"].clone();
                sync_metadata(&mut forge.replay);
                forge.fail = None;
                let tip = body(&mut forge.replay, "composefs-rs/branches/main").clone();
                move_upstream_base(&mut forge, true);
                let held =
                    publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
                assert!(held[0].contains("upstream no longer contains"), "{held:?}");
                assert!(forge.writes.borrow().is_empty());
                *body(&mut forge.replay, "composefs-rs/branches/main") = tip;
            }
            let lines =
                publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
            assert!(lines[0].starts_with("promoted "), "{lines:?}");
            let writes = forge.writes.take();
            assert_eq!(writes[1].0, "PATCH");
            assert!(writes[1].1.ends_with("/pulls/70"));
            let record = handoff::decode(writes[2].2["body"].as_str().unwrap())
                .unwrap()
                .unwrap();
            assert_eq!(record.approved_oid, head);
            assert_eq!(record.published_branch, branch);
            assert_eq!(record.upstream_pr, 70);
            forge.promoted.borrow_mut()[0]["head"]["sha"] = json!(record.published_oid);
            comments(&mut forge.replay)[1]["body"] = writes[2].2["body"].clone();
            sync_metadata(&mut forge.replay);
            let retry =
                publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
            assert!(retry[0].starts_with("already promoted "), "{retry:?}");
            assert!(forge.writes.borrow().is_empty());
            old_head = head;
        }
    }
}

pub(crate) fn pending_repair_receipt() -> String {
    let (mut forge, config) = publication();
    body(&mut forge.replay, "/compare/")["behind_by"] = json!(1);
    let mut git = FakeRewrite::new(&forge);
    publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
    let writes = forge.writes.take();
    keep_rewritten(&mut forge, &writes);
    let receipt = comments(&mut forge.replay)[1].clone();
    forge.replay.requests = serde_json::from_str(
        &serde_json::to_string(&forge.replay.requests)
            .unwrap()
            .replace(HEAD, &"e".repeat(40)),
    )
    .unwrap();
    comments(&mut forge.replay)[1] = receipt;
    forge.fresh = pull(&mut forge.replay).clone();
    sync_metadata(&mut forge.replay);
    advance_base(&mut forge);
    forge.fail = Some(2);
    assert!(publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).is_err());
    forge.writes.take().last().unwrap().2["body"]
        .as_str()
        .unwrap()
        .into()
}

#[test]
fn partial_publication_resumes_or_republishes_after_an_upstream_advance() {
    for case in [
        "pushed and created",
        "pushed and created before rewind",
        "rewound while updating draft",
        "pushed only",
        "nothing pushed",
        "branch at another head",
        "unrecorded branch at another head",
        "record edited by another",
        "original branch published meanwhile",
    ] {
        let (mut forge, config) = publication();
        body(&mut forge.replay, "/compare/")["behind_by"] = json!(1);
        let mut git = FakeRewrite::new(&forge);
        // The branch is pushed, then the upstream POST's response is lost.
        forge.fail = Some(2);
        assert!(publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).is_err());
        let writes = forge.writes.take();
        let receipt = writes[2].2["body"].as_str().unwrap().to_owned();
        assert!(receipt.contains("was not confirmed"), "{case}: {receipt}");
        assert!(receipt.contains("```agent-board-promoting"), "{case}");
        let pushed = forge.promote_ref.borrow().clone().unwrap();
        assert_eq!(pushed, FakeRewrite::head("b41c"));
        let pending_body = match case {
            "unrecorded branch at another head" => {
                format!(
                    "Promoting approved head {HEAD} to composefs/composefs-rs.\n\n{}",
                    handoff::STATUS
                )
            }
            _ => receipt,
        };
        comments(&mut forge.replay).as_array_mut().unwrap().push(json!({"id":99,"user":{"login":"cgwalters-bot"},"created_at":COMMAND,"updated_at":COMMAND,"body":pending_body}));
        sync_metadata(&mut forge.replay);
        match case {
            "pushed and created"
            | "pushed and created before rewind"
            | "rewound while updating draft" => {
                let mut pr = upstream_pr();
                pr["head"]["sha"] = json!(pushed);
                pr["head"]["ref"] = json!(rewrite::branch(HEAD));
                forge.promoted.borrow_mut().push(pr);
            }
            "nothing pushed" => *forge.promote_ref.borrow_mut() = None,
            "branch at another head" | "unrecorded branch at another head" => {
                *forge.promote_ref.borrow_mut() = Some("e".repeat(40))
            }
            "record edited by another" => {
                // A collaborator's edit of the bot's record steers nothing.
                let edited = "2026-10-23T01:00:00Z";
                comments(&mut forge.replay)[1]["updated_at"] = json!(edited);
                let metadata = &mut comment_metadata(&mut forge.replay)[1];
                metadata["lastEditedAt"] = json!(edited);
                metadata["editor"] = json!({"login":"visitor"});
            }
            "original branch published meanwhile" => {
                *upstream(&mut forge.replay) = json!([upstream_pr()]);
            }
            _ => {}
        }
        forge.fail = None;
        if case == "rewound while updating draft" {
            let tip = body(&mut forge.replay, "composefs-rs/branches/main").clone();
            move_upstream_base(&mut forge, true);
            *body(&mut forge.replay, "composefs-rs/branches/main") = tip;
            forge.upstream_rewind_after_writes = Some(2);
        } else {
            move_upstream_base(&mut forge, case == "pushed and created before rewind");
        }
        let lines = publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
        let writes = forge.writes.borrow();
        if case == "rewound while updating draft" {
            assert!(
                lines[0].contains("upstream no longer contains"),
                "{lines:?}"
            );
            assert_eq!(writes.len(), 3);
            assert!(writes[1].1.ends_with("/pulls/70"));
            let status = writes[2].2["body"].as_str().unwrap();
            assert!(status.contains("was not confirmed"), "{status}");
            assert!(publish::pending(status).unwrap());
            continue;
        }
        let held = match case {
            // Never force-updated, and held before any write.
            "branch at another head" | "unrecorded branch at another head" => {
                Some("publication branch")
            }
            "record edited by another" => Some("untrusted handoff author/edit evidence"),
            "original branch published meanwhile" => {
                Some("existing upstream PR needs manual migration")
            }
            "pushed and created before rewind" => Some("upstream no longer contains"),
            _ => None,
        };
        if let Some(why) = held {
            assert!(
                lines[0].starts_with(&format!("hold promote {REPO}#34: {why}")),
                "{case}: {lines:?}"
            );
            assert!(writes.is_empty(), "{case}");
            continue;
        }
        assert!(lines[0].starts_with("promoted "), "{case}: {lines:?}");
        assert_eq!(writes.len(), 3, "{case}");
        assert!(writes[0].1.ends_with("/issues/comments/99"), "{case}");
        let rebuilt = case == "nothing pushed";
        // A republication rebuilds on today's base under a new pending record.
        assert_eq!(git.prepared.len(), if rebuilt { 2 } else { 1 }, "{case}");
        let published = if rebuilt {
            FakeRewrite::head("d")
        } else {
            pushed.clone()
        };
        let pending = crate::plan::fenced_json_as(
            writes[0].2["body"].as_str().unwrap(),
            "agent-board-promoting",
            "record",
        )
        .unwrap()
        .unwrap();
        assert_eq!(pending["published_oid"], published, "{case}");
        assert_eq!(
            writes[1].0,
            if case == "pushed and created" {
                "PATCH"
            } else {
                "POST"
            },
            "{case}"
        );
        let record = crate::plan::fenced_json(
            writes[2].2["body"].as_str().unwrap(),
            "agent-board-promoted",
        )
        .unwrap()
        .unwrap();
        assert_eq!(record["published_oid"], published, "{case}");
        assert_eq!(record["published_branch"], rewrite::branch(HEAD), "{case}");
    }
}

#[test]
fn new_head_does_not_duplicate_an_earlier_heads_pending_publication() {
    let (mut forge, config) = publication();
    body(&mut forge.replay, "/compare/")["behind_by"] = json!(1);
    let mut git = FakeRewrite::new(&forge);
    // The rewrite is pushed and its draft opened; the success receipt is lost.
    forge.fail = Some(3);
    assert!(publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).is_err());
    let writes = forge.writes.take();
    let mut pr = upstream_pr();
    pr["head"]["sha"] = json!(forge.promote_ref.borrow().clone());
    pr["head"]["ref"] = json!(rewrite::branch(HEAD));
    forge.promoted.borrow_mut().push(pr);
    keep_pending(&mut forge, writes[0].2["body"].clone());
    // The fork base then moves, so the operator pushes and approves a new head.
    let receipt = comments(&mut forge.replay)
        .as_array()
        .unwrap()
        .last()
        .cloned();
    forge.replay.requests = serde_json::from_str(
        &serde_json::to_string(&forge.replay.requests)
            .unwrap()
            .replace(HEAD, &"e".repeat(40)),
    )
    .unwrap();
    *comments(&mut forge.replay)
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap() = receipt.unwrap();
    forge.fresh = pull(&mut forge.replay).clone();
    sync_metadata(&mut forge.replay);
    // The fake has one bot ref; the new head's branch is not pushed yet.
    *forge.promote_ref.borrow_mut() = None;
    let lines = publish::apply_with(&forge, &config, forge.replay.now, 4, &mut git).unwrap();
    assert!(
        lines[0].starts_with(&format!(
            "hold promote {REPO}#34: unfinished publication of earlier head {HEAD}"
        )),
        "{lines:?}"
    );
    assert!(forge.writes.borrow().is_empty());
    assert_eq!(git.prepared.len(), 1);
}

#[test]
fn a_held_candidate_does_not_stop_the_next() {
    let (mut forge, config) = publication();
    with_second(&mut forge);
    // #34's fresh re-read disagrees with the listing; #35 is unaffected.
    forge.fresh["title"] = json!("Changed after approval");
    let lines = apply(&forge, &config, forge.replay.now, 3).unwrap();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(
        lines[0].starts_with(&format!(
            "hold promote {REPO}#34: fork PR title changed before publication"
        )),
        "{lines:?}"
    );
    assert!(lines[1].contains("#35 ->"), "{lines:?}");
    let writes = forge.writes.borrow();
    assert_eq!(writes.len(), 3);
    assert!(writes[0].1.contains("/issues/35/comments"));
}

#[test]
fn recorded_scenarios() {
    type Case = (&'static str, fn(&mut Replay), String);
    let none = "no operator command after observed push";
    let evidence = format!(
        "command=https://github.com/{REPO}/pull/34#issuecomment-1 at={COMMAND} human-text=false push={PUSH}"
    );
    let cases: Vec<Case> = vec![
        ("after push", |_| {}, candidate(false)),
        (
            "human-text",
            |r| comments(r)[0]["body"] = json!("/promote --human-text"),
            candidate(true),
        ),
        (
            "before push",
            |r| {
                comments(r)[0]["created_at"] = json!("2026-10-21T00:00:00Z");
                comments(r)[0]["updated_at"] = json!("2026-10-21T00:00:00Z");
            },
            hold(&format!(
                "stale command=https://github.com/{REPO}/pull/34#issuecomment-1 at=2026-10-21T00:00:00Z push={PUSH}"
            )),
        ),
        (
            "review only",
            |r| {
                *comments(r) = json!([]);
                *reviews(r) = json!([{"id": 5, "user": {"login":"cgwalters"}, "state":"APPROVED", "submitted_at":COMMAND, "commit_id":HEAD}]);
            },
            hold(none),
        ),
        (
            "other author",
            |r| comments(r)[0]["user"]["login"] = json!("visitor"),
            hold(none),
        ),
        (
            "quoted",
            |r| comments(r)[0]["body"] = json!("> /promote"),
            hold(none),
        ),
        (
            "fenced",
            |r| comments(r)[0]["body"] = json!("```text\n/promote\n```"),
            hold(none),
        ),
        (
            "HTML",
            |r| comments(r)[0]["body"] = json!("<!--\n/promote\n-->"),
            hold(none),
        ),
        (
            "multiline link title",
            |r| comments(r)[0]["body"] = json!("[example](https://example.com \"\n/promote\n\")"),
            hold(none),
        ),
        (
            "prose and command",
            |r| comments(r)[0]["body"] = json!("Please proceed.\n\n/promote"),
            hold(none),
        ),
        (
            "indented code",
            |r| comments(r)[0]["body"] = json!("    /promote"),
            hold(none),
        ),
        (
            "edited",
            |r| comments(r)[0]["updated_at"] = json!("2026-10-24T00:00:00Z"),
            hold("edited operator comment has unverifiable authorship"),
        ),
        ("draft", |r| pull(r)["draft"] = json!(true), hold("draft")),
        (
            "needs-human",
            |r| pull(r)["labels"] = json!([{"name":"Needs-Human"}]),
            hold("needs-human"),
        ),
        (
            "missing activity",
            |r| *activity(r) = json!([]),
            hold("missing branch activity"),
        ),
        ("missing comments", |r| *comments(r) = json!([]), hold(none)),
        (
            "missing author",
            |r| comments(r)[0]["user"] = Value::Null,
            hold("missing comment author"),
        ),
        (
            "out of order comments",
            |r| {
                let mut old = comments(r)[0].clone();
                old["id"] = json!(2);
                old["created_at"] = json!(PUSH);
                comments(r).as_array_mut().unwrap().push(old);
            },
            hold("out-of-order comments"),
        ),
        (
            "comment posted during the pass",
            |r| {
                let mut late = comments(r)[0].clone();
                late["id"] = json!(2);
                late["created_at"] = json!(AFTER_NOW);
                late["updated_at"] = json!(AFTER_NOW);
                late["body"] = json!("/promote --human-text");
                comments(r).as_array_mut().unwrap().push(late);
            },
            candidate(false),
        ),
        (
            "other comment posted during the pass",
            |r| {
                let mut late = comments(r)[0].clone();
                late["id"] = json!(2);
                late["created_at"] = json!(AFTER_NOW);
                late["updated_at"] = json!(AFTER_NOW);
                late["user"]["login"] = json!("someone-else");
                late["body"] = json!("LGTM");
                comments(r).as_array_mut().unwrap().push(late);
            },
            candidate(false),
        ),
        (
            "command posted during the pass",
            |r| {
                comments(r)[0]["created_at"] = json!(AFTER_NOW);
                comments(r)[0]["updated_at"] = json!(AFTER_NOW);
            },
            hold(none),
        ),
        (
            "ambiguous command",
            |r| comments(r)[0]["body"] = json!("/promote\n/promote --human-text"),
            hold("ambiguous command lines"),
        ),
        (
            "simultaneous push",
            |r| {
                comments(r)[0]["created_at"] = json!(PUSH);
                comments(r)[0]["updated_at"] = json!(PUSH);
            },
            hold("command and push have ambiguous ordering"),
        ),
    ];
    let config = Config::parse(CONFIG).unwrap();
    for (name, edit, expected) in cases {
        let mut replay = scenario();
        edit(&mut replay);
        sync_metadata(&mut replay);
        let (result, _) = run(replay, &config);
        assert_eq!(result.unwrap(), [expected, REMAINING.into()], "{name}");
    }
    for state in ["DISMISSED", "CHANGES_REQUESTED"] {
        let mut replay = scenario();
        *reviews(&mut replay) = json!([{"id":5,"user":{"login":"cgwalters"},"state":state,"submitted_at":"2026-10-24T00:00:00Z"}]);
        let reason = if state == "DISMISSED" {
            "operator dismissal has no proved cancellation time"
        } else {
            "operator change request cancels command"
        };
        assert_eq!(
            run(replay, &config).0.unwrap(),
            [hold(&format!("{evidence}: {reason}")), REMAINING.into()]
        );
    }
}

/// A synthetic live client over a scenario, not a recorded observation: a
/// 404 answer is the live client's typed absence, a read of `refuse` its
/// authentication failure, and a write is counted and refused.
struct Live<'a> {
    replay: &'a Replay,
    refuse: Option<&'a str>,
    writes: Cell<usize>,
}

impl Rest for Live<'_> {
    fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<RestResponse> {
        if self
            .refuse
            .is_some_and(|path| url == format!("{API}{path}"))
        {
            return Err(anyhow::Error::from(crate::github::AuthenticationRequired)
                .context(format!("GET {url}: GitHub HTTP status 401")));
        }
        let response = self.replay.get(url, validator)?;
        if response.status == 404 {
            return Err(anyhow::Error::from(crate::github::NotFound)
                .context(format!("GET {url}: GitHub HTTP status 404")));
        }
        Ok(response)
    }
    fn send(&self, _: &str, _: &str, _: &Value) -> Result<(u16, Value)> {
        self.writes.set(self.writes.get() + 1);
        anyhow::bail!("mutation attempted")
    }
}

impl Transport for Live<'_> {
    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        self.replay.graphql(query, variables)
    }
}

/// Previews `replay` through [`Live`] and the CLI's recording, then replays
/// that recording at the same clock: both decisions, and the recording.
fn round_trip(
    replay: &Replay,
    config: &Config,
    refuse: Option<&str>,
) -> (Result<Vec<String>>, Result<Vec<String>>, Value) {
    let live = Live {
        replay,
        refuse,
        writes: Cell::new(0),
    };
    let recorder = crate::pass::Recorder::new(&live);
    let recorded = preview(&recorder, config, replay.now);
    assert_eq!(live.writes.get(), 0);
    let fixture: Value =
        serde_json::from_str(&recording(&recorder.fixture(replay.now).unwrap()).unwrap()).unwrap();
    let (replayed, _) = run(Replay::from_json(&fixture).unwrap(), config);
    (recorded, replayed, fixture)
}

/// The policy scan's optional repository, recorded as absent (404).
const ABSENT_SCAN: &str = "repos/composefs/.github/contents";

fn recorded_answer<'a>(fixture: &'a Value, path: &str) -> Option<&'a Value> {
    let url = format!("{API}{path}");
    fixture["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["request"]["get"] == url)
        .map(|e| &e["answer"])
}

#[test]
fn recording_replays_the_live_decision() {
    type Case = (&'static str, fn() -> Replay, bool, String);
    let cases: Vec<Case> = vec![
        ("bot-ok", scenario, false, candidate(false)),
        ("human-text", human_scenario, false, human_candidate()),
        (
            "human-text held",
            || {
                let mut replay = human_scenario();
                text_evidence(&mut replay)["editor"] = json!({"login":"visitor"});
                replay
            },
            false,
            policy_hold("needs-text: last body editor is not the operator or is missing"),
        ),
        (
            "policy missing",
            || {
                let mut replay = scenario();
                exact(&mut replay, RECORD)["answer"]["status"] = json!(404);
                replay
            },
            false,
            policy_hold(
                "policy missing: no record at cgwalters-forge/tracker:upstream-policy/composefs/composefs-rs.md",
            ),
        ),
        (
            "drafted after approval",
            || {
                let mut replay = scenario();
                *comments(&mut replay) = json!([]);
                sync_metadata(&mut replay);
                *reviews(&mut replay) = json!([{"id":5,"user":{"login":"cgwalters"},"state":"APPROVED","submitted_at":COMMAND,"commit_id":HEAD}]);
                pull(&mut replay)["draft"] = json!(true);
                timeline(
                    &mut replay,
                    json!([{"event":"convert_to_draft","created_at":"2026-10-24T00:00:00Z"}]),
                );
                replay
            },
            true,
            hold("no operator command or approval after observed push"),
        ),
    ];
    for (name, scenario, on_approval, expected) in cases {
        let mut config = Config::parse(CONFIG).unwrap();
        config.promote.as_mut().unwrap().on_approval = on_approval;
        let replay = scenario();
        let (recorded, replayed, fixture) = round_trip(&replay, &config, None);
        let expected = vec![expected, REMAINING.into()];
        assert_eq!(recorded.unwrap(), expected, "{name}");
        assert_eq!(replayed.unwrap(), expected, "{name}");
        // Typed absence of a missing record, or of an optional scan source
        // once the record is read; the approval hold comes before both.
        let absent = if name == "policy missing" {
            RECORD
        } else {
            ABSENT_SCAN
        };
        if !on_approval {
            assert_eq!(
                recorded_answer(&fixture, absent),
                Some(&json!({"absent":true})),
                "{name}"
            );
        }
    }
}

/// A transport or authentication failure is neither absence nor recorded:
/// its replay fails on the unrecorded read instead of passing a gate.
#[test]
fn recording_keeps_no_failure() {
    let config = Config::parse(CONFIG).unwrap();
    // A tree of the record's history, read after the policy scan.
    let tree = format!("{TRACKER}/git/trees/{}", "2".repeat(40));
    let (recorded, replayed, fixture) = round_trip(&scenario(), &config, Some(&tree));
    let recorded = recorded.unwrap();
    assert!(recorded[0].starts_with("hold promote"), "{recorded:?}");
    assert!(recorded[0].contains("status 401"), "{recorded:?}");
    assert_eq!(recorded_answer(&fixture, &tree), None);
    // Every kept REST answer is a response or typed absence, never a failure.
    for e in fixture["requests"].as_array().unwrap() {
        let answer = &e["answer"];
        assert!(answer.get("error").is_none(), "{e}");
        if e["request"]["get"].is_string() {
            assert!(
                answer["status"].is_u64() || *answer == json!({"absent":true}),
                "{e}"
            );
        }
    }
    let replayed = replayed.unwrap();
    assert!(
        replayed[0].contains("the replay did not record"),
        "{replayed:?}"
    );
    // Replay itself gives back the live client's type, not a status.
    let replay = Replay::from_json(&fixture).unwrap();
    let Err(error) = replay.get(&format!("{API}{ABSENT_SCAN}"), None) else {
        panic!("recorded absence replayed as a response");
    };
    assert!(error.is::<crate::github::NotFound>(), "{error:#}");
}

#[test]
fn on_approval_accepts_a_current_head_approval_after_the_push() {
    type Case = (&'static str, fn(&mut Replay), Option<&'static str>);
    let none = "no operator command or approval after observed push";
    let approve = |r: &mut Replay| {
        *comments(r) = json!([]);
        *reviews(r) = json!([{"id":5,"user":{"login":"cgwalters"},"state":"APPROVED","submitted_at":COMMAND,"commit_id":HEAD}]);
        pull(r)["draft"] = json!(true);
        timeline(r, json!([{"event": "labeled", "created_at": PUSH}]));
    };
    // Draft, ready at the push, and converted to draft again at `at`.
    fn drafted(r: &mut Replay, at: &str) {
        r.requests.pop();
        timeline(
            r,
            json!([{"event": "convert_to_draft", "created_at": "2026-10-22T00:00:00Z"}, {"event": "ready_for_review", "created_at": PUSH}, {"event": "convert_to_draft", "created_at": at}]),
        );
    }
    let cases: Vec<Case> = vec![
        ("approved draft", |_| {}, None),
        // Approving a ready fork PR may mean merging it into the fork alone.
        ("ready", |r| pull(r)["draft"] = json!(false), Some(none)),
        // ... and must not count once the PR is converted to draft later.
        (
            "ready, approved, then draft",
            |r| drafted(r, "2026-10-24T00:00:00Z"),
            Some(none),
        ),
        (
            "draft before approval",
            |r| drafted(r, "2026-10-22T12:00:00Z"),
            None,
        ),
        (
            "simultaneous draft",
            |r| drafted(r, COMMAND),
            Some("approval and draft conversion have ambiguous ordering"),
        ),
        (
            "stale command",
            |r| {
                *comments(r) = json!([{"id": 1, "user": {"login": "cgwalters"}, "created_at": "2026-10-21T00:00:00Z", "updated_at": "2026-10-21T00:00:00Z", "body": "/promote"}]);
            },
            None,
        ),
        (
            "comment-only review after",
            |r| {
                reviews(r).as_array_mut().unwrap().push(json!({"id":6,"user":{"login":"cgwalters"},"state":"COMMENTED","submitted_at":"2026-10-24T00:00:00Z","commit_id":HEAD}));
            },
            None,
        ),
        (
            "command wins",
            |r| {
                *comments(r) = json!([{"id": 1, "user": {"login": "cgwalters"}, "created_at": COMMAND, "updated_at": COMMAND, "body": "/promote"}]);
            },
            Some("command"),
        ),
        (
            "before push",
            |r| reviews(r)[0]["submitted_at"] = json!("2026-10-21T00:00:00Z"),
            Some(none),
        ),
        (
            "simultaneous push",
            |r| reviews(r)[0]["submitted_at"] = json!(PUSH),
            Some("approval and push have ambiguous ordering"),
        ),
        (
            "old head",
            |r| reviews(r)[0]["commit_id"] = json!("a".repeat(40)),
            Some(none),
        ),
        (
            "other reviewer",
            |r| reviews(r)[0]["user"]["login"] = json!("visitor"),
            Some(none),
        ),
        (
            "later change request",
            |r| {
                reviews(r).as_array_mut().unwrap().push(json!({"id":6,"user":{"login":"cgwalters"},"state":"CHANGES_REQUESTED","submitted_at":"2026-10-24T00:00:00Z","commit_id":HEAD}));
            },
            Some(none),
        ),
    ];
    let mut config = Config::parse(CONFIG).unwrap();
    config.promote.as_mut().unwrap().on_approval = true;
    let review = format!("https://github.com/{REPO}/pull/34#pullrequestreview-5");
    for (name, edit, held) in cases {
        let mut replay = scenario();
        approve(&mut replay);
        edit(&mut replay);
        sync_metadata(&mut replay);
        let (result, _) = run(replay, &config);
        let expected = match held {
            None => approved_candidate().replace(
                &format!("https://github.com/{REPO}/pull/34#issuecomment-1"),
                &review,
            ),
            Some("command") => approved_candidate(),
            Some(reason) => hold(reason),
        };
        assert_eq!(result.unwrap(), [expected, REMAINING.into()], "{name}");
    }
    // Off, the same approval is no trigger and a draft still holds.
    let config = Config::parse(CONFIG).unwrap();
    let mut replay = scenario();
    approve(&mut replay);
    sync_metadata(&mut replay);
    assert_eq!(
        run(replay, &config).0.unwrap(),
        [hold("draft"), REMAINING.into()]
    );
    // Publication of an approved draft without a command, still as a draft.
    let (mut forge, mut config) = publication();
    config.promote.as_mut().unwrap().on_approval = true;
    *comments(&mut forge.replay) = json!([]);
    sync_metadata(&mut forge.replay);
    pull(&mut forge.replay)["draft"] = json!(true);
    forge.fresh["draft"] = json!(true);
    timeline(&mut forge.replay, json!([]));
    let lines = apply(&forge, &config, forge.replay.now, 3).unwrap();
    assert!(lines[0].starts_with(&format!(
        "promoted {REPO}#34 -> https://github.com/composefs/composefs-rs/pull/70 head={HEAD}"
    )));
    let writes = forge.writes.borrow();
    let created = writes
        .iter()
        .find(|(method, url, _)| method == "POST" && url.ends_with("composefs-rs/pulls"))
        .unwrap();
    assert_eq!(created.2["draft"], true);
}

#[test]
fn authenticated_edit_evidence_is_required_even_with_matching_rest_seconds() {
    let config = Config::parse(CONFIG).unwrap();
    for failure in [
        "same-second edit",
        "missing edit time",
        "missing editor",
        "missing node",
        "wrong identity",
        "unreadable",
        "truncated",
    ] {
        let mut replay = scenario();
        match failure {
            "same-second edit" => {
                comment_metadata(&mut replay)[0]["lastEditedAt"] = json!(COMMAND);
                comment_metadata(&mut replay)[0]["editor"] = json!({"login":"visitor"});
            }
            "missing edit time" => {
                comment_metadata(&mut replay)[0]
                    .as_object_mut()
                    .unwrap()
                    .remove("lastEditedAt");
            }
            "missing editor" => {
                comment_metadata(&mut replay)[0]
                    .as_object_mut()
                    .unwrap()
                    .remove("editor");
            }
            "missing node" => *comment_metadata(&mut replay) = json!([]),
            "wrong identity" => {
                comment_metadata(&mut replay)[0]["url"] =
                    json!("https://github.com/other/repo/pull/34#issuecomment-1")
            }
            _ => {
                let e = replay
                    .requests
                    .iter_mut()
                    .find(|e| e["request"]["variables"]["number"] == 34)
                    .unwrap();
                if failure == "unreadable" {
                    e["answer"] = json!({"errors":[{"message":"unavailable"}]});
                } else {
                    e["answer"]["data"]["repository"]["pullRequest"]["comments"]["pageInfo"]["hasNextPage"] =
                        json!(true);
                }
            }
        }
        let lines = run(replay, &config).0.unwrap();
        assert!(lines[0].starts_with("hold promote"), "{failure}: {lines:?}");
        if failure == "same-second edit" {
            assert!(lines[0].contains("edited operator comment has unverifiable authorship"));
        }
    }
}

#[test]
fn malformed_review_pagination_cannot_hide_a_cancellation() {
    let config = Config::parse(CONFIG).unwrap();
    for link in [
        "<https://api.github.com/next>;rel=\"next\"",
        "<https://api.github.com/next>; rel=\"next\"; junk",
        "<https://api.github.com/next>; rel=\"next prev\"",
        "garbage; rel=\"last\"",
    ] {
        let mut replay = scenario();
        // The first spelling is valid; the other forms must fail closed. None
        // may silently turn an incomplete review list into authorization.
        entry(&mut replay, "/pulls/34/reviews?")["answer"]["link"] = json!(link);
        let lines = run(replay, &config).0.unwrap();
        assert!(lines[0].starts_with("hold promote"), "{link}: {lines:?}");
    }
}

#[test]
fn force_push_back_to_old_oid_needs_a_new_command() {
    let config = Config::parse(CONFIG).unwrap();
    for (pushed, expected) in [
        (
            "2026-10-22T12:00:00Z",
            candidate(false).replace(PUSH, "2026-10-22T12:00:00Z"),
        ),
        (
            "2026-10-24T00:00:00Z",
            hold(&format!(
                "stale command=https://github.com/{REPO}/pull/34#issuecomment-1 at={COMMAND} push=2026-10-24T00:00:00Z"
            )),
        ),
    ] {
        let mut replay = scenario();
        away_and_back(&mut replay, pushed);
        assert_eq!(
            run(replay, &config).0.unwrap(),
            [expected, REMAINING.into()]
        );
    }
    // A review of the head's first push may show the base from before this
    // move; pushing the same head again does not settle it.
    let mut replay = scenario();
    away_and_back(&mut replay, STALE);
    let selected = pull(&mut replay).clone();
    base_evidence(&mut replay, &selected, "2026-10-22T09:00:00Z", None);
    let lines = run(replay, &config).0.unwrap();
    assert!(
        lines[0].contains("moved after the PR's head was pushed"),
        "{lines:?}"
    );
}

/// The head branch force-pushed away at 06:00 and back to `HEAD` at `pushed`.
fn away_and_back(replay: &mut Replay, pushed: &str) {
    let original = activity(replay)[0].clone();
    let mut away = original.clone();
    away["activity_type"] = json!("force_push");
    away["timestamp"] = json!("2026-10-22T06:00:00Z");
    away["before"] = json!(HEAD);
    away["after"] = json!("a".repeat(40));
    let mut back = away.clone();
    back["timestamp"] = json!(pushed);
    back["before"] = json!("a".repeat(40));
    back["after"] = json!(HEAD);
    *activity(replay) = json!([back, away, original]);
}

#[test]
fn human_text_uses_the_pusher_returning_to_an_old_oid() {
    let config = Config::parse(CONFIG).unwrap();
    let pushed = "2026-10-22T12:00:00Z";
    for pusher in [Some("cgwalters"), Some("cgwalters-bot"), None] {
        let mut replay = human_scenario();
        let original = activity(&mut replay)[0].clone();
        let mut away = original.clone();
        away["activity_type"] = json!("force_push");
        away["timestamp"] = json!("2026-10-22T06:00:00Z");
        away["before"] = json!(HEAD);
        away["after"] = json!("a".repeat(40));
        let mut back = away.clone();
        back["timestamp"] = json!(pushed);
        back["before"] = json!("a".repeat(40));
        back["after"] = json!(HEAD);
        back["actor"] = pusher.map_or(Value::Null, |login| json!({"login":login}));
        *activity(&mut replay) = json!([back, away, original]);
        let expected = if pusher == Some("cgwalters") {
            human_candidate().replace(PUSH, pushed)
        } else {
            policy_hold("needs-text: current-head pusher is not the operator or is missing")
        };
        assert_eq!(
            run(replay, &config).0.unwrap(),
            [expected, REMAINING.into()]
        );
    }
}

#[test]
fn incomplete_or_unreadable_is_never_empty_success() {
    let config = Config::parse(CONFIG).unwrap();
    for needle in [
        "pulls?state=open",
        "/issues/34/comments?",
        "activity?ref=refs%2Fheads%2Fdispatch%2Fimplement%2Fagent-run-39714560993",
    ] {
        for failure in ["status", "link", "full", "missing"] {
            let mut replay = scenario();
            let entry = entry(&mut replay, needle);
            match failure {
                "status" => entry["answer"]["status"] = json!(403),
                "link" => {
                    entry["answer"]["link"] = json!("<https://attacker.invalid/>; rel=\"next\"")
                }
                "full" => {
                    let row = entry["answer"]["body"][0].clone();
                    entry["answer"]["body"] = vec![row; PAGE_SIZE].into();
                }
                _ => entry["answer"]["body"] = Value::Null,
            }
            let (result, forge) = run(replay, &config);
            if needle == "pulls?state=open" {
                assert!(result.is_err(), "{failure}");
            } else {
                assert!(result.unwrap()[0].starts_with("hold promote"), "{failure}");
            }
            assert!(forge.reads.borrow().iter().all(|u| u.starts_with(API)));
        }
    }
    let mut replay = scenario();
    for entry in &mut replay.requests {
        if entry["request"]["get"] == format!("{API}repos/{REPO}") {
            entry["answer"]["body"]["parent"]["full_name"] = json!("other/repo");
            entry["answer"]["body"]["source"]["full_name"] = json!("other/repo");
        }
    }
    assert!(
        format!("{:#}", run(replay, &config).0.unwrap_err()).contains("disagrees with fork parent")
    );
}

#[test]
fn promotion_targets_require_metadata_and_the_actual_parent() {
    for (fork, origin, topics, parent, legacy, expected) in [
        (
            true,
            "fork",
            json!(["bot-midstream"]),
            "upstream/project",
            false,
            "selected",
        ),
        (
            true,
            "owned",
            json!(["bot-midstream"]),
            "upstream/project",
            false,
            "skip",
        ),
        (true, "fork", json!([]), "upstream/project", true, "skip"),
        (
            true,
            "fork",
            json!(["bot-midstream"]),
            "upstream/project",
            true,
            "selected",
        ),
        (true, "owned", json!([]), "other/project", true, "disagrees"),
        (
            false,
            "fork",
            json!(["bot-midstream"]),
            "upstream/project",
            false,
            "GitHub fork",
        ),
        (
            false,
            "owned",
            json!([]),
            "upstream/project",
            true,
            "GitHub fork",
        ),
        (
            true,
            "fork",
            json!(["bot-midstream"]),
            "other/project",
            true,
            "disagrees",
        ),
    ] {
        let metadata = json!({"full_name":"team/project", "fork":fork,
            "custom_properties":{"origin":origin}, "topics":topics,
            "parent":{"full_name":parent,"default_branch":"trunk"}});
        let hint = pass::promote::Fork {
            upstream: "upstream/project".into(),
            base: "release".into(),
        };
        let result = target(&metadata, "team/project", legacy.then_some(&hint));
        match expected {
            "selected" => {
                let target = result.unwrap().unwrap();
                assert_eq!(target.upstream, parent);
                assert_eq!(target.base, if legacy { "release" } else { "trunk" });
            }
            "skip" => assert!(result.unwrap().is_none()),
            error => assert!(format!("{:#}", result.unwrap_err()).contains(error)),
        }
    }
}

#[test]
fn metadata_discovery_does_not_need_static_fork_entries() {
    for (origin, topic, fork, expected) in [
        ("fork", true, true, "selected"),
        ("fork", true, true, "selected after deferral"),
        ("owned", true, true, "skip"),
        ("fork", false, true, "skip"),
        ("fork", true, false, "error"),
    ] {
        let mut value: Value = serde_json::from_str(CONFIG).unwrap();
        value["promote"]["forks"] = json!({});
        value["midstream"] = json!({"owner":"cgwalters-forge","topic":"bot-midstream"});
        value["pr"] = json!({"fixPools":["claude"]});
        let mut config = Config::parse(&value.to_string()).unwrap();
        assert!(enabled(&config));
        let mut replay = scenario();
        let metadata = json!({"full_name":REPO,"fork":fork,
            "custom_properties":{"origin":origin},
            "topics":if topic {json!(["bot-midstream"])} else {json!([])},
            "parent":{"full_name":"composefs/composefs-rs","default_branch":"trunk"}});
        *body(&mut replay, &format!("repos/{REPO}")) = metadata.clone();
        let mut inventory = vec![metadata.clone()];
        if expected == "selected after deferral" {
            let name = "cgwalters-forge/another-fork";
            let mut unread = metadata;
            unread["full_name"] = json!(name);
            inventory.push(unread);
            config.deferred_midstreams.insert(name.into());
            // No detail response for the deferred fork is recorded.
        }
        replay.requests.push(json!({"request":{"get":format!("{API}orgs/cgwalters-forge/repos?type=public&per_page=100")},
            "answer":{"status":200,"link":null,"body":inventory}}));
        let result = targets(&replay, &config);
        match expected {
            "selected" | "selected after deferral" => {
                let found = result.unwrap();
                assert_eq!(found.len(), 1);
                assert_eq!(found[REPO].base, "trunk");
            }
            "skip" => assert!(result.unwrap().is_empty()),
            _ => assert!(format!("{:#}", result.unwrap_err()).contains("GitHub fork")),
        }
    }
}

#[test]
fn complete_pagination_and_stable_order() {
    let mut replay = scenario();
    let first = entry(&mut replay, "pulls?state=open").clone();
    let mut second = first.clone();
    let url = first["request"]["get"].as_str().unwrap();
    second["request"]["get"] = json!(url.replace("&page=1", "&page=2"));
    // Two observed PRs, returned in reverse numeric order across pages.
    let observed: Value = serde_json::from_str(FIXTURE).unwrap();
    let p9 = observed["requests"][1]["answer"]["body"][0].clone();
    second["answer"]["body"] = json!([p9]);
    entry(&mut replay, "pulls?state=open")["answer"]["link"] = json!(format!(
        "<{}>; rel=\"next\"",
        second["request"]["get"].as_str().unwrap()
    ));
    replay.requests.push(second);
    let config = Config::parse(CONFIG).unwrap();
    assert_eq!(run(replay, &config).0.unwrap(), ["hold promote cgwalters-forge/composefs-rs#9 head=821891d51ce3f1130fd8a3cbfe440e644389c50c command=unverified: draft".into(), candidate(false), REMAINING.into()]);
}

#[test]
fn off_reads_nothing() {
    for promote in [None, Some(json!({"forks":{}}))] {
        let mut value: Value = serde_json::from_str(CONFIG).unwrap();
        value.as_object_mut().unwrap().remove("promote");
        if let Some(promote) = promote {
            value["promote"] = promote;
        }
        let config = Config::parse(&value.to_string()).unwrap();
        let (result, forge) = run(scenario(), &config);
        assert_eq!(result.unwrap(), ["promote: off"]);
        assert!(forge.reads.borrow().is_empty());
    }
}

#[test]
fn identity_and_activity_fail_closed() {
    type Case = (&'static str, fn(&mut Replay), &'static str);
    let config = Config::parse(CONFIG).unwrap();
    let cases: &[Case] = &[
        (
            "head branch",
            |r| pull(r)["head"]["ref"] = json!("../../escape?query"),
            "invalid branch",
        ),
        (
            "head repository",
            |r| pull(r)["head"]["repo"]["full_name"] = json!("bad/path/extra"),
            "invalid repository",
        ),
        (
            "head owner",
            |r| pull(r)["head"]["repo"]["owner"]["login"] = json!("visitor"),
            "head owner mismatch",
        ),
        (
            "branch prefix",
            |r| pull(r)["head"]["ref"] = json!("main"),
            "not a bot-owned branch",
        ),
        (
            "author",
            |r| pull(r)["user"]["login"] = json!("visitor"),
            "not bot-authored",
        ),
        (
            "activity head",
            |r| activity(r)[0]["after"] = json!("f".repeat(40)),
            "ambiguous or out-of-order branch activity",
        ),
        (
            "activity branch",
            |r| activity(r)[0]["ref"] = json!("refs/heads/other"),
            "ambiguous or out-of-order branch activity",
        ),
        (
            "activity chain",
            |r| activity(r)[0]["before"] = json!("f".repeat(40)),
            "incomplete branch activity",
        ),
        (
            "activity order",
            |r| {
                let mut pushed = activity(r)[0].clone();
                pushed["before"] = pushed["after"].clone();
                pushed["activity_type"] = json!("push");
                pushed["timestamp"] = json!("2026-10-22T00:00:00Z");
                activity(r).as_array_mut().unwrap().insert(0, pushed);
            },
            "ambiguous or out-of-order branch activity",
        ),
    ];
    for (name, edit, reason) in cases {
        let mut replay = scenario();
        edit(&mut replay);
        let (result, forge) = run(replay, &config);
        let line = &result.unwrap()[0];
        assert!(
            line.starts_with("hold promote") && line.contains(reason),
            "{name}: {line}"
        );
        assert!(
            forge
                .reads
                .borrow()
                .iter()
                .all(|u| !u.contains("escape") && !u.contains("bad/path"))
        );
    }
}

#[test]
fn reviews_cancel_but_never_trigger_or_restore_permission() {
    let config = Config::parse(CONFIG).unwrap();
    for (author, state, submitted, cancelled) in [
        ("cgwalters", "APPROVED", "2026-10-24T00:00:00Z", false),
        ("cgwalters", "COMMENTED", "2026-10-24T00:00:00Z", false),
        (
            "visitor",
            "CHANGES_REQUESTED",
            "2026-10-24T00:00:00Z",
            false,
        ),
        (
            "cgwalters",
            "CHANGES_REQUESTED",
            "2026-10-22T12:00:00Z",
            false,
        ),
        ("cgwalters", "CHANGES_REQUESTED", COMMAND, true),
    ] {
        let mut replay = scenario();
        *reviews(&mut replay) =
            json!([{"id":5,"user":{"login":author},"state":state,"submitted_at":submitted}]);
        let lines = run(replay, &config).0.unwrap();
        if cancelled {
            assert!(lines[0].contains("operator change request cancels command"));
        } else {
            assert_eq!(lines, [candidate(false), REMAINING.into()]);
        }
    }
    let mut replay = scenario();
    *reviews(&mut replay) = json!([
        {"id":5,"user":{"login":"cgwalters"},"state":"CHANGES_REQUESTED","submitted_at":"2026-10-24T00:00:00Z"},
        {"id":6,"user":{"login":"cgwalters"},"state":"APPROVED","submitted_at":"2026-10-25T00:00:00Z"}
    ]);
    assert!(run(replay, &config).0.unwrap()[0].contains("operator change request cancels command"));
}

#[test]
fn comments_and_activity_paginate_completely_or_hit_the_bound() {
    let config = Config::parse(CONFIG).unwrap();
    for needle in [
        "/issues/34/comments?",
        "activity?ref=refs%2Fheads%2Fdispatch%2Fimplement%2Fagent-run-39714560993",
    ] {
        let mut replay = scenario();
        if needle.starts_with("activity") {
            let mut pushed = activity(&mut replay)[0].clone();
            pushed["before"] = pushed["after"].clone();
            pushed["activity_type"] = json!("push");
            pushed["timestamp"] = json!("2026-10-22T12:00:00Z");
            activity(&mut replay)
                .as_array_mut()
                .unwrap()
                .insert(0, pushed);
        } else {
            let mut earlier = comments(&mut replay)[0].clone();
            earlier["id"] = json!(2);
            earlier["user"]["login"] = json!("visitor");
            earlier["created_at"] = json!(PUSH);
            comments(&mut replay)
                .as_array_mut()
                .unwrap()
                .insert(0, earlier);
            sync_metadata(&mut replay);
        }
        let first = entry(&mut replay, needle);
        let last = first["answer"]["body"]
            .as_array_mut()
            .unwrap()
            .pop()
            .unwrap();
        let mut second = first.clone();
        second["request"]["get"] = json!(
            first["request"]["get"]
                .as_str()
                .unwrap()
                .replace("&page=1", "&page=2")
                .replace("?per_page=100&page=1", "?per_page=100&page=2")
        );
        second["answer"]["body"] = json!([last]);
        first["answer"]["link"] = json!(format!(
            "<{}>; rel=\"next\"",
            second["request"]["get"].as_str().unwrap()
        ));
        replay.requests.push(second);
        let expected = if needle.starts_with("activity") {
            candidate(false).replace(PUSH, "2026-10-22T12:00:00Z")
        } else {
            candidate(false)
        };
        assert_eq!(
            run(replay, &config).0.unwrap(),
            [expected, REMAINING.into()]
        );
    }
    let mut replay = scenario();
    let mut page = entry(&mut replay, "pulls?state=open").clone();
    entry(&mut replay, "pulls?state=open")["answer"]["link"] =
        json!("<https://api.github.com/next>; rel=\"next\"");
    page["answer"]["link"] = json!("<https://api.github.com/next>; rel=\"next\"");
    let first_url = page["request"]["get"].as_str().unwrap().to_owned();
    for n in 2..=MAX_PAGES {
        page["request"]["get"] = json!(first_url.replace("&page=1", &format!("&page={n}")));
        replay.requests.push(page.clone());
    }
    assert_eq!(
        run(replay, &config).0.unwrap_err().to_string(),
        "listing exceeds 10 pages"
    );
}

/// The one-time body repair's forge: the scenario's reads, a PR read just
/// before a write that may have changed, and the edits it answers.
struct RepairForge {
    replay: Replay,
    fresh: Value,
    writer: &'static str,
    writes: RefCell<Vec<(String, String, Value)>>,
}

impl Rest for RepairForge {
    fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<RestResponse> {
        let body = if url == format!("{API}user") {
            json!({"login":self.writer})
        } else if url == format!("{API}repos/{REPO}/pulls/34") {
            self.fresh.clone()
        } else {
            return self.replay.get(url, validator);
        };
        Ok(RestResponse {
            status: 200,
            body,
            etag: None,
            last_modified: None,
            link: None,
        })
    }

    fn send(&self, method: &str, url: &str, body: &Value) -> Result<(u16, Value)> {
        self.writes
            .borrow_mut()
            .push((method.into(), url.into(), body.clone()));
        let mut edited = self.fresh.clone();
        edited["body"] = body["body"].clone();
        Ok((200, edited))
    }
}

impl Transport for RepairForge {
    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        self.replay.graphql(query, variables)
    }
}

#[test]
fn repair_bodies_previews_applies_within_caps_and_is_idempotent() {
    const BEFORE: &str = "Work.\n\nFixes #31\nPart of cgwalters-forge/tracker#12";
    let after = format!("Work.\n\nFixes https://github.com/{REPO}/issues/31");
    let change = format!(
        "before={} after={}",
        json!(BEFORE),
        serde_json::to_string(&after).unwrap()
    );
    let config = Config::parse(CONFIG).unwrap();
    let forge = |body: &str, edit: fn(&mut Value)| {
        let mut replay = scenario();
        pull(&mut replay)["draft"] = json!(true);
        pull(&mut replay)["body"] = json!(body);
        edit(pull(&mut replay));
        let fresh = pull(&mut replay).clone();
        RepairForge {
            replay,
            fresh,
            writer: "cgwalters-bot",
            writes: RefCell::new(vec![]),
        }
    };
    type Case = (
        &'static str,
        String,
        fn(&mut Value),
        Option<usize>,
        String,
        usize,
    );
    let cases: Vec<Case> = vec![
        (
            "preview",
            BEFORE.into(),
            |_| {},
            None,
            format!("would repair {REPO}#34: {change}"),
            0,
        ),
        (
            "cap",
            BEFORE.into(),
            |_| {},
            Some(0),
            format!("held by --max-writes: repair {REPO}#34: {change}"),
            0,
        ),
        (
            "apply",
            BEFORE.into(),
            |_| {},
            Some(1),
            format!("repaired {REPO}#34: {change}"),
            1,
        ),
        (
            "idempotent",
            after.clone(),
            |_| {},
            Some(1),
            format!("repair {REPO}#34: unchanged"),
            0,
        ),
        (
            "two source issues",
            "Work.\n\nPart of #31\nPart of #32".into(),
            |_| {},
            Some(1),
            format!(
                "repair {REPO}#34: held for manual repair: source lines name 2 fork issues; which is the source is for a person"
            ),
            0,
        ),
        (
            "substantive prose",
            "Builds on #30.\n\nFixes #31".into(),
            |_| {},
            Some(1),
            format!(
                "repair {REPO}#34: held for manual repair: text has a bare #N reference that changes repository upstream"
            ),
            0,
        ),
        (
            "title",
            BEFORE.into(),
            |p| p["title"] = json!("Implement #31"),
            Some(1),
            format!(
                "repair {REPO}#34: held for manual repair: text has a bare #N reference that changes repository upstream"
            ),
            0,
        ),
    ];
    for (name, body, edit, max_writes, expected, writes) in cases {
        let forge = forge(&body, edit);
        let lines = repair(&forge, &config, max_writes).unwrap();
        assert_eq!(lines, [expected], "{name}");
        let sent = forge.writes.borrow();
        assert_eq!(sent.len(), writes, "{name}");
        if writes > 0 {
            assert_eq!(sent[0].0, "PATCH");
            assert_eq!(sent[0].1, format!("{API}repos/{REPO}/pulls/34"));
            assert_eq!(sent[0].2, json!({"body": after}), "{name}");
        }
    }
    // Only the bot's own open drafts in the fork are candidates.
    for edit in [
        (|p| p["draft"] = json!(false)) as fn(&mut Value),
        |p| p["user"]["login"] = json!("visitor"),
        |p| p["base"]["repo"]["full_name"] = json!("composefs/composefs-rs"),
    ] {
        let forge = forge(BEFORE, edit);
        assert!(repair(&forge, &config, Some(1)).unwrap().is_empty());
        assert!(forge.writes.borrow().is_empty());
    }
    // A body changed since the listing is read again and not written.
    let mut changed = forge(BEFORE, |_| {});
    changed.fresh["body"] = json!("Edited meanwhile.\n\nFixes #31");
    assert_eq!(
        repair(&changed, &config, Some(1)).unwrap(),
        [format!(
            "repair failed: repair {REPO}#34: body changed since it was read; run the repair again"
        )]
    );
    assert!(changed.writes.borrow().is_empty());
    // Applying needs the bot's own credential.
    let mut visitor = forge(BEFORE, |_| {});
    visitor.writer = "cgwalters";
    assert!(repair(&visitor, &config, Some(1)).is_err());
    assert!(visitor.writes.borrow().is_empty());
}
