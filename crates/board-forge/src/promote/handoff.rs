//! First-party publication evidence, not authority recovered from prose.
use super::*;
use crate::github::ReadTransportExhausted;
use crate::pass::{ClosingPull, Facts, Promotion};
use serde::{Deserialize, Serialize};

pub(super) const SCHEMA: &str = "agent-board/promoted/v1";
pub(crate) const FENCE: &str = "agent-board-promoted";
pub(crate) const STATUS: &str = "<!-- agent-board-promote-status -->";

/// Marks the bot's comment saying on fork PR `repo#n`'s source issue, which
/// several slices' fork PRs may share, that its work approved at `approved`
/// moves to upstream PR `upstream` (`OWNER/REPO#N`) under
/// `promote.followUpstream` (agent-board#1205). It only keeps a retry from
/// posting it twice: the receipt's [`Record::handed_over`] is the hand-over.
pub(crate) fn handover_marker(repo: &str, n: u64, upstream: &str, approved: &str) -> String {
    format!("<!-- agent-board-followed-upstream {repo}#{n} {upstream} {approved} -->")
}

/// Whether one of the bot's `comments`, by its REST login, carries `marker`.
pub(crate) fn posted(bot: &str, marker: &str, comments: &[Value]) -> bool {
    comments.iter().any(|c| {
        c["user"]["login"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case(bot))
            && c["body"].as_str().is_some_and(|b| b.contains(marker))
    })
}

/// The approved head that a rewritten publication's branch was cut for
/// ([`rewrite::branch`]); it stays when a repaired head is published again.
pub(crate) fn promoted_head(branch: &str) -> Option<&str> {
    branch
        .strip_prefix(&rewrite::branch(""))
        .filter(|head| oid(head))
}

/// A confirmed publication: what the pass hands off, and what a publication
/// retry skips or updates without rebuilding the published head.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    pub(super) schema: String,
    pub(super) fork_repository: String,
    pub(super) fork_pr: u64,
    pub(super) approved_oid: String,
    pub(super) published_oid: String,
    pub(super) published_branch: String,
    pub(super) upstream_repository: String,
    pub(super) upstream_pr: u64,
    pub(super) source_repository: String,
    pub(super) source_issue: u64,
    pub(super) completes_source: bool,
    /// The published commits and the upstream commit they sit on; absent on
    /// older receipts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) cut: Option<rewrite::Cut>,
    /// Stage 2 handed the fork PR over to the upstream PR under
    /// `promote.followUpstream` (agent-board#1205): that PR's own rounds move
    /// its head on `published_branch`, and publication no longer follows the
    /// fork PR. Only this authenticated record says so, never a comment or
    /// who closed the fork PR.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) handed_over: bool,
}

/// The issues of `repo` that `body` closes or is part of.
fn linked(repo: &str, body: &str) -> Vec<u64> {
    referenced_numbers(body)
        .into_iter()
        .filter(|n| crate::stack::closes(body, repo, *n) || crate::stack::part_of(body, repo, *n))
        .collect()
}

pub(crate) fn source(repo: &str, pull: &Value) -> Result<u64> {
    let body = pull["body"].as_str().context("missing source linkage")?;
    let issues = linked(repo, body);
    ensure!(
        issues.len() == 1,
        "handoff needs one deterministic source issue"
    );
    Ok(issues[0])
}

pub(super) fn success(
    repo: &str,
    pull: &Value,
    publication: &Value,
    upstream: &str,
    n: u64,
    cut: Option<&rewrite::Cut>,
) -> Result<String> {
    let head = pull["head"]["sha"]
        .as_str()
        .context("missing approved head")?;
    let record = Record {
        schema: SCHEMA.into(),
        fork_repository: repo.into(),
        fork_pr: pull["number"].as_u64().context("missing fork number")?,
        approved_oid: head.into(),
        published_oid: publication["head"]["sha"]
            .as_str()
            .context("missing published head")?
            .into(),
        published_branch: publication["head"]["ref"]
            .as_str()
            .context("missing published branch")?
            .into(),
        upstream_repository: upstream.into(),
        upstream_pr: n,
        source_repository: repo.into(),
        source_issue: source(repo, pull)?,
        completes_source: crate::stack::closes(
            pull["body"].as_str().context("missing source linkage")?,
            repo,
            source(repo, pull)?,
        ),
        cut: cut.cloned(),
        handed_over: false,
    };
    Ok(format!(
        "Published approved head {head} as https://github.com/{upstream}/pull/{n}. The fork PR keeps its repair route unless the poll hands work upstream. Only after that hand-over may the poll close the fork draft.\n\n{STATUS}\n\n```{FENCE}\n{}\n```",
        serde_json::to_string_pretty(&record)?
    ))
}

