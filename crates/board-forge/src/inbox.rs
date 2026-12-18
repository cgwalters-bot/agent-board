//! The bot's account-wide inbox: comments by the operator and mentions of
//! the bot, including in private repositories the token can see.
//!
//! One GET of [`INBOX_PATH`] a wake, conditional on the last listing's
//! `ETag` and `Last-Modified`: GitHub answers an unchanged inbox 304, so a
//! quiet wake costs that one request (in agent-board#1434's testing only
//! the `ETag` matched). The next wake waits GitHub's `X-Poll-Interval`, on
//! a schedule of its own. Each issue or pull request thread updated
//! in the window costs one more GET, of its latest
//! comment, which is all a thread names: two comments between wakes print
//! the later one only, and more than a page of threads loses the oldest.
//!
//! Read only: the listing includes read threads and marks none read, and
//! nothing else is sent. Inbox reads have their own request allowance and do
//! not retry in place.
use crate::changes::diff::{FIRST_WINDOW, SKEW};
use crate::changes::{format_time, parse_time};
use crate::github::{API_ROOT, AuthenticationRequired, is_github_login};
use crate::poll::comments::mentions;
use crate::poll::notify::subject;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::time::{Duration, Instant};
use time::OffsetDateTime;

/// The one URL read, under the API root: the first page of the token's
/// threads, read or not, newest updated first. It never changes, so its
/// validators can match.
pub const INBOX_PATH: &str = "notifications?all=true&per_page=50";

const PAGE_SIZE: usize = 50;
const MAX_COMMENT_READS: usize = 2;
const REQUEST_SPACING: Duration = Duration::from_secs(12); // 300 requests/hour
const DEFAULT_INTERVAL: Duration = Duration::from_secs(60);
const MIN_INTERVAL: Duration = Duration::from_secs(10);
const FAILURE_WAIT: Duration = Duration::from_secs(60);

/// Bound the whole optional read, not just each GET in a busy inbox.
const READ_TIME: Duration = Duration::from_secs(5);

/// One inbox GET's response, including conditional-read and pacing headers.
pub struct Reply {
    pub status: u16,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub poll_interval: Option<u64>,
    pub retry_after: Option<Duration>,
    pub body: Value,
}

/// One line of the watch-event protocol, from an inbox comment.
#[derive(Debug, Serialize)]
pub struct Event {
    schema: &'static str,
    item: String,
    change: &'static str,
    detail: String,
    url: String,
    by: String,
}

impl fmt::Display for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}\t{} {}\t{}",
            self.item, self.change, self.detail, self.url
        )
    }
}

/// What the inbox is read for.
#[derive(Clone, Debug)]
pub struct Logins {
    pub operator: String,
    pub bot: String,
}

/// The forge the inbox reader reaches independently of the retrying REST client.
pub trait Inbox {
    /// One GET of the listing or a comment, with no redirects or retries.
    /// HTTP refusals return as statuses, including their wait when given.
    fn get_once(&self, url: &str, validators: &[(&str, &str)], timeout: Duration) -> Result<Reply>;
}

/// The inbox's state between reads, saved separately from the diff's v1 state.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    /// The newest thread update read; the window starts [`SKEW`] before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    since: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_modified: Option<String>,
    /// Each thread in the window by id, with the update already read.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    threads: BTreeMap<String, String>,
    /// Each comment in the window already printed, by link, with its time.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    reported: BTreeMap<String, String>,
    /// Temporarily failed threads, oldest attempt first, after fresh threads.
    #[serde(default, skip_serializing_if = "VecDeque::is_empty")]
    retries: VecDeque<String>,
}

impl State {
    pub fn from_json(value: Value) -> Result<Self> {
        let state: Self = serde_json::from_value(value).context("inbox state")?;
        if let Some(since) = &state.since {
            parse_time(since).context("inbox state since")?;
        }
        Ok(state)
    }
}

