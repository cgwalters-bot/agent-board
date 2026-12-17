//! `redispatch_lost` and `record_decision` through the executor.
use super::*;

const RUN: &str = "https://github.com/example/control/actions/runs/40";
const PLAN: &str = "https://github.com/example/project/issues/3#issuecomment-50";
const PLAN_ID: &str = "50@2026-10-16T09:00:00Z";
const RECORD: &str = "/repos/example/project/issues/comments/51";
const SOURCE: &str = "https://github.com/example/project/issues/5#issuecomment-77";
const DECISIONS: &str = "/repos/example/project/issues/9/comments?per_page=100&page=1";

/// A pass configuration that does not rerun failed runs itself.
const PASS_CONFIG: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/pass/config.json"
);

/// The executor with both requests' caps set, `kinds` admitted and the
/// pass's configuration read.
fn enabled(kinds: &[&str]) -> Settings {
    let mut cfg = supervisor();
    cfg["agent"]["kinds"] = json!(kinds);
    cfg["agent"]["dailyCaps"] = json!({"redispatch_lost": 1, "record_decision": 1, "comment": 1});
    let mut s = Settings::from_json(&board(), &cfg, None).unwrap();
    s.agent.as_mut().unwrap().pass_config = Some(PASS_CONFIG.into());
    s
}

fn node(id: u64, body: &str, at: &str) -> Value {
    json!({"url": format!("https://github.com/example/project/issues/3#issuecomment-{id}"),
        "body": body, "author": {"login": "worker"}, "createdAt": at, "lastEditedAt": null, "editor": null})
}

fn plan_node(id: u64, at: &str) -> Value {
    kind_plan(id, at, "implement")
}

fn kind_plan(id: u64, at: &str, kind: &str) -> Value {
    let plan = json!({"schema": "agent-board/job-plan/v1", "repo": "example/project", "item": 3,
        "kind": kind, "runner": "hosted", "pool": "large", "brief": "Do the slice."});
    node(id, &crate::plan::plan_body("A plan.", &plan), at)
}

fn record_node(run: &str) -> Value {
    node(
        51,
        &format!(
            "<!-- agent-board-dispatch: {PLAN_ID} -->\nDispatched the plan in {PLAN}: [run]({run})."
        ),
        "2026-10-16T09:05:00Z",
    )
}

const RUN_PATH: &str = "/repos/example/control/actions/runs/40";
const JOBS_PATH: &str = "/repos/example/control/actions/runs/40/jobs?per_page=100";
/// The annotations of tracker's run 50032401913's agent job, and their first
/// page.
const NOTES: &str = "/repos/example/control/check-runs/154236470849/annotations?per_page=100";
const NOTES_PATH: &str =
    "/repos/example/control/check-runs/154236470849/annotations?per_page=100&page=1";
const CANCELLED_NOTES: &str =
    "/repos/example/control/check-runs/111/annotations?per_page=100&page=1";
const LOG_PATH: &str = "/repos/example/control/actions/jobs/111/logs";
const TASKS_PATH: &str = "/repos/example/control/actions/runs/40/artifacts?per_page=100";
const TASK_ZIP: &str = "/repos/example/control/actions/artifacts/41/zip";

/// GitHub's record of two runs whose hosted runner it lost once the agent
/// had started, as `example/control`'s: tracker's dispatch run 50032401913,
/// its jobs and its agent job's annotations, and the agent job of review's
/// run 50039554551, attempt 4, and its annotations. The cancelled replay
/// uses the full dispatch job list, with the shutdown evidence from the
/// cancelled runs below and a cancelled status-comment job.
fn lost_runs() -> Value {
    let text = include_str!("../../../../../fixtures/supervise/lost-runs.json")
        .replace("cgwalters-forge/tracker", "example/control")
        .replace("cgwalters-forge/review", "example/control");
    serde_json::from_str(&text).unwrap()
}

/// The job named `name` of the run's jobs.
fn job<'f>(fake: &'f mut Fake, name: &str) -> &'f mut Value {
    let jobs = fake.objects.get_mut(JOBS_PATH).unwrap()["jobs"]
        .as_array_mut()
        .unwrap();
    jobs.iter_mut().find(|j| j["name"] == name).unwrap()
}

/// The agent's step of the run's agent job.
fn agent_step(fake: &mut Fake) -> &mut Value {
    let steps = job(fake, "run / agent / agent")["steps"]
        .as_array_mut()
        .unwrap();
    let step = |s: &&mut Value| s["name"] == crate::pass::starts::AGENT_STEP;
    steps.iter_mut().find(step).unwrap()
}

/// Run 40 as tracker's runs 49979100107 and 50004210421 ended: cancelled
/// after the runner stopped the agent's step, and logged its shutdown.
fn stopped(fake: &mut Fake) {
    let cancelled = &lost_runs()["cancelled"];
    for (path, field) in [
        (RUN_PATH, "run"),
        (JOBS_PATH, "jobs"),
        (CANCELLED_NOTES, "annotations"),
        (LOG_PATH, "log"),
    ] {
        fake.objects.insert(path.into(), cancelled[field].clone());
    }
}

