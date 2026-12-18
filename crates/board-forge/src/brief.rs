//! `agent-board brief -R OWNER/REPO` (docs/operator.md#repository-brief): a
//! repository controller's starting point, read only. Each open pull request
//! of the bot, with what it is and the one thing it needs next, the dispatch
//! runs in flight for the repository, and its open issues that have a plan
//! waiting or no pull request yet, newest first.
//!
//! The next step is the poll's own: the brief runs the poll's preview
//! ([`poll::run`] without an apply) on the one repository, and only
//! [`next_step`] adds to it. The client refuses writes, and nothing is kept.
use crate::changes::diff::Workflow;
use crate::github::{API_ROOT, Transport};
use crate::plan;
use crate::poll::{
    self, ACTIONS_BOT_ID, Rest, RestResponse, Stepped, WaitReason, next_link, validate_repository,
};
use crate::supervise::run_title;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::cell::Cell;
use std::fmt;
use time::OffsetDateTime;

pub const BRIEF_SCHEMA: &str = "agent-board/brief/v1";
/// Open pull requests one brief reads: one page, newest first.
pub const PULL_PAGE: u64 = 100;
/// Open issues one brief reads: one page, newest first.
pub const ISSUE_PAGE: u64 = 50;
/// The last comments of each issue read for a plan.
pub const ISSUE_COMMENTS: u64 = 20;
/// Dispatch runs read of each active status: one page.
pub const RUN_PAGE: u64 = 100;
/// The statuses of a dispatch run in flight, as the poll has them.
const ACTIVE_RUNS: [&str; 5] = ["queued", "in_progress", "waiting", "pending", "requested"];

pub(crate) const PULLS_QUERY: &str = r#"query($owner: String!, $name: String!, $pulls: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequests(states: OPEN, first: $pulls, orderBy: {field: CREATED_AT, direction: DESC}) {
      nodes { number title url isDraft mergeable headRefOid
        author { __typename login }
        mergeQueueEntry { state } autoMergeRequest { enabledAt }
        commits(last: 1) { nodes { commit { statusCheckRollup { state } } } }
        reviews(last: 50, states: [APPROVED, CHANGES_REQUESTED]) { nodes { state submittedAt
          author { __typename login ... on Bot { databaseId } } commit { oid } } } }
      pageInfo { hasNextPage }
    }
  }
}"#;

pub(crate) const ISSUES_QUERY: &str = r#"query($owner: String!, $name: String!, $issues: Int!, $comments: Int!) {
  repository(owner: $owner, name: $name) {
    issues(states: OPEN, first: $issues, orderBy: {field: CREATED_AT, direction: DESC}) {
      nodes { number title url createdAt
        closedByPullRequestsReferences(first: 1, includeClosedPrs: false) { totalCount }
        comments(last: $comments) { nodes { url body createdAt lastEditedAt author { login } editor { login } } } }
      pageInfo { hasNextPage }
    }
  }
}"#;

/// What a brief says of one repository.
#[derive(Debug, Serialize)]
pub struct Brief {
    pub schema: &'static str,
    pub repository: String,
    pub bot: String,
    pub pulls: Vec<Pull>,
    /// The repository has more open pull requests than the page read.
    pub more_pulls: bool,
    pub runs: Vec<Run>,
    /// More dispatch runs are in flight than the pages read.
    pub more_runs: bool,
    pub issues: Vec<Issue>,
    /// The repository has more open issues than the page read.
    pub more_issues: bool,
    /// What failed in the poll's preview, which may leave a pull request
    /// without a step of its own.
    pub errors: Vec<String>,
}

/// An open pull request of the bot, as read together with its step.
#[derive(Debug, Serialize)]
pub struct Pull {
    pub number: u64,
    pub title: String,
    pub url: String,
    pub head: String,
    pub draft: bool,
    /// Whether it conflicts with its base; null while GitHub works it out.
    pub conflicts: Option<bool>,
    /// The newest verdict of the operator or the review job, at any head.
    pub verdict: Option<Verdict>,
    pub checks: Checks,
    pub merge_queue: bool,
    pub auto_merge: bool,
    /// The dispatch run for it that is queued or running.
    pub run: Option<String>,
    pub next: Next,
    pub reason: String,
}

