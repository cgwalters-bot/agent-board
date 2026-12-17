//! `agent-board watch`: print what the notifications listing would wake
//! for, or with `--config` what changed in the changes diff, read only
//! ([`board_forge::watch`]).
use crate::Watch;
use anyhow::{Context, Result};
use board_forge::changes::diff::Workflow;
use board_forge::github::{NotificationsReader, Transport};
use board_forge::poll::Rest;
use board_forge::watch::changes::{self, Event, ReadOnly, State};
use std::io::Write;
use std::time::Duration;
use time::OffsetDateTime;
use tokio::runtime::Runtime;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::oneshot;

/// Where `--config`'s watermarks are kept, beside `changes.json`, whose
/// watermarks a watch never moves.
pub const STATE_FILE: &str = "watch.json";

pub fn run(args: &Watch, json: bool, runtime: &Runtime) -> Result<()> {
    run_with_changes(args, runtime, |args, runtime| {
        run_changes(
            args,
            runtime,
            crate::pass::pass_client,
            OffsetDateTime::now_utc,
            |delay| {
                std::thread::sleep(delay);
                true
            },
            move |events| write_events(events, json, std::io::stdout().lock()),
        )
    })
}

fn run_with_changes(
    args: &Watch,
    runtime: &Runtime,
    watch_changes: impl FnOnce(&Watch, &Runtime) -> Result<()>,
) -> Result<()> {
    if args.config.is_some() {
        return watch_changes(args, runtime);
    }
    let reader = NotificationsReader::from_env()?;
    runtime.block_on(until_terminated(move || {
        board_forge::watch::run(
            &reader,
            OffsetDateTime::now_utc,
            |delay| {
                std::thread::sleep(delay);
                true
            },
            &mut std::io::stdout().lock(),
        )
    }))
}

/// Watch the changes diff of `--config` until SIGTERM, or with `--once`
/// until a read prints a line, saving the state after each read's lines.
fn run_changes<C: Rest + Transport>(
    args: &Watch,
    runtime: &Runtime,
    make_client: impl FnOnce() -> Result<C> + Send + 'static,
    now: impl Fn() -> OffsetDateTime + Send + 'static,
    wait: impl FnMut(Duration) -> bool + Send + 'static,
    mut output: impl FnMut(&[Event]) -> Result<()> + Send + 'static,
) -> Result<()> {
    let config = crate::changes::load_config(args.config.as_deref())?;
    let path = crate::changes::state_dir(args.state.as_deref())?.join(STATE_FILE);
    let mut state = match crate::changes::load_json(&path)? {
        Some(value) => State::from_json(&value).with_context(|| format!("{}", path.display()))?,
        None => State::default(),
    };
    let once = args.once;
    runtime.block_on(until_terminated(move || {
        let client = ReadOnly(make_client()?);
        let runs = (!config.dispatch_repo.is_empty()).then(|| Workflow {
            repository: config.dispatch_repo.clone(),
            file: config.dispatch_workflow.clone(),
        });
        let mut scope = crate::changes::scope(config, &client)?;
        scope.runs = runs;
        changes::run(
            &client,
            &scope,
            &mut state,
            once,
            now,
            wait,
            |events, state| {
                output(events)?;
                crate::changes::save_json(&path, &state.to_json()?)
            },
        )
    }))
}

fn write_events(events: &[Event], json: bool, mut out: impl Write) -> Result<()> {
    for event in events {
        if json {
            serde_json::to_writer(&mut out, event)?;
            writeln!(out)
        } else {
            writeln!(out, "{event}")
        }
        .context("write a line")?;
    }
    out.flush().context("write a line")
}

