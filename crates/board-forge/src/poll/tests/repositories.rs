use super::*;

#[test]
fn operator_key_exemptions_compare_pinned_json_and_keep_the_rest_held() {
    const BASE: &str = "1111111111111111111111111111111111111111";
    let mut cfg = config();
    cfg.policy.operator_paths = ["/assignHolds", "/midstream/topic", "/pr/unstall"]
        .iter()
        .map(|pointer| format!(".github/pass.json#{pointer}"))
        .collect();
    cfg.policy
        .operator_paths
        .push(".github/agentic-job/".into());
    let base = json!({"operator": "cgwalters", "budget": {"weeklyUsd": 100}, "follow": [REPO],
            "pr": {"noMerge": ["o/r"], "operatorPaths": cfg.policy.operator_paths},
            "midstream": {"owner": "cgwalters", "topic": "agentic"}});
    let mut variants = Vec::new();
    // `/operator` names who may approve everything else.
    for pointer in [
        "/operator",
        "/budget",
        "/follow",
        "/pr/operatorPaths",
        "/midstream/owner",
    ] {
        let mut head = base.clone();
        *head.pointer_mut(pointer).unwrap() = json!(null);
        variants.push((pointer.to_owned(), head, false));
    }
    let mut switches = base.clone();
    switches["assignHolds"] = true.into();
    switches["midstream"]["topic"] = "new-topic".into();
    switches["pr"]["unstall"] = true.into();
    variants.push(("feature switches".into(), switches, true));
    variants.push(("formatting only".into(), base.clone(), true));
    let mut deleted = base.clone();
    deleted.as_object_mut().unwrap().remove("budget");
    variants.push(("removed budget".into(), deleted, false));
    let mut added = base.clone();
    added["notifications"] = true.into();
    variants.push(("unlisted new key".into(), added, false));
    for (name, head, allowed) in variants {
        for (approval, queued) in [
            (None, false),
            (Some("older"), false),
            (Some(HEAD), false),
            (None, true),
            (Some("older"), true),
            (Some(HEAD), true),
        ] {
            let mut fake = github();
            if queued {
                fake.rest
                    .get_mut(&format!("{API_ROOT}repos/{REPO}/rules/branches/main"))
                    .unwrap()
                    .3
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"type": "merge_queue"}));
            }
            let mut reviews = vec![review("APPROVED", job(), HEAD, "approved")];
            if let Some(sha) = approval {
                reviews.push(later(review(
                    "APPROVED",
                    user("cgwalters"),
                    sha,
                    "approved",
                )));
            }
            fake.pulls.insert(470, pull("pull-470", json!({"baseRefOid": BASE,
                    "headRepository": {"nameWithOwner": "cgwalters-bot/agentic-job"},
                    "files": {"nodes": [{"path": ".github/pass.json", "changeType": "MODIFIED"}], "pageInfo": {"hasNextPage": false}},
                    "reviews": {"nodes": reviews}})));
            let head_repo = text(&fake.pulls[&470], "/headRepository/nameWithOwner").to_owned();
            for (repo, sha, doc) in [(REPO, BASE, &base), (head_repo.as_str(), HEAD, &head)] {
                let content = serde_json::to_string_pretty(doc).unwrap();
                fake.page(
                    &format!("repos/{repo}/contents/.github%2Fpass.json?ref={sha}"),
                    None,
                    None,
                    json!({"type": "file", "encoding": "base64", "size": content.len(),
                            "content": crate::supervise::tests::base64(&content)}),
                );
            }
            let dispatcher = Fake::default();
            let outcome = run(
                &fake,
                &fake,
                &cfg,
                State::default(),
                &[],
                &[REPO.into()],
                applying(&dispatcher),
                now(),
            )
            .unwrap();
            assert_eq!(outcome.errors, 0, "{name}: {:?}", outcome.lines);
            let merged = outcome
                .lines
                .iter()
                .any(|l| l.contains(" merge:") || l.starts_with("merge "));
            assert_eq!(
                merged,
                allowed || approval == Some(HEAD),
                "{name}, {approval:?}: {:?}",
                outcome.lines
            );
            let merge_writes = fake
                .writes
                .borrow()
                .iter()
                .filter(|(query, _)| query == ENQUEUE || query.contains("mergePullRequest"))
                .count();
            assert_eq!(
                merge_writes,
                usize::from(allowed || approval == Some(HEAD)),
                "{name}, queued={queued}: {:?}",
                outcome.lines
            );
            let reads = fake
                .sent
                .borrow()
                .iter()
                .filter(|(url, _)| url.contains("/contents/"))
                .count();
            assert_eq!(reads, 2, "{name}: one pair of reads per file");
            if !merged {
                assert_eq!(outcome.waits.len(), 1);
                assert!(outcome.waits[0].reason.contains(".github/pass.json"));
            }
        }
    }
}

#[test]
fn operator_key_exemptions_do_not_confuse_spaces_with_literal_pluses() {
    const BASE: &str = "1111111111111111111111111111111111111111";
    let mut cfg = config();
    cfg.policy.operator_paths = vec!["config file.json#/assignHolds".into()];
    let mut fake = github();
    fake.pulls.insert(470, pull("pull-470", json!({"baseRefOid": BASE,
            "headRepository": {"nameWithOwner": REPO},
            "files": {"nodes": [{"path": "config file.json", "changeType": "MODIFIED"}], "pageInfo": {"hasNextPage": false}}})));
    for (path, sha, budget) in [
        ("config%20file.json", BASE, 1),
        ("config%20file.json", HEAD, 2),
        // The wrong URL names an unchanged file, which must not release
        // the gate on the protected file whose name contains a space.
        ("config+file.json", BASE, 1),
        ("config+file.json", HEAD, 1),
    ] {
        let content = json!({"budget": budget}).to_string();
        fake.page(
            &format!("repos/{REPO}/contents/{path}?ref={sha}"),
            None,
            None,
            json!({"type": "file", "encoding": "base64", "size": content.len(),
                    "content": crate::supervise::tests::base64(&content)}),
        );
    }
    let outcome = configured_pass(&fake, &cfg, State::default(), &[], &[REPO]);
    assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
    assert_eq!(outcome.waits.len(), 1, "{:?}", outcome.lines);
    assert_eq!(outcome.waits[0].kind, "approve");
    assert!(outcome.waits[0].reason.contains("config file.json"));
    assert!(
        fake.sent
            .borrow()
            .iter()
            .all(|(url, _)| !url.contains("config+file.json"))
    );
}

#[test]
fn operator_key_exemptions_fail_closed_and_preserve_whole_file_entries() {
    let mut cfg = config();
    cfg.policy.operator_paths = vec![
        ".github/pass.json#/assignHolds".into(),
        ".github/agentic-job/".into(),
    ];
    for (name, patch) in [
        ("unread content", json!({})),
        ("missing oid", json!({"baseRefOid": null})),
        (
            "deleted",
            json!({"files": {"nodes": [{"path": ".github/pass.json", "changeType": "DELETED"}], "pageInfo": {"hasNextPage": false}}}),
        ),
        (
            "added",
            json!({"files": {"nodes": [{"path": ".github/pass.json", "changeType": "ADDED"}], "pageInfo": {"hasNextPage": false}}}),
        ),
        (
            "renamed",
            json!({"files": {"nodes": [{"path": "elsewhere", "changeType": "RENAMED"}], "pageInfo": {"hasNextPage": false}}}),
        ),
        (
            "truncated",
            json!({"files": {"nodes": [], "pageInfo": {"hasNextPage": true}}}),
        ),
        (
            "toml bounds",
            json!({"files": {"nodes": [{"path": ".github/agentic-job/fix.toml", "changeType": "MODIFIED"}], "pageInfo": {"hasNextPage": false}}}),
        ),
    ] {
        let mut fake = github();
        let mut p = pull(
            "pull-470",
            json!({"baseRefOid": "1111111111111111111111111111111111111111",
                "files": {"nodes": [{"path": ".github/pass.json", "changeType": "MODIFIED"}], "pageInfo": {"hasNextPage": false}}}),
        );
        for (key, value) in patch.as_object().unwrap() {
            p[key] = value.clone();
        }
        fake.pulls.insert(470, p);
        let outcome = configured_pass(&fake, &cfg, State::default(), &[], &[REPO]);
        assert_eq!(outcome.errors, 0, "{name}: {:?}", outcome.lines);
        assert_eq!(outcome.waits.len(), 1, "{name}: {:?}", outcome.lines);
        assert_eq!(outcome.waits[0].kind, "approve", "{name}");
    }
    // An overlapping whole-file entry is not weakened by exemptions.
    cfg.policy.operator_paths.push(".github/pass.json".into());
    let mut p = pull(
        "pull-470",
        json!({"files": {"nodes": [{"path": ".github/pass.json", "changeType": "MODIFIED"}], "pageInfo": {"hasNextPage": false}}}),
    );
    p[operator_keys::UNCHANGED] = json!({".github/pass.json": true});
    assert_eq!(
        operator_paths(&cfg, &p).as_deref(),
        Some("it changes .github/pass.json")
    );
    // Entries accepted before exemptions keep their literal path gate,
    // even where their file compares unchanged.
    for (entry, path) in [
        ("config#/budget", "config#/budget"),
        ("config#/", "config#/fix.toml"),
    ] {
        cfg.policy.operator_paths = vec![entry.into()];
        let mut p = pull(
            "pull-470",
            json!({"files": {"nodes": [{"path": path, "changeType": "MODIFIED"}], "pageInfo": {"hasNextPage": false}}}),
        );
        p[operator_keys::UNCHANGED] = json!({"config": true});
        assert_eq!(
            operator_paths(&cfg, &p),
            Some(format!("it changes {path}")),
            "{entry}"
        );
    }
}

