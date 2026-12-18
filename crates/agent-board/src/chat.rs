//! The line-based front end for a hosted agentic-job session.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use board_forge::chat::{Config, Run, State, reachable};
use board_forge::github::{Client, DEFAULT_HOST};
use board_forge::poll::Rest;
use clap::Args;
use tokio::runtime::Runtime;

#[cfg(not(test))]
const POLL_INTERVAL: Duration = Duration::from_secs(5);
#[cfg(test)]
const POLL_INTERVAL: Duration = Duration::from_millis(20);

const PUBLIC_NOTICE: &str =
    "This conversation is public: type nothing in it that may not be published.";

#[derive(Debug, Args)]
pub struct Chat {
    /// Trusted JSON chat settings (docs/operator.md).
    #[arg(long, value_name = "FILE")]
    config: PathBuf,
    /// Override the session workflow filename.
    #[arg(long)]
    workflow: Option<String>,
    /// Override the inference pool.
    #[arg(long)]
    pool: Option<String>,
    /// Override the idle timeout (1–60 minutes).
    #[arg(long)]
    idle_minutes: Option<u8>,
    /// Override the publication issue number in the caller repository.
    #[arg(long = "session-issue")]
    issue: Option<u64>,
    /// Seconds to wait for the address after dispatch (1–1200).
    #[arg(long, default_value_t = 1200, value_parser = clap::value_parser!(u64).range(1..=1200))]
    wait_seconds: u64,
    /// Start the workflow and attach; by default only preview it.
    #[arg(long)]
    apply: bool,
}

pub fn run(args: &Chat, cli: &crate::Cli, runtime: &Runtime) -> Result<()> {
    ensure!(
        cli.hostname == DEFAULT_HOST,
        "chat only supports github.com"
    );
    ensure!(
        cli.json.is_none() && cli.snapshot.is_none(),
        "chat does not support --json or --snapshot"
    );
    ensure!(
        cli.repo.is_none(),
        "chat takes its repository from --config, not -R"
    );
    run_with(
        args,
        runtime,
        Client::from_env,
        || Client::from_var("DISPATCH_TOKEN"),
        connect_command(),
        reachable,
        &mut io::stdout().lock(),
        &mut io::stderr(),
    )
}

#[allow(clippy::too_many_arguments)]
fn run_with<T: Rest + Send + Sync + 'static>(
    args: &Chat,
    runtime: &Runtime,
    transport: impl FnOnce() -> Result<T>,
    dispatcher: impl FnOnce() -> Option<T>,
    connect: Option<Command>,
    probe: impl Fn(&str, Instant) -> bool + Send + 'static,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Result<()> {
    let mut config: Config = serde_json::from_value(crate::supervise::read(&args.config)?)
        .with_context(|| format!("invalid chat settings in {}", args.config.display()))?;
    if let Some(workflow) = &args.workflow {
        config.workflow.clone_from(workflow);
    }
    if let Some(pool) = &args.pool {
        config.pool.clone_from(pool);
    }
    if let Some(idle) = args.idle_minutes {
        config.idle_minutes = idle;
    }
    if let Some(issue) = args.issue {
        config.issue = issue;
    }
    if !args.apply {
        config.validate()?;
        writeln!(
            out,
            "Would start {} on {} at {} (pool {}, idle timeout {} min) and watch {}",
            config.workflow,
            config.repository,
            config.git_ref,
            config.pool,
            config.idle_minutes,
            config.issue_url()
        )?;
        return Ok(());
    }

    writeln!(err, "{PUBLIC_NOTICE}")?;
    err.flush()?;
    let client = Arc::new(transport()?);
    let run = config.start(dispatcher().as_ref().unwrap_or(&client))?;
    writeln!(out, "run={}", run.url())?;
    out.flush()?;
    let wait = Duration::from_secs(args.wait_seconds);
    let address = runtime.block_on(wait_for(
        config.clone(),
        run.clone(),
        Arc::clone(&client),
        wait,
        connect.is_some().then_some(probe),
    ));
    let address = match address {
        Ok(Some(address)) => address,
        Ok(None) => {
            eprintln!("Stopped waiting; the run was not cancelled.");
            later(&config, &run);
            return Ok(());
        }
        Err(error) => {
            later(&config, &run);
            return Err(error);
        }
    };
    writeln!(out, "address={address}")?;
    writeln!(out, "Idle timeout: {} min", config.idle_minutes)?;
    out.flush()?;
    writeln!(err, "{PUBLIC_NOTICE}")?;
    err.flush()?;
    attach(
        connect,
        &address,
        || {
            let state = config.state(client.as_ref(), &run)?;
            if state == State::Running {
                config.tailnet_state(client.as_ref(), &run)
            } else {
                Ok(state)
            }
        },
        out,
    )
}

