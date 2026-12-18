//! One pass of the pull request poll, ported from the tracker's
//! `.github/poll/poll.cjs` (cgwalters-forge/agent-board#40): read the activity
//! of the operator and the bot in the watched repositories, decide one step for
//! each open pull request of the bot in the followed ones, and say when the
//! next pass is due. It previews unless the caller passes an [`Apply`].
//!
//! GET requests go through one response cache, as the control app's does
//! (cgwalters-forge/review `src/github/api.ts`): each is revalidated with
//! `If-None-Match`, or `If-Modified-Since` where GitHub sent no ETag, and a 304
//! (which costs no rate budget) reuses the stored body. The cache lives in a
//! state file the caller keeps between passes; losing it costs requests, not
//! correctness. GraphQL cannot be revalidated, so each pull request followed
//! costs one query a pass.
use crate::caps::{self, Kind};
use crate::dispatch::{GitHub, Handle, Start, StartOutcome, Target};
use crate::github::{API_ROOT, ReadTransportExhausted, Transport, is_github_login};
use crate::{Footer, overlap};
use anyhow::{Context, Result, bail, ensure};
use board_core::{NEEDS_HUMAN_LABEL as LABEL, admission};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, btree_map::Entry as MapEntry};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub(crate) mod action_first;
mod priority_turn;
use priority_turn::{PrioritySkip, PriorityTurn};
pub use priority_turn::{RedChecks, ReviewTurn};
pub mod approval;
mod base_failures;
pub mod bounds;
pub mod comments;
mod dependencies;
pub mod direction;
pub mod drafts;
pub mod lock;
pub mod notify;
mod operator_keys;
mod overlap_recovery;
pub mod pace;
mod publication;
pub mod quiet;
mod recommendations;
mod recovery;
mod recurring_blockers;
pub mod report;
pub(crate) mod review_refresh;
mod reviews;
pub mod stale;

pub use overlap_recovery::Seen as OverlapObservation;
pub use reviews::routed_review_workflow;
use reviews::{ordinary_reviews, review_key, review_reserves, review_workflow};

pub const POLL_STATE_SCHEMA: &str = "agent-board/poll-state/v1";
// Every GET and GraphQL query of one pass, 304s included. Exhaustion fails the
// rest of the pass (and so shortens the next interval), never the decisions
// already made.
pub const POLL_REQUEST_LIMIT: usize = 500;
pub const POLL_REPOSITORY_LIMIT: usize = 50;
/// The share left ([`Rest::share_left`]) a pull request's walk needs before
/// it begins: enough for its reads, a claim's read back and a round's
/// start, so that the share stops the walk between pull requests rather
/// than inside a round.
const PULL_SHARE_MARGIN: usize = 32;
const FIX_CHECKED_OUTPUTS: &str = "dispatch-fix-checked-outputs";
const FIX_REPORT_BYTES: u64 = 128 * 1024;
/// A plain stop's own bound on the run's quoted reason, whatever the length
/// of the stop's reason.
const STOP_RUN_REASON_BYTES: usize = 1000;
/// The gap after a pass that saw anything change: poll.yml's wait today.
pub const MIN_INTERVAL_SECONDS: i64 = 5 * 60;
/// The gap the idle backoff stops doubling at: four passes a day.
pub const MAX_INTERVAL_SECONDS: i64 = 6 * 60 * 60;
/// The events API serves at most this many a page; the pass reads one page.
const EVENTS_PAGE: usize = 100;
/// Runs one pass may start where it has no `wip` to share ([`Pass::admits`]),
/// as a standalone poll has none: a pass that finds (or misreads) many pull
/// requests failing at once cannot start an agent run for each. The rest
/// stay `fix` and get theirs in later passes.
pub const POLL_DISPATCH_LIMIT: usize = 3;

