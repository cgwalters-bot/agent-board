//! Failed checks that fail at the tip of the base branch too (agent-board#1312).
//!
//! A head cannot fix a check its base fails as well, such as a container
//! whose package mirror does not resolve (cgwalters-forge/ostree#7): a fix
//! round on it is spent for nothing, and its stop parks the pull request.
//!
//! The same check failing on both is not enough: the head may break it
//! another way. So each failed head job and the base's job of that check
//! must also fail at a step of the same name with matching error-bearing output
//! (agent-board#1353). Where that evidence differs or cannot be read, the
//! head keeps its usual decision.

use super::*;
use std::io::{Cursor, Read};

/// Bound both the compressed attempt archive and the expanded step log.
const ARCHIVE_LIMIT: u64 = 4 * 1024 * 1024;
const STEP_LOG_LIMIT: u64 = 512 * 1024;

/// One attempt's job list plus an archive download with its redirect.
const ATTEMPT_READS: usize = 3;

/// Job names must be unique on a complete attempt list before using the ZIP.
const ATTEMPT_JOB_PAGE: usize = 100;

/// The newest checks of the tip of a branch, read once a pass for each base.
pub(super) const BASE_CHECKS_QUERY: &str = r#"query($owner: String!, $name: String!, $branch: String!) {
  repository(owner: $owner, name: $name) {
    ref(qualifiedName: $branch) { target { ... on Commit { oid statusCheckRollup { contexts(first: 100) { nodes {
      __typename
      ... on CheckRun { databaseId name status conclusion detailsUrl checkSuite { app { databaseId } workflowRun { workflow { databaseId } } } }
      ... on StatusContext { context state targetUrl }
    } pageInfo { hasNextPage } } } } } }
  }
}"#;

/// What a wait for failures the base has too says, before the checks.
pub(super) const PRE_EXISTING: &str = "pre-existing failure on base: ";

/// The conclusion of a run stopped before it judged anything.
const CANCELLED: &str = "CANCELLED";

/// A rollup entry's check, as the base's must match the head's: a check run
/// by its name, app and workflow, a status by its context. A check run
/// without its app is no one's, so it matches nothing.
fn identity(c: &Value) -> Option<(&str, Option<u64>, Option<u64>)> {
    if c["__typename"] == "CheckRun" {
        let app = c.pointer("/checkSuite/app/databaseId")?.as_u64()?;
        let workflow = c
            .pointer("/checkSuite/workflowRun/workflow/databaseId")
            .and_then(Value::as_u64);
        Some((text(c, "/name"), Some(app), workflow))
    } else {
        Some((text(c, "/context"), None, None))
    }
}

/// A rollup entry's state: a status's, or a check run's conclusion once it
/// completed.
fn state(c: &Value) -> &str {
    if c["__typename"] != "CheckRun" {
        text(c, "/state")
    } else if c["status"] == "COMPLETED" {
        text(c, "/conclusion")
    } else {
        ""
    }
}

/// Each of the head's `failed` checks and where the base's newest run of
/// it failed, where every failed entry of that name in `pull`'s rollup is
/// a check whose every newest run in the base's `contexts` failed the same
/// way; none otherwise. The base's newest run is taken across events, so
/// a later passing run, such as a manual one after a failed push, is the
/// base's result. A cancelled run failed nothing to share. A name that is
/// no rollup entry's, such as a merge-group check or one pending past
/// `redChecks`, is not, and neither is no failure.
pub(super) fn base_failures<'a>(
    pull: &'a Value,
    failed: &[(String, Option<String>)],
    base: &str,
    contexts: &'a [Value],
) -> Option<Vec<Shared<'a>>> {
    if failed.is_empty() {
        return None;
    }
    let run_id = |c: &Value| c["databaseId"].as_u64();
    let mut newest = BTreeMap::new();
    for c in contexts {
        if let (Some(check), Some(id)) = (identity(c), run_id(c)) {
            let top = newest.entry(check).or_insert(id);
            *top = (*top).max(id);
        }
    }
    let newest = &newest;
    // Without an id a run stands, so it must have failed the same way too.
    let base_runs = |check| {
        contexts.iter().filter(move |b| {
            identity(b) == Some(check)
                && !matches!((newest.get(&check), run_id(b)), (Some(top), Some(this)) if *top > this)
        })
    };
    let head_failed: Vec<_> = current_check_contexts(pull)
        .filter(|c| FAILED.contains(&state(c)))
        .collect();
    failed
        .iter()
        .map(|(name, _)| {
            let same: Vec<_> = head_failed
                .iter()
                .filter(|c| {
                    let key = if c["__typename"] == "CheckRun" {
                        "/name"
                    } else {
                        "/context"
                    };
                    text(c, key) == name
                })
                .collect();
            let mut at = None;
            let mut pairs = Vec::new();
            for c in &same {
                let conclusion = state(c);
                if conclusion == CANCELLED {
                    return None;
                }
                let mut runs = base_runs(identity(c)?).peekable();
                runs.peek()?;
                for b in runs {
                    if state(b) != conclusion {
                        return None;
                    }
                    at = b["detailsUrl"]
                        .as_str()
                        .or(b["targetUrl"].as_str())
                        .map(str::to_owned);
                    pairs.push((**c, b));
                }
            }
            (!same.is_empty()).then(|| Shared {
                check: name.clone(),
                at: at.unwrap_or_else(|| base.to_owned()),
                pairs,
            })
        })
        .collect()
}