fn later(config: &Config, run: &Run) {
    eprintln!(
        "To attach later, find the comment by {} on {} linking this run, verify its address is in {}, and run `agentic-job session connect ADDRESS`. To cancel, use Cancel workflow on {}.",
        config.publisher,
        config.issue_url(),
        config.tailnet_domain,
        run.url()
    );
}

async fn wait_for<T: Rest + Send + Sync + 'static>(
    config: Config,
    run: Run,
    client: Arc<T>,
    wait: Duration,
    probe: Option<impl Fn(&str, Instant) -> bool + Send + 'static>,
) -> Result<Option<String>> {
    #[cfg(unix)]
    let mut interrupt = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())
        .context("listen for Ctrl-C")?;
    eprintln!(
        "Waiting up to {}s for the session address on {}…",
        wait.as_secs(),
        config.issue_url()
    );
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let checking_reachability = Arc::new(AtomicBool::new(false));
    let has_address = Arc::clone(&checking_reachability);
    // The REST client is blocking. The wait and Ctrl-C must not have to sit
    // through an in-flight GitHub request; the worker makes no writes.
    let deadline = Instant::now() + wait;
    std::thread::Builder::new().name("chat-poll".into()).spawn(move || {
        let poll = || -> Result<String> {
            while !sender.is_closed() && Instant::now() < deadline {
                match config.state(client.as_ref(), &run)? {
                    State::Closed => bail!("the session already closed; check the run for details or start a new chat"),
                        State::Running => {
                            if let Some(address) = config.address(client.as_ref(), &run)? {
                                if let Some(probe) = &probe {
                                    match config.tailnet_state(client.as_ref(), &run)? {
                                        State::Closed => bail!("the session already closed; check the run or start a new chat"),
                                        State::Pending => {}
                                        State::Running => {
                                            if !has_address.swap(true, Ordering::Relaxed) {
                                                eprintln!("Found the session address; waiting for the listener to be reachable…");
                                            }
                                            if probe(&address, deadline) {
                                                return Ok(address);
                                            }
                                        }
                                    }
                                } else {
                                    return Ok(address);
                                }
                        }
                    }
                    State::Pending => {}
                }
                std::thread::sleep(POLL_INTERVAL.min(deadline.saturating_duration_since(Instant::now())));
            }
                bail!("{}", wait_timeout(&has_address))
        };
        let result = poll();
        let _ = sender.send(result);
    }).context("start session polling")?;
    let receive = async {
        tokio::time::timeout_at(deadline.into(), receiver)
            .await
            .with_context(|| wait_timeout(&checking_reachability))?
            .context("session polling stopped")?
            .map(Some)
    };
    #[cfg(unix)]
    return tokio::select! {
        biased;
        _ = interrupt.recv() => Ok(None),
        result = receive => result,
    };
    #[cfg(not(unix))]
    receive.await
}

fn wait_timeout(has_address: &AtomicBool) -> &'static str {
    if has_address.load(Ordering::Relaxed) {
        "timed out waiting for the session to become reachable; check the agent job and your tailnet connection"
    } else {
        "timed out waiting for a verified session address; check the run before starting another chat"
    }
}

fn connect_command() -> Option<Command> {
    // agentic-job's terminal client is Unix-only.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path)
            .map(|dir| dir.join("agentic-job"))
            .find(|path| {
                path.metadata()
                    .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
            })
            .map(|path| {
                Command::new(if path.is_absolute() {
                    path
                } else {
                    PathBuf::from(".").join(path)
                })
            })
    }
    #[cfg(not(unix))]
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Refusal {
    NoLogin,
    Denied,
    NotReady,
    Closed,
    Unreachable,
    Timeout,
}

