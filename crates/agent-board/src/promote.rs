//! Standalone promotion; preview by default, publication explicitly opted in.
use anyhow::{Context, Result, ensure};
use board_forge::{
    github::Transport,
    pass::{Config, PASS_SECONDS_LIMIT, Recorder, Replay, controller},
    poll::Rest,
    promote,
};
use std::{
    io::Write,
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(clap::Args)]
pub struct Promote {
    /// Publish at most one approved candidate; also requires promote.publish.
    #[arg(long, conflicts_with_all = ["record", "replay"], requires = "max_writes")]
    pub apply: bool,
    /// One-time repair of bare references in bot-owned midstream drafts, not publication. Preview by default; --apply --max-writes 1..10 edits bodies and logs each repair. Ambiguous sources hold.
    #[arg(long, conflicts_with = "repair_bodies")]
    pub repair_drafts: bool,
    /// Publication needs three writes (four with a rebase/sign-off branch). Reserve two more to mark ready and recover a raced write. With --repair-bodies, the most draft bodies edited.
    #[arg(long, requires = "apply")]
    pub max_writes: Option<usize>,
    /// One-time repair instead of promotion (agent-board#1002): normalize source bookkeeping in the bot's open drafts in verified midstream forks to one full-URL source line, dropping forge-internal reference lines, and log each before/after or why a draft is left for manual repair. Preview by default; --apply --max-writes N edits at most N fork draft bodies, never anything upstream, and does not need promote.publish.
    #[arg(long, conflicts_with_all = ["record", "replay"])]
    pub repair_bodies: bool,
    /// Trusted shared pass configuration. Promotion discovers midstream forks from origin=fork and bot-midstream metadata; legacy promote.forks remains readable for one release as checked parent/base hints. Without promote settings or any discovery scope, off with no token lookup. Reads use the pass's request/time bounds.
    #[arg(long, value_name = "FILE")]
    pub config: PathBuf,
    /// Save live read responses projected to the evidence fields used here for offline replay. No forge writes. Record public repositories only before publishing the file; comment bodies remain in it.
    #[arg(long, value_name = "FILE", conflicts_with = "replay")]
    pub record: Option<PathBuf>,
    /// Preview recorded reads at their recorded clock, without credentials.
    #[arg(long, value_name = "FILE")]
    pub replay: Option<PathBuf>,
}

/// The live client, its token taken from the environment only under --apply.
pub fn client(args: &Promote) -> Result<board_forge::github::Client> {
    let fallback = crate::credentials::Fallback::unless_applying(args.apply);
    Ok(crate::credentials::github(fallback)?
        .retry_within(Instant::now() + Duration::from_secs(PASS_SECONDS_LIMIT)))
}

/// With `controllerLease` set, every --apply holds the controller lease
/// while it writes, and writes nothing where another holder has it.
pub fn run<C: Rest + Transport>(
    args: &Promote,
    client: impl FnOnce() -> Result<C>,
    out: &mut impl Write,
) -> Result<()> {
    let read = |path: &PathBuf| {
        std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))
    };
    let config = Config::parse_sources(&read(&args.config)?)?;
    ensure!(
        config.forgejo_board().is_none(),
        "promote supports GitHub only"
    );
    if args.repair_bodies && !promote::enabled(&config) {
        writeln!(out, "promote: off")?;
        return Ok(());
    }
    let lease = config.controller_lease.as_ref().filter(|_| args.apply);
    if args.repair_bodies {
        let client = client()?;
        let (lines, failure) = controller::hold(&client, lease, |client| {
            let mut lines = Vec::new();
            let resolved = config.resolve(client, &mut lines)?;
            lines.extend(promote::repair(
                client,
                resolved.as_ref().unwrap_or(&config),
                args.max_writes.filter(|_| args.apply),
            )?);
            Ok(lines)
        })?
        .lines();
        for line in lines {
            writeln!(out, "{line}")?;
        }
        return failure.map_or(Ok(()), Err);
    }
    if args.apply && !args.repair_drafts && promote::enabled(&config) {
        ensure!(
            config.promote.as_ref().is_some_and(|p| p.publish),
            "promote.publish must be true for --apply"
        );
    }
    let replay = args
        .replay
        .as_ref()
        .map(|path| -> Result<Replay> { Replay::from_json(&serde_json::from_str(&read(path)?)?) })
        .transpose()?;
    let mut failure = None;
    let lines = if !promote::enabled(&config) {
        if let Some(path) = &args.record {
            let now = time::OffsetDateTime::now_utc();
            let empty = Replay {
                now,
                requests: vec![],
            };
            std::fs::write(path, Recorder::new(&empty).fixture(now)?)
                .with_context(|| format!("write {}", path.display()))?;
        }
        vec!["promote: off".to_owned()]
    } else if let Some(replay) = &replay {
        if args.repair_drafts {
            repair(replay, &config, 0)?
        } else {
            preview(replay, &config, replay.now)?
        }
    } else {
        let now = time::OffsetDateTime::now_utc();
        let client = client()?;
        if let Some(path) = &args.record {
            let recorder = Recorder::new(&client);
            let result = if args.repair_drafts {
                repair(&recorder, &config, 0)
            } else {
                preview(&recorder, &config, now)
            };
            std::fs::write(path, promote::recording(&recorder.fixture(now)?)?)
                .with_context(|| format!("write {}", path.display()))?;
            result?
        } else if args.repair_drafts {
            let max_writes = if args.apply {
                args.max_writes
                    .filter(|n| *n > 0)
                    .context("repair requires --max-writes 1..10")?
            } else {
                0
            };
            let leased =
                controller::hold(&client, lease, |client| repair(client, &config, max_writes))?;
            let lines;
            (lines, failure) = leased.lines();
            lines
        } else if args.apply {
            let max_writes = args.max_writes.context("--max-writes required")?;
            let leased = controller::hold(&client, lease, |client| {
                let mut lines = Vec::new();
                let resolved = config.resolve(client, &mut lines)?;
                lines.extend(promote::apply(
                    client,
                    resolved.as_ref().unwrap_or(&config),
                    now,
                    max_writes,
                )?);
                Ok(lines)
            })?;
            let lines;
            (lines, failure) = leased.lines();
            lines
        } else {
            preview(&client, &config, now)?
        }
    };
    for line in lines {
        writeln!(out, "{line}")?;
    }
    failure.map_or(Ok(()), Err)
}

