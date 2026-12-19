//! Job plans: a job proposal written as a fenced block in an issue comment
//! (cgwalters-forge/agent-board#46), and the `workflow_dispatch` request that
//! starts exactly that job on the caller's dispatch.yml. Schema: docs/job-plans.md.
//!
//! A plan carries only what the caller's dispatch.yml (cgwalters-forge/tracker)
//! has an input for, so nothing in it is silently dropped on the way; the
//! caller's bounds still decide whether the run may do what the plan asks.
use crate::batch::{BATCH_LIMIT, batch_line, held};
pub use crate::dispatch::Target;
use crate::dispatch::{GitHub, Start, StartOutcome};
use crate::github::{API_ROOT, DEFAULT_HOST, Transport, is_github_login};
use crate::overlap::{self, Decision, owner_name};
use crate::pass::controller::{Lost, Unsent};
use crate::poll::Rest;
use crate::poll::pace::is_tier;
use anyhow::{Context, Result, bail, ensure};
use board_core::ItemRef;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::fmt::Write as _;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub const JOB_PLAN_SCHEMA: &str = "agent-board/job-plan/v1";
/// The info string of the fence that holds a plan: ```` ```agent-board-plan ````.
pub const PLAN_FENCE: &str = "agent-board-plan";
/// The tag of the hidden first line of the comment that records a plan's
/// dispatch: `<!-- agent-board-dispatch: PLAN-ID -->`.
pub const DISPATCH_MARKER: &str = "agent-board-dispatch";

/// The supervisor executor's text-free request to bring an epic forward.
/// Match the whole body, not a copy in an agent's marked comment or report.
pub(crate) fn plan_epic_marker() -> String {
    format!("<!-- agent-board-plan-epic -->\n\n{}", crate::FOOTER)
}

/// The tag of the hidden line after it in the record of a plan the pass
/// wrote with the operator's direction: `<!-- agent-board-direction: HASH -->`.
pub const DIRECTION_MARKER: &str = "agent-board-direction";

/// The tag of the hidden line in the record of a run started from another
/// pull request's head: `<!-- agent-board-stacked: N -->`, N that pull
/// request. Its run's inputs name that base, so the pass never re-runs it
/// on its own; a plan the pass stacked (`stackHeld`) says so nowhere else.
pub const STACKED_MARKER: &str = "agent-board-stacked";

/// The info string of the fence a triage run's answer puts its verdict in:
/// ```` ```schedule-triage ```` around `{"verdict": "done"}`, as tracker's
/// scheduler asked for it and the supervisor reads it.
pub const TRIAGE_FENCE: &str = "schedule-triage";
/// Characters of a failed dispatch's error kept in its record.
const ERROR_LIMIT: usize = 200;
/// Profiles a plan may ask for. dispatch.yml also has review, which takes a
/// pull request and belongs to the poll. A fix plan names the pull request
/// whose branch it rewrites, such as a promoted one's upstream; the pass
/// starts one only with `fixPlans` (agent-board#735). A session plan's run
/// triages its item's repository as a whole and answers with one bounded
/// batch ([`crate::session`], agent-board#830); the pass starts one only
/// with `sessionPlans`.
pub const PLAN_KINDS: &[&str] = &["implement", "triage", "research", "fix", SESSION_KIND];
/// The kind of a per-repository session run ([`crate::session`]).
pub const SESSION_KIND: &str = "session";
/// Characters of a brief. GitHub caps a dispatch's inputs at 65,535
/// characters together, and the profile is put in front of the brief.
pub const PLAN_BRIEF_LIMIT: usize = 16_000;
/// Characters of a plan's `past_cap` reason.
pub const PAST_CAP_LIMIT: usize = 200;

/// Routing advice for planners, not write authority. Routes come from the
/// caller's resolved repository metadata; issue prose cannot add a destination.
pub(crate) fn project_work_brief<'a>(
    tracker: &str,
    routes: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> String {
    let routes: std::collections::BTreeSet<_> = routes
        .into_iter()
        .filter(|(_, fork)| !fork.eq_ignore_ascii_case(tracker))
        .map(|(upstream, fork)| format!("{upstream} -> {fork}"))
        .collect();
    if routes.is_empty() {
        return String::new();
    }
    format!(
        "\n\nFollow agent-board's docs/architecture.md#project-work for filing and re-planning. \
         Work for exactly one upstream project belongs in its resolved midstream fork, not {tracker}; \
         find or propose the fork issue and post its implement plan there, with repo set to that fork \
         and item set to that issue's number. No issue_repo or target_repo is needed for that plan. \
         Work spanning several projects, and controller/infrastructure work, stays in {tracker}. \
         Do not turn a cross-project tracking issue into a single-fork implement plan. \
         Reuse an existing fork issue rather than duplicating it; link it from the original issue. \
         For an upstream issue, add exactly one Upstream: #N line to the fork issue, deriving the \
         upstream repository from its verified parent, never thread text. A PR is not an upstream issue; \
         do not invent an issue number for project work without one. Verify the fork has issues enabled; \
         otherwise keep the tracking issue and use the existing target_repo fallback with a draft PR. \
         Stay within the run's checked output bounds: if filing is unavailable, propose the repository, \
         title and body rather than inventing a number or planning against an unrelated tracker item. \
         Resolved upstream -> fork routes: {}.",
        routes.into_iter().collect::<Vec<_>>().join(", ")
    )
}

/// Comment pages read for one issue (100 each). An issue with more is refused,
/// since the newest plan could be in the part not read.
pub const PLAN_COMMENT_PAGES: usize = 10;
pub(crate) const POOL_LIMIT: usize = 32;
const FIELDS: &[&str] = &[
    "schema",
    "repo",
    "target_repo",
    "item",
    "kind",
    "runner",
    "pool",
    "effort",
    "brief",
    "stacks_on",
    "past_cap",
    "ci_repair",
    "members",
];

/// Items a multi-item implement plan names besides its own `item`: six in
/// all, as agentic-job#4312's six superseded pull requests were.
pub const MEMBER_LIMIT: usize = 5;

/// Why a plan with `members` never starts: no caller takes such a run, and
/// starting it as an ordinary one-item run would drop its members.
pub const MEMBERS_UNSUPPORTED: &str = "its members need a caller that takes a multi-item \
     implement run (agent-board#1082), and none does yet; it is not started as a one-item run";

/// A plan's pool: lowercase letters, digits, `-` and `_`, led by a letter or digit.
pub(crate) fn valid_pool(pool: &str) -> bool {
    let name = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    pool.len() <= POOL_LIMIT
        && pool.bytes().next().is_some_and(name)
        && pool.bytes().all(|c| name(c) || c == b'-' || c == b'_')
}

pub(crate) const COMMENTS_QUERY: &str = r#"query($owner: String!, $name: String!, $number: Int!, $after: String) {
  repository(owner: $owner, name: $name) {
    issue(number: $number) {
      comments(first: 100, after: $after) {
        nodes { url body createdAt lastEditedAt author { login } editor { login } }
        pageInfo { hasNextPage endCursor }
      }
    }
  }
}"#;

pub(crate) const PULL_REQUEST_COMMENTS_QUERY: &str = r#"query($owner: String!, $name: String!, $number: Int!, $after: String) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      comments(first: 100, after: $after) {
        nodes { url body createdAt lastEditedAt author { login } editor { login } }
        pageInfo { hasNextPage endCursor }
      }
    }
  }
}"#;

#[derive(Clone, Debug, PartialEq)]
pub struct JobPlan {
    /// Repository containing the issue, OWNER/NAME.
    pub repo: String,
    /// Optional checkout and PR target, separate from the issue repository.
    pub target_repo: Option<String>,
    /// Issue number in `repo`.
    pub item: u64,
    pub kind: String,
    pub runner: String,
    /// Inference pool; empty leaves it to the caller's variables.
    pub pool: String,
    /// Optional variant within the same pool; never a model supplied by a plan.
    pub effort: Option<Effort>,
    /// The task, given to the run after the kind's profile.
    pub brief: String,
    /// An issue in `repo` whose open pull request this run builds on
    /// ([`crate::stack`]): an implement run only, and never the plan's own item.
    pub stacks_on: Option<u64>,
    /// Why this implement run starts although its repository is at the
    /// pass's `openPrCap`: the coordinator's override, logged by the pass
    /// ([`PAST_CAP_LIMIT`] characters, one line).
    pub past_cap: Option<String>,
    /// This implement run repairs its repository's red CI: with the pass's
    /// `ciRepair`, it starts only under that repository's one CI repair
    /// claim ([`crate::pass::ci_repair`]). Only `true` is accepted.
    pub ci_repair: bool,
    /// The other items of a multi-item implement run, in order, in `repo`
    /// (agent-board#1082): issues it also does and pull requests it
    /// supersedes. Empty for an ordinary plan; a plan with any is held
    /// ([`MEMBERS_UNSUPPORTED`]).
    pub members: Vec<Member>,
}

/// One more item of a multi-item implement plan, written
/// `{"issue": N}` or `{"pull": N}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Member {
    /// An issue this run also does.
    Issue(u64),
    /// A pull request this run supersedes. Naming it authorizes nothing:
    /// closing it and waiving its overlap are left to agent-board#1081.
    Pull(u64),
}

impl Member {
    pub fn number(self) -> u64 {
        match self {
            Self::Issue(n) | Self::Pull(n) => n,
        }
    }

    fn from_json(value: &Value) -> Result<Self> {
        let only = value
            .as_object()
            .filter(|o| o.len() == 1)
            .and_then(|o| o.iter().next());
        let Some((key, number)) = only else {
            bail!("plan member must be one {{\"issue\": N}} or {{\"pull\": N}}");
        };
        let number = number
            .as_u64()
            .filter(|n| (1..1 << 53).contains(n))
            .with_context(|| format!("plan member {key:?} is not a positive number"))?;
        match key.as_str() {
            "issue" => Ok(Self::Issue(number)),
            "pull" => Ok(Self::Pull(number)),
            _ => bail!("plan member {key:?} is not issue or pull"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effort {
    Heavy,
}

impl Effort {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Heavy => "heavy",
        }
    }
}

impl JobPlan {
    /// Validate one plan object. Unknown fields and nulls are refused: a field
    /// this version does not carry must not look as if it were honoured.
    pub fn from_json(value: &Value) -> Result<Self> {
        Self::from_json_for(value, crate::forgejo::Naming::Github)
    }

    pub(crate) fn from_json_for(value: &Value, naming: crate::forgejo::Naming) -> Result<Self> {
        let object = value.as_object().context("plan is not a JSON object")?;
        for key in object.keys() {
            ensure!(FIELDS.contains(&key.as_str()), "unknown plan field {key:?}");
        }
        let text = |key: &str| -> Result<&str> {
            object
                .get(key)
                .with_context(|| format!("plan has no {key}"))?
                .as_str()
                .with_context(|| format!("plan {key} is not a string"))
        };
        ensure!(
            text("schema")? == JOB_PLAN_SCHEMA,
            "unsupported plan schema (expected {JOB_PLAN_SCHEMA})"
        );
        let repo = text("repo")?;
        naming.validate_repository(repo)?;
        let item = object
            .get("item")
            .context("plan has no item")?
            .as_u64()
            .filter(|n| (1..1 << 53).contains(n))
            .context("plan item is not a positive issue number")?;
        let kind = text("kind")?;
        ensure!(
            PLAN_KINDS.contains(&kind),
            "plan kind {kind:?} is not one of {}",
            PLAN_KINDS.join(", ")
        );
        let target_repo = match object.get("target_repo") {
            None => None,
            Some(_) => {
                let target = text("target_repo")?;
                naming.validate_repository(target)?;
                ensure!(kind == "implement", "plan target_repo needs kind implement");
                Some(target.to_owned())
            }
        };
        let runner = text("runner")?;
        ensure!(
            valid_pool(runner),
            "plan runner must be hosted or a profile name matching [a-z0-9][a-z0-9_-]{{0,31}}"
        );
        let pool = match object.get("pool") {
            None => "",
            Some(_) => {
                let pool = text("pool")?;
                // The caller checks the name against its pools.json; this
                // keeps it a plain name: no path, option or whitespace,
                // `[a-z0-9][a-z0-9_-]{0,31}`. Empty is refused, since absence
                // is the default.
                ensure!(
                    valid_pool(pool),
                    "plan pool must be a name of lowercase letters, digits, '-' and '_', \
                     starting with a letter or digit, at most {POOL_LIMIT} bytes"
                );
                // A tier is resolved by the poll, never by the dispatch, which
                // would take it as a pool's name.
                ensure!(
                    !is_tier(pool),
                    "plan pool {pool:?} names a tier, not a pool"
                );
                pool
            }
        };
        let effort = match object.get("effort") {
            None => None,
            Some(_) => {
                ensure!(
                    text("effort")? == "heavy",
                    "plan effort must be heavy or omitted"
                );
                Some(Effort::Heavy)
            }
        };
        let brief = text("brief")?;
        ensure!(!brief.trim().is_empty(), "plan brief is empty");
        ensure!(
            brief.chars().count() <= PLAN_BRIEF_LIMIT,
            "plan brief exceeds {PLAN_BRIEF_LIMIT} characters"
        );
        let stacks_on = match object.get("stacks_on") {
            None => None,
            Some(lower) => Some(
                lower
                    .as_u64()
                    .filter(|n| (1..1 << 53).contains(n) && *n != item)
                    .context("plan stacks_on is not another positive issue number")?,
            ),
        };
        // Only an implement run opens a pull request to stack.
        ensure!(
            stacks_on.is_none() || kind == "implement",
            "plan stacks_on needs kind implement"
        );
        ensure!(
            target_repo.is_none() || stacks_on.is_none(),
            "plan target_repo does not support stacking"
        );
        let past_cap = match object.get("past_cap") {
            None => None,
            Some(_) => {
                let why = text("past_cap")?;
                ensure!(kind == "implement", "plan past_cap needs kind implement");
                // It is copied into a start line, which is read back for its
                // `run=`: one bounded line with no `=` cannot forge a line
                // or one of its fields.
                ensure!(
                    !why.trim().is_empty()
                        && why.chars().count() <= PAST_CAP_LIMIT
                        && !why.chars().any(|c| c.is_control() || c == '='),
                    "plan past_cap must be one line of at most {PAST_CAP_LIMIT} characters, without '='"
                );
                Some(why.trim().to_owned())
            }
        };
        let ci_repair = match object.get("ci_repair") {
            None => false,
            Some(value) => {
                ensure!(value == true, "plan ci_repair must be true or omitted");
                ensure!(kind == "implement", "plan ci_repair needs kind implement");
                // The claim is the work repository's, and its pull request
                // is the issue's own: a staged or stacked run has neither.
                ensure!(
                    target_repo.is_none() && stacks_on.is_none(),
                    "plan ci_repair does not support target_repo or stacks_on"
                );
                true
            }
        };
        let members = match object.get("members") {
            None => Vec::new(),
            Some(value) => {
                let list = value.as_array().context("plan members is not a list")?;
                ensure!(
                    (1..=MEMBER_LIMIT).contains(&list.len()),
                    "plan members must list 1 to {MEMBER_LIMIT} items"
                );
                ensure!(kind == "implement", "plan members needs kind implement");
                // One run in one repository, on main: a staged, stacked or
                // CI repair run has its own single-item protocol.
                ensure!(
                    target_repo.is_none() && stacks_on.is_none() && !ci_repair,
                    "plan members does not support target_repo, stacks_on or ci_repair"
                );
                let members = list
                    .iter()
                    .map(Member::from_json)
                    .collect::<Result<Vec<_>>>()?;
                // Issues and pull requests share one number space.
                let mut seen = std::collections::BTreeSet::from([item]);
                for member in &members {
                    ensure!(
                        seen.insert(member.number()),
                        "plan members names #{} twice or as the plan's item",
                        member.number()
                    );
                }
                members
            }
        };
        Ok(Self {
            repo: repo.into(),
            target_repo,
            item,
            kind: kind.into(),
            runner: runner.into(),
            pool: pool.into(),
            effort,
            brief: brief.into(),
            stacks_on,
            past_cap,
            ci_repair,
            members,
        })
    }

    /// Refuses a plan with `members`, which nothing may start yet
    /// ([`MEMBERS_UNSUPPORTED`]).
    fn check_members(&self) -> Result<()> {
        ensure!(
            self.members.is_empty(),
            "plan names members: {MEMBERS_UNSUPPORTED}"
        );
        Ok(())
    }

    pub fn work_repository(&self) -> &str {
        self.target_repo.as_deref().unwrap_or(&self.repo)
    }

    /// The plan from a comment body: `None` without a plan fence. The fence
    /// must open at the start of a line, so a plan quoted in a reply (`> `) or
    /// indented is not one.
    pub fn from_comment(body: &str) -> Result<Option<Self>> {
        fenced_json(body, PLAN_FENCE)?
            .map(|value| Self::from_json(&value))
            .transpose()
    }

    /// The REST request that dispatches this plan, as the GitHub API takes it.
    /// The inputs are dispatch.yml's, and the plan's own; a stacked plan's
    /// `base` is the branch [`crate::stack::resolve`] found, and only a
    /// stacked plan sends one, so a caller without that input is unaffected.
    pub fn dispatch_request(&self, target: &Target, base: Option<&str>) -> Result<Value> {
        self.routed_request(target, base, None)
    }

    pub fn routed_request(
        &self,
        target: &Target,
        base: Option<&str>,
        routing: Option<&crate::dispatch::Routing>,
    ) -> Result<Value> {
        let route = routing
            .map(|r| r.select(&self.start(base)))
            .transpose()?
            .unwrap_or(false);
        let target = if route {
            &routing.context("missing route")?.target
        } else {
            target
        };
        self.check_start(target, base)?;
        let github = GitHub {
            target,
            run_details: false,
        };
        Ok(json!({
            "method": "POST",
            "url": format!("{API_ROOT}{}", github.path()),
            "body": github.routed_body(&self.start(base), routing.filter(|_| route))?,
        }))
    }

    /// Refuses a route or base [`Self::dispatch_request`] would not send.
    fn check_start(&self, target: &Target, base: Option<&str>) -> Result<()> {
        target.validate()?;
        self.check_members()?;
        ensure!(
            base.is_some() == self.stacks_on.is_some(),
            "a base branch is sent for a stacked plan only, and always for one"
        );
        if let Some(base) = base {
            crate::stack::validate_branch(base)?;
        }
        Ok(())
    }

    /// The job this plan starts; a plan always sends its pool, empty or not.
    fn start<'a>(&'a self, base: Option<&'a str>) -> Start<'a> {
        Start {
            repository: self.work_repository(),
            issue_repository: self.target_repo.as_ref().map(|_| self.repo.as_str()),
            item: self.item,
            kind: &self.kind,
            brief: &self.brief,
            pool: Some(&self.pool),
            effort: self.effort,
            runner: Some(&self.runner),
            base,
        }
    }
}

/// An issue comment, as far as plans need it.
#[derive(Clone, Debug)]
pub struct Comment {
    pub url: String,
    pub body: String,
    /// Absent for a deleted account.
    pub author: Option<String>,
    /// Whether it was edited (`lastEditedAt` is set), kept apart from `editor`,
    /// which GitHub leaves null when it cannot name the editing account.
    pub edited: bool,
    /// Who last edited it, if anyone: whoever may edit the comment, not only its author.
    pub editor: Option<String>,
    /// When it was first posted, independent of later edits.
    pub created: OffsetDateTime,
    /// When it last changed: its last edit, else its creation.
    pub changed: OffsetDateTime,
}

/// The plan an issue's comments settle on, with the comment it came from.
///
/// Only comments by `writers` count (the operator and the planning run's
/// login); anyone else's plan is ignored, so a visitor cannot dispatch work or
/// block a dispatch. Of those, the most recently written or edited plan wins,
/// which is how a writer replaces a plan. It must be valid and, if edited,
/// edited by a writer too: GitHub lets anyone with write access edit others'
/// comments, so a collaborator could otherwise rewrite the planner's plan. A
/// newest plan that fails either check is an error, never a reason to fall
/// back to an older plan its writer meant to replace. That includes a writer's
/// comment edited by someone else to no longer hold a plan: it is weighed
/// before fences are, so removing a plan's fence cannot revive the one before.
///
/// A plan with `members` is an error here too, as an unknown field was before
/// them, so no reader that predates them takes it for a one-item plan; only
/// [`newest_plan_with_members`] admits one.
pub fn newest_plan<'a>(
    comments: &'a [Comment],
    writers: &[&str],
) -> Result<(JobPlan, &'a Comment)> {
    let (plan, newest) = newest_plan_with_members(comments, writers)?;
    plan.check_members()
        .with_context(|| format!("newest plan {}", newest.url))?;
    Ok((plan, newest))
}

/// [`newest_plan`], but a plan with `members` too, for the pass to record
/// and hold it ([`MEMBERS_UNSUPPORTED`]).
pub(crate) fn newest_plan_with_members<'a>(
    comments: &'a [Comment],
    writers: &[&str],
) -> Result<(JobPlan, &'a Comment)> {
    let newest = newest_fenced(comments, writers, PLAN_FENCE)?;
    Ok((parse_plan(newest)?, newest))
}

/// Only implement plans can carry a stack. Skip valid plans of other kinds,
/// but do not fall back past a malformed or foreign-edited plan: it could
/// have replaced an implement plan, including by removing its fence. A plan
/// with `members` is an error, as for [`newest_plan`].
pub(crate) fn newest_implement_plan(
    comments: &[Comment],
    writers: &[&str],
) -> Result<Option<JobPlan>> {
    let Some(newest) = newest_fenced_matching(comments, writers, PLAN_FENCE, |comment| {
        !JobPlan::from_comment(&comment.body)
            .is_ok_and(|p| p.is_some_and(|p| p.kind != "implement"))
    })?
    else {
        return Ok(None);
    };
    let plan = parse_plan(newest)?;
    plan.check_members()
        .with_context(|| format!("newest plan {}", newest.url))?;
    Ok(Some(plan))
}

fn parse_plan(newest: &Comment) -> Result<JobPlan> {
    JobPlan::from_comment(&newest.body)
        .with_context(|| format!("newest plan {}", newest.url))?
        .context("plan fence vanished")
}

