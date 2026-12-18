//! Conflict avoidance before a dispatch (cgwalters-forge/agent-board#88): an
//! implement run that changes the files an open pull request of the bot
//! changes, or that a run still in flight is likely changing, ends in rebase
//! fix rounds, and a pull request can run out of them (agentic-job #640-#642
//! all changed the safe-outputs code). So before dispatching, the issue is
//! compared with the bot's open pull requests and with the implement runs in
//! flight on the repository the plan changes, and the run is held back while
//! it overlaps either, or else run independently.
//!
//! Waiting, not stacking: a guess from named paths does not choose a base.
//! Only a plan that names the slice it stacks on starts from another pull
//! request's head ([`crate::stack`]), and that run is not checked here: it
//! shares the files of the stack below it by design. The pass's `stackHeld`
//! stacks an issue on its own open pull request, never on one an overlap
//! found, and that run is still checked here ([`decide_stacked`]) against
//! every other, with no waiver and every active run.
//!
//! Off unless the caller's configuration names the bot (`dispatch --bot`).
//! The overlap is a coarse guess: the paths an issue's text names, against
//! the files a pull request touches or the paths a running issue names. It is
//! a scheduling heuristic, not a boundary: a read that fails runs the issue
//! independently, as without the check. See docs/job-plans.md#overlap.
//!
//! The pass may waive an open pull request's overlap ([`Waiver`],
//! agent-board#426, #578): a draft or labelled parked PR nobody is moving
//! races no run, and a conflict in documentation is cheap to resolve for the
//! board's most urgent work.
//!
//! [`intersecting`] finds every open pull request and run that shares a
//! path; the check's decision is drawn from it, and `agent-board overlap`
//! lists it (agent-board#297).
use crate::github::{API_ROOT, Transport};
use crate::plan::Target;
use crate::poll::{Rest, validate_repository};
use anyhow::{Context, Result, ensure};
use board_core::ItemRef;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

/// Paths read from one issue's text, at most, so that a pasted listing
/// costs a bounded comparison.
pub const PATH_LIMIT: usize = 50;
/// Open pull requests read, newest first, and files read of each. An older
/// one, or a file past the limit, is not compared.
pub const PULL_READS: u64 = 50;
pub const FILE_READS: u64 = 100;
/// Running issues whose text is read, at most.
pub const RUN_READS: usize = 10;
/// Runs listed of each status, at most; a full page may have more.
const RUN_PAGE: usize = 100;
/// The run statuses the dispatch check waits on.
pub const IN_FLIGHT: &[&str] = &["in_progress", "queued"];
/// The run statuses that hold a slot, as the Actions API names them: a run
/// waiting, requested or pending may yet run beside the one checked.
pub const ACTIVE_RUNS: &[&str] = &["queued", "in_progress", "waiting", "requested", "pending"];
/// Requests spent on [`Waiver::stale_draft`], at most, so
/// that the check's requests stay within what a start reserves; one past it
/// holds.
pub const DRAFT_READS: usize = 40;
/// Paths named in a decision, at most.
const SHOWN: usize = 3;

/// Pages of [`PULL_READS`] open pull requests `agent-board overlap` reads;
/// the dispatch check reads one.
pub const PULL_PAGES: usize = 5;

const PULLS_QUERY: &str = r#"query($owner: String!, $name: String!, $pulls: Int!, $files: Int!, $after: String) {
  repository(owner: $owner, name: $name) {
    pullRequests(states: OPEN, first: $pulls, after: $after, orderBy: {field: CREATED_AT, direction: DESC}) {
      nodes {
        number author { login } isDraft createdAt updatedAt
        files(first: $files) { nodes { path } }
      }
      pageInfo { hasNextPage endCursor }
    }
  }
}"#;

pub(crate) const TEXT_QUERY: &str = r#"query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) { issue(number: $number) { title body } }
}"#;

/// Draft/parked identity and current head; commit dates cannot date a push of an
/// old commit. Read only where [`Waiver::stale_draft`] asks.
pub(crate) const DRAFT_QUERY: &str = r#"query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) { pullRequest(number: $number) {
    isDraft createdAt headRefOid headRefName headRepository { nameWithOwner }
    labels(first: 100) { nodes { name } }
  } }
}"#;

/// What the check decided for a dispatch.
#[derive(Clone, Debug, PartialEq)]
pub enum Decision {
    /// Nothing overlaps, or the check was off or could not read; the note
    /// says which.
    Independent(String),
    /// Only open pull requests a [`Waiver`] waives overlap: run
    /// independently, and say which and why.
    Ignored(String),
    /// Dispatch nothing now: the next pass decides again. With the open
    /// pull requests of the destination's repository that hold it, by
    /// number: none where a run in flight holds it or the check could not
    /// read.
    Wait(String, Vec<u64>),
}

impl Decision {
    /// The sentence the dispatch record carries.
    pub fn sentence(&self) -> String {
        match self {
            Self::Independent(why) => format!("Run independently: {why}."),
            Self::Ignored(why) => format!("Run independently: overlap ignored: {why}."),
            Self::Wait(why, _) => format!("Waiting: {why}."),
        }
    }
}

/// When an open pull request's overlap does not hold a run, as the pass's
/// `overlap` setting asks; the default waives nothing. Runs in flight are
/// never waived: they have not pushed, so nobody can tell what they change.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Waiver {
    /// The pass's clock and `overlap.staleDraftHours`: a draft or PR labelled
    /// `needs-human` or `hold` opened and last pushed to at least that many
    /// hours before does not hold, only with complete authenticated activity
    /// for its current head branch.
    pub stale_draft: Option<(OffsetDateTime, u64)>,
    /// Whether the waiting issue is in the board's first Priority option:
    /// then a pull request that shares only documentation does not hold.
    pub top: bool,
}

/// Whether a path is documentation for [`Waiver::top`]: Markdown, or
/// anything under `docs/`.
fn documentation(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".md") || path.starts_with("docs/")
}

impl Waiver {
    /// Why pull request `pull` of `dest`'s repository, which shares
    /// `theirs`, does not hold the run, if it does not. A draft read spends
    /// one of `reads`; with none left, it holds.
    fn waives<T: Transport + Rest>(
        &self,
        client: &T,
        (dest, pull): (&ItemRef, u64),
        theirs: &[String],
        reads: &mut usize,
    ) -> Result<Option<String>> {
        if self.top && theirs.iter().all(|p| documentation(p)) {
            return Ok(Some(
                "it shares only documentation, and the issue is in the first Priority".into(),
            ));
        }
        let Some(stale) = self.stale_draft else {
            return Ok(None);
        };
        Ok(
            idle_pull(client, (dest, pull), stale, reads, true)?.map(|(idle, reason)| {
                format!("it is {reason} whose head has not changed for {idle} hours")
            }),
        )
    }
}

/// The hours since pull request `pull` of `dest`'s repository last changed,
/// if it is a draft opened and last pushed to at least `hours` before `now`,
/// proved by complete authenticated activity for its current head branch:
/// the rule by which [`Waiver::stale_draft`] waives a draft. Each read spends
/// one of `reads`; with none left, it is not proved stale.
pub fn idle_draft<T: Transport + Rest>(
    client: &T,
    (dest, pull): (&ItemRef, u64),
    (now, hours): (OffsetDateTime, u64),
    reads: &mut usize,
) -> Result<Option<i64>> {
    Ok(idle_pull(client, (dest, pull), (now, hours), reads, false)?.map(|(idle, _)| idle))
}

/// Share the same bounded head-activity proof for drafts and, when requested,
/// PRs parked on a person. A matching label is enough; unread labels cannot
/// grant a waiver, so no label pagination is needed.
fn idle_pull<T: Transport + Rest>(
    client: &T,
    (dest, pull): (&ItemRef, u64),
    (now, hours): (OffsetDateTime, u64),
    reads: &mut usize,
    parked: bool,
) -> Result<Option<(i64, &'static str)>> {
    if *reads == 0 {
        return Ok(None);
    }
    *reads -= 1;
    let (owner, name) = owner_name(dest)?;
    let data = client.graphql(
        DRAFT_QUERY,
        json!({"owner": owner, "name": name, "number": pull}),
    )?;
    let node = data
        .pointer("/repository/pullRequest")
        .filter(|n| n.is_object())
        .with_context(|| format!("pull request {pull} is not readable"))?;
    let label = |name| {
        parked
            && node
                .pointer("/labels/nodes")
                .and_then(Value::as_array)
                .is_some_and(|labels| labels.iter().any(|label| label["name"] == name))
    };
    let reason = if label("needs-human") {
        "a PR labelled `needs-human`"
    } else if label("hold") {
        "a PR labelled `hold`"
    } else if node["isDraft"] == Value::Bool(true) {
        "a draft"
    } else {
        return Ok(None);
    };
    let Some(opened) = timestamp(&node["createdAt"]) else {
        return Ok(None);
    };
    if (now - opened).whole_hours() < i64::try_from(hours)? || *reads == 0 {
        return Ok(None);
    }
    let Some(repo) = node
        .pointer("/headRepository/nameWithOwner")
        .and_then(Value::as_str)
    else {
        return Ok(None);
    };
    validate_repository(repo)?;
    let Some(branch) = node["headRefName"].as_str().filter(|b| !b.is_empty()) else {
        return Ok(None);
    };
    let Some(head) = node["headRefOid"].as_str().filter(|h| oid(h)) else {
        return Ok(None);
    };
    let reference = format!("refs/heads/{branch}");
    let encoded: String = url::form_urlencoded::byte_serialize(reference.as_bytes()).collect();
    *reads -= 1;
    // Unlike the public Events feed or commit pushedDate, repository activity
    // records branch changes, including force pushes back to an old commit.
    // No actor/type/time filter: omissions could hide a newer head change.
    let response = client.get(
        &format!(
            "{API_ROOT}repos/{repo}/activity?ref={encoded}&direction=desc&per_page={FILE_READS}"
        ),
        None,
    )?;
    if response.status != 200 || response.link.is_some() {
        return Ok(None);
    }
    let Some(events) = response
        .body
        .as_array()
        .filter(|e| !e.is_empty() && e.len() < FILE_READS as usize)
    else {
        return Ok(None);
    };
    // Require a complete, ordered chain ending at the PR head. A partial
    // page, unknown activity, or a different branch/head proves no idle time.
    let mut expected = head;
    let mut previous = now;
    for event in events {
        let Some(at) = timestamp(&event["timestamp"]) else {
            return Ok(None);
        };
        let Some(before) = event["before"].as_str().filter(|h| oid(h)) else {
            return Ok(None);
        };
        if event["ref"] != reference
            || event["after"] != expected
            || at > previous
            || !matches!(
                event["activity_type"].as_str(),
                Some(
                    "push"
                        | "force_push"
                        | "branch_creation"
                        | "branch_deletion"
                        | "pr_merge"
                        | "merge_queue_merge"
                )
            )
        {
            return Ok(None);
        }
        expected = before;
        previous = at;
    }
    if expected != "0".repeat(40)
        || events.last().map(|e| &e["activity_type"]) != Some(&json!("branch_creation"))
    {
        return Ok(None);
    }
    let Some(changed) = timestamp(&events[0]["timestamp"]).map(|pushed| opened.max(pushed)) else {
        return Ok(None);
    };
    let idle = (now - changed).whole_hours();
    Ok((idle >= i64::try_from(hours)?).then_some((idle, reason)))
}