#[test]
fn operator_paths_hold_renames_with_unknown_sources() {
    // GraphQL reports only the destination. Each rename could have come
    // from the exact protected file or from within the protected directory.
    for (protected, destination) in [
        (".github/pass.json", ".github/pass-disabled.json"),
        (".github/agentic-job/", "disabled/midstream.toml"),
    ] {
        let mut cfg = config();
        cfg.policy.operator_paths = vec![protected.into()];
        for change_type in [json!("RENAMED"), Value::Null, json!("UNKNOWN")] {
            for approval in [None, Some("older"), Some(HEAD)] {
                let mut reviews = vec![review("APPROVED", job(), HEAD, "approved")];
                if let Some(head) = approval {
                    reviews.push(later(review(
                        "APPROVED",
                        user("cgwalters"),
                        head,
                        "approved",
                    )));
                }
                let mut fake = github();
                fake.pulls.insert(
                    470,
                    pull(
                        "pull-470",
                        json!({
                            "files": {"nodes": [{"path": destination, "changeType": change_type}],
                                "pageInfo": {"hasNextPage": false}},
                            "reviews": {"nodes": reviews}
                        }),
                    ),
                );
                let outcome = configured_pass(&fake, &cfg, State::default(), &[], &[REPO]);
                assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
                let approved = approval == Some(HEAD);
                let merged = outcome
                    .lines
                    .iter()
                    .any(|l| l.contains(" merge:") || l.starts_with("merge "));
                assert_eq!(
                    merged, approved,
                    "{protected} -> {destination}, {change_type}, {approval:?}: {:?}",
                    outcome.lines
                );
                assert_eq!(outcome.waits.len(), usize::from(!approved));
                if !approved {
                    assert_eq!(outcome.waits[0].kind, "approve");
                    assert!(outcome.waits[0].reason.starts_with(OPERATOR_PATHS_WAIT));
                }
            }
        }
    }
}

/// A followed repository that answers 404, as one a merged configuration
/// change named by mistake, is a warning naming it and left undecided;
/// the pass goes on with the rest and fails nothing (agent-board#683).
#[test]
fn a_missing_followed_repository_is_a_warning() {
    const MISSING: &str = "o/missing";
    let warning =
        format!("warning: {MISSING} was not found (404); fix its entry in the configuration");
    // Its events, or only its pull requests, not found.
    for events in [false, true] {
        let mut fake = github();
        let pulls = format!("repos/{MISSING}/pulls?state=open&per_page=100");
        fake.missing.push(format!("{API_ROOT}{pulls}"));
        let events_path = format!("repos/{MISSING}/events?per_page=100");
        if events {
            fake.page(&events_path, None, None, json!([]));
        } else {
            fake.missing.push(format!("{API_ROOT}{events_path}"));
        }
        let outcome = pass(&fake, State::default(), &[], &[MISSING, REPO]);
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        let warnings: Vec<&String> = (outcome.lines.iter())
            .filter(|l| l.starts_with("warning: "))
            .collect();
        assert_eq!(warnings, [&warning], "{:?}", outcome.lines);
        assert_eq!(outcome.undecided, [MISSING.to_owned()].into());
        assert!(
            outcome.lines.iter().any(|l| l.contains(" merge:")),
            "{:?}",
            outcome.lines
        );
    }
}

#[test]
fn a_pass_reads_activity_and_decides_with_cached_requests() {
    let mut fake = github();
    let first = pass(&fake, State::default(), &[], &[REPO]);
    assert_eq!(
        first.lines,
        [
            "cgwalters-forge/agentic-job#40 activity: cgwalters-bot labeled needs-human (state)",
            "cgwalters-forge/agentic-job#537 activity: cgwalters reviewed (approved) (direction)",
            "cgwalters-forge/agentic-job activity: cgwalters-bot pushed refs/heads/dispatch/x (state)",
            "cgwalters-forge/agentic-job#5 skip: pull request author is not followed",
            "cgwalters-forge/agentic-job#470 488f45ebacd0 merge: review approved and checks green",
        ]
    );
    assert_eq!((first.errors, first.activity, first.in_flight), (0, 3, 1));
    assert_eq!(first.state.interval_seconds, MIN_INTERVAL_SECONDS);
    assert!(
        fake.sent
            .borrow()
            .iter()
            .all(|(_, validator)| validator.is_none())
    );
    // The review job's run keeps only what its check reads.
    let run = &first.state.responses[&format!("{API_ROOT}repos/{REPO}/actions/runs/{REVIEW_RUN}")];
    let mut kept = job_run(&HEAD.into());
    kept["head_branch"] = "dispatch/implement/agent-run-38180063797".into();
    kept["display_title"] = Value::Null;
    assert_eq!(run["body"], kept);
    // Events keep only what the pass reads.
    let events = &first.state.responses[&format!("{API_ROOT}repos/{REPO}/events?per_page=100")];
    assert_eq!(
        events["body"][0]["payload"],
        json!({"action": null, "ref": "refs/heads/dispatch/x", "number": null, "review": null, "label": null})
    );

    // Nothing changed: every GET is revalidated and answered 304 from the
    // saved state, and the decision is the same.
    fake.sent.borrow_mut().clear();
    let saved = State::from_json(&first.state.to_json()).unwrap();
    let second = pass(&fake, saved, &[], &[REPO]);
    assert_eq!(second.lines, first.lines[3..]);
    let sent = fake.sent.borrow().clone();
    assert_eq!(sent.len(), 7);
    assert!(
        sent.iter().all(|(_, validator)| validator.is_some()),
        "{sent:?}"
    );
    assert!(
        sent.iter()
            .any(|(_, v)| v.as_deref() == Some("If-Modified-Since: Mon, 12 Oct 2026 00:00:00 GMT"))
    );
    assert_eq!(second.state.responses, first.state.responses);

    // New activity is read, an event GitHub published late under an older
    // id included; events already read are not repeated.
    let events = fake
        .rest
        .get_mut(&format!("{API_ROOT}repos/{REPO}/events?per_page=100"))
        .unwrap();
    events.0 = Some("\"e2\"");
    let mut list = events.3.as_array().unwrap().clone();
    list.push(event(
        7,
        "IssueCommentEvent",
        "cgwalters",
        json!({"issue": {"number": 470}}),
    ));
    events.3 = Value::Array(list);
    let third = pass(&fake, second.state, &[REPO], &[]);
    assert_eq!(
        third.lines,
        ["cgwalters-forge/agentic-job#470 activity: cgwalters commented (direction)"]
    );
    // Only what this pass used is kept.
    assert_eq!(third.state.responses.len(), 1);
}

#[test]
fn classic_protection_is_read_and_unreadable_protection_is_an_error() {
    let mut fake = github();
    fake.page(
        &format!("repos/{REPO}/branches/main"),
        None,
        None,
        protected(json!([{"context": "build", "app_id": null}])),
    );
    let outcome = pass(&fake, State::default(), &[], &[REPO]);
    assert_eq!(
        outcome.lines.last().unwrap(),
        "cgwalters-forge/agentic-job#470 488f45ebacd0 wait: checks pending: build"
    );
    fake.page(
        &format!("repos/{REPO}/branches/main"),
        None,
        None,
        json!({"protected": true}),
    );
    let outcome = pass(&fake, State::default(), &[], &[REPO]);
    assert_eq!(outcome.errors, 1);
    assert_eq!(
        outcome.lines.last().unwrap(),
        "cgwalters-forge/agentic-job#470 error: branch protection's required checks are unreadable"
    );
}

#[test]
fn a_list_that_grows_past_its_page_is_followed_on_a_304() {
    let mut fake = github();
    let comments = format!("{API_ROOT}repos/{REPO}/issues/470/comments?per_page=100");
    fake.rest.get_mut(&comments).unwrap().2 = None;
    let first = pass(&fake, State::default(), &[], &[REPO]);
    // The first page is unchanged, but its Link names a second one now.
    fake.rest.get_mut(&comments).unwrap().2 = Some(format!("{comments}&page=2"));
    fake.sent.borrow_mut().clear();
    pass(&fake, first.state, &[], &[REPO]);
    assert!(
        fake.sent
            .borrow()
            .iter()
            .any(|(url, _)| *url == format!("{comments}&page=2"))
    );
}

#[test]
fn a_304_without_link_keeps_the_cached_pages() {
    let mut fake = github();
    let comments = format!("{API_ROOT}repos/{REPO}/issues/470/comments?per_page=100");
    let second = format!("{comments}&page=2");
    fake.rest.get_mut(&comments).unwrap().2 = Some(second.clone());
    fake.rest
        .insert(second.clone(), (Some("\"c2\""), None, None, json!([])));
    let first = pass(&fake, State::default(), &[], &[REPO]);
    fake.bare_304 = true;
    fake.sent.borrow_mut().clear();
    let outcome = pass(&fake, first.state, &[], &[REPO]);
    assert!(fake.sent.borrow().iter().any(|(url, _)| *url == second));
    assert!(outcome.state.responses.contains_key(&second));
}

#[test]
fn idle_passes_back_off_and_a_change_resets_the_interval() {
    let fake = github();
    let mut state = pass(&fake, State::default(), &[REPO], &[]).state;
    assert_eq!(state.interval_seconds, MIN_INTERVAL_SECONDS);
    let mut seen = vec![];
    for _ in 0..3 {
        let idle = pass(&fake, state, &[REPO], &[]);
        assert!(idle.lines.is_empty(), "{:?}", idle.lines);
        seen.push(idle.state.interval_seconds);
        state = idle.state;
    }
    assert_eq!(seen, [600, 1200, 2400]);
    // A pull request in flight keeps it short, as poll.yml's chain does.
    assert_eq!(
        pass(&fake, state, &[REPO], &[REPO]).state.interval_seconds,
        MIN_INTERVAL_SECONDS
    );
}

