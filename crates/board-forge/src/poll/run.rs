//! The entry points of one pass.

use super::*;

/// One pass: activity in `watch` and `follow`, then a decision for each open
/// pull request of the bot in `follow`, taken with `apply` and only printed
/// without. Steps are taken in `follow` only, whatever the board holds,
/// besides the runs the operator's comments start ([`comments`]).
#[allow(clippy::too_many_arguments)]
pub fn run<R: Rest, G: Transport>(
    rest: &R,
    graphql: &G,
    config: &Config,
    state: State,
    watch: &[String],
    follow: &[String],
    apply: Option<Apply<'_, R>>,
    now: OffsetDateTime,
) -> Result<Outcome> {
    run_capped(
        rest,
        graphql,
        config,
        state,
        (watch, follow),
        apply,
        None,
        now,
    )
}

/// [`run`] within `caps`, which the pull request steps check and count. Only
/// those steps are capped, so where a limit is set the poll's other writers
/// must be off: the operator's comments, notifications, answers and locking.
#[allow(clippy::too_many_arguments)]
pub fn run_capped<R: Rest, G: Transport>(
    rest: &R,
    graphql: &G,
    config: &Config,
    state: State,
    (watch, follow): (&[String], &[String]),
    apply: Option<Apply<'_, R>>,
    caps: Option<&caps::Caps>,
    now: OffsetDateTime,
) -> Result<Outcome> {
    let mut outcome = run_capped_after_direction(
        rest,
        graphql,
        config,
        state,
        (watch, follow),
        apply,
        caps,
        now,
        None,
        false,
    )?;
    if let Some(line) = config.policy.handover_line() {
        outcome.lines.insert(0, line);
        outcome.stalled_heads = outcome
            .stalled_heads
            .into_iter()
            .map(|(index, receipt)| (index + 1, receipt))
            .collect();
    }
    Ok(outcome)
}