/// Run 40 with review's lost agent job in place of tracker's, as dispatch
/// names it: its agent's step failed, and GitHub left its last step in
/// progress.
fn review_agent(fake: &mut Fake) {
    let review = &lost_runs()["review"];
    let mut agent = review["agent"].clone();
    agent["name"] = json!("run / agent / agent");
    let check = agent["id"].as_u64().unwrap();
    *job(fake, "run / agent / agent") = agent;
    fake.objects.insert(
        format!("/repos/example/control/check-runs/{check}/annotations?per_page=100&page=1"),
        review["annotations"].clone(),
    );
}

/// Implement run 40 on example/project#3, whose hosted runner GitHub lost
/// once the agent had started, with the jobs and annotations of tracker's
/// run 50032401913, as the one record of the issue's newest plan names it.
fn lost(requests: &[Value]) -> Fake {
    let mut fake = Fake::new(&block(requests));
    fake.objects.insert(
        RUN_PATH.into(),
        // GitHub's `name` is the run name, as `display_title`.
        json!({"id": 40, "name": "implement example/project#3 (large)", "display_title": "implement example/project#3 (large)",
            "repository": {"full_name": "example/control"}, "path": ".github/workflows/dispatch.yml",
            "event": "workflow_dispatch", "status": "completed", "conclusion": "failure", "run_attempt": 1}),
    );
    let tracker = &lost_runs()["tracker"];
    fake.objects
        .insert(JOBS_PATH.into(), tracker["jobs"].clone());
    fake.objects
        .insert(NOTES_PATH.into(), tracker["annotations"].clone());
    fake.objects.insert(
        TASKS_PATH.into(),
        json!({"total_count": 3, "artifacts": [
            {"id": 42, "name": "dispatch-implement-agentic-job-binary", "workflow_run": {"id": 40}, "expired": false},
            {"id": 41, "name": "dispatch-implement-task", "workflow_run": {"id": 40}, "expired": false},
            {"id": 43, "name": "dispatch-implement-agentic-job-policy", "workflow_run": {"id": 40}, "expired": false}]}),
    );
    task(
        &mut fake,
        "Profile: implement.\nOperator task:\nDo the slice.",
    );
    fake.issue(
        3,
        json!({"graph": {"comments": {"pageInfo": {"hasNextPage": false},
            "nodes": [plan_node(50, "2026-10-16T09:00:00Z"), record_node(RUN)]}}}),
    );
    // Its approved epic, as any implement dispatch needs.
    fake.objects.insert(
        "/repos/example/project/issues/3/parent".into(),
        json!({"repository_url": "https://api.github.com/repos/example/control", "number": 10}),
    );
    fake.objects.insert(
        "/repos/example/control/issues/10".into(),
        json!({"state": "open", "labels": [{"name": "epic"}]}),
    );
    fake
}

/// Run 40's task artifact, as its target job uploads it.
fn task(fake: &mut Fake, text: &str) {
    let zip = crate::cost::tests::zip(&[("task.md", text.as_bytes(), true)]);
    fake.objects.insert(TASK_ZIP.into(), json!(zip));
}

/// Issue 3's comments as GraphQL reads them.
fn comments(fake: &mut Fake, nodes: Vec<Value>) {
    fake.issues.get_mut(&3).unwrap()["comments"]["nodes"] = json!(nodes);
}

fn redispatch() -> Value {
    json!({"type": "supervisor_action", "action": "redispatch_lost",
        "repository": "example/project", "item": 3, "run": 40})
}

const NEXT_RUN: u64 = 44;
const NEXT_RECORD: u64 = 52;
const DISPATCH: &str = "/repos/example/control/actions/workflows/dispatch.yml/dispatches";

/// Replay GitHub's dispatch and receipt responses against the same issue.
struct PlanDispatch<'a>(&'a Fake);

impl crate::github::Transport for PlanDispatch<'_> {
    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        self.0.graphql(query, variables)
    }
}

impl crate::poll::Rest for PlanDispatch<'_> {
    fn get(&self, url: &str, _: Option<(&str, &str)>) -> Result<crate::poll::RestResponse> {
        bail!("Unexpected dispatch read: {url}");
    }

    fn send(&self, method: &str, url: &str, body: &Value) -> Result<(u16, Value)> {
        let path = url.strip_prefix("https://api.github.com").unwrap();
        self.0.send(method, path, body)?;
        match (method, path) {
            ("POST", "/repos/example/project/issues/3/comments") => Ok((
                201,
                json!({
                    "id": NEXT_RECORD,
                    "html_url": format!("https://github.com/example/project/issues/3#issuecomment-{NEXT_RECORD}"),
                }),
            )),
            ("POST", DISPATCH) => Ok((200, json!({"workflow_run_id": NEXT_RUN}))),
            ("PATCH", path)
                if path == format!("/repos/example/project/issues/comments/{NEXT_RECORD}") =>
            {
                Ok((200, json!({"id": NEXT_RECORD})))
            }
            _ => bail!("Unexpected dispatch write: {method} {path}"),
        }
    }
}