fn timestamp(value: &Value) -> Option<OffsetDateTime> {
    value
        .as_str()
        .and_then(|at| OffsetDateTime::parse(at, &Rfc3339).ok())
}

pub(crate) fn oid(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn shown(paths: &[String]) -> String {
    let mut out: Vec<String> = paths.iter().take(SHOWN).map(|p| format!("`{p}`")).collect();
    if paths.len() > SHOWN {
        out.push(format!("{} more", paths.len() - SHOWN));
    }
    out.join(", ")
}

/// The paths a text names: tokens of path characters whose last part has a
/// file extension or is a dotfile (`.gitignore`), or that end in `/` (a
/// directory). URLs, repository names (`OWNER/REPO`), `host.name/...` and
/// abbreviations (`e.g`) are left out, since they name no file.
pub fn paths(text: &str) -> BTreeSet<String> {
    bounded_paths(text).0
}

/// [`paths`], and whether the text names more than the first [`PATH_LIMIT`]
/// of them, which were left out.
fn bounded_paths(text: &str) -> (BTreeSet<String>, bool) {
    let mut found = BTreeSet::new();
    for token in text.split(|c: char| !pathlike(c)) {
        // Only a literal `./` prefix: `.github/` and dotfiles keep their dot.
        let mut token = token;
        while let Some(rest) = token.strip_prefix("./") {
            token = rest;
        }
        let token = token.trim_end_matches('.');
        let dir = token.len() > 1 && token.ends_with('/');
        let token = token.trim_end_matches('/');
        let (first, last) = (
            token.split('/').next().unwrap_or_default(),
            token.rsplit('/').next().unwrap_or_default(),
        );
        let file = last.rsplit_once('.').is_some_and(|(stem, ext)| {
            !stem.is_empty()
                && (1..=8).contains(&ext.len())
                && ext.bytes().all(|c| c.is_ascii_alphanumeric())
                && ext.bytes().any(|c| c.is_ascii_alphabetic())
        });
        // `e.g`, `i.e` and `a.k.a` pass the extension rule, but a bare token of
        // dotted single letters is an abbreviation, not a file: two issues that
        // both say "e.g." share no file, and one run waiting on the other for it
        // lasts until that run ends (#204). `a.rs` (a longer extension) and
        // `lib/e.g` (a directory) are still paths; a file like `a.c` is named
        // with its directory.
        let abbreviation = !token.contains('/') && token.split('.').all(|part| part.len() == 1);
        let dotfile = last.strip_prefix('.').is_some_and(|name| {
            !name.contains('.') && name.bytes().any(|c| c.is_ascii_alphabetic())
        });
        let host = token.contains('/') && first.trim_start_matches('.').contains('.');
        if ((file && !abbreviation) || dotfile || dir)
            && !host
            && token.len() <= 200
            && !token.starts_with(['/', '-'])
            && !token.contains("..")
            && !token.contains("//")
            && !found.contains(token)
        {
            if found.len() == PATH_LIMIT {
                return (found, true);
            }
            found.insert(token.to_owned());
        }
    }
    (found, false)
}

fn pathlike(c: char) -> bool {
    c.is_ascii_alphanumeric() || "_./-".contains(c)
}

/// Whether two named paths may be the same file: equal, one a directory of
/// the other, or one a bare file name the other ends in.
pub fn overlaps(a: &str, b: &str) -> bool {
    let within = |dir: &str, path: &str| path.strip_prefix(dir).is_some_and(|r| r.starts_with('/'));
    let named =
        |name: &str, path: &str| !name.contains('/') && path.rsplit('/').next() == Some(name);
    a == b || within(a, b) || within(b, a) || named(a, b) || named(b, a)
}

fn shared(named: &BTreeSet<String>, other: &BTreeSet<String>) -> Vec<String> {
    other
        .iter()
        .filter(|o| named.iter().any(|n| overlaps(n, o)))
        .cloned()
        .collect()
}

/// Decide whether the run that `source`'s plan (`brief`) would start for
/// `dest`, the issue the plan names, waits for the `bot`'s open pull requests
/// on `dest`'s repository or the implement runs in flight on `target` for it.
/// The task text is read from `source`, which may be a tracker issue.
/// If `fixing`, `dest` is the pull request being fixed, not a blocker.
/// If `sole_closer`, admission proved it is the source issue's only open
/// closing pull request, so the source issue's own run is not a blocker.
pub fn decide<C: Transport + Rest>(
    client: &C,
    source: &ItemRef,
    dest: &ItemRef,
    brief: &str,
    bot: &str,
    target: &Target,
    (fixing, sole_closer): (bool, bool),
) -> Decision {
    let waiver = Waiver::default();
    match check(
        client,
        (source, dest),
        brief,
        (bot, target),
        (&BTreeSet::new(), &waiver),
        (
            None,
            fixing.then_some(dest.number),
            sole_closer.then_some(source),
        ),
    ) {
        Ok(decision) => decision,
        // Without the check every run is independent; failing to read leaves that.
        Err(error) => {
            Decision::Independent(format!("the overlap check could not read ({error:#})"))
        }
    }
}

/// [`decide`] for a scheduler that starts runs on its own (`agent-board
/// pass`): a check that cannot read waits rather than runs, as nobody chose
/// this issue by hand to run beside whatever it may overlap. The runs by id
/// in `ended` are not in flight, whatever GitHub says (agent-board#376), and
/// the pull requests `waiver` waives do not hold it.
pub fn decide_strict<C: Transport + Rest>(
    client: &C,
    (source, dest): (&ItemRef, &ItemRef),
    brief: &str,
    bot: &str,
    target: &Target,
    checks: (&BTreeSet<u64>, &Waiver),
) -> Decision {
    strict(client, (source, dest), brief, (bot, target), checks, None)
}

/// [`decide_strict`] for a run the pass stacks on open pull request `base`
/// past that one's hold (`stackHeld`): only `base`, by number, shares its
/// files by design. No waiver releases any other pull request, a run
/// waiting, requested or pending holds as one in flight does, and it waits
/// where the bounded read cannot show every overlap (an open pull request
/// past the first page of [`PULL_READS`], a file past the first
/// [`FILE_READS`] of one, more runs than are read, or a text naming more
/// than [`PATH_LIMIT`] paths), as only a complete read shows that the base
/// is all that overlaps.
pub fn decide_stacked<C: Transport + Rest>(
    client: &C,
    (source, dest): (&ItemRef, &ItemRef),
    brief: &str,
    bot: &str,
    target: &Target,
    ended: &BTreeSet<u64>,
    base: u64,
) -> Decision {
    let waiver = Waiver::default();
    let checks = (ended, &waiver);
    strict(
        client,
        (source, dest),
        brief,
        (bot, target),
        checks,
        Some(base),
    )
}

fn strict<C: Transport + Rest>(
    client: &C,
    items: (&ItemRef, &ItemRef),
    brief: &str,
    (bot, target): (&str, &Target),
    checks: (&BTreeSet<u64>, &Waiver),
    base: Option<u64>,
) -> Decision {
    check(
        client,
        items,
        brief,
        (bot, target),
        checks,
        (base, base, None),
    )
    .unwrap_or_else(|error| {
        Decision::Wait(
            format!("the overlap check could not read ({error:#})"),
            Vec::new(),
        )
    })
}

/// `base`: the pull request a stacked run starts from, which does not hold
/// it; then every run of [`ACTIVE_RUNS`] counts, and a read that was not
/// [`Overlap::whole`] waits.
fn check<C: Transport + Rest>(
    client: &C,
    (source, dest): (&ItemRef, &ItemRef),
    brief: &str,
    (bot, target): (&str, &Target),
    (ended, waiver): (&BTreeSet<u64>, &Waiver),
    (base, own_pull, skip_run): (Option<u64>, Option<u64>, Option<&ItemRef>),
) -> Result<Decision> {
    let (mut named, mut cut) = bounded_paths(brief);
    let (more, more_cut) = bounded_paths(&text(client, source)?);
    named.extend(more);
    cut |= more_cut;
    if named.is_empty() {
        return Ok(Decision::Independent("the issue names no path".into()));
    }
    let scope = Scope {
        author: Some(bot),
        pages: 1,
        first_run: true,
        statuses: if base.is_some() {
            ACTIVE_RUNS
        } else {
            IN_FLIGHT
        },
    };
    let found = intersecting_except(client, &named, (dest, target), ended, scope, skip_run)?;
    // A run in flight has not pushed, and a batch cannot join a run that
    // started, so an overlap waits for its pull request.
    if let Some(run) = found.runs.first() {
        return Ok(Decision::Wait(
            format!(
                "the run for {} in flight names {}",
                run.item.display(),
                shown(&run.shared)
            ),
            Vec::new(),
        ));
    }
    if base.is_some() && (cut || !found.whole()) {
        let why = format!(
            "the overlap check reads only {PATH_LIMIT} paths of each issue's text, the newest \
             {PULL_READS} open pull requests, {FILE_READS} files of each and {RUN_READS} runs, \
             and there were more"
        );
        return Ok(Decision::Wait(why, Vec::new()));
    }
    let (mut overlapping, mut ignored) = (Vec::new(), Vec::new());
    let mut reads = DRAFT_READS;
    for found in &found.pulls {
        if own_pull == Some(found.number) {
            continue;
        }
        let pull = ItemRef {
            number: found.number,
            ..dest.clone()
        };
        let changes = format!("{} changes {}", pull.display(), shown(&found.shared));
        // Its base aside, nothing a stacked run overlaps is waived.
        if base.is_some() {
            overlapping.push((found.number, changes));
            continue;
        }
        match waiver.waives(client, (dest, found.number), &found.shared, &mut reads)? {
            Some(why) => ignored.push(format!("{changes}, but {why}")),
            None => overlapping.push((found.number, changes)),
        }
    }
    Ok(if !overlapping.is_empty() {
        let (pulls, changes): (Vec<u64>, Vec<String>) = overlapping.into_iter().unzip();
        Decision::Wait(format!("open pull request {}", changes.join("; ")), pulls)
    } else if !ignored.is_empty() {
        Decision::Ignored(format!("open pull request {}", ignored.join("; ")))
    } else {
        Decision::Independent(format!(
            "no open pull request of {bot} changes a path it names"
        ))
    })
}

pub(crate) fn owner_name(issue: &ItemRef) -> Result<(&str, &str)> {
    validate_repository(&issue.repository)?;
    issue.repository.split_once('/').context("issue repository")
}

fn text<T: Transport>(client: &T, issue: &ItemRef) -> Result<String> {
    let (owner, name) = owner_name(issue)?;
    let data = client.graphql(
        TEXT_QUERY,
        json!({"owner": owner, "name": name, "number": issue.number}),
    )?;
    let node = data
        .pointer("/repository/issue")
        .filter(|n| n.is_object())
        .with_context(|| format!("{} is not an issue", issue.display()))?;
    Ok(format!(
        "{}\n{}",
        node["title"].as_str().unwrap_or_default(),
        node["body"].as_str().unwrap_or_default()
    ))
}

/// An open pull request that changes a path in the set [`intersecting`]
/// was given.
#[derive(Clone, Debug, PartialEq)]
pub struct PullOverlap {
    pub number: u64,
    pub author: Option<String>,
    pub draft: bool,
    pub created: Option<OffsetDateTime>,
    /// Its last activity, as GitHub dates it.
    pub updated: Option<OffsetDateTime>,
    /// The files it changes that intersect the set.
    pub shared: Vec<String>,
}

/// An implement run in flight whose issue names a path in the set.
#[derive(Clone, Debug, PartialEq)]
pub struct RunOverlap {
    pub item: ItemRef,
    pub id: Option<u64>,
    pub url: Option<String>,
    pub created: Option<OffsetDateTime>,
    pub updated: Option<OffsetDateTime>,
    /// The paths its issue names that intersect the set.
    pub shared: Vec<String>,
}

/// What [`intersecting`] found, in the order the dispatch check weighs it:
/// runs by issue number, pull requests newest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlap {
    pub runs: Vec<RunOverlap>,
    pub pulls: Vec<PullOverlap>,
    /// Whether every open pull request was read, rather than only the
    /// pages asked for.
    pub complete: bool,
    /// Whether a pull request read may change more files than the first
    /// [`FILE_READS`] compared or changes one whose name is not a plain
    /// path, more runs were in flight than the first
    /// [`RUN_READS`] compared, or a run's issue names more than the first
    /// [`PATH_LIMIT`] paths compared.
    pub truncated: bool,
}