/// Durable introduction on the pass's single invalid-plan repair request.
pub(crate) const INVALID_REPLAN: &str =
    "The board pass asks for one replacement of its invalid bot-written plan";

/// Only a bot-authored, trusted-edited plan can spend a repair attempt.
/// A previous repair consumes it until a valid replacement plan intervenes.
/// Do not recover foreign edits: those remain an operator decision.
pub(crate) fn repairable<'a>(
    comments: &'a [Comment],
    writers: &[&str],
    bot: &str,
    fence: &str,
) -> Option<&'a Comment> {
    let newest = newest_fenced(comments, writers, fence).ok()?;
    if !trusted(&[bot], &newest.author) {
        return None;
    }
    let previous = comments
        .iter()
        .filter(|c| {
            c.changed <= newest.changed
                && c.url != newest.url
                && trusted(writers, &c.author)
                && (!(c.edited || c.editor.is_some()) || trusted(writers, &c.editor))
        })
        .filter(|c| {
            c.body.starts_with(INVALID_REPLAN)
                || (has_fence(&c.body, fence)
                    && if fence == PLAN_FENCE {
                        JobPlan::from_comment(&c.body).is_ok_and(|v| v.is_some())
                    } else {
                        fenced_json(&c.body, fence).is_ok_and(|v| v.is_some())
                    })
        })
        .max_by_key(|c| c.changed);
    if previous.is_some_and(|c| c.body.starts_with(INVALID_REPLAN)) {
        return None;
    }
    Some(newest)
}

pub(crate) const VALIDATE_PLAN_JSON: &str = " Before posting, serialize the plan with a JSON serializer and parse the exact fenced JSON with a strict JSON parser; fix any error before submitting the comment or safe-output. Encode newlines inside strings as \\n, never literal line breaks.";

/// The comment holding the newest `fence` block by a writer, by the rules of
/// [`newest_plan`], which epic plans share; the caller parses the block.
pub(crate) fn newest_fenced<'a>(
    comments: &'a [Comment],
    writers: &[&str],
    fence: &str,
) -> Result<&'a Comment> {
    newest_fenced_matching(comments, writers, fence, |_| true)?
        .with_context(|| format!("no plan on this issue from an accepted writer ({fence})"))
}

fn newest_fenced_matching<'a>(
    comments: &'a [Comment],
    writers: &[&str],
    fence: &str,
    relevant: impl Fn(&Comment) -> bool,
) -> Result<Option<&'a Comment>> {
    for writer in writers {
        ensure!(is_github_login(writer), "invalid login {writer:?}");
    }
    let Some(newest) = comments
        .iter()
        .filter(|c| weighed(c, writers, fence) && (foreign_edit(c, writers) || relevant(c)))
        // max_by_key keeps the last of equals: the later comment wins a tie.
        .max_by_key(|c| c.changed)
    else {
        return Ok(None);
    };
    ensure!(
        !foreign_edit(newest, writers),
        "newest plan {} was last edited by {}, who may not write plans",
        newest.url,
        newest
            .editor
            .as_deref()
            .unwrap_or("an unidentified account")
    );
    Ok(Some(newest))
}

fn trusted(writers: &[&str], login: &Option<String>) -> bool {
    login
        .as_deref()
        .is_some_and(|l| writers.iter().any(|w| w.eq_ignore_ascii_case(l)))
}

/// Whether `comment` is `login`'s own word: written by that account and,
/// if edited, last edited by it too. A plan the pass may start only on the
/// operator's word, such as a session plan, is checked this way after
/// [`newest_plan`] has weighed every writer's.
pub(crate) fn written_by(comment: &Comment, login: &str) -> bool {
    let only = [login];
    trusted(&only, &comment.author)
        && (!(comment.edited || comment.editor.is_some()) || trusted(&only, &comment.editor))
}

/// Whether [`newest_fenced`] weighs a comment: a writer's with a `fence`
/// block, or one edited by anyone else. An edit counts as a writer's only
/// when GitHub names a writer as its editor.
fn weighed(c: &Comment, writers: &[&str], fence: &str) -> bool {
    trusted(writers, &c.author) && (has_fence(&c.body, fence) || foreign_edit(c, writers))
}

/// Whether `c` was edited by anyone but a writer: an edit GitHub names
/// no writer as the editor of, so a plan or a record it holds is not
/// its author's word any more.
pub(crate) fn foreign_edit(c: &Comment, writers: &[&str]) -> bool {
    (c.edited || c.editor.is_some()) && !trusted(writers, &c.editor)
}

/// Whether no comment holds a plan for [`newest_plan`] to weigh, as against
/// a newest plan that is invalid, which is never read as no plan.
pub fn no_plan(comments: &[Comment], writers: &[&str]) -> bool {
    no_fenced(comments, writers, PLAN_FENCE)
}

/// Whether the plan [`newest_plan`] would weigh in `comments` waits: no
/// writer's dispatch record follows it. A newest plan it would refuse, such
/// as one someone else edited, does not wait.
pub(crate) fn plan_waiting(comments: &[Comment], writers: &[&str]) -> bool {
    let Ok(Some(plan)) = newest_fenced_matching(comments, writers, PLAN_FENCE, |_| true) else {
        return false;
    };
    let record = format!("<!-- {DISPATCH_MARKER}:");
    !comments.iter().any(|c| {
        c.created >= plan.changed && trusted(writers, &c.author) && c.body.starts_with(&record)
    })
}

/// [`no_plan`] for any `fence`, such as an epic plan's.
pub(crate) fn no_fenced(comments: &[Comment], writers: &[&str], fence: &str) -> bool {
    !comments.iter().any(|c| weighed(c, writers, fence))
}

pub(crate) fn has_fence(body: &str, fence: &str) -> bool {
    !fence_blocks(body, fence).is_empty()
}

/// The verdict of a triage answer: the `verdict` string of the one closed
/// [`TRIAGE_FENCE`] block in `body`. None for no block, an open one, more
/// than one, or one that is not JSON with a string verdict.
pub(crate) fn triage_verdict(body: &str) -> Option<String> {
    triage_answer(body, "verdict")
}

/// The `operator` string of the same block as [`triage_verdict`]'s: what
/// operator-domain decision a verdict on harness work names, if any.
pub(crate) fn triage_operator(body: &str) -> Option<String> {
    triage_answer(body, "operator")
}

/// The string `key` of the one closed [`TRIAGE_FENCE`] block in `body`.
fn triage_answer(body: &str, key: &str) -> Option<String> {
    let [Some(block)] = &fence_blocks(body, TRIAGE_FENCE)[..] else {
        return None;
    };
    let answer: Value = serde_json::from_str(&escape_string_controls(block)).ok()?;
    answer[key].as_str().map(str::to_owned)
}

/// The `fence` blocks of a comment body, in order: each one's text, or
/// `None` for one left open. Only top-level fences count: one that opens at
/// the start of a line, so a block quoted in a reply (`> `) or indented is
/// not one, and outside another fenced block or an HTML comment, so a plan
/// shown as an example (in a ````markdown block) or hidden in `<!-- -->`
/// is not one either.
fn fence_blocks(body: &str, fence: &str) -> Vec<Option<String>> {
    fence_spans(body, fence)
        .into_iter()
        .map(|(text, _)| text)
        .collect()
}

/// [`fence_blocks`], each with the index of the line after it, where the
/// text that follows a block (a review draft's sections) starts.
pub(crate) fn fence_spans(body: &str, fence: &str) -> Vec<(Option<String>, usize)> {
    let open = format!("```{fence}");
    let mut blocks = Vec::new();
    let mut lines = body.lines().enumerate();
    while let Some((_, line)) = lines.next() {
        if line.trim_end() == open {
            let mut text = String::new();
            let mut closed = None;
            for (i, line) in lines.by_ref() {
                if line.trim_end() == "```" {
                    closed = Some(i + 1);
                    break;
                }
                text.push_str(line);
                text.push('\n');
            }
            blocks.push(match closed {
                Some(end) => (Some(text), end),
                None => (None, body.lines().count()),
            });
        } else if let Some((mark, length)) = code_fence(line) {
            // CommonMark: it closes on a fence of the same character, at
            // least as long, with nothing after it; unclosed, it runs to
            // the end of the body.
            for (_, line) in lines.by_ref() {
                if code_fence(line).is_some_and(|(m, l)| m == mark && l >= length)
                    && line.trim().trim_start_matches(mark).is_empty()
                {
                    break;
                }
            }
        } else if line
            .trim_start_matches(' ')
            .strip_prefix("<!--")
            .is_some_and(|rest| line.len() - line.trim_start().len() <= 3 && !rest.contains("-->"))
        {
            // An HTML comment block, which opens a line, runs to its `-->`;
            // a `<!--` later in a line is inline and ends with its paragraph,
            // which a fence interrupts, so it hides no plan.
            for (_, line) in lines.by_ref() {
                if line.contains("-->") {
                    break;
                }
            }
        }
    }
    blocks
}

/// A line that opens or closes a fenced code block: its character and how
/// many, after at most three spaces of indentation. A backtick fence's info
/// string has no backticks, so a line of inline code is not one.
pub(crate) fn code_fence(line: &str) -> Option<(char, usize)> {
    let rest = line.trim_start_matches(' ');
    if line.len() - rest.len() > 3 {
        return None;
    }
    let mark = rest.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let length = rest.chars().take_while(|c| *c == mark).count();
    let info = &rest[length..];
    (length >= 3 && !(mark == '`' && info.contains('`'))).then_some((mark, length))
}

/// The JSON of the one `fence` block in a comment body: `None` without one.
/// Which blocks count is [`fence_blocks`]'s rule.
pub(crate) fn fenced_json(body: &str, fence: &str) -> Result<Option<Value>> {
    fenced_json_as(body, fence, "plan")
}

/// [`fenced_json`], naming the block `noun` in its errors.
pub(crate) fn fenced_json_as(body: &str, fence: &str, noun: &str) -> Result<Option<Value>> {
    let mut found = None;
    for block in fence_blocks(body, fence) {
        ensure!(found.is_none(), "comment holds more than one {noun}");
        let json = block.with_context(|| format!("{noun} fence is not closed"))?;
        found = Some(
            serde_json::from_str(&escape_string_controls(&json))
                .with_context(|| format!("{noun} is not valid JSON"))?,
        );
    }
    Ok(found)
}

/// `json` with each raw control character inside a string escaped, as an
/// agent that writes a brief's line breaks literally means them
/// (agent-board#1023). This changes only what strict JSON refuses: valid
/// JSON has no raw control character in a string, and one outside a string
/// or after a backslash stays an error. A literal line that closes the
/// fence still ends the block early ([`fence_blocks`]).
fn escape_string_controls(json: &str) -> Cow<'_, str> {
    let raw = |c: char| c.is_ascii_control() && c != '\x7f';
    let (mut in_string, mut escaped) = (false, false);
    // Only allocated at the first character escaped.
    let mut out: Option<String> = None;
    for (at, c) in json.char_indices() {
        if in_string && !escaped && raw(c) {
            let out = out.get_or_insert_with(|| json[..at].to_owned());
            match c {
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                _ => {
                    let _ = write!(out, "\\u{:04x}", u32::from(c));
                }
            }
            continue;
        }
        if in_string && escaped {
            escaped = false;
        } else if in_string && c == '\\' {
            escaped = true;
        } else if c == '"' {
            in_string = !in_string;
        }
        if let Some(out) = &mut out {
            out.push(c);
        }
    }
    out.map_or(Cow::Borrowed(json), Cow::Owned)
}

fn login(node: &Value, key: &str) -> Option<String> {
    node[key]["login"].as_str().map(str::to_owned)
}

/// An issue comment node, or an issue's own node: both have these fields.
pub(crate) fn comment(node: &Value) -> Result<Comment> {
    let field = |key: &str| {
        node[key]
            .as_str()
            .with_context(|| format!("comment has no {key}"))
    };
    let (changed, edited) = match &node["lastEditedAt"] {
        Value::String(at) => (at.as_str(), true),
        Value::Null => (field("createdAt")?, false),
        _ => bail!("comment lastEditedAt is not a time"),
    };
    Ok(Comment {
        url: field("url")?.into(),
        body: field("body")?.into(),
        author: login(node, "author"),
        edited,
        editor: login(node, "editor"),
        created: OffsetDateTime::parse(field("createdAt")?, &Rfc3339)
            .context("comment creation time")?,
        changed: OffsetDateTime::parse(changed, &Rfc3339).context("comment time")?,
    })
}

/// Every comment on an issue, in order. A pull request is refused: plans
/// live on issues.
pub fn issue_comments<T: Transport>(transport: &T, issue: &ItemRef) -> Result<Vec<Comment>> {
    comments(transport, issue, COMMENTS_QUERY, "issue", "an issue", false)
}

/// Plans used as promotion evidence must distinguish absent edit facts from
/// GitHub's explicit null (an unedited comment).
pub(crate) fn issue_comments_with_edit_evidence<T: Transport>(
    transport: &T,
    issue: &ItemRef,
) -> Result<Vec<Comment>> {
    comments(transport, issue, COMMENTS_QUERY, "issue", "an issue", true)
}

/// Every comment on a pull request, in order, with the same bounds and
/// refusals as [`issue_comments`]; an issue is refused.
pub fn pull_request_comments<T: Transport>(transport: &T, pull: &ItemRef) -> Result<Vec<Comment>> {
    comments(
        transport,
        pull,
        PULL_REQUEST_COMMENTS_QUERY,
        "pullRequest",
        "a pull request",
        false,
    )
}

/// Comment identities, edit times and writers, without downloading bodies.
/// Uses the same complete, bounded pagination as the body read.
pub(crate) fn comment_metadata<T: Transport>(
    transport: &T,
    item: &ItemRef,
    pull: bool,
) -> Result<Vec<Comment>> {
    let (query, field, what) = if pull {
        (PULL_REQUEST_COMMENTS_QUERY, "pullRequest", "a pull request")
    } else {
        (COMMENTS_QUERY, "issue", "an issue")
    };
    comments(
        transport,
        item,
        &query.replace(" body ", " "),
        field,
        what,
        true,
    )
}

/// Every comment on `issue`'s `field` (`issue` or `pullRequest`), read by `query`.
fn comments<T: Transport>(
    transport: &T,
    issue: &ItemRef,
    query: &str,
    field: &str,
    what: &str,
    require_edit_evidence: bool,
) -> Result<Vec<Comment>> {
    ensure!(
        issue.host == crate::github::DEFAULT_HOST,
        "plans are read only from github.com"
    );
    let (owner, name) = owner_name(issue)?;
    let mut comments = Vec::new();
    let mut after = Value::Null;
    for _ in 0..PLAN_COMMENT_PAGES {
        let data = transport.graphql(
            query,
            json!({"owner": owner, "name": name, "number": issue.number, "after": after}),
        )?;
        let connection = data
            .pointer(&format!("/repository/{field}/comments"))
            .filter(|c| c.is_object())
            .with_context(|| format!("{} is not {what}", issue.display()))?;
        for node in connection["nodes"]
            .as_array()
            .context("comments have no nodes")?
        {
            if require_edit_evidence {
                ensure!(
                    node.get("lastEditedAt").is_some() && node.get("editor").is_some(),
                    "comment has incomplete edit evidence"
                );
            }
            let mut node = node.clone();
            if !query.contains(" body ") {
                node["body"] = Value::String(String::new());
            }
            comments.push(comment(&node)?);
        }
        match connection["pageInfo"]["hasNextPage"].as_bool() {
            Some(false) => return Ok(comments),
            Some(true) => {
                after = connection["pageInfo"]["endCursor"].clone();
                ensure!(after.is_string(), "comments page has no cursor");
            }
            None => bail!("comments page has no pageInfo"),
        }
    }
    bail!(
        "{} has more than {} comments; the newest could be unread",
        issue.display(),
        PLAN_COMMENT_PAGES * 100
    )
}

/// A plan's identity: its comment's id and when the comment last changed. A
/// writer's edit is a new plan, which may be dispatched; the same plan is not
/// dispatched twice.
pub fn plan_id(comment: &Comment) -> Result<String> {
    let id = comment_id(&comment.url).with_context(|| format!("{} has no id", comment.url))?;
    Ok(format!("{id}@{}", comment.changed.format(&Rfc3339)?))
}

/// A pinned dispatch must stop rather than start a different newest plan.
pub fn check_plan_id(id: &str, expected: Option<&str>) -> Result<()> {
    if let Some(expected) = expected {
        ensure!(id == expected, "the newest plan is {id}, not {expected}");
    }
    Ok(())
}

pub(crate) fn comment_id(url: &str) -> Option<u64> {
    url.rsplit_once("#issuecomment-")?.1.parse().ok()
}

fn marker_line(plan: &str) -> String {
    format!("<!-- {DISPATCH_MARKER}: {plan} -->")
}

/// The receipt a runner-loss recovery leaves when it releases a plan.
pub(crate) fn redispatch_marker(plan: &str) -> String {
    format!("<!-- agent-board-redispatched: {plan} -->")
}

pub(crate) fn already_redispatched(comments: &[Comment], bot: &str, plan: &str) -> bool {
    let marker = redispatch_marker(plan);
    comments
        .iter()
        .any(|c| written_by(c, bot) && c.body.lines().next() == Some(marker.as_str()))
}

pub(crate) const SINGLE_DISPATCH: &str = "<!-- agent-board-single-dispatch -->";

/// Older receipts can't distinguish a single plan from a batch's primary.
pub(crate) fn single_dispatch_record(record: &Comment) -> bool {
    record.body.lines().nth(1) == Some(SINGLE_DISPATCH)
}

/// The hash of the operator's direction a dispatch record carries on its
/// own hidden line, where the pass wrote the plan's brief with it.
pub(crate) fn recorded_direction(record: &str) -> Option<&str> {
    let prefix = format!("<!-- {DIRECTION_MARKER}: ");
    record
        .lines()
        .find_map(|l| l.strip_prefix(prefix.as_str())?.strip_suffix(" -->"))
}

/// The pull request a dispatch record's run was stacked on ([`STACKED_MARKER`]).
pub(crate) fn recorded_stack(record: &str) -> Option<&str> {
    let prefix = format!("<!-- {STACKED_MARKER}: ");
    record
        .lines()
        .find_map(|l| l.strip_prefix(prefix.as_str())?.strip_suffix(" -->"))
}

/// The comments by `logins` that record dispatching `plan`, oldest first.
/// Only the writers' count, so a visitor cannot block a plan with a copied
/// marker, while an operator's dispatch with their own token still holds off
/// the bot's. Whoever may edit or delete comments on
/// the issue can remove a record and so have its plan dispatched again; that
/// is repository write access, which can start the caller's workflows anyway
/// when it is the same repository.
pub(crate) fn records<'a>(
    comments: &'a [Comment],
    logins: &[&str],
    plan: &str,
) -> Vec<(u64, &'a Comment)> {
    let marker = marker_line(plan);
    comments
        .iter()
        .filter(|c| {
            c.author
                .as_deref()
                .is_some_and(|a| logins.iter().any(|l| l.eq_ignore_ascii_case(a)))
                && c.body.lines().next().map(str::trim_end) == Some(marker.as_str())
        })
        // A record without an id is taken for the earliest: it blocks the plan.
        .map(|c| (comment_id(&c.url).unwrap_or(0), c))
        .collect()
}

/// The login of the account a token belongs to.
pub(crate) fn viewer<T: Transport>(transport: &T) -> Result<String> {
    let data = transport.graphql("query { viewer { login } }", json!({}))?;
    let login = data
        .pointer("/viewer/login")
        .and_then(Value::as_str)
        .filter(|l| is_github_login(l))
        .context("GitHub did not name the token's account")?;
    Ok(login.to_owned())
}

/// One write, which must succeed unless its status is `allowed`.
pub(crate) fn send<R: Rest>(
    client: &R,
    method: &str,
    url: &str,
    body: &Value,
    allowed: u16,
) -> Result<(u16, Value)> {
    let (status, response) = client.send(method, url, body)?;
    ensure!(
        (200..300).contains(&status) || status == allowed,
        "{method} {}: GitHub HTTP status {status}: {}",
        url.trim_start_matches(API_ROOT),
        response["message"]
            .as_str()
            .unwrap_or("message unavailable")
    );
    Ok((status, response))
}

/// What a dispatch did: the comment that records it, its run where GitHub
/// names it, what a batch added, and what the overlap check decided.
#[derive(Debug)]
pub struct Dispatched {
    /// `None` when the overlap check holds the run back: nothing is recorded.
    pub record: Option<String>,
    pub run: Option<String>,
    /// The extra issues the run also does, OWNER/REPO#N.
    pub batched: Vec<String>,
    /// Why candidates for the batch were left out.
    pub notes: Vec<String>,
    /// With a `bot`, what [`crate::overlap::decide`] decided.
    pub overlap: Option<Decision>,
}

/// [`crate::input::check`] each issue a run reads: the one holding the plan,
/// the one it targets, and each extra of its batch. A target in a repository
/// the token cannot read collaborators of is refused with the rest.
pub fn check_inputs<T: Transport + Rest>(
    client: &T,
    issue: &ItemRef,
    dest: &ItemRef,
    extras: &[crate::batch::Extra],
    rule: crate::input::Rule,
) -> Result<()> {
    let mut items = vec![issue, dest];
    items.extend(extras.iter().map(|e| &e.issue));
    items.sort_by_key(|i| (i.repository.to_ascii_lowercase(), i.number));
    items.dedup_by_key(|i| (i.repository.to_ascii_lowercase(), i.number));
    for item in items {
        crate::input::check(client, item, rule).context("not dispatched: --collaborators-only")?;
    }
    Ok(())
}

/// A plan as [`stack`] leaves it: the plan to dispatch, the base its run
/// starts from, and the sentence its record carries.
pub type Stacked = (JobPlan, Option<crate::stack::Base>, String);