#[test]
fn a_lost_run_gives_its_plan_back_to_the_pass_once() {
    let s = enabled(&["implement"]);
    let mut first = lost(&[redispatch()]);
    stopped(&mut first);
    let outcome = run(&first, &s, RESULT_URL, 1);
    assert!(outcome.ok, "{outcome:?}");
    let writes = first.writes();
    // The reservation and the record's release, with no rerun.
    assert_eq!(writes.len(), 2, "{writes:?}");
    assert_eq!(
        (writes[1].0.as_str(), writes[1].1.as_str()),
        ("PATCH", RECORD)
    );
    let nodes = first.issues.get_mut(&3).unwrap()["comments"]["nodes"]
        .as_array_mut()
        .unwrap();
    nodes[1]["body"] = writes[1].2["body"].clone();
    nodes[1]["lastEditedAt"] = json!(NOW);
    nodes[1]["editor"] = json!({"login": "worker"});

    first.calls.borrow_mut().clear();
    let client = PlanDispatch(&first);
    let started = crate::plan::dispatch_with(
        &client,
        &client,
        &board_core::ItemRef {
            host: "github.com".into(),
            repository: "example/project".into(),
            number: 3,
        },
        &["owner", "worker"],
        &crate::plan::Target {
            caller: "example/control".into(),
            workflow: "dispatch.yml".into(),
            git_ref: "main".into(),
        },
        (
            0,
            None,
            None,
            crate::plan::Scheduled {
                plan: Some(PLAN_ID),
                ..Default::default()
            },
        ),
    )
    .unwrap();
    assert_eq!(
        started.run,
        Some(format!(
            "https://github.com/example/control/actions/runs/{NEXT_RUN}"
        ))
    );
    let writes = first.writes();
    let [_, (post, dispatch, inputs), (patch, receipt, body)] = writes.as_slice() else {
        panic!("Expected a claim, dispatch and receipt: {writes:?}");
    };
    assert_eq!((post.as_str(), dispatch.as_str()), ("POST", DISPATCH));
    assert_eq!(inputs["inputs"]["item"], "3");
    assert_eq!(
        (patch.as_str(), receipt.as_str()),
        ("PATCH", "/repos/example/project/issues/comments/52")
    );

    // The new run lost its runner too. Read the same plan, the edited old
    // receipt and the new receipt produced by dispatch, not a second plan.
    let mut request = redispatch();
    request["run"] = json!(NEXT_RUN);
    let mut second = lost(&[request]);
    second.issues = first.issues;
    let nodes = second.issues.get_mut(&3).unwrap()["comments"]["nodes"]
        .as_array_mut()
        .unwrap();
    let mut new_record = node(NEXT_RECORD, body["body"].as_str().unwrap(), NOW);
    new_record["lastEditedAt"] = json!(NOW);
    new_record["editor"] = json!({"login": "worker"});
    nodes.push(new_record);
    second.objects.get_mut(RUN_PATH).unwrap()["id"] = json!(NEXT_RUN);
    for artifact in second.objects.get_mut(TASKS_PATH).unwrap()["artifacts"]
        .as_array_mut()
        .unwrap()
    {
        artifact["workflow_run"]["id"] = json!(NEXT_RUN);
    }
    task(&mut second, inputs["inputs"]["task"].as_str().unwrap());
    for path in [RUN_PATH, JOBS_PATH, TASKS_PATH] {
        let value = second.objects.remove(path).unwrap();
        second.objects.insert(
            path.replace("/runs/40", &format!("/runs/{NEXT_RUN}")),
            value,
        );
    }
    let refused = run(&second, &s, RESULT_URL, 1);
    assert!(!refused.ok && second.writes().is_empty(), "{refused:?}");

    // Only the earlier release blocks the otherwise eligible second loss.
    second.issues.get_mut(&3).unwrap()["comments"]["nodes"]
        .as_array_mut()
        .unwrap()
        .remove(1);
    let eligible = run(&second, &s, RESULT_URL, 1);
    assert!(eligible.ok, "{eligible:?}");
    assert!(
        second
            .writes()
            .iter()
            .any(|(method, path, _)| method == "PATCH" && path == receipt)
    );

    // Off unless its cap is set.
    let off = Settings::from_json(&board(), &supervisor(), None).unwrap();
    let fake = lost(&[redispatch()]);
    let refused = run(&fake, &off, RESULT_URL, 1);
    assert!(!refused.ok && fake.writes().is_empty(), "{refused:?}");
}