/// Listen before starting any I/O. A plain thread, not a runtime blocking
/// task, lets the CLI exit without joining a read or write that cannot finish.
async fn until_terminated(work: impl FnOnce() -> Result<()> + Send + 'static) -> Result<()> {
    let mut term = signal(SignalKind::terminate()).context("listen for SIGTERM")?;
    let (send, receive) = oneshot::channel();
    std::thread::Builder::new()
        .name("watch".into())
        .spawn(move || {
            let _ = send.send(work());
        })
        .context("start the notifications reader")?;
    tokio::select! {
        _ = term.recv() => Ok(()),
        result = receive => result.context("notifications reader stopped unexpectedly")?,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use board_forge::poll::RestResponse;
    use clap::Parser;
    use serde_json::{Value, json};
    use std::io::{BufRead, BufReader, Write};
    use std::os::{fd::OwnedFd, unix::net::UnixStream};
    use std::process::{Command, Stdio};
    use std::time::Instant;

    struct Recorded;

    impl Rest for Recorded {
        fn get(&self, url: &str, _: Option<(&str, &str)>) -> Result<RestResponse> {
            let body = if url.contains("/actions/workflows/") {
                json!({"workflow_runs": []})
            } else {
                assert!(url.contains("/repos/example/project/issues?"));
                json!([{"number": 1}])
            };
            Ok(RestResponse {
                status: 200,
                link: None,
                etag: None,
                last_modified: None,
                body,
            })
        }

        fn send(&self, _: &str, _: &str, _: &Value) -> Result<(u16, Value)> {
            unreachable!()
        }
    }

    impl Transport for Recorded {
        fn graphql(&self, _: &str, _: Value) -> Result<Value> {
            let review = |id, state, commit| {
                json!({
                    "__typename": "PullRequestReview", "submittedAt": "2026-12-17T16:01:00Z",
                    "url": format!("https://github.com/example/project/pull/1#pullrequestreview-{id}"),
                    "author": {"login": "reviewer"}, "state": state,
                    "commit": {"abbreviatedOid": commit}
                })
            };
            Ok(json!({"repository": {"i0": {
                "__typename": "PullRequest", "number": 1, "title": "Fix",
                "url": "https://github.com/example/project/pull/1", "state": "OPEN",
                "createdAt": "2026-12-17T15:50:00Z", "updatedAt": "2026-12-17T16:01:00Z",
                "merged": false, "isDraft": false, "author": {"login": "bot"},
                "commits": {"nodes": [{"commit": {
                    "abbreviatedOid": "1234567", "statusCheckRollup": {"state": "SUCCESS"}
                }}]},
                "timelineItems": {"pageInfo": {"hasNextPage": false}, "nodes": [
                    review(1, "CHANGES_REQUESTED", "abcdef0"),
                    review(2, "APPROVED", "1234567"),
                    review(3, "COMMENTED", "abcdef0")
                ]}
            }}}))
        }
    }

    #[test]
    fn watch_prints_versioned_json_and_classifies_reviews() {
        let dir = std::env::temp_dir().join(format!("watch-json-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let cli = crate::Cli::try_parse_from([
            "agent-board",
            "watch",
            "--config",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../fixtures/pass/config-v1.json"
            ),
            "--json",
            "--once",
            "--state",
            dir.to_str().unwrap(),
        ])
        .unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let output = dir.join("output.jsonl");
        let mut out = std::fs::File::create(&output).unwrap();
        let crate::Command::Watch(args) = cli.command else {
            unreachable!();
        };
        let json = args.json.is_some();
        run_with_changes(&args, &runtime, |args, runtime| {
            run_changes(
                args,
                runtime,
                || Ok(Recorded),
                || board_forge::changes::parse_time("2026-12-17T16:02:00Z").unwrap(),
                |_| false,
                move |events| write_events(events, json, &mut out),
            )
        })
        .unwrap();
        let lines: Vec<Value> = std::fs::read_to_string(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        std::fs::remove_dir_all(dir).unwrap();
        assert!(
            lines
                .iter()
                .all(|line| line["schema"] == "agent-board/watch-event/v1")
        );
        let kinds: Vec<_> = lines
            .iter()
            .map(|line| line["change"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["opened", "old_verdict", "verdict", "comment"]);
        assert_eq!(lines[1]["state"], "CHANGES_REQUESTED");
        assert_eq!(lines[2]["state"], "APPROVED");
        assert_eq!(lines[3]["state"], "COMMENTED");
    }

    #[test]
    fn sigterm_stops_watch_with_blocked_stdout() {
        const CHILD: &str = "AGENT_BOARD_TEST_BLOCKED_WATCH_CHILD";
        const READY: &str = "writing wakes\n";
        const TIMEOUT: Duration = Duration::from_secs(5);
        if std::env::var_os(CHILD).is_some() {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_io()
                .build()
                .unwrap();
            runtime
                .block_on(until_terminated(|| {
                    let mut out = std::io::stdout().lock();
                    out.write_all(READY.as_bytes())?;
                    out.flush()?;
                    // The parent keeps the reader open but won't drain this.
                    out.write_all(&vec![b'x'; 4 * 1024 * 1024])?;
                    anyhow::bail!("expected output to block")
                }))
                .unwrap();
            // The CLI returns from main. Don't let the test harness print
            // another line to the same blocked stdout after the test.
            std::process::exit(0);
        }

        let (reader, writer) = UnixStream::pair().unwrap();
        reader.set_read_timeout(Some(TIMEOUT)).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "watch::tests::sigterm_stops_watch_with_blocked_stdout",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .stdout(Stdio::from(OwnedFd::from(writer)))
            .spawn()
            .unwrap();
        let mut reader = BufReader::new(reader);
        let ready = loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break false,
                Ok(_) if line == READY => break true,
                _ => {}
            }
        };
        let signaled = ready
            && Command::new("kill")
                .args(["-TERM", &child.id().to_string()])
                .status()
                .is_ok_and(|status| status.success());
        if signaled {
            let deadline = Instant::now() + TIMEOUT;
            while Instant::now() < deadline {
                if let Some(status) = child.try_wait().unwrap() {
                    assert!(status.success(), "watch exited with {status}");
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        let _ = child.kill();
        child.wait().unwrap();
        panic!("watch did not exit after SIGTERM (output ready: {ready}, signal sent: {signaled})");
    }
}