// The protocol poll.cjs shares with dispatch.yml and fix.toml in the tracker.
pub(crate) const MARKER: &str = "tracker-poll";
#[cfg(test)]
pub(crate) use tests::conflict_stop_fixture;
/// This poll's own: the claim a pass posts before it starts a fix round.
const CLAIM: &str = "agent-board-fix-claim";
/// On a pull request or an issue it closes: the review job's approval alone
/// does not merge it, the operator's of the head does (agent-board#293).
pub(crate) const OPERATOR_APPROVAL_LABEL: &str = "needs-operator-approval";
/// The start of the wait of a pull request that changes one of the pass's
/// `pr.operatorPaths` without the operator's approval of its head.
const OPERATOR_PATHS_WAIT: &str = "pr.operatorPaths: ";
/// Fix rounds of one pull request before its budget is exhausted, unless
/// `fixRounds` says otherwise.
pub const FIX_ROUNDS: u64 = 2;
/// The fixed budget markers were written under before `fixRounds`
/// ([`Marker::diagnosed`]).
const LEGACY_FIX_ROUNDS: u64 = 2;
/// The most `fixRounds` may ask for: each round is an agent run, and a
/// change that keeps failing cannot start runs without end. Also the
/// tracker's polling job's approval-free bound (AGENTS.md).
pub const FIX_ROUNDS_LIMIT: u64 = 5;

const STALLED_HEAD_REPORT_LIMIT: usize = 3;
/// The most `stopLapses` may ask for: review requests one pass removes.
const STOP_LAPSE_LIMIT: usize = 20;
/// After the operator's login, what a stop that requested their review says.
const REQUESTED_STOP: &str = "'s review is requested";
pub const STALLED_HEAD_SUFFIX: &str = "; stalled-head: ";
/// The ref fix runs are started at, as poll.cjs starts dispatch.yml.
const DISPATCH_REF: &str = "main";
/// fix.toml's replacement_max_commits: the series a fix may hand back.
const FIX_SERIES_MAX_COMMITS: u64 = 5;
/// The most of a review's text a fix task carries.
const REVIEW_TEXT_LIMIT: usize = 6000;
/// A finished fix run's push may not be visible yet.
const FIX_RUN_GRACE_SECONDS: i64 = 5 * 60;
/// Longer than a dispatch run may take, for a fix whose run id is unknown.
const FIX_RUN_TIMEOUT_SECONDS: i64 = crate::pass::RUN_TIMEOUT_SECONDS;
/// agentic-job's review status; the review it submits is what is read.
const REVIEW_CONTEXT: &str = "review";
/// The user id of `github-actions[bot]`, which submits agentic-job's reviews
/// with the workflow token. Fixed by GitHub, unlike a login, which an app or
/// user may share in part (`github-actions` is a free user name).
pub(crate) const ACTIONS_BOT_ID: u64 = 41898282;
/// Where the review job's marker comment opens in its review (gh-aw's safe
/// outputs footer), naming the run that wrote it.
pub(crate) const RUN_MARKER: &str = "<!-- gh-aw-agentic-workflow: ";
/// The event the review job's verdict must come from; see [`review_run_matches`].
const REVIEW_EVENT: &str = "pull_request_target";
/// The event of the review job's runs the pass starts itself, with
/// [`PollPolicy::review_pools`]; see [`reviews_head`].
const DISPATCH_EVENT: &str = "workflow_dispatch";
/// The trusted agentic-job apply failure, not arbitrary text from an agent.
const MISSING_DATA_ANNOTATION: &str =
    "the run handed back no result because required data was missing; see the run summary";
const MISSING_DATA_PAGE_LIMIT: usize = 100;

/// At most two reads per candidate, in addition to the pass's request budget.
const RUNNER_TIMEOUT_CHECK_LIMIT: usize = 5;

const GITHUB_ACTIONS_APP_ID: u64 = 15368;

const RUNNER_TIMEOUT_ANNOTATION: &str =
    "The job has exceeded the maximum execution time while awaiting a runner for 24h0m0s";
