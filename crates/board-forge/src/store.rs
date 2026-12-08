//! The pass's machine-state store (docs/pass/state-store.md#the-state-store): a SQLite
//! database the caller carries between applying passes, in the Actions
//! cache with an artifact fallback (agent-board#1052).
//!
//! It indexes the dispatch records, triage verdicts and accepted plans the
//! pass makes or reads, and its latest hold snapshot. The comments stay the
//! source of those decisions: they are written, never read for one, so a
//! lost, stale or forged database cannot change them. A missing or unusable
//! database is replaced by an empty one, which refills from the comments
//! each later pass reads.
//!
//! It also keeps the changes diff's watermarks ([`changes`]), which
//! `changeSweepHours` reads to narrow the pull request walk: a forged one
//! can only leave a pull request unvisited until the next full sweep, whose
//! time the trusted `state` keeps.
//!
//! Beside it, in a database of their own ([`steps_path`]), it keeps stage
//! 2's last step for each of the bot's open pull requests ([`steps`]),
//! which `agent-board why` displays and no pass reads. They stay out of the
//! store's schema: a build from before them rebuilds a store of a newer
//! schema, which would cost the store its records on a rollback.
use crate::changes::diff;
use crate::github::DEFAULT_HOST;
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags, params};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use time::OffsetDateTime;

/// The schema, one migration a version: `user_version` counts those
/// applied. Append; never edit one that shipped.
const MIGRATIONS: &[&str] = &[
    "CREATE TABLE dispatches (
        record TEXT PRIMARY KEY,
        item TEXT NOT NULL,
        kind TEXT,
        pool TEXT,
        plan TEXT,
        run INTEGER,
        seen INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX dispatches_item ON dispatches (item);
    CREATE TABLE verdicts (
        comment TEXT PRIMARY KEY,
        item TEXT NOT NULL,
        verdict TEXT NOT NULL,
        operator TEXT,
        at INTEGER NOT NULL,
        seen INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX verdicts_item ON verdicts (item);",
    "CREATE TABLE plans (
        item TEXT PRIMARY KEY,
        plan TEXT NOT NULL,
        kind TEXT NOT NULL,
        seen INTEGER NOT NULL
    ) STRICT;
    CREATE TABLE holds (
        item TEXT,
        epic INTEGER NOT NULL,
        kind TEXT NOT NULL,
        reason TEXT NOT NULL,
        operator INTEGER NOT NULL,
        since TEXT NOT NULL
    ) STRICT;",
    "CREATE TABLE changes (state TEXT NOT NULL) STRICT;",
];

/// The schema version this build writes.
pub const STORE_SCHEMA: usize = MIGRATIONS.len();

/// A larger file is not opened but rebuilt: the cache restores whatever
/// it holds, and a pass should not spend its time on a runaway database.
pub const STORE_BYTES: u64 = 64 * 1024 * 1024;

/// The steps database's schema, as [`MIGRATIONS`] is the store's.
const STEPS_MIGRATIONS: &[&str] = &["CREATE TABLE steps (
        item TEXT PRIMARY KEY,
        head TEXT NOT NULL,
        action TEXT NOT NULL,
        reason TEXT NOT NULL,
        ran INTEGER NOT NULL,
        waiting TEXT NOT NULL CHECK (waiting IN ('person', 'unreviewed', 'followed', 'run', 'queue')),
        since INTEGER,
        operator TEXT,
        blocked_by TEXT,
        seen INTEGER NOT NULL
    ) STRICT;
    CREATE TABLE written (at INTEGER NOT NULL) STRICT;"];

/// The largest steps database opened, and the most they are written to:
/// steps past it are not recorded.
pub const STEPS_BYTES: u64 = 4 * 1024 * 1024;

/// The steps database's name: the store's with this appended.
const STEPS_SUFFIX: &str = "-steps";

/// The steps database's `application_id`, in its header ("abst"): its
/// path is derived, not configured, so a rebuild replaces only a database
/// that carries it, never another file that happens to sit there.
const STEPS_APPLICATION_ID: i32 = 0x6162_7374;

/// One database's migrations, the largest file of it opened, and the
/// `application_id` it is created with and must carry to be replaced:
/// none for the store, whose configured path names it.
struct Schema {
    migrations: &'static [&'static str],
    bytes: u64,
    application_id: Option<i32>,
}

const STORE: Schema = Schema {
    migrations: MIGRATIONS,
    bytes: STORE_BYTES,
    application_id: None,
};

const STEPS: Schema = Schema {
    migrations: STEPS_MIGRATIONS,
    bytes: STEPS_BYTES,
    application_id: Some(STEPS_APPLICATION_ID),
};

/// The longest pull request key a step names or is stored under; a longer
/// one is no `OWNER/REPO#N` key the pass writes.
pub const STEP_KEY_BYTES: usize = 512;

/// Rows no pass has seen for this long are dropped, so the database stays
/// bounded; a later read of their comments records them again.
pub const STORE_RETENTION_DAYS: i64 = 90;

/// A dispatch record comment: one the pass posted, whose kind, pool and
/// run it knows, or one it read, whose plan it knows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dispatch {
    /// The issue's key ([`crate::pass::key`]).
    pub item: String,
    pub kind: Option<String>,
    pub pool: Option<String>,
    /// The plan id its marker names ([`crate::plan::plan_id`]).
    pub plan: Option<String>,
    pub run: Option<u64>,
}

/// A triage verdict the pass trusted: the bot's, unedited but by a writer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub item: String,
    pub verdict: String,
    pub operator: Option<String>,
    /// When its comment was posted.
    pub at: OffsetDateTime,
}

/// A plan stage 4 accepted for an issue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The plan id ([`crate::plan::plan_id`]).
    pub id: String,
    pub kind: String,
}

/// One entry of the pass's hold snapshot ([`crate::pass::holds::Published`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hold {
    /// `OWNER/REPO#N`; none for a hold of every new run.
    pub item: Option<String>,
    pub epic: bool,
    pub kind: String,
    pub reason: String,
    pub operator: bool,
    pub since: String,
}

/// Who advances a step's wait ([`crate::poll::WaitReason`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waiting {
    Person,
    Unreviewed,
    Followed,
    Run,
    Queue,
}

impl Waiting {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Unreviewed => "unreviewed",
            Self::Followed => "followed",
            Self::Run => "run",
            Self::Queue => "queue",
        }
    }

    fn parse(text: &str) -> Result<Self> {
        Ok(match text {
            "person" => Self::Person,
            "unreviewed" => Self::Unreviewed,
            "followed" => Self::Followed,
            "run" => Self::Run,
            "queue" => Self::Queue,
            other => bail!("unknown waiting kind {other:?}"),
        })
    }
}

/// The last step stage 2 decided for one of the bot's open pull requests
/// ([`crate::poll::Stepped`]), for `agent-board why` to display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub head: String,
    pub action: String,
    pub reason: String,
    pub ran: bool,
    pub waiting: Waiting,
    /// When the followed work began, where known.
    pub since: Option<OffsetDateTime>,
    /// The kind of its wait on the operator ([`crate::poll::Wait::kind`]).
    pub operator: Option<String>,
    /// The `OWNER/REPO#N` key of the older pull request it waits to land.
    pub blocked_by: Option<String>,
}

/// One stage 2 walk's steps, keyed by `OWNER/REPO#N` lower case.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Steps {
    pub steps: BTreeMap<String, Step>,
    /// The repositories, lower case, that stage 2 walked to their end in
    /// full: their stored steps that this walk did not decide are dropped,
    /// so a closed pull request's goes. Others keep theirs.
    pub walked: BTreeSet<String>,
    /// Confirmed merged or closed PRs, including in narrowed walks.
    pub terminal: BTreeSet<String>,
    /// After complete authored discovery, the configured or discovered repos
    /// that may still have bot PRs, including those not walked this turn.
    pub discovered: Option<BTreeSet<String>>,
}

