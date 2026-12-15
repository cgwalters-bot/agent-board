fn refresh_fixture() -> (Fake, Config, OffsetDateTime) {
    let (mut fake, mut cfg) = ordinary_fixture(BOT, "COLLABORATOR", false);
    cfg.policy.review_dispatch_repositories.clear();
    cfg.policy.reruns = false;
    let at = now() + time::Duration::days(2);
    let pr = fake.pulls.get_mut(&470).unwrap();
    pr["mergeQueueEntry"] = Value::Null;
    pr["autoMergeRequest"] = Value::Null;
    let review = review("CHANGES_REQUESTED", job(), HEAD, "Old findings");
    let body = review_refresh::receipt(
        pr,
        REVIEW_RUN,
        text(&review, "/submittedAt"),
        &Footer::default(),
    );
    pr["reviews"]["nodes"] = json!([review]);
    let created = (at - time::Duration::minutes(1)).format(&Rfc3339).unwrap();
    pr["comments"] = json!({"nodes": [{"fullDatabaseId": "77", "author": user(BOT), "body": body,
        "createdAt": created}], "pageInfo": {"hasPreviousPage": false}});
    ordinary_comments(
        &mut fake,
        vec![json!({"id": 77, "user": {"login": BOT}, "body": body, "created_at": created})],
    );
    let mut old = job_run(&json!(HEAD));
    old["conclusion"] = "success".into();
    fake.page(
        &format!("repos/{REPO}/actions/runs/{REVIEW_RUN}"),
        None,
        None,
        old.clone(),
    );
    for gate in review_refresh::GATES {
        fake.page(
            &format!("repos/{REPO}/actions/variables/{gate}"),
            None,
            None,
            json!({"value": "true"}),
        );
    }
    fake.page(&refresh_event_path(), None, None, json!({"workflow_runs": [old]}));
    refresh_runs(&mut fake, at, vec![]);
    (fake, cfg, at)
}

fn refresh_event_path() -> String {
    format!("repos/{REPO}/actions/workflows/review.yml/runs?head_sha={HEAD}&event={REVIEW_EVENT}&per_page={REVIEW_RUN_READS}")
}

fn refresh_runs(fake: &mut Fake, at: OffsetDateTime, runs: Vec<Value>) -> String {
    let since = (at - time::Duration::days(1)).date();
    let path = format!(
        "repos/{REPO}/actions/workflows/review.yml/runs?event=workflow_dispatch&created=%3E%3D{since}&per_page={REVIEW_DISPATCH_READS}"
    );
    fake.page(&path, None, None, json!({"workflow_runs": runs}));
    format!("{API_ROOT}{path}")
}

