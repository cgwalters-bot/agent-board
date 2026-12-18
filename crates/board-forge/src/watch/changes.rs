//! `agent-board watch --config`: read the changes diff ([`diff`]) of the
//! configuration's repositories and dispatch workflow in a loop, and print
//! one line for each change a controller follows, the bot's own included,
//! which never notify it: a pull request opened, a verdict on its current
//! head or an earlier one, a review comment, a new head, its checks failed with no
//! verdict on it, a merge or a close, and a dispatched run that finished,
//! with its conclusion (agent-board#1472).
//!
//! Read only by construction: the loop reaches the forge only through
//! [`diff::read`], and the CLI hands it, and the configuration's discovery
//! reads, a [`ReadOnly`] client, which refuses every write and every GraphQL
//! operation but a query, whatever its caller asks.
//!
//! The watermarks are the diff's own, in a state of their own (`watch.json`)
//! so that a watch never acknowledges what `changes` has not listed. Each
//! repository, and the runs, are read on their own, as the pass reads them,
//! so that one that fails is read again next time without holding up the
//! rest. A part's watermark moves, once its lines are printed, only when its
//! read listed something: an unchanged part keeps the same list URL, which
//! GitHub then answers 304 at no charge. A read starts [`SKEW`] before the
//! watermark, so each line printed is remembered until no window of its part
//! can list its change again, and is not printed again: each change prints
//! once. After each read the loop waits long enough for the requests it sent,
//! retries included, to keep to [`HOURLY_BUDGET`] on average over the hour,
//! as the API's limit is shared with the hosted pass, and at least
//! [`MIN_INTERVAL`]. A transport that does not count what it sent is paced by
//! the requests GitHub charged instead (those it did not answer 304).
use crate::changes::diff::{self, Change, Diff, Kind, SKEW, Scope};
use crate::changes::{format_time, parse_time};
use crate::github::{AuthenticationRequired, RateLimited, Transport};
use crate::poll::{Rest, RestResponse};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::Duration;
use time::OffsetDateTime;

pub const STATE_SCHEMA: &str = "agent-board/watch-state/v1";

pub const EVENT_SCHEMA: &str = "agent-board/watch-event/v1";

pub const STATUS_SCHEMA: &str = "agent-board/watch-status/v1";

pub const STATE_PART: &str = "state";

/// The requests an hour of reads keeps to on average, at most one read
/// over: each read waits for the hour's share of what it sent.
pub const HOURLY_BUDGET: u64 = 300;

/// Head check states that settled as failed.
const FAILED_CHECKS: &[&str] = &["FAILURE", "ERROR"];

/// Review states that are a verdict on a head; a plain comment is not.
const VERDICT_STATES: &[&str] = &["APPROVED", "CHANGES_REQUESTED"];

/// The shortest wait between reads.
pub const MIN_INTERVAL: Duration = Duration::from_secs(60);

/// The wait after a read that failed as a whole, under a rate limit,
/// rather than in one part.
pub const FAILURE_WAIT: Duration = Duration::from_secs(10 * 60);

/// The part of the state's remembered keys that the runs' lines are under;
/// a repository's are under its lower-case name.
const RUNS_PART: &str = "runs";

/// What changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    /// A pull request was opened, as a dispatched run opens one.
    #[default]
    Opened,
    /// A review of the pull request's current head.
    Verdict,
    /// A review of an earlier head than the current one.
    OldVerdict,
    /// A review without a verdict.
    Comment,
    /// The pull request's head moved.
    Head,
    /// The current head's checks settled as failed, with no verdict on it
    /// in the same read.
    ChecksFailed,
    Merged,
    Closed,
    /// A run of the dispatch workflow finished.
    RunEnded,
}

impl What {
    pub fn name(self) -> &'static str {
        match self {
            Self::Opened => "opened",
            Self::Verdict => "verdict",
            Self::OldVerdict => "old_verdict",
            Self::Comment => "comment",
            Self::Head => "head",
            Self::ChecksFailed => "checks_failed",
            Self::Merged => "merged",
            Self::Closed => "closed",
            Self::RunEnded => "run_ended",
        }
    }
}

