//! Start a hosted session and read its address; the session itself belongs to agentic-job.

use anyhow::{Context, Result, bail, ensure};
use rustls_platform_verifier::BuilderVerifierExt;
use serde::Deserialize;
use serde_json::{Value, json};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::{dispatch::Target, github::API_ROOT, poll::Rest};

const PAGE_SIZE: u64 = 100;
const MAX_COMMENT_BYTES: usize = 65_536;
const JOIN_TAILNET: &str = "Join the tailnet";

/// Trusted settings, not read from the session issue or its comments.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    pub repository: String,
    pub workflow: String,
    pub git_ref: String,
    pub issue: u64,
    pub pool: String,
    pub idle_minutes: u8,
    pub publisher: String,
    pub tailnet_domain: String,
    /// The supervisor workflow takes a `session` input; a dedicated session workflow doesn't.
    #[serde(default)]
    pub supervisor: bool,
}

impl Config {
    pub fn validate(&self) -> Result<()> {
        Target {
            caller: self.repository.clone(),
            workflow: self.workflow.clone(),
            git_ref: self.git_ref.clone(),
        }
        .validate()?;
        ensure!(self.issue > 0, "session issue must be positive");
        ensure!(crate::plan::valid_pool(&self.pool), "invalid session pool");
        ensure!(
            (1..=60).contains(&self.idle_minutes),
            "idle timeout must be 1 to 60 minutes"
        );
        ensure!(
            crate::is_github_login(
                self.publisher
                    .strip_suffix("[bot]")
                    .unwrap_or(&self.publisher)
            ),
            "invalid session publisher login"
        );
        // The configured suffix must be DNS labels, not URL syntax that could
        // move the published address to a different authority.
        ensure!(
            self.tailnet_domain.len() <= 190
                && self.tailnet_domain.contains('.')
                && self.tailnet_domain.split('.').all(|label| {
                    (1..=63).contains(&label.len())
                        && !label.starts_with('-')
                        && !label.ends_with('-')
                        && label
                            .bytes()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
                }),
            "tailnetDomain must be a lowercase DNS domain"
        );
        Ok(())
    }

    fn api(&self) -> String {
        format!("{API_ROOT}repos/{}", self.repository)
    }

    pub fn issue_url(&self) -> String {
        format!(
            "https://github.com/{}/issues/{}",
            self.repository, self.issue
        )
    }

    /// Ask GitHub to name the run. Without the ID, never guess which run
    /// belongs to this invocation: somebody else may have started a chat.
    pub fn start(&self, client: &impl Rest) -> Result<Run> {
        self.validate()?;
        let path = format!(
            "{}/actions/workflows/{}/dispatches",
            self.api(),
            self.workflow
        );
        let runs = format!(
            "https://github.com/{}/actions/workflows/{}",
            self.repository, self.workflow
        );
        let mut body = json!({
            "ref": self.git_ref,
            "return_run_details": true,
            "inputs": {"pool": self.pool, "idle-minutes": self.idle_minutes.to_string()}
        });
        if self.supervisor {
            body["inputs"]["session"] = "true".into();
        }
        let (status, answer) = client.send("POST", &path, &body).with_context(|| {
            format!("dispatch not confirmed; check {runs} before starting another chat")
        })?;
        match status {
            403 | 404 => bail!(
                "starting a session needs a token with Actions read and write access on {} (HTTP {status}); check the workflow name too",
                self.repository
            ),
            200..=299 => {}
            400..=499 => bail!(
                "session workflow dispatch refused (HTTP {status}); check {runs} and its inputs"
            ),
            _ => bail!(
                "dispatch not confirmed (HTTP {status}); check {runs} before starting another chat"
            ),
        }
        let id = answer["workflow_run_id"].as_u64().filter(|id| *id > 0)
            .with_context(|| format!("GitHub did not name the dispatched run; check {runs} before starting another chat"))?;
        Ok(Run {
            id,
            url: format!("https://github.com/{}/actions/runs/{id}", self.repository),
        })
    }

    /// Poll only the run GitHub named, and only its first attempt. A rerun
    /// belongs to whoever requested it, not to the original dispatcher.
    pub fn state(&self, client: &impl Rest, run: &Run) -> Result<State> {
        let path = format!("{}/actions/runs/{}", self.api(), run.id);
        let reply = client.get(&path, None)?;
        if reply.status == 404 {
            return Ok(State::Pending);
        }
        ensure!(
            reply.status == 200,
            "reading the session run returned HTTP {}",
            reply.status
        );
        let value = reply.body;
        ensure!(
            value["id"].as_u64() == Some(run.id) && value["event"] == "workflow_dispatch",
            "GitHub did not return the dispatched session run"
        );
        Ok(
            match (value["status"].as_str(), value["run_attempt"].as_u64()) {
                (_, Some(2..)) | (Some("completed"), Some(1)) => State::Closed,
                (Some("in_progress"), Some(1)) => State::Running,
                (Some("queued" | "waiting" | "pending" | "requested"), Some(1)) => State::Pending,
                _ => bail!("unrecognized session run status or attempt"),
            },
        )
    }