/// Continue stage 2 after its separately budgeted operator intake. Its starts
/// still count against the poll's three-start limit and its cursors and logs
/// remain part of the same outcome.
/// With `shared_budget`, the hosted client alone enforces the derived share
/// (including its allowance for finishing claimed steps and the review census).
/// Otherwise the standalone poll keeps its own ceiling, including earlier reads.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_capped_after_direction<R: Rest, G: Transport>(
    rest: &R,
    graphql: &G,
    config: &Config,
    mut state: State,
    (watch, follow): (&[String], &[String]),
    apply: Option<Apply<'_, R>>,
    caps: Option<&caps::Caps>,
    now: OffsetDateTime,
    mut direction: Option<(Outcome, usize)>,
    shared_budget: bool,
) -> Result<Outcome> {
    let policy = &config.policy;
    // Only a census that reaches `advance` carries the overlap ages on: any
    // other return drops them, so the next census cannot span a missed one.
    let overlap_history = std::mem::take(&mut state.overlap_recovery);
    if let Some(pull) = &policy.pull {
        ensure!(
            follow
                .iter()
                .any(|r| r.eq_ignore_ascii_case(&pull.repository)),
            "{} is not followed",
            pull.repository
        );
        ensure!(
            !policy.action_first
                && policy.notification_intake.is_none()
                && policy.notifications.is_none()
                && policy.operator_comments.is_empty(),
            "single-PR selection cannot run unrelated discovery"
        );
    }
    ensure!(
        !caps.is_some_and(caps::Caps::limited)
            || (policy.operator_comments.is_empty()
                && (policy.notifications.is_none() || policy.notification_intake.is_some())
                && !policy.operator_answers
                && policy.lock_items.is_none()),
        "caps cover pull request steps only; operator comments, notifications, answers and locking would write uncapped"
    );
    for login in [&config.operator, &config.bot] {
        ensure!(is_github_login(login), "invalid login {login:?}");
    }
    validate_repository(&config.dispatch_repo)?;
    if let Some(at) = &policy.maintainer_report {
        validate_repository(&at.repository)?;
        ensure!(at.issue > 0, "maintainerReport.issue must be positive");
    }
    validate_repository(&config.tracking_repo)?;
    if let Some(workflow) = &config.review_workflow {
        validate_workflow(workflow)?;
    }
    if let Some(apply) = &apply {
        validate_workflow(&apply.workflow)?;
    }
    let repositories: BTreeSet<&String> = watch.iter().chain(follow).collect();
    ensure!(
        !repositories.is_empty()
            || !config.policy.operator_comments.is_empty()
            || config.policy.notifications.is_some()
            || config.policy.notification_intake.is_some(),
        "poll needs at least one repository"
    );
    if let Some(settings) = &config.policy.notifications {
        // The operator's words already have their own handling, and the
        // bot's own comments are its claims and markers, not questions.
        for peer in &settings.peers {
            ensure!(
                !peer.login.eq_ignore_ascii_case(&config.operator)
                    && !peer.login.eq_ignore_ascii_case(&config.bot),
                "notifications peer {} is the operator or the bot",
                peer.login
            );
        }
    }
    ensure!(
        repositories.len() <= POLL_REPOSITORY_LIMIT,
        "poll repository limit exceeded ({POLL_REPOSITORY_LIMIT})"
    );
    for repo in &repositories {
        validate_repository(repo)?;
    }
    let selected_state = policy.pull.as_ref().map(|_| state.clone());
    let mut cursors = Cursors::new(config, &mut state);
    let mut pass = Pass {
        pressure: direction
            .as_mut()
            .map(|(o, _)| std::mem::take(&mut o.pressure))
            .unwrap_or_default(),
        updated: direction
            .as_mut()
            .map(|(o, _)| std::mem::take(&mut o.updated))
            .unwrap_or_default(),
        deferred: direction
            .as_mut()
            .map(|(o, _)| std::mem::take(&mut o.deferred))
            .unwrap_or_default(),
        review_intake: direction
            .as_mut()
            .map(|(o, _)| std::mem::take(&mut o.review_intake))
            .unwrap_or_default(),
        reviewing: direction.as_ref().map_or(0, |(o, _)| o.reviewing),
        review_runs: direction
            .as_mut()
            .map(|(o, _)| std::mem::take(&mut o.review_runs))
            .unwrap_or_default(),
        review_unread: direction.as_mut().and_then(|(o, _)| o.review_unread.take()),
        previous: std::mem::take(&mut state.responses),
        // What went stale is read whole again, so it is not carried.
        quiet: if policy.quiet_waits {
            let mut quiet = std::mem::take(&mut state.quiet_waits);
            quiet.retain(|_, q| q.fresh(now));
            quiet
        } else {
            BTreeMap::new()
        },
        apply,
        followed: follow.iter().map(|r| r.to_ascii_lowercase()).collect(),
        caps,
        dispatched: direction.as_ref().map_or(0, |(o, _)| o.dispatched),
        merged: direction.as_ref().map_or(0, |(o, _)| o.merged),
        preview_merges: direction.as_ref().map_or(0, |(o, _)| o.preview_merges),
        remaining: if shared_budget {
            // Do not put a second ceiling inside the client's share: it must
            // let under-way operations finish beyond the discovery boundary.
            usize::MAX
        } else {
            direction
                .as_ref()
                .map_or(POLL_REQUEST_LIMIT, |(_, requests)| {
                    POLL_REQUEST_LIMIT.saturating_sub(*requests)
                })
        },
        ..Pass::new(rest, graphql, config, now)
    };
    // Markers and claims count only as the bot's: written by another
    // identity, the pass would never read back its own, and every pass would
    // start round 1 again.
    if pass.apply.is_some() {
        let user = pass.get("user")?;
        ensure!(
            text(&user, "/login") == config.bot,
            "--apply writes as GH_TOKEN's user {:?}, not the bot {:?}",
            text(&user, "/login"),
            config.bot
        );
    }
    let direction_read = direction.is_some();
    pass.operator_direction = std::mem::take(&mut state.operator_direction);
    let mut outcome = direction.map(|(outcome, _)| outcome).unwrap_or_default();
    // Only an applying pass writes, so only it records refusals.
    if config.policy.notification_intake.is_some() {
        pass.intake_refused = std::mem::take(&mut state.intake_refused);
    }
    let follow: BTreeSet<&String> = follow.iter().collect();
    // Only PR work uses the narrowed set. Activity, direction on issues,
    // and the maintainer report still use the original repository scope.
    let pr_follow: BTreeSet<&String> = follow
        .iter()
        .copied()
        .filter(|repo| !policy.handed_over(repo))
        .collect();
    pass.review_census(follow.iter().copied(), &mut outcome);
    if let Some(pull) = &policy.pull {
        // A selection changes only the walk, not its census or decision/start
        // machinery. Keep unrelated cursors and receipts for the hosted pass.
        if !policy.handed_over(&pull.repository) {
            pass.follow_turn(&pull.repository, Turn::Only(pull.number), &mut outcome)?;
        }
        pass.rest.under_way(true);
        pass.start_reviews(&mut outcome);
        pass.rest.under_way(false);
        outcome.dispatched = pass.dispatched;
        outcome.merged = pass.merged;
        outcome.terminal.extend(pass.terminal);
        outcome.reviewing = pass.reviewing;
        outcome.state = selected_state.unwrap_or(state);
        return Ok(outcome);
    }
    // What the operator asks the bot is answered within the pass: before the
    // followed repositories' reads, whose share would otherwise leave the
    // intake nothing pass after pass (agent-board#840).
    if config.policy.direction_first && !direction_read {
        read_direction(&mut pass, config, &follow, &mut cursors, &mut outcome);
    }
    // A listed repository that is not there, as one a merged configuration
    // change named by mistake (agent-board#683), is the operator's to fix;
    // it stops nothing else.
    let mut missing = BTreeSet::new();
    let not_found = |repo: &str| {
        format!("warning: {repo} was not found (404); fix its entry in the configuration")
    };
    // Within the pass, the stage's share may refuse the reads of the
    // repositories past it: they wait for the next pass, as the walk's do
    // below, and are no error (agent-board#823).
    let mut deferred = Vec::new();
    for repo in &repositories {
        match pass.activity(repo, &mut outcome.lines) {
            Ok(count) => outcome.activity += count,
            Err(error) if error.is::<crate::github::NotFound>() => {
                outcome.lines.push(not_found(repo));
                missing.insert(repo.to_ascii_lowercase());
            }
            Err(error) => {
                if crate::pass::budget_spent(&error) {
                    deferred.push((repo, error));
                } else {
                    outcome.error(repo, &error);
                }
                // Keep the page this pass could not replace, or the next one
                // would report all of it again.
                let url = events_url(repo);
                if let Some(entry) = pass.previous.get(&url).cloned() {
                    pass.used.entry(url).or_insert(entry);
                }
            }
        }
    }
    if let Some((first, error)) = deferred.first() {
        outcome.lines.push(format!(
            "activity: the stage's request share is spent at {first}; {} repositories' events wait for the next pass: {error:#}",
            deferred.len()
        ));
        // Unread is not unchanged: the next pass comes soon.
        outcome.activity += 1;
    }
    // With `repositoriesPerPass`, the steps of this pass stay inside an
    // envelope computed from the followed set, the cap and the cursor the
    // last pass left, and recorded as a line before them so two passes'
    // envelopes can be compared. As with the operator comments' cursor, a
    // preview keeps the cursor, so that a dry run on the state file hides no
    // repository from the next pass that applies; an applying pass moves it
    // past the admitted repositories, one whose step failed included, which
    // gets its next turn with the rest. Without the option there is no round
    // to keep a place in, so the cursor is dropped.
    let mut follow_cursor = None;
    if let Some(cap) = config.policy.repositories_per_pass {
        let envelope = admission::admit(
            pr_follow.iter().map(|r| r.as_str()),
            cap,
            state.follow_cursor.as_deref(),
        )?;
        outcome.lines.push(envelope.line());
        follow_cursor = if pass.apply.is_some() {
            envelope.next.clone()
        } else {
            state.follow_cursor.clone()
        };
        pass.envelope = Some(envelope);
    }
    if policy.action_first
        && !outcome.approved_read
        && let Err(error) = pass.approved(&follow, state.share_cursor.as_deref(), &mut outcome)
    {
        outcome.error("pull requests: approved search", &error);
    }
    if policy.red_checks.is_some() {
        pass.priority_turn(PriorityTurn::RedCheck, &pr_follow, &missing, &mut outcome);
    }
    if policy.review_turn.is_some() {
        pass.priority_turn(PriorityTurn::Review, &pr_follow, &missing, &mut outcome);
    }
    // The repositories the pass's share left unwalked, or walked in part.
    let mut waiting = BTreeSet::new();
    let mut upstream_cursor = None;
    let mut action_first_cursor = None;
    let mut action_first_positions = BTreeMap::new();
    let clock_start = clock_walk_start(&pr_follow, &state, now);
    if let Some(repo) = &clock_start {
        outcome.lines.push(format!(
            "pull requests: clock rotation start point is {repo}"
        ));
    }
    pass.rotation = (state.public.zip(state.share_cursor.as_ref())).map(|(position, start)| {
        let rotation = position.pull_rotation(follow.len());
        outcome.lines.push(format!(
            "pull requests: publicState starts at {start}, its open pull requests rotated by {rotation}"
        ));
        (start.to_ascii_lowercase(), rotation)
    });
    if config.policy.action_first {
        (action_first_cursor, upstream_cursor, action_first_positions) = pass.action_first(
            &pr_follow,
            &state,
            clock_start.as_deref(),
            &missing,
            &mut outcome,
        );
        if pass.apply.is_none() {
            action_first_cursor = state.action_first_cursor.clone();
            action_first_positions = state.action_first_positions.clone();
        }
        waiting.extend(outcome.undecided.iter().cloned());
    }
    for (repo, turn) in walk(
        &pr_follow,
        state.share_cursor.as_deref().or(clock_start.as_deref()),
    )
    .into_iter()
    .filter(|_| !config.policy.action_first)
    {
        let excluded = pass.envelope.as_ref().is_some_and(|e| !e.admits(repo))
            || missing.contains(&repo.to_ascii_lowercase());
        // A repository's second turn says nothing the first did not.
        if excluded && matches!(turn, Turn::Before(_)) {
            continue;
        }
        if let Some(envelope) = &pass.envelope
            && !envelope.admits(repo)
        {
            outcome
                .lines
                .push(format!("{repo} skip: outside this pass's envelope"));
            outcome.undecided.insert(repo.to_ascii_lowercase());
            continue;
        }
        if missing.contains(&repo.to_ascii_lowercase()) {
            outcome.undecided.insert(repo.to_ascii_lowercase());
            continue;
        }
        // Past the share, the rest wait for the next pass, which starts
        // with them; what the last pass held there is kept.
        // Its review runs still hold their slots.
        if pass.cut.is_some() {
            pass.count_reviews(repo, &mut outcome);
            outcome.undecided.insert(repo.to_ascii_lowercase());
            waiting.insert(repo.to_ascii_lowercase());
            continue;
        }
        let result = pass.follow_turn(repo, turn, &mut outcome);
        if let Err(error) = &result
            && crate::pass::budget_spent(error)
        {
            pass.stop_at(repo, None);
        }
        if pass.cut.is_some() {
            pass.count_reviews(repo, &mut outcome);
            outcome.undecided.insert(repo.to_ascii_lowercase());
            waiting.insert(repo.to_ascii_lowercase());
        }
        match result {
            Ok(()) => {}
            Err(error) if crate::pass::budget_spent(&error) => {}
            // Only its list of pull requests passes a 404 up: each pull
            // request's own errors stay its own.
            Err(error) if error.is::<crate::github::NotFound>() => {
                outcome.undecided.insert(repo.to_ascii_lowercase());
                outcome.lines.push(not_found(repo));
            }
            Err(error) => {
                outcome.undecided.insert(repo.to_ascii_lowercase());
                outcome.error(repo, &error);
            }
        }
    }
    if let Some(workflow) = &config.review_workflow {
        for repo in &pass.no_review_workflow {
            outcome.lines.push(format!(
                "{repo}: no {workflow} workflow (404), so only the operator's review counts"
            ));
        }
    }
    let unchanged: usize = outcome.unchanged.values().sum();
    if unchanged > 0 {
        outcome.lines.push(format!(
            "pull requests: changeSweepHours left {unchanged} pull request(s) the changes diff did not list unvisited"
        ));
    }
    if pass.quiet_replayed > 0 {
        outcome.lines.push(format!(
            "pull requests: quietWaits decided {} unchanged pull request(s) waiting on the operator from their listings",
            pass.quiet_replayed
        ));
    }
    // As the other cursors, only an applying pass moves it.
    let share_cursor = match &pass.cut {
        Some(repo) => {
            let waiting = waiting.len();
            outcome.lines.push(format!(
                "pull requests: the stage's request share is spent at {repo}; {waiting} repositories wait for the next pass, which starts there"
            ));
            // Unread is not unchanged: the next pass comes soon.
            outcome.activity += 1;
            if pass.apply.is_some() {
                Some(repo.clone())
            } else {
                state.share_cursor.clone()
            }
        }
        None if pass.apply.is_some() => upstream_cursor,
        None => state.share_cursor.clone(),
    };
    let share_cursor = if pass.apply.is_some() {
        outcome.approved_cut.clone().or(share_cursor)
    } else {
        share_cursor
    };
    // Once every repository's review runs are counted toward `wip`. Each
    // start was admitted within the share where the walk queued it, so its
    // reads are under way: the run census past a cut must not strand it.
    for review in &mut pass.deferred {
        review.rank = nodes(&review.pull, "/closingIssuesReferences/nodes")
            .iter()
            .filter_map(|issue| {
                let at = text(issue, "/repository/nameWithOwner");
                let key = format!("{at}#{}", issue["number"].as_u64()?);
                config
                    .policy
                    .review_ranks
                    .get(&key.to_ascii_lowercase())
                    .copied()
            })
            .min()
            .unwrap_or(usize::MAX);
    }
    pass.rest.under_way(true);
    pass.start_reviews(&mut outcome);
    pass.rest.under_way(false);
    // After the followed pull requests, which come first for the runs a pass
    // may start, unless `directionFirst` read it before them.
    if !config.policy.direction_first && !direction_read {
        read_direction(&mut pass, config, &follow, &mut cursors, &mut outcome);
    }
    pass.finish_supplemental_retry(&mut cursors, &mut outcome);
    if let Some(line) = pass.pace_line() {
        outcome.lines.push(line);
    }
    // After the rounds, on what is left of the request budget.
    let lock_refused = match config.policy.lock_items {
        Some(limit) => pass.lock(&follow, limit, &state.lock_refused, &mut outcome),
        None => BTreeMap::new(),
    };
    // Cosmetic cleanup comes last, after locking has spent its budget too.
    pass.fold(&mut outcome.lines);
    pass.maintainer_report(&follow, &mut outcome);
    let overlap_recovery = if let Some(hours) = policy.overlap_recovery_hours {
        if shared_budget {
            outcome.overlap = Some(PendingOverlap {
                pressure: std::mem::take(&mut pass.pressure),
                history: overlap_history,
                followed: std::mem::take(&mut pass.followed),
            });
            BTreeMap::new()
        } else {
            pass.check_overlap_scope(&outcome.undecided, &mut outcome.lines);
            overlap_recovery::advance(
                &pass.pressure,
                &overlap_history,
                (&outcome.undecided, &mut outcome.lines),
                (&config.dispatch_repo, &config.operator, &config.bot),
                hours,
                now,
            )
        }
    } else {
        BTreeMap::new()
    };
    // What could not be read counts as a change: an API error must not stretch
    // the gap while a pull request may be waiting on it.
    let active = outcome.activity > 0 || outcome.in_flight > 0 || outcome.errors > 0;
    let previous = if state.interval_seconds == 0 {
        MIN_INTERVAL_SECONDS
    } else {
        state.interval_seconds
    };
    // Any claim's step is over: nothing is under way past the poll.
    pass.rest.under_way(false);
    if pass.evicted > 0 {
        eprintln!(
            "cache: evicted {} oversized or excess slim responses this poll; cold reads",
            pass.evicted
        );
    }
    outcome.dispatched = pass.dispatched;
    outcome.merged = pass.merged;
    outcome.terminal.extend(std::mem::take(&mut pass.terminal));
    outcome.reviewing = pass.reviewing;
    let Cursors {
        operator_cursor,
        operator_page,
        intake_page,
        review_page,
        intake_waiting,
        intake_retry_order,
        notify_since,
        notify_before,
    } = cursors;
    outcome.state = State {
        response_scope: state.response_scope,
        hold_scope: None,
        interval_seconds: next_interval(previous, active),
        responses: pass.used,
        pass_responses: BTreeMap::new(),
        operator_cursor,
        operator_page,
        intake_page,
        review_page,
        intake_waiting,
        intake_retry_order,
        intake_refused: pass.intake_refused,
        operator_direction: pass.operator_direction,
        lock_refused,
        quiet_waits: pass.quiet,
        overlap_recovery,
        follow_cursor,
        share_cursor,
        action_first_cursor,
        action_first_positions,
        // The pass's, kept by the pass ([`crate::pass::run`]).
        scan_cursor: None,
        scan_seed: None,
        carried_holds: BTreeMap::new(),
        issue_intake: BTreeMap::new(),
        holds_pending: Vec::new(),
        holds_summary_cursor: None,
        notify_since,
        notify_before,
        maintain: None,
        authored_cursor: None,
        changes_swept: None,
        changes_sweep: None,
        changes: None,
        public: None,
    };
    Ok(outcome)
}