/// Where a repository's workflows are, as a run's `path` gives them.
const WORKFLOWS_DIR: &str = ".github/workflows/";
/// The connections of `PULL_QUERY` the decision reads as whole. One that is not
/// known to be complete (more than the query asks for, or no `pageInfo`)
/// leaves the pull request waiting: a label, a change request, a failed check
/// or a placeholder subject past the cut would otherwise go unseen. Checks are
/// read on with `CHECKS_QUERY` first, up to [`CHECK_PAGES`].
const CONNECTIONS: &[(&str, &str)] = &[
    ("/labels/pageInfo/hasNextPage", "labels"),
    (
        "/closingIssuesReferences/pageInfo/hasNextPage",
        "closed issues",
    ),
    ("/reviews/pageInfo/hasPreviousPage", "reviews"),
    ("/series/pageInfo/hasNextPage", "commits"),
    (
        "/commits/nodes/0/commit/statusCheckRollup/contexts/pageInfo/hasNextPage",
        "checks",
    ),
];
/// First line of the COMMENT review agentic-job leaves in place of an
/// approval it withholds (workflow/review.cjs): a human approves that head.
const WITHHELD: &str = "Approval withheld: this pull request changes the review's own gate and needs a human approval.";
const FAILED: &[&str] = &[
    "FAILURE",
    "TIMED_OUT",
    "CANCELLED",
    "ACTION_REQUIRED",
    "STARTUP_FAILURE",
    "ERROR",
];
const PASSED: &[&str] = &["SUCCESS", "SKIPPED", "NEUTRAL"];
const CONFLICTING: &str = "CONFLICTING";
/// The merge state of a head behind a base that requires it up to date.
const BEHIND: &str = "BEHIND";
// The harness's words where an author's should be (cgwalters-forge/tracker#517).
const PLACEHOLDER_PREFIX: &str = "Agent run ";
const PARTIAL_TITLE_PREFIX: &str = "[partial:";
const PARTIAL_BODY_PREFIX: &str = "**Partial work.**";
/// The most GitHub takes for a pull request's title and description; a head
/// commit whose message does not fit is not copied, cut, into them.
const TITLE_LIMIT: usize = 256;
const BODY_LIMIT: usize = 65536;
/// The words by which a pull request's description closes an issue on merge.
const CLOSING: &[&str] = &[
    "close", "closes", "closed", "fix", "fixes", "fixed", "resolve", "resolves", "resolved",
];
// agentic-job's checkpoint (v0.5.1, its `check/checkpoint.rs`): a fenced JSON
// block in a pull request's body, or in a continuation's commit message, that
// keeps unfinished work a draft. Read as strictly as check reads it.
const CHECKPOINT_FENCE: &str = "```checkpoint";
const CHECKPOINT_MAX_BYTES: usize = 8 << 10;
const CHECKPOINT_REASONS: &[&str] = &["budget", "runtime", "cap", "incomplete"];
/// The reasons `continuation.pools` may route: running out is what a larger
/// pool helps with, and `incomplete` is the agent's own judgment.
const CONTINUATION_POOL_REASONS: &[&str] = &["budget", "runtime", "cap"];
/// Continuation rounds of one pull request, unless the policy says otherwise.
pub const CONTINUATION_ROUNDS: u64 = 2;
/// The most `continuation.rounds` may ask for: a run that checkpoints every
/// time cannot be continued without end.
pub const CONTINUATION_ROUNDS_LIMIT: u64 = 5;
/// The most `rebaseRounds` may ask for: a base that keeps moving under an
/// approved head, or a rebase that never lands, cannot start runs without end.
pub const REBASE_ROUNDS_LIMIT: u64 = 3;
/// The events that are activity on an issue, a pull request or a branch.
const ACTIVITY_EVENTS: &[&str] = &[
    "IssueCommentEvent",
    "IssuesEvent",
    "PullRequestEvent",
    "PullRequestReviewEvent",
    "PullRequestReviewCommentEvent",
    "PushEvent",
];