#[derive(Debug, Serialize)]
pub struct Verdict {
    /// `approved` or `changes-requested`.
    pub state: &'static str,
    /// The operator's login, or `review job`.
    pub by: String,
    /// The head it reviewed.
    pub commit: String,
}

/// The head's combined check state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Checks {
    Passed,
    Pending,
    Failed,
    None,
}

impl Checks {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Pending => "pending",
            Self::Failed => "failed",
            Self::None => "none",
        }
    }
}

/// The one thing a pull request needs next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Next {
    WaitRun,
    WaitReview,
    RerunReview,
    Fix,
    Rebase,
    Merge,
    Queue,
    Person,
}

impl Next {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::WaitRun => "wait-run",
            Self::WaitReview => "wait-review",
            Self::RerunReview => "rerun-review",
            Self::Fix => "fix",
            Self::Rebase => "rebase",
            Self::Merge => "merge",
            Self::Queue => "queue",
            Self::Person => "person",
        }
    }
}

/// A dispatch run for an item of the repository, queued or running.
#[derive(Debug, Serialize)]
pub struct Run {
    pub kind: String,
    pub number: u64,
    pub status: String,
    pub url: String,
    pub created_at: String,
}

/// An open issue with a plan waiting or no open pull request that closes it.
#[derive(Debug, Serialize)]
pub struct Issue {
    pub number: u64,
    pub title: String,
    pub url: String,
    pub created_at: String,
    /// Among the last [`ISSUE_COMMENTS`] comments, the plan dispatch would
    /// take has no writer's dispatch record after it ([`plan::plan_waiting`]).
    pub plan_waiting: bool,
    /// Open pull requests that close it, at most one counted.
    pub pull_requests: u64,
}

/// Read the brief of `repository`. `client` should refuse writes, as
/// [`crate::watch::changes::ReadOnly`] does; the poll's preview writes none.
pub fn read<C: Rest + Transport>(
    client: &C,
    mut config: poll::Config,
    dispatch: &Workflow,
    repository: &str,
    now: OffsetDateTime,
) -> Result<Brief> {
    validate_repository(repository)?;
    let (owner, name) = repository.split_once('/').context("repository")?;
    let (mut pulls, more_pulls) = pulls(client, (owner, name), &config)?;
    let (runs, more_runs) = runs(client, dispatch, repository)?;
    let writers = [config.operator.as_str(), config.bot.as_str()];
    let (issues, more_issues) = issues(client, (owner, name), &writers)?;
    // These read beyond the repository, for direction that is not a step of
    // its pull requests.
    let policy = &mut config.policy;
    policy.operator_comments.clear();
    policy.notifications = None;
    policy.notification_intake = None;
    policy.lock_items = None;
    policy.maintainer_report = None;
    // The poll then decides an auto-merge head GitHub has not queued
    // through all its merge gates, and merges it only where it may land.
    policy.recover_auto_merge_queue = true;
    let listing = OnePage {
        client,
        url: format!("{API_ROOT}repos/{repository}/pulls?state=open&per_page={PULL_PAGE}"),
        more: Cell::new(false),
    };
    let follow = [repository.to_owned()];
    let outcome = poll::run(
        &listing,
        &listing,
        &config,
        poll::State::default(),
        &[],
        &follow,
        None,
        now,
    )?;
    for pull in &mut pulls {
        let step = outcome
            .steps
            .iter()
            .find(|s| s.number == pull.number && s.repository.eq_ignore_ascii_case(repository));
        pull.run = runs
            .iter()
            .find(|r| r.number == pull.number)
            .map(|r| r.url.clone());
        (pull.next, pull.reason) = next_step(step, pull);
    }
    Ok(Brief {
        schema: BRIEF_SCHEMA,
        repository: repository.to_owned(),
        bot: config.bot.clone(),
        pulls,
        more_pulls: more_pulls || listing.more.get(),
        runs,
        more_runs,
        issues,
        more_issues,
        errors: (outcome.failed_operations.into_iter())
            .chain((outcome.lines.into_iter()).filter(|line| line.ends_with(" deferred: budget")))
            .collect(),
    })
}