/// A check the base fails too: its name, where the base failed it, and each
/// failed head entry of that name with a newest base run of it.
#[derive(Debug, PartialEq)]
pub(super) struct Shared<'a> {
    check: String,
    at: String,
    pairs: Vec<(&'a Value, &'a Value)>,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Job {
    id: u64,
    check: u64,
    conclusion: String,
}

impl Job {
    fn from_check(repo: &str, c: &Value) -> Option<Self> {
        if c.pointer("/checkSuite/app/databaseId")?.as_u64()? != GITHUB_ACTIONS_APP_ID
            || c.pointer("/checkSuite/workflowRun/workflow/databaseId")?
                .as_u64()?
                == 0
        {
            return None;
        }
        Some(Self {
            id: job_id(repo, c["detailsUrl"].as_str()?)?,
            check: c["databaseId"].as_u64()?,
            conclusion: state(c).to_owned(),
        })
    }
}

/// Compare the first specific error and its details within the failed step.
/// A compiler headline alone does not identify the failure. Skip standalone
/// runner and test-harness summaries, not exit information in error details.
/// An `##[error]` annotation or a line reporting a process's exit, such as a
/// task runner's failed recipe, only summarizes output that can differ, so
/// neither starts evidence; exit details after a tool's own error still count.
fn diagnostic(log: &str, workspace: &str) -> Option<String> {
    use crate::supervise::health::{log_line, strip_colours};

    let clean = strip_colours(log.trim_start_matches('\u{feff}'));
    let mut specific = false;
    let mut evidence = String::new();
    for line in clean.lines() {
        // A blank line is the runner's timestamp alone.
        let line = log_line(line).unwrap_or_else(|| {
            let stamp = line.trim_end();
            let timestamp = stamp.len() >= 2
                && stamp.starts_with(|c: char| c.is_ascii_digit())
                && stamp.ends_with('Z')
                && !stamp.contains(char::is_whitespace);
            if timestamp { "" } else { line }
        });
        let lower = line.trim().to_ascii_lowercase();
        let annotation = lower.strip_prefix("##[error]").map(str::trim);
        let message = annotation.unwrap_or(&lower);
        let runner_summary = annotation.is_some_and(|message| {
            message.starts_with(crate::ci_health::PROCESS_EXIT_SUMMARY)
                || (message.starts_with("the process '")
                    && message.contains("' failed with exit code "))
        });
        let test_summary = (message.starts_with("test result: ok. ")
            || message.starts_with("test result: failed. "))
            && message.contains(" passed; ")
            && message.contains(" failed;");
        if message.is_empty()
            || runner_summary
            || message == "error: test failed"
            || message.starts_with("error: test failed, to rerun pass ")
            || test_summary
        {
            continue;
        }
        let exit_report = lower.contains("exit code") || lower.contains("exit status");
        specific |= annotation.is_none()
            && !exit_report
            && (lower.starts_with("error:")
                || lower.starts_with("error[")
                || lower.contains(" panicked at "));
        if specific {
            normalize_line(&mut evidence, line, workspace);
            evidence.push('\n');
        }
    }
    specific.then_some(evidence)
}

