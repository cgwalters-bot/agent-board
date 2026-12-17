//! Opt-in, read-only pass measurements. Completed scheduler jobs, not the
//! enclosing workflows, determine pass outcomes. A hosted pass can report its
//! own confirmed dispatch receipts; otherwise the workflow listing shows
//! dispatches without attributing them. Only the previous health report is
//! used for comparison.
use super::signatures::REPORT_BYTES;
use super::*;
use crate::pass::{Report, holds::HoldKind};

pub const OPTION: &str = "effectiveness";
const SCHEMA: &str = "agent-board/pass-measurement/v2";
pub const LOG_PREFIX: &str = "pass measurement v1: ";
const WINDOWS: [(&str, i64); 2] = [("2h", 2 * HOUR_MS), ("24h", 24 * HOUR_MS)];
const STOP_LINKS: usize = 5;
const POOLS: usize = 5;
const POOL_LEN: usize = 40;
const OTHER: &str = "other";
const DEFAULT: &str = "default";
const METRICS: [&str; 4] = ["passes", "failed", "dispatches", "merged"];
const PARTS: [&str; 3] = ["skipped", "holds", "stops"];
const SKIP_REASONS: [(&str, &str); 13] = [
    ("labelled ", "labelled"),
    ("left to the operator", "left to the operator"),
    ("operator review", "operator review"),
    ("outside this pass's envelope", "outside the envelope"),
    ("handed over to ", "handed over"),
    ("explicit selection ", "explicit selection"),
    ("behind ", "behind its base"),
    ("too soon", "too soon"),
    ("request share spent", "request share spent"),
    ("closed since ", "closed"),
    ("auto-merge already on", "auto-merge on"),
    ("pull request author is not ", "author not followed"),
    ("plan ", "plan"),
];

type Counts = BTreeMap<String, u64>;

/// Only skip rows the pass emits: a PR/issue, an optional head, kind or
/// epic qualifier, then the action. Never scan the body of a decision.
fn skip_reason(line: &str) -> Option<&'static str> {
    let (target, rest) = line.split_once(' ')?;
    if let Some((repo, number)) = target.split_once('#') {
        if !word_repo(repo) || !digits(number) {
            return None;
        }
    } else if !word_repo(target) {
        return None;
    }
    let rest = if let Some(epic) = rest.strip_prefix("(epic ") {
        epic.split_once(") ")?.1
    } else if !rest.starts_with("skip: ") {
        let (word, tail) = rest.split_once(' ')?;
        if !word.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return None;
        }
        tail
    } else {
        rest
    };
    let reason = rest.strip_prefix("skip: ")?;
    Some(
        SKIP_REASONS
            .iter()
            .find(|(p, _)| reason.starts_with(p))
            .map_or(OTHER, |(_, name)| *name),
    )
}

/// The pass's own typed log record. A receipt counts only if it identifies a
/// run; if some starts (such as reruns) have no receipt, do not infer which
/// workflow dispatches were ours from a shared actor or nearby timestamps.
pub fn pass_log(report: &Report, run: u64, attempt: u64) -> Value {
    let mut skipped = Counts::new();
    for reason in report.lines.iter().filter_map(|l| skip_reason(l)) {
        *skipped.entry(reason.to_owned()).or_default() += 1;
    }
    let mut holds = Counts::new();
    for entry in &report.holds {
        *holds.entry(entry.hold.kind.name().to_owned()).or_default() += 1;
    }
    json!({"run": run, "attempt": attempt, "skipped": skipped, "holds": holds,
        "dispatches": report.confirmed_dispatch_pools()})
}

fn skip_name(name: &str) -> bool {
    name == OTHER || SKIP_REASONS.iter().any(|(_, n)| *n == name)
}

fn hold_name(name: &str) -> bool {
    serde_json::from_value::<HoldKind>(name.into()).is_ok_and(|kind| kind.name() == name)
}

pub(super) fn previous(report: Option<&[Value]>) -> Option<&Value> {
    let measurement = &report?.iter().find(|c| c["id"] == OPTION)?["measurement"];
    (measurement["schema"] == SCHEMA).then_some(measurement)
}

