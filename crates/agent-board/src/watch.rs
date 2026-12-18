//! `agent-board watch`: print what the notifications listing would wake
//! for, or with `--config` or the caller repository's configuration what
//! changed in the changes diff, read only
//! ([`board_forge::watch`]).
use crate::Watch;
use crate::config::CallerRead;
use anyhow::{Context, Result, ensure};
use board_forge::changes::diff::Workflow;
use board_forge::github::{NotificationsReader, Transport};
use board_forge::poll::Rest;
use board_forge::watch::changes::{self, Event, ReadOnly, STATE_PART, State, Status};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io::Write;
use std::time::Duration;
use time::OffsetDateTime;
use tokio::runtime::Runtime;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::oneshot;

/// Where `--config`'s watermarks are kept, beside `changes.json`, whose
/// watermarks a watch never moves.
pub const STATE_FILE: &str = "watch.json";

pub fn run(args: &Watch, caller: Option<String>, json: bool, runtime: &Runtime) -> Result<()> {
    run_with_changes(args, caller, runtime, |args, caller, runtime| {
        run_changes(
            args,
            caller,
            runtime,
            crate::pass::pass_client,
            OffsetDateTime::now_utc,
            |delay| {
                std::thread::sleep(delay);
                true
            },
            move |status, events| write_lines(status, events, json, std::io::stdout().lock()),
        )
    })
}

