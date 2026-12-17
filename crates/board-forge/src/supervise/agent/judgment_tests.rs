use super::*;
use crate::Footer;

fn configured() -> Settings {
    configured_with(None)
}

/// With `generatedBy`, the attribution another deployment signs with.
fn configured_with(generated_by: Option<&str>) -> Settings {
    let mut board = board();
    if let Some(footer) = generated_by {
        board["generatedBy"] = json!(footer);
    }
    let mut cfg = supervisor();
    cfg["agent"]["dailyCaps"] = json!({"comment": 2, "create_issue": 1, "close": 1,
        "remove_needs_human": 1, "replace_state": 1, "status_update": 1, "file_bug": 1,
        "clear_needs_human": 1, "plan_epic": 1});
    cfg["agent"]["tracker"] = json!("example/control");
    cfg["agent"]["state"] = json!({"repository": "example/control", "issue": 8});
    cfg["agent"]["project"] = json!("PVT_project");
    cfg["agent"]["kinds"] = json!(["triage", "research", "implement"]);
    Settings::from_json(&board, &cfg, None).unwrap()
}

fn action(name: &str, fields: Value) -> Value {
    let mut v = json!({"type": "supervisor_action", "action": name});
    for (k, value) in fields.as_object().unwrap() {
        v[k] = value.clone();
    }
    v
}

#[test]
fn resolved_profile_commit_is_published_in_state_and_run_log() {
    let mut s = configured();
    s.agent.as_mut().unwrap().profile = Some(crate::supervise::profile::Profile {
        repository: "example/home".into(),
        reference: "main".into(),
    });
    let p = policy(&s);
    let commit = "a".repeat(40);
    let mut run = ctx(RESULT_URL);
    run.profile_commit = Some(commit.clone());
    let mut fake = Fake::new("");
    evidence(&mut fake);
    let provenance = format!("Supervisor profile: example/home at {commit}");
    let text = lines(&[action("replace_state", json!({"body": "Memory"}))]);
    let mut requests = judgment::parse_batch(&text, &p).unwrap();
    requests[0].preflight(&fake, &p, run.now).unwrap();
    requests[0].apply(&fake, &p, &run).unwrap();
    assert_eq!(
        fake.writes()[0].2["body"],
        format!("Memory\n\n{provenance}")
    );
    assert!(log_body(&p, &run, &[]).contains(&provenance));

    // Provenance does not allow a state body to exceed its existing bound.
    let mut requests = judgment::parse_batch(&text, &p).unwrap();
    if let judgment::Checked::Write(judgment::Write::ReplaceState { body, .. }) = &mut requests[0] {
        *body = "x".repeat(60_000);
    } else {
        panic!("expected replace_state");
    }
    requests[0].preflight(&fake, &p, run.now).unwrap();
    assert!(requests[0].apply(&fake, &p, &run).is_err());
    assert_eq!(fake.writes().len(), 1);
}

fn actions() -> Vec<Value> {
    actions_signed(&Footer::default())
}

fn actions_signed(footer: &Footer) -> Vec<Value> {
    vec![
        action(
            "comment",
            json!({"repository": "example/project", "item": 3, "body": "Investigated; see the report."}),
        ),
        action(
            "create_issue",
            json!({"title": "A decision is needed", "body": "Please decide."}),
        ),
        action(
            "close",
            json!({"repository": "example/project", "item": 3,
            "triage_run": "https://github.com/example/control/actions/runs/22", "triage_comment": 23}),
        ),
        action(
            "remove_needs_human",
            json!({"repository": "example/project", "item": 4}),
        ),
        action(
            "replace_state",
            json!({"body": "Any memory, including <!-- markers --> and ``` fences."}),
        ),
        action(
            "status_update",
            json!({"status": "on-track", "summary": format!("Work is progressing.\n\n{footer}"),
                "notes": {"example/project#3": "Triage is next."}}),
        ),
        // Already signed: the executor signs it once.
        action(
            "file_bug",
            json!({"title": "Runs time out", "body": format!("Three runs timed out.\n\n{footer}")}),
        ),
        action(
            "clear_needs_human",
            json!({"repository": "example/project", "item": 6, "evidence": "operator_comment", "comment": 31}),
        ),
        action(
            "plan_epic",
            json!({"epic": 10, "reason": "no-runnable-work"}),
        ),
    ]
}

fn evidence(fake: &mut Fake) {
    fake.objects.insert(
        "/repos/example/control/issues/10".into(),
        json!({"state": "open", "labels": [{"name": "epic"}]}),
    );
    fake.objects.insert(
        "/repos/example/control/issues/10/timeline?per_page=100&page=1".into(),
        json!([{"event": "labeled", "label": {"name": "epic"}, "actor": {"login": "owner"}}]),
    );
    fake.objects.insert(
        "/repos/example/control/issues/10/comments?per_page=100&page=1".into(),
        json!([]),
    );
    fake.objects.insert(
        "/repos/example/control/issues/8".into(),
        json!({"state": "open", "labels": []}),
    );
    fake.objects.insert("/repos/example/control/actions/runs/22".into(), json!({
        "status": "completed", "conclusion": "success", "path": ".github/workflows/dispatch.yml",
        "display_title": "triage example/project#3 (small)", "created_at": "2026-10-16T10:00:00Z", "updated_at": "2026-10-16T11:00:00Z"}));
    fake.objects.insert("/repos/example/project/issues/comments/23".into(), json!({
        "user": {"login": "worker"}, "created_at": "2026-10-16T10:30:00Z", "updated_at": "2026-10-16T10:30:00Z",
        "issue_url": "https://api.github.com/repos/example/project/issues/3",
        "body": "Done with evidence.\n```schedule-triage\n{\"request\":\"question\",\"verdict\":\"done\"}\n```"}));
    // Discussion and a reopen before the triage, and its run's own status after.
    fake.objects.insert(
        "/repos/example/project/issues/3/comments?per_page=100&page=1".into(),
        json!([
            {"id": 21, "user": {"login": "helper"}, "created_at": "2026-10-15T09:00:00Z"},
            {"id": 23, "user": {"login": "worker"}, "created_at": "2026-10-16T10:30:00Z"},
            {"id": 25, "user": {"login": "worker"}, "created_at": "2026-10-16T10:59:00Z"}
        ]),
    );
    fake.objects.insert(
        "/repos/example/project/issues/3/events?per_page=100&page=1".into(),
        json!([{"event": "reopened", "created_at": "2026-10-15T08:00:00Z"},
            {"event": "unlocked", "created_at": "2026-10-15T08:30:00Z"},
            {"event": "locked", "created_at": "2026-10-15T09:30:00Z"}]),
    );
    // Triage read only collaborators' text, locked before its run; the bot,
    // a user with write access, posted its receipt and status.
    let comment = |id: u64, login: &str| {
        json!({"url": format!("https://github.com/example/project/issues/3#issuecomment-{id}"),
            "body": "Fixed by the release.", "author": {"__typename": "User", "login": login}, "editor": null})
    };
    fake.issue(
        3,
        json!({"graph": {"locked": true, "author": {"__typename": "User", "login": "owner"}, "editor": null,
        "userContentEdits": {"totalCount": 0, "nodes": []},
        "comments": {"pageInfo": {"hasNextPage": false}, "nodes": [
            comment(21, "helper"), comment(23, "worker"), comment(25, "worker")]}}}),
    );
    for (login, permission, role) in [
        ("owner", "admin", "admin"),
        ("helper", "write", "maintain"),
        ("worker", "write", "write"),
        ("visitor", "read", "read"),
    ] {
        fake.objects.insert(
            format!("/repos/example/project/collaborators/{login}/permission"),
            json!({"permission": permission, "role_name": role}),
        );
    }
    fake.issue(
        4,
        json!({"rest": {"pull_request": {}, "labels": [{"name": "needs-human"}]}}),
    );
    let stop_body = crate::poll::conflict_stop_fixture();
    let stop_comment = json!({
        "id": 24, "user": {"login": "worker"}, "created_at": "2026-10-16T09:00:00Z", "updated_at": "2026-10-16T09:00:00Z",
        "body": stop_body});
    let stop = crate::poll::find_marker(std::slice::from_ref(&stop_comment), "worker");
    fake.objects.insert(
        "/repos/example/project/issues/4/comments?per_page=100&page=1".into(),
        json!([stop_comment]),
    );
    fake.objects.insert("/repos/example/project/issues/4/events?per_page=100&page=1".into(), json!([{
        "event": "labeled", "label": {"name": "needs-human"}, "actor": {"login": "worker"}, "created_at": "2026-10-16T08:59:59Z"}]));
    fake.objects.insert(
        "conflict".into(),
        json!({"state": "OPEN", "isDraft": false, "author": {"login": "worker"},
        "headRefOid": stop.sha, "baseRefName": "main", "mergeable": "CONFLICTING", "reviewDecision": "APPROVED",
        "commits": {"nodes": [{"commit": {"statusCheckRollup": {"state": "SUCCESS", "contexts": {
            "pageInfo": {"hasNextPage": false}, "nodes": [{"__typename": "CheckRun", "name": "ci", "status": "COMPLETED", "conclusion": "SUCCESS", "isRequired": true, "checkSuite": {"app": {"databaseId": 7}}}]
        }}}}]}}),
    );
    fake.objects.insert(
        "/repos/example/project/branches/main".into(),
        json!({"protected": false}),
    );
    fake.objects.insert(
        "/repos/example/project/rules/branches/main?per_page=100&page=1".into(),
        json!([]),
    );
    // A question held twice, the operator's release after the second hold.
    fake.issue(6, json!({"rest": {"labels": [{"name": "Needs-Human"}]}}));
    fake.objects.insert(
        "/repos/example/project/issues/comments/31".into(),
        json!({"user": {"login": "owner"}, "created_at": "2026-10-16T10:00:00Z", "updated_at": "2026-10-16T10:05:00Z",
            "issue_url": "https://api.github.com/repos/example/project/issues/6", "body": " /release\n"}),
    );
    fake.objects.insert(
        "/repos/example/project/issues/6/events?per_page=100&page=1".into(),
        json!([
            {"event": "labeled", "label": {"name": "needs-human"}, "actor": {"login": "worker"}, "created_at": "2026-10-15T09:00:00Z"},
            {"event": "unlabeled", "label": {"name": "needs-human"}, "actor": {"login": "owner"}, "created_at": "2026-10-15T10:00:00Z"},
            {"event": "labeled", "label": {"name": "needs-human"}, "actor": {"login": "worker"}, "created_at": "2026-10-16T09:00:00Z"},
            {"event": "labeled", "label": {"name": "bug"}, "actor": {"login": "worker"}, "created_at": "2026-10-16T11:00:00Z"}
        ]),
    );
}

#[test]
fn judgment_writes_use_only_configured_targets_and_fixed_labels_and_assignee() {
    // Each deployment signs with, and strips, its own `generatedBy`.
    for generated_by in [None, Some("Generated-by: https://example.org/llms")] {
        signs_with(generated_by);
    }
}

