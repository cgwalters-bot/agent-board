use super::*;
use board_forge::{
    github::{API_ROOT, GraphQl},
    pass::{self, Broker},
    poll::RestResponse,
};
use clap::Parser;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const REPO: &str = "cgwalters-forge/agentic-job";
const DISPATCH: &str = "cgwalters-forge/tracker";
const BOT: &str = "cgwalters-bot";
const OPERATOR: &str = "cgwalters";
const OLDER: u64 = 1;
const OVERLAP: u64 = 11;
const DISJOINT: u64 = 12;
const CAP: u64 = 12;
const NOW: time::OffsetDateTime = match time::OffsetDateTime::from_unix_timestamp(1_795_348_800) {
    Ok(now) => now,
    Err(_) => panic!("invalid fixture time"),
};
const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/poll/");

/// Strict synthetic transport: no default answers and no live client. Panic on
/// unexpected I/O even if the caller would treat a returned error as optional.
struct Scenario {
    rest: BTreeMap<String, Value>,
    pulls: BTreeMap<u64, Value>,
}

impl Rest for &Scenario {
    fn get(&self, url: &str, _: Option<(&str, &str)>) -> Result<RestResponse> {
        let body = url
            .strip_prefix(API_ROOT)
            .and_then(|path| self.rest.get(path))
            .unwrap_or_else(|| panic!("unrecorded GET {url}"));
        Ok(RestResponse {
            status: 200,
            etag: None,
            last_modified: None,
            link: None,
            body: body.clone(),
        })
    }

    fn send(&self, method: &str, url: &str, _: &Value) -> Result<(u16, Value)> {
        panic!("unexpected {method} {url}")
    }

    fn download(&self, url: &str, _: u64) -> Result<Vec<u8>> {
        panic!("unrecorded download {url}")
    }
}

impl Transport for &Scenario {
    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        // Pin the full query, not just the operation or its variables: a new
        // selection is not evidence we have supplied its answer.
        const QUEUE_QUERY: &str =
            "eb5115df7bc37baaf7d8d00ff8aefbc4214583c0d56c1fc23fcf1e2f3ae34d21";
        const PULL_QUERY: &str = "84554bfd66624997024e6108b91a2494cd667b240c0f02282bdac861c18535a6";
        const BRANCH_QUERY: &str =
            "289e26ceb9e4c4ba64eee30950474f38ec291d0212d593e8a2603c28143aa5e2";
        let hash = format!("{:x}", Sha256::digest(query));
        let number = variables["number"].as_u64();
        let (owner, name) = REPO.split_once('/').unwrap();
        if hash == QUEUE_QUERY && variables == json!({"owner": owner, "name": name}) {
            let nodes: Vec<_> = self.pulls.values().collect();
            return Ok(
                json!({"repository": {"pullRequests": {"nodes": nodes, "pageInfo": {"hasNextPage": false}}}}),
            );
        }
        if hash == BRANCH_QUERY
            && matches!(number, Some(OVERLAP | DISJOINT))
            && variables == json!({"owner": owner, "name": name, "number": number, "pulls": 20})
        {
            return Ok(
                json!({"repository": {"pullRequest": {"headRef": {"associatedPullRequests": {
                    "nodes": [{"number": number, "repository": {"nameWithOwner": REPO}}], "pageInfo": {"hasNextPage": false}
                }}}}}),
            );
        }
        assert!(
            hash == PULL_QUERY
                && variables == json!({"owner": owner, "name": name, "number": number}),
            "unrecorded GraphQL {hash} {variables}: {query}"
        );
        let pull = number
            .and_then(|number| self.pulls.get(&number))
            .unwrap_or_else(|| panic!("unrecorded pull {variables}"));
        Ok(json!({"repository": {"pullRequest": pull}}))
    }
}

impl GraphQl for &Scenario {
    async fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        Transport::graphql(self, query, variables)
    }
}

impl Broker for &Scenario {
    fn usage(&self, _: &str) -> Result<Value> {
        panic!("unrecorded broker usage")
    }

    fn grant(&self, _: &str) -> Result<Value> {
        panic!("unrecorded broker grant")
    }
}

