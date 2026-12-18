//! `agent-board brief -R OWNER/REPO` ([`board_forge::brief`]): one
//! repository's open pull requests of the bot with the next step of each,
//! its dispatch runs in flight and its issues to start, read only.
use anyhow::{Context, Result, ensure};
use board_forge::brief;
use board_forge::changes::diff::{self, Workflow};
use board_forge::poll::bounds::FixBoundsSet;
use board_forge::watch::changes::ReadOnly;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(clap::Args)]
pub struct Brief {
    /// The pass configuration (docs/pass.md) whose operator, bot, dispatch workflow and `pr` settings the poll decides with; from a trusted checkout, with credentials as `changes` takes them [default: .github/pass.json].
    #[arg(long, value_name = "FILE")]
    pub config: Option<PathBuf>,
}

pub fn run(args: &Brief, cli: &crate::Cli) -> Result<()> {
    let repository = cli
        .repo
        .as_deref()
        .context("brief needs -R OWNER/REPO; without it is not implemented")?;
    ensure!(
        cli.snapshot.is_none()
            && cli.owner.is_none()
            && cli.project.is_none()
            && cli.board_config.is_none(),
        "brief reads one repository live: -R and --config"
    );
    ensure!(
        cli.json.as_deref().is_none_or(|fields| fields == "*"),
        "brief takes a bare --json, for the whole brief"
    );
    if let Some(expression) = &cli.jq {
        crate::compile_jq(expression)?;
    }
    ensure!(
        cli.hostname == board_forge::github::DEFAULT_HOST,
        "unsupported GitHub host"
    );
    let path = args
        .config
        .as_deref()
        .unwrap_or(Path::new(crate::changes::DEFAULT_CONFIG));
    let config = crate::changes::load_config(Some(path))?;
    let client = ReadOnly(crate::pass::pass_client()?);
    let mut config = match config.resolve(&client, &mut Vec::new())? {
        Some(resolved) => resolved,
        None => config,
    };
    // As the pass's poll takes a midstream fork: never merged there.
    let midstream = diff::discover(&client, &config.follow, config.midstream.as_ref())?
        .into_iter()
        .any(|r| r.midstream && r.name.eq_ignore_ascii_case(repository));
    let directory = path.parent().context("config has no parent directory")?;
    let bounds: Vec<PathBuf> = config
        .fix_bounds_files
        .iter()
        .map(|file| directory.join(file))
        .collect();
    config.fix_bounds = FixBoundsSet::read(&bounds)?;
    let dispatch = Workflow {
        repository: config.dispatch_repo.clone(),
        file: config.dispatch_workflow.clone(),
    };
    let mut poll = config.poll(None);
    if midstream {
        poll.policy.midstreams.push(repository.to_owned());
        poll.policy.no_merge.push(repository.to_owned());
    }
    let brief = brief::read(
        &client,
        poll,
        &dispatch,
        repository,
        time::OffsetDateTime::now_utc(),
    )?;
    if cli.json.is_some() {
        crate::render(serde_json::to_value(&brief)?, cli)
    } else {
        write!(std::io::stdout().lock(), "{brief}").context("write the brief")
    }
}
