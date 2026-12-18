//! The poll's configuration and the policy it reads from the pass.

use super::*;

/// Who the pass reads and where fix runs are recorded.
pub struct Config {
    /// Whose activity is direction, and whose review of a head counts.
    pub operator: String,
    /// Whose pull requests are followed, and whose activity is state.
    pub bot: String,
    /// Where the fix runs that markers name run.
    pub dispatch_repo: String,
    /// Where the tracking issues of threads outside our own space and of
    /// someone else's pull requests are filed and found again, with their
    /// claims, and where a midstream fork with issues disabled stages its
    /// upstream's direction ([`comments::Pass::tracking_repository`]): the
    /// pass's `trackingRepo`, `dispatchRepo` unless set. Our own space is
    /// still `dispatch_repo`'s organization.
    pub tracking_repo: String,
    /// The review job's workflow file in each followed repository, whose runs'
    /// reviews of a head count as its verdict; none counts only the operator's.
    pub review_workflow: Option<String>,
    pub policy: PollPolicy,
}

/// Whether `repo` is in our own space: the organization of `dispatch_repo`,
/// or `bot`'s own account.
pub(crate) fn our_space(dispatch_repo: &str, bot: &str, repo: &str) -> bool {
    let home = dispatch_repo.split_once('/').map(|(o, _)| o);
    let ours = [home.unwrap_or(dispatch_repo), bot];
    comments::in_scope(&ours.map(|owner| format!("{owner}/*")), repo)
}

impl Config {
    /// Whether `repo` is in our own space: the organization of
    /// [`Self::dispatch_repo`], or the bot's own account.
    pub(crate) fn ours(&self, repo: &str) -> bool {
        our_space(&self.dispatch_repo, &self.bot, repo)
    }

    /// Whether the pass may write in `repo` ([`PollPolicy::own_space_only`]):
    /// a write where the bot does not maintain would at best be refused, and
    /// at worst a label or comment no one there asked for. A repository only
    /// the pass's `authored` sweep added ([`PollPolicy::bot_only`]) is
    /// written in only in our own space, with or without the option: no one
    /// chose to follow it.
    pub(crate) fn writes_in(&self, repo: &str) -> bool {
        let swept = (self.policy.bot_only.iter()).any(|r| r.eq_ignore_ascii_case(repo));
        !(self.policy.own_space_only || swept) || self.ours(repo)
    }

    /// Why stage 2 holds every step on `repo`'s pull requests but
    /// [`AUTHORED_STEPS`] on the bot's own: [`NOT_OURS`] where
    /// [`Self::writes_in`] holds its writes, or [`FIX_PLANS_HELD`]
    /// outside our own space with [`PollPolicy::fix_plans`], which plans
    /// upstream work rather than taking maintainers' steps there. None where
    /// it holds nothing.
    pub(crate) fn held_in(&self, repo: &str) -> Option<&'static str> {
        if !self.writes_in(repo) {
            Some(NOT_OURS)
        } else if self.policy.fix_plans && !self.ours(repo) {
            Some(FIX_PLANS_HELD)
        } else {
            None
        }
    }

    /// Whether `author` is the bot, whose own pull requests the pass may
    /// take [`AUTHORED_STEPS`] on where [`Self::held_in`] holds the rest.
    pub(crate) fn authored(&self, author: &str) -> bool {
        !author.is_empty() && author.eq_ignore_ascii_case(&self.bot)
    }
}

/// The optional poll settings of agent-board.json, which [`PollPolicy`] and
/// the CLI read through [`option`]: one that is not here cannot be read, so
/// the supervisor's `unset` check, which lists those a caller leaves out,
/// covers every one. A feature that ships off is switched on by naming it.
pub const POLL_OPTIONS: &[&str] = &[
    "mergeAuthors",
    "toilFixPool",
    "conflictFixPool",
    "kindPools",
    "mergeQueue",
    "continuation",
    "diagnosticPool",
    "operatorComments",
    "notifications",
    "brokerOutage",
    "operatorAnswers",
    "supervisorHolds",
    "operatorReviewFixes",
    "rebaseRounds",
    "pace",
    "lockCollaboratorItems",
    "repositoriesPerPass",
    "fixPools",
    "reviewWorkflow",
    "dispatchWorkflow",
    "generatedBy",
    "maintainerReport",
    // The pass's top-level keys of the same name, for PR follow-up only.
    "assignHolds",
    "openPrCap",
    // The pass's `pr` keys of [`PrOptions`].
    "maintainers",
    "queueOnlyRepository",
    "recoverAutoMergeQueue",
    "checkReruns",
    "waitRunnerTimeouts",
    "unstall",
    "directionFirst",
    "ownerBranches",
    "ownSpaceOnly",
    "actionFirst",
    "redChecks",
    "reviewTurn",
    "quietWaits",
    "foldRounds",
    "reviewPools",
    "reviewDispatchRepositories",
    "draftReviewRepositories",
    "readyFirstPartyDrafts",
    "headOwners",
    "noMerge",
    "operatorPaths",
    "staleDays",
    "holdDependencies",
    "agentRecovery",
    "holdMissingData",
    "stopReasons",
    "runReports",
    "reviewFailureReruns",
    "baseFailures",
    "stackRecovery",
    "fixRounds",
    "stalledHeadReports",
    "holdRecurringBlockers",
    "waitPriorFix",
    "expireQueuedFixes",
    "expireQueuedReviews",
    "staleRunHours",
    "stopRepeatedEmpty",
    "landableFirst",
    "stopLapses",
    "rebaseBehind",
    "fixRecommendations",
];

/// `key` of a config object, refused unless `table` lists it.
pub fn known<'a>(table: &[&str], value: &'a Value, key: &str) -> Result<Option<&'a Value>> {
    ensure!(table.contains(&key), "option {key} is not in its table");
    Ok(value.get(key))
}

/// agent-board.json's other top-level keys: the settings the poll requires
/// and the sections other commands read.
pub const CONFIG_KEYS: &[&str] = &[
    "operator",
    "bot",
    "dispatchRepo",
    "follow",
    "board",
    "statusReconcile",
    "epics",
    "decisions",
    "schedule",
    "review",
];

/// agent-board.json's sections that the caller's scheduler owns and
/// agent-board ignores.
pub const CALLER_CONFIG_KEYS: &[&str] = &["coordinator", "source", "branch"];

/// Refuses a key of the object `value` that none of `tables` lists. Every option
/// ships off and is switched on by naming it, so a misspelt name would
/// otherwise leave its feature off with no error (agent-board#239).
pub fn check_keys(tables: &[&[&str]], value: &Value, what: &str) -> Result<()> {
    let object = value
        .as_object()
        .with_context(|| format!("{what} is not an object"))?;
    for key in object.keys() {
        ensure!(
            tables.iter().any(|t| t.contains(&key.as_str())),
            "unknown {what} key {key}"
        );
    }
    Ok(())
}

/// Refuses an agent-board.json top-level key that none of [`POLL_OPTIONS`],
/// [`CONFIG_KEYS`] and [`CALLER_CONFIG_KEYS`] lists; each reader of the file
/// calls it.
pub fn check_config(value: &Value) -> Result<()> {
    check_keys(
        &[POLL_OPTIONS, CONFIG_KEYS, CALLER_CONFIG_KEYS],
        value,
        "agent-board config",
    )
}

/// An optional poll setting: one of [`POLL_OPTIONS`].
pub fn option<'a>(value: &'a Value, key: &str) -> Result<Option<&'a Value>> {
    known(POLL_OPTIONS, value, key)
}

/// Where pass intake stages direction for a topic-admitted fork.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IntakeRoute {
    /// The fork has its own issues, so upstream issue numbers are meaningful.
    Direct(String),
    /// The named fork has issues disabled; stage in the configured tracking repository.
    Fallback { fork: String, work: bool },
}