fn normalize_line(normalized: &mut String, mut rest: &str, workspace: &str) {
    // Strip line/column suffixes only on paths in the checkout. In particular,
    // keep HTTP and compiler error codes and any digits in the filename.
    while let Some((before, path)) = rest.split_once(workspace) {
        normalized.push_str(before);
        normalized.push_str("./");
        let end = path.find(char::is_whitespace).unwrap_or(path.len());
        let mut file = &path[..end];
        for _ in 0..2 {
            if let Some((prefix, number)) = file.rsplit_once(':')
                && !number.is_empty()
                && number.bytes().all(|b| b.is_ascii_digit())
            {
                file = prefix;
            } else {
                break;
            }
        }
        normalized.push_str(file);
        rest = &path[end..];
    }
    normalized.push_str(rest);
}

/// The archive uses job display names, not IDs. Follow GitHub CLI's mapping
/// for names it can locate, but reject collisions and ambiguous step entries.
fn archive_job_name(name: &str) -> String {
    let name = name.replace(['/', ':'], "");
    String::from_utf16_lossy(&name.encode_utf16().take(90).collect::<Vec<_>>())
        .trim()
        .to_owned()
}

type Archive = zip::ZipArchive<Cursor<Vec<u8>>>;

struct Attempt {
    directories: BTreeMap<String, Option<u64>>,
    archive: Archive,
}

impl Attempt {
    fn step_log(&mut self, job: u64, directory: &str, number: u64) -> Result<Option<String>> {
        if self.directories.get(directory) != Some(&Some(job)) {
            return Ok(None);
        }
        let prefix = format!("{directory}/{number}_");
        let entry = {
            let mut files = self.archive.file_names().filter(|name| {
                name.strip_prefix(&prefix)
                    .is_some_and(|file| file.ends_with(".txt") && !file.contains('/'))
            });
            files
                .next()
                .filter(|_| files.next().is_none())
                .map(str::to_owned)
        };
        let Some(entry) = entry else {
            return Ok(None);
        };
        let file = self
            .archive
            .by_name(&entry)
            .context("read Actions step log")?;
        if file.size() > STEP_LOG_LIMIT {
            return Ok(None);
        }
        let mut log = String::new();
        file.take(STEP_LOG_LIMIT + 1)
            .read_to_string(&mut log)
            .context("decode Actions step log")?;
        Ok((log.len() as u64 <= STEP_LOG_LIMIT).then_some(log))
    }
}

