use crate::config::CallerRead;
use crate::credentials::{self, Fallback};
use anyhow::{Context, Result, bail, ensure};
use board_core::Snapshot;
use board_forge::github::{Client, DEFAULT_HOST, Transport};
use board_forge::org_status::{self, REQUEST_LIMIT, Settings, TIMEOUT_SECONDS};
use board_forge::poll::{Rest, RestResponse};
use board_forge::repository_lists::{RESOLUTION_SECONDS, Sources, check_source_fields};
use board_forge::supervise::{self, Api, Bounded, Limits, Through};
use serde_json::Value;
use std::cell::Cell;
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use time::OffsetDateTime;

/// Discovery is bounded separately from the census so expanding policy
/// cannot exhaust the census budget before any section is collected.
struct Discovery {
    client: Client,
    remaining: Cell<u32>,
}

impl Discovery {
    fn new() -> Result<Self> {
        let deadline = Instant::now() + Duration::from_secs(RESOLUTION_SECONDS);
        Ok(Self {
            client: crate::credentials::github(crate::credentials::Fallback::Gh)?
                .retry_within(deadline),
            remaining: Cell::new(REQUEST_LIMIT),
        })
    }
}

impl Rest for Discovery {
    fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<RestResponse> {
        let left = self
            .remaining
            .get()
            .checked_sub(1)
            .context("status repository discovery request limit reached")?;
        self.remaining.set(left);
        Rest::get(&self.client, url, validator)
    }

    fn send(&self, _: &str, _: &str, _: &Value) -> Result<(u16, Value)> {
        bail!("status repository discovery is read-only")
    }
}

#[derive(clap::Args)]
pub struct Status {
    /// The GitHub pass configuration (or standalone poll configuration) from a trusted default-branch checkout [default: .github/pass.json on the default branch of AGENT_BOARD_CALLER (OWNER/REPO)].
    #[arg(long, value_name = "FILE")]
    config: Option<PathBuf>,
    /// Concurrent hosted-job limit to compare running jobs against.
    #[arg(long, value_name = "N")]
    job_limit: Option<u64>,
    /// Show repository resolution and individual jobs, runs, and queue details.
    #[arg(long)]
    pub verbose: bool,
}

pub fn run(args: &Status, cli: &crate::Cli, runtime: &tokio::runtime::Runtime) -> Result<()> {
    run_with(
        args,
        cli,
        crate::config::caller,
        || credentials::github(Fallback::Gh),
        || cli.project.map(|_| crate::load(cli, runtime, Fallback::Gh)),
        OffsetDateTime::now_utc,
        |report| {
            if cli.json.is_some() {
                crate::render(report, cli)
            } else {
                std::io::stdout()
                    .lock()
                    .write_all(org_status::text(&report, args.verbose).as_bytes())?;
                Ok(())
            }
        },
    )
}

fn run_with<C: CallerRead + Rest + Transport>(
    args: &Status,
    cli: &crate::Cli,
    caller: impl FnOnce() -> Result<Option<String>>,
    client: impl Fn() -> Result<C>,
    board: impl FnOnce() -> Option<Result<Snapshot>>,
    now: impl FnOnce() -> OffsetDateTime,
    emit: impl FnOnce(Value) -> Result<()>,
) -> Result<()> {
    ensure!(
        cli.repo.is_none() && cli.snapshot.is_none(),
        "status reads live: --owner, --config and optionally --project"
    );
    ensure!(cli.hostname == DEFAULT_HOST, "unsupported GitHub host");
    let owner = cli.owner.as_deref().context("status requires --owner")?;
    for field in cli.json.iter().flat_map(|f| f.split(',')) {
        ensure!(
            org_status::FIELDS.contains(&field),
            "unknown JSON field: {field}; available fields: {}",
            org_status::FIELDS.join(",")
        );
        ensure!(
            field != "board" || cli.project.is_some(),
            "--json board needs --project"
        );
    }
    let settings = settings(args, owner, cli.json.as_deref(), caller, &client)?;
    let client = client()?;
    let report = report(&Through(&client), &settings, board(), now());
    let complete = org_status::complete(&report);
    emit(report)?;
    // The report is printed whole; a section that could not be read fails the command.
    ensure!(complete, "status: not every section could be read");
    Ok(())
}