impl IntakeRoute {
    pub(crate) fn repository<'a>(&'a self, tracker: &'a str) -> &'a str {
        match self {
            Self::Direct(fork) => fork,
            Self::Fallback { .. } => tracker,
        }
    }
}

/// Optional settings from the caller's repository-owned agent-board.json.
/// Pool selection affects cost only, never fix authority or round limits.
#[derive(Clone, Debug, Default)]
pub struct PollPolicy {
    /// Leave current and former stacks to the operator.
    pub stack_recovery: bool,
    /// Exact base repositories left to their own maintainer (lowercase).
    pub maintainers: BTreeSet<String>,
    /// CLI-only selection, never authority to bypass the followed envelope.
    pub pull: Option<PullSelector>,
    /// `openPrCap`: opt-in repository backpressure on PR follow-up, the
    /// pass's setting or the standalone poll's; no new fix authority.
    pub open_pr_cap: Option<usize>,
    /// Pass-only: verified midstream forks, keyed by lowercase repository.
    pub open_pr_cap_exempt: BTreeSet<String>,
    pub overlap_recovery_hours: Option<u16>,
    /// Avoid parking mechanical queue failures and exhausted work on the operator.
    /// Off by default; two triages and one bounded round grant per PR.
    pub agent_recovery: bool,
    /// Prevent recovery/review work on a PR with unmet body dependencies.
    /// Off by default, bounded to ten distinct dependencies per PR.
    pub hold_dependencies: bool,
    /// Route recognized infrastructure stops to the supervisor, not the operator.
    /// Off by default; uses the existing pass write and request caps.
    pub supervisor_holds: bool,
    /// Prevent upstream/draft reads from starving ready own-space merges.
    /// Off by default; discovery and actions retain the poll's request bounds.
    pub action_first: bool,
    /// Prevent a spent walk from indefinitely deferring failed bot PRs.
    /// Off by default; discovery stays inside the existing PR authority and caps.
    pub red_checks: Option<RedChecks>,
    /// Give fresh change requests a bounded turn before ordinary PR follow-up.
    pub review_turn: Option<ReviewTurn>,
    /// Prevent re-reading, pass after pass, pull requests unchanged since a
    /// read that left them waiting on the operator alone ([`quiet`]). On unless
    /// the config sets it to `false`; each is read whole again within
    /// [`quiet::QUIET_REREAD_SECONDS`].
    pub quiet_waits: bool,
    /// Optional issue for the edited maintainer report; absent publishes nothing.
    pub maintainer_report: Option<report::Destination>,
    pub merge_authors: Vec<String>,
    /// One repository whose admission must use the merge queue, never a direct
    /// merge fallback when the branch rules change. Absent by default.
    pub queue_only_repository: Option<String>,
    /// Enqueue clean, approved own-space PRs that GitHub auto-merge left out.
    /// Off by default; uses the ordinary merge admission and pass caps.
    pub recover_auto_merge_queue: bool,
    /// The pass's `pr.headOwners`: the owners of the head repositories the bot may push
    /// to, besides its own fork, where a pull request it opened is its own
    /// ([`is_harness`]): such as an organization whose forks hold its
    /// branches. Empty (the default) is its fork alone.
    pub head_owners: Vec<String>,
    /// The pass's `pr.noMerge`: exact base repositories never merged or
    /// enqueued by the poll. Empty leaves merge decisions unchanged.
    pub no_merge: Vec<String>,
    /// Pass-only: the topic-admitted midstream forks stage 2 read, whose
    /// fix briefs get [`crate::promote::midstream_brief`]. Empty by default.
    pub midstreams: Vec<String>,
    /// Pass-only `changeSweepHours`: followed repositories, lower case, whose
    /// walk visits only these pull requests, the changes diff's; the rest
    /// are left as unchanged ([`Outcome::unchanged`]). Empty (the default)
    /// visits every one.
    pub changed: BTreeMap<String, BTreeSet<u64>>,
    /// Pass-only promotion targets: authenticated publication CI feeds the
    /// original fork PR's existing bounded fix rounds. Empty by default.
    pub publication_forks: BTreeMap<String, crate::pass::promote::Fork>,
    /// Pass-only `promote.followUpstream`: a fork PR whose publication is
    /// current and open upstream is handed over to it instead
    /// ([`publication::Promoted::Upstream`]). Off by default.
    pub follow_promoted: bool,
    /// Pass-only fail-closed scope when publication discovery is unavailable.
    pub unavailable_publication_forks: Vec<String>,
    /// The pass's `pr.operatorPaths` (agent-board#683): paths, or with a
    /// trailing `/` directories, or a JSON file's values other than its
    /// `FILE#/json/pointer` exemptions, a pull request changing any of which merges
    /// or is enqueued only on the operator's approval of its head, as under
    /// [`OPERATOR_APPROVAL_LABEL`]: what agents may target or the pass
    /// follows is the operator's to change, not the review job's. Empty (the
    /// default) checks nothing.
    pub operator_paths: Vec<String>,
    pub toil_fix_pool: String,
    /// `conflictFixPool`: the pool for a toil or rebase round whose pull
    /// request conflicts with its base, where conflicts and the other toil
    /// suit different pools (agent-board#144). Empty (the default) leaves
    /// them on `toilFixPool`.
    pub conflict_fix_pool: String,
    pub kind_pools: BTreeMap<String, String>,
    /// `mergeQueue`: the re-queues of a head the poll may make, where it owns
    /// the merge queue; none (the default) leaves a removal as it was.
    pub merge_queue: Option<u64>,
    /// Trusted job/step signatures and the merged fixes that release them.
    pub fixed_flakes: Vec<FlakeFix>,
    pub continuation: Continuation,
    /// `diagnosticPool`: where a pull request that still fails after its fix
    /// rounds gets one more, whose task carries the failing step and the end
    /// of its failure annotations, before `needs-human`. The controller did
    /// this by hand (tracker#649), and that round is what fixed them. Empty
    /// (the default) labels it after the fix rounds as before; set, a pull
    /// request gets one run more than [`Self::fix_rounds`].
    pub diagnostic_pool: String,
    /// `fixRounds`: the fix rounds of one pull request, 1 to
    /// [`FIX_ROUNDS_LIMIT`]; none is [`FIX_ROUNDS`]. Read with
    /// [`Self::fix_rounds`].
    pub fix_rounds: Option<u64>,
    /// `stalledHeadReports`: maximum public fix-limit log receipts per pass;
    /// zero disables them. This does not start research.
    pub stalled_head_reports: usize,
    /// Pause automatic fixes for a repeated PR metadata blocker.
    pub hold_recurring_blockers: bool,
    /// `waitPriorFix` (agent-board#1169): the ordinary walk starts no round
    /// on a new head while the fix recorded for the previous head may still
    /// be running, so a second round's run does not push the same branch.
    /// Off by default.
    pub wait_prior_fix: bool,

    /// Report a recorded fix still queued without jobs past the run timeout.
    pub expire_queued_fixes: bool,

    /// Report the review run a head waits on still queued without jobs past
    /// the run timeout.
    pub expire_queued_reviews: bool,

