use assert_cmd::Command;
use board_core::{Action, Intent, ItemRef, PLAN_SCHEMA, Plan};
use board_forge::{GitHubSafeOutputs, OutputBackend};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const BOUNDS: &str = include_str!("../../../.github/agentic-job/reconcile.toml");

// The subset of agentic-job's TOML bounds that reconcile.toml uses, read as
// JSON without adding a TOML dependency to this crate. Any other line fails
// the test, so a bound added later cannot be silently skipped by the oracle.
fn parse_bounds(text: &str) -> Value {
    let mut bounds = json!({"github": {"outputs": {}}});
    // The table lines go to: the top level, then [github.outputs], then
    // [github.outputs.TYPE].
    let mut table: Vec<String> = vec![];
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            table = name.split('.').map(str::to_owned).collect();
            assert!(
                table.starts_with(&["github".into(), "outputs".into()]),
                "{line}"
            );
            assert!(table.len() <= 3, "{line}");
            continue;
        }
        let (key, value) = line.split_once(" = ").expect(line);
        let value = value.replace("{ max = ", "{\"max\": ");
        let value: Value = serde_json::from_str(&value).expect(line);
        let target = table
            .iter()
            .fold(&mut bounds, |target, name| &mut target[name.as_str()]);
        target[key] = value;
    }
    bounds
}

// Test oracle for agentic-job's documented checks on these types
// (docs/safe-outputs.md), NOT its independent checker: that runs in the
// workflow's check job and remains the boundary.
fn fits_bounds(proposals: &[Value], bounds: &Value) -> bool {
    if proposals.len() as u64 > bounds["max_outputs"].as_u64().unwrap() {
        return false;
    }
    let repos = bounds["repos"].as_array().unwrap();
    let outputs = &bounds["github"]["outputs"];
    let mut counts = BTreeMap::new();
    for proposal in proposals {
        let kind = proposal["type"].as_str().unwrap();
        let Some(max) = outputs[kind]["max"].as_u64() else {
            return false;
        };
        let count = counts.entry(kind).or_insert(0);
        *count += 1;
        if *count > max {
            return false;
        }
        let fits = match kind {
            "update_project" => {
                let limits = &outputs["update_project"];
                let fields = limits["fields"].as_array().unwrap();
                repos.contains(&proposal["target_repo"])
                    && limits["projects"]
                        .as_array()
                        .unwrap()
                        .contains(&proposal["project"])
                    && proposal["content_type"] == "issue"
                    && proposal["content_number"].as_u64().is_some_and(|n| n > 0)
                    && proposal["fields"].as_object().is_some_and(|f| {
                        !f.is_empty() && f.keys().all(|k| fields.contains(&json!(k)))
                    })
            }
            "close_issue" => {
                repos.contains(&proposal["repo"])
                    && proposal["issue_number"].as_u64().is_some_and(|n| n > 0)
                    && proposal["body"].as_str().is_some_and(|b| !b.is_empty())
            }
            _ => false,
        };
        if !fits {
            return false;
        }
    }
    true
}

fn staging_proposals() -> Vec<Value> {
    let root = format!("{}/../..", env!("CARGO_MANIFEST_DIR"));
    let output = Command::new(assert_cmd::cargo::cargo_bin!("agent-board"))
        .args([
            "reconcile",
            "plan",
            "--snapshot",
            &format!("{root}/fixtures/staging-reconcile.json"),
            "--emit",
        ])
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    std::str::from_utf8(&output)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

// No staging rule proposes a closure yet, so lower one directly: the format
// is what agentic-job's check sees whichever rule produces it.
fn close_issue(repository: &str, number: u64) -> Value {
    let plan = Plan {
        schema: PLAN_SCHEMA.into(),
        project: "https://github.com/orgs/cgwalters-forge-stage/projects/2"
            .parse()
            .unwrap(),
        actions: vec![Action {
            key: "close".into(),
            reason: "accepted_completion".into(),
            intent: Intent::CloseIssue {
                item: ItemRef {
                    host: "github.com".into(),
                    repository: repository.into(),
                    number,
                },
            },
            prerequisites: vec![],
            evidence: vec![],
        }],
        diagnostics: Default::default(),
    };
    GitHubSafeOutputs.lower(&plan).unwrap().remove(0)
}

fn with(proposal: &Value, replacement: Value) -> Value {
    let mut proposal = proposal.clone();
    for (key, value) in replacement.as_object().unwrap() {
        proposal[key] = value.clone();
    }
    proposal
}

#[test]
fn staging_proposals_and_bounds_contract() {
    let bounds = parse_bounds(BOUNDS);
    let proposals = staging_proposals();
    assert_eq!(proposals.len(), 2);
    assert!(proposals.iter().all(|p| p["type"] == "update_project"));
    assert!(fits_bounds(&proposals, &bounds));

    let close = close_issue("cgwalters-forge-stage/board-test", 3);
    let mut with_close = proposals.clone();
    with_close.push(close.clone());
    assert!(fits_bounds(&with_close, &bounds), "a closure fits");

    let update = &proposals[0];
    let mut no_body = close.as_object().unwrap().clone();
    no_body.remove("body");
    for (name, invalid) in [
        (
            "another project",
            with(
                update,
                json!({"project": "https://github.com/orgs/cgwalters-forge-stage/projects/3"}),
            ),
        ),
        (
            "production project",
            with(
                update,
                json!({"project": "https://github.com/orgs/cgwalters-forge/projects/1"}),
            ),
        ),
        (
            "unlisted repository",
            with(
                update,
                json!({"target_repo": "cgwalters-forge-stage/other"}),
            ),
        ),
        (
            "unlisted field",
            with(update, json!({"fields": {"Priority": "P1"}})),
        ),
        (
            "pull request content",
            with(update, json!({"content_type": "pull_request"})),
        ),
        (
            "third output type",
            with(update, json!({"type": "create_issue"})),
        ),
        ("noop", json!({"type":"noop","message":"x"})),
        (
            "closure elsewhere",
            close_issue("cgwalters-forge-stage/other", 3),
        ),
        // The format lowering used to emit; agentic-job requires `repo`.
        (
            "closure with target_repo",
            json!({"type":"close_issue","target_repo":"cgwalters-forge-stage/board-test","issue_number":3}),
        ),
        ("closure without body", Value::Object(no_body)),
    ] {
        assert!(!fits_bounds(&[invalid], &bounds), "{name}");
    }
    for (proposal, count) in [(update, 4), (&close, 3)] {
        assert!(
            !fits_bounds(&vec![proposal.clone(); count], &bounds),
            "{} cap",
            proposal["type"]
        );
    }
    // Three updates and two closures fill both type caps and the total.
    let mut full = vec![update.clone(); 3];
    full.extend([close.clone(), with(&close, json!({"issue_number": 4}))]);
    assert!(fits_bounds(&full, &bounds));
    // The total is checked on its own, not only through the type caps.
    let mut smaller_total = bounds.clone();
    smaller_total["max_outputs"] = json!(full.len() - 1);
    assert!(!fits_bounds(&full, &smaller_total), "total cap");
}
