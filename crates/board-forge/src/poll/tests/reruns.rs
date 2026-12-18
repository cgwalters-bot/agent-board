use super::*;

const STACK_BASE_OID: &str = "1111111111111111111111111111111111111111";
const MOVED_STACK_BASE_OID: &str = "2222222222222222222222222222222222222222";

#[test]
fn stacked_pull_request_deferred_review_rechecks_base_history() {
    const LOWER: &str = "dispatch/469";
    const AT: &str = "2026-10-12T00:55:00Z";
    let rewrite = json!({"nodes": [{"__typename": "BaseRefForcePushedEvent",
            "id": "f1", "createdAt": AT, "ref": {"name": LOWER}}],
            "pageInfo": {"hasPreviousPage": false}});
    let mut approval = review("APPROVED", user("cgwalters"), HEAD, "");
    approval["submittedAt"] = "2026-10-12T01:30:00Z".into();
    let retarget = json!({"stackChange": {"nodes": [
            {"__typename": "BaseRefChangedEvent", "previousRefName": "main", "createdAt": AT},
            {"__typename": "BaseRefChangedEvent", "previousRefName": LOWER, "createdAt": "2026-10-12T00:56:00Z"}
        ], "pageInfo": {"hasPreviousPage": false}}});
    for (base, fields, reason) in [
        ("main", retarget, "retargeted from stack branch"),
        (
            LOWER,
            json!({"stackRewrite": rewrite}),
            "stack branch dispatch/469 was force-pushed",
        ),
        // The review clears the hold, but must not take a decision made
        // before the rewrite was visible.
        (
            LOWER,
            json!({"stackRewrite": rewrite, "reviews": {"nodes": [approval],
                "pageInfo": {"hasPreviousPage": false}}}),
            "base force-push history changed after the decision",
        ),
        // The base moved under the same name before any timeline event.
        (
            LOWER,
            json!({"baseRef": {"target": {"oid": MOVED_STACK_BASE_OID}}}),
            "stack base commit changed after the decision",
        ),
        (
            LOWER,
            // GitHub still reports baseRefOid after the ref is deleted.
            json!({"baseRef": null}),
            "stack base commit is unread",
        ),
    ] {
        for (action, apply) in [REVIEW, REVIEW_RERUN]
            .into_iter()
            .flat_map(|action| [(action, false), (action, true)])
        {
            let mut fake = github();
            fake.pulls.insert(
                470,
                pull(
                    "pull-470",
                    json!({"reviews": {"nodes": []}, "baseRefName": base, "baseRefOid": STACK_BASE_OID,
                        "baseRef": {"target": {"oid": STACK_BASE_OID}}}),
                ),
            );
            fake.lower = vec![
                json!({"number": 469, "state": "OPEN", "baseRefName": "main",
                "author": {"login": BOT}, "isCrossRepository": false}),
            ];
            for path in ["rules/branches", "branches"] {
                let main = fake.rest[&format!("{API_ROOT}repos/{REPO}/{path}/main")].clone();
                fake.rest.insert(
                    format!("{API_ROOT}repos/{REPO}/{path}/dispatch%2F469"),
                    main,
                );
            }
            let listed = if action == REVIEW_RERUN {
                json!([{"id": 77, "path": ".github/workflows/review.yml", "event": "workflow_dispatch",
                    "head_sha": "a".repeat(40), "head_branch": "main",
                    "display_title": format!("review {REPO}#470 {HEAD} (claude)"),
                    "status": "completed", "conclusion": "failure", "run_attempt": 1,
                    "created_at": "2026-10-12T01:00:00Z", "updated_at": "2026-10-12T01:30:00Z",
                    "repository": {"full_name": REPO}}])
            } else {
                json!([])
            };
            fake.page(
                &format!("repos/{REPO}/actions/workflows/review.yml/runs?event=workflow_dispatch&created=%3E%3D2026-10-11&per_page={REVIEW_DISPATCH_READS}"),
                None, None, json!({"workflow_runs": listed}),
            );
            fake.late_pull_fields = Some(fields.clone());
            let mut cfg = config();
            cfg.policy.stack_recovery = true;
            cfg.policy.review_pools = vec!["claude".into()];
            cfg.policy.reruns = action == REVIEW_RERUN;
            let dispatcher = Fake::default();
            let out = run(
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
            let step = out
                .steps
                .iter()
                .find(|step| step.number == 470)
                .unwrap_or_else(|| panic!("{action}, apply={apply}: {:?}", out.lines));
            assert_eq!(out.errors, 0, "{:?}", out.lines);
            assert_eq!(step.action, action, "{:?}", out.lines);
            assert!(
                !step.ran,
                "{reason}, {action}, apply={apply}: {:?}",
                out.lines
            );
            assert!(
                out.lines
                    .iter()
                    .any(|line| line.contains(&format!("not started: {reason}"))),
                "{action}, apply={apply}: {:?}",
                out.lines
            );
            assert!(fake.writes.borrow().is_empty());
            assert!(dispatcher.writes.borrow().is_empty());
        }
    }
}

#[test]
fn stacked_pull_requests_are_retargeted_and_never_queued() {
    let comment = format!("POST repos/{REPO}/issues/470/comments");
    let labelled = vec![
        format!("POST repos/{REPO}/labels"),
        format!("POST repos/{REPO}/issues/470/labels"),
        comment,
    ];
    let retargeted = vec![format!("PATCH repos/{REPO}/pulls/470")];
    // A pull request of the repository's own branch dispatch/469.
    let lower = |author: &str, state: &str, base: &str| json!({"number": 469, "state": state, "baseRefName": base, "author": {"login": author}, "isCrossRepository": false});
    let mut forked = lower(BOT, "MERGED", "main");
    forked["isCrossRepository"] = true.into();
    let broken = format!(
        "needs-human: stacked on dispatch/469, whose newest pull request of {BOT} is not open or merged -> labelled needs-human"
    );
    #[rustfmt::skip]
        // Name, the pull requests from #470's base, dispatch/469; then the
        // line, the bot's writes and the base it retargets to.
        type Case<'a> = (&'a str, Vec<Value>, String, Vec<String>, Option<&'a str>);
    #[rustfmt::skip]
        let cases: Vec<Case> = vec![
            // Approved and green, but merged only once its base is the default branch.
            ("the pull request below is open", vec![lower(BOT, "OPEN", "main")],
                "wait: its base dispatch/469 is not the default branch main; merged only into that".into(),
                vec![], None),
            ("the pull request below merged", vec![lower(BOT, "MERGED", "main")],
                "retarget: stacked on dispatch/469, whose pull request #469 merged into main -> retargeted to main".into(),
                retargeted.clone(), Some("main")),
            // A deeper stack moves down one step.
            ("it merged into the one below it", vec![lower(BOT, "MERGED", "dispatch/468")],
                "retarget: stacked on dispatch/469, whose pull request #469 merged into dispatch/468 -> retargeted to dispatch/468".into(),
                retargeted, Some("dispatch/468")),
            ("it merged elsewhere", vec![lower(BOT, "MERGED", "release")],
                "needs-human: stacked on dispatch/469, whose pull request #469 merged into release, which is not the default branch or a stacked one -> labelled needs-human".into(),
                labelled.clone(), None),
            ("it was closed", vec![lower(BOT, "CLOSED", "main")], broken.clone(), labelled.clone(), None),
            // An older merge from a reused branch does not stand for the newest, abandoned one.
            ("the newest was closed, an older merged",
                vec![lower(BOT, "CLOSED", "main"), lower(BOT, "MERGED", "main")],
                broken.clone(), labelled.clone(), None),
            // Only the bot's pull request from the repository's own branch is the one below.
            ("someone else's merged", vec![lower("someone", "MERGED", "main")], broken.clone(), labelled.clone(), None),
            ("the fork's branch of that name merged", vec![forked], broken, labelled, None),
        ];
    // Stack recovery follows the normal path while the observed base is stable.
    for ((name, pulls, line, writes, onto), recovery, late_base) in
        cases.into_iter().flat_map(|case| {
            let mut runs = vec![(case.clone(), false, None), (case.clone(), true, None)];
            if case.4 == Some("main") {
                runs.extend([
                    (
                        case.clone(),
                        false,
                        Some(json!({"target": {"oid": MOVED_STACK_BASE_OID}})),
                    ),
                    (
                        case.clone(),
                        true,
                        Some(json!({"target": {"oid": MOVED_STACK_BASE_OID}})),
                    ),
                    (case, true, Some(Value::Null)),
                ]);
            }
            runs
        })
    {
        let mut fake = github();
        fake.pulls.insert(
            470,
            pull(
                "pull-470",
                json!({"baseRefName": "dispatch/469", "baseRefOid": STACK_BASE_OID,
                    "baseRef": {"target": {"oid": STACK_BASE_OID}}}),
            ),
        );
        if let Some(base_ref) = &late_base {
            // The same ref name, head, and timeline are returned at admission.
            fake.late_pull_fields = Some(json!({"baseRef": base_ref}));
        }
        fake.lower = pulls;
        for path in ["rules/branches", "branches"] {
            let main = fake.rest[&format!("{API_ROOT}repos/{REPO}/{path}/main")].clone();
            fake.rest.insert(
                format!("{API_ROOT}repos/{REPO}/{path}/dispatch%2F469"),
                main,
            );
        }
        fake.answers.borrow_mut().insert(
            format!("{API_ROOT}repos/{REPO}/labels"),
            vec![(422, json!({}))],
        );
        let mut cfg = config();
        cfg.policy.stack_recovery = recovery;
        let outcome = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[REPO.to_owned()],
            applying(&Fake::default()),
            now(),
        )
        .unwrap();
        let got = outcome.lines.last().unwrap();
        if recovery && let Some(oid) = &late_base {
            let reason = if oid.is_null() {
                "stack base commit is unread"
            } else {
                "stack base commit changed after the decision"
            };
            assert!(got.ends_with(&format!("not taken: {reason}")), "{got}");
            assert!(fake.writes.borrow().is_empty(), "{got}");
            continue;
        }
        assert!(got.ends_with(&line), "{name} {recovery}: {got}");
        assert_eq!(written(&fake.writes), writes, "{name} {recovery}");
        assert_eq!(
            *fake.lower_reads.borrow(),
            [json!("dispatch/469")],
            "{name} {recovery}"
        );
        let bases: Vec<Value> = (fake.writes.borrow().iter())
            .filter(|(w, _)| w.contains("/pulls/470"))
            .map(|(_, body)| body.clone())
            .collect();
        let expected: Vec<Value> = onto.map(|b| json!({"base": b})).into_iter().collect();
        assert_eq!(bases, expected, "{name}");
    }
    // On the default branch nothing is read of a stack; with that branch
    // unread, it is not merged. Once retargeted, an approval from before
    // its base changed read it against the branch below. The review
    // job's run here starts at 00:50 and approves at 01:00: a run
    // started before the change ran the old
    // base's workflow, even if it approved after. The operator's approval
    // at 01:30 counts by itself.
    let stale =
        "needs-human: approved before its base became main; the head needs a review against it";
    let infra_label = crate::stop::SUPERVISOR_LABEL;
    let infra_reason = "automated approval is for an earlier base; the head needs a new review";
    let supervisor = format!("{infra_label}: {infra_reason}");
    let merge = "merge: review approved and checks green";
    let operator_merge = format!("approved by the operator at {HEAD}");
    let operator = json!({"nodes": [review("APPROVED", user("cgwalters"), HEAD, "")]});
    for (default, changed, reviews, supervisor_holds, line) in [
        (json!({"name": "main"}), None, None, false, merge),
        (
            Value::Null,
            None,
            None,
            false,
            "wait: the default branch is not known; merged only into it",
        ),
        (
            json!({"name": "main"}),
            Some("2026-10-12T00:00:00Z"),
            None,
            true,
            merge,
        ),
        (
            json!({"name": "main"}),
            Some("2026-10-12T00:55:00Z"),
            None,
            false,
            stale,
        ),
        (
            json!({"name": "main"}),
            Some("2026-10-12T02:00:00Z"),
            None,
            false,
            stale,
        ),
        (
            json!({"name": "main"}),
            Some("not a time"),
            None,
            true,
            stale,
        ),
        (
            json!({"name": "main"}),
            Some("2026-10-12T00:55:00Z"),
            None,
            true,
            supervisor.as_str(),
        ),
        (
            json!({"name": "main"}),
            Some("2026-10-12T00:55:00Z"),
            Some(operator.clone()),
            true,
            operator_merge.as_str(),
        ),
        (
            json!({"name": "main"}),
            Some("2026-10-12T02:00:00Z"),
            Some(operator.clone()),
            true,
            stale,
        ),
    ] {
        // GitHub may record a retarget only as an automatic base change,
        // which stack recovery reads; it counts as any other change.
        for automatic in [false, true] {
            if automatic && changed.is_none() {
                continue;
            }
            let mut fake = github();
            let change = match reviews.clone() {
                Some(mut reviews) => {
                    reviews["nodes"][0]["submittedAt"] = "2026-10-12T01:30:00Z".into();
                    json!({"reviews": reviews})
                }
                None => json!({}),
            };
            let mut p = pull("pull-470", change);
            p["baseRepository"]["defaultBranchRef"] = default.clone();
            if let Some(at) = changed {
                if automatic {
                    p["stackChange"] = json!({"nodes": [{"__typename": "AutomaticBaseChangeSucceededEvent",
                            "createdAt": at, "oldBase": "topic"}], "pageInfo": {"hasPreviousPage": false}});
                } else {
                    p["baseChange"] = json!({"nodes": [{"createdAt": at}]});
                }
            }
            fake.pulls.insert(470, p);
            let mut cfg = config();
            cfg.policy.stack_recovery = automatic;
            cfg.policy.supervisor_holds = supervisor_holds;
            let outcome = run(
                &fake,
                &fake,
                &cfg,
                State::default(),
                &[],
                &[REPO.into()],
                None,
                now(),
            )
            .unwrap();
            let got = outcome.lines.last().unwrap();
            assert!(got.ends_with(line), "{automatic}: {got}");
            assert!(fake.lower_reads.borrow().is_empty());
        }
    }
    // Retargeted onto main, which moved on with the merge below it: with
    // `reruns`, the head is rebased onto main, and its push asks the
    // review job for a review against it, which the table above merges
    // on once it is newer than the change. Without reruns, it stops.
    let stale = "approved before its base became main; the head needs a review against it";
    let labelled = [
        format!("POST repos/{REPO}/labels"),
        format!("POST repos/{REPO}/issues/470/labels"),
        format!("POST repos/{REPO}/issues/470/comments"),
    ];
    for (reruns, supervisor_holds, late_approval, line, writes, hold) in [
        (
            true,
            true,
            false,
            format!(
                "update: {stale}, so it is rebased onto main -> brought up to date with main; waits for the review of the new head"
            ),
            vec!["updatePullRequestBranch".to_owned()],
            None,
        ),
        (
            false,
            false,
            false,
            format!("needs-human: {stale} -> labelled {LABEL}"),
            labelled.to_vec(),
            Some(LABEL),
        ),
        (
            false,
            true,
            false,
            format!("{supervisor} -> labelled {infra_label}"),
            labelled.to_vec(),
            Some(infra_label),
        ),
        (
            false,
            true,
            true,
            format!("{supervisor} -> not taken: base or review evidence changed before the stop"),
            vec![],
            None,
        ),
    ] {
        let mut fake = github();
        let mut p = pull("pull-470", json!({"mergeStateStatus": BEHIND}));
        p["baseChange"] = json!({"nodes": [{"createdAt": "2026-10-12T00:55:00Z"}]});
        fake.pulls.insert(470, p);
        if late_approval {
            let mut renewed = operator.clone();
            renewed["nodes"][0]["submittedAt"] = "2026-10-12T01:30:00Z".into();
            fake.late_pull_fields = Some(json!({"reviews": renewed}));
        }
        fake.answers.borrow_mut().insert(
            format!("{API_ROOT}repos/{REPO}/labels"),
            vec![(422, json!({}))],
        );
        let mut cfg = config();
        cfg.policy.reruns = reruns;
        cfg.policy.supervisor_holds = supervisor_holds;
        cfg.policy.check_reruns = true;
        let dispatcher = Fake::default();
        let follow = [REPO.to_owned()];
        let outcome = run_capped(
            &fake,
            &fake,
            &cfg,
            State::default(),
            (&[], &follow),
            applying(&dispatcher),
            None,
            now(),
        )
        .unwrap();
        let got = outcome.lines.last().unwrap();
        assert!(got.ends_with(&line), "{got}");
        assert_eq!(written(&fake.writes), writes);
        if let Some(label) = hold {
            let writes = fake.writes.borrow();
            assert_eq!(writes[1].1["labels"], json!([label]));
            assert_eq!(outcome.waits[0].kind, label);
            if supervisor_holds {
                assert!(writes[2].1["body"].as_str().unwrap().contains(&format!(
                    "Held for the supervisor: [stale-review] {infra_reason}; tracking pending."
                )));
            }
        }
        if hold == Some(infra_label) {
            // A fresh approval after the hold does not lift it: the
            // operator takes the label off for the next poll to read it.
            fake.writes.borrow_mut().clear();
            let p = fake.pulls.get_mut(&470).unwrap();
            p["labels"]["nodes"] = json!([{"name": infra_label}]);
            let mut renewed = operator["nodes"].clone();
            renewed[0]["submittedAt"] = "2026-10-12T01:30:00Z".into();
            p["reviews"]["nodes"] = renewed;
            let outcome = run_capped(
                &fake,
                &fake,
                &cfg,
                State::default(),
                (&[], &follow),
                applying(&dispatcher),
                None,
                now(),
            )
            .unwrap();
            let got = outcome.lines.last().unwrap();
            assert!(got.ends_with(&format!("labelled {infra_label}")), "{got}");
            assert!(got.contains("skip"), "{got}");
            assert!(fake.writes.borrow().is_empty());
            fake.pulls.get_mut(&470).unwrap()["labels"]["nodes"] = json!([]);
            let outcome = run_capped(
                &fake,
                &fake,
                &cfg,
                State::default(),
                (&[], &follow),
                applying(&dispatcher),
                None,
                now(),
            )
            .unwrap();
            let got = outcome.lines.last().unwrap();
            assert!(got.contains(&operator_merge), "{got}");
        }
    }
}