    /// `staleRunHours`: count a run still queued without jobs this long
    /// after it was created as ended ([`stale_run_seconds`]). None is
    /// [`STALE_RUN_HOURS`].
    pub stale_run_hours: Option<u64>,
    /// `stopRepeatedEmpty` (agent-board#1169): a second fix round the poll
    /// started on the same head that also pushed nothing ends the rounds
    /// there, as a spent budget does, instead of starting another, so
    /// rounds are not spent repeating a run with nothing to do. Off by
    /// default.
    pub stop_repeated_empty: bool,
    /// `landableFirst` (agent-board#1351): under `openPrCap`, only an older
    /// PR that can land soon holds younger overlapping work, and registry
    /// files ([`crate::pass::pressure::REGISTRY_PATHS`]) are no overlap.
    /// Off by default.
    pub landable_first: bool,
    /// `stopLapses` (agent-board#1329): with `assignHolds`, the most review
    /// requests of the pass's own stops on an older head one pass removes,
    /// so that the PR is followed again ([`Pass::stop_lapse`]). 0 (the
    /// default) keeps every such stop.
    pub stop_lapses: usize,
    /// `rebaseBehind` (agent-board#1419): a clean pull request of the bot's
    /// waiting on the operator, a midstream draft to promote or an own
    /// repository's head to approve, more than this many commits behind its
    /// base is rebased onto it first ([`Pass::stale_for_operator`]). 0 (the
    /// default) leaves it as it is.
    pub rebase_behind: u64,
    /// `fixRecommendations` (agent-board#1189): a bot PR's decision line
    /// reports the recommendation its recorded fix run left for the head
    /// ([`super::recommendations`]). Report only; off by default.
    pub fix_recommendations: bool,
    /// `operatorComments.repositories`: where the operator's comments start
    /// runs ([`comments`]), as `OWNER/*` or `OWNER/REPO`. Empty (the default)
    /// reads none.
    pub operator_comments: Vec<String>,
    /// `notifications`: the bot's unread notifications with these reasons
    /// are routed to the operator's handling, a peer's research run or a
    /// line for a person ([`notify`]); none (the default) reads none.
    pub notifications: Option<notify::Notifications>,
    /// Pass-only operator-direction search: upstream repository to staging route
    /// for its topic-admitted fork. None preserves standalone poll routing;
    /// empty admits only ours.
    /// Reuses the operator search cursor; `notifications` stays optional.
    pub notification_intake: Option<BTreeMap<String, IntakeRoute>>,
    /// Whether stage 4 can consider issues in the fallback tracker.
    pub(crate) notification_tracker_work: bool,
    /// `brokerOutage`: where the inference broker's outages are recorded, so
    /// that a run they failed is not charged; none (the default) charges it.
    pub broker_outage: Option<BrokerOutage>,
    /// `operatorAnswers`: the operator's comments on a pull request the poll
    /// labelled `needs-human` are the answer the label waits for, which takes
    /// it off and starts a round on them ([`comments`]). Off (the default),
    /// only a person taking the label off starts the rounds again.
    pub operator_answers: bool,
    /// `operatorReviewFixes`: route an operator's changes-requested review on
    /// the bot's PR to its bounded fix rounds, not intake triage. Off by default.
    pub operator_review_fixes: bool,
    /// The pass's existing `assignHolds`: request the operator's review instead
    /// of labelling a stop, or the standalone poll's `assignHolds`. Off by default.
    pub assign_holds: bool,
    /// `rebaseRounds`: the rebase rounds of a pull request whose
    /// only failure is a conflict with its base,
    /// counted apart from its fix rounds: a moved base is not the change's
    /// failure (agent-board#109). 0 (the default) charges them as fix rounds.
    pub rebase_rounds: u64,
    /// `pace`: each run's pool follows the usage snapshot ([`pace`]); none
    /// (the default) leaves the pools as configured.
    pub pace: Option<pace::Pace>,
    /// Pass-only preview inputs: applying rounds get these from `Apply`.
    pub preview_fix_pools: Option<Vec<String>>,
    /// The rounds' `fixPools`, which an applying pass also has in `Apply`,
    /// so that a preview paces a review restart as apply would
    /// ([`Pass::review_rerun_pools`]).
    pub fix_pools: Vec<String>,
    /// Pass-only intake allowlist, instead of a standalone kind's single pool.
    pub pass_triage_pools: Option<Vec<String>>,
    /// `lockCollaboratorItems`: the open, unlocked items in the followed
    /// repositories one pass checks, locking those with input only from
    /// collaborators ([`lock`]); none (the default) locks nothing.
    pub lock_items: Option<usize>,
    /// `repositoriesPerPass`: the followed repositories one pass takes its
    /// pull request steps in, at most, as a deterministic envelope
    /// ([`board_core::admission`]) that the next pass continues from
    /// (agent-board#182); none (the default) takes them in every followed
    /// repository, as before. Activity, the operator's comments and the lock
    /// step keep their own bounds and are not part of it.
    pub repositories_per_pass: Option<usize>,
    /// `generatedBy`: the attribution the poll's comments end with; none
    /// (the default) keeps [`crate::FOOTER`].
    pub footer: Footer,
    /// The tiers `fixPools` and `kindPools` may name for a run's pool, read
    /// from the caller's pools file by [`PollPolicy::read_tiers`] ([`pace::tiers`]);
    /// none (the default) where they name only pools.
    pub tiers: pace::Tiers,
    /// `--fix-bounds`, repeatable: the caller's bounds for its `fix` kind, one
    /// file of which a pull request must be inside for the poll to start a
    /// fix-kind run on it ([`bounds`]); none (the default) checks nothing.
    pub fix_bounds: bounds::FixBoundsSet,
    /// The pass's `fixPlans`: upstream branch fixes are planned on the tracker
    /// and accounted on their same-head midstream PR, never by upstream writes,
    /// but for the bot's own [`AUTHORED_STEPS`] on a pull request it authored
    /// upstream with no midstream PR ([`Config::held_in`]).
    pub fix_plans: bool,
    /// The pass's `pr.staleDays`: a stopped pull request of the bot's that
    /// conflicts or has changes requested, untouched by the operator for this
    /// many days, gets a fix round or is closed ([`stale`]). 0 (the default)
    /// leaves it labelled for good, as before.
    pub stale_days: u64,
    /// The pass's `reruns`: failed checks once per head, the failed jobs of
    /// a round's failed run, and all jobs of the review job's run with no
    /// review, run once more before a person is asked. Off by default.
    pub reruns: bool,
    /// The pass's `pr.checkReruns`: only the pre-fix check retry and its
    /// recovery wait. Off by default; legacy `reruns` also enables this path.
    pub check_reruns: bool,
    /// `waitRunnerTimeouts`: treat confirmed Actions runner-queue timeouts as pending.
    pub wait_runner_timeouts: bool,
    /// The pass's `pr.unstall` (agent-board#666): a pull request that would
    /// sit unseen moves or is surfaced. The review job's failed run is re-run
    /// once as with [`Self::reruns`], and one too old to re-run is a stop; a
    /// `mergeAuthors` head behind its base is brought up to date as the bot's
    /// is; and a draft whose continuation is used up or failed gets one fresh
    /// continuation round on another pool before its stop. Off by default.
    pub unstall: bool,
    /// Stop repeated recovery spending after an exact-run missing-data handback.
    /// Off by default; only the trusted apply job's annotation is evidence.
    pub hold_missing_data: bool,
    /// The pass's `pr.stopReasons` (agent-board#1119): a stop on the head a
    /// completed run left unchanged quotes that run's checked reason, which
    /// decides nothing. Off by default.
    pub stop_reasons: bool,
    /// The pass's `pr.runReports` (agent-board#1301): a fix round the poll
    /// started whose run succeeded, pushed no new head and reported in its
    /// checked hand-back why it had nothing to fix stops on that head, with
    /// that reason, instead of counting toward the next round
    /// ([`Pass::reported_empty_round`]). A plain stop that quotes its run's
    /// reason records that run, and its head is not started again when the
    /// stop's label or review request comes off ([`Pass::reported_head`]).
    /// Off by default.
    pub run_reports: bool,
    /// The pass's `pr.reviewFailureReruns` (agent-board#1119): where every
    /// failed check of the bot's unreviewed head is a job of the review
    /// workflow's `pull_request_target` run, that run is re-run once as
    /// [`Self::unstall`]'s review rerun is, instead of a fix round. Off by
    /// default.
    pub review_failure_reruns: bool,
    /// The pass's `pr.baseFailures` (agent-board#1312): where every failed
    /// check of a head that would take a fix round or stop for them alone
    /// also fails, as the same app's and workflow's check, at the tip of its
    /// base branch, the head waits instead ([`base_failures`]). Off by default.
    pub base_failures: bool,
    /// The caller's dispatch workflow, including during previews.
    pub fix_caller_workflow: Option<String>,
    /// The pass's `pr.directionFirst` (agent-board#840): the operator's
    /// direction (the `operatorComments` search or the pass's intake, then
    /// `notifications`) is read before the followed repositories' activity
    /// and pull requests rather than after them, so that a walk spending the
    /// stage's request share cannot defer it pass after pass. Off by default.
    pub direction_first: bool,
    /// The pass's `pr.ownerBranches`: a round on a head that is not the bot's
    /// fork is skipped where agentic-job's apply would refuse to push there
    /// ([`OWNER_BRANCHES`]). Off by default.
    pub owner_branches: bool,
    /// The pass's `pr.ownSpaceOnly` (agent-board#675): the pass writes only
    /// in our own space ([`Config::ours`]). A step in any other followed
    /// repository is left to the operator, a `needs-human` wait the inbox
    /// lists, with nothing written there ([`Config::writes_in`]), but on the
    /// bot's own pull requests, whose [`AUTHORED_STEPS`] it takes anywhere.
    /// Off by default.
    pub own_space_only: bool,
    /// The pass's `pr.foldRounds` (agent-board#691): once a routine marker
    /// (a round, a refund, a check rerun or review start reservation) is
    /// written, the bot's marker it supersedes is minimized as outdated at
    /// the end of the pass ([`Pass::fold`]), so a pull request shows its
    /// current round with the earlier ones folded above it rather than a
    /// comment for each. A stop is never folded: it asks a person to act.
    /// Off by default.
    pub fold_rounds: bool,
    /// The pass's `pr.reviewPools`: the pass starts the review job for a
    /// head that has no run of it, paced on these pools, and the runs it
    /// started count as the job's ([`reviews_head`]). Empty (the default)
    /// leaves reviews to the job's own `pull_request_target` runs.
    pub review_pools: Vec<String>,
    /// Explicit base-repository opt-in to ordinary dispatched review intake.
    pub review_dispatch_repositories: Vec<String>,
    pub draft_review_repositories: Vec<String>,
    /// Return unheld first-party bot drafts without checkpoints to normal review.
    pub ready_first_party_drafts: bool,
    /// Caller workflow already inventoried by pass, to avoid counting its reviews twice.
    pub review_caller_workflow: Option<String>,
    /// The pass's `wip` as its fix, rebase, continuation, answer, triage and
    /// review starts and reruns see it ([`Pass::admits`]); none, as for a
    /// standalone poll or a pass that starts no work, bounds them by
    /// [`POLL_DISPATCH_LIMIT`] instead.
    pub wip: Option<Wip>,
    /// The board's Priority rank, its option's index, of each issue on it by
    /// lower-case `OWNER/REPO#N`: a pull request's review starts in the
    /// best rank of the issues it closes, unranked last
    /// ([`Pass::start_reviews`]). Empty orders by repository and number.
    pub review_ranks: BTreeMap<String, usize>,
    /// The repositories the pass's `authored` sweep added, where only the
    /// bot's own pull requests are followed: `mergeAuthors` names whom the
    /// operator lets the pass merge, and update, in the repositories they
    /// chose, not in every one the bot has a pull request in. Outside our own
    /// space nothing is written in them ([`Config::writes_in`]). Empty (the
    /// default) follows `mergeAuthors` everywhere.
    pub bot_only: Vec<String>,
    /// With `wip`, the repositories besides the followed whose review runs
    /// [`Pass::review_census`] counts before any start: those the pass's
    /// `authored` sweep may add after its approved and intake turns.
    pub review_census: Vec<String>,
}