// The merge queue the poll owns where the policy's `mergeQueue` asks it to
// (cgwalters-forge/agent-board#91); see [`Pass::removal`].
/// Re-queues of one head after removals that were not its own failure, unless
/// the policy says otherwise. Without a cap a failure the poll misreads as a
/// cascade would cycle through the queue, spending CI on every pass.
pub const QUEUE_TRIES: u64 = 3;
/// The most `mergeQueue.tries` may ask for.
pub const QUEUE_TRIES_LIMIT: u64 = 10;
/// The queue entries read for an overlap ahead, and the files of each.
pub(crate) const QUEUE_READS: u64 = 50;
/// Merge-group runs of one entry whose jobs are read, and the merge-group
/// runs of the repository listed (one page) to find them.
const QUEUE_RUN_READS: usize = 3;
const QUEUE_RUNS_PAGE: u64 = 100;
/// The most of a failing job's annotations a fix task carries.
const QUEUE_LOG_LIMIT: usize = 2000;
/// The most of one text the queue state keeps in a marker.
const QUEUE_TEXT_LIMIT: usize = 200;
/// The most failed jobs of one merge-group run the queue state keeps, so a
/// workflow with many failing jobs cannot grow the marker without bound.
const QUEUE_JOBS_LIMIT: usize = 20;
/// The branch GitHub runs a merge group on: `gh-readonly-queue/BASE/pr-N-SHA`.
const QUEUE_BRANCH_PREFIX: &str = "gh-readonly-queue/";
/// `brokerOutage` (agent-board#108): tracker's outage issues, as its
/// `.github/poll/broker.cjs` writes them, are read with one page of each of
/// open and recently closed ones; a fuller list is not read on.
const OUTAGE_LABEL: &str = "outage";
pub(crate) const OUTAGE_MARKER: &str = "<!-- tracker-broker-outage -->";
const OUTAGE_ISSUE_LIMIT: usize = 30;
/// How long after its close an outage still refunds a run: passes are at most
/// [`MAX_INTERVAL_SECONDS`] apart, so a few of them see it.
const OUTAGE_CLOSED_SECONDS: i64 = 2 * 24 * 60 * 60;
/// The most `leadSeconds` may reach back before an issue was opened: a run in
/// flight when the broker went down started at most a run's timeout before.
const OUTAGE_LEAD_LIMIT: u64 = FIX_RUN_TIMEOUT_SECONDS as u64;
const FAILED_RUNS: &[&str] = &["failure", "timed_out"];
/// The conclusion of an agent run whose failed jobs [`PollPolicy::reruns`]
/// runs once more. Not `cancelled`: cancelling is how a person stops one.
pub const RERUN_CONCLUSION: &str = "failure";
/// The review job's, which pushes nothing, so a cancelled one too.
const REVIEW_RERUN_CONCLUSIONS: &[&str] = &[RERUN_CONCLUSION, "cancelled"];
/// How long after a run was created [`PollPolicy::reruns`] still re-runs it,
/// so it ended in that time too: so that switching it on re-runs no old
/// failure, a refused rerun is not asked for past it, and the workflow a
/// rerun runs, as its first event had it, is at most this old.
pub const RERUN_WINDOW_SECONDS: i64 = 24 * 60 * 60;

/// Give an accepted rerun time to become visible without retrying its POST.
const CHECK_RERUN_START_SECONDS: i64 = 10 * 60;

/// The review job's runs of one head read, newest first, for whether one
/// was re-run already ([`Pass::review_rerun`]).
const REVIEW_RUN_READS: u64 = 10;

/// Which jobs of a run a rerun asks for. A review run reruns all of them, as
/// its registration job mints a single-use key for the agent job (#1296).
#[derive(Clone, Copy)]
enum RerunJobs {
    All,
    Failed,
}

#[derive(Default)]
struct CheckRerun {
    checks: BTreeMap<String, String>,
    restart: Option<DeferredReview>,
    pool: Option<String>,
}

