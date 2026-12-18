//! The GitHub token of every command that talks to github.com
//! (docs/pass/credentials.md#local-github-credentials).

use anyhow::{Context, Result, ensure};
use board_forge::github::{AuthenticationRequired, Client, DEFAULT_HOST};
use std::io::Write;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The variables tried in order before gh.
const TOKEN_VARS: [&str; 2] = ["GH_TOKEN", "GITHUB_TOKEN"];

/// Either set to a true value marks a CI run, where gh is never asked: an
/// unattended run must not act with whichever login gh happens to hold.
const CI_VARS: [&str; 2] = ["GITHUB_ACTIONS", "CI"];

/// The source named on stderr when gh supplied the token.
const GH_SOURCE: &str = "gh";

/// How long `gh auth token` may run before it counts as a failed lookup.
const GH_TIMEOUT: Duration = Duration::from_secs(10);

/// How often a running `gh auth token` is checked for exit.
const GH_POLL_INTERVAL: Duration = Duration::from_millis(20);

/// More than any token gh prints; longer output is refused unread.
const GH_OUTPUT_MAX_BYTES: u64 = 4096;

/// Whether `gh auth token` may supply the token when the environment has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fallback {
    Gh,
    EnvOnly,
}

impl Fallback {
    /// A command that writes under --apply takes its token from the
    /// environment then; its preview may ask gh.
    pub(crate) fn unless_applying(apply: bool) -> Self {
        if apply { Self::EnvOnly } else { Self::Gh }
    }
}

/// The GitHub client. The token is looked up once per process, on the first
/// call that succeeds, and its source (never the value) named on stderr then:
/// a command may build several clients, and they must all act as one login,
/// even if gh's changes meanwhile.
pub(crate) fn github(fallback: Fallback) -> Result<Client> {
    static RESOLVED: Mutex<Option<(&'static str, String)>> = Mutex::new(None);
    // A panic elsewhere cannot leave the slot half written.
    let mut resolved = RESOLVED.lock().unwrap_or_else(PoisonError::into_inner);
    let token = match &*resolved {
        Some((source, _)) if fallback == Fallback::EnvOnly && *source == GH_SOURCE => {
            return refused(ENV_ONLY.into());
        }
        Some((_, token)) => token.clone(),
        None => {
            let (source, token) = select(|name| std::env::var(name).ok(), fallback, gh_login)?;
            // Best effort: a closed or full stderr must not stop the command.
            let _ = writeln!(std::io::stderr(), "GitHub token: {source}");
            *resolved = Some((source, token.clone()));
            token
        }
    };
    Client::from_token(token)
}

/// Why a write with [`Fallback::EnvOnly`] has no token.
const ENV_ONLY: &str = "this write takes its token from the environment only";

/// An authentication refusal, saying `why`.
fn refused<T>(why: String) -> Result<T> {
    Err(anyhow::Error::from(AuthenticationRequired).context(why))
}

/// gh's token for github.com, bounded by [`GH_TIMEOUT`].
fn gh_login() -> Result<String> {
    let mut command = std::process::Command::new("gh");
    // This client talks to api.github.com, even when gh's default host
    // (GH_HOST) is an enterprise instance. Never borrow that host's token.
    command.args(["auth", "token", "--hostname", DEFAULT_HOST]);
    gh_token(command, GH_TIMEOUT)
}

/// The first nonempty of [`TOKEN_VARS`], else `gh` where `fallback` allows
/// it outside CI. Returns the source's name with the token.
fn select(
    env: impl Fn(&str) -> Option<String>,
    fallback: Fallback,
    gh: impl FnOnce() -> Result<String>,
) -> Result<(&'static str, String)> {
    if let Some((name, token)) = TOKEN_VARS
        .into_iter()
        .find_map(|name| Some((name, env(name).filter(|token| !token.is_empty())?)))
    {
        return Ok((name, token));
    }
    if fallback == Fallback::EnvOnly {
        return refused(ENV_ONLY.into());
    }
    if CI_VARS
        .into_iter()
        .any(|name| env(name).is_some_and(|value| is_true(&value)))
    {
        return refused(format!(
            "gh auth token is not asked in CI ({} set)",
            CI_VARS.join(" or ")
        ));
    }
    match gh() {
        Ok(token) => Ok((GH_SOURCE, token)),
        // Says only what timed out, never gh's output.
        Err(error) if error.is::<GhTimeout>() => Err(error),
        Err(_) => refused(format!(
            "no GH_TOKEN, GITHUB_TOKEN or working gh auth login for {DEFAULT_HOST}"
        )),
    }
}

/// A `gh auth token` that did not finish in time, which is not a missing login.
#[derive(Debug)]
struct GhTimeout {
    what: &'static str,
    timeout: Duration,
}

impl std::fmt::Display for GhTimeout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "gh auth token {} within {:?}", self.what, self.timeout)
    }
}

