//! `changeSweepHours` (docs/pass/change-walk.md#change-driven-pull-request-walk): stage
//! 0 reads the changes diff ([`crate::changes::diff`]) of the followed and
//! midstream repositories since the watermarks the store keeps, and stage 2
//! visits the pull requests it lists and waits it wakes, rather than every open one
//! again (agent-board#1050). Every pull request is still visited at least
//! `changeSweepHours` apart, by a full walk whose time the trusted `state`
//! keeps.
//!
//! The concrete failure it stops is the walk spending the pass's requests
//! on pull requests nothing has moved. What does not move `updated_at`
//! waits for the next full walk: a timer of its own (a stale draft, a run
//! that ended without a push), or a base that moved under a pull request
//! no base wait tracks ([`BaseWait`]). Check results the diff follows
//! itself, as pending checks.
//!
//! The store comes from an Actions cache that other default-branch jobs
//! can write. A forged watermark can only leave a pull request unvisited
//! until the next full walk; one ahead of the clock is read as none, and
//! what a forged state could make the read spend is bounded as a real
//! state's is ([`sane`]). A repository without a committed watermark is
//! walked whole, and a watermark moves only where stage 2 walked the
//! repository to its end and held no step there.
use super::*;
use crate::changes::diff::{self, Diff, Followed, PENDING_LIMIT, Scope};
use crate::changes::parse_time;

/// The longest `changeSweepHours`: a week.
pub const CHANGE_SWEEP_HOURS_LIMIT: u64 = 7 * 24;

/// The most numbers a list keeps for a 304: it keeps an ETag only for a
/// list one page short of a full page of 100.
const VALIDATED_NUMBERS: usize = 99;

/// Bound the extra candidates stale queue waits can add to a narrowed walk.
const QUEUE_WAIT_LIMIT: usize = 1000;

/// Bound the base waits trusted state keeps.
const BASE_WAIT_LIMIT: usize = 1000;

/// Bound the base tips stage 0 reads: one GraphQL request's aliases.
const BASE_TIP_LIMIT: usize = 25;

/// Repository and waiting PR to its blocker. `None` means the blocker has
/// closed and the waiter stays eligible until stage 2 decides it.
type QueueWaits = BTreeMap<String, BTreeMap<u64, Option<u64>>>;

/// Repository and waiting PR to the base it was decided at.
type BaseWaits = BTreeMap<String, BTreeMap<u64, BaseWait>>;

/// The base branch of a wait or skip a base push can change
/// ([`poll::BaseObservation`]), and the branch's tip when it was decided:
/// the one stage 0 read that pass, else the pull request's `baseRefOid`
/// snapshot, which can only be older, so it wakes at most once too often
/// and never too late. `oid` is `None` once the tip moved, and the waiter
/// stays eligible until stage 2 decides it. A wake only asks for that
/// decision; stage 2 reads everything it gates on again.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct BaseWait {
    base: String,
    oid: Option<String>,
}

/// Each repository and base the tracked base waits need the tip of: a
/// woken wait's too, so that its next decision records the read tip.
fn base_tips_wanted<'a>(
    waits: &'a BaseWaits,
    narrowed: impl Fn(&str) -> bool + 'a,
) -> impl Iterator<Item = (String, String)> + 'a {
    (waits.iter())
        .filter(move |(repo, _)| narrowed(repo))
        .flat_map(|(repo, waits)| waits.values().map(|wait| (repo.clone(), wait.base.clone())))
}

/// Whether `waits` is what [`walked`] could have written for `repositories`.
fn sane_base_waits(waits: &BaseWaits, repositories: &BTreeSet<String>) -> bool {
    waits.len() <= POLL_REPOSITORY_LIMIT
        && waits.values().map(BTreeMap::len).sum::<usize>() <= BASE_WAIT_LIMIT
        && base_tips_wanted(waits, |_| true)
            .collect::<BTreeSet<_>>()
            .len()
            <= BASE_TIP_LIMIT
        && waits.iter().all(|(repo, waits)| {
            repositories.contains(repo)
                && waits.iter().all(|(&number, wait)| {
                    number > 0
                        && crate::overlap::validate_branch(&wait.base).is_ok()
                        && wait.oid.as_deref().is_none_or(crate::overlap::oid)
                })
        })
}

/// Trusted coverage, never restored from the changes store. Losing or
/// invalidating it costs a full walk, not missed work.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Sweep {
    scope: String,
    started: String,
    observed: String,
    covered: BTreeSet<String>,
    active: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    queue_waits: QueueWaits,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    base_waits: BaseWaits,
    /// Only epics that stage 3 reached and found idle. The store never
    /// supplies this observation.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    idle_epics: BTreeMap<String, IdleEpic>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct IdleEpic {
    pub snapshot: String,
    /// The comments the observation read, which a reusing listing must count.
    pub comments: u64,
    /// When the comments were read; the epic must not have changed since.
    pub observed: i64,
    /// A real comment read is required by then; reuse never moves it.
    pub recheck_at: i64,
}

impl Sweep {
    fn resume(
        previous: Option<Self>,
        scope: String,
        repositories: &BTreeSet<String>,
        now: OffsetDateTime,
    ) -> (Self, bool) {
        if let Some(previous) = previous
            && previous.scope == scope
            && previous.covered.len() <= POLL_REPOSITORY_LIMIT
            && previous.covered.is_subset(repositories)
            && previous.queue_waits.len() <= POLL_REPOSITORY_LIMIT
            && previous
                .queue_waits
                .values()
                .map(BTreeMap::len)
                .sum::<usize>()
                <= QUEUE_WAIT_LIMIT
            && previous.queue_waits.iter().all(|(repo, waits)| {
                repositories.contains(repo)
                    && waits.iter().all(|(&number, &blocker)| {
                        number > 0 && blocker.is_none_or(|b| b > 0 && b != number)
                    })
            })
            && sane_base_waits(&previous.base_waits, repositories)
            && parse_time(&previous.started).is_ok_and(|start| {
                parse_time(&previous.observed).is_ok_and(|last| start <= last && last <= now)
            })
        {
            return (previous, true);
        }
        let at = now.format(&Rfc3339).unwrap_or_default();
        (
            Self {
                scope,
                started: at.clone(),
                observed: at,
                covered: BTreeSet::new(),
                active: true,
                queue_waits: BTreeMap::new(),
                base_waits: BTreeMap::new(),
                idle_epics: BTreeMap::new(),
            },
            false,
        )
    }
}

/// What stage 0 read, for stage 2 to walk and then commit.
pub(super) struct Read {
    /// A diff for each repository read; one that could not be read has none.
    diffs: Vec<Diff>,
    /// The state after the reads, its watermarks not yet moved.
    state: diff::State,
    /// The item numbers in successfully read repositories, whether or not
    /// stage 2 is doing a full walk.
    changed: BTreeMap<String, BTreeSet<u64>>,
    /// Whether this pass walks every pull request.
    sweep: bool,
    /// The last full walk's time, kept where this one is not one.
    swept: Option<String>,
    coverage: Sweep,
    repositories: BTreeSet<String>,
    scope_read: bool,
    /// The base tips stage 0 read, which new base waits record.
    tips: BaseTips,
    previous_idle: BTreeMap<String, IdleEpic>,
    /// Repositories with a successful diff that goes back at least as far
    /// as the previous pass's observation.
    epic_repositories: BTreeSet<String>,
}

impl Read {
    /// Whether the listing's optional projection can let an epic of
    /// `repository` skip its comment read: only with a previous observation
    /// there and a diff covering it. Otherwise the plain listing records
    /// observations without risking an extra request on the projection.
    pub(super) fn epic_metadata_useful(&self, repository: &str) -> bool {
        let repository = repository.to_ascii_lowercase();
        self.epic_repositories.contains(&repository)
            && self
                .previous_idle
                .keys()
                .any(|at| at.rsplit_once('#').is_some_and(|(r, _)| r == repository))
    }

