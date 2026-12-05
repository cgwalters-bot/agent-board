//! Multi-item implement groups (agent-board#1082, docs/job-plans.md#multi-item-plans):
//! a primary issue's accepted implement plan whose ordered `members` name
//! more issues it also does and bot pull requests it supersedes, checked
//! into one [`Group`] a caller could run as one implement run.
//!
//! The concrete threat is a run that touches or supersedes work nobody
//! accepted for it: a member issue without its own accepted plan, another
//! person's pull request, a pull request pushed to since the plan saw it, or
//! an item two groups (or a group and its own single run) both take. So a
//! group admits only what accepted plans name, read fresh, and thread text
//! is never authorization: a pull member's supersession intent is the
//! accepted plan's `{"pull": N, "head": SHA}`, not a `Supersedes` line.
//!
//! Nothing here starts a run. No caller publishes a multi-item run yet
//! (agentic-job#3438), so a ready group is held on [`CALLER_DEPENDENCY`]
//! and never downgraded to an ordinary one-item run. The request and
//! receipt below are the contract that caller is to implement, checked
//! offline against fixtures; they are not a deployed workflow input.
use crate::batch::BATCH_BRIEF_LIMIT;
use crate::plan::{JobPlan, MEMBER_LIMIT, Member};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Items of one group, its primary included.
pub const GROUP_LIMIT: usize = MEMBER_LIMIT + 1;

/// The draft request a caller that runs a group is to take.
pub const REQUEST_SCHEMA: &str = "agent-board/group-request/v0";

/// The draft receipt such a caller is to return.
pub const RECEIPT_SCHEMA: &str = "agent-board/group-receipt/v0";

/// Why a ready group does not start: until a caller implements and verifies
/// the request and receipt, grouping is a preview.
pub const CALLER_DEPENDENCY: &str = "no caller publishes a multi-item implement run yet \
     (agentic-job#3438 and the receiving tracker workflow); the group is a preview and is \
     not started as a one-item run";

/// How a caller publishes a group's ordered steps. Each is its own caller
/// capability: neither is inferred from a stack-steps bound or from a
/// `create_pull_request` maximum above one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Publication {
    /// One replacement pull request with one commit per step, in order.
    Commits,
    /// One pull request per step, each based on the one before.
    Series,
}

impl Publication {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Commits => "commits",
            Self::Series => "series",
        }
    }
}

/// What the pass read of one member, fresh, in its plan's order.
#[derive(Clone, Debug, PartialEq)]
pub enum Observed {
    /// An issue member and its newest accepted plan, with that plan's id
    /// (its comment and revision, [`crate::plan::plan_id`]).
    Issue {
        number: u64,
        plan: Box<JobPlan>,
        id: String,
    },
    /// A pull member as read.
    Pull(PullRead),
    /// The member is not what its plan says, or its own plan is missing
    /// or invalid: the operator's, as an invalid plan is.
    Refused(u64, String),
    /// The member waits on something that may pass: its own hold, a run in
    /// flight, a dispatch already recorded.
    Held(u64, String),
    /// A read failed or was cut short.
    Unreadable(u64, String),
}

/// A pull member's fresh facts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRead {
    pub number: u64,
    pub open: bool,
    /// The bot's own pull request from a head it may push to
    /// ([`crate::poll::is_harness`]).
    pub bot: bool,
    /// `OWNER/NAME` of its head branch.
    pub head_repository: String,
    pub branch: String,
    pub head: String,
    /// `OWNER/NAME` it merges into.
    pub base_repository: String,
    pub base: String,
}

/// One ordered step of a group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// An issue the run does under its accepted plan `plan`, with that
    /// plan's brief. The primary is the first.
    Issue {
        number: u64,
        plan: String,
        brief: String,
    },
    /// A bot pull request the run supersedes, at the identity read.
    Pull {
        number: u64,
        head_repository: String,
        branch: String,
        head: String,
        base: String,
    },
}

impl Step {
    pub fn number(&self) -> u64 {
        match self {
            Self::Issue { number, .. } | Self::Pull { number, .. } => *number,
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Self::Issue { .. } => "issue",
            Self::Pull { .. } => "pull",
        }
    }
}