/// Where the operator's direction is read from ([`read_direction`]): the
/// state's cursors, for the next pass.
pub(super) struct Cursors {
    pub(super) operator_cursor: Option<String>,
    pub(super) operator_page: Option<u64>,
    pub(super) intake_page: Option<u64>,
    pub(super) review_page: Option<u64>,
    pub(super) intake_waiting: BTreeMap<String, String>,
    pub(super) intake_retry_order: Vec<String>,
    pub(super) notify_since: Option<String>,
    pub(super) notify_before: Option<String>,
}

/// The pass's enabled intake, before optional authored-PR discovery and review
/// ranking. The caller supplies a validated pass config and its own request
/// `share`, the reads its client admits the intake, which bounds the intake's
/// reservations ([`Pass::operator_comments`]) in place of
/// [`POLL_REQUEST_LIMIT`]; all intake writes use the same caps as the rest of
/// stage 2. How many requests it spent, of the poll's budget.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_direction_capped<R: Rest, G: Transport>(
    rest: &R,
    graphql: &G,
    config: &Config,
    mut state: State,
    follow: &[String],
    apply: Option<Apply<'_, R>>,
    caps: &caps::Caps,
    now: OffsetDateTime,
    share: usize,
    prior: Option<(Outcome, usize)>,
) -> Result<(Outcome, usize)> {
    let budget = share.min(POLL_REQUEST_LIMIT);
    let (mut outcome, prior_requests) = prior.unwrap_or_default();
    let mut pass = direction_pass(
        (rest, graphql, config),
        &mut state,
        follow,
        (apply, caps),
        now,
        budget,
        &mut outcome,
    )?;
    let mut cursors = Cursors::new(config, &mut state);
    pass.review_census(follow, &mut outcome);
    read_direction(
        &mut pass,
        config,
        &follow.iter().collect(),
        &mut cursors,
        &mut outcome,
    );
    pass.rest.under_way(false);
    state.operator_cursor = cursors.operator_cursor;
    state.operator_page = cursors.operator_page;
    state.intake_page = cursors.intake_page;
    state.review_page = cursors.review_page;
    state.intake_waiting = cursors.intake_waiting;
    state.intake_retry_order = cursors.intake_retry_order;
    state.notify_since = cursors.notify_since;
    state.notify_before = cursors.notify_before;
    state.intake_refused = pass.intake_refused;
    state.operator_direction = pass.operator_direction;
    outcome.dispatched = pass.dispatched;
    outcome.pressure = pass.pressure;
    outcome.reviewing = pass.reviewing;
    outcome.review_runs = pass.review_runs;
    outcome.review_unread = pass.review_unread;
    outcome.state = state;
    Ok((outcome, prior_requests + budget - pass.remaining))
}