/// The upstream PR's URL, which the receipt's text also links: GitHub then
/// lists the fork PR among that PR's cross-references ([`publishes`]).
fn upstream_url(record: &Record) -> String {
    format!(
        "https://{}/{}/pull/{}",
        crate::github::DEFAULT_HOST,
        record.upstream_repository,
        record.upstream_pr
    )
}

#[cfg(test)]
pub(crate) fn enrich(
    client: &(impl Rest + Transport),
    config: &Config,
    items: &mut BTreeMap<String, Facts>,
) -> Result<Vec<String>> {
    enrich_with_deferred(client, config, items, &mut Deferred::default())
}

/// Fork PRs that ran out of transport retries, with their known source keys.
#[derive(Default)]
pub(crate) struct Deferred(BTreeMap<(String, u64), BTreeSet<String>>);

impl Deferred {
    /// A board snapshot can be older than a handoff failure during a recheck.
    pub(crate) fn mark_unknown(&self, items: &mut BTreeMap<String, Facts>) {
        for at in self.0.values().flatten() {
            if let Some(facts) = items.get_mut(at) {
                facts.promotion = Some(Promotion::Unknown);
            }
        }
    }
}

/// Enrich the existing per-pass facts. No new client or mutation path.
/// Invalid evidence refuses only that PR, never authorizes a promotion, and
/// holds its source for the supervisor. Per-PR transport exhaustion with
/// `retryTransport` holds the source without stopping the rest of the pass.
pub(crate) fn enrich_with_deferred(
    client: &(impl Rest + Transport),
    config: &Config,
    items: &mut BTreeMap<String, Facts>,
    deferred: &mut Deferred,
) -> Result<Vec<String>> {
    let mut skipped = Vec::new();
    match enrich_within(client, config, items, deferred, &mut skipped) {
        Err(error) if crate::pass::budget_spent(&error) => {
            // Discard even earlier repositories' conclusions: an interrupted
            // read must not turn an unverified handoff into an absent one.
            if let Some(settings) = &config.promote {
                for facts in items.values_mut().filter(|facts| {
                    settings
                        .forks
                        .keys()
                        .any(|repo| repo.eq_ignore_ascii_case(&facts.issue.repository))
                }) {
                    facts.promotion = Some(Promotion::Unknown);
                }
            }
            skipped.push("promotion handoff deferred: budget".into());
        }
        result => result?,
    }
    skipped.sort();
    Ok(skipped)
}