#[test]
fn unreadable_activity_and_pages_count_as_errors() {
    let mut fake = github();
    // A full page of events none of which the last pass had: the gap is reported.
    let events: Vec<Value> = (200..300)
        .rev()
        .map(|id| {
            event(
                id,
                "IssueCommentEvent",
                "someone",
                json!({"issue": {"number": 1}}),
            )
        })
        .collect();
    fake.page(
        &format!("repos/{REPO}/events?per_page=100"),
        Some("\"e3\""),
        None,
        Value::Array(events),
    );
    // A Link header must not lead the token out of the API.
    let comments = format!("{API_ROOT}repos/{REPO}/issues/470/comments?per_page=100");
    fake.rest.get_mut(&comments).unwrap().2 = Some("https://evil.example/comments".into());
    let state = State {
        interval_seconds: MAX_INTERVAL_SECONDS,
        responses: [(
            format!("{API_ROOT}repos/{REPO}/events?per_page=100"),
            json!({"etag": "\"e0\"", "body": [{"id": "7"}]}),
        )]
        .into(),
        ..State::default()
    };
    let outcome = pass(&fake, state, &[], &[REPO]);
    assert_eq!(
        outcome.lines,
        [
            "cgwalters-forge/agentic-job activity: more than 100 events since the last pass; older ones were not read",
            "cgwalters-forge/agentic-job#5 skip: pull request author is not followed",
            "cgwalters-forge/agentic-job#470 error: pagination left the API: https://evil.example/comments",
        ]
    );
    assert_eq!(outcome.errors, 1);
    assert_eq!(outcome.state.interval_seconds, MIN_INTERVAL_SECONDS);
    assert!(
        !fake
            .sent
            .borrow()
            .iter()
            .any(|(url, _)| !url.starts_with(API_ROOT))
    );
    // An unknown repository fails that repository only.
    let outcome = pass(&fake, State::default(), &["o/missing"], &[]);
    assert_eq!(outcome.errors, 1);
    assert!(
        outcome.lines[0].starts_with("o/missing error: unexpected GET"),
        "{:?}",
        outcome.lines
    );
}

#[test]
fn invalid_inputs_are_refused_before_any_request() {
    let fake = github();
    let owned = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let many: Vec<String> = (0..=POLL_REPOSITORY_LIMIT)
        .map(|i| format!("o/r{i}"))
        .collect();
    let tracker = "cgwalters-forge/tracker";
    for (watch, operator, dispatch, review) in [
        (owned(&[]), "cgwalters", tracker, "review.yml"),
        (owned(&["o/r/../x"]), "cgwalters", tracker, "review.yml"),
        (owned(&[REPO]), "cg walters", tracker, "review.yml"),
        (owned(&[REPO]), "cgwalters", "tracker", "review.yml"),
        (many, "cgwalters", tracker, "review.yml"),
        // The review workflow is a file name, as `--dispatch-workflow` is.
        (
            owned(&[REPO]),
            "cgwalters",
            tracker,
            ".github/workflows/review.yml",
        ),
        (owned(&[REPO]), "cgwalters", tracker, "review"),
    ] {
        let config = Config {
            operator: operator.into(),
            bot: BOT.into(),
            dispatch_repo: dispatch.into(),
            tracking_repo: dispatch.into(),
            review_workflow: Some(review.into()),
            policy: PollPolicy::default(),
        };
        assert!(
            run(
                &fake,
                &fake,
                &config,
                State::default(),
                &watch,
                &[],
                None,
                now()
            )
            .is_err()
        );
    }
    assert!(fake.sent.borrow().is_empty());
    let mut apply = applying(&fake);
    apply.as_mut().unwrap().workflow = "../../../user/repos.yml".into();
    let watch = [REPO.to_owned()];
    assert!(
        run(
            &fake,
            &fake,
            &config(),
            State::default(),
            &watch,
            &watch,
            apply,
            now()
        )
        .is_err()
    );
    assert!(fake.sent.borrow().is_empty());
    for (name, valid) in [
        ("dispatch.yml", true),
        ("fix.yaml", true),
        ("dispatch", false),
        (".yml", false),
        ("a/b.yml", false),
        ("a%2fb.yml", false),
    ] {
        assert_eq!(validate_workflow(name).is_ok(), valid, "{name}");
    }
}

pub(super) fn applying<R: Rest>(dispatcher: &R) -> Option<Apply<'_, R>> {
    Some(Apply {
        dispatcher,
        workflow: "dispatch.yml".into(),
        pools: vec!["claude".into(), "openai".into()],
        git_ref: None,
    })
}

pub(super) fn applied(fake: &Fake, dispatcher: &Fake) -> Outcome {
    applied_after(fake, dispatcher, State::default())
}

#[test]
fn queue_only_repository_config_is_single_followed_repository() {
    for value in [json!({}), json!({"queueOnlyRepository": null})] {
        assert!(
            PollPolicy::from_json(&value)
                .unwrap()
                .queue_only_repository
                .is_none()
        );
    }
    for setting in [
        json!(false),
        json!([]),
        json!([REPO]),
        json!(""),
        json!("owner/*"),
        json!("other/repo"),
    ] {
        let value = json!({"follow": [REPO], "queueOnlyRepository": setting});
        assert!(PollPolicy::from_json(&value).is_err(), "{value}");
    }
    let policy = PollPolicy::from_json(&json!({
        "follow": [REPO], "queueOnlyRepository": REPO.to_uppercase()
    }))
    .unwrap();
    assert!(queue_only(&policy, REPO));
    assert!(!queue_only(&policy, "other/repo"));
}

/// `fixRounds` sets how many fix rounds a pull request gets before its
/// budget is exhausted, within its bounds, and the decision follows it.
#[test]
fn fix_rounds_are_configured_and_bounded() {
    for (setting, rounds) in [
        (json!(null), Some(FIX_ROUNDS)),
        (json!(1), Some(1)),
        (json!(FIX_ROUNDS_LIMIT), Some(FIX_ROUNDS_LIMIT)),
        (json!(0), None),
        (json!(FIX_ROUNDS_LIMIT + 1), None),
        (json!(-1), None),
        (json!("2"), None),
    ] {
        let policy = PollPolicy::from_json(&json!({"fixRounds": setting}));
        assert_eq!(policy.ok().map(|p| p.fix_rounds()), rounds, "{setting}");
    }
    let failing = pull(
        "pull-470",
        json!({"contexts": {"ci": {"conclusion": "FAILURE"}}}),
    );
    // A marker from before `fixRounds` with more rounds than its fixed
    // budget ran its diagnostic round, which is not run twice.
    for (fix_rounds, state, pool, expected) in [
        (
            None,
            json!({"rounds": FIX_ROUNDS - 1}),
            "",
            ("fix", Some(FIX_ROUNDS)),
        ),
        (
            None,
            json!({"rounds": FIX_ROUNDS}),
            "",
            ("needs-human", None),
        ),
        (
            Some(4),
            json!({"rounds": FIX_ROUNDS}),
            "",
            ("fix", Some(FIX_ROUNDS + 1)),
        ),
        (Some(1), json!({"rounds": 1}), "", ("needs-human", None)),
        (Some(1), json!({"rounds": 1}), "large", ("fix", Some(2))),
        (
            Some(3),
            json!({"rounds": 2, "diagnosed": true}),
            "large",
            ("needs-human", None),
        ),
        (
            Some(3),
            json!({"rounds": 3}),
            "large",
            ("needs-human", None),
        ),
        (Some(5), json!({"rounds": 3}), "", ("needs-human", None)),
        // The diagnostic round ends the rounds, short of the raised limit.
        (
            Some(3),
            json!({"rounds": 3, "diagnosed": true}),
            "large",
            ("needs-human", None),
        ),
        (
            Some(3),
            json!({"rounds": 3, "diagnosed": false}),
            "large",
            ("fix", Some(4)),
        ),
        (
            Some(3),
            json!({"rounds": 4, "diagnosed": true}),
            "large",
            ("needs-human", None),
        ),
        (
            Some(5),
            json!({"rounds": 4, "diagnosed": false}),
            "",
            ("fix", Some(5)),
        ),
    ] {
        let mut cfg = config();
        cfg.policy.fix_rounds = fix_rounds;
        cfg.policy.diagnostic_pool = pool.into();
        let mut state = state;
        state["sha"] = "older".into();
        let decision = decide(
            &cfg,
            &failing,
            &classify_checks(&failing, &required()),
            &marker(state.clone()),
            (None, None),
            &Outages::Off,
            now(),
        );
        assert_eq!(
            (decision.action, decision.round),
            expected,
            "{fix_rounds:?} {state}: {}",
            decision.reason
        );
        // Only ordinary rounds count, never the diagnostic one.
        let read = marker(state.clone());
        let ordinary = read.rounds - u64::from(read.diagnosed);
        assert_eq!(
            decision.fix_limit,
            decision.action == "needs-human" && ordinary >= cfg.policy.fix_rounds(),
            "{fix_rounds:?} {state}"
        );
    }
    // A caller at the most rounds, five, gets each of them
    // past the old two, and each round keeps the same checks: a labelled
    // or queued pull request starts none.
    let mut cfg = config();
    cfg.policy.fix_rounds = Some(FIX_ROUNDS_LIMIT);
    for rounds in 0..=FIX_ROUNDS_LIMIT {
        for (change, expected) in [
            (
                json!({}),
                if rounds < FIX_ROUNDS_LIMIT {
                    ("fix", Some(rounds + 1))
                } else {
                    ("needs-human", None)
                },
            ),
            (
                json!({"labels": {"nodes": [{"name": LABEL}]}}),
                ("skip", None),
            ),
            (json!({"mergeQueueEntry": {}}), ("skip", None)),
        ] {
            let mut pull = failing.clone();
            for (key, value) in change.as_object().into_iter().flatten() {
                pull[key] = value.clone();
            }
            let decision = decide(
                &cfg,
                &pull,
                &classify_checks(&pull, &required()),
                // As written past the old budget (`Marker::diagnosed`).
                &marker(json!({"rounds": rounds, "diagnosed": false, "sha": "older"})),
                (None, None),
                &Outages::Off,
                now(),
            );
            assert_eq!(
                (decision.action, decision.round),
                expected,
                "{rounds} {change}: {}",
                decision.reason
            );
        }
    }
    // Past the old budget the marker says which its last round was.
    for diagnosed in [false, true] {
        let state = json!({"rounds": LEGACY_FIX_ROUNDS + 1, "diagnosed": diagnosed});
        let read = marker(state.clone());
        assert_eq!((read.diagnosed, read.state()), (diagnosed, state));
    }
    assert_eq!(marker(json!({"rounds": 1})).state(), json!({"rounds": 1}));
    // A diagnostic round within the old budget, after `fixRounds: 1`.
    let state = json!({"rounds": 2, "diagnosed": true});
    assert_eq!(marker(state.clone()).state(), state);
}