/// Poll until `wait` says to stop, or `once` and a read printed activity.
/// Publish before advancing state, including on a partial read with progress.
pub fn run(
    client: &impl Inbox,
    logins: &Logins,
    mut state: State,
    once: bool,
    now: impl Fn() -> OffsetDateTime,
    mut wait: impl FnMut(Duration) -> bool,
    mut publish: impl FnMut(&[Event], Option<&State>) -> Result<()>,
) -> Result<()> {
    let who = client.get_once(&format!("{API_ROOT}user"), &[], READ_TIME)?;
    if who.status == 401 {
        return Err(AuthenticationRequired.into());
    }
    ensure!(
        who.status == 200,
        "cannot verify inbox token owner: GET user HTTP {}",
        who.status
    );
    ensure!(
        who.body["login"]
            .as_str()
            .is_some_and(|login| login.eq_ignore_ascii_case(&logins.bot)),
        "inbox needs a token for the configured bot ({})",
        logins.bot
    );
    let mut schedule = Schedule::default();
    loop {
        let mut next = state.clone();
        let mut comments_left = MAX_COMMENT_READS;
        let delay = match read(
            client,
            logins,
            &mut next,
            now(),
            &mut comments_left,
            &mut schedule,
        )? {
            Some(events) => {
                let save = next != state;
                if save || !events.is_empty() {
                    publish(&events, save.then_some(&next))?;
                    state = next;
                }
                if once && !events.is_empty() {
                    return Ok(());
                }
                Duration::ZERO
            }
            None => FAILURE_WAIT,
        };
        let requests = 1 + MAX_COMMENT_READS - comments_left;
        if !wait(
            schedule
                .next_wait()
                .max(REQUEST_SPACING * requests as u32)
                .max(delay),
        ) {
            return Ok(());
        }
    }
}

/// One read. A transient listing failure yields `None`; a truncated batch
/// saves progress but doesn't acknowledge the listing.
fn read(
    client: &impl Inbox,
    logins: &Logins,
    state: &mut State,
    now: OffsetDateTime,
    comments_left: &mut usize,
    schedule: &mut Schedule,
) -> Result<Option<Vec<Event>>> {
    let since = state.since.as_deref().map(parse_time).transpose()?;
    let start = since.map_or(now - FIRST_WINDOW, |since| since - SKEW);
    let validators: Vec<_> = [
        ("If-None-Match", &state.etag),
        ("If-Modified-Since", &state.last_modified),
    ]
    .into_iter()
    .filter_map(|(name, value)| Some((name, value.as_deref()?)))
    .collect();
    let url = format!("{API_ROOT}{INBOX_PATH}");
    let deadline = Instant::now() + READ_TIME;
    let reply = match client.get_once(&url, &validators, READ_TIME) {
        Ok(reply) => reply,
        Err(error) => {
            log_error(&error);
            return Ok(None);
        }
    };
    if let Some(seconds) = reply.poll_interval {
        schedule.interval = Duration::from_secs(seconds).max(MIN_INTERVAL);
    }
    if reply.status == 429 || reply.retry_after.is_some() {
        log_error(&schedule.defer("notifications", &reply));
        return Ok(None);
    }
    match reply.status {
        200 => {}
        304 => return Ok(Some(vec![])),
        401 => return Err(AuthenticationRequired.into()),
        403 | 404 => bail!(
            "inbox notifications HTTP {}; use the bot's classic personal access token with notifications or repo scope",
            reply.status
        ),
        status @ 500..=599 => {
            log_error(&anyhow::anyhow!("notifications HTTP {status}"));
            return Ok(None);
        }
        status => bail!("notifications HTTP {status}"),
    }
    let mut threads: Vec<_> = reply
        .body
        .as_array()
        .context("GET notifications: not a list")?
        .iter()
        .take(PAGE_SIZE)
        .rev()
        .collect();
    state
        .retries
        .retain(|id| threads.iter().any(|thread| thread["id"] == id.as_str()));
    // Read fresh threads oldest first, then retry failures in queue order.
    // A full batch of failures must not exhaust the next sweep's slots too.
    threads.sort_by_key(|thread| {
        state
            .retries
            .iter()
            .position(|id| thread["id"] == id.as_str())
            .map_or(0, |index| index + 1)
    });
    let mut newest = since.unwrap_or(start);
    let mut events = vec![];
    let mut truncated = false;
    for thread in threads {
        let id = thread["id"].as_str().unwrap_or_default();
        let updated = thread["updated_at"].as_str().unwrap_or_default();
        let at = parse_time(updated).with_context(|| format!("notification thread {id}"))?;
        if at < start || state.threads.get(id).is_some_and(|read| read == updated) {
            state.retries.retain(|pending| pending != id);
            newest = newest.max(at);
            continue;
        }
        let (Some((repository, number)), Some(url)) = (
            subject(thread),
            thread["subject"]["latest_comment_url"].as_str(),
        ) else {
            state.retries.retain(|pending| pending != id);
            newest = newest.max(at);
            continue;
        };
        if !comment_url(url, &repository) {
            state.retries.retain(|pending| pending != id);
            newest = newest.max(at);
            continue;
        }
        let timeout = deadline.saturating_duration_since(Instant::now());
        if *comments_left == 0 || timeout.is_zero() {
            truncated = true;
            break;
        }
        *comments_left -= 1;
        state.retries.retain(|pending| pending != id);
        let reply = match client.get_once(url, &[], timeout) {
            Ok(reply) => reply,
            Err(error) => {
                log_error(&error);
                state.retries.push_back(id.to_owned());
                continue;
            }
        };
        if reply.status == 429 || reply.retry_after.is_some() {
            log_error(&schedule.defer("comment", &reply));
            state.retries.push_back(id.to_owned());
            truncated = true;
            break;
        }
        let comment = match reply.status {
            200 => Some(reply.body),
            403 | 404 if thread["repository"]["private"] == true => {
                eprintln!(
                    "inbox: private comment unavailable (HTTP {}); it may have been deleted, or the token may lack repo access",
                    reply.status
                );
                // GitHub can hide a private comment behind 404. Don't commit
                // a validator or dedup entry that hides it after access is fixed.
                state.retries.push_back(id.to_owned());
                continue;
            }
            404 | 410 => None, // Deleted since.
            status @ 500..=599 => {
                log_error(&anyhow::anyhow!("comment HTTP {status}"));
                state.retries.push_back(id.to_owned());
                continue;
            }
            status => {
                log_error(&anyhow::anyhow!("comment HTTP {status}"));
                None
            }
        };
        newest = newest.max(at);
        state.threads.insert(id.to_owned(), updated.to_owned());
        let Some(comment) = comment else { continue };
        let link = comment["html_url"].as_str().unwrap_or_default();
        let author = comment["user"]["login"].as_str().unwrap_or_default();
        let created = comment["created_at"].as_str().unwrap_or_default();
        let Ok(created_at) = parse_time(created) else {
            log_error(&anyhow::anyhow!("invalid comment creation time"));
            continue;
        };
        if created_at < start
            || !link.starts_with("https://github.com/")
            || link.chars().any(char::is_whitespace)
            || link.chars().any(char::is_control)
            || !is_github_login(author.strip_suffix("[bot]").unwrap_or(author))
            || state.reported.contains_key(link)
            || is(author, &logins.bot)
        {
            continue;
        }
        let change = if is(author, &logins.operator) {
            "operator_comment"
        } else if mentions(comment["body"].as_str().unwrap_or_default(), &logins.bot) {
            "mention"
        } else {
            continue;
        };
        state.reported.insert(link.to_owned(), created.to_owned());
        events.push(Event {
            schema: crate::watch::changes::EVENT_SCHEMA,
            item: format!("{repository}#{number}"),
            change,
            detail: format!("by {author}"),
            url: link.to_owned(),
            by: author.to_owned(),
        });
    }
    if !truncated && state.retries.is_empty() {
        let forget = format_time(newest - SKEW)?;
        state.since = Some(format_time(newest)?);
        state.etag = reply.etag;
        state.last_modified = reply.last_modified;
        state.threads.retain(|_, at| *at >= forget);
        state.reported.retain(|_, at| *at >= forget);
    } else {
        // An unread comment can predate its thread update. Keep the read
        // window fixed, including across restart, until pending work clears.
        if since.is_none() {
            state.since = Some(format_time(start + SKEW)?);
        }
        // A conditional 304 must not hide the rest of a partially read page.
        state.etag = None;
        state.last_modified = None;
    }
    Ok(Some(events))
}