fn enrich_within(
    client: &(impl Rest + Transport),
    config: &Config,
    items: &mut BTreeMap<String, Facts>,
    deferred: &mut Deferred,
    skipped: &mut Vec<String>,
) -> Result<()> {
    let mut unknown = BTreeSet::new();
    let Some(settings) = config.promote.as_ref().filter(|_| enabled(config)) else {
        return Ok(());
    };
    for (repo, target) in &settings.forks {
        if !items
            .values()
            .any(|f| f.open && f.issue.repository.eq_ignore_ascii_case(repo))
        {
            continue;
        }
        let metadata = get(client, &format!("repos/{repo}"))?;
        repository(&metadata, repo)?;
        ensure!(
            observed_network(&metadata, &target.upstream)?,
            "handoff fork-network mismatch"
        );
        // Source timelines retain historical cross-references after fork
        // closure or body edits. Bound relevant evidence, not the fork's entire
        // PR history; an incomplete source timeline still fails closed.
        let mut candidates: BTreeMap<u64, BTreeSet<String>> = BTreeMap::new();
        for facts in items
            .values()
            .filter(|f| f.open && f.issue.repository.eq_ignore_ascii_case(repo))
        {
            for event in pages(
                client,
                &format!("repos/{repo}/issues/{}/timeline", facts.issue.number),
            )? {
                let issue = &event["source"]["issue"];
                if event["event"] != "cross-referenced" || !issue["pull_request"].is_object() {
                    continue;
                }
                let url = issue["html_url"]
                    .as_str()
                    .context("missing handoff cross-reference URL")?;
                let at = crate::parse_github_item(url, None, crate::github::DEFAULT_HOST)?;
                if at.repository.eq_ignore_ascii_case(repo) {
                    candidates
                        .entry(at.number)
                        .or_default()
                        .insert(crate::pass::key(&facts.issue));
                }
            }
        }
        let mut claims: BTreeMap<String, Vec<(u64, Promotion)>> = BTreeMap::new();
        for (n, linked) in candidates {
            let pr = (repo.to_ascii_lowercase(), n);
            if let Some(affected) = deferred.0.get_mut(&pr) {
                affected.extend(linked);
                continue;
            }
            let mut affected = linked;
            match enrich_pull(client, config, repo, target, n, items, &mut affected) {
                Ok(Some((at, promotion))) => claims.entry(at).or_default().push((n, promotion)),
                Ok(None) => {}
                // The shared GitHub client has already retried this read within
                // its deadline. Don't retry the whole PR or treat it as absent.
                Err(error) if config.retry_transport && error.is::<ReadTransportExhausted>() => {
                    deferred.0.insert(pr, affected);
                    skipped.push(format!("promotion handoff deferred: {repo}#{n}: {error:#}"));
                }
                Err(error) if error.is::<ReadFailure>() || crate::pass::budget_spent(&error) => {
                    return Err(error);
                }
                Err(error) => {
                    unknown.extend(affected);
                    skipped.push(notice(repo, n, &format!("{error:#}")));
                }
            }
        }
        for (at, mut promotions) in claims {
            if promotions.len() > 1 {
                unknown.insert(at);
                for (n, _) in promotions {
                    skipped.push(notice(repo, n, "conflicting handoff fork PRs"));
                }
            } else if let Some((_, promotion)) = promotions.pop()
                && let Some(facts) = items.get_mut(&at)
            {
                facts.promotion = Some(promotion);
            }
        }
    }
    for at in unknown {
        if let Some(facts) = items.get_mut(&at) {
            facts.promotion = Some(Promotion::Unknown);
        }
    }
    deferred.mark_unknown(items);
    Ok(())
}

fn notice(repo: &str, n: u64, reason: &str) -> String {
    format!("needs-supervisor: promotion handoff {repo}#{n}: {reason}; skipped")
}

// Keep request failures distinguishable from invalid per-PR evidence, including
// requests made inside receipt authentication. Hard API failures still
// refuse the board read.
#[derive(Debug)]
struct ReadFailure;

impl std::fmt::Display for ReadFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("reading handoff API")
    }
}

impl std::error::Error for ReadFailure {}

struct HandoffRead<'a, T>(&'a T);

impl<T: Rest> Rest for HandoffRead<'_, T> {
    fn send(&self, _: &str, _: &str, _: &Value) -> Result<(u16, Value)> {
        anyhow::bail!("handoff enrichment is read-only")
    }

    fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<crate::poll::RestResponse> {
        let response = self.0.get(url, validator).context(ReadFailure)?;
        if response.status != 200 {
            return Err(anyhow::anyhow!("GET {url}: HTTP {}", response.status))
                .context(ReadFailure);
        }
        Ok(response)
    }
}

impl<T: Transport> Transport for HandoffRead<'_, T> {
    fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        self.0.graphql(query, variables).context(ReadFailure)
    }
}