impl Refusal {
    // `connect` currently has no machine-readable failure reason. Use its
    // handshake, TCP and timeout diagnostics, not a second WebSocket client.
    fn from_line(line: &str) -> Option<Self> {
        if let Some(handshake) = line
            .split_once("the handshake was answered with HTTP ")
            .map(|(_, status)| status)
        {
            return match handshake.split_whitespace().next() {
                Some("403") if handshake.contains(": no tailnet login") => Some(Self::NoLogin),
                Some("403" | "401") => Some(Self::Denied),
                Some("502" | "503") => Some(Self::NotReady),
                Some("504") => Some(Self::Timeout),
                _ => None,
            };
        }
        if line.contains("the session ended") {
            Some(Self::Closed)
        } else if line.contains("timed out") || line.contains("no traffic from the bridge") {
            Some(Self::Timeout)
        } else if line.contains("Connection refused") {
            Some(Self::NotReady)
        } else if line.contains("connecting to ")
            && (line.contains("os error") || line.contains("lookup address"))
        {
            Some(Self::Unreachable)
        } else {
            None
        }
    }

    fn advice(self) -> &'static str {
        match self {
            Self::NoLogin => {
                "no tailnet login: connect from a device signed in as a user, or grant the capability. Login alone needs an allowed browser; the terminal client needs the capability."
            }
            Self::Denied => {
                "the session refused access; use an allowed browser or grant this device the session capability for terminal access"
            }
            Self::NotReady => {
                "the session isn't up yet or is no longer listening; check the agent job's summary and retry once it says the session is served"
            }
            Self::Closed => "the session already closed; check the run or start a new chat",
            Self::Unreachable => {
                "the session address can't be reached; check that this device is connected to the tailnet and can resolve the address, then retry"
            }
            Self::Timeout => {
                "connecting to the session timed out; check the run and your tailnet connection, then retry"
            }
        }
    }
}

