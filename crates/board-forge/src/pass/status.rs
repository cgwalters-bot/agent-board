//! Stage 5 of a pass (docs/pass/order.md#order-and-effects): every board item's
//! Status derived from live facts and written where it differs.
//!
//! The rules are [`board_core::derive_status`], which the poll's
//! `statusReconcile` preview shares; this stage maps the pass's facts onto
//! them. Closed issues and closed or merged pull requests are Done; an item
//! labelled `needs-human` is Needs human; a run in flight, or a pull request
//! of ours that is moving ([`Ours`]), is In Progress. Anyone else's open pull
//! request is not our work under way. A derived value that no longer holds
//! goes back to Todo, but only where the absence of work is known: an item
//! whose facts were not read whole keeps its Status.
use super::*;
use crate::Forge;
use crate::github::{GitHub, field_writes};
use board_core::{Item, Status, StatusRules, StatusSignals, derive_status};

/// The pass's rules over [`derive_status`]. Done is released too: an issue
/// open again goes back to Todo like any derived value that no longer holds.
/// Blocked and Backlog are a person's holds, which only Done replaces; the
/// legacy columns (Draft, In Review, Triage) give way to any rule, and an
/// unset Status also falls back to Todo.
pub const PASS_STATUS_RULES: StatusRules<'static> = StatusRules {
    released: &[Status::InProgress, Status::NeedsHuman, Status::Done],
    kept: &[Status::Blocked, Status::Backlog],
};

/// A board item read again just before its write, by the item id the
/// whole-board read kept, to see its Status now: a person may have changed
/// it since. Not through the issue's `projectItems`, which lists nothing to
/// the bot for a repository of another owner, though the item is on the
/// board.
const ITEM_QUERY: &str = r#"query($item: ID!) {
  node(id: $item) { ... on ProjectV2Item {
    id
    project { id number owner { ... on Organization { login } ... on User { login } } }
    status: fieldValueByName(name: "Status") { ... on ProjectV2ItemFieldSingleSelectValue { name } }
  } }
}"#;

/// What stage 5 knows of one board item.
#[derive(Clone, Debug, Default)]
pub struct ItemFacts {
    pub status: Option<Status>,
    /// Its state, labels and Status were read whole.
    pub complete: bool,
    pub pull_request: bool,
    /// A pull request's: it is ours and moving ([`Ours::moving`]).
    pub moving: bool,
    pub open: bool,
    /// A pull request's: merged, rather than closed unmerged.
    pub merged: bool,
    pub needs_human: bool,
    /// With [`Config::assign_holds`], an open issue assigned to the
    /// operator ([`waits_by_assignment`]), Needs human as the label is.
    pub assigned: bool,
    /// A run in flight for it: its URL, or that this pass started it.
    pub run: Option<String>,
    /// Whether every run in flight was listed.
    pub runs_read: bool,
    /// An open issue's open pull requests that are ours and moving,
    /// `OWNER/REPO#N`.
    pub pulls: Vec<String>,
    /// Whether all of them are known.
    pub pulls_read: bool,
}

/// Whose open pull requests are our work under way: the operator's, and the
/// bot's until one has stood still since `stale_before` (`pr.staleDays`),
/// when it waits on someone rather than moves. Anyone else's, a dependency
/// bot's or an upstream contributor's, is not ours to show as In Progress.
#[derive(Clone, Copy, Debug)]
pub struct Ours<'a> {
    pub operator: &'a str,
    pub bot: &'a str,
    pub stale_before: Option<OffsetDateTime>,
}

impl Ours<'_> {
    /// Whether a pull request by `author`, last updated at `updated`, is
    /// ours and moving. An unknown update time is not taken for stale.
    pub fn moving(&self, author: Option<&str>, updated: Option<OffsetDateTime>) -> bool {
        let stale = self.stale_before.zip(updated).is_some_and(|(at, u)| u < at);
        is(author, &[self.operator]) || (is(author, &[self.bot]) && !stale)
    }
}

/// One Status the stage changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub from: Option<Status>,
    pub to: Status,
    pub reason: String,
}

/// A Status as the board names it, or `unset`.
fn name(status: Option<&Status>) -> String {
    status
        .and_then(|s| serde_json::to_value(s).ok())
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| "unset".into())
}

/// The change `facts` derive, or `None` to leave the item as it is.
pub fn derive(facts: &ItemFacts) -> Option<Change> {
    if !facts.complete {
        return None;
    }
    let open_pull = facts.pull_request && facts.open && facts.moving;
    let seen = facts.run.is_some() || open_pull || !facts.pulls.is_empty();
    let active = match seen {
        true => Some(true),
        false if facts.runs_read && facts.pulls_read => Some(false),
        false => None,
    };
    let signals = StatusSignals {
        terminal: !facts.open,
        human_ask: facts.needs_human || facts.assigned,
        active,
    };
    let (_, to) = derive_status(facts.status.as_ref(), &signals, &PASS_STATUS_RULES)?;
    if facts.status.as_ref() == Some(&to) {
        return None;
    }
    let reason = match &to {
        Status::Done if facts.merged => "merged".into(),
        Status::Done => "closed".into(),
        Status::NeedsHuman if facts.needs_human => format!("labelled {NEEDS_HUMAN}"),
        Status::NeedsHuman => "assigned to the operator".into(),
        Status::InProgress => match (&facts.run, &facts.pulls[..]) {
            (Some(run), _) => format!("run in flight, {run}"),
            (None, _) if open_pull => "open pull request".into(),
            (None, [one]) => format!("pull request {one} is open"),
            (None, many) => format!("pull requests {} are open", many.join(", ")),
        },
        _ => {
            let open = match facts.status {
                Some(Status::Done) => "open again, ",
                _ => "",
            };
            format!(
                "{open}not labelled {NEEDS_HUMAN}, no run in flight or pull request of ours moving"
            )
        }
    };
    Some(Change {
        from: facts.status.clone(),
        to,
        reason,
    })
}

/// A change's line, `status OWNER/REPO#N: OLD -> NEW (why)`.
pub(super) fn line(item: &ItemRef, change: &Change) -> String {
    format!(
        "status {}: {} -> {} ({})",
        item.display(),
        name(change.from.as_ref()),
        name(Some(&change.to)),
        change.reason
    )
}

/// How a write went.
enum Wrote {
    Done,
    /// A person changed the Status since the board was read: what it is now.
    Changed(String),
}

impl<'a, C: Rest + Transport + crate::github::GraphQl> Scheduler<'a, C> {
    /// The board through the pass's budget, without borrowing the pass.
    fn github(&self, board: &Board) -> GitHub<Budget<'a, C>> {
        GitHub {
            transport: Budget {
                inner: self.client.inner,
                bounds: self.client.bounds,
            },
            owner: board.owner.clone(),
            number: board.project,
        }
    }

    /// Stage 5: reads the whole board, derives each item's Status from it,
    /// the runs in flight and the open issues' pull requests, and writes each
    /// change; or, past `--max-status-changes`, refuses them all.
    pub(super) async fn status(&mut self, git_ref: &str) -> Result<()> {
        let config = self.config;
        let Some(board) = config.github_board() else {
            self.line("status: off (no board)".into());
            return Ok(());
        };
        let github = self.github(board);
        // Discard the snapshot before deriving or writing anything if admission
        // stops mid-read or GitHub cannot execute even the smallest membership
        // page. Other snapshot failures still fail Status.
        let snapshot = match github.snapshot().await {
            Ok(snapshot) => snapshot,
            Err(error) if self.read_deferred(&error) => return Ok(()),
            Err(error) if error.is::<crate::github::MembershipRetriesExhausted>() => {
                self.line(format!(
                    "status deferred: {error:#}; board snapshot discarded"
                ));
                return Ok(());
            }
            Err(error) => return Err(error.context("reading the whole board")),
        };
        // What scheduling read is reused, and what it failed to read, which
        // it reported, is not read again; what it did not reach is read here.
        let runs = "the runs in flight could not be listed";
        let busy = match self.busy.take() {
            Some(busy) => busy,
            None => {
                let listed = self.runs(&config.target(git_ref));
                if listed
                    .as_ref()
                    .is_err_and(|error| self.read_deferred(error))
                {
                    return Ok(());
                }
                self.unread(listed.map(|(_, busy)| busy), runs)
            }
        };
        if busy.is_none() {
            self.line(format!("status: {runs}, so none goes back to Todo"));
        }
        let pulls = "the open issues' pull requests could not be read";
        let open = match self.board.take() {
            Some(mut read) => {
                if let Some(read) = &mut read {
                    self.client
                        .bounds
                        .deferred_handoffs
                        .borrow()
                        .mark_unknown(&mut read.items);
                }
                read
            }
            None => {
                let read = self.board();
                if read.as_ref().is_err_and(|error| self.read_deferred(error)) {
                    return Ok(());
                }
                self.unread(read, pulls)
            }
        };
        if open.is_none() {
            self.line(format!(
                "status: {pulls}, so no open issue goes back to Todo"
            ));
        }
        let days = config.pr.poll.stale_days;
        let ours = Ours {
            operator: &config.operator,
            bot: &config.bot,
            stale_before: (days > 0).then(|| self.now - time::Duration::days(days as i64)),
        };
        let assigned = config.assign_holds.then_some(config.operator.as_str());
        let mut changes: Vec<(&Item, Change)> = Vec::new();
        let mut kept = 0;
        for item in &snapshot.items {
            let mut facts = item_facts(item, busy.as_ref(), open.as_ref(), &ours);
            facts.assigned = waits_by_assignment(item, assigned);
            kept += usize::from(!facts.complete);
            if let Some(change) = derive(&facts) {
                changes.push((item, change));
            }
        }
        changes.sort_by_key(|(item, _)| {
            let at = &item.identity;
            (at.repository.to_ascii_lowercase(), at.number)
        });
        let mut summary = format!(
            "status: {} change(s) of {} item(s) read",
            changes.len(),
            snapshot.items.len()
        );
        if kept > 0 {
            summary.push_str(&format!("; {kept} kept, their own facts not read whole"));
        }
        self.line(summary);
        let bound = self.caps.status_changes();
        if changes.len() > bound {
            self.report.failure(format!(
                "status: refused, {} changes are more than --max-status-changes {bound}; nothing is written. Check them, then pass a higher cap once",
                changes.len()
            ));
            for (item, change) in &changes {
                self.line(format!("refused: {}", line(&item.identity, change)));
            }
            return Ok(());
        }
        for (n, (item, change)) in changes.iter().enumerate() {
            let said = line(&item.identity, change);
            // An applying change needs a read and a write: past the budget or
            // the time bound the rest wait for the next pass, a line for all.
            let bounds = self.client.bounds;
            if self.apply
                && (bounds.left.get() < WRITE_RESERVE + 2 || Instant::now() > bounds.admit_by)
            {
                self.line(format!(
                    "status: the pass's request budget or time is spent; {} change(s) wait for the next pass",
                    changes.len() - n
                ));
                break;
            }
            // Resolved against the board's options before anything is sent,
            // in a preview too.
            let edit = format!("Status={}", name(Some(&change.to)));
            let write = field_writes(&snapshot.fields, &[edit])
                .and_then(|writes| writes.into_iter().next().context("no Status write"));
            let write = match write {
                Ok(write) => write,
                Err(error) => {
                    self.report.error(&said, &error);
                    continue;
                }
            };
            if let Some(held) = self.caps.check(Kind::Write) {
                self.line(format!("{held}: {said}"));
                continue;
            }
            if !self.apply {
                self.caps.count(Kind::Write);
                self.line(said);
                continue;
            }
            match self.write(&github, board, item, change, &write) {
                Ok(Wrote::Done) => self.line(said),
                Ok(Wrote::Changed(now)) => self.line(format!(
                    "status {}: changed to {now} since the board was read; left for the next pass",
                    item.identity.display()
                )),
                Err(error) => {
                    if let Some(reason) = self.deferral(&error) {
                        self.line(format!(
                            "status deferred: {reason}; {} change(s) wait for the next pass",
                            changes.len() - n
                        ));
                        break;
                    }
                    self.report.error(&said, &error);
                }
            }
        }
        Ok(())
    }

    /// Why `error` defers Status's remaining work to the next pass rather
    /// than failing it, if it does: the pass's own budget is spent, or GitHub
    /// confirmed its GraphQL points are, after which the breaker leaves the
    /// failure to this stage's line. Every Status read and edit checks this.
    fn deferral(&self, error: &anyhow::Error) -> Option<String> {
        if let Some(spent) = error.downcast_ref::<BudgetSpent>() {
            return Some(spent.to_string());
        }
        let points = error.downcast_ref::<crate::github::GraphQlPointsExhausted>()?;
        self.client.bounds.rate_limit_deferred.set(true);
        Some(points.to_string())
    }

    /// Whether a read's `error` defers Status, which then writes nothing and
    /// says so.
    fn read_deferred(&mut self, error: &anyhow::Error) -> bool {
        let Some(reason) = self.deferral(error) else {
            return false;
        };
        self.line(if error.is::<BudgetSpent>() {
            "status deferred: budget".into()
        } else {
            format!("status deferred: {reason}; board snapshot discarded")
        });
        true
    }

    /// `read`'s value, or none where it failed, which is reported as `what`.
    fn unread<T>(&mut self, read: Result<T>, what: &str) -> Option<T> {
        read.map_err(|error| {
            self.report.error(&format!("status {what}"), &error);
        })
        .ok()
    }

    /// Writes one change: finds the item on the board, and writes only while
    /// its Status is still what the board read. The write counts against
    /// `--max-writes` once sent, whether or not its answer comes back.
    fn write(
        &self,
        github: &GitHub<Budget<'a, C>>,
        board: &Board,
        item: &Item,
        change: &Change,
        write: &crate::github::FieldWrite,
    ) -> Result<Wrote> {
        let issue = &item.identity;
        let id = item
            .project_item
            .as_deref()
            .with_context(|| format!("{}'s board item has no id", issue.display()))?;
        let data = self.client.graphql(ITEM_QUERY, json!({"item": id}))?;
        let node = &data["node"];
        ensure!(
            text(node, "/id") == id
                && node.pointer("/project/number").and_then(Value::as_u64) == Some(board.project)
                && text(node, "/project/owner/login").eq_ignore_ascii_case(&board.owner),
            "{}'s board item {id} could not be read on this board",
            issue.display()
        );
        let now = node.pointer("/status/name").and_then(Value::as_str);
        let was = name(change.from.as_ref());
        if now.unwrap_or("unset") != was {
            return Ok(Wrote::Changed(now.unwrap_or("unset").to_owned()));
        }
        let project = text(node, "/project/id");
        ensure!(!project.is_empty(), "{}'s board has no id", issue.display());
        let result = github.set_field(project, id, write);
        if !result
            .as_ref()
            .is_err_and(|error| error.is::<BudgetSpent>())
        {
            self.caps.count(Kind::Write);
        }
        result?;
        Ok(Wrote::Done)
    }
}