fn run_with_changes(
    args: &Watch,
    caller: Option<String>,
    runtime: &Runtime,
    watch_changes: impl FnOnce(&Watch, Option<String>, &Runtime) -> Result<()>,
) -> Result<()> {
    if args.config.is_some() || caller.is_some() {
        return watch_changes(args, caller, runtime);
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

/// Watch the changes diff of the configuration until SIGTERM, or with `--once`
/// until a read prints activity, saving the state after each read's lines.
fn run_changes<C: CallerRead + Rest + Transport>(
    args: &Watch,
    caller: Option<String>,
    runtime: &Runtime,
    make_client: impl FnOnce() -> Result<C> + Send + 'static,
    now: impl Fn() -> OffsetDateTime + Send + 'static,
    wait: impl FnMut(Duration) -> bool + Send + 'static,
    mut output: impl FnMut(&[Status], &[Event]) -> Result<()> + Send + 'static,
) -> Result<()> {
    let status = args.status;
    let config = report_failure(status, "config", &mut output, || {
        crate::changes::load_live_config(args.config.as_deref(), || Ok(caller))
    })?;
    let requested = args.repositories.clone();
    let selected: BTreeSet<_> = requested.iter().map(|r| r.to_ascii_lowercase()).collect();
    let (path, mut state) = report_failure(status, STATE_PART, &mut output, || {
        let dir = crate::changes::state_dir(args.state.as_deref())?;
        let path = if selected.is_empty() {
            dir.join(STATE_FILE)
        } else {
            // A selection must not acknowledge any other selection's events.
            // Hash the set for a fixed-length name independent of order and case.
            let key = Sha256::digest(serde_json::to_vec(&selected)?);
            dir.join(format!("watch-{key:x}.json"))
        };
        let state = match crate::changes::load_json(&path)? {
            Some(value) => {
                State::from_json(&value).with_context(|| format!("{}", path.display()))?
            }
            None => State::default(),
        };
        Ok((path, state))
    })?;
    let once = args.once;
    runtime.block_on(until_terminated(move || {
        let client = ReadOnly(report_failure(status, "client", &mut output, make_client)?);
        let config = config.read(&client.0)?;
        let runs = (!config.dispatch_repo.is_empty()).then(|| Workflow {
            repository: config.dispatch_repo.clone(),
            file: config.dispatch_workflow.clone(),
        });
        let run_targets = (!selected.is_empty()).then_some(&selected);
        let scope = report_failure(status, "scope", &mut output, || {
            let mut scope = crate::changes::scope(config, &client)?;
            scope.runs = runs;
            if let Some(selected) = run_targets {
                for repo in &requested {
                    ensure!(
                        scope
                            .repositories
                            .iter()
                            .any(|r| r.name.eq_ignore_ascii_case(repo)),
                        "watch: repository {repo:?} is not followed by the configuration"
                    );
                }
                scope
                    .repositories
                    .retain(|r| selected.contains(&r.name.to_ascii_lowercase()));
            }
            Ok(scope)
        })?;
        changes::run(
            &client,
            &scope,
            &mut state,
            changes::Options {
                once,
                status,
                run_targets,
            },
            now,
            wait,
            |lines, events, state| {
                output(lines, events)?;
                if let Some(state) = state {
                    report_failure(status, STATE_PART, &mut output, || {
                        crate::changes::save_json(&path, &state.to_json()?)
                    })?;
                }
                Ok(())
            },
        )
    }))
}

/// Report a terminal failure without replacing the error the CLI diagnoses.
fn report_failure<T>(
    status: bool,
    part: &str,
    output: &mut impl FnMut(&[Status], &[Event]) -> Result<()>,
    work: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let result = work();
    if status
        && result.is_err()
        && let Err(error) = output(&[Status::error(part)], &[])
    {
        eprintln!("watch: {error:#}");
    }
    result
}

fn write_lines(status: &[Status], events: &[Event], json: bool, mut out: impl Write) -> Result<()> {
    fn write_line(
        out: &mut impl Write,
        line: &(impl serde::Serialize + std::fmt::Display),
        json: bool,
    ) -> Result<()> {
        if json {
            serde_json::to_writer(&mut *out, line)?;
            writeln!(out)
        } else {
            writeln!(out, "{line}")
        }
        .context("write a line")
    }
    for line in status {
        write_line(&mut out, line, json)?;
    }
    for event in events {
        write_line(&mut out, event, json)?;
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
    use crate::config::test_recording::{CALLER, with_caller};
    use board_forge::pass::Replay;
    use board_forge::poll::RestResponse;
    use clap::Parser;
    use serde_json::{Value, json};
    use std::io::{BufRead, BufReader, Write};
    use std::os::{fd::OwnedFd, unix::net::UnixStream};
    use std::process::{Command, Stdio};
    use std::time::Instant;

    struct Recorded(u64);

    impl CallerRead for Recorded {
        fn get_no_redirect(&self, url: &str) -> Result<RestResponse> {
            Replay {
                now: OffsetDateTime::UNIX_EPOCH,
                requests: with_caller(
                    CALLER,
                    include_str!("../../../fixtures/pass/config-v1.json"),
                ),
            }
            .get_no_redirect(url)
        }
    }

    impl Rest for Recorded {
        fn get(&self, url: &str, _: Option<(&str, &str)>) -> Result<RestResponse> {
            let body = if url.contains("/actions/workflows/") {
                assert!(url.contains("/repos/example/control/"));
                let runs: Vec<_> = [
                    "implement Example/Project#1 (claude)",
                    "[acp-experiment] fix example/other#1",
                    "manual run mentioning example/project#1",
                ]
                .into_iter()
                .zip(1..)
                .map(|(title, n)| {
                    let id = self.0 * 3 + n;
                    json!({"id": id, "run_attempt": 1, "display_title": title,
                        "conclusion": "success", "updated_at": self.updated_at(),
                        "html_url": format!("https://github.com/example/control/actions/runs/{id}")})
                })
                .collect();
                json!({"workflow_runs": runs})
            } else {
                assert!(
                    url.contains("/repos/example/project/issues?")
                        || url.contains("/repos/example/other/issues?")
                );
                json!([{"number": self.0 + 1}])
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

    impl Recorded {
        fn updated_at(&self) -> String {
            format!("2026-12-17T16:{:02}:00Z", 1 + self.0 * 20)
        }
    }

    impl Transport for Recorded {
        fn graphql(&self, _: &str, vars: Value) -> Result<Value> {
            let number = self.0 + 1;
            let repo = vars["name"].as_str().unwrap();
            let url = format!("https://github.com/example/{repo}/pull/{number}");
            let review = |id, state, commit| {
                json!({
                    "__typename": "PullRequestReview", "submittedAt": self.updated_at(),
                    "url": format!("{url}#pullrequestreview-{id}"),
                    "author": {"login": "reviewer"}, "state": state,
                    "commit": {"abbreviatedOid": commit}
                })
            };
            Ok(json!({"repository": {"i0": {
                "__typename": "PullRequest", "number": number, "title": "Fix",
                "url": url, "state": "OPEN",
                "createdAt": self.updated_at(), "updatedAt": self.updated_at(),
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
        run_with_changes(
            &args,
            Some(CALLER.into()),
            &runtime,
            |args, caller, runtime| {
                run_changes(
                    args,
                    caller,
                    runtime,
                    || Ok(Recorded(0)),
                    || board_forge::changes::parse_time("2026-12-17T16:02:00Z").unwrap(),
                    |_| false,
                    move |status, events| write_lines(status, events, json, &mut out),
                )
            },
        )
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
        assert_eq!(
            kinds,
            [
                "opened",
                "old_verdict",
                "verdict",
                "comment",
                "run_ended",
                "run_ended",
                "run_ended"
            ]
        );
        assert_eq!(lines[1]["state"], "CHANGES_REQUESTED");
        assert_eq!(lines[2]["state"], "APPROVED");
        assert_eq!(lines[3]["state"], "COMMENTED");
    }

    #[test]
    fn watch_keeps_legacy_repository_arguments_separate_from_the_selection() {
        for arg in ["--repo", "-R"] {
            let cli = crate::Cli::try_parse_from([
                "agent-board",
                arg,
                "example/unfollowed",
                "watch",
                "--config",
                "pass.json",
                "--repo",
                "example/project",
            ])
            .unwrap();
            let crate::Command::Watch(args) = cli.command else {
                unreachable!()
            };
            assert_eq!(cli.repo.as_deref(), Some("example/unfollowed"));
            assert_eq!(args.repositories, ["example/project"]);
            // execute must refuse the legacy option, not silently drop it.
        }
        assert!(
            crate::Cli::try_parse_from(["agent-board", "watch", "--repo", "example/project"])
                .is_err()
        );
    }

    #[test]
    fn watch_selections_resume_independently_with_one_state_directory() {
        let dir = std::env::temp_dir().join(format!("watch-selection-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let config_path = dir.join("pass.json");
        let mut config: Value =
            serde_json::from_str(include_str!("../../../fixtures/pass/config-v1.json")).unwrap();
        config["follow"] = json!(["example/project", "example/other"]);
        std::fs::write(&config_path, config.to_string()).unwrap();
        let legacy_state = State::default().to_json().unwrap().to_string();
        let legacy_path = dir.join(STATE_FILE);
        std::fs::write(&legacy_path, &legacy_state).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let run = |repos: &[&str], round, clock: &'static str, expected: Option<&[&str]>| {
            let cli = crate::Cli::try_parse_from(
                [
                    "agent-board",
                    "watch",
                    "--config",
                    config_path.to_str().unwrap(),
                    "--json",
                    "--once",
                    "--state",
                    dir.to_str().unwrap(),
                ]
                .into_iter()
                .chain(repos.iter().flat_map(|repo| ["--repo", *repo])),
            )
            .unwrap();
            let crate::Command::Watch(args) = cli.command else {
                unreachable!()
            };
            let output = dir.join("output.jsonl");
            let mut out = std::fs::File::create(&output).unwrap();
            let quiet = expected.is_some_and(|events| events.is_empty());
            let result = run_with_changes(&args, None, &runtime, |args, caller, runtime| {
                run_changes(
                    args,
                    caller,
                    runtime,
                    move || Ok(Recorded(round)),
                    move || board_forge::changes::parse_time(clock).unwrap(),
                    move |_| {
                        assert!(quiet);
                        false
                    },
                    move |status, events| write_lines(status, events, true, &mut out),
                )
            });
            let mut items: Vec<_> = std::fs::read_to_string(output)
                .unwrap()
                .lines()
                .map(|line| {
                    let line: Value = serde_json::from_str(line).unwrap();
                    line["item"].as_str().unwrap().to_owned()
                })
                .collect();
            items.dedup(); // A pull request also has review events.
            if let Some(expected) = expected {
                result.unwrap();
                assert_eq!(items, expected);
            } else {
                assert!(result.is_err());
                assert!(items.is_empty());
            }
        };
        // Alternate two consumers more than a watermark's overlap apart.
        // The second still sees a run finished before the first polled.
        for (round, clocks, project, other, run_a, run_b) in [
            (
                0,
                ["2026-12-17T16:08:00Z", "2026-12-17T16:12:00Z"],
                "example/project#1",
                "example/other#1",
                "example/control run 1",
                "example/control run 2",
            ),
            (
                1,
                ["2026-12-17T16:22:00Z", "2026-12-17T16:32:00Z"],
                "example/project#2",
                "example/other#2",
                "example/control run 4",
                "example/control run 5",
            ),
        ] {
            run(
                &["example/project"],
                round,
                clocks[0],
                Some(&[project, run_a]),
            );
            run(&["example/other"], round, clocks[1], Some(&[other, run_b]));
        }
        run(&["EXAMPLE/PROJECT"], 1, "2026-12-17T16:33:00Z", Some(&[]));
        run(
            &["example/project", "example/other"],
            1,
            "2026-12-17T16:34:00Z",
            Some(&[
                "example/project#2",
                "example/other#2",
                "example/control run 4",
                "example/control run 5",
            ]),
        );
        run(
            &["EXAMPLE/OTHER", "example/project"],
            1,
            "2026-12-17T16:35:00Z",
            Some(&[]),
        );
        run(
            &["example/project", "example/unknown"],
            1,
            "2026-12-17T16:36:00Z",
            None,
        );
        assert_eq!(std::fs::read_to_string(legacy_path).unwrap(), legacy_state);
        std::fs::remove_dir_all(dir).unwrap();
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
