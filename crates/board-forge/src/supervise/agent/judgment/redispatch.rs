//! `redispatch_lost`: a dispatch run that lost its runner gives its plan
//! back to the pass, which dispatches it afresh under today's admission.
//! Nothing is rerun and no old workflow input is copied; the executor only
//! releases the plan's dispatch record, as the pass does for a run that
//! failed before its agent started, once per plan. That run is the pass's
//! own to rerun and release, so this takes only a run whose agent had
//! started.
use super::*;
use crate::pass::starts::AGENT_STEP;
use crate::plan;
use board_core::ItemRef;

pub const ACTION: &str = "redispatch_lost";

/// The hidden first line of a record this action released, naming the plan
/// id: its presence on the issue is the plan's one recovery, spent.
const MARKER: &str = "agent-board-redispatched";

/// A dispatch run's jobs, as the caller's dispatch workflow and the
/// agentic-job workflows it pins name them, and whether each publishes
/// the agent's outputs: `run / apply / apply` and `run / submit` hold the
/// write scopes that do. The agent job reads only; `run / policy / notify`
/// and `run / apply / conclude` write only the run's status comment. A
/// job not named here refuses, as it may publish.
const JOBS: &[(&str, bool)] = &[
    ("runner-gate", false),
    ("profile", false),
    ("review-gate", false),
    ("review", false),
    ("run / target", false),
    ("run / policy / policy", false),
    ("run / policy / activate", false),
    ("run / policy / apply-token", false),
    ("run / policy / notify", false),
    ("run / register", false),
    (AGENT_JOB, false),
    ("run / check", false),
    ("run / advisory", false),
    ("run / research-handback", false),
    ("run / apply / conclude", false),
    ("admission-receipt", false),
    ("run / apply / apply", true),
    ("run / submit", true),
];

/// The job that runs the agent's step ([`AGENT_STEP`]).
const AGENT_JOB: &str = "run / agent / agent";

/// GitHub's word that it lost a job's runner, as the job's failure
/// annotation, where the run failed.
const LOST_COMMUNICATION: &str = " lost communication with the server";

/// The agent step's annotation where the runner stopped it, its run
/// cancelled, and the runner's own error line in the job's log saying why.
const STOPPED: &str = "Process completed with exit code 143.";
const SHUTDOWN: &str = "##[error]The runner has received a shutdown signal";

/// What GitHub logs where a person or a bot cancelled the run instead.
const CANCELLED: &[&str] = &[
    "##[error]The operation was canceled",
    "##[error]The run was canceled by ",
];

/// The bytes of the agent job's log read for [`SHUTDOWN`].
const LOG_BYTES: u64 = 4 << 20;

/// The file of a run's task artifact, and the bytes read of it and of its
/// archive: a batched brief is at most [`crate::batch::BATCH_BRIEF_LIMIT`]
/// characters, before the kind's profile.
const TASK_FILE: &str = "task.md";
const TASK_BYTES: u64 = 1 << 20;

/// Whether a failure annotation is GitHub's saying it lost the job's
/// runner, with or without the runner's name.
fn lost_runner(message: &str) -> bool {
    message.starts_with("The runner has received a shutdown signal")
        || ((message.starts_with("The self-hosted runner")
            || message.starts_with("The hosted runner"))
            && message.contains(LOST_COMMUNICATION))
}

/// Whether the agent job's `log` says, after a line's timestamp, that the
/// runner was shut down, and nothing that a cancel says.
fn shut_down(log: &str) -> bool {
    let lines = || (log.lines()).filter_map(|l| l.split_once(' ').map(|(_, rest)| rest));
    lines().any(|l| l.starts_with(SHUTDOWN))
        && !lines().any(|l| CANCELLED.iter().any(|c| l.starts_with(c)))
}

fn marker(plan: &str) -> String {
    format!("<!-- {MARKER}: {plan} -->")
}

