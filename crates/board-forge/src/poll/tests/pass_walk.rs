use super::*;

/// Another pass labels and then adds its stop while this one reads. The
/// stop it finds was labelled before this pass reads the label, so it is
/// not taken for a person's reset.
#[test]
fn a_stop_added_while_a_pass_reads_is_not_a_reset() {
    let comments = format!("{API_ROOT}repos/{REPO}/issues/470/comments?per_page=100");
    let mut fake = github();
    fake.pulls.insert(
        470,
        pull(
            "pull-470",
            json!({"contexts": {"review": {"state": "FAILURE"}}}),
        ),
    );
    fake.rest.get_mut(&comments).unwrap().3 = json!([
        {"id": 5, "user": {"login": BOT}, "body": marker_body(&json!({"rounds": FIX_ROUNDS, "sha": "older", "stopped": true}), "Stopped.")}
    ]);
    fake.labelled_after = Some(comments);
    let dispatcher = Fake::default();
    let outcome = applied(&fake, &dispatcher);
    assert!(
        outcome
            .lines
            .last()
            .unwrap()
            .ends_with("skip: labelled needs-human"),
        "{:?}",
        outcome.lines
    );
    assert!(fake.writes.borrow().is_empty());
    assert_eq!(dispatcher.writes.borrow().len(), 0);
}

/// A run named for this head is read only where the decision reads it, so
/// a run that cannot be read (deleted, or another repository's) does not
/// keep a labelled pull request in error or a person from resetting it.
#[test]
fn an_unreadable_run_does_not_hold_a_stop_or_its_reset() {
    let comments = format!("{API_ROOT}repos/{REPO}/issues/470/comments?per_page=100");
    let labelled = json!({"nodes": [{"name": LABEL}], "pageInfo": {"hasNextPage": false}});
    // Name, the pull request's change, the marker, and the line's end.
    type Case<'a> = (&'a str, Value, Value, &'a str);
    #[rustfmt::skip]
        let cases: Vec<Case> = vec![
            (
                "a labelled pull request is skipped without its run",
                json!({"labels": labelled}),
                json!({"rounds": 1, "sha": HEAD, "run": 7}),
                "skip: labelled needs-human",
            ),
            (
                "a stop whose label was taken off is reset without its run",
                json!({}),
                json!({"rounds": FIX_ROUNDS, "sha": HEAD, "run": 7, "stopped": true}),
                "rounds start again -> run started",
            ),
        ];
    for (name, mut change, marker, line) in cases {
        let mut fake = github();
        change["contexts"] = json!({"review": {"state": "FAILURE"}});
        fake.pulls.insert(470, pull("pull-470", change));
        fake.rest.get_mut(&comments).unwrap().3 = json!([
            {"id": 5, "user": {"login": BOT}, "body": marker_body(&marker, "Marker.")}
        ]);
        let dispatcher = Fake::default();
        let outcome = applied(&fake, &dispatcher);
        assert_eq!(outcome.errors, 0, "{name}: {:?}", outcome.lines);
        let got = outcome.lines.last().unwrap();
        assert!(got.ends_with(line), "{name}: {got}");
    }
}

/// Markers and claims are read back as the bot's, so a pass that would
/// write them as anyone else writes nothing.
#[test]
fn apply_writes_only_as_the_bot() {
    let mut fake = github();
    fake.pulls.insert(
        470,
        pull(
            "pull-470",
            json!({"contexts": {"review": {"state": "FAILURE"}}}),
        ),
    );
    fake.page("user", None, None, json!({"login": "someone"}));
    let dispatcher = Fake::default();
    let follow = [REPO.to_owned()];
    let error = run(
        &fake,
        &fake,
        &config(),
        State::default(),
        &[],
        &follow,
        applying(&dispatcher),
        now(),
    )
    .err()
    .unwrap();
    assert!(format!("{error:#}").contains("not the bot"), "{error:#}");
    assert!(fake.writes.borrow().is_empty());
    assert!(dispatcher.writes.borrow().is_empty());
}

#[test]
fn passes_that_read_the_same_marker_start_one_fix_round() {
    let comments = format!("{API_ROOT}repos/{REPO}/issues/470/comments?per_page=100");
    let read = json!({"id": 5, "user": {"login": BOT}, "body": marker_body(&json!({"rounds": 1, "sha": "older"}), "Fix round 1 of 2.")});
    let contender = |claims: Vec<Value>, late: Vec<Value>, id: u64| {
        let mut fake = github();
        fake.pulls.insert(
            470,
            pull(
                "pull-470",
                json!({"contexts": {"review": {"state": "FAILURE"}}}),
            ),
        );
        fake.rest.get_mut(&comments).unwrap().3 =
            Value::Array([read.clone()].into_iter().chain(claims).collect());
        fake.late = late;
        fake.answers.borrow_mut().insert(
            format!("{API_ROOT}repos/{REPO}/issues/470/comments"),
            vec![(201, json!({"id": id}))],
        );
        fake.answers.borrow_mut().insert(
            format!("{API_ROOT}repos/{REPO}/labels"),
            vec![(422, json!({}))],
        );
        fake
    };
    // The first pass to claim round 2 from the marker's write goes on.
    let first = contender(vec![], vec![], 99);
    let dispatcher = Fake::default();
    let outcome = applied(&first, &dispatcher);
    assert!(
        outcome
            .lines
            .last()
            .unwrap()
            .contains("fix: review requested changes -> "),
        "{:?}",
        outcome.lines
    );
    assert_eq!(dispatcher.writes.borrow().len(), 1);
    let body = first.writes.borrow()[0].1["body"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        parse_marker(CLAIM, &body).unwrap(),
        json!({"from": "5", "round": 2, "sha": HEAD})
    );
    // The winner's marker is written over its claim, not posted beside it:
    // the round is one comment, read as the newest marker.
    let (patched, marked) = first.writes.borrow()[1].clone();
    assert_eq!(
        patched,
        format!("PATCH {API_ROOT}repos/{REPO}/issues/comments/99")
    );
    let claim = |login: &str, body: &str, at: &str| json!({"id": 99, "user": {"login": login}, "created_at": at, "body": body});
    let recorded = claim(
        BOT,
        marked["body"].as_str().unwrap(),
        "2026-10-12T01:59:00Z",
    );
    let newest = find_marker(&[read.clone(), recorded.clone()], BOT);
    assert_eq!((newest.id, newest.rounds), (Some(99), 2));
    // B enqueues using its old round-1 snapshot after A's winning
    // read-back, but before A PATCHes claim 99. Its queue comment must
    // neither change the claim's identity nor hide A's dispatched round.
    let queued = json!({"id": 101, "user": {"login": BOT}, "body": marker_body(
            &json!({"rounds": 1, "sha": "older", "queue_only": true,
                "queue": {"head": HEAD, "seen": "removal", "tries": 1}}), "Merge queue.")});
    let before_patch = find_marker(&[read.clone(), queued.clone()], BOT);
    assert_eq!(claim_from(&before_patch), "5");
    let after_patch = find_marker(&[queued.clone(), recorded.clone(), read.clone()], BOT);
    assert_eq!((after_patch.id, after_patch.rounds), (Some(99), 2));
    assert_eq!(after_patch.sha.as_deref(), Some(HEAD));
    assert_eq!(after_patch.queue.as_ref().unwrap().tries, 1);
    let next = contender(vec![recorded.clone(), queued.clone()], vec![], 102);
    let next_dispatcher = Fake::default();
    let next_outcome = applied(&next, &next_dispatcher);
    assert_eq!(next_outcome.errors, 0, "{:?}", next_outcome.lines);
    assert_eq!(next_outcome.in_flight, 1, "{:?}", next_outcome.lines);
    assert!(next_dispatcher.writes.borrow().is_empty());
    // A later run-id PATCH remains visible too, and a newer stop still
    // wins rather than being undone by either queue state or that PATCH.
    let mut running = recorded.clone();
    let mut state = parse_marker(MARKER, text(&running, "/body")).unwrap();
    state["run"] = 7.into();
    running["body"] = marker_body(&state, "Run started.").into();
    assert_eq!(
        find_marker(&[queued.clone(), running.clone()], BOT).run,
        Some(7)
    );
    let mut stop = json!({"id": 100, "user": {"login": BOT}, "body": marker_body(
            &json!({"rounds": 1, "stopped": true}), "Stopped.")});
    assert!(find_marker(&[running.clone(), stop.clone(), queued.clone()], BOT).stopped);
    // A queue write can acknowledge a human reset without outranking
    // the reset round's older claim comment, or clearing another stop.
    let mut reset_queue = queued.clone();
    let mut state = parse_marker(MARKER, text(&reset_queue, "/body")).unwrap();
    state["queue_reset_from"] = 100.into();
    reset_queue["body"] = marker_body(&state, "Merge queue after reset.").into();
    let reset = find_marker(&[stop.clone(), reset_queue.clone()], BOT);
    assert_eq!(
        (reset.id, reset.rounds, reset.stopped),
        (Some(100), 0, false)
    );
    let mut retry_queue = queued.clone();
    retry_queue["id"] = 102.into();
    let retry = find_marker(&[retry_queue, stop.clone(), reset_queue.clone()], BOT);
    assert_eq!(
        (retry.id, retry.rounds, retry.stopped),
        (Some(100), 0, false)
    );
    assert_eq!(retry.queue.as_ref().unwrap().tries, 1);
    let mut reset_run = running;
    reset_run["id"] = 102.into();
    reset_queue["id"] = 103.into();
    let reset = find_marker(&[stop.clone(), reset_run, reset_queue.clone()], BOT);
    assert_eq!((reset.id, reset.rounds, reset.run), (Some(102), 2, Some(7)));
    stop["id"] = 104.into();
    reset_queue["id"] = 105.into();
    assert!(find_marker(&[stop, reset_queue], BOT).stopped);
    assert!(parse_marker(CLAIM, marked["body"].as_str().unwrap()).is_none());
    let comment = format!("POST repos/{REPO}/issues/470/comments");
    // A claim that lost is kept, never deleted ([`Pass::claim`]): the
    // losing cases write only their claim.
    let patch = format!("PATCH repos/{REPO}/issues/comments/100");
    let started = "fix: review requested changes -> run started";
    // Name, the claims a second pass reads with the marker, those posted
    // while it posts its own, its line, the bot's writes and the fix runs
    // it starts.
    type Case<'a> = (&'a str, Vec<Value>, Vec<Value>, &'a str, Vec<String>, usize);
    #[rustfmt::skip]
        let cases: Vec<Case> = vec![
            (
                "a second pass that read the same marker finds the first claim and stops",
                vec![],
                vec![claim(BOT, &body, "2026-10-12T01:59:00Z")],
                "-> not started: another pass went first with fix round 2, in comment 99",
                vec![comment.clone()],
                0,
            ),
            (
                "a second pass that finds the first claim already written as its marker stops",
                vec![],
                vec![recorded.clone()],
                "-> not started: another pass went first with fix round 2, in comment 99",
                vec![comment.clone()],
                0,
            ),
            (
                "a stop added while the pass claims is newer than its marker and stops it",
                vec![],
                vec![json!({"id": 98, "user": {"login": BOT}, "body": marker_body(&json!({"rounds": 1, "stopped": true}), "Stopped.")})],
                "-> not started: another pass went first with fix round 2, in comment 98",
                vec![comment.clone()],
                0,
            ),
            (
                "a claim read with the marker stops a pass without another claim",
                vec![claim(BOT, &body, "2026-10-12T01:59:00Z")],
                vec![],
                "-> not started: another pass went first with fix round 2, in comment 99",
                vec![],
                0,
            ),
            (
                "a claim that won and was never recorded goes to a human",
                vec![claim(BOT, &body, "2026-10-11T00:00:00Z")],
                vec![],
                "-> labelled needs-human",
                vec![
                    format!("POST repos/{REPO}/labels"),
                    format!("POST repos/{REPO}/issues/470/labels"),
                    comment.clone(),
                ],
                0,
            ),
            (
                "a claim on a different marker does not hold this one",
                vec![claim(BOT, &body.replace("\"from\":\"5\"", "\"from\":\"4\""), "2026-10-11T00:00:00Z")],
                vec![],
                started,
                vec![comment.clone(), patch.clone()],
                1,
            ),
            (
                "a visitor's claim is not the bot's",
                vec![claim("visitor", &body, "2026-10-12T01:59:00Z")],
                vec![],
                started,
                vec![comment.clone(), patch.clone()],
                1,
            ),
        ];
    for (name, claims, late, line, writes, dispatches) in cases {
        let second = contender(claims, late, 100);
        let dispatcher = Fake::default();
        let outcome = applied(&second, &dispatcher);
        let got = outcome.lines.last().unwrap();
        assert!(got.contains(line), "{name}: {got}");
        assert_eq!(written(&second.writes), writes, "{name}");
        assert_eq!(dispatcher.writes.borrow().len(), dispatches, "{name}");
    }
}

