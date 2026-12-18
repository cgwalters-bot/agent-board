use super::*;
use crate::changes::diff::{Followed, Watermark, Workflow};
use crate::changes::parse_time;
use crate::github::API_ROOT;
use std::cell::RefCell;
use std::collections::VecDeque;

const REPO: &str = "o/r";
const CALLER: &str = "o/tracker";
const PULL: &str = "https://github.com/o/r/pull/1";
const RUN: &str = "https://github.com/o/tracker/actions/runs/7";

/// Recorded answers: each GET URL's in order, the last repeated, 304 when
/// the validator names the next answer's ETag; GraphQL answers in order.
#[derive(Default)]
struct Recorded {
    gets: RefCell<BTreeMap<String, VecDeque<Value>>>,
    graphql: RefCell<VecDeque<Value>>,
}

impl Rest for Recorded {
    fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<RestResponse> {
        let mut gets = self.gets.borrow_mut();
        let answers = gets
            .get_mut(url)
            .with_context(|| format!("unexpected GET {url}"))?;
        let answer = if answers.len() > 1 {
            answers.pop_front().unwrap()
        } else {
            answers[0].clone()
        };
        let etag = answer["etag"].as_str().map(str::to_owned);
        let matched = validator.is_some_and(|(_, value)| Some(value) == etag.as_deref());
        Ok(RestResponse {
            status: if matched {
                304
            } else {
                answer["status"].as_u64().unwrap_or(200) as u16
            },
            etag,
            last_modified: None,
            link: None,
            body: if matched {
                Value::Null
            } else {
                answer["body"].clone()
            },
        })
    }

    fn send(&self, method: &str, url: &str, _: &Value) -> Result<(u16, Value)> {
        bail!("unexpected {method} {url}")
    }
}

impl Transport for Recorded {
    /// As GitHub answers, a review's commit only where the query asks for it.
    fn graphql(&self, query: &str, _: Value) -> Result<Value> {
        let mut answer = self
            .graphql
            .borrow_mut()
            .pop_front()
            .context("unexpected GraphQL request")?;
        if !query.contains("state url commit{abbreviatedOid}}") {
            let events = answer["repository"]["i0"]["timelineItems"]["nodes"].as_array_mut();
            for event in events.into_iter().flatten() {
                if event["__typename"] == "PullRequestReview"
                    && let Some(event) = event.as_object_mut()
                {
                    event.remove("commit");
                }
            }
        }
        Ok(answer)
    }
}

fn at(time: &str) -> OffsetDateTime {
    parse_time(time).unwrap()
}

fn list_url(since: &str) -> String {
    format!(
        "{API_ROOT}repos/{REPO}/issues?state=all&sort=updated&direction=asc&since={since}&per_page=100"
    )
}

fn runs_url_of(file: &str) -> String {
    format!("{API_ROOT}repos/{CALLER}/actions/workflows/{file}/runs?status=completed&per_page=100")
}

fn runs_url() -> String {
    runs_url_of("dispatch.yml")
}

/// A review of `commit`, or of an unknown commit where it is null.
fn review(id: u64, commit: Value) -> Value {
    json!({"__typename": "PullRequestReview", "submittedAt": "2026-12-17T15:59:00Z",
        "author": {"login": "reviewer"}, "state": "APPROVED",
        "url": format!("{PULL}#pullrequestreview-{id}"), "commit": {"abbreviatedOid": commit}})
}

fn push(commit: &str) -> Value {
    json!({"__typename": "PullRequestCommit",
        "commit": {"abbreviatedOid": commit, "committedDate": "2026-12-17T15:58:00Z"}})
}

/// Pull request 1 at head `new2222`, its checks passed, with `events` in the
/// window.
fn pull(events: Vec<Value>) -> Value {
    pull_at("new2222", "SUCCESS", events)
}

fn pull_at(head: &str, checks: &str, events: Vec<Value>) -> Value {
    json!({"repository": {"i0": {"__typename": "PullRequest", "number": 1, "title": "Fix",
        "url": PULL, "state": "OPEN", "createdAt": "2026-12-01T00:00:00Z",
        "updatedAt": "2026-12-17T15:59:00Z", "closedAt": null, "lastEditedAt": null,
        "merged": false, "mergedAt": null, "isDraft": false, "author": {"login": "bot"},
        "commits": {"nodes": [{"commit": {"abbreviatedOid": head,
            "statusCheckRollup": {"state": checks}}}]},
        "timelineItems": {"nodes": events, "pageInfo": {"hasNextPage": false}}}}})
}

