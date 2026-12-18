//! `agent-board pass` (docs/pass.md): the scheduled pass, previewed or applied.
use crate::poll::{escape_stalled_head_delimiter, write_decision};
use anyhow::{Context, Result, bail, ensure};
use board_forge::caps::Limits;
use board_forge::github::Client;
use board_forge::github::{GraphQl, Transport};
use board_forge::pass::{
    self, Config, Mode, PassRun, Recorder, Replay, Report, ResponseCache, Seeded,
};
use board_forge::poll::{Rest, State, bounds::FixBoundsSet};
use std::time::{Duration, Instant};
use std::{
    io::Write,
    path::{Path, PathBuf},
};
use tokio::runtime::Runtime;

#[derive(clap::Args)]
#[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
pub struct Pass {
    #[command(subcommand)]
    pub command: Option<PassCommand>,
    /// The pass configuration (docs/pass.md), from a trusted default-branch checkout [default: .github/pass.json in the current directory]. Credentials come from GH_TOKEN, GITHUB_TOKEN or, outside CI, gh auth token (in that order), never the file; DISPATCH_TOKEN overrides the token for starts.
    #[arg(long, value_name = "FILE")]
    pub config: Option<PathBuf>,
    /// Keep GitHub responses in a separate disposable file instead of the configured state file. A live preview reads it; only --apply replaces it. Restore only a trusted previous pass's file.
    #[arg(long, value_name = "FILE", conflicts_with_all = ["check_config", "record", "replay"])]
    pub cache: Option<PathBuf>,
    /// Positive byte budget for --cache entries (default 25165824 bytes, or 24 MiB).
    #[arg(long, value_name = "BYTES", requires = "cache", value_parser = cache_bytes)]
    pub cache_bytes: Option<usize>,
    /// Decide only this open GitHub PR through stage 2, skipping all other scheduling and publication. Preview by default; --apply retains pacing, holds, overlap, leases, WIP, bounds and caps. The repository must be followed by the trusted config. Example: agent-board pass --pull 'OWNER/REPO#123'; apply locally with --apply --max-dispatch 1 --max-writes 3.
    #[arg(long, value_name = "OWNER/REPO#N", conflicts_with = "check_config")]
    pub pull: Option<board_forge::poll::PullSelector>,
    /// Run only the operator-comment intake (config notifications) for this GitHub issue or PR, with the pass's claims, admission and caps, and nothing else. Preview by default; --apply may answer or start one run, and needs config controllerLease, which it holds as any applying pass does. The repository must be followed by the trusted config. Saves no pass state, store or cache. Prints text lines only; --json is unsupported. Example: agent-board pass --thread 'OWNER/REPO#123'; apply locally with --apply --max-dispatch 1 --max-writes 8.
    #[arg(long, value_name = "OWNER/REPO#N", conflicts_with_all = ["check_config", "pull", "record", "cache", "passes_out"])]
    pub thread: Option<board_forge::poll::PullSelector>,
    /// The caller's agentic-job bounds file for its `fix` kind (such as .github/agentic-job/fix.toml), from the same trusted checkout, never a dispatched head or workflow input: a pull request whose repository is outside its `repos` (unless push_to_pull_request_branch's `own_author` is the pull request's author), or whose head branch is outside its push_to_pull_request_branch `branches`, gets no fix, rebase or continuation round and is left to the operator. Repeatable: a pull request is inside where any one file admits both its repository and its head branch. With `pr.ownerBranches`, that file's `own-branch-repos` accepts the listed head repositories' own branches without their default branch's acceptance file. The policy step stays the boundary.
    #[arg(long, value_name = "FILE")]
    pub fix_bounds: Vec<PathBuf>,
    /// Take the steps: follow up pull requests, publish the usage snapshot, apply epic plans, start the chosen runs, write board Status and, with holds, publish the hold snapshot as GH_TOKEN's bot, starting runs with DISPATCH_TOKEN if set. Without it the pass previews and writes nothing. In a GitHub Actions run (GITHUB_REPOSITORY, GITHUB_RUN_ID), work starts only while no other run of its workflow is in progress. Outside one, it needs both dispatch and write caps (config or flags), and is not serialized against the scheduled workflow.
    #[arg(long)]
    pub apply: bool,
    /// Start at most N agent runs in this pass: pull request fix, rebase and continuation rounds, an epic's planning run, and scheduled starts. The rest are held, each line saying so. Overrides config maxDispatch.
    #[arg(long, value_name = "N")]
    pub max_dispatch: Option<usize>,
    /// Take at most N other write steps in this pass: forge writes such as comments, labels, merges, the usage and hold snapshots, epic plans and Status (a pull request's comment, label, retitle, retarget, enqueue or merge step, the usage and hold comments' edits, an epic plan's receipt and each of its actions that writes, and each item's Status change). A step is taken whole or held whole, and an epic plan's steps together. A pass that made progress publishes its hold snapshot one past a full cap above 0, so its progress is kept. Overrides config maxWrites.
    #[arg(long, value_name = "N")]
    pub max_writes: Option<usize>,
    /// Refuse the board Status stage whole when it would change more than N items' Status [default: config maxStatusChanges, otherwise 50]: the first pass over a board that drifted is looked at first. Pass a higher N once to let it through.
    #[arg(long, value_name = "N")]
    pub max_status_changes: Option<usize>,
    /// Preview a recorded pass (a replay fixture) at its clock instead of reading the forge; needs no token. A Forgejo fixture replays only on the instance it was recorded on. On GitHub, with --record, it seeds the recording instead: its answers stand in for live reads, such as a usage snapshot the token cannot read or the broker's /usage.
    #[arg(long, value_name = "FILE", conflicts_with = "apply")]
    pub replay: Option<PathBuf>,
    /// Replay the GitHub pass shuffle with this unsigned 64-bit seed, overriding the recording's seed.
    #[arg(long, value_name = "N", requires = "replay", conflicts_with = "record")]
    pub seed: Option<u64>,
    /// During GitHub replay, count charged REST root reads by normalized path and repeated successful decision metadata reads.
    #[arg(long, requires = "replay", conflicts_with = "record")]
    pub attribute_rest_root: bool,
    /// Preview live, and save every read and its answer to FILE as a replay fixture.
    #[arg(long, value_name = "FILE", conflicts_with = "apply")]
    pub record: Option<PathBuf>,
    /// Only check --config and --fix-bounds as a pass would, and exit. Explicit repository lists need no token or forge reads; organization entries need a token, as --config says, to resolve their bounded listing before policy validation. For a caller's pull request CI, so a configuration the pass refuses fails review instead of every pass after merge.
    #[arg(long, conflicts_with_all = ["apply", "replay", "record"])]
    pub check_config: bool,
    /// Where the pass fails, write its outcome (docs/pass/outcome.md) to FILE, which must not exist yet: its run, mode, result and confirmed starts as an agent-board/passes/v1 document. Writes nothing to the forge. GitHub live passes only.
    #[arg(long, value_name = "FILE", conflicts_with_all = ["check_config", "record", "replay"])]
    pub passes_out: Option<PathBuf>,
    /// Show repository resolution details as well as counts.
    #[arg(long)]
    pub verbose: bool,
}

/// What `pass --check-config` prints for a configuration the pass accepts.
const CONFIG_OK: &str = "pass: configuration ok";

/// What a pass adds on stderr, beside the unchanged error, when its
/// configuration names a field this binary does not know: a binary older
/// than the caller's pinned revision is the usual cause. It names no
/// revision, which only the caller's reviewed pin can say.
const SKEW_HINT: &str = "hint: an unknown field may mean this agent-board is older than the revision the caller pins; run the caller's pinned build (docs/setup.md#run-a-callers-pinned-revision-locally)";

/// The configuration, with [`SKEW_HINT`] on stderr if it names an unknown field.
fn parse_config(path: &PathBuf) -> Result<Config> {
    let parsed = Config::parse_sources(&read(path)?);
    if let Err(error) = &parsed
        && error
            .chain()
            .any(|cause| cause.to_string().contains("unknown field `"))
    {
        eprintln!("{SKEW_HINT}");
    }
    parsed.with_context(|| format!("{}", path.display()))
}

fn cache_bytes(text: &str) -> Result<usize> {
    let bytes = text.parse()?;
    ensure!(bytes > 0, "cache bytes must be positive");
    Ok(bytes)
}