/// Without a `wip` to share, as a standalone poll, a pass starts at
/// most [`POLL_DISPATCH_LIMIT`] fix runs; with one, it starts as many as
/// its free slots, past that limit (agent-board#1025).
#[test]
fn a_pass_starts_at_most_its_dispatch_limit_of_fix_runs() {
    let mut fake = github();
    let numbers: Vec<u64> = (470..471 + POLL_DISPATCH_LIMIT as u64).collect();
    fake.page(
        &format!("repos/{REPO}/pulls?state=open&per_page=100"),
        Some("\"p2\""),
        None,
        numbers
            .iter()
            .map(|n| json!({"number": n, "user": {"login": BOT}}))
            .collect(),
    );
    for n in &numbers[1..] {
        fake.page(
            &format!("repos/{REPO}/issues/{n}/comments?per_page=100"),
            None,
            None,
            json!([]),
        );
    }
    for n in &numbers {
        fake.pulls.insert(
            *n,
            pull(
                "pull-470",
                json!({"number": n, "contexts": {"review": {"state": "FAILURE"}}}),
            ),
        );
    }
    let dispatcher = Fake::default();
    let outcome = applied(&fake, &dispatcher);
    assert_eq!(dispatcher.writes.borrow().len(), POLL_DISPATCH_LIMIT);
    assert!(
            outcome.lines.last().unwrap().ends_with(&format!(
                "fix: review requested changes -> not started: this pass started {POLL_DISPATCH_LIMIT} runs already"
            )),
            "{:?}",
            outcome.lines
        );
    // With the pass's `wip`, its free slots bound the runs instead: all
    // of them where there is room, else as many as fit, the rest held.
    // With `reviewPools`, the review job's runs in a repository the walk
    // reaches after these hold their slots from the start, and the
    // intake before the walk counts them too.
    let later = "zz/later".to_owned();
    let follow = [REPO.to_owned(), later.clone()];
    let since = (now() - time::Duration::days(1)).date();
    for path in ["events?per_page=100", "pulls?state=open&per_page=100"] {
        fake.page(&format!("repos/{later}/{path}"), None, None, json!([]));
    }
    for (active, reviews, started, last) in [
        (0, 0, numbers.len(), "run started".to_owned()),
        (8, 0, 2, "not started: wip: 10 of 10 runs active".to_owned()),
        (
            0,
            0,
            0,
            "not started: another pass is in progress".to_owned(),
        ),
        (0, 8, 2, "not started: wip: 10 of 10 runs active".to_owned()),
    ] {
        let mut cfg = config();
        cfg.policy.wip = Some(Wip {
            wip: 10,
            active,
            held: (last.contains("another pass")).then(|| "another pass is in progress".into()),
        });
        if reviews > 0 {
            cfg.policy.review_pools = vec!["claude".into()];
            let workflow = review_workflow(&cfg, REPO).unwrap();
            for repo in &follow {
                let runs: Vec<Value> = (0..reviews)
                        .filter(|_| *repo == later)
                        .map(|n| json!({"id": 900 + n, "status": "in_progress", "event": DISPATCH_EVENT,
                            "path": format!("{WORKFLOWS_DIR}{workflow}"), "repository": {"full_name": repo},
                            "display_title": format!("review {repo}#{n} {HEAD} (claude)")}))
                        .collect();
                fake.page(&format!("repos/{repo}/actions/workflows/{workflow}/runs?event={DISPATCH_EVENT}&created=%3E%3D{since}&per_page={REVIEW_DISPATCH_READS}"), None, None, json!({"workflow_runs": runs}));
                fake.reservations(repo, json!([]));
            }
            let (intake, _) = run_direction_capped(
                &fake,
                &fake,
                &cfg,
                State::default(),
                &follow,
                None,
                &caps::Caps::default(),
                now(),
                100,
                None,
            )
            .unwrap();
            assert_eq!(intake.reviewing, reviews, "{:?}", intake.lines);
        }
        let dispatcher = Fake::default();
        let outcome = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &follow,
            applying(&dispatcher),
            now(),
        )
        .unwrap();
        assert_eq!(
            dispatcher.writes.borrow().len(),
            started,
            "{:?}",
            outcome.lines
        );
        assert!(
            outcome.lines.last().unwrap().ends_with(&last),
            "{:?}",
            outcome.lines
        );
    }
    // The one left over is still in flight, so the next pass is soon.
    assert_eq!((outcome.errors, outcome.in_flight), (0, numbers.len()));
    assert_eq!(outcome.state.interval_seconds, MIN_INTERVAL_SECONDS);

    // A round another pass claimed first starts no run here, so it leaves
    // this pass's runs to the others.
    let claim = format!(
        "<!-- {CLAIM}: {} -->",
        json!({"from": "none", "round": 1, "sha": HEAD})
    );
    fake.rest
        .get_mut(&format!(
            "{API_ROOT}repos/{REPO}/issues/470/comments?per_page=100"
        ))
        .unwrap()
        .3 = json!([{"id": 6, "user": {"login": BOT}, "created_at": "2026-10-12T01:59:00Z", "body": claim}]);
    let dispatcher = Fake::default();
    let outcome = applied(&fake, &dispatcher);
    assert_eq!(dispatcher.writes.borrow().len(), POLL_DISPATCH_LIMIT);
    assert!(
        !outcome.lines.iter().any(|l| l.contains("runs already")),
        "{:?}",
        outcome.lines
    );
}

#[test]
fn stalled_head_report_cap_validation() {
    for (key, value, valid) in [
        ("stalledHeadReports", json!(0), true),
        ("stalledHeadReports", json!(1), true),
        ("stalledHeadReports", json!(3), true),
        ("stalledHeadReports", json!(4), false),
        ("stalledHeadReports", json!(true), false),
        ("stalledHeadReports", json!(-1), false),
        ("stopLapses", json!(0), true),
        ("stopLapses", json!(20), true),
        ("stopLapses", json!(21), false),
        ("stopLapses", json!(true), false),
    ] {
        let options = PollPolicy::from_json(&json!({key: value}));
        assert_eq!(options.is_ok(), valid, "{key} {value}");
        if let Ok(options) = options {
            let got = match key {
                "stalledHeadReports" => options.stalled_head_reports,
                _ => options.stop_lapses,
            };
            assert_eq!(got as u64, value.as_u64().unwrap());
        }
    }
}

#[test]
fn stalled_head_receipt_links_one_issue_in_its_repository() {
    let issue =
        |repo: &str, number| json!({"number": number, "repository": {"nameWithOwner": repo}});
    let upper = REPO.to_ascii_uppercase();
    for (case, nodes, more, expected) in [
        ("one", vec![issue(REPO, 12)], json!(false), Some(12)),
        (
            "case-insensitive",
            vec![issue(&upper, 12)],
            json!(false),
            Some(12),
        ),
        ("none", vec![], json!(false), None),
        (
            "two",
            vec![issue(REPO, 12), issue(REPO, 13)],
            json!(false),
            None,
        ),
        (
            "elsewhere",
            vec![issue("cgwalters-forge/other", 12)],
            json!(false),
            None,
        ),
        ("truncated", vec![issue(REPO, 12)], json!(true), None),
        (
            "completeness unknown",
            vec![issue(REPO, 12)],
            Value::Null,
            None,
        ),
        ("zero", vec![issue(REPO, 0)], json!(false), None),
    ] {
        let pull = json!({"closingIssuesReferences": {"nodes": nodes,
                "pageInfo": {"hasNextPage": more}}});
        assert_eq!(linked_issue(&pull, REPO), expected, "{case}");
    }
}

#[test]
fn stalled_head_report_requires_a_stable_public_head() {
    let exhausted = json!({"rounds": FIX_ROUNDS, "sha": "1".repeat(40)});
    // The last round's run, which left the head as it was.
    let unmoved = |rounds| json!({"rounds": rounds, "sha": HEAD, "run": 7});
    let labels = |names: &[&str], more| {
        json!({"labels": {"nodes": names.iter().map(|name| json!({"name": name})).collect::<Vec<_>>(),
                "pageInfo": {"hasNextPage": more}}})
    };
    // `rounds_used` of the receipt expected, if any.
    for (case, visibility, late, state, expected) in [
        (
            "labels truncated meanwhile",
            json!(false),
            Some(labels(&[], true)),
            exhausted.clone(),
            None,
        ),
        (
            "public",
            json!(false),
            None,
            exhausted.clone(),
            Some(FIX_ROUNDS),
        ),
        ("private", json!(true), None, exhausted.clone(), None),
        ("unknown", Value::Null, None, exhausted.clone(), None),
        (
            "moved",
            json!(false),
            Some(json!({"headRefOid": "2".repeat(40)})),
            exhausted.clone(),
            None,
        ),
        (
            "closed",
            json!(false),
            Some(json!({"state": "CLOSED"})),
            exhausted.clone(),
            None,
        ),
        (
            "made private",
            json!(false),
            Some(json!({"baseRepository": {"isPrivate": true}})),
            exhausted.clone(),
            None,
        ),
        (
            "stopped meanwhile",
            json!(false),
            Some(labels(&[LABEL], false)),
            exhausted.clone(),
            None,
        ),
        (
            "stopped meanwhile with mixed-case label",
            json!(false),
            Some(labels(&["Needs-Human"], false)),
            exhausted.clone(),
            None,
        ),
        (
            "label completeness unknown",
            json!(false),
            Some(json!({"labels": {"nodes": []}})),
            exhausted.clone(),
            None,
        ),
        // `redChecks`' fresh read holds the stop, and so its receipt.
        (
            "checks recovered meanwhile",
            json!(false),
            Some(json!({"commits": pull("pull-470", json!({}))["commits"]})),
            exhausted.clone(),
            None,
        ),
        (
            "delimiter",
            json!(false),
            None,
            exhausted.clone(),
            Some(FIX_ROUNDS),
        ),
        (
            "after the diagnostic round",
            json!(false),
            None,
            json!({"rounds": FIX_ROUNDS + 1, "diagnosed": true, "sha": "1".repeat(40)}),
            Some(FIX_ROUNDS),
        ),
        (
            "last round pushed nothing",
            json!(false),
            None,
            unmoved(FIX_ROUNDS),
            Some(FIX_ROUNDS),
        ),
        (
            "earlier round pushed nothing",
            json!(false),
            None,
            unmoved(FIX_ROUNDS - 1),
            None,
        ),
        (
            "last round pushed nothing on partial work",
            json!(false),
            None,
            unmoved(FIX_ROUNDS),
            Some(FIX_ROUNDS),
        ),
        // An unrecognised queue removal of an empty-fix stop keeps its receipt.
        (
            "last round pushed nothing, then dequeued",
            json!(false),
            None,
            unmoved(FIX_ROUNDS),
            Some(FIX_ROUNDS),
        ),
    ] {
        let mut fake = github();
        fake.late_pull_fields = late;
        fake.page(
            "repos/cgwalters-forge/tracker/actions/runs/7",
            None,
            None,
            json!({"status": "completed", "conclusion": "failure", "run_attempt": 1,
                    "created_at": "2026-10-12T01:00:00Z", "updated_at": "2026-10-12T01:30:00Z"}),
        );
        let check = if case == "delimiter" {
            "ci; stalled-head: not a receipt"
        } else {
            "ci"
        };
        let partial = case == "last round pushed nothing on partial work";
        let recovered = case == "checks recovered meanwhile";
        let mut policy =
            PollPolicy::from_json(&json!({"stalledHeadReports": 1, "unstall": partial})).unwrap();
        if recovered {
            policy.red_checks = Some(RedChecks::default());
            for status in ["failure", "pending"] {
                fake.page(
                        &format!("search/issues?q=author%3A{BOT}+user%3Acgwalters-forge+user%3A{BOT}+is%3Apr+is%3Aopen+status%3A{status}+archived%3Afalse&sort=updated&order=asc&per_page=100"),
                        None,
                        None,
                        json!({"incomplete_results": false, "total_count": 0, "items": []}),
                    );
            }
        }
        let dequeued = case == "last round pushed nothing, then dequeued";
        let mut fields = json!({
            "baseRepository": {"nameWithOwner": REPO, "isPrivate": visibility,
                "defaultBranchRef": {"name": "main"}},
            "title": if partial { "[partial: runtime] Example" } else { "Example" },
            "contexts": {"ci": {"name": check, "conclusion": "FAILURE",
                "detailsUrl": "https://example.org/reported"}},
        });
        if dequeued {
            policy.merge_queue = Some(QUEUE_TRIES);
            fields["timelineItems"] = json!({"nodes": [{
                "id": "R1", "createdAt": "2026-10-12T01:30:00Z", "reason": "manually_removed",
                "beforeCommit": {"oid": HEAD}
            }]});
        }
        let (outcome, fake, dispatcher) = applied_policy(fake, policy, fields, state);
        if dequeued {
            assert!(
                outcome
                    .lines
                    .iter()
                    .any(|line| line.contains("which the poll does not retry")),
                "{case}: {:?}",
                outcome.lines
            );
        }
        assert_eq!(outcome.errors, 0, "{case}: {:?}", outcome.lines);
        // With a round left, the empty run is counted and the next starts.
        let counted = case == "earlier round pushed nothing";
        for (action, ran) in [("needs-human", !recovered && !counted), ("fix", counted)] {
            assert_eq!(
                outcome.steps.iter().any(|s| s.action == action && s.ran),
                ran,
                "{case}: {:?}",
                outcome.lines
            );
        }
        assert_eq!(fake.writes.borrow().is_empty(), recovered, "{case}");
        assert_eq!(dispatcher.writes.borrow().is_empty(), !counted, "{case}");
        if partial {
            assert!(
                outcome
                    .lines
                    .iter()
                    .any(|line| line.contains("(unfinished work)")),
                "{case}: {:?}",
                outcome.lines
            );
        }
        if case == "delimiter" {
            assert!(
                outcome
                    .lines
                    .iter()
                    .any(|line| { line.contains("check ci; stalled-head: not a receipt failed") }),
                "{:?}",
                outcome.lines
            );
        }
        let notes: Vec<_> = outcome.stalled_heads.iter().collect();
        assert_eq!(
            notes.len(),
            usize::from(expected.is_some()),
            "{case}: {:?}",
            outcome.lines
        );
        if let [(index, receipt)] = notes.as_slice() {
            assert!(outcome.lines[**index].contains(&format!("{REPO}#")));
            assert_eq!(receipt["head"], HEAD, "{case}");
            assert_eq!(receipt["rounds_used"].as_u64(), expected, "{case}");
            assert_eq!(
                receipt["failed_checks"],
                json!([{"name": check,
                    "untrusted_reported_url": "https://example.org/reported"}]),
                "{case}"
            );
        }
    }
}