impl std::error::Error for GhTimeout {}

/// Anything but empty, 0, false or no: unknown spellings count as CI, the
/// side that only refuses.
fn is_true(value: &str) -> bool {
    let value = value.trim().to_ascii_lowercase();
    !matches!(value.as_str(), "" | "0" | "false" | "no")
}

/// Do not forward gh's stdout/stderr, including on failure: either may contain
/// credentials. This is a local credential lookup, not a forge request. A gh
/// still running at `timeout` (a keyring prompt, a hung helper) is killed and
/// reaped. Its stdout is read on a thread, which `timeout` bounds as well: a
/// helper that gh started may keep the pipe open after gh exits. Such a
/// reader is left blocked, holding only the pipe, until that helper exits.
fn gh_token(mut command: std::process::Command, timeout: Duration) -> Result<String> {
    use std::io::Read;
    use std::process::Stdio;

    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("run gh auth token")?;
    let deadline = Instant::now() + timeout;
    let stdout = child.stdout.take().context("gh auth token has no stdout")?;
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = stdout
            .take(GH_OUTPUT_MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes);
        // The receiver is gone once the deadline has passed.
        let _ = sender.send(read);
    });
    let status = loop {
        if let Some(status) = child.try_wait().context("wait for gh auth token")? {
            break status;
        }
        if Instant::now() >= deadline {
            // Killing an already exited child fails harmlessly; wait reaps it.
            let _ = child.kill();
            child.wait().context("wait for killed gh auth token")?;
            return Err(GhTimeout {
                what: "did not finish",
                timeout,
            }
            .into());
        }
        std::thread::sleep(GH_POLL_INTERVAL);
    };
    let bytes = match receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(read) => read.context("read gh auth token")?,
        Err(_) => {
            return Err(GhTimeout {
                what: "output did not end",
                timeout,
            }
            .into());
        }
    };
    // Before the status: a gh cut off at the limit may die of a broken pipe.
    ensure!(
        bytes.len() as u64 <= GH_OUTPUT_MAX_BYTES,
        "gh auth token printed more than {GH_OUTPUT_MAX_BYTES} bytes"
    );
    ensure!(status.success(), "gh auth token failed");
    gh_output_token(bytes)
}