/// The pass's `wip` for stage 2's starts and reruns, read before it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wip {
    pub wip: usize,
    /// The runs active besides the review job's: the caller's listed and
    /// leased runs, and those earlier stages of the pass started.
    pub active: usize,
    /// Why no run starts this pass, such as another pass in progress or a
    /// listing that could not be read.
    pub held: Option<String>,
}

/// `brokerOutage`: the open or recently closed issues labelled `outage` in
/// `repository` that `author` opened with tracker's marker, each an outage
/// from `lead_seconds` before it was opened until it was closed. Only the
/// caller's configuration names them, so only that author's issues can give a
/// round back; anyone else's issue, or a plan, cannot.
#[derive(Clone, Debug, PartialEq)]
pub struct BrokerOutage {
    pub repository: String,
    pub author: String,
    pub lead_seconds: i64,
}

impl BrokerOutage {
    pub(super) fn from_json(value: Option<&Value>) -> Result<Option<Self>> {
        let Some(value) = value else {
            return Ok(None);
        };
        let object = value.as_object().context("brokerOutage is not an object")?;
        for key in object.keys() {
            ensure!(
                ["repository", "author", "leadSeconds"].contains(&key.as_str()),
                "unknown brokerOutage field {key}"
            );
        }
        let string = |key: &str| {
            object
                .get(key)
                .and_then(Value::as_str)
                .with_context(|| format!("brokerOutage {key} is not a string"))
        };
        let repository = string("repository")?;
        validate_repository(repository).context("brokerOutage repository")?;
        let author = string("author")?;
        ensure!(
            is_github_login(author),
            "brokerOutage author {author:?} is not a login"
        );
        let lead_seconds = object
            .get("leadSeconds")
            .and_then(Value::as_u64)
            .filter(|s| *s <= OUTAGE_LEAD_LIMIT)
            .with_context(|| format!("brokerOutage leadSeconds is not 0 to {OUTAGE_LEAD_LIMIT}"))?;
        Ok(Some(Self {
            repository: repository.to_owned(),
            author: author.to_owned(),
            lead_seconds: lead_seconds as i64,
        }))
    }
}

/// What a pass read of the broker's outages, for a run that failed.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Outages {
    /// Not configured, or not needed: a failed run is charged.
    #[default]
    Off,
    /// Configured but not read whole: charged too, and the reason says why.
    Unread(String),
    Read(Vec<Window>),
}

/// One outage: from `lead_seconds` before its issue was opened until it was
/// closed, or still going.
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    /// `OWNER/REPO#N`.
    pub issue: String,
    pub from: OffsetDateTime,
    pub to: Option<OffsetDateTime>,
}

/// The windows of the outage issues read (as [`slim_outage`] keeps them):
/// the configured author's, with tracker's marker, open or closed within
/// [`OUTAGE_CLOSED_SECONDS`].
pub fn outage_windows(issues: &[Value], outage: &BrokerOutage, now: OffsetDateTime) -> Vec<Window> {
    let recent = now - time::Duration::seconds(OUTAGE_CLOSED_SECONDS);
    issues
        .iter()
        .filter(|i| {
            i["marked"] == true
                && i["pull_request"] != true
                && text(i, "/user/login") == outage.author
        })
        .filter_map(|i| {
            let opened = timestamp(i["created_at"].as_str())?;
            let to = match text(i, "/state") {
                "open" => None,
                _ => Some(timestamp(i["closed_at"].as_str()).filter(|at| *at >= recent)?),
            };
            Some(Window {
                issue: format!("{}#{}", outage.repository, i["number"].as_u64()?),
                from: opened.checked_sub(time::Duration::seconds(outage.lead_seconds))?,
                to,
            })
        })
        .collect()
}

/// An outage issue as the pass keeps it: whether its body starts with the
/// marker, not the body.
pub(super) fn slim_outage(body: &Value) -> Value {
    body.as_array().map_or(Value::Null, |issues| {
        issues
            .iter()
            .map(|i| {
                json!({
                    "number": i["number"],
                    "state": i["state"],
                    "created_at": i["created_at"],
                    "closed_at": i["closed_at"],
                    "user": {"login": i["user"]["login"]},
                    "pull_request": !i["pull_request"].is_null(),
                    "marked": text(i, "/body").starts_with(OUTAGE_MARKER),
                })
            })
            .collect()
    })
}