/// The intake turn's pass ([`run_direction_capped`]) within `budget`, after
/// what `outcome` carries from earlier turns; with `apply`, only as the bot.
fn direction_pass<'a, R: Rest, G: Transport>(
    (rest, graphql, config): (&'a R, &'a G, &'a Config),
    state: &mut State,
    follow: &[String],
    (apply, caps): (Option<Apply<'a, R>>, &'a caps::Caps),
    now: OffsetDateTime,
    budget: usize,
    outcome: &mut Outcome,
) -> Result<Pass<'a, R, G>> {
    let mut pass = Pass {
        dispatched: outcome.dispatched,
        reviewing: outcome.reviewing,
        review_runs: std::mem::take(&mut outcome.review_runs),
        review_unread: outcome.review_unread.take(),
        // The approved turn's census, which this turn's starts can outdate.
        pressure: std::mem::take(&mut outcome.pressure),
        apply,
        followed: follow.iter().map(|r| r.to_ascii_lowercase()).collect(),
        caps: Some(caps),
        intake_refused: std::mem::take(&mut state.intake_refused),
        operator_direction: std::mem::take(&mut state.operator_direction),
        remaining: budget,
        ..Pass::new(rest, graphql, config, now)
    };
    if pass.apply.is_some() {
        let user = pass.get("user")?;
        ensure!(
            text(&user, "/login") == config.bot,
            "--apply writes as GH_TOKEN's user {:?}, not the bot {:?}",
            text(&user, "/login"),
            config.bot
        );
    }
    Ok(pass)
}