fn runs(etag: &str, runs: Value) -> Value {
    json!({"etag": etag, "body": {"workflow_runs": runs}})
}

fn listing(etag: &str, numbers: &[u64]) -> Value {
    json!({"etag": etag, "body": numbers.iter().map(|n| json!({"number": n})).collect::<Vec<_>>()})
}

/// Six reads a minute apart from watermarks at 15:00: nothing; nothing
/// again, both lists answered 304; a review of the old head, a push and a
/// finished run; the same again, as the next window overlaps by SKEW, with a
/// review of the new head and one of an unknown commit; a refused list, and
/// the run alone again; nothing.
fn fixture() -> (Recorded, Scope, State) {
    let push = push("new2222");
    let recorded = Recorded {
        gets: RefCell::new(BTreeMap::from([
            (
                list_url("2026-12-17T14:55:00Z"),
                [listing("l0", &[]), listing("l0", &[]), listing("l1", &[1])].into(),
            ),
            (
                list_url("2026-12-17T15:57:00Z"),
                [listing("l2", &[1])].into(),
            ),
            (
                list_url("2026-12-17T15:58:00Z"),
                [json!({"status": 500}), listing("l3", &[])].into(),
            ),
            (
                runs_url(),
                [
                    runs("e0", json!([])),
                    runs("e0", json!([])),
                    runs("e1", run_listing()),
                ]
                .into(),
            ),
        ])),
        graphql: RefCell::new(
            [
                pull(vec![review(1, json!("old1111")), push.clone()]),
                pull(vec![
                    review(1, json!("old1111")),
                    push,
                    review(2, json!("new2222")),
                    review(3, Value::Null),
                ]),
            ]
            .into(),
        ),
    };
    // Watch reads each review's commit whatever its scope says.
    let scope = Scope {
        repositories: vec![Followed {
            name: REPO.to_owned(),
            midstream: false,
        }],
        operator: "operator".to_owned(),
        runs: Some(Workflow {
            repository: CALLER.to_owned(),
            file: "dispatch.yml".to_owned(),
        }),
        review_commits: false,
    };
    let mark = Watermark {
        since: Some("2026-12-17T15:00:00Z".to_owned()),
        ..Watermark::default()
    };
    let mut state = State::default();
    state
        .changes
        .repositories
        .insert(REPO.to_owned(), mark.clone());
    state.changes.runs = Some(mark);
    (recorded, scope, state)
}

/// A clock a minute later at each read from 16:00.
fn clock() -> impl Fn() -> OffsetDateTime {
    let reads = std::cell::Cell::new(0);
    move || {
        let now = at("2026-12-17T16:00:00Z") + time::Duration::minutes(reads.get());
        reads.set(reads.get() + 1);
        now
    }
}

#[test]
fn each_change_prints_once_and_an_old_head_verdict_is_not_the_current_one() {
    for status in [false, true] {
        check_poll_sequence(status);
    }
}