fn settings<C: CallerRead>(
    args: &Status,
    owner: &str,
    fields: Option<&str>,
    caller: impl FnOnce() -> Result<Option<String>>,
    client: impl FnOnce() -> Result<C>,
) -> Result<Settings> {
    Settings::check_args(owner, args.job_limit)?;
    let check_publications = |pools, needs_you| -> Result<()> {
        for field in fields.into_iter().flat_map(|f| f.split(',')) {
            ensure!(
                field != "pools" || pools,
                "--json pools needs the config's pace or usage publication"
            );
            ensure!(
                field != "needs_you" || needs_you,
                "--json needs_you needs holds.needsYou in the config"
            );
        }
        Ok(())
    };
    let (text, path) = match &args.config {
        Some(path) => (
            std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?,
            path.clone(),
        ),
        None => {
            let repository = caller()?.with_context(|| {
                format!(
                    "status requires --config, or {} naming the caller repository",
                    crate::config::CALLER_VAR
                )
            })?;
            let client = client()?;
            (
                crate::config::read_caller(&client, &repository)?,
                format!("{repository}/{}", crate::config::CALLER_PATH).into(),
            )
        }
    };
    let path = &path;
    let mut lines = Vec::new();
    let settings = match board_forge::pass::Config::parse_sources(&text) {
        Ok(config) => {
            ensure!(
                config.forgejo_board().is_none(),
                "unsupported_capability: status is GitHub-only"
            );
            check_publications(
                config.usage.is_some(),
                config.holds.as_ref().is_some_and(|h| h.needs_you),
            )?;
            let config = if config.has_repository_sources() {
                config
                    .resolve(&Discovery::new()?, &mut lines)?
                    .context("pass repository sources were not resolved")?
            } else {
                config
            };
            Settings::from_pass(owner, &config, args.job_limit)?
        }
        Err(pass_error) => {
            // Keep accepting the older standalone poll format, but do not
            // let a malformed pass file fall back to an unchecked JSON map.
            check_source_fields(&text).with_context(|| format!("decode {}", path.display()))?;
            let mut config: Value = serde_json::from_str(&text).context("status config")?;
            board_forge::poll::check_config(&config)
                .map_err(|_| pass_error)
                .with_context(|| format!("{}", path.display()))?;
            let sources = Sources::take(&mut config)?;
            let settings = Settings::from_poll_sources(owner, &config, args.job_limit)?;
            check_publications(settings.pace.is_some(), false)?;
            if !sources.is_empty() {
                sources.resolve(&mut config, &Discovery::new()?, &mut lines)?;
            }
            Settings::from_json(owner, &config, args.job_limit)?
        }
    };
    if args.verbose {
        for line in lines {
            eprintln!("{line}");
        }
    }
    Ok(settings)
}

/// The report, read with `client`'s token within the pass's bounds;
/// `board` is the project's snapshot, if one was asked for.
fn report(
    client: &dyn Api,
    settings: &Settings,
    board: Option<Result<Snapshot>>,
    now: OffsetDateTime,
) -> Value {
    let limits = Limits {
        max_requests: REQUEST_LIMIT,
        collection_timeout_seconds: TIMEOUT_SECONDS,
        ..Limits::default()
    };
    let clock = || supervise::now_millis(OffsetDateTime::now_utc());
    let bounded = Bounded::new(client, &limits, &clock);
    org_status::collect(&bounded, settings, now, board)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_recording::{CALLER, entry, with_caller};
    use board_forge::pass::Replay;
    use clap::Parser;
    use serde_json::json;

    #[test]
    fn status_uses_the_caller_workflow_in_the_census() {
        let config = json!({
            "operator": "owner", "bot": "worker",
            "board": {"owner": "example", "project": 1},
            "dispatchRepo": "example/worker", "dispatchWorkflow": "run-agent.yml",
            "follow": [], "workRepositories": ["example/worker"], "wip": 8,
            "epics": {"repository": "example/worker"}
        })
        .to_string();
        board_forge::pass::Config::parse_sources(&config).unwrap();
        let cli = crate::Cli::try_parse_from([
            "agent-board",
            "status",
            "--owner",
            "example",
            "--json",
            "agents",
        ])
        .unwrap();
        let crate::Command::Status(args) = &cli.command else {
            unreachable!()
        };
        let now = board_forge::changes::parse_time("2026-12-17T16:00:00Z").unwrap();
        let mut requests = with_caller(CALLER, &config);
        let workflow = "/repos/example/worker/actions/workflows/run-agent.yml/runs";
        let empty = json!({"workflow_runs": []});
        for (path, body) in [
            (
                format!("{workflow}?status=queued"),
                json!({"workflow_runs": [{"id": 1, "display_title": "implement example/project#7 (test)"}]}),
            ),
            (format!("{workflow}?status=in_progress"), empty.clone()),
            (
                format!("{workflow}?status=completed&created=%3E%3D2026-12-17T10%3A00%3A00.000Z"),
                empty.clone(),
            ),
            (
                "/orgs/example/repos?type=all&sort=full_name".into(),
                json!([]),
            ),
            (
                "/repos/example/worker/actions/runs?status=queued".into(),
                empty.clone(),
            ),
            (
                "/repos/example/worker/actions/runs?status=in_progress".into(),
                empty,
            ),
        ] {
            requests.push(entry(&format!("{path}&per_page=100&page=1"), body));
        }
        run_with(
            args,
            &cli,
            || Ok(Some(CALLER.into())),
            || {
                Ok(Replay {
                    now,
                    requests: requests.clone(),
                })
            },
            || None,
            || now,
            |report| {
                assert_eq!(
                    report["agents"]["by_kind"]["implement"]["queued"], 1,
                    "{report}"
                );
                assert_eq!(report["agents"]["runs"][0]["item"], "example/project#7");
                Ok(())
            },
        )
        .unwrap();
    }
}