fn enrich_pull(
    client: &(impl Rest + Transport),
    config: &Config,
    repo: &str,
    target: &crate::pass::promote::Fork,
    n: u64,
    items: &BTreeMap<String, Facts>,
    affected: &mut BTreeSet<String>,
) -> Result<Option<(String, Promotion)>> {
    let client = &HandoffRead(client);
    let pull = get(client, &format!("repos/{repo}/pulls/{n}"))?;
    ensure!(pull["number"] == n, "handoff fork number mismatch");
    if !pull["user"]["login"]
        .as_str()
        .is_some_and(|s| s.eq_ignore_ascii_case(&config.bot))
    {
        return Ok(None);
    }
    // GitHub represents an absent description as null. It is no
    // source linkage, not a failure to read the board.
    if let Ok(issue) = source(repo, &pull) {
        affected.insert(crate::pass::key(&crate::parse_github_item(
            &format!("{repo}#{issue}"),
            None,
            crate::github::DEFAULT_HOST,
        )?));
    }
    let n = pull["number"]
        .as_u64()
        .filter(|n| *n > 0)
        .context("invalid handoff fork PR")?;
    let comments = pages(client, &format!("repos/{repo}/issues/{n}/comments"))?;
    let receipts: Vec<_> = comments
        .iter()
        .filter(|c| {
            c["user"]["login"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(&config.bot))
                && c["body"]
                    .as_str()
                    .is_some_and(|b| b.contains(STATUS) || b.contains(FENCE))
        })
        .collect();
    // Timeline candidates remain relevant even after a body edit
    // removes its links. Receipt content selects verification, never
    // authority.
    ensure!(receipts.len() <= 1, "duplicate handoff records");
    // Authenticate and decode a surviving receipt before looking up
    // the live body's source. Retargeting that body off-board must
    // not erase the original issue's handoff from the pass.
    let record = receipts
        .first()
        .map(|receipt| read_record(client, &config.bot, repo, n, receipt, comments.len()))
        .transpose()?;
    if let Some(record) = &record {
        let at = crate::parse_github_item(
            &format!("{}#{}", record.source_repository, record.source_issue),
            None,
            crate::github::DEFAULT_HOST,
        )?;
        affected.insert(crate::pass::key(&at));
    }
    // Abandoned attempts have no publication evidence. A first-party
    // pending/legacy marker above must still verify or fail closed.
    if record.is_none() && pull["state"] == "closed" {
        return Ok(None);
    }
    let issue = source(repo, &pull)?;
    if let Some(record) = &record {
        verify_record(repo, target, &pull, record)?;
        ensure!(
            pull["head"]["sha"] == record.approved_oid || pull["state"] == "open",
            "handoff identity mismatch"
        );
    }
    let at = crate::parse_github_item(
        &format!("{repo}#{issue}"),
        None,
        crate::github::DEFAULT_HOST,
    )?;
    let at = crate::pass::key(&at);
    let Some(facts) = items.get(&at) else {
        return Ok(None);
    };
    if !facts.open {
        return Ok(None);
    }
    repository(&pull["base"]["repo"], repo)?;
    let Some(record) = record else {
        ensure!(pull["state"] == "open", "closed fork has no handoff record");
        return Ok(Some((
            at,
            Promotion::Open(ClosingPull {
                number: n,
                repository: repo.into(),
                author: Some(config.bot.clone()),
                updated: None,
            }),
        )));
    };
    // A repair does not inherit the old head's approval or completion credit.
    // Keep the source active until the repaired head is published again.
    if pull["head"]["sha"] != record.approved_oid {
        return Ok(Some((
            at,
            Promotion::Open(ClosingPull {
                number: n,
                repository: repo.into(),
                author: Some(config.bot.clone()),
                updated: None,
            }),
        )));
    }
    // A fork PR whose receipt records its hand-over gave its work to the
    // upstream PR, whose rounds may move it on, even once the setting is
    // off again. Without that record the published head must still match.
    let upstream = verify_upstream(client, &config.bot, repo, target, &pull, &record)?;
    let partial_merge =
        !record.completes_source && upstream["state"] == "closed" && upstream["merged"] == true;
    match (upstream["state"].as_str(), upstream["merged"].as_bool()) {
        (Some("open"), Some(false)) if upstream.get("merged_at") == Some(&Value::Null) => {
            contained(client, target, &record)?;
            // Verified publication remains active even after staleness or
            // fork closure. None is deliberately not a stale timestamp.
            Ok(Some((
                at,
                Promotion::Open(ClosingPull {
                    number: record.upstream_pr,
                    repository: target.upstream.clone(),
                    author: Some(config.bot.clone()),
                    updated: None,
                }),
            )))
        }
        (Some("closed"), Some(true)) if upstream["merged_at"].as_str().is_some() => {
            super::at(&upstream["merged_at"])?;
            Ok((!partial_merge).then_some((at, Promotion::Merged)))
        }
        _ => anyhow::bail!("upstream handoff is closed-unmerged or incomplete"),
    }
}