pub fn configured_pools(s: &Settings) -> BTreeSet<&str> {
    s.kind_pools
        .values()
        .map(String::as_str)
        .chain(s.agent.as_ref().map(|a| a.pool.as_str()))
        .chain(s.pace_overrides.iter().map(|o| o.pool.as_str()))
        .collect()
}

fn pool<'a>(name: &str, pools: &BTreeSet<&'a str>) -> &'a str {
    match name {
        DEFAULT => DEFAULT,
        _ => pools
            .get(name)
            .copied()
            .filter(|n| n.len() <= POOL_LEN)
            .unwrap_or(OTHER),
    }
}

fn bounded_pools(counts: Counts) -> Counts {
    let mut ranked: Vec<_> = counts.into_iter().collect();
    ranked.sort_by_key(|(name, count)| (std::cmp::Reverse(*count), name.clone()));
    let mut counts = Counts::new();
    for (i, (name, count)) in ranked.into_iter().enumerate() {
        *counts
            .entry(if i < POOLS { name } else { OTHER.to_owned() })
            .or_default() += count;
    }
    counts
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Passed,
    Failed,
    StartupFailure,
    Cancelled,
    NoPass,
    Pending,
}

struct Pass {
    at: Option<i64>,
    id: Option<u64>,
    outcome: Option<Outcome>,
    log: Option<Log>,
}

struct Log {
    skipped: Option<Counts>,
    holds: Option<Counts>,
    dispatches: Option<Counts>,
}

fn counts(v: &Value, known: impl Fn(&str) -> bool) -> Option<Counts> {
    v.as_object()?
        .iter()
        .map(|(reason, count)| known(reason).then_some((reason.clone(), count.as_u64()?)))
        .collect()
}

/// Pick the newest pass's sample independently of earlier unread logs. A
/// legacy log with a completed CLI summary supports skip rows, but lacks
/// typed hold and dispatch counts.
fn pass_log_read(text: &str, id: u64, attempt: Option<u64>) -> Log {
    let lines = text.lines().filter_map(log_line);
    let record = lines
        .clone()
        .filter_map(|l| l.strip_prefix(LOG_PREFIX))
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|v| v["run"] == id && attempt.is_some_and(|a| v["attempt"] == a));
    let skipped = if let Some(record) = &record {
        counts(&record["skipped"], skip_name)
    } else if lines.clone().any(|l| l.starts_with("summary: dispatched ")) {
        let mut counts = Counts::new();
        for reason in lines.filter_map(skip_reason) {
            *counts.entry(reason.to_owned()).or_default() += 1;
        }
        Some(counts)
    } else {
        None
    };
    Log {
        skipped,
        holds: record.as_ref().and_then(|v| counts(&v["holds"], hold_name)),
        dispatches: record
            .as_ref()
            .and_then(|v| counts(&v["dispatches"], |_| true)),
    }
}

fn report_reasons(
    current: Option<&Counts>,
    run: Option<&str>,
    last: &Value,
    known: fn(&str) -> bool,
) -> Value {
    let before = counts(&last["counts"], known);
    let keys: BTreeSet<_> = current
        .into_iter()
        .flatten()
        .map(|(k, _)| k)
        .chain(
            before
                .iter()
                .flatten()
                .filter(|(_, n)| **n > 0)
                .map(|(k, _)| k),
        )
        .collect();
    let count = |m: Option<&Counts>, key: &str| m.map(|m| m.get(key).copied().unwrap_or(0));
    let mut counts = serde_json::Map::new();
    let mut change = serde_json::Map::new();
    for key in keys {
        let now = count(current, key);
        let then = count(before.as_ref(), key);
        let delta = now
            .zip(then)
            .and_then(|(n, b)| i64::try_from(n as i128 - b as i128).ok());
        counts.insert(key.clone(), json!(now));
        change.insert(key.clone(), json!(delta));
    }
    json!({"run": run, "counts": current.map(|_| counts), "change": change})
}

/// Typed run or PR links only; do not carry API URLs or log prose into the
/// report or task. Also bounds the longest possible example.
fn link(repo: &str, route: &str, id: u64) -> Option<String> {
    let (owner, name) = repo.split_once('/')?;
    (crate::poll::validate_repository(repo).is_ok()
        && owner.len() <= 39
        && name.len() <= 100
        && id > 0)
        .then(|| format!("https://github.com/{repo}/{route}/{id}"))
}

