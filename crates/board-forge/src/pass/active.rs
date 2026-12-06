//! Duplicate planning suppression, opt-in and read-only. As with [`hold`], only
//! the operator's and the bot's closing PRs hold an issue, so that a visitor
//! cannot starve it; a mere mention must come from its plan's run.
use super::*;

/// The first open closing PR by one of `people`.
pub(super) fn trusted_pull<'f>(facts: &'f Facts, people: &[&str]) -> Option<&'f ClosingPull> {
    facts.pulls.iter().find(|p| is(p.author.as_deref(), people))
}

pub(super) const LINK_PAGES: usize = 3;
pub(super) const LINKS: &str = r#"query($owner: String!, $name: String!, $number: Int!, $cursor: String) {
  repository(owner: $owner, name: $name) { issue(number: $number) {
    lastEditedAt updatedAt
    timelineItems(itemTypes: [CROSS_REFERENCED_EVENT], first: 100, after: $cursor) {
      nodes { ... on CrossReferencedEvent { source { ... on PullRequest {
        number state headRefName author { login } repository { nameWithOwner }
      } } } }
      pageInfo { hasNextPage endCursor }
    }
  } }
}"#;

/// The cross-references [`Scheduler::independent_pull`] reads: newest first,
/// with when and by whom each was made, so that the read stops at the plan, since a
/// pull request opened after it is referenced after it too. Kept apart from
/// [`LINKS`] so that recordings of that query keep their answers.
pub(super) const RECENT_LINKS: &str = r#"query($owner: String!, $name: String!, $number: Int!, $cursor: String) {
  repository(owner: $owner, name: $name) { issue(number: $number) {
    timelineItems(itemTypes: [CROSS_REFERENCED_EVENT], last: 100, before: $cursor) {
      nodes { ... on CrossReferencedEvent { createdAt actor { login } source { ... on PullRequest {
        number state headRefName createdAt author { login } repository { nameWithOwner }
      } } } }
      pageInfo { hasPreviousPage startCursor }
    }
  } }
}"#;

/// The implement run whose `dispatch/implement/agent-run-ID` head `pull` has.
fn implement_run(pull: &Value) -> Option<u64> {
    text(pull, "/headRefName")
        .strip_prefix(IMPLEMENT_BRANCH_PREFIX)
        .and_then(|id| id.parse().ok())
}

/// Whether `pull` is open, by one of `people` and in `repository`.
fn open_by(pull: &Value, people: &[&str], repository: &str) -> bool {
    pull["state"] == "OPEN"
        && is(
            pull.pointer("/author/login").and_then(Value::as_str),
            people,
        )
        && text(pull, "/repository/nameWithOwner").eq_ignore_ascii_case(repository)
}

fn run_pull(pull: &Value, issue: &ItemRef, bot: &str, runs: &BTreeSet<u64>) -> bool {
    open_by(pull, &[bot], &issue.repository)
        && implement_run(pull).is_some_and(|id| runs.contains(&id))
}

/// Whether `pull`, linking a plan's issue, is another implement run's work
/// begun after the plan was written `since` ([`Config::replan_independent_pr`]):
/// open, by one of `people`, in the plan's `work` repository, from a run that
/// is none of the plan's recorded `runs`. One that was open when the plan was
/// written is not: the planner saw it, and may have planned another slice.
fn is_independent(
    pull: &Value,
    (work, people): (&str, &[&str]),
    runs: &BTreeSet<u64>,
    since: OffsetDateTime,
) -> Result<bool> {
    if !open_by(pull, people, work) || implement_run(pull).is_none_or(|id| runs.contains(&id)) {
        return Ok(false);
    }
    let created = OffsetDateTime::parse(text(pull, "/createdAt"), &Rfc3339)
        .context("linked pull request createdAt")?;
    Ok(created > since)
}