#[test]
fn a_recovery_needs_the_live_admission_and_positive_evidence() {
    type Change = fn(&mut Fake, &mut Settings);
    let cases: &[(&str, Change, &str)] = &[
        (
            "the kind is no longer the supervisor's to dispatch",
            |_, s| s.agent.as_mut().unwrap().kinds = vec!["triage".into()],
            "Kind outside supervisor policy",
        ),
        (
            "its epic is no longer approved",
            |f, _| {
                f.objects
                    .get_mut("/repos/example/control/issues/10")
                    .unwrap()["labels"] = json!([]);
            },
            "Parent is not an approved epic",
        ),
        (
            "the apply job had started",
            |f, _| {
                let apply = job(f, "run / apply / apply");
                apply["conclusion"] = json!("failure");
                apply["steps"] =
                    json!([{"name": "Set up job", "status": "completed", "conclusion": "success"}]);
            },
            "A job that publishes outputs had started",
        ),
        (
            "a publishing job lists no steps but ran",
            |f, _| job(f, "run / submit")["conclusion"] = json!("success"),
            "A job that publishes outputs had started",
        ),
        (
            "a cancelled job of unknown effect",
            |f, _| {
                stopped(f);
                job(f, "run / apply / conclude")["name"] = json!("run / publish");
            },
            "The run has a job of unknown effect",
        ),
        (
            "a publishing job started before being cancelled",
            |f, _| {
                stopped(f);
                let steps = job(f, "run / apply / conclude")["steps"].clone();
                let apply = job(f, "run / apply / apply");
                apply["conclusion"] = json!("cancelled");
                apply["steps"] = steps;
            },
            "A job that publishes outputs had started",
        ),
        (
            "the agent's step never started: the pass's own to release",
            |f, _| agent_step(f)["conclusion"] = json!("skipped"),
            "The agent's step did not start and fail",
        ),
        (
            "the agent's step was still queued",
            |f, _| {
                *agent_step(f) = json!({"name": crate::pass::starts::AGENT_STEP,
                "status": "queued", "conclusion": null})
            },
            "The agent's step did not start and fail",
        ),
        (
            "the agent's step was left in progress: the pass reruns that",
            |f, _| {
                review_agent(f);
                *agent_step(f) = json!({"name": crate::pass::starts::AGENT_STEP,
                "status": "in_progress", "conclusion": null})
            },
            "The agent's step did not start and fail",
        ),
        (
            "a later page of annotations says agentic-job's run ended on its own",
            |f, _| {
                let warning =
                    json!({"annotation_level": "warning", "message": "Node 20 is deprecated"});
                f.objects
                    .get_mut(NOTES_PATH)
                    .unwrap()
                    .as_array_mut()
                    .unwrap()
                    .extend(vec![warning; 99]);
                f.objects.insert(
                    format!("{NOTES}&page=2"),
                    json!([{"annotation_level": "failure", "message": "agentic-job run ended with exit state 1"}]),
                );
            },
            "No evidence that GitHub lost the agent job's runner",
        ),
        (
            "more annotations than are read",
            |f, _| {
                let warning =
                    json!({"annotation_level": "warning", "message": "Node 20 is deprecated"});
                for page in 1..=10 {
                    let mut notes = vec![warning.clone(); 100];
                    if page == 1 {
                        notes[0] = f.objects[NOTES_PATH][0].clone();
                    }
                    f.objects
                        .insert(format!("{NOTES}&page={page}"), json!(notes));
                }
            },
            "The agent job's annotations: more than 1000 to check",
        ),
        (
            "another job failed",
            |f, _| job(f, "run / check")["conclusion"] = json!("failure"),
            "A job of the run other than the agent's did not succeed",
        ),
        (
            "agentic-job's run ended on its own as well",
            |f, _| {
                f.objects.get_mut(NOTES_PATH).unwrap().as_array_mut().unwrap().push(
                    json!({"annotation_level": "failure", "message": "agentic-job run ended with exit state 1"}),
                );
            },
            "No evidence that GitHub lost the agent job's runner",
        ),
        (
            "a person cancelled the run, as in tracker's run 49990584540",
            |f, _| {
                stopped(f);
                agent_step(f)["conclusion"] = json!("cancelled");
                f.objects.insert(
                    CANCELLED_NOTES.into(),
                    json!([{"annotation_level": "failure", "message": "The run was canceled by @someone."},
                        {"annotation_level": "failure", "message": "The operation was canceled."}]),
                );
            },
            "The agent's step did not start and fail",
        ),
        (
            "a cancel said so beside a stopped step",
            |f, _| {
                stopped(f);
                f.objects.get_mut(CANCELLED_NOTES).unwrap().as_array_mut().unwrap().push(
                    json!({"annotation_level": "failure", "message": "The run was canceled by @someone."}),
                );
            },
            "No evidence that GitHub lost the agent job's runner",
        ),
        (
            "a stopped step whose log says no shutdown",
            |f, _| {
                stopped(f);
                let log = f.objects.get_mut(LOG_PATH).unwrap();
                *log = json!(
                    log.as_str()
                        .unwrap()
                        .replace("The runner has received", "The step received")
                );
            },
            "No evidence that GitHub lost the agent job's runner",
        ),
        (
            "a stopped step in a run that failed",
            |f, _| {
                stopped(f);
                job(f, "run / apply / conclude")["conclusion"] = json!("skipped");
                f.objects.get_mut(RUN_PATH).unwrap()["conclusion"] = json!("failure");
            },
            "The agent's step did not start and fail",
        ),
        (
            "the plan is not an implement plan",
            |f, _| {
                comments(
                    f,
                    vec![
                        kind_plan(50, "2026-10-16T09:00:00Z", "research"),
                        record_node(RUN),
                    ],
                );
                let path = "/repos/example/control/actions/runs/40";
                f.objects.get_mut(path).unwrap()["display_title"] =
                    json!("research example/project#3 (large)");
            },
            "Only a hosted implement plan's own run is recovered",
        ),
        (
            "the run was a batch's, whose primary record reads as a single one",
            |f, _| {
                let batched = format!(
                    "Operator task:\nDo the slice.\n\n---\n\n{}\n\n## example/project#4\n\nAnd this.",
                    crate::batch::BATCHED_RUN
                );
                task(f, &batched);
            },
            "The run was a batch's, as its task says",
        ),
        (
            "the run's task expired",
            |f, _| {
                f.objects.get_mut(TASKS_PATH).unwrap()["artifacts"][1]["expired"] = json!(true);
            },
            "The run's task could not be read",
        ),
        (
            "the run's artifacts were not all listed",
            |f, _| f.objects.get_mut(TASKS_PATH).unwrap()["total_count"] = json!(4),
            "The run's artifacts could not all be read",
        ),
        (
            "no pass configuration says the pass does not rerun a failed run",
            |_, s| s.agent.as_mut().unwrap().pass_config = None,
            "A failed run is recovered only where agent.passConfig",
        ),
        (
            "someone else edited the record",
            |f, _| {
                let mut record = record_node(RUN);
                record["lastEditedAt"] = json!("2026-10-16T09:10:00Z");
                record["editor"] = json!({"login": "owner"});
                comments(f, vec![plan_node(50, "2026-10-16T09:00:00Z"), record]);
            },
            "The newest plan's record does not name this run",
        ),
        (
            "the run succeeded",
            |f, _| f.objects.get_mut(RUN_PATH).unwrap()["conclusion"] = json!("success"),
            "The run did not end unfinished on its first and only attempt",
        ),
        (
            "the operator held the issue since",
            |f, _| {
                f.objects
                    .get_mut("/repos/example/project/issues/3")
                    .unwrap()["labels"] = json!([{"name": "needs-human"}]);
            },
            "The issue is the operator's or held",
        ),
        (
            "another run is in flight on it",
            |f, _| {
                f.objects.insert(
                    "runs".into(),
                    json!({"workflow_runs": [{"display_title": "implement example/project#3 (large)"}]}),
                );
            },
            "The issue has a run in flight",
        ),
        (
            "no annotation says the runner was lost",
            |f, _| {
                f.objects.insert(
                    NOTES_PATH.into(),
                    json!([{"annotation_level": "failure", "message": "Process completed with exit code 1."}]),
                );
            },
            "No evidence that GitHub lost the agent job's runner",
        ),
        (
            "the jobs were not all read",
            |f, _| f.objects.get_mut(JOBS_PATH).unwrap()["total_count"] = json!(19),
            "The run's jobs could not all be read",
        ),
        (
            "the run was rerun",
            |f, _| f.objects.get_mut(RUN_PATH).unwrap()["run_attempt"] = json!(2),
            "The run did not end unfinished on its first and only attempt",
        ),
        (
            "the run is another workflow's",
            |f, _| {
                let path = "/repos/example/control/actions/runs/40";
                f.objects.get_mut(path).unwrap()["path"] = json!(".github/workflows/other.yml");
            },
            "The run is not one of the configured dispatch workflow",
        ),
        (
            "the run is on another issue",
            |f, _| {
                let path = "/repos/example/control/actions/runs/40";
                f.objects.get_mut(path).unwrap()["display_title"] =
                    json!("research example/project#4 (large)");
            },
            "The run is not a dispatch on this issue",
        ),
        (
            "a newer plan superseded the one dispatched",
            |f, _| {
                comments(
                    f,
                    vec![
                        plan_node(50, "2026-10-16T09:00:00Z"),
                        record_node(RUN),
                        plan_node(52, "2026-10-16T10:00:00Z"),
                    ],
                )
            },
            "The newest plan has no single dispatch record",
        ),
        (
            "the record names another run",
            |f, _| {
                comments(
                    f,
                    vec![
                        plan_node(50, "2026-10-16T09:00:00Z"),
                        record_node("https://github.com/example/control/actions/runs/41"),
                    ],
                )
            },
            "The newest plan's record does not name this run",
        ),
    ];
    for (why, change, error) in cases {
        let mut s = enabled(&["implement"]);
        let mut fake = lost(&[redispatch()]);
        change(&mut fake, &mut s);
        let outcome = run(&fake, &s, RESULT_URL, 1);
        assert!(
            !outcome.ok && outcome.lines[0].contains(error),
            "{why}: {outcome:?}"
        );
        assert!(fake.writes().is_empty(), "{why}");
    }

    // With `reruns` the pass reruns a failed run itself; a cancelled one it
    // does not.
    let pass = tempfile::NamedTempFile::new().unwrap();
    let mut config: Value =
        serde_json::from_str(&std::fs::read_to_string(PASS_CONFIG).unwrap()).unwrap();
    config["reruns"] = json!(true);
    std::fs::write(pass.path(), config.to_string()).unwrap();
    let mut s = enabled(&["implement"]);
    s.agent.as_mut().unwrap().pass_config = Some(pass.path().to_str().unwrap().into());
    for (change, ok) in [(None, false), (Some(stopped as fn(&mut Fake)), true)] {
        let mut fake = lost(&[redispatch()]);
        change.into_iter().for_each(|c| c(&mut fake));
        let outcome = run(&fake, &s, RESULT_URL, 1);
        assert_eq!(outcome.ok, ok, "{outcome:?}");
        if !ok {
            assert!(
                outcome.lines[0].contains("The pass reruns this failed run itself"),
                "{outcome:?}"
            );
        }
    }

    // One per item in a batch, and never beside a dispatch of the item.
    let s = enabled(&["implement"]);
    let dispatch = request(json!({"kind": "implement"}));
    for batch in [
        vec![redispatch(), redispatch()],
        vec![redispatch(), dispatch],
    ] {
        let fake = lost(&batch);
        let outcome = run(&fake, &s, RESULT_URL, 1);
        assert!(
            !outcome.ok && outcome.lines[0].contains("Duplicate recovery or dispatch"),
            "{outcome:?}"
        );
        assert!(fake.writes().is_empty());
    }
}