/// A checked group: what a caller would run, and everything a dispatch must
/// find unchanged when it reads again ([`Group::revalidate`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub repo: String,
    /// The primary's plan id.
    pub plan: String,
    pub runner: String,
    pub pool: String,
    pub effort: Option<&'static str>,
    pub steps: Vec<Step>,
}

/// [`validate`]'s answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Ready(Group),
    /// A plan must change: the operator's.
    Refused(String),
    /// Wait for a member's hold to pass; the whole group waits.
    Deferred(String),
    /// Read again; the whole group waits.
    Unreadable(String),
}

/// The group `primary`'s plan `id` names, from `observed`, one per member
/// in order. Every member is checked, and the first refusal, else the first
/// deferral, else the first unreadable member decides, so the answer does not
/// depend on which read failed first. Never drops a member to make a group.
pub fn validate(primary: &JobPlan, id: &str, observed: &[Observed]) -> Verdict {
    let mut refused = Vec::new();
    let mut deferred = Vec::new();
    let mut unreadable = Vec::new();
    let mut steps = vec![Step::Issue {
        number: primary.item,
        plan: id.to_owned(),
        brief: primary.brief.clone(),
    }];
    if primary.kind != "implement" || primary.members.is_empty() {
        return Verdict::Refused("only an implement plan with members makes a group".into());
    }
    if observed.len() != primary.members.len() {
        return Verdict::Unreadable(format!(
            "{} of its {} members were read",
            observed.len(),
            primary.members.len()
        ));
    }
    for (member, seen) in primary.members.iter().zip(observed) {
        let n = member.number();
        match (member, seen) {
            (Member::Issue(_), Observed::Issue { number, plan, id }) if *number == n => {
                match issue_refusal(primary, n, plan) {
                    Some(why) => refused.push(why),
                    None => steps.push(Step::Issue {
                        number: n,
                        plan: id.clone(),
                        brief: plan.brief.clone(),
                    }),
                }
            }
            (Member::Pull { head, .. }, Observed::Pull(pull)) if pull.number == n => {
                match pull_refusal(primary, head.as_deref(), pull) {
                    Some(why) => refused.push(why),
                    None => steps.push(Step::Pull {
                        number: n,
                        head_repository: pull.head_repository.clone(),
                        branch: pull.branch.clone(),
                        head: pull.head.clone(),
                        base: pull.base.clone(),
                    }),
                }
            }
            (_, Observed::Refused(number, why)) if *number == n => {
                refused.push(format!("member #{n} {why}"));
            }
            (_, Observed::Held(number, why)) if *number == n => {
                deferred.push(format!("member #{n} waits: {why}"));
            }
            (_, Observed::Unreadable(number, why)) if *number == n => {
                unreadable.push(format!("member #{n} could not be read: {why}"));
            }
            (Member::Issue(_), Observed::Pull(_)) => {
                refused.push(format!(
                    "member #{n} is named an issue but is a pull request"
                ));
            }
            (Member::Pull { .. }, Observed::Issue { .. }) => {
                refused.push(format!(
                    "member #{n} is named a pull request but is an issue"
                ));
            }
            _ => unreadable.push(format!("member #{n} was read out of order")),
        }
    }
    if let Some(why) = refused.into_iter().next() {
        return Verdict::Refused(why);
    }
    if let Some(why) = deferred.into_iter().next() {
        return Verdict::Deferred(why);
    }
    if let Some(why) = unreadable.into_iter().next() {
        return Verdict::Unreadable(why);
    }
    let group = Group {
        repo: primary.repo.clone(),
        plan: id.to_owned(),
        runner: primary.runner.clone(),
        pool: primary.pool.clone(),
        effort: primary.effort.map(|e| e.as_str()),
        steps,
    };
    let length = group.task().chars().count();
    if length > BATCH_BRIEF_LIMIT {
        return Verdict::Refused(format!(
            "its briefs together are {length} characters, past {BATCH_BRIEF_LIMIT}"
        ));
    }
    Verdict::Ready(group)
}