impl<C: Rest + Transport> Scheduler<'_, C> {
    /// The URL of the first pull request linking `source` that
    /// [`is_independent`] counts against the plan written `since` for `work`,
    /// with its recorded `runs`. Reads [`RECENT_LINKS`] back to `since`, at
    /// most [`LINK_PAGES`] pages; anyone may add references, so a listing
    /// longer than that finds none rather than holding the plan.
    pub(super) fn independent_pull(
        &self,
        (source, work): (&ItemRef, &str),
        runs: &BTreeSet<u64>,
        since: OffsetDateTime,
    ) -> Result<Option<String>> {
        let (owner, name) = source
            .repository
            .split_once('/')
            .context("issue repository")?;
        let people = self.writers();
        let mut cursor = Value::Null;
        for _ in 0..LINK_PAGES {
            let data = self.kept().graphql(
                RECENT_LINKS,
                json!({
                    "owner": owner, "name": name, "number": source.number, "cursor": cursor
                }),
            )?;
            let links = data
                .pointer("/repository/issue/timelineItems")
                .context("missing cross references")?;
            let mut reached = false;
            for event in links["nodes"]
                .as_array()
                .context("missing cross references")?
            {
                let at = OffsetDateTime::parse(text(event, "/createdAt"), &Rfc3339)
                    .context("cross reference createdAt")?;
                if at <= since {
                    reached = true;
                    continue;
                }
                // A visitor's comment on a trusted pull request references
                // the issue from it too, so the reference must be trusted.
                let pull = &event["source"];
                let actor = event.pointer("/actor/login").and_then(Value::as_str);
                if !is(actor, &people) || !is_independent(pull, (work, &people), runs, since)? {
                    continue;
                }
                let repository = text(pull, "/repository/nameWithOwner");
                let number = pull["number"].as_u64().context("pull request number")?;
                return Ok(Some(format!(
                    "https://{DEFAULT_HOST}/{repository}/pull/{number}"
                )));
            }
            if reached
                || links
                    .pointer("/pageInfo/hasPreviousPage")
                    .and_then(Value::as_bool)
                    == Some(false)
            {
                return Ok(None);
            }
            cursor = links
                .pointer("/pageInfo/startCursor")
                .filter(|v| v.is_string())
                .context("cross references have no cursor")?
                .clone();
        }
        Ok(None)
    }

    pub(super) fn active_hold(&self, rule: &str, held: Hold) -> Step {
        *self
            .report
            .triage_skipped
            .borrow_mut()
            .entry(rule.into())
            .or_default() += 1;
        Step::Hold(held)
    }

    pub(super) fn active_work(
        &self,
        facts: &Facts,
        comments: &[plan::Comment],
    ) -> Result<Option<(&'static str, Hold)>> {
        let writers = self.writers();
        let mut runs = BTreeSet::new();
        let mut research = None;
        let newest = plan::newest_plan(comments, &writers).ok();
        for comment in comments {
            // Apply the normal author/editor/plan validation even to older plans.
            let Ok((plan, from)) = plan::newest_plan(std::slice::from_ref(comment), &writers)
            else {
                continue;
            };
            if plan.repo != facts.issue.repository || plan.item != facts.issue.number {
                continue;
            }
            let id = plan::plan_id(from)?;
            let records = plan::records(comments, &writers, &id);
            if plan.kind == "implement" {
                runs.extend(
                    records
                        .iter()
                        .filter_map(|(_, c)| epics::record_run(&c.body)),
                );
            }
            if plan.kind == "research" {
                let record = records
                    .iter()
                    .max_by_key(|(_, c)| c.changed)
                    .map(|(_, c)| *c);
                let latest = newest.as_ref().is_some_and(|(_, c)| c.url == from.url);
                if (latest || record.is_some())
                    && research
                        .as_ref()
                        .is_none_or(|(old, _, _): &(&plan::Comment, _, _)| {
                            old.changed < from.changed
                        })
                {
                    research = Some((from, record, latest));
                }
            }
        }
        if runs.is_empty() && research.is_none() {
            return Ok(None);
        }
        let (owner, name) = facts
            .issue
            .repository
            .split_once('/')
            .context("issue repository")?;
        let mut cursor = Value::Null;
        let mut edited = None;
        let mut updated = None;
        for page in 0..LINK_PAGES {
            let data = self.kept().graphql(
                LINKS,
                json!({
                    "owner": owner, "name": name, "number": facts.issue.number, "cursor": cursor
                }),
            )?;
            let issue = data.pointer("/repository/issue").context("missing issue")?;
            if page == 0 {
                edited = issue["lastEditedAt"]
                    .as_str()
                    .map(|s| OffsetDateTime::parse(s, &Rfc3339))
                    .transpose()?;
                updated = issue["updatedAt"]
                    .as_str()
                    .map(|s| OffsetDateTime::parse(s, &Rfc3339))
                    .transpose()?;
            }
            let links = &issue["timelineItems"];
            for event in links["nodes"]
                .as_array()
                .context("missing cross references")?
            {
                let pull = &event["source"];
                if run_pull(pull, &facts.issue, &self.config.bot, &runs) {
                    let number = pull["number"].as_u64().context("pull request number")?;
                    let why = format!("pull request {}#{number} is open", facts.issue.repository);
                    return Ok(Some(("pull-request", Hold::new(HoldKind::PrOpen, why))));
                }
            }
            if links
                .pointer("/pageInfo/hasNextPage")
                .and_then(Value::as_bool)
                == Some(false)
            {
                break;
            }
            ensure!(
                page + 1 < LINK_PAGES,
                "cross references exceed {LINK_PAGES} pages"
            );
            cursor = links
                .pointer("/pageInfo/endCursor")
                .filter(|v| v.is_string())
                .context("cross references have no cursor")?
                .clone();
        }
        let Some((from, record, latest)) = research else {
            return Ok(None);
        };
        let mut since = from.changed;
        if let Some(record) = record {
            since = since.max(record.changed);
            if let Some(link) = crate::runs::receipt_link(&record.body) {
                let (repo, id) = crate::runs::caller_link(link, &self.config.callers())?;
                let url = format!("{API_ROOT}repos/{repo}/actions/runs/{id}");
                let run = self.kept().get(&url, None)?;
                ensure!(run.status == 200, "research run: HTTP {}", run.status);
                if ACTIVE_RUNS.contains(&text(&run.body, "/status")) {
                    return Ok(Some((
                        "research",
                        Hold::new(
                            HoldKind::InFlight,
                            format!("research run {id} is answering this issue"),
                        ),
                    )));
                }
                since = since.max(OffsetDateTime::parse(
                    text(&run.body, "/updated_at"),
                    &Rfc3339,
                )?);
            }
        } else if !latest {
            return Ok(None);
        }
        // An accepted implementation of the findings is new work, not another
        // triage of the research request, once the research run above has
        // ended. Its own run/PR guards still apply.
        if newest
            .as_ref()
            .is_some_and(|(plan, c)| plan.kind == "implement" && c.changed > from.changed)
        {
            return Ok(None);
        }
        if research_changed([edited, updated], comments, &self.config.bot, since) {
            return Ok(None);
        }
        Ok(Some((
            "research",
            Hold::new(
                HoldKind::TriageCooldown,
                "its research plan or run answers this issue; triaged again once the issue changes after it",
            ),
        )))
    }
}

