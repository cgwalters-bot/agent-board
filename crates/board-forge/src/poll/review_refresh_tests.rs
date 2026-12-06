fn refresh_fixture() -> (Fake, Config, OffsetDateTime) {
    let (mut fake, mut cfg) = ordinary_fixture(BOT, "COLLABORATOR", false);
    cfg.policy.review_dispatch_repositories.clear();
    cfg.policy.reruns = false;
    let at = now() + time::Duration::days(2);
    let pr = fake.pulls.get_mut(&470).unwrap();
    let review = review("CHANGES_REQUESTED", job(), HEAD, "Old findings");
    let body = review_refresh::receipt(pr, REVIEW_RUN, text(&review, "/submittedAt"), &Footer::default());
    pr["reviews"]["nodes"] = json!([review]);
    let created = (at - time::Duration::minutes(1)).format(&Rfc3339).unwrap();
    pr["comments"] = json!({"nodes": [{"fullDatabaseId": "77", "author": user(BOT), "body": body,
        "createdAt": created}], "pageInfo": {"hasPreviousPage": false}});
    ordinary_comments(&mut fake, vec![json!({"id": 77, "user": {"login": BOT}, "body": body, "created_at": created})]);
    let mut old = job_run(&json!(HEAD));
    old["conclusion"] = "success".into();
    fake.page(&format!("repos/{REPO}/actions/runs/{REVIEW_RUN}"), None, None, old.clone());
    for gate in review_refresh::GATES {
        fake.page(&format!("repos/{REPO}/actions/variables/{gate}"), None, None, json!({"value": "true"}));
    }
    fake.page(&format!("repos/{REPO}/actions/workflows/review.yml/runs?head_sha={HEAD}&event={REVIEW_EVENT}&per_page={REVIEW_RUN_READS}"),
        None, None, json!({"workflow_runs": [old]}));
    refresh_runs(&mut fake, at, vec![]);
    (fake, cfg, at)
}

fn refresh_runs(fake: &mut Fake, at: OffsetDateTime, runs: Vec<Value>) {
    let since = (at - time::Duration::days(1)).date();
    fake.page(&format!("repos/{REPO}/actions/workflows/review.yml/runs?event=workflow_dispatch&created=%3E%3D{since}&per_page={REVIEW_DISPATCH_READS}"),
        None, None, json!({"workflow_runs": runs}));
}

#[test]
fn review_refresh_starts_once_and_holds_until_the_new_run_finishes() {
    let (mut fake, cfg, at) = refresh_fixture();
    let first = ordinary_pass(&fake, &cfg, true, at);
    assert_eq!(first.errors, 0, "{:?}", first.lines);
    assert_eq!(first.dispatched, 1, "{:?}", first.lines);
    let reservation = {
        let writes = fake.writes.borrow();
        assert_eq!(writes.len(), 3, "{writes:?}");
        assert!(writes[2].0.ends_with("/actions/workflows/review.yml/dispatches"));
        assert_eq!(writes[2].1, json!({"ref": "main", "inputs": {"pr": "470", "head": HEAD, "pool": "claude"}}));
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
    assert!(second.lines.iter().any(|line| line.contains(REVIEW_RESERVED)), "{:?}", second.lines);
    assert!(fake.writes.borrow().is_empty());

    let mut run = ordinary_run();
    run["path"] = ".github/workflows/review.yml".into();
    run["created_at"] = at.format(&Rfc3339).unwrap().into();
    // By the time we see the run again, even the ordinary run census has
    // aged past its creation date. Only this reservation needs the lookback.
    let later = at + time::Duration::days(2);
    for status in ["in_progress", "completed"] {
        run["status"] = status.into();
        let since = (at - time::Duration::minutes(1)).date();
        let until = since + time::Duration::days(2);
        fake.page(&format!("repos/{REPO}/actions/workflows/review.yml/runs?event=workflow_dispatch&created={since}..{until}&per_page={REVIEW_DISPATCH_READS}"),
            None, None, json!({"workflow_runs": [run]}));
        refresh_runs(&mut fake, later, vec![]);
        let outcome = ordinary_pass(&fake, &cfg, false, later);
        assert_eq!(outcome.errors, 0, "{status}: {:?}", outcome.lines);
        assert_eq!(outcome.lines.iter().any(|line| line.contains("fresh review requested; a review is in flight")), status == "in_progress", "{:?}", outcome.lines);
        assert!(!outcome.steps.iter().any(|step| step.action == REVIEW));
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
        assert!(outcome.lines.iter().any(|line| line.contains("not started:")), "{field}: {:?}", outcome.lines);
        assert_eq!(outcome.dispatched, 0, "{field}: {:?}", outcome.lines);
        assert!(fake.writes.borrow().is_empty(), "{field}: {:?}", fake.writes);
    }
}

#[test]
fn late_review_refresh_receipt_holds_the_stale_follow_up() {
    let (mut fake, cfg, at) = refresh_fixture();
    let pr = fake.pulls.get_mut(&470).unwrap();
    fake.late_pull_fields = Some(json!({"comments": pr["comments"]}));
    pr["comments"]["nodes"] = json!([]);
    ordinary_comments(&mut fake, vec![]);
    let outcome = ordinary_pass(&fake, &cfg, true, at);
    assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
    assert!(outcome.lines.iter().any(|line| line.contains("a fresh review was requested during this pass")), "{:?}", outcome.lines);
    assert_eq!(outcome.dispatched, 0);
    assert!(fake.writes.borrow().is_empty());
}

#[test]
fn review_refresh_requires_the_same_stale_verdict_and_no_hold() {
    let (fake, cfg, at) = refresh_fixture();
    let pr = &fake.pulls[&470];
    assert!(review_refresh::verdict(&cfg, REPO, pr, at).is_some());
    let (_, mut other, _) = refresh_fixture();
    other.review_workflow = Some("other.yml".into());
    assert!(review_refresh::verdict(&other, REPO, pr, at).is_none());
    for change in [
        ("approval", "/reviews/nodes/0/state", json!("APPROVED")),
        ("operator", "/reviews/nodes/0/author", user(&cfg.operator)),
        ("young", "/reviews/nodes/0/submittedAt", json!(at.format(&Rfc3339).unwrap())),
        ("head changed", "/headRefOid", json!("a".repeat(40))),
        ("base changed", "/baseRefName", json!("another")),
        ("hold", "/labels/nodes", json!([{"name": HOLD_LABEL}])),
        ("human", "/labels/nodes", json!([{"name": LABEL}])),
        ("supervisor", "/labels/nodes", json!([{"name": crate::stop::SUPERVISOR_LABEL}])),
        ("private", "/baseRepository/isPrivate", json!(true)),
        ("draft", "/isDraft", json!(true)),
        ("wrong owner", "/headRepositoryOwner/login", json!("visitor")),
    ] {
        let (name, field, value) = change;
        let mut changed = pr.clone();
        *changed.pointer_mut(field).unwrap() = value;
        // Even a stale, counted verdict on the replacement head cannot use
        // the previous head's request.
        if name == "head changed" {
            changed["reviews"]["nodes"][0]["commit"]["oid"] = changed["headRefOid"].clone();
        }
        let comments = review_refresh::whole_comments(&changed).unwrap();
        assert!(review_refresh::current_request(&cfg, REPO, &changed, &comments, at).is_none(), "{name}");
    }
}