/// One line of the watch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Event {
    schema: &'static str,
    /// `owner/repo#N`, or `owner/repo run ID` for a run.
    pub item: String,
    pub change: What,
    /// The rest of the line's change, for people.
    pub detail: String,
    pub url: String,
    /// Who opened the pull request or wrote the review.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// The review's state, or the run's conclusion.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// The commit reviewed, or the new head.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// The pull request's head at the read, beside a review's commit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    /// What the line is remembered by, its part first.
    #[serde(skip)]
    key: String,
}

impl Default for Event {
    fn default() -> Self {
        Self {
            schema: EVENT_SCHEMA,
            item: String::new(),
            change: What::default(),
            detail: String::new(),
            url: String::new(),
            by: None,
            state: None,
            commit: None,
            head: None,
            key: String::new(),
        }
    }
}

impl fmt::Display for Event {
    /// The item, what changed and the link, tab separated, without control
    /// characters, which could steer the terminal or split the line.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let change = match self.detail.as_str() {
            "" => self.change.name().to_owned(),
            detail => format!("{} {detail}", self.change.name()),
        };
        use super::plain_text as plain;
        write!(
            f,
            "{}\t{}\t{}",
            plain(&self.item),
            plain(&change),
            plain(&self.url)
        )
    }
}

/// An opt-in status line, separate from the activity protocol and watermarks.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Status {
    schema: &'static str,
    part: String,
    status: Health,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Health {
    Error,
    Recovered,
}

impl Status {
    pub fn error(part: &str) -> Self {
        Self::new(part, Health::Error)
    }

    fn new(part: &str, status: Health) -> Self {
        Self {
            schema: STATUS_SCHEMA,
            part: part.to_owned(),
            status,
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let status = match self.status {
            Health::Error => "error",
            Health::Recovered => "recovered",
        };
        write!(
            f,
            "{}\t{}\t{status}",
            self.schema,
            super::plain_text(&self.part)
        )
    }
}

/// In-memory history for the current scope only. Successful reads clear
/// the failure marker for their own part, even if they list no activity.
#[derive(Default)]
struct ReadHealth {
    failed: BTreeSet<String>,
    lines: Vec<Status>,
}

impl ReadHealth {
    fn observe(&mut self, part: &str, ok: bool) {
        if !ok {
            self.failed.insert(part.to_owned());
            self.lines.push(Status::error(part));
        } else if self.failed.remove(part) {
            self.lines.push(Status::new(part, Health::Recovered));
        }
    }
}

/// The watch's state between reads: the diff's, and the keys of the lines
/// printed with the read time that printed them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub changes: diff::State,
    pub reported: BTreeMap<String, String>,
}

impl State {
    pub fn from_json(value: &Value) -> Result<Self> {
        ensure!(
            value["schema"] == STATE_SCHEMA,
            "not a watch state (expected {STATE_SCHEMA})"
        );
        let object = value.as_object().context("watch state")?;
        if let Some(unknown) = object
            .keys()
            .find(|k| !["schema", "changes", "reported"].contains(&k.as_str()))
        {
            bail!("watch state: unknown field {unknown}");
        }
        Ok(Self {
            changes: diff::State::from_json(&value["changes"])?,
            reported: serde_json::from_value(value["reported"].clone())
                .context("watch state reported")?,
        })
    }

    pub fn to_json(&self) -> Result<Value> {
        Ok(json!({
            "schema": STATE_SCHEMA,
            "changes": self.changes.to_json()?,
            "reported": self.reported,
        }))
    }
}

