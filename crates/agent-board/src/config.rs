//! Resolve repository sources only in trusted configuration, never in state,
//! proposals or other agent-authored JSON read by the CLI.
use crate::credentials::Fallback;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use board_forge::github::{API_ROOT, Client};
use board_forge::poll::RestResponse;
use board_forge::repository_lists::{RESOLUTION_SECONDS, Sources};
use board_forge::supervise::profile::is_commit;
use serde_json::Value;
use std::path::Path;
use std::time::{Duration, Instant};

/// Resolution only reads, but takes its token as the command does, so a
/// command that writes with the environment's token never reads with gh's.
fn client(fallback: Fallback) -> Result<Client> {
    Ok(crate::credentials::github(fallback)?
        .retry_within(Instant::now() + Duration::from_secs(RESOLUTION_SECONDS)))
}

pub fn expand(mut value: Value, fallback: Fallback) -> Result<Value> {
    let sources = Sources::take(&mut value)?;
    if !sources.is_empty() {
        ensure!(
            value["board"]["forge"] != "forgejo",
            "organization repository entries require GitHub"
        );
        let mut lines = Vec::new();
        sources.resolve(&mut value, &client(fallback)?, &mut lines)?;
        for line in lines {
            eprintln!("{line}");
        }
    }
    Ok(value)
}

pub fn read(path: &Path, fallback: Fallback) -> Result<Value> {
    expand(crate::supervise::read(path)?, fallback)
}

/// Names the caller repository, OWNER/REPO, whose pass configuration a
/// command reads when it is given no `--config` (docs/pass/configuration.md#the-caller-repository).
pub const CALLER_VAR: &str = "AGENT_BOARD_CALLER";

/// Where the caller repository keeps its pass configuration.
pub const CALLER_PATH: &str = ".github/pass.json";

/// The contents API returns a file inline only up to this size.
const CALLER_MAX_BYTES: usize = 1024 * 1024;

/// The caller repository [`CALLER_VAR`] names; none where it is unset or empty.
pub fn caller() -> Result<Option<String>> {
    let Some(value) = std::env::var_os(CALLER_VAR).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    let repository = value
        .into_string()
        .map_err(|_| anyhow::anyhow!("{CALLER_VAR} is not UTF-8"))?;
    board_forge::poll::validate_repository(&repository).context(CALLER_VAR)?;
    Ok(Some(repository))
}

/// Reads whose repository identity must not change between requests.
pub(crate) trait CallerRead {
    fn get_no_redirect(&self, url: &str) -> Result<RestResponse>;
}

impl CallerRead for Client {
    fn get_no_redirect(&self, url: &str) -> Result<RestResponse> {
        Client::get_no_redirect(self, url)
    }
}

#[cfg(test)]
impl CallerRead for board_forge::pass::Replay {
    fn get_no_redirect(&self, url: &str) -> Result<RestResponse> {
        board_forge::poll::Rest::get(self, url, None)
    }
}