fn typed_link(url: &Value, route: &str) -> Option<String> {
    let path = url.as_str()?.strip_prefix("https://github.com/")?;
    let (repo, id) = path.rsplit_once(&format!("/{route}/"))?;
    link(repo, route, id.parse().ok()?)
}

impl Collector<'_> {
    fn pass_outcome(&self, run: &Value, scheduler: Option<&str>) -> Option<(Outcome, Option<u64>)> {
        if run["conclusion"] == "startup_failure" {
            return Some((Outcome::StartupFailure, None));
        }
        let (id, scheduler) = (run["id"].as_u64()?, scheduler?);
        let jobs = self
            .cached_get(&format!(
                "{}/actions/runs/{id}/jobs?per_page=100",
                self.root
            ))
            .ok()?;
        let rows = jobs["jobs"].as_array()?;
        let mut named = rows.iter().filter(|j| j["name"] == scheduler);
        let row = named.next();
        if named.next().is_some() || jobs["total_count"].as_u64()? != rows.len() as u64 {
            return None;
        }
        let Some(job) = row else {
            return Some((
                if run["status"] == "completed" {
                    Outcome::NoPass
                } else {
                    Outcome::Pending
                },
                None,
            ));
        };
        let outcome = match job["conclusion"].as_str() {
            Some("success") => Outcome::Passed,
            Some(c) if FAILED.contains(&c) => Outcome::Failed,
            Some("skipped") => Outcome::NoPass,
            // A run cancelled in the concurrency queue did not enter the
            // scheduler. A cancelled job with steps may already have started
            // work, so it prevents complete dispatch attribution.
            Some("cancelled") if job["steps"].as_array().is_some_and(Vec::is_empty) => {
                Outcome::NoPass
            }
            Some("cancelled") => Outcome::Cancelled,
            None if job["conclusion"].is_null()
                && run["status"] != "completed"
                && job["status"] != "completed" =>
            {
                Outcome::Pending
            }
            _ => return None,
        };
        Some((
            outcome,
            job["id"].as_u64().filter(|_| {
                matches!(
                    outcome,
                    Outcome::Passed | Outcome::Failed | Outcome::Cancelled
                )
            }),
        ))
    }

    /// Keep a prefix on a failed later page so a complete 2h window can
    /// still be measured. GitHub returns these runs newest first.
    fn measurement_runs(&self, path: &str, since: i64) -> (Vec<Value>, Option<i64>) {
        let mut runs = Vec::new();
        let mut covered = None;
        for page in 1..=self.s.limits.max_pages {
            let Ok(rows) = self.list(&format!("{path}&page={page}"), true) else {
                break;
            };
            let full = rows.len() as u64 >= self.s.limits.page_size;
            if full {
                covered = rows
                    .last()
                    .and_then(|r| millis(&r["created_at"]))
                    .map(|at| at.saturating_add(1));
            } else {
                covered = Some(since);
            }
            runs.extend(rows);
            if !full {
                break;
            }
        }
        runs.sort_by_key(|r| std::cmp::Reverse(millis(&r["created_at"])));
        let mut seen = BTreeSet::new();
        runs.retain(|r| r["id"].as_u64().is_none_or(|id| seen.insert(id)));
        (runs, covered)
    }

    fn measured_passes(&self) -> (Vec<Pass>, Option<i64>) {
        let since = self.now - WINDOWS[1].1;
        let path = format!(
            "{}/actions/workflows/{}/runs?branch={}&created={}",
            self.root,
            self.s.poll_workflow,
            self.branch,
            encode(&format!(">={}", iso(since)))
        );
        let (runs, covered) = self.measurement_runs(&path, since);
        let jobs: Vec<_> = runs
            .iter()
            .map(|run| self.pass_outcome(run, self.s.scheduler_job.as_deref()))
            .collect();
        let passes = runs
            .into_iter()
            .zip(jobs)
            .map(|(run, read)| {
                let id = run["id"].as_u64();
                let at = millis(&run["created_at"]);
                let log = read.and_then(|(_, job)| {
                    let path = format!("{}/actions/jobs/{}/logs", self.root, job?);
                    let log = self
                        .api
                        .download(&path, self.s.limits.max_download_bytes)
                        .ok()?;
                    let text = strip_colours(std::str::from_utf8(&log).ok()?);
                    Some(pass_log_read(&text, id?, run["run_attempt"].as_u64()))
                });
                Pass {
                    id,
                    at,
                    outcome: read.map(|(o, _)| o),
                    log,
                }
            })
            .collect();
        (passes, covered)
    }

    fn stopped_pulls(&self) -> Value {
        let mut stopped = BTreeSet::new();
        let mut complete = true;
        for repo in &self.s.follow {
            let Ok(page) = self.open_pull_page(repo) else {
                complete = false;
                continue;
            };
            complete &= page["pageInfo"]["hasNextPage"] == false;
            let Some(pulls) = page["nodes"].as_array() else {
                complete = false;
                continue;
            };
            for pull in pulls {
                let Some(author) = pull["author"]["login"].as_str() else {
                    complete = false;
                    continue;
                };
                if !author.eq_ignore_ascii_case(&self.s.bot) {
                    continue;
                }
                let Some(nodes) = pull["comments"]["nodes"].as_array() else {
                    complete = false;
                    continue;
                };
                if nodes.iter().any(|n| {
                    n["databaseId"].as_u64().is_none()
                        || !n["body"].is_string()
                        || !n["author"]["login"].is_string()
                }) {
                    complete = false;
                }
                let comments: Vec<_> = nodes
                    .iter()
                    .map(|c| json!({"id": c["databaseId"], "body": c["body"], "user": c["author"]}))
                    .collect();
                let marker = crate::poll::find_marker(&comments, &self.s.bot);
                if marker.stopped {
                    match pull["number"]
                        .as_u64()
                        .and_then(|id| link(repo, "pull", id))
                    {
                        Some(url) => {
                            stopped.insert(url);
                        }
                        None => complete = false,
                    }
                } else if marker.id.is_none()
                    && pull["comments"]["totalCount"].as_u64() != Some(nodes.len() as u64)
                {
                    // The most recent marker may be older than the sample.
                    complete = false;
                }
            }
        }
        json!({"count": complete.then_some(stopped.len()), "omitted": stopped.len().saturating_sub(STOP_LINKS),
            "pulls": stopped.into_iter().take(STOP_LINKS).collect::<Vec<_>>()})
    }

    /// Share pages with the queue checks, but keep each window's coverage
    /// separate so an unread later page need not hide the short window.
    fn merged(&self) -> [Option<usize>; WINDOWS.len()] {
        let since = WINDOWS.map(|(_, span)| self.now - span);
        let mut totals = [Some(0); WINDOWS.len()];
        for repo in &self.s.follow {
            let mut counts = [0; WINDOWS.len()];
            let mut covered = [false; WINDOWS.len()];
            let mut valid = [true; WINDOWS.len()];
            let mut after = Value::Null;
            for _ in 0..self.s.limits.max_pages {
                let Ok(page) = self.recent_pull_page(repo, &after) else {
                    break;
                };
                let Some(nodes) = page["nodes"].as_array() else {
                    break;
                };
                for pull in nodes {
                    let Some(at) = millis(&pull["updatedAt"]) else {
                        for (valid, covered) in valid.iter_mut().zip(covered) {
                            *valid &= covered;
                        }
                        continue;
                    };
                    for (i, since) in since.into_iter().enumerate() {
                        if covered[i] {
                            continue;
                        }
                        if at < since {
                            covered[i] = true;
                            continue;
                        }
                        match pull.get("mergedAt") {
                            Some(Value::Null) => {}
                            Some(t) => match millis(t) {
                                Some(at) => {
                                    counts[i] += usize::from((since..=self.now).contains(&at))
                                }
                                None => valid[i] = false,
                            },
                            _ => valid[i] = false,
                        }
                    }
                }
                if page["pageInfo"]["hasNextPage"] == false {
                    covered.fill(true);
                }
                let next = &page["pageInfo"]["endCursor"];
                if covered.iter().all(|b| *b) || !next.is_string() || after == *next {
                    break;
                }
                after = next.clone();
            }
            for i in 0..WINDOWS.len() {
                totals[i] = totals[i]
                    .filter(|_| covered[i] && valid[i])
                    .map(|n| n + counts[i]);
            }
        }
        totals
    }

    pub(super) fn effectiveness(&self, last: Option<&Value>) -> Result<Value> {
        // These lists are also used by the ordinary checks and may be cached.
        let stops = self.stopped_pulls();
        let merges = self.merged();
        let (passes, covered) = self.measured_passes();
        let newest = passes
            .iter()
            .find(|p| !matches!(p.outcome, Some(Outcome::NoPass | Outcome::Pending)));
        let run = newest.and_then(|p| link(&self.s.dispatch_repo, "actions/runs", p.id?));
        let log = newest.and_then(|p| p.log.as_ref());
        let skipped = report_reasons(
            log.and_then(|l| l.skipped.as_ref()),
            run.as_deref(),
            &last.unwrap_or(&Value::Null)["skipped"],
            skip_name,
        );
        let holds = report_reasons(
            log.and_then(|l| l.holds.as_ref()),
            run.as_deref(),
            &last.unwrap_or(&Value::Null)["holds"],
            hold_name,
        );
        let pools = configured_pools(self.s);
        let mut fallback = None;
        let mut incomplete = vec![];
        let mut windows = serde_json::Map::new();
        for ((name, span), merged) in WINDOWS.into_iter().zip(merges) {
            let since = self.now - span;
            let relevant: Vec<_> = passes
                .iter()
                .filter(|p| p.at.is_none_or(|at| (since..=self.now).contains(&at)))
                .collect();
            let whole = covered.is_some_and(|at| at <= since)
                && relevant
                    .iter()
                    .all(|p| p.at.is_some() && p.outcome.is_some());
            let failed = whole.then(|| {
                relevant
                    .iter()
                    .filter(|p| {
                        matches!(p.outcome, Some(Outcome::Failed | Outcome::StartupFailure))
                    })
                    .count()
            });
            let ran = failed.map(|n| {
                n + relevant
                    .iter()
                    .filter(|p| matches!(p.outcome, Some(Outcome::Passed | Outcome::Cancelled)))
                    .count()
            });
            let from_pass = if whole {
                pass_dispatches(&relevant, &pools)
            } else {
                None
            };
            let (dispatches, by_pool) = match from_pass {
                Some(ref counts) => (
                    counts.values().try_fold(0u64, |a, b| a.checked_add(*b)),
                    Some(counts.clone()),
                ),
                None => {
                    let (runs, covered) = fallback.get_or_insert_with(|| {
                        let day = self.now - WINDOWS[1].1;
                        let path = format!(
                            "{}/actions/workflows/{}/runs?created={}",
                            self.root,
                            self.s.dispatch_workflow,
                            encode(&format!(">={}", iso(day)))
                        );
                        self.measurement_runs(&path, day)
                    });
                    if covered.is_some_and(|at| at <= since) {
                        dispatches(runs, &pools, since, self.now)
                    } else {
                        (None, None)
                    }
                }
            };
            let window = json!({"passes": ran, "failed": failed, "dispatches": dispatches,
                "pass_attributed": from_pass.is_some(), "pools": by_pool, "merged": merged});
            for metric in METRICS.into_iter().chain(["pools"]) {
                if window[metric].is_null() {
                    incomplete.push(format!("{metric} {name}"));
                }
            }
            windows.insert(name.to_owned(), window);
        }
        for (part, missing) in [
            ("skipped", skipped["counts"].is_null()),
            ("holds", holds["counts"].is_null()),
            ("stops", stops["count"].is_null()),
        ] {
            if missing {
                incomplete.push(part.to_owned());
            }
        }
        let mut record = json!({"schema": SCHEMA, "at": iso(self.now), "incomplete": incomplete, "windows": windows,
            "skipped": skipped, "holds": holds, "stops": stops});
        fit(&mut record)?;
        Ok(record)
    }
}