/// What the snapshot, the runs in flight and the open issues' pull requests
/// say of `item`.
fn item_facts(
    item: &Item,
    busy: Option<&BTreeMap<String, String>>,
    open_issues: Option<&BoardRead>,
    ours: &Ours,
) -> ItemFacts {
    let at = key(&item.identity);
    let pull_request = item.content_kind == "pull_request";
    let promoted_merge = !pull_request
        && open_issues
            .and_then(|read| read.items.get(&at))
            .is_some_and(|facts| facts.promotion == Some(Promotion::Merged));
    let open = item.state == "open" && !promoted_merge;
    // A closed issue's and any pull request's own facts are all there is.
    let (pulls, pulls_read) = match (pull_request || !open, open_issues) {
        (true, _) => (vec![], true),
        (false, Some(read)) => match read.items.get(&at) {
            Some(facts) => (
                (facts.pulls.iter())
                    .filter(|p| ours.moving(p.author.as_deref(), p.updated))
                    .map(|p| format!("{}#{}", p.repository, p.number))
                    .chain(match &facts.promotion {
                        Some(Promotion::Open(pull)) => {
                            Some(format!("{}#{}", pull.repository, pull.number))
                        }
                        _ => None,
                    })
                    .collect(),
                facts.pulls_complete,
            ),
            // Open on the whole board, not on the open issues' read.
            None => (vec![], false),
        },
        (false, None) => (vec![], false),
    };
    ItemFacts {
        status: item.status.clone(),
        complete: item.fields_complete
            && !open_issues
                .and_then(|read| read.items.get(&at))
                .is_some_and(|facts| facts.promotion == Some(Promotion::Unknown))
            && matches!(item.content_kind.as_str(), "issue" | "pull_request"),
        pull_request,
        moving: pull_request && ours.moving(item.author.as_deref(), updated(item)),
        open,
        merged: promoted_merge
            || pull_request
                && item
                    .timestamps
                    .get("mergedAt")
                    .is_some_and(|merged| merged.is_some()),
        needs_human: item
            .labels
            .iter()
            .any(|l| l.eq_ignore_ascii_case(NEEDS_HUMAN)),
        // Set by the caller, which knows the setting.
        assigned: false,
        run: busy.and_then(|b| b.get(&at).cloned()),
        runs_read: busy.is_some(),
        pulls,
        pulls_read,
    }
}

/// With [`Config::assign_holds`], whether `item` is an open issue assigned
/// to the `operator`, which waits on them as a [`NEEDS_HUMAN`] label does.
/// The operator's own assignment counts too: stage 4 takes the bot's off
/// once they respond, and the snapshot has no timeline to tell them apart.
fn waits_by_assignment(item: &Item, operator: Option<&str>) -> bool {
    operator.is_some_and(|operator| {
        item.content_kind == "issue"
            && item.state == "open"
            && item
                .assignees
                .iter()
                .any(|a| a.eq_ignore_ascii_case(operator))
    })
}