pub(super) fn verify_record(
    repo: &str,
    target: &crate::pass::promote::Fork,
    pull: &Value,
    record: &Record,
) -> Result<()> {
    let issue = source(repo, pull)?;
    ensure!(
        record.schema == SCHEMA
            && record.fork_repository == repo
            && pull["number"] == record.fork_pr
            && record.source_repository == repo
            && record.source_issue == issue
            && record.completes_source
                == crate::stack::closes(
                    pull["body"].as_str().context("missing fork body")?,
                    repo,
                    issue
                )
            && record.upstream_repository == target.upstream
            && record.upstream_pr > 0
            && oid(&record.approved_oid)
            && oid(&record.published_oid),
        "handoff identity mismatch"
    );
    repository(&pull["base"]["repo"], repo)
}

/// Once `record` is [`Record::handed_over`], the upstream PR's fix rounds
/// push to the recorded branch, so its head may have moved on from the
/// published one; it must still be that branch, and [`continues`] it.
pub(super) fn verify_upstream(
    client: &impl Rest,
    bot: &str,
    repo: &str,
    target: &crate::pass::promote::Fork,
    pull: &Value,
    record: &Record,
) -> Result<Value> {
    let issue = source(repo, pull)?;
    let head_repo = pull["head"]["repo"]["full_name"]
        .as_str()
        .context("missing handoff head repository")?;
    validate_repository(head_repo)?;
    validate_branch(&record.published_branch)?;
    validate_branch(
        pull["head"]["ref"]
            .as_str()
            .context("missing handoff branch")?,
    )?;
    let head_metadata = get(client, &format!("repos/{head_repo}"))?;
    repository(&head_metadata, head_repo)?;
    ensure!(
        observed_network(&head_metadata, &target.upstream)?,
        "handoff head-network mismatch"
    );
    let upstream = get(
        client,
        &format!("repos/{}/pulls/{}", target.upstream, record.upstream_pr),
    )?;
    repository(&upstream["base"]["repo"], &target.upstream)?;
    // Publication removes the fork's source line (agent-board#1002): an
    // upstream body linking no fork issue rests on the authenticated record's
    // source; one linking any must link this source, the recorded way.
    let upstream_body = upstream["body"].as_str().context("missing upstream body")?;
    let linked = linked(repo, upstream_body);
    ensure!(
        upstream["number"] == record.upstream_pr
            && (record.handed_over || upstream["head"]["sha"] == record.published_oid)
            && upstream["head"]["repo"]["full_name"] == head_repo
            && upstream["head"]["ref"] == record.published_branch
            && upstream["base"]["ref"] == target.base
            && upstream["user"]["login"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(bot))
            && (linked.is_empty() || linked == [issue]),
        "live upstream handoff identity mismatch"
    );
    ensure!(
        linked.is_empty()
            || crate::stack::closes(upstream_body, repo, issue) == record.completes_source,
        "upstream handoff linkage kind mismatch"
    );
    if upstream["head"]["sha"] != record.published_oid {
        continues(client, head_repo, record, &upstream)?;
    }
    Ok(upstream)
}

/// A handed-over upstream PR's moved head still builds on the published
/// one, by GitHub's comparison in the head repository: rounds add commits,
/// so whatever merges carries the approved work. A replaced or rewritten
/// branch, a rebase round's included, refuses the pair rather than earning
/// its source completion.
fn continues(client: &impl Rest, head_repo: &str, record: &Record, upstream: &Value) -> Result<()> {
    let head = upstream["head"]["sha"]
        .as_str()
        .filter(|s| oid(s))
        .context("invalid upstream handoff head")?;
    let published = &record.published_oid;
    let compare = get(
        client,
        &format!("repos/{head_repo}/compare/{published}...{head}?per_page=1"),
    )?;
    ensure!(
        compare["status"] == "ahead"
            && compare["behind_by"] == 0
            && compare["merge_base_commit"]["sha"] == published.as_str(),
        "upstream handoff head no longer builds on the published head"
    );
    Ok(())
}

/// A fork's authenticated publication, for routing upstream CI back to its
/// original PR. Prose and visitor comments cannot select a repair target.
pub(crate) enum Publication {
    Current(Box<Published>),
    AwaitingApproval,
}

/// A fork PR's current publication: its upstream PR, read and verified as
/// `upstream`, and the authenticated receipt that records it.
pub(crate) struct Published {
    pub(crate) upstream: Value,
    pub(super) record: Record,
    pub(super) receipt: u64,
}