impl Steps {
    /// The steps of stage 2's `outcome` over the repositories it was given,
    /// `follows`: those it neither left undecided nor narrowed to the
    /// changed pull requests were walked in full. A handed-over repository
    /// among them has no step of the bot's to keep.
    pub fn of(follows: &[String], outcome: &crate::poll::Outcome) -> Self {
        let key = |repo: &str, number: u64| format!("{repo}#{number}").to_ascii_lowercase();
        let operator: BTreeMap<_, _> = (outcome.waits.iter())
            .map(|w| (key(&w.repository, w.number), w.kind))
            .collect();
        let steps = (outcome.steps.iter())
            .map(|s| {
                use crate::poll::WaitReason;
                let item = key(&s.repository, s.number);
                let (waiting, since) = match s.waiting {
                    WaitReason::Person => (Waiting::Person, None),
                    WaitReason::Unreviewed => (Waiting::Unreviewed, None),
                    WaitReason::Followed { since } => (Waiting::Followed, since),
                    WaitReason::Run { since } => (Waiting::Run, since),
                    WaitReason::Queue { .. } => (Waiting::Queue, None),
                };
                let step = Step {
                    head: s.head.clone(),
                    action: s.action.into(),
                    reason: s.reason.clone(),
                    ran: s.ran,
                    waiting,
                    since,
                    operator: operator.get(&item).map(|kind| (*kind).into()),
                    blocked_by: s.blocked_by.as_deref().map(str::to_ascii_lowercase),
                };
                (item, step)
            })
            .collect();
        let walked = (follows.iter())
            .map(|r| r.to_ascii_lowercase())
            .filter(|r| !outcome.undecided.contains(r) && !outcome.unchanged.contains_key(r))
            .collect();
        Self {
            steps,
            walked,
            terminal: outcome
                .terminal
                .iter()
                .map(|(repo, number)| key(repo, *number))
                .collect(),
            discovered: None,
        }
    }
}

/// What one pass saw, keyed by comment URL, plans by their issue's key;
/// written by [`save`].
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Records {
    pub dispatches: BTreeMap<String, Dispatch>,
    pub verdicts: BTreeMap<String, Verdict>,
    pub plans: BTreeMap<String, Plan>,
    /// The pass's hold snapshot, which replaces the last; none leaves it.
    pub holds: Option<Vec<Hold>>,
    /// The changes diff's state after stage 0, which replaces the last;
    /// none leaves it.
    pub changes: Option<diff::State>,
    /// Stage 2's steps, which [`record_steps`] upserts, not [`save`]; none
    /// where stage 2 did not finish.
    pub steps: Option<Steps>,
}

impl Records {
    /// Add `dispatch` of the comment `record`, filling in what an earlier
    /// sighting this pass left unknown.
    pub fn dispatch(&mut self, record: &str, dispatch: Dispatch) {
        let known = self.dispatches.entry(record.into()).or_default();
        *known = Dispatch {
            item: dispatch.item,
            kind: dispatch.kind.or(known.kind.take()),
            pool: dispatch.pool.or(known.pool.take()),
            plan: dispatch.plan.or(known.plan.take()),
            run: dispatch.run.or(known.run),
        };
    }