/// The next step of `pull` and why: the poll's `step` where it decided one,
/// onto the brief's list. The brief's rules that the poll does not have
/// are only these, here:
///
/// - a dispatch run for the pull request that is in flight is waited on,
///   unless the poll leaves it to a person;
/// - a pull request the poll decided no step for (a read that failed, or
///   its request budget spent) needs a person.
///
/// The rest only names the poll's step: its runs and reruns, which it
/// starts itself, as waits on a run, and its merge of a head with
/// auto-merge set, which it decides with `recover_auto_merge_queue` on
/// ([`read`]), as queueing it directly.
pub fn next_step(step: Option<&Stepped>, pull: &Pull) -> (Next, String) {
    let Some(step) = step else {
        return (
            Next::Person,
            "the poll decided no step for it (a read failed or its request budget ran out); see the errors".into(),
        );
    };
    let next = match (step.action, step.waiting) {
        ("merge", _) if pull.auto_merge => Next::Queue,
        ("merge", _) => Next::Merge,
        ("fix" | "continue" | "answer", _) => Next::Fix,
        ("rebase" | "update", _) => Next::Rebase,
        ("review" | "review rerun", _) => Next::RerunReview,
        // What the poll takes by itself before it decides again.
        (
            "run rerun" | "check rerun" | "triage" | "triage-grant" | "ready" | "refund"
            | "retitle",
            _,
        ) => Next::WaitRun,
        ("wait", WaitReason::Unreviewed) => Next::WaitReview,
        (
            "wait",
            WaitReason::Run { .. } | WaitReason::Followed { .. } | WaitReason::Queue { .. },
        ) => Next::WaitRun,
        // A label's skip waits on a person; this one follows GitHub.
        ("skip", WaitReason::Followed { .. }) if pull.auto_merge || pull.merge_queue => {
            Next::WaitRun
        }
        // needs-human, a wait on a person, a label's skip, closing it as
        // stale, and any step the poll adds later.
        _ => Next::Person,
    };
    match &pull.run {
        Some(run) if next != Next::Person => (
            Next::WaitRun,
            format!(
                "dispatch run {run} is in flight for it; the poll: {}",
                step.reason
            ),
        ),
        _ => (next, step.reason.clone()),
    }
}

/// The poll's client, which reads only the first page of the repository's
/// open pull requests, as the brief does, and says when there are more.
struct OnePage<'a, C> {
    client: &'a C,
    url: String,
    more: Cell<bool>,
}

impl<C: Rest> Rest for OnePage<'_, C> {
    fn network_requests(&self) -> Option<usize> {
        self.client.network_requests()
    }

    fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<RestResponse> {
        let mut response = self.client.get(url, validator)?;
        if url == self.url && response.link.take().and_then(|l| next_link(&l)).is_some() {
            self.more.set(true);
        }
        Ok(response)
    }

    fn download(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
        self.client.download(url, limit)
    }

    fn send(&self, method: &str, url: &str, body: &Value) -> Result<(u16, Value)> {
        self.client.send(method, url, body)
    }
}

impl<C: Transport> Transport for OnePage<'_, C> {
    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        self.client.graphql(query, variables)
    }
}

fn str_at<'a>(value: &'a Value, pointer: &str) -> &'a str {
    value.pointer(pointer).and_then(Value::as_str).unwrap_or("")
}

fn number(node: &Value) -> Result<u64> {
    node["number"].as_u64().context("a node has no number")
}

