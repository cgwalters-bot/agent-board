use super::*;
use crate::poll::MARKER;
use std::cell::RefCell;

const REPO: &str = "example/project";
const HEAD: &str = "abcdef0123456789abcdef0123456789abcdef01";
const PULL: &str = "/repos/example/project/pulls/4";
const STOP_AT: &str = "2026-10-16T10:00:00Z";
const LATER: &str = "2026-10-16T11:00:00Z";
const RELEASE: &str = "/repos/example/project/pulls/4/requested_reviewers";

fn review_stop() -> String {
    format!(
        "{REVIEW_RUN_ENDED}https://github.com/{REPO}/actions/runs/77 ended (cancelled) with no review of abcdef0, too long ago to re-run; re-run or review it"
    )
}

fn stop_comment(id: u64, rounds: u64, reason: &str) -> Value {
    let state = json!({"rounds": rounds, "sha": HEAD, "stopped": true});
    json!({"id": id, "user": {"login": "worker"}, "created_at": STOP_AT, "updated_at": STOP_AT,
        "body": format!("<!-- {MARKER}: {state} -->\n{STOPPED}{reason}. owner's review is requested.\n\nGenerated-by: x")})
}

struct Forge {
    pull: Value,
    comments: RefCell<Value>,
    events: Value,
    reviews: Value,
    writes: RefCell<Vec<(String, Value)>>,
}

impl Forge {
    /// A stop on a cancelled review run before any fix round, whose release
    /// resets nothing.
    fn new() -> Self {
        Self {
            pull: json!({"state": "open", "draft": false, "number": 4, "user": {"login": "worker"},
                "head": {"sha": HEAD}, "base": {"repo": {"default_branch": "main", "private": false}},
                "labels": [{"name": "bug"}], "requested_reviewers": [{"login": "owner"}]}),
            comments: RefCell::new(json!([stop_comment(20, 0, &review_stop())])),
            events: json!([{"event": "review_requested", "id": 3, "created_at": STOP_AT,
                "actor": {"login": "worker"}, "requested_reviewer": {"login": "owner"}}]),
            reviews: json!([]),
            writes: RefCell::new(vec![]),
        }
    }
}

impl Api for Forge {
    fn get(&self, path: &str) -> Result<Value> {
        let page = |p: &str| format!("{p}?per_page=100&page=1");
        Ok(match path {
            PULL => self.pull.clone(),
            p if p == page(&format!("/repos/{REPO}/issues/4/comments")) => {
                self.comments.borrow().clone()
            }
            p if p == page(&format!("/repos/{REPO}/issues/4/events")) => self.events.clone(),
            p if p == page(&format!("{PULL}/reviews")) => self.reviews.clone(),
            _ => bail!("Unexpected GET {path}"),
        })
    }

    fn graphql(&self, _: &str, _: Value) -> Result<Value> {
        bail!("No GraphQL")
    }

    fn send(&self, method: &str, path: &str, body: &Value) -> Result<Value> {
        self.writes
            .borrow_mut()
            .push((format!("{method} {path}"), body.clone()));
        Ok(json!({}))
    }

    fn download(&self, _: &str, _: u64) -> Result<Vec<u8>> {
        bail!("No downloads")
    }
}

/// The cap on, with a pass configuration whose `pr` is `pr`.
fn settings(pr: Value) -> Settings {
    // Tests run at once: each file its own.
    static FILES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = FILES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("unstick-pass-{}-{n}.json", std::process::id()));
    std::fs::write(
        &path,
        json!({"operator": "owner", "bot": "worker", "dispatchRepo": "example/control",
            "dispatchWorkflow": "dispatch.yml", "follow": ["example/control", REPO], "pr": pr})
        .to_string(),
    )
    .unwrap();
    let mut cfg = crate::supervise::tests::supervisor();
    cfg["agent"]["dailyCaps"] = json!({"review": 2, "comment": 1});
    cfg["agent"]["passConfig"] = json!(path.to_str().unwrap());
    Settings::from_json(&crate::supervise::tests::board(), &cfg, None).unwrap()
}