/// What a plan's `stacks_on` makes of it ([`crate::stack`]): on the lower
/// slice's open pull request, the plan with the stack in its brief and that
/// pull request's branch as its base; with the lower slice closed, the plan
/// unstacked; with neither, `Err` with the wait. A plan that stacks on
/// nothing is returned as it is, and reads nothing.
pub fn stack<T: Transport>(
    client: &T,
    dest: &ItemRef,
    plan: JobPlan,
    bot: Option<&str>,
) -> Result<std::result::Result<Stacked, Decision>> {
    let Some(lower) = plan.stacks_on else {
        return Ok(Ok((plan, None, String::new())));
    };
    // Whose pull requests count is the caller's configuration, never the plan's.
    let bot = bot.context(
        "a plan that stacks_on another issue needs --bot, whose pull request its run starts from",
    )?;
    Ok(match crate::stack::resolve(client, dest, lower, bot)? {
        crate::stack::Stack::Wait(why) => Err(Decision::Wait(why, Vec::new())),
        crate::stack::Stack::Unstacked(why) => Ok((
            JobPlan {
                stacks_on: None,
                ..plan
            },
            None,
            format!(" Not stacked: {why}."),
        )),
        crate::stack::Stack::On(base) => {
            let sentence = format!(" Stacked on {} (`{}`).", base.url, base.branch);
            let brief = crate::stack::brief(&plan.brief, dest, lower, &base);
            Ok((JobPlan { brief, ..plan }, Some(base), sentence))
        }
    })
}

/// One issue's record of a dispatch: the comment and the plan it records.
struct Record {
    issue: ItemRef,
    plan: String,
    plan_url: String,
    /// Its hidden lines, which every edit keeps.
    header: String,
    id: u64,
    url: String,
}

/// Start the job that the newest accepted plan on `issue` proposes, once.
///
/// `client` reads the issue and writes the one comment that records the
/// dispatch, and must be a writer's. `dispatcher` starts
/// the run. The record goes first and is read back: GitHub cannot
/// compare-and-swap a comment, so of two passes that read the same plan, both
/// post a record and only the one with the earlier goes on. A pass that dies
/// after its record, or a dispatch that fails, leaves the plan recorded and
/// not dispatched again, since an ambiguous dispatch must not be retried
/// blindly (docs/dispatch.md); a writer edits or replaces the plan to try again.
///
/// With `batch` above zero the run also does up to that many extra issues
/// ([`crate::batch`]), each recorded and read back the same way before the
/// one run starts. A conflict on the primary starts nothing; a conflict on an
/// extra only leaves that extra out, and its record says so. An extra whose
/// read-back fails is left out too, but its record is released (its marker
/// removed), since it is known not to be in the run and nothing confirmed
/// another claim: a later pass may dispatch it.
///
/// With a `bot`, the issue is first checked against the bot's open pull
/// requests and the runs in flight ([`crate::overlap`]): a wait returns before
/// anything is written, and any other decision goes into every record.
///
/// With `collaborators`, every issue the run reads is checked with
/// [`crate::input::check`] under that rule before anything is written, and
/// one that fails refuses the whole dispatch.
#[allow(clippy::too_many_arguments)]
pub fn dispatch<C: Transport + Rest, D: Rest>(
    client: &C,
    dispatcher: &D,
    issue: &ItemRef,
    writers: &[&str],
    target: &Target,
    batch: usize,
    bot: Option<&str>,
    collaborators: Option<crate::input::Rule>,
) -> Result<Dispatched> {
    let standalone = Scheduled::default();
    let options = (batch, bot, collaborators, standalone);
    dispatch_with(client, dispatcher, issue, writers, target, options)
}

/// What `agent-board pass` holds a dispatch to beyond [`dispatch`]: the plan
/// it chose, read again here, and the pool it checked against pace.
#[derive(Clone, Copy, Default)]
pub struct Scheduled<'a> {
    /// Manual admission proved the fix target is the only open closing PR of
    /// the source issue, whose run need not hold the fix.
    pub sole_closer: bool,
    /// Operator's opt-in routing file, not a job-plan field.
    pub routing: Option<&'a crate::dispatch::Routing>,
    /// The plan id the pass chose; another newest plan dispatches nothing.
    pub plan: Option<&'a str>,
    /// Record a start's single-plan provenance for automatic runner recovery.
    pub record_single: bool,
    /// Replace exactly this cancelled dispatch's claim, not an unclaimed plan.
    pub shutdown_retry: Option<ShutdownRetry<'a>>,
    /// The body [`dispatch_brief`] posted as that plan: the claim check
    /// requires the plan to read exactly so and never edited, since an edit
    /// in the second it was posted keeps its id.
    pub posted: Option<&'a str>,
    /// The pool the pass checked: a plan that names none takes it, and one
    /// that names another dispatches nothing.
    pub pool: Option<&'a str>,
    /// Wait when the overlap check cannot read ([`crate::overlap::decide_strict`]).
    pub strict: bool,
    /// The runs the pass took as ended though GitHub says they are queued
    /// or in progress, which the strict check leaves out.
    pub ended: Option<&'a std::collections::BTreeSet<u64>>,
    /// The open pull requests the strict check waives.
    pub waiver: overlap::Waiver,
    /// The hash of the operator's direction the pass put in the plan's
    /// brief, which its record carries ([`recorded_direction`]).
    pub direction: Option<&'a str>,
    /// The topic-admitted midstream forks stage 2 read: an implement or fix
    /// plan that works in one gets [`crate::promote::midstream_brief`].
    pub midstreams: Option<&'a [String]>,
    /// The pass's `stackHeld`: the lower issue a plan that stacks on nothing
    /// stacks on instead of waiting, and the pull request its base must be;
    /// another base, none, or an overlap with anything else waits.
    pub stack: Option<(u64, u64)>,
}

#[derive(Clone, Copy)]
pub struct ShutdownRetry<'a> {
    pub(crate) run: u64,
    pub(crate) receipt: &'a Comment,
    pub(crate) bot: &'a str,
}

impl ShutdownRetry<'_> {
    fn original(&self, claims: &[(u64, &Comment)]) -> Result<u64> {
        let [(number, receipt)] = claims else {
            bail!("the shutdown retry no longer has one original claim");
        };
        ensure!(
            *number != 0
                && receipt.url == self.receipt.url
                && receipt.body == self.receipt.body
                && written_by(receipt, self.bot),
            "the shutdown retry's original claim changed"
        );
        Ok(*number)
    }
}

/// A dispatcher's refusal before it sent anything, as a lease admission
/// that found no slot: [`dispatch_with`] releases the plan's records, so a
/// later dispatch may take it.
#[derive(Debug)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// [`dispatch`] with its batch, bot, collaborator rule and [`Scheduled`] checks.
pub fn dispatch_with<C: Transport + Rest, D: Rest>(
    client: &C,
    dispatcher: &D,
    issue: &ItemRef,
    writers: &[&str],
    target: &Target,
    (batch, bot, collaborators, scheduled): (
        usize,
        Option<&str>,
        Option<crate::input::Rule>,
        Scheduled,
    ),
) -> Result<Dispatched> {
    target.validate()?;
    ensure!(
        batch <= BATCH_LIMIT,
        "a batch has at most {BATCH_LIMIT} extra issues"
    );
    if let Some(bot) = bot {
        ensure!(is_github_login(bot), "invalid login {bot:?}");
    }
    let comments = issue_comments(client, issue)?;
    let (mut plan, from) = newest_plan(&comments, writers)?;
    check_manual_dispatch(&comments, writers)?;
    if let Some((lower, _)) = scheduled.stack.filter(|_| plan.stacks_on.is_none()) {
        plan.stacks_on = Some(lower);
    }
    let legacy = target;
    let routing = scheduled
        .routing
        .map(|route| {
            route
                .select(&plan.start(None))
                .map(|selected| selected.then_some(route))
        })
        .transpose()?
        .flatten();
    let target = routing.map(|route| &route.target).unwrap_or(target);
    if let Some(route) = routing {
        ensure!(
            plan.stacks_on.is_none(),
            "route does not support stacked plans/base input"
        );
        ensure!(batch == 0, "routed dispatch does not support batching yet");
        route.check_idle(client, legacy, plan.work_repository())?;
    }
    let id = plan_id(from)?;
    check_plan_id(&id, scheduled.plan)?;
    if let Some(pool) = scheduled.pool {
        ensure!(
            plan.pool.is_empty() || plan.pool == pool,
            "the plan asks for pool {}, not {pool} as the pass checked",
            plan.pool
        );
        plan.pool = pool.into();
    }
    // Records count only from writers, so every dispatching account must be
    // one: two accounts that each read only their own records would both
    // dispatch, as would a new account after a token is rotated.
    let login = require_writer(client, writers)?;
    let claims = held(client, &comments, writers, &id, issue)?;
    let retry = scheduled.shutdown_retry;
    let original = if let Some(retry) = retry {
        ensure!(
            batch == 0 && routing.is_none(),
            "shutdown retries start a single plan"
        );
        ensure!(
            login.eq_ignore_ascii_case(retry.bot),
            "only the bot can replace a shutdown retry's claim"
        );
        ensure!(
            !already_redispatched(&comments, retry.bot, &id),
            "the plan was recovered already"
        );
        Some((retry, retry.original(&claims)?))
    } else {
        if let Some((_, record)) = claims.first() {
            bail!(
                "the plan in {} has a dispatch record already, {}; edit or replace the plan to dispatch it again",
                from.url,
                record.url
            );
        }
        None
    };
    // The plan may change another repository than the issue it is on: its
    // pull requests and runs are that repository's.
    let dest = ItemRef {
        repository: plan.work_repository().into(),
        number: plan.item,
        ..issue.clone()
    };
    let chosen = scheduled.stack.map(|(_, pull)| pull);
    let stacked = stack(client, &dest, plan, bot)?.and_then(|stack| match (chosen, &stack.1) {
        (Some(pull), base) if base.as_ref().is_none_or(|b| b.pull != pull) => {
            let why = format!("its base is no longer pull request {pull}");
            Err(Decision::Wait(why, Vec::new()))
        }
        _ => Ok(stack),
    });
    let (plan, base, stacked) = match stacked {
        Ok(stack) => stack,
        Err(wait) => {
            return Ok(Dispatched {
                record: None,
                run: None,
                batched: vec![],
                notes: vec![],
                overlap: Some(wait),
            });
        }
    };
    // A stacked run shares the files of the stack below it by design: its
    // plan, not a guess from paths, decided how it runs. One the pass
    // stacked still waits on any other overlap, unwaived, on any active run,
    // or on a read too short to show there is none.
    let none = std::collections::BTreeSet::new();
    let ended = scheduled.ended.unwrap_or(&none);
    let strict = (ended, &scheduled.waiver);
    let check = |bot| match (chosen, scheduled.strict) {
        (Some(pull), _) => overlap::decide_stacked(
            client,
            (issue, &dest),
            &plan.brief,
            bot,
            target,
            ended,
            pull,
        ),
        (None, true) => {
            overlap::decide_strict(client, (issue, &dest), &plan.brief, bot, target, strict)
        }
        (None, false) => overlap::decide(
            client,
            issue,
            &dest,
            &plan.brief,
            bot,
            target,
            (plan.kind == "fix", scheduled.sole_closer),
        ),
    };
    // Its record, as any stacked run's, carries no overlap unless it waits.
    let overlap = match chosen {
        Some(_) => bot.map(check).filter(|d| matches!(d, Decision::Wait(..))),
        None => bot.filter(|_| base.is_none()).map(check),
    };
    if let Some(Decision::Wait(..)) = overlap {
        // Unrecorded, so the next pass decides again on fresh state.
        return Ok(Dispatched {
            record: None,
            run: None,
            batched: vec![],
            notes: vec![],
            overlap,
        });
    }
    // Upstream readers see only what a midstream run writes once promoted.
    let midstream = scheduled.midstreams.is_some_and(|forks| {
        matches!(plan.kind.as_str(), "implement" | "fix")
            && forks
                .iter()
                .any(|f| f.eq_ignore_ascii_case(plan.work_repository()))
    });
    let plan = match midstream {
        true => {
            let source = (plan.kind == "implement").then_some((plan.repo.as_str(), plan.item));
            JobPlan {
                brief: plan.brief.clone()
                    + &crate::promote::midstream_brief(plan.work_repository(), source),
                ..plan
            }
        }
        false => plan,
    };
    let note = overlap
        .as_ref()
        .map(|d| format!(" {}", d.sentence()))
        .unwrap_or_default()
        + &stacked;
    // A batch's other issues would land on the lower slice's branch too.
    ensure!(
        plan.target_repo.is_none() || batch == 0,
        "target_repo does not support batching"
    );
    let batch = if base.is_some() { 0 } else { batch };
    let chosen = crate::batch::select(client, issue, &plan, writers, batch)?;
    if let Some(rule) = collaborators {
        let source = ItemRef {
            repository: plan.repo.clone(),
            ..dest.clone()
        };
        check_inputs(client, issue, &source, &chosen.extras, rule)?;
    }
    let on_base = base
        .as_ref()
        .map(|b| format!("\n<!-- {STACKED_MARKER}: {} -->", b.pull))
        .unwrap_or_default();
    let base = base.as_ref().map(|b| b.branch.as_str());
    let request = |extras: &[&crate::batch::Extra]| {
        let job = JobPlan {
            brief: crate::batch::brief(&plan, extras),
            ..plan.clone()
        };
        job.check_start(target, base)?;
        anyhow::Ok(job)
    };
    // Built before anything is written, so a bad request posts no record.
    request(&chosen.extras.iter().collect::<Vec<_>>())?;
    dispatcher.check_request_admission()?;
    let post = |on: &ItemRef, plan: &str, plan_url: &str, header: String, text: String| {
        let (_, posted) = send(
            client,
            "POST",
            &format!(
                "{API_ROOT}repos/{}/issues/{}/comments",
                on.repository, on.number
            ),
            &json!({"body": format!("{header}\n{text}{note}")}),
            0,
        )?;
        anyhow::Ok(Record {
            issue: on.clone(),
            plan: plan.into(),
            plan_url: plan_url.into(),
            header,
            id: posted["id"].as_u64().context("the new comment has no id")?,
            url: posted["html_url"]
                .as_str()
                .context("the new comment has no URL")?
                .to_owned(),
        })
    };
    let edit = |record: &Record, text: String| {
        send(
            client,
            "PATCH",
            &format!(
                "{API_ROOT}repos/{}/issues/comments/{}",
                record.issue.repository, record.id
            ),
            &json!({"body": format!("{}\n{text}{note}", record.header)}),
            0,
        )
        .map(drop)
    };
    // Read again without a cache. Our own record counts even where the list
    // does not show it yet: only an earlier one stops this dispatch. This
    // relies on GitHub's reads showing comments posted before them; a caller
    // that runs dispatch in one concurrency group does not need it.
    // `Ok(Some(why))` is a confirmed conflict; `Err` a read that failed.
    let check = |record: &Record| -> Result<Option<String>> {
        let again = issue_comments(client, &record.issue)?;
        // A writer's edit since the first read is a new plan, for the next pass.
        let (_, now) = newest_plan(&again, writers)?;
        // Only the first record is of the plan dispatched from `issue`.
        let rewritten = record.plan == id
            && scheduled
                .posted
                .is_some_and(|posted| now.edited || now.body != posted);
        if plan_id(now)? != record.plan || rewritten {
            return Ok(Some(
                "the plan changed while it was being dispatched".into(),
            ));
        }
        let claims = held(client, &again, writers, &record.plan, &record.issue)?;
        if let Some((retry, comment)) = original.filter(|_| record.plan == id) {
            check_manual_dispatch(&again, writers)?;
            ensure!(
                !already_redispatched(&again, retry.bot, &id),
                "the plan was recovered already"
            );
            // Only this contender may ignore the original claim, and only
            // after its own replacement is visible. Competing claims still
            // use the ordinary first-writer rule.
            let (earlier, rest) = claims.split_at(claims.partition_point(|(n, _)| *n < record.id));
            ensure!(
                retry.original(earlier)? == comment,
                "the original shutdown claim changed"
            );
            ensure!(
                rest.first()
                    .is_some_and(|(n, c)| *n == record.id && written_by(c, retry.bot)),
                "the replacement shutdown claim could not be read back"
            );
            return Ok(None);
        }
        Ok(claims
            .into_iter()
            .find(|(n, _)| *n < record.id)
            .map(|(_, first)| format!("{} recorded this plan first", first.url)))
    };
    let mut header = marker_line(&id);
    if scheduled.record_single && batch == 0 {
        header.push('\n');
        header.push_str(SINGLE_DISPATCH);
    }
    if let Some(hash) = scheduled.direction {
        header.push_str(&format!("\n<!-- {DIRECTION_MARKER}: {hash} -->"));
    }
    header.push_str(&on_base);
    let mut records = vec![post(
        issue,
        &id,
        &from.url,
        header,
        format!("Dispatching the plan in {}.", from.url),
    )?];
    // Extras left out, by index into `chosen.extras`, why, and whether their
    // record is released (the read-back failed rather than found a conflict).
    let mut dropped: Vec<(usize, String, bool)> = Vec::new();
    let sent = std::cell::Cell::new(false);
    let started = (|| -> Result<Option<String>> {
        for extra in &chosen.extras {
            records.push(post(
                &extra.issue,
                &extra.id,
                &extra.from.url,
                format!("{}\n{}", marker_line(&extra.id), batch_line(issue)),
                format!(
                    "Dispatching the plan in {} with {}.",
                    extra.from.url,
                    issue.display()
                ),
            )?);
        }
        if let Some(why) = check(&records[0])? {
            bail!(why);
        }
        // Another pass taking one extra first leaves only that extra out.
        for (n, record) in records.iter().enumerate().skip(1) {
            match check(record) {
                Ok(None) => {}
                Ok(Some(why)) => dropped.push((n - 1, why, false)),
                Err(why) => dropped.push((n - 1, format!("{why:#}"), true)),
            }
        }
        let taken: Vec<_> = (chosen.extras.iter().enumerate())
            .filter(|(n, _)| !dropped.iter().any(|(d, ..)| d == n))
            .map(|(_, e)| e)
            .collect();
        let job = request(&taken)?;
        let github = GitHub {
            target,
            run_details: true,
        };
        let mut admission_failed = false;
        let outcome = github.start_routed(
            &job.start(base),
            routing,
            || {
                if let Some(route) = routing {
                    route
                        .check_idle(client, legacy, job.work_repository())
                        .inspect_err(|_| {
                            admission_failed = true;
                        })?;
                }
                Ok(())
            },
            |path, body| {
                sent.set(true);
                dispatcher.send("POST", &format!("{API_ROOT}{path}"), body)
            },
        );
        match outcome {
            StartOutcome::Started(run) => Ok(Some(run.url)),
            StartOutcome::Unnamed => Ok(None),
            // Only a failed route check before any POST is definitely unsent.
            // A compatibility retry's check cannot release an earlier send's claim.
            StartOutcome::NotStarted(error) if admission_failed && !sent.get() => {
                Err(Refused(format!("{error:#}")).into())
            }
            // A brief has already posted a plan the caller can retry. A
            // shutdown retry still has the old claim. Release the new claim
            // only when the backend knows nothing started.
            StartOutcome::NotStarted(error)
                if (scheduled.posted.is_some() || retry.is_some())
                    && !error.is::<crate::pass::Degradation>() =>
            {
                Err(error.context(Refused("workflow start refused".into())))
            }
            StartOutcome::NotStarted(error) | StartOutcome::Ambiguous(error) => Err(error),
        }
    })();
    let run = match started {
        Ok(run) => run,
        Err(error) => {
            let why: String = format!("{error:#}").chars().take(ERROR_LIMIT).collect();
            let refused = error.is::<Refused>() || error.is::<crate::pass::Degradation>();
            // Refused at the controller fence before it was sent, here or by
            // a dispatcher that says so ([`Unsent`]): every later write is
            // refused too, so the records keep their plans, as the error says.
            let unsent = |error: anyhow::Error| {
                let held: Vec<_> = (records.iter())
                    .map(|r| format!("{} still holds the plan in {}", r.url, r.plan_url))
                    .collect();
                let held = held.join("; ");
                error.context(format!(
                    "nothing was sent, but {held}: post the plan again to dispatch it"
                ))
            };
            if error.is::<Lost>() && (!sent.get() || error.is::<Unsent>()) {
                return Err(unsent(error));
            }
            let mut noted = Ok(());
            for record in &records {
                noted = noted.and(match refused {
                    // Without its marker the comment no longer holds the plan.
                    true => send(
                        client,
                        "PATCH",
                        &format!(
                            "{API_ROOT}repos/{}/issues/comments/{}",
                            record.issue.repository, record.id
                        ),
                        &json!({"body": format!(
                            "The plan in {} was not dispatched ({why}). A later dispatch may take it.{note}",
                            record.plan_url
                        )}),
                        0,
                    )
                    .map(drop),
                    false => edit(record, format!(
                        "The plan in {} was not dispatched, or not knowingly ({why}). It is not tried again; edit or replace the plan to dispatch it.",
                        record.plan_url
                    )),
                });
            }
            return Err(match noted {
                Ok(()) => error,
                Err(also) if refused && scheduled.posted.is_some() => {
                    error.context(ClaimReleaseUnconfirmed(also))
                }
                Err(also) if refused && also.is::<Lost>() => {
                    unsent(error.context(format!("its record was not updated: {also:#}")))
                }
                Err(also) => error.context(format!("its record was not updated: {also:#}")),
            });
        }
    };
    let mut notes = chosen.notes;
    for (n, record) in records.iter().enumerate() {
        let left = n
            .checked_sub(1)
            .and_then(|e| dropped.iter().find(|(d, ..)| *d == e));
        let text = match (left, &run) {
            (Some((_, why, true)), _) => {
                let why: String = why.chars().take(ERROR_LIMIT).collect();
                notes.push(format!("{}: {why}", record.issue.display()));
                // Without its marker the comment no longer holds the plan.
                let updated = send(
                    client,
                    "PATCH",
                    &format!(
                        "{API_ROOT}repos/{}/issues/comments/{}",
                        record.issue.repository, record.id
                    ),
                    &json!({"body": format!(
                        "The plan in {} was left out of the run for {}: it could not be checked ({why}). A later dispatch may take it.{note}",
                        record.plan_url,
                        issue.display()
                    )}),
                    0,
                )
                .with_context(|| {
                    format!(
                        "dispatched {}, but {} still holds a plan it left out",
                        run.as_deref().unwrap_or("the plan"),
                        record.url
                    )
                });
                if let Err(error) = updated {
                    if error.is::<crate::pass::Degradation>() {
                        break;
                    }
                    return Err(error);
                }
                continue;
            }
            (Some((_, why, false)), _) => {
                let why: String = why.chars().take(ERROR_LIMIT).collect();
                notes.push(format!("{}: {why}", record.issue.display()));
                format!(
                    "The plan in {} was left out of the run for {} ({why}). It is not tried again; edit or replace the plan to dispatch it.",
                    record.plan_url,
                    issue.display()
                )
            }
            (None, Some(run)) if n > 0 => format!(
                "Dispatched the plan in {} with {}: [run]({run}).",
                record.plan_url,
                issue.display()
            ),
            (None, Some(run)) => {
                format!("Dispatched the plan in {}: [run]({run}).", record.plan_url)
            }
            (None, None) => format!(
                "Dispatched the plan in {}{} to {} {}; GitHub did not name the run.",
                record.plan_url,
                match n {
                    0 => String::new(),
                    _ => format!(" with {}", issue.display()),
                },
                target.caller,
                target.workflow
            ),
        };
        // The run started: say so, rather than only that the record is stale.
        let updated = edit(record, text).with_context(|| {
            format!(
                "dispatched {}, but {} still says it is starting",
                run.as_deref().unwrap_or("the plan"),
                record.url
            )
        });
        // The pass still has its confirmed receipt when it can no longer
        // update the forge's comment. Do not send more with that credential.
        if let Err(error) = updated {
            if error.is::<crate::pass::Degradation>() {
                // Never retire the original after losing write authority.
                break;
            }
            return Err(error);
        }
        // Until the replacement has a confirmed dispatch and receipt, the
        // original still holds the plan. In particular a late lease refusal
        // can release just the replacement, without spending the recovery.
        if let Some((retry, comment)) = original {
            let old_run = retry.run;
            let repo = &target.caller;
            let body = format!(
                "{}\nThe plan in {} was dispatched, but its [run](https://{DEFAULT_HOST}/{repo}/actions/runs/{old_run}) lost its runner before check. The pass replaced its dispatch claim in {}.",
                redispatch_marker(&id),
                from.url,
                record.url,
            );
            if let Err(error) = send(
                client,
                "PATCH",
                &format!(
                    "{API_ROOT}repos/{}/issues/comments/{comment}",
                    issue.repository
                ),
                &json!({"body": body}),
                0,
            ) {
                notes.push(format!(
                    "could not confirm retirement of the original shutdown claim: {error:#}"
                ));
            }
        }
    }
    Ok(Dispatched {
        record: Some(records[0].url.clone()),
        run,
        batched: (chosen.extras.iter().enumerate())
            .filter(|(n, _)| !dropped.iter().any(|(d, ..)| d == n))
            .map(|(_, e)| e.issue.display())
            .collect(),
        notes,
        overlap,
    })
}