#[test]
fn queue_only_repository_never_falls_back_to_direct_merge() {
    for queued in [false, true] {
        for apply in [false, true] {
            for repository in [None, Some("other/repo"), Some(REPO)] {
                let mut fake = github();
                if queued {
                    fake.rest
                        .get_mut(&format!("{API_ROOT}repos/{REPO}/rules/branches/main"))
                        .unwrap()
                        .3
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"type": "merge_queue"}));
                }
                let mut cfg = config();
                cfg.policy.queue_only_repository = repository.map(str::to_owned);
                let dispatcher = Fake::default();
                let outcome = run(
                    &fake,
                    &fake,
                    &cfg,
                    State::default(),
                    &[],
                    &[REPO.into()],
                    if apply { applying(&dispatcher) } else { None },
                    now(),
                )
                .unwrap();
                assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
                let blocked = !queued && repository == Some(REPO);
                let writes = fake.writes.borrow();
                assert_eq!(
                    writes.len(),
                    usize::from(apply && !blocked),
                    "{:?}",
                    outcome.lines
                );
                if apply && !blocked {
                    assert_eq!(writes[0].0.contains("enqueuePullRequest"), queued);
                    assert_eq!(
                        writes[0].1,
                        json!({"id": fake.pulls[&470]["id"], "head": HEAD})
                    );
                }
                if blocked {
                    assert!(
                        outcome
                            .lines
                            .iter()
                            .any(|l| l.contains("wait: queueOnlyRepository")),
                        "{:?}",
                        outcome.lines
                    );
                }
                assert!(dispatcher.writes.borrow().is_empty());
            }
        }
    }
}

#[test]
fn queue_only_repository_rechecks_rules_before_admission() {
    // A previously admitted merge decision must not turn into a direct
    // merge if the queue rule disappears before execution.
    for (rules, recovery) in [
        (json!([]), false),
        (json!({"unreadable": true}), false),
        (json!([]), true),
    ] {
        let mut fake = github();
        fake.page(
            &format!("repos/{REPO}/rules/branches/main"),
            None,
            None,
            rules.clone(),
        );
        let mut cfg = config();
        cfg.policy.queue_only_repository = (!recovery).then(|| REPO.into());
        cfg.policy.recover_auto_merge_queue = recovery;
        let mut pr = fake.pulls[&470].clone();
        if recovery {
            pr["autoMergeRequest"] = json!({"enabledAt": "2026-10-12T00:00:00Z"});
            pr["mergeStateStatus"] = json!("CLEAN");
        }
        let dispatcher = Fake::default();
        let mut pass = Pass::new(&fake, &fake, &cfg, now());
        pass.apply = applying(&dispatcher);
        let got = pass.take(
            REPO,
            &pr,
            &Checks {
                every: true,
                ..Checks::default()
            },
            (&Marker::default(), &[]),
            &step("merge", "approved"),
            None,
        );
        if recovery {
            assert!(got.unwrap().unwrap().contains(AUTO_MERGE_QUEUE_REQUIRED));
        } else if rules.is_array() {
            assert!(
                got.unwrap()
                    .unwrap()
                    .contains("not merged: queueOnlyRepository")
            );
        } else {
            assert!(got.is_err());
        }
        assert_eq!(pass.merged, 0);
        assert!(fake.writes.borrow().is_empty());
    }
}

#[test]
fn recover_auto_merge_queue_only_admits_eligible_prs() {
    for case in [
        "admit",
        "off",
        "preview",
        "capped",
        "no queue rule",
        "already queued",
        "unclean",
        "draft",
        "unapproved",
        "pending check",
        "blocked repository",
        "operator approval required",
        "late queue entry",
        "late cancellation",
        "late loss of approval",
        "late description edit",
        "late pending check",
    ] {
        let mut fake = github();
        if case != "no queue rule" {
            fake.rest
                .get_mut(&format!("{API_ROOT}repos/{REPO}/rules/branches/main"))
                .unwrap()
                .3
                .as_array_mut()
                .unwrap()
                .push(json!({"type": "merge_queue"}));
        }
        let mut cfg = config();
        cfg.policy = PollPolicy::from_json(&if case == "off" {
            json!({})
        } else {
            json!({"recoverAutoMergeQueue": true})
        })
        .unwrap();
        let p = fake.pulls.get_mut(&470).unwrap();
        p["autoMergeRequest"] = json!({"enabledAt": "2026-10-12T00:00:00Z"});
        p["mergeStateStatus"] = json!("CLEAN");
        p["timelineItems"] = json!({"nodes": []});
        let mut pending = p["commits"].clone();
        let check = &mut pending
            .pointer_mut("/nodes/0/commit/statusCheckRollup/contexts/nodes")
            .unwrap()[0];
        check["isRequired"] = true.into();
        check["status"] = "IN_PROGRESS".into();
        check["conclusion"] = Value::Null;
        match case {
            "already queued" => p["mergeQueueEntry"] = json!({"state": "QUEUED"}),
            "unclean" => p["mergeStateStatus"] = json!("BLOCKED"),
            "draft" => p["isDraft"] = true.into(),
            "unapproved" => p["reviews"]["nodes"] = json!([]),
            "pending check" => p["commits"] = pending,
            "blocked repository" => cfg.policy.no_merge.push(REPO.into()),
            "operator approval required" => {
                p["labels"]["nodes"] = json!([{"name": OPERATOR_APPROVAL_LABEL}])
            }
            "late queue entry" => {
                fake.late_pull_fields = Some(json!({"mergeQueueEntry": {"state": "QUEUED"}}))
            }
            "late cancellation" => fake.late_pull_fields = Some(json!({"autoMergeRequest": null})),
            "late loss of approval" => {
                fake.late_pull_fields =
                    Some(json!({"reviews": {"nodes": [], "pageInfo": {"hasPreviousPage": false}}}))
            }
            "late pending check" => fake.late_pull_fields = Some(json!({"commits": pending})),
            "late description edit" => {
                fake.late_pull_fields = Some(json!({"body": PARTIAL_BODY_PREFIX}));
            }
            _ => {}
        }
        let dispatcher = Fake::default();
        let caps = caps::Caps::new(caps::Limits {
            writes: Some(usize::from(case != "capped")),
            ..caps::Limits::default()
        });
        let outcome = run_capped(
            &fake,
            &fake,
            &cfg,
            State::default(),
            (&[], &[REPO.into()]),
            if case == "preview" {
                None
            } else {
                applying(&dispatcher)
            },
            Some(&caps),
            now(),
        )
        .unwrap();
        assert_eq!(outcome.errors, 0, "{case}: {:?}", outcome.lines);
        assert_eq!(
            outcome.merged,
            usize::from(case == "admit"),
            "{case}: {:?}",
            outcome.lines
        );
        if case == "preview" {
            assert!(
                outcome.lines.iter().any(|l| l.contains(
                    "merge: review approved and checks green; auto-merge has not queued it"
                )),
                "{:?}",
                outcome.lines
            );
        }
        assert!(dispatcher.writes.borrow().is_empty(), "{case}");
        if case == "admit" {
            assert_eq!(
                fake.writes.borrow().as_slice(),
                [(
                    ENQUEUE.into(),
                    json!({"id": fake.pulls[&470]["id"], "head": HEAD})
                )]
            );
            assert!(
                outcome
                    .lines
                    .iter()
                    .any(|l| l.contains("added to the merge queue after auto-merge left it out"))
            );
            fake.writes.borrow_mut().clear();
            let p = fake.pulls.get_mut(&470).unwrap();
            // The merge group failed, but the unchanged PR is still
            // CLEAN and auto-merge is still enabled on GitHub.
            p["timelineItems"] = json!({"nodes": [{
                "id": "R1", "reason": "failed_checks", "createdAt": "2026-10-12T01:30:00Z",
                "beforeCommit": {"oid": "merge-group-commit"}
            }]});
            let next = run(
                &fake,
                &fake,
                &cfg,
                State::default(),
                &[],
                &[REPO.into()],
                applying(&dispatcher),
                now(),
            )
            .unwrap();
            assert_eq!(next.errors, 0, "{:?}", next.lines);
            assert_eq!(next.merged, 0);
            assert!(fake.writes.borrow().is_empty());
        } else {
            let writes = fake.writes.borrow();
            assert!(writes.is_empty(), "{case}: {writes:?}");
        }
    }
}