    /// Add the triage `verdict` of the comment at `url`, where its URL names
    /// the issue.
    pub fn verdict(
        &mut self,
        url: &str,
        verdict: &str,
        operator: Option<String>,
        at: OffsetDateTime,
    ) {
        if let Some(item) = comment_item(url) {
            let verdict = verdict.to_owned();
            let entry = Verdict {
                item,
                verdict,
                operator,
                at,
            };
            self.verdicts.insert(url.into(), entry);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.dispatches.is_empty()
            && self.verdicts.is_empty()
            && self.plans.is_empty()
            && self.holds.is_none()
            && self.changes.is_none()
            && self.steps.is_none()
    }
}

/// The issue key of a comment's `url`, `…/OWNER/REPO/issues/N#…` (or
/// `pull`), as [`crate::pass::key`] has it.
fn comment_item(url: &str) -> Option<String> {
    let url = url::Url::parse(url).ok()?;
    let segments: Vec<_> = url.path_segments()?.collect();
    let [.., owner, repo, "issues" | "pull", number] = segments[..] else {
        return None;
    };
    let number: u64 = number.parse().ok()?;
    let repo = format!("{owner}/{repo}#{number}");
    let key = match url.host_str()? {
        DEFAULT_HOST => repo,
        host => format!("{host}/{repo}"),
    };
    Some(key.to_ascii_lowercase())
}

/// What [`save`] found and left.
#[derive(Debug, PartialEq, Eq)]
pub struct Saved {
    /// Why the database was replaced by an empty one, where it was.
    pub rebuilt: Option<String>,
    pub dispatches: u64,
    pub verdicts: u64,
    pub plans: u64,
    pub holds: u64,
    /// Repositories with a changes watermark, where this pass saved them.
    pub watermarks: Option<u64>,
}

/// Record `records` at `now` in the database at `path`, migrating it to
/// [`STORE_SCHEMA`], or rebuilding it where it is missing or unusable.
/// Any failure to open it rebuilds it, which suits an index that the
/// comments refill; state with no other copy will need to tell a damaged
/// database from a transient error first. Its steps are left to
/// [`record_steps`].
pub fn save(path: &Path, records: &Records, now: OffsetDateTime) -> Result<Saved> {
    let (mut connection, rebuilt) = open_or_rebuild(path, &STORE)?;
    let seen = now.unix_timestamp();
    let tx = connection.transaction().context("store transaction")?;
    for (record, d) in &records.dispatches {
        // SQLite's integers are signed; no run id comes near the bound.
        let run = d.run.and_then(|run| i64::try_from(run).ok());
        tx.execute(
            "INSERT INTO dispatches (record, item, kind, pool, plan, run, seen)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (record) DO UPDATE SET item = excluded.item,
               kind = coalesce(excluded.kind, kind), pool = coalesce(excluded.pool, pool),
               plan = coalesce(excluded.plan, plan), run = coalesce(excluded.run, run),
               seen = excluded.seen",
            params![record, d.item, d.kind, d.pool, d.plan, run, seen],
        )
        .context("record a dispatch")?;
    }
    for (comment, v) in &records.verdicts {
        tx.execute(
            "INSERT INTO verdicts (comment, item, verdict, operator, at, seen)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (comment) DO UPDATE SET item = excluded.item,
               verdict = excluded.verdict, operator = excluded.operator,
               at = excluded.at, seen = excluded.seen",
            params![
                comment,
                v.item,
                v.verdict,
                v.operator,
                v.at.unix_timestamp(),
                seen
            ],
        )
        .context("record a verdict")?;
    }
    for (item, p) in &records.plans {
        tx.execute(
            "INSERT INTO plans (item, plan, kind, seen) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (item) DO UPDATE SET plan = excluded.plan,
               kind = excluded.kind, seen = excluded.seen",
            params![item, p.id, p.kind, seen],
        )
        .context("record a plan")?;
    }
    if let Some(holds) = &records.holds {
        tx.execute("DELETE FROM holds", [])
            .context("replace the holds")?;
        for h in holds {
            tx.execute(
                "INSERT INTO holds (item, epic, kind, reason, operator, since)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![h.item, h.epic, h.kind, h.reason, h.operator, h.since],
            )
            .context("record a hold")?;
        }
    }
    if let Some(changes) = &records.changes {
        let state = serde_json::to_string(&changes.to_json()?)?;
        tx.execute("DELETE FROM changes", [])
            .context("replace the changes state")?;
        tx.execute("INSERT INTO changes (state) VALUES (?1)", [state])
            .context("record the changes state")?;
    }
    // Counted only as saved: decoding a row a cache planted would fail the
    // save of everything else.
    let watermarks = records.changes.as_ref().map(|changes| {
        (changes.repositories.values())
            .filter(|mark| mark.since.is_some())
            .count() as u64
    });
    let expired = expired(seen);
    for table in ["dispatches", "verdicts", "plans"] {
        tx.execute(&format!("DELETE FROM {table} WHERE seen < ?1"), [expired])
            .context("expire old rows")?;
    }
    let saved = Saved {
        rebuilt,
        dispatches: count(&tx, "dispatches")?,
        verdicts: count(&tx, "verdicts")?,
        plans: count(&tx, "plans")?,
        holds: count(&tx, "holds")?,
        watermarks,
    };
    tx.commit().context("commit the store")?;
    Ok(saved)
}

/// Rows seen before this, at `seen`, are past [`STORE_RETENTION_DAYS`].
fn expired(seen: i64) -> i64 {
    seen - STORE_RETENTION_DAYS * 24 * 60 * 60
}

fn count(connection: &Connection, table: &str) -> Result<u64> {
    let sql = format!("SELECT count(*) FROM {table}");
    let count: i64 = connection.query_row(&sql, [], |row| row.get(0))?;
    Ok(count.unsigned_abs())
}

/// The steps database beside the store at `store`.
pub fn steps_path(store: &Path) -> std::path::PathBuf {
    sibling(store, STEPS_SUFFIX)
}

/// What [`record_steps`] found and left.
#[derive(Debug, PartialEq, Eq)]
pub struct StepsSaved {
    /// Why the steps database was replaced by an empty one, where it was.
    pub rebuilt: Option<String>,
    pub steps: u64,
    /// This pass's steps were not recorded: they would take the database
    /// past [`STEPS_BYTES`].
    pub full: bool,
}

/// Record `steps` at `now`, display only, in the steps database beside the
/// store at `store` ([`steps_path`]), rebuilding it as [`save`] does the
/// store. A write that would take it past [`STEPS_BYTES`] is rolled back
/// whole and the steps not recorded.
pub fn record_steps(store: &Path, steps: &Steps, now: OffsetDateTime) -> Result<StepsSaved> {
    let (mut connection, rebuilt) = open_or_rebuild(&steps_path(store), &STEPS)?;
    let seen = now.unix_timestamp();
    let tx = connection.transaction().context("steps transaction")?;
    let written = within_bound(&tx, STEPS_BYTES, || {
        tx.execute("DELETE FROM steps WHERE seen < ?1", [expired(seen)])
            .context("expire old steps")?;
        save_steps(&tx, steps, seen)?;
        // When stage 2 last recorded its steps, not when anything was
        // saved: a pass whose walk failed leaves the steps as old as they are.
        tx.execute("DELETE FROM written", [])
            .context("replace the steps' time")?;
        tx.execute("INSERT INTO written (at) VALUES (?1)", [seen])
            .context("record the steps' time")?;
        Ok(())
    })?;
    let full = written.is_none();
    if full {
        // Dropped, it rolls back what SQLite has not.
        drop(tx);
    } else {
        tx.commit().context("commit the steps")?;
    }
    Ok(StepsSaved {
        rebuilt,
        steps: count(&connection, "steps")?,
        full,
    })
}

/// Drop the rows of each repository walked in full, then upsert `steps`,
/// so a walked repository keeps only those the walk decided.
fn save_steps(tx: &Connection, steps: &Steps, seen: i64) -> Result<()> {
    // Compared as bytes, in SQL: a key a cache planted, in any encoding,
    // is never decoded here to fail the save.
    if let Some(discovered) = &steps.discovered {
        tx.execute(
            "DELETE FROM steps WHERE substr(CAST(item AS BLOB), 1, instr(CAST(item AS BLOB), x'23') - 1)
                NOT IN (SELECT CAST(value AS BLOB) FROM json_each(?1))",
            [serde_json::to_string(discovered)?],
        )
        .context("drop steps outside complete repository discovery")?;
    }
    for repo in &steps.walked {
        tx.execute(
            "DELETE FROM steps WHERE substr(CAST(item AS BLOB), 1, length(CAST(?1 AS BLOB)))
               = CAST(?1 AS BLOB)",
            [format!("{repo}#")],
        )
        .context("drop a walked repository's steps")?;
    }
    for (item, s) in &steps.steps {
        if steps.terminal.contains(item) {
            continue;
        }
        tx.execute(
            "INSERT INTO steps (item, head, action, reason, ran, waiting, since, operator,
               blocked_by, seen)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT (item) DO UPDATE SET head = excluded.head,
               action = excluded.action, reason = excluded.reason, ran = excluded.ran,
               waiting = excluded.waiting, since = excluded.since,
               operator = excluded.operator, blocked_by = excluded.blocked_by,
               seen = excluded.seen",
            params![
                item,
                s.head,
                s.action,
                s.reason,
                s.ran,
                s.waiting.as_str(),
                s.since.map(OffsetDateTime::unix_timestamp),
                s.operator,
                s.blocked_by,
                seen
            ],
        )
        .context("record a step")?;
    }
    for item in &steps.terminal {
        tx.execute("DELETE FROM steps WHERE item = ?1", [item])
            .context("drop a terminal pull request's step")?;
    }
    Ok(())
}

/// What [`steps`] read: when an applying pass last recorded stage 2's
/// steps, and the last step of each pull request it keeps.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Stored {
    pub written: Option<OffsetDateTime>,
    pub steps: BTreeMap<String, Step>,
}

/// The steps in the steps database beside the store at `store`
/// ([`steps_path`]), read only, for display: a missing, unusable or
/// unmigrated database is an error, never rebuilt here.
pub fn steps(store: &Path) -> Result<Stored> {
    let path = steps_path(store);
    let (connection, version) = inspect(&path, OpenFlags::SQLITE_OPEN_READ_ONLY, &STEPS)?;
    ensure!(
        version == STEPS_MIGRATIONS.len(),
        "schema {version} has no steps; an applying pass of this build records them"
    );
    let written: Option<i64> = connection
        .query_row("SELECT max(at) FROM written", [], |row| row.get(0))
        .context("read the steps' time")?;
    let mut statement = connection
        .prepare(
            "SELECT item, head, action, reason, ran, waiting, since, operator, blocked_by
             FROM steps",
        )
        .context("read the steps")?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                (row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?),
                (
                    row.get::<_, String>(5)?,
                    row.get::<_, Option<i64>>(6)?,
                    row.get(7)?,
                    row.get(8)?,
                ),
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()
        .context("read the steps")?;
    let time = |at: i64| {
        OffsetDateTime::from_unix_timestamp(at).with_context(|| format!("timestamp {at}"))
    };
    let mut steps = BTreeMap::new();
    for (item, (head, action, reason, ran), (waiting, since, operator, blocked_by)) in rows {
        // A forged key's length would be compared and ordered at every
        // link of every chain through it.
        let blocked_by: Option<String> = blocked_by;
        for key in std::iter::once(&item).chain(&blocked_by) {
            ensure!(
                key.len() <= STEP_KEY_BYTES,
                "a step key of {} bytes, past {STEP_KEY_BYTES}",
                key.len()
            );
        }
        let step = Step {
            head,
            action,
            reason,
            ran,
            waiting: Waiting::parse(&waiting).with_context(|| format!("step of {item}"))?,
            since: since.map(time).transpose()?,
            operator,
            blocked_by,
        };
        steps.insert(item, step);
    }
    Ok(Stored {
        written: written.map(time).transpose()?,
        steps,
    })
}