/// The token in a successful `gh auth token`'s stdout.
pub(crate) fn gh_output_token(bytes: Vec<u8>) -> Result<String> {
    let token = String::from_utf8(bytes).context("gh token is not UTF-8")?;
    let token = token.trim();
    ensure!(
        !token.is_empty() && !token.chars().any(char::is_whitespace),
        "gh token is empty or contains whitespace"
    );
    Ok(token.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_order_ci_refusal_and_env_only() {
        use Fallback::{EnvOnly, Gh};
        // (environment, fallback, whether gh has a login, the expected
        // source or the refusal's context)
        for (vars, fallback, gh_ok, expected) in [
            (
                vec![("GH_TOKEN", "a"), ("GITHUB_TOKEN", "b")],
                Gh,
                true,
                Ok("GH_TOKEN"),
            ),
            (
                vec![("GH_TOKEN", ""), ("GITHUB_TOKEN", "b")],
                Gh,
                true,
                Ok("GITHUB_TOKEN"),
            ),
            (
                vec![("GITHUB_TOKEN", "b"), ("CI", "true")],
                EnvOnly,
                true,
                Ok("GITHUB_TOKEN"),
            ),
            (
                vec![("GH_TOKEN", ""), ("GITHUB_TOKEN", "")],
                Gh,
                true,
                Ok("gh"),
            ),
            (
                vec![("CI", "false"), ("GITHUB_ACTIONS", "0")],
                Gh,
                true,
                Ok("gh"),
            ),
            (vec![], Gh, false, Err("gh auth login")),
            (vec![], EnvOnly, true, Err("environment only")),
            (
                vec![("GITHUB_ACTIONS", "true")],
                Gh,
                true,
                Err("not asked in CI"),
            ),
            (vec![("CI", "1")], Gh, true, Err("not asked in CI")),
            (
                vec![("GH_TOKEN", ""), ("CI", "TRUE")],
                Gh,
                true,
                Err("not asked in CI"),
            ),
        ] {
            let env = |name: &str| {
                vars.iter()
                    .find(|(var, _)| *var == name)
                    .map(|(_, value)| value.to_string())
            };
            let mut asked = false;
            let result = select(env, fallback, || {
                asked = true;
                if gh_ok {
                    Ok("from-gh".into())
                } else {
                    anyhow::bail!("private-gh-detail")
                }
            });
            match expected {
                Ok(source) => {
                    let (name, token) = result.unwrap();
                    assert_eq!(name, source, "{vars:?}");
                    assert_eq!(asked, source == GH_SOURCE, "{vars:?}");
                    let want = vars.iter().find(|(var, _)| *var == source);
                    assert_eq!(token, want.map_or("from-gh", |(_, value)| value));
                }
                Err(context) => {
                    let error = result.unwrap_err();
                    assert!(error.is::<AuthenticationRequired>(), "{vars:?}");
                    let message = format!("{error:#}");
                    assert!(message.contains(context), "{message}");
                    assert!(message.contains("GH_TOKEN") && message.contains("GITHUB_TOKEN"));
                    assert!(!message.contains("private-gh-detail"), "{message}");
                    assert_eq!(asked, !gh_ok, "{vars:?}");
                }
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn gh_token_is_trimmed_bounded_and_failures_do_not_reveal_output() {
        let timeout = Duration::from_millis(300);
        let started = Instant::now();
        for (script, expected) in [
            ("printf 'local-login-token\\n'", Ok("local-login-token")),
            ("exit 0", Err("empty")),
            ("printf 'two tokens'", Err("whitespace")),
            ("printf '\\377'", Err("UTF-8")),
            (
                "printf 'private-output'; printf 'private-error' >&2; exit 1",
                Err("failed"),
            ),
            ("printf 'private-output'; exec sleep 30", Err("within")),
            // gh exits, but a helper it started still holds stdout open.
            ("printf 'private-output'; sleep 30 &", Err("within")),
            ("head -c 5000 /dev/zero | tr '\\0' a", Err("more than")),
        ] {
            let mut command = std::process::Command::new("sh");
            command.args(["-c", script]);
            let result = gh_token(command, timeout);
            match expected {
                Ok(token) => assert_eq!(result.unwrap(), token),
                Err(reason) => {
                    let error = format!("{:#}", result.unwrap_err());
                    assert!(error.contains(reason), "{script}: {error}");
                    assert!(!error.contains("private-output"));
                    assert!(!error.contains("private-error"));
                    assert!(!error.contains("two tokens"));
                }
            }
        }
        // The sleeping gh was killed, not waited out.
        assert!(started.elapsed() < Duration::from_secs(10));
        // A missing gh is refused as any failed login, naming no path.
        let missing = select(
            |_| None,
            Fallback::Gh,
            || {
                gh_token(
                    std::process::Command::new("/nonexistent/agent-board-gh"),
                    timeout,
                )
            },
        )
        .unwrap_err();
        assert!(missing.is::<AuthenticationRequired>());
        assert!(!format!("{missing:#}").contains("nonexistent"));
    }
}