fn decision(repository: &str, item: u64, source: &str) -> Value {
    json!({"type": "supervisor_action", "action": "record_decision",
        "repository": repository, "item": item, "source": source})
}

/// Pull request 9 of the bot's in followed, public example/project, which
/// closes issue 5, where the operator wrote comment 77 naming it, and
/// which has no comments.
fn own(requests: &[Value]) -> Fake {
    let mut fake = Fake::new(&block(requests));
    fake.objects.insert(
        "/repos/example/project/pulls/9".into(),
        json!({"number": 9, "state": "open", "draft": false, "user": {"login": "worker"},
            "body": "Does the thing.\n\nCloses #5"}),
    );
    fake.objects.insert(DECISIONS.into(), json!([]));
    fake.objects.insert(
        "/repos/example/project".into(),
        json!({"full_name": "example/project", "fork": false, "private": false, "visibility": "public"}),
    );
    fake.objects.insert(
        "/repos/example/project/issues/comments/77".into(),
        json!({"id": 77, "node_id": "IC_77", "user": {"login": "owner", "type": "User"},
            "created_at": "2026-10-16T10:00:00Z", "updated_at": "2026-10-16T10:00:00Z",
            "issue_url": "https://api.github.com/repos/example/project/issues/5",
            "body": "Ship #9 without the flag; @someone, see #12."}),
    );
    edit_record(&mut fake, "IC_77", SOURCE);
    // Listing the source thread cannot find the comment on a bounded page.
    fake.issues.insert(
        5,
        json!({"comments": {"pageInfo": {"hasNextPage": true, "endCursor": "next"}, "nodes": []}}),
    );
    fake
}