/// `plan` after `intro`, as a comment the pass or a planless dispatch posts.
pub(crate) fn plan_body(intro: &str, plan: &Value) -> String {
    format!(
        "{intro}\n\n```{PLAN_FENCE}\n{plan:#}\n```\n\n{}",
        crate::Footer::default()
    )
}

/// Posts `plan` on `issue` after `intro`, as the plan writer the token is,
/// and returns the posted plan's id ([`plan_id`]).
pub(crate) fn post_plan<R: Rest>(
    client: &R,
    issue: &ItemRef,
    intro: &str,
    plan: &Value,
) -> Result<String> {
    let body = plan_body(intro, plan);
    let comments = format!(
        "{API_ROOT}repos/{}/issues/{}/comments",
        issue.repository, issue.number
    );
    let (_, posted) = send(client, "POST", &comments, &json!({"body": body}), 0)?;
    let field = |key: &str| {
        posted[key]
            .as_str()
            .with_context(|| format!("posted plan has no {key}"))
    };
    let created = OffsetDateTime::parse(field("created_at")?, &Rfc3339)
        .context("posted plan's created_at")?;
    plan_id(&Comment {
        url: field("html_url")?.into(),
        body,
        author: None,
        edited: false,
        editor: None,
        created,
        changed: created,
    })
}

/// Wait for GitHub to show the plan just posted, unchanged, before
/// [`dispatch_with`] reads it; never repeat the write on a stale read.
fn wait_for_plan<T: Transport>(client: &T, issue: &ItemRef, id: &str) -> Result<()> {
    const ATTEMPTS: usize = 6;
    const DELAY: std::time::Duration = std::time::Duration::from_millis(500);
    for attempt in 0..ATTEMPTS {
        if attempt != 0 {
            std::thread::sleep(DELAY);
        }
        if issue_comments(client, issue)?
            .iter()
            .any(|c| plan_id(c).is_ok_and(|seen| seen == id))
        {
            return Ok(());
        }
    }
    Err(Refused(format!(
        "posted plan {id} is not visible unchanged on {}; no dispatch was sent",
        issue.display()
    ))
    .into())
}

/// Refuse a dispatch outside the pass where a writer's living status ledger
/// is on the issue.
pub(crate) fn check_manual_dispatch(comments: &[Comment], writers: &[&str]) -> Result<()> {
    ensure!(
        !comments
            .iter()
            .any(|c| c.body.starts_with(crate::pass::LIVING_STATUS_MARKER)
                && trusted(writers, &c.author)),
        "this issue uses a living status ledger; dispatch through its configured pass"
    );
    Ok(())
}

fn require_writer(client: &impl Transport, writers: &[&str]) -> Result<String> {
    let login = viewer(client)?;
    ensure!(
        writers.iter().any(|w| w.eq_ignore_ascii_case(&login)),
        "{login} is not a plan writer; dispatch with the operator's or the planner's token"
    );
    Ok(login)
}

/// Build a hosted plan using the same parser as a hand-written comment.
pub fn brief_plan(item: &ItemRef, kind: &str, pool: &str, brief: &str) -> Result<(JobPlan, Value)> {
    let block = json!({
        "schema": JOB_PLAN_SCHEMA,
        "repo": item.repository,
        "item": item.number,
        "kind": kind,
        "runner": "hosted",
        "pool": pool,
        "brief": brief,
    });
    let job = JobPlan::from_comment(&plan_body("", &block))?.context("missing generated plan")?;
    Ok((job, block))
}

/// Where a direct brief's plan and record go: on `item` itself, or for a fix
/// on pull request `item`, on the same-repository issue `source` the caller
/// named. Nothing the pull request says chooses it.
pub fn brief_issue(
    client: &(impl Rest + Transport),
    item: &ItemRef,
    source: Option<u64>,
) -> Result<ItemRef> {
    let read = |collection, number| {
        let reply = client.get(
            &format!("{API_ROOT}repos/{}/{collection}/{number}", item.repository),
            None,
        )?;
        ensure!(
            reply.status == 200 && reply.body["number"].as_u64() == Some(number),
            "cannot read {collection}/{number} in {} (HTTP {})",
            item.repository,
            reply.status
        );
        Ok(reply.body)
    };
    let mut issue = item.clone();
    if let Some(number) = source {
        // GitHub answers this only for a pull request.
        read("pulls", item.number)?;
        issue.number = number;
    }
    ensure!(
        read("issues", issue.number)?["pull_request"].is_null(),
        "{} is not an issue",
        issue.display()
    );
    Ok(issue)
}

/// What [`dispatch_brief`] refuses before it posts anything, so that a
/// refusal leaves no plan behind; a preview runs the same checks. With a
/// `bot`, what [`overlap::decide`] decided: a wait posts nothing.
pub fn check_brief<C: Transport + Rest>(
    client: &C,
    (issue, item, job): (&ItemRef, &ItemRef, &JobPlan),
    writers: &[&str],
    target: &Target,
    (bot, collaborators, sole_closer): (Option<&str>, Option<crate::input::Rule>, bool),
) -> Result<Option<Decision>> {
    if let Some(bot) = bot {
        ensure!(is_github_login(bot), "invalid login {bot:?}");
    }
    // Some readers recognize markers even inside a plan's JSON string. A
    // supervisor note, for example, would make them take it for another comment.
    ensure!(
        !brief_has_marker(&job.brief),
        "the brief contains a board marker, which its plan comment may not; nothing was posted"
    );
    job.check_start(target, None)?;
    let login = require_writer(client, writers)?;
    check_manual_dispatch(&issue_comments(client, issue)?, writers)?;
    if let Some(rule) = collaborators {
        // The plan and its record will be this account's comments on `issue`.
        crate::input::check_posting(client, issue, rule, &login)
            .context("not dispatched: --collaborators-only")?;
        if item.number != issue.number {
            check_inputs(client, item, item, &[], rule)?;
        }
    }
    Ok(bot.map(|bot| {
        overlap::decide(
            client,
            issue,
            item,
            &job.brief,
            bot,
            target,
            (job.kind == "fix", sole_closer),
        )
    }))
}

/// Post a direct brief, then take the same claim and admission path as a plan
/// written by hand, but only for the comment this call posted: a newer or
/// edited plan refuses the dispatch. Where it waits or is refused once the
/// plan is posted, the plan is left, never deleted, and the error links it.
pub fn dispatch_brief<C: Transport + Rest, D: Rest>(
    client: &C,
    dispatcher: &D,
    (issue, item, job, block): (&ItemRef, &ItemRef, &JobPlan, &Value),
    writers: &[&str],
    target: &Target,
    (bot, collaborators, sole_closer): (Option<&str>, Option<crate::input::Rule>, bool),
) -> Result<Dispatched> {
    let checked = check_brief(
        client,
        (issue, item, job),
        writers,
        target,
        (bot, collaborators, sole_closer),
    )?;
    if let Some(wait @ Decision::Wait(..)) = checked {
        return Ok(Dispatched {
            record: None,
            run: None,
            batched: vec![],
            notes: vec![],
            overlap: Some(wait),
        });
    }
    dispatcher.check_request_admission()?;
    let id = post_plan(client, issue, BRIEF_INTRO, block)?;
    let posted = plan_body(BRIEF_INTRO, block);
    let done = wait_for_plan(client, issue, &id).and_then(|()| {
        let scheduled = Scheduled {
            plan: Some(&id),
            posted: Some(&posted),
            sole_closer,
            ..Default::default()
        };
        let options = (0, bot, collaborators, scheduled);
        dispatch_with(client, dispatcher, issue, writers, target, options)
    });
    let comment = id
        .split_once('@')
        .map_or(id.as_str(), |(comment, _)| comment);
    let url = format!(
        "https://{}/{}/issues/{}#issuecomment-{comment}",
        issue.host, issue.repository, issue.number
    );
    let cause = match done {
        Ok(Dispatched {
            record: None,
            overlap,
            ..
        }) => anyhow::anyhow!(
            overlap
                .as_ref()
                .map_or_else(|| "it waits".to_owned(), Decision::sentence)
        ),
        Err(error)
            if !error.is::<ClaimReleaseUnconfirmed>()
                && (error.is::<Refused>() || error.is::<crate::pass::Degradation>()) =>
        {
            error
        }
        _ => {
            return done
                .with_context(|| format!("plan {url} was posted; inspect it before retrying"));
        }
    };
    Err(cause.context(BriefNotStarted { plan_id: id, url }))
}

/// A brief left its plan on the issue without starting a run or holding its claim.
#[derive(Debug)]
pub struct BriefNotStarted {
    pub plan_id: String,
    url: String,
}

impl std::fmt::Display for BriefNotStarted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "no job was started; the plan stays at {}", self.url)
    }
}

impl std::error::Error for BriefNotStarted {}

#[derive(Debug)]
struct ClaimReleaseUnconfirmed(anyhow::Error);

impl std::fmt::Display for ClaimReleaseUnconfirmed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "no job was started; its claim could not be confirmed released: {:#}",
            self.0
        )
    }
}

/// What the plan [`dispatch_brief`] posts says first.
const BRIEF_INTRO: &str = "Plan submitted by `agent-board dispatch`.";

fn brief_has_marker(brief: &str) -> bool {
    // These are protocol tags, not a ban on the `agent-board-` namespace in
    // prose or in the names of files, repositories and ordinary code blocks.
    fn tag(s: &str) -> &str {
        s.split(|ch: char| ch.is_ascii_whitespace() || ch == ':')
            .next()
            .unwrap_or_default()
    }
    crate::input::is_supervisor_note(brief)
        || brief.split("<!-- agent-board-").skip(1).any(|rest| {
            matches!(
                tag(rest),
                "alarm"
                    | "batch"
                    | "claim"
                    | "closed-target"
                    | "decision"
                    | "dependencies"
                    | "diagnosis"
                    | "direction"
                    | "dispatch"
                    | "epic-apply"
                    | "epic-children"
                    | "epic-done"
                    | "epic-fingerprint"
                    | "epic-parent"
                    | "failure-signature"
                    | "fix-claim"
                    | "followed-upstream"
                    | "hold"
                    | "holds"
                    | "inputs"
                    | "intake"
                    | "maintain-plan"
                    | "maintainer-report"
                    | "merged"
                    | "notification"
                    | "pass-recovery-requested"
                    | "pass-restart"
                    | "pin"
                    | "plan-epic"
                    | "promote-status"
                    | "public-merge-queues"
                    | "receipt"
                    | "redispatched"
                    | "release"
                    | "result"
                    | "review-refused"
                    | "review-refresh"
                    | "review-sent"
                    | "run"
                    | "stacked"
                    | "status"
                    | "status-records"
                    | "status-state"
                    | "supervisor-status"
                    | "sweep"
                    | "sweep-applied"
                    | "sweep-apply"
                    | "sweep-list"
                    | "triage-released"
                    | "verdict-apply"
            )
        })
        || [
            PLAN_FENCE,
            crate::action::ACTION_FENCE,
            crate::epic::EPIC_PLAN_FENCE,
            crate::epic_apply::APPLY_MARKER,
            crate::session::SESSION_FENCE,
            crate::session_apply::APPLY_FENCE,
            "agent-board-draft-review",
            "agent-board-intake-source",
            "agent-board-maintain-digest",
            "agent-board-maintain-plan",
            "agent-board-pr-triage",
            "agent-board-promoted",
            "agent-board-promoting",
            "agent-board-recommendation",
            "agent-board-sweep",
            "agent-board-sweep-applied",
            "agent-board-sweep-verdicts",
        ]
        .iter()
        .any(|fence| !fence_spans(brief, fence).is_empty())
}

/// Kinds a planless dispatch builds a plan of (agent-board#1083): only
/// what a fully specified issue asks for.
pub const PLANLESS_KINDS: &[&str] = &["implement"];

/// What the plan a planless dispatch posts says first.
pub const PLANLESS_INTRO: &str = "`agent-board dispatch` was asked to start this issue without a plan comment; this is the plan it built, which its dispatch record names.";

/// The plan a planless dispatch builds for `issue` (agent-board#1083):
/// hosted, working in the issue's own repository, and validated as a plan
/// comment's is, so it is held to the same bounds. Its JSON block, as
/// posted, comes with it.
pub fn planless(issue: &ItemRef, kind: &str, pool: &str, brief: &str) -> Result<(JobPlan, Value)> {
    ensure!(
        PLANLESS_KINDS.contains(&kind),
        "a planless dispatch's kind is one of {}",
        PLANLESS_KINDS.join(", ")
    );
    brief_plan(issue, kind, pool, brief).context("planless dispatch")
}

/// `issue`'s body as a planless dispatch's brief. Weighed as a plan comment
/// is: a writer's own text, edited by no one else since, so a visitor's
/// issue text never becomes a task a writer's token starts.
pub fn body_brief<T: Transport>(client: &T, issue: &ItemRef, writers: &[&str]) -> Result<String> {
    let (owner, name) = issue
        .repository
        .split_once('/')
        .context("invalid repository")?;
    let data = client.graphql(
        crate::pass::BODY_QUERY,
        json!({"owner": owner, "name": name, "number": issue.number}),
    )?;
    let node = data
        .pointer("/repository/issue")
        .filter(|n| n.is_object())
        .with_context(|| format!("{} is not an issue", issue.display()))?;
    let body = comment(node)?;
    ensure!(
        trusted(writers, &body.author) && !foreign_edit(&body, writers),
        "the body of {} was not written, or was last edited, by a plan writer; give the task with --task",
        issue.display()
    );
    Ok(body.body)
}

/// Refuses a planless dispatch of an issue whose `comments` hold a writer's
/// dispatch record, of a run that started or may have, or a writer's plan,
/// which a dispatch without `--kind` starts.
pub fn planless_check(comments: &[Comment], writers: &[&str]) -> Result<()> {
    let marker = format!("<!-- {DISPATCH_MARKER}: ");
    if let Some(record) = comments
        .iter()
        .find(|c| trusted(writers, &c.author) && c.body.starts_with(&marker))
    {
        bail!(
            "a run is recorded for this issue already, {}; it is not started again",
            record.url
        );
    }
    if let Some(plan) = comments.iter().find(|c| weighed(c, writers, PLAN_FENCE)) {
        bail!("{} holds a plan; dispatch it without --kind", plan.url);
    }
    Ok(())
}