/// The lines of `diff`, in its order: each repository's items by number,
/// then the runs.
fn events(diff: &Diff, run_targets: Option<&BTreeSet<String>>) -> Vec<Event> {
    let mut events = vec![];
    for repository in &diff.repositories {
        let part = repository.repository.to_ascii_lowercase();
        for item in &repository.items {
            if item.kind != Kind::PullRequest {
                continue;
            }
            let reference = &item.reference;
            let line = |change, detail: String, url: &str, key: String| Event {
                item: reference.clone(),
                change,
                detail,
                url: url.to_owned(),
                key: format!("{part} {key}"),
                ..Event::default()
            };
            let head = item.head.as_deref().unwrap_or("?");
            if item.changes.contains(&Change::Opened) {
                let detail = format!("by {}", item.author);
                let key = format!("opened {reference}");
                events.push(Event {
                    by: Some(item.author.clone()),
                    ..line(What::Opened, detail, &item.url, key)
                });
            }
            for review in &item.reviews {
                let verdict = format!("{} by {}", review.state, review.by);
                let (what, detail) = match (review.commit.as_deref(), item.head.as_deref()) {
                    _ if !VERDICT_STATES.contains(&review.state.as_str()) => {
                        (What::Comment, verdict)
                    }
                    (Some(on), Some(head)) if on != head => {
                        (What::OldVerdict, format!("{verdict} on {on}, head {head}"))
                    }
                    (Some(on), Some(_)) => (What::Verdict, format!("{verdict} on {on}")),
                    _ => (What::Verdict, format!("{verdict}, commit unknown")),
                };
                let key = format!("review {}", review.url);
                events.push(Event {
                    by: Some(review.by.clone()),
                    state: Some(review.state.clone()),
                    commit: review.commit.clone(),
                    head: item.head.clone(),
                    ..line(what, detail, &review.url, key)
                });
            }
            if item.changes.contains(&Change::Pushed) && item.state == "open" {
                let key = format!("head {reference} {head}");
                events.push(Event {
                    commit: item.head.clone(),
                    ..line(What::Head, head.to_owned(), &item.url, key)
                });
            }
            // The head's checks settled as failed in this read's window, the
            // diff following them until they settle, and no verdict on it
            // came with them: a review job that died says nothing else.
            let settled = [Change::Opened, Change::Pushed, Change::Checked]
                .iter()
                .any(|c| item.changes.contains(c));
            let failed = item
                .checks
                .as_deref()
                .is_some_and(|c| FAILED_CHECKS.contains(&c));
            if let Some(on) = item.head.as_deref()
                && item.state == "open"
                && settled
                && failed
                && !item.reviews.iter().any(|r| {
                    r.commit.as_deref() == Some(on) && VERDICT_STATES.contains(&r.state.as_str())
                })
            {
                let key = format!("checks_failed {reference} {on}");
                events.push(Event {
                    state: item.checks.clone(),
                    commit: item.head.clone(),
                    ..line(What::ChecksFailed, on.to_owned(), &item.url, key)
                });
            }
            if item.merged.is_some() {
                let key = format!("merged {reference}");
                events.push(line(What::Merged, String::new(), &item.url, key));
            } else if let Some(at) = item.closed.as_ref().filter(|_| item.state == "closed") {
                let key = format!("closed {reference} {at}");
                events.push(line(What::Closed, String::new(), &item.url, key));
            }
        }
    }
    if let Some(runs) = &diff.runs {
        for run in &runs.runs {
            if let Some(targets) = run_targets
                && !crate::runs::dispatch_run_title(&run.title)
                    .is_some_and(|(_, repo, _)| targets.contains(&repo.to_ascii_lowercase()))
            {
                continue;
            }
            events.push(Event {
                item: format!("{} run {}", runs.repository, run.id),
                change: What::RunEnded,
                detail: format!("{}: {}", run.conclusion, run.title),
                url: run.url.clone(),
                state: Some(run.conclusion.clone()),
                key: format!("{RUNS_PART} run {} {}", run.id, run.attempt),
                ..Event::default()
            });
        }
    }
    events
}