#[test]
fn stalled_head_reports_do_not_take_the_later_fix_slot() {
    let numbers = [470, 471, 472];
    for (apply, action_first) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut baseline = None;
        for policy in [
            PollPolicy::default(),
            PollPolicy::from_json(&json!({"stalledHeadReports": 1})).unwrap(),
        ] {
            let cap = policy.stalled_head_reports;
            let mut fake = github();
            fake.page(
                &format!("repos/{REPO}/pulls?state=open&per_page=100"),
                None,
                None,
                numbers
                    .iter()
                    .map(|n| json!({"number": n, "user": {"login": BOT}}))
                    .collect(),
            );
            for n in numbers {
                let comments = if n < 472 {
                    json!([{"id": 5, "user": {"login": BOT}, "body": marker_body(
                            &json!({"rounds": FIX_ROUNDS, "sha": "1".repeat(40)}), "Fix round.") }])
                } else {
                    json!([])
                };
                fake.page(
                    &format!("repos/{REPO}/issues/{n}/comments?per_page=100"),
                    None,
                    None,
                    comments,
                );
                fake.pulls.insert(
                    n,
                    pull(
                        "pull-470",
                        json!({
                            "number": n, "contexts": {"ci": {"conclusion": "FAILURE"}}
                        }),
                    ),
                );
            }
            let mut cfg = config();
            cfg.policy = policy;
            cfg.policy.action_first = action_first;
            let dispatcher = Fake::default();
            let caps = caps::Caps::new(caps::Limits {
                dispatch: Some(1),
                ..Default::default()
            });
            let applying_now = || applying(&dispatcher).filter(|_| apply);
            let follow = [REPO.into()];
            let approved = action_first.then(|| {
                fake.page(
                    &action_first::approved_path(&cfg),
                    None,
                    None,
                    json!({
                        "incomplete_results": false, "total_count": 1,
                        "items": [{"repository_url": format!("{API_ROOT}repos/{REPO}"),
                            "number": 470, "user": {"login": BOT}, "pull_request": {}}],
                    }),
                );
                let prior = action_first::run_approved_capped(
                    &fake,
                    &fake,
                    &cfg,
                    &follow,
                    applying_now(),
                    &caps,
                    now(),
                    None,
                )
                .unwrap();
                assert_eq!(prior.0.errors, 0, "{:?}", prior.0.lines);
                assert!(prior.0.steps.iter().any(|s| s.number == 470 && s.ran));
                prior
            });
            let outcome = run_capped_after_direction(
                &fake,
                &fake,
                &cfg,
                State::default(),
                (&[], &follow),
                applying_now(),
                Some(&caps),
                now(),
                approved,
                false,
            )
            .unwrap();
            assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
            let taken: Vec<_> = outcome
                .steps
                .iter()
                .filter(|s| s.ran)
                .map(|s| (s.number, s.action))
                .collect();
            assert_eq!(
                taken,
                [(470, "needs-human"), (471, "needs-human"), (472, "fix")]
            );
            let notes: Vec<_> = outcome.stalled_heads.iter().collect();
            assert_eq!(notes.len(), cap);
            if let [(index, report)] = notes.as_slice() {
                assert!(outcome.lines[**index].starts_with(&format!("{REPO}#470 ")));
                assert_eq!(
                    **report,
                    json!({
                        "kind": "fix-round-limit", "repository": REPO, "pull": 470,
                        "mode": if apply { "apply" } else { "preview" },
                        "head": HEAD, "rounds_used": FIX_ROUNDS, "round_limit": FIX_ROUNDS,
                        "diagnosed": false, "recorded_run": null, "linked_issue": null,
                        "failed_checks": [{"name": "ci", "untrusted_reported_url": format!(
                            "https://github.com/{REPO}/actions/runs/38189583254/job/114620746365"
                        )}],
                    })
                );
            }
            let starts = dispatcher.writes.into_inner();
            assert_eq!(starts.len(), usize::from(apply));
            if let [(_, start)] = starts.as_slice() {
                assert_eq!(start["inputs"]["kind"], "fix");
                assert_eq!(start["inputs"]["item"], "472");
            }
            let effects = (
                caps.summary(),
                fake.sent.into_inner(),
                fake.writes.into_inner(),
                starts,
            );
            if cap == 0 {
                baseline = Some(effects);
            } else {
                assert_eq!(baseline.as_ref(), Some(&effects));
            }
        }
    }
}

/// A capped pass takes steps up to its caps and holds the rest whole,
/// writing nothing of them; a preview plans as many as an apply takes.
/// A fix round is a dispatch, a merge a write, each one step however
/// many requests it makes.
#[test]
fn caps_hold_whole_steps_past_their_limit() {
    let numbers = [470, 471, 472];
    let changes = json!({"contexts": {"review": {"state": "FAILURE"}}});
    let green = json!({});
    let fix = "fix: review requested changes";
    let merge = "merge: review approved and checks green";
    let limits = |dispatch, writes| caps::Limits {
        dispatch,
        writes,
        ..caps::Limits::default()
    };
    // Name, each pull request's change, the caps, the step, how many are
    // taken, and the dispatches and writes sent applying.
    type Case<'a> = (
        &'a str,
        &'a Value,
        caps::Limits,
        &'a str,
        usize,
        usize,
        usize,
    );
    let cases: Vec<Case> = vec![
        (
            "uncapped fix rounds",
            &changes,
            limits(None, None),
            fix,
            3,
            3,
            6,
        ),
        (
            "one fix round",
            &changes,
            limits(Some(1), Some(0)),
            fix,
            1,
            1,
            2,
        ),
        (
            "no fix round",
            &changes,
            limits(Some(0), None),
            fix,
            0,
            0,
            0,
        ),
        (
            "a write cap leaves fix rounds",
            &changes,
            limits(None, Some(0)),
            fix,
            3,
            3,
            6,
        ),
        (
            "one merge",
            &green,
            limits(Some(0), Some(1)),
            merge,
            1,
            0,
            1,
        ),
        ("two merges", &green, limits(None, Some(2)), merge, 2, 0, 2),
    ];
    for (name, change, limits, step, taken, dispatches, writes) in cases {
        let mut fake = github();
        fake.page(
            &format!("repos/{REPO}/pulls?state=open&per_page=100"),
            Some("\"p2\""),
            None,
            numbers
                .iter()
                .map(|n| json!({"number": n, "user": {"login": BOT}}))
                .collect(),
        );
        for n in numbers {
            fake.page(
                &format!("repos/{REPO}/issues/{n}/comments?per_page=100"),
                None,
                None,
                json!([]),
            );
            let mut change = change.clone();
            change["number"] = n.into();
            fake.pulls.insert(n, pull("pull-470", change));
        }
        let follow = [REPO.to_owned()];
        for apply in [false, true] {
            let dispatcher = Fake::default();
            let applying = applying(&dispatcher).filter(|_| apply);
            let caps = caps::Caps::new(limits);
            let outcome = run_capped(
                &fake,
                &fake,
                &config(),
                State::default(),
                (&[], &follow),
                applying,
                Some(&caps),
                now(),
            )
            .unwrap();
            let lines: Vec<&String> = outcome.lines.iter().filter(|l| l.contains(step)).collect();
            assert_eq!(lines.len(), numbers.len(), "{name}: {:?}", outcome.lines);
            let held: Vec<&&String> = lines
                .iter()
                .filter(|l| {
                    l.ends_with(" -> held by --max-dispatch")
                        || l.ends_with(" -> held by --max-writes")
                })
                .collect();
            // The first steps are taken, the rest held.
            assert_eq!(
                held.len(),
                numbers.len() - taken,
                "{name} {apply}: {lines:?}"
            );
            assert!(lines[taken..].iter().all(|l| held.contains(&l)), "{name}");
            assert_eq!(outcome.errors, 0, "{name}: {:?}", outcome.lines);
            let summary = caps.summary();
            let (dispatched, written) = match step == fix {
                true => (taken, 0),
                false => (0, taken),
            };
            assert!(
                summary.starts_with(&format!("summary: dispatched {dispatched}"))
                    && summary.contains(&format!("writes {written}"))
                    && summary.ends_with(&format!("held {}", numbers.len() - taken)),
                "{name}: {summary}"
            );
            let sent = (dispatcher.writes.borrow().len(), fake.writes.borrow().len());
            match apply {
                true => assert_eq!(sent, (dispatches, writes), "{name}"),
                false => assert_eq!(sent, (0, 0), "{name}: a preview wrote"),
            }
            fake.writes.borrow_mut().clear();
        }
    }
}