/// Why issue member `n`'s own accepted `plan` cannot join `primary`'s group.
fn issue_refusal(primary: &JobPlan, n: u64, plan: &JobPlan) -> Option<String> {
    let why = if !plan.repo.eq_ignore_ascii_case(&primary.repo) || plan.item != n {
        format!("names {}#{} in its plan, not itself", plan.repo, plan.item)
    } else if plan.kind != "implement" {
        format!("has a {} plan, not an implement plan", plan.kind)
    } else if !plan.members.is_empty() {
        // A group of groups: membership would be ambiguous.
        "has its own members: ambiguous membership".into()
    } else if plan.target_repo.is_some() || plan.stacks_on.is_some() || plan.ci_repair {
        "has target_repo, stacks_on or ci_repair, which a group does not carry".into()
    } else if plan.runner != primary.runner
        || plan.pool != primary.pool
        || plan.effort != primary.effort
    {
        "asks for another runner, pool or effort".into()
    } else {
        return None;
    };
    Some(format!("member #{n} {why}"))
}

/// Why pull member `pull` cannot join `primary`'s group, whose plan saw its
/// head at `pinned`.
fn pull_refusal(primary: &JobPlan, pinned: Option<&str>, pull: &PullRead) -> Option<String> {
    let n = pull.number;
    let why = match pinned {
        None => "names no head; a plan supersedes a pull request at the head it saw".into(),
        Some(_) if !pull.open => "is not open".into(),
        Some(_) if !pull.bot => "is not the bot's pull request from a head it may push to".into(),
        Some(_) if !pull.base_repository.eq_ignore_ascii_case(&primary.repo) => {
            format!("merges into {}, not {}", pull.base_repository, primary.repo)
        }
        Some(_) if pull.branch.is_empty() || pull.base.is_empty() => {
            "has no head or base branch".into()
        }
        Some(head) if head != pull.head => {
            format!("moved from {head} to {} since its plan", pull.head)
        }
        Some(_) => return None,
    };
    Some(format!("member #{n} {why}"))
}

impl Group {
    /// The step identities a request and its receipt share, in order:
    /// `INDEX:KIND:NUMBER`, counting from 1.
    pub fn step_ids(&self) -> Vec<String> {
        (self.steps.iter().enumerate())
            .map(|(i, s)| format!("{}:{}:{}", i + 1, s.kind(), s.number()))
            .collect()
    }

    /// The run's whole task: every issue step's brief under its own
    /// heading, then the pull requests it supersedes, all of it within
    /// [`BATCH_BRIEF_LIMIT`].
    pub fn task(&self) -> String {
        let mut task = String::new();
        for (step, id) in self.steps.iter().zip(self.step_ids()) {
            let section = match step {
                Step::Issue { number, brief, .. } => {
                    format!("## Step {id}: {}#{number}\n\n{brief}\n\n", self.repo)
                }
                Step::Pull {
                    number,
                    branch,
                    head,
                    ..
                } => format!(
                    "## Step {id}: supersede {}#{number}\n\nReplace its work at {branch} {head}; \
                     do not close it.\n\n",
                    self.repo
                ),
            };
            task.push_str(&section);
        }
        task.trim_end().to_owned()
    }

