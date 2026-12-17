//! `agent-board watch`: print what the notifications listing would wake
//! for, read only ([`board_forge::watch`]).
use anyhow::{Context, Result};
use board_forge::github::NotificationsReader;
use time::OffsetDateTime;
use tokio::runtime::Runtime;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::oneshot;

pub fn run(runtime: &Runtime) -> Result<()> {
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
    use std::io::{BufRead, BufReader, Write};
    use std::os::{fd::OwnedFd, unix::net::UnixStream};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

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