/// `pass --thread`: the intake turn ([`run_direction_capped`]) for `thread`
/// alone, with the same history and claims as a scheduled intake, the same
/// admission and caps. The census uses the overall setup budget; only the
/// selected intake uses its turn's share. `state` is only read: the thread's
/// saved admission window, refusals and retained direction. How many
/// requests it spent.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_thread_capped<R: Rest, G: Transport>(
    rest: &R,
    graphql: &G,
    config: &Config,
    state: &State,
    follow: &[String],
    apply: Option<Apply<'_, R>>,
    caps: &caps::Caps,
    now: OffsetDateTime,
    thread: &PullSelector,
    (available, share): (usize, usize),
) -> Result<(Outcome, usize, usize)> {
    ensure!(
        config.policy.notification_intake.is_some(),
        "the operator intake is off"
    );
    let mut state = state.clone();
    let mut outcome = Outcome::default();
    let mut pass = direction_pass(
        (rest, graphql, config),
        &mut state,
        follow,
        (apply, caps),
        now,
        available,
        &mut outcome,
    )?;
    pass.review_census(follow, &mut outcome);
    if let Some(why) = pass.review_unread.take() {
        if outcome.errors == 0 {
            outcome.failure(why);
        }
        return Ok((outcome, 0, 0));
    }
    let budget = pass.remaining.min(share).min(POLL_REQUEST_LIMIT);
    pass.remaining = budget;
    let key = comments::waiting_key(&thread.repository, thread.number);
    let floor = state
        .intake_waiting
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case(&key))
        .filter_map(|(_, at)| timestamp(Some(at)))
        .min()
        .unwrap_or(now)
        - time::Duration::seconds(comments::LOOKBACK_SECONDS);
    pass.intaking = true;
    pass.selected = true;
    let (result, _) = pass.searched_direction(
        &thread.repository,
        thread.number,
        pass.remaining,
        super::notify::SearchAdmission::Selected(floor),
        false,
    );
    match result {
        Ok((_, line, _)) => outcome.lines.push(format!("{key} {line}")),
        Err(error) => {
            let (done, line) = pass.intake_failed(&error);
            let line = format!("{key} {line}");
            if done {
                outcome.lines.push(line);
            } else {
                outcome.failure(line);
            }
        }
    }
    pass.intaking = false;
    pass.rest.under_way(false);
    outcome.dispatched = pass.dispatched;
    outcome.reviewing = pass.reviewing;
    Ok((outcome, budget - pass.remaining, budget))
}