/// The changes diff's state in the database at `path`, read only: none
/// where the database has none yet, as one of an older schema. A database
/// [`save`] would rebuild is an error, which the caller reads as none.
pub fn changes(path: &Path) -> Result<Option<diff::State>> {
    let (connection, version) = inspect(path, OpenFlags::SQLITE_OPEN_READ_ONLY, &STORE)?;
    if version < CHANGES_SCHEMA {
        return Ok(None);
    }
    stored_changes(&connection)
}

/// The schema version that added the `changes` table.
const CHANGES_SCHEMA: usize = 3;

fn stored_changes(connection: &Connection) -> Result<Option<diff::State>> {
    let mut statement = connection
        .prepare("SELECT state FROM changes")
        .context("read the changes state")?;
    let rows: Vec<String> = statement
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()
        .context("read the changes state")?;
    ensure!(rows.len() <= 1, "{} changes states", rows.len());
    rows.first()
        .map(|state| {
            let value = serde_json::from_str(state).context("decode the changes state")?;
            diff::State::from_json(&value)
        })
        .transpose()
}

/// An existing, intact database of a schema this build knows, migrated.
/// A symlink is refused: a restored cache could otherwise aim the pass's
/// writes at another file. What a restored cache holds is checked from the
/// cheapest up: its file header, then that its schema is exactly the
/// migrations' at its version, and only then its pages, as an integrity
/// check evaluates the schema's expressions (a planted CHECK constraint's
/// among them) on every row.
fn open(path: &Path, schema: &Schema) -> Result<Connection> {
    let (connection, _) = inspect(path, OpenFlags::SQLITE_OPEN_READ_WRITE, schema)?;
    migrate(&connection, schema)?;
    Ok(connection)
}

/// [`open`] the database at `path`, or replace what is there by an empty
/// one, with why.
fn open_or_rebuild(path: &Path, schema: &Schema) -> Result<(Connection, Option<String>)> {
    let why = match open(path, schema) {
        Ok(connection) => return Ok((connection, None)),
        Err(why) => why,
    };
    replace(path, schema).with_context(|| format!("{why:#}"))?;
    // A cold start, with no cache to restore, has no directory yet.
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    #[cfg(unix)]
    if schema.application_id.is_some() {
        use std::os::unix::fs::OpenOptionsExt;

        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .with_context(|| format!("create {}", path.display()))?;
    }
    let connection = connect(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
    )
    .with_context(|| format!("create store {}", path.display()))?;
    if let Some(id) = schema.application_id {
        connection
            .execute_batch(&format!("PRAGMA application_id = {id}"))
            .context("set the application id")?;
    }
    migrate(&connection, schema)?;
    Ok((connection, Some(format!("{why:#}"))))
}

/// Run `write` with the database's pages capped at `bytes` (never below
/// its current size, which SQLite keeps): none where that cap stopped it,
/// for the caller to roll back what `write` began.
fn within_bound<T>(
    connection: &Connection,
    bytes: u64,
    write: impl FnOnce() -> Result<T>,
) -> Result<Option<T>> {
    let page: i64 = connection
        .query_row("PRAGMA page_size", [], |row| row.get(0))
        .context("read the page size")?;
    let pages = i64::try_from(bytes).unwrap_or(i64::MAX) / page.max(1);
    let set = |pages: i64| {
        connection
            .query_row(&format!("PRAGMA max_page_count = {pages}"), [], |_| Ok(()))
            .context("bound the database's size")
    };
    set(pages)?;
    let result = write();
    // SQLite's own bound, far past any store this build keeps.
    set(u32::MAX.into())?;
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if is_full(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

fn is_full(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<rusqlite::Error>(),
            Some(rusqlite::Error::SqliteFailure(failure, _))
                if failure.code == rusqlite::ErrorCode::DiskFull
        )
    })
}

/// The database at `path` itself, opened with `flags`. The bundled SQLite
/// reads a name starting `file:` as a URI whatever the flags, which could
/// open another file than the one checked; an absolute path never does.
fn connect(path: &Path, flags: OpenFlags) -> Result<Connection> {
    let path = std::path::absolute(path).with_context(|| format!("resolve {}", path.display()))?;
    Ok(Connection::open_with_flags(path, flags)?)
}

/// [`open`]'s checks, the database opened with `flags` and not migrated,
/// and its schema version.
fn inspect(path: &Path, flags: OpenFlags, db: &Schema) -> Result<(Connection, usize)> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => bail!("no database"),
        Err(error) => return Err(error).context("inspect the database"),
    };
    ensure!(metadata.is_file(), "not a regular file");
    ensure!(metadata.len() <= db.bytes, "larger than {} bytes", db.bytes);
    // SQLite would play a journal back into the file on its first read,
    // past the bounds checked here; this build never leaves one behind.
    for journal in companion_paths(path) {
        ensure!(
            std::fs::symlink_metadata(&journal).is_err(),
            "a journal beside it: {}",
            journal.display()
        );
    }
    let version = header(path, metadata.len(), db)?;
    let connection = connect(path, flags).context("open the database")?;
    // Exactly the migrations' tables and indexes at its version: no missing
    // column, and no trigger or constraint planted in a restored cache.
    let reference = Connection::open_in_memory().context("open a reference schema")?;
    migrate_to(&reference, db, version)?;
    ensure!(
        schema(&connection)? == schema(&reference)?,
        "schema differs from version {version}'s"
    );
    let check: String = connection
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .context("check the database")?;
    ensure!(check == "ok", "integrity check: {check}");
    Ok((connection, version))
}

/// The schema version in the 100-byte header of the database file at
/// `path`, `len` bytes long, once the header describes a rollback-journal
/// database of whole pages that this build's schema can be (see
/// <https://sqlite.org/fileformat.html#the_database_header>).
fn header(path: &Path, len: u64, db: &Schema) -> Result<usize> {
    use std::io::Read;
    let mut header = [0; 100];
    let file = std::fs::File::open(path).context("read the database's header")?;
    let read = file
        .take(header.len() as u64)
        .read(&mut header)
        .context("read the database's header")?;
    ensure!(
        read == header.len() && header.starts_with(SQLITE_HEADER),
        "not a SQLite database header"
    );
    if let Some(id) = db.application_id {
        ensure!(
            header[APPLICATION_ID_AT..APPLICATION_ID_AT + 4] == id.to_be_bytes(),
            "not a database this build wrote"
        );
    }
    let u16_at = |at: usize| u16::from_be_bytes([header[at], header[at + 1]]);
    let u32_at = |at: usize| u32::from_be_bytes(header[at..at + 4].try_into().unwrap_or_default());
    let page = match u16_at(16) {
        1 => 65536,
        size => u64::from(size),
    };
    ensure!(
        page.is_power_of_two() && (512..=65536).contains(&page),
        "page size {page} is not one SQLite writes"
    );
    // Rollback journal (1), not WAL (2), whose log a cache does not carry.
    ensure!(
        header[18..20] == [1, 1] && header[21..24] == [64, 32, 32],
        "not a rollback-journal database of this format"
    );
    ensure!(
        len.is_multiple_of(page),
        "{len} bytes is not a whole number of {page}-byte pages"
    );
    // The header's page count holds where it was written with the change
    // counter it records; an older writer may leave it stale.
    let pages = u64::from(u32_at(28));
    ensure!(
        u32_at(24) != u32_at(92) || pages == len / page,
        "the header counts {pages} pages, the file holds {}",
        len / page
    );
    let version = usize::try_from(u32_at(60)).unwrap_or(usize::MAX);
    newer(version, db)?;
    Ok(version)
}