fn pass_dispatches(passes: &[&Pass], pools: &BTreeSet<&str>) -> Option<Counts> {
    let mut totals = Counts::new();
    for pass in passes {
        match pass.outcome? {
            Outcome::NoPass | Outcome::StartupFailure => continue,
            Outcome::Pending | Outcome::Cancelled => return None,
            Outcome::Passed | Outcome::Failed => {}
        }
        for (name, n) in pass.log.as_ref()?.dispatches.as_ref()? {
            let total = totals.entry(pool(name, pools).to_owned()).or_default();
            *total = total.checked_add(*n)?;
        }
    }
    totals.values().try_fold(0u64, |a, b| a.checked_add(*b))?;
    Some(bounded_pools(totals))
}

fn dispatches(
    runs: &[Value],
    pools: &BTreeSet<&str>,
    since: i64,
    now: i64,
) -> (Option<u64>, Option<Counts>) {
    let mut by_pool = Counts::new();
    let (mut count, mut complete) = (0, true);
    for run in runs {
        let Some(at) = millis(&run["created_at"]) else {
            return (None, None);
        };
        if !(since..=now).contains(&at) {
            continue;
        }
        count += 1;
        let Some(title) = run["display_title"]
            .as_str()
            .filter(|t| run_title(t).is_some())
        else {
            complete = false;
            continue;
        };
        let name = title
            .rsplit_once(" (")
            .and_then(|(_, p)| p.strip_suffix(')'))
            .map_or(DEFAULT, |p| p.split_once(", ").map_or(p, |(n, _)| n));
        *by_pool.entry(pool(name, pools).to_owned()).or_default() += 1;
    }
    (Some(count), complete.then(|| bounded_pools(by_pool)))
}