#[test]
fn review_refresh_starts_once_and_holds_only_during_review() {
    let (mut fake, cfg, at) = refresh_fixture();
    fake.answers.borrow_mut().insert(
        format!("{API_ROOT}repos/{REPO}/actions/workflows/review.yml/dispatches"),
        vec![(500, json!({"message": "response lost"}))],
    );
    let first = ordinary_pass(&fake, &cfg, true, at);
    assert_eq!(first.errors, 1, "{:?}", first.lines);
    assert_eq!(first.dispatched, 1, "{:?}", first.lines);
    let reservation = {
        let writes = fake.writes.borrow();
        assert_eq!(writes.len(), 3, "{writes:?}");
        assert!(
            writes[2]
                .0
                .ends_with("/actions/workflows/review.yml/dispatches")
        );
        assert_eq!(
            writes[2].1,
            json!({"ref": "main", "inputs": {"pr": "470", "head": HEAD, "pool": "claude"}})
        );
        assert!(text(&writes[1].1, "/body").contains(&format!("{HEAD}/77")));
        writes[1].1["body"].clone()
    };
    let pr = fake.pulls.get_mut(&470).unwrap();
    pr["comments"]["nodes"].as_array_mut().unwrap().push(json!({
        "fullDatabaseId": "99", "author": user(BOT), "body": reservation,
        "createdAt": at.format(&Rfc3339).unwrap()}));
    fake.writes.borrow_mut().clear();
    let second = ordinary_pass(&fake, &cfg, true, at + time::Duration::minutes(1));
    assert_eq!(second.errors, 0, "{:?}", second.lines);
    assert!(
        second
            .lines
            .iter()
            .any(|line| line.contains(REVIEW_RESERVED)),
        "{:?}",
        second.lines
    );
    assert!(fake.writes.borrow().is_empty());

    // A refused or ambiguous send without a visible run never gets another
    // dispatch. Once the normal reservation grace ends the old decision resumes.
    let after_grace = at + time::Duration::seconds(REVIEW_START_SECONDS);
    let refused = ordinary_pass(&fake, &cfg, false, after_grace);
    assert!(
        refused
            .steps
            .iter()
            .any(|s| review_refresh::conflicts(s.action)),
        "{:?}",
        refused.lines
    );

    let mut run = ordinary_run();
    run["path"] = ".github/workflows/review.yml".into();
    run["created_at"] = at.format(&Rfc3339).unwrap().into();
    for status in ["in_progress", "completed"] {
        run["status"] = status.into();
        refresh_runs(&mut fake, after_grace, vec![run.clone()]);
        let outcome = ordinary_pass(&fake, &cfg, false, after_grace);
        assert_eq!(outcome.errors, 0, "{status}: {:?}", outcome.lines);
        assert_eq!(
            outcome
                .steps
                .iter()
                .any(|s| review_refresh::conflicts(s.action)),
            status == "completed",
            "{:?}",
            outcome.lines
        );
        assert!(!outcome.steps.iter().any(|s| s.action == REVIEW));
        assert_eq!(outcome.reviewing, usize::from(status != "completed"));
    }

    // Even a fix prompted by CI would also act on the old findings.
    let checks = fake.pulls[&470]["commits"]["nodes"][0]["commit"]["statusCheckRollup"]
        ["contexts"]["nodes"]
        .as_array()
        .unwrap()
        .clone();
    let pr = fake.pulls.get_mut(&470).unwrap();
    let red = pr.pointer_mut("/commits/nodes/0/commit/statusCheckRollup/contexts/nodes").unwrap();
    *red = json!(checks.into_iter().map(|mut check| {
        if check["__typename"] == "CheckRun" {
            check["conclusion"] = json!("FAILURE");
        } else {
            check["state"] = json!("FAILURE");
        }
        check
    }).collect::<Vec<_>>());
    for status in ["in_progress", "completed"] {
        run["status"] = json!(status);
        refresh_runs(&mut fake, after_grace, vec![run.clone()]);
        let outcome = ordinary_pass(&fake, &cfg, false, after_grace);
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        assert_eq!(outcome.steps.iter().any(|s| s.action == "fix"), status == "completed", "{:?}", outcome.lines);
    }
}

#[test]
fn review_refresh_does_not_start_with_late_review_runs() {
    for event in [REVIEW_EVENT, DISPATCH_EVENT] {
        let (mut fake, cfg, at) = refresh_fixture();
        let old = job_run(&json!(HEAD));
        let (url, before, mut active) = if event == REVIEW_EVENT {
            (format!("{API_ROOT}{}", refresh_event_path()), json!([old]), job_run(&json!(HEAD)))
        } else {
            (refresh_runs(&mut fake, at, vec![]), json!([]), ordinary_run())
        };
        active["id"] = json!(REVIEW_RUN + 1);
        active["path"] = json!(".github/workflows/review.yml");
        active["status"] = json!("in_progress");
        fake.read_answers.borrow_mut().insert(url, vec![
            json!({"workflow_runs": before}),
            json!({"workflow_runs": [active]}),
        ]);
        let outcome = ordinary_pass(&fake, &cfg, true, at);
        assert_eq!(outcome.errors, 0, "{event}: {:?}", outcome.lines);
        assert!(outcome.lines.iter().any(|line| line.contains("another review or incomplete run history")), "{event}: {:?}", outcome.lines);
        assert_eq!(outcome.dispatched, 0);
        assert!(fake.writes.borrow().is_empty());
    }
}

#[test]
fn review_refresh_disabled_gate_leaves_normal_followup() {
    let (mut fake, cfg, at) = refresh_fixture();
    fake.page(&format!("repos/{REPO}/actions/variables/{}", review_refresh::GATES[0]), None, None, json!({"value":"false"}));
    let outcome = ordinary_pass(&fake, &cfg, false, at);
    assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
    assert!(outcome.steps.iter().any(|step| review_refresh::conflicts(step.action)), "{:?}", outcome.lines);
}