/// The bot's open pull requests on the first page, newest first, and
/// whether there are more.
fn pulls(
    client: &impl Transport,
    (owner, name): (&str, &str),
    config: &poll::Config,
) -> Result<(Vec<Pull>, bool)> {
    let data = client.graphql(
        PULLS_QUERY,
        json!({"owner": owner, "name": name, "pulls": PULL_PAGE}),
    )?;
    let list = &data["repository"]["pullRequests"];
    let nodes = list["nodes"]
        .as_array()
        .context("the pull request list is not a list")?;
    let mut pulls = vec![];
    for node in nodes {
        // GraphQL names an app without the suffix its REST login has.
        let login = str_at(node, "/author/login");
        let author = match str_at(node, "/author/__typename") {
            "Bot" => format!("{login}[bot]"),
            _ => login.to_owned(),
        };
        if author != config.bot {
            continue;
        }
        let checks = match str_at(node, "/commits/nodes/0/commit/statusCheckRollup/state") {
            "SUCCESS" => Checks::Passed,
            "FAILURE" | "ERROR" => Checks::Failed,
            "" => Checks::None,
            _ => Checks::Pending,
        };
        pulls.push(Pull {
            number: number(node)?,
            title: str_at(node, "/title").to_owned(),
            url: str_at(node, "/url").to_owned(),
            head: str_at(node, "/headRefOid").to_owned(),
            draft: node["isDraft"] == true,
            conflicts: match str_at(node, "/mergeable") {
                "CONFLICTING" => Some(true),
                "MERGEABLE" => Some(false),
                _ => None,
            },
            verdict: verdict(node, config),
            checks,
            merge_queue: !node["mergeQueueEntry"].is_null(),
            auto_merge: !node["autoMergeRequest"].is_null(),
            run: None,
            next: Next::Person,
            reason: String::new(),
        });
    }
    Ok((pulls, list["pageInfo"]["hasNextPage"] != false))
}

/// The newest approval or change request of the operator or the review
/// job, whose author GitHub fixes by id ([`ACTIONS_BOT_ID`]).
fn verdict(pull: &Value, config: &poll::Config) -> Option<Verdict> {
    let reviews = pull.pointer("/reviews/nodes")?.as_array()?;
    reviews
        .iter()
        .filter_map(|review| {
            let by = match str_at(review, "/author/__typename") {
                "User" if str_at(review, "/author/login") == config.operator => {
                    config.operator.clone()
                }
                "Bot" if review["author"]["databaseId"] == ACTIONS_BOT_ID => "review job".into(),
                _ => return None,
            };
            let state = match str_at(review, "/state") {
                "APPROVED" => "approved",
                "CHANGES_REQUESTED" => "changes-requested",
                _ => return None,
            };
            Some((str_at(review, "/submittedAt"), state, by, review))
        })
        .max_by_key(|(at, ..)| *at)
        .map(|(_, state, by, review)| Verdict {
            state,
            by,
            commit: str_at(review, "/commit/oid").to_owned(),
        })
}

/// The dispatch runs for items of `repository` that are queued or running,
/// newest first, by the run titles dispatch gives them, and whether either
/// status has more than a page.
fn runs(client: &impl Rest, workflow: &Workflow, repository: &str) -> Result<(Vec<Run>, bool)> {
    let Workflow {
        repository: caller,
        file,
    } = workflow;
    validate_repository(caller)?;
    ensure!(
        !file.is_empty()
            && file
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
        "invalid workflow file name {file:?}"
    );
    let mut found = vec![];
    let mut more = false;
    for status in ACTIVE_RUNS {
        let url = format!(
            "{API_ROOT}repos/{caller}/actions/workflows/{file}/runs?status={status}&per_page={RUN_PAGE}"
        );
        let response = client.get(&url, None)?;
        ensure!(
            response.status == 200,
            "GET {url}: GitHub HTTP status {}",
            response.status
        );
        more |= response.link.as_deref().and_then(next_link).is_some();
        let listed = response.body["workflow_runs"]
            .as_array()
            .context("missing workflow_runs")?;
        for run in listed {
            let Some((kind, repo, number)) = run_title(str_at(run, "/display_title")) else {
                continue;
            };
            if repo.eq_ignore_ascii_case(repository) {
                found.push(Run {
                    kind: kind.to_owned(),
                    number,
                    status: status.to_owned(),
                    url: str_at(run, "/html_url").to_owned(),
                    created_at: str_at(run, "/created_at").to_owned(),
                });
            }
        }
    }
    found.sort_by(|a, b| (&b.created_at, &b.url).cmp(&(&a.created_at, &a.url)));
    Ok((found, more))
}