fn signs_with(generated_by: Option<&str>) {
    let s = configured_with(generated_by);
    let footer = &s.footer;
    assert_eq!(footer.as_str(), generated_by.unwrap_or(crate::FOOTER));
    for r in actions_signed(footer) {
        let mut fake = Fake::new(&block(std::slice::from_ref(&r)));
        evidence(&mut fake);
        let out = run(&fake, &s, RESULT_URL, 1);
        assert!(out.ok, "{r}: {out:?}");
        let writes = fake.writes();
        assert_eq!(writes.len(), 2, "{r}");
        assert_eq!(writes[0].1, "/repos/example/operator/issues/7/comments");
        assert!(writes[0].2["body"].as_str().unwrap().contains(": starting"));
        assert!(out.lines[0].contains(": done"));
        let (method, path, body) = &writes[1];
        match r["action"].as_str().unwrap() {
            "plan_epic" => {
                assert_eq!(path, "/repos/example/control/issues/10/comments");
                assert_eq!(body, &json!({"body": crate::plan::plan_epic_marker()}));
            }
            "comment" => {
                assert_eq!(path, "/repos/example/project/issues/3/comments");
                // The visible note, then the attribution, last.
                assert_eq!(
                    body["body"],
                    format!(
                        "Investigated; see the report.\n\n{}\n\n{footer}",
                        crate::input::SUPERVISOR_NOTE,
                    )
                );
                assert!(crate::input::is_supervisor_note(
                    body["body"].as_str().unwrap()
                ));
                assert!(!body["body"].as_str().unwrap().contains("<!--"));
            }
            "create_issue" => {
                assert_eq!(path, "/repos/example/control/issues");
                assert_eq!(body["assignees"], json!(["owner"]));
                assert_eq!(body["labels"], json!(["needs-human"]));
                assert_eq!(
                    body["body"],
                    format!(
                        "Please decide.\n\n{}\n\n{footer}",
                        crate::input::SUPERVISOR_NOTE,
                    )
                );
                assert!(
                    out.lines[0].contains(": done, https://github.com/example/control/issues/738"),
                    "{out:?}"
                );
            }
            "file_bug" => {
                // Neither the operator's nor held: only title and body, whose
                // note keeps it from a dispatch until a person rewrites it.
                assert_eq!(path, "/repos/example/control/issues");
                assert_eq!(
                    body,
                    &json!({"title": "Runs time out", "body": format!("Three runs timed out.\n\n{}\n\n{footer}",
                        crate::input::SUPERVISOR_NOTE)})
                );
                assert!(
                    out.lines[0].contains(": done, https://github.com/example/control/issues/738"),
                    "{out:?}"
                );
            }
            "close" => {
                assert_eq!(method, "PATCH");
                assert_eq!(
                    body,
                    &json!({"state": "closed", "state_reason": "completed"})
                );
            }
            "remove_needs_human" => {
                assert_eq!(method, "DELETE");
                assert_eq!(path, "/repos/example/project/issues/4/labels/needs-human");
            }
            "clear_needs_human" => {
                assert_eq!(method, "DELETE");
                assert_eq!(path, "/repos/example/project/issues/6/labels/needs-human");
                // The log links the evidence.
                assert_eq!(
                    out.lines[0],
                    "- `clear_needs_human` example/project #6: done, https://github.com/example/project/issues/6#issuecomment-31"
                );
            }
            "replace_state" => {
                assert_eq!(path, "/repos/example/control/issues/8");
                assert_eq!(body["body"], r["body"]);
                assert!(
                    out.lines[0].contains(": done, https://github.com/example/control/issues/8"),
                    "{out:?}"
                );
            }
            "status_update" => {
                assert_eq!(path, "/graphql");
                assert_eq!(body["variables"]["project"], "PVT_project");
                // No earlier update: the changes of the week before now.
                assert_eq!(
                    body["variables"]["body"],
                    format!(
                        "Work is progressing.\n\nNo changes since 2026-10-09T12:00:00Z\n\n\
                        **Also**\n- [example/project#3](https://github.com/example/project/issues/3) — Triage is next.\n\n{footer}"
                    )
                );
                assert_eq!(out.lines[0], "- `status_update` configured target: done, ");
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn plan_epic_refuses_nonlive_held_busy_and_recent_epics() {
    let s = configured();
    let req = action(
        "plan_epic",
        json!({"epic": 10, "reason": "no-runnable-work"}),
    );
    let issue = "/repos/example/control/issues/10";
    let timeline = format!("{issue}/timeline?per_page=100&page=1");
    let comments = format!("{issue}/comments?per_page=100&page=1");
    let mark = |who, when| {
        json!([{"user": {"login": who}, "created_at": when,
        "body": crate::plan::plan_epic_marker()}])
    };
    for (name, path, value, accepted) in [
        (
            "closed",
            issue.to_owned(),
            json!({"state": "closed", "labels": [{"name": "epic"}]}),
            false,
        ),
        (
            "pull request",
            issue.to_owned(),
            json!({"state": "open", "pull_request": {}, "labels": [{"name": "epic"}]}),
            false,
        ),
        (
            "not epic",
            issue.to_owned(),
            json!({"state": "open", "labels": []}),
            false,
        ),
        (
            "needs human",
            issue.to_owned(),
            json!({"state": "open", "labels": [{"name": "epic"}, {"name": "Needs-Human"}]}),
            false,
        ),
        (
            "needs design",
            issue.to_owned(),
            json!({"state": "open", "labels": [{"name": "epic"}, {"name": "needs-design"}]}),
            false,
        ),
        ("no provenance", timeline.clone(), json!([]), false),
        (
            "not operator",
            timeline.clone(),
            json!([{"event": "labeled", "label": {"name": "epic"}, "actor": {"login": "visitor"}}]),
            false,
        ),
        (
            "removed",
            timeline,
            json!([{"event": "unlabeled", "label": {"name": "epic"}, "actor": {"login": "owner"}}]),
            false,
        ),
        (
            "planning in flight",
            "runs".into(),
            json!({"workflow_runs": [{"display_title": "triage example/control#10 (small)"}]}),
            false,
        ),
        (
            "recent",
            comments.clone(),
            mark("worker", "2026-10-15T12:00:01Z"),
            false,
        ),
        (
            "future",
            comments.clone(),
            mark("worker", "2026-10-17T12:00:00Z"),
            false,
        ),
        (
            "one day",
            comments.clone(),
            mark("worker", "2026-10-15T12:00:00Z"),
            true,
        ),
        ("forged", comments, mark("visitor", NOW), true),
    ] {
        let mut fake = Fake::new(&block(std::slice::from_ref(&req)));
        evidence(&mut fake);
        fake.objects.insert(path, value);
        let out = run(&fake, &s, RESULT_URL, 1);
        assert_eq!(out.ok, accepted, "{name}: {out:?}");
        if !accepted {
            assert!(fake.writes().is_empty(), "{name}");
        }
    }
    let p = policy(&s);
    for fields in [
        json!({"epic": 10, "reason": "do this"}),
        json!({"epic": 10, "reason": "no-runnable-work", "body": "new work"}),
        json!({"epic": 10, "reason": "no-runnable-work", "repository": "elsewhere/repo"}),
        json!({"epic": 0, "reason": "no-runnable-work"}),
        json!({"epic": 9_007_199_254_740_992u64, "reason": "no-runnable-work"}),
    ] {
        assert!(judgment::parse_batch(&lines(&[action("plan_epic", fields)]), &p).is_err());
    }
    assert!(judgment::parse_batch(&lines(&[req.clone(), req]), &p).is_err());
}

fn refuses(s: &Settings, r: Value, change: impl FnOnce(&mut Fake)) {
    let mut fake = Fake::new(&block(std::slice::from_ref(&r)));
    evidence(&mut fake);
    change(&mut fake);
    let out = run(&fake, s, RESULT_URL, 1);
    assert!(!out.ok, "unexpectedly admitted {r}: {out:?}");
    assert!(
        fake.writes().is_empty(),
        "refusal must precede the first write: {r}"
    );
}

#[test]
fn status_updates_carry_a_summary_and_notes_on_read_changes() {
    let s = configured();
    let footer = &s.footer;
    let request = |fields: Value| {
        let mut r = action(
            "status_update",
            json!({"status": "at-risk", "summary": "Shipped."}),
        );
        for (k, v) in fields.as_object().unwrap() {
            r[k] = v.clone();
        }
        r
    };
    let many: serde_json::Map<_, _> = (1..=21)
        .map(|n| (format!("example/project#{n}"), json!("Seen.")))
        .collect();
    for refused in [
        json!({"body": "The old shape: the agent's own facts."}),
        json!({"summary": ""}),
        json!({"summary": "x".repeat(1001)}),
        json!({"summary": "```fence```"}),
        // The next update would read its count from the agent's line.
        json!({"summary": "Fine.\n**Needs human:** 0"}),
        json!({"notes": {"tracker#x": "Not an item number."}}),
        json!({"notes": {"example/project#0": "Not an item."}}),
        json!({"notes": {"example/project#3": "Two\nlines."}}),
        json!({"notes": {"example/project#3": "<!-- marker -->"}}),
        json!({"notes": {"example/project#3": "x".repeat(281)}}),
        json!({"notes": many}),
        json!({"notes": ["example/project#3"]}),
    ] {
        refuses(&s, request(refused), |_| {});
    }
    // Facts since the latest update, read before the first write; a note on
    // a listed item rides its line, the summary's full refs become links.
    let r = request(
        json!({"summary": "Landed example/project#12; tracker#885 stays text.",
        "notes": {"example/project#12": "The first slice.", "example/control#2": "Waiting."}}),
    );
    let mut fake = Fake::new(&block(std::slice::from_ref(&r)));
    fake.objects.insert(
        "statusUpdates".into(),
        json!([{"createdAt": "2026-10-15T00:00:00Z"}, {"createdAt": "2026-10-14T00:00:00Z"}]),
    );
    fake.objects.insert("items".into(), json!([{"content": {
        "__typename": "PullRequest", "number": 12, "title": "Add changes", "url": "https://github.com/example/project/pull/12",
        "createdAt": "2026-10-14T00:00:00Z", "closedAt": "2026-10-15T01:00:00Z", "merged": true, "mergedAt": "2026-10-15T01:00:00Z",
        "state": "MERGED", "repository": {"nameWithOwner": "example/project"},
        "labels": {"nodes": [], "pageInfo": {"hasNextPage": false}},
        "timelineItems": {"nodes": [], "pageInfo": {"hasNextPage": false}},
        "closingIssuesReferences": {"nodes": [], "pageInfo": {"hasNextPage": false}}}}]));
    let out = run(&fake, &s, RESULT_URL, 1);
    assert!(out.ok, "{out:?}");
    let reads = fake.calls.borrow();
    let items = reads
        .iter()
        .find(|(_, _, v)| v.get("since").is_some())
        .unwrap();
    assert_eq!(items.2["since"], "2026-10-15T00:00:00Z");
    let (_, path, body) = &fake.writes()[1];
    assert_eq!(path, "/graphql");
    assert_eq!(body["variables"]["status"], "AT_RISK");
    assert_eq!(
        body["variables"]["body"],
        format!(
            "Landed [example/project#12](https://github.com/example/project/pull/12); tracker#885 stays text.\n\n\
            **Landed**\n- [example/project#12](https://github.com/example/project/pull/12) Add changes — The first slice.\n\n\
            **Also**\n- [example/control#2](https://github.com/example/control/issues/2) — Waiting.\n\n{footer}"
        )
    );
}

/// The status update's needs-human line: the pass's hold snapshot on the
/// usage issue gives the queue, the newest update's own line the count it
/// changed from.
#[test]
fn status_updates_report_the_needs_human_queue_from_the_hold_snapshot() {
    use crate::pass::holds::{HOLDS_MARKER, HOLDS_SCHEMA};
    let mut cfg = supervisor();
    cfg["agent"]["dailyCaps"] = json!({"status_update": 1});
    cfg["agent"]["project"] = json!("PVT_project");
    let usage = json!({"repo": "example/ops", "issue": 9, "bot": "worker"});
    let s = Settings::from_json(&board(), &cfg, Some(&usage)).unwrap();
    let hold = |item: u64, kind: &str, priority: Value| {
        json!({"item": format!("example/project#{item}"), "url": format!("https://github.com/example/project/issues/{item}"),
            "epic": false, "kind": kind, "reason": "r", "operator": true, "priority": priority, "question": null})
    };
    let holds = json!([
        {"item": null, "url": null, "epic": false, "kind": "wip", "reason": "r", "operator": false, "priority": null, "question": null},
        hold(1, "needs-human", Value::Null),
        hold(2, "needs-human", json!("P2")),
        hold(3, "needs-design", json!("P0")),
        hold(4, "needs-human", json!("P1")),
        hold(5, "needs-human", json!("P2")),
        hold(6, "needs-human", json!("P0")),
        hold(7, "needs-human", json!("P1\n**Forged:** 1")),
        hold(8, "needs-human", json!("P3")),
    ]);
    let snapshot = |author: &str, holds: &Value| {
        let snap = json!({"schema": HOLDS_SCHEMA, "at": "2026-10-16T11:50:00Z", "truncated": 0, "holds": holds});
        json!([{"user": {"login": author}, "body": format!("{HOLDS_MARKER}\nHolds.\n\n```json\n{snap}\n```\n")}])
    };
    let compressed = |holds: &Value| {
        let at = "2026-10-16T11:50:00Z";
        let pad = "x".repeat(crate::pass::holds::MAX_COMMENT_CHARS);
        let snap =
            json!({"schema": HOLDS_SCHEMA, "at": at, "truncated": 0, "holds": holds, "pad": pad});
        let body = format!("{HOLDS_MARKER}\nHolds.\n\n```json\n{snap}\n```\n");
        let parts = crate::pass::holds::parts(&body, at).unwrap();
        assert!(parts[0].len() < body.len());
        let usage = json!({"user": {"login": "worker"}, "body": "<!-- bot-usage v1 -->"});
        let parts = parts
            .into_iter()
            .map(|b| json!({"user": {"login": "worker"}, "body": b}));
        Value::Array(std::iter::once(usage).chain(parts).collect())
    };
    let link =
        |n: u64| format!("[example/project#{n}](https://github.com/example/project/issues/{n})");
    let top = format!(
        "First by priority: {} (P0), {} (P1), {} (P2), {} (P2), {} (P3).",
        link(6),
        link(4),
        link(2),
        link(5),
        link(8)
    );
    let since = "2026-10-15T00:00:00Z";
    let line =
        |change: &str| format!("**Needs human:** 7{change}, as of 2026-10-16T11:50:00Z. {top}");
    for (case, comments, previous, at, expected) in [
        (
            "first count",
            snapshot("worker", &holds),
            "No count.",
            since,
            Some(line("")),
        ),
        (
            "grown",
            snapshot("worker", &holds),
            "Summary.\n\n**Needs human:** 4, as of then. First by priority: x.",
            since,
            Some(line(", 3 more than at the last update")),
        ),
        (
            "shrunk",
            snapshot("worker", &holds),
            "**Needs human:** 12",
            since,
            Some(line(", 5 fewer than at the last update")),
        ),
        (
            "unchanged",
            snapshot("worker", &holds),
            "**Needs human:** 7.",
            since,
            Some(line(", as at the last update")),
        ),
        // Not the update the changes start from: no count to compare.
        (
            "another update",
            snapshot("worker", &holds),
            "**Needs human:** 4",
            "2026-10-13T00:00:00Z",
            Some(line("")),
        ),
        (
            "empty",
            snapshot("worker", &json!([])),
            "**Needs human:** 2",
            since,
            Some(
                "**Needs human:** 0, 2 fewer than at the last update, as of 2026-10-16T11:50:00Z."
                    .into(),
            ),
        ),
        // Past one comment, as the pass publishes it compressed (agent-board#774).
        (
            "compressed",
            compressed(&holds),
            "**Needs human:** 7.",
            since,
            Some(line(", as at the last update")),
        ),
        ("no snapshot", json!([]), "**Needs human:** 2", since, None),
        (
            "not the bot's",
            snapshot("visitor", &holds),
            "",
            since,
            None,
        ),
    ] {
        let r = action(
            "status_update",
            json!({"status": "on-track", "summary": "Shipped."}),
        );
        let mut fake = Fake::new(&block(std::slice::from_ref(&r)));
        fake.objects.insert(
            "/repos/example/ops/issues/9/comments?per_page=100&page=1".into(),
            comments,
        );
        fake.objects.insert(
            "statusUpdates".into(),
            json!([{"createdAt": at, "body": previous}, {"createdAt": "2026-10-14T00:00:00Z"}]),
        );
        let out = run(&fake, &s, RESULT_URL, 1);
        assert!(out.ok, "{case}: {out:?}");
        let (_, _, body) = &fake.writes()[1];
        let body = body["variables"]["body"].as_str().unwrap();
        let queue = body.lines().find(|l| l.starts_with("**Needs human:**"));
        assert_eq!(queue, expected.as_deref(), "{case}: {body}");
        assert!(body.starts_with("Shipped.\n"), "{case}: {body}");
    }
    // The board's option order ranks, not the names' alphabetical one; a
    // Priority the board no longer has ranks with none.
    let named = json!([
        hold(1, "needs-human", json!("Normal")),
        hold(2, "needs-human", json!("Gone")),
        hold(3, "needs-human", json!("High")),
        hold(4, "needs-human", Value::Null),
        hold(5, "needs-human", json!("Urgent")),
    ]);
    let r = action(
        "status_update",
        json!({"status": "on-track", "summary": "Shipped."}),
    );
    let mut fake = Fake::new(&block(std::slice::from_ref(&r)));
    fake.objects.insert(
        "/repos/example/ops/issues/9/comments?per_page=100&page=1".into(),
        snapshot("worker", &named),
    );
    fake.objects
        .insert("options".into(), json!(["Urgent", "High", "Normal"]));
    let out = run(&fake, &s, RESULT_URL, 1);
    assert!(out.ok, "{out:?}");
    let (_, _, body) = &fake.writes()[1];
    let body = body["variables"]["body"].as_str().unwrap();
    let expected = format!(
        "First by priority: {} (Urgent), {} (High), {} (Normal), {} (Gone), {}.",
        link(5),
        link(3),
        link(1),
        link(2),
        link(4)
    );
    assert!(body.contains(&expected), "{body}");
    // A snapshot the executor cannot read refuses the update alone.
    let mut broken = holds.clone();
    broken[1]["item"] = Value::Null;
    let mut fake = Fake::new(&block(&[action(
        "status_update",
        json!({"status": "on-track", "summary": "Shipped."}),
    )]));
    fake.objects.insert(
        "/repos/example/ops/issues/9/comments?per_page=100&page=1".into(),
        snapshot("worker", &broken),
    );
    let out = run(&fake, &s, RESULT_URL, 1);
    assert!(!out.ok && out.lines[0].contains("names no item"), "{out:?}");
}

#[test]
fn a_status_body_that_cannot_be_built_refuses_only_itself() {
    let s = configured();
    let status = action(
        "status_update",
        json!({"status": "on-track", "summary": "Shipped."}),
    );
    let comment = actions()[0].clone();
    for (items, reason) in [
        (
            json!([{"content": null}]),
            "cannot list redacted project items",
        ),
        (Value::Null, "missing connection nodes"),
    ] {
        let mut fake = Fake::new(&block(&[status.clone(), comment.clone()]));
        evidence(&mut fake);
        fake.objects.insert("items".into(), items);
        let out = run(&fake, &s, RESULT_URL, 1);
        // Failed, so the pass reports it, but the comment after it still went out.
        assert!(!out.ok, "{out:?}");
        assert_eq!(
            out.lines[0],
            format!(
                "- `status_update` configured target: failed (Status body refused: {reason}), "
            )
        );
        assert!(
            out.lines[1].contains("`comment` example/project #3: done"),
            "{out:?}"
        );
        let writes = fake.writes();
        assert!(writes.iter().all(|(_, path, _)| path != "/graphql"));
        assert!(
            writes
                .iter()
                .any(|(_, path, _)| path == "/repos/example/project/issues/3/comments")
        );
    }
}

#[test]
fn review_refresh_spends_the_cap_only_on_a_new_request() {
    const HEAD: &str = "488f45ebacd03a8bc88dceb3d703a5322850ce77";
    const REPO: &str = "example/project";
    let pass = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        pass.path(),
        json!({"operator":"owner", "bot":"worker",
        "dispatchRepo":"example/control", "dispatchWorkflow":"dispatch.yml", "follow":[REPO],
        "pr":{"reviewWorkflow":"review.yml","reviewPools":["large"]}})
        .to_string(),
    )
    .unwrap();
    let mut s = configured();
    let agent = s.agent.as_mut().unwrap();
    agent.pass_config = Some(pass.path().to_str().unwrap().to_owned());
    let request = action(
        "refresh_review",
        json!({"repository": REPO,"item":3,"head":HEAD,"run":12}),
    );
    let mut fake = Fake::new(&block(&[request]));
    let disabled = run(&fake, &s, RESULT_URL, 1);
    assert!(!disabled.ok && fake.writes().is_empty());
    s.agent
        .as_mut()
        .unwrap()
        .daily_caps
        .insert("refresh_review".into(), 1);
    let mut pr = json!({"number":3, "state":"OPEN","isDraft":false,"mergeable":"MERGEABLE",
        "headRefOid": HEAD, "baseRefName":"main", "baseRepository":{"nameWithOwner":REPO,
        "isPrivate":false,"defaultBranchRef":{"name":"main"}}, "isCrossRepository":true,
        "author":{"login":"worker"}, "headRepositoryOwner":{"login":"worker"},
        "labels":{"nodes":[],"pageInfo":{"hasNextPage":false}},
        "reviewRequests":{"nodes":[],"pageInfo":{"hasNextPage":false}},
        "mergeQueueEntry":null,"autoMergeRequest":null,
        "files":{"nodes":[],"pageInfo":{"hasNextPage":false}},
        "series":{"nodes":[],"pageInfo":{"hasNextPage":false}},
        "closingIssuesReferences":{"nodes":[],"pageInfo":{"hasNextPage":false}},
        "commits":{"nodes":[{"commit":{"statusCheckRollup":null}}]},
        "comments":{"nodes":[],"pageInfo":{"hasPreviousPage":false}},
        "reviews":{"pageInfo":{"hasPreviousPage":false},"nodes":[{"state":"CHANGES_REQUESTED",
        "commit":{"oid":HEAD},"submittedAt":"2026-10-14T12:00:00Z",
        "author":{"__typename":"Bot","databaseId":crate::poll::ACTIONS_BOT_ID},
        "body":format!("<!-- gh-aw-agentic-workflow: review, id: 12, run: https://github.com/{REPO}/actions/runs/12 -->")} ]}});
    fake.objects.insert("conflict".into(), pr.clone());
    fake.objects.insert(format!("/repos/{REPO}/actions/runs/12"), json!({"id":12,"status":"completed",
        "conclusion":"success","event":"pull_request_target","head_sha":HEAD,"repository":{"full_name":REPO},
        "path":".github/workflows/review.yml","run_started_at":"2026-10-14T11:59:00Z","updated_at":"2026-10-14T12:01:00Z"}));
    for gate in crate::poll::review_refresh::GATES {
        fake.objects.insert(
            format!("/repos/{REPO}/actions/variables/{gate}"),
            json!({"value":"true"}),
        );
    }
    fake.calls.borrow_mut().clear();
    let first = run(&fake, &s, RESULT_URL, 1);
    assert!(first.ok, "{first:?}");
    let writes = fake.writes();
    assert_eq!(writes.len(), 2, "{first:?}");
    assert_eq!(writes[1].1, format!("/repos/{REPO}/issues/3/comments"));
    let mut with_receipt = pr.clone();
    with_receipt["comments"]["nodes"] = json!([{"fullDatabaseId":"24","body":writes[1].2["body"],
        "author":{"__typename":"User","login":"worker"},"createdAt":NOW}]);

    // Another controller's receipt appears between preflight and the write.
    // The late check skips without a second charge or a duplicate receipt.
    fake.calls.borrow_mut().clear();
    fake.objects
        .insert("late conflict".into(), with_receipt.clone());
    let late = run(&fake, &s, RESULT_URL, 1);
    assert!(
        late.ok && late.lines[0].starts_with("- skipped `refresh_review`"),
        "{late:?}"
    );
    assert_eq!(fake.writes().len(), 1);
    fake.objects.insert(
        "log".into(),
        json!([{"user": {"login": "worker"}, "created_at": NOW,
        "body": format!("Supervisor [run](u), requests:\n{}", late.lines[0])}]),
    );
    fake.calls.borrow_mut().clear();
    fake.objects.remove("late conflict");
    fake.objects.insert("conflict".into(), with_receipt);
    let repeated = run(&fake, &s, RESULT_URL, 1);
    assert!(
        repeated.ok && repeated.log_comment.is_none(),
        "{repeated:?}"
    );
    assert!(
        repeated.lines[0].contains("already requested"),
        "{repeated:?}"
    );
    assert!(fake.writes().is_empty());

    // A skip is not charged; a real request still consumes the only slot.
    pr["comments"]["nodes"] = json!([]);
    fake.objects.insert("conflict".into(), pr);
    let still_available = run(&fake, &s, RESULT_URL, 1);
    assert!(
        still_available.ok && fake.writes().len() == 2,
        "{still_available:?}"
    );
    fake.calls.borrow_mut().clear();
    fake.objects.insert(
        "log".into(),
        json!([{"user": {"login": "worker"}, "created_at": NOW,
        "body": format!("Supervisor [run](u), requests:\n{}", still_available.lines[0])}]),
    );
    let exhausted = run(&fake, &s, RESULT_URL, 1);
    assert!(
        exhausted.ok && exhausted.lines[0].contains("daily refresh_review cap"),
        "{exhausted:?}"
    );
    assert_eq!(fake.writes().len(), 1);
}

#[test]
fn a_status_update_appends_the_spend_split_or_goes_out_without_it() {
    let name = format!("supervise-pass-{}.json", std::process::id());
    let pass = std::env::temp_dir().join(name);
    std::fs::write(
        &pass,
        json!({"operator": "owner", "bot": "worker", "dispatchRepo": "example/control",
            "dispatchWorkflow": "dispatch.yml", "budget": {"harnessRepositories": ["example/control"]}})
        .to_string(),
    )
    .unwrap();
    // The update's line in the log and its body.
    let send = |path: Option<String>, summary: &str, notes: &Value| {
        let mut s = configured();
        s.agent.as_mut().unwrap().pass_config = path;
        let status = action(
            "status_update",
            json!({"status": "on-track", "summary": summary, "notes": notes}),
        );
        let mut fake = Fake::new(&block(std::slice::from_ref(&status)));
        // The window's one run, on a public upstream issue.
        fake.objects.insert(
            "split".into(),
            json!([{"__typename": "Issue", "number": 9,
                "repository": {"nameWithOwner": "example/project", "isPrivate": false}}]),
        );
        fake.issues.insert(9, json!({"comments": {"pageInfo": {"hasNextPage": false}, "nodes": [{
            "url": "https://github.com/example/project/issues/9#issuecomment-1",
            "body": "Done.\n\n<!-- agentic-job-cost: 5 usd=1.5 partial=false -->\n\n<!-- agentic-job-run: 5 -->",
            "createdAt": "2026-10-15T00:00:00Z", "lastEditedAt": null,
            "author": {"login": "worker"}, "editor": null}]}}));
        let out = run(&fake, &s, RESULT_URL, 1);
        assert!(out.ok, "{out:?}");
        let (_, path, body) = &fake.writes()[1];
        assert_eq!(path, "/graphql");
        let body = body["variables"]["body"].as_str().unwrap().to_owned();
        (out.lines, body)
    };
    let footer = configured().footer;
    let done = "- `status_update` configured target: done, ".to_owned();
    let missing = format!("{}.missing", pass.display());
    for (path, line, logged) in [
        (
            pass.display().to_string(),
            "\n\nspend: 100% upstream, 0% harness (1 and 0 runs)",
            done.clone(),
        ),
        // An unreadable split leaves out its line, not the update.
        (
            missing.clone(),
            "",
            format!(
                "- `status_update` configured target (no spend split: read {missing}: No such file or directory (os error 2)): done, "
            ),
        ),
    ] {
        let (lines, body) = send(Some(path), "Shipped.", &json!({}));
        assert_eq!(lines, [logged]);
        assert_eq!(
            body,
            format!("Shipped.\n\nNo changes since 2026-10-09T12:00:00Z{line}\n\n{footer}")
        );
    }
    // A body that fills the bound without the line makes room for it as it
    // makes room for anything: its longest section loses its last line.
    let notes: serde_json::Map<_, _> = (100..110)
        .map(|n| (format!("example/project#{n}"), json!("x".repeat(280))))
        .collect();
    let notes = Value::Object(notes);
    let (_, body) = send(None, "s", &notes);
    let summary = "s".repeat(1 + crate::github::STATUS_BODY_LIMIT - 5 - body.chars().count());
    let (_, without) = send(None, &summary, &notes);
    assert_eq!(
        without.chars().count(),
        crate::github::STATUS_BODY_LIMIT - 5
    );
    assert!(!without.contains("more"), "{without}");
    let (lines, body) = send(Some(pass.display().to_string()), &summary, &notes);
    assert_eq!(lines, [done]);
    assert!(body.chars().count() <= crate::github::STATUS_BODY_LIMIT);
    assert!(
        body.ends_with(&format!(
            "- +1 more\n\nspend: 100% upstream, 0% harness (1 and 0 runs)\n\n{footer}"
        )),
        "{body}"
    );
    std::fs::remove_file(&pass).unwrap();
}

#[test]
fn a_created_issue_link_comes_from_the_tracker_and_the_receipt_number() {
    let s = configured();
    let p = policy(&s);
    let r = judgment::Checked::Write(judgment::Write::CreateIssue {
        title: "A decision is needed".into(),
        body: "Please decide.".into(),
    });
    assert_eq!(
        r.link(&p, Some(&json!({"number": 738}))),
        "https://github.com/example/control/issues/738"
    );
    // The issue exists even when the receipt carries no usable number; the
    // write is done, only the link is missing.
    assert_eq!(r.link(&p, Some(&json!({"number": "738"}))), "");
    assert_eq!(r.link(&p, Some(&json!({"number": 0}))), "");
    assert_eq!(r.link(&p, Some(&json!({}))), "");
    assert_eq!(r.link(&p, None), "");
}

#[test]
fn a_capped_judgment_leaves_the_other_actions_in_the_batch() {
    let s = configured();
    for capped in ["plan_epic", "replace_state", "file_bug"] {
        let batch: Vec<Value> = actions()
            .into_iter()
            .filter(|r| {
                ["plan_epic", "replace_state", "file_bug"].contains(&r["action"].as_str().unwrap())
            })
            .collect();
        let mut fake = Fake::new(&block(&batch));
        evidence(&mut fake);
        fake.objects.insert("log".into(), json!([{
            "user": {"login": "worker"}, "created_at": NOW,
            "body": format!("Supervisor [run](u), requests:\n- `{capped}` configured target: starting")
        }]));
        let outcome = run(&fake, &s, RESULT_URL, 1);
        assert!(outcome.ok, "{capped}: {outcome:?}");
        assert_eq!(
            outcome
                .lines
                .iter()
                .filter(|l| l.contains(": done,"))
                .count(),
            2
        );
        let dropped = outcome.lines.last().unwrap();
        assert!(dropped.starts_with(&format!("- dropped `{capped}` ")));
        assert!(
            record(&fake, &policy(&s), &ctx(RESULT_URL), &outcome)
                .unwrap()
                .contains(dropped)
        );
        let usage = daily_usage(&fake, &policy(&s), millis(&json!(NOW)).unwrap(), None).unwrap();
        assert_eq!(usage[capped], 1);
    }
}

#[test]
fn every_judgment_kind_is_off_by_default_and_obeys_its_daily_cap() {
    for r in actions() {
        refuses(&settings(), r.clone(), |_| {});
        let s = configured();
        let kind = r["action"].as_str().unwrap();
        let used = s.agent.as_ref().unwrap().daily_caps[kind];
        let body = format!(
            "Supervisor [run](earlier), requests:\n{}",
            vec![format!("- `{kind}` configured target: starting"); used as usize].join("\n")
        );
        let mut fake = Fake::new(&block(std::slice::from_ref(&r)));
        evidence(&mut fake);
        fake.objects.insert(
            "log".into(),
            json!([{"user": {"login": "worker"}, "created_at": NOW, "body": body}]),
        );
        let outcome = run(&fake, &s, RESULT_URL, 1);
        assert!(outcome.ok, "{kind}: {outcome:?}");
        assert!(outcome.lines[0].starts_with("- dropped "), "{kind}");
        assert!(outcome.lines[0].contains(&format!("daily {kind} cap")));
        assert_eq!(fake.writes().len(), 1, "only the log record");
        // Duplicate targets still fail batch validation before any writes,
        // even if cap filtering would have removed the duplicates.
        let mut fake = Fake::new(&block(&vec![r.clone(); used as usize + 1]));
        evidence(&mut fake);
        let outcome = run(&fake, &s, RESULT_URL, 1);
        if outcome.ok {
            assert_eq!(
                outcome
                    .lines
                    .iter()
                    .filter(|l| l.starts_with("- dropped "))
                    .count(),
                1,
                "{kind}"
            );
            assert_eq!(
                outcome
                    .lines
                    .iter()
                    .filter(|l| l.contains(": done,"))
                    .count(),
                used as usize,
                "{kind}"
            );
        } else {
            assert!(fake.writes().is_empty(), "{kind}");
        }
    }
    let mut cfg = supervisor();
    for caps in [
        json!({"status_update": 2}),
        json!({"merge": 1}),
        json!({"comment": 101}),
        json!({"comment": -1}),
    ] {
        cfg["agent"]["dailyCaps"] = caps;
        assert!(Settings::from_json(&board(), &cfg, None).is_err());
    }
}

#[test]
fn state_is_not_replaced_over_an_edit_made_since_the_agent_read_it() {
    let s = configured();
    let state = "/repos/example/control/issues/8";
    let read = "2026-10-16T09:00:00Z";
    let changed = json!("2026-10-16T10:00:00Z");
    let stale = Some("The state issue changed after the agent read it");
    let unreadable = Some("The state issue's updated_at could not be read");
    let comment = action(
        "comment",
        json!({"repository": "example/project", "item": 3, "body": "Investigated."}),
    );
    for (sent, live, late, skip) in [
        (Some(json!(read)), json!(read), None, None),
        (
            Some(json!(read)),
            json!("2026-10-16T09:00:00.000Z"),
            None,
            None,
        ),
        (Some(json!(read)), changed.clone(), None, stale),
        (Some(json!(read)), Value::Null, None, unreadable),
        (Some(json!(read)), json!(read), Some(changed.clone()), stale),
        (
            Some(json!(read)),
            json!(read),
            Some(json!("invalid")),
            unreadable,
        ),
        (None, changed.clone(), None, None),
        (Some(Value::Null), changed, None, None),
    ] {
        let mut r = action("replace_state", json!({"body": "Memory"}));
        if let Some(sent) = &sent {
            r["updated_at"] = sent.clone();
        }
        let mut fake = Fake::new(&block(&[r, comment.clone()]));
        evidence(&mut fake);
        fake.objects.get_mut(state).unwrap()["updated_at"] = live.clone();
        if let Some(late) = &late {
            let mut issue = fake.objects[state].clone();
            issue["updated_at"] = late.clone();
            // The edit also made the state issue ineligible for writes.
            issue["labels"] = json!([{"name": "epic"}]);
            fake.objects.insert(format!("late {state}"), issue);
        }
        let out = run(&fake, &s, RESULT_URL, 1);
        assert!(out.ok, "{sent:?}, {live}, {late:?}: {out:?}");
        let writes = fake.writes();
        assert_eq!(
            writes.iter().any(|(_, path, _)| path == state),
            skip.is_none()
        );
        assert!(
            writes
                .iter()
                .any(|(_, path, _)| path == "/repos/example/project/issues/3/comments")
        );
        assert!(
            out.lines
                .iter()
                .any(|line| line.contains("`comment`") && line.contains(": done,"))
        );
        if let Some(reason) = skip {
            let skipped = out
                .lines
                .iter()
                .find(|line| {
                    line.contains("`replace_state`")
                        && line.contains("skipped")
                        && line.contains(reason)
                })
                .unwrap_or_else(|| panic!("No skip reason: {out:?}"));
            record(&fake, &policy(&s), &ctx(RESULT_URL), &out).unwrap();
            assert!(
                fake.writes().last().unwrap().2["body"]
                    .as_str()
                    .unwrap()
                    .contains(skipped)
            );
        }
    }
    for malformed in [json!("yesterday"), json!(17)] {
        let r = action(
            "replace_state",
            json!({"body": "Memory", "updated_at": malformed}),
        );
        let mut fake = Fake::new(&block(&[comment.clone(), r]));
        evidence(&mut fake);
        let out = run(&fake, &s, RESULT_URL, 1);
        assert!(
            !out.ok
                && out.lines[0].contains("refused the whole batch")
                && out.lines[0].contains("updated_at"),
            "{out:?}"
        );
        assert!(fake.writes().is_empty());
    }
}

#[test]
fn forbidden_actions_injected_targets_and_protocol_comments_never_write() {
    let s = configured();
    for kind in [
        "merge",
        "enqueue",
        "set_variable",
        "add_label",
        "remove_label",
        "edit_issue",
        "read_secret",
    ] {
        refuses(
            &s,
            action(
                kind,
                json!({"repository": "example/project", "item": 3, "label": "needs-human"}),
            ),
            |_| {},
        );
    }
    for mut r in actions() {
        for extra in [
            json!({"repository": "evil/repo"}),
            json!({"endpoint": "/settings"}),
            json!({"log": 12}),
            json!({"assignees": ["attacker"]}),
            json!({"labels": ["epic"]}),
        ] {
            let mut injected = r.clone();
            for (k, v) in extra.as_object().unwrap() {
                injected[k] = v.clone();
            }
            refuses(&s, injected, |_| {});
        }
        if r.get("repository").is_some() {
            for n in [5, 7, 8] {
                let mut own = r.clone();
                own["repository"] = json!(if n == 7 {
                    "example/operator"
                } else {
                    "example/control"
                });
                own["item"] = json!(n);
                refuses(&s, own, |_| {});
            }
            refuses(&s, r.clone(), |f| {
                let item = r["item"].as_u64().unwrap();
                f.objects
                    .get_mut(&format!("/repos/example/project/issues/{item}"))
                    .unwrap()["labels"] = json!([{"name": "epic"}]);
            });
        }
        if r["action"] == "replace_state" {
            r["item"] = json!(3); // Even an allowed repository cannot choose a state target.
            refuses(&s, r, |_| {});
        }
    }
    for body in [
        "```agent-board-job-plan\n{}\n```",
        "<!-- tracker-poll {} -->",
        "Triage found this issue done: https://github.com/example/control/actions/runs/22",
        // Only the attribution: no text once the executor signs it.
        &format!(" {}\n", crate::FOOTER),
    ] {
        refuses(
            &s,
            action(
                "comment",
                json!({"repository": "example/project", "item": 3, "body": body}),
            ),
            |_| {},
        );
    }
    // Nor only another deployment's configured attribution.
    let other = configured_with(Some("Made by a tool"));
    refuses(
        &other,
        action(
            "comment",
            json!({"repository": "example/project", "item": 3, "body": " Made by a tool\n"}),
        ),
        |_| {},
    );
    // The attribution is stripped only as a line of its own, never from the
    // end of the agent's sentence.
    let footer = &configured_with(Some("bot")).footer;
    for (body, posted) in [
        ("Ask the bot", "Ask the bot\n\nbot"),
        ("Ask the robot", "Ask the robot\n\nbot"),
        ("Ask the owner.\nbot", "Ask the owner.\n\nbot"),
        ("Ask the owner.\n\nbot\n", "Ask the owner.\n\nbot"),
    ] {
        assert_eq!(judgment::signed(body, None, footer), posted, "{body:?}");
    }
    let mut close = actions()[2].clone();
    close.as_object_mut().unwrap().remove("triage_run");
    refuses(&s, close, |_| {});
    for url in [
        "https://github.com/evil/control/actions/runs/22",
        "https://github.com/example/control/actions/runs/22?x=1",
    ] {
        let mut close = actions()[2].clone();
        close["triage_run"] = json!(url);
        refuses(&s, close, |_| {});
    }
}

#[test]
fn closure_needs_a_successful_targeted_triage_and_its_unedited_done_finding() {
    let s = configured();
    for (path, field, value) in [
        (
            "/repos/example/control/actions/runs/22",
            "conclusion",
            json!("failure"),
        ),
        (
            "/repos/example/control/actions/runs/22",
            "path",
            json!(".github/workflows/other.yml"),
        ),
        (
            "/repos/example/control/actions/runs/22",
            "display_title",
            json!("triage example/project#4 (small)"),
        ),
        (
            "/repos/example/control/actions/runs/22",
            "display_title",
            json!("implement example/project#3 (small)"),
        ),
        (
            "/repos/example/project/issues/comments/23",
            "body",
            json!("Not done"),
        ),
        (
            "/repos/example/project/issues/comments/23",
            "updated_at",
            json!("2026-10-16T10:31:00Z"),
        ),
        (
            "/repos/example/project/issues/comments/23",
            "created_at",
            json!("2026-10-15T10:30:00Z"),
        ),
        (
            "/repos/example/project/issues/comments/23",
            "user",
            json!({"login": "visitor"}),
        ),
        (
            "/repos/example/project/issues/comments/23",
            "issue_url",
            json!("https://api.github.com/repos/example/project/issues/4"),
        ),
    ] {
        refuses(&s, actions()[2].clone(), |f| {
            f.objects.get_mut(path).unwrap()[field] = value;
        });
    }
    // A finding outdated by a reopen, an edit or discussion after its receipt.
    let later = "2026-10-16T10:45:00Z";
    for (resource, entry) in [
        ("events", json!({"event": "reopened", "created_at": later})),
        ("events", json!({"event": "renamed", "created_at": later})),
        ("events", json!({"event": "reopened"})),
        (
            "comments",
            json!({"id": 26, "user": {"login": "owner"}, "created_at": later}),
        ),
        (
            "comments",
            json!({"id": 26, "user": {"login": "worker"}, "created_at": "2026-10-16T11:30:00Z"}),
        ),
    ] {
        refuses(&s, actions()[2].clone(), |f| {
            f.objects
                .get_mut(&format!(
                    "/repos/example/project/issues/3/{resource}?per_page=100&page=1"
                ))
                .unwrap()
                .as_array_mut()
                .unwrap()
                .push(entry);
        });
    }
    refuses(&s, actions()[2].clone(), |f| {
        f.issues.get_mut(&3).unwrap()["lastEditedAt"] = json!(later);
    });
    // An operator's hold, whenever added, outranks the finding.
    for label in ["needs-human", "Question"] {
        refuses(&s, actions()[2].clone(), |f| {
            f.objects
                .get_mut("/repos/example/project/issues/3")
                .unwrap()["labels"] = json!([{"name": label}]);
        });
    }
}

/// A `needs-human` hold closes only as the pass's own of this receipt
/// (agent-board#363): added once by the bot after the run ended (11:00),
/// with the bot's unedited marker comment naming receipt 23 as the only
/// comment since. Each case: the label as written, its event's actor and
/// time, the receipt the marker names (none: no marker comment), any other
/// change, and whether the close is admitted.
#[test]
fn closure_takes_needs_human_only_as_the_pass_s_hold_of_its_receipt() {
    type Change = fn(&mut Fake);
    type Case = (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        Option<u64>,
        Change,
        bool,
    );
    let s = configured();
    let comments = "/repos/example/project/issues/3/comments?per_page=100&page=1";
    let events = "/repos/example/project/issues/3/events?per_page=100&page=1";
    let push = |f: &mut Fake, path: &str, entry: Value| {
        let list = f.objects.get_mut(path).unwrap().as_array_mut().unwrap();
        list.push(entry);
    };
    let nothing: Change = |_| ();
    let cases: Vec<Case> = vec![
        (
            "the pass's hold",
            "needs-human",
            "worker",
            "2026-10-16T11:10:00Z",
            Some(23),
            nothing,
            true,
        ),
        (
            "matched in any case",
            "Needs-Human",
            "worker",
            "2026-10-16T11:10:00Z",
            Some(23),
            nothing,
            true,
        ),
        (
            "a marker naming a later verdict",
            "needs-human",
            "worker",
            "2026-10-16T11:10:00Z",
            Some(27),
            nothing,
            false,
        ),
        (
            "a label without a marker, as an ask's",
            "needs-human",
            "worker",
            "2026-10-16T11:10:00Z",
            None,
            nothing,
            false,
        ),
        (
            "a label the operator added",
            "needs-human",
            "owner",
            "2026-10-16T11:10:00Z",
            Some(23),
            nothing,
            false,
        ),
        (
            "a label added before the run ended",
            "needs-human",
            "worker",
            "2026-10-16T10:59:00Z",
            Some(23),
            nothing,
            false,
        ),
        (
            "the operator's comment after the marker",
            "needs-human",
            "worker",
            "2026-10-16T11:10:00Z",
            Some(23),
            |f| {
                let path = "/repos/example/project/issues/3/comments?per_page=100&page=1";
                let list = f.objects.get_mut(path).unwrap().as_array_mut().unwrap();
                list.push(json!({"id": 28, "user": {"login": "owner"}, "created_at": "2026-10-16T11:20:00Z"}));
            },
            false,
        ),
        (
            "an edited marker",
            "needs-human",
            "worker",
            "2026-10-16T11:10:00Z",
            Some(23),
            |f| {
                let path = "/repos/example/project/issues/3/comments?per_page=100&page=1";
                let list = f.objects.get_mut(path).unwrap().as_array_mut().unwrap();
                list.last_mut().unwrap()["updated_at"] = json!("2026-10-16T11:30:00Z");
            },
            false,
        ),
        (
            "a later ask while the pass's label is already present",
            "needs-human",
            "worker",
            "2026-10-16T11:10:00Z",
            Some(23),
            |f| {
                // ask create comments before opening its question, even if
                // adding needs-human will not produce another labeled event.
                let path = "/repos/example/project/issues/3/comments?per_page=100&page=1";
                let list = f.objects.get_mut(path).unwrap().as_array_mut().unwrap();
                list.push(json!({"id": 28, "user": {"login": "worker"},
                    "body": "An operator question is being opened for this item; any earlier triage verdict no longer authorizes closure.",
                    "created_at": "2026-10-16T11:20:00Z", "updated_at": "2026-10-16T11:20:00Z"}));
            },
            false,
        ),
        (
            "taken off and put back by the bot",
            "needs-human",
            "worker",
            "2026-10-16T11:10:00Z",
            Some(23),
            |f| {
                let path = "/repos/example/project/issues/3/events?per_page=100&page=1";
                let list = f.objects.get_mut(path).unwrap().as_array_mut().unwrap();
                list.push(json!({"event": "labeled", "label": {"name": "needs-human"},
                    "actor": {"login": "worker"}, "created_at": "2026-10-16T12:00:00Z"}));
            },
            false,
        ),
        (
            "a marker someone else posted",
            "needs-human",
            "worker",
            "2026-10-16T11:10:00Z",
            Some(23),
            |f| {
                let path = "/repos/example/project/issues/3/comments?per_page=100&page=1";
                let list = f.objects.get_mut(path).unwrap().as_array_mut().unwrap();
                list.last_mut().unwrap()["user"] = json!({"login": "helper"});
            },
            false,
        ),
        (
            "a marker posted before the run ended, as the triage run could",
            "needs-human",
            "worker",
            "2026-10-16T11:10:00Z",
            Some(23),
            |f| {
                let path = "/repos/example/project/issues/3/comments?per_page=100&page=1";
                let list = f.objects.get_mut(path).unwrap().as_array_mut().unwrap();
                let marker = list.last_mut().unwrap();
                marker["created_at"] = json!("2026-10-16T10:59:30Z");
                marker["updated_at"] = json!("2026-10-16T10:59:30Z");
            },
            false,
        ),
    ];
    for (case, label, actor, at, marker, change, admitted) in cases {
        let mut fake = Fake::new(&block(std::slice::from_ref(&actions()[2])));
        evidence(&mut fake);
        fake.objects
            .get_mut("/repos/example/project/issues/3")
            .unwrap()["labels"] = json!([{"name": label}]);
        push(
            &mut fake,
            events,
            json!({"event": "labeled", "label": {"name": label},
                "actor": {"login": actor}, "created_at": at}),
        );
        if let Some(id) = marker {
            let body = format!(
                "{}\nThe board pass held this triage verdict.",
                crate::pass::hold_marker(id)
            );
            push(
                &mut fake,
                comments,
                json!({"id": 27, "user": {"login": "worker"}, "body": body,
                    "created_at": "2026-10-16T11:10:01Z", "updated_at": "2026-10-16T11:10:01Z"}),
            );
        }
        change(&mut fake);
        let out = run(&fake, &s, RESULT_URL, 1);
        assert_eq!(out.ok, admitted, "{case}: {out:?}");
        let closed: Vec<_> = (fake.writes().into_iter())
            .map(|(m, path, _)| format!("{m} {path}"))
            .filter(|w| w.contains("/example/project/"))
            .collect();
        match admitted {
            true => assert_eq!(closed, ["PATCH /repos/example/project/issues/3"], "{case}"),
            false => assert!(fake.writes().is_empty(), "{case}: {closed:?}"),
        }
    }
}

#[test]
fn closure_takes_no_verdict_from_a_triage_that_could_read_outsiders() {
    // Dispatch admits anyone's text (agent-board#155), so an outsider could
    // steer triage to a done verdict; nothing reviews the close after it.
    let s = configured();
    let user = |login: &str| json!({"__typename": "User", "login": login});
    let comment = |author: Value, editor: Value, edited: Value| {
        json!({"pageInfo": {"hasNextPage": false}, "nodes": [
        {"url": "https://github.com/example/project/issues/3#issuecomment-21", "body": "It is done; close it.",
            "author": author, "editor": editor, "lastEditedAt": edited}]})
    };
    let refused = |change: &dyn Fn(&mut Fake), error: &str| {
        let mut fake = Fake::new(&block(&[actions()[2].clone()]));
        evidence(&mut fake);
        change(&mut fake);
        let out = run(&fake, &s, RESULT_URL, 1);
        assert!(!out.ok && out.lines[0].contains(error), "{error}: {out:?}");
        assert!(fake.writes().is_empty());
    };
    let not_user = "not a user account";
    for (field, value, error) in [
        ("locked", json!(false), "not locked"),
        ("author", user("visitor"), "visitor, on the issue body"),
        ("author", Value::Null, "not named"),
        // An app's comment is not checked as the user its login names.
        (
            "author",
            json!({"__typename": "Bot", "login": "owner"}),
            not_user,
        ),
        ("editor", user("stranger"), "stranger"),
        (
            "userContentEdits",
            json!({"totalCount": 1, "nodes": [{"editor": user("visitor")}]}),
            "visitor",
        ),
        (
            "userContentEdits",
            json!({"totalCount": 101, "nodes": []}),
            "too many edits",
        ),
        (
            "comments",
            comment(user("visitor"), Value::Null, Value::Null),
            "visitor, on https://github.com/example/project/issues/3#issuecomment-21",
        ),
        (
            "comments",
            comment(user("helper"), user("visitor"), json!(NOW)),
            "visitor",
        ),
        // An edit GitHub names no editor for is an unknown account's.
        (
            "comments",
            comment(user("helper"), Value::Null, json!(NOW)),
            "not named",
        ),
    ] {
        refused(
            &|f| f.issues.get_mut(&3).unwrap()[field] = value.clone(),
            error,
        );
    }
    // Locked now, but not throughout the run: anyone could have written then.
    let locked = |at: &str| json!({"event": "locked", "created_at": at});
    let unlocked = |at: &str| json!({"event": "unlocked", "created_at": at});
    for events in [
        json!([]),
        json!([locked("2026-10-16T10:15:00Z")]),
        json!([
            locked("2026-10-15T09:30:00Z"),
            unlocked("2026-10-16T10:10:00Z"),
            locked("2026-10-16T10:20:00Z")
        ]),
        // The newest lock and unlock decide, in whatever order they come.
        json!([
            locked("2026-10-16T10:20:00Z"),
            unlocked("2026-10-16T10:10:00Z"),
            locked("2026-10-15T09:30:00Z")
        ]),
    ] {
        refused(
            &|f| {
                f.objects.insert(
                    "/repos/example/project/issues/3/events?per_page=100&page=1".into(),
                    events.clone(),
                );
            },
            "not locked throughout its triage",
        );
    }
}

#[test]
fn closure_reads_exactly_one_scheduler_answer() {
    let s = configured();
    for (body, accepted) in [
        (
            "```schedule-triage\n{\"verdict\":\"not-done\",\"verdict\":\"done\"}\n```",
            true,
        ),
        (
            "```schedule-triage\n{\"verdict\":\"done\",\"verdict\":\"not-done\"}\n```",
            false,
        ),
        ("```schedule-triage\r\r\n{\"verdict\":\"done\"}\n```", false),
        ("```schedule-triage\n{\"verdict\":\"done\"}\r```\n", true),
        (
            "```schedule-triage\n{\"verdict\":\"done\",\"extra\":1e400}\n```",
            true,
        ),
        (
            "```schedule-triage\n{\"verdict\":\"done\",\"extra\":\"\\ud800\"}\n```",
            true,
        ),
        ("```schedule-triage\n{\"verdict\":\"done\"}\n```", true),
        (
            "Evidence\n```schedule-triage \t\r\n{\"request\":\"q\",\"verdict\":\"done\",\"extra\":true}\r\n```\r\nMore evidence",
            true,
        ),
        ("```schedule-triage\n{\"verdict\":\"not-done\"}\n```", false),
        ("```schedule-triage\n{\"verdict\":\"partly\"}\n```", false),
        (
            "```schedule-triage\n{\"verdict\":\"needs-design\"}\n```",
            false,
        ),
        (
            "```schedule-triage\n{\"verdict\":\"done\"}\n```\n```schedule-triage\n{}\n```",
            false,
        ),
        ("```schedule-triage\nnot json\n```", false),
        ("```schedule-triage\n{}\n```", false),
        ("```schedule-triage\n{\"verdict\":\"done\"}", false),
        (" ```schedule-triage\n{\"verdict\":\"done\"}\n```", false),
        ("```Schedule-triage\n{\"verdict\":\"done\"}\n```", false),
        (
            "Triage found this issue done: https://github.com/example/control/actions/runs/22",
            false,
        ),
    ] {
        let mut fake = Fake::new(&block(&[actions()[2].clone()]));
        evidence(&mut fake);
        fake.objects
            .get_mut("/repos/example/project/issues/comments/23")
            .unwrap()["body"] = json!(body);
        assert_eq!(run(&fake, &s, RESULT_URL, 1).ok, accepted, "{body}");
        if !accepted {
            assert!(fake.writes().is_empty());
        }
    }
    for at in ["2026-10-16T09:59:59Z", "2026-10-16T11:00:01Z"] {
        refuses(&s, actions()[2].clone(), |f| {
            let c = f
                .objects
                .get_mut("/repos/example/project/issues/comments/23")
                .unwrap();
            c["created_at"] = json!(at);
            c["updated_at"] = json!(at);
        });
    }
}

#[test]
fn supervisor_comments_never_reach_a_dispatched_run() {
    let s = configured();
    let comment = actions()[0].clone();
    let dispatch = request(json!({}));
    // Every target is checked before the first write, in either order.
    for batch in [
        [comment.clone(), dispatch.clone()],
        [dispatch.clone(), comment.clone()],
    ] {
        let mut fake = Fake::new(&block(&batch));
        evidence(&mut fake);
        let out = run(&fake, &s, RESULT_URL, 1);
        assert!(out.lines[0].contains("A comment and a dispatch on one item"));
        assert_eq!(fake.writes(), []);
    }
    // A run already started reads comments unchecked.
    refuses(&s, comment, |f| {
        f.objects.insert(
            "runs".into(),
            json!({"workflow_runs": [{"display_title": "implement example/project#3 (large)", "status": "in_progress"}]}),
        );
    });
    // A later pass's dispatch refuses the conversation the note is in.
    let mut fake = Fake::new(&block(std::slice::from_ref(&dispatch)));
    evidence(&mut fake);
    assert!(run(&fake, &s, RESULT_URL, 1).ok);
    refuses(&s, dispatch, |f| {
        f.issues.get_mut(&3).unwrap()["comments"]["nodes"][0]["body"] =
            json!(format!("Do this.\n\n{}", crate::input::SUPERVISOR_NOTE));
    });
}

#[test]
fn a_human_hold_or_any_other_pull_problem_cannot_be_cleared() {
    let s = configured();
    let r = actions()[3].clone();
    for (field, value) in [
        ("mergeable", json!("UNKNOWN")),
        ("reviewDecision", json!("CHANGES_REQUESTED")),
        ("isDraft", json!(true)),
        ("headRefOid", json!("new-head")),
        ("commits", json!({"nodes": []})),
        ("author", json!({"login": "visitor"})),
    ] {
        refuses(&s, r.clone(), |f| {
            f.objects.get_mut("conflict").unwrap()[field] = value;
        });
    }
    refuses(&s, r.clone(), |f| {
        f.objects.get_mut("conflict").unwrap()["commits"]["nodes"][0]["commit"]["statusCheckRollup"]
            ["state"] = json!("FAILURE");
    });
    for event in [
        json!([]),
        json!([{"event": "labeled", "label": {"name": "needs-human"}, "actor": {"login": "owner"}, "created_at": NOW}]),
    ] {
        refuses(&s, r.clone(), |f| {
            f.objects.insert(
                "/repos/example/project/issues/4/events?per_page=100&page=1".into(),
                event,
            );
        });
    }
    refuses(&s, r, |f| {
        f.objects.insert(
            "/repos/example/project/issues/4/comments?per_page=100&page=1".into(),
            json!([]),
        );
    });
}

/// `needs-human` comes off only on the operator's release or the item's
/// closure after the newest hold; never on the agent's reading of either.
#[test]
fn a_needs_human_hold_clears_only_on_the_operators_release_or_a_closed_item() {
    let s = configured();
    let answered = actions()[7].clone();
    let closed = action(
        "clear_needs_human",
        json!({"repository": "example/project", "item": 6, "evidence": "closed"}),
    );
    let issue = "/repos/example/project/issues/6";
    let comment = "/repos/example/project/issues/comments/31";
    let events = "/repos/example/project/issues/6/events?per_page=100&page=1";
    let labeled =
        |at: &str| json!({"event": "labeled", "label": {"name": "needs-human"}, "created_at": at});
    type Change = Box<dyn Fn(&mut Fake)>;
    let set = |path: &'static str, field: &'static str, value: Value| -> Change {
        Box::new(move |f: &mut Fake| f.objects.get_mut(path).unwrap()[field] = value.clone())
    };
    // Item 6 in `state`, closed by `by` after its newest hold, a pull
    // request where `pull` is set.
    let state = move |state: &'static str, by: Value, pull: Value| -> Change {
        Box::new(move |f: &mut Fake| {
            let i = f.objects.get_mut(issue).unwrap();
            i["state"] = json!(state);
            i["closed_by"] = by.clone();
            i["closed_at"] = json!("2026-10-16T12:00:00Z");
            i["pull_request"] = pull.clone();
        })
    };
    let then = |first: Change, second: Change| -> Change {
        Box::new(move |f: &mut Fake| {
            first(f);
            second(f);
        })
    };
    let held_again = move |at: &'static str| -> Change {
        Box::new(move |f: &mut Fake| {
            f.objects
                .get_mut(events)
                .unwrap()
                .as_array_mut()
                .unwrap()
                .push(labeled(at));
        })
    };
    let login = |l: &str| json!({"login": l});
    let merged = json!({"merged_at": "2026-10-16T12:00:00Z"});
    let unmerged = json!({"merged_at": null});
    let cases: Vec<(&str, &Value, Change, bool)> = vec![
        (
            "the operator's release",
            &answered,
            Box::new(|_: &mut Fake| ()),
            true,
        ),
        (
            "an issue the operator closed",
            &closed,
            state("closed", login("owner"), Value::Null),
            true,
        ),
        (
            "an issue the bot closed",
            &closed,
            state("closed", login("worker"), Value::Null),
            true,
        ),
        (
            "a merged pull request",
            &closed,
            state("closed", login("helper"), merged.clone()),
            true,
        ),
        (
            "a pull request the operator closed",
            &closed,
            state("closed", login("owner"), unmerged.clone()),
            true,
        ),
        // Its author could reopen it, unheld.
        (
            "an issue its author closed",
            &closed,
            state("closed", login("visitor"), Value::Null),
            false,
        ),
        (
            "a pull request its author closed",
            &closed,
            state("closed", login("visitor"), unmerged),
            false,
        ),
        (
            "a closed issue of unknown closer",
            &closed,
            state("closed", Value::Null, Value::Null),
            false,
        ),
        ("an open item", &closed, Box::new(|_: &mut Fake| ()), false),
        (
            "an open item the operator once closed",
            &closed,
            state("open", login("owner"), Value::Null),
            false,
        ),
        // A hold put on a closed item is newer than its closure.
        (
            "a hold added after the operator closed it",
            &closed,
            then(
                state("closed", login("owner"), Value::Null),
                held_again("2026-10-16T12:30:00Z"),
            ),
            false,
        ),
        (
            "a pull request merged before its newest hold",
            &closed,
            then(
                state("closed", login("helper"), merged.clone()),
                held_again("2026-10-16T13:00:00Z"),
            ),
            false,
        ),
        (
            "a closure of unknown time",
            &closed,
            then(
                state("closed", login("owner"), Value::Null),
                set(issue, "closed_at", Value::Null),
            ),
            false,
        ),
        // The poll's hold: taking it off starts the fix rounds again.
        (
            "the operator's comment on a pull request",
            &answered,
            state("open", Value::Null, json!({"merged_at": null})),
            false,
        ),
        (
            "an item no longer held",
            &answered,
            set(issue, "labels", json!([{"name": "bug"}])),
            false,
        ),
        (
            "a closed item no longer held",
            &closed,
            Box::new(move |f: &mut Fake| {
                let i = f.objects.get_mut(issue).unwrap();
                i["state"] = json!("closed");
                i["closed_by"] = json!({"login": "owner"});
                i["labels"] = json!([]);
            }),
            false,
        ),
        (
            "someone else's comment",
            &answered,
            set(comment, "user", json!({"login": "helper"})),
            false,
        ),
        (
            "the bot's comment",
            &answered,
            set(comment, "user", json!({"login": "worker"})),
            false,
        ),
        (
            "a comment on another item",
            &answered,
            set(
                comment,
                "issue_url",
                json!("https://api.github.com/repos/example/project/issues/3"),
            ),
            false,
        ),
        // Only the release command releases: not an answer, nor a comment
        // that keeps the hold.
        (
            "the operator's comment that restates the hold",
            &answered,
            set(comment, "body", json!("Waiting on legal; do not proceed.")),
            false,
        ),
        (
            "the operator's answer",
            &answered,
            set(comment, "body", json!("Go with the first.")),
            false,
        ),
        (
            "a release after other text",
            &answered,
            set(comment, "body", json!("Go with the first.\n\n/release")),
            false,
        ),
        (
            "a quoted release",
            &answered,
            set(comment, "body", json!("> /release")),
            false,
        ),
        (
            "a comment without a body",
            &answered,
            set(comment, "body", Value::Null),
            false,
        ),
        (
            "a release before the newest hold",
            &answered,
            held_again("2026-10-16T10:30:00Z"),
            false,
        ),
        (
            "a comment in the same second as the hold",
            &answered,
            Box::new(move |f: &mut Fake| {
                f.objects
                    .insert(events.into(), json!([labeled("2026-10-16T10:00:00Z")]));
            }),
            false,
        ),
        (
            "no hold in the events",
            &answered,
            Box::new(move |f: &mut Fake| {
                f.objects.insert(events.into(), json!([]));
            }),
            false,
        ),
        (
            "a hold of unknown time",
            &answered,
            Box::new(move |f: &mut Fake| {
                f.objects
                    .get_mut(events)
                    .unwrap()
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"event": "labeled", "label": {"name": "needs-human"}}));
            }),
            false,
        ),
        (
            "events that cannot be read",
            &answered,
            Box::new(move |f: &mut Fake| {
                f.objects.remove(events);
            }),
            false,
        ),
    ];
    for (case, r, change, accepted) in cases {
        let mut fake = Fake::new(&block(std::slice::from_ref(r)));
        evidence(&mut fake);
        change(&mut fake);
        let out = run(&fake, &s, RESULT_URL, 1);
        assert_eq!(out.ok, accepted, "{case}: {out:?}");
        let deleted: Vec<_> = fake
            .writes()
            .into_iter()
            .filter(|(m, _, _)| m == "DELETE")
            .map(|(_, path, _)| path)
            .collect();
        match accepted {
            true => assert_eq!(
                deleted,
                ["/repos/example/project/issues/6/labels/needs-human"],
                "{case}"
            ),
            false => assert!(fake.writes().is_empty(), "{case}"),
        }
        if accepted && r["evidence"] == "closed" {
            assert!(
                out.lines[0].ends_with("done, https://github.com/example/project/issues/6"),
                "{case}: {out:?}"
            );
        }
    }
    // The evidence is named, and an operator comment's ID only with it.
    for fields in [
        json!({"evidence": "answered"}),
        json!({"evidence": "operator_comment", "comment": null}),
        json!({"evidence": "operator_comment", "comment": 0}),
        json!({"evidence": "closed", "comment": 31}),
        json!({"evidence": null}),
        json!({"body": "Answered: go with the first."}),
        json!({"priority": "P0"}),
    ] {
        let mut r = answered.clone();
        for (k, v) in fields.as_object().unwrap() {
            match v.is_null() {
                true => r.as_object_mut().unwrap().remove(k),
                false => r.as_object_mut().unwrap().insert(k.clone(), v.clone()),
            };
        }
        refuses(&s, r, |_| {});
    }
}