/// Do not let the disposable cache replace another pass input or output.
fn check_cache_path(
    cache: &Path,
    config_path: &Path,
    config: &Config,
    bounds: &[PathBuf],
) -> Result<()> {
    ensure!(
        config.forgejo_board().is_none(),
        "unsupported_capability: --cache: GitHub-only"
    );
    config
        .state
        .as_deref()
        .context("--cache requires a state path in the pass config")?;
    check_output_path("--cache", cache, config_path, config, bounds, &[], false)
}

/// Do not let the file `option` writes replace or alias another pass input
/// or output, `others` included: the pass's own files, and their SQLite
/// companions, which would make the store look damaged and be rebuilt.
/// With `fold_case`, also refuse paths that differ only in ASCII case.
fn check_output_path(
    option: &str,
    output: &Path,
    config_path: &Path,
    config: &Config,
    bounds: &[PathBuf],
    others: &[&Path],
    fold_case: bool,
) -> Result<()> {
    check_output_aliases(
        option,
        output,
        config_path,
        config,
        bounds,
        others,
        fold_case,
    )?;
    // Before a file exists, identity cannot rule out an alias with a journal.
    ensure!(
        config.store.is_none() || !board_forge::store::has_companion_suffix(output),
        "{option} must not use a SQLite companion suffix when store is configured"
    );
    Ok(())
}

fn check_output_aliases(
    option: &str,
    output: &Path,
    config_path: &Path,
    config: &Config,
    bounds: &[PathBuf],
    others: &[&Path],
    fold_case: bool,
) -> Result<()> {
    #[cfg(unix)]
    fn same_file(left: &Path, right: &Path) -> bool {
        use std::os::unix::fs::MetadataExt;
        match (left.metadata(), right.metadata()) {
            (Ok(left), Ok(right)) => (left.dev(), left.ino()) == (right.dev(), right.ino()),
            _ => false,
        }
    }

    #[cfg(not(unix))]
    fn same_file(_left: &Path, _right: &Path) -> bool {
        false // Existing paths are compared after canonicalization below.
    }

    fn destination(option: &str, path: &Path) -> Result<PathBuf> {
        // Writing through a dangling link can create an alias that
        // canonicalize cannot resolve before the pass writes.
        if let Ok(metadata) = std::fs::symlink_metadata(path) {
            ensure!(
                !metadata.is_symlink(),
                "{option} and other pass file paths must not be symlinks: {}",
                path.display()
            );
        }
        if let Ok(resolved) = path.canonicalize() {
            return Ok(resolved);
        }
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let name = path.file_name().context("expected a file path")?;
        Ok(parent
            .canonicalize()
            .unwrap_or(std::path::absolute(parent)?)
            .join(name))
    }
    let output = destination(option, output)?;
    let store = config.store.as_deref().map(Path::new);
    let companions = store.map(board_forge::store::companion_paths);
    // The pass never writes the configuration, so a link to it may resolve.
    let config_path = config_path.canonicalize().unwrap_or(config_path.into());
    for path in [
        Some(config_path.as_path()),
        config.state.as_deref().map(Path::new),
        store,
        config.living_status.as_deref().map(Path::new),
    ]
    .into_iter()
    .flatten()
    .chain(bounds.iter().map(PathBuf::as_path))
    .chain(companions.iter().flatten().map(PathBuf::as_path))
    .chain(others.iter().copied())
    {
        // Before either file exists, identity cannot reveal an alias through
        // case folding, so refuse spellings that differ only in ASCII case.
        let other = destination(option, path)?;
        let alias = if fold_case {
            output
                .to_string_lossy()
                .eq_ignore_ascii_case(&other.to_string_lossy())
        } else {
            output == other
        };
        ensure!(
            !alias && !same_file(&output, path),
            "{option} must differ from {}",
            path.display()
        );
    }
    Ok(())
}

/// The sidecar is optional. Existing pass inputs and outputs keep their paths,
/// including when the sidecar or one of its SQLite companions would alias them.
fn check_steps_path(
    store: &Path,
    config_path: &Path,
    config: &Config,
    bounds: &[PathBuf],
    others: &[&Path],
) -> Result<()> {
    let steps = board_forge::store::steps_path(store);
    for output in board_forge::store::companion_paths(&steps)
        .iter()
        .chain([&steps])
    {
        check_output_aliases(
            "steps database",
            output,
            config_path,
            config,
            bounds,
            others,
            true,
        )?;
    }
    Ok(())
}

#[derive(clap::Subcommand)]
pub enum PassCommand {
    /// After an applying pass in GitHub Actions (GITHUB_REPOSITORY, GITHUB_RUN_ID): wait until --wait-minutes after this run started, wake optional stale auxiliary workflows, then dispatch --workflow unless a newer applying run of it on --branch is still to finish; GH_TOKEN needs actions: write (docs/pass/next-pass.md#the-next-pass).
    Next(Next),
}

#[derive(clap::Args)]
pub struct Next {
    /// The pass workflow to dispatch, such as pass.yml; its runs are the ones checked for a newer applying run.
    #[arg(long, value_name = "FILE")]
    pub workflow: String,
    /// The default branch: the ref dispatched, and the branch whose runs are read.
    #[arg(long)]
    pub branch: String,
    /// An input of the pass dispatch, such as apply=true. Repeatable.
    #[arg(long, value_name = "NAME=VALUE", value_parser = input)]
    pub input: Vec<(String, String)>,
    /// The run title of a dispatched pass that applies; a scheduled run always counts as applying.
    #[arg(long, value_name = "TITLE")]
    pub apply_title: String,
    /// The pass interval: start the next pass this many minutes after this run started, never waiting longer.
    #[arg(long, value_name = "MINUTES")]
    pub wait_minutes: u64,
    /// A supervisor workflow to start, before the pass, when its newest run on --branch, ignoring issue_comment runs, is at least --supervisor-stale-minutes old or is not among its newest 100. Its failures only warn.
    #[arg(long, value_name = "FILE", requires = "supervisor_stale_minutes")]
    pub supervisor_workflow: Option<String>,
    /// How old the supervisor's newest run may be before it is started.
    #[arg(long, value_name = "MINUTES", requires = "supervisor_workflow")]
    pub supervisor_stale_minutes: Option<u64>,
    /// An input of the supervisor dispatch, such as session=false. Repeatable.
    #[arg(long, value_name = "NAME=VALUE", value_parser = input, requires = "supervisor_workflow")]
    pub supervisor_input: Vec<(String, String)>,
    /// A release-train workflow to start before the pass when its newest run on --branch is at least --train-stale-minutes old or is not among its newest 100. All run events count. Its failures only warn. Off unless supplied.
    #[arg(long, value_name = "FILE", requires = "train_stale_minutes")]
    pub train_workflow: Option<String>,
    /// How old the train's newest run may be before it is started; independent of the supervisor.
    #[arg(long, value_name = "MINUTES", requires = "train_workflow")]
    pub train_stale_minutes: Option<u64>,
    /// An input of the train dispatch. Repeatable.
    #[arg(long, value_name = "NAME=VALUE", value_parser = input, requires = "train_workflow")]
    pub train_input: Vec<(String, String)>,
    /// Print what would wait and start; wait for and start nothing.
    #[arg(long)]
    pub dry_run: bool,
}

fn input(text: &str) -> Result<(String, String)> {
    let (name, value) = text
        .split_once('=')
        .with_context(|| format!("{text:?} is not NAME=VALUE"))?;
    ensure!(!name.is_empty(), "{text:?} has no input name");
    Ok((name.into(), value.into()))
}

fn next(args: &Next, out: &mut impl Write) -> Result<()> {
    use board_forge::pass::next::{self, Supervisor, Workflow};
    let var = |name| {
        std::env::var(name)
            .with_context(|| format!("pass next runs in a GitHub Actions run, which sets {name}"))
    };
    let workflow = |file: &str, inputs: &[(String, String)]| {
        let mut workflow = Workflow {
            file: file.into(),
            inputs: Default::default(),
        };
        for (name, value) in inputs {
            let first = workflow.inputs.insert(name.clone(), value.clone());
            ensure!(first.is_none(), "input {name} of {file} given twice");
        }
        Ok(workflow)
    };
    let minutes = |m: u64| Duration::from_secs(m.saturating_mul(60));
    let supervisor = match (&args.supervisor_workflow, args.supervisor_stale_minutes) {
        (Some(file), Some(stale)) => Some(Supervisor {
            workflow: workflow(file, &args.supervisor_input)?,
            stale: minutes(stale),
        }),
        _ => None,
    };
    let settings = next::Settings {
        repository: var("GITHUB_REPOSITORY")?,
        run: var("GITHUB_RUN_ID")?.parse().context("GITHUB_RUN_ID")?,
        branch: args.branch.clone(),
        pass: workflow(&args.workflow, &args.input)?,
        apply_title: args.apply_title.clone(),
        interval: minutes(args.wait_minutes),
        supervisor,
        train: match (&args.train_workflow, args.train_stale_minutes) {
            (Some(file), Some(stale)) => Some(Supervisor {
                workflow: workflow(file, &args.train_input)?,
                stale: minutes(stale),
            }),
            _ => None,
        },
        dry_run: args.dry_run,
    };
    settings.validate()?;
    // A deadline already past: the client waits out no rate limit itself, so
    // `pass next`'s own four tries bound each call, as GitHub's job timeout
    // would otherwise end it mid-wait.
    let fallback = crate::credentials::Fallback::unless_applying(!args.dry_run);
    let client = crate::credentials::github(fallback)?.retry_within(Instant::now());
    next::run(
        &client,
        &next::SystemClock,
        &settings,
        out,
        &mut std::io::stderr().lock(),
    )
}