    pub(super) fn reusable_epic(
        &self,
        facts: &epics::EpicFacts,
        snapshot: &str,
        now: OffsetDateTime,
    ) -> Option<IdleEpic> {
        let unchanged = |repo: &str, number| {
            let repo = repo.to_ascii_lowercase();
            self.epic_repositories.contains(&repo)
                && self
                    .changed
                    .get(&repo)
                    .is_some_and(|ids| !ids.contains(&number))
        };
        let was = self.previous_idle.get(&key(&facts.issue))?;
        let observed = OffsetDateTime::from_unix_timestamp(was.observed).ok()?;
        let quiet = facts.listed_comments == Some(was.comments)
            && facts
                .detail
                .updated
                .is_some_and(|at| cache::version_predates_read(at, observed));
        (quiet
            && was.snapshot == snapshot
            && now.unix_timestamp() < was.recheck_at
            && unchanged(&facts.issue.repository, facts.issue.number)
            && facts
                .census
                .sub_issues
                .iter()
                .chain(&facts.census.closed)
                .all(|child| unchanged(&child.repo, child.number)))
        .then(|| was.clone())
    }

    pub(super) fn remember_idle(&mut self, issue: &ItemRef, idle: IdleEpic) {
        self.coverage.idle_epics.insert(key(issue), idle);
    }
}

/// A repository and base branch to its tip; `None` where the branch is gone.
type BaseTips = BTreeMap<(String, String), Option<String>>;

pub(super) fn check(config: &Config) -> Result<()> {
    let hours = config.change_sweep_hours;
    ensure!(
        hours <= CHANGE_SWEEP_HOURS_LIMIT,
        "changeSweepHours is not 0 to {CHANGE_SWEEP_HOURS_LIMIT}"
    );
    if hours == 0 {
        return Ok(());
    }
    ensure!(
        config.forgejo_board().is_none(),
        "changeSweepHours supports only GitHub"
    );
    ensure!(
        config.store.is_some() && config.state.is_some(),
        "changeSweepHours needs store and state"
    );
    Ok(())
}

/// `state` without what no pass could have written for `scope`, the
/// lower-case repositories read, `hours` the `changeSweepHours`: a
/// watermark or first window ahead of `now`, or one that is no time, which
/// the read would refuse; one older than a first window and a full walk's
/// interval, which a pass walking the repository to its end would have
/// moved, and which would list everything since; numbers kept for a 304
/// past what a list with an ETag holds; and pending checks of other
/// repositories, malformed, or past [`PENDING_LIMIT`]. So a forged state
/// makes the read spend no more than a fresh one does, and the repository
/// is walked whole.
fn sane(
    mut state: diff::State,
    scope: &BTreeSet<String>,
    (now, hours): (OffsetDateTime, u64),
) -> diff::State {
    let oldest = now - diff::FIRST_WINDOW - time::Duration::hours(hours as i64);
    let past = |at: &Option<String>| {
        at.as_deref()
            .is_some_and(|at| parse_time(at).is_ok_and(|at| (oldest..=now).contains(&at)))
    };
    state.repositories.retain(|repo, _| scope.contains(repo));
    for mark in state.repositories.values_mut() {
        if !past(&mark.since) {
            mark.since = None;
        }
        if !past(&mark.start) {
            mark.start = None;
        }
        if mark.numbers.len() > VALIDATED_NUMBERS {
            (mark.url, mark.etag, mark.numbers) = (None, None, Vec::new());
        }
    }
    let pending = std::mem::take(&mut state.pending);
    state.pending = (pending.into_iter())
        .filter(|reference| {
            reference.rsplit_once('#').is_some_and(|(repo, number)| {
                scope.contains(repo) && number.parse::<u64>().is_ok_and(|n| n > 0)
            })
        })
        .take(PENDING_LIMIT)
        .collect();
    state
}

/// Whether a full walk is due at `now`, the last one at `swept`, `hours`
/// apart: one never made, ahead of the clock or unreadable is due.
fn sweep_due(swept: Option<&str>, hours: u64, now: OffsetDateTime) -> bool {
    let hours = time::Duration::hours(hours as i64);
    swept
        .and_then(|at| parse_time(at).ok())
        .is_none_or(|at| at > now || now - at >= hours)
}

/// The item numbers `diffs` list for each repository whose watermark
/// `state` had committed before the read; a repository read from its first
/// window is walked whole, as nothing says what changed before it.
fn changed(diffs: &[Diff], state: &diff::State, waits: &Sweep) -> BTreeMap<String, BTreeSet<u64>> {
    let mut changed = BTreeMap::new();
    for repository in diffs.iter().flat_map(|d| &d.repositories) {
        let key = repository.repository.to_ascii_lowercase();
        if !narrowed(state, &key) {
            continue;
        }
        let queue = (waits.queue_waits.get(&key).into_iter().flatten())
            .filter_map(|(&number, blocker)| blocker.is_none().then_some(number));
        let base = (waits.base_waits.get(&key).into_iter().flatten())
            .filter_map(|(&number, wait)| wait.oid.is_none().then_some(number));
        let numbers = (repository.items.iter())
            .filter_map(|item| item.reference.rsplit_once('#')?.1.parse().ok())
            .chain(queue)
            .chain(base)
            .collect();
        changed.insert(key, numbers);
    }
    changed
}

/// Whether `state` had committed `repository`'s watermark before the read,
/// so that stage 2 narrows its walk.
fn narrowed(state: &diff::State, repository: &str) -> bool {
    (state.repositories.get(repository)).is_some_and(|mark| mark.since.is_some())
}

/// The pull requests a repository's diff lists, by number.
fn pulls(repository: &diff::RepositoryDiff) -> BTreeMap<u64, &diff::Item> {
    (repository.items.iter())
        .filter(|item| item.kind == diff::Kind::PullRequest)
        .filter_map(|item| Some((item.reference.rsplit_once('#')?.1.parse().ok()?, item)))
        .collect()
}

fn terminal(item: &diff::Item) -> bool {
    matches!(item.state.as_str(), "closed" | "merged")
}

/// Wake only waits on a terminal PR in the same repository. Keep the wake
/// in trusted state: the next pass may have a different diff if stage 2
/// ran out of share or the store was lost. A waiter the diff shows closed
/// waits no more, on a blocker or a base.
fn wake_queue_waits(diffs: &[Diff], waits: &mut QueueWaits, base_waits: &mut BaseWaits) {
    for repository in diffs.iter().flat_map(|d| &d.repositories) {
        let key = repository.repository.to_ascii_lowercase();
        let pulls = pulls(repository);
        let open = |number: &u64| !pulls.get(number).is_some_and(|item| terminal(item));
        if let Some(waits) = base_waits.get_mut(&key) {
            waits.retain(|number, _| open(number));
        }
        let Some(waits) = waits.get_mut(&key) else {
            continue;
        };
        waits.retain(|number, blocker| {
            if blocker
                .and_then(|b| pulls.get(&b))
                .is_some_and(|item| terminal(item) || item.changes.contains(&diff::Change::Closed))
            {
                *blocker = None;
            }
            open(number)
        });
    }
    base_waits.retain(|_, waits| !waits.is_empty());
}

/// Wake the base waits whose base's tip in `tips` is not the one they were
/// decided at, or whose base is gone (`None`); returns the waiters, by
/// repository, on a base of `wanted` that `tips` lacks, unread, which stage
/// 2 visits as it does a woken one, so the rest of a narrowed repository
/// stays narrowed. A wait whose base was not read keeps its tip for the
/// next read.
fn woken(
    waits: &mut BaseWaits,
    wanted: &BTreeSet<(String, String)>,
    tips: &BaseTips,
) -> BTreeMap<String, BTreeSet<u64>> {
    let mut unread = BTreeMap::<String, BTreeSet<u64>>::new();
    for (repo, waits) in waits.iter_mut() {
        for (&number, wait) in waits.iter_mut() {
            let key = (repo.clone(), wait.base.clone());
            match tips.get(&key) {
                Some(tip) if wait.oid.is_some() && *tip != wait.oid => wait.oid = None,
                None if wanted.contains(&key) => {
                    unread.entry(repo.clone()).or_default().insert(number);
                }
                _ => {}
            }
        }
    }
    unread
}