/// The record to release and its new body, once every check passed: `run`
/// of the configured dispatch workflow, on its first attempt, failed only
/// because GitHub lost its runner; it is the run the newest plan's one
/// dispatch record names, the bot's word; that plan was not recovered
/// before; and a dispatch of its kind passes the supervisor's own admission
/// now (target, hold, parent and in flight).
pub(super) fn ready(
    api: &dyn Api,
    p: &Policy,
    (repo, item, run): (&str, u64, u64),
) -> Result<(u64, String)> {
    let s = p.settings;
    let found = api.get(&format!("/repos/{}/actions/runs/{run}", s.dispatch_repo))?;
    let (kind, ..) = run_title(found["display_title"].as_str().unwrap_or_default())
        .filter(|(_, r, n)| r.eq_ignore_ascii_case(repo) && *n == item)
        .context("The run is not a dispatch on this issue")?;
    ensure!(
        found["id"].as_u64() == Some(run)
            && found["repository"]["full_name"]
                .as_str()
                .is_some_and(|r| r.eq_ignore_ascii_case(&s.dispatch_repo))
            && found["path"] == format!(".github/workflows/{}", s.dispatch_workflow)
            && found["event"] == "workflow_dispatch",
        "The run is not one of the configured dispatch workflow"
    );
    // A later attempt is a rerun, which this never asks for or adds to.
    let conclusion = found["conclusion"].as_str().unwrap_or_default();
    ensure!(
        found["status"] == "completed"
            && ["failure", "cancelled"].contains(&conclusion)
            && found["run_attempt"] == 1,
        "The run did not end unfinished on its first and only attempt"
    );
    // With `reruns`, the pass reruns a failed run once itself.
    if conclusion == "failure" {
        let path = (p.agent.pass_config.as_deref())
            .context("A failed run is recovered only where agent.passConfig shows the pass does not rerun it")?;
        let source = std::fs::read_to_string(path).context("Read the pass configuration")?;
        let pass = crate::pass::Config::parse(&source).context("Read the pass configuration")?;
        ensure!(!pass.reruns, "The pass reruns this failed run itself");
    }
    runner_lost(api, &s.dispatch_repo, run, conclusion)?;
    let issue = ItemRef {
        host: crate::github::DEFAULT_HOST.into(),
        repository: repo.into(),
        number: item,
    };
    let comments = plan::issue_comments(&crate::supervise::Graphql(api), &issue)?;
    let writers = [s.operator.as_str(), s.bot.as_str()];
    let (job, from) = plan::newest_plan(&comments, &writers)?;
    let id = plan::plan_id(from)?;
    ensure!(
        !comments
            .iter()
            .any(|c| plan::written_by(c, &s.bot) && c.body.lines().next() == Some(&marker(&id))),
        "The plan was recovered once already"
    );
    let records = plan::records(&comments, &writers, &id);
    let [(record, comment)] = records.as_slice() else {
        bail!("The newest plan has no single dispatch record");
    };
    let url = format!("https://github.com/{}/actions/runs/{run}", s.dispatch_repo);
    ensure!(
        plan::written_by(comment, &s.bot)
            && comment.body.contains(&format!("[run]({url})"))
            && job.kind == kind
            && job.repo.eq_ignore_ascii_case(repo)
            && job.item == item,
        "The newest plan's record does not name this run"
    );
    ensure!(*record > 0, "The plan's record has no ID");
    // What the pass itself releases: a hosted implement plan's own run. A
    // profile runner's result is not read here.
    ensure!(
        job.kind == "implement" && job.runner == "hosted",
        "Only a hosted implement plan's own run is recovered"
    );
    single(api, &s.dispatch_repo, run, kind)?;
    // The admission a new dispatch of this kind takes now; the pass applies
    // its own (caps, WIP, leases, pools) when it starts the plan again.
    let request = Request {
        repository: repo.into(),
        item,
        kind: job.kind.clone(),
        pool: String::new(),
        reason: "no-plan".into(),
    };
    ensure!(
        p.kinds().contains(&request.kind.as_str()),
        "Kind outside supervisor policy"
    );
    super::super::preflight(api, p, &request)?;
    let body = format!(
        "{}\nThe plan in {} was dispatched, but its [run]({url}) lost its runner. The supervisor released it once, so a later dispatch may take it.",
        marker(&id),
        from.url
    );
    Ok((*record, signed(&body, None, &s.footer)))
}