/// A preview through `live` whose reads are saved to `path` as a replay fixture.
fn record_pass<C: Rest + Transport + GraphQl + pass::Broker>(
    runtime: &Runtime,
    live: &C,
    config: &Config,
    (path, limits): (&PathBuf, Limits),
    now: time::OffsetDateTime,
) -> Result<Report> {
    let recorder = Recorder::new(live);
    let preview = (Mode::Preview, limits);
    let pass = pass::run(&recorder, &recorder, config, State::default(), preview, now);
    let report = runtime.block_on(pass)?;
    std::fs::write(path, recorder.fixture_with_seed(now, report.shuffle_seed)?)
        .with_context(|| format!("write {}", path.display()))?;
    Ok(report)
}

/// Set to `true` in every GitHub Actions run.
const ACTIONS_VAR: &str = "GITHUB_ACTIONS";

/// How an applying pass is kept from racing the scheduled one: in GitHub
/// Actions by its run ([`own_run`]); outside, only by its caps, so both must
/// be given in config or flags. Checked before any token is read.
fn apply_mode(limits: Limits) -> Result<Option<PassRun>> {
    if std::env::var(ACTIONS_VAR).as_deref() == Ok("true") {
        return own_run().map(Some);
    }
    if limits.dispatch.is_none() || limits.writes.is_none() {
        bail!(
            "--apply outside GitHub Actions needs both --max-dispatch and --max-writes (or config maxDispatch and maxWrites): a local pass is not serialized against the scheduled workflow, so its caps bound what it can do"
        );
    }
    Ok(None)
}

/// The GitHub Actions run this applying pass is in ([`PassRun`]).
fn own_run() -> Result<PassRun> {
    let var = |name| {
        std::env::var(name).with_context(|| {
            format!(
                "--apply runs in a GitHub Actions run, which sets {name}, so that two passes never start work at once"
            )
        })
    };
    let repository = var("GITHUB_REPOSITORY")?;
    board_forge::poll::validate_repository(&repository).context("GITHUB_REPOSITORY")?;
    let id = var("GITHUB_RUN_ID")?.parse().context("GITHUB_RUN_ID")?;
    Ok(PassRun { repository, id })
}

/// `GITHUB_RUN_ATTEMPT`, where it names one.
fn run_attempt() -> Option<u64> {
    std::env::var("GITHUB_RUN_ATTEMPT").ok()?.parse().ok()
}

/// Refuse `path` for --passes-out where anything, a link included, is
/// there before the pass, so a file left from an earlier pass is never
/// taken for this one's outcome.
fn check_absent(path: &Path) -> Result<()> {
    ensure!(
        std::fs::symlink_metadata(path).is_err(),
        "--passes-out must name a file that does not exist yet: {}",
        path.display()
    );
    Ok(())
}

/// Write `value` to `path` as a new file: never over the pass's state,
/// store, configuration or any other file, whatever path it is given.
/// Owner-only, since the record names private repositories' issues and runs.
fn write_new(path: &Path, value: &serde_json::Value) -> Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .with_context(|| format!("create new file {}", path.display()))?;
    file.write_all(&serde_json::to_vec(value)?)
        .with_context(|| format!("write {}", path.display()))
}

/// Forgejo exports its own Actions variables and GitHub-compatible aliases.
/// Check the server before reading credentials: an environment from another
/// instance must not serialize against the wrong pass workflow.
fn forgejo_apply_mode(
    board: &board_forge::forgejo::Config,
    limits: Limits,
) -> Result<Option<PassRun>> {
    let var = |key: &str| {
        std::env::var(format!("FORGEJO_{key}")).or_else(|_| std::env::var(format!("GITHUB_{key}")))
    };
    if var("ACTIONS").as_deref() == Ok("true") {
        let server = var("SERVER_URL").context("Forgejo Actions needs SERVER_URL")?;
        ensure!(
            server.trim_end_matches('/') == board.url.as_str().trim_end_matches('/'),
            "Actions server URL differs from configured board.url"
        );
        let repository = var("REPOSITORY").context("Forgejo Actions needs REPOSITORY")?;
        board_forge::forgejo::validate_repository(&repository)?;
        let id = var("RUN_ID")
            .context("Forgejo Actions needs RUN_ID")?
            .parse()
            .context("Forgejo RUN_ID")?;
        ensure!(id > 0, "invalid Forgejo RUN_ID");
        return Ok(Some(PassRun { repository, id }));
    }
    ensure!(
        limits.dispatch.is_some() && limits.writes.is_some(),
        "--apply outside Forgejo Actions needs both --max-dispatch and --max-writes (or config maxDispatch and maxWrites)"
    );
    Ok(None)
}

fn read(path: &PathBuf) -> Result<String> {
    std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
}