impl Scenario {
    fn new() -> Self {
        let mut rest = BTreeMap::from([
            ("user".into(), json!({"login": BOT})),
            (format!("repos/{DISPATCH}"), json!({"default_branch": "main"})),
            (format!("repos/{REPO}"), json!({"default_branch": "main"})),
            (format!("repos/{REPO}/events?per_page=100"), json!([])),
            (format!("repos/{REPO}/rules/branches/main"), json!([])),
            (format!("repos/{REPO}/branches/main"), json!({"name": "main", "protected": false})),
            (format!("repos/{DISPATCH}/actions/runs/7"), json!({"id": 7, "status": "in_progress"})),
            ("search/issues?q=user%3Acgwalters-forge+user%3Acgwalters-bot+is%3Apr+is%3Aopen+review%3Aapproved+draft%3Afalse+-label%3Aneeds-human+archived%3Afalse&sort=updated&order=asc&per_page=100".into(),
             json!({"incomplete_results": false, "total_count": 0, "items": []})),
        ]);
        let mut pulls = BTreeMap::new();
        let mut listing = Vec::new();
        for number in 1..=CAP {
            let path = if matches!(number, OLDER | OVERLAP) {
                "src/shared.rs".into()
            } else {
                format!("src/file-{number}.rs")
            };
            let head = format!("{number:012x}{}", "b".repeat(28));
            let base = "a".repeat(40);
            let branch = format!("dispatch/implement/synthetic-{number}");
            let next = |nodes: Value| json!({"nodes": nodes,"pageInfo":{"hasNextPage": false}});
            let previous =
                |nodes: Value| json!({"nodes": nodes,"pageInfo":{"hasPreviousPage": false}});
            // Nine parked PRs count toward the cap. Only the older running
            // round and the two fix candidates are active.
            let labels = if matches!(number, OLDER | OVERLAP | DISJOINT) {
                json!([])
            } else {
                json!([{"name": "hold"}])
            };
            let comments = if number == OLDER {
                let marker =
                    json!({"rounds": 1, "run": 7, "sha": head, "at": "2026-11-22T11:00:00Z"});
                json!([{"id": "synthetic-comment-7", "fullDatabaseId": "7", "author": {"login": BOT, "__typename": "User"},
                    "body": format!("<!-- tracker-poll: {marker} -->\nFix round"),
                    "createdAt": "2026-11-22T11:00:00Z", "updatedAt": "2026-11-22T11:00:00Z"}])
            } else {
                json!([])
            };
            let reviews = if matches!(number, OLDER | OVERLAP | DISJOINT) {
                json!([{"state": "CHANGES_REQUESTED", "body": "Please fix the synthetic test.",
                    "author": {"login": OPERATOR, "__typename": "User"}, "commit": {"oid": head},
                    "submittedAt": "2026-11-22T10:00:00Z"}])
            } else {
                json!([])
            };
            let url = format!("https://github.com/{REPO}/pull/{number}");
            pulls.insert(number, json!({
                "id": format!("synthetic-pr-{number}"), "number": number, "url": url,
                "title": format!("Synthetic PR {number}"), "body": "Synthetic change.",
                "state": "OPEN", "isDraft": false, "mergeable": "MERGEABLE", "mergeStateStatus": "CLEAN",
                "headRefOid": head, "headRefName": branch, "baseRefOid": base, "baseRefName": "main",
                "isCrossRepository": true, "additions": 1, "deletions": 0,
                "baseRepository": {"nameWithOwner": REPO, "isPrivate": false, "defaultBranchRef": {"name": "main"}},
                "headRepository": {"nameWithOwner": format!("{BOT}/agentic-job")},
                "headRepositoryOwner": {"login": BOT}, "author": {"login": BOT, "__typename": "User"},
                "files": next(json!([{"path": path, "changeType": "MODIFIED"}])),
                "labels": next(labels.clone()), "reviewRequests": next(json!([])),
                "comments": previous(comments), "reviews": previous(reviews),
                "closingIssuesReferences": next(json!([])), "series": next(json!([])),
                "commits": {"nodes": [{"commit": {"oid": head, "committedDate": "2026-11-22T09:00:00Z",
                    "statusCheckRollup": {"state": "SUCCESS", "contexts": next(json!([]))}}}]}
            }));
            listing.push(
                json!({"number": number, "user": {"login": BOT}, "draft": false,
                "html_url": url, "labels": labels, "head": {"sha": head}, "base": {"sha": base}}),
            );
            rest.insert(
                format!("repos/{REPO}/pulls/{number}/files?per_page=100"),
                json!([{"filename": path, "status": "modified"}]),
            );
        }
        rest.insert(
            format!("repos/{REPO}/pulls?state=open&per_page=100"),
            json!(listing),
        );
        Self { rest, pulls }
    }
}