impl<R: Rest, G: Transport> Pass<'_, R, G> {
    /// [`base_failures`] of `pull` at the tip of its base branch, read once
    /// a pass for each base.
    pub(super) fn failing_on_base(
        &mut self,
        repo: &str,
        pull: &Value,
        failed: &[(String, Option<String>)],
    ) -> Result<Option<Vec<(String, String)>>> {
        let branch = text(pull, "/baseRefName");
        let key = (repo.to_ascii_lowercase(), branch.to_owned());
        if !self.base_checks.contains_key(&key) {
            if !self.base_evidence_room(1) {
                bail!("no request room for the base rollup");
            }
            let (owner, name) = repo.split_once('/').context("repository")?;
            self.spend()?;
            let data = self.graphql.graphql(
                BASE_CHECKS_QUERY,
                json!({"owner": owner, "name": name, "branch": format!("refs/heads/{branch}")}),
            )?;
            // A branch since deleted has a null ref, and no checks.
            let commit = data
                .pointer("/repository/ref/target")
                .cloned()
                .unwrap_or_default();
            let at = format!("{branch} at {}", short(text(&commit, "/oid")));
            // A newer passing run on an unread page could supersede a failure
            // on this one, so a base read in part matches nothing.
            let whole = commit.pointer("/statusCheckRollup/contexts/pageInfo/hasNextPage")
                == Some(&Value::Bool(false));
            let contexts = match whole {
                true => nodes(&commit, "/statusCheckRollup/contexts/nodes").to_vec(),
                false => Vec::new(),
            };
            self.base_checks.insert(key.clone(), (at, contexts));
        }
        let (at, contexts) = &self.base_checks[&key];
        let Some(shared) = base_failures(pull, failed, at, contexts) else {
            return Ok(None);
        };
        // Only Actions jobs in this repository have evidence to compare.
        let job = |c: &Value| Job::from_check(repo, c);
        let pairs: Option<BTreeSet<_>> = shared
            .iter()
            .flat_map(|s| &s.pairs)
            .map(|(head, base)| Some((job(head)?, job(base)?)))
            .collect();
        let found: Vec<_> = shared.into_iter().map(|s| (s.check, s.at)).collect();
        let number = &pull["number"];
        let jobs: BTreeSet<_> = pairs.iter().flatten().flat_map(|(h, b)| [h, b]).collect();
        let why = match pairs {
            None => "no Actions job to compare".to_owned(),
            Some(_) if !self.base_evidence_room(jobs.len()) => {
                "no request room to compare jobs".to_owned()
            }
            Some(ref pairs) => {
                let mut evidence = BTreeMap::new();
                let mut steps = BTreeMap::<_, Vec<_>>::new();
                for job in jobs {
                    if !self.base_evidence_room(1) {
                        bail!("no request room to read Actions jobs");
                    }
                    let (attempt, step) = self.failed_job_step(repo, job)?.with_context(|| {
                        format!("no uniquely failed step for Actions job {}", job.id)
                    })?;
                    steps.entry(attempt).or_default().push((job, step));
                }
                if !self.base_evidence_room(ATTEMPT_READS * steps.len()) {
                    bail!("no request room to read Actions attempts");
                }
                let (_, name) = repo.split_once('/').context("repository")?;
                let workspace = format!("/home/runner/work/{name}/{name}/");
                for (key, steps) in steps {
                    let mut attempt = self
                        .log_attempt(repo, key)?
                        .context("Actions attempt jobs not read in full")?;
                    for (job, step) in steps {
                        let error = attempt
                            .step_log(job.id, &step.directory, step.number)?
                            .and_then(|log| diagnostic(&log, &workspace))
                            .with_context(|| {
                                format!(
                                    "no specific error in the failed step of Actions job {}",
                                    job.id
                                )
                            })?;
                        evidence.insert(job, (step.name, error));
                    }
                }
                match pairs
                    .iter()
                    .find(|(head, base)| evidence[head] != evidence[base])
                {
                    None => return Ok(Some(found)),
                    Some((head, base)) => {
                        format!("job {} does not fail as base job {} does", head.id, base.id)
                    }
                }
            }
        };
        eprintln!("{repo}#{number}: no evidence of a failure shared with base: {why}");
        Ok(None)
    }

    /// Whether `cost` more requests leave the margin the usual decision needs.
    fn base_evidence_room(&self, cost: usize) -> bool {
        let margin = PULL_SHARE_MARGIN + cost;
        self.remaining.saturating_sub(self.turn_floor.unwrap_or(0)) >= margin
            && self.rest.share_left().is_none_or(|left| left >= margin)
    }

    fn failed_job_step(
        &mut self,
        repo: &str,
        check: &Job,
    ) -> Result<Option<((u64, u64), FailedStep)>> {
        let path = format!("{API_ROOT}repos/{repo}/actions/jobs/{}", check.id);
        self.spend()?;
        let response = self.rest.get_fresh(&path)?;
        ensure!(
            response.status == 200,
            "Actions job: HTTP {}",
            response.status
        );
        let job = response.body;
        if job["id"].as_u64() != Some(check.id)
            || check_run_id(repo, &job) != Some(check.check)
            || job["status"] != "completed"
            || !text(&job, "/conclusion").eq_ignore_ascii_case(&check.conclusion)
        {
            return Ok(None);
        }
        let mut steps = nodes(&job, "/steps")
            .iter()
            .filter(|s| s["conclusion"] == "failure");
        let Some(step) = steps.next().filter(|_| steps.next().is_none()) else {
            return Ok(None);
        };
        let directory = archive_job_name(text(&job, "/name"));
        Ok((|| {
            let run = job["run_id"].as_u64()?;
            let attempt = job["run_attempt"].as_u64()?;
            let number = step["number"].as_u64()?;
            let name = step["name"].as_str()?;
            (!name.is_empty() && !directory.is_empty()).then(|| {
                (
                    (run, attempt),
                    FailedStep {
                        directory,
                        number,
                        name: name.to_owned(),
                    },
                )
            })
        })())
    }

    fn log_attempt(&mut self, repo: &str, (run, attempt): (u64, u64)) -> Result<Option<Attempt>> {
        if !self.base_evidence_room(ATTEMPT_READS) {
            bail!("no request room to read an Actions attempt");
        }
        let path = format!("{API_ROOT}repos/{repo}/actions/runs/{run}/attempts/{attempt}");
        self.spend()?;
        let response = self
            .rest
            .get_fresh(&format!("{path}/jobs?per_page={ATTEMPT_JOB_PAGE}"))?;
        ensure!(
            response.status == 200,
            "Actions attempt jobs: HTTP {}",
            response.status
        );
        let jobs = nodes(&response.body, "/jobs");
        if jobs.len() > ATTEMPT_JOB_PAGE
            || response.body["total_count"].as_u64() != Some(jobs.len() as u64)
        {
            return Ok(None);
        }
        let mut directories = BTreeMap::new();
        for job in jobs {
            let (Some(id), Some(name)) = (job["id"].as_u64(), job["name"].as_str()) else {
                return Ok(None);
            };
            directories
                .entry(archive_job_name(name))
                .and_modify(|id| *id = None)
                .or_insert(Some(id));
        }
        if !self.base_evidence_room(ATTEMPT_READS - 1) {
            bail!("no request room to download an Actions attempt log");
        }
        // A download may make a second request to follow the redirect.
        self.spend()?;
        self.spend()?;
        let bytes = self.rest.download(&format!("{path}/logs"), ARCHIVE_LIMIT)?;
        let archive =
            Archive::new(Cursor::new(bytes)).context("decode Actions attempt log archive")?;
        Ok(Some(Attempt {
            directories,
            archive,
        }))
    }
}