/// One pass: a line per decision on stdout, after one saying whether it
/// previews or applies, and a summary of its caps last. Any failed operation
/// fails the command, after the rest of the pass has run.
pub fn run(args: &Pass, runtime: &Runtime, out: &mut impl Write) -> Result<()> {
    if let Some(PassCommand::Next(args)) = &args.command {
        return next(args, out);
    }
    let default_path = PathBuf::from(".github/pass.json");
    let path = args.config.as_ref().unwrap_or(&default_path);
    let mut config = parse_config(path)?;
    for (option, selected) in [
        ("--pull", args.pull.is_some()),
        ("--thread", args.thread.is_some()),
    ] {
        ensure!(
            !selected || config.forgejo_board().is_none(),
            "unsupported_capability: {option}: GitHub-only"
        );
    }
    ensure!(
        !config.public_state || !args.apply || args.pull.is_none(),
        "publicState cannot be used with --apply --pull"
    );
    // The lease keeps it from writing beside the scheduled pass or another
    // --thread, whose intake claims could otherwise both win.
    ensure!(
        !args.apply || args.thread.is_none() || config.controller_lease.is_some(),
        "--thread --apply needs controllerLease, so that it never writes beside another applying pass"
    );
    ensure!(
        !config.public_state || args.cache.is_none(),
        "publicState cannot be used with --cache, which keeps private responses"
    );
    config.pull = args.pull.clone();
    config.thread = args.thread.clone();
    // A thread run leaves the scheduled pass's state, store and cache alone.
    let saves = args.apply && args.thread.is_none();
    if !args.check_config {
        eprintln!("{}", config.off_feature_summary());
    }
    let limits = Limits {
        dispatch: args.max_dispatch.or(config.max_dispatch),
        writes: args.max_writes.or(config.max_writes),
        status_changes: args.max_status_changes.or(config.max_status_changes),
    };
    let bounds = if args.fix_bounds.is_empty() {
        let directory = path.parent().context("config has no parent directory")?;
        config
            .fix_bounds_files
            .iter()
            .map(|file| directory.join(file))
            .collect::<Vec<_>>()
    } else {
        args.fix_bounds.clone()
    };
    if let Some(cache) = &args.cache {
        check_cache_path(cache, path, &config, &bounds)?;
    }
    if let (Some(out), None) = (&args.passes_out, config.forgejo_board()) {
        check_absent(out)?;
        let cache = args.cache.as_deref();
        check_output_path(
            "--passes-out",
            out,
            path,
            &config,
            &bounds,
            cache.as_slice(),
            true,
        )?;
    }
    if let Some(board) = config.forgejo_board() {
        // Stop unsupported operations before opening files or looking up any
        // credentials, including the GitHub apply/record/replay paths below.
        for (supplied, option, reason) in [
            (
                !bounds.is_empty(),
                "--fix-bounds",
                "PR follow-up has no reviewed Forgejo equivalent",
            ),
            (
                args.record.is_some() && args.replay.is_some(),
                "--record with --replay",
                "a seeded recording is GitHub-only",
            ),
            (
                args.attribute_rest_root,
                "--attribute-rest-root",
                "REST root attribution is GitHub-only",
            ),
            (
                args.seed.is_some(),
                "--seed",
                "the pass shuffle is GitHub-only",
            ),
            (
                args.passes_out.is_some(),
                "--passes-out",
                "the pass outcome is GitHub-only",
            ),
        ] {
            ensure!(!supplied, "unsupported_capability: {option}: {reason}");
        }
        if args.check_config {
            writeln!(out, "{CONFIG_OK}")?;
            return Ok(());
        }
        if let Some(path) = &args.replay {
            // No client, broker or credential variable: only the fixture.
            let value = serde_json::from_str(&read(path)?)
                .with_context(|| format!("decode {}", path.display()))?;
            let replay = pass::forgejo::Replay::from_json(&value, board)
                .with_context(|| format!("{}", path.display()))?;
            writeln!(out, "pass: preview")?;
            let preview = (Mode::Preview, limits);
            let report = pass::forgejo::run(&replay, &replay, &config, preview, replay.now)?;
            let finished = replay.finish();
            print_report(&report, out, args.verbose)?;
            return finished.with_context(|| format!("{} replayed another pass", path.display()));
        }
        let own = args
            .apply
            .then(|| forgejo_apply_mode(board, limits))
            .transpose()?;
        let mode = match &own {
            None => Mode::Preview,
            Some(Some(own)) => Mode::Actions(own),
            Some(None) => Mode::Local,
        };
        if let Some(warning) = board.plain_http_warning() {
            eprintln!("{warning}");
        }
        let client = board_forge::forgejo::Client::from_env(board)?;
        let broker = pass::HttpBroker::default();
        writeln!(
            out,
            "pass: {}",
            if args.apply { "apply" } else { "preview" }
        )?;
        if matches!(mode, Mode::Local) {
            writeln!(
                out,
                "warning: applying outside Forgejo Actions, not serialized against the scheduled workflow's passes"
            )?;
        }
        let now = time::OffsetDateTime::now_utc();
        let report = match &args.record {
            // A preview: --record conflicts with --apply.
            Some(path) => {
                let recorder = pass::forgejo::Recorder::new(&client, &broker, board);
                let report =
                    pass::forgejo::run(&recorder, &recorder, &config, (mode, limits), now)?;
                std::fs::write(path, recorder.fixture(now)?)
                    .with_context(|| format!("write {}", path.display()))?;
                report
            }
            None => pass::forgejo::run(&client, &broker, &config, (mode, limits), now)?,
        };
        return print_report(&report, out, args.verbose);
    }
    config.fix_bounds = FixBoundsSet::read(&bounds)?;
    if args.check_config {
        if config.has_repository_sources() {
            let client = crate::credentials::github(crate::credentials::Fallback::Gh)?
                .retry_within(
                    Instant::now()
                        + Duration::from_secs(board_forge::repository_lists::RESOLUTION_SECONDS),
                );
            let mut lines = Vec::new();
            config.resolve(&client, &mut lines)?;
            for line in lines {
                if args.verbose || !line.starts_with("repositories: detail ") {
                    eprintln!("{}", escape_stalled_head_delimiter(&line));
                }
            }
        }
        writeln!(out, "{CONFIG_OK}")?;
        return Ok(());
    }
    let own = args.apply.then(|| apply_mode(limits)).transpose()?;
    // Refuse before forge writes if the configured state cannot be saved
    // afterward because its directory is missing or is not a directory.
    if let (true, Some(None), Some(state)) = (saves, &own, &config.state) {
        let parent = Path::new(state)
            .parent()
            .with_context(|| format!("state file {state} has no parent directory"))?;
        let parent = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        ensure!(
            parent.is_dir(),
            "state file parent {} must be an existing directory; create it or change the configured state path",
            parent.display()
        );
    }
    writeln!(
        out,
        "pass: {}",
        if args.apply { "apply" } else { "preview" }
    )?;
    if let Some(None) = own {
        writeln!(
            out,
            "warning: applying outside GitHub Actions, not serialized against the scheduled workflow's passes"
        )?;
    }
    let replay = match &args.replay {
        Some(path) => {
            let value = serde_json::from_str(&read(path)?)
                .with_context(|| format!("decode {}", path.display()))?;
            Some(Replay::from_json_with_seed(&value)?)
        }
        None => None,
    };
    let report = match (&replay, &args.record) {
        (Some((replay, seed)), None) => runtime.block_on(pass::run_replay(
            replay,
            &config,
            limits,
            args.attribute_rest_root,
            args.seed.or(seed.filter(|_| config.shuffle_walk)),
        ))?,
        (seed, record) => {
            let now = time::OffsetDateTime::now_utc();
            // No wait under a rate limit outlasts the pass's time bound,
            // which starts with it.
            let deadline = Instant::now() + Duration::from_secs(pass::PASS_SECONDS_LIMIT);
            let client = crate::credentials::github(crate::credentials::Fallback::Gh)?
                .retry_within(deadline)
                .retry_read_transport(config.retry_transport);
            match (seed, record) {
                (Some((seed, _)), Some(path)) => {
                    let seeded = Seeded {
                        seed,
                        live: &client,
                    };
                    record_pass(runtime, &seeded, &config, (path, limits), now)?
                }
                (None, Some(path)) => record_pass(runtime, &client, &config, (path, limits), now)?,
                (_, None) => {
                    let mode = match &own {
                        None => Mode::Preview,
                        Some(Some(own)) => Mode::Actions(own),
                        Some(None) => Mode::Local,
                    };
                    let dispatcher = Client::from_var("DISPATCH_TOKEN").map(|dispatcher| {
                        dispatcher
                            .retry_within(deadline)
                            .retry_read_transport(config.retry_transport)
                    });
                    let dispatcher = dispatcher.as_ref().unwrap_or(&client);
                    let report = run_saved(
                        (args, runtime),
                        &config,
                        (path, &bounds),
                        (&client, dispatcher),
                        (mode, limits),
                        now,
                    )?;
                    if args.apply
                        && !report.skipped
                        && let (Ok(own), Some(attempt)) = (own_run(), run_attempt())
                    {
                        use board_forge::supervise::health::measure::{LOG_PREFIX, pass_log};
                        let _ = writeln!(
                            std::io::stderr().lock(),
                            "{LOG_PREFIX}{}",
                            pass_log(&report, own.id, attempt)
                        );
                    }
                    report
                }
            }
        }
    };
    print_report(&report, out, args.verbose)
}