/// Start a `kind` run of `issue` with `brief` on `pool` without a plan
/// comment (agent-board#1083): checked by [`planless_check`], the plan
/// [`planless`] builds is posted as the token's, then [`dispatch_with`]
/// starts exactly that plan, so its record, read back and edited as any
/// plan's, tells a later pass the issue was started. The plan is removed
/// where the dispatch waits or is refused before sending.
pub fn dispatch_planless<C: Transport + Rest, D: Rest>(
    client: &C,
    dispatcher: &D,
    (issue, kind, pool, brief): (&ItemRef, &str, &str, &str),
    writers: &[&str],
    target: &Target,
    (bot, collaborators): (Option<&str>, Option<crate::input::Rule>),
) -> Result<Dispatched> {
    target.validate()?;
    let (_, block) = planless(issue, kind, pool, brief)?;
    planless_check(&issue_comments(client, issue)?, writers)?;
    // Checked before the plan is posted, which only a writer's may be.
    let login = viewer(client)?;
    ensure!(
        writers.iter().any(|w| w.eq_ignore_ascii_case(&login)),
        "{login} is not a plan writer; dispatch with the operator's or the planner's token"
    );
    if let Some(rule) = collaborators {
        check_inputs(client, issue, issue, &[], rule)?;
    }
    let id = post_plan(client, issue, PLANLESS_INTRO, &block)?;
    let scheduled = Scheduled {
        plan: Some(&id),
        ..Default::default()
    };
    let done = dispatch_with(
        client,
        dispatcher,
        issue,
        writers,
        target,
        (0, bot, collaborators, scheduled),
    );
    // Where nothing was sent, the plan goes too: left, it would be started
    // as any plan, without `--kind`'s lease.
    let why = match &done {
        Ok(Dispatched { record: None, .. }) => "it waits".to_owned(),
        Err(error) if error.is::<Refused>() => format!("{error:#}"),
        _ => return done,
    };
    let comment = id
        .split_once('@')
        .map_or(id.as_str(), |(comment, _)| comment);
    let url = format!(
        "{API_ROOT}repos/{}/issues/comments/{comment}",
        issue.repository
    );
    send(client, "DELETE", &url, &Value::Null, 404)
        .with_context(|| format!("not dispatched ({why}), and its plan was not removed"))?;
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn plan() -> Value {
        json!({
            "schema": JOB_PLAN_SCHEMA,
            "repo": "ostreedev/ostree",
            "item": 3665,
            "kind": "implement",
            "runner": "hosted",
            "pool": "claude",
            "brief": "Follow up on the review of ostreedev/ostree#3665.",
        })
    }

    fn body(plan: &Value) -> String {
        format!("Plan for this issue:\n\n```{PLAN_FENCE}\n{plan:#}\n```\n")
    }

    fn at(time: &str) -> OffsetDateTime {
        OffsetDateTime::parse(time, &Rfc3339).unwrap()
    }

    fn comment(n: u32, author: &str, editor: Option<&str>, changed: &str, body: String) -> Comment {
        Comment {
            url: format!("https://github.com/cgwalters-forge/tracker/issues/540#issuecomment-{n}"),
            body,
            author: Some(author.into()),
            edited: editor.is_some(),
            editor: editor.map(Into::into),
            created: at(changed),
            changed: at(changed),
        }
    }

    #[test]
    fn plan_validation_table() {
        let valid = JobPlan::from_json(&plan()).unwrap();
        assert_eq!(valid.item, 3665);
        assert_eq!(valid.effort, None);
        for effort in [
            Value::Null,
            json!(false),
            json!(7),
            json!({}),
            json!(""),
            json!("default"),
            json!("Heavy"),
        ] {
            let mut invalid = plan();
            invalid["effort"] = effort;
            assert!(
                JobPlan::from_json(&invalid)
                    .unwrap_err()
                    .to_string()
                    .contains("effort")
            );
        }
        let mut no_pool = plan();
        no_pool.as_object_mut().unwrap().remove("pool");
        assert_eq!(JobPlan::from_json(&no_pool).unwrap().pool, "");
        // Pool names another organization's pools.json may use.
        for pool in [
            "gpt5",
            "claude-opus",
            "glm_5",
            "5",
            "tier1",
            &"a".repeat(32),
        ] {
            let mut named = plan();
            named["pool"] = json!(pool);
            assert_eq!(JobPlan::from_json(&named).unwrap().pool, pool);
        }
        // Each edit of a valid plan, and the error it must give.
        let long = "x".repeat(PLAN_BRIEF_LIMIT + 1);
        for (key, value, error) in [
            (
                "schema",
                json!("agent-board/job-plan/v2"),
                "unsupported plan schema",
            ),
            ("schema", Value::Null, "schema is not a string"),
            ("repo", json!("ostreedev/ostree/../x"), "invalid repository"),
            ("repo", json!("ostreedev"), "invalid repository"),
            ("target_repo", Value::Null, "target_repo is not a string"),
            ("target_repo", json!(""), "invalid repository"),
            (
                "target_repo",
                json!("owner/repo/extra"),
                "invalid repository",
            ),
            ("item", json!(0), "positive issue number"),
            ("item", json!(-1), "positive issue number"),
            ("item", json!("3665"), "positive issue number"),
            ("item", json!(1.5), "positive issue number"),
            ("kind", json!("review"), "is not one of"),
            ("kind", json!("Implement"), "is not one of"),
            ("runner", json!("../devspace"), "plan runner must be hosted"),
            (
                "runner",
                json!({"devspace": {"cores": 8}}),
                "runner is not a string",
            ),
            ("pool", Value::Null, "pool is not a string"),
            ("pool", json!("../claude"), "plan pool must be a name"),
            ("pool", json!(""), "plan pool must be a name"),
            ("pool", json!("-claude"), "plan pool must be a name"),
            ("pool", json!("_claude"), "plan pool must be a name"),
            ("pool", json!("Claude"), "plan pool must be a name"),
            ("pool", json!("claude opus"), "plan pool must be a name"),
            ("pool", json!("claude.opus"), "plan pool must be a name"),
            ("pool", json!("a/b"), "plan pool must be a name"),
            ("pool", json!("tier-1"), "names a tier"),
            ("pool", json!("a".repeat(33)), "plan pool must be a name"),
            ("brief", json!("  \n"), "brief is empty"),
            ("brief", json!(long), "exceeds"),
            // Fields the caller has no input for are refused, not dropped.
            ("budget", json!(500), "unknown plan field \"budget\""),
            ("base", json!("main"), "unknown plan field \"base\""),
            // The plan names the slice it stacks on, never a branch.
            ("stacks_on", Value::Null, "another positive issue number"),
            ("stacks_on", json!(0), "another positive issue number"),
            ("stacks_on", json!("3664"), "another positive issue number"),
            (
                "stacks_on",
                json!("dispatch/x"),
                "another positive issue number",
            ),
            ("stacks_on", json!(3665), "another positive issue number"),
            ("past_cap", Value::Null, "past_cap is not a string"),
            ("past_cap", json!(" "), "past_cap must be one line"),
            (
                "past_cap",
                json!("a\nopen-pr-cap"),
                "past_cap must be one line",
            ),
            (
                "past_cap",
                json!("a".repeat(201)),
                "past_cap must be one line",
            ),
            (
                "past_cap",
                json!("a run=https://x/9"),
                "past_cap must be one line",
            ),
            (
                "ci_repair",
                Value::Null,
                "ci_repair must be true or omitted",
            ),
            (
                "ci_repair",
                json!(false),
                "ci_repair must be true or omitted",
            ),
            (
                "ci_repair",
                json!("true"),
                "ci_repair must be true or omitted",
            ),
            ("members", Value::Null, "members is not a list"),
            ("members", json!({"pull": 1}), "members is not a list"),
            ("members", json!([]), "must list 1 to 5 items"),
            (
                "members",
                json!((1..=6).map(|n| json!({"pull": n})).collect::<Vec<_>>()),
                "must list 1 to 5 items",
            ),
            ("members", json!([7]), "must be one"),
            ("members", json!([{}]), "must be one"),
            ("members", json!([{"issue": 1, "pull": 2}]), "must be one"),
            ("members", json!([{"pr": 1}]), "is not issue or pull"),
            (
                "members",
                json!([{"pull": null}]),
                "is not a positive number",
            ),
            ("members", json!([{"pull": 0}]), "is not a positive number"),
            (
                "members",
                json!([{"issue": "12"}]),
                "is not a positive number",
            ),
            (
                "members",
                json!([{"pull": 3665}]),
                "twice or as the plan's item",
            ),
            (
                "members",
                json!([{"issue": 12}, {"pull": 12}]),
                "twice or as the plan's item",
            ),
        ] {
            let mut edited = plan();
            edited[key] = value;
            let message = format!("{:#}", JobPlan::from_json(&edited).unwrap_err());
            assert!(message.contains(error), "{key}: {message}");
        }
        let mut past = plan();
        past["past_cap"] = json!(" operator request ");
        let parsed = JobPlan::from_json(&past).unwrap();
        assert_eq!(parsed.past_cap.as_deref(), Some("operator request"));
        past["kind"] = json!("triage");
        let message = JobPlan::from_json(&past).unwrap_err().to_string();
        assert!(message.contains("needs kind implement"), "{message}");
        assert!(!JobPlan::from_json(&plan()).unwrap().ci_repair);
        let mut repair = plan();
        repair["ci_repair"] = json!(true);
        assert!(JobPlan::from_json(&repair).unwrap().ci_repair);
        for (key, value, error) in [
            ("kind", json!("fix"), "ci_repair needs kind implement"),
            ("stacks_on", json!(3664), "does not support target_repo"),
            ("target_repo", json!("a/b"), "does not support target_repo"),
        ] {
            let mut edited = repair.clone();
            edited[key] = value;
            let message = JobPlan::from_json(&edited).unwrap_err().to_string();
            assert!(message.contains(error), "{key}: {message}");
        }
        // A multi-item plan keeps its members' order, and is never started
        // as an ordinary one-item run.
        assert!(JobPlan::from_json(&plan()).unwrap().members.is_empty());
        let mut group = plan();
        group["members"] = json!([{"pull": 3817}, {"issue": 12}, {"pull": 3835}]);
        let parsed = JobPlan::from_json(&group).unwrap();
        assert_eq!(
            parsed.members,
            [Member::Pull(3817), Member::Issue(12), Member::Pull(3835)]
        );
        let message = format!(
            "{:#}",
            parsed.dispatch_request(&target(), None).unwrap_err()
        );
        assert!(message.contains("agent-board#1082"), "{message}");
        for (key, value, error) in [
            ("kind", json!("triage"), "members needs kind implement"),
            ("target_repo", json!("a/b"), "does not support target_repo"),
            ("stacks_on", json!(3664), "does not support target_repo"),
            ("ci_repair", json!(true), "does not support target_repo"),
        ] {
            let mut edited = group.clone();
            edited[key] = value;
            let message = JobPlan::from_json(&edited).unwrap_err().to_string();
            assert!(message.contains(error), "{key}: {message}");
        }
        let mut stacked = plan();
        stacked["stacks_on"] = json!(3664);
        assert_eq!(JobPlan::from_json(&stacked).unwrap().stacks_on, Some(3664));
        for kind in ["research", "fix", SESSION_KIND] {
            stacked["kind"] = json!(kind);
            let message = JobPlan::from_json(&stacked).unwrap_err().to_string();
            assert!(message.contains("needs kind implement"), "{message}");
            let mut unstacked = plan();
            unstacked["kind"] = json!(kind);
            assert_eq!(JobPlan::from_json(&unstacked).unwrap().kind, kind);
        }
        for key in ["schema", "repo", "item", "kind", "runner", "brief"] {
            let mut missing = plan();
            missing.as_object_mut().unwrap().remove(key);
            let error = JobPlan::from_json(&missing).unwrap_err().to_string();
            assert_eq!(error, format!("plan has no {key}"));
        }
        assert!(JobPlan::from_json(&json!([plan()])).is_err());
    }

    #[test]
    fn staged_issue_dispatch_separates_source_and_work_repositories() {
        let mut value = plan();
        let same = JobPlan::from_json(&value).unwrap();
        assert!(
            same.dispatch_request(&target(), None).unwrap()["body"]["inputs"]
                .get("issue_repo")
                .is_none()
        );
        value["target_repo"] = json!("cgwalters-forge/ostree");
        let staged = JobPlan::from_json(&value).unwrap();
        let request = staged.dispatch_request(&target(), None).unwrap();
        assert_eq!(request["body"]["inputs"]["repo"], "cgwalters-forge/ostree");
        assert_eq!(request["body"]["inputs"]["issue_repo"], "ostreedev/ostree");
        assert_eq!(request["body"]["inputs"]["item"], "3665");
        for kind in ["triage", "research", "fix", SESSION_KIND] {
            value["kind"] = json!(kind);
            assert!(JobPlan::from_json(&value).is_err());
        }
        value["kind"] = json!("implement");
        value["stacks_on"] = json!(3664);
        assert!(
            JobPlan::from_json(&value)
                .unwrap_err()
                .to_string()
                .contains("stacking")
        );
    }

    #[test]
    fn effort_is_carried_without_changing_the_pool() {
        for pool in [Some("claude"), None] {
            let mut value = plan();
            if pool.is_none() {
                value.as_object_mut().unwrap().remove("pool");
            }
            let default = JobPlan::from_json(&value).unwrap();
            let request = default.dispatch_request(&target(), None).unwrap();
            assert!(request["body"]["inputs"].get("effort").is_none());
            value["effort"] = json!("heavy");
            let heavy = JobPlan::from_json(&value).unwrap();
            assert_eq!(heavy.effort, Some(Effort::Heavy));
            let mut request = request;
            request["body"]["inputs"]["effort"] = json!("heavy");
            assert_eq!(heavy.dispatch_request(&target(), None).unwrap(), request);
        }
    }

    #[test]
    fn runner_names_are_bounded_names_not_selectors() {
        for runner in [
            "hosted",
            "devspace-rhel10-64",
            "a_b-2",
            "0",
            &"a".repeat(32),
        ] {
            let mut value = plan();
            value["runner"] = json!(runner);
            let parsed = JobPlan::from_comment(&body(&value)).unwrap().unwrap();
            assert_eq!(parsed.runner, runner);
            let request = parsed.dispatch_request(&target(), None).unwrap();
            let sent = request["body"]["inputs"].get("runner");
            assert_eq!(sent, (runner != "hosted").then_some(&json!(runner)));
        }
        for runner in [
            "",
            "Hosted",
            "_vm",
            "-vm",
            "a/b",
            "a.b",
            "a@main",
            "a b",
            "a\n",
            "é",
            &"a".repeat(33),
        ] {
            let mut value = plan();
            value["runner"] = json!(runner);
            assert!(JobPlan::from_comment(&body(&value)).is_err(), "{runner:?}");
        }
        for key in [
            "repository",
            "workflow",
            "ref",
            "config",
            "cores",
            "runner-labels",
        ] {
            let mut value = plan();
            value[key] = json!("external-selector");
            assert!(JobPlan::from_json(&value).is_err(), "{key}");
        }
    }

    #[test]
    fn plan_fence_table() {
        let open = format!("```{PLAN_FENCE}");
        let plan_text = format!("{:#}", plan());
        for (body, expected) in [
            ("No plan here.".to_owned(), Ok(false)),
            (body(&plan()), Ok(true)),
            (format!("{open}  \r\n{plan_text}\n```"), Ok(true)),
            // Quoted, indented or differently labelled fences are not plans.
            (format!("> {open}\n> {plan_text}\n> ```"), Ok(false)),
            (format!("    {open}\n{plan_text}\n```"), Ok(false)),
            (format!("```json\n{plan_text}\n```"), Ok(false)),
            // So is one nested in another fenced block or an HTML comment...
            (format!("````markdown\n{}````", body(&plan())), Ok(false)),
            (format!("~~~\n{}~~~~\n", body(&plan())), Ok(false)),
            (format!("  ```\n{}", body(&plan())), Ok(false)),
            (format!("<!--\n{}-->", body(&plan())), Ok(false)),
            (format!("   <!-- {}  -->", body(&plan())), Ok(false)),
            // ...but one after the outer block or comment is closed is a plan,
            // and a shorter fence, a one-line comment or a `<!--` within a
            // line hides nothing.
            (
                format!("Never write `<!--`.\n\n{}", body(&plan())),
                Ok(true),
            ),
            (format!("Example: <!--\n{}", body(&plan())), Ok(true)),
            (format!("    <!--\n{}", body(&plan())), Ok(true)),
            (
                format!("````markdown\n```\n````\n{}", body(&plan())),
                Ok(true),
            ),
            (format!("<!-- marker -->\n{}", body(&plan())), Ok(true)),
            (format!("<!--\n-->\n{}", body(&plan())), Ok(true)),
            (format!("```x```\n{}", body(&plan())), Ok(true)),
            (format!("````\n{}", body(&plan())), Ok(false)),
            (
                format!("````markdown\n{}````\n{}", body(&plan()), body(&plan())),
                Ok(true),
            ),
            (format!("{open}\n{plan_text}\n"), Err("not closed")),
            (
                format!("{}\n{}", body(&plan()), body(&plan())),
                Err("more than one plan"),
            ),
            (format!("{open}\n{{\"schema\":\n```"), Err("not valid JSON")),
            (format!("{open}\n```"), Err("not valid JSON")),
        ] {
            match (JobPlan::from_comment(&body), expected) {
                (Ok(found), Ok(expected)) => assert_eq!(found.is_some(), expected, "{body}"),
                (Err(error), Err(expected)) => {
                    assert!(format!("{error:#}").contains(expected), "{body}: {error:#}")
                }
                (result, _) => panic!("{body}: {result:?}"),
            }
        }
    }

    #[test]
    fn string_controls_table() {
        // Fenced JSON, then the value it reads as, or an error.
        for (json, expected) in [
            ("{\"a\":\"x\ny\"}", Ok(json!({"a": "x\ny"}))),
            // A fence's lines lose a CRLF's carriage return, not a lone one.
            ("{\"a\":\"x\r\n\ty\r\"}", Ok(json!({"a": "x\n\ty\r"}))),
            ("{\"a\":\"x\u{1}y\"}", Ok(json!({"a": "x\u{1}y"}))),
            ("{\"a\":\"\\\"\n\\\\\n\"}", Ok(json!({"a": "\"\n\\\n"}))),
            ("{\"a\":\"é\n\"}", Ok(json!({"a": "é\n"}))),
            ("{\n\t\"a\": \"\\n\"\n}", Ok(json!({"a": "\n"}))),
            // Strict JSON's errors stay: a control character outside a
            // string, or one a backslash escapes.
            ("{\"a\":\"x\\\ny\"}", Err("not valid JSON")),
            ("{\"a\":\u{1}\"x\"}", Err("not valid JSON")),
            ("{\"a\":\"x\n", Err("not valid JSON")),
        ] {
            let body = format!("```{PLAN_FENCE}\n{json}\n```");
            match (fenced_json(&body, PLAN_FENCE), expected) {
                (Ok(found), Ok(expected)) => assert_eq!(found, Some(expected), "{json:?}"),
                (Err(error), Err(expected)) => {
                    assert!(
                        format!("{error:#}").contains(expected),
                        "{json:?}: {error:#}"
                    )
                }
                (result, _) => panic!("{json:?}: {result:?}"),
            }
        }
        assert!(matches!(
            escape_string_controls("{\"a\":\"b\"}"),
            Cow::Borrowed(_)
        ));
        // A plan whose brief breaks its lines literally reads as meant.
        let mut value = plan();
        value["brief"] = json!("First line.\nSecond line.");
        let literal = body(&value).replace("\\n", "\n");
        let job = JobPlan::from_comment(&literal).unwrap().unwrap();
        assert_eq!(job.brief, "First line.\nSecond line.");
        // So does a triage verdict, whose answer is agent output too.
        let triage = format!(
            "```{TRIAGE_FENCE}\n{{\"verdict\":\"needs-operator\",\"operator\":\"one\ntwo\"}}\n```"
        );
        assert_eq!(triage_verdict(&triage).as_deref(), Some("needs-operator"));
        assert_eq!(triage_operator(&triage).as_deref(), Some("one\ntwo"));
    }

    #[test]
    fn newest_plan_from_writers_table() {
        const OPERATOR: &str = "cgwalters";
        const PLANNER: &str = "cgwalters-bot";
        let mut replaced = plan();
        replaced["kind"] = json!("research");
        let mut invalid = plan();
        invalid["runner"] = json!("../devspace");
        let mut members = plan();
        members["members"] = json!([{"pull": 9}]);
        let planned = || comment(1, PLANNER, None, "2026-10-13T10:00:00Z", body(&plan()));
        // Comments in issue order, then the comment number and kind expected, or an error.
        for (comments, expected) in [
            (vec![planned()], Ok((1, "implement"))),
            (
                vec![
                    comment(1, "someone", None, "2026-10-13T10:00:00Z", body(&plan())),
                    comment(2, PLANNER, None, "2026-10-13T09:00:00Z", "No plan.".into()),
                ],
                Err("no plan on this issue"),
            ),
            // The operator replaces a plan by replying with another.
            (
                vec![
                    planned(),
                    comment(2, OPERATOR, None, "2026-10-13T11:00:00Z", body(&replaced)),
                ],
                Ok((2, "research")),
            ),
            // Logins compare as GitHub does, without case.
            (
                vec![
                    planned(),
                    comment(
                        2,
                        "CGWalters",
                        None,
                        "2026-10-13T11:00:00Z",
                        body(&replaced),
                    ),
                ],
                Ok((2, "research")),
            ),
            // Or by editing an older one, which makes it the newest.
            (
                vec![
                    comment(
                        1,
                        PLANNER,
                        Some(OPERATOR),
                        "2026-10-13T12:00:00Z",
                        body(&replaced),
                    ),
                    comment(2, PLANNER, None, "2026-10-13T11:00:00Z", body(&plan())),
                ],
                Ok((1, "research")),
            ),
            // Anyone else's plan, however new, is ignored.
            (
                vec![
                    planned(),
                    comment(2, "visitor", None, "2026-10-13T11:00:00Z", body(&replaced)),
                    comment(3, "visitor", None, "2026-10-13T12:00:00Z", body(&invalid)),
                ],
                Ok((1, "implement")),
            ),
            // Equal times: the later comment wins.
            (
                vec![
                    planned(),
                    comment(2, OPERATOR, None, "2026-10-13T10:00:00Z", body(&replaced)),
                ],
                Ok((2, "research")),
            ),
            // A writer's newest plan that is invalid, or edited by someone
            // else, stops dispatch rather than reviving the plan it replaced.
            (
                vec![
                    planned(),
                    comment(2, OPERATOR, None, "2026-10-13T11:00:00Z", body(&invalid)),
                ],
                Err("issuecomment-2: plan runner must be hosted"),
            ),
            (
                vec![
                    planned(),
                    comment(
                        2,
                        PLANNER,
                        Some("collaborator"),
                        "2026-10-13T11:00:00Z",
                        body(&replaced),
                    ),
                ],
                Err("last edited by collaborator"),
            ),
            // An edit whose editor GitHub cannot name is not a writer's.
            (
                vec![
                    planned(),
                    Comment {
                        edited: true,
                        ..comment(2, PLANNER, None, "2026-10-13T11:00:00Z", body(&replaced))
                    },
                ],
                Err("last edited by an unidentified account"),
            ),
            // Nor can an outsider's edit removing the newest plan's fence
            // revive the plan it replaced.
            (
                vec![
                    planned(),
                    comment(
                        2,
                        PLANNER,
                        Some("collaborator"),
                        "2026-10-13T11:00:00Z",
                        body(&replaced).replace(PLAN_FENCE, "json"),
                    ),
                ],
                Err("issuecomment-2 was last edited by collaborator"),
            ),
            // An outsider's edit of a writer's older comment is overtaken by
            // a newer plan.
            (
                vec![
                    comment(
                        1,
                        PLANNER,
                        Some("collaborator"),
                        "2026-10-13T09:00:00Z",
                        "No plan.".into(),
                    ),
                    comment(2, OPERATOR, None, "2026-10-13T11:00:00Z", body(&plan())),
                ],
                Ok((2, "implement")),
            ),
            (
                vec![Comment {
                    author: None,
                    ..planned()
                }],
                Err("no plan on this issue"),
            ),
        ] {
            let result = newest_plan(&comments, &[OPERATOR, PLANNER]);
            match (result, expected) {
                (Ok((plan, from)), Ok((n, kind))) => {
                    assert!(from.url.ends_with(&format!("-{n}")), "{}", from.url);
                    assert_eq!(plan.kind, kind);
                }
                (Err(error), Err(expected)) => {
                    let error = format!("{error:#}");
                    assert!(error.contains(expected), "{error}");
                }
                (result, expected) => panic!("{:?} != {expected:?}", result.map(|r| r.0)),
            }
        }
        // A newer plan with members replaces the older one but is refused,
        // so dispatch, batching and promotion never read it as one item;
        // only the pass's own reader admits it, to hold it.
        let grouped = [
            planned(),
            comment(2, OPERATOR, None, "2026-10-13T11:00:00Z", body(&members)),
        ];
        for error in [
            newest_plan(&grouped, &[OPERATOR, PLANNER]).map(|_| ()),
            newest_implement_plan(&grouped, &[OPERATOR, PLANNER]).map(|_| ()),
        ] {
            let error = format!("{:#}", error.unwrap_err());
            assert!(error.contains("plan names members"), "{error}");
        }
        let (admitted, _) = newest_plan_with_members(&grouped, &[OPERATOR, PLANNER]).unwrap();
        assert_eq!(admitted.members, [Member::Pull(9)]);
        // Only the operator: the planner's plan no longer counts.
        assert!(newest_plan(&[planned()], &[OPERATOR]).is_err());
        assert!(newest_plan(&[planned()], &["bad login"]).is_err());
    }

    #[test]
    fn dispatch_request_carries_only_the_plan() {
        let plan = JobPlan::from_json(&plan()).unwrap();
        assert_eq!(
            plan.dispatch_request(&target(), None).unwrap(),
            json!({
                "method": "POST",
                "url": "https://api.github.com/repos/cgwalters-forge/tracker/actions/workflows/dispatch.yml/dispatches",
                "body": {"ref": "main", "inputs": {
                    "task": format!("Follow up on the review of ostreedev/ostree#3665.\n\n{}", crate::dispatch::MIDSTREAM_TEXT),
                    "repo": "ostreedev/ostree",
                    "item": "3665",
                    "kind": "implement",
                    "pool": "claude",
                }},
            })
        );
        let tracker = "cgwalters-forge/tracker";
        for (caller, workflow, git_ref) in [
            ("cgwalters-forge/tracker?x=1", "dispatch.yml", "main"),
            ("cgwalters-forge", "dispatch.yml", "main"),
            (tracker, "dispatch.yml", ""),
            (tracker, "dispatch.yml", "--force"),
            (tracker, "dispatch.yml", "a..b"),
            (tracker, "dispatch.yml", "main branch"),
            (tracker, "", "main"),
            (tracker, "../dispatch.yml", "main"),
            (tracker, "dispatch.yml?x=1", "main"),
            (tracker, "dispatch.sh", "main"),
        ] {
            let target = Target {
                caller: caller.into(),
                workflow: workflow.into(),
                git_ref: git_ref.into(),
            };
            assert!(
                plan.dispatch_request(&target, None).is_err(),
                "{caller} {workflow} {git_ref}"
            );
        }
        // Only a stacked plan sends a base, always one, and only a dispatch/ branch.
        let stacked = JobPlan {
            stacks_on: Some(3664),
            ..plan.clone()
        };
        let request = stacked
            .dispatch_request(&target(), Some("dispatch/3664"))
            .unwrap();
        assert_eq!(request["body"]["inputs"]["base"], "dispatch/3664");
        for (plan, base) in [
            (&plan, Some("dispatch/3664")),
            (&stacked, None),
            (&stacked, Some("main")),
        ] {
            assert!(plan.dispatch_request(&target(), base).is_err(), "{base:?}");
        }
    }

    fn target() -> Target {
        Target {
            caller: "cgwalters-forge/tracker".into(),
            workflow: "dispatch.yml".into(),
            git_ref: "main".into(),
        }
    }

    /// An issue's comments on GitHub, as far as dispatch reads and writes
    /// them, and the caller's workflow.
    struct Forge {
        /// GraphQL comment nodes, in creation order.
        comments: RefCell<Vec<Value>>,
        viewer: &'static str,
        /// The dispatch API's answers in turn; each request is recorded.
        answers: RefCell<Vec<(u16, Value)>>,
        dispatches: RefCell<Vec<Value>>,
        /// What goes wrong: "race" (another pass posts its record just before
        /// ours), "plan edited" (by a writer, as ours is posted), "record
        /// fails", "read-back fails" or "final edit fails".
        twist: &'static str,
        reads: std::cell::Cell<usize>,
        /// The comments of the primary's epic siblings, by issue number,
        /// for a batch ("extra race": another pass records #541 first;
        /// "extra unreadable": reading #541 back after its batch record fails).
        others: RefCell<std::collections::BTreeMap<u64, Vec<Value>>>,
        /// The answer to the batch's epic read; null when none is expected,
        /// "fail" when it fails.
        family: Value,
        closed: RefCell<Vec<u64>>,
        /// Issues an open pull request closes.
        pulled: RefCell<Vec<u64>>,
        /// For the overlap check, `{"text", "pulls", "runs"}`: the issue's text,
        /// the open pull requests and the titles of runs in flight; null when
        /// none is expected.
        overlap: Value,
        /// Items the collaborator check read, OWNER/REPO#N.
        checked: RefCell<Vec<String>>,
        /// For a stacked plan, the lower issue's state and the open and
        /// merged pull requests ([`crate::stack::resolve`]); null when none
        /// is expected.
        stack: Value,
        /// The issue's own text for [`body_brief`], as a comment node;
        /// null when none is expected.
        body: Value,
    }

    const ISSUE: &str = "https://github.com/cgwalters-forge/tracker/issues/540";
    const OPERATOR: &str = "cgwalters";
    const PLANNER: &str = "cgwalters-bot";

    fn node(id: u64, author: &str, at: &str, body: &str) -> Value {
        json!({"url": format!("{ISSUE}#issuecomment-{id}"), "body": body, "createdAt": at,
            "lastEditedAt": null, "author": {"login": author}, "editor": null})
    }

    fn record(plan: &str) -> String {
        format!("<!-- {DISPATCH_MARKER}: {plan} -->\nDispatched.")
    }

    impl Forge {
        fn new(comments: Vec<Value>, answers: Vec<(u16, Value)>) -> Self {
            Self {
                comments: RefCell::new(comments),
                viewer: PLANNER,
                answers: RefCell::new(answers),
                dispatches: RefCell::new(vec![]),
                twist: "",
                reads: Default::default(),
                others: Default::default(),
                family: Value::Null,
                closed: Default::default(),
                pulled: Default::default(),
                overlap: Value::Null,
                checked: Default::default(),
                stack: Value::Null,
                body: Value::Null,
            }
        }

        fn post(&self, author: &str, body: &str) -> u64 {
            let mut comments = self.comments.borrow_mut();
            let id = 100 + comments.len() as u64;
            comments.push(node(id, author, "2026-10-14T09:00:00Z", body));
            id
        }

        fn bodies(&self) -> Vec<String> {
            let comments = self.comments.borrow();
            comments
                .iter()
                .map(|c| c["body"].as_str().unwrap().to_owned())
                .collect()
        }
    }

    impl Transport for Forge {
        fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
            if query.contains("viewer") {
                return Ok(json!({"viewer": {"login": self.viewer}}));
            }
            if query.contains("issueOrPullRequest") {
                // Locked and written only by the operator, unless "unlocked".
                let repo = format!(
                    "{}/{}",
                    variables["owner"].as_str().unwrap(),
                    variables["name"].as_str().unwrap()
                );
                self.checked
                    .borrow_mut()
                    .push(format!("{repo}#{}", variables["number"]));
                return Ok(
                    json!({"repository": {"issueOrPullRequest": {"__typename": "Issue",
                    "locked": self.twist != "unlocked", "author": {"__typename": "User", "login": OPERATOR},
                    "userContentEdits": {"nodes": [], "pageInfo": {"hasNextPage": false}},
                    "comments": {"nodes": [], "pageInfo": {"hasNextPage": false}}}}}),
                );
            }
            if query.contains("subIssues") {
                assert!(!self.family.is_null(), "unexpected epic read");
                ensure!(self.family != "fail", "epic unreadable");
                return Ok(self.family.clone());
            }
            if query.contains("headRefName") {
                assert!(!self.stack.is_null(), "unexpected stack read");
                assert_eq!(
                    (&variables["name"], &variables["number"]),
                    (&json!("ostree"), &json!(3664))
                );
                return Ok(self.stack.clone());
            }
            if query.contains("pullRequests(") {
                assert!(!self.overlap.is_null(), "unexpected overlap read");
                // The plan's repository, not the issue's.
                assert_eq!(
                    (&variables["owner"], &variables["name"]),
                    (&json!("ostreedev"), &json!("ostree"))
                );
                return Ok(
                    json!({"repository": {"pullRequests": {"nodes": self.overlap["pulls"]}}}),
                );
            }
            let number = variables["number"].as_u64().unwrap();
            if query == crate::pass::BODY_QUERY {
                assert!(!self.body.is_null(), "unexpected body read");
                let issue = Some(&self.body).filter(|b| *b != "none");
                return Ok(json!({"repository": {"issue": issue}}));
            }
            if query.contains("{ title body }") {
                // The task text is the issue's own.
                assert_eq!((&variables["name"], number), (&json!("tracker"), 540));
                return Ok(
                    json!({"repository": {"issue": {"title": "", "body": self.overlap["text"]}}}),
                );
            }
            if query.contains("includeClosedPrs: false") {
                let state = if self.pulled.borrow().contains(&number) {
                    "OPEN"
                } else {
                    "MERGED"
                };
                return Ok(
                    json!({"repository": {"issue": {"closedByPullRequestsReferences": {"nodes": [{"state": state}]}}}}),
                );
            }
            if query.contains("{ state }") {
                let closed = self.closed.borrow().contains(&number);
                let state = if closed { "CLOSED" } else { "OPEN" };
                return Ok(json!({"repository": {"issue": {"state": state}}}));
            }
            assert_eq!(query, COMMENTS_QUERY);
            if number != 540 {
                let starting = |c: &Value| {
                    c["body"].as_str().unwrap().ends_with(
                        "Dispatching the plan in https://github.com/cgwalters-forge/tracker/issues/541#issuecomment-541000 with cgwalters-forge/tracker#540.",
                    )
                };
                ensure!(
                    !(self.twist == "extra unreadable"
                        && number == 541
                        && self.others.borrow()[&541].iter().any(starting)),
                    "GitHub transport failed"
                );
                return Ok(json!({"repository": {"issue": {"comments": {
                    "nodes": self.others.borrow()[&number],
                    "pageInfo": {"hasNextPage": false, "endCursor": null}}}}}));
            }
            self.reads.set(self.reads.get() + 1);
            ensure!(
                !(self.twist == "read-back fails" && self.reads.get() == 2),
                "GitHub transport failed"
            );
            Ok(json!({"repository": {"issue": {"comments": {
                "nodes": *self.comments.borrow(),
                "pageInfo": {"hasNextPage": false, "endCursor": null}}}}}))
        }
    }

    impl Rest for Forge {
        fn get(&self, url: &str, _: Option<(&str, &str)>) -> Result<crate::poll::RestResponse> {
            if self.overlap["routing"] == true {
                ensure!(
                    url.contains("/actions/workflows/"),
                    "unexpected routing GET"
                );
                let selected = url.contains("/agent.yml/");
                let final_check = self.comments.borrow().len() > 1
                    && self.dispatches.borrow().len()
                        >= self.overlap["afterPosts"].as_u64().unwrap_or(0) as usize;
                let failure = if final_check {
                    self.overlap["failure"].as_str().unwrap_or_default()
                } else {
                    ""
                };
                if failure == "unavailable" {
                    bail!("inventory transport unavailable");
                }
                let active = failure == "legacy" && !selected
                    || failure == "selected" && selected
                    || failure == "mixed";
                // Both workflows can have unrelated active work without blocking.
                let mut runs = vec![json!({"status": "in_progress",
                    "display_title": "research unrelated/repo#1 (openai, 4c)"})];
                if active {
                    runs.push(json!({"status": "in_progress",
                        "display_title": "implement bootc-dev/bootc#2531 (openai, 4c)",
                        "html_url": "https://github.com/bootc-dev/bootc/actions/runs/99"}));
                }
                let body = if failure == "malformed" {
                    json!({"total_count": 0})
                } else {
                    json!({"total_count": runs.len(), "workflow_runs": runs})
                };
                return Ok(crate::poll::RestResponse {
                    status: 200,
                    etag: None,
                    last_modified: None,
                    link: None,
                    body,
                });
            }
            if url.contains("/collaborators/") {
                return Ok(crate::poll::RestResponse {
                    status: 200,
                    etag: None,
                    last_modified: None,
                    link: None,
                    body: json!({"permission": "admin"}),
                });
            }
            assert!(!self.overlap.is_null(), "unexpected GET {url}");
            let runs: Vec<Value> = (self.overlap["runs"].as_array().unwrap().iter())
                .filter(|_| url.contains("status=in_progress"))
                .map(|t| json!({"display_title": t}))
                .collect();
            Ok(crate::poll::RestResponse {
                status: 200,
                etag: None,
                last_modified: None,
                link: None,
                body: json!({"workflow_runs": runs}),
            })
        }

        fn send(&self, method: &str, url: &str, body: &Value) -> Result<(u16, Value)> {
            let comments =
                "https://api.github.com/repos/cgwalters-forge/tracker/issues/540/comments";
            let edits = "https://api.github.com/repos/cgwalters-forge/tracker/issues/comments/";
            let text = body["body"].as_str().unwrap_or_default();
            if (method, url) == ("POST", comments) {
                if self.twist == "record fails" {
                    return Ok((403, json!({"message": "denied"})));
                }
                if self.twist == "plan edited" {
                    let mut comments = self.comments.borrow_mut();
                    comments[0]["lastEditedAt"] = json!("2026-10-14T08:59:00Z");
                    comments[0]["editor"] = json!({"login": OPERATOR});
                }
                if self.twist == "race" {
                    self.post(self.viewer, &record("7@2026-10-13T10:00:00Z"));
                }
                let id = self.post(self.viewer, text);
                return Ok((
                    201,
                    json!({"id": id, "html_url": format!("{ISSUE}#issuecomment-{id}"),
                        "created_at": "2026-10-14T09:00:00Z"}),
                ));
            }
            let other = url
                .strip_prefix("https://api.github.com/repos/cgwalters-forge/tracker/issues/")
                .and_then(|u| u.strip_suffix("/comments")?.parse::<u64>().ok());
            if let (Some(n), "POST") = (other, method) {
                let mut others = self.others.borrow_mut();
                let comments = others.get_mut(&n).unwrap();
                let mut post = |author: &str, body: &str| {
                    let id = 1000 * n + comments.len() as u64;
                    let url = format!(
                        "https://github.com/cgwalters-forge/tracker/issues/{n}#issuecomment-{id}"
                    );
                    comments.push(
                        json!({"url": url, "body": body, "createdAt": "2026-10-14T09:00:00Z",
                        "lastEditedAt": null, "author": {"login": author}, "editor": null}),
                    );
                    (id, url)
                };
                if self.twist == "extra race" && n == 541 {
                    post(
                        OPERATOR,
                        &record(&format!("{}@2026-10-13T10:00:00Z", 1000 * n)),
                    );
                }
                let (id, url) = post(self.viewer, text);
                return Ok((201, json!({"id": id, "html_url": url})));
            }
            if let (Some(id), "DELETE") = (url.strip_prefix(edits), method) {
                // A blank tombstone, so that later comments' ids stay unique.
                let suffix = format!("#issuecomment-{id}");
                let mut comments = self.comments.borrow_mut();
                let node = comments
                    .iter_mut()
                    .find(|c| c["url"].as_str().unwrap().ends_with(&suffix))
                    .unwrap();
                (node["body"], node["author"]) = (json!(""), Value::Null);
                return Ok((204, Value::Null));
            }
            if let (Some(id), "PATCH") = (url.strip_prefix(edits), method) {
                if self.twist == "cleanup fails" && text.contains("A later dispatch may take it") {
                    return Ok((500, json!({"message": "cleanup unavailable"})));
                }
                if let Some(node) = self
                    .others
                    .borrow_mut()
                    .values_mut()
                    .flatten()
                    .find(|c| c["url"].as_str().unwrap().ends_with(&format!("-{id}")))
                {
                    node["body"] = text.into();
                    node["lastEditedAt"] = json!("2026-10-14T09:00:01Z");
                    node["editor"] = json!({"login": self.viewer});
                    return Ok((200, json!({})));
                }
                if self.twist == "final edit fails" && text.contains("\nDispatched the plan") {
                    return Ok((500, json!({"message": "down"})));
                }
                let mut comments = self.comments.borrow_mut();
                let node = comments
                    .iter_mut()
                    .find(|c| c["url"].as_str().unwrap().ends_with(&format!("-{id}")))
                    .unwrap();
                node["body"] = text.into();
                node["lastEditedAt"] = json!("2026-10-14T09:00:01Z");
                node["editor"] = json!({"login": self.viewer});
                return Ok((200, json!({})));
            }
            let expected = if self.overlap["routing"] == true {
                "https://api.github.com/repos/bootc-dev/cgwalters-devspace-sandbox/actions/workflows/agent.yml/dispatches"
            } else {
                "https://api.github.com/repos/cgwalters-forge/tracker/actions/workflows/dispatch.yml/dispatches"
            };
            assert_eq!((method, url), ("POST", expected));
            if self.twist == "refused" {
                return Err(Refused("lease admission: no slot".into()).into());
            }
            self.dispatches.borrow_mut().push(body.clone());
            if self.twist == "lost answer" {
                bail!("dispatch answer lost");
            }
            Ok(self.answers.borrow_mut().remove(0))
        }
    }

    #[test]
    fn planless_dispatch_posts_its_plan_and_starts_the_issue_once() {
        let issue = crate::github::parse_github_issue(ISSUE, None, "github.com").unwrap();
        let writers = [OPERATOR, PLANNER];
        let start = |forge: &Forge, kind: &str, pool: &str, brief: &str| {
            let job = (&issue, kind, pool, brief);
            dispatch_planless(forge, forge, job, &writers, &target(), (None, None))
        };
        let forge = Forge::new(vec![], vec![(200, json!({"workflow_run_id": 99}))]);
        let done = start(&forge, "implement", "claude", "Fix the thing.").unwrap();
        let run = "https://github.com/cgwalters-forge/tracker/actions/runs/99";
        assert_eq!(done.run.as_deref(), Some(run));
        let sent = forge.dispatches.borrow()[0].clone();
        assert_eq!(sent["ref"], "main");
        let inputs = &sent["inputs"];
        assert_eq!(
            (
                &inputs["repo"],
                &inputs["item"],
                &inputs["kind"],
                &inputs["pool"]
            ),
            (
                &json!("cgwalters-forge/tracker"),
                &json!("540"),
                &json!("implement"),
                &json!("claude")
            )
        );
        assert!(
            inputs["task"]
                .as_str()
                .unwrap()
                .starts_with("Fix the thing.")
        );
        assert!(inputs.get("runner").is_none(), "{inputs}");
        // The posted plan, then its record, which names it and the run.
        let bodies = forge.bodies();
        assert_eq!(bodies.len(), 2, "{bodies:#?}");
        assert!(bodies[0].starts_with(PLANLESS_INTRO), "{}", bodies[0]);
        let comments = issue_comments(&forge, &issue).unwrap();
        let (posted, from) = newest_plan(&comments, &writers).unwrap();
        let from = plan_id(from).unwrap();
        assert_eq!(
            (posted.runner.as_str(), posted.brief.as_str()),
            ("hosted", "Fix the thing.")
        );
        assert!(bodies[1].starts_with(&marker_line(&from)), "{}", bodies[1]);
        assert!(bodies[1].contains(run), "{}", bodies[1]);
        // A run is recorded: never started again, by either path.
        let again = start(&forge, "implement", "claude", "Fix the thing.").unwrap_err();
        assert!(
            format!("{again:#}").contains("a run is recorded for this issue already"),
            "{again:#}"
        );
        let planned = dispatch(&forge, &forge, &issue, &writers, &target(), 0, None, None);
        assert!(
            planned
                .unwrap_err()
                .to_string()
                .contains("dispatch record already")
        );
        assert_eq!(
            (forge.dispatches.borrow().len(), forge.bodies().len()),
            (1, 2)
        );

        // Outside a plan's bounds, or past a writer's plan: nothing is posted.
        let fenced = format!("```{PLAN_FENCE}\n{}\n```", plan());
        let long = "x".repeat(PLAN_BRIEF_LIMIT + 1);
        for (kind, pool, brief, comments, refused) in [
            ("fix", "claude", "Fix it.", vec![], "kind is one of"),
            ("research", "claude", "Fix it.", vec![], "kind is one of"),
            ("implement", "tier-fast", "Fix it.", vec![], "names a tier"),
            (
                "implement",
                "Claude",
                "Fix it.",
                vec![],
                "plan pool must be",
            ),
            ("implement", "", "Fix it.", vec![], "plan pool must be"),
            ("implement", "claude", " ", vec![], "brief is empty"),
            ("implement", "claude", &long, vec![], "brief exceeds"),
            (
                "implement",
                "claude",
                "Fix it.",
                vec![node(7, PLANNER, "2026-10-13T10:00:00Z", &fenced)],
                "holds a plan; dispatch it without --kind",
            ),
            (
                "implement",
                "claude",
                "Fix it.",
                vec![node(
                    7,
                    OPERATOR,
                    "2026-10-13T10:00:00Z",
                    &record("1@2026-10-13T09:00:00Z"),
                )],
                "a run is recorded for this issue already",
            ),
        ] {
            let forge = Forge::new(comments, vec![]);
            let before = forge.bodies();
            let error = start(&forge, kind, pool, brief).unwrap_err();
            assert!(
                format!("{error:#}").contains(refused),
                "{kind}/{pool}: {error:#}"
            );
            assert_eq!(forge.bodies(), before);
            assert!(forge.dispatches.borrow().is_empty());
        }
        // A visitor's copied record blocks nothing.
        let visitor = node(
            7,
            "visitor",
            "2026-10-13T10:00:00Z",
            &record("1@2026-10-13T09:00:00Z"),
        );
        assert!(planless_check(&[super::comment(&visitor).unwrap()], &writers).is_ok());

        // Lease admission refuses before sending: the record is released
        // and the plan removed, so a retry with --kind takes a lease again.
        let mut forge = Forge::new(vec![], vec![(200, json!({"workflow_run_id": 99}))]);
        forge.twist = "refused";
        let error = start(&forge, "implement", "claude", "Fix it.").unwrap_err();
        assert!(error.is::<Refused>(), "{error:#}");
        let bodies = forge.bodies();
        assert!(
            !bodies.iter().any(|b| b.contains(PLAN_FENCE)),
            "{bodies:#?}"
        );
        assert!(
            !bodies.iter().any(|b| b.contains(DISPATCH_MARKER)),
            "{bodies:#?}"
        );
        assert!(forge.dispatches.borrow().is_empty());
        forge.twist = "";
        let done = start(&forge, "implement", "claude", "Fix it.").unwrap();
        assert_eq!(done.run.as_deref(), Some(run));
        assert_eq!(forge.dispatches.borrow().len(), 1);
    }

    #[test]
    fn planless_body_brief_is_only_a_writers_own_text() {
        let issue = crate::github::parse_github_issue(ISSUE, None, "github.com").unwrap();
        let writers = [OPERATOR, PLANNER];
        let text = |author: &str, editor: Option<&str>| {
            let mut node = node(1, author, "2026-10-13T10:00:00Z", "Do the thing.");
            node["url"] = ISSUE.into();
            if let Some(editor) = editor {
                node["lastEditedAt"] = json!("2026-10-13T11:00:00Z");
                node["editor"] = json!({"login": editor});
            }
            node
        };
        for (body, expected) in [
            (text(PLANNER, None), Some("Do the thing.")),
            (text(PLANNER, Some(OPERATOR)), Some("Do the thing.")),
            (text("visitor", None), None),
            (text(OPERATOR, Some("visitor")), None),
            // A pull request's number reads as no issue.
            (json!("none"), None),
        ] {
            let mut forge = Forge::new(vec![], vec![]);
            forge.body = body.clone();
            let read = body_brief(&forge, &issue, &writers);
            match expected {
                Some(text) => assert_eq!(read.unwrap(), text),
                None => assert!(read.is_err(), "{body}"),
            }
        }
    }

    #[test]
    fn routed_final_admission_releases_only_definitely_unsent_claims() {
        let routing: crate::dispatch::Routing = serde_json::from_value(json!({
            "namespace": "bootc-dev", "repositories": ["bootc-dev/bootc"],
            "target": {"caller": "bootc-dev/cgwalters-devspace-sandbox", "workflow": "agent.yml", "gitRef": "main"},
            "runnerConfig": "rhel10"
        })).unwrap();
        let mut block = plan();
        block["repo"] = "bootc-dev/bootc".into();
        let fenced = format!("```{PLAN_FENCE}\n{block}\n```");
        let issue = crate::github::parse_github_issue(ISSUE, None, "github.com").unwrap();
        // Failure, transport twist, earlier POST, useful blocker, claim released.
        for (failure, twist, earlier_post, blocker, released) in [
            ("unavailable", "", false, "route unavailable", true),
            ("malformed", "", false, "missing workflow_runs", true),
            (
                "legacy",
                "",
                false,
                "cgwalters-forge/tracker/dispatch.yml",
                true,
            ),
            (
                "selected",
                "",
                false,
                "bootc-dev/cgwalters-devspace-sandbox/agent.yml",
                true,
            ),
            ("mixed", "", false, "active run", true),
            (
                "unavailable",
                "cleanup fails",
                false,
                "its record was not updated",
                false,
            ),
            // A 422 compatibility send still owns its claim if the next check fails.
            ("unavailable", "", true, "route unavailable", false),
            ("malformed", "", true, "missing workflow_runs", false),
            ("selected", "", true, "active run", false),
            ("", "lost answer", false, "dispatch answer lost", false),
            ("", "", false, "GitHub HTTP status 500", false),
        ] {
            let answers = if earlier_post {
                vec![(422, json!({}))]
            } else if failure.is_empty() {
                vec![(500, json!({"message": "unavailable"}))]
            } else {
                vec![]
            };
            let mut forge = Forge::new(
                vec![node(7, PLANNER, "2026-10-13T10:00:00Z", &fenced)],
                answers,
            );
            forge.twist = twist;
            forge.overlap = json!({"routing": true, "failure": failure,
                "afterPosts": usize::from(earlier_post)});
            let dispatch = |forge: &Forge| {
                dispatch_with(
                    forge,
                    forge,
                    &issue,
                    &[OPERATOR, PLANNER],
                    &target(),
                    (
                        0,
                        None,
                        None,
                        Scheduled {
                            routing: Some(&routing),
                            ..Default::default()
                        },
                    ),
                )
            };
            let error = dispatch(&forge).unwrap_err();
            let diagnostic = format!("{error:#}");
            assert!(
                diagnostic.contains(blocker),
                "{failure}/{twist}: {diagnostic}"
            );
            let posted = usize::from(earlier_post || failure.is_empty());
            assert_eq!(forge.dispatches.borrow().len(), posted, "{diagnostic}");
            let body = forge.bodies().pop().unwrap();
            assert_eq!(!body.contains(DISPATCH_MARKER), released, "{body}");
            if released {
                assert!(error.is::<Refused>(), "{diagnostic}");
                assert!(body.contains("A later dispatch may take it"), "{body}");
                assert!(body.contains(blocker), "{body}");
            } else if twist != "cleanup fails" {
                assert!(!error.is::<Refused>(), "{diagnostic}");
                assert!(body.contains("It is not tried again"), "{body}");
            }
            // Recover inventory/transport without changing the original plan.
            forge.overlap = json!({"routing": true});
            forge.twist = "";
            *forge.answers.borrow_mut() = vec![(200, json!({"workflow_run_id": 100}))];
            let retry = dispatch(&forge);
            if released {
                let run =
                    "https://github.com/bootc-dev/cgwalters-devspace-sandbox/actions/runs/100";
                assert_eq!(retry.unwrap().run.as_deref(), Some(run));
                assert!(forge.bodies().last().unwrap().contains(run));
                assert_eq!(forge.dispatches.borrow().len(), 1);
                assert!(
                    dispatch(&forge)
                        .unwrap_err()
                        .to_string()
                        .contains("dispatch record already")
                );
                assert_eq!(forge.dispatches.borrow().len(), 1);
            } else {
                assert!(
                    retry
                        .unwrap_err()
                        .to_string()
                        .contains("dispatch record already")
                );
                assert_eq!(forge.dispatches.borrow().len(), posted);
            }
        }
    }

    #[test]
    fn routed_plan_uses_target_not_tracking_issue_and_is_not_retried() {
        let routing: crate::dispatch::Routing = serde_json::from_value(json!({
            "namespace": "bootc-dev", "repositories": ["bootc-dev/bootc"],
            "target": {"caller": "bootc-dev/cgwalters-devspace-sandbox", "workflow": "agent.yml", "gitRef": "main"},
            "runnerConfig": "rhel10"
        })).unwrap();
        let mut block = plan();
        block["repo"] = "bootc-dev/bootc".into();
        block["pool"] = "openai".into();
        let issue = crate::github::parse_github_issue(ISSUE, None, "github.com").unwrap();
        for (answer, expected) in [
            (
                (200, json!({"workflow_run_id": 99})),
                "https://github.com/bootc-dev/cgwalters-devspace-sandbox/actions/runs/99",
            ),
            ((404, json!({"message": "Not Found"})), "not dispatched"),
            ((500, json!({"message": "unavailable"})), "not dispatched"),
        ] {
            let fenced = format!("```{PLAN_FENCE}\n{block}\n```");
            let mut forge = Forge::new(
                vec![node(7, PLANNER, "2026-10-13T10:00:00Z", &fenced)],
                vec![answer],
            );
            forge.overlap = json!({"routing": true});
            let options = || {
                (
                    0,
                    None,
                    None,
                    Scheduled {
                        routing: Some(&routing),
                        ..Default::default()
                    },
                )
            };
            let result = dispatch_with(
                &forge,
                &forge,
                &issue,
                &[OPERATOR, PLANNER],
                &target(),
                options(),
            );
            if expected.starts_with("https:") {
                assert_eq!(result.unwrap().run.as_deref(), Some(expected));
            } else {
                assert!(result.is_err());
            }
            assert_eq!(forge.dispatches.borrow().len(), 1);
            let sent = &forge.dispatches.borrow()[0];
            assert_eq!(sent["inputs"]["repo"], "bootc-dev/bootc");
            assert_eq!(sent["inputs"]["pool"], "openai");
            assert_eq!(sent["inputs"]["cores"], "4");
            assert!(
                forge
                    .bodies()
                    .last()
                    .unwrap()
                    .to_ascii_lowercase()
                    .contains(expected)
            );
            let again = dispatch_with(
                &forge,
                &forge,
                &issue,
                &[OPERATOR, PLANNER],
                &target(),
                options(),
            )
            .unwrap_err();
            assert!(
                again.to_string().contains("dispatch record already"),
                "{again:#}"
            );
            assert_eq!(forge.dispatches.borrow().len(), 1);
        }
    }

    #[test]
    fn midstream_plans_get_the_promotion_brief() {
        let fenced = format!("Plan:\n\n```{PLAN_FENCE}\n{}\n```\n", plan());
        let issue = crate::github::parse_github_issue(ISSUE, None, "github.com").unwrap();
        let brief = plan()["brief"].as_str().unwrap().to_owned();
        let midstream = format!(
            "{brief}{}",
            crate::promote::midstream_brief("ostreedev/ostree", Some(("ostreedev/ostree", 3665)))
        );
        let forks = |names: &[&str]| names.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let (listed, other) = (forks(&["OSTREEDEV/ostree"]), forks(&["other/ostree"]));
        for (midstreams, expected) in [
            (None, &brief),
            (Some(&other[..]), &brief),
            (Some(&listed[..]), &midstream),
        ] {
            let forge = Forge::new(
                vec![node(7, PLANNER, "2026-10-13T10:00:00Z", &fenced)],
                vec![],
            );
            let dispatcher = Forge::new(vec![], vec![(200, json!({"workflow_run_id": 99}))]);
            let scheduled = Scheduled {
                midstreams,
                ..Default::default()
            };
            dispatch_with(
                &forge,
                &dispatcher,
                &issue,
                &[OPERATOR, PLANNER],
                &target(),
                (0, None, None, scheduled),
            )
            .unwrap();
            let dispatches = dispatcher.dispatches.borrow();
            assert_eq!(
                dispatches[0]["inputs"]["task"],
                format!("{expected}\n\n{}", crate::dispatch::MIDSTREAM_TEXT),
                "{midstreams:?}"
            );
        }
    }

    #[test]
    fn dispatch_records_and_starts_each_plan_once() {
        let fenced = format!("Plan:\n\n```{PLAN_FENCE}\n{}\n```\n", plan());
        let planned = || node(7, PLANNER, "2026-10-13T10:00:00Z", &fenced);
        let current = record("7@2026-10-13T10:00:00Z");
        let recorded = |author: &str, body: &str| node(8, author, "2026-10-13T11:00:00Z", body);
        let run = (200, json!({"workflow_run_id": 99}));
        let run_url = "https://github.com/cgwalters-forge/tracker/actions/runs/99";
        let not_tried = "It is not tried again; edit or replace the plan to dispatch it.";
        #[rustfmt::skip]
        // Name, comments, dispatch answers, what goes wrong; then the dispatch
        // requests sent, the run or error, and the end of the last comment.
        type Case<'a> = (&'a str, Vec<Value>, Vec<(u16, Value)>, &'static str, usize, Result<&'a str, &'a str>, String);
        #[rustfmt::skip]
        let cases: Vec<Case> = vec![
            ("fresh", vec![planned()], vec![run.clone()], "", 1, Ok(run_url),
                format!("Dispatched the plan in {ISSUE}#issuecomment-7: [run]({run_url}).")),
            ("recorded already", vec![planned(), recorded(PLANNER, &current)], vec![], "", 0,
                Err("has a dispatch record already, https://github.com/cgwalters-forge/tracker/issues/540#issuecomment-8"),
                current.clone()),
            // Logins compare without case.
            ("recorded already as Login", vec![planned(), recorded("CGWalters-Bot", &current)],
                vec![], "", 0, Err("has a dispatch record already"), current.clone()),
            // A writer's record counts whatever token dispatches next.
            ("recorded by the operator", vec![planned(), recorded(OPERATOR, &current)],
                vec![], "", 0, Err("has a dispatch record already"), current.clone()),
            // A record copied by anyone else does not block the plan.
            ("copied record", vec![planned(), recorded("visitor", &current)],
                vec![run.clone()], "", 1, Ok(run_url), format!("[run]({run_url}).")),
            // A record of the plan before its last edit is not this plan's.
            ("edited since", vec![planned(), recorded(PLANNER, &record("7@2026-10-13T09:00:00Z"))],
                vec![run.clone()], "", 1, Ok(run_url), format!("[run]({run_url}).")),
            // A quoted record is not one.
            ("quoted record", vec![planned(), recorded(PLANNER, &format!("> {current}"))],
                vec![run.clone()], "", 1, Ok(run_url), format!("[run]({run_url}).")),
            // Another pass posted its record first: this one starts nothing.
            ("race", vec![planned()], vec![], "race", 0,
                Err("https://github.com/cgwalters-forge/tracker/issues/540#issuecomment-101 recorded this plan first"),
                format!("(https://github.com/cgwalters-forge/tracker/issues/540#issuecomment-101 recorded this plan first). {not_tried}")),
            // Without run details, asked again without them.
            ("no run details", vec![planned()], vec![(422, json!({})), (204, Value::Null)], "", 2, Ok("-"),
                "to cgwalters-forge/tracker dispatch.yml; GitHub did not name the run.".into()),
            ("dispatch fails", vec![planned()], vec![(500, json!({"message": "boom"}))], "", 1,
                Err("GitHub HTTP status 500: boom"),
                format!("(POST repos/cgwalters-forge/tracker/actions/workflows/dispatch.yml/dispatches: GitHub HTTP status 500: boom). {not_tried}")),
            ("still refused without run details", vec![planned()], vec![(422, json!({})), (422, json!({}))], "", 2,
                Err("GitHub HTTP status 422"), not_tried.into()),
            // Nothing is sent without a record, nor on a record not read back.
            ("record fails", vec![planned()], vec![], "record fails", 0,
                Err("GitHub HTTP status 403: denied"), fenced.clone()),
            ("read-back fails", vec![planned()], vec![], "read-back fails", 0,
                Err("GitHub transport failed"), format!("(GitHub transport failed). {not_tried}")),
            ("plan edited", vec![planned()], vec![], "plan edited", 0,
                Err("the plan changed while it was being dispatched"),
                format!("(the plan changed while it was being dispatched). {not_tried}")),
            // The run started: the error says so, and the plan is recorded.
            ("final edit fails", vec![planned()], vec![run.clone()], "final edit fails", 1,
                Err("dispatched https://github.com/cgwalters-forge/tracker/actions/runs/99, but https://github.com/cgwalters-forge/tracker/issues/540#issuecomment-101 still says it is starting"),
                "Dispatching the plan in https://github.com/cgwalters-forge/tracker/issues/540#issuecomment-7.".into()),
            // Refused before it was sent: the record is released, for a later pass.
            ("refused", vec![planned()], vec![], "refused", 0, Err("lease admission: no slot"),
                "(lease admission: no slot). A later dispatch may take it.".into()),
            ("no plan", vec![node(7, "visitor", "2026-10-13T10:00:00Z", &fenced)], vec![], "", 0,
                Err("no plan on this issue"), fenced.clone()),
        ];
        let issue = crate::github::parse_github_issue(ISSUE, None, "github.com").unwrap();
        let writers = [OPERATOR, PLANNER];
        for (name, comments, answers, twist, sent, expected, last) in cases {
            let before = comments.len();
            let forge = Forge {
                twist,
                ..Forge::new(comments, vec![])
            };
            // The run is started with the dispatch token only.
            let dispatcher = Forge {
                twist,
                ..Forge::new(vec![], answers)
            };
            let result = dispatch(
                &forge,
                &dispatcher,
                &issue,
                &writers,
                &target(),
                0,
                None,
                None,
            );
            assert!(forge.dispatches.borrow().is_empty(), "{name}");
            assert!(dispatcher.comments.borrow().is_empty(), "{name}");
            assert_eq!(dispatcher.reads.get(), 0, "{name}");
            let dispatches = dispatcher.dispatches.borrow();
            assert_eq!(dispatches.len(), sent, "{name}");
            for request in dispatches.iter() {
                assert_eq!(
                    request["inputs"]["task"],
                    format!(
                        "{}\n\n{}",
                        plan()["brief"].as_str().unwrap(),
                        crate::dispatch::MIDSTREAM_TEXT
                    ),
                    "{name}"
                );
            }
            match (result, expected) {
                (Ok(done), Ok(run)) => {
                    assert_eq!(done.run.as_deref().unwrap_or("-"), run, "{name}");
                    assert_eq!(
                        done.record,
                        Some(format!("{ISSUE}#issuecomment-{}", 100 + before))
                    );
                    assert_eq!(dispatches[0]["return_run_details"], true, "{name}");
                    assert_eq!(forge.bodies().len(), before + 1, "{name}");
                }
                (Err(error), Err(expected)) => {
                    let error = format!("{error:#}");
                    assert!(error.contains(expected), "{name}: {error}");
                }
                (result, expected) => panic!("{name}: {result:?} != {expected:?}"),
            }
            let bodies = forge.bodies();
            let comment = bodies.last().unwrap();
            assert!(comment.ends_with(&last), "{name}: {comment}");
            // However it ended, once recorded the plan is not dispatched again.
            // (An edited plan is a new one, which may be dispatched.)
            if !["record fails", "plan edited"].contains(&twist) && name != "no plan" {
                let again = dispatch(
                    &forge,
                    &dispatcher,
                    &issue,
                    &writers,
                    &target(),
                    0,
                    None,
                    None,
                );
                let again = format!("{:#}", again.unwrap_err());
                let held = match twist {
                    "refused" => "lease admission: no slot",
                    _ => "record already",
                };
                assert!(again.contains(held), "{name}: {again}");
                assert_eq!(dispatcher.dispatches.borrow().len(), sent, "{name}");
            }
        }
        // Nothing is written as an account GitHub does not name, nor as one
        // whose records would not count.
        for (viewer, error) in [
            ("not a login", "did not name"),
            ("dispatcher", "dispatcher is not a plan writer"),
        ] {
            let forge = Forge {
                viewer,
                ..Forge::new(vec![planned()], vec![])
            };
            let result = dispatch(&forge, &forge, &issue, &writers, &target(), 0, None, None);
            let message = result.unwrap_err().to_string();
            assert!(message.contains(error), "{message}");
            assert_eq!(forge.bodies().len(), 1);
        }
        // An invalid target is refused before anything is read.
        let forge = Forge::new(vec![planned()], vec![]);
        let bad = Target {
            workflow: "x/../dispatch.yml".into(),
            ..target()
        };
        assert!(dispatch(&forge, &forge, &issue, &[OPERATOR], &bad, 0, None, None).is_err());
        assert_eq!(forge.reads.get(), 0);
        // With the collaborator check, the issue holding the plan and the one
        // it targets are checked, and a refusal writes and starts nothing.
        for (twist, sent) in [("", 1), ("unlocked", 0)] {
            let forge = Forge {
                twist,
                ..Forge::new(vec![planned()], vec![])
            };
            let dispatcher = Forge::new(vec![], vec![run.clone()]);
            let result = dispatch(
                &forge,
                &dispatcher,
                &issue,
                &writers,
                &target(),
                0,
                None,
                Some(crate::input::Rule::default()),
            );
            assert_eq!(
                *forge.checked.borrow(),
                ["cgwalters-forge/tracker#540", "ostreedev/ostree#3665"][..sent + 1]
            );
            assert_eq!(dispatcher.dispatches.borrow().len(), sent, "{twist}");
            match result {
                Ok(_) => assert_eq!(forge.bodies().len(), 2),
                Err(error) => {
                    let error = format!("{error:#}");
                    assert!(error.contains("not dispatched: --collaborators-only: cgwalters-forge/tracker#540: the conversation is not locked"), "{error}");
                    assert_eq!(forge.bodies().len(), 1);
                }
            }
        }
    }

    #[test]
    fn runner_profiles_survive_manual_scheduled_dispatch_and_terminal_refusal() {
        // Contract fixtures, not a tracker resolver implementation: tracker#1489
        // has not supplied a reviewed API. Only the runner input is assumed.
        let issue = crate::github::parse_github_issue(ISSUE, None, "github.com").unwrap();
        let writers = [OPERATOR, PLANNER];
        for runner in ["hosted", "devspace-rhel10-64"] {
            for scheduled in [false, true] {
                for refusal in [
                    None,
                    Some("unknown runner profile"),
                    Some("runner profile is disabled"),
                ] {
                    let mut value = plan();
                    value["runner"] = json!(runner);
                    value.as_object_mut().unwrap().remove("pool");
                    let forge = Forge::new(
                        vec![node(7, PLANNER, "2026-10-13T10:00:00Z", &body(&value))],
                        vec![],
                    );
                    // Hosted retains its existing run-details compatibility retry.
                    let answer = match refusal {
                        Some(message) => (422, json!({"message": message})),
                        None => (200, json!({"workflow_run_id": 99})),
                    };
                    let dispatcher = Forge::new(vec![], vec![answer.clone(), answer]);
                    let run = || {
                        if scheduled {
                            dispatch_with(
                                &forge,
                                &dispatcher,
                                &issue,
                                &writers,
                                &target(),
                                (
                                    0,
                                    None,
                                    None,
                                    Scheduled {
                                        plan: Some("7@2026-10-13T10:00:00Z"),
                                        ..Default::default()
                                    },
                                ),
                            )
                        } else {
                            dispatch(
                                &forge,
                                &dispatcher,
                                &issue,
                                &writers,
                                &target(),
                                0,
                                None,
                                None,
                            )
                        }
                    };
                    match (run(), refusal) {
                        (Ok(done), None) => assert_eq!(
                            done.run.as_deref(),
                            Some("https://github.com/cgwalters-forge/tracker/actions/runs/99")
                        ),
                        (Err(error), Some(message)) => {
                            assert!(format!("{error:#}").contains(message));
                            assert!(forge.bodies().last().unwrap().contains(message));
                        }
                        (result, _) => panic!("{runner} scheduled={scheduled}: {result:?}"),
                    }
                    let sent = if runner == "hosted" && refusal.is_some() {
                        2
                    } else {
                        1
                    };
                    assert_eq!(dispatcher.dispatches.borrow().len(), sent);
                    for request in dispatcher.dispatches.borrow().iter() {
                        assert_eq!(
                            request["inputs"].get("runner"),
                            (runner != "hosted").then_some(&json!(runner))
                        );
                    }
                    assert!(format!("{:#}", run().unwrap_err()).contains("record already"));
                    assert_eq!(dispatcher.dispatches.borrow().len(), sent);
                    let comments = issue_comments(&forge, &issue).unwrap();
                    let (parsed, from) = newest_plan(&comments, &writers).unwrap();
                    assert_eq!(parsed.runner, runner);
                    assert_eq!(plan_id(from).unwrap(), "7@2026-10-13T10:00:00Z");
                }
            }
        }
    }

    #[test]
    fn batched_dispatch_records_each_issue_and_frees_unfinished_ones() {
        let tracker = "https://github.com/cgwalters-forge/tracker/issues";
        let briefed = |n: u64, kind: &str, brief: String| {
            let mut p = plan();
            p["repo"] = json!("cgwalters-forge/tracker");
            p["item"] = json!(n);
            p["kind"] = json!(kind);
            p["brief"] = json!(brief);
            body(&p)
        };
        let planned = |n: u64, kind: &str| briefed(n, kind, format!("Do #{n}."));
        let comment = |n: u64, id: u64, body: String| {
            json!({"url": format!("{tracker}/{n}#issuecomment-{id}"), "body": body,
                "createdAt": "2026-10-13T10:00:00Z", "lastEditedAt": null,
                "author": {"login": PLANNER}, "editor": null})
        };
        let sub = |n: u64, labels: &[&str]| {
            json!({"number": n, "state": "OPEN", "body": "",
                "repository": {"nameWithOwner": "cgwalters-forge/tracker"},
                "labels": {"nodes": labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>(),
                    "totalCount": labels.len()},
                "issueDependenciesSummary": {"blockedBy": 0},
                "closedByPullRequestsReferences": {"totalCount": 0}})
        };
        let plan_id = |n: u64| format!("{}@2026-10-13T10:00:00Z", 1000 * n);
        // The epic's other sub-issues: #542 is recorded already, #543 has a
        // research plan, #544 is not small, and #545 was left over by a batch
        // whose primary #539 is closed, which frees it.
        let siblings = || {
            let mut others = std::collections::BTreeMap::new();
            for n in 541..=546 {
                let kind = if n == 543 { "research" } else { "implement" };
                others.insert(n, vec![comment(n, 1000 * n, planned(n, kind))]);
            }
            let held = record(&plan_id(542));
            others.get_mut(&542).unwrap().push(comment(542, 5421, held));
            let left = format!(
                "<!-- {DISPATCH_MARKER}: {} -->\n<!-- {}: cgwalters-forge/tracker#539 -->\nDispatched.",
                plan_id(545),
                crate::batch::BATCH_MARKER
            );
            others.get_mut(&545).unwrap().push(comment(545, 5451, left));
            others
        };
        let family = |primary: &[&str]| {
            let mut nodes = vec![sub(540, primary)];
            nodes.extend((541..=546).map(|n| sub(n, if n == 544 { &[] } else { &["small"] })));
            let mut issue = sub(540, primary);
            issue["parent"] =
                json!({"subIssues": {"nodes": nodes, "pageInfo": {"hasNextPage": false}}});
            json!({"repository": {"issue": issue}})
        };
        let run_url = "https://github.com/cgwalters-forge/tracker/actions/runs/99";
        let issue = crate::github::parse_github_issue(ISSUE, None, "github.com").unwrap();
        let writers = [OPERATOR, PLANNER];
        // Name, batch size, what goes wrong, the primary's labels; then the
        // extras the run does, or the error.
        type Case<'a> = (
            &'a str,
            usize,
            &'a str,
            &'a [&'a str],
            Result<&'a [u64], &'a str>,
        );
        #[rustfmt::skip]
        let cases: &[Case] = &[
            ("off", 0, "", &["small"], Ok(&[])),
            ("three", 3, "", &["small"], Ok(&[541, 545, 546])),
            ("two", 2, "", &["small"], Ok(&[541, 545])),
            ("effort mismatch", 3, "heavy extra", &["small"], Ok(&[545, 546])),
            // An extra's members would be lost in the primary's run.
            ("extra members", 3, "members extra", &["small"], Ok(&[545, 546])),
            ("primary not small", 3, "", &["P2"], Ok(&[])),
            ("primary opted out", 3, "", &["small", "no-batch"], Ok(&[])),
            // Another pass taking an extra first leaves only that one out.
            ("extra race", 2, "extra race", &["small"], Ok(&[545])),
            // An extra that cannot be read back is left out and released.
            ("extra unreadable", 2, "extra unreadable", &["small"], Ok(&[545])),
            // An unreadable epic runs the issue alone.
            ("epic fails", 3, "epic fails", &["small"], Ok(&[])),
            // Another pass taking the primary first starts nothing.
            ("primary race", 2, "race", &["small"],
                Err("issues/540#issuecomment-101 recorded this plan first")),
            // #541 and #545 fit the limit on their own briefs, but not with
            // the batched preamble: #545 is left out and the short #546 joins.
            ("long briefs", 2, "long", &["small"], Ok(&[541, 546])),
        ];
        for (name, batch, twist, labels, expected) in cases {
            let mut others = siblings();
            if let Some((key, edit)) = match *twist {
                "heavy extra" => Some(("effort", json!("heavy"))),
                "members extra" => Some(("members", json!([{"pull": 9}]))),
                _ => None,
            } {
                let p = JobPlan::from_comment(others[&541][0]["body"].as_str().unwrap())
                    .unwrap()
                    .unwrap();
                let mut value = plan();
                value["repo"] = json!(p.repo);
                value["item"] = json!(p.item);
                value[key] = edit;
                others.get_mut(&541).unwrap()[0]["body"] = json!(body(&value));
            }
            if *twist == "long" {
                // Each section is "\n\n## cgwalters-forge/tracker#N\n\n" and
                // its brief; the primary's brief is "Do #540.".
                let sections = 2 * "\n\n## cgwalters-forge/tracker#541\n\n".len();
                let room = crate::batch::BATCH_BRIEF_LIMIT - "Do #540.".len() - sections;
                for (n, length) in [(541, PLAN_BRIEF_LIMIT), (545, room - PLAN_BRIEF_LIMIT)] {
                    others.get_mut(&n).unwrap()[0] = comment(
                        n,
                        1000 * n,
                        briefed(n, "implement", format!("Do #{n}.").repeat(length / 8)),
                    );
                }
            }
            let forge = Forge {
                twist,
                others: RefCell::new(others),
                family: if *batch == 0 {
                    Value::Null
                } else if *twist == "epic fails" {
                    json!("fail")
                } else {
                    family(labels)
                },
                closed: RefCell::new(vec![539]),
                ..Forge::new(
                    vec![node(
                        7,
                        PLANNER,
                        "2026-10-13T10:00:00Z",
                        &planned(540, "implement"),
                    )],
                    vec![],
                )
            };
            let dispatcher = Forge::new(vec![], vec![(200, json!({"workflow_run_id": 99}))]);
            let result = dispatch(
                &forge,
                &dispatcher,
                &issue,
                &writers,
                &target(),
                *batch,
                None,
                None,
            );
            let others = forge.others.borrow();
            let last = |n: u64| {
                others[&n].last().unwrap()["body"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            };
            match (result, expected) {
                (Ok(done), Ok(extras)) => {
                    let task = &dispatcher.dispatches.borrow()[0]["inputs"]["task"];
                    let task = task.as_str().unwrap();
                    assert!(task.starts_with("Do #540."), "{name}: {task}");
                    assert!(
                        task.chars().count() <= crate::batch::BATCH_BRIEF_LIMIT,
                        "{name}"
                    );
                    if *name == "long briefs" {
                        let notes = done.notes.join("\n");
                        assert!(
                            notes.contains("#545: brief would pass 32000 characters"),
                            "{name}: {notes}"
                        );
                    }
                    assert_eq!(
                        task.contains("one commit per issue"),
                        !extras.is_empty(),
                        "{name}"
                    );
                    let names: Vec<String> = extras
                        .iter()
                        .map(|n| format!("cgwalters-forge/tracker#{n}"))
                        .collect();
                    assert_eq!(done.batched, names, "{name}");
                    for n in 541..=546 {
                        let section = format!("## cgwalters-forge/tracker#{n}\n\nDo #{n}.");
                        assert_eq!(task.contains(&section), extras.contains(&n), "{name} #{n}");
                    }
                    for n in *extras {
                        let header = format!(
                            "<!-- {DISPATCH_MARKER}: {} -->\n<!-- agent-board-batch: cgwalters-forge/tracker#540 -->\n",
                            plan_id(*n)
                        );
                        let text = last(*n);
                        assert!(text.starts_with(&header), "{name}: {text}");
                        assert!(
                            text.ends_with(&format!(
                                "with cgwalters-forge/tracker#540: [run]({run_url})."
                            )),
                            "{name}: {text}"
                        );
                    }
                    if *name == "extra race" {
                        let text = last(541);
                        assert!(text.contains("was left out of the run for cgwalters-forge/tracker#540 (https://github.com/cgwalters-forge/tracker/issues/541#issuecomment-541001 recorded this plan first)"), "{name}: {text}");
                    }
                    if *name == "extra unreadable" {
                        let text = last(541);
                        assert_eq!(
                            text,
                            "The plan in https://github.com/cgwalters-forge/tracker/issues/541#issuecomment-541000 was left out of the run for cgwalters-forge/tracker#540: it could not be checked (GitHub transport failed). A later dispatch may take it.",
                            "{name}"
                        );
                        assert!(
                            done.notes
                                .join("\n")
                                .contains("#541: GitHub transport failed"),
                            "{name}"
                        );
                        // Released, so a later pass dispatches it.
                        drop(others);
                        let extra = crate::github::parse_github_issue(
                            &format!("{tracker}/541"),
                            None,
                            "github.com",
                        )
                        .unwrap();
                        let again = Forge::new(vec![], vec![(200, json!({"workflow_run_id": 99}))]);
                        let freed =
                            dispatch(&forge, &again, &extra, &writers, &target(), 0, None, None);
                        assert_eq!(freed.unwrap().run.as_deref(), Some(run_url), "{name}");
                        continue;
                    }
                    if *name == "extra members" {
                        let notes = done.notes.join("\n");
                        assert!(
                            notes.contains("541#issuecomment-541000: plan names members"),
                            "{name}: {notes}"
                        );
                    }
                    if *name == "epic fails" {
                        let notes = done.notes.join("\n");
                        assert!(
                            notes.contains("the epic could not be read: epic unreadable"),
                            "{name}: {notes}"
                        );
                    }
                    if *name == "three" {
                        let notes = done.notes.join("\n");
                        assert!(notes.contains("#542: recorded already"), "{name}: {notes}");
                        assert!(
                            notes.contains("#543: not an implement plan"),
                            "{name}: {notes}"
                        );
                    }
                }
                (Err(error), Err(expected)) => {
                    let error = format!("{error:#}");
                    assert!(error.contains(expected), "{name}: {error}");
                    assert!(dispatcher.dispatches.borrow().is_empty(), "{name}");
                    // Every record this pass posted says it started nothing.
                    for text in [forge.bodies().last().unwrap().clone(), last(541), last(545)] {
                        assert!(
                            text.ends_with("edit or replace the plan to dispatch it."),
                            "{name}: {text}"
                        );
                    }
                }
                (result, expected) => panic!("{name}: {result:?} != {expected:?}"),
            }
        }
        // An extra left open is held while its batch's primary is open, and
        // free for a run of its own once the primary is closed.
        let forge = Forge {
            others: RefCell::new(siblings()),
            family: family(&["small"]),
            ..Forge::new(
                vec![node(
                    7,
                    PLANNER,
                    "2026-10-13T10:00:00Z",
                    &planned(540, "implement"),
                )],
                vec![],
            )
        };
        let dispatcher = Forge::new(vec![], vec![(200, json!({"workflow_run_id": 99})); 2]);
        dispatch(
            &forge,
            &dispatcher,
            &issue,
            &writers,
            &target(),
            1,
            None,
            None,
        )
        .unwrap();
        let extra =
            crate::github::parse_github_issue(&format!("{tracker}/541"), None, "github.com")
                .unwrap();
        let held = dispatch(
            &forge,
            &dispatcher,
            &extra,
            &writers,
            &target(),
            0,
            None,
            None,
        )
        .unwrap_err();
        assert!(
            held.to_string().contains("has a dispatch record already"),
            "{held}"
        );
        // Closed early, while the batch's pull request that closes #541 is open,
        // the primary frees nothing.
        forge.closed.borrow_mut().push(540);
        forge.pulled.borrow_mut().push(541);
        let held = dispatch(
            &forge,
            &dispatcher,
            &extra,
            &writers,
            &target(),
            0,
            None,
            None,
        )
        .unwrap_err();
        assert!(
            held.to_string().contains("has a dispatch record already"),
            "{held}"
        );
        forge.pulled.borrow_mut().clear();
        let freed = dispatch(
            &forge,
            &dispatcher,
            &extra,
            &writers,
            &target(),
            0,
            None,
            None,
        )
        .unwrap();
        assert_eq!(freed.run.as_deref(), Some(run_url));
        assert_eq!(dispatcher.dispatches.borrow().len(), 2);
        // A configured batch past the bound is refused before anything is read.
        assert!(
            dispatch(
                &forge,
                &dispatcher,
                &issue,
                &writers,
                &target(),
                6,
                None,
                None
            )
            .is_err()
        );
    }

    #[test]
    fn dispatch_checks_overlap_with_the_bot() {
        // A tracker issue whose plan changes ostreedev/ostree#3665: the pull
        // requests compared are ostree's (the fake asserts it).
        let p = plan();
        let planned = node(7, PLANNER, "2026-10-13T10:00:00Z", &body(&p));
        let pull = |n: u64| {
            json!({"number": n, "author": {"login": "agentic-bot"},
                "files": {"nodes": [{"path": "src/safe_outputs.rs"}]}})
        };
        let issue = crate::github::parse_github_issue(ISSUE, None, "github.com").unwrap();
        let writers = [OPERATOR, PLANNER];
        // Name, open pull requests; then whether it ran, and what its record says.
        for (name, pulls, ran, says) in [
            (
                "independent",
                json!([]),
                true,
                "Run independently: no open pull request of agentic-bot changes a path it names.",
            ),
            ("waits for one", json!([pull(9)]), false, ""),
            ("waits for two", json!([pull(9), pull(8)]), false, ""),
        ] {
            let forge = Forge {
                overlap: json!({"text": "Fix safe_outputs.rs.", "pulls": pulls, "runs": []}),
                ..Forge::new(vec![planned.clone()], vec![])
            };
            let dispatcher = Forge::new(vec![], vec![(200, json!({"workflow_run_id": 99}))]);
            let done = dispatch(
                &forge,
                &dispatcher,
                &issue,
                &writers,
                &target(),
                0,
                Some("agentic-bot"),
                None,
            )
            .unwrap();
            let dispatches = dispatcher.dispatches.borrow();
            assert_eq!(dispatches.len(), usize::from(ran), "{name}");
            assert_eq!(done.record.is_some(), ran, "{name}");
            if !ran {
                // A wait writes nothing, so the next pass decides again.
                assert_eq!(forge.bodies().len(), 1, "{name}");
                assert!(matches!(done.overlap, Some(Decision::Wait(..))), "{name}");
                continue;
            }
            let record = forge.bodies().last().unwrap().clone();
            assert!(
                record.ends_with(&format!(
                    "[run](https://github.com/cgwalters-forge/tracker/actions/runs/99). {says}"
                )),
                "{name}: {record}"
            );
            let task = dispatches[0]["inputs"]["task"].as_str().unwrap();
            assert_eq!(
                task,
                format!(
                    "{}\n\n{}",
                    p["brief"].as_str().unwrap(),
                    crate::dispatch::MIDSTREAM_TEXT
                ),
                "{name}"
            );
        }
        // The bot's login goes into a query: it must be one.
        let forge = Forge::new(vec![planned], vec![]);
        assert!(
            dispatch(
                &forge,
                &forge,
                &issue,
                &writers,
                &target(),
                0,
                Some("a b"),
                None
            )
            .is_err()
        );
        assert_eq!(forge.reads.get(), 0);
    }

    #[test]
    fn stacked_plan_dispatches_on_the_lower_slices_branch() {
        // Two slices of ostree: #3665's plan stacks on #3664, whose run opened
        // #9 from dispatch/3664, which changes the same file.
        let mut p = plan();
        p["stacks_on"] = json!(3664);
        let planned = node(7, PLANNER, "2026-10-13T10:00:00Z", &body(&p));
        let lower = json!({"number": 9, "author": {"login": "agentic-bot"},
            "headRefName": "dispatch/3664", "body": "Work.\n\nCloses #3664",
            "isCrossRepository": false, "files": {"nodes": [{"path": "src/safe_outputs.rs"}]}});
        let mut forked = lower.clone();
        forked["isCrossRepository"] = true.into();
        let none_yet = "it stacks on ostreedev/ostree#3664, which has no open pull request of agentic-bot from a dispatch/ branch of ostreedev/ostree among the newest 50";
        let stack = |state: &str, pulls: Value| json!({"repository": {"issue": {"state": state}, "pullRequests": {"nodes": pulls}, "merged": {"nodes": []}, "defaultBranchRef": {"name": "main"}}});
        let issue = crate::github::parse_github_issue(ISSUE, None, "github.com").unwrap();
        let writers = [OPERATOR, PLANNER];
        // Name, the lower issue's state and pull requests; then the base sent
        // (none: nothing ran) and what the record ends with, or the wait.
        for (name, state, pulls, base, says) in [
            (
                "on the lower pull request",
                "OPEN",
                json!([lower]),
                Some("dispatch/3664"),
                "Stacked on https://github.com/ostreedev/ostree/pull/9 (`dispatch/3664`).",
            ),
            (
                "no lower pull request yet",
                "OPEN",
                json!([]),
                None,
                none_yet,
            ),
            // Its base would be a branch of the fork, which no pull request
            // of ostree can target.
            (
                "lower pull request from the fork",
                "OPEN",
                json!([forked]),
                None,
                none_yet,
            ),
            (
                "lower slice closed",
                "CLOSED",
                json!([]),
                Some(""),
                "Not stacked: ostreedev/ostree#3664 is closed, so it runs on the default branch.",
            ),
        ] {
            let forge = Forge {
                stack: stack(state, pulls.clone()),
                // Read only for an unstacked run, which then runs alone.
                family: json!("fail"),
                overlap: json!({"text": "Fix safe_outputs.rs.", "pulls": pulls, "runs": []}),
                ..Forge::new(vec![planned.clone()], vec![])
            };
            let dispatcher = Forge::new(vec![], vec![(200, json!({"workflow_run_id": 99}))]);
            let done = dispatch(
                &forge,
                &dispatcher,
                &issue,
                &writers,
                &target(),
                3,
                Some("agentic-bot"),
                None,
            )
            .unwrap();
            let dispatches = dispatcher.dispatches.borrow();
            let Some(base) = base else {
                // Nothing is written, so the next pass decides again.
                assert!(dispatches.is_empty(), "{name}");
                assert_eq!(forge.bodies().len(), 1, "{name}");
                assert_eq!(
                    done.overlap,
                    Some(Decision::Wait(says.into(), Vec::new())),
                    "{name}"
                );
                continue;
            };
            let inputs = &dispatches[0]["inputs"];
            let task = inputs["task"].as_str().unwrap();
            let record = forge.bodies().last().unwrap().clone();
            assert!(record.ends_with(says), "{name}: {record}");
            if base.is_empty() {
                assert!(inputs.get("base").is_none(), "{name}");
                assert_eq!(
                    task,
                    format!(
                        "{}\n\n{}",
                        p["brief"].as_str().unwrap(),
                        crate::dispatch::MIDSTREAM_TEXT
                    ),
                    "{name}"
                );
                continue;
            }
            // Its pull request says what it stacks on; the lower one's files
            // are not an overlap to wait for, and nothing is batched onto it.
            assert_eq!(inputs["base"], base, "{name}");
            assert!(task.starts_with(p["brief"].as_str().unwrap()), "{name}");
            assert!(
                task.contains("stacks on ostreedev/ostree#9 (https://github.com/ostreedev/ostree/pull/9), the pull request for #3664: the run starts from its branch `dispatch/3664`"),
                "{name}: {task}"
            );
            assert!(task.contains("\"Stacks on #9.\""), "{name}: {task}");
            assert!(done.notes.is_empty() && done.batched.is_empty(), "{name}");
        }
        // Whose pull request it stacks on is the caller's to say: without
        // --bot a stacked plan is refused before anything is written.
        let forge = Forge::new(vec![planned], vec![]);
        let error = dispatch(&forge, &forge, &issue, &writers, &target(), 0, None, None)
            .unwrap_err()
            .to_string();
        assert!(error.contains("needs --bot"), "{error}");
        assert_eq!(forge.bodies().len(), 1);
    }

    #[test]
    fn issue_comments_pages_and_refusals() {
        /// Serves `pages` in turn and records each cursor asked for.
        struct Pages {
            pages: Vec<Value>,
            cursors: RefCell<Vec<Value>>,
        }
        impl Transport for Pages {
            fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
                assert_eq!(query, COMMENTS_QUERY);
                assert_eq!(variables["owner"], "cgwalters-forge");
                let mut cursors = self.cursors.borrow_mut();
                cursors.push(variables["after"].clone());
                Ok(self.pages[(cursors.len() - 1).min(self.pages.len() - 1)].clone())
            }
        }
        let node = json!({
            "url": "https://github.com/cgwalters-forge/tracker/issues/540#issuecomment-1",
            "body": body(&plan()), "createdAt": "2026-10-13T10:00:00Z", "lastEditedAt": null,
            "author": {"login": "cgwalters-bot"}, "editor": null,
        });
        let page = |next: bool, nodes: Value| {
            json!({"repository": {"issue": {"comments": {"nodes": nodes,
                "pageInfo": {"hasNextPage": next, "endCursor": if next { json!("c") } else { Value::Null }}}}}})
        };
        let mut edited = node.clone();
        edited["lastEditedAt"] = json!("2026-10-13T12:00:00Z");
        edited["editor"] = json!({"login": "cgwalters"});
        let issue = ItemRef {
            host: "github.com".into(),
            repository: "cgwalters-forge/tracker".into(),
            number: 540,
        };
        let read = |pages: Vec<Value>| {
            let transport = Pages {
                pages,
                cursors: RefCell::new(vec![]),
            };
            let result = issue_comments(&transport, &issue);
            (result, transport.cursors.into_inner().len())
        };
        let (comments, requests) = read(vec![
            page(true, json!([node])),
            page(false, json!([edited])),
        ]);
        let comments = comments.unwrap();
        assert_eq!(requests, 2);
        assert_eq!(comments[1].changed, at("2026-10-13T12:00:00Z"));
        assert_eq!(comments[1].editor.as_deref(), Some("cgwalters"));
        assert!(comments[1].edited);
        assert_eq!(comments[0].editor, None);
        assert!(!comments[0].edited);
        // An edit is kept as a fact even when GitHub cannot name its editor.
        let mut ghost = edited.clone();
        ghost["editor"] = Value::Null;
        let comments = read(vec![page(false, json!([ghost]))]).0.unwrap();
        assert!(comments[0].edited && comments[0].editor.is_none());
        for (pages, error, requests) in [
            (
                vec![page(true, json!([]))],
                "more than 1000 comments",
                PLAN_COMMENT_PAGES,
            ),
            (
                vec![json!({"repository": {"issue": null}})],
                "is not an issue",
                1,
            ),
            (
                vec![json!({"repository": {"issue": {"comments": {"nodes": []}}}})],
                "no pageInfo",
                1,
            ),
            (
                vec![page(false, json!([{"url": "u"}]))],
                "comment has no createdAt",
                1,
            ),
            (
                vec![page(false, json!([{"url": "u", "lastEditedAt": 1}]))],
                "lastEditedAt is not a time",
                1,
            ),
        ] {
            let (result, made) = read(pages);
            let message = format!("{:#}", result.unwrap_err());
            assert!(message.contains(error), "{message}");
            assert_eq!(made, requests);
        }
        for issue in [
            ItemRef {
                host: "github.example".into(),
                ..issue.clone()
            },
            ItemRef {
                repository: "a/b?c".into(),
                ..issue.clone()
            },
        ] {
            let transport = Pages {
                pages: vec![],
                cursors: RefCell::new(vec![]),
            };
            assert!(issue_comments(&transport, &issue).is_err());
            assert!(transport.cursors.borrow().is_empty());
        }
    }
}