/// The comment node at `url` as GitHub's edit record has it: the operator's,
/// never edited.
fn edit_record(fake: &mut Fake, id: &str, url: &str) {
    fake.objects.insert(
        id.into(),
        json!({"id": id, "url": url, "lastEditedAt": null,
            "author": {"login": "owner"}, "editor": null}),
    );
}

#[test]
fn a_decision_is_quoted_from_the_operators_own_comment() {
    let s = enabled(&[]);
    let mut fake = own(&[decision("example/project", 9, SOURCE)]);
    let outcome = run(&fake, &s, RESULT_URL, 1);
    assert!(outcome.ok, "{outcome:?}");
    let writes = fake.writes();
    assert_eq!(writes.len(), 2, "{writes:?}");
    // One comment on the pull request, its description not written; the
    // quote is inert and names its source.
    assert_eq!(
        (writes[1].0.as_str(), writes[1].1.as_str()),
        ("POST", "/repos/example/project/issues/9/comments")
    );
    let body = writes[1].2["body"].as_str().unwrap();
    assert!(body.starts_with("<!-- agent-board-decision: 77 -->\nQuoted from `owner`'s comment https://github.com/example/project/issues/5#issuecomment-77, as posted:\n\n```text\n> Ship #9 without the flag; @someone, see #12.\n```\n"), "{body}");

    // Recorded already: skipped, with nothing written or charged.
    let comment = json!({"user": {"login": "worker"}, "body": body});
    fake.objects.insert(DECISIONS.into(), json!([comment]));
    fake.calls.borrow_mut().clear();
    let again = run(&fake, &s, RESULT_URL, 1);
    assert!(
        again.ok && again.lines[0].contains("recorded already"),
        "{again:?}"
    );
    assert!(fake.writes().is_empty());

    // On the pull request itself, the comment need not name it.
    const ON_PULL: &str = "https://github.com/example/project/pull/9#issuecomment-78";
    let mut fake = own(&[decision("example/project", 9, ON_PULL)]);
    fake.objects.insert(
        "/repos/example/project/issues/comments/78".into(),
        json!({"id": 78, "node_id": "IC_78", "user": {"login": "owner", "type": "User"},
            "created_at": "2026-10-16T10:00:00Z", "updated_at": "2026-10-16T10:00:00Z",
            "issue_url": "https://api.github.com/repos/example/project/issues/9",
            "body": "Ship it."}),
    );
    edit_record(&mut fake, "IC_78", ON_PULL);
    let outcome = run(&fake, &s, RESULT_URL, 1);
    assert!(outcome.ok, "{outcome:?}");
    let body = fake.writes()[1].2["body"].as_str().unwrap().to_owned();
    assert!(body.contains(&format!("<!-- agent-board-decision: 78 -->\nQuoted from `owner`'s comment {ON_PULL}, as posted:\n\n```text\n> Ship it.\n```\n")), "{body}");
}