fn repair<C: board_forge::poll::Rest + board_forge::github::Transport>(
    client: &C,
    config: &Config,
    max_writes: usize,
) -> Result<Vec<String>> {
    let mut lines = Vec::new();
    let resolved = config.resolve(client, &mut lines)?;
    lines.extend(promote::repair_drafts(
        client,
        resolved.as_ref().unwrap_or(config),
        max_writes,
    )?);
    Ok(lines)
}

fn preview<C: board_forge::poll::Rest + board_forge::github::Transport>(
    client: &C,
    config: &Config,
    now: time::OffsetDateTime,
) -> Result<Vec<String>> {
    let mut lines = Vec::new();
    let resolved = config.resolve(client, &mut lines)?;
    lines.extend(promote::preview(
        client,
        resolved.as_ref().unwrap_or(config),
        now,
    )?);
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lease_ref::Found;
    use board_forge::github::API_ROOT;
    use clap::Parser;
    use serde_json::{Value, json};
    use std::collections::BTreeMap;

    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        promote: Promote,
    }

    /// `promote --repair-bodies --apply` repairs the bot's draft with the
    /// controller lease off or free, and leaves it to the holder where
    /// another has it, as does publication's `--apply`, which reads nothing
    /// then. One that loses the lease after its repair still says what it
    /// repaired, and fails.
    #[test]
    fn apply_holds_the_controller_lease() {
        let dir = std::env::temp_dir().join(format!("agent-board-promote-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fork = "cgwalters-forge/composefs-rs";
        let draft = json!({"number": 34, "state": "open", "draft": true, "title": "Example",
            "body": "Work.\n\nFixes #31\nPart of cgwalters-forge/tracker#12",
            "user": {"login": "cgwalters-bot"}, "base": {"repo": {"full_name": fork}}});
        let reads = BTreeMap::from([
            (format!("{API_ROOT}user"), json!({"login": "cgwalters-bot"})),
            (
                format!("{API_ROOT}repos/{fork}"),
                json!({"full_name": fork, "fork": true, "topics": ["bot-midstream"],
                    "custom_properties": {"origin": "fork"},
                    "parent": {"full_name": "composefs/composefs-rs"}}),
            ),
            (format!("{API_ROOT}repos/{fork}/pulls?"), json!([draft])),
            (format!("{API_ROOT}repos/{fork}/pulls/34"), draft),
        ]);
        let repair: &[&str] = &["--repair-bodies", "--apply", "--max-writes", "1"];
        let publish: &[&str] = &["--apply", "--max-writes", "3"];
        let cases = Found::ALL.map(|found| (found, repair, reads.clone()));
        let cases = cases.into_iter().chain([
            (Found::Lost(1), repair, reads.clone()),
            (Found::Held, publish, BTreeMap::new()),
        ]);
        // The free repair's lines between the lease's.
        let mut repaired = Vec::new();
        for (found, mode, reads) in cases {
            let mut config: Value =
                serde_json::from_str(include_str!("../../../fixtures/promote/config.json"))
                    .unwrap();
            config["promote"]["publish"] = true.into();
            if !matches!(found, Found::Off) {
                config["controllerLease"] = crate::lease_ref::setting();
            }
            let path = dir.join("config.json");
            std::fs::write(&path, config.to_string()).unwrap();
            let args = [&["promote"], mode, &["--config", path.to_str().unwrap()]].concat();
            let cli = Cli::try_parse_from(args).unwrap();
            let forge = found.forge(reads);
            let mut out = Vec::new();
            let done = run(&cli.promote, || Ok(&forge), &mut out);
            let out = String::from_utf8(out).unwrap();
            let lines: Vec<_> = out.lines().skip(1).map(str::to_owned).collect();
            match found {
                Found::Free => repaired = lines[..lines.len() - 1].to_vec(),
                Found::Lost(_) => assert_eq!(lines, repaired, "{out}"),
                _ => {}
            }
            found.assert_done(&forge, &out, done, 1);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