    /// The draft request for a caller with `capability`, or why there is
    /// none: with no capability the group is held, never sent as one item.
    pub fn request(&self, capability: Option<Publication>) -> Result<Value, &'static str> {
        let publication = capability.ok_or(CALLER_DEPENDENCY)?;
        let steps: Vec<Value> = (self.steps.iter().zip(self.step_ids()))
            .map(|(step, id)| match step {
                Step::Issue { plan, brief, .. } => json!({"id": id, "plan": plan, "brief": brief}),
                Step::Pull {
                    head_repository,
                    branch,
                    head,
                    base,
                    ..
                } => json!({"id": id, "supersedes": {
                    "repository": head_repository, "branch": branch, "head": head, "base": base,
                }}),
            })
            .collect();
        let mut request = json!({
            "schema": REQUEST_SCHEMA,
            "repo": self.repo,
            "plan": self.plan,
            "publication": publication.as_str(),
            "runner": self.runner,
            "steps": steps,
        });
        if !self.pool.is_empty() {
            request["pool"] = json!(self.pool);
        }
        if let Some(effort) = self.effort {
            request["effort"] = json!(effort);
        }
        Ok(request)
    }

    /// Why a group read again just before dispatch is not the one claimed,
    /// if it is not: any plan revision, member, order or pull identity that
    /// changed defers the whole group.
    pub fn revalidate(&self, fresh: &Group) -> Result<(), String> {
        if self == fresh {
            return Ok(());
        }
        let changed = (self.step_ids().into_iter().zip(fresh.step_ids()))
            .zip(self.steps.iter().zip(&fresh.steps))
            .find(|((a, b), (x, y))| a != b || x != y)
            .map(|((id, _), _)| format!("step {id} changed"));
        Err(changed.unwrap_or_else(|| "its plan or steps changed".into()))
    }

    /// Whether the overlap of a candidate with pull request `pull` of
    /// `repo`, now at `head`, is waived because this group supersedes it:
    /// only an admitted pull member, unchanged since the group was checked,
    /// with no run in flight on it. Never another pull request, and never
    /// a run in flight, whose changes nobody can see yet. The narrow check
    /// agent-board#1081's recovery is to share.
    pub fn supersedes(&self, repo: &str, pull: u64, head: &str, in_flight: bool) -> bool {
        !in_flight
            && self.repo.eq_ignore_ascii_case(repo)
            && self.steps.iter().any(
                |s| matches!(s, Step::Pull { number, head: h, .. } if *number == pull && h == head),
            )
    }
}

/// Every item a group takes in a pass, so that no item is in two groups or
/// started on its own while its group holds it.
#[derive(Debug, Default)]
pub struct Claims(BTreeMap<(String, u64), u64>);

impl Claims {
    /// Claims `primary` and `members` of `repo` for `primary`'s group, all
    /// or none: an item another group took makes membership ambiguous, which
    /// also catches cycles and chains of groups. Claiming the same group
    /// again is a no-op.
    pub fn claim(&mut self, repo: &str, primary: u64, members: &[Member]) -> Result<(), String> {
        let repo = repo.to_ascii_lowercase();
        let items: BTreeSet<u64> = std::iter::once(primary)
            .chain(members.iter().map(Member::number))
            .collect();
        for &item in &items {
            if let Some(&other) = self.0.get(&(repo.clone(), item))
                && other != primary
            {
                return Err(format!(
                    "ambiguous membership: #{item} is also in #{other}'s group"
                ));
            }
        }
        for item in items {
            self.0.insert((repo.clone(), item), primary);
        }
        Ok(())
    }

    /// The group that claimed `item` of `repo`, if one did.
    pub fn holder(&self, repo: &str, item: u64) -> Option<u64> {
        self.0.get(&(repo.to_ascii_lowercase(), item)).copied()
    }
}

/// A checked receipt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Receipt {
    /// Every step published, in these pull requests in order.
    Complete(Vec<u64>),
    /// The first `published` steps published and the rest did not: the
    /// published prefix stands, and the group stays claimed until a new run
    /// of the group resumes at step `next`, restacked on the last published
    /// branch. Its members are never started one by one.
    Partial { published: usize, next: String },
    /// Nothing published.
    Unpublished,
}

const RECEIPT_FIELDS: &[&str] = &["schema", "plan", "publication", "steps"];
const STEP_FIELDS: &[&str] = &["id", "status", "pull", "branch", "base", "commit"];

/// Fields of `object`, all named in `allowed` and none null.
fn fields<'a>(value: &'a Value, allowed: &[&str], what: &str) -> Result<&'a Map<String, Value>> {
    let object = value
        .as_object()
        .with_context(|| format!("{what} is not an object"))?;
    for (key, field) in object {
        ensure!(
            allowed.contains(&key.as_str()),
            "{what} has unknown field {key:?}"
        );
        ensure!(!field.is_null(), "{what} field {key:?} is null");
    }
    Ok(object)
}