/// [`CALLER_PATH`] on `repository`'s default branch, read at one commit,
/// which stderr names. Only the default branch is read, never a pull
/// request's head, so a proposed change takes effect only once merged.
/// A repository renamed or transferred, which GitHub redirects, is refused:
/// its configuration is no longer the one [`CALLER_VAR`] was set to trust.
pub(crate) fn read_caller(client: &impl CallerRead, repository: &str) -> Result<String> {
    board_forge::poll::validate_repository(repository)?;
    let what = format!("{repository}/{CALLER_PATH}");
    let get = |path: String| -> Result<Value> {
        let url = format!("{API_ROOT}repos/{repository}{path}");
        let response = client.get_no_redirect(&url)?;
        ensure!(
            response.status == 200,
            "GET {url}: HTTP status {}",
            response.status
        );
        Ok(response.body)
    };
    let read = || -> Result<(String, String)> {
        let repo = get(String::new())?;
        let name = repo["full_name"].as_str().context("no full_name")?;
        ensure!(
            name.eq_ignore_ascii_case(repository),
            "{repository} redirects to {name}; set {CALLER_VAR} to the repository to trust"
        );
        let branch = repo["default_branch"]
            .as_str()
            .filter(|b| !b.is_empty())
            .context("no default branch")?;
        ensure!(
            !branch
                .split('/')
                .any(|s| s.is_empty() || s.starts_with('.')),
            "invalid default branch {branch:?}"
        );
        // The branch's own ref: a bare name could resolve to a tag of
        // that name, which needs no review to move.
        let head = get(format!("/git/ref/heads/{}", path_segments(branch)))?;
        ensure!(
            head["object"]["type"] == "commit",
            "default branch does not point to a commit"
        );
        let commit = head["object"]["sha"]
            .as_str()
            .filter(|sha| is_commit(sha))
            .context("default branch has no full commit id")?
            .to_owned();
        let file = get(format!("/contents/{CALLER_PATH}?ref={commit}"))?;
        ensure!(file["type"] == "file", "not a regular file");
        ensure!(
            file["encoding"] == "base64",
            "over the {CALLER_MAX_BYTES} bytes read inline"
        );
        let content: String = file["content"]
            .as_str()
            .context("no content")?
            .split_ascii_whitespace()
            .collect();
        let bytes = STANDARD.decode(content).context("invalid base64 content")?;
        ensure!(
            bytes.len() <= CALLER_MAX_BYTES,
            "over {CALLER_MAX_BYTES} bytes"
        );
        let text = String::from_utf8(bytes).context("not UTF-8")?;
        Ok((commit, text))
    };
    let (commit, caller) =
        read().with_context(|| format!("read {what} from its default branch"))?;
    eprintln!("pass configuration: {what} at {commit}");
    Ok(caller)
}

/// A branch name percent-encoded as URL path segments, its slashes kept.
fn path_segments(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn pass(text: &str, fallback: Fallback) -> Result<board_forge::pass::Config> {
    let config = board_forge::pass::Config::parse_sources(text)?;
    if !config.has_repository_sources() {
        return Ok(config);
    }
    let mut lines = Vec::new();
    let resolved = config
        .resolve(&client(fallback)?, &mut lines)?
        .context("source configuration was not resolved")?;
    for line in lines {
        eprintln!("{line}");
    }
    Ok(resolved)
}

#[cfg(test)]
pub(crate) mod test_recording {
    use super::*;
    use serde_json::json;

    pub const CALLER: &str = "example/control";
    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

    pub fn entry(path: &str, body: Value) -> Value {
        let url = format!("{}{path}", API_ROOT.trim_end_matches('/'));
        json!({"request": {"get": url}, "answer": {"status": 200, "link": null, "body": body}})
    }

    pub fn with_caller(full_name: &str, config: &str) -> Vec<Value> {
        let api = format!("/repos/{CALLER}");
        vec![
            entry(
                &api,
                json!({"full_name": full_name, "default_branch": "main"}),
            ),
            entry(
                &format!("{api}/git/ref/heads/main"),
                json!({"object": {"type": "commit", "sha": COMMIT}}),
            ),
            entry(
                &format!("{api}/contents/{CALLER_PATH}?ref={COMMIT}"),
                json!({"type": "file", "encoding": "base64", "content": STANDARD.encode(config)}),
            ),
        ]
    }

    #[test]
    fn caller_refuses_redirects_after_matching_repository_metadata() {
        use board_forge::pass::Replay;
        use time::OffsetDateTime;

        for index in [1, 2] {
            let mut requests = with_caller(CALLER, "{}");
            // Ref or contents now redirects even though metadata matched.
            requests[index]["answer"]["status"] = json!(301);
            let replay = Replay {
                now: OffsetDateTime::UNIX_EPOCH,
                requests,
            };
            assert!(read_caller(&replay, CALLER).is_err());
        }
    }
}