/// The open issues on the first page, newest first, that have a plan
/// waiting or no open pull request that closes them, and whether there are
/// more issues.
fn issues(
    client: &impl Transport,
    (owner, name): (&str, &str),
    writers: &[&str],
) -> Result<(Vec<Issue>, bool)> {
    let data = client.graphql(
        ISSUES_QUERY,
        json!({"owner": owner, "name": name, "issues": ISSUE_PAGE, "comments": ISSUE_COMMENTS}),
    )?;
    let list = &data["repository"]["issues"];
    let nodes = list["nodes"]
        .as_array()
        .context("the issue list is not a list")?;
    let mut issues = vec![];
    for node in nodes {
        let comments = (node.pointer("/comments/nodes").and_then(Value::as_array))
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .map(plan::comment)
            .collect::<Result<Vec<_>>>()?;
        let plan_waiting = plan::plan_waiting(&comments, writers);
        let pull_requests = node
            .pointer("/closedByPullRequestsReferences/totalCount")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if plan_waiting || pull_requests == 0 {
            issues.push(Issue {
                number: number(node)?,
                title: str_at(node, "/title").to_owned(),
                url: str_at(node, "/url").to_owned(),
                created_at: str_at(node, "/createdAt").to_owned(),
                plan_waiting,
                pull_requests,
            });
        }
    }
    Ok((issues, list["pageInfo"]["hasNextPage"] != false))
}

fn short(head: &str) -> &str {
    head.get(..7).unwrap_or(head)
}

impl fmt::Display for Brief {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let more = |more: bool| if more { " (more not read)" } else { "" };
        writeln!(
            f,
            "{}: {} open pull requests of {}{}, {} dispatch runs in flight{}, {} issues to start{}",
            self.repository,
            self.pulls.len(),
            self.bot,
            more(self.more_pulls),
            self.runs.len(),
            more(self.more_runs),
            self.issues.len(),
            more(self.more_issues),
        )?;
        for pull in &self.pulls {
            writeln!(
                f,
                "#{} {}: {}",
                pull.number,
                pull.next.as_str(),
                pull.reason
            )?;
            let mut facts = vec![format!("head {}", short(&pull.head))];
            if pull.draft {
                facts.push("draft".into());
            }
            facts.push(
                match pull.conflicts {
                    Some(true) => "conflicts",
                    Some(false) => "mergeable",
                    None => "mergeability unknown",
                }
                .into(),
            );
            facts.push(match &pull.verdict {
                Some(v) => format!("{} by {} at {}", v.state, v.by, short(&v.commit)),
                None => "no verdict".into(),
            });
            facts.push(format!("checks {}", pull.checks.as_str()));
            if pull.merge_queue {
                facts.push("in the merge queue".into());
            }
            if pull.auto_merge {
                facts.push("auto-merge set".into());
            }
            if let Some(run) = &pull.run {
                facts.push(format!("run {run}"));
            }
            writeln!(f, "  {}; {}", facts.join(", "), pull.url)?;
        }
        for run in &self.runs {
            writeln!(
                f,
                "run {} #{} {}: {}",
                run.kind, run.number, run.status, run.url
            )?;
        }
        for issue in &self.issues {
            let why = if issue.plan_waiting {
                "plan waiting"
            } else {
                "no pull request"
            };
            writeln!(f, "issue #{} {why}: {}", issue.number, issue.title)?;
        }
        for error in &self.errors {
            writeln!(f, "error: {error}")?;
        }
        Ok(())
    }
}