impl Published {
    /// Whether the receipt records the hand-over ([`Record::handed_over`]).
    pub(crate) fn handed_over(&self) -> bool {
        self.record.handed_over
    }

    /// Whether publication rewrote the approved head onto its own branch
    /// ([`rewrite::branch`]). Only such a publication is handed over: a
    /// direct one shares its branch with the fork PR and its round ledger.
    pub(crate) fn rewritten(&self) -> bool {
        promoted_head(&self.record.published_branch).is_some()
    }

    /// The receipt comment's id, and its body once it records the hand-over.
    pub(crate) fn handover(&self) -> Result<(u64, String)> {
        let record = Record {
            handed_over: true,
            ..self.record.clone()
        };
        let body = format!(
            "Published approved head {} as upstream {} PR {} ({}). Handed over: work continues there. The poll may now close this fork draft once no open PR targets its branch.\n\n{STATUS}\n\n```{FENCE}\n{}\n```",
            record.approved_oid,
            record.upstream_repository,
            record.upstream_pr,
            upstream_url(&record),
            serde_json::to_string_pretty(&record)?
        );
        Ok((self.receipt, body))
    }
}

/// The bot's one receipt among fork PR `comments`, if any: confirmed, or a
/// pending publication's status comment.
pub(super) fn receipt<'c>(bot: &str, comments: &'c [Value]) -> Result<Option<&'c Value>> {
    let receipts: Vec<_> = comments
        .iter()
        .filter(|c| {
            c["user"]["login"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(bot))
                && c["body"]
                    .as_str()
                    .is_some_and(|s| s.contains(FENCE) || s.contains(STATUS))
        })
        .collect();
    ensure!(receipts.len() <= 1, "duplicate handoff records");
    Ok(receipts.first().copied())
}

/// Whether fork PR `pull` of `repo`, with `comments`, has an authenticated
/// receipt naming `upstream`'s PR `n` as its publication, and if so whether
/// it records the hand-over. A pending publication names the PR it
/// updates, if any.
#[allow(clippy::too_many_arguments)]
pub(crate) fn publishes(
    client: &impl Transport,
    bot: &str,
    repo: &str,
    target: &crate::pass::promote::Fork,
    pull: &Value,
    comments: &[Value],
    upstream: &str,
    n: u64,
) -> Result<Option<bool>> {
    let Some(receipt) = receipt(bot, comments)? else {
        return Ok(None);
    };
    let number = pull["number"].as_u64().context("missing fork number")?;
    let body = receipt["body"]
        .as_str()
        .context("missing publication receipt body")?;
    // An interrupted republication's pending receipt keeps the confirmed
    // record of the PR it updates, which a retry pushes to: until then
    // that PR is still this fork PR's, never handed over.
    let record = match super::publish::pending_previous(body)? {
        Some(previous) => {
            authenticate_bot(client, bot, repo, number, receipt, comments.len())?;
            let Some(record) = previous else {
                return Ok(None);
            };
            verify_record(repo, target, pull, &record)?;
            Record {
                handed_over: false,
                ..record
            }
        }
        None => {
            let record = read_record(client, bot, repo, number, receipt, comments.len())?;
            verify_record(repo, target, pull, &record)?;
            record
        }
    };
    Ok(
        (record.upstream_repository.eq_ignore_ascii_case(upstream) && record.upstream_pr == n)
            .then_some(record.handed_over),
    )
}

pub(crate) fn published(
    client: &(impl Rest + Transport),
    bot: &str,
    repo: &str,
    target: &crate::pass::promote::Fork,
    pull: &Value,
    comments: &[Value],
) -> Result<Option<Publication>> {
    let Some(receipt) = receipt(bot, comments)? else {
        return Ok(None);
    };
    ensure!(
        pull["user"]["login"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case(bot)),
        "handoff fork author mismatch"
    );
    let n = pull["number"].as_u64().context("missing fork number")?;
    let body = receipt["body"]
        .as_str()
        .context("missing publication receipt body")?;
    if super::publish::pending(body)? {
        ensure!(
            decode(body)?.is_none(),
            "promote status comment holds two records"
        );
        authenticate_bot(client, bot, repo, n, receipt, comments.len())?;
        return Ok(Some(Publication::AwaitingApproval));
    }
    let record = read_record(client, bot, repo, n, receipt, comments.len())?;
    verify_record(repo, target, pull, &record)?;
    let metadata = get(client, &format!("repos/{repo}"))?;
    repository(&metadata, repo)?;
    ensure!(
        observed_network(&metadata, &target.upstream)?,
        "handoff fork-network mismatch"
    );
    if pull["head"]["sha"] != record.approved_oid {
        return Ok(Some(Publication::AwaitingApproval));
    }
    let upstream = verify_upstream(client, bot, repo, target, pull, &record)?;
    if upstream["state"] == "open" {
        contained(client, target, &record)?;
    }
    Ok(Some(Publication::Current(Box::new(Published {
        upstream,
        record,
        receipt: receipt["id"]
            .as_u64()
            .context("invalid handoff comment id")?,
    }))))
}