#[test]
fn queued_merges_and_allowed_direct_methods_are_head_pinned() {
    for (queue, settings, method, moved, refused, expected_errors) in [
        (true, json!({}), "queue", false, false, 0),
        (true, json!({}), "queue", true, false, 1),
        (true, json!({}), "queue", false, true, 1),
        (
            false,
            json!({"allow_rebase_merge": true}),
            "REBASE",
            false,
            false,
            0,
        ),
        (
            false,
            json!({"allow_squash_merge": true}),
            "SQUASH",
            false,
            false,
            0,
        ),
        (
            false,
            json!({"allow_merge_commit": true}),
            "MERGE",
            false,
            false,
            0,
        ),
        (false, json!({}), "none", false, false, 1),
    ] {
        let mut fake = github();
        if queue {
            let rules = &mut fake
                .rest
                .get_mut(&format!("{API_ROOT}repos/{REPO}/rules/branches/main"))
                .unwrap()
                .3;
            rules
                .as_array_mut()
                .unwrap()
                .push(json!({"type": "merge_queue"}));
            fake.rest.remove(&format!("{API_ROOT}repos/{REPO}"));
        } else {
            fake.page(&format!("repos/{REPO}"), None, None, settings);
        }
        if moved {
            fake.pushed = Some((470, "different".into()));
        }
        if refused {
            fake.refused = vec![ENQUEUE];
        }
        let dispatcher = Fake::default();
        let mut cfg = config();
        cfg.policy.queue_only_repository = queue.then(|| REPO.to_owned());
        let outcome = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[REPO.into()],
            applying(&dispatcher),
            now(),
        )
        .unwrap();
        assert_eq!(
            outcome.errors, expected_errors,
            "{method}: {:?}",
            outcome.lines
        );
        assert!(dispatcher.writes.borrow().is_empty());
        let writes = fake.writes.borrow();
        if method == "none" {
            assert!(writes.is_empty());
            continue;
        }
        assert_eq!(writes.len(), 1);
        assert_eq!(
            writes[0].1,
            json!({"id": fake.pulls[&470]["id"], "head": HEAD})
        );
        if queue {
            assert_eq!(writes[0].0, ENQUEUE);
        } else {
            assert!(writes[0].0.contains(&format!("mergeMethod: {method}")));
        }
    }
}

#[test]
fn operator_approval_merges_only_at_head_through_the_normal_path() {
    for queue in [false, true] {
        for (login, oid, ci, merged) in [
            ("cgwalters", HEAD, "SUCCESS", true),
            ("cgwalters", "older", "SUCCESS", false),
            ("visitor", HEAD, "SUCCESS", false),
            ("cgwalters", HEAD, "PENDING", false),
        ] {
            let mut fake = github();
            if queue {
                fake.rest
                    .get_mut(&format!("{API_ROOT}repos/{REPO}/rules/branches/main"))
                    .unwrap()
                    .3
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"type": "merge_queue"}));
            }
            fake.pulls.insert(
                470,
                pull(
                    "pull-470",
                    json!({
                        "reviews": {"nodes": [review("APPROVED", user(login), oid, "")]},
                        "contexts": {"ci": {"conclusion": ci}}
                    }),
                ),
            );
            let dispatcher = Fake::default();
            let mut cfg = config();
            cfg.policy.queue_only_repository = queue.then(|| REPO.to_owned());
            let outcome = run(
                &fake,
                &fake,
                &cfg,
                State::default(),
                &[],
                &[REPO.into()],
                applying(&dispatcher),
                now(),
            )
            .unwrap();
            assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
            assert!(dispatcher.writes.borrow().is_empty());
            let writes = fake.writes.borrow();
            assert_eq!(
                writes.len(),
                usize::from(merged),
                "{queue} {login} {oid} {ci}: {:?}",
                outcome.lines
            );
            assert_eq!(outcome.merged, usize::from(merged));
            if merged {
                assert_eq!(
                    writes[0].1,
                    json!({"id": fake.pulls[&470]["id"], "head": HEAD})
                );
                assert_eq!(writes[0].0 == ENQUEUE, queue);
                if !queue {
                    assert!(writes[0].0.contains("mergePullRequest"));
                }
                assert!(
                    outcome.lines.iter().any(|line| line.starts_with(&format!(
                        "merge {REPO}#470: approved by the operator at {HEAD}"
                    ))),
                    "{:?}",
                    outcome.lines
                );
            }
        }
    }
}

#[test]
fn a_behind_head_is_updated_once_a_base_and_never_merged() {
    // #469 comes first, then #470; both approved and green on main.
    let (update, merge) = ("update", "merge");
    // A merge author whose pass has `unstall`, from a branch of the base
    // repository, and one from a fork, which the bot cannot push to.
    const UNSTALLED: &str = "unstalled";
    const FORKED: &str = "forked";
    for (queue, author, states, apply, expected, line) in [
        (
            false,
            BOT,
            [BEHIND, BEHIND],
            true,
            vec![(update, 469)],
            "#470 488f45ebacd0 merge: review approved and checks green -> not merged: behind main",
        ),
        (
            false,
            "updater",
            [BEHIND, BEHIND],
            true,
            vec![(update, 470)],
            "#469 488f45ebacd0 skip: behind main, left to its author",
        ),
        // With `unstall` (#666), a `mergeAuthors` head is updated too.
        (
            false,
            UNSTALLED,
            [BEHIND, BEHIND],
            true,
            vec![(update, 469)],
            "#469 488f45ebacd0 merge: review approved and checks green -> brought up to date with main; waits for the review of the new head",
        ),
        (
            false,
            UNSTALLED,
            ["CLEAN", BEHIND],
            true,
            vec![(merge, 469), (update, 470)],
            "#469 488f45ebacd0 merge: review approved and checks green -> merged",
        ),
        (
            false,
            FORKED,
            [BEHIND, BEHIND],
            true,
            vec![(update, 470)],
            "#469 488f45ebacd0 skip: behind main, left to its author",
        ),
        (
            false,
            BOT,
            ["CLEAN", BEHIND],
            true,
            vec![(merge, 469), (update, 470)],
            "#470 488f45ebacd0 merge: review approved and checks green -> brought up to date with main; waits for the review of the new head",
        ),
        (
            false,
            BOT,
            ["CLEAN", "CLEAN"],
            true,
            vec![(merge, 469), (merge, 470)],
            "#470 488f45ebacd0 merge: review approved and checks green -> merged",
        ),
        (
            true,
            BOT,
            [BEHIND, BEHIND],
            true,
            vec![(ENQUEUE, 469), (ENQUEUE, 470)],
            "#470 488f45ebacd0 merge: review approved and checks green -> added to the merge queue",
        ),
        (
            false,
            BOT,
            [BEHIND, BEHIND],
            false,
            vec![],
            "#469: approved by the operator at 488f45ebacd03a8bc88dceb3d703a5322850ce77",
        ),
    ] {
        let mut fake = github();
        if queue {
            fake.rest
                .get_mut(&format!("{API_ROOT}repos/{REPO}/rules/branches/main"))
                .unwrap()
                .3
                .as_array_mut()
                .unwrap()
                .push(json!({"type": "merge_queue"}));
        }
        let listed = if author == BOT {
            BOT.to_owned()
        } else {
            format!("{author}[bot]")
        };
        fake.page(
            &format!("repos/{REPO}/pulls?state=open&per_page=100"),
            None,
            None,
            json!([
                {"number": 469, "user": {"login": listed}},
                {"number": 470, "user": {"login": BOT}}
            ]),
        );
        fake.page(
            &format!("repos/{REPO}/issues/469/comments?per_page=100"),
            None,
            None,
            json!([]),
        );
        let mut p = pull(
            "pull-470",
            json!({"id": "pull-469", "number": 469, "mergeStateStatus": states[0]}),
        );
        let kind = if author == BOT { "User" } else { "Bot" };
        p["author"] = json!({"__typename": kind, "login": author});
        if author == UNSTALLED {
            p["isCrossRepository"] = false.into();
        }
        p["reviews"]["nodes"] = json!([review(
            "APPROVED",
            json!({"__typename": "User", "login": "cgwalters"}),
            HEAD,
            "approved"
        )]);
        fake.pulls.insert(469, p);
        let p = fake.pulls.get_mut(&470).unwrap();
        p["id"] = "pull-470".into();
        p["mergeStateStatus"] = states[1].into();
        let mut cfg = config();
        cfg.policy = PollPolicy::from_json(
            &json!({"mergeAuthors": ["updater[bot]", "unstalled[bot]", "forked[bot]"]}),
        )
        .unwrap();
        cfg.policy.unstall = matches!(author, UNSTALLED | FORKED);
        let dispatcher = Fake::default();
        let outcome = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[REPO.into()],
            if apply { applying(&dispatcher) } else { None },
            now(),
        )
        .unwrap();
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        assert!(
            outcome.lines.iter().any(|l| l.contains(line)),
            "{line}: {:?}",
            outcome.lines
        );
        let writes: Vec<_> = fake
            .writes
            .borrow()
            .iter()
            .map(|(query, variables)| {
                let kind = match query.as_str() {
                    UPDATE => update,
                    q if q.contains("mergePullRequest") => merge,
                    q => q,
                };
                assert_eq!(variables["head"], HEAD);
                (kind.to_owned(), variables["id"].clone())
            })
            .collect();
        let expected: Vec<_> = expected
            .iter()
            .map(|(kind, number)| (kind.to_string(), json!(format!("pull-{number}"))))
            .collect();
        assert_eq!(writes, expected, "{:?}", outcome.lines);
        assert!(dispatcher.writes.borrow().is_empty());
    }
}