/// Only the pull request steps are capped, so a pass with a limit set
/// refuses the poll's other writers rather than let them write uncapped.
/// An uncapped pass, as in Actions without flags, still has them.
#[test]
fn caps_refuse_the_polls_other_writers() {
    let refusal = "caps cover pull request steps only";
    let limits = |dispatch, writes| caps::Limits {
        dispatch,
        writes,
        ..caps::Limits::default()
    };
    let writers = [
        json!({"operatorComments": {"repositories": [REPO]}}),
        json!({"notifications": {"reasons": ["comment"]}}),
        json!({"operatorAnswers": true}),
        json!({"lockCollaboratorItems": 1}),
    ];
    let follow = [REPO.to_owned()];
    for policy in &writers {
        for (limits, refused) in [
            (limits(None, None), false),
            (limits(Some(1), None), true),
            (limits(None, Some(3)), true),
            (limits(Some(0), Some(0)), true),
        ] {
            let fake = github();
            let mut cfg = config();
            cfg.policy = PollPolicy::from_json(policy).unwrap();
            let caps = caps::Caps::new(limits);
            let error = run_capped(
                &fake,
                &fake,
                &cfg,
                State::default(),
                (&[], &follow),
                None,
                Some(&caps),
                now(),
            )
            .err()
            .map(|e| format!("{e:#}"));
            match refused {
                true => assert!(
                    error.as_deref().is_some_and(|e| e.starts_with(refusal)),
                    "{policy} {limits:?}: {error:?}"
                ),
                false => assert_eq!(error, None, "{policy} {limits:?}"),
            }
        }
    }
}

/// Every write step that is not a run is held by `--max-writes` before
/// its first write: a stop, a refund, a retitle and a retarget write
/// nothing once the cap is spent.
#[test]
fn write_steps_are_held_by_max_writes() {
    let comments = format!("{API_ROOT}repos/{REPO}/issues/470/comments?per_page=100");
    let marked = |fake: &mut Fake, state: Value| {
        fake.rest.get_mut(&comments).unwrap().3 = json!([
            {"id": 5, "user": {"login": BOT}, "body": marker_body(&state, "Fix round.")}
        ]);
    };
    // Name, the step, and how the fake and the policy are set up for it.
    type Setup<'a> = Box<dyn Fn(&mut Fake) -> Value + 'a>;
    let cases: Vec<(&str, &str, Setup)> = vec![
        (
            "a draft with no checkpoint is a stop",
            "needs-human: a draft with no checkpoint",
            Box::new(|fake: &mut Fake| {
                fake.pulls.insert(
                    470,
                    pull(
                        "pull-470",
                        json!({"isDraft": true, "contexts": {"review": null}}),
                    ),
                );
                json!({})
            }),
        ),
        (
            "a round a broker outage failed is refunded",
            "refund: fix round 1's run",
            Box::new(|fake: &mut Fake| {
                fake.pulls.insert(
                    470,
                    pull(
                        "pull-470",
                        json!({"contexts": {"review": {"state": "FAILURE"}}}),
                    ),
                );
                marked(fake, json!({"rounds": 1, "sha": HEAD, "run": 7}));
                fake.page(
                        "repos/cgwalters-forge/tracker/actions/runs/7",
                        None,
                        None,
                        json!({"status": "completed", "conclusion": "failure", "updated_at": "2026-10-12T01:55:00Z"}),
                    );
                let issues = format!(
                    "{API_ROOT}repos/cgwalters-forge/tracker/issues?labels=outage&per_page=30"
                );
                fake.rest.insert(
                    format!("{issues}&state=open"),
                    (None, None, None, json!([])),
                );
                fake.rest.insert(
                        format!("{issues}&state=closed&since=2026-10-10T02:00:00Z"),
                        (None, None, None, json!([{"number": 9, "state": "closed",
                            "created_at": "2026-10-12T01:50:00Z", "closed_at": "2026-10-12T01:59:50Z",
                            "user": {"login": BOT}, "body": format!("{OUTAGE_MARKER}\nBroker unreachable.")}])),
                    );
                json!({"brokerOutage": {"repository": "cgwalters-forge/tracker", "author": BOT, "leadSeconds": 600}})
            }),
        ),
        (
            "a completed round is retitled",
            "retitle:",
            Box::new(|fake: &mut Fake| {
                let mut change = json!({"title": "[partial: stopped at a limit] Agent run 7", "body": "**Partial work.** Stopped."});
                change["commits"] = pull("pull-470", json!({}))["commits"].clone();
                change["commits"]["nodes"][0]["commit"]["message"] =
                    "docs: Explain it\n\nSay why.\n".into();
                fake.pulls.insert(470, pull("pull-470", change));
                marked(
                    fake,
                    json!({"rounds": 0, "continued": 1, "continuing": true, "sha": "older"}),
                );
                json!({"continuation": {"retitle": true}})
            }),
        ),
        (
            "a stack whose lower pull request merged is retargeted",
            "retarget: stacked on dispatch/469",
            Box::new(|fake: &mut Fake| {
                fake.pulls.insert(
                    470,
                    pull("pull-470", json!({"baseRefName": "dispatch/469"})),
                );
                fake.lower = vec![
                    json!({"number": 469, "state": "MERGED", "baseRefName": "main",
                        "author": {"login": BOT}, "isCrossRepository": false}),
                ];
                for path in ["rules/branches", "branches"] {
                    let main = fake.rest[&format!("{API_ROOT}repos/{REPO}/{path}/main")].clone();
                    fake.rest.insert(
                        format!("{API_ROOT}repos/{REPO}/{path}/dispatch%2F469"),
                        main,
                    );
                }
                json!({})
            }),
        ),
    ];
    let follow = [REPO.to_owned()];
    for (name, step, setup) in cases {
        let mut fake = github();
        let mut cfg = config();
        cfg.policy = PollPolicy::from_json(&setup(&mut fake)).unwrap();
        let dispatcher = Fake::default();
        let caps = caps::Caps::new(caps::Limits {
            writes: Some(0),
            ..caps::Limits::default()
        });
        let outcome = run_capped(
            &fake,
            &fake,
            &cfg,
            State::default(),
            (&[], &follow),
            applying(&dispatcher),
            Some(&caps),
            now(),
        )
        .unwrap();
        assert_eq!(outcome.errors, 0, "{name}: {:?}", outcome.lines);
        let line = outcome.lines.last().unwrap();
        assert!(
            line.contains(step) && line.ends_with(" -> held by --max-writes"),
            "{name}: {line}"
        );
        assert_eq!(written(&fake.writes), Vec::<String>::new(), "{name}");
        assert!(dispatcher.writes.borrow().is_empty(), "{name}");
        assert_eq!(
            caps.summary(),
            "summary: dispatched 0, writes 0/0, held 1",
            "{name}"
        );
    }
}

/// The steps that write nothing are not capped; runs are dispatches,
/// and every other step is a write, an action added later included.
/// Every wait the poll decides, by what a caller waiting on the pull
/// request makes of it ([`Stepped::progress`]): only those the poll
/// follows by itself move it, and one it does not know does not.
#[test]
fn decided_wait_kinds() {
    for (change, action, waiting) in [
        (
            json!({"mergeQueueEntry": {}}),
            "skip",
            WaitReason::Followed { since: None },
        ),
        (
            json!({"autoMergeRequest": {}}),
            "skip",
            WaitReason::Followed { since: None },
        ),
        (
            json!({"contexts": {"ci": {"status": "IN_PROGRESS", "conclusion": null}}}),
            "wait",
            WaitReason::Followed { since: None },
        ),
        (
            json!({"mergeable": "UNKNOWN"}),
            "wait",
            WaitReason::Followed { since: None },
        ),
        (
            json!({"reviews": {"nodes": []}}),
            "wait",
            WaitReason::Unreviewed,
        ),
        (
            json!({"labels": {"nodes": [{"name": LABEL}]}}),
            "skip",
            WaitReason::Person,
        ),
        (
            json!({"labels": {"nodes": [{"name": OPERATOR_APPROVAL_LABEL}]}}),
            "wait",
            WaitReason::Person,
        ),
    ] {
        let pull = pull("pull-470", change.clone());
        let decision = decide(
            &config(),
            &pull,
            &classify_checks(&pull, &required()),
            &Marker::default(),
            (None, review_run(&pull).as_ref()),
            &Outages::Off,
            now(),
        );
        assert_eq!(decision.action, action, "{change}: {}", decision.reason);
        assert_eq!(decision.waiting, waiting, "{change}: {}", decision.reason);
    }
}

#[test]
fn round_wait_clocks_and_outage_refund() {
    let cfg = config();
    let recent = now() - time::Duration::hours(1);
    let older = now() - time::Duration::hours(2);
    let stamp = |at: OffsetDateTime| at.format(&Rfc3339).unwrap();
    for (marker_at, run_at, attempt_at, expected) in [
        (Some(stamp(recent)), None, None, Some(recent)),
        (None, Some(stamp(recent)), None, Some(recent)),
        (Some(stamp(older)), Some(stamp(recent)), None, Some(recent)),
        (Some(stamp(recent)), Some(stamp(older)), None, Some(recent)),
        (
            Some("invalid".into()),
            Some(stamp(recent)),
            None,
            Some(recent),
        ),
        (
            Some(stamp(older)),
            Some(stamp(older)),
            Some(stamp(recent)),
            Some(recent),
        ),
        (
            None,
            Some(stamp(older)),
            Some("invalid".into()),
            Some(older),
        ),
        (None, None, Some(stamp(recent)), Some(recent)),
        (None, None, None, None),
    ] {
        // A named run can still be unlisted, so the dispatch marker is
        // sufficient, and missing timestamps never become the pass clock.
        let marker = Marker {
            run: Some(7),
            at: marker_at,
            ..Marker::default()
        };
        let run = json!({"status": "in_progress", "created_at": run_at,
                "run_started_at": attempt_at});
        let decision = started(
            &cfg,
            &marker,
            (Some(&run), &Outages::Off),
            HEAD,
            "test",
            now(),
        );
        assert_eq!(decision.action, "wait");
        assert_eq!(decision.waiting, WaitReason::Followed { since: expected });
    }
    let marker = Marker {
        run: Some(7),
        ..Marker::default()
    };
    let run = json!({"status": "completed", "conclusion": "failure", "updated_at": stamp(recent)});
    for (to, action, waiting) in [
        (None, "wait", WaitReason::Followed { since: Some(older) }),
        (Some(now()), "refund", WaitReason::Person),
    ] {
        let outages = Outages::Read(vec![Window {
            issue: "o/r#9".into(),
            from: older,
            to,
        }]);
        let decision = started(&cfg, &marker, (Some(&run), &outages), HEAD, "test", now());
        assert_eq!(decision.action, action);
        assert_eq!(decision.waiting, waiting);
        let step = Stepped {
            repository: "o/r".into(),
            number: 1,
            head: HEAD.into(),
            action,
            reason: "diagnostic changed".into(),
            ran: true,
            moved_at: None,
            waiting,
        };
        assert_eq!(
            step.progress(),
            if action == "wait" {
                Progress::Waiting
            } else {
                Progress::Moving
            }
        );
    }
}

#[test]
fn stored_run_stop_names_an_earlier_callers_conclusion_only_when_public() {
    let cfg = config();
    // The marker's caller, the run's `repository.private`, and whether the
    // stop names the conclusion.
    for (caller, private, named) in [
        (None, Value::Null, true),
        (Some("example/outgoing"), json!(true), false),
        (Some("example/outgoing"), Value::Null, false),
        (Some("example/outgoing"), json!(false), true),
    ] {
        let marker = Marker {
            run: Some(7),
            run_repo: caller.map(str::to_owned),
            ..Marker::default()
        };
        let run = json!({"status": "completed", "conclusion": "failure", "run_attempt": 2,
                "updated_at": now().format(&Rfc3339).unwrap(),
                "repository": {"private": private}});
        let decision = started(
            &cfg,
            &marker,
            (Some(&run), &Outages::Off),
            HEAD,
            "test",
            now(),
        );
        assert_eq!(decision.action, "needs-human", "{caller:?}");
        // A rerun's attempt says as much as the conclusion.
        for shown in ["(failure)", "again after a rerun"] {
            assert_eq!(
                decision.reason.contains(shown),
                named,
                "{caller:?}: {}",
                decision.reason
            );
        }
    }
}

