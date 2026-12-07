//! One pass's walk: its reads, writes, claims and stops.

use super::*;

pub(super) struct Pass<'a, R, G> {
    /// The bot's own pull requests outside the space [`Config::writes_in`]
    /// allows, `(owner/repo lower case, number)`, on which this pass decided
    /// one of [`AUTHORED_STEPS`]: [`Pass::writable`] lets their writes, and
    /// only theirs, through.
    pub(super) authored: BTreeSet<(String, u64)>,
    /// The recorded run's checked reason for the empty fix this step stops,
    /// read before its first write so that [`Pass::stop`] posts it with the
    /// stop: the supervisor alone edits a posted stop, to record its bug.
    pub(super) empty_fix_message: Option<String>,
    pub(super) rest: &'a R,
    pub(super) graphql: &'a G,
    pub(super) config: &'a Config,
    pub(super) now: OffsetDateTime,
    pub(super) previous: BTreeMap<String, Value>,
    /// Only what this pass used is kept, which bounds the state file.
    pub(super) used: BTreeMap<String, Value>,
    /// How many responses the bound on `used` evicted, logged once.
    pub(super) evicted: usize,
    pub(super) remaining: usize,
    /// Where the pass's share stopped the walk ([`Rest::share_left`]), as
    /// [`State::share_cursor`] names it; nothing more is walked after it.
    pub(super) cut: Option<String>,
    /// `publicState`'s start repository and how far its open pull requests
    /// are rotated ([`crate::pass::public_state::Position::pull_rotation`]),
    /// in place of a cursor naming a pull request.
    pub(super) rotation: Option<(String, u64)>,
    pub(super) apply: Option<Apply<'a, R>>,
    pub(super) dispatched: usize,
    pub(super) stalled_heads_reported: usize,
    /// Stops [`Pass::stop_lapse`] released, where no [`Caps`] counts them.
    pub(super) stop_lapses: usize,
    /// Stops it retried, likewise.
    pub(super) stop_retries: usize,
    /// See [`Outcome::merged`].
    pub(super) merged: usize,
    /// Preview merge decisions, including followed non-bot authors.
    pub(super) preview_merges: usize,
    /// Each merge queue read, by repository and base branch: whether all its
    /// entries were read, and the entries and their files, with what this pass
    /// added to it after.
    pub(super) queues: BTreeMap<(String, String), (bool, Vec<Entry>)>,
    /// Each base branch's tip read for [`PollPolicy::base_failures`], by
    /// repository (lower case) and branch: the tip as said, and its checks.
    pub(super) base_checks: BTreeMap<(String, String), (String, Vec<Value>)>,
    pub(super) pressure: Pressure,
    /// The base branches, by repository, a behind pull request was brought
    /// up to date with this pass. Once that one merges the base moves again,
    /// so updating the others in the same pass would spend their reviews
    /// sooner; they wait for a later pass.
    pub(super) updated: BTreeSet<(String, String)>,
    /// The broker's outages, read once a pass and only for a failed run.
    pub(super) outages: Option<Outages>,
    /// The pools' modes, read once a pass where `pace` is set.
    pub(super) paces: Option<pace::Paces>,
    /// The followed repositories this pass takes steps in, where
    /// `repositoriesPerPass` is set; none admits every followed repository.
    pub(super) envelope: Option<admission::Envelope>,
    /// Every followed repository, lower case ([`Pass::shared_head`]).
    pub(super) followed: BTreeSet<String>,
    /// The pass's caps on its steps ([`caps`]); none is uncapped.
    pub(super) caps: Option<&'a caps::Caps>,
    /// Notification intake counts its individual attempted writes, not PR steps.
    pub(super) intaking: bool,
    /// [`State::intake_refused`], as this pass goes on.
    pub(super) intake_refused: Vec<String>,
    pub(super) operator_direction: direction::Direction,
    /// The anchors of the thread at hand whose direction is settled without
    /// a run (answered by hand, refused for good): kept out of its claims.
    pub(super) intake_skip: BTreeSet<String>,
    /// Writes sent, or tried, so far: whether a step wrote anything.
    pub(super) writes: usize,
    /// The review job's runs the pass started, by repository, read once a
    /// pass ([`Pass::review_start`]); none where they were not all read.
    pub(super) review_runs: BTreeMap<String, Option<Vec<Value>>>,
    /// Bounded ordinary intake and per-pass admission caches.
    pub(super) review_intake: reviews::Intake,
    /// See [`Outcome::reviewing`].
    pub(super) reviewing: usize,
    /// Why the review job's runs counted toward `wip` may be too few: a
    /// list cut short or unread. With [`PollPolicy::wip`] it holds every
    /// start and rerun.
    pub(super) review_unread: Option<String>,
    /// The review starts and reruns decided, taken once every followed pull
    /// request is ([`Pass::start_reviews`]), and the one [`Pass::pull`] just
    /// decided, which [`Pass::follow`] places.
    pub(super) deferred: Vec<Deferred>,
    pub(super) deferring: Option<Deferred>,
    /// The red-check turn's admission floor: reads stop above it until the
    /// decision's first write, which then finishes under the pass's bounds.
    pub(super) turn_floor: Option<usize>,
    /// The review starts and reruns a preview plans, as an applying pass
    /// counts them in `dispatched`.
    pub(super) planned: usize,
    /// The node ids, with their repository, of the markers this pass
    /// superseded, to fold at its end ([`PollPolicy::fold_rounds`]).
    pub(super) folds: Vec<(String, String)>,
    pub(super) report_pulls: BTreeMap<(String, u64), report::Pull>,
    /// `quietWaits`: the last pass's, still fresh, and this pass's whole
    /// reads that left a pull request waiting on the operator ([`quiet`]), and
    /// how many this pass decided from them.
    pub(super) quiet: BTreeMap<String, quiet::Quiet>,
    pub(super) quiet_replayed: usize,
    /// The followed repositories, lower case, whose review workflow's runs
    /// answered 404 this pass ([`Pass::review_rerun`]), said once each.
    pub(super) no_review_workflow: BTreeSet<String>,
}