/// `continuation`: how the bot's checkpoint drafts are continued.
#[derive(Clone, Debug, PartialEq)]
pub struct Continuation {
    /// The continuation rounds of a pull request; 0 hands every checkpoint
    /// draft to a human.
    pub rounds: u64,
    /// The pool for a checkpoint's reason, for one with more budget, time
    /// or a higher request cap; none (the default) picks as a fix round does.
    /// The `cap` pool is used once a pull request: a run that hits a raised
    /// cap too is not raised again.
    pub pools: BTreeMap<String, String>,
    /// Whether a continued pull request that agentic-job marked ready, still
    /// titled or described as partial work, gets its title and description
    /// from its head commit, which the continuation was asked to write for
    /// them (agentic-job v0.5.1 cannot change either). Off, a person writes them.
    pub retitle: bool,
    /// The runner profile (or `hosted`) on which a clean midstream draft whose
    /// own text says it is partial, incomplete or untested ([`UNTESTED_WORDS`])
    /// gets continuation rounds rather than waiting for promotion as if
    /// finished (agent-board#1058). Other continuations keep their runner. A
    /// sandbox that cannot build the project is why a profile such as a
    /// devspace is named. None (the default) leaves such a draft waiting.
    pub untested: Option<String>,
}

pub(super) const MAX_FLAKE_FIXES: usize = 20;

/// A trusted declaration, never inferred from PR or issue prose.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlakeFix {
    pub repository: String,
    pub number: u64,
    pub jobs: Vec<String>,
}

pub fn check_flake_fixes(fixes: &[FlakeFix]) -> Result<()> {
    ensure!(
        fixes.len() <= MAX_FLAKE_FIXES,
        "at most {MAX_FLAKE_FIXES} fixed flakes"
    );
    for fix in fixes {
        validate_repository(&fix.repository)?;
        ensure!(fix.number > 0, "flake fix needs a PR number");
        ensure!(
            !fix.jobs.is_empty() && fix.jobs.len() <= QUEUE_JOBS_LIMIT,
            "flake fix needs a bounded job list"
        );
        ensure!(
            fix.jobs.iter().all(|j| !j.is_empty() && plain(j) == *j),
            "flake fix jobs must be exact marker signatures"
        );
    }
    Ok(())
}

impl Default for Continuation {
    fn default() -> Self {
        Self {
            rounds: CONTINUATION_ROUNDS,
            pools: BTreeMap::new(),
            retitle: false,
            untested: None,
        }
    }
}

impl Continuation {
    pub(super) fn from_json(value: Option<&Value>) -> Result<Self> {
        let Some(value) = value else {
            return Ok(Self::default());
        };
        let object = value.as_object().context("continuation is not an object")?;
        for key in object.keys() {
            ensure!(
                ["rounds", "pools", "retitle", "untested"].contains(&key.as_str()),
                "unknown continuation field {key}"
            );
        }
        let rounds = object
            .get("rounds")
            .map(|r| {
                r.as_u64()
                    .filter(|r| *r <= CONTINUATION_ROUNDS_LIMIT)
                    .with_context(|| {
                        format!("continuation rounds is not 0 to {CONTINUATION_ROUNDS_LIMIT}")
                    })
            })
            .transpose()?
            .unwrap_or(CONTINUATION_ROUNDS);
        let pools: BTreeMap<String, String> =
            serde_json::from_value(object.get("pools").cloned().unwrap_or(json!({})))
                .context("continuation pools is not an object of strings")?;
        for (reason, pool) in &pools {
            ensure!(
                CONTINUATION_POOL_REASONS.contains(&reason.as_str()),
                "continuation pools: {reason:?} is not one of {}",
                CONTINUATION_POOL_REASONS.join(", ")
            );
            ensure!(!pool.is_empty(), "continuation pools: {reason} is empty");
        }
        let retitle = object
            .get("retitle")
            .map(|r| r.as_bool().context("continuation retitle is not a boolean"))
            .transpose()?
            .unwrap_or(false);
        // Threat: a runner name is a dispatch input the caller resolves to a
        // machine; carry only a bounded profile name, as plans do.
        let untested = object
            .get("untested")
            .map(|r| {
                r.as_str()
                    .filter(|r| crate::plan::valid_pool(r))
                    .map(str::to_owned)
                    .context("continuation untested is not hosted or a runner profile name")
            })
            .transpose()?;
        Ok(Self {
            rounds,
            pools,
            retitle,
            untested,
        })
    }
}

/// The most `operatorPaths` entries: a few bounds and pass files.
pub const OPERATOR_PATHS_LIMIT: usize = 50;

/// `staleRunHours` when the key is left out.
pub const STALE_RUN_HOURS: u64 = 48;

/// The least `staleRunHours` may ask for: a re-run keeps its run's
/// `created_at` and may start up to [`RERUN_WINDOW_SECONDS`] after it, so
/// allow for that window and the run timeout.
const STALE_RUN_HOURS_MIN: u64 = ((RERUN_WINDOW_SECONDS + FIX_RUN_TIMEOUT_SECONDS) / 3600) as u64;

/// The most `staleRunHours` may ask for: a week.
const STALE_RUN_HOURS_LIMIT: u64 = 7 * 24;

/// How long after its creation a run still queued with no job listed at
/// all is stale under `staleRunHours` `hours`: it has ended, without a
/// cancel attempt, as GitHub may never start it nor let it be cancelled.
/// A run that lists any job, queued or started, is never stale.
pub(crate) fn stale_run_seconds(hours: Option<u64>) -> i64 {
    (hours.unwrap_or(STALE_RUN_HOURS) * 3600) as i64
}

/// The keys of the pass's `pr` that agent-board.json takes at its top level
/// too, read by the same code into the same [`PollPolicy`] fields, so that
/// one `pr` block gives one policy either way. Each is a [`POLL_OPTIONS`]
/// entry; the field docs are [`PollPolicy`]'s.
#[derive(Clone, Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrOptions {
    #[serde(default)]
    pub stalled_head_reports: usize,
    #[serde(default, deserialize_with = "maintainer_names")]
    pub maintainers: Vec<String>,
    #[serde(default)]
    pub agent_recovery: bool,
    #[serde(default)]
    pub stack_recovery: bool,
    #[serde(default)]
    pub queue_only_repository: Option<String>,
    #[serde(default)]
    pub recover_auto_merge_queue: bool,
    #[serde(default)]
    pub hold_missing_data: bool,
    #[serde(default)]
    pub stop_reasons: bool,
    #[serde(default)]
    pub run_reports: bool,
    #[serde(default)]
    pub review_failure_reruns: bool,
    #[serde(default)]
    pub base_failures: bool,
    #[serde(default)]
    pub hold_dependencies: bool,
    #[serde(default)]
    pub supervisor_holds: bool,
    #[serde(default)]
    pub action_first: bool,
    #[serde(default)]
    pub red_checks: Option<RedChecks>,
    #[serde(
        default,
        deserialize_with = "priority_turn::review_turn_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub review_turn: Option<ReviewTurn>,
    /// On unless set to `false` (agent-board#1019).
    #[serde(default)]
    pub quiet_waits: Option<bool>,
    #[serde(default)]
    pub check_reruns: bool,
    #[serde(default)]
    pub wait_runner_timeouts: bool,
    #[serde(default)]
    pub unstall: bool,
    #[serde(default)]
    pub direction_first: bool,
    #[serde(default)]
    pub operator_review_fixes: bool,
    #[serde(default)]
    pub owner_branches: bool,
    #[serde(default)]
    pub own_space_only: bool,
    #[serde(default)]
    pub fold_rounds: bool,
    #[serde(default)]
    pub review_pools: Vec<String>,
    #[serde(default)]
    pub review_dispatch_repositories: Vec<String>,
    #[serde(default)]
    pub draft_review_repositories: Vec<String>,
    #[serde(default)]
    pub ready_first_party_drafts: bool,
    #[serde(default)]
    pub head_owners: Vec<String>,
    #[serde(default)]
    pub no_merge: Vec<String>,
    #[serde(default)]
    pub operator_paths: Vec<String>,
    #[serde(default)]
    pub stale_days: u64,
    #[serde(default)]
    pub fix_rounds: Option<u64>,
    #[serde(default)]
    pub hold_recurring_blockers: bool,
    #[serde(default)]
    pub wait_prior_fix: bool,
    #[serde(default)]
    pub expire_queued_fixes: bool,
    #[serde(default)]
    pub expire_queued_reviews: bool,
    #[serde(default)]
    pub stale_run_hours: Option<u64>,
    #[serde(default)]
    pub stop_repeated_empty: bool,
    #[serde(default)]
    pub landable_first: bool,
    #[serde(default)]
    pub stop_lapses: usize,
    #[serde(default)]
    pub rebase_behind: u64,
    #[serde(default)]
    pub fix_recommendations: bool,
}