#[test]
fn review_refresh_incomplete_dispatch_history_is_bounded_by_expiry() {
    let (mut fake, cfg, at) = refresh_fixture();
    for (time, held) in [(at, true), (at + time::Duration::days(1), false)] {
        let url = refresh_runs(&mut fake, time, vec![]);
        fake.rest.get_mut(&url).unwrap().2 = Some(format!("{url}&page=2"));
        fake.sent.borrow_mut().clear();
        let outcome = ordinary_pass(&fake, &cfg, false, time);
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        assert_eq!(
            outcome
                .lines
                .iter()
                .any(|s| s.contains("dispatch history incomplete")),
            held,
            "{:?}",
            outcome.lines
        );
        assert!(!outcome.steps.iter().any(|s| s.action == REVIEW));
        assert_eq!(
            outcome
                .steps
                .iter()
                .any(|s| review_refresh::conflicts(s.action)),
            !held,
            "{:?}",
            outcome.lines
        );
        assert!(
            fake.sent
                .borrow()
                .iter()
                .filter(|(url, _)| url.contains("/workflows/review.yml/runs?event="))
                .count()
                <= 1
        );
    }
}

#[test]
fn review_refresh_rechecks_before_dispatch() {
    for field in ["reviews", "labels", "headRefOid"] {
        let (mut fake, cfg, at) = refresh_fixture();
        let pr = &fake.pulls[&470];
        let mut reviews = pr["reviews"].clone();
        reviews["nodes"][0]["state"] = json!("APPROVED");
        let mut labels = pr["labels"].clone();
        labels["nodes"] = json!([{"name": HOLD_LABEL}]);
        let value = match field {
            "reviews" => reviews,
            "labels" => labels,
            _ => json!("a".repeat(40)),
        };
        fake.late_pull_fields = Some(json!({field: value}));
        let outcome = ordinary_pass(&fake, &cfg, true, at);
        assert_eq!(outcome.errors, 0, "{field}: {:?}", outcome.lines);
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.contains("not started:")),
            "{field}: {:?}",
            outcome.lines
        );
        assert_eq!(outcome.dispatched, 0, "{field}: {:?}", outcome.lines);
        assert!(
            fake.writes.borrow().is_empty(),
            "{field}: {:?}",
            fake.writes
        );
    }
}

#[test]
fn late_review_refresh_receipt_holds_the_stale_follow_up() {
    let (mut fake, cfg, at) = refresh_fixture();
    let pr = fake.pulls.get_mut(&470).unwrap();
    let mut arrived = pr["comments"].clone();
    arrived["nodes"][0]["createdAt"] = (at + time::Duration::seconds(5))
        .format(&Rfc3339)
        .unwrap()
        .into();
    fake.late_pull_fields = Some(json!({"comments": arrived}));
    pr["comments"]["nodes"] = json!([]);
    ordinary_comments(&mut fake, vec![]);
    let outcome = ordinary_pass(&fake, &cfg, true, at);
    assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
    assert!(
        outcome
            .lines
            .iter()
            .any(|line| line.contains("a fresh review was requested during this pass")),
        "{:?}",
        outcome.lines
    );
    assert_eq!(outcome.dispatched, 0);
    assert!(fake.writes.borrow().is_empty());
}