    /// The publication may predate the tailnet node. Don't dial before the
    /// agent job has joined, or a cached DNS miss can hide it once it is up.
    pub fn tailnet_state(&self, client: &impl Rest, run: &Run) -> Result<State> {
        let runs = format!(
            "{}/actions/runs/{}/attempts/1/jobs?per_page={PAGE_SIZE}",
            self.api(),
            run.id
        );
        let value = get(client, &runs)?;
        let jobs = value["jobs"]
            .as_array()
            .context("invalid session jobs listing")?;
        ensure!(
            jobs.len() <= PAGE_SIZE as usize
                && value["total_count"].as_u64() == Some(jobs.len() as u64),
            "incomplete session jobs listing"
        );
        let mut state = State::Pending;
        for job in jobs {
            if let Some(step) = job["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|step| step["name"] == JOIN_TAILNET)
            {
                if job["status"] == "completed"
                    || step["status"] == "completed" && step["conclusion"] != "success"
                {
                    state = State::Closed;
                } else if step["status"] == "completed" {
                    return Ok(State::Running);
                }
            }
        }
        Ok(state)
    }

    /// Read at most the latest 100 comments, fetching at most two pages.
    pub fn address(&self, client: &impl Rest, run: &Run) -> Result<Option<String>> {
        let issue = format!("{}/issues/{}", self.api(), self.issue);
        let item = get(client, &issue)?;
        ensure!(
            item.get("pull_request").is_none(),
            "session issue is a pull request"
        );
        let count = item["comments"]
            .as_u64()
            .context("session issue is missing its comment count")?;
        let page = count.div_ceil(PAGE_SIZE).max(1);
        let read = |page| -> Result<Vec<Value>> {
            let mut value = get(
                client,
                &format!("{issue}/comments?per_page={PAGE_SIZE}&page={page}"),
            )?;
            match value.as_array_mut() {
                Some(comments) if comments.len() <= PAGE_SIZE as usize => {
                    Ok(std::mem::take(comments))
                }
                _ => bail!("invalid session comment page"),
            }
        };
        let last = read(page)?;
        let previous = if page > 1 && last.len() < PAGE_SIZE as usize {
            read(page - 1)?
        } else {
            Vec::new()
        };
        let expected = format!(
            "wss://agentic-job-{}-1-agent.{}/",
            run.id, self.tailnet_domain
        );
        let link = format!("]({})", run.url);
        let published = format!("`{expected}`");
        // Match the wrapper's Markdown and the whole endpoint, not a substring
        // that could admit a lookalike host, an explicit port, or a different run.
        Ok(previous
            .iter()
            .chain(&last)
            .rev()
            .take(PAGE_SIZE as usize)
            .any(|comment| {
                comment["user"]["login"] == self.publisher
                    && comment["body"].as_str().is_some_and(|body| {
                        body.len() <= MAX_COMMENT_BYTES
                            && body.contains(&link)
                            && body.contains(&published)
                    })
            })
            .then_some(expected))
    }
}

fn get(client: &impl Rest, url: &str) -> Result<Value> {
    let reply = client.get(url, None)?;
    ensure!(reply.status == 200, "GET {url}: HTTP {}", reply.status);
    Ok(reply.body)
}

/// A run named in the workflow_dispatch response, not selected from a listing.
#[derive(Clone, Debug)]
pub struct Run {
    id: u64,
    url: String,
}

impl Run {
    pub fn url(&self) -> &str {
        &self.url
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum State {
    Pending,
    Running,
    Closed,
}

/// Try TLS (not WebSocket or ACP) to the verified session host. A bare TCP
/// connection doesn't show Tailscale Serve is ready to present its certificate.
pub fn reachable(address: &str, deadline: Instant) -> bool {
    fn probe(address: &str, deadline: Instant) -> Result<()> {
        let host = address
            .strip_prefix("wss://")
            .and_then(|s| s.strip_suffix('/'))
            .context("not a session address")?;
        let server = rustls::pki_types::ServerName::try_from(host)?.to_owned();
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()?
        .with_platform_verifier()?
        .with_no_client_auth();
        let config = Arc::new(config);
        let timeout =
            || Duration::from_secs(2).min(deadline.saturating_duration_since(Instant::now()));
        for addr in (host, 443).to_socket_addrs()?.take(4) {
            let attempt = || -> Result<()> {
                let mut stream = TcpStream::connect_timeout(&addr, timeout())?;
                stream.set_read_timeout(Some(timeout()))?;
                stream.set_write_timeout(Some(timeout()))?;
                let mut tls = rustls::ClientConnection::new(Arc::clone(&config), server.clone())?;
                tls.complete_io(&mut stream)?;
                Ok(())
            };
            if attempt().is_ok() {
                return Ok(());
            }
        }
        bail!("session TLS listener not reachable")
    }
    probe(address, deadline).is_ok()
}