/// Whether the issue changed after `since`: its body edit or latest update
/// time, or a comment someone other than the bot wrote or edited. A later
/// bot comment counts too, as the latest update time alone cannot tell it
/// from a label, title or state change made before it.
fn research_changed(
    [edited, updated]: [Option<OffsetDateTime>; 2],
    comments: &[plan::Comment],
    bot: &str,
    since: OffsetDateTime,
) -> bool {
    [edited, updated].into_iter().flatten().any(|at| at > since)
        || comments.iter().any(|c| {
            (!is(c.author.as_deref(), &[bot])
                || c.editor
                    .as_deref()
                    .is_some_and(|editor| !editor.eq_ignore_ascii_case(bot)))
                && c.changed > since
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn research_waits_for_changed_inputs_not_its_own_answer() {
        let since = OffsetDateTime::UNIX_EPOCH;
        let later = since + time::Duration::hours(1);
        // The bot's answer, written by the run `since` covers, is no change.
        for (edited, updated, (author, editor, changed), expected) in [
            (None, None, ("bot", None, since), false),
            (None, Some(since), ("bot", None, since), false),
            (Some(later), Some(later), ("bot", None, since), true),
            (None, Some(later), ("operator", None, later), true),
            (None, Some(later), ("bot", Some("operator"), later), true),
            // A label, title or state update alone.
            (None, Some(later), ("bot", None, since), true),
            // Such an update, then a bot comment that is the latest update:
            // the one timestamp left cannot rule the first out.
            (None, Some(later), ("bot", None, later), true),
        ] {
            let comment = plan::Comment {
                url: String::new(),
                body: String::new(),
                author: Some(author.into()),
                edited: editor.is_some(),
                editor: editor.map(str::to_owned),
                created: changed,
                changed,
            };
            assert_eq!(
                research_changed([edited, updated], &[comment], "bot", since),
                expected,
                "{edited:?} {updated:?} {author} {editor:?} {changed}"
            );
        }
    }

    #[test]
    fn independent_pulls_are_trusted_foreign_runs_after_the_plan() {
        let since = OffsetDateTime::parse("2026-11-10T08:10:18Z", &Rfc3339).unwrap();
        let (after, before) = ("2026-11-10T08:19:51Z", "2026-11-10T08:00:00Z");
        let foreign = "dispatch/implement/agent-run-43";
        for (author, branch, state, repo, created, expected) in [
            ("bot", foreign, "OPEN", "example/work", after, true),
            ("operator", foreign, "OPEN", "example/work", after, true),
            // The plan's own recorded run.
            (
                "bot",
                "dispatch/implement/agent-run-42",
                "OPEN",
                "example/work",
                after,
                false,
            ),
            // Open when the plan was written, or at the same instant.
            ("bot", foreign, "OPEN", "example/work", before, false),
            (
                "bot",
                foreign,
                "OPEN",
                "example/work",
                "2026-11-10T08:10:18Z",
                false,
            ),
            (
                "someone-else",
                foreign,
                "OPEN",
                "example/work",
                after,
                false,
            ),
            ("bot", foreign, "CLOSED", "example/work", after, false),
            ("bot", foreign, "MERGED", "example/work", after, false),
            ("bot", foreign, "OPEN", "example/issues", after, false),
            ("bot", "dispatch/445", "OPEN", "example/work", after, false),
        ] {
            let pull = json!({"author": {"login": author}, "headRefName": branch,
                "state": state, "repository": {"nameWithOwner": repo}, "createdAt": created});
            let found = is_independent(
                &pull,
                ("example/work", &["operator", "bot"]),
                &BTreeSet::from([42]),
                since,
            );
            assert_eq!(found.unwrap(), expected, "{pull}");
        }
        // A candidate whose creation cannot be read is an error, which holds.
        let pull = json!({"author": {"login": "bot"}, "headRefName": foreign,
            "state": "OPEN", "repository": {"nameWithOwner": "example/work"}});
        let people: &[&str] = &["bot"];
        assert!(is_independent(&pull, ("example/work", people), &BTreeSet::new(), since).is_err());
    }

    #[test]
    fn linked_drafts_require_the_issues_plan_run() {
        let issue = ItemRef {
            host: DEFAULT_HOST.into(),
            repository: "example/work".into(),
            number: 7,
        };
        for (author, branch, state, repo, expected) in [
            (
                "bot",
                "dispatch/implement/agent-run-42",
                "OPEN",
                "example/work",
                true,
            ),
            (
                "someone-else",
                "dispatch/implement/agent-run-42",
                "OPEN",
                "example/work",
                false,
            ),
            (
                "bot",
                "dispatch/implement/agent-run-43",
                "OPEN",
                "example/work",
                false,
            ),
            (
                "bot",
                "dispatch/implement/agent-run-42",
                "CLOSED",
                "example/work",
                false,
            ),
            (
                "bot",
                "dispatch/implement/agent-run-42",
                "MERGED",
                "example/work",
                false,
            ),
            (
                "bot",
                "dispatch/implement/agent-run-42",
                "OPEN",
                "other/work",
                false,
            ),
        ] {
            for draft in [false, true] {
                let pull = json!({"author": {"login": author}, "headRefName": branch,
                    "state": state, "repository": {"nameWithOwner": repo}, "isDraft": draft});
                assert_eq!(
                    run_pull(&pull, &issue, "bot", &BTreeSet::from([42])),
                    expected,
                    "{pull}"
                );
            }
        }
    }
}