#[test]
fn a_decision_takes_only_a_verified_public_source() {
    type Change = fn(&mut Fake);
    let cases: &[(&str, &str, Change, &str)] = &[
        (
            "another person's comment",
            SOURCE,
            |f| {
                f.objects
                    .get_mut("/repos/example/project/issues/comments/77")
                    .unwrap()["user"]["login"] = json!("visitor")
            },
            "not the operator's unedited comment",
        ),
        (
            "an edited comment",
            SOURCE,
            |f| {
                f.objects
                    .get_mut("/repos/example/project/issues/comments/77")
                    .unwrap()["updated_at"] = json!("2026-10-16T11:00:00Z")
            },
            "not the operator's unedited comment",
        ),
        (
            "a comment on another issue than the source names",
            SOURCE,
            |f| {
                f.objects
                    .get_mut("/repos/example/project/issues/comments/77")
                    .unwrap()["issue_url"] =
                    json!("https://api.github.com/repos/example/project/issues/6")
            },
            "not the operator's unedited comment",
        ),
        (
            "a comment on the issue the bot's description closes, not naming the pull request",
            SOURCE,
            |f| {
                f.objects
                    .get_mut("/repos/example/project/issues/comments/77")
                    .unwrap()["body"] = json!("Ship it without the flag.")
            },
            "neither on the pull request nor names it",
        ),
        (
            "a comment naming another pull request whose number starts the same",
            SOURCE,
            |f| {
                f.objects
                    .get_mut("/repos/example/project/issues/comments/77")
                    .unwrap()["body"] = json!("Ship #90 without the flag.")
            },
            "neither on the pull request nor names it",
        ),
        (
            "another repository's issue, though the description links it",
            "https://github.com/example/control/issues/5#issuecomment-77",
            |f| {
                f.objects.get_mut("/repos/example/project/pulls/9").unwrap()["body"] =
                    json!("Part of https://github.com/example/control/issues/5");
            },
            "not in the pull request's repository",
        ),
        (
            "an edit GitHub records within the same second",
            SOURCE,
            |f| {
                f.objects.get_mut("IC_77").unwrap()["lastEditedAt"] = json!("2026-10-16T10:00:00Z");
            },
            "not the operator's unedited comment",
        ),
        (
            "a comment node without edit metadata",
            SOURCE,
            |f| {
                f.objects
                    .get_mut("IC_77")
                    .unwrap()
                    .as_object_mut()
                    .unwrap()
                    .remove("lastEditedAt");
            },
            "not the operator's unedited comment",
        ),
        (
            "the GraphQL node could not be read",
            SOURCE,
            |f| {
                f.objects.remove("IC_77");
            },
            "not the operator's unedited comment",
        ),
        (
            "the GraphQL node names a different thread route",
            SOURCE,
            |f| {
                f.objects.get_mut("IC_77").unwrap()["url"] =
                    json!(SOURCE.replace("/issues/", "/pull/"))
            },
            "not the operator's unedited comment",
        ),
        (
            "a closed pull request",
            SOURCE,
            |f| {
                f.objects.get_mut("/repos/example/project/pulls/9").unwrap()["state"] =
                    json!("closed")
            },
            "Not an open pull request of the bot's",
        ),
        (
            "a fork that is not an admitted midstream",
            SOURCE,
            |f| {
                f.objects.insert(
                    "/repos/example/project".into(),
                    json!({"full_name": "example/project", "fork": true, "private": false,
                        "visibility": "public", "parent": {"full_name": "upstream/project", "default_branch": "main"},
                        "topics": [], "custom_properties": {"origin": "fork"}}),
                );
            },
            "not an admitted midstream",
        ),
        (
            "a private repository",
            SOURCE,
            |f| f.objects.get_mut("/repos/example/project").unwrap()["private"] = json!(true),
            "The source is not public",
        ),
        (
            "a URL that is not a comment's",
            "https://github.com/example/project/issues/5",
            |_| (),
            "an issue or pull request comment's URL",
        ),
        (
            "a pull request of someone else's",
            SOURCE,
            |f| {
                f.objects.get_mut("/repos/example/project/pulls/9").unwrap()["user"]["login"] =
                    json!("visitor")
            },
            "Not an open pull request of the bot's",
        ),
        (
            "a fence in the quote",
            SOURCE,
            |f| {
                f.objects
                    .get_mut("/repos/example/project/issues/comments/77")
                    .unwrap()["body"] = json!("Yes to #9.\n```\nx\n```")
            },
            "protocol fences or markers",
        ),
        (
            "promotion's receipt in the quote",
            SOURCE,
            |f| {
                f.objects
                    .get_mut("/repos/example/project/issues/comments/77")
                    .unwrap()["body"] = json!("#9: see agent-board-promoted.")
            },
            "The quote holds a protocol marker",
        ),
        (
            "a repository outside our space",
            SOURCE,
            |_| (),
            "only on pull requests in our space",
        ),
    ];
    for (why, source, change, error) in cases {
        let s = enabled(&[]);
        let repo = if why.contains("outside our space") {
            "upstream/project"
        } else {
            "example/project"
        };
        let mut fake = own(&[decision(repo, 9, source)]);
        change(&mut fake);
        let outcome = run(&fake, &s, RESULT_URL, 1);
        assert!(
            !outcome.ok && outcome.lines[0].contains(error),
            "{why}: {outcome:?}"
        );
        assert!(fake.writes().is_empty(), "{why}");
    }
}