impl CheckRerun {
    fn jobs(&self) -> RerunJobs {
        if self.restart.is_some() {
            RerunJobs::All
        } else {
            RerunJobs::Failed
        }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DeferredReview {
    run: u64,
    attempt: u64,
    jobs: BTreeSet<u64>,
}

#[derive(Default)]
struct CheckPlan {
    runs: BTreeMap<u64, CheckRerun>,
    held: Option<(DeferredReview, String)>,
}

impl RerunJobs {
    /// The Actions API endpoint under `runs/ID/` that asks for these jobs.
    fn endpoint(self) -> &'static str {
        match self {
            Self::All => "rerun",
            Self::Failed => "rerun-failed-jobs",
        }
    }
}

/// The step that re-runs the review job's failed run ([`Pass::review_rerun`]).
const REVIEW_RERUN: &str = "review rerun";
/// The step that starts the review job for a head ([`Pass::review_start`]).
const REVIEW: &str = "review";
/// The review job's runs the pass started, read newest first since the start
/// of the previous day (UTC), one page: a head with none of them is due one.
const REVIEW_DISPATCH_READS: u64 = 100;
/// How long a review start reserved for a head may go unlisted before a
/// person is asked: the start is never sent twice ([`Pass::review_unlisted`]).
const REVIEW_START_SECONDS: i64 = 10 * 60;
/// A repository's comments read for the review starts reserved within
/// [`REVIEW_START_SECONDS`], one page ([`Pass::review_reservations`]).
const REVIEW_RESERVATION_READS: u64 = 100;
/// What a review start's claim is a claim of, as its comment says.
const REVIEW_START: &str = "Review start";
const REVIEW_RESERVED: &str =
    "the review job's start for the head is reserved, its run not listed yet";
const REVIEW_CLAIMED: &str = "review start claim is awaiting its reservation";

const CHECK_RERUN: &str = "check rerun";

/// The step that re-runs a round's failed run ([`started`]).
const RUN_RERUN: &str = "run rerun";
/// What a rerun's line ends with once its jobs were asked for again.
const RE_RUN: &str = "re-run";
/// Why a head with no verdict waits, which [`Pass::review_rerun`] looks behind.
const NO_REVIEW: &str = "no approving review of the head yet";
/// What the waits the poll follows by itself say ([`Stepped::progress`]):
/// a round's run, a broker outage, checks, mergeability, the merge queue,
/// a check rerun and the review job's run.
const RUNNING: &str = " is running for ";
const OUTAGE_OPEN: &str = ", which is still open";
const CHECKS_PENDING: &str = "checks pending: ";
const MERGEABILITY: &str = "mergeability with ";
const AHEAD_IN_QUEUE: &str = " and is ahead in the merge queue; ";
const CLAIM_AWAITING: &str = "check rerun claim is awaiting its reservation";
const RERUN_UNFINISHED: &str = "reserved check rerun has not finished";
const REVIEWS_THE_HEAD: &str = " reviews the head";
/// What a review run that GitHub never started says instead
/// ([`Pass::queued_review`]).
const REVIEW_QUEUED_WITHOUT_JOBS: &str = " is still queued without jobs past the run timeout; infrastructure stop, the review stays required and the run is left to start";
/// The conclusion a stale fix run ([`stale_run_seconds`]) is decided with.
const STALE_CONCLUSION: &str = "stale";
/// The skips of a pull request already on its way to a merge.
const QUEUED: &str = "already queued";
const AUTO_MERGE: &str = "auto-merge already on";
const AUTO_MERGE_QUEUE_REQUIRED: &str = "auto-merge recovery requires a merge queue on the base";
/// Why a head the review job withheld its approval of ([`WITHHELD`]) waits.
const WITHHELD_WAIT: &str =
    "the review withheld its approval of the head; it needs a human approval";
/// Why the bot's clean, green draft on a `pr.noMerge` base waits: a draft
/// is the finished state there, and only the operator promotes it.
const PROMOTE_WAIT: &str = "a midstream draft, waiting for promotion";
/// Why the bot's midstream draft whose own words say it is unfinished or
/// untested ([`untested`]) waits with `continuation.untested` off: it is not
/// ready to promote, and nothing continues it until the operator does.
const UNTESTED_WAIT: &str = "a midstream draft that says it is untested, waiting for the operator";
/// How a round outside the caller's fix bounds is skipped: the operator
/// takes it, labelled or not.
pub(crate) const LEFT_TO_OPERATOR: &str = "left to the operator: ";
/// Why a step, after its repository, is left to the operator with
/// [`PollPolicy::own_space_only`].
pub(crate) const NOT_OURS: &str =
    "is outside our own space (pr.ownSpaceOnly), so the pass writes nothing there";
/// Why stage 2 skips a pull request outside our own space with
/// [`PollPolicy::fix_plans`]: someone else's, or one with a midstream pull
/// request ([`Pass::planned_upstream`]).
pub(crate) const FIX_PLANS_UPSTREAM: &str =
    "fixPlans follows upstream fixes through the midstream pull request";
/// Why a step, after its repository, is left to the operator on the bot's
/// own pull request there with [`PollPolicy::fix_plans`]: one outside
/// [`AUTHORED_STEPS`] ([`Config::held_in`]).
pub(crate) const FIX_PLANS_HELD: &str =
    "is outside our own space, where fixPlans takes only the bot's own rounds";
/// The steps the pass takes on the bot's own pull request outside our own
/// space, where [`Config::writes_in`] would hold every write: the operator
/// lets the bot act on what it authored in any repository. They are its
/// runs (a fix, continuation, rebase or answer round, or a rerun of the
/// caller's run) with their markers, a round given back, bringing it up to
/// date with its base and retitling it from its head, each written only on
/// that pull request ([`Pass::authored`]). A merge, a stop's label or review
/// request, a close, or a rerun of the repository's own checks or review
/// stays the operator's: it needs a maintainer's permissions there, or is
/// theirs to decide.
pub(crate) const AUTHORED_STEPS: &[&str] = &[
    "triage",
    "triage-grant",
    "fix",
    "continue",
    "rebase",
    "answer",
    RUN_RERUN,
    "refund",
    "update",
    "retitle",
];

/// agentic-job's apply pushes a round's commit to a head repository other
/// than the bot's own fork only where that repository's default branch has
/// this file naming it on a line of its own, as its own workflows would run
/// the commit with their secrets. The poll reads it only to save a round
/// apply would refuse (agent-board#598); apply stays the check.
const OWNER_BRANCHES: &str = safe_outputs::apply::push::OWNER_BRANCHES;
/// More than this is not an opt-in file, as apply reads it.
const OWNER_BRANCHES_MAX: usize = 4096;

// Both writes admit only the head we approved. A queue is required by the base
// branch's rules, not an auto-merge fallback; GitHub owns revalidation after
// admission. Auto-merge remains excluded because it can admit a later push.
pub(crate) const MERGE: &str = "mutation($id: ID!, $head: GitObjectID!) { mergePullRequest(input: {pullRequestId: $id, mergeMethod: REBASE, expectedHeadOid: $head}) { clientMutationId } }";
pub(crate) const ENQUEUE: &str = "mutation($id: ID!, $head: GitObjectID!) { enqueuePullRequest(input: {pullRequestId: $id, expectedHeadOid: $head}) { clientMutationId } }";
// A head behind a base that requires it up to date, which GitHub refuses to
// merge (#273), is rebased onto the base instead; the new head is reviewed
// again before it merges.
const UPDATE: &str = "mutation($id: ID!, $head: GitObjectID!) { updatePullRequestBranch(input: {pullRequestId: $id, expectedHeadOid: $head, updateMethod: REBASE}) { clientMutationId } }";
/// `pr.foldRounds`: a superseded marker of the bot's, hidden as outdated.
/// Its body stays readable through the API, so the markers and claims are
/// read back as before (gh-aw's `hide-older-comments` does the same for its
/// own comments).
const MINIMIZE: &str = "mutation($id: ID!) { minimizeComment(input: {subjectId: $id, classifier: OUTDATED}) { clientMutationId } }";
/// The superseded markers one pass folds at most; the rest stay visible.
pub const FOLD_LIMIT: usize = 20;

/// What `PULL_QUERY` and `CHECKS_QUERY` read of each check, so a later page
/// is read as the first one is.
macro_rules! check_fields {
    ($run_age:literal, $status_age:literal) => {
        concat!(r#"nodes {
        __typename
        ... on CheckRun { id databaseId name status conclusion detailsUrl "#, $run_age, r#"checkSuite { app { databaseId } workflowRun { event workflow { databaseId } } } isRequired(pullRequestNumber: $number) }
        ... on StatusContext { id context state targetUrl description "#, $status_age, r#"isRequired(pullRequestNumber: $number) }
      } totalCount pageInfo { hasNextPage endCursor }"#)
    };
}

/// Add the workflow run's canonical path (including its REST run ID) only
/// for review failure attribution. Keep older recordings usable with it off.
fn review_failure_query(query: &'static str, enabled: bool) -> Cow<'static, str> {
    if enabled {
        query
            .replace("workflowRun { event", "workflowRun { resourcePath event")
            .into()
    } else {
        query.into()
    }
}

macro_rules! pull_query {
    ($draft:expr, $stack:expr, $run_age:literal, $status_age:literal) => { concat!(
    r#"query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      id number url title body state isDraft mergeable mergeStateStatus headRefOid headRefName baseRefOid baseRefName isCrossRepository additions deletions
      baseRepository { nameWithOwner isPrivate defaultBranchRef { name } }
      headRepository { nameWithOwner }
      author { __typename login }
      headRepositoryOwner { login }
      labels(first: 50) { nodes { name } pageInfo { hasNextPage } }
      reviewRequests(first: 100) { nodes { requestedReviewer { ... on User { login } } } pageInfo { hasNextPage } }
      comments(last: 100) { nodes { id fullDatabaseId author { __typename login } body createdAt updatedAt } pageInfo { hasPreviousPage } }
      closingIssuesReferences(first: 10) { nodes { number repository { nameWithOwner } labels(first: 50) { nodes { name } pageInfo { hasNextPage } } } pageInfo { hasNextPage } }
      autoMergeRequest { enabledAt }
      mergeQueueEntry { state }
      files(first: 100) { nodes { path changeType } pageInfo { hasNextPage } }"#,
    $draft,
    r#"
      timelineItems(last: 1, itemTypes: [REMOVED_FROM_MERGE_QUEUE_EVENT]) { nodes { ... on RemovedFromMergeQueueEvent { id createdAt reason beforeCommit { oid } } } }
      baseChange: timelineItems(last: 1, itemTypes: [BASE_REF_CHANGED_EVENT]) { nodes { ... on BaseRefChangedEvent { createdAt } } }
"#, $stack,
    r#"      reviews(last: 100) { nodes { state body submittedAt author { __typename login ... on Bot { databaseId } } commit { oid } } pageInfo { hasPreviousPage } }
      series: commits(first: 100) { nodes { commit { oid messageHeadline } } pageInfo { hasNextPage } }
      commits(last: 1) { nodes { commit { oid committedDate message statusCheckRollup { state contexts(first: 100) { "#,
    check_fields!($run_age, $status_age),
    r#" } } } } }
    }
  }
}"#
) };
}

macro_rules! draft_origin_fields {
    () => {
        "\n      updatedAt redrafts: timelineItems(last: 1, itemTypes: [CONVERT_TO_DRAFT_EVENT]) { nodes { __typename } pageInfo { hasPreviousPage } }"
    };
}

// A deleted lower branch can produce an automatic retarget instead of a
// BaseRefChangedEvent. A rewrite of the lower branch under its name is a
// BaseRefForcePushedEvent on the upper pull request; those have their own
// window so that default-branch force-pushes cannot crowd out a retarget.
macro_rules! stack_change_fields {
    () => {
        r#"      baseRef { target { oid } }
      stackChange: timelineItems(last: 100, itemTypes: [BASE_REF_CHANGED_EVENT, AUTOMATIC_BASE_CHANGE_SUCCEEDED_EVENT]) {
        nodes { __typename ... on BaseRefChangedEvent { id createdAt previousRefName } ... on AutomaticBaseChangeSucceededEvent { id createdAt oldBase } }
        pageInfo { hasPreviousPage }
      }
      stackRewrite: timelineItems(last: 100, itemTypes: [BASE_REF_FORCE_PUSHED_EVENT]) {
        nodes { __typename ... on BaseRefForcePushedEvent { id createdAt ref { name } } }
        pageInfo { hasPreviousPage }
      }
"#
    };
}

// Keep the existing query variants stable for callers replaying recordings.
pub(crate) const PULL_QUERY: &str = pull_query!("", "", "", "");
const TIMED_PULL_QUERY: &str = pull_query!("", "", "startedAt ", "createdAt ");
pub(crate) const STACK_PULL_QUERY: &str = pull_query!("", stack_change_fields!(), "", "");
const TIMED_STACK_PULL_QUERY: &str =
    pull_query!("", stack_change_fields!(), "startedAt ", "createdAt ");
const DRAFT_ORIGIN_QUERY: &str = pull_query!(draft_origin_fields!(), "", "", "");
const TIMED_DRAFT_ORIGIN_QUERY: &str =
    pull_query!(draft_origin_fields!(), "", "startedAt ", "createdAt ");
const STACK_DRAFT_ORIGIN_QUERY: &str =
    pull_query!(draft_origin_fields!(), stack_change_fields!(), "", "");
const TIMED_STACK_DRAFT_ORIGIN_QUERY: &str = pull_query!(
    draft_origin_fields!(),
    stack_change_fields!(),
    "startedAt ",
    "createdAt "
);

/// What one list query says of a repository's open pull requests labelled
/// [`LABEL`], so that those the pass would only skip take no reads of their
/// own ([`Pass::left_labelled`]).
pub(crate) const LABELLED_QUERY: &str = r#"query($owner: String!, $name: String!, $label: String!, $pulls: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequests(states: OPEN, labels: [$label], first: $pulls) {
      nodes { number headRefOid isDraft mergeable commits(last: 1) { nodes { commit { committedDate } } }
        reviews(last: 100) { nodes { state submittedAt } pageInfo { hasPreviousPage } } }
    }
  }
}"#;
/// Labelled pull requests one list query reads; any past them are read whole.
const LABELLED_READS: u64 = 100;

/// The label that holds a followed pull request for a person (agent-board#562):
/// the poll takes no step on it and never takes the label off, unlike
/// [`LABEL`], which `staleDays` and `operatorAnswers` clear.
pub const HOLD_LABEL: &str = "hold";

/// The open pull requests whose head is a pull request's head ref, in any
/// repository: a round's push to that head changes each of them too.
pub(crate) const SHARED_HEAD_QUERY: &str = r#"query($owner: String!, $name: String!, $number: Int!, $pulls: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      headRef { associatedPullRequests(states: OPEN, first: $pulls) {
        nodes { number repository { nameWithOwner } } pageInfo { hasNextPage } } }
    }
  }
}"#;
/// Promotion closes the midstream PR; its comments remain the round ledger.
pub(crate) const CONTROL_HEAD_QUERY: &str = r#"query($owner: String!, $name: String!, $number: Int!, $pulls: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      headRef { associatedPullRequests(first: $pulls) {
        nodes { number repository { nameWithOwner } } pageInfo { hasNextPage } } }
    }
  }
}"#;
/// Pull requests read that share one head; past them no round starts.
pub(crate) const SHARED_HEAD_READS: u64 = 20;
/// How far a stop's comment may be from the label written before it: another
/// pass's stop newer than this may not have its label on yet.
const STOP_WRITES_SECONDS: i64 = 60;

