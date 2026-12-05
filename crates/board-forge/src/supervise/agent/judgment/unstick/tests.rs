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
    let state = json!({"rounds": rounds, "sha": HEAD, "stopped": true, "rebased": 0});
    json!({"id": id, "user": {"login": "worker"}, "created_at": STOP_AT, "updated_at": STOP_AT,
        "body": format!("<!-- {MARKER}: {state} -->\n{STOPPED}{reason}. owner's review is requested.\n\nGenerated-by: x")})
}

struct Forge {
    pull: Value,
    comments: RefCell<Value>,
    events: Value,
    reviews: Value,
    inline: Value,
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
            inline: json!([]),
            writes: RefCell::new(vec![]),
        }
    }

    /// As the executor's `review` leaves it: the stop's retry receipt
    /// posted and the operator's review request removed.
    fn released(&mut self) {
        let receipt = format!("<!-- {REVIEW_RETRY}: {} -->\nReview.", json!({"stop": 20}));
        self.comments
            .borrow_mut()
            .as_array_mut()
            .unwrap()
            .push(json!({
            "id": 21, "user": {"login": "worker"}, "created_at": LATER, "updated_at": LATER,
            "body": receipt}));
        self.pull["requested_reviewers"] = json!([]);
    }

    /// Comments filling the one page served, so reading them all fails.
    fn full_pages(&mut self) {
        let mut comments = self.comments.borrow_mut();
        let comments = comments.as_array_mut().unwrap();
        while comments.len() < 100 {
            comments.push(json!({"id": 1, "user": {"login": "someone"}, "body": "Hi."}));
        }
    }

    /// The pass's reservation of the review's start under `key`.
    fn reserve(&mut self, key: &str) {
        let state = json!({"rounds": 0, "review_head": key, "review_at": LATER});
        self.comments
            .borrow_mut()
            .as_array_mut()
            .unwrap()
            .push(json!({
            "id": 22, "user": {"login": "worker"}, "created_at": LATER, "updated_at": LATER,
            "body": format!("<!-- {MARKER}: {state} -->\nReview: the review job starts.")}));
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
            p if p == page(&format!("{PULL}/comments")) => self.inline.clone(),
            // The comment action's target and its runs in flight: none.
            "/repos/example/project/issues/4" => {
                json!({"labels": self.pull["labels"], "user": self.pull["user"], "pull_request": {}})
            }
            p if p.contains("/actions/workflows/") && p.contains("/runs?status=") => {
                json!({"workflow_runs": []})
            }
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
        // A reply on a thread from before the stop.
        (
            "operator replied inline",
            |f| {
                f.inline =
                    json!([{"user": {"login": "owner"}, "created_at": LATER, "in_reply_to_id": 5}])
            },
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
            let state = json!({"rounds": 0, "sha": HEAD, "stopped": true, "rebased": 0, "missing_data_run": 66});
            replace(
                f,
                format!("<!-- {MARKER}: {state} -->\n{STOPPED}{}.", review_stop()),
            );
        }),
        ("a supervisor stop", |f| {
            let state = json!({"rounds": 0, "sha": HEAD, "stopped": true, "rebased": 0});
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
            let state = json!({"rounds": 0, "sha": HEAD, "stopped": true, "rebased": 0, "checks_rerun": HEAD});
            replace(
                f,
                format!("<!-- {MARKER}: {state} -->\n{STOPPED}{}.", review_stop()),
            );
        }),
        ("after a rebase round", |f| {
            let state = json!({"rounds": 0, "sha": HEAD, "stopped": true, "rebased": 1});
            replace(
                f,
                format!("<!-- {MARKER}: {state} -->\n{STOPPED}{}.", review_stop()),
            );
        }),
        ("after a continuation round", |f| {
            let state = json!({"rounds": 0, "sha": HEAD, "stopped": true, "rebased": 0,
                "continued": 1, "continued_before": true});
            replace(
                f,
                format!("<!-- {MARKER}: {state} -->\n{STOPPED}{}.", review_stop()),
            );
        }),
        // Written before stops kept rebase and continuation counts.
        ("a stop that may have lost its counts", |f| {
            let state = json!({"rounds": 0, "sha": HEAD, "stopped": true});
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

fn run() -> Run {
    Run {
        profile_commit: None,
        source: Source::Comment(String::new()),
        run_url: String::new(),
        default_branch: "main".into(),
        attempt: 1,
        now: 0,
    }
}

/// Whether the executor admits a comment on the pull request now.
fn comment_admitted(forge: &Forge, p: &Policy) -> bool {
    let comment = json!({"type": "supervisor_action", "action": "comment",
        "repository": REPO, "item": 4, "body": "Briefing the run."});
    let mut batch = parse_batch(&comment.to_string(), p).unwrap();
    batch[0].preflight(forge, p, 0).is_ok()
}

/// Through the executor, it only posts the stop's retry receipt and releases
/// it: the pass starts the review, under its own admission, pacing and
/// reservation ([`crate::poll`]), and the supervisor comments no more there.
#[test]
fn review_receipts_and_releases_the_stop() {
    let s = settings(pass());
    let p = policy(&s);
    let mut forge = Forge::new();
    let mut batch = parse_batch(&request().to_string(), &p).unwrap();
    batch[0].preflight(&forge, &p, 0).unwrap();
    assert_eq!(batch[0].apply(&forge, &p, &run()).unwrap(), json!({}));
    let writes = forge.writes.take();
    let [(post, receipt), (delete, release)] = &writes[..] else {
        panic!("{writes:?}")
    };
    assert_eq!(*post, format!("POST /repos/{REPO}/issues/4/comments"));
    let body = receipt["body"].as_str().unwrap();
    assert!(body.starts_with(&format!("<!-- {REVIEW_RETRY}: {{\"stop\":20}} -->\n")));
    assert!(!crate::input::is_supervisor_note(body));
    assert_eq!(
        (delete.as_str(), release),
        (
            format!("DELETE {RELEASE}").as_str(),
            &json!({"reviewers": ["owner"]})
        )
    );
    // The pass reads the released stop as asking for a review.
    assert!(comment_admitted(&forge, &p));
    forge.released();
    let comments = forge.comments.borrow().as_array().unwrap().clone();
    let released = crate::poll::released_review(&comments, "worker", HEAD);
    assert_eq!(released, Some(json!({"id": 20})));
    assert!(!comment_admitted(&forge, &p));
    assert!(batch[0].preflight(&forge, &p, 0).is_err());
    assert!(batch[0].apply(&forge, &p, &run()).is_err());
    assert!(forge.writes.borrow().is_empty());
}

/// Once released, until the review job reviews the head or the pass writes
/// a newer marker, the review the pass starts reads the conversation, so the
/// executor refuses the supervisor's comment on it.
#[test]
fn a_released_stop_fences_comments_until_its_review_is_done() {
    let s = settings(pass());
    let p = policy(&s);
    fn released(f: &mut Forge) {
        f.released();
    }
    fn reserved(f: &mut Forge) {
        f.released();
        f.reserve(&format!("{HEAD}/20"));
    }
    type Change = fn(&mut Forge);
    let cases: &[(&str, Change, bool)] = &[
        ("held by the operator's review request", |_| (), false),
        ("released", released, true),
        // A person's release asks for no fresh review.
        (
            "released without the receipt",
            |f| f.pull["requested_reviewers"] = json!([]),
            false,
        ),
        (
            "with another bot comment's receipt",
            |f| {
                f.released();
                f.comments.borrow_mut()[1]["user"]["login"] = json!("someone");
            },
            false,
        ),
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
            "and reviewed by the review job since",
            |f| {
                reserved(f);
                f.reviews = json!([{"user": {"type": "Bot", "id": ACTIONS_BOT_ID},
                    "commit_id": HEAD, "submitted_at": LATER}]);
            },
            false,
        ),
        (
            "but not by a person",
            |f| {
                reserved(f);
                f.reviews = json!([{"user": {"type": "User", "id": 7},
                    "commit_id": HEAD, "submitted_at": LATER}]);
            },
            true,
        ),
        // Keyed alike, by the command's comment.
        (
            "a `/review` command's reservation",
            |f| {
                f.pull["requested_reviewers"] = json!([]);
                f.reserve(&format!("{HEAD}/19"));
            },
            false,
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
                "id": 23, "user": {"login": "worker"}, "created_at": LATER, "updated_at": LATER,
                "body": format!("<!-- {MARKER}: {state} -->\nFix round 1.")}));
            },
            false,
        ),
        // Too long to read whole, which refuses the comment where `review`
        // may have released a stop, and only there.
        ("with full comment pages", Forge::full_pages, true),
        (
            "on a person's pull request with full comment pages",
            |f| {
                f.pull["user"]["login"] = json!("someone");
                f.full_pages();
            },
            false,
        ),
    ];
    for (name, change, fenced) in cases {
        let mut forge = Forge::new();
        change(&mut forge);
        assert_eq!(comment_admitted(&forge, &p), !*fenced, "{name}");
    }
    let mut off = crate::supervise::tests::supervisor();
    off["agent"]["dailyCaps"] = json!({"comment": 1});
    let off = Settings::from_json(&crate::supervise::tests::board(), &off, None).unwrap();
    let mut forge = Forge::new();
    forge.full_pages();
    assert!(comment_admitted(&forge, &policy(&off)));
}