impl Overlap {
    /// Whether nothing the bounded read left out could overlap.
    pub fn whole(&self) -> bool {
        self.complete && !self.truncated
    }
}

/// What [`intersecting`] reads.
#[derive(Clone, Copy, Debug)]
pub struct Scope<'a> {
    /// Only this login's pull requests, ignoring ASCII case; any author's
    /// without it.
    pub author: Option<&'a str>,
    /// Pages of [`PULL_READS`] pull requests read, at most.
    pub pages: usize,
    /// Stop at the first intersecting run, reading no pull request then:
    /// the dispatch check waits on it whatever else intersects, so a later
    /// read cannot change that.
    pub first_run: bool,
    /// The statuses of the runs read, [`IN_FLIGHT`] or [`ACTIVE_RUNS`].
    pub statuses: &'a [&'a str],
}

impl Scope<'_> {
    /// What `agent-board overlap` lists.
    pub const ALL: Scope<'static> = Scope {
        author: None,
        pages: PULL_PAGES,
        first_run: false,
        statuses: IN_FLIGHT,
    };
}

/// Every open pull request of `dest`'s repository whose files intersect
/// `named`, and every implement run in flight on `target` for another issue
/// of it (the first [`RUN_READS`] of `scope`'s statuses; those by id in
/// `ended` left out) whose
/// issue names a path that does, as the dispatch check reads both, within
/// `scope`.
pub fn intersecting<C: Transport + Rest>(
    client: &C,
    named: &BTreeSet<String>,
    (dest, target): (&ItemRef, &Target),
    ended: &BTreeSet<u64>,
    scope: Scope,
) -> Result<Overlap> {
    intersecting_except(client, named, (dest, target), ended, scope, None)
}

fn intersecting_except<C: Transport + Rest>(
    client: &C,
    named: &BTreeSet<String>,
    (dest, target): (&ItemRef, &Target),
    ended: &BTreeSet<u64>,
    scope: Scope,
    skip_run: Option<&ItemRef>,
) -> Result<Overlap> {
    let mut found = Overlap::default();
    let (mut runs, full) = in_flight(client, dest, target, ended, scope.statuses)?;
    if let Some(skip) = skip_run {
        runs.retain(|run| {
            run.item.number != skip.number
                || !run.item.repository.eq_ignore_ascii_case(&skip.repository)
        });
    }
    found.truncated = full || runs.len() > RUN_READS;
    for mut run in runs.into_iter().take(RUN_READS) {
        // Text against text, the same bare `.name` in both is as often an
        // extension as a file: agentic-job#636 waited on #882 only because
        // both said `.patch`. Against a path with a directory, or a pull
        // request's files, it still overlaps.
        let bare = |path: &str| path.starts_with('.') && !path.contains('/');
        let (named_by_run, cut) = bounded_paths(&text(client, &run.item)?);
        found.truncated |= cut;
        run.shared = named_by_run
            .into_iter()
            .filter(|o| named.iter().any(|n| overlaps(n, o) && !(n == o && bare(n))))
            .collect();
        if !run.shared.is_empty() {
            found.runs.push(run);
            if scope.first_run {
                return Ok(found);
            }
        }
    }
    let (pulls, complete, truncated) = open_pulls(client, dest, scope)?;
    found.complete = complete;
    found.truncated |= truncated;
    for (mut pull, files) in pulls {
        pull.shared = shared(named, &files);
        if !pull.shared.is_empty() {
            found.pulls.push(pull);
        }
    }
    Ok(found)
}

/// Open pull requests, each with the files it changes.
type Pulls = Vec<(PullOverlap, BTreeSet<String>)>;

/// Open pull requests on `dest`'s repository by `scope`'s author, newest
/// first, and the files each changes, from at most `scope`'s pages; whether
/// that was all; and whether one of them may change more files than were
/// read ([`FILE_READS`] of them came back) or were kept.
fn open_pulls<T: Transport>(
    client: &T,
    dest: &ItemRef,
    scope: Scope,
) -> Result<(Pulls, bool, bool)> {
    let (owner, name) = owner_name(dest)?;
    let mut out = Vec::new();
    let mut truncated = false;
    let mut variables =
        json!({"owner": owner, "name": name, "pulls": PULL_READS, "files": FILE_READS});
    for _ in 0..scope.pages {
        let data = client.graphql(PULLS_QUERY, variables.clone())?;
        let connection = data
            .pointer("/repository/pullRequests")
            .context("pull requests have no nodes")?;
        let nodes = connection["nodes"]
            .as_array()
            .context("pull requests have no nodes")?;
        for pull in nodes {
            let author = pull.pointer("/author/login").and_then(Value::as_str);
            // Before the node is read, so that another author's cannot fail it.
            if scope
                .author
                .is_some_and(|want| !author.is_some_and(|a| a.eq_ignore_ascii_case(want)))
            {
                continue;
            }
            let number = pull["number"]
                .as_u64()
                .context("pull request has no number")?;
            let files = pull
                .pointer("/files/nodes")
                .and_then(Value::as_array)
                .context("pull request has no files")?;
            // A path is quoted into the next run's task and into the record, and
            // git allows backticks and newlines in one: keep only plain paths,
            // and count one left out as a cut read.
            let plain: BTreeSet<String> = files
                .iter()
                .filter_map(|f| f["path"].as_str())
                .filter(|p| p.chars().all(pathlike))
                .map(str::to_owned)
                .collect();
            truncated |= files.len() as u64 >= FILE_READS || plain.len() < files.len();
            let files = plain;
            let found = PullOverlap {
                number,
                author: author.map(str::to_owned),
                draft: pull["isDraft"] == true,
                created: timestamp(&pull["createdAt"]),
                updated: timestamp(&pull["updatedAt"]),
                shared: Vec::new(),
            };
            out.push((found, files));
        }
        let page = &connection["pageInfo"];
        match (page["hasNextPage"] == true, page["endCursor"].as_str()) {
            (false, _) => return Ok((out, true, truncated)),
            // The first page is asked without a cursor, as a recorded pass replays it.
            (true, Some(cursor)) => variables["after"] = cursor.into(),
            // More, but nowhere to read them from.
            (true, None) => break,
        }
    }
    Ok((out, false, truncated))
}