/// The rest of a head's checks, a page after `$after` (cgwalters-forge/agent-board#129):
/// re-running a review adds a second set of check runs, which can take a pull
/// request past one page.
macro_rules! checks_query {
    ($($age:literal),+) => { concat!(
    r#"query($owner: String!, $name: String!, $number: Int!, $after: String!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      commits(last: 1) { nodes { commit { oid statusCheckRollup { contexts(first: 100, after: $after) { "#,
    check_fields!($($age),+),
    r#" } } } } }
    }
  }
}"#
) };
}

const CHECKS_QUERY: &str = checks_query!("", "");
const TIMED_CHECKS_QUERY: &str = checks_query!("startedAt ", "createdAt ");
/// The most pages of checks read for one head, the first included. Past them
/// the pull request waits, as it did before any were read on.
const CHECK_PAGES: usize = 5;

/// The bot's pull requests from a stacked pull request's base branch: the one
/// below it in the stack ([`crate::stack`]), open or since merged.
const LOWER_QUERY: &str = r#"query($owner: String!, $name: String!, $branch: String!, $pulls: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequests(headRefName: $branch, first: $pulls, orderBy: {field: UPDATED_AT, direction: DESC}) {
      nodes { number state baseRefName isCrossRepository author { login } }
    }
  }
}"#;

