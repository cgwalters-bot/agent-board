//! [`crate::brief::read`] on the poll's recorded pull request at #470,
//! with the brief's own reads answered beside the poll's.
use super::*;
use crate::brief::{self, Next};
use crate::changes::diff::Workflow;
use crate::watch::changes::ReadOnly;

const DISPATCH: &str = "cgwalters-forge/tracker";

/// The poll's fake, which also answers the brief's reads: the pull request
/// list from its pull requests with `rollup` as their check state, `issues`,
/// and the dispatch runs `runs` with their status.
struct Briefed {
    fake: Fake,
    rollup: &'static str,
    issues: Value,
    runs: Vec<Value>,
}

impl Rest for Briefed {
    fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<RestResponse> {
        let listing = format!("{API_ROOT}repos/{DISPATCH}/actions/workflows/dispatch.yml/runs?");
        let Some(query) = url.strip_prefix(&listing) else {
            return self.fake.get(url, validator);
        };
        let status = query
            .strip_prefix("status=")
            .and_then(|q| q.split('&').next())
            .unwrap();
        let runs: Vec<_> = self.runs.iter().filter(|r| r["status"] == status).collect();
        Ok(RestResponse {
            status: 200,
            etag: None,
            last_modified: None,
            link: None,
            body: json!({"workflow_runs": runs}),
        })
    }

    fn download(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
        self.fake.download(url, limit)
    }

    fn send(&self, method: &str, url: &str, body: &Value) -> Result<(u16, Value)> {
        self.fake.send(method, url, body)
    }
}

impl Transport for Briefed {
    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        if query == brief::PULLS_QUERY {
            let nodes: Vec<Value> = (self.fake.pulls.values().rev())
                .map(|pull| {
                    let mut node = pull.clone();
                    node["author"]["__typename"] = "User".into();
                    node["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["state"] =
                        self.rollup.into();
                    node
                })
                .collect();
            return Ok(json!({"repository": {"pullRequests": {
                "nodes": nodes, "pageInfo": {"hasNextPage": false}}}}));
        }
        if query == brief::ISSUES_QUERY {
            return Ok(json!({"repository": {"issues": {
                "nodes": self.issues, "pageInfo": {"hasNextPage": false}}}}));
        }
        self.fake.graphql(query, variables)
    }
}

fn issue(number: u64, closing: u64, comments: Value) -> Value {
    json!({"number": number, "title": format!("issue {number}"),
        "url": format!("https://github.com/{REPO}/issues/{number}"),
        "createdAt": "2026-10-11T00:00:00Z",
        "closedByPullRequestsReferences": {"totalCount": closing},
        "comments": {"nodes": comments}})
}

/// A comment by `login`, posted at `at` past 2026-10-11, edited by `editor`.
fn comment(login: &str, at: u8, editor: Option<&str>, body: &str) -> Value {
    let at = format!("2026-10-11T{at:02}:00:00Z");
    json!({"url": format!("https://github.com/{REPO}/issues/1#{at}"), "body": body,
        "createdAt": at, "lastEditedAt": editor.map(|_| "2026-10-11T23:00:00Z"),
        "author": {"login": login}, "editor": editor.map(|login| json!({"login": login}))})
}

