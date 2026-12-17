//! `agent-board watch`: read GitHub's notifications listing in a loop and
//! print each thread a notification-driven pass would wake for, with how
//! long after the thread's update it was seen, to measure GitHub's delivery
//! delay (agent-board#1434).
//!
//! Read only by construction: the loop reaches the forge only through
//! [`Notifications`], whose one method is a GET of a fixed URL, and the live
//! implementation ([`crate::github::NotificationsReader`]) owns its client,
//! so no write is reachable from here. Unlike the poll's intake
//! ([`crate::poll::notify`]), it marks no thread read.
//!
//! Every read is the same URL, revalidated with `If-None-Match`: in
//! agent-board#1434's testing GitHub answered a match 304 without charging
//! the rate limit, where `If-Modified-Since` was answered 200 and charged,
//! and a `since=` that moves each read never matches.
//!
//! With `--config`, `watch` reads the changes diff instead ([`changes`]).
use crate::github::AuthenticationRequired;
use crate::poll::notify::subject;
use anyhow::{Context, Result};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Write;
use std::time::Duration;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

/// The one URL read, under the API root: the first page of unread threads,
/// newest updated first. It never changes, so its ETag can match.
pub const NOTIFICATIONS_PATH: &str = "notifications?per_page=50";

/// The wait between reads until GitHub sends `X-Poll-Interval`.
pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(60);

/// A zero `X-Poll-Interval` must not spin the loop.
const MIN_INTERVAL: Duration = Duration::from_secs(10);

/// Cap locally added backoff, never a minimum set by the server.
const MAX_BACKOFF: Duration = Duration::from_secs(60 * 60);

/// Failures past this many in a row stop doubling the wait.
const MAX_DOUBLINGS: u32 = 5;

/// One answer to a read of [`NOTIFICATIONS_PATH`].
pub struct Reply {
    /// 200, 304, or any other status, which the loop backs off from.
    pub status: u16,
    pub etag: Option<String>,
    /// `X-Poll-Interval`, in seconds.
    pub poll_interval: Option<u64>,
    /// How long a rate-limit refusal asks to wait.
    pub retry_after: Option<Duration>,
    /// The listing, with a 200.
    pub body: Value,
}

/// All the forge `watch` can reach.
pub trait Notifications {
    /// GET [`NOTIFICATIONS_PATH`], with `If-None-Match: etag` when given.
    fn read(&self, etag: Option<&str>) -> Result<Reply>;
}

/// The loop's state between reads.
struct Watch {
    etag: Option<String>,
    /// Each thread of the last listing read, by id, with its `updated_at`.
    seen: BTreeMap<String, String>,
    interval: Duration,
    failures: u32,
}

/// Read until `wait` says to stop, printing one line a wake to `out`:
/// the item, the reason and the seconds since the thread's update, tab
/// separated. The first listing's unread threads all print, however old,
/// and only the first page's: more than a page of updates between reads
/// loses the oldest. `wait` sleeps for its argument and returns false to
/// stop. A rejected token or a failed write to `out` (a closed pipe) ends
/// the loop with an error; any other failure backs off and reads again.
pub fn run(
    source: &impl Notifications,
    now: impl Fn() -> OffsetDateTime,
    mut wait: impl FnMut(Duration) -> bool,
    out: &mut impl Write,
) -> Result<()> {
    let mut watch = Watch {
        etag: None,
        seen: BTreeMap::new(),
        interval: DEFAULT_INTERVAL,
        failures: 0,
    };
    loop {
        let read = source.read(watch.etag.as_deref());
        let delay = match read.and_then(|reply| watch.observe(reply, now())) {
            Ok((delay, wakes)) => {
                for wake in wakes {
                    writeln!(out, "{wake}").context("write a wake")?;
                }
                out.flush().context("write a wake")?;
                delay
            }
            Err(error) if error.is::<AuthenticationRequired>() => return Err(error),
            Err(error) => {
                eprintln!("watch: {error:#}");
                watch.backoff(None)
            }
        };
        if !wait(delay) {
            return Ok(());
        }
    }
}