pub(super) fn failed_check_github() -> Fake {
    let mut fake = github();
    let p = fake.pulls.get_mut(&470).unwrap();
    let check =
        &mut p["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["nodes"][0];
    check["name"] = "ci".into();
    check["isRequired"] = true.into();
    check["conclusion"] = "FAILURE".into();
    check["detailsUrl"] = format!("https://github.com/{REPO}/actions/runs/77/job/88").into();
    fake.page(
        &format!("repos/{REPO}/actions/jobs/88"),
        None,
        None,
        json!({"run_id": 77}),
    );
    fake.page(
        &format!("repos/{REPO}/actions/runs/77"),
        None,
        None,
        json!({
            "repository": {"full_name": REPO}, "head_sha": HEAD,
            "status": "completed", "conclusion": "failure", "run_attempt": 1,
            "workflow_id": 42, "event": "pull_request",
            "created_at": "2026-10-12T01:00:00Z"
        }),
    );
    fake
}

#[test]
fn runner_queue_timeouts_wait_without_fixing_or_parking() {
    for (case, enabled, action, reason) in [
        ("disabled", false, "fix", "ci"),
        (
            "confirmed",
            true,
            "wait",
            "checks timed out waiting for a runner: ci",
        ),
        (
            "exhausted",
            true,
            "wait",
            "checks timed out waiting for a runner: ci",
        ),
        (
            "draft",
            true,
            "wait",
            "checks timed out waiting for a runner: ci",
        ),
        ("ordinary cancellation", true, "fix", "ci"),
        ("wrong app", true, "fix", "ci"),
        ("assigned runner", true, "fix", "ci"),
        ("wrong head", true, "fix", "ci"),
        ("mixed", true, "fix", "unit"),
        ("unavailable", true, "fix", "unit"),
        ("transport exhausted", true, "skipped", "try next pass"),
        ("unreviewed", true, "wait", NO_REVIEW),
        ("bounded", true, "fix", "extra"),
        (
            "retry receipt",
            true,
            "wait",
            "checks timed out waiting for a runner: ci",
        ),
    ] {
        const CHECK: u64 = 143_907_619_510;
        const JOB: u64 = CHECK + 1;
        let mut fake = github();
        let pull = fake.pulls.get_mut(&470).unwrap();
        pull["isDraft"] = json!(case == "draft");
        if case == "unreviewed" {
            pull["reviews"]["nodes"] = json!([]);
        }
        let mut check = check_run(Some(CHECK), "ci", "CANCELLED");
        check["detailsUrl"] = json!(format!(
            "https://github.com/{REPO}/actions/runs/77/job/{JOB}"
        ));
        check["isRequired"] = json!(true);
        if case == "wrong app" {
            check["checkSuite"]["app"]["databaseId"] = json!(99);
        }
        let mut contexts = vec![check];
        if matches!(case, "mixed" | "unavailable") {
            contexts.push(check_run(Some(89), "unit", "FAILURE"));
        }
        if case == "bounded" {
            for id in 1..=RUNNER_TIMEOUT_CHECK_LIMIT as u64 {
                let mut extra = check_run(Some(id), &format!("extra {id}"), "CANCELLED");
                extra["detailsUrl"] = json!(format!(
                    "https://github.com/{REPO}/actions/runs/77/job/{id}"
                ));
                contexts.push(extra);
            }
        }
        pull["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["nodes"] =
            json!(contexts);
        let annotations = format!("repos/{REPO}/check-runs/{CHECK}/annotations?per_page=1");
        if enabled && case != "wrong app" {
            let message = if case == "ordinary cancellation" {
                "The operation was canceled."
            } else {
                RUNNER_TIMEOUT_ANNOTATION
            };
            fake.page(
                &annotations,
                None,
                None,
                json!([
                    {"annotation_level": "failure", "message": message}
                ]),
            );
            fake.page(&format!("repos/{REPO}/actions/jobs/{JOB}"), None, None, json!({
                "id": JOB, "check_run_url": format!("{API_ROOT}repos/{REPO}/check-runs/{CHECK}"),
                "head_sha": if case == "wrong head" { "old" } else { HEAD },
                "status": "completed", "conclusion": "cancelled", "steps": [],
                "runner_id": if case == "assigned runner" { 42 } else { 0 },
            }));
            if case == "unavailable" {
                fake.failing.push(format!("{API_ROOT}{annotations}"));
            }
            if case == "transport exhausted" {
                fake.exhausted_read = Some(format!("{API_ROOT}{annotations}"));
            }
        }
        if matches!(case, "exhausted" | "retry receipt") {
            let marker = if case == "exhausted" {
                json!({"rounds": FIX_ROUNDS, "sha": "e".repeat(40)})
            } else {
                json!({"checks_rerun": HEAD})
            };
            fake.page(
                &format!("repos/{REPO}/issues/470/comments?per_page=100"),
                None,
                None,
                json!([{"id": 1, "user": {"login": BOT}, "body": marker_body(
                    &marker, "Previously attempted."
                )}]),
            );
        }
        let mut cfg = config();
        cfg.policy = PollPolicy::from_json(&if enabled {
            json!({"waitRunnerTimeouts": true})
        } else {
            json!({})
        })
        .unwrap();
        cfg.policy.check_reruns = case == "retry receipt";
        if case == "draft" {
            cfg.policy.no_merge.push(REPO.to_owned());
        }
        let dispatcher = Fake::default();
        let outcome = run_capped(
            &fake,
            &fake,
            &cfg,
            State::default(),
            (&[], &[REPO.to_owned()]),
            if matches!(action, "wait" | "skipped") {
                applying(&dispatcher)
            } else {
                None
            },
            None,
            now(),
        )
        .unwrap();
        let line = outcome.lines.last().unwrap();
        assert!(
            line.contains(&format!(" {action}: ")) && line.contains(reason),
            "{case}: {line}"
        );
        if case == "mixed" {
            assert!(!line.contains("`ci`"), "{case}: {line}");
        }
        let jobs_read = fake
            .sent
            .borrow()
            .iter()
            .filter(|(url, _)| url.contains("/actions/jobs/"))
            .count();
        assert_eq!(
            jobs_read,
            match case {
                "bounded" => RUNNER_TIMEOUT_CHECK_LIMIT,
                "disabled" | "wrong app" => 0,
                _ => 1,
            },
            "{case}"
        );
        assert!(fake.writes.borrow().is_empty(), "{case}");
        assert!(dispatcher.writes.borrow().is_empty(), "{case}");
    }
}

#[test]
fn failed_checks_are_re_run_once_per_head_before_fixing_or_stopping() {
    let follow = [REPO.to_owned()];
    for (legacy, rounds) in [false, true]
        .into_iter()
        .flat_map(|legacy| [0, FIX_ROUNDS].map(|rounds| (legacy, rounds)))
    {
        let mut fake = failed_check_github();
        let dispatcher = Fake::default();
        let mut cfg = config();
        cfg.policy.reruns = legacy;
        cfg.policy.check_reruns = !legacy;
        let comments = format!("repos/{REPO}/issues/470/comments?per_page=100");
        fake.page(
            &comments,
            None,
            None,
            json!([{
                "id": 5, "user": {"login": BOT},
                "body": marker_body(&json!({"rounds": rounds, "sha": "older"}), "Old round.")
            }]),
        );
        let caps = caps::Caps::new(caps::Limits {
            writes: Some(0),
            ..Default::default()
        });
        let held = run_capped(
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
        assert_eq!(held.errors, 0, "{:?}", held.lines);
        assert!(
            held.lines
                .iter()
                .any(|l| l.contains("check rerun") && l.contains("held by --max-writes")),
            "{:?}",
            held.lines
        );
        assert!(fake.writes.borrow().is_empty());

        let caps = caps::Caps::new(caps::Limits {
            writes: Some(1),
            ..Default::default()
        });
        let first = run_capped(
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
        assert_eq!(first.errors, 0, "{:?}", first.lines);
        assert!(
            first.lines.iter().any(|l| l.contains("check rerun")
                && l.contains("ci (run 77)")
                && l.contains(HEAD)
                && l.ends_with("-> re-run")),
            "{:?}",
            first.lines
        );
        assert_eq!(first.dispatched, 0);
        assert!(dispatcher.writes.borrow().is_empty());
        let writes = fake.writes.borrow();
        assert_eq!(
            writes
                .iter()
                .filter(|(w, _)| w.ends_with("/rerun-failed-jobs"))
                .count(),
            1
        );
        let body = writes
            .iter()
            .find(|(w, _)| w.contains("PATCH") && w.ends_with("/comments/99"))
            .unwrap()
            .1["body"]
            .as_str()
            .unwrap()
            .to_owned();
        let state = parse_marker(MARKER, &body).unwrap();
        assert_eq!(state["rounds"], rounds);
        assert_eq!(state["checks_rerun"], HEAD);
        drop(writes);
        fake.page(
            &comments,
            None,
            None,
            json!([{"id": 99, "user": {"login": BOT}, "body": body}]),
        );

        // A stale first attempt and an in-progress second attempt must
        // not dispatch a fix or label the PR, even at the round limit.
        fake.writes.borrow_mut().clear();
        for (attempt, status, conclusion, wait) in [
            (1, "completed", "failure", true),
            (2, "in_progress", "failure", true),
            (2, "completed", "success", true), // rollup still stale
            (2, "completed", "failure", false),
        ] {
            let url = format!("{API_ROOT}repos/{REPO}/actions/runs/77");
            let data = &mut fake.rest.get_mut(&url).unwrap().3;
            data["run_attempt"] = attempt.into();
            data["status"] = status.into();
            data["conclusion"] = conclusion.into();
            let second = run(
                &fake,
                &fake,
                &cfg,
                State::default(),
                &[],
                &follow,
                None,
                now(),
            )
            .unwrap();
            assert_eq!(second.errors, 0, "{:?}", second.lines);
            let action = if wait {
                " wait:"
            } else if rounds == 0 {
                " fix:"
            } else {
                " needs-human:"
            };
            assert!(
                second.lines.iter().any(|l| l.contains(action)),
                "{:?}",
                second.lines
            );
            assert!(!second.lines.iter().any(|l| l.starts_with("check rerun")));
            assert!(fake.writes.borrow().is_empty());
        }

        // The rerun succeeds without changing the head: normal approval
        // and required-check gates merge it, without a fix round.
        fake.pulls.get_mut(&470).unwrap()["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]
            ["nodes"][0]["conclusion"] = "SUCCESS".into();
        fake.rest
            .get_mut(&format!("{API_ROOT}repos/{REPO}/actions/runs/77"))
            .unwrap()
            .3["conclusion"] = "success".into();
        let success = run(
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
        assert_eq!(success.errors, 0, "{:?}", success.lines);
        assert!(
            fake.writes
                .borrow()
                .iter()
                .any(|(w, _)| w.contains("mergePullRequest")),
            "{:?}",
            success.lines
        );
        assert!(dispatcher.writes.borrow().is_empty());
    }
}

#[test]
fn check_retry_recovery_is_bounded_without_repeating_posts() {
    for (claim, at, attempt, status, expected) in [
        (true, Some("2026-10-12T01:59:00Z"), 1, "completed", " wait:"),
        (
            false,
            Some("2026-10-12T01:59:00Z"),
            1,
            "completed",
            " wait:",
        ),
        (
            false,
            Some("2026-10-12T01:00:00Z"),
            2,
            "in_progress",
            " wait:",
        ),
        (
            true,
            Some("2026-10-12T01:00:00Z"),
            1,
            "completed",
            " needs-human:",
        ),
        (true, None, 1, "completed", " needs-human:"),
        (
            false,
            Some("2026-10-12T01:00:00Z"),
            1,
            "completed",
            " needs-human:",
        ),
        (
            false,
            Some("2026-10-10T01:00:00Z"),
            2,
            "in_progress",
            " needs-human:",
        ),
    ] {
        let mut fake = failed_check_github();
        let body = if claim {
            format!(
                "<!-- {CLAIM}: {} -->",
                json!({"from": format!("check-rerun:{HEAD}")})
            )
        } else {
            marker_body(
                &json!({"checks_rerun": HEAD, "checks_runs": [77], "checks_at": at}),
                "Reserved.",
            )
        };
        fake.page(
            &format!("repos/{REPO}/issues/470/comments?per_page=100"),
            None,
            None,
            json!([{"id": 99, "user": {"login": BOT}, "created_at": at, "body": body}]),
        );
        let data = &mut fake
            .rest
            .get_mut(&format!("{API_ROOT}repos/{REPO}/actions/runs/77"))
            .unwrap()
            .3;
        data["run_attempt"] = attempt.into();
        data["status"] = status.into();
        let mut cfg = config();
        cfg.policy.reruns = true;
        let dispatcher = Fake::default();
        let outcome = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[REPO.to_owned()],
            applying(&dispatcher),
            now(),
        )
        .unwrap();
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        let step = outcome
            .steps
            .iter()
            .find(|step| step.number == 470)
            .unwrap();
        if expected == " wait:" {
            let since = timestamp(at);
            assert_eq!(
                step.waiting,
                if status == "in_progress" {
                    WaitReason::Run { since }
                } else {
                    WaitReason::Followed { since }
                }
            );
            assert_eq!(step.progress(), Progress::Waiting);
        } else {
            assert_eq!(step.progress(), Progress::Person);
        }
        assert!(
            outcome.lines.iter().any(|l| l.contains(expected)),
            "{:?}",
            outcome.lines
        );
        assert!(
            !fake
                .writes
                .borrow()
                .iter()
                .any(|(w, _)| w.ends_with("/rerun-failed-jobs"))
        );
        assert!(dispatcher.writes.borrow().is_empty());
    }
}

#[test]
fn queue_removal_stop_precedes_an_eligible_check_retry() {
    let mut fake = failed_check_github();
    fake.pulls.get_mut(&470).unwrap()["timelineItems"] = json!({"nodes": [{
        "id": "R1", "createdAt": "2026-10-12T01:30:00Z", "reason": "manually_removed",
        "beforeCommit": {"oid": HEAD}
    }]});
    let mut cfg = config();
    cfg.policy.reruns = true;
    cfg.policy.merge_queue = Some(3);
    let outcome = run(
        &fake,
        &fake,
        &cfg,
        State::default(),
        &[],
        &[REPO.to_owned()],
        None,
        now(),
    )
    .unwrap();
    assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
    assert!(
        outcome
            .lines
            .iter()
            .any(|l| l.contains("needs-human:") && l.contains("which the poll does not retry")),
        "{:?}",
        outcome.lines
    );
    assert!(!outcome.lines.iter().any(|l| l.starts_with("check rerun")));
    // A supervisor hold does not absorb a person's removal either; a
    // human stop keeps its own.
    let human = step("needs-human", "operator review requested");
    for (decision, reason) in [
        (
            step("needs-human", "stale").infrastructure(crate::stop::Cause::StaleReview),
            "stale; dequeued, which the poll does not retry",
        ),
        (
            Decision {
                fix_limit: true,
                ..step("needs-human", "empty")
                    .infrastructure(crate::stop::Cause::EmptyFix)
                    .empty_run()
            },
            "empty; dequeued, which the poll does not retry",
        ),
        (human, "operator review requested"),
    ] {
        let kept = (decision.empty_run, decision.fix_limit);
        let got = queue_step(
            decision,
            Removal::Stop("dequeued".into()),
            QueueState::default(),
            QUEUE_TRIES,
        );
        assert_eq!(
            (got.action, got.reason.as_str(), got.infrastructure),
            ("needs-human", reason, None)
        );
        assert_eq!(got.queue, Some(QueueState::default()));
        assert_eq!((got.empty_run, got.fix_limit), kept, "{reason}");
    }
}

#[test]
fn check_rerun_receipts_follow_the_check_across_runs_not_the_whole_head() {
    for (legacy, (name, workflow, event, check, expected)) in [
        (
            "fresh run of the same check",
            42,
            "pull_request",
            "ci",
            false,
        ),
        ("another check", 42, "pull_request", "test", true),
        (
            "comment delimiters",
            42,
            "pull_request",
            "ci} --> <!--",
            true,
        ),
        (
            "same name in another workflow",
            43,
            "pull_request",
            "ci",
            true,
        ),
        ("same name on another event", 42, "push", "ci", true),
    ]
    .into_iter()
    .flat_map(|case| [false, true].map(|legacy| (legacy, case)))
    {
        let mut fake = failed_check_github();
        let receipt = json!({
            "rounds": 0, "checks_rerun": HEAD, "checks_runs": [76],
            "checks_at": "2026-10-12T01:50:00Z",
            "checks_keys": [json!([42, "pull_request", "ci"]).to_string()]
        });
        fake.page(
                &format!("repos/{REPO}/issues/470/comments?per_page=100"),
                None, None,
                json!([
                    {"id": 4, "user": {"login": BOT}, "body": marker_body(&receipt, "Earlier retry.")},
                    {"id": 5, "user": {"login": BOT}, "body": marker_body(&json!({"rounds": 0}), "Reset.")}
                ]),
            );
        fake.page(
            &format!("repos/{REPO}/actions/runs/76"),
            None,
            None,
            json!({"repository": {"full_name": REPO}, "head_sha": HEAD,
                    "status": "completed", "conclusion": "success", "run_attempt": 2}),
        );
        let data = &mut fake
            .rest
            .get_mut(&format!("{API_ROOT}repos/{REPO}/actions/runs/77"))
            .unwrap()
            .3;
        data["workflow_id"] = workflow.into();
        data["event"] = event.into();
        fake.pulls.get_mut(&470).unwrap()["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]
            ["nodes"][0]["name"] = check.into();
        if !expected {
            // A spent check goes to a fix before reading later failed
            // checks, so an unreadable job there cannot fail the walk.
            let nodes = fake.pulls.get_mut(&470).unwrap()["commits"]["nodes"][0]["commit"]
                ["statusCheckRollup"]["contexts"]["nodes"]
                .as_array_mut()
                .unwrap();
            let mut unreadable = nodes[0].clone();
            unreadable["name"] = "zz-unreadable".into();
            unreadable["detailsUrl"] =
                format!("https://github.com/{REPO}/actions/runs/79/job/89").into();
            nodes.push(unreadable);
        }
        let mut cfg = config();
        cfg.policy.reruns = legacy;
        cfg.policy.check_reruns = !legacy;
        let dispatcher = Fake::default();
        let outcome = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[REPO.to_owned()],
            applying(&dispatcher),
            now(),
        )
        .unwrap();
        assert_eq!(outcome.errors, 0, "{name}: {:?}", outcome.lines);
        assert_eq!(
            outcome.lines.iter().any(|l| l.starts_with("check rerun")),
            expected,
            "{name}: {:?}",
            outcome.lines
        );
        assert_eq!(
            fake.writes
                .borrow()
                .iter()
                .filter(|(w, _)| w.ends_with("/rerun-failed-jobs"))
                .count(),
            usize::from(expected),
            "{name}"
        );
        if expected {
            let writes = fake.writes.borrow();
            let body = writes
                .iter()
                .find(|(w, _)| w.starts_with("PATCH") && w.ends_with("/comments/99"))
                .unwrap()
                .1["body"]
                .as_str()
                .unwrap();
            let state = parse_marker(MARKER, body).unwrap();
            assert_eq!(
                state["checks_keys"],
                json!([json!([workflow, event, check])
                    .to_string()
                    .replace('<', "\\u003c")
                    .replace('>', "\\u003e")])
            );
            assert_eq!(state["checks_runs"], json!([77]));
            assert_eq!(state["rounds"], 0);
            assert!(dispatcher.writes.borrow().is_empty());
            let body = body.to_owned();
            drop(writes);
            fake.page(
                    &format!("repos/{REPO}/issues/470/comments?per_page=100"), None, None,
                    json!([
                        {"id": 4, "user": {"login": BOT}, "body": marker_body(&receipt, "Earlier retry.")},
                        // A losing claim survives, but its reservation proves it
                        // was handled. It must not block the winning retry.
                        {"id": 98, "user": {"login": BOT}, "body": format!("<!-- {CLAIM}: {} -->", json!({"from": state["checks_from"]}))},
                        {"id": 99, "user": {"login": BOT}, "body": body}
                    ]),
                );
            fake.writes.borrow_mut().clear();
            for (attempt, expected) in [(1, " wait:"), (2, " fix:")] {
                fake.rest
                    .get_mut(&format!("{API_ROOT}repos/{REPO}/actions/runs/77"))
                    .unwrap()
                    .3["run_attempt"] = attempt.into();
                let replay = run(
                    &fake,
                    &fake,
                    &cfg,
                    State::default(),
                    &[],
                    &[REPO.to_owned()],
                    None,
                    now(),
                )
                .unwrap();
                assert_eq!(replay.errors, 0, "{name}: {:?}", replay.lines);
                assert!(
                    replay.lines.iter().any(|l| l.contains(expected)),
                    "{name}: {:?}",
                    replay.lines
                );
                assert!(fake.writes.borrow().is_empty());
            }
            // Even a fresh run ID cannot renew a check's chance. This
            // also exercises delimiter-bearing identities after read-back.
            let data = &mut fake
                .rest
                .get_mut(&format!("{API_ROOT}repos/{REPO}/actions/runs/77"))
                .unwrap()
                .3;
            data["conclusion"] = "success".into();
            let mut fresh = data.clone();
            fresh["conclusion"] = "failure".into();
            fresh["run_attempt"] = 1.into();
            fake.page(&format!("repos/{REPO}/actions/runs/78"), None, None, fresh);
            fake.rest
                .get_mut(&format!("{API_ROOT}repos/{REPO}/actions/jobs/88"))
                .unwrap()
                .3["run_id"] = 78.into();
            fake.pulls.get_mut(&470).unwrap()["commits"]["nodes"][0]["commit"]["statusCheckRollup"]
                ["contexts"]["nodes"][0]["detailsUrl"] =
                format!("https://github.com/{REPO}/actions/runs/78/job/88").into();
            let replay = run(
                &fake,
                &fake,
                &cfg,
                State::default(),
                &[],
                &[REPO.to_owned()],
                None,
                now(),
            )
            .unwrap();
            assert_eq!(replay.errors, 0, "{name}: {:?}", replay.lines);
            assert!(
                replay.lines.iter().any(|l| l.contains(" fix:")),
                "{name}: {:?}",
                replay.lines
            );
            assert!(fake.writes.borrow().is_empty());
        }
    }
}

#[test]
fn check_reruns_share_run_reads_and_posts_for_failed_matrix_jobs() {
    // A check retry must not replay a successful review or publication
    // when the failure is in a job other than the review agent's.
    for review in [false, true] {
        let mut fake = failed_check_github();
        let contexts = &mut fake.pulls.get_mut(&470).unwrap()["commits"]["nodes"][0]["commit"]["statusCheckRollup"]
            ["contexts"]["nodes"];
        let template = contexts[0].clone();
        *contexts = (0..50)
            .map(|i| {
                let mut check = template.clone();
                check["name"] = format!("matrix-{i}").into();
                check
            })
            .collect();
        if review {
            let url = format!("{API_ROOT}repos/{REPO}/actions/runs/77");
            let run = &mut fake.rest.get_mut(&url).unwrap().3;
            run["path"] = ".github/workflows/review.yml".into();
            run["event"] = "pull_request_target".into();
        }
        let mut cfg = config();
        cfg.policy.reruns = true;
        let dispatcher = Fake::default();
        let outcome = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[REPO.to_owned()],
            applying(&dispatcher),
            now(),
        )
        .unwrap();
        assert_eq!(outcome.errors, 0, "{:?}", outcome.lines);
        assert_eq!(
            fake.sent
                .borrow()
                .iter()
                .filter(|(url, _)| url.ends_with("/actions/runs/77"))
                .count(),
            1
        );
        let reruns: Vec<String> = written(&fake.writes)
            .into_iter()
            .filter(|w| w.contains("/actions/runs/"))
            .collect();
        assert_eq!(
            reruns,
            [format!(
                "POST repos/{REPO}/actions/runs/77/rerun-failed-jobs"
            )],
            "review {review}"
        );
        let writes = fake.writes.borrow();
        let body = writes
            .iter()
            .find(|(w, _)| w.starts_with("PATCH") && w.ends_with("/comments/99"))
            .unwrap()
            .1["body"]
            .as_str()
            .unwrap();
        assert_eq!(
            nodes(&parse_marker(MARKER, body).unwrap(), "/checks_keys").len(),
            50
        );
        assert!(dispatcher.writes.borrow().is_empty());
    }
}

#[test]
fn check_reruns_restart_registration_and_allow_one_pre_agent_recovery() {
    let name = "review / agent / agent";
    let run_path = format!("repos/{REPO}/actions/runs/77");
    let job_path = format!("repos/{REPO}/actions/jobs/88");
    let comments_path = format!("repos/{REPO}/issues/470/comments?per_page=100");
    let receipt = |id, state: &Value| json!({"id": id, "user": {"login": BOT}, "body": marker_body(state, "Retry.")});
    let first = json!({"checks_rerun": HEAD, "checks_runs": [77],
        "checks_keys": [json!([42, REVIEW_EVENT, name]).to_string()],
        "checks_at": "2026-10-12T01:55:00Z"});
    let mut recovery = first.clone();
    recovery["checks_recovery"] = json!([77]);
    for (case, attempt, agent, prior, expected) in [
        (
            "first failure after prose published",
            1,
            "failure",
            false,
            "rerun-failed-jobs",
        ),
        (
            "first failure at run read limit",
            1,
            "failure",
            false,
            "rerun-failed-jobs",
        ),
        (
            "first failure with incomplete jobs",
            1,
            "failure",
            false,
            "rerun-failed-jobs",
        ),
        (
            "first failure after result writer ran",
            1,
            "failure",
            false,
            "rerun-failed-jobs",
        ),
        (
            "first failure with unreadable history",
            1,
            "failure",
            false,
            "rerun-failed-jobs",
        ),
        ("recovery at run read limit", 2, "skipped", true, "fix"),
        (
            "recovery with unreadable history",
            2,
            "skipped",
            true,
            "fix",
        ),
        ("first failure", 1, "failure", false, "rerun"),
        ("paced restart", 1, "failure", false, "rerun"),
        ("paced recovery", 2, "skipped", true, "rerun"),
        ("split receipt", 1, "failure", false, "rerun"),
        ("before the agent", 2, "skipped", true, "rerun"),
        ("registration failed", 2, "skipped", true, "rerun"),
        ("agent reports not started", 2, "failure", true, "rerun"),
        ("after the agent started", 2, "failure", true, "fix"),
        ("spent before deleted job", 2, "failure", true, "fix"),
        ("prose already published", 2, "skipped", true, "fix"),
        ("prose published in attempt 1", 2, "skipped", true, "fix"),
        (
            "earlier dedicated review retry",
            2,
            "skipped",
            false,
            "rerun",
        ),
        ("third request not yet visible", 2, "skipped", true, "wait"),
        ("third attempt also fails early", 3, "skipped", true, "fix"),
        ("incomplete jobs read", 2, "skipped", true, "fix"),
        ("lookalike CI job", 1, "skipped", false, "rerun-failed-jobs"),
        ("held by write cap", 2, "skipped", true, "capped"),
        (
            "older run already retried",
            1,
            "failure",
            false,
            "rerun-failed-jobs",
        ),
    ] {
        let mut fake = failed_check_github();
        let check_name = if case == "registration failed" {
            "review / register"
        } else {
            name
        };
        fake.pulls.get_mut(&470).unwrap()["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]
            ["nodes"][0]["name"] = check_name.into();
        if case == "spent before deleted job" {
            let nodes = fake.pulls.get_mut(&470).unwrap()["commits"]["nodes"][0]["commit"]
                ["statusCheckRollup"]["contexts"]["nodes"]
                .as_array_mut()
                .unwrap();
            let mut deleted = nodes[0].clone();
            deleted["name"] = "zz-deleted".into();
            deleted["detailsUrl"] =
                format!("https://github.com/{REPO}/actions/runs/79/job/89").into();
            nodes.push(deleted);
            fake.missing
                .push(format!("{API_ROOT}repos/{REPO}/actions/jobs/89"));
        }
        let data = &mut fake
            .rest
            .get_mut(&format!("{API_ROOT}{run_path}"))
            .unwrap()
            .3;
        data["run_attempt"] = attempt.into();
        if case != "lookalike CI job" {
            data["path"] = ".github/workflows/review.yml".into();
            data["event"] = REVIEW_EVENT.into();
            let mut current = data.clone();
            current["id"] = 77.into();
            let mut history = vec![current.clone()];
            if case == "older run already retried" {
                current["id"] = 76.into();
                current["run_attempt"] = 2.into();
                history.push(current);
            } else if case.ends_with("at run read limit") {
                history.extend((1..REVIEW_RUN_READS).map(|offset| {
                    let mut older = current.clone();
                    older["id"] = (77 - offset).into();
                    older["run_attempt"] = 1.into();
                    older
                }));
            }
            let path = format!(
                "repos/{REPO}/actions/workflows/review.yml/runs?head_sha={HEAD}&event={REVIEW_EVENT}&per_page={REVIEW_RUN_READS}"
            );
            if case.ends_with("with unreadable history") {
                fake.failing.push(format!("{API_ROOT}{path}"));
            }
            fake.page(&path, None, None, json!({"workflow_runs": history}));
        }
        // The check can still link attempt 1 even after attempt 2 has failed.
        fake.page(
            &job_path,
            None,
            None,
            json!({"id": 88, "run_id": 77,
            "name": check_name, "conclusion": "failure", "run_attempt": 1}),
        );
        if prior {
            let mut comments = vec![receipt(4, &first)];
            if attempt == 3 || expected == "wait" {
                comments.push(receipt(5, &recovery));
            }
            fake.page(&comments_path, None, None, json!(comments));
        }
        let mut jobs = json!([
            {"name": "review / policy / policy", "conclusion": "success"},
            {"name": "review / register", "conclusion": "success"},
            {"name": name, "conclusion": "failure", "run_id": 77, "run_attempt": attempt,
             "steps": [{"name": "The caller's network step", "conclusion": "failure"},
                       {"name": crate::pass::starts::AGENT_STEP, "conclusion": agent}]}
        ]);
        if case == "agent reports not started" {
            jobs[2]["check_run_url"] = format!("{API_ROOT}repos/{REPO}/check-runs/123").into();
            fake.page(&format!("repos/{REPO}/check-runs/123/annotations?per_page=100"), None, None,
                json!([{"annotation_level": "failure", "message": "agentic-job run ended with exit state 4"}]));
        }
        if case == "registration failed" {
            jobs[1]["conclusion"] = "failure".into();
            jobs[2]["conclusion"] = "skipped".into();
            jobs[2]["steps"] = json!([]);
        }
        let publisher = json!({"name": "review / prose-apply / apply", "conclusion": "success"});
        if case == "prose already published" {
            jobs.as_array_mut().unwrap().push(publisher.clone());
        }
        let count = jobs.as_array().unwrap().len() + usize::from(case == "incomplete jobs read");
        fake.page(
            &format!(
                "{run_path}/attempts/2/jobs?per_page={}",
                drafts::MAX_REVIEW_JOBS
            ),
            None,
            None,
            json!({"total_count": count, "jobs": jobs}),
        );
        let earlier = match case {
            "prose published in attempt 1" | "first failure after prose published" => publisher,
            "first failure after result writer ran" => json!({
                "name": format!("review / wrapper / {}", drafts::RESULT_JOB), "conclusion": "success"
            }),
            _ => json!({"name": "review / prose-apply", "conclusion": "skipped"}),
        };
        let earlier_jobs = if attempt == 1 {
            vec![jobs[2].clone(), earlier]
        } else {
            vec![earlier]
        };
        let earlier_count =
            earlier_jobs.len() + usize::from(case == "first failure with incomplete jobs");
        fake.page(
            &format!(
                "{run_path}/attempts/1/jobs?per_page={}",
                drafts::MAX_REVIEW_JOBS
            ),
            None,
            None,
            json!({"total_count": earlier_count, "jobs": earlier_jobs}),
        );
        let mut cfg = config();
        cfg.policy.check_reruns = true;
        if case.starts_with("paced ") || case == "split receipt" {
            exercise_restart_pacing(fake, attempt, case == "split receipt");
            continue;
        }
        let dispatcher = Fake::default();
        let caps = caps::Caps::new(caps::Limits {
            dispatch: None,
            writes: (expected == "capped").then_some(0),
            status_changes: None,
        });
        let out = run_capped(
            &fake,
            &fake,
            &cfg,
            State::default(),
            (&[], &[REPO.to_owned()]),
            applying(&dispatcher),
            Some(&caps),
            now(),
        )
        .unwrap();
        assert_eq!(out.errors, 0, "{case}: {:?}", out.lines);
        if case == "spent before deleted job" {
            assert!(
                !fake
                    .sent
                    .borrow()
                    .iter()
                    .any(|(url, _)| url.ends_with("/actions/jobs/89"))
            );
        }
        let writes = written(&fake.writes);
        let posts: Vec<_> = writes
            .iter()
            .filter(|url| url.contains("/actions/runs/"))
            .collect();
        if expected.starts_with("rerun") {
            let url = format!("POST {run_path}/{expected}");
            assert_eq!(posts, [&url], "{case}: {:?}", out.lines);
            let writes = fake.writes.borrow();
            let body = writes
                .iter()
                .find(|(method, _)| method.starts_with("PATCH"))
                .unwrap()
                .1["body"]
                .as_str()
                .unwrap();
            let state = parse_marker(MARKER, body).unwrap();
            assert_eq!(
                state["checks_recovery"],
                if attempt == 2 {
                    json!([77])
                } else {
                    Value::Null
                }
            );
            drop(writes);
            if attempt == 2 {
                fake.page(
                    &comments_path,
                    None,
                    None,
                    json!([receipt(4, &first), receipt(99, &state)]),
                );
                fake.writes.borrow_mut().clear();
                let again = run(
                    &fake,
                    &fake,
                    &cfg,
                    State::default(),
                    &[],
                    &[REPO.to_owned()],
                    applying(&dispatcher),
                    now(),
                )
                .unwrap();
                assert_eq!(again.errors, 0, "{case}: {:?}", again.lines);
                assert!(
                    again
                        .lines
                        .iter()
                        .any(|line| line.contains(RERUN_UNFINISHED)),
                    "{case}: {:?}",
                    again.lines
                );
                assert!(fake.writes.borrow().is_empty(), "{case}");
            }
        } else {
            assert!(posts.is_empty(), "{case}: {writes:?}");
            if expected == "capped" {
                assert!(writes.is_empty(), "{case}: {writes:?}");
                assert!(
                    out.lines.iter().any(|line| line.starts_with(CHECK_RERUN)),
                    "{case}: {:?}",
                    out.lines
                );
            } else {
                assert!(
                    out.lines
                        .iter()
                        .any(|line| line.contains(&format!(" {expected}:"))),
                    "{case}: {:?}",
                    out.lines
                );
            }
        }
    }
}

fn exercise_restart_pacing(mut fake: Fake, attempt: u64, split: bool) {
    let actions = format!("repos/{REPO}/actions");
    let comments = format!("repos/{REPO}/issues/470/comments?per_page=100");
    let rollup = "/commits/nodes/0/commit/statusCheckRollup/contexts/nodes";
    let original = fake.pulls[&470].pointer(rollup).unwrap()[0].clone();
    let context = |name: &str, run: u64, job: u64| {
        let mut c = original.clone();
        c["name"] = name.into();
        c["detailsUrl"] = format!("https://github.com/{REPO}/actions/runs/{run}/job/{job}").into();
        c
    };
    let review_url = format!("{API_ROOT}{actions}/runs/77");
    let title = review_title(&fake.pulls[&470]);
    fake.rest.get_mut(&review_url).unwrap().3["display_title"] = format!("{title} (openai)").into();
    let pool = |used| {
        json!({"used_percent": used, "window_minutes": 10080,
        "resets_at": (now() + time::Duration::hours(84)).format(&Rfc3339).unwrap()})
    };
    let pace = |held| {
        let mut pace =
            pace::Pace::from_json(Some(&json!({"repository":"o/ops","issue":1,"bot":BOT})))
                .unwrap()
                .unwrap();
        pace.snapshot = Some(
            json!({"schema":"bot-usage/v1","updated_at":now().format(&Rfc3339).unwrap(),
            "pools":{"claude":pool(if held {90} else {5}), "openai":pool(if held {5} else {90})}}),
        );
        Some(pace)
    };
    let mut input: Value =
        serde_json::from_str(include_str!("../../../../../fixtures/pass/config.json")).unwrap();
    input["pr"] = json!({"fixPools":["claude"],"reviewWorkflow":"review.yml","checkReruns":true});
    let pass = crate::pass::Config::parse(&input.to_string()).unwrap();
    let mut cfg = pass.poll(None);
    cfg.policy.pace = pace(true);
    let dispatcher = Fake::default();
    let poll = |fake: &Fake, cfg: &Config, apply: bool, action: &str, posts: &[&str]| {
        fake.writes.borrow_mut().clear();
        let out = run(
            fake,
            fake,
            cfg,
            State::default(),
            &[],
            &[REPO.into()],
            apply.then(|| {
                let mut apply = applying(&dispatcher).unwrap();
                apply.pools = pass.pr.fix_pools.clone();
                apply
            }),
            now(),
        )
        .unwrap();
        assert_eq!(out.errors, 0, "{:?}", out.lines);
        let step = out.steps.iter().find(|s| s.number == 470).unwrap();
        assert_eq!(step.action, action, "{:?}", out.lines);
        if posts == ["78/rerun-failed-jobs"]
            && fake.pulls[&470]
                .pointer(rollup)
                .unwrap()
                .as_array()
                .unwrap()
                .contains(&original)
        {
            assert!(step.reason.contains("claude"), "{}", step.reason);
        }
        let writes = fake.writes.borrow();
        let prefix = format!("POST {API_ROOT}{actions}/runs/");
        assert_eq!(
            writes
                .iter()
                .filter_map(|(w, _)| w.strip_prefix(&prefix))
                .collect::<Vec<_>>(),
            posts
        );
        if !apply || action == "wait" {
            assert!(writes.is_empty());
        }
        if action == "wait" {
            assert_eq!(step.progress(), Progress::Waiting);
        }
        writes
            .iter()
            .filter(|(w, _)| w.starts_with("PATCH"))
            .find_map(|(_, v)| parse_marker(MARKER, v["body"].as_str()?))
    };
    for apply in [false, true] {
        poll(&fake, &cfg, apply, "wait", &[]);
    }
    cfg.policy.pace = pace(false);
    if !split {
        poll(&fake, &cfg, false, CHECK_RERUN, &[]);
        let receipt = poll(&fake, &cfg, true, CHECK_RERUN, &["77/rerun"]).unwrap();
        assert_eq!(receipt["checks_runs"], json!([77]));
        assert_eq!(
            receipt["checks_recovery"],
            if attempt == 2 {
                json!([77])
            } else {
                Value::Null
            }
        );
        if attempt == 1 {
            check_restart_accounting(fake, cfg);
        }
        return;
    }
    let matrix = context("matrix-a", 78, 89);
    let matrix_b = context("matrix-b", 78, 90);
    let fresh = context("fresh", 79, 91);
    let deleted = context("deleted", 80, 92);
    for (r, j) in [(78, 89), (78, 90), (79, 91)] {
        fake.page(
            &format!("{actions}/jobs/{j}"),
            None,
            None,
            json!({"run_id":r}),
        );
        fake.page(&format!("{actions}/runs/{r}"),None,None,json!({"repository":{"full_name":REPO},"head_sha":HEAD,"status":"completed","conclusion":"failure","run_attempt":1,"workflow_id":43,"event":"push","created_at":"2026-10-11T02:01:00Z"}));
    }
    let set = |fake: &mut Fake, checks: Vec<Value>| {
        *fake
            .pulls
            .get_mut(&470)
            .unwrap()
            .pointer_mut(rollup)
            .unwrap() = json!(checks)
    };
    set(&mut fake, vec![matrix.clone(), matrix_b.clone()]);
    let ci_only = poll(&fake, &cfg, true, CHECK_RERUN, &["78/rerun-failed-jobs"]).unwrap();
    set(&mut fake, vec![matrix.clone(), original.clone(), matrix_b]);
    let together = poll(
        &fake,
        &cfg,
        true,
        CHECK_RERUN,
        &["77/rerun", "78/rerun-failed-jobs"],
    )
    .unwrap();
    assert_eq!(together["checks_runs"], json!([77, 78]));
    assert_eq!(nodes(&together, "/checks_keys").len(), 3);
    cfg.policy.pace = pace(true);
    poll(&fake, &cfg, false, CHECK_RERUN, &[]);
    let split = poll(&fake, &cfg, true, CHECK_RERUN, &["78/rerun-failed-jobs"]).unwrap();
    assert_eq!(split["checks_runs"], json!([78]));
    assert_eq!(
        split["checks_keys"],
        json!([
            json!([43, "push", "matrix-a"]).to_string(),
            json!([43, "push", "matrix-b"]).to_string()
        ])
    );
    assert_eq!(
        split["checks_deferred"],
        json!({"run":77,"attempt":1,"jobs":[88]})
    );
    let record = |fake: &mut Fake, state: &Value| {
        fake.page(
            &comments,
            None,
            None,
            json!([{"id":5,"user":{"login":BOT},"body":marker_body(state,"Reserved.")} ]),
        )
    };
    record(&mut fake, &split);
    cfg.policy.pace = pace(false);
    poll(&fake, &cfg, true, "wait", &[]);
    let ci = format!("{API_ROOT}{actions}/runs/78");
    let mut stale = split.clone();
    stale["checks_at"] = "2026-10-12T01:00:00Z".into();
    record(&mut fake, &stale);
    poll(&fake, &cfg, false, "needs-human", &[]);
    record(&mut fake, &split);
    fake.rest.get_mut(&ci).unwrap().3["run_attempt"] = 2.into();
    fake.rest.get_mut(&ci).unwrap().3["status"] = "in_progress".into();
    poll(&fake, &cfg, true, "wait", &[]);
    fake.rest.get_mut(&ci).unwrap().3["status"] = "completed".into();
    fake.missing.push(format!("{API_ROOT}{actions}/jobs/92"));
    for spent in [true, false] {
        for reverse in [false, true] {
            let mut contexts = vec![
                if spent {
                    matrix.clone()
                } else {
                    context("matrix-c", 78, 89)
                },
                deleted.clone(),
                original.clone(),
                fresh.clone(),
            ];
            if reverse {
                contexts.reverse();
            }
            set(&mut fake, contexts);
            cfg.policy.pace = pace(true);
            if spent {
                poll(&fake, &cfg, true, "wait", &[]);
            } else {
                let carried =
                    poll(&fake, &cfg, true, CHECK_RERUN, &["79/rerun-failed-jobs"]).unwrap();
                assert_eq!(carried["checks_deferred"], split["checks_deferred"]);
            }
            cfg.policy.pace = pace(false);
            let posts: &[_] = if spent {
                &["77/rerun"]
            } else {
                &["77/rerun", "79/rerun-failed-jobs"]
            };
            let consumed = poll(&fake, &cfg, true, CHECK_RERUN, posts).unwrap();
            assert!(consumed["checks_deferred"].is_null());
        }
    }
    set(
        &mut fake,
        vec![matrix.clone(), original.clone(), fresh.clone()],
    );
    for mismatch in [
        json!({"run":78,"attempt":1,"jobs":[88]}),
        json!({"run":77,"attempt":2,"jobs":[88]}),
        json!({"run":77,"attempt":1,"jobs":[89]}),
        Value::Null,
    ] {
        let mut old = split.clone();
        old["checks_deferred"] = mismatch;
        record(&mut fake, &old);
        poll(&fake, &cfg, false, "fix", &[]);
        old["rounds"] = 5.into();
        record(&mut fake, &old);
        poll(&fake, &cfg, false, "needs-human", &[]);
    }
    let legacy = json!({"checks_rerun":HEAD,"rounds":0});
    let comment =
        |id, state| json!({"id":id,"user":{"login":BOT},"body":marker_body(state,"Reserved.")});
    // A newer CI-only receipt is not credit for a newly failed review, even
    // with an older split receipt for that review on the same head.
    for history in [
        json!([comment(6, &ci_only)]),
        json!([comment(6, &ci_only), comment(5, &split)]),
    ] {
        fake.page(&comments, None, None, history);
        for contexts in [
            vec![matrix.clone(), original.clone(), fresh.clone()],
            vec![fresh.clone(), original.clone(), matrix.clone()],
        ] {
            set(&mut fake, contexts);
            poll(&fake, &cfg, false, "fix", &[]);
        }
    }
    record(&mut fake, &legacy);
    poll(&fake, &cfg, false, "needs-human", &[]);
    fake.page(&comments,None,None,json!([{"id":4,"user":{"login":BOT},"body":marker_body(&legacy,"Legacy.")},{"id":5,"user":{"login":BOT},"body":marker_body(&split,"Reserved.")}]));
    poll(&fake, &cfg, false, "fix", &[]);
    record(&mut fake, &split);
    let created = fake.rest[&review_url].3["created_at"].clone();
    fake.rest.get_mut(&review_url).unwrap().3["created_at"] = "2026-10-10T01:00:00Z".into();
    poll(&fake, &cfg, false, "fix", &[]);
    fake.rest.get_mut(&review_url).unwrap().3["created_at"] = created;
    fake.missing.push(format!("{API_ROOT}{actions}/jobs/88"));
    poll(&fake, &cfg, false, "fix", &[]);
    fake.missing.pop();
    fake.rest.get_mut(&ci).unwrap().3["conclusion"] = "success".into();
    set(&mut fake, vec![original.clone()]);
    poll(&fake, &cfg, true, CHECK_RERUN, &["77/rerun"]);
}

fn check_restart_accounting(mut fake: Fake, cfg: Config) {
    // A second PR with its own failed review consults the same routing ledger.
    let actions = format!("repos/{REPO}/actions");
    let head = "f".repeat(40);
    let mut pull = fake.pulls[&470].clone();
    pull["number"] = 471.into();
    pull["headRefOid"] = head.clone().into();
    pull["commits"]["nodes"][0]["commit"]["oid"] = head.clone().into();
    pull["reviews"]["nodes"] = json!([review("APPROVED", user("cgwalters"), &head, "Approved")]);
    pull["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["nodes"][0]["detailsUrl"] =
        format!("https://github.com/{REPO}/actions/runs/78/job/89").into();
    fake.pulls.insert(471, pull);
    fake.page(
        &format!("repos/{REPO}/pulls?state=open&per_page=100"),
        None,
        None,
        json!([{"number":470,"user":{"login":BOT}},{"number":471,"user":{"login":BOT}}]),
    );
    fake.page(
        &format!("repos/{REPO}/issues/471/comments?per_page=100"),
        None,
        None,
        json!([]),
    );
    let mut run_data = fake.rest[&format!("{API_ROOT}{actions}/runs/77")].3.clone();
    run_data["head_sha"] = head.clone().into();
    run_data["id"] = 78.into();
    fake.page(&format!("{actions}/runs/78"), None, None, run_data.clone());
    fake.page(&format!("{actions}/workflows/review.yml/runs?head_sha={head}&event={REVIEW_EVENT}&per_page={REVIEW_RUN_READS}"),None,None,json!({"workflow_runs":[run_data]}));
    let mut job = fake.rest[&format!("{API_ROOT}{actions}/jobs/88")].3.clone();
    job["run_id"] = 78.into();
    job["id"] = 89.into();
    fake.page(&format!("{actions}/jobs/89"), None, None, job);
    let jobs = format!("attempts/1/jobs?per_page={}", drafts::MAX_REVIEW_JOBS);
    fake.page(
        &format!("{actions}/runs/78/{jobs}"),
        None,
        None,
        fake.rest[&format!("{API_ROOT}{actions}/runs/77/{jobs}")]
            .3
            .clone(),
    );
    for (apply, routing, refused, capped, second) in [
        (false, false, false, false, CHECK_RERUN),
        (true, false, false, false, CHECK_RERUN),
        (false, true, false, false, "wait"),
        (true, true, false, false, "wait"),
        (true, true, true, false, "wait"),
        (true, true, false, true, CHECK_RERUN),
    ] {
        fake.writes.borrow_mut().clear();
        fake.routed_starts = routing.then(RefCell::default);
        fake.refuse_after_receipt.set(capped);
        if refused {
            fake.answers.borrow_mut().insert(
                format!("{API_ROOT}{actions}/runs/77/rerun"),
                vec![(422, json!({}))],
            );
        }
        let dispatcher = Fake::default();
        let out = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[REPO.into()],
            apply.then(|| {
                let mut a = applying(&dispatcher).unwrap();
                a.pools = cfg.policy.rerun_fix_pools.clone();
                a
            }),
            now(),
        )
        .unwrap();
        assert_eq!(
            out.steps.iter().find(|s| s.number == 471).map(|s| s.action),
            Some(second),
            "{:?}",
            out.lines
        );
        if let Some(starts) = &fake.routed_starts {
            assert_eq!(starts.borrow().len(), 1, "{:?}", out.lines);
        }
        let posts = written(&fake.writes)
            .into_iter()
            .filter(|w| w.ends_with("/rerun"))
            .count();
        assert_eq!(
            posts,
            if apply {
                if routing { 1 } else { 2 }
            } else {
                0
            },
            "{:?}",
            out.lines
        );
        if capped {
            assert!(
                !written(&fake.writes)
                    .iter()
                    .any(|w| w.ends_with("/77/rerun"))
            );
        }
    }
}

#[test]
fn check_reruns_respect_scope_attempts_and_authenticated_head_receipts() {
    for (legacy, (name, enabled, change, author, receipt, expected)) in [
        ("off", false, json!({}), BOT, "older", false),
        ("eligible", true, json!({}), BOT, "older", true),
        (
            "no workflow identity",
            true,
            json!({"workflow_id": null}),
            BOT,
            "older",
            false,
        ),
        (
            "no event identity",
            true,
            json!({"event": null}),
            BOT,
            "older",
            false,
        ),
        (
            "wrong head",
            true,
            json!({"head_sha": "other"}),
            BOT,
            "older",
            false,
        ),
        (
            "wrong repository",
            true,
            json!({"repository": {"full_name": "other/repo"}}),
            BOT,
            "older",
            false,
        ),
        (
            "already attempted",
            true,
            json!({"run_attempt": 2}),
            BOT,
            "older",
            false,
        ),
        (
            "still running",
            true,
            json!({"status": "in_progress"}),
            BOT,
            "older",
            false,
        ),
        (
            "cancelled",
            true,
            json!({"conclusion": "cancelled"}),
            BOT,
            "older",
            false,
        ),
        (
            "old",
            true,
            json!({"created_at": "2026-10-10T01:00:00Z"}),
            BOT,
            "older",
            false,
        ),
        ("old marker still counts", true, json!({}), BOT, HEAD, false),
        (
            "the review workflow's run is retried too",
            true,
            json!({"path": ".github/workflows/review.yml", "event": "pull_request_target"}),
            BOT,
            "older",
            true,
        ),
        (
            "visitor marker ignored",
            true,
            json!({}),
            "visitor",
            HEAD,
            true,
        ),
    ]
    .into_iter()
    .flat_map(|case| [false, true].map(|legacy| (legacy, case.clone())))
    {
        let mut fake = failed_check_github();
        let url = format!("{API_ROOT}repos/{REPO}/actions/runs/77");
        for (key, value) in change.as_object().unwrap() {
            fake.rest.get_mut(&url).unwrap().3[key] = value.clone();
        }
        fake.page(&format!("repos/{REPO}/issues/470/comments?per_page=100"), None, None, json!([
                {"id": 4, "user": {"login": author}, "body": marker_body(&json!({"rounds": 0, "checks_rerun": receipt}), "Receipt.")},
                {"id": 5, "user": {"login": BOT}, "body": marker_body(&json!({"rounds": 0}), "Reset.")}
            ]));
        let mut cfg = config();
        cfg.policy.reruns = enabled && legacy;
        cfg.policy.check_reruns = enabled && !legacy;
        let outcome = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[REPO.to_owned()],
            None,
            now(),
        )
        .unwrap();
        assert_eq!(outcome.errors, 0, "{name}: {:?}", outcome.lines);
        assert_eq!(
            outcome.lines.iter().any(|l| l.starts_with("check rerun")),
            expected,
            "{name}: {:?}",
            outcome.lines
        );
        assert!(fake.writes.borrow().is_empty());
    }
}

/// A followed repository without the review workflow, whose runs answer
/// 404, has no review job's verdict: the pull request waits for the
/// operator's, which is said once and is no error (agent-board#1088).
/// Any other failure of that read still is one.
#[test]
fn a_repository_without_the_review_workflow_has_no_review_job() {
    let head = text(&fixture("pull-470"), "/headRefOid").to_owned();
    let runs = format!(
        "{API_ROOT}repos/{REPO}/actions/workflows/review.yml/runs?head_sha={head}&event=pull_request_target&per_page={REVIEW_RUN_READS}"
    );
    let wait = format!("{REPO}#470 {} wait: {NO_REVIEW}", short(&head));
    let said = format!(
        "{}: no review.yml workflow (404), so only the operator's review counts",
        REPO.to_ascii_lowercase()
    );
    for (name, missing, errors) in [("404", true, 0), ("500", false, 1)] {
        let mut fake = github();
        fake.pulls
            .insert(470, pull("pull-470", json!({"reviews": {"nodes": []}})));
        if missing {
            fake.missing.push(runs.clone());
        } else {
            fake.failing.push(runs.clone());
        }
        let mut cfg = config();
        cfg.policy.reruns = true;
        let outcome = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[REPO.to_owned()],
            None,
            now(),
        )
        .unwrap();
        assert_eq!(outcome.errors, errors, "{name}: {:?}", outcome.lines);
        let count = |line: &str| outcome.lines.iter().filter(|l| *l == line).count();
        assert_eq!(
            count(&said),
            usize::from(missing),
            "{name}: {:?}",
            outcome.lines
        );
        assert_eq!(
            count(&wait),
            usize::from(missing),
            "{name}: {:?}",
            outcome.lines
        );
        assert!(
            fake.sent.borrow().iter().any(|(url, _)| *url == runs),
            "{name}"
        );
    }
}

#[test]
fn failed_runs_are_re_run_once() {
    let head = text(&fixture("pull-470"), "/headRefOid").to_owned();
    let runs = format!(
        "repos/{REPO}/actions/workflows/review.yml/runs?head_sha={head}&event=pull_request_target&per_page={REVIEW_RUN_READS}"
    );
    let rerun = format!("POST repos/{REPO}/actions/runs/77/rerun");
    let labelled = vec![
        format!("POST repos/{REPO}/labels"),
        format!("POST repos/{REPO}/issues/470/labels"),
        format!("POST repos/{REPO}/issues/470/comments"),
    ];
    let ended = |conclusion: &str, done: &str| {
        format!(
            "review rerun {REPO}#470 {}: the review job's run https://github.com/{REPO}/actions/runs/77 ended ({conclusion}) with no review of the head, so all its jobs run once more -> {done}",
            short(&head)
        )
    };
    let refused = "not re-run: GitHub HTTP status 403: Unable to retry this workflow run";
    let wait = format!("{REPO}#470 {} wait: {NO_REVIEW}", short(&head));
    let again = format!(
        "{REPO}#470 {} needs-human: the review job's run https://github.com/{REPO}/actions/runs/77 ended (failure) again after a rerun, with no review of {}; re-run or review it -> labelled {LABEL}",
        short(&head),
        short(&head)
    );
    let again2 = again.clone();
    let stale = format!(
        "{REPO}#470 {} needs-human: the review job's run https://github.com/{REPO}/actions/runs/77 ended (failure) with no review of {}, too long ago to re-run; re-run or review it -> labelled {LABEL}",
        short(&head),
        short(&head)
    );
    let unread = format!(
        "{REPO}#470 {} needs-human: the review job's run https://github.com/{REPO}/actions/runs/77 ended (failure) with no review of {}, which has more runs than the {REVIEW_RUN_READS} read for an earlier rerun; re-run or review it -> labelled {LABEL}",
        short(&head),
        short(&head)
    );
    // The job's comment on the head, which cites run 77 and is no verdict.
    let cited = review("COMMENTED", job(), &head, "VERDICT: NONE")["body"]
        .as_str()
        .unwrap()
        .replace(&REVIEW_RUN.to_string(), "77");
    let commented = json!({"nodes": [{"state": "COMMENTED", "body": cited, "submittedAt": "2026-10-12T01:10:00Z",
            "author": job(), "commit": {"oid": head}}]});
    #[rustfmt::skip]
        // Name, `reruns`, the head's runs listed, newest first, each as its
        // fields changed (one object: one run; null: none), the pull
        // request's changed fields, then the line and the writes. A run
        // `refused` is refused its rerun.
        type Case<'a> = (&'a str, bool, Value, Value, String, Vec<String>);
    #[rustfmt::skip]
        let cases: Vec<Case> = vec![
            ("a failed review run is re-run", true, json!({}), json!({}), ended("failure", RE_RUN), vec![rerun.clone()]),
            ("a cancelled one too", true, json!({"conclusion": "cancelled"}), json!({}), ended("cancelled", RE_RUN), vec![rerun.clone()]),
            ("a refused rerun is said", true, json!({"refused": true}), json!({}), ended("failure", refused), vec![rerun.clone()]),
            ("a review rerun that never started its agent is recovered", true, json!({"run_attempt": 2, "agent_skipped": true}), json!({}), ended("failure", RE_RUN), vec![rerun.clone()]),
            ("one that failed again goes to a person", true, json!({"run_attempt": 2}), json!({}), again.clone(), labelled.clone()),
            // Once a head: a newer run after one re-run is not re-run.
            ("so does one after a run re-run at the head", true, json!([{}, {"id": 76, "run_attempt": 2}]), json!({}), again.clone(), labelled.clone()),
            // Whatever its age: only a new rerun is bounded by it.
            ("and one that failed again over a day ago", true, json!({"run_attempt": 2, "created_at": "2026-10-11T01:00:00Z", "updated_at": "2026-10-11T01:30:00Z"}),
                json!({}), again, labelled.clone()),
            // A full read may leave out an older run that was re-run.
            ("so does one of a head with more runs than read", true, Value::Array((0..REVIEW_RUN_READS).map(|n| json!({"id": 77 - n})).collect()),
                json!({}), unread, labelled.clone()),
            ("one that failed over a day ago is waited on", true, json!({"created_at": "2026-10-11T01:00:00Z", "updated_at": "2026-10-11T01:30:00Z"}), json!({}), wait.clone(), vec![]),
            // Re-run, it would run a workflow over a day old.
            ("so is one created over a day ago that failed just now", true, json!({"created_at": "2026-10-11T01:59:59Z"}), json!({}), wait.clone(), vec![]),
            ("one created just within a day is re-run", true, json!({"created_at": "2026-10-11T02:00:00Z"}), json!({}), ended("failure", RE_RUN), vec![rerun.clone()]),
            ("without reruns it waits", false, json!({}), json!({}), wait.clone(), vec![]),
            ("a green run is waited on", true, json!({"conclusion": "success"}), json!({}), wait.clone(), vec![]),
            ("so is one still running", true, json!({"status": "in_progress", "conclusion": null}), json!({}), wait.clone(), vec![]),
            ("no run is waited on", true, Value::Null, json!({}), wait.clone(), vec![]),
            ("another head's run is not re-run", true, json!({"head_sha": "f".repeat(40)}), json!({}), wait.clone(), vec![]),
            // Re-run, it would run the old base's workflow.
            ("a run from before the base changed is not", true, json!({}),
                json!({"baseChange": {"nodes": [{"createdAt": "2026-10-12T01:30:00Z"}]}}), wait.clone(), vec![]),
             ("a run that reviewed the head is not", true, json!({}), json!({"reviews": commented}),
                 format!("{wait} [head review not counted: no submitted verdict from the operator or configured review job]"), vec![]),
            // `unstall` (a pull request change here) re-runs it too, and
            // stops one too old to re-run rather than wait unseen (#666).
            ("unstall re-runs a failed review run", false, json!({}), json!({"unstall": true}), ended("failure", RE_RUN), vec![rerun.clone()]),
            ("unstall: one that failed again goes to a person", false, json!({"run_attempt": 2}), json!({"unstall": true}), again2, labelled.clone()),
            ("unstall: one that failed over a day ago goes to a person", false, json!({"created_at": "2026-10-11T01:00:00Z", "updated_at": "2026-10-11T01:30:00Z"}),
                json!({"unstall": true}), stale, labelled),
        ];
    for (name, reruns, run, change, line, writes) in cases {
        let mut fake = github();
        let mut change = change;
        let unstall = change.as_object_mut().unwrap().remove("unstall").is_some();
        if change.get("reviews").is_none() {
            change["reviews"] = json!({"nodes": []});
        }
        fake.pulls.insert(470, pull("pull-470", change));
        let base = json!({"id": 77, "path": ".github/workflows/review.yml", "event": "pull_request_target",
                "head_sha": head, "status": "completed", "conclusion": "failure", "run_attempt": 1,
                "created_at": "2026-10-12T01:00:00Z", "updated_at": "2026-10-12T01:30:00Z",
                "repository": {"full_name": REPO}});
        let changes = match run {
            Value::Null => vec![],
            Value::Array(runs) => runs,
            one => vec![one],
        };
        let mut listed = Vec::new();
        for mut fields in changes {
            if fields
                .as_object_mut()
                .unwrap()
                .remove("agent_skipped")
                .is_some()
            {
                fake.page(&format!("repos/{REPO}/actions/runs/77/attempts/2/jobs?per_page={}", drafts::MAX_REVIEW_JOBS), None, None,
                    json!({"total_count": 2, "jobs": [
                        {"name": "review / register", "conclusion": "success"},
                        {"name": "review / agent / agent", "conclusion": "failure", "run_id": 77,
                         "run_attempt": 2, "steps": [{"name": crate::pass::starts::AGENT_STEP, "conclusion": "skipped"}]}
                     ]}));
                fake.page(&format!("repos/{REPO}/actions/runs/77/attempts/1/jobs?per_page={}", drafts::MAX_REVIEW_JOBS), None, None,
                    json!({"total_count": 1, "jobs": [{"name": "review / prose-apply", "conclusion": "skipped"}]}));
            }
            if fields.as_object_mut().unwrap().remove("refused").is_some() {
                let message = json!({"message": "Unable to retry this workflow run"});
                fake.answers.borrow_mut().insert(
                    format!("{API_ROOT}repos/{REPO}/actions/runs/77/rerun"),
                    vec![(403, message)],
                );
            }
            let mut run = base.clone();
            for (key, value) in fields.as_object().unwrap() {
                run[key] = value.clone();
            }
            listed.push(run);
        }
        fake.page(&runs, None, None, json!({"workflow_runs": listed}));
        fake.answers.borrow_mut().insert(
            format!("{API_ROOT}repos/{REPO}/labels"),
            vec![(422, json!({}))],
        );
        let mut cfg = config();
        cfg.policy.reruns = reruns;
        cfg.policy.unstall = unstall;
        cfg.policy.check_reruns = true;
        let dispatcher = Fake::default();
        let follow = [REPO.to_owned()];
        let outcome = run_capped(
            &fake,
            &fake,
            &cfg,
            State::default(),
            (&[], &follow),
            applying(&dispatcher),
            None,
            now(),
        )
        .unwrap();
        assert_eq!(outcome.lines.last().unwrap(), &line, "{name}");
        assert_eq!(written(&fake.writes), writes, "{name}");
        assert!(dispatcher.writes.borrow().is_empty(), "{name}");
        let read = fake
            .sent
            .borrow()
            .iter()
            .any(|(url, _)| url.contains("review.yml/runs"));
        assert_eq!(read, reruns || unstall, "{name}");
    }
    // A fix round's run that failed on its first attempt, as the caller's
    // token started it: its failed jobs run once more, as a dispatch.
    let mut fake = github();
    let marker = json!({"rounds": 1, "sha": head, "run": 7});
    let comment =
        json!({"id": 1, "user": {"login": BOT}, "body": marker_body(&marker, "Fix round.")});
    fake.page(
        &format!("repos/{REPO}/issues/470/comments?per_page=100"),
        None,
        None,
        json!([comment]),
    );
    fake.pulls.insert(
        470,
        pull(
            "pull-470",
            json!({"contexts": {"review": {"state": "FAILURE"}}}),
        ),
    );
    fake.page(
        "repos/cgwalters-forge/tracker/actions/runs/7",
        None,
        None,
        json!({"status": "completed", "conclusion": "failure", "run_attempt": 1,
                "created_at": "2026-10-12T01:00:00Z", "updated_at": "2026-10-12T01:59:30Z"}),
    );
    let mut cfg = config();
    cfg.policy.reruns = true;
    let dispatcher = Fake::default();
    let follow = [REPO.to_owned()];
    let caps = caps::Caps::new(caps::Limits {
        dispatch: Some(1),
        writes: Some(0),
        status_changes: None,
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
    let got = outcome.lines.last().unwrap();
    assert!(got.starts_with(&format!("run rerun {REPO}#470 {}: fix round 1's run https://github.com/cgwalters-forge/tracker/actions/runs/7 ended (failure)", short(&head))), "{got}");
    assert!(got.ends_with(" -> re-run"), "{got}");
    assert_eq!(outcome.dispatched, 1);
    assert!(fake.writes.borrow().is_empty());
    assert_eq!(
        written(&dispatcher.writes),
        ["POST repos/cgwalters-forge/tracker/actions/runs/7/rerun-failed-jobs"]
    );
}

/// `reviewFailureReruns` (agent-board#1119), after tracker's review run
/// 44524923928, whose `policy / policy` job failed before it posted a
/// verdict: a head whose only failed checks are the review job's own run
/// re-runs that run once instead of taking a fix round. Branch CI that
/// failed too, and evidence that does not bind the check to the review
/// workflow's run of this head, keep the fix round.
#[test]
fn a_failed_review_run_alone_is_re_run_not_fixed() {
    const WORKFLOW: u64 = 383_169_988;
    const RUN: u64 = 46_688_030_191;
    let head = text(&fixture("pull-470"), "/headRefOid").to_owned();
    let runs = format!(
        "repos/{REPO}/actions/workflows/review.yml/runs?head_sha={head}&event=pull_request_target&per_page={REVIEW_RUN_READS}"
    );
    let rerun = format!("POST repos/{REPO}/actions/runs/{RUN}/rerun");
    let labelled = vec![
        format!("POST repos/{REPO}/labels"),
        format!("POST repos/{REPO}/issues/470/labels"),
        format!("POST repos/{REPO}/issues/470/comments"),
    ];
    let review_suite = |workflow: u64, event: &str, path: Option<String>| {
        json!({"app": {"databaseId": 15368},
                "workflowRun": {"event": event, "resourcePath": path, "workflow": {"databaseId": workflow}}})
    };
    let review_path = || Some(format!("/{REPO}/actions/runs/{RUN}"));
    let failed = |suite: Value| json!({"conclusion": "FAILURE", "checkSuite": suite});
    let review_failed =
        json!({"policy / policy": failed(review_suite(WORKFLOW, REVIEW_EVENT, review_path()))});
    let fix = "fix";
    let rerun_step = "review rerun";
    let short_head = short(&head);
    let again = format!(
        "{REPO}#470 {short_head} needs-human: the review job's run https://github.com/{REPO}/actions/runs/{RUN} ended (failure) again after a rerun"
    );
    let running = format!(
        "{REPO}#470 {short_head} wait: the review job's run https://github.com/{REPO}/actions/runs/{RUN}{REVIEWS_THE_HEAD}"
    );
    let stopped = format!(
        "{REPO}#470 {short_head} wait: the review job's run https://github.com/{REPO}/actions/runs/{RUN} for {short_head}{REVIEW_QUEUED_WITHOUT_JOBS}"
    );
    // Created a second before the run timeout at `now`.
    let never_started =
        json!({"status": "queued", "conclusion": null, "created_at": "2026-10-11T18:59:59Z"});
    // Name, whether enabled, the rollup's changed checks, the listed
    // run's changed fields (null: none listed), the pull request's other
    // changes, then the step (`fix`, `review rerun` or the start of its
    // line) and the writes of an apply that takes no fix round.
    type Case<'a> = (&'a str, bool, Value, Value, Value, String, Vec<String>);
    #[rustfmt::skip]
        let cases: Vec<Case> = vec![
            ("a review-only failure is re-run", true, review_failed.clone(), json!({}), json!({}), rerun_step.into(), vec![rerun.clone()]),
            ("a review-only failure on the next page is re-run", true, review_failed.clone(), json!({}), json!({"paged": true}), rerun_step.into(), vec![rerun.clone()]),
            ("off by default it takes a fix round", false, review_failed.clone(), json!({}), json!({}), fix.into(), vec![]),
            ("branch CI that failed too takes a fix round", true,
                json!({"policy / policy": failed(review_suite(WORKFLOW, REVIEW_EVENT, review_path())), "rust": failed(review_suite(7, "pull_request", None))}),
                json!({}), json!({}), fix.into(), vec![]),
            ("ordinary CI alone takes a fix round", true, json!({"rust": failed(review_suite(7, "pull_request", None))}), json!({}), json!({}), fix.into(), vec![]),
            ("another workflow's check of the same name is not the review's", true,
                json!({"policy / policy": failed(review_suite(7, REVIEW_EVENT, review_path()))}), json!({}), json!({}), fix.into(), vec![]),
            ("nor is the workflow's run on another event", true,
                json!({"policy / policy": failed(review_suite(WORKFLOW, "pull_request", review_path()))}), json!({}), json!({}), fix.into(), vec![]),
            ("matching run ID, workflow and event in another repository do not bind", true,
                json!({"policy / policy": failed(review_suite(WORKFLOW, REVIEW_EVENT,
                    Some(format!("/other/repo/actions/runs/{RUN}"))))}), json!({}), json!({}), fix.into(), vec![]),
            ("nor a check with no workflow run", true,
                json!({"policy / policy": failed(json!({"app": {"databaseId": 15368}}))}), json!({}), json!({}), fix.into(), vec![]),
            ("a check with no run ID cannot bind by workflow alone", true,
                json!({"policy / policy": failed(review_suite(WORKFLOW, REVIEW_EVENT, None))}), json!({}), json!({}), fix.into(), vec![]),
            ("an older listed review run does not bind the newest", true, review_failed.clone(),
                json!({"newer": {"status": "completed"}}), json!({}), fix.into(), vec![]),
            ("an older review failure does not wait on a different run", true, review_failed.clone(),
                json!({"newer": {"status": "in_progress", "conclusion": null}}), json!({}), fix.into(), vec![]),
            ("a superseded failure does not block rerunning the newest run", true,
                json!({"policy / policy": {"databaseId": 2, "conclusion": "FAILURE",
                    "checkSuite": review_suite(WORKFLOW, REVIEW_EVENT, Some(format!("/{REPO}/actions/runs/{}", RUN + 1)))}}),
                json!({"newer": {}}), json!({"older_check": true}), rerun_step.into(),
                vec![format!("POST repos/{REPO}/actions/runs/{}/rerun", RUN + 1)]),
            ("failures split between runs do not bind the newest", true,
                json!({"policy / policy": failed(review_suite(WORKFLOW, REVIEW_EVENT, review_path())),
                    "policy / activate": failed(review_suite(WORKFLOW, REVIEW_EVENT, Some(format!("/{REPO}/actions/runs/{}", RUN + 1))))}),
                json!({"newer": {}}), json!({}), fix.into(), vec![]),
            ("a listed run of another head binds nothing", true, review_failed.clone(),
                json!({"head_sha": "f".repeat(40)}), json!({}), fix.into(), vec![]),
            ("a listed run without its workflow binds nothing", true, review_failed.clone(),
                json!({"workflow_id": null}), json!({}), fix.into(), vec![]),
            ("no listed run binds nothing", true, review_failed.clone(), Value::Null, json!({}), fix.into(), vec![]),
            ("a green newest run keeps the fix round", true, review_failed.clone(), json!({"conclusion": "success"}), json!({}), fix.into(), vec![]),
            ("a newest run still going is waited on", true, review_failed.clone(),
                json!({"status": "in_progress", "conclusion": null}), json!({}), running.clone(), vec![]),
            // `expireQueuedReviews` is on in rows that name a run never
            // started: past the run timeout with no jobs, the wait is an
            // infrastructure stop, and branch CI still takes its round.
            ("a newest run never started is an infrastructure stop", true, review_failed.clone(),
                never_started.clone(), json!({}), stopped, vec![]),
            ("a run never started does not mask branch CI that failed too", true,
                json!({"policy / policy": failed(review_suite(WORKFLOW, REVIEW_EVENT, review_path())), "rust": failed(review_suite(7, "pull_request", None))}),
                never_started, json!({}), fix.into(), vec![]),
            ("a second failure goes to a person, not a fix round", true, review_failed.clone(),
                json!({"run_attempt": 2}), json!({}), again, labelled.clone()),
            ("a refused rerun is said, not a fix round", true, review_failed.clone(), json!({"refused": true}), json!({}),
                rerun_step.into(), vec![rerun.clone()]),
            ("an operator-approved head keeps its fix round", true, review_failed.clone(), json!({}),
                json!({"reviews": {"nodes": [review("APPROVED", user("cgwalters"), &head, "")]}}), fix.into(), vec![]),
            ("branch CI still pending keeps the fix round", true,
                json!({"policy / policy": failed(review_suite(WORKFLOW, REVIEW_EVENT, review_path())), "rust": {"status": "IN_PROGRESS", "conclusion": null}}),
                json!({}), json!({}), fix.into(), vec![]),
            // Its rounds used on an earlier head, it would stop: a rerun
            // spends none, and the stop comes after it fails again.
            ("a head out of fix rounds is re-run rather than stopped", true, review_failed.clone(), json!({}),
                json!({"rounds": FIX_ROUNDS}), rerun_step.into(), vec![rerun.clone()]),
            ("a head out of fix rounds is stopped off by default", false, review_failed.clone(), json!({}),
                json!({"rounds": FIX_ROUNDS}), format!("{REPO}#470 {short_head} needs-human: {FIX_ROUNDS} fix rounds used and {short_head} still fails"), labelled.clone()),
        ];
    for (name, enabled, contexts, run, change, line, writes) in cases {
        for apply in [false, true] {
            let mut fake = github();
            let mut change = change.clone();
            if let Some(rounds) = change.as_object_mut().unwrap().remove("rounds") {
                let marker = json!({"rounds": rounds, "sha": "e".repeat(40)});
                fake.page(
                        &format!("repos/{REPO}/issues/470/comments?per_page=100"),
                        None,
                        None,
                        json!([{"id": 1, "user": {"login": BOT}, "body": marker_body(&marker, "Fix round.")}]),
                    );
            }
            change["contexts"] = contexts.clone();
            if change.get("reviews").is_none() {
                change["reviews"] = json!({"nodes": []});
            }
            let paged = change.as_object_mut().unwrap().remove("paged").is_some();
            let older_check = change
                .as_object_mut()
                .unwrap()
                .remove("older_check")
                .is_some();
            let mut pull = pull("pull-470", change);
            if older_check {
                let checks = pull
                    .pointer_mut("/commits/nodes/0/commit/statusCheckRollup/contexts/nodes")
                    .and_then(Value::as_array_mut)
                    .unwrap();
                let mut older = checks
                    .iter()
                    .find(|c| c["name"] == "policy / policy")
                    .unwrap()
                    .clone();
                older["databaseId"] = 1.into();
                older["checkSuite"] = review_suite(WORKFLOW, REVIEW_EVENT, review_path());
                checks.push(older);
            }
            if paged {
                let contexts = pull
                    .pointer_mut("/commits/nodes/0/commit/statusCheckRollup/contexts")
                    .unwrap();
                let nodes = contexts["nodes"].as_array_mut().unwrap();
                for (id, check) in nodes.iter_mut().enumerate() {
                    check["id"] = format!("check-{id}").into();
                }
                let failure = nodes
                    .iter()
                    .position(|check| check["name"] == "policy / policy")
                    .unwrap();
                let total = nodes.len();
                fake.check_pages = vec![json!([nodes.remove(failure)])];
                contexts["totalCount"] = total.into();
                contexts["pageInfo"] = json!({"hasNextPage": true, "endCursor": "p1"});
            }
            fake.pulls.insert(470, pull);
            let mut listed = Vec::new();
            if let Value::Object(fields) = &run {
                let mut fields = fields.clone();
                let newer = fields.remove("newer");
                if fields.remove("refused").is_some() {
                    fake.answers.borrow_mut().insert(
                        format!("{API_ROOT}repos/{REPO}/actions/runs/{RUN}/rerun"),
                        vec![(403, json!({"message": "Unable to retry this workflow run"}))],
                    );
                }
                let mut listed_run = json!({"id": RUN, "path": ".github/workflows/review.yml",
                        "event": REVIEW_EVENT, "head_sha": head, "status": "completed",
                        "conclusion": "failure", "run_attempt": 1, "workflow_id": WORKFLOW,
                        "created_at": "2026-10-12T01:00:00Z", "updated_at": "2026-10-12T01:30:00Z",
                        "repository": {"full_name": REPO}});
                for (key, value) in fields {
                    listed_run[key] = value;
                }
                if let Some(Value::Object(fields)) = newer {
                    let mut newest = listed_run.clone();
                    newest["id"] = (RUN + 1).into();
                    newest["created_at"] = "2026-10-12T01:40:00Z".into();
                    newest["updated_at"] = "2026-10-12T01:50:00Z".into();
                    for (key, value) in fields {
                        newest[key] = value;
                    }
                    listed.push(newest);
                }
                listed.push(listed_run);
            }
            fake.page(&runs, None, None, json!({"workflow_runs": listed}));
            fake.page(
                &format!("repos/{REPO}/actions/runs/{RUN}/jobs?filter=all&per_page=1"),
                None,
                None,
                json!({"total_count": 0, "jobs": []}),
            );
            fake.answers.borrow_mut().insert(
                format!("{API_ROOT}repos/{REPO}/labels"),
                vec![(422, json!({}))],
            );
            let mut cfg = config();
            cfg.policy.review_failure_reruns = enabled;
            cfg.policy.expire_queued_reviews = enabled && name.contains("never started");
            let dispatcher = Fake::default();
            let follow = [REPO.to_owned()];
            let outcome = run_capped(
                &fake,
                &fake,
                &cfg,
                State::default(),
                (&[], &follow),
                if apply { applying(&dispatcher) } else { None },
                None,
                now(),
            )
            .unwrap();
            let got = outcome.lines.last().unwrap();
            let expected = match line.as_str() {
                "fix" => format!("{REPO}#470 {short_head} {line}:"),
                "review rerun" => format!("{line} {REPO}#470 {short_head}:"),
                _ => line.clone(),
            };
            assert!(got.starts_with(&expected), "{name} (apply {apply}): {got}");
            let run_path_reads = fake.run_path_reads.borrow();
            assert!(run_path_reads.len() > usize::from(paged), "{name}");
            assert!(run_path_reads.iter().all(|&path| path == enabled), "{name}");
            if apply && line != fix {
                assert_eq!(written(&fake.writes), writes, "{name}");
            }
            if apply && name.contains("refused") {
                assert!(
                    got.ends_with(
                        "-> not re-run: GitHub HTTP status 403: Unable to retry this workflow run"
                    ),
                    "{name}: {got}"
                );
            }
            if line == fix {
                assert!(
                    written(&fake.writes)
                        .iter()
                        .all(|write| !write.contains("/actions/runs/")),
                    "{name} (apply {apply})"
                );
            }
        }
    }
}

/// `baseFailures` (agent-board#1312), after cgwalters-forge/ostree#7,
/// whose one failed check failed on its base too: a head whose failed
/// checks all fail at the base's tip too waits for its base rather than
/// taking a fix round or a stop. A failure of its own, another workflow's
/// check of that name, a base not read whole, a conflict or a review
/// asking for changes keep the round.
#[test]
fn a_check_failing_on_base_too_takes_no_round_or_stop() {
    let head = text(&fixture("pull-470"), "/headRefOid").to_owned();
    let short_head = short(&head);
    let failed = json!({"status": "COMPLETED", "conclusion": "FAILURE"});
    let base_check = |name: &str, workflow: Option<u64>, conclusion: &str| {
        json!({"__typename": "CheckRun", "databaseId": 1, "name": name, "status": "COMPLETED",
                "conclusion": conclusion, "detailsUrl": format!("https://github.com/{REPO}/runs/1"),
                "checkSuite": {"app": {"databaseId": 15368},
                    "workflowRun": workflow.map(|w| json!({"workflow": {"databaseId": w}}))}})
    };
    // The base's `ref`: its tip's checks, and whether more are unread.
    let tip = |checks: Vec<Value>, more: bool| {
        json!({"target": {"oid": "b".repeat(40), "statusCheckRollup": {"contexts": {
                "nodes": checks, "pageInfo": {"hasNextPage": more}}}}})
    };
    let red = || tip(vec![base_check("rust", None, "FAILURE")], false);
    let waits = format!(
        "{REPO}#470 {short_head} wait: {}rust (https://github.com/{REPO}/runs/1)",
        base_failures::PRE_EXISTING
    );
    let fix = format!("{REPO}#470 {short_head} fix:");
    let stop = format!("{REPO}#470 {short_head} needs-human:");
    // Name, whether enabled, the head's failed checks, the base's `ref`
    // (null: deleted), the pull request's other changes, the start of the
    // step's line and whether the base was read.
    type Case<'a> = (&'a str, bool, Value, Value, Value, &'a String, bool);
    #[rustfmt::skip]
        let cases: Vec<Case> = vec![
            ("off by default it takes a fix round", false, json!({"rust": failed}), red(), json!({}), &fix, false),
            ("the same check failing on base waits", true, json!({"rust": failed}), red(), json!({}), &waits, true),
            ("a head out of fix rounds waits rather than stops", true, json!({"rust": failed}), red(),
                json!({"rounds": FIX_ROUNDS}), &waits, true),
            ("off by default a head out of fix rounds stops", false, json!({"rust": failed}), red(),
                json!({"rounds": FIX_ROUNDS}), &stop, false),
            ("passing on base takes a fix round", true, json!({"rust": failed}),
                tip(vec![base_check("rust", None, "SUCCESS")], false), json!({}), &fix, true),
            ("absent on base takes a fix round", true, json!({"rust": failed}), tip(vec![], false), json!({}), &fix, true),
            ("a deleted base branch takes a fix round", true, json!({"rust": failed}), Value::Null, json!({}), &fix, true),
            ("a base read in part takes a fix round", true, json!({"rust": failed}),
                tip(vec![base_check("rust", None, "FAILURE")], true), json!({}), &fix, true),
            ("another workflow's check on base takes a fix round", true, json!({"rust": failed}),
                tip(vec![base_check("rust", Some(7), "FAILURE")], false), json!({}), &fix, true),
            ("a failure of its own too takes a fix round", true, json!({"rust": failed, "docs": failed}), red(),
                json!({}), &fix, true),
            ("a check still pending reads no base", true,
                json!({"rust": failed, "docs": {"status": "IN_PROGRESS", "conclusion": null}}), red(), json!({}), &fix, false),
            ("a conflict takes a fix round", true, json!({"rust": failed}), red(),
                json!({"mergeable": "CONFLICTING"}), &fix, false),
            ("a review asking for changes takes a fix round", true, json!({"rust": failed}), red(),
                json!({"reviews": {"nodes": [review("CHANGES_REQUESTED", job(), &head, "VERDICT: CHANGES")]}}), &fix, false),
        ];
    for (name, enabled, contexts, base, change, line, read) in cases {
        for apply in [false, true] {
            let mut fake = github();
            let mut change = change.clone();
            if let Some(rounds) = change.as_object_mut().unwrap().remove("rounds") {
                let marker = json!({"rounds": rounds, "sha": "e".repeat(40)});
                fake.page(
                        &format!("repos/{REPO}/issues/470/comments?per_page=100"),
                        None,
                        None,
                        json!([{"id": 1, "user": {"login": BOT}, "body": marker_body(&marker, "Fix round.")}]),
                    );
            }
            change["contexts"] = contexts.clone();
            if change.get("reviews").is_none() {
                change["reviews"] = json!({"nodes": []});
            }
            fake.pulls.insert(470, pull("pull-470", change));
            fake.base_ref = (!base.is_null()).then(|| base.clone());
            fake.answers.borrow_mut().insert(
                format!("{API_ROOT}repos/{REPO}/labels"),
                vec![(422, json!({}))],
            );
            let mut cfg = config();
            cfg.policy.base_failures = enabled;
            let dispatcher = Fake::default();
            let follow = [REPO.to_owned()];
            let outcome = run_capped(
                &fake,
                &fake,
                &cfg,
                State::default(),
                (&[], &follow),
                if apply { applying(&dispatcher) } else { None },
                None,
                now(),
            )
            .unwrap();
            let got = outcome.lines.last().unwrap();
            assert!(
                got.starts_with(line.as_str()),
                "{name} (apply {apply}): {got}"
            );
            let reads = fake.base_check_reads.borrow();
            let expected = if read {
                vec![json!("refs/heads/main")]
            } else {
                vec![]
            };
            assert_eq!(*reads, expected, "{name} (apply {apply})");
            if apply && *line == waits {
                assert_eq!(written(&fake.writes), Vec::<String>::new(), "{name}");
                assert_eq!(written(&dispatcher.writes), Vec::<String>::new(), "{name}");
            }
        }
    }
    // With `checkReruns`, a failure the base shares is still re-run once
    // first: a flaky one may pass where the base's result is stale.
    for check_reruns in [true, false] {
        let mut fake = failed_check_github();
        let p = fake.pulls.get_mut(&470).unwrap();
        p["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["nodes"][0]["checkSuite"] =
            json!({"app": {"databaseId": 15368}});
        fake.base_ref = Some(tip(vec![base_check("ci", None, "FAILURE")], false));
        let mut cfg = config();
        cfg.policy.base_failures = true;
        cfg.policy.check_reruns = check_reruns;
        let follow = [REPO.to_owned()];
        let outcome = run_capped(
            &fake,
            &fake,
            &cfg,
            State::default(),
            (&[], &follow),
            None,
            None,
            now(),
        )
        .unwrap();
        let got = outcome.lines.last().unwrap();
        let expected = match check_reruns {
            true => format!(
                "{CHECK_RERUN} {REPO}#470 {}: failed jobs ci (run 77)",
                short(HEAD)
            ),
            false => format!(
                "{REPO}#470 {} wait: {}ci",
                short(HEAD),
                base_failures::PRE_EXISTING
            ),
        };
        assert!(got.starts_with(&expected), "{check_reruns}: {got}");
        assert_eq!(
            fake.base_check_reads.borrow().is_empty(),
            check_reruns,
            "{check_reruns}"
        );
    }
}

#[test]
fn the_pass_starts_a_review_of_a_head_with_no_run() {
    let head = text(&fixture("pull-470"), "/headRefOid").to_owned();
    let runs = format!(
        "repos/{REPO}/actions/workflows/review.yml/runs?event=workflow_dispatch&created=%3E%3D2026-10-11&per_page={REVIEW_DISPATCH_READS}"
    );
    let title = format!("review {REPO}#470 {head}");
    let start = |done: &str| {
        format!(
            "review {REPO}#470 {}: no run of the review job for the head, so it starts -> {done}",
            short(&head)
        )
    };
    let dispatch = format!("POST repos/{REPO}/actions/workflows/review.yml/dispatches");
    // Claimed, reserved over the claim, then sent.
    let started = vec![
        format!("POST repos/{REPO}/issues/470/comments"),
        format!("PATCH repos/{REPO}/issues/comments/99"),
        dispatch.clone(),
    ];
    let stopped = vec![
        format!("POST repos/{REPO}/labels"),
        format!("POST repos/{REPO}/issues/470/labels"),
        format!("POST repos/{REPO}/issues/470/comments"),
    ];
    let rerun = format!("POST repos/{REPO}/actions/runs/77/rerun");
    // The bot's comment on the pull request, from `at`.
    let reserved = |at: &str| {
        let state = json!({"rounds": 0, "review_head": head, "review_at": at});
        json!([{"id": 98, "user": {"login": BOT}, "created_at": at,
                "body": marker_body(&state, "Reserved.")}])
    };
    let claimed = |at: &str| {
        let claim = json!({"from": format!("review:{head}")});
        json!([{"id": 98, "user": {"login": BOT}, "created_at": at,
                "body": format!("<!-- {CLAIM}: {claim} -->\n{REVIEW_START}: claimed.")}])
    };
    let (recent, old) = ("2026-10-12T01:55:00Z", "2026-10-12T01:00:00Z");
    let person = |why: &str| {
        format!(
            "{REPO}#470 {} needs-human: {why} -> labelled {LABEL}",
            short(&head)
        )
    };
    let wait = |why: &str| format!("{REPO}#470 {} wait: {why}", short(&head));
    let held = "not started: every pool is held (claude until 2026-10-14T21:12Z, openai until 2026-10-13T14:40Z)";
    // A pool `passed` hours into a week, having used `used` percent of it.
    let pool = |used: f64, passed: i64| {
        let resets = now() + time::Duration::hours(7 * 24 - passed);
        json!({"used_percent": used, "window_minutes": 7 * 24 * 60,
                "resets_at": resets.format(&Rfc3339).unwrap()})
    };
    #[rustfmt::skip]
        // Name, `reruns`, the dispatched runs listed, newest first, each as
        // its fields changed (`unread`: more than a page), the pools' usage
        // (null: not paced), the bot's comments (null: the recorded ones),
        // then the line, the writes and the review runs counted in flight.
        type Case<'a> = (&'a str, bool, Value, Value, Value, String, Vec<String>, usize);
    #[rustfmt::skip]
        let cases: Vec<Case> = vec![
            ("a head with no run gets one", false, json!([]), Value::Null, Value::Null, start("started on claude"), started.clone(), 0),
            ("so does one whose run is of an older head, which still counts while it runs", false,
                json!([{"display_title": format!("review {REPO}#470 {}", "f".repeat(40)), "status": "in_progress"}]),
                Value::Null, Value::Null, start("started on claude"), started.clone(), 1),
            ("or of another pull request", false, json!([{"display_title": format!("review {REPO}#47 {head}")}]),
                Value::Null, Value::Null, start("started on claude"), started.clone(), 0),
            ("or from another branch", false, json!([{"head_branch": "other"}]), Value::Null, Value::Null, start("started on claude"), started.clone(), 0),
            ("a held pool sends it to the other", false, json!([]), json!({"claude": pool(90.0, 84), "openai": pool(10.0, 84)}),
                Value::Null, start("started on openai"), started.clone(), 0),
            ("every pool held, it waits", false, json!([]), json!({"claude": pool(90.0, 84), "openai": pool(26.0, 7)}),
                Value::Null, start(held), vec![], 0),
            ("a run still reviewing is waited on and counted", false, json!([{"status": "in_progress", "conclusion": null}]), Value::Null,
                Value::Null, wait(&format!("the review job's run https://github.com/{REPO}/actions/runs/77 reviews the head")), vec![], 1),
            ("a run that ended is not started again", false, json!([{"conclusion": "success"}]), Value::Null, Value::Null, wait(NO_REVIEW), vec![], 0),
            ("a failed one waits without reruns", false, json!([{}]), Value::Null, Value::Null, wait(NO_REVIEW), vec![], 0),
            ("and is re-run once with them", true, json!([{}]), Value::Null, Value::Null,
                format!("review rerun {REPO}#470 {}: the review job's run https://github.com/{REPO}/actions/runs/77 ended (failure) with no review of the head, so all its jobs run once more -> re-run", short(&head)),
                vec![rerun], 0),
            ("runs not all read start none", false, json!("unread"), Value::Null, Value::Null,
                wait(&format!("{NO_REVIEW}, and the review job has more runs since yesterday than the {REVIEW_DISPATCH_READS} read")), vec![], 0),
            ("a start reserved and not listed yet is waited on and counted, never sent again", false, json!([]), Value::Null,
                reserved(recent), wait(REVIEW_RESERVED), vec![], 1),
            ("and is a person's once it should be listed", false, json!([]), Value::Null, reserved(old),
                person(&format!("the review job was started for {} and no run of it for the head is listed; inspect its runs, or review it", short(&head))),
                stopped.clone(), 0),
            ("a claim never recorded is waited on too", false, json!([]), Value::Null, claimed(recent), wait(REVIEW_CLAIMED), vec![], 1),
            ("and then is a person's", false, json!([]), Value::Null, claimed(old),
                person(&format!("a review start for {} was claimed and never recorded; inspect the review job's runs before starting another", short(&head))),
                stopped.clone(), 0),
        ];
    for (name, reruns, listed, usage, comments, line, writes, reviewing) in cases {
        let mut fake = github();
        if !comments.is_null() {
            let url = format!("repos/{REPO}/issues/470/comments?per_page=100");
            fake.page(&url, None, None, comments);
        }
        fake.pulls
            .insert(470, pull("pull-470", json!({"reviews": {"nodes": []}})));
        let base = json!({"id": 77, "path": ".github/workflows/review.yml", "event": "workflow_dispatch",
                "head_sha": "a".repeat(40), "head_branch": "main", "display_title": format!("{title} (claude)"),
                "status": "completed", "conclusion": "failure", "run_attempt": 1,
                "created_at": "2026-10-12T01:00:00Z", "updated_at": "2026-10-12T01:30:00Z",
                "repository": {"full_name": REPO}});
        let listed: Vec<Value> = match &listed {
            Value::Array(changes) => changes
                .iter()
                .map(|fields| {
                    let mut run = base.clone();
                    for (key, value) in fields.as_object().unwrap() {
                        run[key] = value.clone();
                    }
                    run
                })
                .collect(),
            _ => vec![base.clone()],
        };
        fake.page(&runs, None, None, json!({"workflow_runs": listed}));
        if name.starts_with("runs not all read") {
            let url = format!("{API_ROOT}{runs}");
            fake.rest.get_mut(&url).unwrap().2 = Some(format!("{url}&page=2"));
        }
        let mut cfg = config();
        cfg.policy.reruns = reruns;
        cfg.policy.review_pools = vec!["claude".into(), "openai".into()];
        if !usage.is_null() {
            let updated = (now() - time::Duration::minutes(1))
                .format(&Rfc3339)
                .unwrap();
            let snapshot = json!({"schema": "bot-usage/v1", "updated_at": updated, "pools": usage});
            fake.page(
                    "repos/o/ops/issues/1/comments?per_page=100",
                    None,
                    None,
                    json!([{"user": {"login": BOT}, "body": format!("<!-- bot-usage v1 -->\n```json\n{snapshot}\n```\n")}]),
                );
            cfg.policy.pace = pace::Pace::from_json(Some(
                &json!({"repository": "o/ops", "issue": 1, "bot": BOT}),
            ))
            .unwrap();
        }
        let dispatcher = Fake::default();
        let follow = [REPO.to_owned()];
        let outcome = crate::pool_choice::with_index(0, || {
            run_capped(
                &fake,
                &fake,
                &cfg,
                State::default(),
                (&[], &follow),
                applying(&dispatcher),
                None,
                now(),
            )
        })
        .unwrap();
        assert_eq!(outcome.errors, 0, "{name}: {:?}", outcome.lines);
        assert!(outcome.lines.contains(&line), "{name}: {:?}", outcome.lines);
        assert_eq!(written(&fake.writes), writes, "{name}");
        assert!(dispatcher.writes.borrow().is_empty(), "{name}");
        assert_eq!(outcome.reviewing, reviewing, "{name}");
        if writes.iter().any(|w| w.ends_with("/rerun")) {
            // The dispatch recorded claude. Headroom on openai cannot move it.
            let mut pace =
                pace::Pace::from_json(Some(&json!({"repository":"o/ops","issue":1,"bot":BOT})))
                    .unwrap()
                    .unwrap();
            pace.snapshot = Some(
                json!({"schema":"bot-usage/v1","updated_at":now().format(&Rfc3339).unwrap(),
                "pools":{"claude":pool(90.0,84),"openai":pool(5.0,84)}}),
            );
            cfg.policy.pace = Some(pace);
            fake.writes.borrow_mut().clear();
            let held = run(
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
            assert_eq!(held.errors, 0, "{:?}", held.lines);
            assert!(fake.writes.borrow().is_empty());
        }
        let step = outcome
            .steps
            .iter()
            .find(|step| step.number == 470)
            .unwrap();
        let waiting = if line == wait(REVIEW_RESERVED) || line == wait(REVIEW_CLAIMED) {
            Some(WaitReason::Followed {
                since: timestamp(Some(recent)),
            })
        } else if line
            == wait(&format!(
                "the review job's run https://github.com/{REPO}/actions/runs/77 reviews the head"
            ))
        {
            Some(WaitReason::Run {
                since: timestamp(Some("2026-10-12T01:00:00Z")),
            })
        } else {
            None
        };
        if let Some(waiting) = waiting {
            assert_eq!(step.waiting, waiting, "{name}");
            assert_eq!(step.progress(), Progress::Waiting, "{name}");
        } else if step.action == "wait" {
            assert_eq!(step.progress(), Progress::Unreviewed, "{name}");
        }
        // A rerun is a dispatch too, as its run takes a slot.
        let started = writes.iter().any(|w| w.ends_with("/dispatches"));
        let rerun = writes.iter().any(|w| w.ends_with("/rerun"));
        assert_eq!(outcome.dispatched, usize::from(started || rerun), "{name}");
        if started {
            let pool = if line.ends_with("openai") {
                "openai"
            } else {
                "claude"
            };
            let writes = fake.writes.borrow();
            assert_eq!(
                writes[2].1,
                json!({"ref": "main", "inputs": {"pr": "470", "head": head, "pool": pool}}),
                "{name}"
            );
            // The claim names the head, and the reservation over it too.
            let claim = parse_marker(CLAIM, text(&writes[0].1, "/body")).unwrap();
            assert_eq!(claim["from"], format!("review:{head}"), "{name}");
            let reserved = parse_marker(MARKER, text(&writes[1].1, "/body")).unwrap();
            assert_eq!(reserved["review_head"], head, "{name}");
            assert_eq!(reserved["review_at"], "2026-10-12T02:00:00Z", "{name}");
        }
    }
    // A preview says the step and starts nothing; without reviewPools
    // the dispatched runs are not read at all, and with them they are,
    // to be counted, even where the job's verdict could not count.
    // (reviewPools set, a private repository, whether a review is due)
    for (pools, private, due) in [
        (true, false, true),
        (false, false, false),
        (true, true, false),
    ] {
        let mut fake = github();
        let mut change = json!({"reviews": {"nodes": []}});
        if private {
            change["baseRepository"] = json!({"nameWithOwner": REPO, "isPrivate": true,
                    "defaultBranchRef": {"name": "main"}});
        }
        fake.pulls.insert(470, pull("pull-470", change));
        fake.page(&runs, None, None, json!({"workflow_runs": []}));
        let mut cfg = config();
        if pools {
            cfg.policy.review_pools = vec!["claude".into()];
        }
        let outcome = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[REPO.to_owned()],
            None,
            now(),
        )
        .unwrap();
        let expected = if due {
            start("").trim_end_matches(" -> ").to_owned()
        } else {
            wait(NO_REVIEW)
        };
        assert_eq!(outcome.lines.last().unwrap(), &expected);
        assert!(fake.writes.borrow().is_empty());
        let read = fake
            .sent
            .borrow()
            .iter()
            .any(|(url, _)| url.contains("event=workflow_dispatch"));
        assert_eq!(read, pools);
    }
}

/// `expireQueuedReviews` (agent-board#1416): the review run a head waits on
/// that GitHub never started is reported as an infrastructure stop past the
/// run timeout, for a dispatched review and a `pull_request_target` one alike,
/// and only on a complete empty jobs read. The stop writes nothing, keeps the
/// run's slot and the review the head needs, and is decided again each pass.
#[test]
fn a_review_run_never_started_is_an_infrastructure_stop() {
    let head = text(&fixture("pull-470"), "/headRefOid").to_owned();
    let other = "f".repeat(40);
    let dispatched = format!(
        "repos/{REPO}/actions/workflows/review.yml/runs?event=workflow_dispatch&created=%3E%3D2026-10-11&per_page={REVIEW_DISPATCH_READS}"
    );
    let targeted = format!(
        "repos/{REPO}/actions/workflows/review.yml/runs?head_sha={head}&event=pull_request_target&per_page={REVIEW_RUN_READS}"
    );
    let jobs = format!("repos/{REPO}/actions/runs/77/jobs?filter=all&per_page=1");
    let empty = json!({"total_count": 0, "jobs": []});
    let cutoff = now() + time::Duration::seconds(FIX_RUN_TIMEOUT_SECONDS);
    let created = now().format(&Rfc3339).unwrap();
    let stop = format!(
        "{REPO}#470 {} wait: the review job's run https://github.com/{REPO}/actions/runs/77 for {}{REVIEW_QUEUED_WITHOUT_JOBS}",
        short(&head),
        short(&head)
    );
    let running = format!(
        "{REPO}#470 {} wait: the review job's run https://github.com/{REPO}/actions/runs/77{REVIEWS_THE_HEAD}",
        short(&head)
    );
    let unreviewed = format!("{REPO}#470 {} wait: {NO_REVIEW}", short(&head));
    // Name, whether enabled, the run's changed fields, the jobs page (null:
    // unreadable), the pull request's changes, seconds past the cutoff, then
    // the step for each mode (dispatched, pull_request_target) and whether
    // the jobs were read.
    type Case<'a> = (&'a str, bool, Value, Value, Value, i64, [&'a str; 2], bool);
    let queued = json!({});
    let no_review = json!({"reviews": {"nodes": []}});
    #[rustfmt::skip]
    let cases: Vec<Case> = vec![
        ("off by default", false, queued.clone(), empty.clone(), no_review.clone(), 1, [&running, &unreviewed], false),
        ("at the cutoff", true, queued.clone(), empty.clone(), no_review.clone(), 0, [&running, &unreviewed], false),
        ("past it", true, queued.clone(), empty.clone(), no_review.clone(), 1, [&stop, &stop], true),
        ("and on the next pass", true, queued.clone(), empty.clone(), no_review.clone(), 2, [&stop, &stop], true),
        ("then the run starts", true, json!({"status": "in_progress"}), empty.clone(), no_review.clone(), 3, [&running, &unreviewed], false),
        ("or an approving review arrives", true, queued.clone(), empty.clone(), json!({}), 3, ["merge", "merge"], false),
        ("unreadable jobs", true, queued.clone(), Value::Null, no_review.clone(), 1, [&running, &unreviewed], true),
        ("an incomplete count", true, queued.clone(), json!({"total_count": 1, "jobs": []}), no_review.clone(), 1, [&running, &unreviewed], true),
        ("active jobs", true, queued.clone(), json!({"total_count": 1, "jobs": [{"id": 9}]}), no_review.clone(), 1, [&running, &unreviewed], true),
        ("a late start", true, json!({"run_started_at": cutoff.format(&Rfc3339).unwrap()}), empty.clone(), no_review.clone(), 1, [&running, &unreviewed], false),
        ("another head's run", true, json!({"head_sha": other, "display_title": format!("review {REPO}#470 {other}")}), empty.clone(), no_review.clone(), 1, [REVIEW, &unreviewed], false),
        ("another workflow's run", true, json!({"path": ".github/workflows/other.yml"}), empty.clone(), no_review.clone(), 1, [REVIEW, &unreviewed], false),
        ("a run older than the base", true, queued.clone(), empty.clone(),
            json!({"reviews": {"nodes": []}, "baseChange": {"nodes": [{"createdAt": "2026-10-12T02:00:01Z"}]}}), 1, [&running, &unreviewed], false),
    ];
    // Dispatched with `reviewPools`; on `pull_request_target` with `reruns`
    // and with `unstall` alone.
    for (mode, runs) in [&dispatched, &targeted, &targeted].into_iter().enumerate() {
        let mut state = State::default();
        for (name, expire, changes, page, pull_changes, after, steps, read) in cases.clone() {
            let mut fake = github();
            fake.pulls.insert(470, pull("pull-470", pull_changes));
            let mut run = json!({"id": 77, "path": ".github/workflows/review.yml",
                "status": "queued", "conclusion": null, "run_attempt": 1, "run_started_at": null,
                "created_at": created, "updated_at": created, "repository": {"full_name": REPO}});
            match mode {
                0 => {
                    run["event"] = json!("workflow_dispatch");
                    run["head_branch"] = json!("main");
                    run["head_sha"] = json!("a".repeat(40));
                    run["display_title"] = json!(format!("review {REPO}#470 {head} (claude)"));
                }
                _ => {
                    run["event"] = json!(REVIEW_EVENT);
                    run["head_sha"] = json!(head);
                }
            }
            for (key, value) in changes.as_object().unwrap() {
                if mode > 0 && key == "display_title" {
                    continue;
                }
                run[key] = value.clone();
            }
            fake.page(runs, None, None, json!({"workflow_runs": [run]}));
            if page.is_null() {
                fake.failing.push(format!("{API_ROOT}{jobs}"));
            } else {
                fake.page(&jobs, Some("jobs"), None, page);
            }
            let mut cfg = config();
            cfg.policy.expire_queued_reviews = expire;
            match mode {
                0 => cfg.policy.review_pools = vec!["claude".into()],
                1 => cfg.policy.reruns = true,
                _ => cfg.policy.unstall = true,
            }
            let dispatcher = Fake::default();
            let follow = [REPO.to_owned()];
            let outcome = crate::pool_choice::with_index(0, || {
                run_capped(
                    &fake,
                    &fake,
                    &cfg,
                    state.clone(),
                    (&[], &follow),
                    applying(&dispatcher),
                    None,
                    cutoff + time::Duration::seconds(after),
                )
            })
            .unwrap();
            let case = format!("{name} (mode {mode})");
            assert_eq!(outcome.errors, 0, "{case}: {:?}", outcome.lines);
            let step = outcome.steps.iter().find(|s| s.number == 470).unwrap();
            let expected = steps[mode.min(1)];
            // The stop is on the operator's needs-you list, as an expired
            // fix's is ([`Outcome::waits`]).
            let needs_you = outcome
                .waits
                .iter()
                .any(|w| w.number == 470 && w.kind == "needs-human");
            assert_eq!(needs_you, expected == stop, "{case}");
            if expected.starts_with(REPO) {
                assert!(
                    outcome.lines.iter().any(|l| l == expected),
                    "{case}: {:?}",
                    outcome.lines
                );
                // A wait writes nothing, and a dispatched run keeps its slot.
                assert!(fake.writes.borrow().is_empty(), "{case}");
                assert!(dispatcher.writes.borrow().is_empty(), "{case}");
                assert_eq!(outcome.dispatched, 0, "{case}");
                assert_eq!(outcome.reviewing, usize::from(mode == 0), "{case}");
                let person = expected == stop;
                assert_eq!(step.progress() == Progress::Person, person, "{case}");
            } else {
                assert_eq!(step.action, expected, "{case}: {:?}", outcome.lines);
                assert!(!outcome.lines.contains(&stop), "{case}");
            }
            let reads = fake
                .sent
                .borrow()
                .iter()
                .filter(|(url, _)| url.ends_with(&jobs))
                .count();
            assert_eq!(reads, usize::from(read), "{case}");
            state = outcome.state;
        }
    }
}

#[test]
fn apply_takes_the_step_the_preview_prints() {
    let changes = json!({"contexts": {"review": {"state": "FAILURE"}}});
    let comment = format!("POST repos/{REPO}/issues/470/comments");
    let label = [
        format!("POST repos/{REPO}/labels"),
        format!("POST repos/{REPO}/issues/470/labels"),
    ];
    let patch = |id: u64| format!("PATCH repos/{REPO}/issues/comments/{id}");
    let none = Value::Null;
    // The caller's fix bounds, as tracker's fix.toml gives them.
    let bounds = |repos: &str| {
        format!(
            "repos = [\"{repos}\"]\n[outputs]\npush_to_pull_request_branch = {{ branches = [\"dispatch/**\", \"bot/**\"] }}\n"
        )
    };
    // The same under `[github.outputs]`, with agentic-job#3164's key.
    let own_author = |repos: &str, login: &str| {
        format!(
            "repos = [\"{repos}\"]\n[github.outputs.push_to_pull_request_branch]\nbranches = [\"dispatch/**\", \"bot/**\"]\nown_author = \"{login}\"\n"
        )
    };
    // With agentic-job#5300's acceptance of `accepted`'s own branches.
    let own_branches = |repos: &str, accepted: &str| {
        format!(
            "repos = [\"{repos}\"]\n[github.outputs]\nown-branch-repos = [\"{accepted}\"]\npush_to_pull_request_branch = {{ branches = [\"bot/**\"] }}\n"
        )
    };
    // A `headOwners` fork of the repository, in the owner's account.
    const FORK: &str = "cgwalters-forge/agentic-job-midstream";
    let contents = |head: &str| format!("{API_ROOT}repos/{head}/contents/{OWNER_BRANCHES}");
    let refused_owner = |head: &str| {
        format!(
            "skip: left to the operator: its head is a branch of {head}, not the bot's fork, and apply pushes there only once {head}'s default branch has {OWNER_BRANCHES} naming it"
        )
    };
    let (refused_base, refused_fork) = (refused_owner(REPO), refused_owner(FORK));
    let unread = format!(
        "skip: left to the operator: {REPO}'s {OWNER_BRANCHES} could not be read (unexpected GET {})",
        contents(REPO)
    );
    #[rustfmt::skip]
        // Name, change, marker, refused mutations, dispatch answers, line, the
        // bot's writes, and the dispatcher's.
        type Case<'a> = (&'a str, Value, Value, Vec<&'static str>, Vec<(u16, Value)>, &'a str, Vec<String>, usize);
    let cases: Vec<Case> = vec![
        (
            "an approved and green head is merged, pinned to that head",
            json!({}),
            none.clone(),
            vec![],
            vec![],
            "merge: review approved and checks green -> merged",
            vec!["mergePullRequest".into()],
            0,
        ),
        (
            "where the merge is refused it is an error, and nothing is left pending",
            json!({}),
            none.clone(),
            vec![MERGE],
            vec![],
            "error: GraphQL: refused",
            vec!["mergePullRequest".into()],
            0,
        ),
        (
            "a push after the read, by anyone, is not merged on that approval",
            json!({"pushed": "f00d"}),
            none.clone(),
            vec![],
            vec![],
            "error: GraphQL: head moved",
            vec!["mergePullRequest".into()],
            0,
        ),
        (
            "a draft with no checkpoint is labelled, never marked ready",
            json!({"isDraft": true, "contexts": {"review": null}}),
            none.clone(),
            vec![],
            vec![],
            "needs-human: a draft with no checkpoint; mark it ready if the work is complete -> labelled needs-human",
            vec![label[0].clone(), label[1].clone(), comment.clone()],
            0,
        ),
        (
            "a checkpoint draft starts a continuation run",
            json!({"isDraft": true, "body": checkpointed("budget"), "contexts": {"review": null}}),
            none.clone(),
            vec![],
            vec![(200, json!({"workflow_run_id": 1234}))],
            "continue: continuing (round 1): its checkpoint says budget -> https://github.com/cgwalters-forge/tracker/actions/runs/1234",
            vec![comment.clone(), patch(99), patch(99)],
            1,
        ),
        (
            "continuation rounds used up label it with the checkpoint's reason",
            json!({"isDraft": true, "body": checkpointed("cap")}),
            json!({"rounds": 0, "continued": 2, "sha": "older"}),
            vec![],
            vec![],
            "needs-human: 2 of 2 continuation rounds used and 488f45ebacd0 is still a draft (its checkpoint says cap) -> labelled needs-human",
            vec![label[0].clone(), label[1].clone(), comment.clone()],
            0,
        ),
        (
            "a change request starts a fix run with the caller's workflow",
            changes.clone(),
            none.clone(),
            vec![],
            vec![(200, json!({"workflow_run_id": 1234}))],
            "fix: review requested changes -> https://github.com/cgwalters-forge/tracker/actions/runs/1234",
            vec![comment.clone(), patch(99), patch(99)],
            1,
        ),
        (
            "a change request on a branch inside the fix bounds starts a fix run",
            json!({"contexts": {"review": {"state": "FAILURE"}}, "bounds": bounds(REPO)}),
            none.clone(),
            vec![],
            vec![(200, json!({"workflow_run_id": 1234}))],
            "fix: review requested changes -> https://github.com/cgwalters-forge/tracker/actions/runs/1234",
            vec![comment.clone(), patch(99), patch(99)],
            1,
        ),
        (
            "a change request on a branch outside the fix bounds starts nothing and writes nothing",
            json!({"contexts": {"review": {"state": "FAILURE"}}, "bounds": bounds(REPO), "headRefName": "ci-drop-grub-cc"}),
            none.clone(),
            vec![],
            vec![],
            r#"skip: left to the operator: head branch "ci-drop-grub-cc" is outside the fix bounds"#,
            vec![],
            0,
        ),
        (
            "a change request admitted by the second fix bounds file starts a fix run",
            json!({"contexts": {"review": {"state": "FAILURE"}}, "bounds": [bounds("bootc-dev/*"), bounds(REPO)]}),
            none.clone(),
            vec![],
            vec![(200, json!({"workflow_run_id": 1234}))],
            "fix: review requested changes -> https://github.com/cgwalters-forge/tracker/actions/runs/1234",
            vec![comment.clone(), patch(99), patch(99)],
            1,
        ),
        (
            "a repository from one fix bounds file with a branch from the other starts nothing",
            json!({"contexts": {"review": {"state": "FAILURE"}}, "headRefName": "dispatch/x",
                    "bounds": [bounds("bootc-dev/*"), format!("repos = [\"{REPO}\"]\n[outputs]\npush_to_pull_request_branch = {{ branches = [\"bot/**\"] }}\n")]}),
            none.clone(),
            vec![],
            vec![],
            r#"skip: left to the operator: head branch "dispatch/x" is outside the fix bounds"#,
            vec![],
            0,
        ),
        (
            "a continuation in a repository outside the fix bounds is not started",
            json!({"isDraft": true, "body": checkpointed("budget"), "contexts": {"review": null}, "bounds": bounds("bootc-dev/*")}),
            none.clone(),
            vec![],
            vec![],
            "skip: left to the operator: repository cgwalters-forge/agentic-job is outside the fix bounds",
            vec![],
            0,
        ),
        // agentic-job#3164's `own_author` admits the bot's own pull
        // request in a repository `repos` does not list, still only from
        // a branch the file admits.
        (
            "a change request on the bot's own pull request outside repos starts a fix run with own_author",
            json!({"contexts": {"review": {"state": "FAILURE"}}, "bounds": own_author("bootc-dev/*", BOT)}),
            none.clone(),
            vec![],
            vec![(200, json!({"workflow_run_id": 1234}))],
            "fix: review requested changes -> https://github.com/cgwalters-forge/tracker/actions/runs/1234",
            vec![comment.clone(), patch(99), patch(99)],
            1,
        ),
        (
            "own_author still applies the branch globs",
            json!({"contexts": {"review": {"state": "FAILURE"}}, "bounds": own_author("bootc-dev/*", BOT), "headRefName": "ci-drop-grub-cc"}),
            none.clone(),
            vec![],
            vec![],
            r#"skip: left to the operator: head branch "ci-drop-grub-cc" is outside the fix bounds"#,
            vec![],
            0,
        ),
        (
            "own_author naming someone else admits no repository outside repos",
            json!({"contexts": {"review": {"state": "FAILURE"}}, "bounds": own_author("bootc-dev/*", "someone")}),
            none.clone(),
            vec![],
            vec![],
            "skip: left to the operator: repository cgwalters-forge/agentic-job is outside the fix bounds",
            vec![],
            0,
        ),
        (
            "a merge is not held by the fix bounds",
            json!({"bounds": bounds("bootc-dev/*"), "headRefName": "ci-drop-grub-cc"}),
            none.clone(),
            vec![],
            vec![],
            "merge: review approved and checks green -> merged",
            vec!["mergePullRequest".into()],
            0,
        ),
        // agentic-job's apply pushes to a head other than the bot's fork
        // only where that repository names itself in OWNER_BRANCHES
        // (agent-board#598); `accepts` is that file, null for none, and
        // `own` a branch of a `headOwners` repository, the base unless named.
        (
            "a change request on the repository's own branch it does not accept starts nothing",
            json!({"contexts": {"review": {"state": "FAILURE"}}, "ownerBranches": true, "own": true, "accepts": null}),
            none.clone(),
            vec![],
            vec![],
            &refused_base,
            vec![],
            0,
        ),
        (
            "a change request on the repository's own branch it accepts starts a fix run",
            json!({"contexts": {"review": {"state": "FAILURE"}}, "ownerBranches": true, "own": true,
                    "accepts": "# fixes may push here\n  CGWalters-Forge/Agentic-Job  \n"}),
            none.clone(),
            vec![],
            vec![(200, json!({"workflow_run_id": 1234}))],
            "fix: review requested changes -> https://github.com/cgwalters-forge/tracker/actions/runs/1234",
            vec![comment.clone(), patch(99), patch(99)],
            1,
        ),
        (
            "a file a fork inherited, naming its parent, is not its acceptance",
            json!({"contexts": {"review": {"state": "FAILURE"}}, "ownerBranches": true, "own": true,
                    "accepts": "cgwalters/agentic-job\ncgwalters-forge/agentic-job-x\n"}),
            none.clone(),
            vec![],
            vec![],
            &refused_base,
            vec![],
            0,
        ),
        (
            "a file past apply's size bound is not read as acceptance",
            json!({"contexts": {"review": {"state": "FAILURE"}}, "ownerBranches": true, "own": true,
                    "accepts": {"size": OWNER_BRANCHES_MAX + 1, "text": REPO}}),
            none.clone(),
            vec![],
            vec![],
            &refused_base,
            vec![],
            0,
        ),
        (
            "a head in another's fork is read under that fork's name",
            json!({"contexts": {"review": {"state": "FAILURE"}}, "ownerBranches": true, "own": true,
                    "isCrossRepository": true, "headRepository": {"nameWithOwner": FORK}, "accepts": null}),
            none.clone(),
            vec![],
            vec![],
            &refused_fork,
            vec![],
            0,
        ),
        // The admitting bounds file's `own-branch-repos` accepts without
        // the file, which would otherwise be unread here (agent-board#1305).
        (
            "an owner the admitting bounds accept starts a fix run without the file",
            json!({"contexts": {"review": {"state": "FAILURE"}}, "ownerBranches": true, "own": true,
                    "headRefName": "bot/x", "bounds": own_branches(REPO, "CGWalters-Forge/*")}),
            none.clone(),
            vec![],
            vec![(200, json!({"workflow_run_id": 1234}))],
            "fix: review requested changes -> https://github.com/cgwalters-forge/tracker/actions/runs/1234",
            vec![comment.clone(), patch(99), patch(99)],
            1,
        ),
        (
            "another file's acceptance is not the admitting file's",
            json!({"contexts": {"review": {"state": "FAILURE"}}, "ownerBranches": true, "own": true,
                    "headRefName": "bot/x", "accepts": null,
                    "bounds": [bounds(REPO), own_branches("cgwalters-forge/other", REPO)]}),
            none.clone(),
            vec![],
            vec![],
            &refused_base,
            vec![],
            0,
        ),
        (
            "a repository the bounds accept is not its forks' acceptance",
            json!({"contexts": {"review": {"state": "FAILURE"}}, "ownerBranches": true, "own": true,
                    "headRefName": "bot/x", "bounds": own_branches(REPO, REPO),
                    "isCrossRepository": true, "headRepository": {"nameWithOwner": FORK}, "accepts": null}),
            none.clone(),
            vec![],
            vec![],
            &refused_fork,
            vec![],
            0,
        ),
        (
            "a head whose file cannot be read starts nothing, saying why",
            json!({"contexts": {"review": {"state": "FAILURE"}}, "ownerBranches": true, "own": true}),
            none.clone(),
            vec![],
            vec![],
            &unread,
            vec![],
            0,
        ),
        (
            "off by default, the repository's own branch is not read for",
            json!({"contexts": {"review": {"state": "FAILURE"}}, "own": true}),
            none.clone(),
            vec![],
            vec![(200, json!({"workflow_run_id": 1234}))],
            "fix: review requested changes -> https://github.com/cgwalters-forge/tracker/actions/runs/1234",
            vec![comment.clone(), patch(99), patch(99)],
            1,
        ),
        (
            "the bot's own fork is not read for",
            json!({"contexts": {"review": {"state": "FAILURE"}}, "ownerBranches": true}),
            none.clone(),
            vec![],
            vec![(200, json!({"workflow_run_id": 1234}))],
            "fix: review requested changes -> https://github.com/cgwalters-forge/tracker/actions/runs/1234",
            vec![comment.clone(), patch(99), patch(99)],
            1,
        ),
        (
            "an API without run details is asked again without them",
            changes.clone(),
            none.clone(),
            vec![],
            vec![(422, json!({})), (204, Value::Null)],
            "fix: review requested changes -> run started",
            vec![comment.clone(), patch(99)],
            2,
        ),
        (
            "a fix run that cannot be started goes to a human, its round spent",
            changes.clone(),
            none.clone(),
            vec![],
            vec![(500, json!({"message": "boom"}))],
            "error: POST repos/cgwalters-forge/tracker/actions/workflows/dispatch.yml/dispatches: GitHub HTTP status 500: boom",
            vec![
                comment.clone(),
                patch(99),
                label[0].clone(),
                label[1].clone(),
                comment.clone(),
            ],
            1,
        ),
        (
            "rounds used up label it and add a stopped marker",
            changes.clone(),
            json!({"rounds": FIX_ROUNDS, "sha": "older"}),
            vec![],
            vec![],
            "-> labelled needs-human",
            vec![label[0].clone(), label[1].clone(), comment.clone()],
            0,
        ),
        // The Actions bot is every workflow of the repository; only the review
        // workflow's run on `pull_request_target` speaks for the job.
        (
            "an approval by another workflow is not merged",
            json!({"run": {"path": ".github/workflows/triage.yml"}}),
            none.clone(),
            vec![],
            vec![],
            "wait: no approving review of the head yet [head review not counted: cited run does not match the configured workflow and head]",
            vec![],
            0,
        ),
        (
            "a change request by a branch's own copy of the workflow starts no fix",
            json!({"contexts": {"review": {"state": "FAILURE"}}, "run": {"event": "pull_request"}}),
            none.clone(),
            vec![],
            vec![],
            "wait: no approving review of the head yet [head review not counted: cited run does not match the configured workflow and head]",
            vec![],
            0,
        ),
        (
            "a pull request that waits is left as it is",
            json!({"contexts": {"review": null}}),
            none.clone(),
            vec![],
            vec![],
            "wait: no approving review of the head yet",
            vec![],
            0,
        ),
    ];
    for (name, mut change, marker, refused, dispatch, line, writes, dispatches) in cases {
        let mut fake = github();
        fake.pushed = change
            .as_object_mut()
            .and_then(|c| c.remove("pushed"))
            .map(|head| (470, head.as_str().unwrap().to_owned()));
        let bounds = change.as_object_mut().and_then(|c| c.remove("bounds"));
        let mut cfg = config();
        cfg.policy.owner_branches = change
            .as_object_mut()
            .and_then(|c| c.remove("ownerBranches"))
            .is_some();
        let own = change.as_object_mut().and_then(|c| c.remove("own"));
        if own.is_some() {
            cfg.policy.head_owners = vec!["cgwalters-forge".into()];
            let fields = change.as_object_mut().unwrap();
            fields.entry("isCrossRepository").or_insert(false.into());
            // The review job's verdict does not count off the bot's fork.
            fields.insert(
                "reviews".into(),
                json!({"nodes": [review("CHANGES_REQUESTED", user("cgwalters"), HEAD, "")]}),
            );
            fields.insert(
                "headRepositoryOwner".into(),
                json!({"login": "cgwalters-forge"}),
            );
        }
        let head = text(&change, "/headRepository/nameWithOwner");
        let url = contents(if head.is_empty() { REPO } else { head });
        match change.as_object_mut().and_then(|c| c.remove("accepts")) {
            None => {}
            Some(Value::Null) => fake.missing.push(url),
            Some(file) => {
                let text = file["text"].as_str().or(file.as_str()).unwrap();
                let size = file["size"].as_u64().unwrap_or(text.len() as u64);
                let body = json!({"type": "file", "encoding": "base64", "size": size,
                        "content": crate::supervise::tests::base64(text)});
                fake.rest.insert(url, (None, None, None, body));
            }
        }
        let review_run = format!("{API_ROOT}repos/{REPO}/actions/runs/{REVIEW_RUN}");
        for (field, value) in change
            .as_object_mut()
            .and_then(|c| c.remove("run"))
            .iter()
            .flat_map(|r| r.as_object().unwrap().clone())
        {
            fake.rest.get_mut(&review_run).unwrap().3[field] = value;
        }
        fake.pulls.insert(470, pull("pull-470", change));
        fake.refused = refused;
        // The label exists already.
        fake.answers.borrow_mut().insert(
            format!("{API_ROOT}repos/{REPO}/labels"),
            vec![(422, json!({}))],
        );
        if !marker.is_null() {
            let comments = format!("{API_ROOT}repos/{REPO}/issues/470/comments?per_page=100");
            fake.rest.get_mut(&comments).unwrap().3 = json!([
                {"id": 5, "user": {"login": BOT}, "body": marker_body(&marker, "Fix round 2 of 2.")}
            ]);
        }
        let dispatcher = Fake::default();
        dispatcher
            .answers
            .borrow_mut()
            .insert(DISPATCHES.into(), dispatch);
        // One file, or a list of them given as --fix-bounds repeats.
        let files = match bounds {
            Some(Value::Array(files)) => files,
            other => other.into_iter().collect(),
        };
        cfg.policy.fix_bounds = FixBoundsSet::new(
            files
                .iter()
                .map(|b| FixBounds::parse(b.as_str().unwrap()).unwrap())
                .collect(),
        );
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
        let got = outcome.lines.last().unwrap();
        assert!(got.ends_with(line), "{name}: {got}");
        if line.contains(AHEAD_IN_QUEUE) {
            assert_eq!(outcome.steps[0].waiting, WaitReason::Queue { blocker: 471 });
        }
        assert_eq!(written(&fake.writes), writes, "{name}");
        // Left to the operator, it is not the poll's in flight, but a
        // wait on the operator, with its reason.
        if let Some((_, why)) = got.split_once("skip: ") {
            assert_eq!(outcome.in_flight, 0, "{name}");
            let waits: Vec<(&str, &str)> = (outcome.waits.iter())
                .map(|w| (w.kind, w.reason.as_str()))
                .collect();
            assert!(why.starts_with(LEFT_TO_OPERATOR), "{name}");
            assert_eq!(waits, [("needs-human", why)], "{name}");
        }
        // Fix runs are started with the caller's token only.
        assert_eq!(dispatcher.writes.borrow().len(), dispatches, "{name}");
        assert!(
            written(&dispatcher.writes)
                .iter()
                .all(|w| *w == format!("POST {}", DISPATCHES.replace(API_ROOT, ""))),
            "{name}"
        );
        for (what, variables) in fake.writes.borrow().iter() {
            if what.contains("expectedHeadOid") {
                assert_eq!(variables["head"], HEAD, "{name}");
            }
        }
    }
}

/// With `pr.ownSpaceOnly`, a followed repository outside our own space,
/// as bootc-dev/bootc is (agent-board#675), gets no write: a step that
/// would write there is the operator's wait instead, and the pass does
/// not fail. Off, or in our own space, the stop labels as it did. On the
/// bot's own pull request its runs are its own to start anywhere
/// ([`AUTHORED_STEPS`]), written only on that pull request; a merge or a
/// stop there, and any step on someone else's, are still held.
///
/// `fixPlans` holds the same upstream ([`FIX_PLANS_UPSTREAM`]), with or
/// without `ownSpaceOnly`: the bot's own runs start on its own pull
/// request, and someone else's, or one with a midstream pull request
/// whose ledger fix plans charge, is skipped.
#[test]
fn own_space_only_writes_nothing_upstream() {
    const UPSTREAM: &str = "bootc-dev/bootc";
    const MIDSTREAM: &str = "cgwalters-forge/bootc";
    let failing = json!({"contexts": {"ci": {"conclusion": "FAILURE"}}});
    let promoted = json!({"contexts": {"review": {"state": "FAILURE"}},
            "headRepository": {"nameWithOwner": MIDSTREAM}});
    let changes = json!({"contexts": {"review": {"state": "FAILURE"}}});
    let used_up = json!({"rounds": FIX_ROUNDS, "sha": "older"});
    // The recorded pull request and its reads, moved to `repo`; GraphQL
    // reads go by number.
    let moved = |repo: &str, mut change: Value, marker: &Value, author: &str| {
        change["author"] = json!({"login": author});
        let at = |v: &Value| -> Value {
            serde_json::from_str(&v.to_string().replace(REPO, repo)).unwrap()
        };
        let mut fake = github();
        fake.pulls.insert(470, pull("pull-470", change));
        // Someone else's, a `mergeAuthors` one, is the only one listed.
        if author != BOT {
            let open = format!("{API_ROOT}repos/{REPO}/pulls?state=open&per_page=100");
            fake.rest.get_mut(&open).unwrap().3 =
                json!([{"number": 470, "user": {"login": author}}]);
        }
        if !marker.is_null() {
            let comments = format!("{API_ROOT}repos/{REPO}/issues/470/comments?per_page=100");
            fake.rest.get_mut(&comments).unwrap().3 = json!([
                {"id": 5, "user": {"login": BOT}, "body": marker_body(marker, "Fix round 2 of 2.")}
            ]);
        }
        fake.rest = std::mem::take(&mut fake.rest)
            .into_iter()
            .map(|(url, (etag, modified, next, body))| {
                let next = next.map(|n| n.replace(REPO, repo));
                (url.replace(REPO, repo), (etag, modified, next, at(&body)))
            })
            .collect();
        fake.pulls = (fake.pulls.iter()).map(|(n, p)| (*n, at(p))).collect();
        // The label exists already.
        fake.answers.borrow_mut().insert(
            format!("{API_ROOT}repos/{repo}/labels"),
            vec![(422, json!({}))],
        );
        fake
    };
    #[derive(Debug, PartialEq)]
    enum Expect {
        /// The stop labels and posts its marker.
        Stops,
        /// The round starts, written only on the pull request.
        Runs,
        /// The operator's wait; nothing written.
        Held,
        /// `fixPlans`' skip, after it: no step, no wait.
        Planned(&'static str),
    }
    use Expect::*;
    // `ownSpaceOnly`, `fixPlans`, or both.
    const OWN: (bool, bool) = (true, false);
    const PLANS: (bool, bool) = (false, true);
    const BOTH: (bool, bool) = (true, true);
    const NEITHER: (bool, bool) = (false, false);
    const OTHER: &str = "someone";
    let approved = json!({"reviews": {"nodes": [review("APPROVED", user("cgwalters"), HEAD, "")]}});
    // The skip's suffix naming that midstream pull request.
    const LEDGER: &str = " cgwalters-forge/bootc#12";
    let null = &Value::Null;
    // The step decided, the pull request's author, the repository
    // followed, `ownSpaceOnly` and `fixPlans`, and what the pass does.
    #[rustfmt::skip]
        let cases = [
            ("needs-human", &changes, &used_up, BOT, UPSTREAM, OWN, Held),
            ("fix", &changes, null, BOT, UPSTREAM, OWN, Runs),
            ("merge", &json!({}), null, BOT, UPSTREAM, OWN, Held),
            ("merge", &approved, null, OTHER, UPSTREAM, OWN, Held),
            ("needs-human", &changes, &used_up, BOT, UPSTREAM, NEITHER, Stops),
            ("needs-human", &changes, &used_up, BOT, REPO, OWN, Stops),
            ("fix", &changes, null, BOT, UPSTREAM, PLANS, Runs),
            ("fix", &failing, null, BOT, UPSTREAM, PLANS, Runs),
            ("fix", &changes, null, BOT, UPSTREAM, BOTH, Runs),
            ("fix", &failing, null, BOT, UPSTREAM, BOTH, Runs),
            ("merge", &json!({}), null, BOT, UPSTREAM, PLANS, Held),
            ("needs-human", &changes, &used_up, BOT, UPSTREAM, PLANS, Held),
            ("fix", &changes, null, OTHER, UPSTREAM, PLANS, Planned("")),
            ("merge", &approved, null, OTHER, UPSTREAM, BOTH, Planned("")),
            ("fix", &promoted, null, BOT, UPSTREAM, PLANS, Planned(LEDGER)),
            ("fix", &promoted, null, BOT, UPSTREAM, BOTH, Planned(LEDGER)),
            ("needs-human", &changes, &used_up, BOT, REPO, BOTH, Stops),
        ];
    for (action, change, marker, author, repo, (own_space_only, fix_plans), expect) in cases {
        let name = format!(
            "{action} by {author} in {repo}, ownSpaceOnly {own_space_only}, fixPlans {fix_plans}"
        );
        let mut fake = moved(repo, change.clone(), marker, author);
        if *change == promoted {
            fake.shared_head = Some(json!({"headRef": {"associatedPullRequests": {
                    "nodes": [{"number": 470, "repository": {"nameWithOwner": UPSTREAM}},
                        {"number": 12, "repository": {"nameWithOwner": MIDSTREAM}}],
                    "pageInfo": {"hasNextPage": false}}}}));
        }
        let mut cfg = config();
        cfg.policy.own_space_only = own_space_only;
        cfg.policy.fix_plans = fix_plans;
        if author == OTHER {
            cfg.policy.merge_authors = vec![OTHER.into()];
        }
        let dispatcher = Fake::default();
        let outcome = run(
            &fake,
            &fake,
            &cfg,
            State::default(),
            &[],
            &[repo.into()],
            applying(&dispatcher),
            now(),
        )
        .unwrap();
        let got = outcome.lines.last().unwrap();
        assert_eq!(outcome.errors, 0, "{name}: {:?}", outcome.lines);
        assert_eq!(
            dispatcher.writes.borrow().is_empty(),
            expect != Runs,
            "{name}: {got}"
        );
        if let Planned(after) = expect {
            let line = format!("{repo}#470 skip: {FIX_PLANS_UPSTREAM}{after}");
            assert_eq!(*got, line, "{name}");
            assert!(fake.writes.borrow().is_empty(), "{name}: {got}");
            assert!(outcome.waits.is_empty(), "{name}: {:?}", outcome.waits);
            continue;
        }
        if expect == Runs {
            assert!(got.contains(&format!("{action}: ")), "{name}: {got}");
            assert!(!got.contains(NOT_OURS), "{name}: {got}");
            assert!(!got.contains("fixPlans"), "{name}: {got}");
            let writes = written(&fake.writes);
            assert!(!writes.is_empty(), "{name}: {got}");
            for write in writes {
                assert!(
                    write.starts_with(&format!("POST repos/{repo}/issues/470/comments"))
                        || write.starts_with(&format!("PATCH repos/{repo}/issues/comments/")),
                    "{name}: {write}"
                );
            }
            assert!(outcome.waits.is_empty(), "{name}: {:?}", outcome.waits);
            continue;
        }
        if expect == Stops {
            let writes = [
                format!("POST repos/{repo}/labels"),
                format!("POST repos/{repo}/issues/470/labels"),
                format!("POST repos/{repo}/issues/470/comments"),
            ];
            assert!(got.ends_with("-> labelled needs-human"), "{name}: {got}");
            assert_eq!(written(&fake.writes), writes, "{name}");
            continue;
        }
        let held = cfg.held_in(repo).unwrap();
        let why = format!("{LEFT_TO_OPERATOR}{repo} {held} ({action}: ");
        assert!(got.contains(&format!("skip: {why}")), "{name}: {got}");
        assert!(fake.writes.borrow().is_empty(), "{name}: {got}");
        let waits: Vec<_> = (outcome.waits.iter())
            .map(|w| (w.kind, w.reason.starts_with(&why)))
            .collect();
        assert_eq!(waits, [("needs-human", true)], "{name}");
    }
}

#[test]
fn own_space_table() {
    // dispatch_repo is cgwalters-forge/tracker and the bot cgwalters-bot.
    for (repo, ours) in [
        ("cgwalters-forge/agent-board", true),
        ("CGWalters-Forge/agent-board", true),
        ("cgwalters-bot/bootc", true),
        ("bootc-dev/bootc", false),
        ("composefs/composefs-rs", false),
        ("cgwalters-forge-x/agent-board", false),
    ] {
        let mut cfg = config();
        assert!(cfg.writes_in(repo), "{repo}: off writes everywhere");
        // One the pass's `authored` sweep added, in another case, is
        // written in only in our own space even without the option.
        cfg.policy.bot_only = vec![repo.to_ascii_uppercase()];
        assert_eq!(cfg.writes_in(repo), ours, "{repo} swept");
        cfg.policy.bot_only.clear();
        cfg.policy.own_space_only = true;
        assert_eq!(cfg.writes_in(repo), ours, "{repo}");
    }
}