impl Cursors {
    /// Taken from `state`: the search's cursor and page always, the intake's
    /// page and waiting threads only with the pass's intake, and the
    /// notifications' cursors only with `notifications`.
    pub(super) fn new(config: &Config, state: &mut State) -> Self {
        let notifications = config.policy.notifications.is_some();
        let intake = config.policy.notification_intake.is_some();
        Self {
            operator_cursor: state.operator_cursor.take(),
            operator_page: state.operator_page.take(),
            // As the cursor; without the pass's intake they are dropped.
            intake_page: state.intake_page.take().filter(|_| intake),
            review_page: state.review_page.take().filter(|_| intake),
            intake_waiting: match intake {
                true => std::mem::take(&mut state.intake_waiting),
                false => BTreeMap::new(),
            },
            intake_retry_order: if intake {
                std::mem::take(&mut state.intake_retry_order)
            } else {
                Vec::new()
            },
            notify_since: state.notify_since.take().filter(|_| notifications),
            notify_before: state.notify_before.take().filter(|_| notifications),
        }
    }
}

/// The operator's direction: the `operatorComments` search or the pass's
/// intake, then `notifications`. A preview keeps the cursors, so that it
/// hides nothing from the next pass that applies.
pub(super) fn read_direction<R: Rest, G: Transport>(
    pass: &mut Pass<'_, R, G>,
    config: &Config,
    follow: &BTreeSet<&String>,
    cursors: &mut Cursors,
    outcome: &mut Outcome,
) {
    if config.policy.notification_intake.is_some() && pass.apply.is_some() {
        pass.operator_direction.passes = pass.operator_direction.passes.saturating_add(1);
    }
    if !config.policy.operator_comments.is_empty()
        || (config.policy.notification_intake.is_some() && config.policy.notifications.is_none())
    {
        let at = (
            cursors.operator_cursor.as_deref(),
            [
                cursors.operator_page.unwrap_or(1),
                cursors.intake_page.unwrap_or(1),
                cursors.review_page.unwrap_or(1),
            ],
        );
        pass.intaking = config.policy.notification_intake.is_some();
        let mut waiting = cursors.intake_waiting.clone();
        match pass.operator_comments(follow, at, &mut waiting, outcome) {
            Ok((cursor, [page, intake_page, review_page])) if pass.apply.is_some() => {
                cursors.operator_cursor = Some(cursor);
                cursors.operator_page = Some(page).filter(|p| *p > 1);
                cursors.intake_page = Some(intake_page).filter(|p| *p > 1);
                cursors.review_page = Some(review_page).filter(|p| *p > 1);
                cursors.intake_waiting = waiting;
            }
            Ok(_) => {}
            // The pass's intake is a side channel of direction, which the
            // search's cursor keeps for the next pass: its failure must not
            // fail the pass's own steps along with it. Where the search is
            // also `operatorComments`', which a caller turned on as a step,
            // its failure stays an error.
            Err(error) if crate::pass::budget_spent(&error) => {
                // The cursor stays, but the threads an earlier search left
                // waiting are kept: a later search ran out, not their reads.
                if pass.apply.is_some() {
                    cursors.intake_waiting = waiting;
                }
                outcome
                    .lines
                    .push(format!("operator comments deferred: {error:#}"));
            }
            Err(error) if pass.intaking && config.policy.operator_comments.is_empty() => {
                outcome.lines.push(format!(
                    "warning: operator direction search failed, retried next pass: {error:#}"
                ));
            }
            Err(error) => {
                outcome.error("operator comments", &error);
            }
        }
        pass.intaking = false;
    }
    // After the search, so that a comment it claimed is seen claimed here.
    if let Some(settings) = &config.policy.notifications {
        let at = (
            cursors.notify_since.as_deref(),
            cursors.notify_before.as_deref(),
        );
        pass.intaking = config.policy.notification_intake.is_some();
        match pass.notifications(settings, follow, at, outcome) {
            Ok((since, before)) if pass.apply.is_some() => {
                cursors.notify_since = Some(since);
                cursors.notify_before = before;
            }
            Ok(_) => {}
            Err(error) if crate::pass::budget_spent(&error) => {
                outcome
                    .lines
                    .push(format!("notifications deferred: {error:#}"));
            }
            Err(error) => {
                outcome.error("notifications", &error);
            }
        }
        pass.intaking = false;
    }
}