#[test]
fn outage_wait_keeps_the_latest_round_clock() {
    let cfg = config();
    let older = now() - time::Duration::hours(30);
    let recent = now() - time::Duration::hours(1);
    let stamp = |at: OffsetDateTime| at.format(&Rfc3339).unwrap();
    for (marker_at, run_at, attempt_at, outage_at, expected) in [
        (Some(recent), None, None, older, recent),
        (None, Some(recent), None, older, recent),
        (Some(older), Some(older), Some(recent), older, recent),
        (Some(older), Some(older), None, recent, recent),
        (None, None, None, older, older),
    ] {
        let marker = Marker {
            run: Some(7),
            at: marker_at.map(stamp),
            ..Marker::default()
        };
        let run = json!({"status": "completed", "conclusion": "failure",
                "created_at": run_at.map(stamp), "run_started_at": attempt_at.map(stamp),
                "updated_at": stamp(now())});
        let outages = Outages::Read(vec![Window {
            issue: "o/r#9".into(),
            from: outage_at,
            to: None,
        }]);
        let decision = started(&cfg, &marker, (Some(&run), &outages), HEAD, "test", now());
        assert_eq!(decision.action, "wait");
        assert_eq!(
            decision.waiting,
            WaitReason::Followed {
                since: Some(expected)
            }
        );
    }
}

#[test]
fn wait_progress_table() {
    use Progress::*;
    let stepped = |action, reason: &str, ran, waiting| Stepped {
        repository: "o/r".into(),
        number: 1,
        head: "abc".into(),
        action,
        reason: reason.into(),
        ran,
        moved_at: None,
        waiting,
    };
    for (waiting, progress) in [
        (WaitReason::Followed { since: None }, Waiting),
        (WaitReason::Unreviewed, Unreviewed),
        (WaitReason::Person, Person),
    ] {
        // Diagnostic wording is not part of the progress protocol.
        for reason in ["changed wording", RUNNING, NO_REVIEW, OUTAGE_OPEN] {
            assert_eq!(stepped("wait", reason, false, waiting).progress(), progress);
        }
    }
    for (action, reason, ran, progress) in [
        ("fix", "conflicts with main", true, Moving),
        ("fix", "conflicts with main", false, Held),
        ("merge", "review approved and checks green", false, Held),
        ("skip", QUEUED, false, Waiting),
        ("skip", AUTO_MERGE, false, Waiting),
        ("skip", "labelled needs-human", false, Person),
        ("needs-human", "2 fix rounds used", true, Person),
    ] {
        assert_eq!(
            stepped(
                action,
                reason,
                ran,
                if progress == Waiting {
                    WaitReason::Followed { since: None }
                } else {
                    WaitReason::Person
                }
            )
            .progress(),
            progress,
            "{action}: {reason}"
        );
    }
}

#[test]
fn step_kind_table() {
    use caps::Kind::{Dispatch, Write};
    for (action, kind) in [
        ("skip", None),
        ("wait", None),
        ("fix", Some(Dispatch)),
        ("continue", Some(Dispatch)),
        ("rebase", Some(Dispatch)),
        ("answer", Some(Dispatch)),
        ("merge", Some(Write)),
        ("refund", Some(Write)),
        ("needs-human", Some(Write)),
        ("retitle", Some(Write)),
        ("some-new-step", Some(Write)),
    ] {
        assert_eq!(step_kind(action), kind, "{action}");
    }
}

#[test]
fn midstream_fix_tasks_get_the_promotion_brief() {
    let policy = PollPolicy {
        midstreams: vec!["cgwalters-forge/composefs-rs".into()],
        ..PollPolicy::default()
    };
    let midstream = format!(
        "Fix it.{}",
        crate::promote::midstream_brief("Cgwalters-Forge/composefs-rs", None)
    );
    for (policy, repo, expected) in [
        (&policy, "Cgwalters-Forge/composefs-rs", midstream.as_str()),
        (&policy, "composefs/composefs-rs", "Fix it."),
        (
            &PollPolicy::default(),
            "cgwalters-forge/composefs-rs",
            "Fix it.",
        ),
    ] {
        assert_eq!(
            midstream_task(policy, repo, "Fix it.".into()),
            expected,
            "{repo}"
        );
    }
}

#[test]
fn fix_task_table() {
    let changes = json!({"review": {"state": "FAILURE"}});
    let p = pull(
        "pull-470",
        json!({"mergeable": CONFLICTING, "contexts": {"review": null}}),
    );
    let rebase = fix_task(
        REPO,
        &p,
        &classify_checks(&p, &required()),
        None,
        (1, FIX_ROUNDS),
    );
    for want in [
        "fix round 1 of 2",
        "Rebase its commits onto current main",
        "Add no commit on top",
    ] {
        assert!(rebase.contains(want), "{want}");
    }
    for not in [
        "Fold the change",
        "Failed checks",
        "placeholder",
        "<review>",
    ] {
        assert!(!rebase.contains(not), "{not}");
    }
    let p = pull("pull-511", json!({}));
    let named = fix_task(
        REPO,
        &p,
        &classify_checks(&p, &required()),
        None,
        (1, FIX_ROUNDS),
    );
    assert!(
        named.contains("is the subject of: 4b0f8188b7da."),
        "{named}"
    );
    assert!(!named.contains("Fold the change"));
    let p = pull("pull-470", json!({"contexts": changes}));
    let checks = classify_checks(&p, &required());
    // Comments are not the reviewer's to hide text in, and a long review is cut.
    let long = format!(
        "<!-- hidden -->Please fix.<!-->{}",
        "x".repeat(2 * REVIEW_TEXT_LIMIT)
    );
    let task = fix_task(REPO, &p, &checks, Some(&long), (2, 2));
    assert!(task.contains("fix round 2 of 2"));
    assert!(task.contains("<review>\nPlease fix.<!-->x"));
    assert!(task.contains("\n[cut]\n</review>"));
    assert!(!task.contains("hidden"));
    assert!(fix_task(REPO, &p, &checks, Some(""), (1, FIX_ROUNDS)).contains("It left no text."));
}
#[test]
fn merge_queue_policy_table() {
    for (value, want) in [
        (json!({}), Some(None)),
        (json!({"mergeQueue": {}}), Some(Some(QUEUE_TRIES))),
        (json!({"mergeQueue": {"tries": 5}}), Some(Some(5))),
        (json!({"mergeQueue": {"tries": 0}}), None),
        (
            json!({"mergeQueue": {"tries": QUEUE_TRIES_LIMIT + 1}}),
            None,
        ),
        (json!({"mergeQueue": {"tries": "3"}}), None),
        (json!({"mergeQueue": {"retries": 3}}), None),
        (json!({"mergeQueue": true}), None),
    ] {
        let got = PollPolicy::from_json(&value).ok().map(|p| p.merge_queue);
        assert_eq!(got, want, "{value}");
    }
}

#[test]
fn operator_answers_policy_table() {
    for (value, want) in [
        (json!({}), Some(false)),
        (json!({"operatorAnswers": false}), Some(false)),
        (json!({"operatorAnswers": true}), Some(true)),
        (json!({"operatorAnswers": "true"}), None),
        (json!({"operatorAnswers": null}), None),
    ] {
        let got = PollPolicy::from_json(&value)
            .ok()
            .map(|p| p.operator_answers);
        assert_eq!(got, want, "{value}");
    }
}

#[test]
fn rebase_rounds_policy_table() {
    for (value, want) in [
        (json!({}), Some(0)),
        (json!({"rebaseRounds": 0}), Some(0)),
        (json!({"rebaseRounds": 1}), Some(1)),
        (
            json!({"rebaseRounds": REBASE_ROUNDS_LIMIT}),
            Some(REBASE_ROUNDS_LIMIT),
        ),
        (json!({"rebaseRounds": REBASE_ROUNDS_LIMIT + 1}), None),
        (json!({"rebaseRounds": -1}), None),
        (json!({"rebaseRounds": "1"}), None),
        (json!({"rebaseRounds": null}), None),
    ] {
        let got = PollPolicy::from_json(&value).ok().map(|p| p.rebase_rounds);
        assert_eq!(got, want, "{value}");
    }
}

#[test]
fn repositories_per_pass_policy_table() {
    for (value, want) in [
        (json!({}), Some(None)),
        (json!({"repositoriesPerPass": 1}), Some(Some(1))),
        (
            json!({"repositoriesPerPass": POLL_REPOSITORY_LIMIT}),
            Some(Some(POLL_REPOSITORY_LIMIT)),
        ),
        (json!({"repositoriesPerPass": 0}), None),
        (
            json!({"repositoriesPerPass": POLL_REPOSITORY_LIMIT + 1}),
            None,
        ),
        (json!({"repositoriesPerPass": -1}), None),
        (json!({"repositoriesPerPass": "1"}), None),
        (json!({"repositoriesPerPass": null}), None),
    ] {
        let got = PollPolicy::from_json(&value)
            .ok()
            .map(|p| p.repositories_per_pass);
        assert_eq!(got, want, "{value}");
    }
}

/// With `repositoriesPerPass`, a pass records its envelope, takes steps
/// only inside it, and leaves the next pass the cursor to go on from;
/// the same inputs give the same envelope.
#[test]
fn an_envelope_bounds_each_pass_and_the_cursor_walks_the_followed_repositories() {
    const OTHER: &str = "cgwalters-forge/zzz";
    let mut fake = github();
    fake.page(
        &format!("repos/{OTHER}/events?per_page=100"),
        None,
        None,
        json!([]),
    );
    fake.page(
        &format!("repos/{OTHER}/pulls?state=open&per_page=100"),
        None,
        None,
        json!([]),
    );
    let per_pass = |n: u64| {
        let mut cfg = config();
        cfg.policy = PollPolicy::from_json(&json!({"repositoriesPerPass": n})).unwrap();
        cfg
    };
    let follow = [REPO.to_owned(), OTHER.to_owned()];
    let pass = |cfg: &Config, state: State, apply: bool| {
        fake.sent.borrow_mut().clear();
        let dispatcher = Fake::default();
        run(
            &fake,
            &fake,
            cfg,
            state,
            &[],
            &follow,
            apply.then(|| applying(&dispatcher)).flatten(),
            now(),
        )
        .unwrap()
    };
    let pulls = |repo: &str| format!("{API_ROOT}repos/{repo}/pulls?state=open&per_page=100");
    let read = |repo: &str| {
        fake.sent
            .borrow()
            .iter()
            .any(|(url, _)| *url == pulls(repo))
    };
    let line = |outcome: &Outcome, prefix: &str| {
        outcome
            .lines
            .iter()
            .find(|l| l.starts_with(prefix))
            .cloned()
            .unwrap_or_else(|| panic!("no {prefix:?} in {:?}", outcome.lines))
    };

    // Pass 1: no cursor, so the first repository in order, and only it.
    let one = per_pass(1);
    let first = pass(&one, State::default(), true);
    let envelope = line(&first, "envelope: ");
    assert!(
        envelope.ends_with(&format!(" count=2 cap=1 admitted={REPO} next={OTHER}")),
        "{envelope}"
    );
    assert!(line(&first, &format!("{REPO}#470 ")).contains("merge: "));
    assert_eq!(
        line(&first, OTHER),
        format!("{OTHER} skip: outside this pass's envelope")
    );
    assert!(read(REPO) && !read(OTHER));
    assert_eq!(first.state.follow_cursor.as_deref(), Some(OTHER));
    assert_eq!(first.errors, 0, "{:?}", first.lines);
    // The same inputs give the same envelope in a preview, which leaves
    // the cursor where it was.
    let preview = pass(&one, State::default(), false);
    assert_eq!(line(&preview, "envelope: "), envelope);
    assert_eq!(line(&preview, OTHER), line(&first, OTHER));
    assert!(read(REPO) && !read(OTHER));
    assert_eq!(preview.state.follow_cursor, None);

    // Pass 2, from the saved state: the next repository, and the first
    // one's pull requests are not read, let alone stepped.
    let saved = || State::from_json(&first.state.to_json()).unwrap();
    assert_eq!(saved().follow_cursor.as_deref(), Some(OTHER));
    let previewed = pass(&one, saved(), false);
    assert_eq!(previewed.state.follow_cursor.as_deref(), Some(OTHER));
    let second = pass(&one, saved(), true);
    assert_eq!(line(&second, "envelope: "), line(&previewed, "envelope: "));
    assert!(
        line(&second, "envelope: ")
            .ends_with(&format!(" count=2 cap=1 admitted={OTHER} next=start")),
        "{:?}",
        second.lines
    );
    assert_eq!(
        line(&second, REPO),
        format!("{REPO} skip: outside this pass's envelope")
    );
    assert!(!second.lines.iter().any(|l| l.contains("#470 ")));
    assert!(read(OTHER) && !read(REPO));
    assert_eq!(second.state.follow_cursor, None);
    assert_eq!(second.errors, 0, "{:?}", second.lines);

    // Pass 3 starts over; the envelope is the first pass's again.
    let third = pass(
        &one,
        State::from_json(&second.state.to_json()).unwrap(),
        false,
    );
    assert_eq!(line(&third, "envelope: "), envelope);
    assert!(read(REPO) && !read(OTHER));

    // A cap at or over the followed set admits all of it, as no option does.
    let whole = pass(&per_pass(2), State::default(), false);
    assert!(line(&whole, "envelope: ").ends_with(&format!(
        " count=2 cap=2 admitted={REPO},{OTHER} next=start"
    )));
    assert!(read(REPO) && read(OTHER));
    let outside = |outcome: &Outcome| {
        outcome
            .lines
            .iter()
            .any(|l| l.contains("outside this pass's envelope"))
    };
    assert!(!outside(&whole), "{:?}", whole.lines);
    // Without the option nothing is bounded or recorded, and a cursor an
    // earlier configuration left is dropped.
    for apply in [false, true] {
        let left = State {
            follow_cursor: Some(OTHER.to_owned()),
            ..State::default()
        };
        let unbounded = pass(&config(), left, apply);
        assert!(!unbounded.lines.iter().any(|l| l.starts_with("envelope: ")));
        assert!(!outside(&unbounded), "{:?}", unbounded.lines);
        assert!(read(REPO) && read(OTHER));
        assert_eq!(unbounded.state.follow_cursor, None);
    }
}