/// An open publication carries only its recorded commits while upstream
/// still contains the commit they sit on. Older records cannot show this.
fn contained(
    client: &impl Rest,
    target: &crate::pass::promote::Fork,
    record: &Record,
) -> Result<()> {
    if let Some(cut) = &record.cut {
        tip_containing(client, target, &cut.onto)?;
    }
    Ok(())
}

fn at_time(value: &Value, field: &str) -> Result<OffsetDateTime> {
    at(&value[field])
}

fn read_record(
    client: &impl Transport,
    bot: &str,
    repo: &str,
    n: u64,
    receipt: &Value,
    comments: usize,
) -> Result<Record> {
    authenticate_bot(client, bot, repo, n, receipt, comments)?;
    let body = receipt["body"].as_str().context("missing handoff body")?;
    decode(body)?.context("no machine handoff record (readable receipt is not authority)")
}

/// The bot wrote the receipt and nobody else edited it, by the forge's own
/// edit evidence for all `comments` of fork PR `n`. A REST login alone would
/// let a collaborator's edit of the bot's comment steer a retry.
pub(super) fn authenticate(
    client: &impl Transport,
    config: &Config,
    repo: &str,
    n: u64,
    receipt: &Value,
    comments: usize,
) -> Result<()> {
    authenticate_bot(client, &config.bot, repo, n, receipt, comments)
}

fn authenticate_bot(
    client: &impl Transport,
    bot: &str,
    repo: &str,
    n: u64,
    receipt: &Value,
    comments: usize,
) -> Result<()> {
    let item = crate::parse_github_item(&format!("{repo}#{n}"), None, crate::github::DEFAULT_HOST)?;
    let metadata = crate::plan::comment_metadata(client, &item, true)?;
    ensure!(
        metadata.len() == comments,
        "incomplete handoff comment evidence"
    );
    let id = receipt["id"]
        .as_u64()
        .filter(|n| *n > 0)
        .context("invalid handoff comment id")?;
    let observed = metadata
        .iter()
        .find(|m| crate::plan::comment_id(&m.url) == Some(id))
        .context("missing handoff edit evidence")?;
    ensure!(
        observed.url == format!("https://github.com/{repo}/pull/{n}#issuecomment-{id}")
            && observed.created == at_time(receipt, "created_at")?
            && observed.changed == at_time(receipt, "updated_at")?
            && observed
                .author
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(bot))
            && receipt["user"]["login"].as_str() == observed.author.as_deref()
            && if observed.edited {
                observed
                    .editor
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(bot))
            } else {
                observed.editor.is_none()
            },
        "untrusted handoff author/edit evidence"
    );
    Ok(())
}

/// The canonical machine record in a receipt body, or none when the body has
/// no record fence. A fence that does not decode is an error, never absence.
pub(super) fn decode(body: &str) -> Result<Option<Record>> {
    let Some(value) = crate::plan::fenced_json_as(body, FENCE, "handoff record")? else {
        return Ok(None);
    };
    let record: Record = serde_json::from_value(value).context("invalid handoff record")?;
    canonical(body, FENCE, &record)?;
    Ok(Some(record))
}

/// `record` is `body`'s one `fence` block, byte for byte as the bot writes
/// it: a Value must not normalize duplicate keys into apparently valid authority.
pub(super) fn canonical(body: &str, fence: &str, record: &impl Serialize) -> Result<()> {
    let wire = format!("```{fence}\n{}\n```", serde_json::to_string_pretty(record)?);
    ensure!(
        body.contains(&wire) && body.matches(&format!("```{fence}")).count() == 1,
        "noncanonical {fence} record"
    );
    Ok(())
}
