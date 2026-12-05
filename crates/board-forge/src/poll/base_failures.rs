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
pub(super) fn base_failures(
    pull: &Value,
    failed: &[(String, Option<String>)],
    base: &str,
    contexts: &[Value],
) -> Option<Vec<(String, String)>> {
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
                .filter(|c| identity(c).is_some_and(|(n, _, _)| n == name))
                .collect();
            let mut at = None;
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
                }
            }
            (!same.is_empty()).then(|| (name.clone(), at.unwrap_or_else(|| base.to_owned())))
        })
        .collect()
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
        Ok(base_failures(pull, failed, at, contexts))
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
                base_failures(&pull, &failed, "main at abc", &base),
                expected,
                "{name}"
            );
        }
    }
}