/// The pass's budget as the poll sees it ([`Rest::share_left`]): room
/// for `walks` more of the walk's checks, then none. Past it, a read
/// after a claim is posted is refused unless a step is under way, as the
/// pass's budget refuses it.
pub(super) struct Shared<'f> {
    pub(super) fake: &'f Fake,
    pub(super) walks: Cell<usize>,
    pub(super) posted: Cell<bool>,
    pub(super) spent: Cell<bool>,
    pub(super) under_way: Cell<bool>,
}

impl<'f> Shared<'f> {
    pub(super) fn new(fake: &'f Fake, walks: usize) -> Self {
        Shared {
            fake,
            walks: Cell::new(walks),
            posted: Cell::new(false),
            spent: Cell::new(false),
            under_way: Cell::new(false),
        }
    }

    /// The pass's budget refuses a read here, as past the share.
    pub(super) fn refuses(&self) -> Result<()> {
        if (self.posted.get() || self.spent.get()) && !self.under_way.get() {
            return Err(crate::pass::ShareSpent("the share is spent".into()).into());
        }
        Ok(())
    }
}

impl Transport for Shared<'_> {
    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        if !query.trim_start().starts_with("mutation") {
            self.refuses()?;
        }
        self.fake.graphql(query, variables)
    }
}

impl Rest for Shared<'_> {
    fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<RestResponse> {
        self.refuses()?;
        self.fake.get(url, validator)
    }

    fn send(&self, method: &str, url: &str, body: &Value) -> Result<(u16, Value)> {
        if method == "POST" && url.ends_with("/comments") {
            self.posted.set(true);
        }
        self.fake.send(method, url, body)
    }

    fn share_left(&self) -> Option<usize> {
        let walks = self.walks.get();
        self.walks.set(walks.saturating_sub(1));
        self.spent.set(self.spent.get() || walks == 0);
        Some(if walks > 0 { PULL_SHARE_MARGIN } else { 0 })
    }

    fn under_way(&self, on: bool) {
        self.under_way.set(on);
    }
}

/// The walk's turns from a share cursor: from the pull request it names
/// on, the repositories after it and before it, and last the pull
/// requests before it in its repository.
#[test]
fn the_walk_starts_at_the_share_cursor() {
    let (a, b, c) = ("o/a".to_owned(), "o/b".to_owned(), "o/c".to_owned());
    let follow: BTreeSet<&String> = [&a, &b, &c].into_iter().collect();
    let cases = [
        (
            None,
            vec![(&a, Turn::All), (&b, Turn::All), (&c, Turn::All)],
        ),
        (
            Some("o/b"),
            vec![(&b, Turn::All), (&c, Turn::All), (&a, Turn::All)],
        ),
        (
            Some("O/B"),
            vec![(&b, Turn::All), (&c, Turn::All), (&a, Turn::All)],
        ),
        (
            Some("o/b#7"),
            vec![
                (&b, Turn::From(7)),
                (&c, Turn::All),
                (&a, Turn::All),
                (&b, Turn::Before(7)),
            ],
        ),
        // A repository no longer followed: the walk goes on after it.
        (
            Some("o/bb#7"),
            vec![(&c, Turn::All), (&a, Turn::All), (&b, Turn::All)],
        ),
    ];
    for (cursor, expected) in cases {
        assert_eq!(walk(&follow, cursor), expected, "{cursor:?}");
    }
    assert!([6, 7, 8].iter().all(|n| Turn::All.takes(*n)));
    assert!(!Turn::From(7).takes(6) && Turn::From(7).takes(7));
    assert!(Turn::Before(7).takes(6) && !Turn::Before(7).takes(7));
    for (cursor, valid) in [
        ("o/b", true),
        ("o/b#7", true),
        ("o/b#0", false),
        ("o/b#x", false),
        ("o", false),
    ] {
        assert_eq!(share_cursor(cursor), valid, "{cursor}");
    }
}

#[test]
fn the_walk_rotates_only_without_a_carried_cursor() {
    use crate::pass::authored::SLOT_MINUTES;
    let names = ["O/C", "o/a", "o/b", "o/d"].map(str::to_owned);
    let follow = names.iter().collect();
    let state = State::default();
    for cadence in [1, 2, 4] {
        let mut starts = BTreeSet::new();
        for turn in 0..32 {
            let now = now() + time::Duration::minutes(SLOT_MINUTES * cadence * turn);
            let start = clock_walk_start(&follow, &state, now).unwrap();
            let turns = walk(&follow, Some(&start));
            assert_eq!(turns[0].0.to_ascii_lowercase(), start);
            assert_eq!(turns.len(), names.len());
            starts.insert(start);
        }
        assert_eq!(starts.len(), names.len(), "cadence: {cadence}");
    }
    for state in [
        State {
            share_cursor: Some("o/b#12".into()),
            ..State::default()
        },
        State {
            action_first_cursor: Some("o/b".into()),
            ..State::default()
        },
    ] {
        assert_eq!(clock_walk_start(&follow, &state, now()), None);
    }
}

#[test]
fn red_checks_revalidate_before_writing() {
    let overdue = json!({"status":"IN_PROGRESS", "conclusion":null,
            "startedAt":"2026-10-11T19:59:59Z"});
    let initial = pull("pull-470", json!({"contexts":{"ci":overdue}}));
    let green = pull("pull-470", json!({}));
    for (action, priority) in [
        ("fix", Some(PriorityTurn::RedCheck)),
        ("fix", None),
        ("needs-human", None),
    ] {
        for (case, late) in [
            ("unchanged", json!({})),
            ("green", json!({"commits":green["commits"]})),
            ("closed", json!({"state":"CLOSED"})),
            ("new head", json!({"headRefOid":"newer"})),
            (
                "retargeted",
                json!({"stackChange": {
                    "nodes": [{"__typename":"BaseRefChangedEvent",
                        "previousRefName":"dispatch/lower", "createdAt":"2026-10-12T00:55:00Z"}],
                    "pageInfo": {"hasPreviousPage":false}
                }}),
            ),
            (
                "unread checks",
                json!({"commits":pull("pull-470", json!({
                    "contexts":{"ci":overdue},"truncated":{"checks":true}
                }))["commits"]}),
            ),
        ] {
            let mut fake = github();
            let dispatcher = Fake::default();
            let mut cfg = config();
            cfg.policy.red_checks = Some(RedChecks::default());
            cfg.policy.stack_recovery = true;
            fake.pulls.insert(470, initial.clone());
            fake.late_pull_fields = Some(late);
            let comments = if action == "fix" {
                json!([])
            } else {
                let marker = json!({"sha":"older", "rounds":cfg.policy.fix_rounds()});
                json!([{"id":10,"user":{"login":BOT},"body":marker_body(&marker, "a round")}])
            };
            fake.page(
                &format!("repos/{REPO}/issues/470/comments?per_page=100"),
                None,
                None,
                comments,
            );
            let mut pass = Pass {
                apply: applying(&dispatcher),
                followed: [REPO.to_ascii_lowercase()].into_iter().collect(),
                ..Pass::new(&fake, &fake, &cfg, now())
            };
            let (line, _, _, step) = pass
                .pull(
                    REPO,
                    470,
                    (false, priority),
                    &mut BTreeMap::new(),
                    &mut PullObservations::default(),
                )
                .unwrap();
            let step = step.unwrap();
            assert_eq!(step.action, action, "{case}: {line}");
            if case == "retargeted" {
                assert!(
                    line.contains("not taken: retargeted from stack branch"),
                    "{line}"
                );
            }
            assert_eq!(step.ran, case == "unchanged", "{action} {case}: {line}");
            assert_eq!(
                fake.writes.borrow().is_empty(),
                case != "unchanged",
                "{line}"
            );
            assert_eq!(
                pass.dispatched,
                usize::from(action == "fix" && case == "unchanged")
            );
        }
    }
}

#[test]
fn stored_run_fix_marker_survives_a_caller_change_and_a_hold() {
    // The previous caller is `trackingRepo`; a repository the configuration
    // does not name is never read, as if missing.
    let mut cfg = config();
    cfg.tracking_repo = "example/outgoing".into();
    for (caller, structured, held, missing) in [
        (cfg.dispatch_repo.as_str(), true, false, false),
        ("example/outgoing", true, false, false),
        ("example/outgoing", false, false, false),
        ("example/outgoing", false, true, true),
        ("example/outgoing", false, false, true),
        ("example/stranger", true, false, true),
        ("example/stranger", false, false, true),
    ] {
        let mut fake = github();
        let path = format!("repos/{caller}/actions/runs/7");
        if missing {
            fake.missing.push(format!("{API_ROOT}{path}"));
        } else {
            fake.page(
                &path,
                None,
                None,
                json!({"status": "completed", "conclusion": "failure"}),
            );
        }
        let mut state = json!({"rounds": FIX_ROUNDS, "sha": HEAD, "run": 7});
        let link = format!("https://github.com/{caller}/actions/runs/7");
        let prose = if structured {
            state["run_repo"] = json!(caller);
            "Fix round.".into()
        } else {
            format!("Fix round: [run]({link}).")
        };
        fake.page(
            &format!("repos/{REPO}/issues/470/comments?per_page=100"),
            None,
            None,
            json!([{"id":5,"user":{"login":BOT},"body":marker_body(&state, &prose)}]),
        );
        if held {
            fake.pulls.insert(470, pull("pull-470", json!({"labels": {"nodes": [{"name": LABEL}], "pageInfo": {"hasNextPage": false}}})));
        }
        let dispatcher = Fake::default();
        let out = run(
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
            out.errors,
            usize::from(missing && !held),
            "{caller}: {:?}",
            out.lines
        );
        if held {
            assert_eq!(out.steps[0].action, "skip", "{:?}", out.lines);
        } else if !missing {
            assert_eq!(out.steps[0].action, "merge", "{:?}", out.lines);
        }
        assert!(dispatcher.writes.borrow().is_empty());
    }
}