/// One read: the lines not printed before, and how long to wait before the
/// next. Each part of `scope` is read on its own ([module docs](self)); a
/// part that fails, but for a rejected token or a rate limit, which fail
/// the read, is reported on stderr and left as it was, to be read again
/// next time.
fn step<C: Rest + Transport>(
    client: &C,
    scope: &Scope,
    state: &mut State,
    now: OffsetDateTime,
    run_targets: Option<&BTreeSet<String>>,
    mut health: Option<&mut ReadHealth>,
) -> Result<(Vec<Event>, Duration)> {
    let one = |repositories, runs| Scope {
        repositories,
        operator: scope.operator.clone(),
        runs,
        review_commits: true,
    };
    let mut parts: Vec<(String, Scope)> = scope
        .repositories
        .iter()
        .map(|r| (r.name.to_ascii_lowercase(), one(vec![r.clone()], None)))
        .collect();
    if let Some(workflow) = &scope.runs {
        parts.push((RUNS_PART.to_owned(), one(vec![], Some(workflow.clone()))));
    }
    // Forget each line once no window of its part, as the state has it
    // before this read, can list its change again: the line was printed at
    // most SKEW before the change's time on the forge's clock.
    let windows = parts
        .iter()
        .map(|(part, _)| {
            let mark = match part.as_str() {
                RUNS_PART => state.changes.runs.clone(),
                name => state.changes.repositories.get(name).cloned(),
            };
            let start = diff::window(&mut mark.unwrap_or_default(), part, now)?;
            Ok((part.clone(), format_time(parse_time(&start)? - SKEW)?))
        })
        .collect::<Result<BTreeMap<_, _>>>();
    if let Some(health) = &mut health {
        health.observe(STATE_PART, windows.is_ok());
    }
    let windows = windows?;
    // A part out of scope keeps its lines as long as it keeps its watermark,
    // so that coming back into scope does not print them again.
    state.reported.retain(|key, at| {
        let part = key.split_once(' ').map_or("", |(part, _)| part);
        match windows.get(part) {
            Some(forget) => *at >= *forget,
            None if part == RUNS_PART => state.changes.runs.is_some(),
            None => state.changes.repositories.contains_key(part),
        }
    });
    let sent_before = client.network_requests();
    let charged = Charged {
        inner: client,
        charged: Cell::new(0),
    };
    let mut fresh = vec![];
    for (part, scope) in &parts {
        let mut changes = state.changes.clone();
        let read = diff::read(&charged, scope, &mut changes, now);
        if let Some(health) = &mut health {
            health.observe(part, read.is_ok());
        }
        let diff = match read {
            Ok(diff) => diff,
            // Reading the other parts under a rate limit would only be
            // refused too, and GitHub may answer more with a longer one.
            Err(error) if error.is::<AuthenticationRequired>() || error.is::<RateLimited>() => {
                return Err(error);
            }
            Err(error) => {
                eprintln!("watch: {part}: {error:#}");
                continue;
            }
        };
        let listed = diff.repositories.iter().any(|r| !r.items.is_empty())
            || diff.runs.as_ref().is_some_and(|r| !r.runs.is_empty());
        if listed {
            diff.commit(&mut changes);
        }
        state.changes = changes;
        for event in events(&diff, run_targets) {
            if !state.reported.contains_key(&event.key) {
                state.reported.insert(event.key.clone(), diff.now.clone());
                fresh.push(event);
            }
        }
    }
    // What the transport sent, retries and 304s included, where it counts
    // them; otherwise what GitHub charged.
    let sent = match (sent_before, client.network_requests()) {
        (Some(before), Some(after)) => after.saturating_sub(before),
        _ => charged.charged.get(),
    };
    Ok((fresh, pace(sent)))
}

/// Counts the requests GitHub charges: every GraphQL request, and every
/// GET it did not answer 304, failed reads' included. The pacing's fallback
/// for a transport that does not count what it sent.
struct Charged<'a, C> {
    inner: &'a C,
    charged: Cell<usize>,
}