/// Trim only stop links, not reason counts: a missing reason in the preceding
/// report must mean zero, not that it was cut for display.
fn fit(record: &mut Value) -> Result<()> {
    while serde_json::to_vec(record)?.len() > REPORT_BYTES {
        let stops = &mut record["stops"];
        stops["pulls"]
            .as_array_mut()
            .and_then(Vec::pop)
            .context("measurement exceeds byte bound")?;
        stops["omitted"] = json!(stops["omitted"].as_u64().unwrap_or(0) + 1);
    }
    Ok(())
}

/// Reproject only typed data for a task composed from a previous report.
pub fn summary(record: &Value, pools: &BTreeSet<&str>) -> Value {
    let count = |v: &Value| json!(v.as_u64());
    let mut windows = serde_json::Map::new();
    let mut parts = PARTS.map(str::to_owned).to_vec();
    for (name, _) in WINDOWS {
        let w = &record["windows"][name];
        let mut window: serde_json::Map<_, _> = METRICS
            .into_iter()
            .map(|k| (k.to_owned(), count(&w[k])))
            .collect();
        window.insert(
            "pass_attributed".into(),
            json!(w["pass_attributed"].as_bool()),
        );
        window.insert(
            "pools".into(),
            json!(w["pools"].as_object().map(|values| {
                values
                    .iter()
                    .filter(|(p, _)| {
                        p.len() <= POOL_LEN
                            && (pools.contains(p.as_str())
                                || [DEFAULT, OTHER].contains(&p.as_str()))
                    })
                    .take(POOLS + 1)
                    .map(|(p, n)| (p.clone(), count(n)))
                    .collect::<serde_json::Map<_, _>>()
            })),
        );
        parts.extend(
            METRICS
                .into_iter()
                .chain(["pools"])
                .map(|k| format!("{k} {name}")),
        );
        windows.insert(name.to_owned(), Value::Object(window));
    }
    let reasons = |v: &Value, known: fn(&str) -> bool| {
        let map = |v: &Value, signed| {
            v.as_object().map(|v| {
                v.iter()
                    .filter(|(key, _)| known(key))
                    .map(|(k, n)| (k.clone(), if signed { json!(n.as_i64()) } else { count(n) }))
                    .collect::<serde_json::Map<_, _>>()
            })
        };
        json!({"run": typed_link(&v["run"], "actions/runs"), "counts": map(&v["counts"], false), "change": map(&v["change"], true)})
    };
    let stops = &record["stops"];
    json!({"at": millis(&record["at"]).map(iso), "windows": windows,
        "incomplete": parts.into_iter().filter(|p| record["incomplete"].as_array().is_some_and(|a| a.iter().any(|v| v == p))).collect::<Vec<_>>(),
        "skipped": reasons(&record["skipped"], skip_name), "holds": reasons(&record["holds"], hold_name),
        "stops": {"count": count(&stops["count"]), "omitted": count(&stops["omitted"]), "pulls": stops["pulls"].as_array().into_iter().flatten()
            .filter_map(|u| typed_link(u, "pull")).take(STOP_LINKS).collect::<Vec<_>>()}})
}

#[cfg(test)]
mod tests;