fn string<'a>(object: &'a Map<String, Value>, key: &str, what: &str) -> Result<&'a str> {
    object
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .with_context(|| format!("{what} has no {key}"))
}

/// Checks a caller's `receipt` for `group`'s request with `publication`:
/// the same plan and ordered step identities; each step published or not,
/// never one after a step that was not; one pull request with a commit per
/// step for [`Publication::Commits`], or a pull request per step based on the
/// one before for [`Publication::Series`].
pub fn check_receipt(group: &Group, publication: Publication, receipt: &Value) -> Result<Receipt> {
    let object = fields(receipt, RECEIPT_FIELDS, "receipt")?;
    ensure!(
        string(object, "schema", "receipt")? == RECEIPT_SCHEMA,
        "receipt schema is not {RECEIPT_SCHEMA}"
    );
    ensure!(
        string(object, "plan", "receipt")? == group.plan,
        "receipt is for another plan revision than {}",
        group.plan
    );
    ensure!(
        string(object, "publication", "receipt")? == publication.as_str(),
        "receipt publication is not {}",
        publication.as_str()
    );
    let steps = object
        .get("steps")
        .and_then(Value::as_array)
        .context("receipt has no steps")?;
    let ids = group.step_ids();
    ensure!(
        steps.len() == ids.len(),
        "receipt has {} steps for {} requested",
        steps.len(),
        ids.len()
    );
    // Pull request, branch, base and commit of each published step.
    let mut published: Vec<(u64, &str, &str, &str)> = Vec::new();
    let mut stopped = false;
    for (step, id) in steps.iter().zip(&ids) {
        let what = format!("receipt step {id}");
        let step = fields(step, STEP_FIELDS, &what)?;
        let named = string(step, "id", &what)?;
        ensure!(named == id, "{what} is named {named:?}: steps out of order");
        match string(step, "status", &what)? {
            "published" => {
                ensure!(!stopped, "{what} is published after a step that was not");
                let pull = (step.get("pull").and_then(Value::as_u64))
                    .filter(|n| (1..1 << 53).contains(n))
                    .with_context(|| format!("{what} has no pull"))?;
                let commit = string(step, "commit", &what)?;
                ensure!(
                    crate::overlap::oid(commit) && !commit.bytes().any(|b| b.is_ascii_uppercase()),
                    "{what} commit is not a 40-character lowercase commit"
                );
                published.push((
                    pull,
                    string(step, "branch", &what)?,
                    string(step, "base", &what)?,
                    commit,
                ));
            }
            "failed" | "unpublished" => {
                stopped = true;
                for key in ["pull", "branch", "base", "commit"] {
                    ensure!(
                        !step.contains_key(key),
                        "{what} is not published but has {key}"
                    );
                }
            }
            other => bail!("{what} status {other:?} is not published, failed or unpublished"),
        }
    }
    let commits: BTreeSet<&str> = published.iter().map(|p| p.3).collect();
    ensure!(commits.len() == published.len(), "receipt repeats a commit");
    let pulls: BTreeSet<u64> = published.iter().map(|p| p.0).collect();
    ensure!(
        publication == Publication::Commits || pulls.len() == published.len(),
        "receipt series repeats a pull request"
    );
    for pair in published.windows(2) {
        let ((pull, branch, base, _), (next, next_branch, next_base, _)) = (pair[0], pair[1]);
        match publication {
            Publication::Commits => ensure!(
                pull == next && branch == next_branch && base == next_base,
                "receipt publishes its commits in more than one pull request"
            ),
            Publication::Series => ensure!(
                next_base == branch,
                "receipt series step on {next_base} is not based on the step before"
            ),
        }
    }
    Ok(match published.len() {
        0 => Receipt::Unpublished,
        n if n == ids.len() => {
            let mut pulls: Vec<u64> = published.iter().map(|p| p.0).collect();
            pulls.dedup();
            Receipt::Complete(pulls)
        }
        n => Receipt::Partial {
            published: n,
            next: ids[n].clone(),
        },
    })
}

#[cfg(test)]
mod tests;