fn comment_url(url: &str, repository: &str) -> bool {
    let Some(path) = url.strip_prefix(&format!("{API_ROOT}repos/{repository}/")) else {
        return false;
    };
    path.strip_prefix("issues/comments/")
        .or_else(|| path.strip_prefix("pulls/comments/"))
        .is_some_and(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()))
}

fn log_error(error: &anyhow::Error) {
    let text = format!("{error:#}");
    eprintln!("inbox: {}", text.replace(char::is_control, " "));
}

struct Schedule {
    interval: Duration,
    defer_for: Duration,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            interval: DEFAULT_INTERVAL,
            defer_for: Duration::ZERO,
        }
    }
}

impl Schedule {
    fn defer(&mut self, what: &str, reply: &Reply) -> anyhow::Error {
        self.defer_for = reply.retry_after.unwrap_or(FAILURE_WAIT);
        anyhow::anyhow!(
            "{what} HTTP {}; deferring inbox for {}s",
            reply.status,
            self.interval.max(self.defer_for).as_secs()
        )
    }

    fn next_wait(&mut self) -> Duration {
        self.interval.max(std::mem::take(&mut self.defer_for))
    }
}

/// Whether `author` is the account `login` or its app, which comments as
/// `login[bot]`: GitHub names an app after an account only for its owner.
fn is(author: &str, login: &str) -> bool {
    let author = author.strip_suffix("[bot]").unwrap_or(author);
    author.eq_ignore_ascii_case(login)
}