#[test]
fn review_refresh_does_not_override_admission() {
    for reason in [
        "--max-dispatch",
        "--max-writes",
        "wip: 1 of 1",
        "every pool is held",
        "another pass claimed",
    ] {
        let (mut fake, mut cfg, at) = refresh_fixture();
        let caps = crate::caps::Caps::new(crate::caps::Limits {
            dispatch: (reason == "--max-dispatch").then_some(0),
            writes: (reason == "--max-writes").then_some(0),
            ..Default::default()
        });
        if reason.starts_with("wip") {
            cfg.policy.wip = Some(Wip {
                wip: 1,
                active: 1,
                held: None,
            });
            let since = (at - time::Duration::seconds(REVIEW_START_SECONDS))
                .format(&Rfc3339)
                .unwrap();
            fake.page(
                &format!(
                    "repos/{REPO}/issues/comments?since={since}&per_page={REVIEW_RESERVATION_READS}"
                ),
                None,
                None,
                json!([]),
            );
        } else if reason == "every pool is held" {
            let mut pace =
                pace::Pace::from_json(Some(&json!({"repository":"o/ops", "issue":1, "bot":BOT})))
                    .unwrap()
                    .unwrap();
            pace.snapshot = Some(
                json!({"updated_at": at.format(&Rfc3339).unwrap(), "pools": {
                    "claude": {"used_percent": 40, "allowed_percent": 40, "hold": true}
                }}),
            );
            cfg.policy.pace = Some(pace);
        } else if reason == "another pass claimed" {
            let state = json!({"from": format!("review:{HEAD}/77")});
            fake.late.push(json!({"id": 98, "user": {"login": BOT},
                "body": format!("<!-- {CLAIM}: {state} -->"), "created_at": at.format(&Rfc3339).unwrap()}));
        }
        let dispatcher = Fake::default();
        let outcome = run_capped(
            &fake,
            &fake,
            &cfg,
            State::default(),
            (&[], &[REPO.to_owned()]),
            applying(&dispatcher),
            Some(&caps),
            at,
        )
        .unwrap();
        assert_eq!(outcome.errors, 0, "{reason}: {:?}", outcome.lines);
        assert_eq!(outcome.dispatched, 0, "{reason}: {:?}", outcome.lines);
        assert!(
            outcome.lines.iter().any(|line| line.contains(reason)),
            "{reason}: {:?}",
            outcome.lines
        );
        assert_eq!(
            fake.writes.borrow().len(),
            usize::from(reason == "another pass claimed")
        );
    }
}

#[test]
fn review_refresh_requires_the_same_stale_verdict_and_no_hold() {
    let (fake, cfg, at) = refresh_fixture();
    let pr = &fake.pulls[&470];
    assert!(review_refresh::verdict(&cfg, REPO, pr, at).is_some());
    let (_, submitted) = review_refresh::verdict(&cfg, REPO, pr, at).unwrap();
    let exactly_a_day = timestamp(Some(submitted)).unwrap() + time::Duration::days(1);
    assert!(review_refresh::verdict(&cfg, REPO, pr, exactly_a_day).is_none());
    for (name, field, value) in [
        ("approval", "/reviews/nodes/0/state", json!("APPROVED")),
        ("operator", "/reviews/nodes/0/author", user(&cfg.operator)),
        (
            "human",
            "/reviews/nodes",
            json!([
                pr["reviews"]["nodes"][0],
                review("APPROVED", user("reviewer"), HEAD, "")
            ]),
        ),
        (
            "operator pending",
            "/reviewRequests/nodes",
            json!([{"requestedReviewer": {"login": cfg.operator}}]),
        ),
        (
            "young",
            "/reviews/nodes/0/submittedAt",
            json!(at.format(&Rfc3339).unwrap()),
        ),
        ("head changed", "/headRefOid", json!("a".repeat(40))),
        ("base changed", "/baseRefName", json!("another")),
        ("hold", "/labels/nodes", json!([{"name": HOLD_LABEL}])),
        ("needs-human", "/labels/nodes", json!([{"name": LABEL}])),
        (
            "supervisor",
            "/labels/nodes",
            json!([{"name": crate::stop::SUPERVISOR_LABEL}]),
        ),
        ("private", "/baseRepository/isPrivate", json!(true)),
        ("draft", "/isDraft", json!(true)),
        (
            "wrong owner",
            "/headRepositoryOwner/login",
            json!("visitor"),
        ),
    ] {
        let mut changed = pr.clone();
        *changed.pointer_mut(field).unwrap() = value;
        if name == "head changed" {
            changed["reviews"]["nodes"][0]["commit"]["oid"] = changed["headRefOid"].clone();
            assert!(review_refresh::verdict(&cfg, REPO, &changed, at).is_some());
        }
        let comments = review_refresh::whole_comments(&changed).unwrap();
        assert!(
            review_refresh::current_request(&cfg, REPO, &changed, &comments, at).is_none(),
            "{name}"
        );
    }
}