/// The other issues of `dest`'s repository with an implement run of the
/// caller's workflow in one of `statuses`, and whether a status's page was
/// full, so that more may be listed. The caller names each run
/// `KIND OWNER/REPO#N` with an optional ` (POOL)` (its `run-name`), from the
/// plan's `repo` and `item`. The runs in `ended` are left out.
fn in_flight<C: Rest>(
    client: &C,
    dest: &ItemRef,
    target: &Target,
    ended: &BTreeSet<u64>,
    statuses: &[&str],
) -> Result<(Vec<RunOverlap>, bool)> {
    target.validate()?;
    let mut out: Vec<RunOverlap> = Vec::new();
    let mut full = false;
    for status in statuses {
        let url = format!(
            "{API_ROOT}repos/{}/actions/workflows/{}/runs?status={status}&per_page={RUN_PAGE}",
            target.caller, target.workflow
        );
        let response = client.get(&url, None)?;
        ensure!(
            response.status == 200,
            "listing runs: GitHub HTTP status {}",
            response.status
        );
        let runs = response.body["workflow_runs"]
            .as_array()
            .context("run list has no workflow_runs")?;
        full |= runs.len() >= RUN_PAGE;
        for run in runs {
            if run["id"].as_u64().is_some_and(|id| ended.contains(&id)) {
                continue;
            }
            let title = run["display_title"].as_str().unwrap_or_default();
            let Some(named) = title.strip_prefix("implement ") else {
                continue;
            };
            let named = named.split(' ').next().unwrap_or_default();
            let Some((repo, number)) = named.rsplit_once('#') else {
                continue;
            };
            let Ok(number) = number.parse::<u64>() else {
                continue;
            };
            if repo.eq_ignore_ascii_case(&dest.repository)
                && number != dest.number
                && !out.iter().any(|o| o.item.number == number)
            {
                out.push(RunOverlap {
                    item: ItemRef {
                        number,
                        ..dest.clone()
                    },
                    id: run["id"].as_u64(),
                    url: run["html_url"].as_str().map(str::to_owned),
                    created: timestamp(&run["created_at"]),
                    updated: timestamp(&run["updated_at"]),
                    shared: Vec::new(),
                });
            }
        }
    }
    out.sort_by_key(|o| o.item.number);
    Ok((out, full))
}

/// The most files GitHub lists of a comparison; one that reaches it may
/// change more.
const COMPARE_FILES: usize = 300;

/// The files pull request `number` of `repo` changes, at most
/// [`FILE_READS`]: one that changes more is refused, as part of its files
/// would understate what it overlaps.
pub fn pull_paths<C: Rest>(client: &C, repo: &str, number: u64) -> Result<BTreeSet<String>> {
    validate_repository(repo)?;
    let response = client.get(
        &format!("{API_ROOT}repos/{repo}/pulls/{number}/files?per_page={FILE_READS}"),
        None,
    )?;
    ensure!(
        response.status == 200,
        "reading the files of {repo}#{number}: GitHub HTTP status {}",
        response.status
    );
    ensure!(
        !response.link.is_some_and(|l| l.contains("rel=\"next\"")),
        "{repo}#{number} changes more than {FILE_READS} files; name the paths with --paths"
    );
    changed(&response.body, &format!("{repo}#{number}"))
}

/// Whether a branch name may go into an API path as it is.
fn plain(branch: &str) -> bool {
    !branch.is_empty()
        && branch.len() <= 200
        && !branch.starts_with(['-', '/', '.'])
        && !branch.contains("..")
        && branch
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c))
}

/// Refuse a branch name that may not go into an API path as it is.
pub fn validate_branch(branch: &str) -> Result<()> {
    ensure!(plain(branch), "invalid branch {branch:?}");
    Ok(())
}

/// The files `branch` of `repo` changes against the default branch.
pub fn branch_paths<C: Rest>(client: &C, repo: &str, branch: &str) -> Result<BTreeSet<String>> {
    validate_repository(repo)?;
    validate_branch(branch)?;
    let read = |url: String| -> Result<Value> {
        let response = client.get(&url, None)?;
        ensure!(
            response.status == 200,
            "{url}: GitHub HTTP status {}",
            response.status
        );
        Ok(response.body)
    };
    let base = read(format!("{API_ROOT}repos/{repo}"))?;
    let base = base["default_branch"]
        .as_str()
        .filter(|b| plain(b))
        .context("the repository's default branch is not a plain branch name")?;
    let comparison = read(format!(
        "{API_ROOT}repos/{repo}/compare/{base}...{branch}?per_page=1"
    ))?;
    let files = &comparison["files"];
    ensure!(
        files.as_array().is_some_and(|f| f.len() < COMPARE_FILES),
        "{branch} changes {COMPARE_FILES} files or more against {base}, more than GitHub lists; name the paths with --paths"
    );
    changed(files, branch)
}

