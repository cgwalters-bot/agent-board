//! Read the bot's GitHub notifications without changing their read state.
use crate::{Cli, config::CallerRead, credentials::Fallback};
use anyhow::{Context, Result, ensure};
use board_forge::inbox::{self, Inbox, Logins, State};
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;
use time::OffsetDateTime;

const STATE_FILE: &str = "inbox.json";

#[derive(clap::Args)]
pub struct Args {
    /// Read the operator and bot from this pass configuration. Defaults to AGENT_BOARD_CALLER's configuration, or .github/pass.json when unset.
    #[arg(long, value_name = "FILE")]
    config: Option<PathBuf>,
    /// Save inbox progress in this file, separate from watch [default: inbox.json in the agent-board cache directory].
    #[arg(long, value_name = "FILE")]
    state: Option<PathBuf>,
    /// Exit after the first inbox read that prints activity.
    #[arg(long)]
    once: bool,
}

pub fn run(args: &Args, cli: &Cli) -> Result<()> {
    ensure!(
        cli.repo.is_none()
            && cli.policy.is_none()
            && cli.snapshot.is_none()
            && cli.jq.is_none()
            && cli.owner.is_none()
            && cli.project.is_none()
            && cli.board_config.is_none()
            && cli.hostname == board_forge::github::DEFAULT_HOST,
        "inbox reads the bot's account-wide GitHub inbox and does not take board or filter options"
    );
    ensure!(
        matches!(cli.json.as_deref(), None | Some("*")),
        "inbox takes a bare --json for a JSON object per line"
    );
    run_with(
        args,
        cli.json.is_some(),
        crate::config::caller,
        || {
            crate::credentials::github(Fallback::EnvOnly)
                .context("set GH_TOKEN or GITHUB_TOKEN to the bot's classic PAT")
        },
        OffsetDateTime::now_utc,
        |delay| {
            std::thread::sleep(delay);
            true
        },
        std::io::stdout().lock(),
    )
}

fn run_with<C: CallerRead + Inbox>(
    args: &Args,
    json: bool,
    caller: impl FnOnce() -> Result<Option<String>>,
    make_client: impl FnOnce() -> Result<C>,
    now: impl Fn() -> OffsetDateTime,
    wait: impl FnMut(Duration) -> bool,
    mut out: impl Write,
) -> Result<()> {
    let path = match &args.state {
        Some(path) => path.clone(),
        None => crate::changes::state_dir(None)?.join(STATE_FILE),
    };
    let state = match crate::changes::load_json(&path)? {
        Some(value) => State::from_json(value).with_context(|| format!("{}", path.display()))?,
        None => State::default(),
    };
    let config = crate::changes::load_live_config(args.config.as_deref(), caller)?;
    let client = make_client()?;
    let config = config.read(&client)?;
    ensure!(
        !config.operator.is_empty() && !config.bot.is_empty(),
        "inbox needs both operator and bot logins in the pass configuration"
    );
    let logins = Logins {
        operator: config.operator,
        bot: config.bot,
    };
    inbox::run(
        &client,
        &logins,
        state,
        args.once,
        now,
        wait,
        |events, state| {
            if !events.is_empty() {
                for event in events {
                    if json {
                        serde_json::to_writer(&mut out, event).context("write an inbox event")?;
                        writeln!(out).context("write an inbox event")?;
                    } else {
                        writeln!(out, "{event}").context("write an inbox event")?;
                    }
                }
                out.flush().context("flush inbox events")?;
            }
            if let Some(state) = state {
                crate::changes::save_json(&path, &serde_json::to_value(state)?)?;
            }
            Ok(())
        },
    )
}

#[cfg(test)]
mod tests;