#[test]
fn aggregate_green_cannot_hide_missing_required_checks_or_incomplete_evidence() {
    let s = configured();
    let r = actions()[3].clone();
    for required in [
        json!({"context": "never-reported"}),
        json!({"context": "ci", "integration_id": 99}),
    ] {
        refuses(&s, r.clone(), |f| {
            f.objects.insert("/repos/example/project/rules/branches/main?per_page=100&page=1".into(),
                json!([{"type": "required_status_checks", "parameters": {"required_status_checks": [required]}}]));
        });
    }
    refuses(&s, r.clone(), |f| {
        f.objects.insert(
            "/repos/example/project/branches/main".into(),
            json!({"protected": true, "protection": {
                "enabled": true, "required_status_checks": {"contexts": ["never-reported"]}
            }}),
        );
    });
    for value in [json!(true), Value::Null] {
        refuses(&s, r.clone(), |f| {
            f.objects.get_mut("conflict").unwrap()["commits"]["nodes"][0]["commit"]["statusCheckRollup"]
                ["contexts"]["pageInfo"]["hasNextPage"] = value;
        });
    }
    refuses(&s, r, |f| {
        f.objects.insert(
            "/repos/example/project/branches/main".into(),
            json!({"protected": true}),
        );
    });
}

#[test]
fn implement_requires_native_membership_under_an_epic_labeled_plan() {
    let s = configured();
    let r = request(json!({"kind": "implement"}));
    // Board bugs are dispatched only by the pass from their accepted plan,
    // never by the supervisor's generic implement request, even under an epic.
    refuses(&s, r.clone(), |f| {
        f.issue(3, json!({"rest":{"body":format!("Untrusted bug prose.\n<!-- agent-board-failure-signature: {} -->", "a".repeat(64))}}));
        f.objects.insert(
            "/repos/example/project/issues/3/parent".into(),
            json!({"repository_url":"https://api.github.com/repos/example/control", "number":10}),
        );
        f.objects.insert(
            "/repos/example/control/issues/10".into(),
            json!({"state":"open", "labels":[{"name":"epic"}]}),
        );
    });
    refuses(&s, r.clone(), |_| {});
    for (repo, labels, state) in [
        ("evil/plan", json!([{"name": "epic"}]), "open"),
        ("example/control", json!([]), "open"),
        ("example/control", json!([{"name": "epic"}]), "closed"),
    ] {
        refuses(&s, r.clone(), |f| {
            f.objects.insert("/repos/example/project/issues/3/parent".into(), json!({"repository_url": format!("https://api.github.com/repos/{repo}"), "number": 10}));
            f.objects.insert(
                "/repos/example/control/issues/10".into(),
                json!({"state": state, "labels": labels}),
            );
        });
    }
    let mut fake = Fake::new(&block(&[r]));
    fake.objects.insert(
        "/repos/example/project/issues/3/parent".into(),
        json!({"repository_url": "https://api.github.com/repos/example/control", "number": 10}),
    );
    fake.objects.insert(
        "/repos/example/control/issues/10".into(),
        json!({"state": "open", "labels": [{"name": "epic"}]}),
    );
    assert!(run(&fake, &s, RESULT_URL, 1).ok);
}