// holds/v1 hashes the pass config's Debug representation. Preserve the
// disabled policy's legacy scope, as with publication-only settings.
impl std::fmt::Debug for PrOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut options = f.debug_struct("PrOptions");
        options
            .field("stalled_head_reports", &self.stalled_head_reports)
            .field("maintainers", &self.maintainers)
            .field("agent_recovery", &self.agent_recovery)
            .field("stack_recovery", &self.stack_recovery)
            .field("queue_only_repository", &self.queue_only_repository)
            .field("hold_missing_data", &self.hold_missing_data)
            .field("stop_reasons", &self.stop_reasons)
            .field("review_failure_reruns", &self.review_failure_reruns)
            .field("hold_dependencies", &self.hold_dependencies)
            .field("supervisor_holds", &self.supervisor_holds)
            .field("action_first", &self.action_first)
            .field("red_checks", &self.red_checks)
            .field("review_turn", &self.review_turn)
            .field("quiet_waits", &self.quiet_waits)
            .field("check_reruns", &self.check_reruns)
            .field("unstall", &self.unstall)
            .field("direction_first", &self.direction_first)
            .field("operator_review_fixes", &self.operator_review_fixes)
            .field("owner_branches", &self.owner_branches)
            .field("own_space_only", &self.own_space_only)
            .field("fold_rounds", &self.fold_rounds)
            .field("review_pools", &self.review_pools)
            .field(
                "review_dispatch_repositories",
                &self.review_dispatch_repositories,
            )
            .field("draft_review_repositories", &self.draft_review_repositories)
            .field("ready_first_party_drafts", &self.ready_first_party_drafts)
            .field("head_owners", &self.head_owners)
            .field("no_merge", &self.no_merge)
            .field("operator_paths", &self.operator_paths)
            .field("stale_days", &self.stale_days)
            .field("fix_rounds", &self.fix_rounds)
            .field("hold_recurring_blockers", &self.hold_recurring_blockers)
            .field("wait_prior_fix", &self.wait_prior_fix);
        if self.expire_queued_fixes {
            options.field("expire_queued_fixes", &true);
        }
        if self.expire_queued_reviews {
            options.field("expire_queued_reviews", &true);
        }
        if let Some(hours) = self.stale_run_hours {
            options.field("stale_run_hours", &hours);
        }
        if self.recover_auto_merge_queue {
            options.field("recover_auto_merge_queue", &true);
        }
        if self.base_failures {
            options.field("base_failures", &true);
        }
        if self.run_reports {
            options.field("run_reports", &true);
        }
        if self.stop_repeated_empty {
            options.field("stop_repeated_empty", &true);
        }
        if self.landable_first {
            options.field("landable_first", &true);
        }
        if self.stop_lapses > 0 {
            options.field("stop_lapses", &self.stop_lapses);
        }
        if self.rebase_behind > 0 {
            options.field("rebase_behind", &self.rebase_behind);
        }
        if self.wait_runner_timeouts {
            options.field("wait_runner_timeouts", &true);
        }
        // fix_recommendations only adds to a decision line, so it is left
        // out: turning it on decides nothing differently.
        options.finish()
    }
}

pub(super) fn maintainer_names<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Vec<String>, D::Error> {
    use serde::de::Error;
    let names = <Vec<Value> as serde::Deserialize>::deserialize(deserializer)?;
    names
        .into_iter()
        .map(|entry| match entry {
            Value::String(name) => Ok(name),
            other => Err(D::Error::custom(format_args!(
                "maintainers entry {other} must be an exact OWNER/REPO string"
            ))),
        })
        .collect()
}