#[test]
fn a_midstream_draft_keeps_its_description_and_promotion() {
    const SOURCE: &str = "https://github.com/example/fork/issues/4#issuecomment-88";
    const COMMENTS: &str = "/repos/example/fork/issues/12/comments?per_page=100&page=1";
    let s = enabled(&[]);
    let mut fake = Fake::new(&block(&[decision("example/fork", 12, SOURCE)]));
    let pull = json!({"number": 12, "state": "open", "draft": true, "user": {"login": "worker"},
        "title": "parser: Accept trailing commas",
        "body": "Accept trailing commas in lists.\n\nPart of https://github.com/example/fork/issues/4"});
    fake.objects
        .insert("/repos/example/fork/pulls/12".into(), pull);
    fake.objects.insert(
        "/repos/example/fork".into(),
        json!({"full_name": "example/fork", "fork": true, "private": false, "visibility": "public",
            "parent": {"full_name": "upstream/project", "default_branch": "main"},
            "topics": ["bot-midstream"], "custom_properties": {"origin": "fork"}}),
    );
    fake.objects.insert(
        "/repos/example/fork/issues/comments/88".into(),
        json!({"id": 88, "node_id": "IC_88", "user": {"login": "owner", "type": "User"},
            "created_at": "2026-10-16T10:00:00Z", "updated_at": "2026-10-16T10:00:00Z",
            "issue_url": "https://api.github.com/repos/example/fork/issues/4",
            "body": "Keep the old syntax working in https://github.com/example/fork/pull/12."}),
    );
    edit_record(&mut fake, "IC_88", SOURCE);
    fake.objects.insert(COMMENTS.into(), json!([]));
    let outcome = run(&fake, &s, RESULT_URL, 1);
    assert!(outcome.ok, "{outcome:?}");
    let writes = fake.writes();
    assert_eq!(writes.len(), 2, "{writes:?}");
    // A conversation comment on the fork's draft, attributed and linked;
    // the description is not written and nothing is written upstream.
    // Promotion's own tests hold that the note is neither a receipt nor
    // publishable in the description.
    assert_eq!(
        (writes[1].0.as_str(), writes[1].1.as_str()),
        ("POST", "/repos/example/fork/issues/12/comments")
    );
    assert!(
        !writes
            .iter()
            .any(|(_, path, _)| path.contains("/pulls/") || path.contains("upstream/"))
    );
    let note = writes[1].2["body"].as_str().unwrap();
    assert!(note.starts_with(&format!("<!-- agent-board-decision: 88 -->\nQuoted from `owner`'s comment {SOURCE}, as posted:\n\n```text\n> Keep the old syntax working in https://github.com/example/fork/pull/12.\n```")), "{note}");

    // Recorded already, and a fork PR that is not a draft takes none.
    let comment = json!({"user": {"login": "worker"}, "body": note});
    fake.objects.insert(COMMENTS.into(), json!([comment]));
    fake.calls.borrow_mut().clear();
    let again = run(&fake, &s, RESULT_URL, 1);
    assert!(
        again.ok && again.lines[0].contains("recorded already"),
        "{again:?}"
    );
    fake.objects.insert(COMMENTS.into(), json!([]));
    fake.objects
        .get_mut("/repos/example/fork/pulls/12")
        .unwrap()["draft"] = json!(false);
    let ready = run(&fake, &s, RESULT_URL, 1);
    assert!(
        !ready.ok && ready.lines[0].contains("only as a draft"),
        "{ready:?}"
    );
    assert!(fake.writes().is_empty());
}