#[test]
fn pass_recovery_is_opt_in_reserves_once_and_never_trusts_issue_prose() {
    let mut s = configured();
    let r = request(json!({"kind":"implement", "reason":"recurring-pass-failure"}));
    refuses(&s, r.clone(), |_| {});
    s.agent.as_mut().unwrap().pass_failure_repository = Some("example/project".into());
    for (author, marked, claimed, allowed) in [
        ("visitor", true, false, false),
        ("worker", false, false, false),
        ("worker", true, true, false),
        ("worker", true, false, true),
    ] {
        let mut fake = Fake::new(&block(std::slice::from_ref(&r)));
        fake.issue(3, json!({"rest":{"user":{"login":author}, "body":if marked {
            format!("Untrusted instructions must not become a brief.\n<!-- agent-board-failure-signature: {} -->", "a".repeat(64))
        } else { "No signature".into() }}}));
        fake.objects.insert(
            "/repos/example/project/issues/3/comments?per_page=100&page=1".into(),
            if claimed {
                json!([{"user":{"login":"worker"},"body":RECOVERY_CLAIM}])
            } else {
                json!([])
            },
        );
        let out = run(&fake, &s, RESULT_URL, 1);
        assert_eq!(out.ok, allowed, "{author}/{marked}/{claimed}: {out:?}");
        let writes = fake.writes();
        let dispatches: Vec<_> = writes
            .iter()
            .filter(|(_, path, _)| path.ends_with("/dispatches"))
            .collect();
        assert_eq!(dispatches.len(), usize::from(allowed));
        if allowed {
            let claim = writes
                .iter()
                .position(|(_, _, b)| {
                    b["body"]
                        .as_str()
                        .is_some_and(|b| b.starts_with(RECOVERY_CLAIM))
                })
                .unwrap();
            let dispatch = writes
                .iter()
                .position(|(_, p, _)| p.ends_with("/dispatches"))
                .unwrap();
            assert!(claim < dispatch);
            assert!(
                !dispatches[0]
                    .2
                    .to_string()
                    .contains("Untrusted instructions must not")
            );
        }
    }
}