impl<C: Rest> Rest for Charged<'_, C> {
    fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<RestResponse> {
        let response = self.inner.get(url, validator);
        if !response.as_ref().is_ok_and(|r| r.status == 304) {
            self.charged.set(self.charged.get() + 1);
        }
        response
    }

    fn send(&self, method: &str, url: &str, _: &Value) -> Result<(u16, Value)> {
        bail!("watch is read-only, and does not {method} {url}")
    }
}

impl<C: Transport> Transport for Charged<'_, C> {
    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        self.charged.set(self.charged.get() + 1);
        self.inner.graphql(query, variables)
    }
}

/// The wait after a read that sent `sent` requests.
fn pace(sent: usize) -> Duration {
    let seconds = (sent as u64).saturating_mul(3600) / HOURLY_BUDGET;
    Duration::from_secs(seconds).max(MIN_INTERVAL)
}

#[derive(Default)]
pub struct Options<'a> {
    pub once: bool,
    pub status: bool,
    /// Lower-case repositories to match against dispatch run targets, or all
    /// runs if absent. The repository reads themselves are set by `Scope`.
    pub run_targets: Option<&'a BTreeSet<String>>,
}

/// Read until `wait` says to stop, or with `once` until a read has activity.
/// `publish` prints status and activity lines and saves state if supplied.
/// Aborted reads can publish opt-in status but never save state. A publication
/// failure or rejected token ends the loop. Other aborted reads wait
/// [`FAILURE_WAIT`] and retry from the state before the failed read.
pub fn run<C: Rest + Transport>(
    client: &C,
    scope: &Scope,
    state: &mut State,
    options: Options<'_>,
    now: impl Fn() -> OffsetDateTime,
    mut wait: impl FnMut(Duration) -> bool,
    mut publish: impl FnMut(&[Status], &[Event], Option<&State>) -> Result<()>,
) -> Result<()> {
    let mut health = options.status.then(ReadHealth::default);
    loop {
        let mut next = state.clone();
        let read = step(
            client,
            scope,
            &mut next,
            now(),
            options.run_targets,
            health.as_mut(),
        );
        let status = health
            .as_mut()
            .map_or_else(Vec::new, |health| std::mem::take(&mut health.lines));
        let delay = match read {
            Ok((events, delay)) => {
                publish(&status, &events, Some(&next))?;
                *state = next;
                if options.once && !events.is_empty() {
                    return Ok(());
                }
                delay
            }
            Err(error) if error.is::<AuthenticationRequired>() => {
                if !status.is_empty()
                    && let Err(output) = publish(&status, &[], None)
                {
                    eprintln!("watch: {output:#}");
                }
                return Err(error);
            }
            Err(error) => {
                eprintln!("watch: {error:#}");
                if !status.is_empty() {
                    publish(&status, &[], None)?;
                }
                FAILURE_WAIT
            }
        };
        if !wait(delay) {
            return Ok(());
        }
    }
}

/// A client that only reads: every write and every GraphQL operation but a
/// query is refused, whatever its caller asks.
pub struct ReadOnly<C>(pub C);

impl<C: Rest> Rest for ReadOnly<C> {
    fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<RestResponse> {
        self.0.get(url, validator)
    }

    fn network_requests(&self) -> Option<usize> {
        self.0.network_requests()
    }

    /// A GET too, such as the poll's read of a run's artifact in a brief.
    fn download(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
        self.0.download(url, limit)
    }

    fn send(&self, method: &str, url: &str, _: &Value) -> Result<(u16, Value)> {
        bail!("watch is read-only, and does not {method} {url}")
    }
}

impl<C: Transport> Transport for ReadOnly<C> {
    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        ensure!(
            query.trim_start().starts_with("query"),
            "watch is read-only, and sends GraphQL queries only"
        );
        self.0.graphql(query, variables)
    }
}

#[cfg(test)]
mod tests;