fn schema(connection: &Connection) -> Result<Vec<(String, String, Option<String>)>> {
    let mut statement = connection
        .prepare("SELECT type, name, sql FROM sqlite_schema ORDER BY type, name")
        .context("read the schema")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Remove what is at `path`, with SQLite's journals, for a fresh database;
/// a regular file must be empty or a SQLite database, so that a mistaken
/// `store` path never deletes another file. Where `db` has an
/// `application_id`, its path is derived, so anything there but a regular
/// file carrying that id (a link, a FIFO, an empty or another file), and
/// a journal beside it, which could be another file's, is refused rather
/// than removed.
fn replace(path: &Path, db: &Schema) -> Result<()> {
    let header = |path: &Path| -> Result<Vec<u8>> {
        use std::io::Read;
        let mut header = Vec::new();
        let file = std::fs::File::open(path).context("read the database's header")?;
        file.take(APPLICATION_ID_AT as u64 + 4)
            .read_to_end(&mut header)?;
        Ok(header)
    };
    let existing = std::fs::symlink_metadata(path).ok();
    if let Some(id) = db.application_id {
        if let Some(metadata) = existing {
            ensure!(
                metadata.is_file(),
                "not replacing {}: not a regular file",
                path.display()
            );
            let header = header(path)?;
            ensure!(
                header.starts_with(SQLITE_HEADER)
                    && header.get(APPLICATION_ID_AT..) == Some(&id.to_be_bytes()),
                "not replacing {}: not a database this build wrote",
                path.display()
            );
        }
    } else if existing.is_some_and(|metadata| metadata.is_file()) {
        let header = header(path)?;
        ensure!(
            header.is_empty() || header.starts_with(SQLITE_HEADER),
            "not replacing {}: not a SQLite database",
            path.display()
        );
    }
    if db.application_id.is_some() {
        for journal in companion_paths(path) {
            ensure!(
                std::fs::symlink_metadata(&journal).is_err(),
                "not replacing {}: {} is beside it",
                path.display(),
                journal.display()
            );
        }
    }
    for file in std::iter::once(path.to_path_buf()).chain(companion_paths(path)) {
        match std::fs::remove_file(&file) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("remove {}", file.display()));
            }
        }
    }
    Ok(())
}

const JOURNAL_SUFFIXES: [&str; 3] = ["-journal", "-wal", "-shm"];

/// Paths reserved for SQLite beside the store, even if they do not yet exist.
pub fn companion_paths(path: &Path) -> [std::path::PathBuf; 3] {
    JOURNAL_SUFFIXES.map(|suffix| sibling(path, suffix))
}

/// Whether a file is named like a SQLite companion, regardless of its stem.
pub fn has_companion_suffix(path: &Path) -> bool {
    let Some(name) = path.file_name() else {
        return false;
    };
    let name = name.to_string_lossy().to_uppercase();
    let name = name.trim_end_matches(['.', ' ']);
    JOURNAL_SUFFIXES.iter().any(|suffix| {
        name.get(name.len().saturating_sub(suffix.len())..)
            .is_some_and(|end| end.eq_ignore_ascii_case(suffix))
    })
}

fn sibling(path: &Path, suffix: &str) -> std::path::PathBuf {
    let mut file = path.as_os_str().to_owned();
    file.push(suffix);
    file.into()
}

/// The first bytes of every SQLite database file.
const SQLITE_HEADER: &[u8] = b"SQLite format 3\0";

/// The offset of the header's 4-byte `application_id`.
const APPLICATION_ID_AT: usize = 68;

/// Apply the migrations past the database's `user_version`; a newer
/// schema than this build's is refused, never guessed at.
fn migrate(connection: &Connection, db: &Schema) -> Result<()> {
    migrate_to(connection, db, db.migrations.len())
}

/// Refuse a `version` newer than `db`'s in this build.
fn newer(version: usize, db: &Schema) -> Result<()> {
    let latest = db.migrations.len();
    ensure!(
        version <= latest,
        "schema {version} is newer than this build's {latest}"
    );
    Ok(())
}