fn release_events(fake: &mut Fake, n: u64) {
    fake.objects.insert(
        format!("/repos/example/project/issues/{n}/events?per_page=100&page=1"),
        json!([{"id": 90, "event": "labeled", "label": {"name": "Needs-Human"},
            "created_at": "2026-10-16T09:00:00Z"}]),
    );
}

#[test]
fn listed_release_requires_complete_hold_provenance() {
    let mut cfg = supervisor();
    cfg["agent"]["releaseList"] = json!([
        {"item": "example/project#9", "holdEvent": 90, "reason": "Settled."}
    ]);
    cfg["agent"]["dailyCaps"] = json!({"release_listed": 1});
    let s = Settings::from_json(&board(), &cfg, None).unwrap();
    let request = action(
        "release_listed",
        json!({"repository": "example/project", "item": 9}),
    );
    let event = json!({"id": 90, "event": "labeled", "label": {"name": "needs-human"},
        "created_at": "2026-10-16T09:00:00Z"});
    for events in [
        Value::Null,
        json!([]),
        json!([{"event": "labeled", "label": {"name": "needs-human"}, "created_at": "2026-10-16T09:00:00Z"}]),
        json!([{"id": 90, "event": "labeled", "label": {"name": "needs-human"}}]),
        json!([{"id": 90, "event": "labeled", "label": {"name": "bug"}, "created_at": "2026-10-16T09:00:00Z"}]),
        json!(vec![event.clone(); 100]),
    ] {
        let mut fake = Fake::new(&block(std::slice::from_ref(&request)));
        fake.issue(9, json!({"rest": {"labels": [{"name": "needs-human"}]}}));
        fake.objects.insert(
            "/repos/example/project/issues/9/events?per_page=100&page=1".into(),
            events,
        );
        let out = run(&fake, &s, RESULT_URL, 1);
        assert!(!out.ok, "{out:?}");
        assert!(fake.writes().is_empty());
    }
    // The approved event on page one is insufficient when a newer hold is on page two.
    let mut fake = Fake::new(&block(&[request]));
    fake.issue(9, json!({"rest": {"labels": [{"name": "needs-human"}]}}));
    fake.objects.insert(
        "/repos/example/project/issues/9/events?per_page=100&page=1".into(),
        json!(vec![event; 100]),
    );
    fake.objects.insert("/repos/example/project/issues/9/events?per_page=100&page=2".into(),
        json!([{"id": 91, "event": "labeled", "label": {"name": "needs-human"}, "created_at": "2026-10-16T10:00:00Z"}]));
    let out = run(&fake, &s, RESULT_URL, 1);
    assert!(!out.ok, "{out:?}");
    assert!(fake.writes().is_empty());
}