/// That `run` of the `kind` was started for its own item alone: the task
/// its target job uploaded before the agent ran, its one artifact named
/// `WORKFLOW-KIND-task` (after the workflow's `name:`, which the run's
/// REST `name`, its run name, is not), does not say it was a batch
/// ([`crate::batch::BATCHED_RUN`]). A batch's primary record reads as a
/// single dispatch's, and releasing it alone would leave the extras'
/// records spent with no run. The caller keeps the artifact for its
/// retention, a day in tracker's, so a run found later refuses.
fn single(api: &dyn Api, caller: &str, run: u64, kind: &str) -> Result<()> {
    let list = api.get(&format!(
        "/repos/{caller}/actions/runs/{run}/artifacts?per_page=100"
    ))?;
    let artifacts = list["artifacts"]
        .as_array()
        .context("The run's artifacts")?;
    ensure!(
        list["total_count"].as_u64() == Some(artifacts.len() as u64),
        "The run's artifacts could not all be read"
    );
    let suffix = format!("-{kind}-task");
    let tasks: Vec<&Value> = (artifacts.iter())
        .filter(|a| a["name"].as_str().is_some_and(|n| n.ends_with(&suffix)))
        .collect();
    let artifact = match tasks.as_slice() {
        [artifact]
            if artifact["workflow_run"]["id"].as_u64() == Some(run)
                && artifact["expired"] == false =>
        {
            artifact["id"]
                .as_u64()
                .context("The run's task has no ID")?
        }
        _ => bail!("The run's task could not be read"),
    };
    let archive = api.download(
        &format!("/repos/{caller}/actions/artifacts/{artifact}/zip"),
        TASK_BYTES,
    )?;
    let task = crate::cost::unzip(&archive, TASK_FILE, TASK_BYTES).context("The run's task")?;
    ensure!(
        !String::from_utf8_lossy(&task).contains(crate::batch::BATCHED_RUN),
        "The run was a batch's, as its task says; its other issues' records are not released here"
    );
    Ok(())
}

/// Whether a step of the Actions `job` started: one that GitHub lists as
/// neither skipped nor waiting, or any where it lists none for a job that
/// was not skipped or cancelled before it ran.
fn started(job: &Value) -> bool {
    match job["steps"].as_array() {
        Some(steps) if !steps.is_empty() => steps.iter().any(|s| {
            !(s["conclusion"] == "skipped"
                || ["queued", "pending"].contains(&s["status"].as_str().unwrap_or_default()))
        }),
        _ => !["skipped", "cancelled"].contains(&job["conclusion"].as_str().unwrap_or_default()),
    }
}