/// Apply the migrations past the database's `user_version` up to `target`.
fn migrate_to(connection: &Connection, db: &Schema, target: usize) -> Result<()> {
    let version: i64 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .context("read the schema version")?;
    let version = usize::try_from(version).unwrap_or(usize::MAX);
    newer(version, db)?;
    for (n, migration) in db.migrations.iter().enumerate().take(target).skip(version) {
        connection
            .execute_batch(&format!(
                "BEGIN; {migration} PRAGMA user_version = {}; COMMIT;",
                n + 1
            ))
            .with_context(|| format!("migrate the schema to {}", n + 1))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_800_000_000 + seconds).unwrap()
    }

    fn records() -> Records {
        let mut records = Records::default();
        let started = Dispatch {
            item: "o/r#1".into(),
            kind: Some("triage".into()),
            pool: Some("claude".into()),
            run: Some(7),
            ..Default::default()
        };
        records.dispatch("https://github.com/o/r/issues/1#issuecomment-2", started);
        let url = "https://github.com/O/R/issues/1#issuecomment-3";
        records.verdict(url, "done", Some("no".into()), at(0));
        let plan = Plan {
            id: "9@2027".into(),
            kind: "triage".into(),
        };
        records.plans.insert("o/r#1".into(), plan);
        records
    }

    fn rows(path: &Path) -> Vec<String> {
        let connection = Connection::open(path).unwrap();
        let mut statement = connection
            .prepare(
                "SELECT record || ' ' || item || ' ' || ifnull(kind, '-') || ' '
                   || ifnull(pool, '-') || ' ' || ifnull(plan, '-') || ' '
                   || ifnull(run, '-') FROM dispatches
                 UNION ALL SELECT comment || ' ' || item || ' ' || verdict FROM verdicts
                 ORDER BY 1",
            )
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn comment_items() {
        for (url, item) in [
            (
                "https://github.com/O/R/issues/5#issuecomment-1",
                Some("o/r#5"),
            ),
            (
                "https://github.com/o/r/pull/6#issuecomment-1",
                Some("o/r#6"),
            ),
            (
                "https://forge.example/o/r/issues/7#issuecomment-1",
                Some("forge.example/o/r#7"),
            ),
            ("https://github.com/o/r/issues/x#issuecomment-1", None),
            ("https://github.com/o/r", None),
            ("not a url", None),
        ] {
            assert_eq!(comment_item(url).as_deref(), item, "{url}");
        }
    }

    /// A pass's later sighting fills in what an earlier one left unknown,
    /// here and across passes, and the newest pass's values win. The first
    /// pass is a cold start, whose directory does not exist yet.
    #[test]
    fn records_merge() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".state/state.db");
        let record = "https://github.com/o/r/issues/1#issuecomment-2";
        let mut first = records();
        let read = Dispatch {
            item: "o/r#1".into(),
            plan: Some("9@2027".into()),
            ..Default::default()
        };
        first.dispatch(record, read.clone());
        assert_eq!(first.dispatches[record].kind.as_deref(), Some("triage"));
        assert_eq!(first.dispatches[record].plan.as_deref(), Some("9@2027"));
        let saved = save(&path, &first, at(0)).unwrap();
        assert_eq!(
            saved,
            Saved {
                rebuilt: Some("no database".into()),
                dispatches: 1,
                verdicts: 1,
                plans: 1,
                holds: 0,
                watermarks: None,
            }
        );
        let mut second = Records::default();
        second.dispatch(record, read);
        let saved = save(&path, &second, at(60)).unwrap();
        assert_eq!(saved.rebuilt, None);
        assert_eq!(
            rows(&path),
            [
                "https://github.com/O/R/issues/1#issuecomment-3 o/r#1 done",
                "https://github.com/o/r/issues/1#issuecomment-2 o/r#1 triage claude 9@2027 7",
            ]
        );
    }

    /// An evicted, damaged, oversized, altered or newer database is rebuilt,
    /// never fatal; one of an older schema is migrated in place; a file that
    /// is no SQLite database is left alone, as is a symlink's target.
    #[test]
    fn rebuilds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        let other = dir.path().join("other");
        std::fs::write(&other, "kept").unwrap();
        let sql = |sql: &str| Connection::open(&path).unwrap().execute_batch(sql).unwrap();
        // Overwrite the header of a fresh store at `at`.
        let patch = |offset: usize, bytes: &[u8]| {
            save(&path, &Records::default(), at(0)).unwrap();
            let mut file = std::fs::read(&path).unwrap();
            file[offset..offset + bytes.len()].copy_from_slice(bytes);
            std::fs::write(&path, file).unwrap();
        };
        for (name, expected) in [
            ("evicted", Ok(Some("no database"))),
            ("damaged", Ok(Some("integrity check: "))),
            ("oversized", Ok(Some("larger than"))),
            ("newer", Ok(Some("schema 99 is newer than this build's 3"))),
            ("tableless", Ok(Some("schema differs from version 1's"))),
            ("trigger", Ok(Some("schema differs from version 3's"))),
            // A constraint that every row fails, slowly: refused by its
            // schema before an integrity check would evaluate it.
            ("constraint", Ok(Some("schema differs from version 1's"))),
            ("journal", Ok(Some("a journal beside it: "))),
            ("headless", Ok(Some("not a SQLite database header"))),
            (
                "page size",
                Ok(Some("page size 3 is not one SQLite writes")),
            ),
            ("wal", Ok(Some("not a rollback-journal database"))),
            (
                "partial page",
                Ok(Some("45057 bytes is not a whole number")),
            ),
            (
                "page count",
                Ok(Some("the header counts 9 pages, the file")),
            ),
            // Version 0: an empty database from before any migration.
            ("older", Ok(None)),
            // The first slice's, migrated in place.
            ("version 1", Ok(None)),
            ("symlink", Ok(Some("not a regular file"))),
            (
                "foreign",
                Err("not a SQLite database header: not replacing"),
            ),
            ("directory", Err("not a regular file: remove ")),
        ] {
            let _ = std::fs::remove_file(&path);
            let _ = std::fs::remove_dir(&path);
            match name {
                "damaged" => {
                    save(&path, &records(), at(0)).unwrap();
                    let mut bytes = std::fs::read(&path).unwrap();
                    bytes[4096..].fill(0xff);
                    std::fs::write(&path, bytes).unwrap();
                }
                "oversized" => {
                    save(&path, &Records::default(), at(0)).unwrap();
                    let file = std::fs::File::options().append(true).open(&path);
                    file.unwrap().set_len(STORE_BYTES + 1).unwrap();
                }
                "newer" => sql("PRAGMA user_version = 99; VACUUM"),
                "tableless" => sql("PRAGMA user_version = 1; VACUUM"),
                "trigger" => {
                    save(&path, &Records::default(), at(0)).unwrap();
                    sql(
                        "CREATE TRIGGER t AFTER INSERT ON verdicts BEGIN DELETE FROM verdicts; END",
                    );
                }
                "constraint" => sql("PRAGMA ignore_check_constraints = ON;
                     CREATE TABLE t (x CHECK (length(randomblob(1000000)) < 0));
                     INSERT INTO t VALUES (1), (2), (3);
                     PRAGMA user_version = 1"),
                "journal" => {
                    save(&path, &Records::default(), at(0)).unwrap();
                    std::fs::write(sibling(&path, "-journal"), "played back").unwrap();
                }
                "headless" => std::fs::write(&path, SQLITE_HEADER).unwrap(),
                "page size" => patch(16, &[0, 3]),
                "wal" => {
                    save(&path, &Records::default(), at(0)).unwrap();
                    sql("PRAGMA journal_mode = WAL");
                }
                "partial page" => {
                    save(&path, &Records::default(), at(0)).unwrap();
                    let file = std::fs::File::options().append(true).open(&path);
                    std::io::Write::write_all(&mut file.unwrap(), b"x").unwrap();
                }
                "page count" => patch(28, &[0, 0, 0, 9]),
                "older" => sql("VACUUM"),
                "version 1" => {
                    migrate_to(&Connection::open(&path).unwrap(), &STORE, 1).unwrap();
                }
                "symlink" => std::os::unix::fs::symlink(&other, &path).unwrap(),
                "foreign" => std::fs::write(&path, "{\"not\": \"sqlite\"}").unwrap(),
                "directory" => std::fs::create_dir(&path).unwrap(),
                _ => {}
            }
            let saved = save(&path, &records(), at(0)).map_err(|e| format!("{e:#}"));
            match (expected, saved) {
                (Ok(rebuilt), Ok(saved)) => {
                    let why = saved.rebuilt.as_deref();
                    assert_eq!(why.is_some(), rebuilt.is_some(), "{name}: {why:?}");
                    let why = why.unwrap_or_default();
                    assert!(
                        why.starts_with(rebuilt.unwrap_or_default()),
                        "{name}: {why}"
                    );
                    let counts = (saved.dispatches, saved.verdicts, saved.plans);
                    assert_eq!(counts, (1, 1, 1), "{name}");
                }
                (Err(error), Err(got)) => assert!(got.starts_with(error), "{name}: {got}"),
                (expected, got) => panic!("{name}: expected {expected:?}, got {got:?}"),
            }
            assert!(!sibling(&path, "-journal").exists(), "{name}");
            if name == "foreign" {
                let kept = std::fs::read_to_string(&path).unwrap();
                assert_eq!(kept, "{\"not\": \"sqlite\"}");
            }
        }
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "kept");
    }

    /// Rows unseen for [`STORE_RETENTION_DAYS`] go; rows seen since stay;
    /// steps alike.
    #[test]
    fn expires() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        save(&path, &records(), at(0)).unwrap();
        let first = Steps {
            steps: [("o/r#1".into(), step("first", None))].into(),
            ..Default::default()
        };
        record_steps(&path, &first, at(0)).unwrap();
        let day = 24 * 60 * 60;
        let counts = |at: OffsetDateTime| {
            let s = save(&path, &Records::default(), at).unwrap();
            let steps = record_steps(&path, &Steps::default(), at).unwrap();
            (s.dispatches, s.verdicts, s.plans, steps.steps)
        };
        assert_eq!(counts(at(STORE_RETENTION_DAYS * day)), (1, 1, 1, 1));
        assert_eq!(counts(at(STORE_RETENTION_DAYS * day + 1)), (0, 0, 0, 0));
    }

    fn step(reason: &str, blocked_by: Option<&str>) -> Step {
        Step {
            head: "abc".into(),
            action: "wait".into(),
            reason: reason.into(),
            ran: false,
            waiting: Waiting::Person,
            since: None,
            operator: None,
            blocked_by: blocked_by.map(Into::into),
        }
    }

    /// A walk's steps are keyed lower case, with their operator wait's kind
    /// and typed wait; repositories left undecided or narrowed are not
    /// walked in full.
    #[test]
    fn steps_of_outcome() {
        use crate::poll::{Outcome, Stepped, Wait, WaitReason};
        let stepped = |repo: &str, number, waiting, blocked_by: Option<&str>| Stepped {
            repository: repo.into(),
            number,
            head: "abc".into(),
            action: "wait",
            reason: "why".into(),
            ran: false,
            moved_at: None,
            waiting,
            blocked_by: blocked_by.map(Into::into),
        };
        let mut outcome = Outcome::default();
        (
            outcome.steps,
            outcome.waits,
            outcome.undecided,
            outcome.unchanged,
        ) = (
            vec![
                stepped("O/R", 1, WaitReason::Person, None),
                stepped("O/R", 2, WaitReason::Person, Some("O/R#1")),
                stepped("o/q", 3, WaitReason::Followed { since: Some(at(5)) }, None),
                stepped("o/q", 4, WaitReason::Queue { blocker: 3 }, None),
            ],
            vec![Wait {
                repository: "O/R".into(),
                number: 1,
                head: "abc".into(),
                kind: "needs-human",
                reason: "why".into(),
                review_bucket: None,
                approval: None,
            }],
            ["o/u".into()].into(),
            [("o/n".into(), 2)].into(),
        );
        let follows = ["O/R", "o/q", "o/u", "o/n"].map(String::from);
        let steps = Steps::of(&follows, &outcome);
        let got: Vec<_> = (steps.steps.iter())
            .map(|(item, s)| {
                let since = s.since.map(|_| "since");
                (
                    item.as_str(),
                    s.waiting,
                    since,
                    s.operator.as_deref(),
                    s.blocked_by.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("o/q#3", Waiting::Followed, Some("since"), None, None),
                ("o/q#4", Waiting::Queue, None, None, None),
                ("o/r#1", Waiting::Person, None, Some("needs-human"), None),
                ("o/r#2", Waiting::Person, None, None, Some("o/r#1")),
            ]
        );
        assert_eq!(steps.walked, ["o/q".into(), "o/r".into()].into());
    }

    /// Each pass upserts its steps, so a narrowed walk keeps the others; a
    /// repository walked in full drops those it did not decide, and only
    /// its own; a pass without steps leaves them. They read back as saved.
    #[test]
    fn steps_replace() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        let followed = Step {
            waiting: Waiting::Followed,
            since: Some(at(-60)),
            operator: Some("approve".into()),
            ran: true,
            ..step("fix round 1 is running", None)
        };
        // A pass's steps, the repositories it walked in full, and what the
        // store then holds.
        type Case<'a> = (&'a [(&'a str, Step)], &'a [&'a str], &'a [&'a str]);
        let cases: [Case; 4] = [
            (
                &[
                    ("o/r#1", step("first", None)),
                    ("o/r#2", step("land", Some("o/r#1"))),
                    ("o/rx#5", step("other repository", None)),
                ],
                &[],
                &["o/r#1 first", "o/r#2 land", "o/rx#5 other repository"],
            ),
            (
                &[("o/r#1", step("second", None))],
                &[],
                &["o/r#1 second", "o/r#2 land", "o/rx#5 other repository"],
            ),
            (
                &[("o/r#2", followed.clone())],
                &["o/r"],
                &["o/r#2 fix round 1 is running", "o/rx#5 other repository"],
            ),
            (&[], &["o/rx"], &["o/r#2 fix round 1 is running"]),
        ];
        for (n, (decided, walked, expected)) in cases.into_iter().enumerate() {
            let steps_saved = Steps {
                steps: (decided.iter())
                    .map(|(item, s)| ((*item).into(), s.clone()))
                    .collect(),
                walked: walked.iter().map(|r| (*r).into()).collect(),
                ..Default::default()
            };
            let saved = record_steps(&path, &steps_saved, at(n as i64)).unwrap();
            assert_eq!(saved.steps, expected.len() as u64, "pass {n}");
            let stored = steps(&path).unwrap();
            let got: Vec<_> = (stored.steps.iter())
                .map(|(item, s)| format!("{item} {}", s.reason))
                .collect();
            assert_eq!(got, expected, "pass {n}");
            assert_eq!(stored.written, Some(at(n as i64)), "pass {n}");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let metadata = std::fs::metadata(steps_path(&path)).unwrap();
            assert_eq!(metadata.permissions().mode() & 0o077, 0);
        }
        // A pass without steps leaves them and their time, and the store
        // keeps the schema of the builds before the steps, which rebuild a
        // newer one.
        save(&path, &Records::default(), at(9)).unwrap();
        let stored = steps(&path).unwrap();
        assert_eq!(stored.written, Some(at(3)));
        assert_eq!(stored.steps["o/r#2"], followed);
        let (_, version) = inspect(&path, OpenFlags::SQLITE_OPEN_READ_ONLY, &STORE).unwrap();
        assert_eq!(version, CHANGES_SCHEMA);
        // A key, or a link to one, past the bound a forged row could
        // otherwise have copied once per chain through it.
        let long = format!("o/r#{}", "9".repeat(STEP_KEY_BYTES));
        for (item, blocked_by) in [(long.as_str(), None), ("o/r#3", Some(long.as_str()))] {
            let long_steps = Steps {
                steps: [(item.into(), step("long", blocked_by))].into(),
                walked: ["o/r".into()].into(),
                ..Default::default()
            };
            record_steps(&path, &long_steps, at(10)).unwrap();
            let error = format!("{:#}", steps(&path).unwrap_err());
            assert!(error.starts_with("a step key of 516 bytes"), "{error}");
        }
        // Read only: a missing database, or an unmigrated one, is an error,
        // and neither is created nor migrated.
        let missing = dir.path().join("missing.db");
        assert_eq!(format!("{:#}", steps(&missing).unwrap_err()), "no database");
        assert!(!steps_path(&missing).exists());
        // A relative `file:` name is that file, absent here, not a URI for
        // an in-memory database.
        let uri = Path::new("file:absent-store?mode=memory");
        assert!(connect(uri, OpenFlags::SQLITE_OPEN_READ_ONLY).is_err());
        let empty = steps_path(&path);
        std::fs::remove_file(&empty).unwrap();
        Connection::open(&empty)
            .unwrap()
            .execute_batch(&format!(
                "PRAGMA application_id = {STEPS_APPLICATION_ID}; VACUUM"
            ))
            .unwrap();
        let error = format!("{:#}", steps(&path).unwrap_err());
        assert!(error.starts_with("schema 0 has no steps"), "{error}");
        assert!(!MIGRATIONS.concat().contains("steps"));
    }

    /// The steps database's path is derived from the store's, so its
    /// rebuild replaces only a database it wrote, and leaves anything else
    /// there, or a journal beside it, which may be another file, such as a
    /// `state` named so.
    #[test]
    fn steps_rebuild_only_their_own() {
        for (name, expected) in [
            ("evicted", Ok("no database")),
            ("newer", Ok("schema 99 is newer than this build's 1")),
            ("unrelated", Err("not replacing ")),
            (
                "same schema",
                Err("not a database this build wrote: not replacing "),
            ),
            ("empty", Err("not replacing ")),
            ("link", Err("not a regular file: not replacing ")),
            ("dangling link", Err("not a regular file: not replacing ")),
            ("journal", Err("not replacing ")),
            ("lone journal", Err("no database: not replacing ")),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("pass.db");
            let file = steps_path(&path);
            let journal = sibling(&file, "-wal");
            let other = dir.path().join("other");
            let sql = |sql: &str| Connection::open(&file).unwrap().execute_batch(sql).unwrap();
            match name {
                "newer" => {
                    record_steps(&path, &Steps::default(), at(0)).unwrap();
                    sql("PRAGMA user_version = 99");
                }
                "unrelated" => sql("CREATE TABLE t (x)"),
                "same schema" => {
                    record_steps(&path, &Steps::default(), at(0)).unwrap();
                    sql("PRAGMA application_id = 0");
                }
                "empty" => std::fs::write(&file, "").unwrap(),
                "link" => {
                    std::fs::write(&other, "other").unwrap();
                    std::os::unix::fs::symlink(&other, &file).unwrap();
                }
                "dangling link" => std::os::unix::fs::symlink(&other, &file).unwrap(),
                "journal" => {
                    record_steps(&path, &Steps::default(), at(0)).unwrap();
                    std::fs::write(&journal, "{}").unwrap();
                }
                "lone journal" => std::fs::write(&journal, "{}").unwrap(),
                _ => {}
            }
            let read = || {
                [&file, &journal, &other].map(|f| {
                    let kind = std::fs::symlink_metadata(f).map(|m| m.file_type());
                    (kind.ok(), std::fs::read(f).ok())
                })
            };
            let kept = read();
            let saved = record_steps(&path, &Steps::default(), at(1));
            match (expected, saved.map_err(|e| format!("{e:#}"))) {
                (Ok(why), Ok(saved)) => {
                    let rebuilt = saved.rebuilt.unwrap_or_default();
                    assert!(rebuilt.starts_with(why), "{name}: {rebuilt}");
                    steps(&path).unwrap();
                }
                (Err(error), Err(got)) => {
                    assert!(got.contains(error), "{name}: {got}");
                    assert_eq!(read(), kept, "{name}");
                }
                (expected, got) => panic!("{name}: expected {expected:?}, got {got:?}"),
            }
        }
    }

    /// A walked repository's step keys a cache planted, in any encoding,
    /// are dropped without being decoded; another's are left; neither
    /// fails the save.
    #[test]
    fn steps_planted_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        record_steps(&path, &Steps::default(), at(0)).unwrap();
        let connection = Connection::open(steps_path(&path)).unwrap();
        // `o/r#` and `o/x#`, each followed by a byte that is not UTF-8.
        for key in ["6f2f7223ff", "6f2f7823ff"] {
            connection
                .execute(
                    &format!(
                        "INSERT INTO steps (item, head, action, reason, ran, waiting, seen)
                         VALUES (CAST(X'{key}' AS TEXT), 'abc', 'wait', 'why', 0, 'person', 1800000000)"
                    ),
                    [],
                )
                .unwrap();
        }
        drop(connection);
        let walk = Steps {
            steps: [("o/r#2".into(), step("land", None))].into(),
            walked: ["o/r".into()].into(),
            ..Default::default()
        };
        let saved = record_steps(&path, &walk, at(1)).unwrap();
        assert_eq!((saved.rebuilt, saved.steps), (None, 2));
        let connection = Connection::open(steps_path(&path)).unwrap();
        let mut statement = connection
            .prepare("SELECT CAST(item AS BLOB) FROM steps ORDER BY item")
            .unwrap();
        let items: Vec<Vec<u8>> = statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(items, [b"o/r#2".to_vec(), b"o/x#\xff".to_vec()]);
    }

    /// `count` steps with a 16 KiB reason each.
    fn long_steps(count: u64) -> Steps {
        let long = Step {
            reason: "x".repeat(16 * 1024),
            ..step("", None)
        };
        Steps {
            steps: (1..=count)
                .map(|n| (format!("o/r#{n}"), long.clone()))
                .collect(),
            walked: ["o/r".into()].into(),
            ..Default::default()
        }
    }

    /// Steps within [`STEPS_BYTES`] are recorded and more are not, and the
    /// next pass opens the steps database rather than rebuilding it.
    #[test]
    fn steps_within_bound() {
        let fits = STEPS_BYTES / (20 * 1024);
        let past = STEPS_BYTES / (16 * 1024) + 1;
        // (steps saved, recorded)
        for (count, recorded) in [(fits, Some(fits)), (past, None)] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("state.db");
            let saved = record_steps(&path, &long_steps(count), at(1)).unwrap();
            let got = (saved.steps, saved.full);
            assert_eq!(got, (recorded.unwrap_or_default(), recorded.is_none()));
            let len = std::fs::metadata(steps_path(&path)).unwrap().len();
            assert!(len <= STEPS_BYTES, "{count} steps: {len} bytes");
            let again = record_steps(&path, &Steps::default(), at(2)).unwrap();
            assert_eq!(again.rebuilt, None, "{count} steps");
            assert_eq!(again.steps, recorded.unwrap_or_default());
        }
    }

    /// A pass's hold snapshot replaces the last pass's; one without it
    /// leaves the stored one.
    #[test]
    fn holds_replace() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        let hold = |item: Option<&str>| Hold {
            item: item.map(Into::into),
            epic: false,
            kind: "needs-operator".into(),
            reason: "why".into(),
            operator: true,
            since: "2027-01-15T08:00:00Z".into(),
        };
        for (holds, expected) in [
            (Some(vec![hold(Some("o/r#1")), hold(None)]), 2),
            (None, 2),
            (Some(vec![hold(Some("o/r#2"))]), 1),
            (Some(vec![]), 0),
        ] {
            let records = Records {
                holds,
                ..Default::default()
            };
            assert_eq!(save(&path, &records, at(0)).unwrap().holds, expected);
        }
    }

    /// The changes state reads back as saved, read only; a pass without one
    /// leaves it; an older schema, a missing database or two states read as
    /// none or an error, never as a guess.
    #[test]
    fn changes_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        assert!(changes(&path).is_err());
        save(&path, &Records::default(), at(0)).unwrap();
        assert_eq!(changes(&path).unwrap(), None);
        let mut state = diff::State::default();
        let mark = diff::Watermark {
            since: Some("2027-01-15T08:00:00Z".into()),
            ..Default::default()
        };
        state.repositories.insert("o/r".into(), mark);
        state
            .repositories
            .insert("o/new".into(), Default::default());
        state.pending.insert("o/r#3".into());
        for (records, watermarks) in [
            (Some(state.clone()), Some(1)),
            (None, None),
            (Some(diff::State::default()), Some(0)),
            (Some(state.clone()), Some(1)),
        ] {
            let records = Records {
                changes: records,
                ..Default::default()
            };
            assert_eq!(save(&path, &records, at(0)).unwrap().watermarks, watermarks);
        }
        assert_eq!(changes(&path).unwrap(), Some(state));
        // Read only: a version-2 database is neither migrated nor read.
        std::fs::remove_file(&path).unwrap();
        migrate_to(&Connection::open(&path).unwrap(), &STORE, 2).unwrap();
        assert_eq!(changes(&path).unwrap(), None);
        let version: i64 = Connection::open(&path)
            .unwrap()
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 2);
        std::fs::remove_file(&path).unwrap();
        save(&path, &Records::default(), at(0)).unwrap();
        let connection = Connection::open(&path).unwrap();
        for _ in 0..2 {
            let empty = r#"{"schema":"agent-board/changes-state/v1"}"#;
            connection
                .execute("INSERT INTO changes (state) VALUES (?1)", [empty])
                .unwrap();
        }
        drop(connection);
        let error = format!("{:#}", changes(&path).unwrap_err());
        assert_eq!(error, "2 changes states");
        // Planted rows fail the read, never a save without the option.
        let saved = save(&path, &records(), at(0)).unwrap();
        assert_eq!((saved.dispatches, saved.watermarks), (1, None));
        assert!(MIGRATIONS[CHANGES_SCHEMA - 1].contains("CREATE TABLE changes"));
    }
}
