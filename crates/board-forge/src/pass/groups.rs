//! `memberGroups` (agent-board#1082, docs/job-plans.md#multi-item-plans): a
//! preview of the [`group`] an accepted implement plan with `members`
//! would start, in place of the generic hold such a plan gets. It claims
//! the group's items for the pass, reads every member fresh, and holds the
//! plan with the verdict: refused, deferred, unreadable, or ready and held
//! on [`group::CALLER_DEPENDENCY`]. It writes nothing and never starts a
//! run, so admission, parked work, dependencies, caps, pacing and review
//! stay with the ordinary start it does not reach.
use super::*;
use crate::group::{self, Observed, PullRead, Verdict};

/// A pull member's identity and the labels that park it.
pub(super) const MEMBER_PULL_QUERY: &str = r#"query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) { pullRequest(number: $number) {
    number state isCrossRepository headRefName headRefOid baseRefName author { login }
    headRepositoryOwner { login } headRepository { nameWithOwner } baseRepository { nameWithOwner }
    labels(first: 100) { nodes { name } pageInfo { hasNextPage } }
  } }
}"#;

impl<C: Rest + Transport> Scheduler<'_, C> {
    /// The hold of `issue`, whose accepted plan `id` names members, with
    /// its group's verdict. Every member is read even after one fails, so
    /// the verdict names the decisive problem ([`group::validate`]).
    pub(super) fn member_group(
        &self,
        (issue, id, plan): (&ItemRef, &str, &plan::JobPlan),
        board: &BoardRead,
        busy: &BTreeMap<String, String>,
    ) -> Hold {
        let refused =
            |why: String| Hold::new(HoldKind::NeedsOperator, format!("plan {id}'s group: {why}"));
        if !plan.repo.eq_ignore_ascii_case(&issue.repository) || plan.item != issue.number {
            return refused("a group's plan names its own issue as its item".into());
        }
        let claimed = (self.groups.borrow_mut()).claim(&plan.repo, plan.item, &plan.members);
        if let Err(why) = claimed {
            return refused(why);
        }
        let observed: Vec<Observed> = (plan.members.iter())
            .map(|member| self.observe(issue, plan, member, board, busy))
            .collect();
        match group::validate(plan, id, &observed) {
            Verdict::Refused(why) => refused(why),
            Verdict::Deferred(why) => Hold::new(
                HoldKind::WaitingOn,
                format!("plan {id}'s group waits: {why}"),
            ),
            Verdict::Unreadable(why) => Hold::new(
                HoldKind::Unreadable,
                format!("plan {id}'s group waits: {why}"),
            ),
            Verdict::Ready(ready) => {
                // No caller capability exists to configure, so there is no
                // request ([`group::Group::request`]).
                let steps = ready.step_ids().join(", ");
                let why = group::CALLER_DEPENDENCY;
                Hold::new(
                    HoldKind::NeedsOperator,
                    format!("plan {id}'s group {steps} is ready; {why}"),
                )
            }
        }
    }

    /// What member `member` of `issue`'s plan is now.
    fn observe(
        &self,
        issue: &ItemRef,
        plan: &plan::JobPlan,
        member: &plan::Member,
        board: &BoardRead,
        busy: &BTreeMap<String, String>,
    ) -> Observed {
        let n = member.number();
        let item = ItemRef {
            number: n,
            ..issue.clone()
        };
        if let Some(run) = busy.get(&key(&item)) {
            return Observed::Held(n, format!("a run is in flight, {run}"));
        }
        match member {
            plan::Member::Issue(_) => self.observe_issue(&item, plan, board),
            plan::Member::Pull { .. } => self.observe_pull(&item),
        }
        .unwrap_or_else(|error| Observed::Unreadable(n, format!("{error:#}")))
    }

    /// Issue member `item`: its own holds, but not its open pull requests
    /// the group supersedes, then its newest accepted plan, not yet
    /// dispatched.
    fn observe_issue(
        &self,
        item: &ItemRef,
        plan: &plan::JobPlan,
        board: &BoardRead,
    ) -> Result<Observed> {
        let n = item.number;
        let writers = self.writers();
        let mut facts = match self.facts(item, board) {
            Ok(facts) => facts,
            Err(error) if format!("{error:#}").contains(NOT_FOUND) && self.pull_request(item) => {
                let why = "is named an issue but is a pull request".into();
                return Ok(Observed::Refused(n, why));
            }
            Err(error) => return Err(error),
        };
        let superseded: BTreeSet<u64> = (plan.members.iter())
            .filter(|m| matches!(m, plan::Member::Pull { .. }))
            .map(plan::Member::number)
            .collect();
        facts.pulls.retain(|p| {
            !(superseded.contains(&p.number)
                && p.repository.eq_ignore_ascii_case(&plan.repo)
                && is(p.author.as_deref(), &[&self.config.bot]))
        });
        let no_runs = BTreeMap::new();
        if let Some(held) =
            hold(&facts, &no_runs, &writers).or_else(|| self.assignment_hold(&facts))
        {
            return Ok(Observed::Held(n, held.reason));
        }
        let comments = plan::issue_comments(&self.client, item)?;
        let (own, from) = match plan::newest_plan_with_members(&comments, &writers) {
            Ok(found) => found,
            Err(error) => {
                let why = format!("has no accepted plan of its own: {error:#}");
                return Ok(Observed::Refused(n, why));
            }
        };
        let id = plan::plan_id(from)?;
        if !batch::held(&self.client, &comments, &writers, &id, item)?.is_empty() {
            return Ok(Observed::Held(
                n,
                format!("its plan {id} was dispatched already"),
            ));
        }
        Ok(Observed::Issue {
            number: n,
            plan: Box::new(own),
            id,
        })
    }

    /// Pull member `item`, as GitHub has it now.
    fn observe_pull(&self, item: &ItemRef) -> Result<Observed> {
        let n = item.number;
        let (owner, name) = overlap::owner_name(item)?;
        let variables = json!({"owner": owner, "name": name, "number": n});
        // GitHub answers an issue's or a missing number with NOT_FOUND.
        let data = match self.client.graphql(MEMBER_PULL_QUERY, variables) {
            Err(error) if format!("{error:#}").contains(NOT_FOUND) => Value::Null,
            read => read?,
        };
        let pull = &data["repository"]["pullRequest"];
        if pull.is_null() {
            return Ok(Observed::Refused(n, "is not a pull request".into()));
        }
        let labels = pull.pointer("/labels/nodes").and_then(Value::as_array);
        let (Some(labels), Some(false)) =
            (labels, pull["labels"]["pageInfo"]["hasNextPage"].as_bool())
        else {
            bail!("its labels could not all be read");
        };
        if let Some(label) = [poll::HOLD_LABEL, NEEDS_HUMAN].into_iter().find(|l| {
            labels
                .iter()
                .any(|n| text(n, "/name").eq_ignore_ascii_case(l))
        }) {
            return Ok(Observed::Held(n, format!("it is labelled {label}")));
        }
        ensure!(
            matches!(text(pull, "/state"), "OPEN" | "CLOSED" | "MERGED"),
            "its state could not be read"
        );
        Ok(Observed::Pull(PullRead {
            number: n,
            open: text(pull, "/state") == "OPEN",
            bot: poll::is_harness(pull, &self.config.poll(None)),
            head_repository: text(pull, "/headRepository/nameWithOwner").into(),
            branch: text(pull, "/headRefName").into(),
            head: text(pull, "/headRefOid").into(),
            base_repository: text(pull, "/baseRepository/nameWithOwner").into(),
            base: text(pull, "/baseRefName").into(),
        }))
    }

    /// The group that holds `issue`, whose own plan has no members, if a
    /// group this pass claimed it: it is never started on its own.
    pub(super) fn grouped_hold(&self, issue: &ItemRef) -> Option<Hold> {
        let primary = self
            .groups
            .borrow()
            .holder(&issue.repository, issue.number)?;
        (primary != issue.number).then(|| {
            let why = format!(
                "it is a member of {}#{primary}'s group, not started on its own",
                issue.repository
            );
            Hold::new(HoldKind::WaitingOn, why)
        })
    }
}