/// The pass from the state its configuration names, with `client` and
/// `dispatcher`, saving what it leaves for the next where it applies.
fn run_saved<C: Rest + Transport + GraphQl + pass::Broker>(
    (args, runtime): (&Pass, &Runtime),
    config: &Config,
    (path, bounds): (&Path, &[PathBuf]),
    (client, dispatcher): (&C, &C),
    (mode, limits): (Mode<'_>, Limits),
    now: time::OffsetDateTime,
) -> Result<Report> {
    let lost = config.stateless_losses();
    if !lost.is_empty() {
        eprintln!(
            "warning: no state in {}, so this pass keeps nothing for the next: {}",
            path.display(),
            lost.join("; ")
        );
    }
    // Only an applying pass writes state; a preview reads it.
    let mut state = match config.state.as_deref() {
        Some(path) if config.public_state => public_start(path, &config.follow),
        Some(path) => load_state(path, None),
        None => State::default(),
    };
    let public = state.public;
    let cache_bytes = args.cache_bytes.unwrap_or(ResponseCache::DEFAULT_BYTES);
    if let Some(path) = &args.cache {
        ResponseCache::restore(path, cache_bytes, &mut state);
    }
    if let (true, Some(path)) = (config.change_sweep_hours > 0, &config.store) {
        state.changes = load_changes(path);
    }
    let mut saved = Ok(());
    let mut save = |report: &mut Report, still_held: &dyn Fn() -> bool| {
        saved = save_pass(
            args,
            config,
            (path, bounds),
            public,
            report,
            (now, still_held),
        );
    };
    let ran = runtime.block_on(pass::run_with_save(
        (client, dispatcher),
        config,
        state,
        (mode, limits),
        now,
        args.cache.as_ref().map(|_| cache_bytes),
        (config.state.is_some() || config.store.is_some()).then_some(&mut save as _),
    ));
    let outcome = args.passes_out.as_ref().and_then(|out| {
        let document = pass::outcome::document(
            mode,
            run_attempt(),
            (now, time::OffsetDateTime::now_utc()),
            ran.as_ref(),
        )?;
        Some((out, document))
    });
    // Last, once every file the pass writes exists: an alias
    // of one that no path check could see before it existed
    // (e.g. case folding) then makes the new file's creation
    // fail instead of a later write replacing the outcome.
    // Only a failed pass has an outcome, and the command fails
    // with it, so a write error only warns.
    if let Some((out, document)) = outcome
        && let Err(error) = write_new(out, &document)
    {
        eprintln!("warning: pass outcome not written: {error:#}");
    }
    ran.and_then(|report| saved.map(|()| report))
}

/// The earlier lookup that `brief` and `watch` keep, unlike
/// [`crate::credentials`]: no time bound on gh, even in CI
/// (docs/pass/credentials.md#local-github-credentials).
pub(crate) fn pass_client() -> Result<Client> {
    Client::from_env_or_else(|| {
        let mut command = std::process::Command::new("gh");
        // This client talks to api.github.com, even when gh's default host
        // (GH_HOST) is an enterprise instance. Never borrow that host's token.
        command.args(["auth", "token", "--hostname", "github.com"]);
        gh_token(command)
            .map_err(|_| anyhow::Error::from(board_forge::github::AuthenticationRequired))
            .context("pass needs GH_TOKEN, GITHUB_TOKEN or a working gh auth login for github.com")
    })
}

/// Do not forward gh's stdout/stderr, including on failure: either may contain
/// credentials. This is a local credential lookup, not a forge request.
fn gh_token(mut command: std::process::Command) -> Result<String> {
    use std::process::Stdio;

    let output = command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .context("run gh auth token")?;
    ensure!(output.status.success(), "gh auth token failed");
    crate::credentials::gh_output_token(output.stdout)
}

/// This file is supplied only by the trusted previous pass in the chain.
/// Missing, oversized or unreadable state costs requests, not availability.
fn load_state(path: &str, public_follow: Option<&[String]>) -> State {
    let load = || -> Result<State> {
        use std::io::Read;
        let file = std::fs::File::open(path)?;
        let mut bytes = Vec::new();
        file.take(pass::STATE_BYTES + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= pass::STATE_BYTES,
            "pass state is too large"
        );
        if let Some(follow) = public_follow {
            pass::public_state::decode(&bytes, follow)
        } else {
            State::from_json(&serde_json::from_slice(&bytes)?)
        }
    };
    match load() {
        Ok(state) => state,
        Err(_) => {
            eprintln!("warning: missing or unreadable pass state; starting cold");
            State::default()
        }
    }
}

/// Saves what an applying pass leaves for the next: its state or public
/// state, store, stage 2's steps and response cache. The pass calls this
/// while it still holds any configured lease, and never for `--thread`.
fn save_pass(
    args: &Pass,
    config: &Config,
    (path, bounds): (&Path, &[PathBuf]),
    public: Option<pass::public_state::Position>,
    report: &mut Report,
    (now, still_held): (time::OffsetDateTime, &dyn Fn() -> bool),
) -> Result<()> {
    let mut cache = None;
    let wrote_state = args.apply && config.state.is_some() && report.state.is_some();
    if let (true, Some(state_path), Some(public)) = (args.apply, &config.state, public) {
        save_public_state(state_path, public, report)?;
    } else if let (true, Some(state_path), Some(state)) =
        (args.apply, &config.state, &mut report.state)
    {
        cache = args.cache.as_ref().and_then(|_| ResponseCache::take(state));
        let bytes = serde_json::to_vec(&state.to_json())?;
        ensure!(
            bytes.len() as u64 <= pass::STATE_BYTES,
            "pass state exceeds {} bytes",
            pass::STATE_BYTES
        );
        std::fs::write(state_path, bytes).with_context(|| format!("write {state_path}"))?;
    }
    let stored = match (args.apply, &config.store) {
        (true, Some(store)) => {
            if wrote_state && !still_held() {
                return Ok(());
            }
            save_store(store, report, now)
        }
        _ => true,
    };
    if let (Some(cache_path), Some(cache)) = (&args.cache, cache) {
        // The files could not be compared by identity until
        // state and store existed (e.g. case-folded aliases),
        // so skip the write if the store was not saved.
        let saved = if stored {
            check_cache_path(cache_path, path, config, bounds).and_then(|()| {
                if still_held() {
                    cache.save(cache_path)?;
                }
                Ok(())
            })
        } else {
            Err(anyhow::anyhow!("the store was not saved"))
        };
        if let Err(error) = saved {
            eprintln!(
                "warning: could not save pass response cache {}: {error:#}",
                cache_path.display()
            );
        }
    }
    if args.apply
        && stored
        && let Some(store) = &config.store
        && let Some(steps) = &report.records.borrow().steps
    {
        let others: Vec<_> = [args.cache.as_deref(), args.passes_out.as_deref()]
            .into_iter()
            .flatten()
            .collect();
        match check_steps_path(Path::new(store), path, config, bounds, &others) {
            Ok(()) if still_held() => save_steps(store, steps, now),
            Ok(()) => (),
            Err(error) => eprintln!(
                "warning: stage 2 steps not recorded: {}",
                board_forge::why::clean(&format!("{error:#}"))
            ),
        }
    }
    Ok(())
}

/// Where a `publicState` pass starts, from the first position where the file
/// is missing or not a public one. Nothing writes the file before the pass
/// has validated its inputs and run, so a rejected configuration cannot
/// clobber a file the state path aliases.
fn public_start(path: &str, follow: &[String]) -> State {
    let position = load_state(path, Some(follow)).public.unwrap_or_default();
    pass::public_state::state(position, follow)
}

/// Written once the pass has validated its inputs and run, whatever failures
/// it reports; the caller uploads it by its format (docs/pass/public-state.md#public-state).
/// As with private state, a pass that leaves none, such as one deferred by a
/// zero request budget, writes nothing.
fn save_public_state(
    path: &str,
    public: pass::public_state::Position,
    report: &Report,
) -> Result<()> {
    if report.state.is_none() {
        return Ok(());
    }
    pass::public_state::save(path.as_ref(), public.after(report))
}

/// The changes watermarks in the store, read only, for stage 0; none where
/// there are none yet or the store cannot be read, which stage 2 walks in
/// full.
fn load_changes(path: &str) -> Option<board_forge::changes::diff::State> {
    match board_forge::store::changes(std::path::Path::new(path)) {
        Ok(changes) => changes,
        Err(error) => {
            eprintln!("warning: store {path}: no changes watermarks read: {error:#}");
            None
        }
    }
}

/// Record the pass's dispatch records, triage verdicts, plans, holds,
/// and changes watermarks in the store.
/// No decision reads it yet, so a store that cannot be saved only warns:
/// the pass's own writes are done, and the next pass rebuilds it.
/// Whether the store was saved.
fn save_store(path: &str, report: &Report, now: time::OffsetDateTime) -> bool {
    let records = report.records.borrow();
    match board_forge::store::save(std::path::Path::new(path), &records, now) {
        Ok(saved) => {
            if let Some(why) = &saved.rebuilt {
                eprintln!("store: rebuilt {path} ({why}) from this pass's reads");
            }
            let watermarks = saved
                .watermarks
                .map(|n| format!(", {n} watermark(s)"))
                .unwrap_or_default();
            eprintln!(
                "store: {} dispatch record(s), {} triage verdict(s), {} plan(s), {} hold(s){watermarks}",
                saved.dispatches, saved.verdicts, saved.plans, saved.holds
            );
            true
        }
        Err(error) => {
            eprintln!("warning: store {path} not saved: {error:#}");
            false
        }
    }
}

/// Record stage 2's steps beside the store; display only, so a failure
/// only warns.
fn save_steps(path: &str, steps: &board_forge::store::Steps, now: time::OffsetDateTime) {
    let store = std::path::Path::new(path);
    let file = board_forge::store::steps_path(store);
    let file = file.display();
    // SQLite's diagnostics can quote the cached database's own text.
    use board_forge::why::clean;
    match board_forge::store::record_steps(store, steps, now) {
        Ok(saved) => {
            if let Some(why) = &saved.rebuilt {
                eprintln!("store: rebuilt {file} ({})", clean(why));
            }
            if saved.full {
                eprintln!("warning: {file} is at its size bound; stage 2's steps not recorded");
            }
            eprintln!("store: {} step(s)", saved.steps);
        }
        Err(error) => eprintln!(
            "warning: {file} not saved: {}",
            clean(&format!("{error:#}"))
        ),
    }
}

fn print_report(report: &Report, out: &mut impl Write, verbose: bool) -> Result<()> {
    for (index, line) in report.lines.iter().enumerate() {
        if verbose || !line.starts_with("repositories: detail ") {
            write_decision(out, "", line, report.stalled_heads.get(&index))?;
        }
    }
    write_decision(out, "", &report.summary_line(), None)?;
    ensure!(report.failures == 0, "{}", report.failure_summary());
    Ok(())
}

#[cfg(test)]
mod next_tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn stalled_head_delimiter_is_reserved_in_pass_diagnostics() {
        use board_forge::poll::STALLED_HEAD_SUFFIX;
        use serde_json::{Value, json};

        let mut report = Report::default();
        let diagnostic = "epic plan refused: unknown action\ncontinuation; stalled-head: null";
        report.lines.push(diagnostic.into());
        let mut out = Vec::new();
        print_report(&report, &mut out, false).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(!text.contains(STALLED_HEAD_SUFFIX), "{text}");
        assert!(
            text.contains(r"continuation; stalled-head\x3a null"),
            "{text}"
        );

        let receipt = json!({"failed_checks": [{
            "name": "ci; stalled-head: name\nnext",
            "untrusted_reported_url": "https://example.org/::literal/##[literal",
        }]});
        report
            .lines
            .push("org/repo#7 needs-human: check ci; stalled-head: name\nnext".into());
        report.stalled_heads.insert(1, receipt.clone());
        report.lines.push(diagnostic.into());
        let mut out = Vec::new();
        print_report(&report, &mut out, false).unwrap();
        let text = String::from_utf8(out).unwrap();
        let framed: Vec<_> = text
            .lines()
            .filter_map(|line| line.split_once(STALLED_HEAD_SUFFIX))
            .collect();
        assert_eq!(framed.len(), 1, "{text}");
        let (decision, data) = framed[0];
        assert_eq!(
            decision,
            r"org/repo#7 needs-human: check ci; stalled-head\x3a name\nnext"
        );
        assert!(!data.contains("::") && !data.contains("##["), "{data}");
        assert_eq!(serde_json::from_str::<Value>(data).unwrap(), receipt);
    }

    #[test]
    fn separate_cache_flags_are_opt_in_and_bounded() {
        #[derive(Parser)]
        struct Args {
            #[command(flatten)]
            pass: Pass,
        }
        let decode = |extra: &[&str]| {
            Args::try_parse_from(["pass"].into_iter().chain(extra.iter().copied()))
        };
        let legacy = decode(&[]).unwrap().pass;
        assert_eq!((legacy.cache, legacy.cache_bytes), (None, None));
        let separate = decode(&["--cache", "responses.json", "--cache-bytes", "268435457"])
            .unwrap()
            .pass;
        assert_eq!(separate.cache.as_deref(), Some(Path::new("responses.json")));
        assert_eq!(separate.cache_bytes, Some(256 * 1024 * 1024 + 1));
        for flags in [
            &["--cache-bytes", "1"][..],
            &["--cache", "responses.json", "--cache-bytes", "0"],
            &["--cache", "responses.json", "--replay", "fixture.json"],
            &["--cache", "responses.json", "--check-config"],
        ] {
            assert!(decode(flags).is_err(), "{flags:?}");
        }
    }

    #[test]
    fn pull_selection_is_explicit_preview_and_keeps_local_apply_caps() {
        #[derive(Parser)]
        struct Args {
            #[command(flatten)]
            pass: Pass,
        }
        let args = Args::try_parse_from(["pass", "--pull", "owner/repo#12"]).unwrap();
        assert!(!args.pass.apply);
        assert_eq!(args.pass.pull.unwrap().number, 12);
        for target in [
            "owner/repo",
            "owner/repo#0",
            "owner/repo#-1",
            "owner/repo#1#2",
            "https://github.com/owner/repo#1",
        ] {
            assert!(
                Args::try_parse_from(["pass", "--pull", target]).is_err(),
                "{target}"
            );
        }
        assert!(
            Args::try_parse_from(["pass", "--pull", "owner/repo#1", "--check-config"]).is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn gh_token_is_trimmed_and_failures_do_not_reveal_output() {
        for (script, expected) in [
            ("printf 'local-login-token\\n'", Some("local-login-token")),
            ("exit 0", None),
            ("printf 'two tokens'", None),
            ("printf '\\377'", None),
            (
                "printf 'private-output'; printf 'private-error' >&2; exit 1",
                None,
            ),
        ] {
            let mut command = std::process::Command::new("sh");
            command.args(["-c", script]);
            let result = gh_token(command);
            match expected {
                Some(token) => assert_eq!(result.unwrap(), token),
                None => {
                    let error = format!("{:#}", result.unwrap_err());
                    assert!(!error.contains("private-output"));
                    assert!(!error.contains("private-error"));
                    assert!(!error.contains("two tokens"));
                }
            }
        }
        assert!(gh_token(std::process::Command::new("/nonexistent/agent-board-gh")).is_err());
    }

    #[test]
    fn pass_state_is_optional_bounded_and_cold_on_decode_failure() {
        let path = std::env::temp_dir().join(format!(
            "agent-board-pass-state-{}.json",
            std::process::id()
        ));
        let name = path.to_str().unwrap();
        assert_eq!(load_state(name, None), State::default());
        std::fs::write(&path, b"not JSON").unwrap();
        assert_eq!(load_state(name, None), State::default());
        let state = State {
            interval_seconds: board_forge::poll::MIN_INTERVAL_SECONDS,
            ..State::default()
        };
        std::fs::write(&path, serde_json::to_vec(&state.to_json()).unwrap()).unwrap();
        assert_eq!(load_state(name, None), state);
        assert_eq!(load_state(name, Some(&[])), State::default());
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(pass::STATE_BYTES + 1)
            .unwrap();
        assert_eq!(load_state(name, None), State::default());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn pass_outcome_never_replaces_a_file() {
        let dir =
            std::env::temp_dir().join(format!("agent-board-passes-out-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("passes.json");
        let _ = std::fs::remove_file(&path);
        check_absent(&path).unwrap();
        let value = serde_json::json!({"schema": pass::outcome::SCHEMA});
        write_new(&path, &value).unwrap();
        let written: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(written, value);
        let error = write_new(&path, &serde_json::json!({})).unwrap_err();
        assert!(
            format!("{error:#}").contains("create new file"),
            "{error:#}"
        );
        let error = check_absent(&path).unwrap_err();
        assert!(error.to_string().contains("does not exist yet"), "{error}");
        assert_eq!(std::fs::read(&path).unwrap(), value.to_string().as_bytes());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
            // Not through a link, even one to a file not yet there.
            let link = dir.join("link.json");
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink(dir.join("absent.json"), &link).unwrap();
            assert!(check_absent(&link).is_err());
            assert!(write_new(&link, &value).is_err());
            assert!(!dir.join("absent.json").exists());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn outputs_cannot_alias_pass_files_or_sqlite_companions() {
        let config_path = Path::new("config.json");
        let mut config =
            Config::parse_sources(include_str!("../../../fixtures/pass/config.json")).unwrap();
        config.state = Some("state.json".into());
        config.store = Some("pass.db".into());
        config.living_status = Some("status.json".into());

        check_cache_path(Path::new("responses.json"), config_path, &config, &[]).unwrap();
        let cache = Path::new("responses.json");
        let passes_out = |path: &str| {
            check_output_path(
                "--passes-out",
                Path::new(path),
                config_path,
                &config,
                &[],
                &[cache],
                true,
            )
        };
        passes_out("passes.json").unwrap();
        passes_out("other.db-steps").unwrap();
        for path in ["pass.db-journal", "pass.db-wal", "pass.db-shm"] {
            let error = check_cache_path(Path::new(path), config_path, &config, &[]).unwrap_err();
            assert_eq!(
                error.to_string(),
                format!("--cache must differ from {path}")
            );
        }
        for path in [
            "pass.db-journal",
            "pass.db-wal",
            "pass.db-shm",
            "pass.db",
            "state.json",
            "config.json",
            "responses.json",
        ] {
            let error = passes_out(path).unwrap_err();
            assert_eq!(
                error.to_string(),
                format!("--passes-out must differ from {path}")
            );
        }
        // Neither file exists, so only the spelling can show a case-folded
        // alias, which the pass may later write over (or the reverse).
        for (path, other) in [
            ("State.json", "state.json"),
            ("PASS.DB", "pass.db"),
            ("Status.JSON", "status.json"),
            ("Responses.json", "responses.json"),
        ] {
            let error = passes_out(path).unwrap_err();
            assert_eq!(
                error.to_string(),
                format!("--passes-out must differ from {other}")
            );
        }
        // Another stem's companion may alias the store's through case folding.
        let error = passes_out("other.DB-WAL").unwrap_err();
        assert_eq!(
            error.to_string(),
            "--passes-out must not use a SQLite companion suffix when store is configured"
        );
    }

    /// With `controllerLease` set, an applying pass that does not take the
    /// lease, as another controller holds it or its budget leaves nothing
    /// for it, saves no file, as the holder may be writing them: its state,
    /// its store and the journal beside it stay as they were, and no steps
    /// are recorded. It still prints and succeeds.
    #[test]
    fn a_pass_without_the_lease_saves_nothing() {
        use board_forge::github::API_ROOT;
        use serde_json::{Value, json};
        use time::format_description::well_known::Rfc3339;

        #[derive(Parser)]
        struct Args {
            #[command(flatten)]
            pass: Pass,
        }
        let (repo, name) = ("cgwalters-forge/tracker", "agent-board/controller");
        let now = time::OffsetDateTime::now_utc();
        let stamp = |at: time::OffsetDateTime| at.format(&Rfc3339).unwrap();
        let get = |url: String, body: Value| json!({"request": {"get": url}, "answer": {"status": 200, "link": null, "body": body}});
        let held = json!({"holder": "rival1", "taken_at": stamp(now),
            "expires_at": stamp(now + time::Duration::minutes(5))});
        let lease = vec![
            get(
                format!("{API_ROOT}repos/{repo}/git/ref/{name}"),
                json!({"object": {"sha": "abc"}}),
            ),
            get(
                format!("{API_ROOT}repos/{repo}/git/commits/abc"),
                json!({"message": held.to_string()}),
            ),
        ];
        let pool = json!({"limit": 5000, "remaining": 0, "reset": 1700000000});
        let drained = vec![get(
            format!("{API_ROOT}rate_limit"),
            json!({"resources": {"core": pool, "graphql": pool}}),
        )];
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let args = Args::try_parse_from(["pass", "--apply"]).unwrap().pass;
        for (case, share, requests) in [("held", None, lease), ("no budget", Some(50), drained)] {
            let dir = std::env::temp_dir().join(format!(
                "agent-board-unleased-pass-{}-{}",
                std::process::id(),
                case.replace(' ', "-")
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let (state, store) = (dir.join("state.json"), dir.join("pass.db"));
            let journal = board_forge::store::companion_paths(&store)[0].clone();
            board_forge::store::save(&store, &Report::default().records.borrow(), now).unwrap();
            std::fs::write(&journal, "its journal").unwrap();
            std::fs::write(&state, State::default().to_json().to_string()).unwrap();
            let files = [&state, &store, &journal].map(|file| std::fs::read(file).unwrap());
            let mut config: Value =
                serde_json::from_str(include_str!("../../../fixtures/pass/config.json")).unwrap();
            config["controllerLease"] = json!({"repository": repo, "ref": name});
            if let Some(share) = share {
                config["requestShare"] = json!(share);
            }
            let mut config = Config::parse_sources(&config.to_string()).unwrap();
            config.state = Some(state.to_str().unwrap().into());
            config.store = Some(store.to_str().unwrap().into());
            let replay = Replay { now, requests };
            let report = run_saved(
                (&args, &runtime),
                &config,
                (&dir.join("pass.json"), &[]),
                (&replay, &replay),
                (Mode::Local, Limits::default()),
                now,
            )
            .unwrap();
            assert!(report.skipped, "{case}: {:#?}", report.lines);
            let after = [&state, &store, &journal].map(|file| std::fs::read(file).unwrap());
            assert_eq!(after, files, "{case}");
            assert!(!board_forge::store::steps_path(&store).exists(), "{case}");
            print_report(&report, &mut Vec::new(), false).unwrap();
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    use board_forge::poll::RestResponse;
    use serde_json::Value;
    use std::collections::BTreeMap;

    /// What happens to the controller lease ref while [`Leased`] runs a pass.
    #[derive(Clone, Copy, Debug)]
    enum Lease {
        /// Nothing: the pass holds it to the end.
        Kept,
        /// Another controller takes it over once the state file exists.
        TakenAfterState,
        /// Every read of it fails once the pass took it.
        Unreadable,
    }

    /// The pass recording, and a controller lease ref in a private
    /// repository that moves only by GitHub's fast forward.
    struct Leased<'a> {
        replay: Replay,
        case: Lease,
        state: &'a Path,
        /// The ref's commit, and each commit's message and parent.
        head: std::cell::RefCell<Option<String>>,
        commits: std::cell::RefCell<BTreeMap<String, (String, Option<String>)>>,
        taken: std::cell::Cell<bool>,
    }

    const LEASE_REPO: &str = "cgwalters-forge/tracker";

    const LEASE_REF: &str = "agent-board/controller";

    impl Leased<'_> {
        fn commit(&self, message: String, parent: Option<String>) -> String {
            let mut commits = self.commits.borrow_mut();
            let sha = format!("c{}", commits.len());
            commits.insert(sha.clone(), (message, parent));
            sha
        }

        fn message(&self) -> String {
            let head = self.head.borrow().clone().unwrap();
            self.commits.borrow()[&head].0.clone()
        }
    }

    impl Rest for Leased<'_> {
        fn cache_context(&self) -> Option<String> {
            Some("recorded".into())
        }

        fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<RestResponse> {
            use board_forge::github::API_ROOT;
            use serde_json::json;
            let Some(path) = url.strip_prefix(&format!("{API_ROOT}repos/{LEASE_REPO}")) else {
                return self.replay.get(url, validator);
            };
            let body = match path {
                "" => json!({"private": true}),
                _ if path == format!("/git/ref/{LEASE_REF}") => {
                    match self.case {
                        Lease::Unreadable if self.taken.get() => bail!("connection reset"),
                        Lease::TakenAfterState if self.state.exists() => {
                            let at = time::OffsetDateTime::now_utc() + time::Duration::minutes(10);
                            let at = at.format(&time::format_description::well_known::Rfc3339)?;
                            let rival =
                                json!({"holder": "rival1", "taken_at": at, "expires_at": at});
                            let sha = self.commit(rival.to_string(), self.head.borrow().clone());
                            *self.head.borrow_mut() = Some(sha);
                        }
                        _ => {}
                    }
                    match self.head.borrow().as_ref() {
                        Some(sha) => json!({"object": {"sha": sha}}),
                        None => bail!(board_forge::github::NotFound),
                    }
                }
                _ => {
                    let sha = path
                        .strip_prefix("/git/commits/")
                        .context(path.to_owned())?;
                    json!({"message": self.commits.borrow()[sha].0})
                }
            };
            Ok(RestResponse {
                status: 200,
                etag: None,
                last_modified: None,
                link: None,
                body,
            })
        }

        fn send(&self, method: &str, url: &str, body: &Value) -> Result<(u16, Value)> {
            use board_forge::github::API_ROOT;
            use serde_json::json;
            let git = format!("{API_ROOT}repos/{LEASE_REPO}/git");
            let Some(path) = url.strip_prefix(&git) else {
                return self.replay.send(method, url, body);
            };
            let parent = |sha: &str| self.commits.borrow()[sha].1.clone();
            let moved = (422, json!({"message": "Update is not a fast forward"}));
            Ok(match (method, path) {
                ("POST", "/trees") => (201, json!({"sha": "tree"})),
                ("POST", "/commits") => {
                    let parent = body["parents"][0].as_str().map(str::to_owned);
                    let message = body["message"].as_str().unwrap().to_owned();
                    (201, json!({"sha": self.commit(message, parent)}))
                }
                ("POST", "/refs") if self.head.borrow().is_none() => {
                    *self.head.borrow_mut() = body["sha"].as_str().map(str::to_owned);
                    self.taken.set(true);
                    (201, json!({}))
                }
                ("PATCH", _) => {
                    let sha = body["sha"].as_str().unwrap();
                    if parent(sha) != *self.head.borrow() {
                        return Ok(moved);
                    }
                    *self.head.borrow_mut() = Some(sha.to_owned());
                    self.taken.set(true);
                    (200, json!({}))
                }
                _ => bail!("unexpected {method} {url}"),
            })
        }
    }

    impl Transport for Leased<'_> {
        fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
            Transport::graphql(&self.replay, query, variables)
        }
    }

    impl GraphQl for Leased<'_> {
        async fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
            Transport::graphql(&self.replay, query, variables)
        }
    }

    impl pass::Broker for Leased<'_> {
        fn usage(&self, url: &str) -> Result<Value> {
            self.replay.usage(url)
        }

        fn grant(&self, url: &str) -> Result<Value> {
            self.replay.grant(url)
        }
    }

    /// An applying pass that holds `controllerLease` writes its state, store
    /// and response cache before it releases the lease. One that finds the
    /// lease taken over after it wrote its state writes nothing more and
    /// leaves the lease to its new holder; one that cannot read the lease
    /// before saving writes nothing, fails saying so, and still releases it.
    #[test]
    fn a_pass_saves_its_files_only_while_it_holds_the_lease() {
        #[derive(Parser)]
        struct Args {
            #[command(flatten)]
            pass: Pass,
        }
        let recording: Value =
            serde_json::from_str(include_str!("../../../fixtures/pass/board-2026-10-23.json"))
                .unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        // Which of the state, store and cache exist after the pass, what the
        // lease's last commit starts with, and its failure, if any.
        let cases = [
            (Lease::Kept, [true, true, true], "released by ", None),
            (
                Lease::TakenAfterState,
                [true, false, false],
                "{\"holder\":\"rival1\"",
                Some("controller lease lost: rival1 holds it"),
            ),
            (
                Lease::Unreadable,
                [false, false, false],
                "released by ",
                Some("controller lease not confirmed before saving: unreadable"),
            ),
        ];
        for (case, written, last, failure) in cases {
            let dir = std::env::temp_dir().join(format!(
                "agent-board-leased-pass-{}-{case:?}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let files = ["state.json", "pass.db", "responses.json"].map(|name| dir.join(name));
            let [state, store, cache] = &files;
            let mut config: Value =
                serde_json::from_str(include_str!("../../../fixtures/pass/config.json")).unwrap();
            config["controllerLease"] =
                serde_json::json!({"repository": LEASE_REPO, "ref": LEASE_REF});
            let mut config = Config::parse_sources(&config.to_string()).unwrap();
            config.state = Some(state.to_str().unwrap().into());
            config.store = Some(store.to_str().unwrap().into());
            let args = ["pass", "--apply", "--cache", cache.to_str().unwrap()];
            let args = Args::try_parse_from(args).unwrap().pass;
            let leased = Leased {
                replay: Replay::from_json(&recording).unwrap(),
                case,
                state,
                head: Default::default(),
                commits: Default::default(),
                taken: Default::default(),
            };
            // No board write, so that only the lease moves.
            let limits = Limits {
                dispatch: Some(0),
                writes: Some(0),
                status_changes: None,
            };
            let report = run_saved(
                (&args, &runtime),
                &config,
                (&dir.join("pass.json"), &[]),
                (&leased, &leased),
                (Mode::Local, limits),
                leased.replay.now,
            )
            .unwrap();
            assert!(!report.skipped, "{case:?}: {:#?}", report.lines);
            assert_eq!(
                files.each_ref().map(|file| file.exists()),
                written,
                "{case:?}"
            );
            let message = leased.message();
            assert!(message.starts_with(last), "{case:?}: {message}");
            // The recording lacks some of an applying pass's reads, which
            // fail on their own; only the lease's failures are asserted.
            let failed: Vec<_> = (report.failed_operations.iter())
                .filter(|l| l.starts_with("controller lease"))
                .collect();
            match failure {
                Some(failure) => assert!(
                    failed.len() == 1 && failed[0].starts_with(failure),
                    "{case:?}: {failed:#?}"
                ),
                None => assert!(failed.is_empty(), "{case:?}: {failed:#?}"),
            }
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn public_state_starts_from_the_saved_position_without_writing() {
        let follow = ["o/a", "o/b", "o/c"].map(str::to_owned);
        let dir =
            std::env::temp_dir().join(format!("agent-board-public-state-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        let name = path.to_str().unwrap();
        let legacy = State {
            share_cursor: Some("o/b#7".into()),
            holds_pending: vec!["o/private#1".into()],
            ..State::default()
        };
        let legacy = serde_json::to_vec(&legacy.to_json()).unwrap();
        std::fs::write(&path, &legacy).unwrap();
        // A legacy file is not decoded, and only the pass's save replaces it.
        let first = public_start(name, &follow);
        assert_eq!(first.share_cursor.as_deref(), Some("o/a"));
        assert_eq!(first.scan_cursor, None);
        assert_eq!(std::fs::read(&path).unwrap(), legacy);
        // A deferred pass leaves no state, so it writes nothing either.
        let mut report = Report::default();
        report.followed = true;
        save_public_state(name, first.public.unwrap(), &report).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), legacy);
        report.state = Some(State::default());
        save_public_state(name, first.public.unwrap(), &report).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), br#"{"turn":1}"#);
        let next = first.public.unwrap().next(true);
        let second = public_start(name, &follow);
        assert_eq!(second.share_cursor.as_deref(), Some("o/b"));
        assert_eq!(second.public, Some(next));
        let missing = dir.join("missing").join("state.json");
        assert_eq!(public_start(missing.to_str().unwrap(), &follow), first);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[derive(Parser)]
    struct Args {
        #[command(flatten)]
        next: Next,
    }

    #[test]
    fn next_flag_decoding() {
        let base = [
            "next",
            "--workflow",
            "pass.yml",
            "--branch",
            "main",
            "--apply-title",
            "pass (apply)",
            "--wait-minutes",
            "10",
        ];
        let decode = |extra: &[&str]| {
            Args::try_parse_from(base.iter().copied().chain(extra.iter().copied()))
        };
        let omitted = decode(&[]).unwrap().next;
        assert!(omitted.train_workflow.is_none());
        assert!(omitted.train_stale_minutes.is_none());
        assert!(omitted.train_input.is_empty());
        let both = decode(&[
            "--supervisor-workflow",
            "supervisor.yml",
            "--supervisor-stale-minutes",
            "30",
            "--supervisor-input",
            "session=false",
            "--train-workflow",
            "train.yml",
            "--train-stale-minutes",
            "15",
            "--train-input",
            "release=true",
            "--train-input",
            "prompt=",
        ])
        .unwrap()
        .next;
        assert_eq!(both.supervisor_stale_minutes, Some(30));
        assert_eq!(both.train_stale_minutes, Some(15));
        assert_eq!(
            both.train_input,
            [
                ("release".into(), "true".into()),
                ("prompt".into(), "".into())
            ]
        );
        for extra in [
            vec!["--train-workflow", "train.yml"],
            vec!["--train-stale-minutes", "15"],
            vec!["--train-input", "release=true"],
            vec![
                "--train-workflow",
                "train.yml",
                "--train-stale-minutes",
                "-1",
            ],
            vec![
                "--train-workflow",
                "train.yml",
                "--train-stale-minutes",
                "abc",
            ],
            vec![
                "--train-workflow",
                "train.yml",
                "--train-stale-minutes",
                "15",
                "--train-input",
                "release",
            ],
            vec![
                "--train-workflow",
                "train.yml",
                "--train-stale-minutes",
                "15",
                "--train-input",
                "=true",
            ],
        ] {
            assert!(decode(&extra).is_err(), "{extra:?}");
        }
    }

    #[test]
    fn optional_step_recording_yields_to_pass_outputs() {
        let dir =
            std::env::temp_dir().join(format!("agent-board-step-collision-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let config_path = dir.join("config.json");
        let store = dir.join("pass.db");
        let cache = board_forge::store::steps_path(&store);
        let mut config =
            Config::parse_sources(include_str!("../../../fixtures/pass/config.json")).unwrap();
        config.state = Some(dir.join("state.json").to_str().unwrap().into());
        config.store = Some(store.to_str().unwrap().into());
        check_steps_path(&store, &config_path, &config, &[], &[]).unwrap();
        check_cache_path(&cache, &config_path, &config, &[]).unwrap();
        for path in [
            cache,
            dir.join("PASS.DB-STEPS"),
            dir.join("pass.db-steps-journal"),
        ] {
            assert!(check_steps_path(&store, &config_path, &config, &[], &[&path]).is_err());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