/// A review start or rerun, deferred so that they go in Priority order.
#[derive(Clone)]
pub(super) struct Deferred {
    /// Its board Priority rank ([`PollPolicy::review_ranks`]).
    pub(super) rank: usize,
    pub(super) repo: String,
    pub(super) number: u64,
    pub(super) pull: Value,
    pub(super) marker: Marker,
    pub(super) comments: Vec<Value>,
    pub(super) action: &'static str,
    /// A rerun's run, and the pool its title names.
    pub(super) run: Option<(u64, Option<String>)>,
    /// Its line without what came of it, and that line's and its step's
    /// places in the outcome.
    pub(super) line: String,
    pub(super) at: (usize, Option<usize>),
}

/// A merge queue entry: its number and the files it changes, if all were read.
pub(super) type Entry = (u64, Option<BTreeSet<String>>);
/// A failing job's URL and annotations.
pub(super) type Log = (Option<String>, String);

/// The paths a pull request changes, as the API gives them, or none where
/// they were not all read: past the first page, an overlap could go unseen.
pub(super) fn changed(pull: &Value) -> Option<BTreeSet<String>> {
    (pull.pointer("/files/pageInfo/hasNextPage") == Some(&Value::Bool(false))).then(|| {
        nodes(pull, "/files/nodes")
            .iter()
            .filter_map(|f| f["path"].as_str())
            .map(str::to_owned)
            .collect()
    })
}

/// A failing step that comes before the job's own: the runner's setup, or
/// the checkout, which fails with `Remote branch gh-readonly-queue/... not
/// found` once the queue rebuilt and deleted the group's branch.
pub(crate) fn before_own_steps(step: &str) -> bool {
    step == "Set up job" || step.to_ascii_lowercase().contains("checkout")
}

/// The Actions job a check's log URL names in `repo`
/// (`https://github.com/OWNER/REPO/actions/runs/RUN/job/JOB`); none for a
/// status or another repository's job, which the pass does not read.
pub(super) fn job_id(repo: &str, url: &str) -> Option<u64> {
    let rest = url.strip_prefix("https://github.com/")?;
    let (at, rest) = rest.split_at_checked(repo.len())?;
    let job = rest
        .strip_prefix("/actions/runs/")?
        .split_once("/job/")?
        .1
        .split(['?', '#'])
        .next()?;
    (at.eq_ignore_ascii_case(repo) && job.bytes().all(|b| b.is_ascii_digit()))
        .then(|| job.parse().ok())
        .flatten()
}

/// The check run of an Actions job: the one its `check_run_url` names, in
/// this repository's API. A job's own id is not its check run's.
pub(crate) fn check_run_id(repo: &str, job: &Value) -> Option<u64> {
    let runs = format!("{API_ROOT}repos/{repo}/check-runs/");
    job["check_run_url"]
        .as_str()
        .and_then(|u| {
            let (at, id) = u.split_at_checked(runs.len())?;
            at.eq_ignore_ascii_case(&runs).then_some(id)
        })
        .filter(|id| id.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|id| id.parse().ok())
}

/// The name of a job's first failed step.
pub(super) fn failed_step(job: &Value) -> Option<String> {
    nodes(job, "/steps")
        .iter()
        .find(|s| FAILED_RUNS.contains(&text(s, "/conclusion")))
        .map(|s| plain(text(s, "/name")))
}

/// What failed an entry's merge-group run.
pub(super) enum Group {
    /// Nothing of its own: the cascade or the infrastructure, as described.
    Infra(String),
    /// Jobs that failed at steps of their own in `run`, sorted by what failed
    /// and never empty.
    Job { run: u64, jobs: Vec<FailedJob> },
}

/// A job of a merge-group run that failed at a step of its own: `job J failed
/// at step S`, the job's check run where its `check_run_url` names one in the
/// repository, and its URL.
pub(super) struct FailedJob {
    pub(super) what: String,
    pub(super) check_run: Option<u64>,
    pub(super) url: Option<String>,
}

/// Branch admission fails closed for ordinary rounds. The diagnostic also
/// needs to know whether the refusal proves ineligibility or leaves it unknown.
pub(super) enum RoundScope {
    Allowed,
    Excluded(String),
    Unread(String),
}

impl RoundScope {
    pub(super) fn refusal(self) -> Option<String> {
        match self {
            Self::Allowed => None,
            Self::Excluded(why) | Self::Unread(why) => Some(why),
        }
    }
}

impl<'a, R: Rest, G: Transport> Pass<'a, R, G> {
    pub(super) fn observe_overlap(
        &mut self,
        repo: &str,
        number: u64,
        seen: overlap_recovery::Observation,
    ) {
        if self.config.policy.overlap_recovery_hours.is_some() && self.config.ours(repo) {
            self.pressure
                .recovery
                .entry(repo.to_ascii_lowercase())
                .or_default()
                .insert(number, seen);
        }
    }

    /// Every start of a run that can repair a pull request records it here,
    /// whichever turn starts it; `branch` where the start read it.
    pub(super) fn repair_started(&mut self, repo: &str, number: u64, branch: Option<Branch>) {
        self.pressure.started(&Starts {
            items: BTreeSet::from([(repo.to_owned(), number)]),
            branches: branch
                .filter(|(at, name)| !at.is_empty() && !name.is_empty())
                .into_iter()
                .collect(),
        });
    }

    /// The diagnostic's deferred scope reads, on the leftover budget only.
    /// A confirmed denial excludes one member; unknown scope defers the census.
    pub(super) fn check_overlap_scope(
        &mut self,
        undecided: &BTreeSet<String>,
        lines: &mut Vec<String>,
    ) {
        let mut deferred = 0;
        for (repo, (owner, name, number), pull) in std::mem::take(&mut self.pressure.scope_checks) {
            if overlap_recovery::eligible_open(
                &self.pressure,
                undecided,
                &repo.to_ascii_lowercase(),
            )
            .is_none()
            {
                continue;
            }
            let left = self.cut.is_none()
                && self.remaining >= PULL_SHARE_MARGIN
                && self
                    .rest
                    .share_left()
                    .is_none_or(|left| left >= PULL_SHARE_MARGIN);
            let observation = if left {
                match self.round_scope(&repo, (&owner, &name, number), &pull) {
                    RoundScope::Allowed => continue,
                    RoundScope::Excluded(_) => overlap_recovery::Observation::excluded(&pull),
                    RoundScope::Unread(_) => overlap_recovery::Observation::Unread,
                }
            } else {
                deferred += 1;
                overlap_recovery::Observation::Unread
            };
            self.observe_overlap(&repo, number, observation);
        }
        if deferred > 0 {
            lines.push(format!(
                "overlap recovery: {deferred} scope check(s) deferred for lack of budget; their repositories' ages reset"
            ));
        }
    }