#[test]
fn no_merge_blocks_direct_and_queued_merges_for_all_followed_authors() {
    for queued in [false, true] {
        for merge_only in [false, true] {
            for repositories in [vec![], vec!["upstream/other".into()], vec![REPO.into()]] {
                let blocked = repositories == vec![REPO.to_owned()];
                let mut fake = github();
                fake.page(
                    &format!("repos/{REPO}"),
                    None,
                    None,
                    json!({"allow_rebase_merge": true}),
                );
                if queued {
                    fake.rest
                        .get_mut(&format!("{API_ROOT}repos/{REPO}/rules/branches/main"))
                        .unwrap()
                        .3
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"type": "merge_queue"}));
                }
                let mut p = pull(
                    "pull-470",
                    json!({"isCrossRepository": false,
                        "headRepositoryOwner": {"login": "cgwalters-forge"},
                        "headRefName": "bot/midstream",
                        "reviews": {"nodes": [review("APPROVED", user("cgwalters"), HEAD, "")]}}),
                );
                if merge_only {
                    p["author"] = json!({"__typename": "Bot", "login": "updater"});
                    fake.page(
                        &format!("repos/{REPO}/pulls?state=open&per_page=100"),
                        None,
                        None,
                        json!([{"number": 470, "user": {"login": "updater[bot]"}}]),
                    );
                }
                fake.pulls.insert(470, p);
                let mut cfg = config();
                cfg.policy.merge_authors = vec!["updater[bot]".into()];
                cfg.policy.head_owners = vec!["cgwalters-forge".into()];
                cfg.policy.no_merge = repositories;
                let dispatcher = Fake::default();
                let outcome = run(
                    &fake,
                    &fake,
                    &cfg,
                    State::default(),
                    &[],
                    &[REPO.into()],
                    applying(&dispatcher),
                    now(),
                )
                .unwrap();
                assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
                let writes = fake.writes.borrow();
                assert_eq!(
                    writes
                        .iter()
                        .any(|(q, _)| q.contains("mergePullRequest")
                            || q.contains("enqueuePullRequest")),
                    !blocked,
                    "queue={queued} merge_only={merge_only}: {:?}",
                    outcome.lines
                );
                if blocked {
                    assert!(writes.is_empty());
                    assert!(
                        outcome
                            .lines
                            .iter()
                            .any(|l| l.contains("wait: pr.noMerge:"))
                    );
                }
                assert!(dispatcher.writes.borrow().is_empty());
            }
        }
    }
}

/// The review job skips drafts, so a midstream one's conflict is rebased
/// unapproved, within the rebase rounds, as elsewhere.
#[test]
fn a_conflicting_midstream_draft_is_rebased_unapproved() {
    let p = pull(
        "pull-470",
        json!({"isDraft": true, "mergeable": CONFLICTING, "contexts": {"review": null}}),
    );
    for (repositories, rebased, want) in [
        (
            vec![],
            0,
            (
                "rebase",
                "conflicts with main; not approved, so rebase round 1 of 2",
            ),
        ),
        (
            vec![REPO.to_owned()],
            0,
            (
                "rebase",
                "conflicts with main; a midstream draft, so rebase round 1 of 2",
            ),
        ),
        (
            vec![REPO.to_owned()],
            2,
            (
                "needs-human",
                "2 rebase rounds used and 488f45ebacd0 still conflicts with main",
            ),
        ),
    ] {
        let mut cfg = config();
        cfg.policy.rebase_rounds = 2;
        cfg.policy.no_merge = repositories;
        let got = decide(
            &cfg,
            &p,
            &classify_checks(&p, &required()),
            &marker(json!({"rounds": 0, "rebased": rebased, "sha": "older"})),
            (None, None),
            &Outages::Off,
            now(),
        );
        assert_eq!((got.action, got.reason.as_str()), want);
    }

    // Its dispatched brief does not claim an approval it never had.
    let mut fake = github();
    fake.pulls.insert(470, p);
    let dispatcher = Fake::default();
    dispatcher.answers.borrow_mut().insert(
        DISPATCHES.into(),
        vec![(200, json!({"workflow_run_id": 1234}))],
    );
    let mut cfg = config();
    cfg.policy.rebase_rounds = 2;
    cfg.policy.no_merge = vec![REPO.to_owned()];
    let outcome = run(
        &fake,
        &fake,
        &cfg,
        State::default(),
        &[],
        &[REPO.into()],
        applying(&dispatcher),
        now(),
    )
    .unwrap();
    let writes = dispatcher.writes.borrow();
    let task = writes
        .first()
        .and_then(|(_, request)| request["inputs"]["task"].as_str())
        .unwrap_or_else(|| panic!("no dispatch: {:?}", outcome.lines));
    assert!(task.contains("is not approved and cannot merge"), "{task}");
    assert!(!task.contains("was approved"), "{task}");
    assert!(task.contains("This is rebase round 1 of 2."), "{task}");
}

#[test]
fn a_clean_midstream_draft_waits_for_promotion_unlabelled() {
    for repositories in [vec![], vec![REPO.to_owned()]] {
        let midstream = !repositories.is_empty();
        let mut fake = github();
        fake.pulls
            .insert(470, pull("pull-470", json!({"isDraft": true})));
        let mut cfg = config();
        cfg.policy.no_merge = repositories;
        let dispatcher = Fake::default();
        let outcome = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[REPO.into()],
            applying(&dispatcher),
            now(),
        )
        .unwrap();
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        let line = |text: &str| outcome.lines.iter().any(|l| l.contains(text));
        let kinds: Vec<_> = outcome.waits.iter().map(|w| w.kind).collect();
        let labels = fake
            .writes
            .borrow()
            .iter()
            .any(|(q, _)| q.contains("/labels"));
        if midstream {
            assert!(
                line(&format!("wait: {PROMOTE_WAIT}")),
                "{:?}",
                outcome.lines
            );
            assert_eq!(kinds, ["promote"]);
            assert!(fake.writes.borrow().is_empty());
        } else {
            assert!(
                line("needs-human: a draft with no checkpoint"),
                "{:?}",
                outcome.lines
            );
            assert_eq!(kinds, ["needs-human"]);
            assert!(labels);
        }
        assert!(dispatcher.writes.borrow().is_empty());
    }
}