/// The next step of each case, through the brief's entry point, which
/// writes nothing and reads one page of the open pull requests.
#[test]
fn brief_names_the_next_step_of_each_pull_request() {
    let head = text(&fixture("pull-470"), "/headRefOid").to_owned();
    let review_runs = format!(
        "repos/{REPO}/actions/workflows/review.yml/runs?head_sha={head}&event=pull_request_target&per_page={REVIEW_RUN_READS}"
    );
    let fix_run = json!({"display_title": format!("fix {REPO}#470 (claude)"), "status": "in_progress",
        "html_url": format!("https://github.com/{DISPATCH}/actions/runs/9"),
        "created_at": "2026-10-12T01:50:00Z"});
    let dead_review = json!({"workflow_runs": [{"id": 77, "path": ".github/workflows/review.yml",
        "event": "pull_request_target", "head_sha": head, "status": "completed",
        "conclusion": "failure", "run_attempt": 1, "created_at": "2026-10-12T01:00:00Z",
        "updated_at": "2026-10-12T01:30:00Z", "repository": {"full_name": REPO}}]});
    let older = "0".repeat(40);
    // Name, the pull request's changes, its check state, the dispatch
    // runs, the review job's runs of the head (none: not read), and the
    // next step.
    type Case<'a> = (
        &'a str,
        Value,
        &'static str,
        Vec<Value>,
        Option<Value>,
        Next,
    );
    #[rustfmt::skip]
    let cases: Vec<Case> = vec![
        ("approved and passing", json!({}), "SUCCESS", vec![], None, Next::Merge),
        ("approved but conflicting", json!({"mergeable": "CONFLICTING", "mergeStateStatus": "DIRTY"}),
            "SUCCESS", vec![], None, Next::Rebase),
        ("approved and passing but not queued", json!({"autoMergeRequest": {"enabledAt": "2026-10-12T01:00:00Z"}}),
            "SUCCESS", vec![], None, Next::Queue),
        ("auto-merge set with checks pending", json!({"autoMergeRequest": {"enabledAt": "2026-10-12T01:00:00Z"},
            "contexts": {"ci": {"status": "IN_PROGRESS", "conclusion": null}}}),
            "PENDING", vec![], None, Next::WaitRun),
        ("changes requested", json!({"contexts": {"review": {"state": "FAILURE"}}}),
            "FAILURE", vec![], None, Next::Fix),
        ("changes requested with a run in flight", json!({"contexts": {"review": {"state": "FAILURE"}}}),
            "FAILURE", vec![fix_run.clone()], None, Next::WaitRun),
        ("a review that died", json!({"reviews": {"nodes": []}}), "SUCCESS", vec![],
            Some(dead_review), Next::RerunReview),
        ("a new head after the verdict", json!({"reviews": {"nodes": [review("APPROVED", job(), &older, "VERDICT: APPROVE")]}}),
            "SUCCESS", vec![], None, Next::WaitReview),
        ("labelled for a person", json!({"labels": {"nodes": [{"name": LABEL}]}}), "SUCCESS",
            vec![fix_run.clone()], None, Next::Person),
        ("labelled with auto-merge set", json!({"labels": {"nodes": [{"name": LABEL}]},
            "autoMergeRequest": {"enabledAt": "2026-10-12T01:00:00Z"}}), "SUCCESS", vec![], None, Next::Person),
        ("auto-merge set on a head approved before", json!({"autoMergeRequest": {"enabledAt": "2026-10-12T01:00:00Z"},
            "reviews": {"nodes": [review("APPROVED", job(), &older, "VERDICT: APPROVE")]}}),
            "SUCCESS", vec![], None, Next::WaitRun),
        ("auto-merge set with a run in flight", json!({"autoMergeRequest": {"enabledAt": "2026-10-12T01:00:00Z"}}),
            "SUCCESS", vec![fix_run], None, Next::WaitRun),
        ("auto-merge set where it is never merged", json!({"autoMergeRequest": {"enabledAt": "2026-10-12T01:00:00Z"},
            "noMerge": true}), "SUCCESS", vec![], None, Next::WaitRun),
        ("auto-merge set waiting on the operator's approval", json!({"autoMergeRequest": {"enabledAt": "2026-10-12T01:00:00Z"},
            "labels": {"nodes": [{"name": OPERATOR_APPROVAL_LABEL}]}}), "SUCCESS", vec![], None, Next::WaitRun),
    ];
    let plan = "```agent-board-plan\n{}\n```";
    let record = "<!-- agent-board-dispatch: x -->";
    for (name, mut change, rollup, runs, review_listed, want) in cases {
        let mut fake = github();
        // A base with a merge queue, which auto-merge has not been taken
        // out of.
        fake.rest
            .get_mut(&format!("{API_ROOT}repos/{REPO}/rules/branches/main"))
            .unwrap()
            .3
            .as_array_mut()
            .unwrap()
            .push(json!({"type": "merge_queue"}));
        let no_merge = change.as_object_mut().unwrap().remove("noMerge").is_some();
        change["timelineItems"] = json!({"nodes": []});
        fake.pulls.insert(470, pull("pull-470", change));
        // A second page the brief does not read.
        let listing = format!("{API_ROOT}repos/{REPO}/pulls?state=open&per_page=100");
        let first = fake.rest.remove(&listing).unwrap();
        fake.rest.insert(
            listing.clone(),
            (first.0, first.1, Some(format!("{listing}&page=2")), first.3),
        );
        let mut cfg = config();
        // Without it, the poll takes a conflict as a fix round.
        cfg.policy.rebase_rounds = 1;
        if no_merge {
            cfg.policy.no_merge.push(REPO.into());
        }
        if let Some(listed) = review_listed {
            fake.page(&review_runs, None, None, listed);
            cfg.policy.reruns = true;
        }
        let briefed = Briefed {
            fake,
            rollup,
            // Newest first: a plan someone else edited, one dispatched, one
            // waiting, an issue a pull request closes, and a plan that is
            // not a writer's.
            issues: json!([
                issue(5, 1, json!([comment(BOT, 1, Some("someone"), plan)])),
                issue(
                    4,
                    0,
                    json!([comment(BOT, 1, None, plan), comment(BOT, 2, None, record)])
                ),
                issue(3, 1, json!([comment(BOT, 1, None, plan)])),
                issue(2, 1, json!([])),
                issue(1, 0, json!([comment("someone", 1, None, plan)])),
            ]),
            runs,
        };
        let workflow = Workflow {
            repository: DISPATCH.into(),
            file: "dispatch.yml".into(),
        };
        let client = ReadOnly(briefed);
        let second = format!("{listing}&page=2");
        let read = brief::read(&client, cfg, &workflow, REPO, now()).unwrap();
        assert!(client.0.fake.writes.borrow().is_empty(), "{name}: wrote");
        assert!(
            !client
                .0
                .fake
                .sent
                .borrow()
                .iter()
                .any(|(url, _)| *url == second),
            "{name}: read past the first page"
        );
        assert!(read.more_pulls, "{name}");
        assert_eq!(read.errors, Vec::<String>::new(), "{name}");
        let pulls: Vec<_> = read.pulls.iter().map(|p| (p.number, p.next)).collect();
        assert_eq!(pulls, [(470, want)], "{name}: {}", read.pulls[0].reason);
        let issues: Vec<_> = (read.issues.iter())
            .map(|i| (i.number, i.plan_waiting))
            .collect();
        assert_eq!(issues, [(4, false), (3, true), (1, false)], "{name}");
        assert_eq!(
            read.to_string().lines().count(),
            6 + read.runs.len(),
            "{name}"
        );
    }
}
