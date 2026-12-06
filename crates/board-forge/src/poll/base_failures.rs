//! Failed checks that fail at the tip of the base branch too (agent-board#1312).
//!
//! A head cannot fix a check its base fails as well, such as a container
//! whose package mirror does not resolve (cgwalters-forge/ostree#7): a fix
//! round on it is spent for nothing, and its stop parks the pull request.

use super::*;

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

/// Do not let a large failed matrix spend the poll's budget on optional evidence.
const MAX_FAILURE_PAIRS: usize = 4;

const ANNOTATIONS_PER_PAGE: usize = 50;
const JOB_LOG_BYTES: u64 = 256 * 1024;
/// One job, one annotations page, and at most one log download on each side.
const PAIR_READS: usize = 6;

#[derive(PartialEq, Eq)]
struct Failure {
    step: String,
    error: String,
}

/// Compare the text, not runner directories, line numbers or other changing
/// numbers. Keep the file name and punctuation as evidence of what failed.
fn error_signature(line: &str) -> Option<String> {
    let line = line.trim();
    let line = line.strip_prefix("##[error]").unwrap_or(line).trim();
    if line.is_empty()
        || line
            .to_ascii_lowercase()
            .contains("process completed with exit code")
    {
        return None;
    }
    let mut signature = String::new();
    for word in line.split_whitespace() {
        if !signature.is_empty() {
            signature.push(' ');
        }
        let unquoted = word.trim_start_matches(['"', '\'', '`', '(', '[']);
        // A bare slash-prefixed token could be an HTTP route, not a file.
        let path = [
            "/home/runner/",
            "/__w/",
            "/github/workspace/",
            "/root/",
            "/tmp/",
            "./",
            "../",
        ]
        .iter()
        .any(|prefix| unquoted.starts_with(prefix))
            || matches!(unquoted.as_bytes(), [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic());
        let word = if path {
            unquoted
                .rsplit(['/', '\\'])
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or(word)
        } else {
            word
        };
        let mut digit = false;
        for c in word.chars() {
            if c.is_ascii_digit() {
                if !digit {
                    signature.push('#');
                }
                digit = true;
            } else {
                signature.push(c);
                digit = false;
            }
        }
    }
    Some(signature)
}

/// Job logs interleave all steps. Only use lines strictly inside the failed
/// step's time window; API timestamps have only second precision.
fn step_error(step: &Value, log: &str) -> Option<String> {
    let start = OffsetDateTime::parse(text(step, "/started_at"), &Rfc3339).ok()?;
    let end = OffsetDateTime::parse(text(step, "/completed_at"), &Rfc3339).ok()?;
    for line in log.lines() {
        let Some((stamp, _)) = line.split_once(' ') else {
            continue;
        };
        let Ok(at) = OffsetDateTime::parse(stamp, &Rfc3339) else {
            continue;
        };
        if at.unix_timestamp() < start.unix_timestamp() || at >= end {
            continue;
        }
        if let Some((_, error)) = crate::ci_health::first_error(line) {
            // The previous step could also have logged during this second.
            // Do not skip an ambiguous first error to match a later one.
            if at.unix_timestamp() == start.unix_timestamp() {
                return None;
            }
            return error_signature(&error);
        }
    }
    None
}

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
fn base_failures(
    pull: &Value,
    failed: &[(String, Option<String>)],
    base: &str,
    contexts: &[Value],
    mut same_failure: impl FnMut(&Value, &Value) -> Result<bool>,
) -> Result<Option<Vec<(String, String)>>> {
    if failed.is_empty() {
        return Ok(None);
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
    let mut pairs = Vec::new();
    let mut matched: Vec<(String, String)> = Vec::new();
    for (name, _) in failed {
        // Runs of one name from several events are each in `failed`, but
        // they are compared once, and count once against the cap.
        if matched.iter().any(|(m, _)| m == name) {
            continue;
        }
        let before = pairs.len();
        let mut at = None;
        for c in head_failed.iter().copied().filter(|c| {
            text(
                c,
                if c["__typename"] == "CheckRun" {
                    "/name"
                } else {
                    "/context"
                },
            ) == name
        }) {
            let Some(check) = identity(c) else {
                return Ok(None);
            };
            let conclusion = state(c);
            if c["__typename"] != "CheckRun" || conclusion == CANCELLED {
                return Ok(None);
            }
            let mut runs = base_runs(check).peekable();
            if runs.peek().is_none() {
                return Ok(None);
            }
            for b in runs {
                if state(b) != conclusion {
                    return Ok(None);
                }
                if pairs.contains(&(c, b)) {
                    continue;
                }
                if pairs.len() == MAX_FAILURE_PAIRS {
                    return Ok(None);
                }
                pairs.push((c, b));
                at = b["detailsUrl"].as_str();
            }
        }
        if pairs.len() == before {
            return Ok(None);
        }
        matched.push((name.clone(), at.unwrap_or(base).to_owned()));
    }
    for (head, base) in pairs {
        if !same_failure(head, base)? {
            return Ok(None);
        }
    }
    Ok(Some(matched))
}

impl<R: Rest, G: Transport> Pass<'_, R, G> {
    /// Optional evidence must leave the usual PR decision margin intact.
    fn has_failure_read_budget(&self, reads: usize) -> bool {
        let needed = PULL_SHARE_MARGIN + reads;
        self.remaining.saturating_sub(self.turn_floor.unwrap_or(0)) >= needed
            && self.rest.share_left().is_none_or(|left| left >= needed)
    }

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
            if !self.has_failure_read_budget(1) {
                return Ok(None);
            }
            // Cache a failed lookup too, so other heads on this base do not
            // retry it during this pass.
            self.base_checks.insert(key.clone(), Default::default());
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
        let (at, contexts) = self.base_checks[&key].clone();
        base_failures(pull, failed, &at, &contexts, |head, base| {
            if self.rest.rest_exhausted() || !self.has_failure_read_budget(PAIR_READS) {
                return Ok(false);
            }
            // The REST quota these reads meet must not stop the GraphQL
            // recheck before the fix or stop that follows them.
            self.rest.optional(true);
            let same = self.same_failure(repo, head, base);
            self.rest.optional(false);
            same
        })
    }

    fn same_failure(&mut self, repo: &str, head: &Value, base: &Value) -> Result<bool> {
        let Some(head) = self.failure(repo, head)? else {
            return Ok(false);
        };
        Ok(self.failure(repo, base)?.as_ref() == Some(&head))
    }

    /// An Actions job's first failed step and first meaningful error. Missing
    /// evidence never establishes a match, including for non-Actions checks.
    fn failure(&mut self, repo: &str, check: &Value) -> Result<Option<Failure>> {
        let Some(id) = job_id(repo, text(check, "/detailsUrl")) else {
            return Ok(None);
        };
        let job = self.get(&format!("repos/{repo}/actions/jobs/{id}"))?;
        let Some(step) = nodes(&job, "/steps")
            .iter()
            .find(|s| s["conclusion"] == "failure")
            .filter(|s| !text(s, "/name").trim().is_empty())
        else {
            return Ok(None);
        };
        let Some(run) =
            check_run_id(repo, &job).filter(|id| check["databaseId"].as_u64() == Some(*id))
        else {
            return Ok(None);
        };
        let annotations = self.get(&format!(
            "repos/{repo}/check-runs/{run}/annotations?per_page={ANNOTATIONS_PER_PAGE}"
        ))?;
        let error = annotations
            .as_array()
            .context("annotations are not an array")?
            .iter()
            .find(|a| a["annotation_level"] == "failure")
            .and_then(|a| error_signature(text(a, "/message")));
        let error = match error {
            Some(error) => Some(error),
            None => {
                self.spend()?;
                let log = self.rest.download(
                    &format!("{API_ROOT}repos/{repo}/actions/jobs/{id}/logs"),
                    JOB_LOG_BYTES,
                )?;
                if log.len() as u64 >= JOB_LOG_BYTES {
                    return Ok(None);
                }
                step_error(
                    step,
                    std::str::from_utf8(&log).context("job log is not UTF-8")?,
                )
            }
        };
        Ok(error.map(|error| Failure {
            step: text(step, "/name").into(),
            error,
        }))
    }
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
    fn a_large_matrix_does_not_read_failure_evidence() {
        let checks: Vec<_> = (0..=MAX_FAILURE_PAIRS)
            .map(|i| run(&format!("job {i}"), Some(15368), Some(7), "FAILURE"))
            .collect();
        let pull = json!({"commits": {"nodes": [{"commit": {"statusCheckRollup": {"contexts": {"nodes": checks}}}}]}});
        let failed: Vec<_> = checks
            .iter()
            .map(|c| (text(c, "/name").into(), None))
            .collect();
        let result = base_failures(&pull, &failed, "main", &checks, |_, _| {
            panic!("oversized match must not read evidence")
        });
        assert_eq!(result.unwrap(), None);
    }

    #[test]
    fn runs_of_one_name_are_compared_once() {
        let debian = |id: u64, event: &str| {
            let mut c = run("Debian", Some(15368), Some(7), "FAILURE");
            c["databaseId"] = id.into();
            c["checkSuite"]["workflowRun"]["event"] = event.into();
            c
        };
        let rust = run("rust", Some(15368), Some(9), "FAILURE");
        let head = vec![debian(1, "push"), debian(2, "pull_request"), rust.clone()];
        let pull = json!({"commits": {"nodes": [{"commit": {"statusCheckRollup": {"contexts": {"nodes": head}}}}]}});
        let failed: Vec<_> = ["Debian", "Debian", "rust"]
            .iter()
            .map(|f| ((*f).to_owned(), None))
            .collect();
        let mut reads = 0;
        let result = base_failures(
            &pull,
            &failed,
            "main",
            &[debian(3, "push"), rust],
            |_, _| {
                reads += 1;
                Ok(true)
            },
        );
        let at = |name: &str| {
            (
                name.to_owned(),
                format!("https://github.com/o/r/runs/{name}"),
            )
        };
        assert_eq!(result.unwrap(), Some(vec![at("Debian"), at("rust")]));
        assert_eq!(reads, 3);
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
            ("a status has no step evidence", vec![status("ci", "FAILURE")], vec!["ci"], vec![status("ci", "FAILURE")], None),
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
                base_failures(&pull, &failed, "main at abc", &base, |_, _| Ok(true)).unwrap(),
                expected,
                "{name}"
            );
        }
    }
}