/// `rebaseBehind` (agent-board#1419): a clean pull request waiting on the
/// operator, a midstream draft or an approve wait in our own space, is
/// rebased once it is more than that many commits behind its base and
/// GitHub says it rebases; otherwise it keeps its wait.
#[test]
fn rebase_behind_rebases_stale_heads_waiting_on_the_operator() {
    let compare = format!("repos/{REPO}/compare/main...{HEAD}?per_page=1");
    let paths = json!({"nodes": [{"path": ".github/pass.json", "changeType": "MODIFIED"}],
        "pageInfo": {"hasNextPage": false}});
    let midstream = json!({"isDraft": true});
    let approve = json!({"files": paths});
    let pending = json!({"files": paths,
        "contexts": {"ci": {"status": "IN_PROGRESS", "conclusion": null}}});
    let mut wrong_rollup = pull("pull-470", approve.clone());
    wrong_rollup["commits"]["nodes"][0]["commit"]["oid"] = json!("f".repeat(40));
    let auto_merge = json!({"enabledAt": "2026-10-12T00:00:00Z"});
    let armed = json!({"files": paths, "mergeStateStatus": BEHIND,
        "autoMergeRequest": auto_merge});
    let conflicting = json!({"isDraft": true, "mergeable": CONFLICTING});
    let (update, promote) = (Some("update"), Some("promote"));
    // The comparison's `behind_by` (none unreadable), the pull request's
    // `rebaseable`, whether the repository is ours, whether the comparison
    // was read, and the update or the wait, if either.
    for (name, change, threshold, behind, rebaseable, ours, compared, step) in [
        (
            "midstream past it",
            &midstream,
            100,
            Some(120),
            true,
            true,
            true,
            update,
        ),
        (
            "shared upstream",
            &midstream,
            100,
            Some(120),
            true,
            true,
            true,
            promote,
        ),
        (
            "unreadable shared head",
            &midstream,
            100,
            Some(120),
            true,
            true,
            true,
            promote,
        ),
        (
            "prior fix running",
            &midstream,
            100,
            Some(120),
            true,
            true,
            false,
            promote,
        ),
        (
            "prior fix finished",
            &midstream,
            100,
            Some(120),
            true,
            true,
            true,
            update,
        ),
        (
            "unnamed fix on this head",
            &midstream,
            100,
            Some(120),
            true,
            true,
            false,
            promote,
        ),
        (
            "unnamed fix on this head timed out",
            &midstream,
            100,
            Some(120),
            true,
            true,
            true,
            update,
        ),
        (
            "outside the fix bounds",
            &midstream,
            100,
            Some(120),
            true,
            true,
            true,
            promote,
        ),
        (
            "unresolved claim",
            &midstream,
            100,
            Some(120),
            true,
            true,
            false,
            promote,
        ),
        (
            "late claim",
            &midstream,
            100,
            Some(120),
            true,
            true,
            true,
            promote,
        ),
        (
            "approval only",
            &json!({"isCrossRepository": false}),
            100,
            Some(101),
            true,
            true,
            false,
            Some("approve"),
        ),
        (
            "midstream at it",
            &midstream,
            100,
            Some(100),
            true,
            true,
            true,
            promote,
        ),
        ("off", &midstream, 0, Some(120), true, true, false, promote),
        (
            "unreadable",
            &midstream,
            100,
            None,
            true,
            true,
            true,
            promote,
        ),
        (
            "not rebaseable",
            &midstream,
            100,
            Some(120),
            false,
            true,
            true,
            promote,
        ),
        (
            "approve wait",
            &approve,
            100,
            Some(101),
            true,
            true,
            true,
            update,
        ),
        (
            "approve wait elsewhere",
            &approve,
            100,
            Some(101),
            true,
            false,
            false,
            Some("approve"),
        ),
        (
            "approve wait with pending checks",
            &pending,
            100,
            Some(101),
            true,
            true,
            false,
            Some("approve"),
        ),
        (
            "initial check rollup is for another head",
            &approve,
            100,
            Some(101),
            true,
            true,
            false,
            Some("approve"),
        ),
        (
            "late check rollup is for another head",
            &approve,
            100,
            Some(101),
            true,
            true,
            true,
            Some("approve"),
        ),
        (
            "auto-merge already on",
            &armed,
            100,
            Some(101),
            true,
            true,
            false,
            Some("approve"),
        ),
        (
            "auto-merge turned on before write",
            &approve,
            100,
            Some(101),
            true,
            true,
            true,
            Some("approve"),
        ),
        (
            "auto-merge turned on during check pagination",
            &approve,
            100,
            Some(101),
            true,
            true,
            true,
            Some("approve"),
        ),
        (
            "labels became incomplete during check pagination",
            &approve,
            100,
            Some(101),
            true,
            true,
            true,
            Some("approve"),
        ),
        (
            "single dependency admission",
            &approve,
            100,
            Some(101),
            true,
            true,
            true,
            update,
        ),
        (
            "unreadable dependency admission",
            &approve,
            100,
            Some(101),
            true,
            true,
            true,
            Some("approve"),
        ),
        (
            "new hold after dependency admission",
            &approve,
            100,
            Some(101),
            true,
            true,
            true,
            Some("approve"),
        ),
        (
            "conflict",
            &conflicting,
            100,
            Some(120),
            true,
            true,
            false,
            None,
        ),
    ] {
        let mut fake = github();
        let mut initial = pull("pull-470", change.clone());
        if name == "initial check rollup is for another head" {
            initial["commits"] = wrong_rollup["commits"].clone();
        }
        if name.ends_with("during check pagination") {
            let contexts =
                &mut initial["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"];
            let checks = contexts["nodes"].as_array_mut().unwrap();
            for (i, check) in checks.iter_mut().enumerate() {
                check["id"] = json!(format!("check-{i}"));
            }
            contexts["totalCount"] = json!(checks.len() + 1);
            contexts["pageInfo"] = json!({"hasNextPage": true, "endCursor": "p1"});
            fake.check_pages = vec![json!([{"id": "extra", "__typename": "StatusContext",
                "context": "extra", "state": "SUCCESS"}])];
            let late = if name.starts_with("auto-merge") {
                json!({"autoMergeRequest": auto_merge})
            } else {
                json!({"labels": {"nodes": [], "pageInfo": {"hasNextPage": true}}})
            };
            fake.changed_after = Some((470, 2, late));
        }
        fake.pulls.insert(470, initial);
        if let Some(behind) = behind {
            fake.page(&compare, None, None, json!({"behind_by": behind}));
        }
        fake.page(
            &format!("repos/{REPO}/pulls/470"),
            None,
            None,
            json!({"head": {"sha": HEAD}, "rebaseable": rebaseable}),
        );
        let mut cfg = config();
        if !ours {
            cfg.dispatch_repo = "elsewhere/tracker".into();
        }
        cfg.policy.no_merge = vec![REPO.to_owned()];
        cfg.policy.operator_paths = vec![".github/pass.json".into()];
        cfg.policy.rebase_behind = threshold;
        match name {
            "shared upstream" => {
                fake.shared_head = Some(json!({"headRef": {"associatedPullRequests": {
                    "nodes": [{"number": 55, "repository": {"nameWithOwner": "bootc-dev/bootc"}}],
                    "pageInfo": {"hasNextPage": false}}}}));
            }
            "unreadable shared head" => fake.shared_head = Some(Value::Null),
            "outside the fix bounds" => {
                cfg.policy.fix_bounds = FixBoundsSet::new(vec![
                    FixBounds::parse(
                        "repos = [\"other/repo\"]\n[outputs]\npush_to_pull_request_branch = { branches = [\"dispatch/**\"] }\n",
                    )
                    .unwrap(),
                ]);
            }
            "unnamed fix on this head" | "unnamed fix on this head timed out" => {
                let at = if name.ends_with("timed out") {
                    "2026-10-01T00:00:00Z"
                } else {
                    "2026-10-12T01:00:00Z"
                };
                let body = marker_body(&json!({"rounds": 1, "sha": HEAD, "at": at}), "Fix round.");
                fake.pulls.get_mut(&470).unwrap()["comments"] = json!({"nodes": [{
                    "id": "round", "fullDatabaseId": "77", "author": {"login": BOT},
                    "body": body, "createdAt": at}], "pageInfo": {"hasPreviousPage": false}});
            }
            "prior fix running" | "prior fix finished" | "unresolved claim" | "late claim" => {
                let (body, fields) = if name.starts_with("prior fix") {
                    let status = if name == "prior fix running" {
                        "in_progress"
                    } else {
                        "completed"
                    };
                    fake.page(
                        &format!("repos/{}/actions/runs/7", cfg.dispatch_repo),
                        None,
                        None,
                        json!({"status": status, "conclusion": "success"}),
                    );
                    (
                        marker_body(
                            &json!({"rounds": 1, "sha": "older", "run": 7,
                        "at": "2026-10-12T01:00:00Z"}),
                            "Fix round.",
                        ),
                        "round",
                    )
                } else {
                    let claim = json!({"from": "none", "round": 1, "sha": HEAD});
                    (format!("<!-- {CLAIM}: {claim} -->"), "claim")
                };
                let comments = json!({"nodes": [{"id": fields, "fullDatabaseId": "77",
                    "author": {"login": BOT}, "body": body, "createdAt": "2026-10-12T01:59:00Z"}],
                    "pageInfo": {"hasPreviousPage": false}});
                if name == "late claim" {
                    fake.late_pull_fields = Some(json!({"comments": comments}));
                } else {
                    fake.pulls.get_mut(&470).unwrap()["comments"] = comments;
                }
            }
            "approval only" => {
                cfg.policy.no_merge.clear();
                cfg.policy.operator_paths.clear();
            }
            _ => {}
        }
        cfg.policy.action_first = name == "auto-merge already on";
        if cfg.policy.action_first {
            fake.page(
                &action_first::approved_path(&cfg),
                None,
                None,
                json!({"incomplete_results": false, "total_count": 0, "items": []}),
            );
        }
        if name == "auto-merge turned on before write" {
            fake.late_pull_fields = Some(json!({"autoMergeRequest": auto_merge}));
        }
        if name == "late check rollup is for another head" {
            fake.late_pull_fields = Some(json!({"commits": wrong_rollup["commits"]}));
        }
        let admission = format!("repos/{REPO}/issues/470/comments?per_page=100");
        cfg.policy.hold_dependencies = name.ends_with("dependency admission");
        if cfg.policy.hold_dependencies {
            let pull = fake.pulls.get_mut(&470).unwrap();
            pull["body"] = json!("");
            pull["comments"] = json!({"nodes": [], "pageInfo": {"hasPreviousPage": false}});
            fake.page(&admission, None, None, json!([]));
            fake.page(
                &format!(
                    "repos/{REPO}/issues/470/dependencies/blocked_by?per_page={}",
                    crate::dependencies::LIMIT + 1
                ),
                None,
                None,
                json!([]),
            );
        }
        if name == "unreadable dependency admission" {
            fake.failing.push(format!("{API_ROOT}{admission}"));
        }
        if name == "new hold after dependency admission" {
            let state = json!({"update_head": "", "released": false, "reason": "blocked"});
            fake.late_pull_fields = Some(json!({"comments": {"nodes": [{
                "id": "hold", "fullDatabaseId": "77", "author": {"login": BOT},
                "body": format!("<!-- agent-board-dependencies: {state} -->"),
            }], "pageInfo": {"hasPreviousPage": false}}}));
        }
        let dispatcher = Fake::default();
        let outcome = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[REPO.into()],
            applying(&dispatcher),
            now(),
        )
        .unwrap();
        assert_eq!(outcome.errors, 0, "{name}: {:?}", outcome.lines);
        let updates: Vec<_> = (fake.writes.borrow().iter())
            .filter(|(q, _)| q == UPDATE)
            .map(|(_, variables)| variables["head"].clone())
            .collect();
        let rebased = step == update;
        let expected: Vec<_> = rebased.then(|| json!(HEAD)).into_iter().collect();
        assert_eq!(updates, expected, "{name}: {:?}", outcome.lines);
        let kinds: Vec<_> = outcome.waits.iter().map(|w| w.kind).collect();
        if rebased {
            assert!(kinds.is_empty(), "{name}: {kinds:?}");
            assert!(
                (outcome.lines.iter()).any(|l| l.contains("120 commits behind main, more than")
                    || l.contains("101 commits behind main, more than")),
                "{name}: {:?}",
                outcome.lines
            );
        } else if let Some(wait) = step {
            assert_eq!(kinds, [wait], "{name}: {:?}", outcome.lines);
        }
        let read = (fake.sent.borrow().iter()).any(|(url, _)| url.contains("/compare/"));
        assert_eq!(read, compared, "{name}");
        if name.ends_with("during check pagination") {
            assert_eq!(*fake.check_page_reads.borrow(), 2, "{name}");
            assert_eq!(*fake.pull_reads.borrow(), 3, "{name}");
        }
        if cfg.policy.hold_dependencies {
            let reads = (fake.sent.borrow().iter())
                .filter(|(url, _)| url.ends_with(&admission))
                .count();
            assert_eq!(reads, 1, "{name}");
        }
    }
}