fn check_poll_sequence(status: bool) {
    let (recorded, scope, mut state) = fixture();
    let mut batches = vec![];
    let mut statuses = vec![];
    let mut saved = vec![];
    let mut waits = vec![];
    run(
        &recorded,
        &scope,
        &mut state,
        Options {
            status,
            ..Options::default()
        },
        clock(),
        |delay| {
            waits.push(delay.as_secs());
            waits.len() < 6
        },
        |lines, events, state| {
            statuses.push(serde_json::to_value(lines)?);
            batches.push(events.iter().map(ToString::to_string).collect::<Vec<_>>());
            // As the CLI saves it, and loads it on the next start.
            saved.push(State::from_json(&state.unwrap().to_json()?)?);
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(
        batches,
        [
            vec![],
            vec![],
            vec![
                format!(
                    "{REPO}#1\told_verdict APPROVED by reviewer on old1111, head new2222\t{PULL}#pullrequestreview-1"
                ),
                format!("{REPO}#1\thead new2222\t{PULL}"),
                format!("{CALLER} run 7\trun_ended success: implement o/r#1\t{RUN}"),
            ],
            vec![
                format!(
                    "{REPO}#1\tverdict APPROVED by reviewer on new2222\t{PULL}#pullrequestreview-2"
                ),
                format!(
                    "{REPO}#1\tverdict APPROVED by reviewer, commit unknown\t{PULL}#pullrequestreview-3"
                ),
            ],
            vec![],
            vec![],
        ]
    );
    let mut expected = vec![json!([]); 6];
    if status {
        for (index, kind) in [(4, "error"), (5, "recovered")] {
            expected[index] = json!([{
                "schema": "agent-board/watch-status/v1", "part": REPO, "status": kind
            }]);
        }
    }
    assert_eq!(statuses, expected);
    assert_eq!(waits, [60; 6]);
    assert!(recorded.graphql.borrow().is_empty());
    let since = |state: &State| {
        let mark = |m: Option<&Watermark>| m.and_then(|m| m.since.clone()).unwrap();
        (
            mark(state.changes.repositories.get(REPO)),
            mark(state.changes.runs.as_ref()),
        )
    };
    // A part moves its watermark only when it listed something; the refused
    // list left the repository's where it was, and the runs' moved on.
    let minute = |m: u8| format!("2026-12-17T16:0{m}:00Z");
    assert_eq!(
        saved.iter().map(since).collect::<Vec<_>>(),
        [
            ("2026-12-17T15:00:00Z".into(), "2026-12-17T15:00:00Z".into()),
            ("2026-12-17T15:00:00Z".into(), "2026-12-17T15:00:00Z".into()),
            (minute(2), minute(2)),
            (minute(3), minute(3)),
            (minute(3), minute(4)),
            (minute(3), minute(4)),
        ]
    );
    assert_eq!(
        state.reported.keys().collect::<Vec<_>>(),
        [
            "o/r head o/r#1 new2222",
            "o/r review https://github.com/o/r/pull/1#pullrequestreview-1",
            "o/r review https://github.com/o/r/pull/1#pullrequestreview-2",
            "o/r review https://github.com/o/r/pull/1#pullrequestreview-3",
            "runs run 7 1",
        ]
    );

    // Restarted much later, the overlap of the repository's next window
    // lists both reviews again; they were printed, and are not again.
    let restarted = Recorded {
        gets: RefCell::new(BTreeMap::from([
            (
                list_url("2026-12-17T15:58:00Z"),
                [listing("l4", &[1])].into(),
            ),
            (runs_url(), [runs("e1", run_listing())].into()),
        ])),
        graphql: RefCell::new(
            [pull(vec![
                review(1, json!("old1111")),
                review(2, json!("new2222")),
            ])]
            .into(),
        ),
    };
    let mut later = saved[3].clone();
    let (events, _) = step(
        &restarted,
        &scope,
        &mut later,
        at("2026-12-17T17:00:00Z"),
        None,
        None,
    )
    .unwrap();
    assert_eq!(events, []);

    // A line is forgotten once its part's window, less SKEW for the
    // forge's clock, has passed the read that printed it, and with its
    // part's watermark where the part left the scope.
    let mut stale = saved[3].clone();
    stale
        .changes
        .repositories
        .insert("o/kept".into(), Watermark::default());
    stale.reported = [
        ("runs run 5 1", "2026-12-17T15:53:00Z"),
        ("runs run 6 1", "2026-12-17T15:52:59Z"),
        ("o/gone merged o/gone#1", "2026-12-17T16:03:00Z"),
        ("o/kept merged o/kept#1", "2026-12-17T15:00:00Z"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    let quiet = Recorded {
        gets: RefCell::new(BTreeMap::from([
            (
                list_url("2026-12-17T15:58:00Z"),
                [listing("l5", &[])].into(),
            ),
            (runs_url(), [runs("e2", json!([]))].into()),
        ])),
        graphql: RefCell::default(),
    };
    step(
        &quiet,
        &scope,
        &mut stale,
        at("2026-12-17T17:00:00Z"),
        None,
        None,
    )
    .unwrap();
    assert_eq!(
        stale.reported.keys().collect::<Vec<_>>(),
        ["o/kept merged o/kept#1", "runs run 5 1"]
    );
}

fn run_listing() -> Value {
    json!([{"id": 7, "run_attempt": 1, "display_title": "implement o/r#1",
        "conclusion": "success", "updated_at": "2026-12-17T15:58:00Z", "html_url": RUN}])
}

/// Five reads a minute apart from the fixture's watermarks, with no runs: a
/// push whose checks run; they fail, with no verdict; the pull request
/// listed again; a new head whose checks fail beside a verdict on it; one
/// whose checks fail beside a comment on it, which is no verdict.
#[test]
fn failed_checks_without_a_verdict_print_once() {
    let (_, mut scope, mut state) = fixture();
    scope.runs = None;
    let recorded = Recorded {
        gets: RefCell::new(BTreeMap::from([
            (
                list_url("2026-12-17T14:55:00Z"),
                [listing("a", &[1])].into(),
            ),
            (list_url("2026-12-17T15:55:00Z"), [listing("b", &[])].into()),
            (
                list_url("2026-12-17T15:56:00Z"),
                [listing("c", &[1])].into(),
            ),
            (
                list_url("2026-12-17T15:57:00Z"),
                [listing("d", &[1])].into(),
            ),
            (
                list_url("2026-12-17T15:58:00Z"),
                [listing("e", &[1])].into(),
            ),
        ])),
        graphql: RefCell::new(
            [
                pull_at("new3333", "PENDING", vec![push("new3333")]),
                pull_at("new3333", "FAILURE", vec![push("new3333")]),
                pull_at("new3333", "FAILURE", vec![push("new3333")]),
                pull_at(
                    "new4444",
                    "FAILURE",
                    vec![push("new4444"), review(4, json!("new4444"))],
                ),
                pull_at("new5555", "FAILURE", {
                    let mut comment = review(5, json!("new5555"));
                    comment["state"] = json!("COMMENTED");
                    vec![push("new5555"), comment]
                }),
            ]
            .into(),
        ),
    };
    let now = clock();
    let batches: Vec<Vec<String>> = (0..5)
        .map(|_| {
            let (events, _) = step(&recorded, &scope, &mut state, now(), None, None).unwrap();
            events.iter().map(ToString::to_string).collect()
        })
        .collect();
    assert_eq!(
        batches,
        [
            vec![format!("{REPO}#1\thead new3333\t{PULL}")],
            vec![format!("{REPO}#1\tchecks_failed new3333\t{PULL}")],
            vec![],
            vec![
                format!(
                    "{REPO}#1\tverdict APPROVED by reviewer on new4444\t{PULL}#pullrequestreview-4"
                ),
                format!("{REPO}#1\thead new4444\t{PULL}"),
            ],
            vec![
                format!("{REPO}#1\tcomment COMMENTED by reviewer\t{PULL}#pullrequestreview-5"),
                format!("{REPO}#1\thead new5555\t{PULL}"),
                format!("{REPO}#1\tchecks_failed new5555\t{PULL}"),
            ],
        ]
    );
    assert!(recorded.graphql.borrow().is_empty());
}

/// Another dispatch workflow's watermark is not this one's: its first read
/// covers the first window, where the other's would skip the run.
#[test]
fn another_dispatch_workflow_starts_afresh() {
    let (_, mut scope, mut state) = fixture();
    scope.repositories.clear();
    state.changes.runs = Some(Watermark {
        since: Some("2026-12-17T15:59:00Z".to_owned()),
        url: Some(runs_url_of("old.yml")),
        etag: Some("e9".to_owned()),
        ..Watermark::default()
    });
    let listed = json!([{"id": 8, "run_attempt": 1, "display_title": "implement o/r#2",
        "conclusion": "failure", "updated_at": "2026-12-17T15:30:00Z", "html_url": RUN}]);
    let recorded = Recorded {
        gets: RefCell::new(BTreeMap::from([(runs_url(), [runs("e9", listed)].into())])),
        graphql: RefCell::default(),
    };
    let (events, _) = step(
        &recorded,
        &scope,
        &mut state,
        at("2026-12-17T16:00:00Z"),
        None,
        None,
    )
    .unwrap();
    assert_eq!(
        events.iter().map(ToString::to_string).collect::<Vec<_>>(),
        [format!(
            "{CALLER} run 8\trun_ended failure: implement o/r#2\t{RUN}"
        )]
    );
    let mark = state.changes.runs.unwrap();
    assert_eq!(
        (mark.url, mark.since.as_deref()),
        (Some(runs_url()), Some("2026-12-17T16:00:00Z"))
    );
}

#[test]
fn json_lines_carry_the_facts_of_the_text() {
    let (recorded, scope, mut state) = fixture();
    let mut lines = vec![];
    run(
        &recorded,
        &scope,
        &mut state,
        Options {
            once: true,
            ..Options::default()
        },
        clock(),
        |_| true,
        |_, events, _| {
            lines.extend(events.iter().map(|e| serde_json::to_value(e).unwrap()));
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(
        lines[0],
        json!({"schema": EVENT_SCHEMA, "item": "o/r#1", "change": "old_verdict",
            "detail": "APPROVED by reviewer on old1111, head new2222",
            "url": format!("{PULL}#pullrequestreview-1"), "by": "reviewer",
            "state": "APPROVED", "commit": "old1111", "head": "new2222"})
    );
    assert_eq!(
        lines[2],
        json!({"schema": EVENT_SCHEMA, "item": "o/tracker run 7", "change": "run_ended",
            "detail": "success: implement o/r#1", "url": RUN, "state": "success"})
    );
}

#[test]
fn once_exits_after_the_first_batch_of_lines() {
    let (recorded, scope, mut state) = fixture();
    let mut published = vec![];
    let mut waits = 0;
    run(
        &recorded,
        &scope,
        &mut state,
        Options {
            once: true,
            ..Options::default()
        },
        clock(),
        |_| {
            waits += 1;
            true
        },
        |_, events, _| {
            published.push(events.len());
            Ok(())
        },
    )
    .unwrap();
    // The empty reads waited; the third's lines ended the watch.
    assert_eq!((published, waits), (vec![0, 0, 3], 2));
    assert_eq!(recorded.graphql.borrow().len(), 1);
}

#[test]
fn reads_keep_to_the_hourly_budget() {
    for (charged, seconds) in [(0, 60), (5, 60), (10, 120), (300, 3600), (600, 7200)] {
        assert_eq!(pace(charged), Duration::from_secs(seconds), "{charged}");
    }
}

#[test]
fn a_closed_output_or_a_rejected_token_ends_the_watch_and_writes_are_refused() {
    let (recorded, scope, mut state) = fixture();
    let error = run(
        &recorded,
        &scope,
        &mut state,
        Options::default(),
        clock(),
        |_| true,
        |_, _, _| bail!("write a line"),
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("write a line"));

    struct Rejected;
    impl Rest for Rejected {
        fn get(&self, _: &str, _: Option<(&str, &str)>) -> Result<RestResponse> {
            Err(AuthenticationRequired.into())
        }
        fn send(&self, _: &str, _: &str, _: &Value) -> Result<(u16, Value)> {
            unreachable!()
        }
    }
    impl Transport for Rejected {
        fn graphql(&self, _: &str, _: Value) -> Result<Value> {
            unreachable!()
        }
    }
    // A loop that went on would wait.
    let error = run(
        &Rejected,
        &scope,
        &mut state,
        Options::default(),
        clock(),
        |_| unreachable!(),
        |_, _, _| Ok(()),
    )
    .unwrap_err();
    assert!(error.is::<AuthenticationRequired>());

    // A rate limit ends the read at its first refusal, publishes nothing
    // and waits FAILURE_WAIT.
    struct Limited(std::cell::Cell<usize>);
    impl Rest for Limited {
        fn get(&self, _: &str, _: Option<(&str, &str)>) -> Result<RestResponse> {
            self.0.set(self.0.get() + 1);
            Err(RateLimited("secondary".into()).into())
        }
        fn send(&self, _: &str, _: &str, _: &Value) -> Result<(u16, Value)> {
            unreachable!()
        }
    }
    impl Transport for Limited {
        fn graphql(&self, _: &str, _: Value) -> Result<Value> {
            unreachable!()
        }
    }
    let limited = Limited(std::cell::Cell::new(0));
    let mut waits = vec![];
    run(
        &limited,
        &scope,
        &mut state,
        Options::default(),
        clock(),
        |delay| {
            waits.push(delay);
            false
        },
        |_, _, _| unreachable!(),
    )
    .unwrap();
    assert_eq!((limited.0.get(), waits), (1, vec![FAILURE_WAIT]));

    let read_only = ReadOnly(recorded);
    assert!(
        read_only
            .send("POST", "https://api.github.com/x", &json!({}))
            .is_err()
    );
    let error = read_only
        .graphql("mutation{x}", json!({}))
        .unwrap_err()
        .to_string();
    assert!(error.contains("queries only"), "{error}");
}

#[test]
fn state_round_trips_and_refuses_another() {
    let (_, _, mut state) = fixture();
    state
        .reported
        .insert("merged o/r#1".into(), "2026-12-17T16:00:00Z".into());
    assert_eq!(State::from_json(&state.to_json().unwrap()).unwrap(), state);
    for (value, error) in [
        (json!({"schema": "other"}), "not a watch state"),
        (
            json!({"schema": STATE_SCHEMA, "changes": {"schema": diff::STATE_SCHEMA}, "reported": {}, "x": 1}),
            "unknown field x",
        ),
    ] {
        let text = format!("{:#}", State::from_json(&value).unwrap_err());
        assert!(text.contains(error), "{text}");
    }
}