#[test]
fn prior_fix_running_table() {
    // `now()` is 02:00; the fix run timeout is longer than one hour.
    const RECENT: &str = "2026-10-12T01:00:00Z";
    const OLD: &str = "2026-10-01T00:00:00Z";
    // How the dispatch repository's run list answers after a 404.
    const LISTED: Option<bool> = Some(true);
    const HIDDEN: Option<bool> = Some(false);
    const UNREADABLE: Option<bool> = None;
    let cfg = config();
    let run_url = |run| format!("repos/{}/actions/runs/{run}", cfg.dispatch_repo);
    let list_url = format!("repos/{}/actions/runs?per_page=1", cfg.dispatch_repo);
    let marker = |run, at: Option<&str>| Marker {
        sha: Some("other-head".into()),
        run,
        at: at.map(Into::into),
        ..Marker::default()
    };
    for (case, marker, listed, expected) in [
        (
            "same head",
            Marker {
                sha: Some(HEAD.into()),
                run: Some(1),
                ..Marker::default()
            },
            LISTED,
            Ok(None),
        ),
        (
            "live run",
            marker(Some(1), Some(OLD)),
            LISTED,
            Ok(Some("still in flight")),
        ),
        (
            "finished run",
            marker(Some(2), Some(RECENT)),
            LISTED,
            Ok(None),
        ),
        (
            "deleted run",
            marker(Some(3), Some(RECENT)),
            LISTED,
            Ok(None),
        ),
        (
            "hidden run past the window",
            marker(Some(3), Some(OLD)),
            HIDDEN,
            Ok(Some("hidden")),
        ),
        (
            "hidden run of a legacy marker",
            marker(Some(3), None),
            HIDDEN,
            Ok(Some("hidden")),
        ),
        (
            "missing run with an unreadable list",
            marker(Some(3), Some(RECENT)),
            UNREADABLE,
            Err("500"),
        ),
        (
            "unnamed run within the window",
            marker(None, Some(RECENT)),
            LISTED,
            Ok(Some("unnamed")),
        ),
        (
            "unnamed run past the window",
            marker(None, Some(OLD)),
            LISTED,
            Ok(None),
        ),
        (
            "unreadable run",
            marker(Some(4), Some(OLD)),
            LISTED,
            Err("500"),
        ),
    ] {
        let mut fake = github();
        fake.page(&run_url(1), None, None, json!({"status": "in_progress"}));
        fake.page(&run_url(2), None, None, json!({"status": "completed"}));
        fake.missing.push(format!("{API_ROOT}{}", run_url(3)));
        fake.failing.push(format!("{API_ROOT}{}", run_url(4)));
        match listed {
            Some(true) => fake.page(&list_url, None, None, json!({"workflow_runs": []})),
            Some(false) => fake.missing.push(format!("{API_ROOT}{list_url}")),
            None => fake.failing.push(format!("{API_ROOT}{list_url}")),
        }
        let mut pass = Pass::new(&fake, &fake, &cfg, now());
        match (pass.prior_fix_running(&marker, HEAD), expected) {
            (Ok(None), Ok(None)) => {}
            (Ok(Some(why)), Ok(Some(want))) => assert!(why.contains(want), "{case}: {why}"),
            (Err(error), Err(want)) => {
                assert!(format!("{error:#}").contains(want), "{case}: {error:#}")
            }
            (got, _) => panic!("{case}: {got:?}"),
        }
    }
}

#[test]
fn red_checks_decide_unlisted_prs_before_the_walk() {
    // Hits the search returns from repositories the pass does not follow,
    // in our own space or not, which it must not name.
    const UNFOLLOWED: [&str; 2] = ["elsewhere/not-followed", "cgwalters-forge/private"];
    let mut fake = github();
    fake.page(
        &format!("repos/{REPO}/pulls?state=open&per_page=100"),
        None,
        None,
        json!([
            {"number": 473, "user": {"login": BOT}},
            {"number": 477, "user": {"login": BOT}},
        ]),
    );
    let mut cfg = config();
    let pending = |started| json!({"status":"IN_PROGRESS", "conclusion":null, "startedAt":started});
    let failed = json!({"status":"COMPLETED", "conclusion":"FAILURE"});
    let item = |repo, number| json!({"repository_url":format!("{API_ROOT}repos/{repo}"), "pull_request":{}, "number":number});
    for (status, items) in [
        (
            "failure",
            vec![
                item(REPO, 471),
                item(REPO, 472),
                item(REPO, 473),
                item(REPO, 478),
                item(REPO, 479),
                item(UNFOLLOWED[0], 1),
                item(UNFOLLOWED[1], 2),
            ],
        ),
        (
            "pending",
            vec![
                item(REPO, 471),
                item(REPO, 474),
                item(REPO, 475),
                item(REPO, 476),
                item(REPO, 477),
            ],
        ),
    ] {
        fake.page(
            &priority_turn::search_path(&cfg, &format!("status:{status}")),
            None,
            None,
            json!({"items":items,"total_count":items.len(),"incomplete_results":false}),
        );
    }
    for (number, check, marker, author) in [
        (471, failed.clone(), Value::Null, BOT),
        (472, failed.clone(), json!({"sha":HEAD,"rounds":1}), BOT),
        (
            473,
            pending("2026-10-11T19:59:59Z"),
            json!({"sha":"other-head","rounds":1,"run":8}),
            BOT,
        ),
        (474, pending("2026-10-11T19:59:59Z"), Value::Null, BOT),
        (475, pending("2026-10-11T20:00:00Z"), Value::Null, BOT),
        (476, failed.clone(), Value::Null, "other-author"),
        // A dispatch without a run id, whose fix pushed this head.
        (
            477,
            pending("2026-10-11T19:59:59Z"),
            json!({"sha":"other-head","rounds":1,"at":"2026-10-12T01:00:00Z"}),
            BOT,
        ),
        (
            478,
            failed.clone(),
            json!({"sha":HEAD,"rounds":1,"stopped":true}),
            BOT,
        ),
        (
            479,
            failed,
            json!({"sha":HEAD,"rounds":1,"stopped":true}),
            BOT,
        ),
    ] {
        let mut comments = if marker.is_null() {
            vec![]
        } else {
            vec![json!({"id":10,"user":{"login":BOT},"body":marker_body(&marker, "a round")})]
        };
        if number == 479 {
            let claim = json!({"from":"10"});
            comments.push(json!({"id":11,"user":{"login":BOT},
                    "body":format!("<!-- {CLAIM}: {claim} -->")}));
        }
        fake.page(
            &format!("repos/{REPO}/issues/{number}/comments?per_page=100"),
            None,
            None,
            json!(comments),
        );
        fake.pulls.insert(
            number,
            pull(
                "pull-470",
                json!({"number":number, "author":user(author), "contexts":{"ci":check}}),
            ),
        );
    }
    fake.page(
        &format!("repos/{}/actions/runs/8", cfg.dispatch_repo),
        None,
        None,
        json!({"status":"in_progress"}),
    );

    let list = [REPO];
    let off = configured_pass(&fake, &cfg, State::default(), &[], &list);
    assert!(!off.steps.iter().any(|s| s.action == "fix"));
    assert!(
        !fake
            .sent
            .borrow()
            .iter()
            .any(|(url, _)| url.contains("/search/issues"))
    );

    cfg.policy.red_checks = Some(RedChecks::default());
    let outcome = configured_pass(&fake, &cfg, State::default(), &[], &list);
    assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
    for (number, action) in [
        (471, "fix:"),
        (474, "pending for over 6h"),
        (478, "rounds start again"),
    ] {
        assert!(
            outcome
                .lines
                .iter()
                .any(|l| l.starts_with(&format!("{REPO}#{number} ")) && l.contains(action)),
            "{:?}",
            outcome.lines
        );
    }
    for (pr, reason) in [
        (format!("{REPO}#472"), "round marker"),
        (format!("{REPO}#473"), "still in flight"),
        (format!("{REPO}#475"), "no current failed or overdue"),
        (format!("{REPO}#476"), "fresh PR author"),
        (format!("{REPO}#479"), "existing round claim"),
        (
            format!("{REPO}#477"),
            "unnamed fix run may still be in flight",
        ),
    ] {
        assert!(
            outcome
                .lines
                .iter()
                .any(|l| l.starts_with(&format!("{pr} red-check skip:")) && l.contains(reason)),
            "{:?}",
            outcome.lines
        );
    }
    // So is a followed repository outside our own space.
    let wide = [REPO.to_owned(), UNFOLLOWED[0].to_owned()];
    let mut pass = Pass::new(&fake, &fake, &cfg, now());
    let mut other = Outcome::default();
    pass.priority_turn(
        PriorityTurn::RedCheck,
        &wide.iter().collect(),
        &BTreeSet::new(),
        &mut other,
    );
    assert_eq!(other.errors, 0, "{:?}", other.lines);
    for repo in UNFOLLOWED {
        for lines in [&outcome.lines, &other.lines] {
            assert!(!lines.iter().any(|l| l.contains(repo)), "{lines:?}");
        }
        assert!(
            !fake
                .sent
                .borrow()
                .iter()
                .any(|(url, _)| url.contains(&format!("repos/{repo}/")))
        );
    }
    for (number, why) in [
        (473, "a recorded fix run is still in flight"),
        (477, "an unnamed fix run may still be in flight"),
    ] {
        assert!(
            outcome
                .lines
                .iter()
                .any(|l| l.starts_with(&format!("{REPO}#{number} "))
                    && l.contains(&format!("wait: {why}"))),
            "{:?}",
            outcome.lines
        );
    }
    assert_eq!(outcome.decided.len(), 5);
    for number in [473, 477] {
        assert!(
            outcome
                .steps
                .iter()
                .any(|s| s.number == number && s.action == "wait" && !s.ran)
        );
    }

    // Tight shares let the red turn visit only a prefix, but the prefix
    // changes with the clock and the ordinary walk keeps its own share.
    let repo = REPO.to_owned();
    let follow = [&repo].into_iter().collect();
    let mut starts = BTreeSet::new();
    for slot in (0..32).map(|turn| turn * 9) {
        let mut pass = Pass {
            remaining: 68,
            ..Pass::new(
                &fake,
                &fake,
                &cfg,
                OffsetDateTime::UNIX_EPOCH
                    + time::Duration::minutes(slot * crate::pass::authored::SLOT_MINUTES),
            )
        };
        let mut outcome = Outcome::default();
        pass.priority_turn(
            PriorityTurn::RedCheck,
            &follow,
            &BTreeSet::new(),
            &mut outcome,
        );
        let first_line = outcome.lines.iter().find(|l| l.starts_with(REPO)).unwrap();
        starts.insert(first_line.split_whitespace().next().unwrap().to_owned());
        assert!(
            outcome
                .lines
                .iter()
                .any(|l| l.ends_with("request share spent"))
        );
        assert!(pass.cut.is_none());
        assert!(pass.remaining >= PULL_SHARE_MARGIN);
    }
    assert_eq!(starts.len(), 9, "{starts:?}");

    // A long history that crosses the local floor during the initial
    // read posts nothing and leaves the walk its share. One that fits the
    // initial read but crosses the floor during claim read-back finishes
    // the round, having posted a claim.
    fake.page(
        &priority_turn::search_path(&cfg, "status:failure"),
        None,
        None,
        json!({"items":[item(REPO, 471)],"total_count":1,"incomplete_results":false}),
    );
    fake.page(
        &priority_turn::search_path(&cfg, "status:pending"),
        None,
        None,
        json!({"items":[],"total_count":0,"incomplete_results":false}),
    );
    let path = format!("{API_ROOT}repos/{REPO}/issues/471/comments?per_page=100");
    let share = 2 * (PULL_SHARE_MARGIN + 2);
    for (pages, dispatched) in [(share / 2, 0), (PULL_SHARE_MARGIN / 2 + 1, 1)] {
        for page in 1..=pages {
            let url = if page == 1 {
                path.clone()
            } else {
                format!("{path}&page={page}")
            };
            let next = (page < pages).then(|| format!("{path}&page={}", page + 1));
            fake.rest.insert(url, (None, None, next, json!([])));
        }
        let dispatcher = Fake::default();
        let mut pass = Pass {
            remaining: share,
            apply: applying(&dispatcher),
            followed: [REPO.to_ascii_lowercase()].into_iter().collect(),
            ..Pass::new(&fake, &fake, &cfg, now())
        };
        let mut outcome = Outcome::default();
        pass.priority_turn(
            PriorityTurn::RedCheck,
            &follow,
            &BTreeSet::new(),
            &mut outcome,
        );
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        assert_eq!(pass.dispatched, dispatched, "{:?}", outcome.lines);
        assert!(pass.cut.is_none());
        if dispatched == 0 {
            assert_eq!(pass.remaining, share / 2);
            assert!(
                outcome
                    .lines
                    .iter()
                    .any(|l| l.starts_with(&format!("{REPO}#471 red-check skip:"))
                        && l.contains("request floor")),
                "{:?}",
                outcome.lines
            );
        } else {
            assert!(pass.remaining < share / 2);
        }
    }
}