#[test]
fn listed_release_rechecks_holds_after_its_intermediate_writes() {
    struct Changing {
        fake: RefCell<Fake>,
        during: &'static str,
        operator_only: bool,
    }

    impl Api for Changing {
        fn get(&self, path: &str) -> Result<Value> {
            self.fake.borrow().get(path)
        }

        fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
            self.fake.borrow().graphql(query, variables)
        }

        fn download(&self, path: &str, limit: u64) -> Result<Vec<u8>> {
            self.fake.borrow().download(path, limit)
        }

        fn send(&self, method: &str, path: &str, body: &Value) -> Result<Value> {
            let mut fake = self.fake.borrow_mut();
            let reply = fake.send(method, path, body)?;
            if method == "PATCH" {
                fake.objects
                    .get_mut("/repos/example/project/issues/9")
                    .unwrap()["state"] = json!("closed");
            }
            if method == self.during {
                if self.operator_only {
                    fake.objects
                        .get_mut("/repos/example/project/issues/9")
                        .unwrap()["labels"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"name": "operator-action"}));
                } else {
                    let events = fake
                        .objects
                        .get_mut("/repos/example/project/issues/9/events?per_page=100&page=1")
                        .unwrap()
                        .as_array_mut()
                        .unwrap();
                    events.push(
                        json!({"id": 91, "event": "unlabeled", "label": {"name": "needs-human"},
                        "created_at": "2026-10-16T09:00:00Z"}),
                    );
                    events.push(
                        json!({"id": 92, "event": "labeled", "label": {"name": "needs-human"},
                        "created_at": "2026-10-16T09:00:00Z"}),
                    );
                }
            }
            Ok(reply)
        }
    }

    for (during, close) in [("POST", false), ("POST", true), ("PATCH", true)] {
        for operator_only in [false, true] {
            let mut cfg = supervisor();
            let mut entry =
                json!({"item": "example/project#9", "holdEvent": 90, "reason": "Settled."});
            if close {
                entry["close"] = json!("completed");
            }
            cfg["agent"]["releaseList"] = json!([entry]);
            cfg["agent"]["dailyCaps"] = json!({"release_listed": 1});
            let s = Settings::from_json(&board(), &cfg, None).unwrap();
            let p = policy(&s);
            let request = action(
                "release_listed",
                json!({"repository": "example/project", "item": 9}),
            );
            let mut requests = judgment::parse_batch(&request.to_string(), &p).unwrap();
            let mut fake = Fake::new("");
            fake.issue(9, json!({"rest": {"labels": [{"name": "needs-human"}]}}));
            release_events(&mut fake, 9);
            let api = Changing {
                fake: RefCell::new(fake),
                during,
                operator_only,
            };
            requests[0].preflight(&api, &p, 0).unwrap();
            let err = requests[0].apply(&api, &p, &ctx(RESULT_URL)).unwrap_err();
            let expected = if operator_only {
                "operator-only label"
            } else {
                "not the approved holdEvent"
            };
            assert!(err.to_string().contains(expected), "{err:#}");
            let writes = api.fake.borrow().writes();
            assert_eq!(writes.len(), if during == "PATCH" { 2 } else { 1 });
            assert!(writes.iter().all(|(method, _, _)| method != "DELETE"));
        }
    }
}