    /// A pass that has read and written nothing, with no cache, applies
    /// nothing and follows no repository.
    pub(super) fn new(
        rest: &'a R,
        graphql: &'a G,
        config: &'a Config,
        now: OffsetDateTime,
    ) -> Self {
        Pass {
            authored: BTreeSet::new(),
            empty_fix_message: None,
            rest,
            graphql,
            config,
            now,
            previous: BTreeMap::new(),
            used: BTreeMap::new(),
            evicted: 0,
            remaining: POLL_REQUEST_LIMIT,
            cut: None,
            rotation: None,
            apply: None,
            dispatched: 0,
            stalled_heads_reported: 0,
            stop_lapses: 0,
            stop_retries: 0,
            merged: 0,
            preview_merges: 0,
            queues: BTreeMap::new(),
            base_checks: BTreeMap::new(),
            pressure: Pressure::default(),
            updated: BTreeSet::new(),
            outages: None,
            paces: None,
            envelope: None,
            followed: BTreeSet::new(),
            caps: None,
            intaking: false,
            intake_refused: Vec::new(),
            operator_direction: direction::Direction::default(),
            intake_skip: BTreeSet::new(),
            writes: 0,
            review_runs: BTreeMap::new(),
            review_intake: reviews::Intake::default(),
            reviewing: 0,
            review_unread: None,
            deferred: Vec::new(),
            deferring: None,
            turn_floor: None,
            planned: 0,
            folds: Vec::new(),
            report_pulls: BTreeMap::new(),
            quiet: BTreeMap::new(),
            quiet_replayed: 0,
            no_review_workflow: BTreeSet::new(),
        }
    }

    /// A marker comment's body, signed with the configured attribution.
    pub(super) fn marker_body(&self, state: &Value, text: &str) -> String {
        marker_body(state, text, &self.config.policy.footer)
    }

    /// Whether the pass's share leaves room to walk `repo`'s pull request
    /// `number`, or the repository itself; if not, the walk stops there.
    pub(super) fn share_allows(&mut self, repo: &str, number: Option<u64>) -> bool {
        if self.cut.is_none()
            && self.remaining >= PULL_SHARE_MARGIN
            && self
                .rest
                .share_left()
                .is_none_or(|left| left >= PULL_SHARE_MARGIN)
        {
            return true;
        }
        self.stop_at(repo, number);
        false
    }

    /// Stops the walk at `repo`'s pull request `number`, or the repository.
    pub(super) fn stop_at(&mut self, repo: &str, number: Option<u64>) {
        let repo = repo.to_ascii_lowercase();
        let at = number.map_or(repo.clone(), |n| format!("{repo}#{n}"));
        self.cut.get_or_insert(at);
    }

    /// Counts `repo`'s review runs toward `wip` ([`Self::review_runs`]),
    /// past the stage's share: a repository the walk does not reach still
    /// holds its slots.
    pub(super) fn count_reviews(&mut self, repo: &str, outcome: &mut Outcome) {
        if self.config.policy.review_pools.is_empty()
            || review_workflow(self.config, repo).is_none()
        {
            return;
        }
        self.rest.under_way(true);
        let read = self.review_runs(repo);
        self.rest.under_way(false);
        if let Err(error) = read {
            outcome.error(&format!("{repo} review job's runs"), &error);
            self.review_unread
                .get_or_insert(format!("the review job's runs in {repo} could not be read"));
        }
    }