/// The tip of each of `wanted`'s repository and base branch, at most
/// [`BASE_TIP_LIMIT`], in one request: `None` where the branch is gone. A
/// repository GitHub did not return, or a tip that is no object id, is left
/// out, as unread.
fn base_tips(client: &impl Transport, wanted: &BTreeSet<(String, String)>) -> Result<BaseTips> {
    let (query, variables) = base_tips_request(wanted)?;
    let data = client.graphql(&query, variables)?;
    let mut tips = BTreeMap::new();
    for (k, key) in wanted.iter().enumerate() {
        let tip = match data[format!("t{k}")].get("ref") {
            None => continue,
            Some(Value::Null) => None,
            Some(found) => match found["target"]["oid"].as_str() {
                Some(oid) if crate::overlap::oid(oid) => Some(oid.to_owned()),
                _ => continue,
            },
        };
        tips.insert(key.clone(), tip);
    }
    Ok(tips)
}

/// [`base_tips`]' query and its variables, each tip under its own alias.
pub(super) fn base_tips_request(wanted: &BTreeSet<(String, String)>) -> Result<(String, Value)> {
    ensure!(
        wanted.len() <= BASE_TIP_LIMIT,
        "{} base tips are more than {BASE_TIP_LIMIT}",
        wanted.len()
    );
    let (mut parameters, mut fields) = (Vec::new(), Vec::new());
    let mut variables = serde_json::Map::new();
    for (k, (repo, base)) in wanted.iter().enumerate() {
        let (owner, name) = repo
            .split_once('/')
            .with_context(|| format!("{repo} is not owner/repo"))?;
        parameters.push(format!("$o{k}:String! $n{k}:String! $b{k}:String!"));
        fields.push(format!(
            "t{k}:repository(owner:$o{k},name:$n{k}){{ref(qualifiedName:$b{k}){{target{{oid}}}}}}"
        ));
        variables.insert(format!("o{k}"), owner.into());
        variables.insert(format!("n{k}"), name.into());
        variables.insert(format!("b{k}"), format!("refs/heads/{base}").into());
    }
    let query = format!("query({}){{{}}}", parameters.join(" "), fields.join(" "));
    Ok((query, Value::Object(variables)))
}

impl<C: Rest + Transport> Scheduler<'_, C> {
    /// Stage 0: the changes diff since the store's watermarks, `state`'s
    /// (the caller's read of the store), where `changeSweepHours` is set. A
    /// repository whose diff cannot be read is walked whole.
    pub(super) fn changes(&mut self, state: &mut State) {
        let hours = self.config.change_sweep_hours;
        let stored = state.changes.take();
        if hours == 0 {
            state.changes_sweep = None;
            state.changes_swept = None;
            return;
        }
        let (diffs, watermarks, repositories, scope_read) =
            self.read_diffs(stored.unwrap_or_default());
        // The config includes identity, actionFirst and envelope settings;
        // the resolved set also binds dynamic midstream membership. A failed
        // membership read cannot validate an old sweep or complete a new one.
        let scope = format!(
            "{:x}",
            Sha256::digest(format!(
                "changes/sweep/v2\0{:?}\0{repositories:?}",
                self.config
            ))
        );
        let (mut coverage, compatible) =
            Sweep::resume(state.changes_sweep.take(), scope, &repositories, self.now);
        let swept = state
            .changes_swept
            .clone()
            .filter(|_| compatible && scope_read);
        let sweep = sweep_due(swept.as_deref(), hours, self.now);
        if sweep && !coverage.active {
            // Start the next round once, not anew on each request-share cut.
            coverage.started = self.now.format(&Rfc3339).unwrap_or_default();
            coverage.covered.clear();
            coverage.active = true;
        }
        wake_queue_waits(&diffs, &mut coverage.queue_waits, &mut coverage.base_waits);
        let (mut tips, mut unread) = Default::default();
        if !sweep {
            (tips, unread) = self.base_moves(&diffs, &watermarks, &mut coverage.base_waits);
        }
        let mut changed = self::changed(&diffs, &watermarks, &coverage);
        for (repo, numbers) in unread {
            if let Some(changed) = changed.get_mut(&repo) {
                changed.extend(numbers);
            }
        }
        let previous_idle = std::mem::take(&mut coverage.idle_epics);
        let epic_repositories = changed
            .keys()
            .filter(|repo| {
                let since = watermarks
                    .repositories
                    .get(*repo)
                    .and_then(|mark| mark.since.as_deref());
                since
                    .and_then(|at| parse_time(at).ok())
                    .zip(parse_time(&coverage.observed).ok())
                    .is_some_and(|(since, observed)| since <= observed)
            })
            .cloned()
            .collect();
        let previous_idle = if !scope_read || previous_idle.len() > epics::OPEN_EPIC_LIMIT {
            BTreeMap::new()
        } else {
            previous_idle
        };
        state.changes_swept = swept.clone();
        state.changes_sweep = Some(coverage.clone());
        let read = diffs.iter().map(|d| d.repositories.len()).sum::<usize>();
        let walk = match (&swept, sweep) {
            (Some(at), false) => format!(
                "{} of {read} repositories narrowed to what changed; the last full walk at {at}",
                changed.len()
            ),
            (Some(at), true) => format!("a full walk, the last at {at}"),
            (None, _) => "a full walk, none recorded before".into(),
        };
        let items: usize = (diffs.iter().flat_map(|d| &d.repositories))
            .map(|r| r.items.len())
            .sum();
        let requests: usize = diffs.iter().map(|d| d.requests).sum();
        let revalidated: usize = diffs.iter().map(|d| d.revalidated).sum();
        self.line(format!(
            "changes: {items} item(s) changed in {read} repositories since their watermarks, {requests} request(s), {revalidated} revalidated; {walk}"
        ));
        self.report.records.borrow_mut().changes = Some(watermarks.clone());
        self.changes = Some(Read {
            diffs,
            state: watermarks,
            changed,
            sweep,
            swept,
            coverage,
            repositories,
            scope_read,
            tips,
            previous_idle,
            epic_repositories,
        });
    }

    /// Only observations stage 3 made this pass survive. A share cut, failed
    /// discovery or failed comment read cannot silently consume a change
    /// when stage 2 moves the store's watermark.
    pub(super) fn changes_epics_walked(&mut self) {
        if self.apply
            && let Some(read) = &mut self.changes
            && let Some(sweep) = self
                .report
                .state
                .as_mut()
                .and_then(|s| s.changes_sweep.as_mut())
        {
            sweep.idle_epics = std::mem::take(&mut read.coverage.idle_epics);
        }
    }

    /// The diff of each repository stage 2 may narrow since `stored`, and
    /// the state the reads leave: `follow` and the midstream forks, and
    /// under `pr.actionFirst` only those in our own space, which its walk
    /// narrows. A repository that fails its read loses its watermark, so
    /// that the next pass reads it from a first window.
    fn read_diffs(
        &mut self,
        stored: diff::State,
    ) -> (Vec<Diff>, diff::State, BTreeSet<String>, bool) {
        let config = self.config;
        let mut scope_read = config.deferred_midstreams.is_empty();
        let midstreams = match &config.midstream {
            None => Vec::new(),
            Some(midstream) => {
                match midstream.discover(&self.client, config.resolved_midstreams.as_deref()) {
                    Ok(read) => {
                        // Stage 2 follows the same, read once.
                        let repositories = read.repositories.clone();
                        self.midstreams = Some(read);
                        repositories
                    }
                    Err(error) => {
                        scope_read = false;
                        self.line(format!(
                            "changes: midstream topic {} unread, so its forks are walked whole: {error:#}",
                            midstream.topic
                        ));
                        Vec::new()
                    }
                }
            }
        };
        let mut seen = BTreeSet::new();
        let repositories: Vec<Followed> = (config.follow.iter().map(|r| (r, false)))
            .chain(midstreams.iter().map(|r| (r, true)))
            .filter(|(r, _)| {
                !config.pr.poll.action_first
                    || poll::our_space(&config.dispatch_repo, &config.bot, r)
            })
            .filter(|(r, _)| seen.insert(r.to_ascii_lowercase()))
            .map(|(name, midstream)| Followed {
                name: name.clone(),
                midstream,
            })
            .collect();
        let hours = config.change_sweep_hours;
        // Unread is not removed. Keep pending checks and the watermarks for
        // deferred forks without reading or counting them as walked.
        seen.extend(config.deferred_midstreams.iter().cloned());
        let mut state = sane(stored, &seen, (self.now, hours));
        let mut diffs = Vec::new();
        for followed in repositories {
            let name = followed.name.clone();
            let scope = Scope {
                repositories: vec![followed],
                operator: config.operator.clone(),
            };
            match diff::read(&self.client, &scope, &mut state, self.now) {
                Ok(diff) => diffs.push(diff),
                Err(error) if budget_spent(&error) => {
                    self.line(format!(
                        "changes: the stage's request share is spent at {name}; it and the repositories after it are walked whole: {error:#}"
                    ));
                    break;
                }
                Err(error) => {
                    self.line(format!(
                        "changes: {name} unread, so it is walked whole: {error:#}"
                    ));
                    state.repositories.remove(&name.to_ascii_lowercase());
                }
            }
        }
        // Each read caps only its own repository's.
        state.pending = std::mem::take(&mut state.pending)
            .into_iter()
            .take(PENDING_LIMIT)
            .collect();
        (diffs, state, seen, scope_read)
    }

    /// Wakes the base waits of the repositories `diffs` narrow whose base
    /// moved, from one read of their tips within the stage's share; returns
    /// the waiters on the tips it could not read, which stage 2 visits.
    /// Their waits keep the tip they were decided at.
    fn base_moves(
        &mut self,
        diffs: &[Diff],
        watermarks: &diff::State,
        waits: &mut BaseWaits,
    ) -> (BaseTips, BTreeMap<String, BTreeSet<u64>>) {
        let read: BTreeSet<String> = (diffs.iter().flat_map(|d| &d.repositories))
            .map(|r| r.repository.to_ascii_lowercase())
            .filter(|repo| narrowed(watermarks, repo))
            .collect();
        let wanted: BTreeSet<_> = base_tips_wanted(waits, |repo| read.contains(repo)).collect();
        if wanted.is_empty() {
            return Default::default();
        }
        let read = base_tips(&self.client, &wanted);
        let tips = read.as_ref().cloned().unwrap_or_default();
        let unread = woken(waits, &wanted, &tips);
        if !unread.is_empty() {
            let names = unread.keys().cloned().collect::<Vec<_>>().join(", ");
            let waiters: usize = unread.values().map(BTreeSet::len).sum();
            self.line(match read {
                Err(error) if budget_spent(&error) => format!(
                    "changes: the stage's request share is spent at the base tips of {names}; their {waiters} base wait(s) are visited: {error:#}"
                ),
                Err(error) => format!(
                    "changes: base tips of {names} unread, so their {waiters} base wait(s) are visited: {error:#}"
                ),
                Ok(_) => format!(
                    "changes: base tips of {names} unread, so their {waiters} base wait(s) are visited"
                ),
            });
        }
        (tips, unread)
    }

    /// The pull requests stage 2's walk may narrow to, by repository.
    pub(super) fn changed(&self) -> BTreeMap<String, BTreeSet<u64>> {
        self.changes
            .as_ref()
            .filter(|read| !read.sweep)
            .map(|read| read.changed.clone())
            .unwrap_or_default()
    }

    /// After stage 2 walked to `outcome`: the watermarks of the repositories
    /// it walked to their end move, and a full walk of every one is the
    /// last; the repositories it narrowed count as read in part.
    pub(super) fn changes_walked(&mut self, outcome: &mut poll::Outcome) {
        let Some(changes) = &mut self.changes else {
            return;
        };
        let applied = self.apply.then_some(self.now);
        let visited = self
            .follows
            .iter()
            .map(|r| r.to_ascii_lowercase())
            .collect();
        let watermarks = walked(changes, outcome, applied, &visited);
        self.report.records.borrow_mut().changes = Some(watermarks);
    }
}