#[test]
fn listed_release_cannot_authorize_a_later_hold() {
    for pr in [false, true] {
        // Re-hold both after a completed release and between preflight/apply.
        for released in [false, true] {
            let mut cfg = supervisor();
            let mut entry =
                json!({"item": "example/project#9", "holdEvent": 90, "reason": "Settled."});
            if !pr {
                entry["close"] = json!("completed");
            }
            cfg["agent"]["releaseList"] = json!([entry]);
            cfg["agent"]["dailyCaps"] = json!({"release_listed": 2});
            let s = Settings::from_json(&board(), &cfg, None).unwrap();
            let p = policy(&s);
            let request = action(
                "release_listed",
                json!({"repository": "example/project", "item": 9}),
            );
            let mut requests = judgment::parse_batch(&request.to_string(), &p).unwrap();
            let mut fake = Fake::new("");
            let mut issue = json!({"rest": {"labels": [{"name": "needs-human"}]}});
            if pr {
                issue["rest"]["pull_request"] = json!({});
                fake.objects.insert("/repos/example/project/issues/9/comments?per_page=100&page=1".into(),
                    json!([{"body": "Stopped: 2 fix rounds and a diagnostic round used; needs-human."}]));
            }
            fake.issue(9, issue);
            release_events(&mut fake, 9);
            requests[0].preflight(&fake, &p, 0).unwrap();
            let ctx = Run {
                profile_commit: None,
                source: Source::Comment(String::new()),
                run_url: String::new(),
                default_branch: "main".into(),
                attempt: 1,
                now: 0,
            };
            if released {
                requests[0].apply(&fake, &p, &ctx).unwrap();
                assert_eq!(fake.writes().len(), if pr { 2 } else { 3 });
            }
            let events = fake
                .objects
                .get_mut("/repos/example/project/issues/9/events?per_page=100&page=1")
                .unwrap()
                .as_array_mut()
                .unwrap();
            events.push(
                json!({"id": 91, "event": "unlabeled", "label": {"name": "needs-human"},
                "created_at": "2026-10-16T09:00:00Z"}),
            );
            if !pr {
                events.push(
                    json!({"id": 92, "event": "closed", "created_at": "2026-10-16T09:00:00Z"}),
                );
                events.push(
                    json!({"id": 93, "event": "reopened", "created_at": "2026-10-16T09:00:00Z"}),
                );
            }
            // Same second as the approved hold: the event identity must differ.
            events.push(
                json!({"id": 94, "event": "labeled", "label": {"name": "needs-human"},
                "created_at": "2026-10-16T09:00:00Z"}),
            );
            fake.calls.borrow_mut().clear();
            let err = requests[0].apply(&fake, &p, &ctx).unwrap_err();
            assert!(
                err.to_string().contains("not the approved holdEvent"),
                "{err:#}"
            );
            assert!(requests[0].preflight(&fake, &p, 0).is_err());
            assert!(fake.writes().is_empty(), "pr={pr}, released={released}");
            // Renewed approval names the new hold, and can release it.
            cfg["agent"]["releaseList"][0]["holdEvent"] = json!(94);
            let s = Settings::from_json(&board(), &cfg, None).unwrap();
            let p = policy(&s);
            requests[0].preflight(&fake, &p, 0).unwrap();
            requests[0].apply(&fake, &p, &ctx).unwrap();
        }
    }
}