/// That `run`, which ended as `conclusion`, lost its agent job's runner
/// after the agent started and before any job that publishes its outputs
/// ([`JOBS`]) started a step, so that nothing of it was posted or pushed.
/// Every other job succeeded or was skipped, or was a non-publishing job
/// cancelled alongside the run. The agent step failed, and
/// either the run failed with GitHub's annotation
/// that it lost the runner ([`lost_runner`]), every annotation read, or
/// the run was cancelled with the step stopped ([`STOPPED`]) and the job's
/// log saying the runner was shut down
/// ([`shut_down`]); a cancel by a person or a bot says so and refuses. The
/// agent's own output can print GitHub's words, so an agent could fake a
/// loss: the most that gains is one more dispatch of its own plan, under
/// today's admission and caps.
fn runner_lost(api: &dyn Api, caller: &str, run: u64, conclusion: &str) -> Result<()> {
    let page = api.get(&format!(
        "/repos/{caller}/actions/runs/{run}/jobs?per_page=100"
    ))?;
    let jobs = page["jobs"].as_array().context("The run's jobs")?;
    ensure!(
        page["total_count"].as_u64() == Some(jobs.len() as u64),
        "The run's jobs could not all be read"
    );
    let mut agent = None;
    for job in jobs {
        let name = job["name"].as_str().unwrap_or_default();
        let &(_, publishes) = (JOBS.iter())
            .find(|(n, _)| *n == name)
            .context("The run has a job of unknown effect")?;
        ensure!(
            !(publishes && started(job)),
            "A job that publishes outputs had started"
        );
        if name == AGENT_JOB {
            ensure!(agent.replace(job).is_none(), "The run has two agent jobs");
        } else {
            ensure!(
                matches!(job["conclusion"].as_str(), Some("success" | "skipped"))
                    || (!publishes
                        && conclusion == "cancelled"
                        && job["conclusion"] == "cancelled"),
                "A job of the run other than the agent's did not succeed"
            );
        }
    }
    let agent = agent.context("The run has no agent job")?;
    let step = (agent["steps"].as_array().into_iter().flatten())
        .find(|s| s["name"] == AGENT_STEP)
        .context("The agent job has no agent step")?;
    // The pass reruns a failed run whose agent's step has no conclusion, as
    // not started; one that failed it keeps, unless agentic-job said it did
    // not start, which no lost-runner annotation below is.
    ensure!(
        agent["conclusion"] == conclusion && step["conclusion"] == "failure",
        "The agent's step did not start and fail"
    );
    let check =
        crate::poll::check_run_id(caller, agent).context("The agent job names no check run")?;
    let notes = super::all_pages(
        api,
        &format!("/repos/{caller}/check-runs/{check}/annotations"),
        "The agent job's annotations",
    )?;
    let failures: Vec<&str> = (notes.iter())
        .filter(|a| a["annotation_level"] == "failure")
        .map(|a| a["message"].as_str().unwrap_or_default())
        .collect();
    let lost = if conclusion == "failure" {
        !failures.is_empty() && failures.iter().all(|m| lost_runner(m))
    } else {
        let id = agent["id"].as_u64().context("The agent job has no ID")?;
        failures == [STOPPED] && {
            let log = api.download(
                &format!("/repos/{caller}/actions/jobs/{id}/logs"),
                LOG_BYTES,
            )?;
            shut_down(&String::from_utf8_lossy(&log))
        }
    };
    ensure!(lost, "No evidence that GitHub lost the agent job's runner");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_githubs_runner_messages_count() {
        for (message, expected) in [
            (
                "The runner has received a shutdown signal. This can happen when the runner service is stopped, or a manually started runner is canceled.",
                true,
            ),
            (
                "The self-hosted runner: box-1 lost communication with the server. Verify the machine is running and has a healthy network connection.",
                true,
            ),
            (
                "The hosted runner: GitHub Actions 12 lost communication with the server.",
                true,
            ),
            // Run 50032401913 of tracker's dispatch workflow names no runner.
            (
                "The hosted runner lost communication with the server. Anything in your workflow that terminates the runner process, starves it for CPU/Memory, or blocks its network access can cause this error.",
                true,
            ),
            ("Process completed with exit code 1.", false),
            (STOPPED, false),
            (
                "the agent said: The runner has received a shutdown signal",
                false,
            ),
            ("The hosted runner: lost", false),
        ] {
            assert_eq!(lost_runner(message), expected, "{message}");
        }
    }

    #[test]
    fn only_a_shut_down_runner_logs_so() {
        const STOP: &str = "2026-12-17T05:01:33.9031769Z ##[error]Process completed with exit code 143.\n2026-12-17T05:01:33.9142435Z ##[error]The runner has received a shutdown signal. This can happen when the runner service is stopped, or a manually started runner is canceled.\n";
        for (log, expected) in [
            (STOP.to_owned(), true),
            (
                format!("{STOP}2026-12-17T05:01:34.0Z ##[error]The operation was canceled.\n"),
                false,
            ),
            (
                STOP.replace("Z ##[error]The runner", "Z agent: ##[error]The runner"),
                false,
            ),
            (
                "2026-12-17T06:43:56.0Z ##[error]The run was canceled by @someone.\n".to_owned(),
                false,
            ),
            (String::new(), false),
        ] {
            assert_eq!(shut_down(&log), expected, "{log}");
        }
    }
}