#[test]
fn first_party_draft_ownership() {
    for (case, expected, ready, dispatched) in [
        ("ready", "marked ready for review", true, false),
        (
            "preview",
            "first-party bot draft has no checkpoint",
            false,
            false,
        ),
        ("checkpoint", "its checkpoint says budget", false, true),
        ("midstream", PROMOTE_WAIT, false, false),
        ("off", "a draft with no checkpoint", false, false),
        (
            "capped",
            "first-party bot draft has no checkpoint",
            false,
            false,
        ),
        ("late checkpoint", "draft changed", false, false),
        ("late hold", "draft changed", false, false),
        ("redrafted", "was converted to draft", false, false),
        ("late redraft", "draft changed", false, false),
        (
            "late stack change",
            "base retarget history changed",
            false,
            false,
        ),
        ("unread origin", "draft origin is unreadable", false, false),
        ("placeholder", "finish the work", false, true),
        ("incomplete description", "work is unfinished", false, false),
        ("incomplete commit", "work is unfinished", false, false),
        ("partial commit", "work is unfinished", false, false),
        (
            "unread message",
            "checkpoint evidence was not read whole",
            false,
            false,
        ),
        (
            "malformed checkpoint",
            "checkpoint is unreadable",
            false,
            false,
        ),
        ("held", "draft is held", false, false),
        (
            "dependency marker",
            "unreleased or unreadable dependency hold",
            false,
            false,
        ),
        (
            "running",
            "draft round pending on the previous head",
            false,
            false,
        ),
        ("unnamed", "previous head has no readable run", false, false),
        ("historical", "marked ready for review", true, false),
        (
            "failed previous round",
            UNSUCCESSFUL_DRAFT_ROUND,
            false,
            false,
        ),
        (
            "failed current round",
            UNSUCCESSFUL_DRAFT_ROUND,
            false,
            false,
        ),
        (
            "outside fix scope",
            "not a pull request from the bot's fork",
            false,
            false,
        ),
        ("claimed", "unresolved round claim", false, false),
        ("claimed preview", "unresolved round claim", false, false),
        (
            "orphaned claim",
            "claimed in comment 5 and never recorded",
            false,
            false,
        ),
        // Failing checks keep their recovery path, as without the option:
        // the failed round is counted and the next one starts.
        (
            "conflicted round",
            "counted, so fix round 2 of 2",
            false,
            true,
        ),
        (
            "deleted run",
            "previous head has no readable run",
            false,
            false,
        ),
    ] {
        let handoff = matches!(
            case,
            "redrafted"
                | "unread origin"
                | "incomplete description"
                | "incomplete commit"
                | "partial commit"
                | "unread message"
                | "held"
                | "dependency marker"
                | "unnamed"
                | "failed previous round"
                | "failed current round"
                | "deleted run"
                | "orphaned claim"
        );
        let mut fake = github();
        let mut fields = json!({"isDraft": true, "body": "Explain the review requirement.",
                "autoMergeRequest": null, "mergeQueueEntry": null, "updatedAt": "2026-10-12T01:00:00Z"});
        if case == "ready" {
            fields["contexts"] = json!({"review": null});
        }
        let mut draft = pull("pull-470", fields);
        let redraft = json!({"nodes": [{"__typename": "ConvertToDraftEvent"}],
                "pageInfo": {"hasPreviousPage": false}});
        draft["redrafts"] = match case {
            "redrafted" => redraft.clone(),
            "unread origin" => Value::Null,
            _ => json!({"nodes": [], "pageInfo": {"hasPreviousPage": false}}),
        };
        let head = draft["headRefOid"].clone();
        let commit = &mut draft["commits"]["nodes"][0]["commit"];
        commit["oid"] = head;
        commit["message"] = match case {
            "checkpoint" => checkpointed("budget").into(),
            "unread message" => Value::Null,
            "incomplete commit" => "This work is incomplete.".into(),
            "partial commit" => "[partial: budget] Implement the first half".into(),
            _ => "Finish the first batch".into(),
        };
        match case {
            "late checkpoint" => {
                fake.late_pull_fields = Some(json!({"body": checkpointed("budget")}));
            }
            "late hold" => {
                fake.late_pull_fields = Some(json!({"labels": {
                    "nodes": [{"name": "blocked"}], "pageInfo": {"hasNextPage": false}
                }}));
            }
            "late redraft" => fake.late_pull_fields = Some(json!({"redrafts": redraft})),
            "late stack change" => {
                fake.late_pull_fields = Some(json!({"stackChange": {"nodes": [
                        {"__typename": "BaseRefChangedEvent", "id": "e1",
                            "createdAt": "2026-10-12T01:30:00Z", "previousRefName": "release"}
                    ], "pageInfo": {"hasPreviousPage": false}}}));
            }
            "placeholder" => draft["title"] = "[partial: budget] draft".into(),
            "incomplete description" => draft["body"] = "This work is incomplete.".into(),
            "malformed checkpoint" => draft["body"] = CHECKPOINT_FENCE.into(),
            "held" => draft["labels"]["nodes"] = json!([{"name": "blocked"}]),
            "dependency marker" => dependency_record(
                &mut fake,
                json!({"update_head": "", "released": false, "reason": "blocked by other/repo#12"}),
            ),
            "outside fix scope" => draft["isCrossRepository"] = false.into(),
            "conflicted round" => draft["mergeable"] = CONFLICTING.into(),
            _ => {}
        }
        fake.pulls.insert(470, draft);
        let mut cfg = config();
        cfg.policy = PollPolicy::from_json(&if case == "off" {
            json!({})
        } else {
            json!({"readyFirstPartyDrafts": true})
        })
        .unwrap();
        if case == "late redraft" {
            // Check that the fresh draft-origin read still runs when the
            // poll also asks for check timestamps.
            cfg.policy.red_checks = Some(RedChecks::default());
            for qualifier in ["status:failure", "status:pending"] {
                fake.page(
                    &priority_turn::search_path(&cfg, qualifier),
                    None,
                    None,
                    json!({"items":[],"total_count":0,"incomplete_results":false}),
                );
            }
        }
        if case == "midstream" {
            cfg.policy.no_merge = vec![REPO.to_ascii_uppercase()];
        }
        cfg.policy.unstall = case == "placeholder";
        // Readiness keeps the stack admission of every other write.
        cfg.policy.stack_recovery = case == "late stack change";
        if matches!(
            case,
            "running"
                | "historical"
                | "unnamed"
                | "failed previous round"
                | "failed current round"
                | "conflicted round"
                | "deleted run"
        ) {
            let sha = if matches!(case, "failed current round" | "conflicted round") {
                HEAD
            } else {
                "older"
            };
            let mut state = json!({"rounds": 1, "sha": sha, "at": "2026-10-12T01:00:00Z"});
            if case != "unnamed" {
                state["run"] = 7.into();
            }
            fake.page(
                    &format!("repos/{REPO}/issues/470/comments?per_page=100"),
                    None,
                    None,
                    json!([{"id": 5, "user": {"login": BOT}, "body": marker_body(&state, "Fix round.")}]),
                );
            let run = format!("repos/{}/actions/runs/7", cfg.dispatch_repo);
            if case == "deleted run" {
                fake.missing.push(format!("{API_ROOT}{run}"));
            }
            fake.page(
                &run,
                None,
                None,
                match case {
                    "running" => json!({"status": "in_progress"}),
                    "failed previous round" | "conflicted round" => {
                        json!({"status": "completed", "conclusion": "failure"})
                    }
                    "failed current round" => {
                        json!({"status": "completed", "conclusion": "cancelled"})
                    }
                    _ => json!({"status": "completed", "conclusion": "success"}),
                },
            );
        }
        if matches!(case, "claimed" | "claimed preview" | "orphaned claim") {
            // A continuation's claim, posted before its marker; an
            // orphaned one's pass died before it was recorded.
            let claim = json!({"from": "none", "round": 1, "sha": HEAD});
            let at = if case == "orphaned claim" {
                "2026-10-11T00:00:00Z"
            } else {
                "2026-10-12T01:59:00Z"
            };
            fake.page(
                    &format!("repos/{REPO}/issues/470/comments?per_page=100"),
                    None,
                    None,
                    json!([{"id": 5, "user": {"login": BOT}, "created_at": at,
                        "body": format!("<!-- {CLAIM}: {claim} -->\nContinuation round 1: claimed.")}]),
                );
        }
        let dispatcher = Fake::default();
        dispatcher.answers.borrow_mut().insert(
            DISPATCHES.into(),
            vec![(200, json!({"workflow_run_id": 1234}))],
        );
        let caps = caps::Caps::new(caps::Limits {
            dispatch: Some(1),
            writes: Some(if case == "capped" { 0 } else { 10 }),
            status_changes: None,
        });
        let outcome = run_capped(
            &fake,
            &fake,
            &cfg,
            State::default(),
            (&[], &[REPO.into()]),
            if matches!(case, "preview" | "claimed preview") {
                None
            } else {
                applying(&dispatcher)
            },
            Some(&caps),
            now(),
        )
        .unwrap();
        assert_eq!(outcome.errors, 0, "{case}: {:?}", outcome.lines);
        assert!(
            outcome.lines.iter().any(|l| l.contains(expected)),
            "{case}: {:?}",
            outcome.lines
        );
        assert_eq!(outcome.dispatched, usize::from(dispatched), "{case}");
        let writes = fake.writes.borrow();
        if ready {
            assert_eq!(
                writes.as_slice(),
                [(
                    dependencies::READY.into(),
                    json!({"id": fake.pulls[&470]["id"]})
                )]
            );
        } else {
            assert!(
                writes.iter().all(|(query, _)| query != dependencies::READY),
                "{case}: {writes:?}"
            );
            if !matches!(
                case,
                "checkpoint" | "placeholder" | "off" | "malformed checkpoint" | "conflicted round"
            ) && !handoff
            {
                assert!(writes.is_empty(), "{case}: {writes:?}");
            }
        }
        // What readiness refuses, short of a live round, is published as
        // the operator's, as without the option.
        let waits: Vec<_> = outcome.waits.iter().map(|w| w.kind).collect();
        if handoff {
            assert_eq!(waits, ["needs-human"], "{case}: {:?}", outcome.lines);
        } else if matches!(case, "running" | "claimed") {
            assert!(waits.is_empty(), "{case}: {waits:?}");
        }
    }
}