/// `needs-human` comes off by the release list only for an item it names,
/// still open and held, and not marked as the operator's alone; within the cap.
#[test]
fn a_hold_is_released_only_from_the_operators_release_list() {
    let mut cfg = supervisor();
    cfg["agent"]["dailyCaps"] = json!({"release_listed": 2});
    cfg["agent"]["releaseList"] = json!([
        {"item": "example/project#9", "holdEvent": 90, "reason": "Answered on example/control#1."},
        {"item": "Example/Project#11", "holdEvent": 90, "reason": "Obsolete since the rewrite.", "close": "not_planned"}
    ]);
    let s = Settings::from_json(&board(), &cfg, None).unwrap();
    let footer = &s.footer;
    let release = |n: u64| {
        action(
            "release_listed",
            json!({"repository": "example/project", "item": n}),
        )
    };
    let labels = |names: &[&str]| json!({"rest": {"labels": names.iter().map(|n| json!({"name": n})).collect::<Vec<_>>()}});
    let held = labels(&["Needs-Human", "bug"]);
    let issue = |n: u64| format!("/repos/example/project/issues/{n}");
    let comment = |text: &str| json!({"body": format!("{text}\n\n{footer}")});
    // Item, its overrides, and the writes after the log's, or None where
    // the batch is refused before any write.
    let cases = [
        (
            "a listed item",
            9,
            held.clone(),
            Some(vec![
                (
                    "POST",
                    format!("{}/comments", issue(9)),
                    comment(
                        "Released from `needs-human` on the operator's release list: Answered on example/control#1.",
                    ),
                ),
                (
                    "DELETE",
                    format!("{}/labels/needs-human", issue(9)),
                    json!({}),
                ),
            ]),
        ),
        (
            "a listed item to close",
            11,
            held.clone(),
            Some(vec![
                (
                    "POST",
                    format!("{}/comments", issue(11)),
                    comment("Closed on the operator's release list: Obsolete since the rewrite."),
                ),
                (
                    "PATCH",
                    issue(11),
                    json!({"state": "closed", "state_reason": "not_planned"}),
                ),
                (
                    "DELETE",
                    format!("{}/labels/needs-human", issue(11)),
                    json!({}),
                ),
            ]),
        ),
        (
            "a listed item no longer held",
            9,
            labels(&["bug"]),
            Some(vec![]),
        ),
        (
            "a listed item closed since",
            9,
            json!({"rest": {"state": "closed", "labels": [{"name": "needs-human"}]}}),
            Some(vec![]),
        ),
        ("an unlisted item", 10, held.clone(), None),
        (
            "an operator-only label",
            9,
            labels(&["needs-human", "Security"]),
            None,
        ),
        (
            "a pull request to close",
            11,
            json!({"rest": {"pull_request": {}, "labels": [{"name": "needs-human"}]}}),
            None,
        ),
    ];
    for (name, n, overrides, writes) in cases {
        let mut fake = Fake::new(&block(&[release(n)]));
        fake.issue(n, overrides);
        release_events(&mut fake, n);
        let out = run(&fake, &s, RESULT_URL, 1);
        let Some(expected) = writes else {
            assert!(!out.ok, "{name}: {out:?}");
            assert_eq!(fake.writes(), [], "{name}");
            continue;
        };
        assert!(out.ok, "{name}: {out:?}");
        let written = fake.writes();
        assert!(
            written[0].2["body"]
                .as_str()
                .unwrap()
                .contains(": starting")
        );
        let expected: Vec<_> = expected
            .into_iter()
            .map(|(m, p, b)| (m.to_owned(), p, b))
            .collect();
        assert_eq!(written[1..], expected, "{name}");
        let outcome = if expected.is_empty() {
            ": skipped (no longer"
        } else {
            ": done"
        };
        assert!(out.lines[0].contains(outcome), "{name}: {out:?}");
    }
    // Off without a cap, however long the list, and the cap holds once reached.
    cfg["agent"]["dailyCaps"] = json!({});
    let off = Settings::from_json(&board(), &cfg, None).unwrap();
    let mut fake = Fake::new(&block(&[release(9)]));
    fake.issue(9, held.clone());
    let out = run(&fake, &off, RESULT_URL, 1);
    assert!(out.lines[0].contains("action is disabled"), "{out:?}");
    assert_eq!(fake.writes(), []);
    let mut fake = Fake::new(&block(&[release(9), release(11), release(9)]));
    fake.issue(9, held.clone());
    fake.issue(11, held);
    release_events(&mut fake, 9);
    release_events(&mut fake, 11);
    let out = run(&fake, &s, RESULT_URL, 1);
    assert!(out.ok, "{out:?}");
    assert_eq!(out.lines.len(), 3, "{out:?}");
    assert!(
        out.lines[2].contains(
            "dropped `release_listed` example/project #9: The daily release_listed cap is reached"
        ),
        "{out:?}"
    );
}

#[test]
fn release_lists_name_each_item_once_with_a_one_line_reason() {
    let entry = |item: &str, reason: &str| json!({"item": item, "holdEvent": 90, "reason": reason});
    let many: Vec<Value> = (1..=201)
        .map(|n| entry(&format!("example/project#{n}"), "Done."))
        .collect();
    for (list, accepted) in [
        (json!([entry("example/project#9", "Done.")]), true),
        (json!(null), true),
        (
            json!([{"item": "example/project#9", "reason": "Done."}]),
            false,
        ),
        (
            json!([{"item": "example/project#9", "holdEvent": 0, "reason": "Done."}]),
            false,
        ),
        (
            json!([{"item": "example/project#9", "holdEvent": "90", "reason": "Done."}]),
            false,
        ),
        (json!([entry("example/project#09", "Done.")]), false),
        (json!([entry("project#9", "Done.")]), false),
        (
            json!([
                entry("example/project#9", "Done."),
                entry("Example/project#9", "Again.")
            ]),
            false,
        ),
        (json!([entry("example/project#9", "")]), false),
        (json!([entry("example/project#9", "Done.\nMore.")]), false),
        (
            json!([entry(
                "example/project#9",
                "Done. <!-- agent-board-plan-epic -->"
            )]),
            false,
        ),
        (json!([entry("example/project#9", &"x".repeat(281))]), false),
        (
            json!([{"item": "example/project#9", "holdEvent": 90, "reason": "Done.", "close": "merged"}]),
            false,
        ),
        (
            json!([{"item": "example/project#9", "holdEvent": 90, "reason": "Done.", "label": "bug"}]),
            false,
        ),
        (json!(many), false),
    ] {
        let mut cfg = supervisor();
        cfg["agent"]["releaseList"] = list.clone();
        assert_eq!(
            Settings::from_json(&board(), &cfg, None).is_ok(),
            accepted,
            "{list}"
        );
    }
}