struct FailedStep {
    directory: String,
    number: u64,
    name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(name: &str, app: Option<u64>, workflow: Option<u64>, conclusion: &str) -> Value {
        json!({"__typename": "CheckRun", "databaseId": 1, "name": name, "status": "COMPLETED",
            "conclusion": conclusion, "detailsUrl": format!("https://github.com/o/r/runs/{name}"),
            "checkSuite": {"app": app.map(|a| json!({"databaseId": a})),
                "workflowRun": workflow.map(|w| json!({"workflow": {"databaseId": w}}))}})
    }

    fn status(context: &str, state: &str) -> Value {
        json!({"__typename": "StatusContext", "context": context, "state": state})
    }

    #[test]
    fn only_the_same_check_failing_on_base_is_pre_existing() {
        let debian = || run("Debian", Some(15368), Some(7), "FAILURE");
        let mut newer_pass = run("Debian", Some(15368), Some(7), "SUCCESS");
        newer_pass["databaseId"] = 2.into();
        // A run of `c` by `event` with the id `id`.
        let by = |mut c: Value, event: &str, id: u64| {
            c["checkSuite"]["workflowRun"]["event"] = event.into();
            c["databaseId"] = id.into();
            c
        };
        let debian_as = |conclusion| run("Debian", Some(15368), Some(7), conclusion);
        // Name, the head's rollup, its failed names, the base's rollup, and
        // the pre-existing checks with where the base failed them.
        type Case<'a> = (
            &'a str,
            Vec<Value>,
            Vec<&'a str>,
            Vec<Value>,
            Option<Vec<(&'a str, &'a str)>>,
        );
        #[rustfmt::skip]
        let cases: Vec<Case> = vec![
            ("the same check failing on base", vec![debian()], vec!["Debian"], vec![debian()],
                Some(vec![("Debian", "https://github.com/o/r/runs/Debian")])),
            ("a status failing on base", vec![status("ci", "FAILURE")], vec!["ci"], vec![status("ci", "FAILURE")],
                Some(vec![("ci", "main at abc")])),
            ("no failure", vec![], vec![], vec![debian()], None),
            ("passing on base", vec![debian()], vec!["Debian"], vec![run("Debian", Some(15368), Some(7), "SUCCESS")], None),
            ("absent on base", vec![debian()], vec!["Debian"], vec![], None),
            ("another app's check of that name", vec![debian()], vec!["Debian"], vec![run("Debian", Some(1), Some(7), "FAILURE")], None),
            ("another workflow's check of that name", vec![debian()], vec!["Debian"], vec![run("Debian", Some(15368), Some(8), "FAILURE")], None),
            ("a check run without its app", vec![run("Debian", None, Some(7), "FAILURE")], vec!["Debian"],
                vec![run("Debian", None, Some(7), "FAILURE")], None),
            ("a status for a check run", vec![debian()], vec!["Debian"], vec![status("Debian", "FAILURE")], None),
            ("one of two failures", vec![debian(), run("rust", Some(15368), Some(9), "FAILURE")], vec!["Debian", "rust"],
                vec![debian()], None),
            ("a failure that is no rollup entry", vec![], vec!["Debian (pending for over 2h)"], vec![debian()], None),
            ("a same-named failure of another workflow on the head", vec![debian(), run("Debian", Some(15368), Some(8), "FAILURE")],
                vec!["Debian"], vec![debian()], None),
            ("a newer passing run on base", vec![debian()], vec!["Debian"],
                vec![debian(), newer_pass.clone()], None),
            ("a newer passing run of another event on base", vec![debian()], vec!["Debian"],
                vec![by(debian(), "push", 1), by(debian_as("SUCCESS"), "workflow_dispatch", 2)], None),
            ("an older passing run of another event on base", vec![debian()], vec!["Debian"],
                vec![by(debian_as("SUCCESS"), "push", 1), by(debian(), "workflow_dispatch", 2)],
                Some(vec![("Debian", "https://github.com/o/r/runs/Debian")])),
            ("a cancelled run on base", vec![debian()], vec!["Debian"], vec![debian_as("CANCELLED")], None),
            ("a timeout on base", vec![debian()], vec!["Debian"], vec![debian_as("TIMED_OUT")], None),
            ("a cancelled run on both", vec![debian_as("CANCELLED")], vec!["Debian"],
                vec![debian_as("CANCELLED")], None),
            ("another status state on base", vec![status("ci", "FAILURE")], vec!["ci"], vec![status("ci", "ERROR")], None),
        ];
        for (name, head, failed, base, expected) in cases {
            let pull = json!({"commits": {"nodes": [{"commit": {"statusCheckRollup": {"contexts": {"nodes": head}}}}]}});
            let failed: Vec<_> = failed.iter().map(|f| ((*f).to_owned(), None)).collect();
            let expected = expected.map(|e| {
                e.into_iter()
                    .map(|(c, at)| (c.to_owned(), at.to_owned()))
                    .collect::<Vec<_>>()
            });
            assert_eq!(
                base_failures(&pull, &failed, "main at abc", &base)
                    .map(|s| s.into_iter().map(|s| (s.check, s.at)).collect()),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn first_error_from_the_failed_step() {
        let log = "\u{feff}2026-10-12T00:00:10.2Z building\n\
            a continuation\n\
            2026-10-12T00:00:11.3Z \x1b[31merror[E0308]: at /home/runner/work/r/r/src/main1.rs:12:5\x1b[0m\n\
            2026-10-12T00:00:12.4Z ##[error]Process completed with exit code 101.";
        #[rustfmt::skip]
        let cases = [
            (log, Some("error[E0308]: at ./src/main1.rs\n")),
            ("2026-10-12T00:00:12.4Z ##[error]Process completed with exit code 101.", None),
            ("2026-10-12T00:00:12.4Z ##[error]The process '/usr/bin/npm' failed with exit code 1", None),
            ("npm ERR! code E401\n##[error]Install failed", None),
            ("error: E401\n##[error]Install failed", Some("error: E401\n##[error]Install failed\n")),
            ("Diff in src/a.rs\nerror: Recipe `check` failed on line 7 with exit code 1", None),
            ("2026-10-12T00:00:11.3Z error: boom\n2026-10-12T00:00:11.4Z \n2026-10-12T00:00:11.5Z\nmore",
                Some("error: boom\nmore\n")),
        ];
        for (log, expected) in cases {
            assert_eq!(
                diagnostic(log, "/home/runner/work/r/r/").as_deref(),
                expected,
                "{log}"
            );
        }
    }
}