/// Reuse stage 2's push preflights, then locate the authorized round ledger.
/// Upstream plans need exactly one same-head PR in the head repository,
/// in our space and followed by stage 2. Legacy upstream accounting is held
/// for a human rather than silently resetting its allowance during migration.
pub(crate) fn planned_fix_control<R: Rest, G: Transport>(
    rest: &R,
    graphql: &G,
    config: &Config,
    follow: &[String],
    (repo, number, pull): (&str, u64, &Value),
    now: OffsetDateTime,
) -> std::result::Result<(String, u64), String> {
    let mut pass = Pass::new(rest, graphql, config, now);
    pass.followed = follow.iter().map(|r| r.to_ascii_lowercase()).collect();
    let (owner, name) = repo.split_once('/').ok_or("its repository has no owner")?;
    if let Some(why) = pass
        .planned_target_hold(repo, number, text(pull, "/headRefOid"))
        .map_err(|e| format!("stack admission could not be read: {e:#}"))?
    {
        return Err(why);
    }
    if let Some(why) = pass
        .dependency_work_hold(repo, pull)
        .map_err(|e| format!("dependency admission could not be read: {e:#}"))?
    {
        return Err(why);
    }
    if config.policy.owner_branches {
        let cross = pull["isCrossRepository"].as_bool().unwrap_or(false);
        let own =
            cross && text(pull, "/headRepositoryOwner/login").eq_ignore_ascii_case(&config.bot);
        let head = if cross {
            text(pull, "/headRepository/nameWithOwner")
        } else {
            repo
        };
        let fix = (repo, text(pull, "/headRefName"));
        if let Some(why) = pass.owner_branches(head, own, fix).refusal() {
            return Err(why);
        }
    }
    if let Some(why) = pass.shared_head(owner, name, number).refusal() {
        return Err(why);
    }
    if config.ours(repo) {
        return Ok((repo.to_owned(), number));
    }
    let head_repo = text(pull, "/headRepository/nameWithOwner");
    if !config.ours(head_repo) {
        return Err("its head has no round ledger in our own space".into());
    }
    // Stage 2 takes the bot's own rounds on a pull request with none of
    // these ([`Pass::planned_upstream`]), so the two never share one.
    let [(_, control_number)] = pass.midstream_pulls(repo, number, pull)?[..] else {
        return Err(
            "it needs exactly one same-head midstream pull request for round accounting".into(),
        );
    };
    if !pass.followed.contains(&head_repo.to_ascii_lowercase()) {
        return Err("its midstream round ledger is not in a followed repository".into());
    }
    let comments = pass
        .paged(
            &format!("repos/{repo}/issues/{number}/comments?per_page=100"),
            true,
        )
        .map_err(|e| format!("its earlier round accounting could not be read: {e:#}"))?;
    if find_marker(&comments, &config.bot).id.is_some()
        || comments.iter().any(|c| {
            text(c, "/user/login") == config.bot && parse_marker(CLAIM, text(c, "/body")).is_some()
        })
    {
        return Err(
            "its upstream round accounting needs operator migration to the midstream pull request"
                .into(),
        );
    }
    Ok((head_repo.to_owned(), control_number))
}

/// The exact comment a planned start charged; a confirmed-unsent dispatch
/// restores only this comment, never a newer marker or a competing claim.
pub(crate) struct PlannedCharge {
    pub(super) repo: String,
    pub(super) id: u64,
    pub(super) before: Marker,
}

