//! A start outside the pass, by `agent-board dispatch --config`
//! (docs/job-plans.md#the-boards-limits), weighed by the pass's own rules
//! before anything is posted or sent: the room [`lease::admit`] finds under
//! `wip` and pacing, a run GitHub would replace, and work under way on the
//! issue ([`under_way`], [`fix_in_flight`]). A read that fails is an error,
//! never room.
use super::*;

/// The run statuses in which GitHub replaces a run of the same concurrency
/// group with a newer one, and its inputs with it.
const REPLACED: &[&str] = &["queued", "pending"];

/// A start to weigh: the plan's issue, an optional linked issue, and the
/// run's item, kind and pool. A work target is not necessarily an issue.
pub struct Start<'a> {
    pub issue: &'a ItemRef,
    pub linked_issue: Option<&'a ItemRef>,
    pub item: &'a ItemRef,
    pub kind: &'a str,
    pub pool: &'a str,
}

/// [`run_title`] of `title`, past the `[NAME] ` an experiment's run may
/// start with.
fn titled(title: &str) -> Option<(&str, &str, u64)> {
    run_title(title).or_else(|| {
        let (_, rest) = title.strip_prefix('[')?.split_once("] ")?;
        run_title(rest)
    })
}

/// Why `config`'s board has no room for `start` on `target` at `now`, or
/// `None` where the pass would admit it.
pub fn refusal<C: Rest + Transport>(
    client: &C,
    config: &Config,
    target: &Target,
    start: &Start,
    now: OffsetDateTime,
) -> Result<Option<String>> {
    lease::check_target(config, target, start.pool)?;
    let found = match config.leases {
        true => lease::read(client, &config.dispatch_repo, now).context("reading the leases")?,
        false => Vec::new(),
    };
    let request = lease::Request {
        pool: start.pool,
        item: start.item,
        run: 0,
        overridden: false,
    };
    let room = match lease::capacity(client, config, &request, &found, now)
        .context("reading the room under wip and pacing")?
    {
        Ok(room) => room,
        Err(why) => return Ok(Some(why)),
    };
    if let Some(why) = room.full(config, start.pool) {
        return Ok(Some(why));
    }
    let mut busy = BTreeMap::new();
    for run in &room.listed {
        let Some((kind, repo, number)) = titled(text(run, "/display_title")) else {
            continue;
        };
        let url = text(run, "/html_url");
        let status = text(run, "/status");
        if REPLACED.contains(&status)
            && kind == start.kind
            && repo.eq_ignore_ascii_case(&start.item.repository)
            && number == start.item.number
        {
            return Ok(Some(format!(
                "a {kind} run of {} is {status}, {url}; GitHub would replace it, and its brief with it",
                start.item.display()
            )));
        }
        if run["id"]
            .as_u64()
            .is_some_and(|id| room.unleased.contains(&id))
        {
            busy.entry(format!("{repo}#{number}").to_ascii_lowercase())
                .or_insert_with(|| url.to_owned());
        }
    }
    let leased: Vec<lease::Held> = (found.into_iter())
        .filter(|f| f.ended.is_none())
        .filter_map(|f| f.held)
        .collect();
    lease::busy(&leased, &mut busy)?;
    let fix = start.kind == "fix";
    if fix && let Some(held) = fix_in_flight(start.item, &busy) {
        return Ok(Some(held.reason));
    }
    let people = [config.operator.as_str(), config.bot.as_str()];
    for issue in std::iter::once(start.issue).chain(start.linked_issue) {
        if let Some(why) = issue_refusal(client, issue, fix.then_some(start.item), &busy, &people)?
        {
            return Ok(Some(why));
        }
    }
    // A staged plan may use the source issue's number in an issues-off fork.
    // That identity can match a run or lease, but has no issue facts to read.
    if !fix && start.item != start.issue {
        return Ok(fix_in_flight(start.item, &busy).map(|held| held.reason));
    }
    Ok(None)
}

fn issue_refusal(
    client: &impl Transport,
    issue: &ItemRef,
    fixing: Option<&ItemRef>,
    busy: &BTreeMap<String, String>,
    people: &[&str],
) -> Result<Option<String>> {
    let (mut facts, hit_page_limit) = facts(client, issue)?;
    // A fix plan's own pull request is the work it continues.
    if let Some(pull) = fixing {
        facts.pulls.retain(|p| {
            !(p.number == pull.number && p.repository.eq_ignore_ascii_case(&pull.repository))
        });
    }
    if let Some(pull) = active::trusted_pull(&facts, people) {
        return Ok(Some(format!(
            "pull request https://{DEFAULT_HOST}/{}/pull/{} is open for {}",
            pull.repository,
            pull.number,
            issue.display()
        )));
    }
    if hit_page_limit {
        return Ok(Some(format!(
            "{}: its pull requests could not all be read within the {PULL_PAGES}-page limit",
            issue.display()
        )));
    }
    if let Some(held) = under_way(&facts, busy, people) {
        return Ok(Some(format!("{}: {}", issue.display(), held.reason)));
    }
    Ok(None)
}

/// `issue` as the pass reads a candidate ([`ISSUE_QUERY`]).
fn facts(client: &impl Transport, issue: &ItemRef) -> Result<(Facts, bool)> {
    let (owner, name) = issue.repository.split_once('/').context("repository")?;
    let data = client
        .graphql(
            &format!("{ISSUE_QUERY}{FACTS}"),
            json!({"owner": owner, "name": name, "number": issue.number}),
        )
        .with_context(|| format!("reading {}", issue.display()))?;
    let node = data
        .pointer("/repository/issue")
        .filter(|n| n.is_object())
        .with_context(|| format!("{} is not an issue", issue.display()))?;
    let mut facts =
        Facts::from_node(node).with_context(|| format!("reading {}", issue.display()))?;
    let hit_page_limit = !facts.pulls_complete
        && complete_pulls(client, &mut facts)
            .with_context(|| format!("reading the pull requests of {}", issue.display()))?;
    Ok((facts, hit_page_limit))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_with_and_without_an_experiment_prefix() {
        for (title, expected) in [
            ("implement o/r#4 (claude)", Some(("implement", "o/r", 4))),
            (
                "[acp-experiment] fix o/r#5 (claude)",
                Some(("fix", "o/r", 5)),
            ),
            (
                "implement o/r#6 (claude) [acp-experiment]",
                Some(("implement", "o/r", 6)),
            ),
            ("[acp-experiment]implement o/r#4", None),
            ("[x] [y] implement o/r#4", None),
            ("pass", None),
        ] {
            assert_eq!(titled(title), expected, "{title}");
        }
    }
}