/// When `item` last changed, where the snapshot read it.
fn updated(item: &Item) -> Option<OffsetDateTime> {
    let at = item.timestamps.get("updatedAt")?.as_deref()?;
    OffsetDateTime::parse(at, &Rfc3339).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caps::Limits;
    use crate::pass::tests::block;
    use Status::{Backlog, Blocked, Done, Draft, InProgress, InReview, NeedsHuman, Todo};

    /// The live board read on 23 October 2026 by `pass --record`, trimmed
    /// to items that show each rule: the whole-board read, the runs in
    /// flight and the open issues' pull requests.
    const BOARD: &str = include_str!("../../../../fixtures/pass/status-2026-10-23.json");

    /// The recording's changes, one line each, in item order.
    const CHANGES: &[&str] = &[
        "status bootc-dev/bcvk#153: Done -> Todo (open again, not labelled needs-human, no run in flight or pull request of ours moving)",
        "status bootc-dev/bootc#1030: Draft -> In Progress (pull request cgwalters-forge/bootc#5 is open)",
        "status bootc-dev/bootc#2335: Needs human -> Todo (not labelled needs-human, no run in flight or pull request of ours moving)",
        "status bootc-dev/bootc#2396: Done -> Todo (open again, not labelled needs-human, no run in flight or pull request of ours moving)",
        "status bootc-dev/bootc#2423: Draft -> In Progress (pull request cgwalters-forge/bootc#2 is open)",
        "status bootc-dev/bootc#2470: Needs human -> In Progress (open pull request)",
        "status bootc-dev/bootc#2497: In Review -> In Progress (open pull request)",
        "status bootc-dev/bootc#2571: unset -> Todo (not labelled needs-human, no run in flight or pull request of ours moving)",
        "status bootc-dev/containers-image-proxy-rs#130: In Review -> In Progress (open pull request)",
        "status cgwalters-bot/homegit#58: Draft -> Done (closed)",
        "status cgwalters-bot/homegit#110: Draft -> In Progress (open pull request)",
        "status cgwalters-bot/homegit#139: Needs human -> Done (closed)",
        "status cgwalters-bot/homegit#146: Needs human -> Done (closed)",
        "status cgwalters-forge/actions#62: unset -> Todo (not labelled needs-human, no run in flight or pull request of ours moving)",
        "status cgwalters-forge/actions#105: unset -> Done (closed)",
        "status cgwalters-forge/actions#115: unset -> In Progress (pull request cgwalters-forge/actions#116 is open)",
        "status cgwalters-forge/agent-board#10: Todo -> Done (closed)",
        "status cgwalters-forge/agent-board#51: Draft -> Done (closed)",
        "status cgwalters-forge/agent-board#100: Todo -> Done (closed)",
        "status cgwalters-forge/agent-board#101: unset -> Done (closed)",
        "status cgwalters-forge/agentic-job#1286: unset -> In Progress (pull request cgwalters-forge/agentic-job#1814 is open)",
        "status cgwalters-forge/agentic-job#1623: unset -> In Progress (run in flight, https://github.com/cgwalters-forge/tracker/actions/runs/39698121265)",
        "status cgwalters-forge/bootc#45: Needs human -> In Progress (open pull request)",
        "status cgwalters-forge/tracker#11: In Review -> Done (closed)",
        "status cgwalters-forge/tracker#12: In Review -> Needs human (labelled needs-human)",
        "status cgwalters-forge/tracker#14: Draft -> Needs human (labelled needs-human)",
        "status cgwalters-forge/tracker#19: Draft -> Needs human (labelled needs-human)",
        "status cgwalters-forge/tracker#100: Needs human -> Todo (not labelled needs-human, no run in flight or pull request of ours moving)",
        "status cgwalters-forge/tracker#238: In Review -> Done (closed)",
        "status cgwalters-forge/tracker#260: Todo -> Needs human (labelled needs-human)",
        "status cgwalters-forge/tracker#263: Todo -> Needs human (labelled needs-human)",
        "status cgwalters-forge/tracker#596: Needs human -> Todo (not labelled needs-human, no run in flight or pull request of ours moving)",
        "status cgwalters-forge/tracker#674: unset -> Needs human (labelled needs-human)",
        "status cgwalters-forge/tracker#693: unset -> Needs human (labelled needs-human)",
        "status composefs/composefs-rs#348: In Review -> In Progress (pull request composefs/composefs-rs#407 is open)",
        "status ostreedev/ostree#3563: Needs human -> Todo (not labelled needs-human, no run in flight or pull request of ours moving)",
    ];

    /// The pass's configuration with scheduling off, so that this stage
    /// reads the runs and the open issues itself.
    fn config() -> Config {
        crate::pass::tests::config(json!({"wip": 0}))
    }

    /// The recording, its stuck run young, as [`crate::pass::tests::replay`]'s.
    fn replay() -> Replay {
        let mut replay = Replay::from_json(&serde_json::from_str(BOARD).unwrap()).unwrap();
        crate::pass::tests::started(&mut replay, "2026-10-23T19:20:00Z");
        crate::pass::tests::without_epics(replay)
    }

    /// The Status stage's lines of a pass.
    fn stage(report: &Report) -> Vec<&str> {
        let lines = report.lines.iter().map(String::as_str);
        lines.skip_while(|l| !l.starts_with("status")).collect()
    }

    /// A preview of the recorded board derives every rule's change and
    /// counts each as a write; past `--max-status-changes` it refuses them
    /// all, and fails.
    #[test]
    fn replay_derives_status() {
        let replay = replay();
        let preview = |limits| {
            let mode = (Mode::Preview, limits);
            block(run(
                &replay,
                &replay,
                &config(),
                State::default(),
                mode,
                replay.now,
            ))
            .unwrap()
        };
        let report = preview(Limits::default());
        let mut expected =
            vec!["status: 36 change(s) of 46 item(s) read; 2 kept, their own facts not read whole"];
        expected.extend(CHANGES);
        assert_eq!(stage(&report), expected);
        assert_eq!(report.summary, "summary: dispatched 0, writes 36, held 0");
        assert_eq!(report.failures, 0);
        let report = preview(Limits {
            status_changes: Some(35),
            ..Limits::default()
        });
        let lines = stage(&report);
        assert_eq!(
            lines[1],
            "status: refused, 36 changes are more than --max-status-changes 35; nothing is written. Check them, then pass a higher cap once"
        );
        let refused: Vec<String> = CHANGES.iter().map(|l| format!("refused: {l}")).collect();
        assert_eq!(lines[2..], refused);
        assert_eq!(report.summary, "summary: dispatched 0, writes 0, held 0");
        assert_eq!(report.failures, 1);
    }

    /// Scenario edits of public promote/Status recordings, not live evidence.
    /// The existing hold and Status paths consume the same verified facts.
    #[test]
    fn promotion_handoff_budget_defers_with_unknown_facts() {
        const REPO: &str = "cgwalters-forge/composefs-rs";
        let (replay, config) = crate::promote::tests::handoff_scenario();
        // Stop at every boundary: metadata, timeline, PR, receipt authentication,
        // and upstream reads must all retain the typed budget stop.
        for limit in 0..9 {
            let bounds = Bounds::new(limit, Instant::now() + Duration::from_secs(60));
            let client = Budget {
                inner: &replay,
                bounds: &bounds,
            };
            let facts = crate::pass::tests::facts(REPO, 31, "2026-10-23T00:00:00Z");
            let at = key(&facts.issue);
            let mut items = BTreeMap::from([(at.clone(), facts)]);
            let notices = crate::promote::handoff::enrich(&client, &config, &mut items).unwrap();
            assert_eq!(
                notices,
                ["promotion handoff deferred: budget"],
                "limit {limit}"
            );
            assert_eq!(
                items[&at].promotion,
                Some(Promotion::Unknown),
                "limit {limit}"
            );
        }
    }

    #[test]
    fn promotion_handoff_transport_exhaustion_defers_only_with_retry_enabled() {
        use crate::github::{
            ReadTransportExhausted, is_transient_transport, test_transport_failure,
        };

        const REPO: &str = "cgwalters-forge/composefs-rs";
        let diagnostic = format!(
            "promotion handoff deferred: {REPO}#33: reading handoff API: {ReadTransportExhausted}: GitHub REST GET transport failed (connect)"
        );
        let (mut replay, mut config) = crate::promote::tests::handoff_scenario();
        replay.requests.push(json!({
            "request": {"get": format!("{API_ROOT}repos/{REPO}/issues/30/timeline?per_page=100&page=1")},
            "answer": {"status": 200, "body": [{"event": "cross-referenced", "source": {"issue": {
                "html_url": format!("https://github.com/{REPO}/pull/33"), "pull_request": {}
            }}}]}
        }));

        struct UnreadablePull<'a> {
            replay: &'a Replay,
            retried: bool,
            reads: Cell<usize>,
        }

        impl Rest for UnreadablePull<'_> {
            fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<RestResponse> {
                if url.ends_with("/pulls/33") {
                    self.reads.set(self.reads.get() + 1);
                    let error = test_transport_failure();
                    return Err(if self.retried {
                        error.context(ReadTransportExhausted)
                    } else {
                        error
                    });
                }
                self.replay.get(url, validator)
            }

            fn send(&self, method: &str, url: &str, body: &Value) -> Result<(u16, Value)> {
                self.replay.send(method, url, body)
            }
        }

        impl Transport for UnreadablePull<'_> {
            fn graphql(&self, query: &str, vars: Value) -> Result<Value> {
                Transport::graphql(self.replay, query, vars)
            }
        }

        for enabled in [false, true] {
            config.retry_transport = enabled;
            let client = UnreadablePull {
                replay: &replay,
                retried: enabled,
                reads: Cell::new(0),
            };
            let mut items = [30, 31]
                .map(|n| crate::pass::tests::facts(REPO, n, "2026-10-23T00:00:00Z"))
                .into_iter()
                .map(|facts| (key(&facts.issue), facts))
                .collect::<BTreeMap<_, _>>();
            let mut recheck = items.clone();
            let mut deferred = crate::promote::handoff::Deferred::default();
            let mut enrich = |items: &mut BTreeMap<String, Facts>| {
                crate::promote::handoff::enrich_with_deferred(
                    &client,
                    &config,
                    items,
                    &mut deferred,
                )
            };
            let result = enrich(&mut items);
            if enabled {
                assert_eq!(
                    result.unwrap().as_slice(),
                    std::slice::from_ref(&diagnostic)
                );
                assert!(enrich(&mut recheck).unwrap().is_empty());
                let mut cached = BoardRead {
                    options: vec![],
                    items: recheck.clone(),
                };
                let old = cached.items.get_mut(&format!("{REPO}#30")).unwrap();
                old.promotion = Some(Promotion::Merged);
                let ours = Ours {
                    operator: &config.operator,
                    bot: &config.bot,
                    stale_before: None,
                };
                let status = |read: &BoardRead, n| {
                    let item = serde_json::from_value(json!({
                        "identity": read.items[&format!("{REPO}#{n}")].issue,
                        "title": "Source", "state": "open", "status": "Todo",
                        "priority": null, "turn": null,
                        "fields_complete": true, "content_kind": "issue"
                    }))
                    .unwrap();
                    derive(&item_facts(
                        &item,
                        Some(&BTreeMap::new()),
                        Some(read),
                        &ours,
                    ))
                    .map(|change| change.to)
                };
                assert_eq!(status(&cached, 30), Some(Done));
                deferred.mark_unknown(&mut cached.items);
                assert_eq!(status(&cached, 30), None);
                assert_eq!(status(&cached, 31), Some(InProgress));
                for read in [items, recheck] {
                    assert_eq!(
                        read[&format!("{REPO}#30")].promotion,
                        Some(Promotion::Unknown)
                    );
                    assert!(matches!(
                        read[&format!("{REPO}#31")].promotion,
                        Some(Promotion::Open(_))
                    ));
                }
            } else {
                assert!(is_transient_transport(&result.unwrap_err()));
            }
            assert_eq!(client.reads.get(), 1);

            if enabled {
                // Spend the last request on #33; the budget stop at #34
                // still needs to report which earlier handoff was deferred.
                let bounds =
                    Bounds::new(WRITE_RESERVE + 4, Instant::now() + Duration::from_secs(60));
                let budgeted = Budget {
                    inner: &client,
                    bounds: &bounds,
                };
                let mut items = [30, 31]
                    .map(|n| crate::pass::tests::facts(REPO, n, "2026-10-23T00:00:00Z"))
                    .into_iter()
                    .map(|facts| (key(&facts.issue), facts))
                    .collect();
                assert_eq!(
                    crate::promote::handoff::enrich(&budgeted, &config, &mut items).unwrap(),
                    [
                        "promotion handoff deferred: budget".into(),
                        diagnostic.clone(),
                    ]
                );
            }
        }
    }

    #[test]
    fn promotion_handoff_recorded_scenarios() {
        const REPO: &str = "cgwalters-forge/composefs-rs";
        let cases = [
            "open",
            "merge",
            "closed-unmerged",
            "head",
            "fork head",
            "missing linkage",
            "source issue",
            "conflicting fork",
            "incomplete state",
            "base",
            "network",
            "forged",
            "edited",
            "unknown editor",
            "duplicate",
            "duplicate key",
            "unknown field",
            "schema",
            "missing metadata",
            "missing read",
            "pagination",
            "no record",
            "legacy prose",
            "pending",
            "bot edit",
            "no record open",
            "visitor duplicate",
            "partial merge",
            "linkage kind",
            "invalid fork state",
            "fork number",
            "head repository",
            "published branch",
            "head network",
            "merge timestamp",
            "null linkage",
            "multiple sources",
            "metadata read",
            // Publication removed the source line (agent-board#1002).
            "stripped upstream",
            "stripped merge",
            "other upstream source",
        ];
        let (mut mixed, mixed_config) = crate::promote::tests::handoff_scenario();
        let good = crate::pass::tests::facts(REPO, 31, "2026-10-23T00:00:00Z");
        let good_key = key(&good.issue);
        let mut mixed_items = BTreeMap::from([(good_key.clone(), good)]);
        let mut bad_keys = Vec::new();
        let mut expected_notices = Vec::new();
        let has_comment_metadata = |entry: &Value| {
            entry["request"]["variables"]["number"] == 34
                && entry["answer"]["data"]["repository"]["pullRequest"]["comments"]["nodes"]
                    .is_array()
        };
        for case in cases {
            let (mut replay, config) = crate::promote::tests::handoff_scenario();
            for entry in &mut replay.requests {
                let path = entry["request"]["get"].as_str().unwrap_or("").to_owned();
                let body = &mut entry["answer"]["body"];
                if path.ends_with("/pulls/70") {
                    match case {
                        "merge" | "partial merge" | "stripped merge" => {
                            body["state"] = json!("closed");
                            body["merged"] = json!(true);
                            body["merged_at"] = json!("2026-10-24T00:00:00Z");
                            if case == "partial merge" {
                                body["body"] = json!(format!("Part of {REPO}#31"));
                            }
                            if case == "stripped merge" {
                                body["body"] = json!("Implement the slice.");
                            }
                        }
                        "stripped upstream" => body["body"] = json!("Implement the slice."),
                        "other upstream source" => {
                            body["body"] = json!(format!("Closes {REPO}#32"))
                        }
                        "linkage kind" => body["body"] = json!(format!("Part of {REPO}#31")),
                        "closed-unmerged" => body["state"] = json!("closed"),
                        "head" => body["head"]["sha"] = json!("a".repeat(40)),
                        "base" => body["base"]["ref"] = json!("other"),
                        "incomplete state" => {
                            body.as_object_mut().unwrap().remove("merged");
                        }
                        "missing read" => entry["answer"]["status"] = json!(403),
                        "merge timestamp" => {
                            body["state"] = json!("closed");
                            body["merged"] = json!(true);
                            body["merged_at"] = json!("not a timestamp");
                        }
                        _ => {}
                    }
                } else if path.ends_with("/pulls/34") {
                    match case {
                        "fork head" => body["head"]["sha"] = json!("a".repeat(40)),
                        "missing linkage" => body["body"] = json!("link removed"),
                        "null linkage" => body["body"] = Value::Null,
                        "multiple sources" => {
                            body["body"] = json!(format!("Closes {REPO}#31\nCloses {REPO}#32"))
                        }
                        "fork number" => body["number"] = json!(999),
                        "head repository" => body["head"]["repo"]["full_name"] = Value::Null,
                        "head network" => {
                            body["head"]["repo"]["full_name"] = json!("cgwalters-bot/unrelated")
                        }
                        "partial merge" => body["body"] = json!(format!("Part of {REPO}#31")),
                        "no record open" | "conflicting fork" => body["state"] = json!("open"),
                        "invalid fork state" => body["state"] = json!("unknown"),
                        _ => {}
                    }
                } else if path.contains("/timeline?") {
                    match case {
                        "conflicting fork" => body.as_array_mut().unwrap().push(json!({"event":"cross-referenced","source":{"issue":{"html_url":format!("https://github.com/{REPO}/pull/35"),"pull_request":{}}}})),
                        "pagination" => {
                            entry["answer"]["link"] =
                                json!("<https://api.github.com/next>; rel=\"next\"")
                        }
                        _ => {}
                    }
                } else if path.contains("/issues/34/comments?") {
                    match case {
                        "forged" => body[0]["user"]["login"] = json!("visitor"),
                        "visitor duplicate" => {
                            let mut receipt = body[0].clone();
                            receipt["user"]["login"] = json!("visitor");
                            receipt["id"] = json!(100);
                            body.as_array_mut().unwrap().push(receipt);
                        }
                        "partial merge" => {
                            body[0]["body"] = json!(body[0]["body"].as_str().unwrap().replace(
                                "\"completes_source\": true",
                                "\"completes_source\": false"
                            ))
                        }
                        "duplicate" => {
                            let receipt = body[0].clone();
                            body.as_array_mut().unwrap().push(receipt);
                        }
                        "no record" | "no record open" | "invalid fork state"
                        | "conflicting fork" => *body = json!([]),
                        "legacy prose" => {
                            body[0]["body"] = json!(
                                "Published approved head as upstream.\n\n<!-- agent-board-promote-status -->"
                            )
                        }
                        "pending" => {
                            body[0]["body"] = json!(
                                "Promoting approved head.\n\n<!-- agent-board-promote-status -->"
                            )
                        }
                        "schema" => {
                            body[0]["body"] = json!(
                                body[0]["body"]
                                    .as_str()
                                    .unwrap()
                                    .replace("promoted/v1", "promoted/v2")
                            )
                        }
                        "published branch" => {
                            let text = body[0]["body"].as_str().unwrap();
                            let record =
                                crate::plan::fenced_json_as(text, "agent-board-promoted", "test")
                                    .unwrap()
                                    .unwrap();
                            // Preserve the record's canonical field order.
                            body[0]["body"] = json!(text.replace(
                                &format!("\"published_branch\": {}", record["published_branch"]),
                                "\"published_branch\": \"../bad\"",
                            ));
                        }
                        "source issue" => {
                            body[0]["body"] = json!(
                                body[0]["body"]
                                    .as_str()
                                    .unwrap()
                                    .replace("\"source_issue\": 31", "\"source_issue\": 32")
                            )
                        }
                        "duplicate key" => {
                            body[0]["body"] =
                                json!(body[0]["body"].as_str().unwrap().replace(
                                    "\"fork_pr\": 34,",
                                    "\"fork_pr\": 34, \"fork_pr\": 34,"
                                ))
                        }
                        "unknown field" => {
                            body[0]["body"] =
                                json!(body[0]["body"].as_str().unwrap().replace(
                                    "\"fork_pr\": 34,",
                                    "\"fork_pr\": 34, \"extra\": true,"
                                ))
                        }
                        "edited" | "unknown editor" | "bot edit" => {
                            body[0]["updated_at"] = json!("2026-10-24T00:00:00Z")
                        }
                        _ => {}
                    }
                } else if path.ends_with(&format!("repos/{REPO}")) && case == "network" {
                    body["parent"]["full_name"] = json!("other/repo");
                    body["source"]["full_name"] = json!("other/repo");
                } else if path.ends_with("repos/cgwalters-bot/composefs-rs")
                    && case == "head network"
                {
                    body["full_name"] = json!("cgwalters-bot/unrelated");
                    body["parent"]["full_name"] = json!("other/repo");
                    body["source"]["full_name"] = json!("other/repo");
                    entry["request"]["get"] =
                        json!("https://api.github.com/repos/cgwalters-bot/unrelated");
                }
                if has_comment_metadata(entry) {
                    let nodes = &mut entry["answer"]["data"]["repository"]["pullRequest"]["comments"]
                        ["nodes"];
                    match case {
                        "visitor duplicate" => {
                            let mut visitor = nodes[0].clone();
                            visitor["author"] = json!({"login":"visitor"});
                            visitor["url"] = json!(format!(
                                "https://github.com/{REPO}/pull/34#issuecomment-100"
                            ));
                            nodes.as_array_mut().unwrap().push(visitor);
                        }
                        "no record" | "no record open" => *nodes = json!([]),
                        "missing metadata" => {
                            nodes[0].as_object_mut().unwrap().remove("editor");
                        }
                        "edited" | "unknown editor" | "bot edit" => {
                            nodes[0]["lastEditedAt"] = json!("2026-10-24T00:00:00Z");
                            nodes[0]["editor"] = match case {
                                "edited" => json!({"login":"visitor"}),
                                "bot edit" => json!({"login":"cgwalters-bot"}),
                                _ => Value::Null,
                            };
                        }
                        _ => {}
                    }
                }
            }
            if case == "metadata read" {
                replay.requests.retain(|e| !has_comment_metadata(e));
            }
            if case == "conflicting fork" {
                let mut fork = replay
                    .requests
                    .iter()
                    .find(|e| {
                        e["request"]["get"]
                            .as_str()
                            .is_some_and(|p| p.ends_with("/pulls/34"))
                    })
                    .unwrap()["answer"]["body"]
                    .clone();
                fork["state"] = json!("open");
                fork["number"] = json!(35);
                replay.requests.push(json!({"request":{"get":format!("https://api.github.com/repos/{REPO}/pulls/35")},"answer":{"status":200,"link":null,"body":fork}}));
                replay.requests.push(json!({"request":{"get":format!("https://api.github.com/repos/{REPO}/issues/35/comments?per_page=100&page=1")},"answer":{"status":200,"link":null,"body":[]}}));
            }
            let facts = crate::pass::tests::facts(REPO, 31, "2026-10-23T00:00:00Z");
            let at = key(&facts.issue);
            let mut read = BoardRead {
                options: vec![],
                items: BTreeMap::from([(at.clone(), facts)]),
            };
            let result = crate::promote::handoff::enrich(&replay, &config, &mut read.items);
            let valid = matches!(
                case,
                "open"
                    | "merge"
                    | "bot edit"
                    | "no record open"
                    | "visitor duplicate"
                    | "forged"
                    | "no record"
                    | "partial merge"
                    | "stripped upstream"
                    | "stripped merge"
            );
            let fatal = matches!(
                case,
                "network" | "missing read" | "pagination" | "metadata read"
            );
            assert_eq!(result.is_err(), fatal, "{case}: {result:?}");
            if !valid {
                if !fatal {
                    let notices = result.unwrap();
                    assert!(!notices.is_empty(), "{case}");
                    assert_eq!(
                        read.items[&at].promotion,
                        Some(Promotion::Unknown),
                        "{case}"
                    );
                    // Put every local refusal beside a good publication in one
                    // board. Move only item identities, leaving shared metadata.
                    let offset = (bad_keys.len() as u64 + 1) * 100;
                    fn relocate(value: &mut Value, offset: u64) {
                        match value {
                            Value::Number(n) if matches!(n.as_u64(), Some(31 | 34 | 35 | 70)) => {
                                *value = json!(n.as_u64().unwrap() + offset);
                            }
                            Value::String(s) => {
                                for n in [31, 34, 35, 70] {
                                    for (before, after) in [
                                        (format!("/{n}"), format!("/{}", n + offset)),
                                        (format!("#{n}"), format!("#{}", n + offset)),
                                        (format!(": {n},"), format!(": {},", n + offset)),
                                    ] {
                                        *s = s.replace(&before, &after);
                                    }
                                }
                            }
                            Value::Array(rows) => rows.iter_mut().for_each(|v| relocate(v, offset)),
                            Value::Object(fields) => {
                                fields.values_mut().for_each(|v| relocate(v, offset))
                            }
                            _ => {}
                        }
                    }
                    for mut entry in replay.requests {
                        relocate(&mut entry, offset);
                        if !mixed
                            .requests
                            .iter()
                            .any(|e| e["request"] == entry["request"])
                        {
                            mixed.requests.push(entry);
                        }
                    }
                    for notice in notices {
                        let mut notice = json!(notice);
                        relocate(&mut notice, offset);
                        expected_notices.push(notice.as_str().unwrap().to_owned());
                    }
                    let facts =
                        crate::pass::tests::facts(REPO, 31 + offset, "2026-10-23T00:00:00Z");
                    let at = key(&facts.issue);
                    mixed_items.insert(at.clone(), facts);
                    bad_keys.push(at);
                }
                continue;
            }
            let facts = &read.items[&at];
            let busy = BTreeMap::new();
            if matches!(case, "forged" | "no record" | "partial merge") {
                assert!(facts.promotion.is_none(), "{case}");
                assert!(
                    hold(facts, &busy, &[&config.operator, &config.bot]).is_none(),
                    "{case}"
                );
                assert!(
                    revisit::revisit_hold(facts, &busy, &[&config.operator, &config.bot]).is_none(),
                    "{case}"
                );
                continue;
            }
            let merged = matches!(case, "merge" | "stripped merge");
            let held = hold(facts, &busy, &[&config.operator, &config.bot]).unwrap();
            assert_eq!(
                held.kind,
                if merged {
                    HoldKind::Closed
                } else {
                    HoldKind::PrOpen
                },
                "{case}"
            );
            assert_eq!(
                revisit::revisit_hold(facts, &busy, &[&config.operator, &config.bot])
                    .unwrap()
                    .kind,
                if merged {
                    HoldKind::Closed
                } else {
                    HoldKind::PrOpen
                },
                "revisit {case}"
            );
            let item: Item = serde_json::from_value(json!({
                "identity": facts.issue, "title": case, "state":"open", "status":"Todo",
                "priority":null, "turn":null, "fields_complete":true, "content_kind":"issue"
            }))
            .unwrap();
            let ours = Ours {
                operator: &config.operator,
                bot: &config.bot,
                stale_before: Some(replay.now),
            };
            let mut status = item_facts(&item, Some(&busy), Some(&read), &ours);
            assert_eq!(
                derive(&status).unwrap().to,
                if merged { Done } else { InProgress },
                "{case}"
            );
            status.status = Some(Blocked);
            assert_eq!(derive(&status).map(|c| c.to), merged.then_some(Done));
            status.status = Some(Todo);
            status.needs_human = true;
            assert_eq!(
                derive(&status).unwrap().to,
                if merged { Done } else { NeedsHuman }
            );
        }
        let notices =
            crate::promote::handoff::enrich(&mixed, &mixed_config, &mut mixed_items).unwrap();
        expected_notices.sort();
        assert_eq!(notices, expected_notices);
        assert!(matches!(
            mixed_items[&good_key].promotion,
            Some(Promotion::Open(_))
        ));
        for at in bad_keys {
            assert_eq!(mixed_items[&at].promotion, Some(Promotion::Unknown), "{at}");
        }
    }

    #[test]
    fn ambiguous_handoffs_do_not_hide_a_good_neighbor() {
        const REPO: &str = "cgwalters-forge/composefs-rs";
        let (mut replay, config) = crate::promote::tests::handoff_scenario();
        let template = replay
            .requests
            .iter()
            .find(|entry| {
                entry["request"]["get"]
                    .as_str()
                    .is_some_and(|p| p.ends_with("/pulls/34"))
            })
            .unwrap()["answer"]["body"]
            .clone();
        replay.requests.push(json!({"request":{"get":format!("https://api.github.com/repos/{REPO}/issues/30/timeline?per_page=100&page=1")},"answer":{"status":200,"link":null,"body":[]}}));
        for (n, body) in [
            (32, json!("No source")),
            (33, json!(format!("Closes {REPO}#30\nCloses {REPO}#29"))),
            (35, Value::Null),
        ] {
            let mut pull = template.clone();
            pull["number"] = json!(n);
            pull["state"] = json!("open");
            pull["body"] = json!(body);
            replay.requests.push(json!({"request":{"get":format!("https://api.github.com/repos/{REPO}/pulls/{n}")},"answer":{"status":200,"link":null,"body":pull}}));
            replay.requests.push(json!({"request":{"get":format!("https://api.github.com/repos/{REPO}/issues/{n}/comments?per_page=100&page=1")},"answer":{"status":200,"link":null,"body":[]}}));
            for entry in &mut replay.requests {
                if entry["request"]["get"]
                    .as_str()
                    .is_some_and(|p| p.contains("/issues/30/timeline?"))
                {
                    entry["answer"]["body"].as_array_mut().unwrap().push(json!({"event":"cross-referenced","source":{"issue":{"html_url":format!("https://github.com/{REPO}/pull/{n}"),"pull_request":{}}}}));
                }
            }
        }
        let facts = crate::pass::tests::facts(REPO, 31, "2026-10-23T00:00:00Z");
        let at = key(&facts.issue);
        let mut items = BTreeMap::from([(at.clone(), facts)]);
        let unknown = crate::pass::tests::facts(REPO, 30, "2026-10-23T00:00:00Z");
        let unknown_key = key(&unknown.issue);
        items.insert(unknown_key.clone(), unknown);
        let notices = crate::promote::handoff::enrich(&replay, &config, &mut items).unwrap();
        assert_eq!(
            notices,
            [
                (32, "handoff needs one deterministic source issue"),
                (33, "handoff needs one deterministic source issue"),
                (35, "missing source linkage")
            ]
            .map(|(n, why)| format!(
                "needs-supervisor: promotion handoff {REPO}#{n}: {why}; skipped"
            ))
        );
        assert!(matches!(items[&at].promotion, Some(Promotion::Open(_))));
        assert_eq!(items[&unknown_key].promotion, Some(Promotion::Unknown));
    }

    /// Scenario edits: source issue substituted into the recorded board, a
    /// closed fork and an open upstream. Replay rejects every attempted write.
    #[test]
    fn promotion_handoff_abandoned_attempt_and_unrelated_history() {
        const REPO: &str = "cgwalters-forge/composefs-rs";
        let (mut replay, config) = crate::promote::tests::handoff_scenario();
        let mut replacement = Value::Null;
        for entry in &mut replay.requests {
            let path = entry["request"]["get"].as_str().unwrap_or("").to_owned();
            if path.ends_with("/pulls/34") {
                replacement = entry["answer"]["body"].clone();
                replacement["number"] = json!(35);
                replacement["state"] = json!("open");
            } else if path.contains("/issues/34/comments?") {
                entry["answer"]["body"] = json!([]);
            } else if path.contains("/issues/31/timeline?") {
                entry["answer"]["body"].as_array_mut().unwrap().push(json!({
                    "event":"cross-referenced", "source":{"issue":{
                        "html_url":format!("https://github.com/{REPO}/pull/35"), "pull_request":{}
                    }}
                }));
            }
        }
        for (path, body) in [
            (format!("repos/{REPO}/pulls/35"), replacement),
            (
                format!("repos/{REPO}/issues/35/comments?per_page=100&page=1"),
                json!([]),
            ),
        ] {
            replay.requests.push(json!({"request":{"get":format!("https://api.github.com/{path}")},"answer":{"status":200,"link":null,"body":body}}));
        }
        // Ten full pages of unrelated history used to exhaust the global
        // listing cap. None is needed to read this source's two attempts.
        for page in 1..=10 {
            replay.requests.push(json!({"request":{"get":format!("https://api.github.com/repos/{REPO}/pulls?state=all&sort=created&direction=asc&per_page=100&page={page}")},"answer":{"status":200,"link":"<https://api.github.com/next>; rel=\"next\"","body":vec![json!({"user":{"login":"visitor"}});100]}}));
        }
        let facts = crate::pass::tests::facts(REPO, 31, "2026-10-23T00:00:00Z");
        let at = key(&facts.issue);
        let mut items = BTreeMap::from([(at.clone(), facts)]);
        crate::promote::handoff::enrich(&replay, &config, &mut items).unwrap();
        assert!(
            matches!(&items[&at].promotion, Some(super::super::Promotion::Open(p)) if p.number == 35)
        );
    }

    #[test]
    fn promotion_handoff_pass_preview_holds_scheduling_without_writes() {
        const REPO: &str = "cgwalters-forge/composefs-rs";
        for case in [
            "open",
            "merge",
            "closed-unmerged",
            "unread",
            "retarget off-board",
            "retarget closed",
            "removed source",
        ] {
            let mut replay = replay();
            let mut added = crate::pass::tests::replay();
            replay.now = added.now;
            let (handoff, mut promotion_config) = crate::promote::tests::handoff_scenario();
            added.requests.extend(handoff.requests);
            for entry in added.requests {
                if !replay
                    .requests
                    .iter()
                    .any(|e| e["request"] == entry["request"])
                {
                    replay.requests.push(entry);
                }
            }
            for entry in &mut replay.requests {
                // Substitute one source issue in both independent board reads.
                for path in [
                    "/data/repositoryOwner/projectV2/items/nodes",
                    "/data/node/items/nodes",
                ] {
                    if let Some(nodes) = entry["answer"]
                        .pointer_mut(path)
                        .and_then(Value::as_array_mut)
                    {
                        for node in nodes.iter_mut() {
                            let content = &mut node["content"];
                            if text(content, "/repository/nameWithOwner") == "bootc-dev/bcvk"
                                && content["number"].as_u64()
                                    == Some(if path.contains("repositoryOwner") {
                                        157
                                    } else {
                                        153
                                    })
                            {
                                content["repository"]["nameWithOwner"] = json!(REPO);
                                content["number"] = json!(31);
                                content["state"] = json!("OPEN");
                                content["author"] = json!({"login":"cgwalters"});
                                node["status"] = json!({"name":"Todo"});
                                if let Some(fields) = node["fieldValues"]["nodes"].as_array_mut() {
                                    for field in fields {
                                        if text(field, "/field/name") == "Status" {
                                            field["name"] = json!("Todo");
                                            field["optionId"] = json!(option("Todo"));
                                        }
                                    }
                                }
                            }
                        }
                        if case == "retarget closed"
                            && path.contains("repositoryOwner")
                            && let Some(source) = nodes.iter().find(|node| {
                                text(node, "/content/repository/nameWithOwner") == REPO
                            })
                        {
                            let mut closed = source.clone();
                            closed["content"]["number"] = json!(32);
                            closed["content"]["state"] = json!("CLOSED");
                            nodes.push(closed);
                        }
                    }
                }
                if case.starts_with("retarget")
                    && entry["request"]["get"]
                        .as_str()
                        .is_some_and(|p| p.ends_with("/pulls/34"))
                {
                    entry["answer"]["body"]["body"] = json!(format!("Part of {REPO}#32"));
                }
                if case == "removed source"
                    && entry["request"]["get"]
                        .as_str()
                        .is_some_and(|p| p.ends_with("/pulls/34"))
                {
                    entry["answer"]["body"]["body"] = Value::Null;
                }
                if entry["request"]["get"]
                    .as_str()
                    .is_some_and(|p| p.ends_with("/pulls/70"))
                {
                    match case {
                        "unread" => entry["answer"]["status"] = json!(403),
                        "merge" => {
                            entry["answer"]["body"]["state"] = json!("closed");
                            entry["answer"]["body"]["merged"] = json!(true);
                            entry["answer"]["body"]["merged_at"] = json!("2026-10-24T00:00:00Z");
                        }
                        "closed-unmerged" => entry["answer"]["body"]["state"] = json!("closed"),
                        _ => {}
                    }
                }
            }
            let mut config = crate::pass::tests::config(json!({"wip":8,"workRepositories":[REPO]}));
            config.promote = promotion_config.promote.take();
            let report = crate::pass::tests::preview(&config, &replay);
            assert_eq!(
                report.failures,
                report.failed_operations.len(),
                "{case}: {:?}",
                report.lines
            );
            if case == "open" {
                let mut deferred = 0;
                for limit in 0..=report.spent.requests {
                    let bounded = crate::pass::tests::preview_within(&config, &replay, limit);
                    assert_eq!(bounded.failures, 0, "limit {limit}: {:?}", bounded.lines);
                    assert!(
                        !bounded.lines.iter().any(|line| line.contains("error:")),
                        "limit {limit}: {:?}",
                        bounded.lines
                    );
                    if bounded
                        .lines
                        .iter()
                        .any(|line| line == "promotion handoff deferred: budget")
                    {
                        deferred += 1;
                        assert!(
                            !bounded
                                .lines
                                .iter()
                                .any(|line| line.starts_with(&format!("status {REPO}#31:"))),
                            "limit {limit}: {:?}",
                            bounded.lines
                        );
                    }
                }
                assert!(deferred > 0);
            }
            assert_eq!(report.tally.1.started, 0, "{:?}", report.lines);
            assert!(
                !report
                    .lines
                    .iter()
                    .any(|l| l.starts_with("start ") && l.contains(REPO)),
                "{:?}",
                report.lines
            );
            if case == "unread" {
                assert!(report.failures > 0, "{:?}", report.lines);
                if case.starts_with("retarget") {
                    assert!(
                        report
                            .lines
                            .iter()
                            .any(|l| l.contains("handoff identity mismatch")),
                        "{case}: {:?}",
                        report.lines
                    );
                }
                assert!(
                    !report
                        .lines
                        .iter()
                        .any(|l| l.starts_with(&format!("status {REPO}#31:"))),
                    "{:?}",
                    report.lines
                );
            } else if matches!(case, "removed source" | "closed-unmerged")
                || case.starts_with("retarget")
            {
                assert_eq!(report.failures, 0, "{case}: {:?}", report.lines);
                assert!(
                    report
                        .holds
                        .iter()
                        .any(|h| h.hold.kind == HoldKind::Unreadable
                            && h.line().contains("promotion handoff needs supervisor")),
                    "{:?}",
                    report.lines
                );
                assert!(
                    report.lines.iter().any(|line| {
                        line.starts_with("schedule: claude under pace; no start:")
                            && line.ends_with(
                                "; 0 candidate(s) deferred; 1 candidate decision(s) incomplete",
                            )
                    }),
                    "{case}: {:#?}",
                    report.lines
                );
                assert!(
                    !report
                        .lines
                        .iter()
                        .any(|l| l.starts_with(&format!("status {REPO}#31:")))
                );
                assert_eq!(
                    report
                        .lines
                        .iter()
                        .filter(|l| l.starts_with(&format!(
                            "needs-supervisor: promotion handoff {REPO}#34:"
                        )))
                        .count(),
                    1
                );
                assert!(
                    !report
                        .lines
                        .iter()
                        .any(|l| l.starts_with("schedule error:")),
                    "{:?}",
                    report.lines
                );
            } else if case == "merge" {
                assert!(report.lines.iter().any(|l| l.starts_with(&format!("status {REPO}#31: Todo -> Done (merged)"))), "{:?}", report.lines);
            } else {
                assert!(
                    report.holds.iter().any(|h| h.hold.kind == HoldKind::PrOpen
                        && h.line().contains("composefs/composefs-rs#70")),
                    "{:?}",
                    report.lines
                );
                assert!(
                    report
                        .lines
                        .iter()
                        .any(|l| l.starts_with(&format!("status {REPO}#31: Todo -> In Progress"))),
                    "{:?}",
                    report.lines
                );
            }
        }
    }

    /// The recorded board as a forge that takes Status writes: an item's
    /// board memberships come from its recorded node, with the Status a
    /// person set since where `since` names one.
    struct Board {
        replay: Replay,
        since: BTreeMap<&'static str, &'static str>,
        writes: RefCell<Vec<Value>>,
        refuse_second_mutation: Option<&'static str>,
    }

    const REFUSED_PAGE: &str = "point-budget-exhausted";
    const FAILED_PAGE: &str = "execution-failed";

    impl Board {
        /// The recorded board items.
        fn items(&self) -> impl Iterator<Item = &Value> {
            let pages = self.replay.requests.iter().filter_map(|e| {
                e["answer"]
                    .pointer("/data/node/items/nodes")
                    .and_then(Value::as_array)
            });
            pages.flatten()
        }

        fn node(&self, repo: &str, number: &Value) -> Value {
            self.items()
                .find(|n| {
                    text(n, "/content/repository/nameWithOwner") == repo
                        && n["content"]["number"] == *number
                })
                .cloned()
                .unwrap_or_else(|| panic!("{repo}#{number} is not on the board"))
        }

        /// The recorded board item by its id.
        fn item(&self, id: &str) -> Value {
            self.items()
                .find(|n| n["id"] == id)
                .cloned()
                .unwrap_or_else(|| panic!("no board item {id}"))
        }
    }

    impl Broker for Board {
        fn usage(&self, url: &str) -> Result<Value> {
            self.replay.usage(url)
        }

        fn grant(&self, url: &str) -> Result<Value> {
            self.replay.grant(url)
        }
    }

    impl Rest for Board {
        fn get(&self, url: &str, validator: Option<(&str, &str)>) -> Result<RestResponse> {
            self.replay.get(url, validator)
        }

        fn send(&self, method: &str, url: &str, _: &Value) -> Result<(u16, Value)> {
            bail!("unexpected {method} {url}")
        }
    }

    impl crate::github::GraphQl for Board {
        async fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
            Transport::graphql(self, query, variables)
        }
    }

    impl Transport for Board {
        fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
            if variables["cursor"] == REFUSED_PAGE {
                return crate::github::response_data(json!({"errors": [{"type": "RATE_LIMITED"}]}));
            }
            if variables["cursor"] == FAILED_PAGE {
                assert!(query.contains("items(first:"));
                return crate::github::response_data(json!({"errors": [{"type": "UNKNOWN",
                    "message": "Something went wrong while executing your query."}]}));
            }
            if query.starts_with("mutation") {
                if let Some(kind) = self.refuse_second_mutation
                    && self.writes.borrow().len() == 1
                {
                    return crate::github::response_data(json!({"errors": [{"type": kind}]}));
                }
                self.writes.borrow_mut().push(variables.clone());
                let option = &variables["value"]["singleSelectOptionId"];
                return Ok(json!({"updateProjectV2ItemFieldValue": {"projectV2Item": {
                    "id": variables["item"], "fieldValueByName": {"optionId": option}}}}));
            }
            // What the bot sees through an issue in a repository of another
            // owner: no board at all, though the item is on it.
            if query.contains("issueOrPullRequest") {
                return Ok(
                    json!({"repository": {"issueOrPullRequest": {"projectItems": {
                    "nodes": [], "totalCount": 0}}}}),
                );
            }
            if query != ITEM_QUERY {
                return self.replay.graphql(query, variables);
            }
            let node = self.item(text(&variables, "/item"));
            let content = &node["content"];
            let at = format!(
                "{}#{}",
                text(content, "/repository/nameWithOwner"),
                content["number"]
            );
            let values = node["fieldValues"]["nodes"].as_array().unwrap();
            let recorded = values
                .iter()
                .find(|v| text(v, "/field/name") == "Status")
                .map(|v| json!({"name": v["name"]}));
            let status = match self.since.get(at.as_str()) {
                Some(name) => json!({"name": name}),
                None => recorded.unwrap_or(Value::Null),
            };
            let project = json!({"id": "PVT_kwDOE9oHIs4BlJLc", "number": 1,
                "owner": {"login": "cgwalters-forge"}});
            Ok(json!({"node": {"id": node["id"], "project": project, "status": status}}))
        }
    }

    /// An applying pass writes the first changes `--max-writes` allows and
    /// holds the rest, a line each; a Status a person changed since the
    /// board was read is left, and takes no write.
    #[test]
    fn caps_hold_status_writes_past_max_writes() {
        let board = Board {
            replay: replay(),
            since: BTreeMap::from([("bootc-dev/bootc#1030", "Todo")]),
            writes: RefCell::new(vec![]),
            refuse_second_mutation: None,
        };
        let limits = Limits {
            dispatch: Some(0),
            writes: Some(2),
            ..Limits::default()
        };
        let mode = (Mode::Local, limits);
        let config = config();
        let now = board.replay.now;
        let report = block(run(&board, &board, &config, State::default(), mode, now)).unwrap();
        let mut expected = vec![
            "status: 36 change(s) of 46 item(s) read; 2 kept, their own facts not read whole",
            CHANGES[0],
            "status bootc-dev/bootc#1030: changed to Todo since the board was read; left for the next pass",
            CHANGES[2],
        ];
        let held: Vec<String> = CHANGES[3..]
            .iter()
            .map(|l| format!("held by --max-writes: {l}"))
            .collect();
        expected.extend(held.iter().map(String::as_str));
        assert_eq!(stage(&report), expected);
        assert_eq!(
            report.summary,
            "summary: dispatched 0/0, writes 2/2, held 33"
        );
        assert_eq!(report.failures, 0);
        let written: Vec<(String, String)> = board
            .writes
            .borrow()
            .iter()
            .map(|w| {
                (
                    text(w, "/item").into(),
                    text(w, "/value/singleSelectOptionId").into(),
                )
            })
            .collect();
        let item = |repo: &str, n: u64| text(&board.node(repo, &n.into()), "/id").to_owned();
        let todo = option("Todo");
        assert_eq!(
            written,
            [
                (item("bootc-dev/bcvk", 153), todo.clone()),
                (item("bootc-dev/bootc", 2335), todo),
            ]
        );
    }

    /// An item in a repository of another owner, whose issue lists no board
    /// to the bot, is still re-read and written, by its board item's id.
    #[test]
    fn status_writes_reach_items_of_other_owners() {
        let board = Board {
            replay: replay(),
            since: BTreeMap::new(),
            writes: RefCell::new(vec![]),
            refuse_second_mutation: None,
        };
        let limits = Limits {
            dispatch: Some(0),
            writes: Some(3),
            ..Limits::default()
        };
        let config = config();
        let now = board.replay.now;
        let report = block(run(
            &board,
            &board,
            &config,
            State::default(),
            (Mode::Local, limits),
            now,
        ))
        .unwrap();
        assert_eq!(stage(&report)[1..4], CHANGES[..3]);
        assert_eq!(report.failures, 0, "{:#?}", report.lines);
        let written: Vec<String> = board
            .writes
            .borrow()
            .iter()
            .map(|w| text(w, "/item").to_owned())
            .collect();
        let item = |n: u64| {
            text(
                &board.node(
                    if n == 153 {
                        "bootc-dev/bcvk"
                    } else {
                        "bootc-dev/bootc"
                    },
                    &n.into(),
                ),
                "/id",
            )
            .to_owned()
        };
        assert_eq!(written, [item(153), item(1030), item(2335)]);
        assert!(
            written.iter().all(|id| id.starts_with("PVTI_")),
            "{written:?}"
        );
    }

    /// Past its request budget an applying pass stops writing Status, and
    /// says how many changes wait for the next pass, rather than fail each.
    #[test]
    fn status_writes_stop_at_the_request_budget() {
        let board = Board {
            replay: replay(),
            since: BTreeMap::new(),
            writes: RefCell::new(vec![]),
            refuse_second_mutation: None,
        };
        // The recording's 16 reads and stage 3's one, then two changes'
        // read and write each.
        let bounds = Bounds::new(
            17 + WRITE_RESERVE + 4,
            Instant::now() + Duration::from_secs(60),
        );
        let state = (
            State::default(),
            Mode::Local,
            Limits::default(),
            board.replay.now,
        );
        let report = block(run_within(&board, &board, &config(), state, &bounds)).unwrap();
        let lines = stage(&report);
        assert_eq!(lines[1..3], CHANGES[..2]);
        assert_eq!(
            lines[3..],
            [
                "status: the pass's request budget or time is spent; 34 change(s) wait for the next pass"
            ]
        );
        assert_eq!(board.writes.borrow().len(), 2);
        assert_eq!(report.failures, 0);
        assert!(report.failed_operations.is_empty());
    }

    #[test]
    fn status_writes_defer_when_graphql_points_run_out() {
        let board = Board {
            replay: replay(),
            since: BTreeMap::new(),
            writes: RefCell::new(vec![]),
            refuse_second_mutation: None,
        };
        let run = |bounds: &Bounds, writes| {
            block(run_within(
                &board,
                &board,
                &config(),
                (
                    State::default(),
                    Mode::Local,
                    Limits {
                        writes,
                        ..Limits::default()
                    },
                    board.replay.now,
                ),
                bounds,
            ))
            .unwrap()
        };
        let bounds = || Bounds::new(PASS_REQUEST_LIMIT, Instant::now() + Duration::from_secs(60));
        let before_edits = run(&bounds(), Some(0)).spent.points;
        // Spend enough for one edit, then stop either before the next
        // item's re-read or after it but before its mutation.
        for extra in [0, QUERY_POINTS] {
            board.writes.borrow_mut().clear();
            let bounds = bounds();
            let limit = before_edits + QUERY_POINTS + MUTATION_POINTS + extra;
            bounds.graphql_limit.set(Some(limit));
            let report = run(&bounds, None);
            let deferred = format!(
                "status deferred: the pass's estimated GraphQL point budget ({limit}) is spent; 35 change(s) wait for the next pass"
            );
            assert_eq!(stage(&report)[1..], [CHANGES[0], deferred.as_str(),]);
            assert_eq!(board.writes.borrow().len(), 1);
            assert_eq!(report.spent.points, limit);
            assert_eq!(report.summary, "summary: dispatched 0, writes 1, held 0");
            assert_eq!(report.failures, 0, "{:#?}", report.lines);
        }
    }

    #[test]
    fn status_defers_only_a_primary_graphql_refusal() {
        for kind in ["RATE_LIMITED", "RATE_LIMIT", "UNKNOWN"] {
            let board = Board {
                replay: replay(),
                since: BTreeMap::new(),
                writes: RefCell::new(vec![]),
                refuse_second_mutation: Some(kind),
            };
            let report = block(run(
                &board,
                &board,
                &config(),
                State::default(),
                (
                    Mode::Local,
                    Limits {
                        writes: Some(2),
                        ..Limits::default()
                    },
                ),
                board.replay.now,
            ))
            .unwrap();
            assert_eq!(board.writes.borrow().len(), 1);
            assert_eq!(report.spent.rate_limited, kind != "UNKNOWN");
            if kind == "RATE_LIMITED" {
                assert_eq!(report.failures, 0);
                assert_eq!(
                    stage(&report)[1..],
                    [
                        CHANGES[0],
                        "status deferred: GitHub's GraphQL points are exhausted; 35 change(s) wait for the next pass"
                    ]
                );
            } else if kind == "RATE_LIMIT" {
                assert_eq!(report.failures, 1);
                assert!(
                    report
                        .lines
                        .iter()
                        .any(|line| line.starts_with("rate-limited:"))
                );
            } else {
                assert_eq!(report.failures, 1);
                assert!(
                    stage(&report)
                        .iter()
                        .any(|line| line.contains("GitHub GraphQL: UNKNOWN:"))
                );
                assert!(
                    !stage(&report)
                        .iter()
                        .any(|line| line.starts_with("status deferred:"))
                );
            }
        }
    }

    #[test]
    fn status_discards_a_partial_snapshot_on_primary_graphql_refusal() {
        // The snapshot's own pages, then, after a whole snapshot, the open
        // issues' read that scheduling left to Status under wip 0.
        for read in ["/data/node/items", "/data/repositoryOwner/projectV2/items"] {
            let mut replay = replay();
            let first_page = replay
                .requests
                .iter_mut()
                .find_map(|entry| entry["answer"].pointer_mut(read))
                .unwrap();
            assert!(!first_page["nodes"].as_array().unwrap().is_empty());
            first_page["pageInfo"] = json!({"hasNextPage": true, "endCursor": REFUSED_PAGE});
            let board = Board {
                replay,
                since: BTreeMap::new(),
                writes: RefCell::new(vec![]),
                refuse_second_mutation: None,
            };
            let now = board.replay.now;
            let pass = |client: &dyn Fn() -> Report| {
                let report = client();
                assert_eq!(
                    stage(&report),
                    [
                        "status deferred: GitHub's GraphQL points are exhausted; board snapshot discarded"
                    ],
                    "{read}"
                );
                assert!(board.writes.borrow().is_empty(), "{read}");
                assert!(report.spent.rate_limited, "{read}");
                assert_eq!(report.failures, 0, "{read}: {:#?}", report.lines);
            };
            let mode = (Mode::Local, Limits::default());
            pass(&|| block(run(&board, &board, &config(), State::default(), mode, now)).unwrap());
            // A recording keeps the typed refusal, so its replay defers too.
            let recorder = crate::pass::Recorder::new(&board);
            let live = || {
                block(run(
                    &recorder,
                    &recorder,
                    &config(),
                    State::default(),
                    mode,
                    now,
                ))
            };
            pass(&|| live().unwrap());
            let fixture = serde_json::from_str(&recorder.fixture(now).unwrap()).unwrap();
            let replay = Replay::from_json(&fixture).unwrap();
            pass(&|| {
                block(run(
                    &replay,
                    &replay,
                    &config(),
                    State::default(),
                    mode,
                    now,
                ))
                .unwrap()
            });
        }
    }

    #[test]
    fn status_membership_retry_exhaustion_and_budget_leave_no_writes() {
        let mut replay = replay();
        let first_page = replay
            .requests
            .iter_mut()
            .find_map(|entry| entry["answer"].pointer_mut("/data/node/items"))
            .unwrap();
        assert!(!first_page["nodes"].as_array().unwrap().is_empty());
        first_page["pageInfo"] = json!({"hasNextPage": true, "endCursor": FAILED_PAGE});
        let board = Board {
            replay,
            since: BTreeMap::new(),
            writes: RefCell::new(vec![]),
            refuse_second_mutation: None,
        };
        let config = config();
        let now = board.replay.now;
        let pass = |limit| {
            block(run_within(
                &board,
                &board,
                &config,
                (State::default(), Mode::Local, Limits::default(), now),
                &Bounds::new(limit, Instant::now() + Duration::from_secs(60)),
            ))
            .unwrap()
        };
        let spent = |report: &Report| report.spent.by_stage[Stage::Status as usize];
        let terminal = pass(PASS_REQUEST_LIMIT);
        assert_eq!(spent(&terminal), 7); // Schema, first page, and all four attempts.
        assert_eq!(terminal.failures, 0, "{:?}", terminal.lines);
        assert!(terminal.failed_operations.is_empty());
        assert!(!terminal.spent.rate_limited);
        let lines = stage(&terminal);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].starts_with(
            "status deferred: GitHub membership retries exhausted (page size 12, cursor set: true):"
        ));
        assert!(lines[0].contains("GitHub GraphQL: UNKNOWN:"));
        assert!(lines[0].ends_with("; board snapshot discarded"));
        assert!(board.writes.borrow().is_empty());
        let deferred = pass(terminal.spent.requests - 2 + WRITE_RESERVE);
        assert_eq!(spent(&deferred), 5);
        assert_eq!(deferred.failures, 0, "{:?}", deferred.lines);
        assert_eq!(stage(&deferred), ["status deferred: budget"]);
        assert!(board.writes.borrow().is_empty());

        // A fresh recording must keep the classification, not just its text.
        let recorder = crate::pass::Recorder::new(&board);
        let preview = |client: &Replay| {
            block(run(
                client,
                client,
                &config,
                State::default(),
                (Mode::Preview, Limits::default()),
                now,
            ))
            .unwrap()
        };
        block(run(
            &recorder,
            &recorder,
            &config,
            State::default(),
            (Mode::Preview, Limits::default()),
            now,
        ))
        .unwrap();
        let fixture = serde_json::from_str(&recorder.fixture(now).unwrap()).unwrap();
        let replayed = preview(&Replay::from_json(&fixture).unwrap());
        assert_eq!(spent(&replayed), 7);
        assert_eq!(replayed.failures, 0, "{:?}", replayed.lines);
        assert_eq!(stage(&replayed), stage(&terminal));
    }

    #[test]
    fn status_schema_execution_error_still_fails_the_pass() {
        let mut replay = replay();
        let schema_answer = replay
            .requests
            .iter_mut()
            .map(|entry| &mut entry["answer"])
            .find(|answer| answer.pointer("/data/node/fields/nodes").is_some())
            .unwrap();
        *schema_answer = json!({(EXECUTION_FAILED): true, "error": "GitHub GraphQL: UNKNOWN: schema read failed"});
        let report = block(run(
            &replay,
            &replay,
            &config(),
            State::default(),
            (Mode::Local, Limits::default()),
            replay.now,
        ))
        .unwrap();
        assert_eq!(report.failures, 1, "{:?}", report.lines);
        let lines = stage(&report);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].starts_with("status error: reading the whole board:"));
        assert!(lines[0].ends_with("GitHub GraphQL: UNKNOWN: schema read failed"));
    }

    #[test]
    fn status_read_defers_without_writes_at_each_budget_boundary() {
        // Cover refusal before the first request and partway through the
        // snapshot; there must be no derivation from a partial board.
        for limit in WRITE_RESERVE..17 + WRITE_RESERVE {
            let board = Board {
                replay: replay(),
                since: BTreeMap::new(),
                writes: RefCell::new(vec![]),
                refuse_second_mutation: None,
            };
            let bounds = Bounds::new(limit, Instant::now() + Duration::from_secs(60));
            let report = block(run_within(
                &board,
                &board,
                &config(),
                (
                    State::default(),
                    Mode::Local,
                    Limits::default(),
                    board.replay.now,
                ),
                &bounds,
            ))
            .unwrap();
            assert_eq!(
                stage(&report),
                ["status deferred: budget"],
                "limit {limit}: {:?}",
                report.lines
            );
            assert!(board.writes.borrow().is_empty(), "limit {limit}");
            assert!(!report.lines.iter().any(|l| l.starts_with("status error:")));
        }
    }

    /// The recorded Status option's id.
    fn option(name: &str) -> String {
        let replay = replay();
        let fields = replay
            .requests
            .iter()
            .find_map(|e| e["answer"].pointer("/data/node/fields/nodes"))
            .unwrap();
        let status = fields
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == "Status")
            .unwrap();
        let options = status["options"].as_array().unwrap();
        let option = options.iter().find(|o| o["name"] == name).unwrap();
        text(option, "/id").to_owned()
    }

    /// What each combination of facts makes of an item's Status.
    #[test]
    fn derive_table() {
        // Facts read whole, of an open issue with nothing under way.
        let base = ItemFacts {
            complete: true,
            open: true,
            runs_read: true,
            pulls_read: true,
            ..ItemFacts::default()
        };
        // The case, the current Status, the facts, and the Status and
        // reason derived.
        type Case = (
            &'static str,
            Option<Status>,
            fn(&mut ItemFacts),
            Option<(Status, &'static str)>,
        );
        let cases: Vec<Case> = vec![
            (
                "closed issue",
                Some(Todo),
                |f| f.open = false,
                Some((Done, "closed")),
            ),
            (
                "closed unset",
                None,
                |f| f.open = false,
                Some((Done, "closed")),
            ),
            (
                "merged pull request",
                Some(InReview),
                |f| {
                    (f.pull_request, f.open, f.merged) = (true, false, true);
                },
                Some((Done, "merged")),
            ),
            (
                "closed pull request",
                Some(Draft),
                |f| (f.pull_request, f.open) = (true, false),
                Some((Done, "closed")),
            ),
            (
                "closed and Done already",
                Some(Done),
                |f| f.open = false,
                None,
            ),
            (
                "Done wins over needs-human",
                Some(NeedsHuman),
                |f| (f.open, f.needs_human) = (false, true),
                Some((Done, "closed")),
            ),
            (
                "Done wins over Blocked",
                Some(Blocked),
                |f| f.open = false,
                Some((Done, "closed")),
            ),
            (
                "needs-human",
                Some(Todo),
                |f| f.needs_human = true,
                Some((NeedsHuman, "labelled needs-human")),
            ),
            (
                "assigned to the operator (assignHolds)",
                Some(Todo),
                |f| f.assigned = true,
                Some((NeedsHuman, "assigned to the operator")),
            ),
            (
                "Done wins over an assignment",
                Some(NeedsHuman),
                |f| (f.open, f.assigned) = (false, true),
                Some((Done, "closed")),
            ),
            (
                "needs-human wins over a run",
                Some(InProgress),
                |f| {
                    f.needs_human = true;
                    f.run = Some("https://github.com/o/r/actions/runs/1".into());
                },
                Some((NeedsHuman, "labelled needs-human")),
            ),
            (
                "needs-human already",
                Some(NeedsHuman),
                |f| f.needs_human = true,
                None,
            ),
            (
                "run in flight",
                Some(Todo),
                |f| f.run = Some("https://github.com/o/r/actions/runs/1".into()),
                Some((
                    InProgress,
                    "run in flight, https://github.com/o/r/actions/runs/1",
                )),
            ),
            (
                "open pull request for it",
                None,
                |f| f.pulls = vec!["o/r#2".into()],
                Some((InProgress, "pull request o/r#2 is open")),
            ),
            (
                "open pull requests for it",
                Some(Draft),
                |f| f.pulls = vec!["o/r#2".into(), "x/y#3".into()],
                Some((InProgress, "pull requests o/r#2, x/y#3 are open")),
            ),
            (
                "an open pull request item of ours, In Review",
                Some(InReview),
                |f| (f.pull_request, f.moving) = (true, true),
                Some((InProgress, "open pull request")),
            ),
            (
                "an open pull request item not ours or not moving",
                Some(InProgress),
                |f| f.pull_request = true,
                Some((
                    Todo,
                    "not labelled needs-human, no run in flight or pull request of ours moving",
                )),
            ),
            (
                "In Progress already",
                Some(InProgress),
                |f| f.pulls = vec!["o/r#2".into()],
                None,
            ),
            (
                "In Progress with nothing under way",
                Some(InProgress),
                |_| {},
                Some((
                    Todo,
                    "not labelled needs-human, no run in flight or pull request of ours moving",
                )),
            ),
            (
                "Needs human, unlabelled",
                Some(NeedsHuman),
                |_| {},
                Some((
                    Todo,
                    "not labelled needs-human, no run in flight or pull request of ours moving",
                )),
            ),
            (
                "Done, open again",
                Some(Done),
                |_| {},
                Some((
                    Todo,
                    "open again, not labelled needs-human, no run in flight or pull request of ours moving",
                )),
            ),
            ("a person's Todo stays", Some(Todo), |_| {}, None),
            ("a person's Backlog stays", Some(Backlog), |_| {}, None),
            ("Draft stays", Some(Draft), |_| {}, None),
            ("In Review stays", Some(InReview), |_| {}, None),
            (
                "unset with nothing under way",
                None,
                |_| {},
                Some((
                    Todo,
                    "not labelled needs-human, no run in flight or pull request of ours moving",
                )),
            ),
            (
                "unlisted runs: unset stays",
                None,
                |f| f.runs_read = false,
                None,
            ),
            (
                "Blocked stays with a run",
                Some(Blocked),
                |f| f.run = Some("https://github.com/o/r/actions/runs/1".into()),
                None,
            ),
            (
                "Blocked stays with an open pull request",
                Some(Blocked),
                |f| f.pulls = vec!["o/r#2".into()],
                None,
            ),
            (
                "Blocked stays labelled",
                Some(Blocked),
                |f| f.needs_human = true,
                None,
            ),
            (
                "Blocked stays with nothing under way",
                Some(Blocked),
                |_| {},
                None,
            ),
            (
                "Backlog stays labelled",
                Some(Backlog),
                |f| f.needs_human = true,
                None,
            ),
            (
                "Backlog stays with an open pull request item",
                Some(Backlog),
                |f| (f.pull_request, f.moving) = (true, true),
                None,
            ),
            (
                "Backlog stays with a run",
                Some(Backlog),
                |f| f.run = Some("https://github.com/o/r/actions/runs/1".into()),
                None,
            ),
            (
                "Done wins over Backlog",
                Some(Backlog),
                |f| (f.pull_request, f.open, f.merged) = (true, false, true),
                Some((Done, "merged")),
            ),
            (
                "unlisted runs: In Progress stays",
                Some(InProgress),
                |f| f.runs_read = false,
                None,
            ),
            (
                "unread pull requests: In Progress stays",
                Some(InProgress),
                |f| f.pulls_read = false,
                None,
            ),
            (
                "unlisted runs, but an open pull request",
                Some(Todo),
                |f| {
                    f.runs_read = false;
                    f.pulls = vec!["o/r#2".into()];
                },
                Some((InProgress, "pull request o/r#2 is open")),
            ),
            (
                "facts not read whole: even closed stays",
                Some(Todo),
                |f| (f.complete, f.open) = (false, false),
                None,
            ),
        ];
        for (case, status, edit, expected) in cases {
            let mut facts = ItemFacts {
                status: status.clone(),
                ..base.clone()
            };
            edit(&mut facts);
            let got = derive(&facts).map(|c| {
                assert_eq!(c.from, status, "{case}");
                (c.to, c.reason)
            });
            let expected = expected.map(|(s, r)| (s, r.to_owned()));
            assert_eq!(got, expected, "{case}");
        }
    }

    /// Whose open pull request makes an item In Progress: the bot's and the
    /// operator's, as the item itself or as one that closes an issue; not a
    /// dependency bot's, not an upstream contributor's, and not the bot's
    /// once it has stood still past `pr.staleDays` with no run in flight.
    #[test]
    fn in_progress_is_our_moving_work() {
        let now = OffsetDateTime::parse("2026-10-30T12:00:00Z", &Rfc3339).unwrap();
        let ours = Ours {
            operator: "op",
            bot: "bot",
            stale_before: Some(now - time::Duration::days(2)),
        };
        let (fresh, stale) = ("2026-10-30T00:00:00Z", "2026-10-20T00:00:00Z");
        let run = "https://github.com/o/t/actions/runs/1";
        // The case; the board item (a pull request, else an issue an open
        // pull request closes); that pull request's author and last update;
        // whether a run is in flight; and the Status an In Progress item
        // takes, `None` to keep it.
        type Case = (
            &'static str,
            &'static str,
            &'static str,
            &'static str,
            bool,
            Option<Status>,
        );
        let cases: [Case; 12] = [
            (
                "the bot's pull request",
                "pull_request",
                "bot",
                fresh,
                false,
                None,
            ),
            (
                "the operator's pull request",
                "pull_request",
                "OP",
                fresh,
                false,
                None,
            ),
            (
                "a dependabot pull request",
                "pull_request",
                "dependabot[bot]",
                fresh,
                false,
                Some(Todo),
            ),
            (
                "someone else's pull request",
                "pull_request",
                "visitor",
                fresh,
                false,
                Some(Todo),
            ),
            (
                "the bot's stale pull request",
                "pull_request",
                "bot",
                stale,
                false,
                Some(Todo),
            ),
            (
                "the bot's stale pull request, a run in flight",
                "pull_request",
                "bot",
                stale,
                true,
                None,
            ),
            (
                "the operator's pull request, however old",
                "pull_request",
                "op",
                stale,
                false,
                None,
            ),
            (
                "an issue the bot's pull request closes",
                "issue",
                "bot",
                fresh,
                false,
                None,
            ),
            (
                "an issue the operator's pull request closes",
                "issue",
                "op",
                fresh,
                false,
                None,
            ),
            (
                "an issue a dependabot pull request closes",
                "issue",
                "dependabot[bot]",
                fresh,
                false,
                Some(Todo),
            ),
            (
                "an upstream issue someone else's pull request closes",
                "issue",
                "visitor",
                fresh,
                false,
                Some(Todo),
            ),
            (
                "an issue the bot's stale pull request closes",
                "issue",
                "bot",
                stale,
                false,
                Some(Todo),
            ),
        ];
        for (case, kind, author, updated, running, expected) in cases {
            let at = ItemRef {
                host: DEFAULT_HOST.into(),
                repository: "up/stream".into(),
                number: 7,
            };
            let item: Item = serde_json::from_value(json!({
                "identity": at, "title": case, "state": "open", "status": "In Progress",
                "priority": null, "turn": null, "fields_complete": true,
                "content_kind": kind, "author": (kind == "pull_request").then_some(author),
                "timestamps": {"updatedAt": updated},
            }))
            .unwrap();
            let mut issue = crate::pass::tests::facts("up/stream", 7, fresh);
            issue.pulls = vec![ClosingPull {
                number: 8,
                repository: "up/stream".into(),
                author: Some(author.into()),
                updated: OffsetDateTime::parse(updated, &Rfc3339).ok(),
            }];
            let read = BoardRead {
                options: vec![],
                items: BTreeMap::from([(key(&at), issue)]),
            };
            let busy = BTreeMap::from_iter(running.then(|| (key(&at), run.to_owned())));
            let facts = item_facts(&item, Some(&busy), Some(&read), &ours);
            let got = derive(&facts).map(|c| c.to);
            assert_eq!(got, expected, "{case}");
        }
    }

    /// Each case: the item's kind, state and assignees, whether
    /// `assignHolds` is on and whether it waits on the operator.
    #[test]
    fn an_open_issue_assigned_to_the_operator_waits_with_assign_holds() {
        for (kind, state, assignees, on, expected) in [
            ("issue", "open", vec!["Op"], true, true),
            ("issue", "open", vec!["other", "op"], true, true),
            ("issue", "open", vec!["op"], false, false),
            ("issue", "open", vec!["other"], true, false),
            ("issue", "closed", vec!["op"], true, false),
            ("pull_request", "open", vec!["op"], true, false),
        ] {
            let item: Item = serde_json::from_value(json!({
                "identity": {"host": DEFAULT_HOST, "repository": "o/r", "number": 1},
                "title": "t", "state": state, "status": null, "priority": null, "turn": null,
                "fields_complete": true, "content_kind": kind, "assignees": assignees,
            }))
            .unwrap();
            let operator = on.then_some("op");
            let got = waits_by_assignment(&item, operator);
            assert_eq!(got, expected, "{kind} {state} {assignees:?} {on}");
        }
    }
}