/// [`Scheduler::changes_walked`] of `changes`, at `applied` where the pass
/// applies: the watermarks after it. A repository is consumed where stage 2
/// walked it to its end and held no step there, which a later pass would
/// otherwise not visit again until the next full walk.
fn walked(
    changes: &mut Read,
    outcome: &mut poll::Outcome,
    applied: Option<OffsetDateTime>,
    visited: &BTreeSet<String>,
) -> diff::State {
    // A pull request already labelled for the supervisor waits on it as a
    // skip does; one whose label write was refused is held.
    let labelled = format!("labelled {}", crate::stop::SUPERVISOR_LABEL);
    let waits = |s: &poll::Stepped| {
        matches!(s.action, "wait" | "skip")
            || (s.action == crate::stop::SUPERVISOR_LABEL && s.reason == labelled)
    };
    let held_prs: BTreeSet<_> = (outcome.steps.iter())
        .filter(|s| !s.ran && !waits(s))
        .map(|s| (s.repository.to_ascii_lowercase(), s.number))
        .chain(outcome.lapses_held.iter().cloned())
        .collect();
    let held: BTreeSet<_> = held_prs.iter().map(|(repo, _)| repo.as_str()).collect();
    let undecided = &outcome.undecided;
    let consumed = |repo: &str| !undecided.contains(repo) && !held.contains(repo);
    for diff in &changes.diffs {
        diff.commit_where(&mut changes.state, consumed);
    }
    outcome.state.changes_swept = changes.swept.clone();
    if let Some(now) = applied {
        // Stage 2 decided it again, or a completed full walk forgets waiters
        // that vanished from the listing without appearing in the diff.
        let decided = |repo: &String, number: u64| {
            let full = visited.contains(repo)
                && (changes.sweep || !changes.changed.contains_key(repo))
                && consumed(repo);
            let key = (repo.clone(), number);
            !held_prs.contains(&key) && (full || outcome.decided.contains(&key))
        };
        let queue_waits = &mut changes.coverage.queue_waits;
        queue_waits.retain(|repo, waits| {
            waits.retain(|&number, _| {
                outcome.queue_observations.get(&(repo.clone(), number))
                    == Some(&poll::QueueObservation::HeldMerge)
                    || !decided(repo, number)
            });
            !waits.is_empty()
        });
        let base_waits = &mut changes.coverage.base_waits;
        base_waits.retain(|repo, waits| {
            waits.retain(|&number, _| !decided(repo, number));
            !waits.is_empty()
        });
        let mut tracked = base_waits.values().map(BTreeMap::len).sum::<usize>();
        let mut bases: BTreeSet<_> = base_tips_wanted(base_waits, |_| true).collect();
        for ((repo, number), seen) in &outcome.base_observations {
            let tip = (repo.clone(), seen.base.clone());
            if tracked == BASE_WAIT_LIMIT {
                break;
            }
            let oid = match changes.tips.get(&tip) {
                Some(Some(read)) => read,
                _ => &seen.oid,
            };
            // Past the tip limit, a wait waits for the full walk as before.
            if changes.repositories.contains(repo)
                && *number > 0
                && crate::overlap::validate_branch(&seen.base).is_ok()
                && crate::overlap::oid(oid)
                && (bases.contains(&tip) || bases.len() < BASE_TIP_LIMIT)
            {
                bases.insert(tip);
                let wait = BaseWait {
                    base: seen.base.clone(),
                    oid: Some(oid.clone()),
                };
                let waits = base_waits.entry(repo.clone()).or_default();
                tracked += usize::from(waits.insert(*number, wait).is_none());
            }
        }
        let mut tracked = queue_waits.values().map(BTreeMap::len).sum::<usize>();
        for ((repo, number), observation) in &outcome.queue_observations {
            if tracked == QUEUE_WAIT_LIMIT {
                break;
            }
            if let poll::QueueObservation::Waiting(blocker) = observation
                && changes.repositories.contains(repo)
                && *number > 0
                && *blocker > 0
                && number != blocker
            {
                let waits = queue_waits.entry(repo.clone()).or_default();
                tracked += usize::from(waits.insert(*number, Some(*blocker)).is_none());
            }
        }
        changes.coverage.observed = now.format(&Rfc3339).unwrap_or_default();
        if changes.sweep && changes.scope_read {
            // Absence from undecided proves completion only for repositories
            // actually handed to stage 2, not unread diffs or cursor wraps.
            changes.coverage.covered.extend(
                changes
                    .repositories
                    .intersection(visited)
                    .filter(|repo| !undecided.contains(*repo))
                    .cloned(),
            );
            if !changes.repositories.is_empty() && changes.coverage.covered == changes.repositories
            {
                // Date from the earliest coverage, not the final pass: a
                // slow round must not extend the maximum narrowing interval.
                outcome.state.changes_swept = Some(changes.coverage.started.clone());
                changes.coverage.covered.clear();
                changes.coverage.active = false;
            }
        }
    }
    outcome.state.changes_sweep = Some(changes.coverage.clone());
    // What it left unvisited may wait on the operator as it did.
    (outcome.undecided).extend(outcome.unchanged.keys().cloned());
    changes.state.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> OffsetDateTime {
        parse_time(text).unwrap()
    }

    #[test]
    fn sweeps() {
        let now = at("2027-01-15T12:00:00Z");
        for (swept, due) in [
            (None, true),
            (Some("not a time"), true),
            (Some("2027-01-15T13:00:00Z"), true),
            (Some("2027-01-15T06:00:00Z"), true),
            (Some("2027-01-15T06:00:01Z"), false),
            (Some("2027-01-15T12:00:00Z"), false),
        ] {
            assert_eq!(sweep_due(swept, 6, now), due, "{swept:?}");
        }
    }

    #[test]
    fn coverage_resets_conservatively() {
        let now = at(NOW);
        let repos = ["o/a".into(), "o/b".into()].into();
        let (fresh, _) = Sweep::resume(None, "scope".into(), &repos, now);
        for (name, scope, start, observed, covered, present, valid) in [
            ("resume", "scope", NOW, NOW, vec!["o/a"], true, true),
            (
                "config changed",
                "other",
                NOW,
                NOW,
                vec!["o/a"],
                true,
                false,
            ),
            (
                "repository removed",
                "scope",
                NOW,
                NOW,
                vec!["o/c"],
                true,
                false,
            ),
            (
                "corrupt start",
                "scope",
                "bad",
                NOW,
                vec!["o/a"],
                true,
                false,
            ),
            (
                "corrupt clock",
                "scope",
                NOW,
                "bad",
                vec!["o/a"],
                true,
                false,
            ),
            (
                "clock reversed",
                "scope",
                NOW,
                "2027-01-15T12:01:00Z",
                vec!["o/a"],
                true,
                false,
            ),
            (
                "start after observation",
                "scope",
                "2027-01-15T12:01:00Z",
                NOW,
                vec!["o/a"],
                true,
                false,
            ),
            ("lost state", "scope", NOW, NOW, vec!["o/a"], false, false),
        ] {
            let previous = present.then(|| Sweep {
                scope: scope.into(),
                started: start.into(),
                observed: observed.into(),
                covered: covered.into_iter().map(Into::into).collect(),
                active: true,
                queue_waits: BTreeMap::new(),
                base_waits: BTreeMap::new(),
                idle_epics: BTreeMap::new(),
            });
            let (resumed, compatible) = Sweep::resume(previous, "scope".into(), &repos, now);
            assert_eq!(compatible, valid, "{name}");
            if !valid {
                assert_eq!(resumed, fresh, "{name}");
            }
        }
        // Base waits no pass could have written reset to a full walk too.
        let oid = |c: char| Some(c.to_string().repeat(40));
        let many = |repos: usize, waits: u64, bases: usize| -> BaseWaits {
            (0..repos)
                .map(|r| {
                    let waits = (1..=waits)
                        .map(|n| {
                            let base = format!("b{}", n as usize % bases);
                            (
                                n,
                                BaseWait {
                                    base,
                                    oid: oid('a'),
                                },
                            )
                        })
                        .collect();
                    (["o/a", "o/b"][r].to_owned(), waits)
                })
                .collect()
        };
        let one = |repo: &str, number: u64, base: &str, oid: Option<String>| -> BaseWaits {
            let wait = BaseWait {
                base: base.into(),
                oid,
            };
            [(repo.to_owned(), [(number, wait)].into())].into()
        };
        for (name, waits, valid) in [
            ("tracked", one("o/a", 6, "main", oid('a')), true),
            ("woken", one("o/a", 6, "main", None), true),
            ("tip limit", many(1, 25, 25), true),
            ("past the tip limit", many(1, 26, 26), false),
            // A woken wait's tip is read too, for its next decision.
            (
                "woken past the tip limit",
                {
                    let mut waits = many(1, 26, 26);
                    waits.get_mut("o/a").unwrap().get_mut(&26).unwrap().oid = None;
                    waits
                },
                false,
            ),
            ("wait limit", many(2, 500, 10), true),
            ("past the wait limit", many(2, 501, 10), false),
            ("out of scope", one("o/c", 6, "main", oid('a')), false),
            ("number 0", one("o/a", 0, "main", oid('a')), false),
            ("bad base", one("o/a", 6, "../main", oid('a')), false),
            ("empty base", one("o/a", 6, "", oid('a')), false),
            (
                "short oid",
                one("o/a", 6, "main", Some("abc".into())),
                false,
            ),
            ("bad oid", one("o/a", 6, "main", oid('g')), false),
        ] {
            let previous = Sweep {
                base_waits: waits,
                ..fresh.clone()
            };
            let (resumed, compatible) =
                Sweep::resume(Some(previous.clone()), "scope".into(), &repos, now);
            assert_eq!(compatible, valid, "{name}");
            assert_eq!(resumed == previous, valid, "{name}");
            let json = poll::State {
                interval_seconds: poll::MIN_INTERVAL_SECONDS,
                changes_sweep: Some(previous.clone()),
                ..Default::default()
            }
            .to_json();
            let restored = poll::State::from_json(&json).unwrap().changes_sweep;
            assert_eq!(restored, Some(previous), "{name}");
        }
        let mut json = poll::State {
            interval_seconds: poll::MIN_INTERVAL_SECONDS,
            changes_sweep: Some(fresh),
            ..Default::default()
        }
        .to_json();
        json["changes_sweep"]["covered"] = json!("corrupt");
        assert!(
            poll::State::from_json(&json)
                .unwrap()
                .changes_sweep
                .is_none()
        );
    }

    #[test]
    fn only_verified_walks_accumulate_coverage() {
        for (name, visited, unread, scope_read, applying, complete) in [
            ("finished", vec!["o/a", "o/b"], vec![], true, true, true),
            (
                "failed PR read",
                vec!["o/a", "o/b"],
                vec!["o/b"],
                true,
                true,
                false,
            ),
            (
                "failed repository list",
                vec!["o/a", "o/b"],
                vec!["o/b"],
                true,
                true,
                false,
            ),
            ("outside envelope", vec!["o/a"], vec![], true, true, false),
            (
                "unread membership",
                vec!["o/a", "o/b"],
                vec![],
                false,
                true,
                false,
            ),
            ("preview", vec!["o/a", "o/b"], vec![], true, false, false),
        ] {
            // Cache-store loss or a plausible forged store cannot contribute
            // coverage: only the trusted round and stage-2 outcome can.
            for store in ["cold", "lost", "forged"] {
                let mut read = read(true);
                read.scope_read = scope_read;
                if store != "forged" {
                    read.state = diff::State::default();
                }
                let mut outcome = poll::Outcome::default();
                outcome.undecided = unread.iter().map(|r| r.to_string()).collect();
                // Even a wrapped/cleared share cursor proves nothing alone.
                outcome.state.share_cursor = None;
                let visited = visited.iter().map(|r| r.to_string()).collect();
                walked(&mut read, &mut outcome, applying.then(|| at(NOW)), &visited);
                assert_eq!(
                    outcome.state.changes_swept.as_deref() == Some(NOW),
                    complete,
                    "{name}, {store}"
                );
                if !complete {
                    assert!(
                        !outcome.state.changes_sweep.unwrap().covered.contains("o/b"),
                        "{name}"
                    );
                }
            }
        }
    }

    /// What no pass could have written is dropped: a watermark or first
    /// window ahead of the clock or no time, so that the read starts from
    /// the first window and walks it whole; numbers past a validated list's;
    /// repositories and pending checks out of scope, malformed or too many.
    #[test]
    fn sane_state() {
        let now = at("2027-01-15T12:00:00Z");
        let mut state = diff::State::default();
        for (repo, since, start, numbers) in [
            ("o/past", Some("2027-01-15T11:00:00Z"), None, 99),
            ("o/future", Some("2027-01-16T00:00:00Z"), None, 100),
            (
                "o/garbage",
                Some("yesterday"),
                Some("2027-01-14T12:00:00Z"),
                0,
            ),
            ("o/start", None, Some("2027-01-20T00:00:00Z"), 0),
            ("o/other", Some("2027-01-15T11:00:00Z"), None, 0),
            // Older than a first window and the six hours between walks.
            (
                "o/ancient",
                Some("2027-01-14T05:59:59Z"),
                Some("2000-01-01T00:00:00Z"),
                0,
            ),
            ("o/oldest", Some("2027-01-14T06:00:00Z"), None, 0),
        ] {
            let mark = diff::Watermark {
                since: since.map(Into::into),
                start: start.map(Into::into),
                etag: Some("\"e\"".into()),
                numbers: (1..=numbers).collect(),
                ..Default::default()
            };
            state.repositories.insert(repo.into(), mark);
        }
        state.pending = (1..=PENDING_LIMIT + 5)
            .map(|n| format!("o/past#{n}"))
            .chain(["o/other#1".into(), "o/past#x".into(), "o/past#0".into()])
            .collect();
        let scope = [
            "o/past",
            "o/future",
            "o/garbage",
            "o/start",
            "o/ancient",
            "o/oldest",
        ]
        .map(String::from)
        .into();
        let sane = sane(state, &scope, (now, 6));
        let marks: Vec<_> = (sane.repositories.into_iter())
            .map(|(repo, mark)| (repo, mark.since, mark.start, mark.numbers.len(), mark.etag))
            .collect();
        let some = |at: &str| Some(at.to_owned());
        let etag = some("\"e\"");
        assert_eq!(
            marks,
            [
                ("o/ancient".into(), None, None, 0, etag.clone()),
                ("o/future".into(), None, None, 0, None),
                (
                    "o/garbage".into(),
                    None,
                    some("2027-01-14T12:00:00Z"),
                    0,
                    etag.clone()
                ),
                (
                    "o/oldest".into(),
                    some("2027-01-14T06:00:00Z"),
                    None,
                    0,
                    etag.clone()
                ),
                (
                    "o/past".into(),
                    some("2027-01-15T11:00:00Z"),
                    None,
                    99,
                    etag.clone()
                ),
                ("o/start".into(), None, None, 0, etag),
            ]
        );
        assert_eq!(sane.pending.len(), PENDING_LIMIT);
        assert!(sane.pending.iter().all(|r| r.starts_with("o/past#")));
    }

    /// A diff of `o/a`, which lists #5, and `o/b`, which lists nothing,
    /// read at `NOW` past `o/a`'s committed watermark and from `o/b`'s first
    /// window.
    fn read(sweep: bool) -> Read {
        let repository = |name: &str, items: Vec<diff::Item>| Diff {
            schema: diff::SCHEMA,
            now: NOW.into(),
            repositories: vec![diff::RepositoryDiff {
                repository: name.into(),
                midstream: false,
                since: "2027-01-15T07:55:00Z".into(),
                items,
            }],
            requests: 2,
            revalidated: 1,
        };
        let five = diff::Item {
            reference: "o/a#5".into(),
            ..Default::default()
        };
        let diffs = vec![repository("o/a", vec![five]), repository("o/b", vec![])];
        let mut state = diff::State::default();
        let mark = diff::Watermark {
            since: Some("2027-01-15T08:00:00Z".into()),
            ..Default::default()
        };
        state.repositories.insert("o/a".into(), mark);
        let first = diff::Watermark {
            start: Some("2027-01-14T12:00:00Z".into()),
            ..Default::default()
        };
        state.repositories.insert("o/b".into(), first);
        let coverage = Sweep {
            scope: "test".into(),
            started: NOW.into(),
            observed: NOW.into(),
            covered: BTreeSet::new(),
            active: true,
            queue_waits: BTreeMap::new(),
            base_waits: BTreeMap::new(),
            idle_epics: BTreeMap::new(),
        };
        Read {
            changed: changed(&diffs, &state, &coverage),
            diffs,
            state,
            sweep,
            swept: Some("2027-01-15T06:00:00Z".into()),
            coverage,
            repositories: ["o/a".into(), "o/b".into()].into(),
            scope_read: true,
            tips: BTreeMap::new(),
            previous_idle: BTreeMap::new(),
            epic_repositories: BTreeSet::new(),
        }
    }

    const NOW: &str = "2027-01-15T12:00:00Z";

    /// Only a repository with a committed watermark is narrowed, to the
    /// numbers the diff lists.
    #[test]
    fn narrows_committed_repositories() {
        let expected: BTreeMap<String, BTreeSet<u64>> = [("o/a".into(), [5].into())].into();
        assert_eq!(read(false).changed, expected);
    }

    #[test]
    fn change_sweep_revisits_queue_waiters() {
        for (kind, status, closed_event, wakes) in [
            (diff::Kind::PullRequest, "merged", false, true),
            (diff::Kind::PullRequest, "closed", true, true),
            (diff::Kind::PullRequest, "open", true, true),
            (diff::Kind::PullRequest, "open", false, false),
            (diff::Kind::Issue, "closed", true, false),
        ] {
            let mut first = read(true);
            let visited = first.repositories.clone();
            let mut sweep = poll::Outcome::default();
            sweep.state.interval_seconds = poll::MIN_INTERVAL_SECONDS;
            for (number, blocker) in [(6, 5), (7, 5), (8, 3)] {
                sweep.queue_observations.insert(
                    ("o/a".into(), number),
                    poll::QueueObservation::Waiting(blocker),
                );
            }
            walked(&mut first, &mut sweep, Some(at(NOW)), &visited);
            let saved = poll::State::from_json(&sweep.state.to_json()).unwrap();

            let mut next = read(false);
            next.coverage = saved.changes_sweep.unwrap();
            let item = &mut next.diffs[0].repositories[0].items[0];
            item.kind = kind;
            item.state = status.into();
            if closed_event {
                item.changes.insert(diff::Change::Closed);
            }
            let coverage = &mut next.coverage;
            wake_queue_waits(
                &next.diffs,
                &mut coverage.queue_waits,
                &mut coverage.base_waits,
            );
            next.changed = changed(&next.diffs, &next.state, &next.coverage);
            assert_eq!(
                next.changed["o/a"],
                if wakes { [5, 6, 7].into() } else { [5].into() },
                "{kind:?} {status}"
            );

            // Only #6 was decided before the cut. Its new step no longer
            // waits on #5. The blocker need not be in another diff to retry #7.
            if wakes {
                let mut partial = poll::Outcome::default();
                partial.decided.insert(("o/a".into(), 6));
                partial.undecided.insert("o/a".into());
                walked(&mut next, &mut partial, Some(at(NOW)), &visited);
                next.diffs[0].repositories[0].items.clear();
                assert_eq!(
                    changed(&next.diffs, &next.state, &next.coverage)["o/a"],
                    [7].into()
                );
            }
        }
    }

    /// Base waits recorded by a walk round-trip through trusted state, wake
    /// on a moved or deleted tip of their own base only, keep their tip
    /// where it was not read, drop a waiter the diff shows closed, and stay
    /// woken until stage 2 decides the pull request again.
    #[test]
    fn change_sweep_revisits_base_waiters() {
        let (a, b) = ("a".repeat(40), "b".repeat(40));
        let tip = |base: &str, oid: Option<&String>| (("o/a".into(), base.into()), oid.cloned());
        type Case<'a> = (
            &'a str,
            Vec<((String, String), Option<String>)>,
            Option<&'a str>,
            Vec<u64>,
        );
        let cases: Vec<Case> = vec![
            (
                "unchanged",
                vec![tip("main", Some(&a)), tip("rel", Some(&a))],
                None,
                vec![5],
            ),
            (
                "base-only push",
                vec![tip("main", Some(&b)), tip("rel", Some(&a))],
                None,
                vec![5, 6, 7],
            ),
            (
                "other base pushed",
                vec![tip("main", Some(&a)), tip("rel", Some(&b))],
                None,
                vec![5, 8],
            ),
            (
                "base deleted",
                vec![tip("main", None), tip("rel", Some(&a))],
                None,
                vec![5, 6, 7],
            ),
            ("tips unread", vec![], None, vec![5]),
            (
                "waiter merged",
                vec![tip("main", Some(&b))],
                Some("merged"),
                vec![5, 7],
            ),
            (
                "waiter closed",
                vec![tip("main", Some(&a))],
                Some("closed"),
                vec![5],
            ),
        ];
        for (name, tips, waiter, expected) in cases {
            let mut first = read(true);
            let visited = first.repositories.clone();
            let mut sweep = poll::Outcome::default();
            sweep.state.interval_seconds = poll::MIN_INTERVAL_SECONDS;
            for (repo, number, base, oid) in [
                ("o/a", 6, "main", a.as_str()),
                ("o/a", 7, "main", &a),
                ("o/a", 8, "rel", &a),
                // Not kept: out of scope, malformed or no object id.
                ("o/c", 9, "main", &a),
                ("o/a", 10, "../main", &a),
                ("o/a", 11, "main", ""),
            ] {
                let seen = poll::BaseObservation {
                    base: base.into(),
                    oid: oid.into(),
                };
                sweep.base_observations.insert((repo.into(), number), seen);
            }
            walked(&mut first, &mut sweep, Some(at(NOW)), &visited);
            let saved = poll::State::from_json(&sweep.state.to_json()).unwrap();

            let mut next = read(false);
            next.coverage = saved.changes_sweep.unwrap();
            assert_eq!(
                next.coverage.base_waits["o/a"]
                    .keys()
                    .copied()
                    .collect::<Vec<_>>(),
                [6, 7, 8],
                "{name}"
            );
            // Only the tips the waits name are read, never an unrelated base.
            assert_eq!(
                base_tips_wanted(&next.coverage.base_waits, |_| true).collect::<BTreeSet<_>>(),
                [("o/a".into(), "main".into()), ("o/a".into(), "rel".into())].into(),
                "{name}"
            );
            if let Some(state) = waiter {
                let item = diff::Item {
                    reference: "o/a#6".into(),
                    kind: diff::Kind::PullRequest,
                    state: state.into(),
                    ..Default::default()
                };
                next.diffs[0].repositories[0].items.push(item);
            }
            let coverage = &mut next.coverage;
            wake_queue_waits(
                &next.diffs,
                &mut coverage.queue_waits,
                &mut coverage.base_waits,
            );
            let wanted = base_tips_wanted(&coverage.base_waits, |_| true).collect();
            let unread = woken(
                &mut coverage.base_waits,
                &wanted,
                &tips.into_iter().collect(),
            );
            // Only the waiters on an unread tip are visited, never the
            // repository whole.
            let partly = match (name, waiter) {
                ("tips unread", _) => vec![6, 7, 8],
                (_, Some(_)) => vec![8],
                _ => vec![],
            };
            assert_eq!(
                unread,
                (!partly.is_empty())
                    .then(|| ("o/a".to_string(), partly.into_iter().collect()))
                    .into_iter()
                    .collect(),
                "{name}"
            );
            let mut numbers: Vec<u64> = changed(&next.diffs, &next.state, coverage)["o/a"]
                .iter()
                .copied()
                .filter(|&n| n != 6 || waiter.is_none())
                .collect();
            numbers.sort();
            assert_eq!(numbers, expected, "{name}");
            if waiter.is_some() {
                assert!(!coverage.base_waits["o/a"].contains_key(&6), "{name}");
            }
        }

        // One repository's tips read and another's not: only the unread
        // one's waiter is visited, and the read one's moved base still wakes.
        let one = |oid: &String| BaseWait {
            base: "main".into(),
            oid: Some(oid.clone()),
        };
        let mut waits: BaseWaits = [
            ("o/a".into(), [(6, one(&a))].into()),
            ("o/b".into(), [(9, one(&a))].into()),
        ]
        .into();
        let wanted = base_tips_wanted(&waits, |_| true).collect();
        let tips = [(("o/a".into(), "main".into()), Some(b.clone()))].into();
        assert_eq!(
            woken(&mut waits, &wanted, &tips),
            [("o/b".into(), [9].into())].into()
        );
        assert_eq!(
            (waits["o/a"][&6].oid.clone(), waits["o/b"][&9].oid.clone()),
            (None, Some(a.clone()))
        );

        // Stage 2 decided #6, and the request share cut it before #7: #7
        // stays woken without another push. #6 records the tip stage 0 read,
        // not its `baseRefOid` snapshot from an older head push, so an
        // unmoved base does not wake it again.
        let c = "c".repeat(40);
        let mut next = read(false);
        next.tips = [(("o/a".into(), "main".into()), Some(c.clone()))].into();
        let waits: BTreeMap<u64, BaseWait> = [6, 7]
            .map(|n| {
                let wait = BaseWait {
                    base: "main".into(),
                    oid: None,
                };
                (n, wait)
            })
            .into();
        next.coverage.base_waits = [("o/a".into(), waits)].into();
        let visited = next.repositories.clone();
        let mut partial = poll::Outcome::default();
        partial.decided.insert(("o/a".into(), 6));
        partial.undecided.insert("o/a".into());
        let seen = poll::BaseObservation {
            base: "main".into(),
            oid: b.clone(),
        };
        partial.base_observations.insert(("o/a".into(), 6), seen);
        walked(&mut next, &mut partial, Some(at(NOW)), &visited);
        next.diffs[0].repositories[0].items.clear();
        assert_eq!(
            changed(&next.diffs, &next.state, &next.coverage)["o/a"],
            [7].into()
        );
        assert_eq!(next.coverage.base_waits["o/a"][&6].oid, Some(c.clone()));
        let wanted = base_tips_wanted(&next.coverage.base_waits, |_| true).collect();
        let tips = [(("o/a".into(), "main".into()), Some(c.clone()))].into();
        woken(&mut next.coverage.base_waits, &wanted, &tips);
        assert_eq!(next.coverage.base_waits["o/a"][&6].oid, Some(c.clone()));

        // A full walk that decided #7 as no longer waiting forgets it.
        let mut full = read(true);
        full.coverage = next.coverage.clone();
        let mut outcome = poll::Outcome::default();
        outcome.decided.insert(("o/a".into(), 7));
        walked(&mut full, &mut outcome, Some(at(NOW)), &visited);
        assert!(full.coverage.base_waits.is_empty());
    }

    /// A walk records base waits only up to what [`Sweep::resume`] accepts:
    /// the first [`BASE_TIP_LIMIT`] bases and [`BASE_WAIT_LIMIT`] waits in
    /// key order, so that the next pass keeps its coverage.
    #[test]
    fn walks_bound_base_waits() {
        let oid = "a".repeat(40);
        for (name, bases, waits) in [("tips", 30, 60), ("waits", 2, 1100)] {
            let mut changes = read(true);
            let visited = changes.repositories.clone();
            let mut outcome = poll::Outcome::default();
            for number in 1..=waits {
                let seen = poll::BaseObservation {
                    base: format!("b{:02}", number % bases),
                    oid: oid.clone(),
                };
                outcome
                    .base_observations
                    .insert(("o/a".into(), number), seen);
            }
            walked(&mut changes, &mut outcome, Some(at(NOW)), &visited);
            let kept = &changes.coverage.base_waits["o/a"];
            let bases: BTreeSet<_> = kept.values().map(|w| w.base.clone()).collect();
            if name == "tips" {
                assert_eq!(bases.len(), BASE_TIP_LIMIT, "{name}");
                assert_eq!(kept.len(), 2 * BASE_TIP_LIMIT, "{name}");
                assert!(
                    kept.keys().all(|n| *n <= 25 || (31..=55).contains(n)),
                    "{name}"
                );
            } else {
                assert_eq!(kept.len(), BASE_WAIT_LIMIT, "{name}");
                assert_eq!(
                    kept.keys().last(),
                    Some(&(BASE_WAIT_LIMIT as u64)),
                    "{name}"
                );
            }
            let (_, compatible) = Sweep::resume(
                Some(changes.coverage.clone()),
                "test".into(),
                &visited,
                at(NOW),
            );
            assert!(compatible, "{name}");
        }
    }

    /// One request reads every tip: a moved or unchanged tip, a deleted
    /// branch (`null`), and, as unread, a repository GitHub did not return,
    /// a missing `ref` or a tip that is no object id.
    #[test]
    fn base_tips_read() {
        struct Answer(Value, Cell<usize>);
        impl Transport for Answer {
            fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
                self.1.set(self.1.get() + 1);
                assert!(query.starts_with("query($o0:String! $n0:String! $b0:String!"));
                assert_eq!(variables["b1"], "refs/heads/main");
                Ok(self.0.clone())
            }
        }
        let wanted: BTreeSet<(String, String)> = [
            ("o/a", "gone"),
            ("o/a", "main"),
            ("o/b", "main"),
            ("o/c", "main"),
            ("o/d", "main"),
        ]
        .map(|(r, b)| (r.into(), b.into()))
        .into();
        let oid = "c".repeat(40);
        let client = Answer(
            json!({
                "t0": {"ref": null},
                "t1": {"ref": {"target": {"oid": oid}}},
                "t2": null,
                "t3": {},
                "t4": {"ref": {"target": {"oid": "short"}}},
            }),
            Cell::new(0),
        );
        let tips = base_tips(&client, &wanted).unwrap();
        assert_eq!(client.1.get(), 1);
        assert_eq!(
            tips,
            [
                (("o/a".into(), "gone".into()), None),
                (("o/a".into(), "main".into()), Some(oid))
            ]
            .into()
        );
        let past: BTreeSet<(String, String)> = (0..=BASE_TIP_LIMIT)
            .map(|n| ("o/a".into(), format!("b{n}")))
            .collect();
        assert!(base_tips(&client, &past).is_err());
        assert_eq!(client.1.get(), 1);
    }

    /// The watermarks move where the walk ended and held no step, and a
    /// full walk of the diff's repositories to their end in an applying
    /// pass is the last, whatever stage 2 left of others; a narrowed
    /// repository reads as in part for the hold snapshot.
    #[test]
    fn walks_commit() {
        let since = |state: &diff::State, repo: &str| state.repositories[repo].since.clone();
        let now = Some(NOW.to_owned());
        let last = Some("2027-01-15T06:00:00Z".to_owned());
        let step = |action: &'static str| poll::Stepped {
            repository: "O/A".into(),
            number: 5,
            head: "abc".into(),
            action,
            reason: "why".into(),
            ran: false,
            moved_at: None,
            waiting: poll::WaitReason::Person,
        };
        type Case<'a> = (
            &'a str,
            bool,
            Vec<&'a str>,
            Vec<&'a str>,
            Vec<poll::Stepped>,
            bool,
            &'a Option<String>,
            &'a Option<String>,
            &'a Option<String>,
        );
        let cases: Vec<Case> = vec![
            (
                "narrowed",
                false,
                vec![],
                vec!["o/a"],
                vec![],
                true,
                &now,
                &now,
                &last,
            ),
            (
                "cut at o/b",
                false,
                vec!["o/b"],
                vec![],
                vec![],
                true,
                &now,
                &None,
                &last,
            ),
            (
                "held fix",
                false,
                vec![],
                vec![],
                vec![step("fix")],
                true,
                &None,
                &now,
                &last,
            ),
            (
                "a wait",
                false,
                vec![],
                vec![],
                vec![step("wait")],
                true,
                &now,
                &now,
                &last,
            ),
            (
                "a supervisor hold",
                false,
                vec![],
                vec![],
                vec![poll::Stepped {
                    reason: format!("labelled {}", crate::stop::SUPERVISOR_LABEL),
                    ..step(crate::stop::SUPERVISOR_LABEL)
                }],
                true,
                &now,
                &now,
                &last,
            ),
            (
                "a supervisor label refused",
                false,
                vec![],
                vec![],
                vec![step(crate::stop::SUPERVISOR_LABEL)],
                true,
                &None,
                &now,
                &last,
            ),
            (
                "swept",
                true,
                vec![],
                vec![],
                vec![],
                true,
                &now,
                &now,
                &now,
            ),
            (
                "swept, a fix held",
                true,
                vec![],
                vec![],
                vec![step("fix")],
                true,
                &None,
                &now,
                &now,
            ),
            (
                "swept, other cut",
                true,
                vec!["o/x"],
                vec![],
                vec![],
                true,
                &now,
                &now,
                &now,
            ),
            (
                "sweep cut",
                true,
                vec!["o/a"],
                vec![],
                vec![],
                true,
                &None,
                &now,
                &last,
            ),
            (
                "swept in preview",
                true,
                vec![],
                vec![],
                vec![],
                false,
                &now,
                &now,
                &last,
            ),
        ];
        for (name, sweep, undecided, unchanged, steps, applied, a, b, swept) in cases {
            let mut changes = read(sweep);
            let mut outcome = poll::Outcome::default();
            outcome.undecided = undecided.iter().map(|r| r.to_string()).collect();
            outcome.unchanged = unchanged.iter().map(|r| (r.to_string(), 2)).collect();
            outcome.steps = steps;
            let applied = applied.then(|| at(NOW));
            let visited = changes.repositories.clone();
            let state = walked(&mut changes, &mut outcome, applied, &visited);
            let a_since = since(&state, "o/a");
            let a_expected = a.clone().or(Some("2027-01-15T08:00:00Z".into()));
            assert_eq!(a_since, a_expected, "{name}");
            assert_eq!(&since(&state, "o/b"), b, "{name}");
            assert_eq!(&outcome.state.changes_swept, swept, "{name}");
            let partial: BTreeSet<String> = (undecided.iter().chain(&unchanged))
                .map(|r| r.to_string())
                .collect();
            assert_eq!(outcome.undecided, partial, "{name}");
        }
        // A stop lapse a cap held back holds the repository, though the
        // PR's own step waits on the operator.
        let mut changes = read(false);
        let mut outcome = poll::Outcome::default();
        outcome.steps = vec![step("wait")];
        outcome.lapses_held = [("o/a".to_owned(), 5)].into();
        let visited = changes.repositories.clone();
        let state = walked(&mut changes, &mut outcome, Some(at(NOW)), &visited);
        assert_eq!(since(&state, "o/a"), Some("2027-01-15T08:00:00Z".into()));
        assert_eq!(since(&state, "o/b"), now);
    }
}