impl PlannedCharge {
    pub(crate) fn refund<R: Rest, G: Transport>(
        self,
        rest: &R,
        graphql: &G,
        config: &Config,
        now: OffsetDateTime,
    ) -> Result<()> {
        let mut pass = Pass::new(rest, graphql, config, now);
        pass.record_run(
            &self.repo,
            &Marker {
                id: Some(self.id),
                ..self.before
            },
            "The planned dispatch was refused before sending; its round was not used.",
        )
    }
}

pub(super) fn planned_round(
    marker: &Marker,
    read: &[Value],
    config: &Config,
    head: &str,
) -> std::result::Result<Marker, String> {
    let (bot, rounds) = (config.bot.as_str(), config.policy.fix_rounds());
    let carried = if marker.stopped {
        marker.reset()
    } else {
        marker.clone()
    };
    if carried.sha.as_deref() == Some(head) {
        return Err(format!(
            "{} already started on {}",
            carried.round_name(),
            short(head)
        ));
    }
    if carried.rounds >= rounds || carried.diagnosed {
        return Err(format!("its {rounds} fix rounds are used"));
    }
    if let Some((id, _)) = earliest_claim(read, bot, &claim_from(marker)) {
        return Err(format!(
            "another pass went first with fix round {}, in comment {id}",
            carried.rounds + 1
        ));
    }
    Ok(carried)
}

/// Read-only round admission, also used for previews and capped starts.
pub(crate) fn planned_fix_hold<R: Rest, G: Transport>(
    rest: &R,
    graphql: &G,
    config: &Config,
    (repo, number, head): (&str, u64, &str),
    now: OffsetDateTime,
) -> Result<Option<String>> {
    let mut pass = Pass::new(rest, graphql, config, now);
    if let Some(why) = pass.planned_ledger_hold(repo, number, head)? {
        return Ok(Some(why));
    }
    let read = pass.paged(
        &format!("repos/{repo}/issues/{number}/comments?per_page=100"),
        true,
    )?;
    Ok(planned_round(&find_marker(&read, &config.bot), &read, config, head).err())
}

/// Charge the next fix round of pull request `number` in `repo` at `head`
/// to a fix the pass starts from an issue's plan (agent-board#735), as
/// [`Pass::start_fix`] charges its own: claimed from the bot's newest marker
/// and recorded over the claim, so that planned fixes and stage 2's share
/// [`PollPolicy::fix_rounds`]. The run is not recorded in the marker, so stage 2
/// waits on its head as on any round whose run it cannot name. Why not,
/// where the rounds are used, a round already started on `head`, or another
/// pass claimed first; a stop whose label was taken off starts them again.
pub(crate) fn charge_planned_fix<R: Rest, G: Transport>(
    rest: &R,
    graphql: &G,
    config: &Config,
    (repo, number, head, pool): (&str, u64, &str, &str),
    target: (&str, u64),
    now: OffsetDateTime,
) -> Result<std::result::Result<PlannedCharge, String>> {
    let mut pass = Pass::new(rest, graphql, config, now);
    let user = pass.get("user")?;
    if text(&user, "/login") != config.bot {
        return Ok(Err(format!(
            "planned fixes write round accounting only as {}",
            config.bot
        )));
    }
    let comments = format!("repos/{repo}/issues/{number}/comments?per_page=100");
    let read = pass.paged(&comments, true)?;
    let marker = find_marker(&read, &config.bot);
    let carried = match planned_round(&marker, &read, config, head) {
        Ok(carried) => carried,
        Err(why) => return Ok(Err(why)),
    };
    if let Some(why) = pass.planned_ledger_hold(repo, number, head)? {
        return Ok(Err(why));
    }
    // The round ledger can be a different PR. Reading it cannot prove
    // that the actual dispatch target is still on its admitted base.
    if let Some(why) = pass.planned_target_hold(target.0, target.1, head)? {
        return Ok(Err(why));
    }
    let round = carried.rounds + 1;
    let of = format!(
        "Planned fix round {round} of {} for `{}`",
        config.policy.fix_rounds(),
        short(head)
    );
    let state = json!({"from": claim_from(&marker), "round": round, "sha": head});
    let claim = match pass.claim(repo, number, &marker, &read, (state, &of))? {
        Ok(claim) => claim,
        Err((id, _)) => {
            return Ok(Err(format!(
                "another pass went first with fix round {round}, in comment {id}"
            )));
        }
    };
    let mut charged = Marker {
        id: None,
        rounds: round,
        sha: Some(head.to_owned()),
        run: None,
        empty_before: None,
        at: Some(now.replace_nanosecond(0)?.format(&Rfc3339)?),
        stopped: false,
        pool: Some(pool.to_owned()),
        queue: marker.queue.clone(),
        continuing: false,
        rebasing: false,
        raising: false,
        comments: Vec::new(),
        pending: Vec::new(),
        answering: false,
        review_head: None,
        review_at: None,
        ..carried
    };
    pass.mark_claim(
        repo,
        claim,
        &mut charged,
        &format!("{of}: starting."),
        (&marker, &read),
    )?;
    Ok(Ok(PlannedCharge {
        repo: repo.to_owned(),
        id: claim,
        before: marker,
    }))
}