#[test]
fn action_first_approved_handoff_preserves_review_slots() {
    for receipt in [CLAIM, MARKER, "listed"] {
        for apply in [false, true] {
            let mut fake = github();
            let mut cfg = config();
            cfg.policy.action_first = true;
            cfg.policy.review_pools = vec!["claude".into()];
            cfg.policy.wip = Some(Wip {
                wip: 1,
                active: 0,
                held: None,
            });
            fake.pulls.get_mut(&470).unwrap()["reviews"]["nodes"] = json!([]);
            let mut other = fake.pulls[&470].clone();
            other["number"] = json!(471);
            other["id"] = json!("pull-471");
            fake.pulls.insert(471, other);
            fake.page(
                &format!("repos/{REPO}/issues/471/comments?per_page=100"),
                None,
                None,
                json!([]),
            );
            let at = "2026-10-12T01:55:00Z";
            let state = if receipt == CLAIM {
                json!({"from": format!("review:{HEAD}")})
            } else {
                json!({"rounds": 0, "review_head": HEAD, "review_at": at})
            };
            let comments = if receipt == "listed" {
                json!([])
            } else {
                json!([{"id": 98, "user": {"login": BOT}, "created_at": at,
                        "body": format!("<!-- {receipt}: {state} -->")}])
            };
            fake.page(
                &format!("repos/{REPO}/issues/470/comments?per_page=100"),
                None,
                None,
                comments.clone(),
            );
            let mut repo_comments = comments;
            for comment in repo_comments.as_array_mut().unwrap() {
                comment["issue_url"] = format!("{API_ROOT}repos/{REPO}/issues/470").into();
            }
            fake.reservations(REPO, repo_comments);
            let workflow = review_workflow(&cfg, REPO).unwrap();
            let since = (now() - time::Duration::days(1)).date();
            let runs = if receipt == "listed" {
                json!([{"id": 77, "path": format!("{WORKFLOWS_DIR}{workflow}"), "event": DISPATCH_EVENT,
                        "head_sha": HEAD, "head_branch": "main", "display_title": format!("review {REPO}#470 {HEAD} (claude)"),
                        "status": "in_progress", "repository": {"full_name": REPO}}])
            } else {
                json!([])
            };
            fake.page(&format!("repos/{REPO}/actions/workflows/{workflow}/runs?event={DISPATCH_EVENT}&created=%3E%3D{since}&per_page={REVIEW_DISPATCH_READS}"), None, None, json!({"workflow_runs": runs}));
            fake.page(&action_first::approved_path(&cfg), None, None, json!({"incomplete_results": false, "total_count": 1,
                    "items": [{"repository_url": format!("{API_ROOT}repos/{REPO}"), "number": 470, "user": {"login": BOT}, "pull_request": {}}]}));
            let dispatcher = Fake::default();
            let follow = [REPO.to_owned()];
            // The census before any start holds the slot already, before
            // the walk reaches the pull request it is reserved for.
            let mut census = Pass::new(&fake, &fake, &cfg, now());
            let mut counted = Outcome::default();
            census.review_census(&follow, &mut counted);
            assert_eq!(census.reviewing, 1, "{receipt}: {:?}", counted.lines);
            let caps = caps::Caps::default();
            let applying = || if apply { applying(&dispatcher) } else { None };
            let prior = action_first::run_approved_capped(
                &fake,
                &fake,
                &cfg,
                &follow,
                applying(),
                &caps,
                now(),
                None,
            )
            .unwrap();
            assert_eq!(prior.0.errors, 0, "{receipt}: {:?}", prior.0.lines);
            assert_eq!(prior.0.reviewing, 1, "{receipt}: {:?}", prior.0.lines);
            let prior = run_direction_capped(
                &fake,
                &fake,
                &cfg,
                State::default(),
                &follow,
                applying(),
                &caps,
                now(),
                100,
                Some(prior),
            )
            .unwrap();
            // An early exit after intake must also retain the known slot.
            assert_eq!(prior.0.reviewing, 1, "{receipt}: {:?}", prior.0.lines);
            let outcome = run_capped_after_direction(
                &fake,
                &fake,
                &cfg,
                State::default(),
                (&[], &follow),
                applying(),
                Some(&caps),
                now(),
                Some(prior),
                false,
            )
            .unwrap();
            assert_eq!(outcome.errors, 0, "{receipt}: {:?}", outcome.lines);
            assert_eq!(outcome.reviewing, 1, "{receipt}: {:?}", outcome.lines);
            assert_eq!(outcome.dispatched, 0, "{receipt}: {:?}", outcome.lines);
            assert!(
                outcome
                    .lines
                    .iter()
                    .any(|l| l.contains("wip: 1 of 1 runs active")),
                "{receipt}: {:?}",
                outcome.lines
            );
            assert!(!outcome.steps.iter().any(|s| s.action == REVIEW && s.ran));
            assert!(fake.writes.borrow().is_empty(), "{receipt}");
        }
    }
}

#[test]
fn action_first_approved_handoff_preserves_updates_and_deferred_reviews() {
    for review in [false, true] {
        for apply in [false, true] {
            let mut fake = github();
            let mut cfg = config();
            cfg.policy.action_first = true;
            if review {
                fake.pulls.get_mut(&470).unwrap()["reviews"]["nodes"] = json!([]);
                cfg.policy.review_pools = vec!["claude".into()];
                let workflow = review_workflow(&cfg, REPO).unwrap();
                let since = (now() - time::Duration::days(1)).date();
                fake.page(&format!("repos/{REPO}/actions/workflows/{workflow}/runs?event={DISPATCH_EVENT}&created=%3E%3D{since}&per_page={REVIEW_DISPATCH_READS}"), None, None, json!({"workflow_runs": []}));
            } else {
                fake.pulls.get_mut(&470).unwrap()["mergeStateStatus"] = json!(BEHIND);
                let mut other = fake.pulls[&470].clone();
                other["number"] = json!(469);
                other["id"] = json!("pull-469");
                fake.pulls.insert(469, other);
                fake.page(
                    &format!("repos/{REPO}/issues/469/comments?per_page=100"),
                    None,
                    None,
                    json!([]),
                );
            }
            fake.page(&action_first::approved_path(&cfg), None, None, json!({"incomplete_results": false, "total_count": 1,
                    "items": [{"repository_url": format!("{API_ROOT}repos/{REPO}"), "number": 470, "user": {"login": BOT}, "pull_request": {}}]}));
            let dispatcher = Fake::default();
            let follow = [REPO.to_owned()];
            let caps = caps::Caps::default();
            let prior = action_first::run_approved_capped(
                &fake,
                &fake,
                &cfg,
                &follow,
                if apply { applying(&dispatcher) } else { None },
                &caps,
                now(),
                None,
            )
            .unwrap();
            assert_eq!(prior.0.errors, 0, "{:?}", prior.0.lines);
            if review {
                assert_eq!(prior.0.deferred.len(), 1, "{:?}", prior.0.lines);
            } else if apply {
                assert_eq!(prior.0.updated.len(), 1);
            }
            let outcome = run_capped_after_direction(
                &fake,
                &fake,
                &cfg,
                State::default(),
                (&[], &follow),
                if apply { applying(&dispatcher) } else { None },
                Some(&caps),
                now(),
                Some(prior),
                false,
            )
            .unwrap();
            assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
            if review {
                assert!(
                    outcome
                        .lines
                        .iter()
                        .any(|l| l.contains("no run of the review job")
                            && (!apply || l.contains("started on claude"))),
                    "{:?}",
                    outcome.lines
                );
                assert_eq!(
                    outcome
                        .steps
                        .iter()
                        .filter(|s| s.action == "review" && s.ran)
                        .count(),
                    1
                );
            } else if apply {
                assert_eq!(
                    fake.writes
                        .borrow()
                        .iter()
                        .filter(|(q, _)| q == UPDATE)
                        .count(),
                    1,
                    "{:?}",
                    outcome.lines
                );
            }
        }
    }
}

#[test]
fn action_first_behind_auto_merge_updates_one_per_repository_in_order() {
    for rebase in [false, true] {
        for apply in [false, true] {
            let mut fake = github();
            let mut cfg = config();
            cfg.policy.action_first = true;
            fake.page(
                &format!("repos/{REPO}"),
                None,
                None,
                json!({"allow_rebase_merge": rebase}),
            );
            let original = fake.pulls[&470].clone();
            let mut items = Vec::new();
            for number in 470..473 {
                let mut p = original.clone();
                p["number"] = json!(number);
                p["id"] = json!(format!("PR_{number}"));
                p["autoMergeRequest"] = json!({"enabledAt": "2026-10-12T00:00:00Z"});
                p["mergeStateStatus"] = json!(BEHIND);
                fake.pulls.insert(number, p);
                fake.page(
                    &format!("repos/{REPO}/issues/{number}/comments?per_page=100"),
                    None,
                    None,
                    json!([]),
                );
                items.push(json!({"repository_url": format!("{API_ROOT}repos/{REPO}"), "number": number, "user": {"login": BOT}, "pull_request": {}}));
            }
            fake.page(
                &action_first::approved_path(&cfg),
                None,
                None,
                json!({"incomplete_results": false, "total_count": 3, "items": items}),
            );
            let dispatcher = Fake::default();
            let follow = [REPO.to_owned()];
            let mut order = Vec::new();
            for _ in 0..3 {
                fake.writes.borrow_mut().clear();
                let caps = caps::Caps::default();
                let prior = action_first::run_approved_capped(
                    &fake,
                    &fake,
                    &cfg,
                    &follow,
                    if apply { applying(&dispatcher) } else { None },
                    &caps,
                    now(),
                    None,
                )
                .unwrap();
                let outcome = run_capped_after_direction(
                    &fake,
                    &fake,
                    &cfg,
                    State::default(),
                    (&[], &follow),
                    if apply { applying(&dispatcher) } else { None },
                    Some(&caps),
                    now(),
                    Some(prior),
                    false,
                )
                .unwrap();
                assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
                let updates: Vec<_> = outcome
                    .steps
                    .iter()
                    .filter(|s| s.ran && s.action == "update")
                    .collect();
                assert_eq!(updates.len(), 1, "{:?}", outcome.lines);
                let number = updates[0].number;
                order.push(number);
                assert!(
                    outcome
                        .lines
                        .iter()
                        .any(|l| l == "updated 1 behind auto-merge PR(s)"),
                    "{:?}",
                    outcome.lines
                );
                let writes = fake.writes.borrow();
                if apply {
                    assert_eq!(writes.len(), 1, "{writes:?}");
                    if rebase {
                        assert_eq!(
                            writes[0],
                            (
                                UPDATE.into(),
                                json!({"id": format!("PR_{number}"), "head": HEAD})
                            )
                        );
                    } else {
                        assert_eq!(
                            writes[0],
                            (
                                format!("PUT {API_ROOT}repos/{REPO}/pulls/{number}/update-branch"),
                                json!({"expected_head_sha": HEAD})
                            )
                        );
                    }
                } else {
                    assert!(writes.is_empty());
                }
                // The refreshed PR no longer needs an update on the next pass.
                fake.pulls.get_mut(&number).unwrap()["mergeStateStatus"] = json!("CLEAN");
            }
            assert_eq!(order, [470, 471, 472]);
        }
    }
}