    /// With [`PollPolicy::wip`], counts the review job's runs in each of
    /// `repos` before any start: one admitted ([`Self::admits`]) while a
    /// later repository's runs were still uncounted could fill slots they
    /// hold. Each is read once a pass, so the walk's own count adds nothing.
    /// So too [`PollPolicy::review_census`]'s.
    pub(super) fn review_census<'r>(
        &mut self,
        repos: impl IntoIterator<Item = &'r String>,
        outcome: &mut Outcome,
    ) {
        let config = self.config;
        if config.policy.wip.is_some() {
            for repo in repos {
                self.count_reviews(repo, outcome);
            }
            for repo in &config.policy.review_census {
                self.count_reviews(repo, outcome);
            }
        }
    }

    pub(super) fn spend(&mut self) -> Result<()> {
        if self.remaining == 0 {
            return Err(crate::pass::ShareSpent("poll request budget exhausted".into()).into());
        }
        if self.turn_floor.is_some_and(|floor| self.remaining <= floor) {
            return Err(
                crate::pass::ShareSpent("priority turn reached its request floor".into()).into(),
            );
        }
        self.remaining -= 1;
        Ok(())
    }

    /// One write's request. A write that starts must finish its operation,
    /// so it lifts the priority turn's floor ([`Pass::turn_floor`]).
    pub(super) fn spend_write(&mut self) -> Result<()> {
        self.turn_floor = None;
        self.spend()?;
        self.writes += 1;
        Ok(())
    }

    /// One write by `client`, which must succeed unless its status is `allowed`.
    pub(super) fn send(
        &mut self,
        client: &R,
        method: &str,
        path: &str,
        body: Value,
        allowed: u16,
    ) -> Result<(u16, Value)> {
        client.check_request_admission()?;
        self.writable(path)?;
        if self.intaking
            && let Some(caps) = self.caps
        {
            if let Some(held) = caps.check(Kind::Write) {
                bail!("{held}");
            }
            caps.count(Kind::Write);
        }
        self.spend_write()?;
        self.previous.clear();
        self.used.clear();
        let (status, response) = client.send(method, &format!("{API_ROOT}{path}"), &body)?;
        if !((200..300).contains(&status) || status == allowed) {
            let message = format!(
                "{method} {path}: GitHub HTTP status {status}: {}",
                response["message"]
                    .as_str()
                    .unwrap_or("message unavailable")
            );
            return Err(Refused { status, message }.into());
        }
        Ok((status, response))
    }

    /// The backstop to the steps' own [`Config::writes_in`]: no REST write
    /// reaches a repository outside our own space with `pr.ownSpaceOnly`,
    /// whichever path asks for it, but on the bot's own pull request a step
    /// was let take there ([`Self::authored`]): its issue's comments and
    /// labels, the pull request itself, and a comment edit, as a marker's.
    /// GraphQL mutations name nodes, not repositories, and are only the merge
    /// and update steps, which the step's skip already holds.
    pub(super) fn writable(&self, path: &str) -> Result<()> {
        if let Some(rest) = path.strip_prefix("repos/") {
            let mut parts = rest.splitn(3, '/');
            let repo = parts.by_ref().take(2).collect::<Vec<_>>().join("/");
            let tail = parts.next().unwrap_or_default();
            ensure!(
                self.config.writes_in(&repo) || self.authored_path(&repo, tail),
                "{path}: {repo} {NOT_OURS}"
            );
        }
        Ok(())
    }

    /// Whether `tail`, a REST path in `repo` after `repos/OWNER/REPO/`, is
    /// a write on one of [`Self::authored`]: its issue's comments or labels
    /// or the pull request itself, or the edit of a comment, as of a marker,
    /// in a repository with one. Not its lock, assignees or issue state.
    pub(super) fn authored_path(&self, repo: &str, tail: &str) -> bool {
        let repo = repo.to_ascii_lowercase();
        let on = |number: &str| {
            number
                .parse()
                .is_ok_and(|n| self.authored.contains(&(repo.clone(), n)))
        };
        match tail.split('/').collect::<Vec<_>>().as_slice() {
            ["issues", "comments", _] => self.authored.iter().any(|(r, _)| *r == repo),
            ["issues", number, "comments"]
            | ["issues", number, "labels", ..]
            | ["pulls", number] => on(number),
            _ => false,
        }
    }

    pub(super) fn mutate(&mut self, mutation: &str, variables: Value) -> Result<()> {
        self.spend_write()?;
        self.graphql.graphql(mutation, variables)?;
        Ok(())
    }

    /// A new marker comment carrying `marker`, which takes its id.
    ///
    /// Markers are added, never rewritten by another write: the newest by id
    /// is the state, every claim names the one it was decided from, and a new
    /// stop is a new comment, so each stop is a fresh generation for its reset
    /// to be claimed from. A round's marker is written over its claim instead
    /// ([`Self::mark_claim`]). The PATCHes are [`Self::record_run`], and the undoing
    /// of a refused round ([`comments`]), of a round's own comment by the pass
    /// that wrote it.
    pub(super) fn post_marker(
        &mut self,
        repo: &str,
        number: u64,
        marker: &mut Marker,
        text: &str,
        queue_from: Option<&Marker>,
    ) -> Result<()> {
        let rest = self.rest;
        let mut state = marker.state();
        if let Some(from) = queue_from {
            state["queue_only"] = true.into();
            if from.stopped {
                state["queue_reset_from"] = from.id.into();
            }
        }
        let (_, comment) = self.send(
            rest,
            "POST",
            &format!("repos/{repo}/issues/{number}/comments"),
            json!({"body": self.marker_body(&state, text)}),
            0,
        )?;
        marker.id = Some(
            comment["id"]
                .as_u64()
                .context("the new comment has no id")?,
        );
        Ok(())
    }

    /// A round's marker, written over the claim `claim` this pass won, so
    /// that the round is one comment on the pull request, not a claim and a
    /// marker (agent-board#223). Its id is the claim's, newer than every
    /// marker when the claim won ([`Self::claim`]). The claim's line is not
    /// kept: once the comment is a marker, it is the newest round, so every later
    /// claim is from it, and a pass that read the claim before this write
    /// lost to it then. A pass that dies before this write leaves the claim
    /// alone, which is read as a claim never recorded, as before.
    ///
    /// A stop another pass posts between the claim's read-back and this
    /// write is newer and stays the state, where a marker posted after it
    /// used to roll it back. Queue-only writes are read independently and
    /// cannot hide this round, even when posted before this PATCH.
    ///
    /// `superseded` is the marker the claim was decided from, among the
    /// comments read, which [`PollPolicy::fold_rounds`] folds.
    pub(super) fn mark_claim(
        &mut self,
        repo: &str,
        claim: u64,
        marker: &mut Marker,
        text: &str,
        superseded: (&Marker, &[Value]),
    ) -> Result<()> {
        marker.id = Some(claim);
        self.record_run(repo, marker, text)?;
        self.supersede(repo, superseded);
        Ok(())
    }

    /// With [`PollPolicy::fold_rounds`], `marker`, which a newer marker of
    /// this pass's now follows, is queued to fold at the end of the pass:
    /// not before, so that it never spends a request a round's dispatch
    /// needs. A stop is left visible, as it asks a person to act, and so is a
    /// comment that is not the bot's.
    pub(super) fn supersede(&mut self, repo: &str, (marker, read): (&Marker, &[Value])) {
        if !self.config.policy.fold_rounds || marker.stopped {
            return;
        }
        let Some(id) = marker.id else {
            return;
        };
        let node = read
            .iter()
            .find(|c| c["id"].as_u64() == Some(id) && text(c, "/user/login") == self.config.bot)
            .and_then(|c| c["node_id"].as_str());
        if let Some(node) = node {
            self.folds.push((repo.to_owned(), node.to_owned()));
        }
    }

    /// The markers [`Self::supersede`] queued, minimized as outdated, at most
    /// [`FOLD_LIMIT`] and as one write step under the pass's caps. Each is a
    /// receipt already superseded, so one that is not folded is only noise:
    /// a failure is a warning, not an error of the pass.
    pub(super) fn fold(&mut self, lines: &mut Vec<String>) {
        let folds = std::mem::take(&mut self.folds);
        if folds.is_empty() {
            return;
        }
        if let Some(held) = self.caps.and_then(|caps| caps.check(Kind::Write)) {
            lines.push(format!("fold: {} superseded markers {held}", folds.len()));
            return;
        }
        let before = self.writes;
        let mut folded = 0;
        for (repo, node) in folds.iter().take(FOLD_LIMIT) {
            match self.mutate(MINIMIZE, json!({"id": node})) {
                Ok(()) => folded += 1,
                Err(error) => lines.push(format!(
                    "warning: {repo}: marker {node} not folded: {error:#}"
                )),
            }
        }
        if let Some(caps) = self.caps
            && self.writes > before
        {
            caps.count(Kind::Write);
        }
        let left = folds.len().saturating_sub(FOLD_LIMIT);
        let left = if left > 0 {
            format!(", {left} left visible past {FOLD_LIMIT}")
        } else {
            String::new()
        };
        lines.push(format!("fold: {folded} superseded markers minimized{left}"));
    }

    /// The run id, into the round's marker that this pass wrote. Late, it
    /// changes only that comment: a newer round or stop has a newer one.
    pub(super) fn record_run(&mut self, repo: &str, marker: &Marker, text: &str) -> Result<()> {
        let id = marker.id.context("the round has no marker")?;
        let rest = self.rest;
        self.send(
            rest,
            "PATCH",
            &format!("repos/{repo}/issues/comments/{id}"),
            json!({"body": self.marker_body(&marker.state(), text)}),
            0,
        )?;
        Ok(())
    }

    /// The label or review request, then a stopped marker. A pass that dies
    /// between them leaves a hold without a stop; releasing that hold does
    /// not reset the rounds. A stop without its hold would instead read as a
    /// reset nobody asked for.
    pub(super) fn needs_human(
        &mut self,
        repo: &str,
        pull: &Value,
        marker: &Marker,
        reason: &str,
        excerpt: Option<&str>,
    ) -> Result<()> {
        self.stop(repo, pull, marker, (reason, None), excerpt)
    }

    pub(super) fn stop(
        &mut self,
        repo: &str,
        pull: &Value,
        marker: &Marker,
        (reason, cause): (&str, Option<crate::stop::Cause>),
        excerpt: Option<&str>,
    ) -> Result<()> {
        // Only on the bot's own pull request outside our own space, where a
        // round it may take there could not start ([`AUTHORED_STEPS`]): its
        // label or review request needs a maintainer's permissions, and a
        // stop without one would read as reset. Nothing is written; the
        // operator takes it, as any stop there ([`Self::human_wait`]).
        if self.config.held_in(repo).is_some() {
            return Ok(());
        }
        let number = pull["number"]
            .as_u64()
            .context("pull request has no number")?;
        let head = text(pull, "/headRefOid");
        let rest = self.rest;
        let cause = cause.filter(|_| self.config.policy.supervisor_holds);
        let supervisor = cause.is_some();
        let label = if supervisor {
            crate::stop::SUPERVISOR_LABEL
        } else {
            LABEL
        };
        // GitHub rejects review requests on drafts. Keep their existing label
        // hold rather than marking unfinished work ready or losing the stop.
        let request_review =
            !supervisor && self.config.policy.assign_holds && pull["isDraft"] != true;
        if request_review {
            self.send(
                rest,
                "POST",
                &format!("repos/{repo}/pulls/{number}/requested_reviewers"),
                json!({"reviewers": [self.config.operator]}),
                0,
            )?;
        } else {
            // 422: the label exists already.
            self.send(
            rest,
            "POST",
            &format!("repos/{repo}/labels"),
            json!({"name": label, "color": "d93f0b", "description": if supervisor { "Infrastructure stop owned by the supervisor" } else { "The poll stopped here; a person decides what is next" }}),
            422,
        )?;
            self.send(
                rest,
                "POST",
                &format!("repos/{repo}/issues/{number}/labels"),
                json!({"labels": [label]}),
                0,
            )?;
        }
        // A reset starts afresh. Keep the stopped head as evidence for the
        // supervisor's conflict-only hold removal, not as a running round.
        // Of the queue keep only the removal, which a reset does not redo.
        let mut stop = Marker {
            rounds: marker.rounds,
            checks_rerun: marker.checks_rerun.clone(),
            checks_runs: marker.checks_runs.clone(),
            checks_at: marker.checks_at.clone(),
            checks_keys: marker.checks_keys.clone(),
            checks_from: marker.checks_from.clone(),
            sha: Some(head.to_owned()),
            stopped: true,
            missing_data_run: marker.missing_data_run,
            continued_before: marker.continued_here(),
            queue: marker.queue.as_ref().map(|q| QueueState {
                seen: q.seen.clone(),
                ..QueueState::default()
            }),
            ..Marker::default()
        };
        // Set only for the stop on the head a run left ([`Pass::empty_fix_reason`]).
        // A supervisor's excerpt fits on its single reason line after
        // `reason`, within the same bound as the executor's reader; a plain
        // stop's has its own bound.
        let run_reason = self.empty_fix_message.take().and_then(|message| {
            let bytes = match cause {
                Some(_) => crate::stop::SUPERVISOR_REASON_BYTES.saturating_sub(
                    "[empty-fix] ".len() + reason.len() + crate::stop::RUN_REPORTED.len(),
                ),
                None => STOP_RUN_REASON_BYTES,
            };
            fix_reason_excerpt(&message, bytes)
        });
        // A supervisor's stop is released by the supervisor, as before.
        if self.config.policy.run_reports && cause.is_none() && run_reason.is_some() {
            stop.reported_run = marker.run;
        }
        let release = match (request_review, stop.reported_run.is_some()) {
            (true, false) => format!(
                "{}{REQUESTED_STOP}; submit a review or remove the request to have the poll start again on it, with fresh fix rounds.",
                self.config.operator
            ),
            (false, false) => format!(
                "It is labelled `{LABEL}`; remove the label to have the poll start again on it, with fresh fix rounds."
            ),
            (true, true) => format!(
                "{}{REQUESTED_STOP}; submit a review on this head or push a new one to have the poll start again on it, with fresh fix rounds. Removing the request alone leaves this head waiting.",
                self.config.operator
            ),
            (false, true) => format!(
                "It is labelled `{LABEL}`. {}Submit a review on this head or push a new one, then remove the label, to have the poll start again on it, with fresh fix rounds. Removing the label alone leaves this head waiting.",
                if self.config.policy.operator_answers {
                    "Answer here, or: "
                } else {
                    ""
                }
            ),
        };
        let mut text = match (cause, run_reason) {
            (Some(cause), Some(run_reason)) => supervisor_text(
                cause,
                &format!("{reason}{}{run_reason}", crate::stop::RUN_REPORTED),
            ),
            (Some(cause), None) => supervisor_text(cause, reason),
            // Below the release instructions, so that the run's text cannot
            // stand in for or run into them.
            (None, Some(run_reason)) => format!(
                "{STOPPED}{reason}. {release}\n\nThe run reported (unverified): {run_reason}"
            ),
            (None, None) => format!("{STOPPED}{reason}. {release}"),
        };
        // CI output, fenced so that nothing in it renders, mentions or links;
        // without its backticks, it cannot close the fence either, and
        // without `<!--`, it cannot carry a marker or claim of the bot's.
        if let Some(excerpt) = excerpt.filter(|_| !supervisor) {
            text.push_str(&format!(
                "\n\nThe failure as this head left it:\n\n```text\n{}\n```",
                excerpt.replace('`', "'").replace("<!--", "<!- -")
            ));
        }
        self.post_marker(repo, number, &mut stop, &text, None)
    }

    /// With `stopLapses`, a stop of the pass's own that requested the
    /// operator's review for a head the PR has since moved off no longer
    /// holds it (agent-board#1329): the request is removed, from `pull` too,
    /// and the PR is decided as a released stop is, with fresh rounds. The
    /// line it puts in `observations` says so. Only where that stop is the
    /// bot's newest marker and the request is what it wrote: the newest
    /// review request event for the operator is the bot's request, made by
    /// the time the stop was posted, so one a person renewed stays theirs,
    /// as does one a later stop whose marker was not written made; and the
    /// operator has neither reviewed nor commented since, so a request they
    /// kept after looking stays theirs too. At most `stopLapses` a pass, each
    /// a write step under `--max-writes` in a preview as in apply, bound the
    /// requests a wrong release removes; one either holds back is marked
    /// held, so that a narrowed walk visits the PR again.
    ///
    /// With `stopRetries`, such a stop on the current head is released the
    /// same way, at most `stopRetries` a pass, where its reason is mechanical
    /// ([`mechanical_stop`]), the round it ended was the poll's own
    /// ([`Pass::own_round_stopped`]), it is at least [`STOP_RETRY_HOURS`] old,
    /// doubled for each fix round it counts, and those rounds are short of
    /// `fixRounds` (agent-board#1356). Its fix rounds are not reset: a marker that
    /// carries them on, for the next fix round to count itself against,
    /// replaces `marker` and is written before the request is removed, two
    /// write steps held together and each charged as written, so that a pass
    /// that dies between them leaves the PR held rather than released with
    /// fresh rounds. A later pass that finds that marker newest, the request
    /// still standing, judges the stop before it as above and removes the
    /// request without writing the marker again. A PR that
    /// keeps stopping so waits longer each time and stops for good at its
    /// budget. Rebase rounds, the cap pool's raise and a recovery reservation
    /// start afresh, as after any release, since the stop's marker
    /// ([`Pass::stop`]) no longer carries them; only fix rounds bound retries.
    pub(super) fn stop_lapse(
        &mut self,
        repo: &str,
        number: u64,
        pull: &mut Value,
        (marker, comments): (&mut Marker, &[Value]),
        observations: &mut PullObservations,
    ) -> Result<()> {
        let head = text(pull, "/headRefOid").to_owned();
        // A retry whose marker was written but whose removal was not.
        let resumed = !marker.stopped
            && marker.sha.is_none()
            && (marker.id)
                .and_then(|id| comments.iter().find(|c| c["id"].as_u64() == Some(id)))
                .and_then(|c| text(c, "/body").split_once('\n'))
                .is_some_and(|(_, text)| text.starts_with(RETRIED));
        let stopped = if resumed {
            self.marker_before(comments, marker.id)
        } else {
            marker.clone()
        };
        let Some(sha) = stopped.sha.clone().filter(|_| stopped.stopped) else {
            return Ok(());
        };
        let retry = sha == head;
        // Its marker carries the stop's rounds on, as written, or is not one.
        if resumed && (!retry || marker.rounds != stopped.rounds) {
            return Ok(());
        }
        let (option, limit, done) = if retry {
            (
                "stopRetries",
                self.config.policy.stop_retries.min(STOP_RETRY_LIMIT),
                (self.caps).map_or(self.stop_retries, |caps| caps.stop_retries.get()),
            )
        } else {
            (
                "stopLapses",
                self.config.policy.stop_lapses.min(STOP_LAPSE_LIMIT),
                (self.caps).map_or(self.stop_lapses, |caps| caps.stop_lapses.get()),
            )
        };
        let what = if retry { "stop retry" } else { "stop lapse" };
        if limit == 0
            || head.is_empty()
            || text(pull, "/author/login") != self.config.bot
            || pull["isDraft"] == true
            || !stall_labels_clear(pull)
            || !self.config.writes_in(repo)
            || self.config.held_in(repo).is_some()
            || review_hold(self.config, pull) != Some(ReviewHold::Pending)
        {
            return Ok(());
        }
        let operator = self.config.operator.as_str();
        let Some(stop) =
            (stopped.id).and_then(|id| comments.iter().find(|c| c["id"].as_u64() == Some(id)))
        else {
            return Ok(());
        };
        let Some(at) = stale::stopped_at(&stopped, comments) else {
            return Ok(());
        };
        let body = text(stop, "/body");
        if !body.contains(&format!("{operator}{REQUESTED_STOP}")) {
            return Ok(());
        }
        let hours = STOP_RETRY_HOURS << stopped.rounds.min(STOP_RETRY_DOUBLINGS);
        if retry
            && !(mechanical_stop(body)
                && self.own_round_stopped(&stopped, comments, &sha)
                && stopped.missing_data_run.is_none()
                && stopped.rounds < self.config.policy.fix_rounds()
                && self.now - at >= time::Duration::hours(hours))
        {
            return Ok(());
        }
        let since = |login: &str, when: Option<&str>| {
            login.eq_ignore_ascii_case(operator) && timestamp(when).is_none_or(|t| t >= at)
        };
        let reviews = nodes(pull, "/reviews/nodes");
        // `reviews` are the newest: read back to the stop, or whole.
        let reviews_read = pull.pointer("/reviews/pageInfo/hasPreviousPage")
            == Some(&Value::Bool(false))
            || reviews
                .iter()
                .any(|r| timestamp(r["submittedAt"].as_str()).is_some_and(|t| t < at));
        if !reviews_read
            || comments
                .iter()
                .any(|c| since(text(c, "/user/login"), c["created_at"].as_str()))
            || reviews
                .iter()
                .any(|r| since(&author_login(&r["author"]), r["submittedAt"].as_str()))
        {
            return Ok(());
        }
        // A retry's marker and removal are taken together or not at all.
        let writes = 1 + usize::from(retry && !resumed);
        // Before the read, which a pass at its limit need not spend.
        let held = if done >= limit {
            Some(format!("held by {option}"))
        } else if !self.requested_by_bot(repo, number, at)? {
            return Ok(());
        } else {
            self.caps
                .and_then(|caps| caps.check_many(Kind::Write, writes))
        };
        if let Some(held) = held {
            observations.stop_lapse_held = true;
            observations.stop_lapse = Some(format!("{repo}#{number} {what}: {held}"));
            return Ok(());
        }
        if retry && !resumed {
            // The stopped round's own state goes with it, so that nothing
            // decides the next round from the run that stopped.
            *marker = Marker {
                id: None,
                sha: None,
                run: None,
                empty_before: None,
                at: Some(self.now.replace_nanosecond(0)?.format(&Rfc3339)?),
                stopped: false,
                continuing: false,
                raising: false,
                pending: Vec::new(),
                answering: false,
                rebasing: false,
                review_head: None,
                review_at: None,
                ..marker.clone()
            };
            if self.apply.is_some() {
                let text = format!(
                    "{RETRIED}{}` was mechanical and is {hours}h old. Its fix rounds go on from {} of {}.",
                    short(&head),
                    marker.rounds,
                    self.config.policy.fix_rounds()
                );
                self.post_marker(repo, number, marker, &text, None)?;
            }
            // Charged as written, so that a removal that fails leaves it
            // counted against `--max-writes`.
            if let Some(caps) = self.caps {
                caps.count(Kind::Write);
            }
        }
        let verb = if self.apply.is_some() {
            let rest = self.rest;
            self.send(
                rest,
                "DELETE",
                &format!("repos/{repo}/pulls/{number}/requested_reviewers"),
                json!({"reviewers": [operator]}),
                0,
            )?;
            "removed"
        } else {
            "would remove"
        };
        match (self.caps, retry) {
            (Some(caps), true) => caps.stop_retries.set(done + 1),
            (Some(caps), false) => caps.stop_lapses.set(done + 1),
            (None, true) => self.stop_retries += 1,
            (None, false) => self.stop_lapses += 1,
        }
        if let Some(caps) = self.caps {
            caps.count(Kind::Write);
        }
        if let Some(requests) = pull
            .pointer_mut("/reviewRequests/nodes")
            .and_then(Value::as_array_mut)
        {
            requests
                .retain(|r| !text(r, "/requestedReviewer/login").eq_ignore_ascii_case(operator));
        }
        observations.stop_lapse = Some(if retry {
            format!(
                "{repo}#{number} stop retry: mechanical stop for head {} after {hours}h {verb} {operator}'s review request, fix rounds at {} of {}",
                short(&sha),
                marker.rounds,
                self.config.policy.fix_rounds()
            )
        } else {
            format!(
                "{repo}#{number} stop lapse: pass stop for older head {} {verb} {operator}'s review request",
                short(&sha)
            )
        });
        Ok(())
    }

    /// Whether the round `stop` ended was the poll's own fix round on `sha`,
    /// as the bot's newest marker before it says, which a stop drops: not an
    /// operator's answer or comments, a stale stop's round, a continuation,
    /// a rebase or the diagnostic round, which are a person's to take up
    /// again, nor a marker lost or for another head, which `stopRetries`
    /// cannot judge.
    fn own_round_stopped(&self, stop: &Marker, comments: &[Value], sha: &str) -> bool {
        let round = self.marker_before(comments, stop.id);
        round.sha.as_deref() == Some(sha)
            && !round.stopped
            && !round.diagnosed
            && !round.answering
            && round.comments.is_empty()
            && !round.continuing
            && !round.rebasing
    }

    /// The bot's newest marker among `comments` older than the one `id` names.
    fn marker_before(&self, comments: &[Value], id: Option<u64>) -> Marker {
        let earlier: Vec<Value> = comments
            .iter()
            .filter(|c| c["id"].as_u64() < id)
            .cloned()
            .collect();
        find_marker(&earlier, &self.config.bot)
    }

    /// Whether the newest of the review request events [`STOP_REQUEST_QUERY`]
    /// reads for the operator is the bot's request, made no later than `at`,
    /// when its stop was posted: none among them, one by anyone else, and
    /// one made after it, such as a stop's whose marker was not written, is
    /// not.
    fn requested_by_bot(&mut self, repo: &str, number: u64, at: OffsetDateTime) -> Result<bool> {
        let (owner, name) = repo.split_once('/').context("repository")?;
        self.spend()?;
        let data = self.graphql.graphql(
            STOP_REQUEST_QUERY,
            json!({"owner": owner, "name": name, "number": number, "events": STOP_REQUEST_EVENTS}),
        )?;
        let events = data
            .pointer("/repository/pullRequest/timelineItems/nodes")
            .and_then(Value::as_array)
            .with_context(|| format!("{repo}#{number}: review request events have no nodes"))?;
        let operator = self.config.operator.as_str();
        Ok(events
            .iter()
            .rfind(|e| text(e, "/requestedReviewer/login").eq_ignore_ascii_case(operator))
            .is_some_and(|e| {
                e["__typename"] == "ReviewRequestedEvent"
                    && text(e, "/actor/login") == self.config.bot
                    && timestamp(e["createdAt"].as_str()).is_some_and(|t| t <= at)
            }))
    }

    pub(super) fn human_wait(&self, repo: &str, pull: &Value) -> String {
        if let Some(why) = self.config.held_in(repo) {
            format!("{LEFT_TO_OPERATOR}{repo} {why} (needs-human)")
        } else if self.config.policy.assign_holds && pull["isDraft"] != true {
            format!("requested {}'s review", self.config.operator)
        } else {
            format!("labelled {LABEL}")
        }
    }

    /// A claim on starting fix round `round` from a marker comment: this
    /// pass's claim where it won; else the earlier claim on that marker, or
    /// the newer marker, where another pass came first.
    ///
    /// GitHub cannot compare-and-swap a comment, so two passes that read the
    /// same marker would both start the next round and the marker would count
    /// one. Instead each posts a claim naming the marker comment it read,
    /// then reads the comments again, and only the earliest claim on that comment
    /// goes on. A pass that read the marker before another's claim posts after
    /// it and finds it; one that read it after reads the winner's newer marker,
    /// or the claim if the winner has not written it yet. A winning claim is
    /// kept, as the round's marker ([`Self::mark_claim`]): one taken away could
    /// let a slower contender win. Lost claims are kept too: the read-back
    /// pages by number, so a comment deleted while another pass is between
    /// pages shifts the next page past a comment it must see, such as the
    /// winning claim, and that pass could win the same round. The comments are read
    /// again without the cache: a 304 whose pages were cached before the
    /// claims were posted could hide the earlier one. A claim already among
    /// the comments `read` is lost without posting another, so a claim whose
    /// pass died does not draw one more from every pass until it times out.
    ///
    /// `state` is what the claim carries; its `from` names what is claimed,
    /// which for a round is the marker (see [`claim_from`]).
    pub(super) fn claim(
        &mut self,
        repo: &str,
        number: u64,
        marker: &Marker,
        read: &[Value],
        (state, of): (Value, &str),
    ) -> Result<std::result::Result<u64, (u64, Option<String>)>> {
        self.claim_reserved(repo, number, marker, read, (state, of, 0))
    }

    pub(super) fn claim_reserved(
        &mut self,
        repo: &str,
        number: u64,
        marker: &Marker,
        read: &[Value],
        (state, of, reserve): (Value, &str, usize),
    ) -> Result<std::result::Result<u64, (u64, Option<String>)>> {
        let from = state["from"]
            .as_str()
            .context("a claim names what it claims")?
            .to_owned();
        let bot = &self.config.bot;
        if let Some(earlier) = earliest_claim(read, bot, &from) {
            return Ok(Err(earlier));
        }
        let rest = self.rest;
        let comments = format!("repos/{repo}/issues/{number}/comments");
        let (_, posted) = self.send(
            rest,
            "POST",
            &comments,
            json!({"body": format!(
                "<!-- {CLAIM}: {state} -->\n{of}: claimed.\n\n{}",
                self.config.policy.footer
            )}),
            0,
        )?;
        let mine = posted["id"].as_u64().context("the new comment has no id")?;
        // Posted, the claim must reach its run or its note: the rest of the
        // round's reads are not refused by the stage's share.
        self.rest.under_way(true);
        let again = self.paged_reserved(&format!("{comments}?per_page=100"), true, reserve)?;
        // A marker newer than the one read was not claimed from it: a stop is
        // posted without a claim, and a reset of it may be under way.
        let newest = find_marker(&again, &self.config.bot).id;
        if newest != marker.id {
            return Ok(newest.map_or(Ok(mine), |id| Err((id, None))));
        }
        // Our own claim counts even where the list does not show it yet.
        Ok(
            match earliest_claim(&again, &self.config.bot, &from).filter(|(id, _)| *id < mine) {
                Some(earlier) => Err(earlier),
                None => Ok(mine),
            },
        )
    }

    /// Start a run of the caller's `workflow`; its handle where the API
    /// names it. Each request is spent from the pass's budget and counted as
    /// a write. An error is [`NotStarted`] where no run can have started.
    pub(super) fn dispatch(
        &mut self,
        dispatcher: &R,
        workflow: &str,
        start: &Start,
    ) -> Result<Option<Handle>> {
        let git_ref = self.apply.as_ref().and_then(|a| a.git_ref.clone());
        let target = Target {
            caller: self.config.dispatch_repo.clone(),
            workflow: workflow.into(),
            git_ref: git_ref.unwrap_or_else(|| DISPATCH_REF.into()),
        };
        let github = GitHub {
            target: &target,
            run_details: true,
        };
        let admit = || {
            dispatcher.check_request_admission()?;
            if self.intaking
                && let Some(caps) = self.caps
            {
                if let Some(held) = caps.check(Kind::Dispatch) {
                    bail!("{held}");
                }
                caps.count(Kind::Dispatch);
            }
            self.spend_write()
        };
        match github.start(start, admit, |path, body| {
            dispatcher.send("POST", &format!("{API_ROOT}{path}"), body)
        }) {
            StartOutcome::Started(run) => Ok(Some(run)),
            StartOutcome::Unnamed => Ok(None),
            StartOutcome::NotStarted(error) if error.is::<crate::pass::Degradation>() => {
                Err(error.context(NotStarted("dispatch credential refused".into())))
            }
            StartOutcome::NotStarted(error) => Err(NotStarted(format!("{error:#}")).into()),
            StartOutcome::Ambiguous(error) => Err(error),
        }
    }
}