fn standalone(config: &std::path::Path, bounds: &str, scenario: &Scenario) -> String {
    let cli = crate::Cli::try_parse_from([
        "agent-board",
        "poll",
        "--dry-run",
        "--config",
        config.to_str().unwrap(),
        "--fix-bounds",
        bounds,
    ])
    .unwrap();
    let crate::Command::Poll(args) = cli.command else {
        panic!("expected poll")
    };
    let mut out = Vec::new();
    run_with_client(
        &args,
        || Ok(None),
        || Ok((scenario, None)),
        || NOW,
        || &mut out,
    )
    .unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn standalone_and_pass_preview_the_same_open_pr_cap() {
    let shadow = std::path::Path::new(FIXTURE).join("maintain-shadow.json");
    let bounds = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/poll/maintain-shadow-fix.toml"
    );
    // Reject repository discovery before passing this file (or the copy with
    // only the cap removed) to the CLI loader, which would resolve it live.
    let mut value = read(&shadow).unwrap();
    let sources = board_forge::repository_lists::Sources::take(&mut value.clone()).unwrap();
    assert!(sources.is_empty(), "fixture must name literal repositories");
    assert_eq!(value["openPrCap"], CAP);
    assert_eq!(value["follow"], json!([REPO]));
    let scenario = Scenario::new();

    // Reconstitute a central config with the same effective PR policy, narrowed
    // to this one repo. Non-PR stages do not need a board or a caller policy.
    let mut central = json!({"pr": {}});
    for (key, setting) in value.as_object().unwrap() {
        match key.as_str() {
            "operator" | "bot" | "dispatchRepo" | "dispatchWorkflow" | "follow" | "assignHolds"
            | "openPrCap" => central[key] = setting.clone(),
            _ => central["pr"][key] = setting.clone(),
        }
    }
    let mut config = pass::Config::parse(&central.to_string()).unwrap();
    config.fix_bounds = FixBoundsSet::read(&[bounds]).unwrap();
    let report = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(pass::run(
            &&scenario,
            &&scenario,
            &config,
            State::default(),
            (pass::Mode::Preview, Default::default()),
            NOW,
        ))
        .unwrap();
    assert_eq!(report.failures, 0, "{:?}", report.lines);

    let capped = standalone(&shadow, bounds, &scenario);
    value.as_object_mut().unwrap().remove("openPrCap").unwrap();
    let uncapped = std::env::temp_dir().join(format!(
        "agent-board-shadow-nocap-{}.json",
        std::process::id()
    ));
    std::fs::File::create_new(&uncapped)
        .unwrap()
        .write_all(value.to_string().as_bytes())
        .unwrap();
    let baseline = standalone(&uncapped, bounds, &scenario);
    std::fs::remove_file(uncapped).unwrap();

    let cap_reason = format!("open-pr-cap: land {REPO}#{OLDER} first; overlapping paths");
    for (text, capped) in [
        (report.lines.join("\n"), true),
        (capped, true),
        (baseline, false),
    ] {
        let decisions = |number| {
            let prefix = format!("{REPO}#{number} ");
            text.lines()
                .filter_map(move |line| line.trim_start_matches("[dry-run] ").strip_prefix(&prefix))
                .map(|line| line.split_once(' ').unwrap().1)
                .collect::<Vec<_>>()
        };
        let held = format!("wait: {cap_reason}");
        assert!(
            matches!(decisions(OLDER).as_slice(), [line] if line.starts_with("wait: fix round 1 is running")),
            "{text}"
        );
        let fix = "fix: review requested changes";
        assert_eq!(
            decisions(OVERLAP),
            [if capped { &held } else { fix }],
            "{text}"
        );
        assert_eq!(decisions(DISJOINT), [fix], "{text}");
        assert_eq!(
            text.matches("open-pr-cap: land").count(),
            usize::from(capped),
            "{text}"
        );
    }
}