/// The plain paths of a REST file list.
fn changed(files: &Value, what: &str) -> Result<BTreeSet<String>> {
    Ok(files
        .as_array()
        .with_context(|| format!("the files of {what} are not a list"))?
        .iter()
        .filter_map(|f| f["filename"].as_str())
        .filter(|p| p.chars().all(pathlike))
        .map(str::to_owned)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::poll::RestResponse;

    #[test]
    fn paths_table() {
        let text = "Change `crates/board-forge/src/batch.rs` and docs/job-plans.md (see \
            https://github.com/cgwalters-forge/agent-board/blob/main/README.md), and the \
            safe-outputs/ code in ./src/lib.rs, .github/workflows/ci.yml, ././.gitignore and \
            .config/ too. Not cgwalters-forge/agent-board#86, \
            github.com/x/y.md, e.g. 1.5, i.e. the backoff (a.k.a. jitter), and/or \
            ../etc/passwd or -rf.sh. Keep a.rs and lib/e.g, not a.c. A bare host \
            name, github.com, still passes.";
        let found: Vec<String> = paths(text).into_iter().collect();
        assert_eq!(
            found,
            [
                ".config",
                ".github/workflows/ci.yml",
                ".gitignore",
                "a.rs",
                "crates/board-forge/src/batch.rs",
                "docs/job-plans.md",
                "github.com",
                "lib/e.g",
                "safe-outputs",
                "src/lib.rs",
            ]
        );
        assert!(paths("Fix the flaky test.").is_empty());
        assert!(paths("E.g. i.e. a.k.a. P.S. U.S.").is_empty());
        let many: String = (0..2 * PATH_LIMIT).map(|n| format!("f{n}.rs ")).collect();
        assert_eq!(paths(&many).len(), PATH_LIMIT);
        let (_, cut) = bounded_paths(&many);
        assert!(cut);
        // A path named again past the limit leaves nothing out.
        let repeated: String = (0..PATH_LIMIT).map(|n| format!("f{n}.rs f0.rs ")).collect();
        assert!(!bounded_paths(&repeated).1);
    }

    #[test]
    fn overlaps_table() {
        for (a, b, expected) in [
            ("src/batch.rs", "src/batch.rs", true),
            ("batch.rs", "crates/board-forge/src/batch.rs", true),
            (
                "crates/board-forge",
                "crates/board-forge/src/batch.rs",
                true,
            ),
            (
                "crates/board-forge/src/batch.rs",
                "crates/board-forge",
                true,
            ),
            ("src/batch.rs", "src/batch.rs.orig", false),
            ("crates/board", "crates/board-forge/src/batch.rs", false),
            ("src/plan.rs", "crates/board-forge/src/plan.rs", false),
            ("plan.rs", "batch.rs", false),
            (".github", ".github/workflows/ci.yml", true),
            (".gitignore", "sub/.gitignore", true),
            ("github/workflows/ci.yml", ".github/workflows/ci.yml", false),
        ] {
            assert_eq!(overlaps(a, b), expected, "{a} {b}");
        }
    }

    /// The caller's run list, the bot's and others' pull requests on
    /// example/work and on example/tracker, and issue texts by OWNER/REPO#N.
    #[derive(Clone)]
    struct Forge {
        runs: Vec<&'static str>,
        pulls: Value,
        tracker_pulls: Value,
        texts: std::collections::BTreeMap<&'static str, &'static str>,
        fail: bool,
    }

    impl Transport for Forge {
        fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
            ensure!(!self.fail, "GitHub transport failed");
            let repo = format!("{}/{}", variables["owner"], variables["name"]).replace('"', "");
            if query == PULLS_QUERY {
                assert_eq!(variables["files"], FILE_READS);
                let nodes = match repo.as_str() {
                    "example/work" => &self.pulls,
                    "example/tracker" => &self.tracker_pulls,
                    other => panic!("pull requests of {other}"),
                };
                return Ok(json!({"repository": {"pullRequests": {"nodes": nodes}}}));
            }
            if query == DRAFT_QUERY {
                assert_eq!(repo, "example/work");
                let node = (self.pulls.as_array().into_iter().flatten())
                    .find(|p| p["number"] == variables["number"]);
                return Ok(json!({"repository": {"pullRequest": node}}));
            }
            assert_eq!(query, TEXT_QUERY);
            let key = format!("{repo}#{}", variables["number"]);
            let body = self.texts.get(key.as_str()).copied();
            Ok(json!({"repository": {"issue": {"title": "T", "body": body.unwrap_or_default()}}}))
        }
    }

    impl Rest for Forge {
        fn get(&self, url: &str, _: Option<(&str, &str)>) -> Result<RestResponse> {
            if url.contains("/activity?") {
                let parsed = url::Url::parse(url)?;
                assert_eq!(parsed.path(), "/repos/example/fork/activity");
                let reference = parsed.query_pairs().find(|(k, _)| k == "ref").unwrap().1;
                let number: u64 = reference
                    .strip_prefix("refs/heads/draft-")
                    .unwrap()
                    .parse()?;
                let pull = self
                    .pulls
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|p| p["number"] == number)
                    .unwrap();
                ensure!(pull["activityStatus"] != 0, "activity unreadable");
                return Ok(RestResponse {
                    status: pull["activityStatus"].as_u64().unwrap_or(200) as u16,
                    etag: None,
                    last_modified: None,
                    link: pull["activityLink"].as_str().map(str::to_owned),
                    body: pull["activity"].clone(),
                });
            }
            // A run is `STATUS|TITLE`, or in progress.
            let status = ACTIVE_RUNS
                .iter()
                .find(|s| url.contains(&format!("status={s}&")))
                .unwrap_or_else(|| panic!("{url}"));
            let runs: Vec<Value> = (1..)
                .zip(&self.runs)
                .filter_map(|(id, run)| {
                    let (of, title) = run.split_once('|').unwrap_or(("in_progress", run));
                    (of == *status).then(|| json!({"id": id, "display_title": title}))
                })
                .collect();
            assert!(url.starts_with(
                "https://api.github.com/repos/cgwalters-forge/tracker/actions/workflows/dispatch.yml/runs?"
            ));
            Ok(RestResponse {
                status: 200,
                etag: None,
                last_modified: None,
                link: None,
                body: json!({"workflow_runs": runs}),
            })
        }

        fn send(&self, method: &str, url: &str, _: &Value) -> Result<(u16, Value)> {
            panic!("unexpected {method} {url}")
        }
    }

    #[test]
    fn decision_table() {
        let target = Target {
            caller: "cgwalters-forge/tracker".into(),
            workflow: "dispatch.yml".into(),
            git_ref: "main".into(),
        };
        let issue = ItemRef {
            host: "github.com".into(),
            repository: "example/work".into(),
            number: 10,
        };
        let pull = |n: u64, author: &str, files: &[&str]| {
            json!({"number": n, "author": {"login": author},
                "files": {"nodes": files.iter().map(|p| json!({"path": p})).collect::<Vec<_>>()}})
        };
        let bot = "agentic-bot";
        // Name, the issue's text, the runs in flight, the open pull requests; the decision.
        type Case<'a> = (&'a str, &'static str, Vec<&'static str>, Value, Decision);
        let independent = |why: &str| Decision::Independent(why.into());
        let wait = |why: &str, pulls: &[u64]| Decision::Wait(why.into(), pulls.to_vec());
        let none = "no open pull request of agentic-bot changes a path it names";
        let cases: Vec<Case> = vec![
            (
                "no paths",
                "Fix the flaky test.",
                vec![],
                json!([pull(5, bot, &["src/a.rs"])]),
                independent("the issue names no path"),
            ),
            (
                "nothing open",
                "Fix src/a.rs.",
                vec![],
                json!([]),
                independent(none),
            ),
            // One overlapping pull request is waited for, not stacked on: the
            // caller has no base input and the poll would not hold a dependent.
            (
                "one pull request",
                "Fix `a.rs`.",
                vec![],
                json!([
                    pull(5, bot, &["src/a.rs", "src/b.rs"]),
                    pull(6, bot, &["docs/x.md"])
                ]),
                wait("open pull request example/work#5 changes `src/a.rs`", &[5]),
            ),
            // A path git allows but the record must not quote is skipped.
            (
                "crafted path",
                "Fix a.rs.",
                vec![],
                json!([pull(5, bot, &["src/`x`\n/a.rs", "x/a.rs"])]),
                wait("open pull request example/work#5 changes `x/a.rs`", &[5]),
            ),
            (
                "Bot login case",
                "Fix src/a.rs.",
                vec![],
                json!([pull(5, "Agentic-Bot", &["src/a.rs"])]),
                wait("open pull request example/work#5 changes `src/a.rs`", &[5]),
            ),
            // Only the bot's pull requests are waited for.
            (
                "someone else's",
                "Fix src/a.rs.",
                vec![],
                json!([pull(5, "visitor", &["src/a.rs"])]),
                independent(none),
            ),
            (
                "two pull requests",
                "Fix src/a.rs and docs/x.md.",
                vec![],
                json!([pull(5, bot, &["src/a.rs"]), pull(6, bot, &["docs/x.md"])]),
                wait(
                    "open pull request example/work#5 changes `src/a.rs`; \
                     example/work#6 changes `docs/x.md`",
                    &[5, 6],
                ),
            ),
            // A hidden directory keeps its dot, and so overlaps.
            (
                "workflow path",
                "Fix ./.github/workflows/ci.yml.",
                vec![],
                json!([pull(5, bot, &[".github/workflows/ci.yml"])]),
                wait(
                    "open pull request example/work#5 changes `.github/workflows/ci.yml`",
                    &[5],
                ),
            ),
            // A run in flight on the same repository waits for its pull request.
            (
                "run in flight",
                "Fix src/a.rs.",
                vec![
                    "implement example/work#11 (claude)",
                    "implement example/other#12",
                    "fix example/work#13",
                    "implement example/work#10",
                ],
                json!([pull(5, bot, &["src/a.rs"])]),
                wait("the run for example/work#11 in flight names `a.rs`", &[]),
            ),
            (
                "run elsewhere",
                "Fix src/a.rs.",
                vec!["implement example/work#14"],
                json!([]),
                independent(none),
            ),
            // Two briefs that both say `.patch` name an extension, not the
            // same file (agentic-job#636 and #882).
            (
                "shared extension",
                "Fix src/a.rs and the `.patch` it writes.",
                vec!["implement example/work#15"],
                json!([]),
                independent(none),
            ),
            // Two briefs that both say "e.g." name no file (#204).
            (
                "shared abbreviation",
                "Make the retry bounded, e.g. five attempts, in src/retry.rs.",
                vec!["implement example/work#17"],
                json!([]),
                independent(none),
            ),
            // A bare dotfile still overlaps a path with a directory...
            (
                "dotfile in flight",
                "Add target/ to .gitignore.",
                vec!["implement example/work#16"],
                json!([]),
                wait(
                    "the run for example/work#16 in flight names `sub/.gitignore`",
                    &[],
                ),
            ),
            // ...and the file a pull request changes.
            (
                "dotfile pull request",
                "Add target/ to .gitignore.",
                vec![],
                json!([pull(5, bot, &[".gitignore"])]),
                wait(
                    "open pull request example/work#5 changes `.gitignore`",
                    &[5],
                ),
            ),
        ];
        let texts = |text| {
            [
                ("example/work#10", text),
                ("example/work#11", "Touches a.rs."),
                ("example/work#14", "Touches docs/y.md."),
                ("example/work#15", "Hand back a `.patch` (*.patch)."),
                ("example/work#16", "Touches sub/.gitignore."),
                (
                    "example/work#17",
                    "Document the pools, e.g. claude, in docs/pools.md.",
                ),
                ("example/tracker#11", "Touches a.rs."),
            ]
            .into()
        };
        for (name, text, runs, pulls, expected) in cases {
            let forge = Forge {
                runs,
                pulls,
                // The overlapping pull request of another repository is not waited for.
                tracker_pulls: json!([pull(5, bot, &["src/a.rs"])]),
                texts: texts(text),
                fail: false,
            };
            assert_eq!(
                decide(
                    &forge,
                    &issue,
                    &issue,
                    "Do it.",
                    bot,
                    &target,
                    (false, false)
                ),
                expected,
                "{name}"
            );
        }
        // A tracker issue whose plan changes example/work#20: its text is read
        // from the tracker, and the pull requests and runs are example/work's.
        let tracker = ItemRef {
            repository: "example/tracker".into(),
            ..issue.clone()
        };
        let dest = ItemRef {
            number: 20,
            ..issue.clone()
        };
        for (name, runs, pulls, expected) in [
            (
                "tracker's own pull request and run",
                vec!["implement example/tracker#11", "implement example/work#20"],
                json!([pull(7, bot, &["docs/x.md"])]),
                independent(none),
            ),
            (
                "target's pull request",
                vec![],
                json!([pull(7, bot, &["src/a.rs"])]),
                wait("open pull request example/work#7 changes `src/a.rs`", &[7]),
            ),
            (
                "target's run",
                vec!["implement example/work#11"],
                json!([]),
                wait("the run for example/work#11 in flight names `a.rs`", &[]),
            ),
        ] {
            let forge = Forge {
                runs,
                pulls,
                tracker_pulls: json!([pull(5, bot, &["src/a.rs"])]),
                texts: [
                    ("example/tracker#10", "Fix src/a.rs."),
                    ("example/work#11", "Touches a.rs."),
                    ("example/tracker#11", "Touches a.rs."),
                ]
                .into(),
                fail: false,
            };
            assert_eq!(
                decide(
                    &forge,
                    &tracker,
                    &dest,
                    "Do it.",
                    bot,
                    &target,
                    (false, false)
                ),
                expected,
                "{name}"
            );
        }
        let forge = Forge {
            runs: vec![],
            pulls: json!([]),
            tracker_pulls: json!([]),
            texts: Default::default(),
            fail: true,
        };
        let Decision::Independent(why) = decide(
            &forge,
            &issue,
            &issue,
            "Fix src/a.rs.",
            bot,
            &target,
            (false, false),
        ) else {
            panic!("an unreadable check runs independently");
        };
        assert!(
            why.contains("could not read (GitHub transport failed)"),
            "{why}"
        );
        // A run the pass took as ended (agent-board#376) is not waited for.
        let forge = Forge {
            runs: vec!["implement example/work#11"],
            pulls: json!([]),
            tracker_pulls: json!([]),
            texts: texts("Fix src/a.rs."),
            fail: false,
        };
        let strict = |ended: &BTreeSet<u64>| {
            let waiver = Waiver::default();
            decide_strict(
                &forge,
                (&issue, &issue),
                "Do it.",
                bot,
                &target,
                (ended, &waiver),
            )
        };
        let running = wait("the run for example/work#11 in flight names `a.rs`", &[]);
        assert_eq!(strict(&BTreeSet::new()), running);
        assert_eq!(strict(&BTreeSet::from([1])), independent(none));
        // A run waiting, requested or pending holds a run stacked past its
        // own pull request, as the pass counts it active; not an ordinary one.
        for (run, holds_strict) in [
            ("queued|implement example/work#11", true),
            ("waiting|implement example/work#11", false),
            ("requested|implement example/work#11", false),
            ("pending|implement example/work#11", false),
        ] {
            let forge = Forge {
                runs: vec![run],
                ..forge.clone()
            };
            let checks = (&BTreeSet::new(), &Waiver::default());
            let items = (&issue, &issue);
            let strict = decide_strict(&forge, items, "Do it.", bot, &target, checks);
            let expected = if holds_strict {
                &running
            } else {
                &independent(none)
            };
            assert_eq!(&strict, expected, "{run}");
            let stacked = decide_stacked(&forge, items, "Do it.", bot, &target, checks.0, 5);
            assert_eq!(stacked, running, "{run}");
        }
        // Nor may it start where a status lists a full page of runs.
        let full = Forge {
            runs: vec!["waiting|implement example/work#12"; RUN_PAGE],
            texts: [
                ("example/work#10", "Fix src/a.rs."),
                ("example/work#12", "-"),
            ]
            .into(),
            ..forge.clone()
        };
        let items = (&issue, &issue);
        let stacked = decide_stacked(&full, items, "Do it.", bot, &target, &BTreeSet::new(), 5);
        assert!(
            matches!(&stacked, Decision::Wait(why, pulls) if why.contains("and there were more") && pulls.is_empty()),
            "{stacked:?}"
        );
        // Nor where a text names more paths than are read, and the one left
        // out is the only overlap: with the brief's or a run's first
        // PATH_LIMIT alone, it would start.
        // The fake forge's texts are 'static.
        let listing = (0..PATH_LIMIT)
            .map(|n| format!("p{n}.rs "))
            .collect::<String>()
            .leak();
        let cut = format!("{listing}src/shared.rs").leak();
        let other = json!([pull(6, bot, &["src/shared.rs"]), pull(5, bot, &["x.rs"])]);
        let base_only = json!([pull(5, bot, &["x.rs"])]);
        // A file whose name is not a plain path is not compared either.
        let odd = json!([pull(6, bot, &["docs/My File.md"]), pull(5, bot, &["x.rs"])]);
        for (name, brief, run_text, pulls, cut_off) in [
            ("brief at the limit", &*listing, "-", &other, false),
            ("brief past the limit", &*cut, "-", &other, true),
            ("a file name left out", "docs/", "-", &odd, true),
            (
                "run's text at the limit",
                "src/shared.rs",
                &*listing,
                &base_only,
                false,
            ),
            (
                "run's text past the limit",
                "src/shared.rs",
                &*cut,
                &base_only,
                true,
            ),
        ] {
            let forge = Forge {
                runs: vec!["implement example/work#12"],
                pulls: pulls.clone(),
                texts: [("example/work#10", "-"), ("example/work#12", run_text)].into(),
                ..forge.clone()
            };
            let items = (&issue, &issue);
            let none = &BTreeSet::new();
            let stacked = decide_stacked(&forge, items, brief, bot, &target, none, 5);
            let waits = matches!(&stacked, Decision::Wait(why, pulls)
                if why.contains("and there were more") && pulls.is_empty());
            assert_eq!(waits, cut_off, "{name}: {stacked:?}");
        }
        let many = format!(
            "open pull request example/work#5 changes {}",
            shown(&["a/1.rs", "a/2.rs", "a/3.rs", "a/4.rs"].map(String::from))
        );
        assert_eq!(
            wait(&many, &[]).sentence(),
            "Waiting: open pull request example/work#5 changes `a/1.rs`, `a/2.rs`, `a/3.rs`, 1 more."
        );
    }

    /// The pass's `overlap` setting (agent-board#426): a pull request it
    /// waives does not hold the run, and the decision says which and why;
    /// every other overlap holds as without it, the default.
    #[test]
    fn waiver_table() {
        let target = Target {
            caller: "cgwalters-forge/tracker".into(),
            workflow: "dispatch.yml".into(),
            git_ref: "main".into(),
        };
        let issue = ItemRef {
            host: "github.com".into(),
            repository: "example/work".into(),
            number: 10,
        };
        let now = OffsetDateTime::parse("2026-10-28T18:00:00Z", &Rfc3339).unwrap();
        // Commit dates are deliberately old even when the push is fresh.
        // Activity belongs to the fork's branch, not the base repository.
        let pull = |n: u64, files: &[&str], draft: bool, (opened, pushed): (i64, i64)| {
            let at = |h: i64| (now - time::Duration::hours(h)).format(&Rfc3339).unwrap();
            json!({"number": n, "author": {"login": "agentic-bot"}, "isDraft": draft,
                "createdAt": at(opened),
                "headRefOid": "a".repeat(40), "headRefName": format!("draft-{n}"),
                "headRepository": {"nameWithOwner": "example/fork"},
                "activityLink": null, "activityStatus": 200,
                "commits": {"nodes": [{"commit": {"committedDate": at(100)}}]},
                "activity": [
                    {"ref": format!("refs/heads/draft-{n}"), "activity_type": "push",
                     "timestamp": at(pushed), "before": "b".repeat(40), "after": "a".repeat(40)},
                    {"ref": format!("refs/heads/draft-{n}"), "activity_type": "branch_creation",
                     "timestamp": at(100), "before": "0".repeat(40), "after": "b".repeat(40)}],
                "files": {"nodes": files.iter().map(|p| json!({"path": p})).collect::<Vec<_>>()}})
        };
        let mut unknown = pull(5, &["src/a.rs"], true, (9, 9));
        unknown["activity"] = Value::Null;
        let labelled = |label: &str, pushed| {
            let mut parked = pull(5, &["src/a.rs"], false, (9, pushed));
            parked["labels"] = json!({"nodes": [{"name": label}]});
            parked
        };
        let off = Waiver::default();
        let stale = Waiver {
            stale_draft: Some((now, 4)),
            top: false,
        };
        let top = Waiver {
            stale_draft: None,
            top: true,
        };
        let both = Waiver {
            stale_draft: Some((now, 4)),
            top: true,
        };
        let wait = |why: &str, pulls: &[u64]| {
            Decision::Wait(format!("open pull request {why}"), pulls.to_vec())
        };
        let ignored = |why: &str| Decision::Ignored(format!("open pull request {why}"));
        let code = "example/work#5 changes `src/a.rs`";
        let docs = "example/work#5 changes `README.md`, `docs/a.md`";
        let only_docs = "it shares only documentation, and the issue is in the first Priority";
        let (fix_code, fix_docs) = ("Fix src/a.rs.", "Fix docs/a.md and README.md.");
        // Name, the issue's text, the open pull requests, the waiver; the decision.
        let mut cases = vec![
            (
                "off, a stale draft holds",
                fix_code,
                json!([pull(5, &["src/a.rs"], true, (9, 5))]),
                off,
                wait(code, &[5]),
            ),
            (
                "stale draft",
                fix_code,
                json!([pull(5, &["src/a.rs"], true, (9, 5))]),
                stale,
                ignored(&format!(
                    "{code}, but it is a draft whose head has not changed for 5 hours"
                )),
            ),
            (
                "old commit freshly pushed to an old draft",
                fix_code,
                json!([pull(5, &["src/a.rs"], true, (9, 3))]),
                both,
                wait(code, &[5]),
            ),
            (
                "draft opened since",
                fix_code,
                json!([pull(5, &["src/a.rs"], true, (2, 9))]),
                stale,
                wait(code, &[5]),
            ),
            (
                "draft of unknown age",
                fix_code,
                json!([unknown]),
                stale,
                wait(code, &[5]),
            ),
            (
                "not a draft",
                fix_code,
                json!([pull(5, &["src/a.rs"], false, (9, 9))]),
                stale,
                wait(code, &[5]),
            ),
            (
                "off, documentation holds",
                fix_docs,
                json!([pull(5, &["docs/a.md", "README.md"], false, (1, 1))]),
                off,
                wait(docs, &[5]),
            ),
            (
                "documentation, first Priority",
                fix_docs,
                json!([pull(5, &["docs/a.md", "README.md"], false, (1, 1))]),
                top,
                ignored(&format!("{docs}, but {only_docs}")),
            ),
            (
                "documentation, another Priority",
                fix_docs,
                json!([pull(5, &["docs/a.md", "README.md"], false, (1, 1))]),
                stale,
                wait(docs, &[5]),
            ),
            (
                "documentation and code",
                "Fix docs/a.md and src/a.rs.",
                json!([pull(5, &["docs/a.md", "src/a.rs"], false, (1, 1))]),
                top,
                wait("example/work#5 changes `docs/a.md`, `src/a.rs`", &[5]),
            ),
            (
                "one waived, one holds",
                "Fix docs/a.md and src/b.rs.",
                json!([
                    pull(5, &["docs/a.md"], false, (1, 1)),
                    pull(6, &["src/b.rs"], false, (1, 1))
                ]),
                both,
                wait("example/work#6 changes `src/b.rs`", &[6]),
            ),
            (
                "more stale drafts than the request allowance",
                fix_code,
                (5..=5 + (DRAFT_READS / 2) as u64)
                    .map(|n| pull(n, &["src/a.rs"], true, (9, 9)))
                    .collect(),
                stale,
                wait(
                    &format!("example/work#{} changes `src/a.rs`", 5 + DRAFT_READS / 2),
                    &[5 + (DRAFT_READS / 2) as u64],
                ),
            ),
        ];
        for label in ["needs-human", "hold"] {
            for (name, pushed, waiver, waived) in [
                ("labelled and idle", 5, stale, true),
                ("labelled and recently pushed", 3, stale, false),
                ("off, labelled and idle", 5, off, false),
            ] {
                cases.push((
                    name,
                    fix_code,
                    json!([labelled(label, pushed)]),
                    waiver,
                    if waived {
                        ignored(&format!(
                            "{code}, but it is a PR labelled `{label}` whose head has not changed for 5 hours"
                        ))
                    } else {
                        wait(code, &[5])
                    },
                ));
            }
        }
        for (name, field, value) in [
            ("missing head", "/headRefOid", Value::Null),
            ("missing fork", "/headRepository", Value::Null),
            ("missing activity", "/activity", Value::Null),
            ("empty activity", "/activity", json!([])),
            ("truncated activity", "/activityLink", json!("next page")),
            ("unreadable activity", "/activityStatus", json!(403)),
            ("head mismatch", "/activity/0/after", json!("c".repeat(40))),
            ("ref mismatch", "/activity/0/ref", json!("refs/heads/other")),
            ("unknown timestamp", "/activity/0/timestamp", Value::Null),
            (
                "unknown activity",
                "/activity/0/activity_type",
                json!("unknown"),
            ),
            ("broken chain", "/activity/0/before", json!("c".repeat(40))),
            (
                "missing beginning",
                "/activity/1/before",
                json!("c".repeat(40)),
            ),
            (
                "future push",
                "/activity/0/timestamp",
                json!("2026-10-29T18:00:00Z"),
            ),
            (
                "unordered history",
                "/activity/1/timestamp",
                json!("2026-10-28T17:00:00Z"),
            ),
        ] {
            let mut draft = pull(5, &["src/a.rs"], true, (9, 5));
            *draft
                .pointer_mut(field)
                .unwrap_or_else(|| panic!("{field}")) = value;
            cases.push((name, fix_code, json!([draft]), stale, wait(code, &[5])));
        }
        for (name, pushed, ignored_head) in [
            ("fresh force push of an old commit", 1, false),
            ("idle force-pushed head", 5, true),
        ] {
            let mut draft = pull(5, &["src/a.rs"], true, (9, pushed));
            draft["activity"][0]["activity_type"] = json!("force_push");
            cases.push((
                name,
                fix_code,
                json!([draft]),
                stale,
                if ignored_head {
                    ignored(&format!(
                        "{code}, but it is a draft whose head has not changed for 5 hours"
                    ))
                } else {
                    wait(code, &[5])
                },
            ));
        }
        let mut full = pull(5, &["src/a.rs"], true, (9, 5));
        full["activity"] = vec![full["activity"][0].clone(); FILE_READS as usize].into();
        cases.push((
            "activity read cap exhausted",
            fix_code,
            json!([full]),
            stale,
            wait(code, &[5]),
        ));
        for (name, text, pulls, waiver, expected) in cases {
            let forge = Forge {
                runs: vec![],
                pulls,
                tracker_pulls: json!([]),
                texts: [("example/work#10", text)].into(),
                fail: false,
            };
            let checks = (&BTreeSet::new(), &waiver);
            let decision = decide_strict(
                &forge,
                (&issue, &issue),
                "-",
                "agentic-bot",
                &target,
                checks,
            );
            assert_eq!(decision, expected, "{name}");
            // A run stacked past its own pull request's hold exempts that
            // base by number and waives no other.
            let stacked = |base| {
                let items = (&issue, &issue);
                decide_stacked(&forge, items, "-", "agentic-bot", &target, checks.0, base)
            };
            match (&expected, stacked(999)) {
                (Decision::Independent(_), got) => assert_eq!(got, expected, "{name}"),
                (_, Decision::Wait(_, pulls)) if !pulls.is_empty() => {
                    if let [base] = pulls[..] {
                        let got = stacked(base);
                        assert!(matches!(got, Decision::Independent(_)), "{name}: {got:?}");
                    }
                }
                (_, got) => panic!("{name}: {got:?}"),
            }
            // Neither waiver may release an overlap with a run still in flight.
            let forge = Forge {
                runs: vec!["implement example/work#11"],
                texts: [("example/work#10", text), ("example/work#11", text)].into(),
                ..forge
            };
            assert!(
                matches!(decide_strict(&forge, (&issue, &issue), "-", "agentic-bot", &target, checks),
                Decision::Wait(why, pulls) if why.contains("in flight") && pulls.is_empty()),
                "{name}"
            );
        }
        assert_eq!(
            ignored(&format!("{docs}, but {only_docs}")).sentence(),
            format!(
                "Run independently: overlap ignored: open pull request {docs}, but {only_docs}."
            )
        );
    }

    /// [`Forge`], with its open pull requests in pages and its runs dated.
    struct Paged {
        forge: Forge,
        pages: Vec<Value>,
        runs: Vec<Value>,
    }

    impl Transport for Paged {
        fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
            if query != PULLS_QUERY {
                ensure!(variables["number"] != 12, "example/work#12 is not an issue");
                return self.forge.graphql(query, variables);
            }
            let page: usize = variables["after"]
                .as_str()
                .map_or(0, |c| c.parse().unwrap());
            let next = page + 1 < self.pages.len();
            Ok(
                json!({"repository": {"pullRequests": {"nodes": self.pages[page],
                "pageInfo": {"hasNextPage": next, "endCursor": next.then(|| (page + 1).to_string())}}}}),
            )
        }
    }

    impl Rest for Paged {
        fn get(&self, url: &str, auth: Option<(&str, &str)>) -> Result<RestResponse> {
            if url.contains("/activity?") {
                return self.forge.get(url, auth);
            }
            let runs = if url.contains("status=in_progress") {
                self.runs.clone()
            } else {
                vec![]
            };
            Ok(RestResponse {
                status: 200,
                etag: None,
                last_modified: None,
                link: None,
                body: json!({"workflow_runs": runs}),
            })
        }

        fn send(&self, method: &str, url: &str, _: &Value) -> Result<(u16, Value)> {
            panic!("unexpected {method} {url}")
        }
    }

    /// Every intersecting pull request, of any author, and run, with their
    /// times, and which drafts [`idle_draft`] proves stale.
    #[test]
    fn intersecting_table() {
        let target = Target {
            caller: "cgwalters-forge/tracker".into(),
            workflow: "dispatch.yml".into(),
            git_ref: "main".into(),
        };
        let dest = ItemRef {
            host: "github.com".into(),
            repository: "example/work".into(),
            number: 0,
        };
        let now = OffsetDateTime::parse("2026-10-28T18:00:00Z", &Rfc3339).unwrap();
        let at = |h: i64| (now - time::Duration::hours(h)).format(&Rfc3339).unwrap();
        // Opened 100 hours ago and last pushed to `pushed` hours ago.
        let pull = |n: u64, author: &str, files: &[&str], draft: bool, pushed: i64| {
            json!({"number": n, "author": {"login": author}, "isDraft": draft,
                "createdAt": at(100), "updatedAt": at(pushed),
                "headRefOid": "a".repeat(40), "headRefName": format!("draft-{n}"),
                "headRepository": {"nameWithOwner": "example/fork"},
                "activityLink": null, "activityStatus": 200,
                "activity": [
                    {"ref": format!("refs/heads/draft-{n}"), "activity_type": "push",
                     "timestamp": at(pushed), "before": "b".repeat(40), "after": "a".repeat(40)},
                    {"ref": format!("refs/heads/draft-{n}"), "activity_type": "branch_creation",
                     "timestamp": at(100), "before": "0".repeat(40), "after": "b".repeat(40)}],
                "files": {"nodes": files.iter().map(|p| json!({"path": p})).collect::<Vec<_>>()}})
        };
        let run = |id: u64, title: &str, started: i64| {
            json!({"id": id, "display_title": title, "created_at": at(started),
                "updated_at": at(1), "html_url": format!("https://github.com/runs/{id}")})
        };
        let bot = "agentic-bot";
        let age = |t: Option<OffsetDateTime>| t.map_or(-1, |t| (now - t).whole_hours());
        // Name, pull request pages, runs, pages read; what is found, and whether all of it.
        type Case<'a> = (&'a str, Vec<Value>, Vec<Value>, usize, Vec<&'a str>, bool);
        let cases: Vec<Case> = vec![
            (
                "bot and other authors",
                vec![json!([
                    pull(5, bot, &["src/a.rs"], false, 2),
                    pull(6, "visitor", &["docs/x.md", "src/a.rs"], false, 3),
                    pull(7, bot, &["docs/y.md"], false, 2)
                ])],
                vec![],
                1,
                vec![
                    "pull #5 by agentic-bot, 100h old, idle 2h: src/a.rs",
                    "pull #6 by visitor, 100h old, idle 3h: src/a.rs",
                ],
                true,
            ),
            (
                "a run",
                vec![json!([])],
                vec![
                    run(1, "implement example/work#11 (claude)", 3),
                    run(2, "implement example/work#14", 2),
                    run(3, "fix example/work#13", 2),
                ],
                1,
                vec!["run example/work#11 1, 3h old, idle 1h: a.rs"],
                true,
            ),
            (
                "a stale draft",
                vec![json!([
                    pull(5, bot, &["src/a.rs"], true, 50),
                    pull(6, "visitor", &["src/a.rs"], true, 1),
                    pull(8, bot, &["src/a.rs"], false, 50)
                ])],
                vec![],
                1,
                vec![
                    "pull #5 by agentic-bot, 100h old, idle 50h, draft stale 50h: src/a.rs",
                    "pull #6 by visitor, 100h old, idle 1h, draft: src/a.rs",
                    "pull #8 by agentic-bot, 100h old, idle 50h: src/a.rs",
                ],
                true,
            ),
            (
                "no intersection",
                vec![json!([pull(5, bot, &["docs/x.md"], false, 2)])],
                vec![run(2, "implement example/work#14", 2)],
                1,
                vec![],
                true,
            ),
            (
                "more than one page",
                vec![
                    json!([pull(9, bot, &["src/a.rs"], false, 2)]),
                    json!([pull(
                        4,
                        "visitor",
                        &["crates/x/src/a.rs", "src/a.rs"],
                        false,
                        9
                    )]),
                ],
                vec![],
                PULL_PAGES,
                vec![
                    "pull #9 by agentic-bot, 100h old, idle 2h: src/a.rs",
                    "pull #4 by visitor, 100h old, idle 9h: src/a.rs",
                ],
                true,
            ),
            (
                "more pages than read",
                vec![
                    json!([pull(9, bot, &["src/a.rs"], false, 2)]),
                    json!([pull(4, "visitor", &["src/a.rs"], false, 9)]),
                ],
                vec![],
                1,
                vec!["pull #9 by agentic-bot, 100h old, idle 2h: src/a.rs"],
                false,
            ),
        ];
        let named = BTreeSet::from(["src/a.rs".to_owned()]);
        for (name, pages, runs, read, expected, complete) in cases {
            let paged = Paged {
                forge: Forge {
                    runs: vec![],
                    pulls: pages
                        .iter()
                        .flat_map(|p| p.as_array().unwrap().clone())
                        .collect(),
                    tracker_pulls: json!([]),
                    texts: [
                        ("example/work#11", "Touches a.rs."),
                        ("example/work#13", "Touches a.rs."),
                        ("example/work#14", "Touches docs/y.md."),
                    ]
                    .into(),
                    fail: false,
                },
                pages,
                runs,
            };
            let scope = Scope {
                pages: read,
                ..Scope::ALL
            };
            let found = intersecting(&paged, &named, (&dest, &target), &BTreeSet::new(), scope)
                .unwrap_or_else(|e| panic!("{name}: {e:#}"));
            let mut reads = DRAFT_READS;
            let mut lines: Vec<String> = Vec::new();
            for p in &found.pulls {
                let stale = if p.draft {
                    match idle_draft(&paged, (&dest, p.number), (now, 4), &mut reads).unwrap() {
                        Some(idle) => format!(", draft stale {idle}h"),
                        None => ", draft".into(),
                    }
                } else {
                    String::new()
                };
                lines.push(format!(
                    "pull #{} by {}, {}h old, idle {}h{stale}: {}",
                    p.number,
                    p.author.as_deref().unwrap_or("-"),
                    age(p.created),
                    age(p.updated),
                    p.shared.join(", ")
                ));
            }
            for r in &found.runs {
                assert_eq!(
                    r.url.as_deref(),
                    Some(format!("https://github.com/runs/{}", r.id.unwrap()).as_str())
                );
                lines.push(format!(
                    "run {} {}, {}h old, idle {}h: {}",
                    r.item.display(),
                    r.id.unwrap(),
                    age(r.created),
                    age(r.updated),
                    r.shared.join(", ")
                ));
            }
            assert_eq!(lines, expected, "{name}");
            assert_eq!(found.complete, complete, "{name}");
        }
        // The dispatch check's scope reads what it read before it drew its
        // decision from here: it stops at the first intersecting run, neither
        // reading example/work#12's text nor any pull request (no page to
        // answer with), and skips another author's pull request unread.
        let check = Scope {
            author: Some(bot),
            pages: 1,
            first_run: true,
            statuses: IN_FLIGHT,
        };
        let malformed = json!([{"number": 6, "author": {"login": "visitor"}, "files": null},
            pull(5, bot, &["src/a.rs"], false, 2)]);
        for (name, pages, runs, scope, expected) in [
            (
                "first run",
                vec![],
                vec![
                    run(1, "implement example/work#11", 3),
                    run(2, "implement example/work#12", 2),
                ],
                check,
                Ok((vec![11], vec![])),
            ),
            (
                "another author's unreadable pull request",
                vec![malformed.clone()],
                vec![],
                check,
                Ok((vec![], vec![5])),
            ),
            (
                "listing every author's",
                vec![malformed],
                vec![],
                Scope::ALL,
                Err("pull request has no files"),
            ),
            (
                "listing every run",
                vec![json!([])],
                vec![
                    run(1, "implement example/work#11", 3),
                    run(2, "implement example/work#12", 2),
                ],
                Scope::ALL,
                Err("example/work#12 is not an issue"),
            ),
        ] {
            let paged = Paged {
                forge: Forge {
                    runs: vec![],
                    pulls: json!([]),
                    tracker_pulls: json!([]),
                    texts: [("example/work#11", "Touches a.rs.")].into(),
                    fail: false,
                },
                pages,
                runs,
            };
            let found = intersecting(&paged, &named, (&dest, &target), &BTreeSet::new(), scope)
                .map(|f| {
                    let runs = f.runs.iter().map(|r| r.item.number).collect::<Vec<_>>();
                    (runs, f.pulls.iter().map(|p| p.number).collect::<Vec<_>>())
                })
                .map_err(|e| format!("{e:#}"));
            match (found, expected) {
                (Ok(found), Ok(expected)) => assert_eq!(found, expected, "{name}"),
                (Err(found), Err(expected)) => assert!(found.contains(expected), "{name}: {found}"),
                (found, _) => panic!("{name}: {found:?}"),
            }
        }
    }

    /// REST answers by URL, as (status, Link, body).
    struct Files(std::collections::BTreeMap<String, (u16, Option<&'static str>, Value)>);

    impl Rest for Files {
        fn get(&self, url: &str, _: Option<(&str, &str)>) -> Result<RestResponse> {
            let (status, link, body) = self.0.get(url).cloned().context(url.to_owned())?;
            Ok(RestResponse {
                status,
                etag: None,
                last_modified: None,
                link: link.map(str::to_owned),
                body,
            })
        }

        fn send(&self, method: &str, url: &str, _: &Value) -> Result<(u16, Value)> {
            panic!("unexpected {method} {url}")
        }
    }

    /// The change `agent-board overlap --pr` and `--branch` read, and the
    /// inputs they refuse before any read.
    #[test]
    fn changed_paths_table() {
        let root = "https://api.github.com/repos/example/work";
        let files =
            |names: &[&str]| -> Value { names.iter().map(|n| json!({"filename": n})).collect() };
        let pr = format!("{root}/pulls/6/files?per_page={FILE_READS}");
        let compare = format!("{root}/compare/main...topic/x?per_page=1");
        let answers = |pr_answer, base: &str, compare_answer| {
            Files(
                [
                    (pr.clone(), pr_answer),
                    (
                        root.to_owned(),
                        (200, None, json!({"default_branch": base})),
                    ),
                    (compare.clone(), compare_answer),
                ]
                .into(),
            )
        };
        let plain = (200, None, files(&["src/a.rs", "docs/`x`.md", "README.md"]));
        let next = Some(r#"<https://api.github.com/x?page=2>; rel="next""#);
        let many: Vec<String> = (0..COMPARE_FILES).map(|n| format!("f{n}.rs")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        // Name, the answers, the --pr or --branch read; the paths or the refusal.
        type Read = fn(&Files) -> Result<BTreeSet<String>>;
        type Case<'a> = (&'a str, Files, Read, Result<BTreeSet<String>, &'a str>);
        let by_pr: Read = |f| pull_paths(f, "example/work", 6);
        let by_branch: Read = |f| branch_paths(f, "example/work", "topic/x");
        let ok = |paths: &[&str]| Ok(paths.iter().map(|p| p.to_string()).collect());
        let cases: Vec<Case> = vec![
            (
                "pull request, a crafted name left out",
                answers(plain.clone(), "main", plain.clone()),
                by_pr,
                ok(&["README.md", "src/a.rs"]),
            ),
            (
                "pull request past a page",
                answers((200, next, files(&["a.rs"])), "main", plain.clone()),
                by_pr,
                Err("more than 100 files"),
            ),
            (
                "pull request not readable",
                answers((404, None, json!({})), "main", plain.clone()),
                by_pr,
                Err("GitHub HTTP status 404"),
            ),
            (
                "branch",
                answers(
                    plain.clone(),
                    "main",
                    (200, None, json!({"files": files(&["src/b.rs"])})),
                ),
                by_branch,
                ok(&["src/b.rs"]),
            ),
            (
                "branch with all GitHub lists",
                answers(
                    plain.clone(),
                    "main",
                    (200, None, json!({"files": files(&many)})),
                ),
                by_branch,
                Err("300 files or more"),
            ),
            (
                "default branch not plain",
                answers(plain.clone(), "main?x", plain.clone()),
                by_branch,
                Err("default branch is not a plain branch name"),
            ),
            (
                "comparison not readable",
                answers(plain.clone(), "main", (404, None, json!({}))),
                by_branch,
                Err("GitHub HTTP status 404"),
            ),
        ];
        for (name, answers, read, expected) in cases {
            match (read(&answers), expected) {
                (Ok(found), Ok(expected)) => assert_eq!(found, expected, "{name}"),
                (Err(e), Err(why)) => assert!(format!("{e:#}").contains(why), "{name}: {e:#}"),
                (found, _) => panic!("{name}: {found:?}"),
            }
        }
        let none = Files(Default::default());
        for branch in [
            "",
            "-x",
            "/x",
            ".x",
            "a..b",
            "a?b",
            "a#b",
            "a b",
            &"b".repeat(201),
        ] {
            let error = branch_paths(&none, "example/work", branch).unwrap_err();
            assert!(error.to_string().contains("invalid branch"), "{branch}");
        }
        assert!(pull_paths(&none, "no-slash", 6).is_err());
    }
}