impl Watch {
    /// How long to wait before the next read, and `reply`'s wakes.
    fn observe(&mut self, reply: Reply, now: OffsetDateTime) -> Result<(Duration, Vec<String>)> {
        if let Some(seconds) = reply.poll_interval {
            self.interval = Duration::from_secs(seconds).max(MIN_INTERVAL);
        }
        let wakes = match reply.status {
            304 => Vec::new(),
            200 => {
                let wakes = self.wake(&reply.body, now)?;
                self.etag = reply.etag;
                wakes
            }
            status => {
                eprintln!(
                    "watch: GET notifications: GitHub HTTP status {status}: {}",
                    plain(&reply.body["message"])
                );
                return Ok((self.backoff(reply.retry_after), Vec::new()));
            }
        };
        self.failures = 0;
        Ok((self.interval, wakes))
    }

    /// The wait after one more failure: the interval doubled for each in a
    /// row, or longer if GitHub asks.
    fn backoff(&mut self, asked: Option<Duration>) -> Duration {
        self.failures = (self.failures + 1).min(MAX_DOUBLINGS);
        self.interval
            .saturating_mul(2u32.pow(self.failures))
            .min(MAX_BACKOFF)
            .max(self.interval)
            .max(asked.unwrap_or_default())
    }

    /// The lines of the threads of `body` new or updated since the last
    /// listing, oldest first.
    fn wake(&mut self, body: &Value, now: OffsetDateTime) -> Result<Vec<String>> {
        let threads = body.as_array().context("notifications: not a list")?;
        let mut seen = BTreeMap::new();
        let mut wakes = Vec::new();
        for thread in threads {
            let (Some(id), Some(updated)) = (thread["id"].as_str(), thread["updated_at"].as_str())
            else {
                continue;
            };
            if self.seen.get(id).map(String::as_str) != Some(updated) {
                wakes.push((updated, id, thread));
            }
            seen.insert(id.to_owned(), updated.to_owned());
        }
        wakes.sort_by_key(|&(updated, id, _)| (updated, id));
        let lines = wakes.into_iter().map(|(updated, _, thread)| {
            let item = match subject(thread) {
                Some((repository, number)) => format!("{repository}#{number}"),
                None => format!(
                    "{} {}",
                    plain(&thread["repository"]["full_name"]),
                    plain(&thread["subject"]["type"])
                ),
            };
            let delay = OffsetDateTime::parse(updated, &Rfc3339)
                .map_or("?".into(), |at| format!("{}s", (now - at).whole_seconds()));
            format!("{item}\t{}\t{delay}", plain(&thread["reason"]))
        });
        let lines = lines.collect();
        self.seen = seen;
        Ok(lines)
    }
}

/// A listing's text without control characters, which could steer the
/// terminal or split the line.
pub(crate) fn plain(value: &Value) -> String {
    plain_text(value.as_str().unwrap_or("?"))
}