fn attach(
    command: Option<Command>,
    address: &str,
    state: impl FnOnce() -> Result<State>,
    out: &mut impl Write,
) -> Result<()> {
    let Some(mut command) = command else {
        writeln!(out, "agentic-job session connect {address}")?;
        return Ok(());
    };
    // The client needs tailnet identity, not a GitHub credential.
    let child = command
        .args(["session", "connect", address])
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .env_remove("DISPATCH_TOKEN")
        .stderr(Stdio::piped())
        .spawn();
    let mut child =
        match child {
            Ok(child) => child,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                writeln!(out, "agentic-job session connect {address}")?;
                return Ok(());
            }
            Err(error) => return Err(error).context(
                "start agentic-job session connect; check that agentic-job on PATH is executable",
            ),
        };
    let mut stderr = BufReader::new(
        child
            .stderr
            .take()
            .context("open session client diagnostics")?,
    );
    let mut refusal = None;
    let mut bytes = Vec::new();
    let mut line_start = true;
    loop {
        bytes.clear();
        if stderr.by_ref().take(8192).read_until(b'\n', &mut bytes)? == 0 {
            break;
        }
        let line = String::from_utf8_lossy(&bytes);
        if line_start {
            refusal = Refusal::from_line(&line).or(refusal);
        }
        line_start = bytes.ends_with(b"\n");
        // The peer may supply detail in a handshake failure. Don't
        // replay terminal escapes from it.
        let printable: String = line
            .chars()
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
            .collect();
        eprint!("{printable}");
    }
    let status = child
        .wait()
        .context("wait for agentic-job session connect")?;
    if status.success() {
        return Ok(());
    }
    if matches!(
        refusal,
        None | Some(Refusal::NotReady | Refusal::Unreachable | Refusal::Timeout)
    ) && state().is_ok_and(|state| state == State::Closed)
    {
        refusal = Some(Refusal::Closed);
    }
    if refusal == Some(Refusal::Closed) {
        bail!("{}", Refusal::Closed.advice());
    }
    let advice = refusal
        .map(Refusal::advice)
        .unwrap_or("check the client output and workflow run before retrying");
    bail!(
        "session attach failed ({status}): {advice}\nTo retry: agentic-job session connect {address}"
    )
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use board_forge::poll::RestResponse;
    use clap::Parser;
    use serde_json::{Value, json};
    use std::sync::atomic::{AtomicUsize, Ordering};

    const RUN: &str = "https://github.com/example-org/automation/actions/runs/123";
    const ADDRESS: &str = "wss://agentic-job-123-1-agent.example.ts.net/";
    const PUBLISHER: &str = "github-actions[bot]";
    const API: &str = "https://api.github.com/repos/example-org/automation/";
    const SETTINGS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/chat.json");

    #[derive(Clone)]
    struct Forge {
        comment: Option<Value>,
        dispatched: Arc<AtomicUsize>,
        reads: Arc<AtomicUsize>,
        jobs: Arc<AtomicUsize>,
        unnamed: bool,
        notices: PathBuf,
    }

    impl Rest for Forge {
        fn send(&self, method: &str, url: &str, body: &Value) -> Result<(u16, Value)> {
            let stderr = std::fs::read_to_string(&self.notices)?;
            assert_eq!(
                stderr.lines().filter(|line| *line == PUBLIC_NOTICE).count(),
                1,
                "expected the first warning before dispatch"
            );
            assert_eq!(method, "POST");
            assert_eq!(
                url,
                format!("{API}actions/workflows/supervisor.yml/dispatches")
            );
            assert_eq!(
                *body,
                json!({"ref": "main", "return_run_details": true,
                "inputs": {"session": "true", "pool": "other", "idle-minutes": "7"}})
            );
            assert_eq!(self.dispatched.fetch_add(1, Ordering::Relaxed), 0);
            Ok(if self.unnamed {
                (204, Value::Null)
            } else {
                (200, json!({"workflow_run_id": 123}))
            })
        }

        fn get(&self, url: &str, _: Option<(&str, &str)>) -> Result<RestResponse> {
            assert_eq!(self.dispatched.load(Ordering::Relaxed), 1);
            self.reads.fetch_add(1, Ordering::Relaxed);
            let body = match url.strip_prefix(API).unwrap() {
                "actions/runs/123" => {
                    json!({"id": 123, "event": "workflow_dispatch", "status": "in_progress", "run_attempt": 1})
                }
                "actions/runs/123/attempts/1/jobs?per_page=100" => {
                    let joined = self.jobs.fetch_add(1, Ordering::Relaxed) > 0;
                    json!({"total_count": 1, "jobs": [{"status": "in_progress", "steps": [{
                        "name": "Join the tailnet", "status": if joined { "completed" } else { "in_progress" }, "conclusion": if joined { "success" } else { "" }
                    }]}]})
                }
                "issues/51" => json!({"comments": 101}),
                "issues/51/comments?per_page=100&page=2" => json!([{"body": "other comment"}]),
                "issues/51/comments?per_page=100&page=1" => {
                    json!(self.comment.iter().collect::<Vec<_>>())
                }
                unexpected => panic!("unexpected read: {unexpected}"),
            };
            Ok(RestResponse {
                status: 200,
                body,
                link: None,
                etag: None,
                last_modified: None,
            })
        }
    }

    fn comment(author: &str, run: &str, address: &str) -> Value {
        json!({"user": {"login": author}, "body": format!("⏳ [supervisor]({run}) is running. Session: after the task's turn the operator attaches at `{address}`, once the agent job's summary shows it served. **This chat is public:** write nothing in it that may not be published.")})
    }

    #[test]
    fn chat_entry_point() {
        let dir =
            std::env::temp_dir().join(format!("agent-board-chat-notices-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let notice_log = dir.join("stderr");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let good = || Some(comment(PUBLISHER, RUN, ADDRESS));
        let cases = [
            ("preview", None, None, None),
            ("started and attached", good(), Some(""), None),
            ("no installed client", good(), None, None),
            (
                "unnamed dispatch",
                good(),
                None,
                Some("did not name the dispatched run"),
            ),
            (
                "no comment",
                None,
                None,
                Some("timed out waiting for a verified session address"),
            ),
            (
                "wrong author",
                Some(comment("some-user", RUN, ADDRESS)),
                None,
                Some("timed out waiting"),
            ),
            (
                "wrong run",
                Some(comment(PUBLISHER, &format!("{RUN}4"), ADDRESS)),
                None,
                Some("timed out waiting"),
            ),
            (
                "wrong attempt",
                Some(comment(PUBLISHER, RUN, &ADDRESS.replace("123-1", "123-2"))),
                None,
                Some("timed out waiting"),
            ),
            (
                "outside domain",
                Some(comment(
                    PUBLISHER,
                    RUN,
                    &ADDRESS.replace(".ts.net", ".ts.net.invalid"),
                )),
                None,
                Some("timed out waiting"),
            ),
            (
                "no login",
                good(),
                Some(
                    "Error: the handshake was answered with HTTP 403 Forbidden: no tailnet login or app capability: not through tailscale serve",
                ),
                Some(
                    "no tailnet login: connect from a device signed in as a user, or grant the capability",
                ),
            ),
            (
                "not allowed",
                good(),
                Some("Error: the handshake was answered with HTTP 403 Forbidden: no Origin"),
                Some("the session refused access"),
            ),
            (
                "not yet serving",
                good(),
                Some("Error: the handshake was answered with HTTP 502 Bad Gateway: Bad Gateway"),
                Some("the session isn't up yet"),
            ),
            (
                "closed",
                good(),
                Some("session: the session ended"),
                Some("the session already closed"),
            ),
            (
                "unreachable",
                good(),
                Some(
                    "Error: connecting to agentic-job-123-1-agent.example.ts.net:443: failed to lookup address information",
                ),
                Some("the session address can't be reached"),
            ),
            (
                "timeout",
                good(),
                Some("Error: connecting to the session timed out: deadline has elapsed"),
                Some("connecting to the session timed out"),
            ),
        ];
        for (name, publication, diagnostic, expected) in cases {
            let has_publication = publication.as_ref() == good().as_ref();
            let mut err = std::fs::File::create(&notice_log).unwrap();
            let forge = Forge {
                comment: publication,
                dispatched: Arc::default(),
                reads: Arc::default(),
                jobs: Arc::default(),
                unnamed: name == "unnamed dispatch",
                notices: notice_log.clone(),
            };
            let mut argv = vec![
                "agent-board",
                "chat",
                "--config",
                SETTINGS,
                "--pool",
                "other",
                "--idle-minutes",
                "7",
                "--session-issue",
                "51",
                "--wait-seconds",
                "1",
            ];
            if name != "preview" {
                argv.push("--apply");
            }
            let cli = crate::Cli::try_parse_from(argv).unwrap();
            let crate::Command::Chat(args) = cli.command else {
                panic!("expected chat")
            };
            let connect = diagnostic.map(|diagnostic| {
                let mut connect = Command::new("/bin/sh");
                connect
                    .args([
                        "-c",
                        r#"
                    [ "$(grep -Fxc -- "$NOTICE" "$NOTICE_LOG")" = 2 ] || exit 76
                    [ "$*" = "$EXPECTED_ARGS" ] || exit 77
                    if [ -n "$DIAGNOSTIC" ]; then printf '%s\n' "$DIAGNOSTIC" >&2; exit 1; fi
                "#,
                        "agentic-job",
                    ])
                    .env("NOTICE", PUBLIC_NOTICE)
                    .env("NOTICE_LOG", &notice_log)
                    .env("EXPECTED_ARGS", format!("session connect {ADDRESS}"))
                    .env("DIAGNOSTIC", diagnostic);
                connect
            });
            let mut out = Vec::new();
            let jobs = Arc::clone(&forge.jobs);
            let result = run_with(
                &args,
                &runtime,
                || Ok(forge.clone()),
                || None,
                connect,
                move |address, _| {
                    assert_eq!(address, ADDRESS);
                    let job_reads = jobs.load(Ordering::Relaxed);
                    assert!(job_reads >= 2, "probed before tailnet join");
                    job_reads >= 3
                },
                &mut out,
                &mut err,
            );
            match expected {
                Some(expected) => {
                    let err = format!("{:#}", result.unwrap_err());
                    assert!(err.contains(expected), "{name}: {err}");
                }
                None => result.unwrap_or_else(|e| panic!("{name}: {e:#}")),
            }
            let out = String::from_utf8(out).unwrap();
            let notice_count = if name == "preview" {
                0
            } else if has_publication && !forge.unnamed {
                2
            } else {
                1
            };
            assert_eq!(
                std::fs::read_to_string(&notice_log)
                    .unwrap()
                    .lines()
                    .filter(|line| *line == PUBLIC_NOTICE)
                    .count(),
                notice_count,
                "{name}"
            );
            assert!(!out.contains(PUBLIC_NOTICE), "{name}: {out}");
            if name == "preview" {
                assert!(out.contains("pool other, idle timeout 7 min"), "{out}");
                assert_eq!(forge.dispatched.load(Ordering::Relaxed), 0);
                assert_eq!(forge.reads.load(Ordering::Relaxed), 0);
            } else if forge.unnamed {
                assert!(out.is_empty());
                assert_eq!(forge.reads.load(Ordering::Relaxed), 0);
            } else {
                assert!(out.starts_with(&format!("run={RUN}\n")), "{name}: {out}");
                assert_eq!(
                    out.contains(&format!("address={ADDRESS}\n")),
                    has_publication,
                    "{name}: {out}"
                );
                assert_eq!(
                    out.contains("Idle timeout: 7 min"),
                    has_publication,
                    "{name}: {out}"
                );
                assert_eq!(
                    out.contains("agentic-job session connect"),
                    name == "no installed client",
                    "{name}: {out}"
                );
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