/// Pull requests read from one branch; the bot opens one per branch.
const LOWER_READS: u64 = 10;

/// A pull request's newest review request events, which show who made the
/// request a stop lapse would remove ([`Pass::stop_lapse`]).
const STOP_REQUEST_QUERY: &str = r#"query($owner: String!, $name: String!, $number: Int!, $events: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      timelineItems(last: $events, itemTypes: [REVIEW_REQUESTED_EVENT, REVIEW_REQUEST_REMOVED_EVENT]) {
        nodes {
          __typename
          ... on ReviewRequestedEvent { createdAt actor { login } requestedReviewer { ... on User { login } } }
          ... on ReviewRequestRemovedEvent { actor { login } requestedReviewer { ... on User { login } } }
        }
      }
    }
  }
}"#;

/// Review request events read back for a stop lapse; one whose request is
/// not among them does not lapse.
const STOP_REQUEST_EVENTS: u64 = 20;

/// The entries of a base branch's merge queue, in its order, and their files:
/// what an approved pull request that changes the same files waits behind.
pub(crate) const QUEUE_QUERY: &str = r#"query($owner: String!, $name: String!, $branch: String!, $entries: Int!, $files: Int!) {
  repository(owner: $owner, name: $name) {
    mergeQueue(branch: $branch) { entries(first: $entries) {
      nodes { pullRequest { number files(first: $files) { nodes { path } pageInfo { hasNextPage } } } }
      pageInfo { hasNextPage }
    } }
  }
}"#;

mod checks;
mod config;
mod decision;
mod marker;
mod pull;
mod reads;
mod review_starts;
mod rounds;
mod run;
mod state;
mod walk;
pub use checks::*;
pub use config::*;
pub use decision::*;
pub use marker::*;
pub use run::*;
pub use state::*;
pub(crate) use walk::*;

#[cfg(test)]
mod tests;