/// `text` without control characters.
fn plain_text(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

pub mod changes;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::API_ROOT;
    use anyhow::anyhow;
    use serde_json::json;
    use std::cell::RefCell;
    use std::collections::VecDeque;

    fn now() -> OffsetDateTime {
        OffsetDateTime::parse("2026-12-17T12:00:00Z", &Rfc3339).unwrap()
    }

    /// Replies in order, recording the ETag each read sent.
    struct Script {
        replies: RefCell<VecDeque<Result<Reply>>>,
        sent: RefCell<Vec<Option<String>>>,
    }

    impl Notifications for Script {
        fn read(&self, etag: Option<&str>) -> Result<Reply> {
            self.sent.borrow_mut().push(etag.map(str::to_owned));
            self.replies
                .borrow_mut()
                .pop_front()
                .expect("a read past the script")
        }
    }

    fn reply(status: u16, etag: Option<&str>, interval: Option<u64>, body: Value) -> Result<Reply> {
        Ok(Reply {
            status,
            etag: etag.map(str::to_owned),
            poll_interval: interval,
            retry_after: None,
            body,
        })
    }

    fn listing(threads: &[(&str, &str, u64, &str)]) -> Value {
        threads
            .iter()
            .map(|&(id, updated, number, reason)| {
                json!({"id": id, "updated_at": updated, "reason": reason,
                    "repository": {"full_name": "o/r"},
                    "subject": {"type": "Issue",
                        "url": format!("{API_ROOT}repos/o/r/issues/{number}")}})
            })
            .collect()
    }

    fn unchanged() -> Result<Reply> {
        reply(304, None, None, Value::Null)
    }

    #[test]
    fn watch_table() {
        let refused = Reply {
            retry_after: Some(Duration::from_secs(900)),
            ..reply(403, None, None, Value::Null).unwrap()
        };
        let release = json!([{"id": "9", "updated_at": "2026-12-17T11:00:00Z",
            "reason": "subscribed\u{1b}[2J", "repository": {"full_name": "o/r"},
            "subject": {"type": "Release", "url": null}}]);
        let long_retry = Reply {
            retry_after: Some(Duration::from_secs(7_200)),
            ..reply(429, None, None, Value::Null).unwrap()
        };
        type Case = (
            &'static str,
            Vec<Result<Reply>>,
            Vec<Option<&'static str>>,
            Vec<u64>,
            &'static str,
        );
        let cases: Vec<Case> = vec![
            (
                "the first listing prints oldest first; a 304 prints nothing; an update prints again",
                vec![
                    reply(
                        200,
                        Some("a"),
                        None,
                        listing(&[
                            ("2", "2026-12-17T11:59:30Z", 2, "mention"),
                            ("1", "2026-12-17T11:58:00Z", 1, "review_requested"),
                        ]),
                    ),
                    unchanged(),
                    reply(
                        200,
                        Some("b"),
                        Some(120),
                        listing(&[
                            ("1", "2026-12-17T11:59:55Z", 1, "comment"),
                            ("2", "2026-12-17T11:59:30Z", 2, "mention"),
                        ]),
                    ),
                ],
                vec![None, Some("a"), Some("a")],
                vec![60, 60, 120],
                "o/r#1\treview_requested\t120s\no/r#2\tmention\t30s\no/r#1\tcomment\t5s\n",
            ),
            (
                "failures double the wait, a rate limit's ask lengthens it, success resets it",
                vec![
                    reply(500, None, None, Value::Null),
                    Err(anyhow!("transport")),
                    Ok(refused),
                    reply(200, Some("a"), None, json!({"message": "not a list"})),
                    reply(200, Some("b"), None, json!([])),
                    unchanged(),
                ],
                vec![None, None, None, None, None, Some("b")],
                vec![120, 240, 900, 960, 60, 60],
                "",
            ),
            (
                "only local backoff has an upper bound",
                vec![
                    reply(304, None, Some(0), Value::Null),
                    reply(304, None, Some(3_000), Value::Null),
                    reply(502, None, None, Value::Null),
                    Ok(long_retry),
                    reply(304, None, Some(86_400), Value::Null),
                    reply(502, None, None, Value::Null),
                ],
                vec![None; 6],
                vec![10, 3_000, 3_600, 7_200, 86_400, 86_400],
                "",
            ),
            (
                "another subject prints its repository and type, without control characters",
                vec![reply(200, None, None, release)],
                vec![None],
                vec![60],
                "o/r Release\tsubscribed[2J\t3600s\n",
            ),
        ];
        for (name, replies, sent, delays, printed) in cases {
            let script = Script {
                replies: RefCell::new(replies.into()),
                sent: RefCell::default(),
            };
            let mut waited = Vec::new();
            let mut out = Vec::new();
            let wait = |delay: Duration| {
                waited.push(delay.as_secs());
                !script.replies.borrow().is_empty()
            };
            run(&script, now, wait, &mut out).unwrap();
            let sent: Vec<_> = sent.into_iter().map(|e| e.map(str::to_owned)).collect();
            assert_eq!(*script.sent.borrow(), sent, "{name}");
            assert_eq!(waited, delays, "{name}");
            assert_eq!(String::from_utf8(out).unwrap(), printed, "{name}");
        }
    }

    /// Output whose reader has gone, as a closed pipe.
    struct Closed;

    impl Write for Closed {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
    }

    #[test]
    fn a_rejected_token_or_closed_output_ends_the_watch() {
        let wake = listing(&[("1", "2026-12-17T11:59:00Z", 1, "mention")]);
        for (reply, expected) in [
            (
                Err(anyhow::Error::from(AuthenticationRequired)),
                "authentication required",
            ),
            (reply(200, None, None, wake), "write a wake"),
        ] {
            let script = Script {
                replies: RefCell::new(VecDeque::from([reply])),
                sent: RefCell::default(),
            };
            // A loop that went on would read past the script.
            let error = run(&script, now, |_| true, &mut Closed).unwrap_err();
            assert!(format!("{error:#}").contains(expected), "{error:#}");
        }
    }
}