fn pass() -> Value {
    json!({"reviewWorkflow": "review.yml", "reviewPools": ["small"]})
}

fn policy(s: &Settings) -> Policy<'_> {
    Policy::new(s, &json!({"small": {}, "large": {}}))
        .unwrap()
        .unwrap()
}

fn request() -> Value {
    json!({"type": "supervisor_action", "action": "review", "repository": REPO, "item": 4})
}

fn write(p: &Policy) -> Write {
    match parse_batch(&request().to_string(), p).unwrap().pop() {
        Some(Checked::Write(w)) => w,
        _ => panic!("expected review"),
    }
}

#[test]
fn review_is_opt_in_typed_and_one_per_pull_request() {
    let s = settings(pass());
    let p = policy(&s);
    let lines = |rs: &[Value]| {
        rs.iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert!(parse_batch(&lines(&[request()]), &p).is_ok());
    let mut off = crate::supervise::tests::supervisor();
    off["agent"]["passConfig"] = json!("pass.json");
    let off = Settings::from_json(&crate::supervise::tests::board(), &off, None).unwrap();
    assert!(parse_batch(&lines(&[request()]), &policy(&off)).is_err());
    // The pass picks the pool, as it does for its own starts.
    for (field, value) in [
        ("repository", json!("outside/project")),
        ("item", json!(0)),
        ("body", json!("Do something else")),
        ("pool", json!("small")),
    ] {
        let mut r = request();
        r[field] = value;
        assert!(parse_batch(&lines(&[r]), &p).is_err(), "{field}");
    }
    let comment = json!({"type": "supervisor_action", "action": "comment",
        "repository": REPO, "item": 4, "body": "Briefing the run."});
    assert!(parse_batch(&lines(&[comment, request()]), &p).is_err());
    assert!(parse_batch(&lines(&[request(), request()]), &p).is_err());
    // The pass starts fresh counts on a released stop, so none is released
    // bare, and the pass alone starts fix rounds.
    for action in ["release_stop", "retry_fix"] {
        let mut r = request();
        r["action"] = json!(action);
        assert!(parse_batch(&lines(&[r]), &p).is_err(), "{action}");
    }
}

#[test]
fn review_needs_the_pass_s_current_stop_and_its_review_request() {
    let s = settings(pass());
    let p = policy(&s);
    fn replace(f: &mut Forge, body: String) {
        f.comments.borrow_mut()[0]["body"] = json!(body);
    }
    type Change = fn(&mut Forge);
    let cases: &[(&str, Change)] = &[
        ("closed", |f| f.pull["state"] = json!("closed")),
        ("draft", |f| f.pull["draft"] = json!(true)),
        ("another author's", |f| {
            f.pull["user"]["login"] = json!("someone")
        }),
        ("pushed since", |f| {
            f.pull["head"]["sha"] = json!("0".repeat(40))
        }),
        ("no review request", |f| {
            f.pull["requested_reviewers"] = json!([])
        }),
        ("edited stop", |f| {
            f.comments.borrow_mut()[0]["updated_at"] = json!(LATER)
        }),
        ("a marker since", |f| {
            let state = json!({"rounds": 0, "review_head": format!("{HEAD}/20")});
            f.comments.borrow_mut().as_array_mut().unwrap().push(json!({
                "id": 21, "user": {"login": "worker"}, "created_at": LATER, "updated_at": LATER,
                "body": format!("<!-- {MARKER}: {state} -->\nReview: the review job starts.")}));
        }),
        ("a person's marker", |f| {
            f.comments.borrow_mut()[0]["user"]["login"] = json!("someone")
        }),
        ("the operator's request", |f| {
            f.events[0]["actor"]["login"] = json!("owner")
        }),
        ("requested after the stop", |f| {
            f.events[0]["created_at"] = json!(LATER)
        }),
        ("no request event", |f| f.events = json!([])),
        ("operator commented", |f| {
            f.comments.borrow_mut().as_array_mut().unwrap().push(json!({
                "id": 22, "user": {"login": "owner"}, "created_at": LATER, "body": "Wait."}));
        }),
        (
            "operator reviewed",
            |f| f.reviews = json!([{"user": {"login": "owner"}, "submitted_at": LATER}]),
        ),
        ("operator commented in the stop's second", |f| {
            f.comments.borrow_mut().as_array_mut().unwrap().push(json!({
                "id": 22, "user": {"login": "owner"}, "created_at": STOP_AT, "body": "Wait."}));
        }),
        (
            "operator reviewed in the stop's second",
            |f| f.reviews = json!([{"user": {"login": "owner"}, "submitted_at": STOP_AT}]),
        ),
        ("held", |f| {
            f.pull["labels"] = json!([{"name": "bug"}, {"name": "Hold"}])
        }),
        ("held by the supervisor", |f| {
            f.pull["labels"] = json!([{"name": crate::stop::SUPERVISOR_LABEL}])
        }),
        ("no labels read", |f| {
            f.pull.as_object_mut().unwrap().remove("labels");
        }),
        ("a private repository", |f| {
            f.pull["base"]["repo"]["private"] = json!(true)
        }),
        ("unknown visibility", |f| {
            f.pull["base"]["repo"]
                .as_object_mut()
                .unwrap()
                .remove("private");
        }),
        ("supervisor note", |f| {
            f.comments.borrow_mut().as_array_mut().unwrap().push(json!({
                "id": 19, "user": {"login": "worker"}, "created_at": "2026-10-16T09:00:00Z",
                "body": format!("Look here.\n\n{}", crate::input::SUPERVISOR_NOTE)}));
        }),
        ("a fix round's stop", |f| {
            let reason = "fix round 1 is blocked: its run https://github.com/example/control/actions/runs/66 ended (failure) and pushed no new head for abcdef0 (checks fail)";
            f.comments.replace(json!([stop_comment(20, 1, reason)]));
        }),
        ("a review run that timed out", |f| {
            let reason = review_stop().replace("(cancelled)", "(timed_out)");
            f.comments.replace(json!([stop_comment(20, 0, &reason)]));
        }),
        ("a review run in another repository", |f| {
            let reason = review_stop().replace(REPO, "example/control");
            f.comments.replace(json!([stop_comment(20, 0, &reason)]));
        }),
        ("a missing-data stop", |f| {
            let state = json!({"rounds": 0, "sha": HEAD, "stopped": true, "missing_data_run": 66});
            replace(
                f,
                format!("<!-- {MARKER}: {state} -->\n{STOPPED}{}.", review_stop()),
            );
        }),
        ("a supervisor stop", |f| {
            let state = json!({"rounds": 0, "sha": HEAD, "stopped": true});
            replace(
                f,
                format!(
                    "<!-- {MARKER}: {state} -->\n{}[empty-fix] no change; tracking pending.",
                    crate::stop::SUPERVISOR_PREFIX
                ),
            );
        }),
        // Its release would give the spent round back.
        ("after a fix round", |f| {
            f.comments
                .replace(json!([stop_comment(20, 1, &review_stop())]));
        }),
        ("after a checks rerun", |f| {
            let state = json!({"rounds": 0, "sha": HEAD, "stopped": true, "checks_rerun": HEAD});
            replace(
                f,
                format!("<!-- {MARKER}: {state} -->\n{STOPPED}{}.", review_stop()),
            );
        }),
    ];
    for (name, change) in cases {
        let mut forge = Forge::new();
        // The unchanged stop passes.
        assert!(ready(&forge, &p, &write(&p)).is_ok(), "{name}");
        change(&mut forge);
        assert!(ready(&forge, &p, &write(&p)).is_err(), "{name}");
        assert!(apply(&forge, &p, &write(&p)).is_err(), "{name}");
        assert!(forge.writes.borrow().is_empty(), "{name}");
    }
    // Only where the pass starts the review job's runs itself.
    let routed = {
        let mut pr = pass();
        pr["reviewDispatchRepositories"] = json!([REPO]);
        pr
    };
    let no_pools = json!({"reviewWorkflow": "review.yml"});
    let no_workflow = json!({"reviewPools": ["small"]});
    for pr in [routed, no_pools, no_workflow] {
        let s = settings(pr.clone());
        let p = policy(&s);
        assert!(ready(&Forge::new(), &p, &write(&p)).is_err(), "{pr}");
    }
}

/// It only releases: the pass starts the review, under its own admission,
/// pacing and reservation ([`crate::poll`]).
#[test]
fn review_only_releases_the_stop() {
    let s = settings(pass());
    let p = policy(&s);
    let forge = Forge::new();
    assert_eq!(apply(&forge, &p, &write(&p)).unwrap(), json!({}));
    assert_eq!(
        *forge.writes.borrow(),
        [(format!("DELETE {RELEASE}"), json!({"reviewers": ["owner"]}))]
    );
}

/// Once released, until the pass writes a newer marker, the review it starts
/// reads the conversation, so the supervisor comments on it no more.
#[test]
fn a_released_stop_fences_comments_until_its_review_is_done() {
    let s = settings(pass());
    let p = policy(&s);
    fn released(f: &mut Forge) {
        f.pull["requested_reviewers"] = json!([]);
    }
    fn reserved(f: &mut Forge) {
        released(f);
        let state = json!({"rounds": 0, "review_head": format!("{HEAD}/20"), "review_at": LATER});
        f.comments.borrow_mut().as_array_mut().unwrap().push(json!({
            "id": 21, "user": {"login": "worker"}, "created_at": LATER, "updated_at": LATER,
            "body": format!("<!-- {MARKER}: {state} -->\nReview: the review job starts.")}));
    }
    type Change = fn(&mut Forge);
    let cases: &[(&str, Change, bool)] = &[
        ("held by the operator's review request", |_| (), false),
        ("released", released, true),
        ("its start reserved", reserved, true),
        (
            "and held again while its run may read",
            |f| {
                reserved(f);
                f.pull["requested_reviewers"] = json!([{"login": "owner"}]);
            },
            true,
        ),
        (
            "held by the stop label",
            |f| {
                released(f);
                f.pull["labels"] = json!([{"name": NEEDS_HUMAN}]);
            },
            false,
        ),
        (
            "pushed since",
            |f| {
                released(f);
                f.pull["head"]["sha"] = json!("0".repeat(40));
            },
            false,
        ),
        // The pass starts no fresh review there.
        (
            "released over a supervisor note",
            |f| {
                released(f);
                f.comments.borrow_mut().as_array_mut().unwrap().push(json!({
                "id": 19, "user": {"login": "worker"}, "created_at": "2026-10-16T09:00:00Z",
                "body": format!("Look here.\n\n{}", crate::input::SUPERVISOR_NOTE)}));
            },
            false,
        ),
        (
            "a newer round",
            |f| {
                released(f);
                let state = json!({"rounds": 1, "sha": HEAD, "run": 9});
                f.comments.borrow_mut().as_array_mut().unwrap().push(json!({
                "id": 21, "user": {"login": "worker"}, "created_at": LATER, "updated_at": LATER,
                "body": format!("<!-- {MARKER}: {state} -->\nFix round 1.")}));
            },
            false,
        ),
    ];
    for (name, change, fenced) in cases {
        let mut forge = Forge::new();
        change(&mut forge);
        assert_eq!(reviewing(&forge, &p, REPO, 4).unwrap(), *fenced, "{name}");
    }
}