impl PrOptions {
    /// The keys, as JSON names them.
    pub(super) fn keys() -> Vec<String> {
        match serde_json::to_value(Self::default()) {
            Ok(Value::Object(map)) => map
                .into_iter()
                .map(|(key, _)| key)
                // Unlike the other optional fields, an explicit null is
                // invalid, so an unset reviewTurn is omitted on serialization.
                .chain(["reviewTurn".to_owned()])
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Reads them from agent-board.json's top level.
    pub(super) fn from_config(value: &Value) -> Result<Self> {
        let mut keys = serde_json::Map::new();
        for key in Self::keys() {
            if let Some(setting) = option(value, &key)? {
                // One at a time, for an error that names the key.
                serde_json::from_value::<Self>(json!({ &key: setting }))
                    .with_context(|| format!("config {key}"))?;
                keys.insert(key, setting.clone());
            }
        }
        Ok(serde_json::from_value(Value::Object(keys))?)
    }

    /// Refuses settings out of bounds or missing what they need: `follow`,
    /// the followed repositories, and whether a review workflow is set.
    /// `at` starts each error, as `pr ` for the pass.
    pub fn check(&self, at: &str, follow: &[String], review_workflow: bool) -> Result<()> {
        let names = |list: &[String], repo: &str| list.iter().any(|r| r.eq_ignore_ascii_case(repo));
        // A wildcard or an unbounded list could silently hand off unrelated PRs;
        // a misspelled name would leave two maintainers acting on the intended repo.
        ensure!(
            self.maintainers.len() <= POLL_REPOSITORY_LIMIT,
            "{at}maintainers exceeds {POLL_REPOSITORY_LIMIT} repositories"
        );
        for repo in &self.maintainers {
            validate_repository(repo).with_context(|| format!("{at}maintainers entry {repo:?}"))?;
            ensure!(
                names(follow, repo),
                "{at}maintainers repository {repo} is not followed"
            );
        }
        if let Some(repo) = &self.queue_only_repository {
            validate_repository(repo)
                .with_context(|| format!("{at}queueOnlyRepository repository"))?;
            ensure!(
                names(follow, repo),
                "{at}queueOnlyRepository repository {repo} is not followed"
            );
        }
        ensure!(
            self.review_dispatch_repositories.len() <= POLL_REPOSITORY_LIMIT,
            "{at}reviewDispatchRepositories exceeds {POLL_REPOSITORY_LIMIT} repositories"
        );
        for repo in &self.review_dispatch_repositories {
            validate_repository(repo)?;
            ensure!(
                names(follow, repo),
                "{at}reviewDispatchRepositories repository {repo} is not followed"
            );
        }
        ensure!(
            self.review_dispatch_repositories.is_empty() || !self.review_pools.is_empty(),
            "{at}reviewDispatchRepositories needs {at}reviewPools"
        );
        ensure!(
            self.draft_review_repositories.len() <= POLL_REPOSITORY_LIMIT,
            "{at}draftReviewRepositories exceeds {POLL_REPOSITORY_LIMIT} repositories"
        );
        for repo in &self.draft_review_repositories {
            validate_repository(repo)?;
            ensure!(
                names(&self.review_dispatch_repositories, repo),
                "{at}draftReviewRepositories repository {repo} needs reviewDispatchRepositories"
            );
            ensure!(
                names(&self.no_merge, repo),
                "{at}draftReviewRepositories repository {repo} needs noMerge"
            );
        }
        ensure!(
            self.review_pools.is_empty() || review_workflow,
            "{at}reviewPools needs {at}reviewWorkflow, the workflow it starts"
        );
        ensure!(
            !self.review_failure_reruns || review_workflow,
            "{at}reviewFailureReruns needs {at}reviewWorkflow, the workflow whose runs it re-runs"
        );
        // A pooled review runs from the default branch, so its failure is
        // not on the head's checks; its own reruns are `reviewPools`'.
        ensure!(
            !self.review_failure_reruns || self.review_pools.is_empty(),
            "{at}reviewFailureReruns is not supported with {at}reviewPools"
        );
        for owner in &self.head_owners {
            ensure!(
                is_github_login(owner),
                "{at}headOwners names {owner:?}, not a login"
            );
        }
        for repository in &self.no_merge {
            validate_repository(repository).with_context(|| format!("{at}noMerge repository"))?;
        }
        ensure!(
            self.operator_paths.len() <= OPERATOR_PATHS_LIMIT,
            "{at}operatorPaths has more than {OPERATOR_PATHS_LIMIT} entries"
        );
        // As the API names a changed file: relative, no globs, no dot segments.
        for path in &self.operator_paths {
            let (file, pointer) = operator_keys::selector(path);
            let mut segments = file.strip_suffix('/').unwrap_or(file).split('/');
            ensure!(
                !file.contains('*') && segments.all(|s| !s.is_empty() && s != "." && s != ".."),
                "{at}operatorPaths entry {path:?} is not a relative path, or a directory ending in /"
            );
            if let Some(pointer) = pointer {
                ensure!(
                    !file.ends_with('/') && operator_keys::valid_pointer(pointer),
                    "{at}operatorPaths entry {path:?} needs a file and a JSON pointer starting with / (only ~0 and ~1 escapes)"
                );
            }
        }
        if let Some(red) = self.red_checks {
            red.validate(at)?;
        }
        ensure!(
            self.stale_days <= stale::STALE_DAYS_LIMIT,
            "{at}staleDays is not 0 to {}",
            stale::STALE_DAYS_LIMIT
        );
        ensure!(
            self.fix_rounds
                .is_none_or(|r| (1..=FIX_ROUNDS_LIMIT).contains(&r)),
            "{at}fixRounds is not 1 to {FIX_ROUNDS_LIMIT}"
        );
        ensure!(
            self.stale_run_hours
                .is_none_or(|h| (STALE_RUN_HOURS_MIN..=STALE_RUN_HOURS_LIMIT).contains(&h)),
            "{at}staleRunHours is not {STALE_RUN_HOURS_MIN} to {STALE_RUN_HOURS_LIMIT}"
        );
        ensure!(
            self.stalled_head_reports <= STALLED_HEAD_REPORT_LIMIT,
            "{at}stalledHeadReports is not 0 to {STALLED_HEAD_REPORT_LIMIT}"
        );
        ensure!(
            self.stop_lapses <= STOP_LAPSE_LIMIT,
            "{at}stopLapses is not 0 to {STOP_LAPSE_LIMIT}"
        );
        Ok(())
    }

    /// Sets these in `policy`.
    pub fn apply(&self, policy: &mut PollPolicy) {
        let Self {
            maintainers,
            agent_recovery,
            queue_only_repository,
            recover_auto_merge_queue,
            hold_missing_data,
            stop_reasons,
            run_reports,
            review_failure_reruns,
            base_failures,
            stack_recovery,
            hold_dependencies,
            supervisor_holds,
            action_first,
            red_checks,
            review_turn,
            quiet_waits,
            check_reruns,
            wait_runner_timeouts,
            unstall,
            direction_first,
            operator_review_fixes,
            owner_branches,
            own_space_only,
            fold_rounds,
            review_pools,
            review_dispatch_repositories,
            draft_review_repositories,
            ready_first_party_drafts,
            head_owners,
            no_merge,
            operator_paths,
            stale_days,
            fix_rounds,
            stalled_head_reports,
            hold_recurring_blockers,
            wait_prior_fix,
            expire_queued_fixes,
            expire_queued_reviews,
            stale_run_hours,
            stop_repeated_empty,
            landable_first,
            stop_lapses,
            rebase_behind,
            fix_recommendations,
        } = self.clone();
        policy.maintainers = maintainers
            .into_iter()
            .map(|r| r.to_ascii_lowercase())
            .collect();
        policy.queue_only_repository = queue_only_repository;
        policy.recover_auto_merge_queue = recover_auto_merge_queue;
        policy.agent_recovery = agent_recovery;
        policy.hold_dependencies = hold_dependencies;
        policy.hold_missing_data = hold_missing_data;
        policy.stop_reasons = stop_reasons;
        policy.run_reports = run_reports;
        policy.review_failure_reruns = review_failure_reruns;
        policy.base_failures = base_failures;
        policy.stack_recovery = stack_recovery;
        policy.action_first = action_first;
        policy.red_checks = red_checks;
        policy.review_turn = review_turn;
        policy.quiet_waits = quiet_waits.unwrap_or(true);
        policy.supervisor_holds = supervisor_holds;
        policy.check_reruns = check_reruns;
        policy.wait_runner_timeouts = wait_runner_timeouts;
        policy.unstall = unstall;
        policy.direction_first = direction_first;
        policy.operator_review_fixes = operator_review_fixes;
        policy.owner_branches = owner_branches;
        policy.own_space_only = own_space_only;
        policy.fold_rounds = fold_rounds;
        policy.review_pools = review_pools;
        policy.review_dispatch_repositories = review_dispatch_repositories;
        policy.draft_review_repositories = draft_review_repositories;
        policy.ready_first_party_drafts = ready_first_party_drafts;
        policy.head_owners = head_owners;
        policy.no_merge = no_merge;
        policy.operator_paths = operator_paths;
        policy.stale_days = stale_days;
        policy.fix_rounds = fix_rounds;
        policy.stalled_head_reports = stalled_head_reports;
        policy.hold_recurring_blockers = hold_recurring_blockers;
        policy.wait_prior_fix = wait_prior_fix;
        policy.expire_queued_fixes = expire_queued_fixes;
        policy.expire_queued_reviews = expire_queued_reviews;
        policy.stale_run_hours = stale_run_hours;
        policy.stop_repeated_empty = stop_repeated_empty;
        policy.landable_first = landable_first;
        policy.stop_lapses = stop_lapses;
        policy.rebase_behind = rebase_behind;
        policy.fix_recommendations = fix_recommendations;
    }
}

impl PollPolicy {
    pub(super) fn cap_for(&self, repository: &str) -> Option<usize> {
        crate::pass::pressure::cap_for(self.open_pr_cap, &self.open_pr_cap_exempt, repository)
    }

    pub(crate) fn handed_over(&self, repo: &str) -> bool {
        !self.maintainers.is_empty() && self.maintainers.contains(&repo.to_ascii_lowercase())
    }

    pub(crate) fn handover_line(&self) -> Option<String> {
        (!self.maintainers.is_empty()).then(|| {
            format!(
                "pr: skipped {} handed-over repositories: {}",
                self.maintainers.len(),
                self.maintainers
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
    }

    /// The fix rounds of one pull request: `fixRounds`, or [`FIX_ROUNDS`].
    pub fn fix_rounds(&self) -> u64 {
        self.fix_rounds.unwrap_or(FIX_ROUNDS)
    }

    pub fn from_json(value: &Value) -> Result<Self> {
        check_config(value)?;
        let get = |key: &str| option(value, key);
        let pr = PrOptions::from_config(value)?;
        let follow: Vec<String> =
            serde_json::from_value(value.get("follow").cloned().unwrap_or(json!([])))
                .context("config follow")?;
        pr.check("", &follow, get("reviewWorkflow")?.is_some())?;
        let continuation = Continuation::from_json(get("continuation")?)?;
        let merge_queue = match get("mergeQueue")? {
            None => None,
            Some(queue) => {
                let queue = queue.as_object().context("mergeQueue is not an object")?;
                for key in queue.keys() {
                    ensure!(
                        ["tries", "fixedFlakes"].contains(&key.as_str()),
                        "unknown mergeQueue field {key}"
                    );
                }
                let tries = queue
                    .get("tries")
                    .map(|t| {
                        t.as_u64()
                            .filter(|t| (1..=QUEUE_TRIES_LIMIT).contains(t))
                            .with_context(|| {
                                format!("mergeQueue tries is not 1 to {QUEUE_TRIES_LIMIT}")
                            })
                    })
                    .transpose()?;
                Some(tries.unwrap_or(QUEUE_TRIES))
            }
        };
        let fixed_flakes = serde_json::from_value::<Vec<FlakeFix>>(
            value
                .pointer("/mergeQueue/fixedFlakes")
                .cloned()
                .unwrap_or(json!([])),
        )
        .context("mergeQueue fixedFlakes")?;
        check_flake_fixes(&fixed_flakes)?;
        let mut policy = Self {
            pull: None,
            publication_forks: BTreeMap::new(),
            follow_promoted: false,
            unavailable_publication_forks: vec![],
            open_pr_cap: get("openPrCap")?
                .map(|cap| {
                    let cap = cap
                        .as_u64()
                        .and_then(|cap| usize::try_from(cap).ok())
                        .context("openPrCap is not a positive integer")?;
                    crate::pass::pressure::check_cap(cap)?;
                    anyhow::Ok(cap)
                })
                .transpose()?,
            open_pr_cap_exempt: BTreeSet::new(),
            overlap_recovery_hours: None,
            queue_only_repository: None,
            recover_auto_merge_queue: false,
            maintainer_report: report::Destination::from_json(get("maintainerReport")?)?,
            merge_queue,
            fixed_flakes,
            continuation,
            merge_authors: serde_json::from_value(
                get("mergeAuthors")?.cloned().unwrap_or(json!([])),
            )?,
            toil_fix_pool: serde_json::from_value(
                get("toilFixPool")?.cloned().unwrap_or(json!("")),
            )?,
            conflict_fix_pool: serde_json::from_value(
                get("conflictFixPool")?.cloned().unwrap_or(json!("")),
            )
            .context("conflictFixPool is not a string")?,
            kind_pools: serde_json::from_value(get("kindPools")?.cloned().unwrap_or(json!({})))?,
            diagnostic_pool: serde_json::from_value(
                get("diagnosticPool")?.cloned().unwrap_or(json!("")),
            )
            .context("diagnosticPool is not a string")?,
            operator_comments: comments::scopes(get("operatorComments")?)?,
            notifications: notify::Notifications::from_json(get("notifications")?)?,
            notification_intake: None,
            notification_tracker_work: false,
            broker_outage: BrokerOutage::from_json(get("brokerOutage")?)?,
            operator_answers: get("operatorAnswers")?
                .map(|a| a.as_bool().context("operatorAnswers is not a boolean"))
                .transpose()?
                .unwrap_or(false),
            operator_review_fixes: false,
            supervisor_holds: false,
            rebase_rounds: get("rebaseRounds")?
                .map(|r| {
                    r.as_u64()
                        .filter(|r| *r <= REBASE_ROUNDS_LIMIT)
                        .with_context(|| format!("rebaseRounds is not 0 to {REBASE_ROUNDS_LIMIT}"))
                })
                .transpose()?
                .unwrap_or(0),
            pace: pace::Pace::from_json(get("pace")?)?,
            preview_fix_pools: None,
            fix_pools: Vec::new(),
            pass_triage_pools: None,
            lock_items: get("lockCollaboratorItems")?
                .map(|n| {
                    n.as_u64()
                        .filter(|n| (1..=lock::LOCK_ITEMS_LIMIT as u64).contains(n))
                        .map(|n| n as usize)
                        .with_context(|| {
                            format!(
                                "lockCollaboratorItems is not 1 to {}",
                                lock::LOCK_ITEMS_LIMIT
                            )
                        })
                })
                .transpose()?,
            repositories_per_pass: get("repositoriesPerPass")?
                .map(|n| {
                    n.as_u64()
                        .filter(|n| (1..=POLL_REPOSITORY_LIMIT as u64).contains(n))
                        .map(|n| n as usize)
                        .with_context(|| {
                            format!("repositoriesPerPass is not 1 to {POLL_REPOSITORY_LIMIT}")
                        })
                })
                .transpose()?,
            footer: Footer::from_json(get("generatedBy")?)?,
            tiers: pace::Tiers::new(),
            // The CLI's `--fix-bounds`, never the config's.
            fix_bounds: bounds::FixBoundsSet::default(),
            // [`PrOptions::apply`]'s, below.
            maintainers: BTreeSet::new(),
            head_owners: Vec::new(),
            no_merge: Vec::new(),
            midstreams: Vec::new(),
            changed: BTreeMap::new(),
            operator_paths: Vec::new(),
            stale_days: 0,
            fix_rounds: None,
            stalled_head_reports: 0,
            hold_recurring_blockers: false,
            wait_prior_fix: false,
            expire_queued_fixes: false,
            expire_queued_reviews: false,
            stale_run_hours: None,
            stop_repeated_empty: false,
            landable_first: false,
            stop_lapses: 0,
            rebase_behind: 0,
            fix_recommendations: false,
            check_reruns: false,
            wait_runner_timeouts: false,
            unstall: false,
            hold_missing_data: false,
            stop_reasons: false,
            run_reports: false,
            review_failure_reruns: false,
            base_failures: false,
            stack_recovery: false,
            fix_caller_workflow: None,
            direction_first: false,
            owner_branches: false,
            fix_plans: false,
            own_space_only: false,
            action_first: false,
            red_checks: None,
            review_turn: None,
            quiet_waits: false,
            hold_dependencies: false,
            agent_recovery: false,
            fold_rounds: false,
            review_pools: Vec::new(),
            review_dispatch_repositories: Vec::new(),
            draft_review_repositories: Vec::new(),
            ready_first_party_drafts: false,
            assign_holds: get("assignHolds")?
                .map(|a| a.as_bool().context("assignHolds is not a boolean"))
                .transpose()?
                .unwrap_or(false),
            // The pass's only.
            reruns: false,
            review_caller_workflow: None,
            wip: None,
            review_ranks: BTreeMap::new(),
            bot_only: Vec::new(),
            review_census: Vec::new(),
        };
        pr.apply(&mut policy);
        Ok(policy)
    }

    /// Reads the tiers that `fix_pools` (the rounds' `fixPools`) and
    /// `kindPools` name from the caller's pools file. The other pool settings
    /// name the one pool a round must take, so a tier there is refused rather
    /// than dispatched as a pool's name.
    pub fn read_tiers(&mut self, pools: Option<&Value>, fix_pools: &[String]) -> Result<()> {
        let single = [
            ("toilFixPool", &self.toil_fix_pool),
            ("conflictFixPool", &self.conflict_fix_pool),
            ("diagnosticPool", &self.diagnostic_pool),
        ]
        .into_iter()
        .chain(
            self.continuation
                .pools
                .values()
                .map(|p| ("continuation pools", p)),
        );
        for (setting, pool) in single {
            ensure!(
                !pace::is_tier(pool),
                "{setting} names {pool}, but only fixPools and kindPools take a tier"
            );
        }
        let named: Vec<(&str, &str)> = fix_pools
            .iter()
            .map(|p| ("fixPools", p.as_str()))
            .chain(self.kind_pools.values().map(|p| ("kindPools", p.as_str())))
            .collect();
        self.tiers = pace::tiers(pools, &named)?;
        Ok(())
    }

    /// The pools a run of `kind` may take: its `kindPools` pool, or its tier's.
    pub(super) fn kind_pool_choices(&self, kind: &str) -> Vec<String> {
        if matches!(kind, "triage" | "research")
            && let Some(pools) = &self.pass_triage_pools
        {
            return pools.clone();
        }
        let pool: Vec<String> = self.kind_pools.get(kind).cloned().into_iter().collect();
        pace::expand(&self.tiers, &pool)
    }
}
