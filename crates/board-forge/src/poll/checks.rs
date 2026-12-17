//! Reading a pull request's checks and review verdicts.

use super::*;

/// The gap to the next pass: short while anything changed, doubling while
/// nothing does, up to four passes a day.
pub fn next_interval(previous: i64, active: bool) -> i64 {
    if active {
        MIN_INTERVAL_SECONDS
    } else {
        previous
            .clamp(MIN_INTERVAL_SECONDS / 2, MAX_INTERVAL_SECONDS)
            .saturating_mul(2)
            .min(MAX_INTERVAL_SECONDS)
    }
}

pub(crate) fn text<'a>(value: &'a Value, pointer: &str) -> &'a str {
    value.pointer(pointer).and_then(Value::as_str).unwrap_or("")
}

/// A GraphQL author's login as REST names it: REST names an app `name[bot]`,
/// GraphQL `name`, so the author needs its `__typename` queried.
pub(crate) fn author_login(author: &Value) -> String {
    let name = author["login"].as_str().unwrap_or_default();
    if author["__typename"] == "Bot" {
        format!("{name}[bot]")
    } else {
        name.to_owned()
    }
}

pub(super) fn nodes<'a>(value: &'a Value, pointer: &str) -> &'a [Value] {
    value
        .pointer(pointer)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// The one issue in `repo` that `pull` closes, from a complete closing
/// references page; none where it closes none, several, or one elsewhere.
/// A stalled-head receipt names it so that a diagnosis has its target.
pub(super) fn linked_issue(pull: &Value, repo: &str) -> Option<u64> {
    if pull.pointer("/closingIssuesReferences/pageInfo/hasNextPage") != Some(&json!(false)) {
        return None;
    }
    match nodes(pull, "/closingIssuesReferences/nodes") {
        [issue] if text(issue, "/repository/nameWithOwner").eq_ignore_ascii_case(repo) => {
            issue["number"].as_u64().filter(|n| *n > 0)
        }
        _ => None,
    }
}

pub(super) fn short(sha: &str) -> &str {
    sha.get(..12).unwrap_or(sha)
}

pub(super) fn timestamp(value: Option<&str>) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(value?, &Rfc3339).ok()
}

/// Whether `then` is more than `seconds` before `now`; never for no time.
pub(super) fn older_than(now: OffsetDateTime, then: Option<&str>, seconds: i64) -> bool {
    timestamp(then).is_some_and(|then| (now - then).whole_seconds() > seconds)
}

/// Whether `run` is still queued without a conclusion, created and (where
/// GitHub gives it) started more than `seconds` before `now`, so that a
/// fresh attempt of an old run is not old.
pub(crate) fn queued_past(now: OffsetDateTime, run: &Value, seconds: i64) -> bool {
    run["status"] == "queued"
        && run.get("conclusion") == Some(&Value::Null)
        && older_than(now, run["created_at"].as_str(), seconds)
        && (run["run_started_at"].is_null()
            || older_than(now, run["run_started_at"].as_str(), seconds))
}

/// The one jobs page of run `id` of `repo` that [`no_jobs`] reads.
pub(crate) fn jobs_probe_url(repo: &str, id: u64) -> String {
    format!("{API_ROOT}repos/{repo}/actions/runs/{id}/jobs?filter=all&per_page=1")
}

/// Whether `body`, the last [`jobs_probe_url`] page, confirms that GitHub
/// lists no job, queued or started, for the run.
pub(crate) fn no_jobs(body: &Value) -> bool {
    body["total_count"].as_u64() == Some(0) && body["jobs"].as_array().is_some_and(Vec::is_empty)
}

/// Whether `run` may still be re-run, by when it was created
/// ([`RERUN_WINDOW_SECONDS`]); not where that time cannot be read.
pub(super) fn rerun_window(now: OffsetDateTime, run: &Value) -> bool {
    timestamp(run["created_at"].as_str())
        .is_some_and(|at| (now - at).whole_seconds() <= RERUN_WINDOW_SECONDS)
}

/// A base branch's required checks: its rulesets' (`GET rules/branches/{b}`)
/// and its classic protection's (`GET branches/{b}`, whose `protection` is
/// readable without admin rights). Either may require a check that has never
/// reported, so neither is enough alone. A protected branch whose classic
/// requirements cannot be read is an error, not "nothing required".
pub fn required_checks(rules: &Value, branch: &Value) -> Result<Vec<Value>> {
    let mut required: Vec<Value> = rules
        .as_array()
        .context("rules are not an array")?
        .iter()
        .filter(|r| r["type"] == "required_status_checks")
        .flat_map(|r| nodes(r, "/parameters/required_status_checks"))
        .cloned()
        .collect();
    match branch["protected"].as_bool() {
        Some(false) => return Ok(required),
        Some(true) => {}
        None => bail!("branch protection is unknown"),
    }
    let protection = &branch["protection"];
    if protection["enabled"] == false {
        return Ok(required);
    }
    let classic = &protection["required_status_checks"];
    ensure!(
        protection["enabled"] == true && classic.is_object(),
        "branch protection's required checks are unreadable"
    );
    if classic["enforcement_level"] == "off" {
        return Ok(required);
    }
    // `checks` binds a context to an app (null: any); `contexts` is the older,
    // unbound list of the same names.
    if let Some(checks) = classic["checks"].as_array() {
        required.extend(
            checks
                .iter()
                .map(|c| json!({"context": c["context"], "integration_id": c["app_id"]})),
        );
    } else {
        let contexts = classic["contexts"]
            .as_array()
            .context("branch protection's required checks are unreadable")?;
        required.extend(contexts.iter().map(|c| json!({"context": c})));
    }
    Ok(required)
}

#[derive(Debug, Default, PartialEq)]
pub struct Checks {
    /// Failed check names and their log URLs.
    pub failed: Vec<(String, Option<String>)>,
    pub pending: Vec<String>,
    /// Pending checks that GitHub cancelled without assigning a runner.
    pub runner_timeouts: Vec<String>,
    /// The annotations of the merge-group job that failed this head twice,
    /// where that is one of `failed`.
    pub queue_log: Option<String>,
    /// For a diagnostic round and the stop after it: the failed check read,
    /// its failing step and the end of its annotations; see [`Pass::diagnose`].
    pub diagnosis: Option<String>,
    /// Every check was judged, not only the required ones
    /// ([`classify_all_checks`]): only such a head may be merged directly.
    pub every: bool,
}

impl Checks {
    pub(super) fn pending_decision(&self) -> Decision {
        let reason = if self.runner_timeouts.is_empty() {
            format!("{CHECKS_PENDING}{}", self.pending.join(", "))
        } else {
            format!(
                "checks timed out waiting for a runner: {}",
                self.runner_timeouts.join(", ")
            )
        };
        step("wait", reason).followed(None)
    }

    /// Runner timeouts block merging, but won't produce another CI result on
    /// their own, so they don't delay attribution of another check's failure.
    pub(super) fn still_running(&self) -> bool {
        self.pending.len() > self.runner_timeouts.len()
    }
}

/// The checks that gate a merge. `required` is the base branch's required
/// contexts and integration IDs from [`required_checks`]; GitHub's own `isRequired` is added to it (it is
/// false on drafts, so it is not enough alone). A repository that requires
/// nothing is judged on all its checks.
pub fn classify_checks(pull: &Value, required: &[Value]) -> Checks {
    judge_checks(pull, required, false, None, &BTreeSet::new())
}

/// [`classify_checks`] for a head the poll merges itself: every check on it
/// is judged, required or not, and a required one that has not reported is
/// still pending. A merge queue runs the required checks again before it
/// merges, but a direct merge does not, and a base that requires only some
/// checks would otherwise let a failed one through (cgwalters-forge/actions#79
/// merged with its `egress-policy` job failing).
pub fn classify_all_checks(pull: &Value, required: &[Value]) -> Checks {
    judge_checks(pull, required, true, None, &BTreeSet::new())
}

/// Whether a base branch's rules (`GET rules/branches/{b}`) merge through a
/// merge queue.
pub(super) fn merge_queued(rules: &Value) -> Result<bool> {
    Ok(rules
        .as_array()
        .context("rules are not an array")?
        .iter()
        .any(|r| r["type"] == "merge_queue"))
}

/// The same rollup entries are used to judge checks and attribute failures.
pub(super) fn current_check_contexts(pull: &Value) -> impl Iterator<Item = &Value> {
    let all_runs = nodes(
        pull,
        "/commits/nodes/0/commit/statusCheckRollup/contexts/nodes",
    );
    // A re-run (or a close and reopen) leaves the old run of a check next to
    // the new one; only the newest of each is decided on. A run is the same
    // check only from the same app, workflow and event, so a same-named run
    // another app or workflow posts later, or the push run of a workflow that
    // also runs on pull_request, cannot hide a failure. A run is dropped only
    // for a strictly newer id: without ids both stand, failures included.
    type RunKey<'a> = (&'a str, Option<u64>, Option<u64>, Option<&'a str>);
    fn run_key(c: &Value) -> Option<RunKey<'_>> {
        (c["__typename"] == "CheckRun").then(|| {
            (
                text(c, "/name"),
                c.pointer("/checkSuite/app/databaseId")
                    .and_then(Value::as_u64),
                c.pointer("/checkSuite/workflowRun/workflow/databaseId")
                    .and_then(Value::as_u64),
                c.pointer("/checkSuite/workflowRun/event")
                    .and_then(Value::as_str),
            )
        })
    }
    let id = |c: &Value| c["databaseId"].as_u64();
    let mut newest = BTreeMap::new();
    for c in all_runs {
        if let (Some(key), Some(id)) = (run_key(c), id(c)) {
            let top = newest.entry(key).or_insert(id);
            *top = (*top).max(id);
        }
    }
    all_runs.iter().filter(move |c| {
        !matches!((run_key(c).and_then(|k| newest.get(&k)), id(c)), (Some(top), Some(this)) if *top > this)
    })
}

pub(super) fn judge_checks(
    pull: &Value,
    required: &[Value],
    every: bool,
    timeout: Option<(RedChecks, OffsetDateTime)>,
    runner_timeouts: &BTreeSet<u64>,
) -> Checks {
    // Name, URL, required flag, state, app, and whether it is the review
    // status (a StatusContext; a check run of that name is an ordinary check).
    type Check<'a> = (
        &'a str,
        Option<&'a str>,
        bool,
        &'a str,
        Option<u64>,
        bool,
        bool,
        bool,
    );
    let checks: Vec<Check<'_>> = current_check_contexts(pull)
        .map(|c| {
            let flag = c["isRequired"].as_bool().unwrap_or(false);
            let expired =
                |field: &str| timeout.is_some_and(|(red, now)| red.expired(c[field].as_str(), now));
            if c["__typename"] == "CheckRun" {
                let state = if c["status"] == "COMPLETED" {
                    c["conclusion"].as_str().unwrap_or("")
                } else {
                    "PENDING"
                };
                (
                    text(c, "/name"),
                    c["detailsUrl"].as_str(),
                    flag,
                    state,
                    c.pointer("/checkSuite/app/databaseId")
                        .and_then(Value::as_u64),
                    false,
                    state == "PENDING" && expired("startedAt"),
                    c["databaseId"]
                        .as_u64()
                        .is_some_and(|id| runner_timeouts.contains(&id)),
                )
            } else {
                let name = text(c, "/context");
                let review = name == REVIEW_CONTEXT;
                let state = text(c, "/state");
                (
                    name,
                    c["targetUrl"].as_str(),
                    flag,
                    state,
                    None,
                    review,
                    matches!(state, "PENDING" | "EXPECTED") && expired("createdAt"),
                    false,
                )
            }
        })
        .collect();
    let mut names = required.to_vec();
    let context = |r: &Value| r.as_str().unwrap_or_else(|| text(r, "/context")).to_owned();
    // StatusContext has no app provenance in this query. It cannot satisfy an
    // integration-bound rule; that requirement remains pending rather than
    // falling back to a same-name result from an unknown source.
    let matches = |r: &Value, name: &str, integration: Option<u64>| {
        context(r) == name
            && r.get("integration_id")
                .and_then(Value::as_u64)
                .is_none_or(|id| Some(id) == integration)
    };
    for (name, _, flag, _, integration, _, _, _) in &checks {
        if *flag && !names.iter().any(|r| matches(r, name, *integration)) {
            names.push(json!({"context": name, "integration_id": integration}));
        }
    }
    let all = every || names.is_empty();
    // An optional review status is handled by the operator-approval gate, but
    // an explicitly required status remains an independent merge requirement.
    let relevant = checks
        .iter()
        .filter(|(name, _, _, _, integration, review, _, _)| {
            (all && !review) || names.iter().any(|r| matches(r, name, *integration))
        });
    let mut out = Checks {
        every,
        ..Checks::default()
    };
    for (name, url, _, state, _, _, expired, runner_timeout) in relevant {
        if *runner_timeout {
            out.pending.push((*name).into());
            out.runner_timeouts.push((*name).into());
        } else if FAILED.contains(state) {
            out.failed.push(((*name).into(), url.map(str::to_owned)));
        } else if *expired && let Some((red, _)) = timeout {
            // A pending job has no failure log and cannot be rerun.
            out.failed.push((
                format!("{name} (pending for over {}h)", red.pending_hours()),
                None,
            ));
        } else if !PASSED.contains(state) {
            out.pending.push((*name).into());
        }
    }
    // A required check that has not reported at all is still to come.
    for name in names {
        if !checks
            .iter()
            .any(|(n, _, _, _, integration, _, _, _)| matches(&name, n, *integration))
        {
            out.pending.push(context(&name));
        }
    }
    out
}

/// Whether each of the head's `failed` checks ([`judge_checks`]) is only a
/// failed job of the exact `pull_request_target` review run, by its path,
/// workflow and event in the head's rollup:
/// a check's name, link or title is anyone's to copy. A name some other
/// check failed under too, a status, or a check not in the rollup (such as
/// a merge-group one or a check pending past `redChecks`) is not, and
/// neither is no failure.
pub(super) fn review_failures_only(
    pull: &Value,
    failed: &[(String, Option<String>)],
    run_path: &str,
    workflow: u64,
) -> bool {
    let name = |c: &Value| {
        if c["__typename"] == "CheckRun" {
            text(c, "/name").to_owned()
        } else {
            text(c, "/context").to_owned()
        }
    };
    let failing = |c: &Value| {
        let state = if c["__typename"] != "CheckRun" {
            text(c, "/state")
        } else if c["status"] == "COMPLETED" {
            text(c, "/conclusion")
        } else {
            ""
        };
        FAILED.contains(&state)
    };
    let review = |c: &Value| {
        c["__typename"] == "CheckRun"
            && c["checkSuite"]["workflowRun"]["event"] == REVIEW_EVENT
            && c["checkSuite"]["workflowRun"]["resourcePath"] == run_path
            && c["checkSuite"]["workflowRun"]["workflow"]["databaseId"].as_u64() == Some(workflow)
    };
    if failed.is_empty() {
        return false;
    }
    let rollup: Vec<_> = current_check_contexts(pull)
        .filter(|c| failing(c))
        .collect();
    failed.iter().all(|(failed, _)| {
        let mut same = rollup.iter().copied().filter(|c| name(c) == *failed);
        same.clone().next().is_some() && same.all(review)
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Review {
    Approved,
    ChangesRequested,
    Withheld,
}

/// The verdict on the head: the operator's newest if they gave one, else the
/// review job's newest where `review_run` shows the job submitted it. A review
/// of an older head says nothing of this one.
pub fn review_at_head(pull: &Value, config: &Config, review_run: Option<&Value>) -> Option<Review> {
    head_review(pull, config, review_run).map(|(verdict, _)| verdict)
}

/// [`review_at_head`] with the review's text.
///
/// The review job's verdict is a review by `github-actions[bot]`, told apart
/// by its fixed id ([`ACTIONS_BOT_ID`]), not its login. That identity is
/// shared by every workflow of the repository, including those a branch of
/// the repository adds or changes for its own pull request, which could
/// approve itself, and any of them may edit what another wrote. So it counts
/// only where the caller named the review workflow
/// ([`Config::review_workflow`]), on a pull request from the bot's fork
/// ([`from_fork`]) into a public repository, and where the run its marker
/// names is that workflow's, run from the base repository's own branch on
/// `pull_request_target` for this head while the review was submitted
/// ([`review_run_matches`]). There the pull request's own workflows get a
/// read-only `GITHUB_TOKEN` and cannot review, and the run check keeps out the
/// repository's other workflows, short of those pushed by someone who can
/// write to it. A private
/// repository may send write tokens to fork workflows, which the query cannot
/// see, so there (or where privacy is not known) only the operator counts.
/// The operator outranks it: their change request stands over its approval,
/// and their approval over its change request or withheld approval.
pub(super) fn head_review<'a>(
    pull: &'a Value,
    config: &Config,
    review_run: Option<&Value>,
) -> Option<(Review, &'a str)> {
    head_verdict(pull, config, review_run).map(|(verdict, r)| (verdict, text(r, "/body")))
}

/// [`head_review`] with the review itself.
pub(super) fn head_verdict<'a>(
    pull: &'a Value,
    config: &Config,
    review_run: Option<&Value>,
) -> Verdict<'a> {
    let (operator, job) = verdicts(pull, config);
    operator.or_else(|| job.filter(|(_, r)| review_run_matches(pull, r, review_run, config)))
}

/// Whether the head's verdict was given against its current base: after the
/// newest change of its base, if there was one. A review of a stacked pull
/// request read its change against the branch below it, with that branch's
/// own review workflow, so once it is retargeted that approval says nothing
/// of what merging it into the new base brings (agent-board#133). The review
/// job's run must also have started after the change: one started before ran
/// the old base's workflow, which could wait out the retarget to approve. A
/// change whose time cannot be read is taken to be newer than any review.
pub(super) fn reviewed_on_base(pull: &Value, config: &Config, review_run: Option<&Value>) -> bool {
    let Some(changed) = base_changed(pull) else {
        return true;
    };
    let Some(changed) = changed else {
        return false;
    };
    let after = |at: Option<&str>| timestamp(at).is_some_and(|at| at > changed);
    let operator = verdicts(pull, config).0.is_some();
    head_verdict(pull, config, review_run).is_some_and(|(_, r)| {
        after(r["submittedAt"].as_str())
            && (operator || after(review_run.and_then(|run| run["run_started_at"].as_str())))
    })
}

/// Whether a base is, or was, a stack branch: any `dispatch/` branch other
/// than the default. This reads GitHub's refs, so it is deliberately wider
/// than [`crate::stack::validate_branch`], which bounds workflow inputs.
pub(super) fn stack_base(branch: &str, default: &str) -> bool {
    branch != default && branch.starts_with(crate::stack::STACK_BRANCH_PREFIX)
}

/// Whether `run` was created after the pull request's base last changed
/// ([`base_changed`]); not where either time cannot be read.
pub(super) fn created_since_base(pull: &Value, run: &Value) -> bool {
    match base_changed(pull) {
        None => true,
        Some(changed) => changed
            .zip(timestamp(run["created_at"].as_str()))
            .is_some_and(|(changed, created)| created > changed),
    }
}

/// When the pull request's base last changed: `None` if it never did, and
/// `Some(None)` if a change's time cannot be read. With stack recovery the
/// pull request also carries GitHub's automatic retargets, which
/// `baseChange` leaves out, and force-pushes of a stack base, but not of
/// another; every freshness gate reads them here.
pub(super) fn base_changed(pull: &Value) -> Option<Option<OffsetDateTime>> {
    let changes: Vec<&Value> = nodes(pull, "/baseChange/nodes")
        .last()
        .into_iter()
        .chain(nodes(pull, "/stackChange/nodes"))
        .chain(stack_rewrites(pull))
        .collect();
    if changes.is_empty() {
        return None;
    }
    changes
        .iter()
        .map(|c| timestamp(c["createdAt"].as_str()))
        .collect::<Option<Vec<_>>>()
        .map(|times| times.into_iter().max())
        .or(Some(None))
}

/// The read force-pushes of a stack base, or of a branch GitHub no longer
/// names while the pull request may have had a stack base, oldest first.
pub(super) fn stack_rewrites(pull: &Value) -> impl Iterator<Item = &Value> {
    let default = text(pull, "/baseRepository/defaultBranchRef/name");
    nodes(pull, "/stackRewrite/nodes").iter().filter(move |c| {
        let rewritten = text(c, "/ref/name");
        if rewritten.is_empty() {
            stack_base_until(pull, timestamp(c["createdAt"].as_str()))
        } else {
            stack_base(rewritten, default)
        }
    })
}

/// The branch a stack-recovery retarget event moved the pull request off.
pub(super) fn retarget_from(event: &Value) -> Option<&str> {
    match text(event, "/__typename") {
        "AutomaticBaseChangeSucceededEvent" => Some(text(event, "/oldBase")),
        "BaseRefChangedEvent" => Some(text(event, "/previousRefName")),
        _ => None,
    }
}

/// Whether the pull request may have had a stack base at any time up to
/// `at` (`None`: any time). Only complete retarget history with readable
/// times can rule one out; force-push evidence that does not name its
/// branch rests on it.
pub(super) fn stack_base_until(pull: &Value, at: Option<OffsetDateTime>) -> bool {
    if pull.pointer("/stackChange/pageInfo/hasPreviousPage") != Some(&Value::Bool(false))
        || !pull["stackChange"]["nodes"].is_array()
    {
        return true;
    }
    let default = text(pull, "/baseRepository/defaultBranchRef/name");
    // Each retarget's source was the base from the previous retarget (or
    // the start) until it; the current base has been since the last. A
    // time that cannot be read may be before `at`.
    let mut since = None;
    let mut bases = Vec::new();
    for event in nodes(pull, "/stackChange/nodes") {
        let Some(from) = retarget_from(event) else {
            return true;
        };
        bases.push((from, since));
        since = Some(timestamp(event["createdAt"].as_str()));
    }
    bases.push((text(pull, "/baseRefName"), since));
    bases.into_iter().any(|(base, since)| {
        stack_base(base, default)
            && since
                .flatten()
                .zip(at)
                .is_none_or(|(since, at)| since <= at)
    })
}

/// The run of the review job a pass reads to decide `pull`: the one its marker
/// on the job's newest verdict names, where that verdict could count.
pub fn review_run_id(pull: &Value, config: &Config) -> Option<u64> {
    let base = text(pull, "/baseRepository/nameWithOwner");
    match verdicts(pull, config) {
        (None, Some((_, review))) => {
            cited_run(text(review, "/body")).and_then(|(repo, id)| (repo == base).then_some(id))
        }
        _ => None,
    }
}

/// A verdict and the review that gave it.
pub(super) type Verdict<'a> = Option<(Review, &'a Value)>;

/// A step for a head waiting for its review, and with a review rerun, the
/// run and the pool it ran on where its title names one.
pub(super) type ReviewStep = (Decision, Option<(u64, Option<String>)>);

/// The operator's newest verdict on the head, and the review job's where it
/// may count, before its run is checked.
pub(super) fn verdicts<'a>(pull: &'a Value, config: &Config) -> (Verdict<'a>, Verdict<'a>) {
    let at_head = reviews_at_head(pull);
    // An app's slug may be a user's login too: the type tells them apart.
    (
        newest_verdict(&at_head, |r| operator_review(r, config), false),
        job_can_review(pull, config)
            .then(|| job_verdict(pull))
            .flatten(),
    )
}

pub(super) fn job_can_review(pull: &Value, config: &Config) -> bool {
    config.review_workflow.is_some()
        && from_fork(pull, &config.bot)
        && pull["baseRepository"]["isPrivate"] == false
}

pub(super) fn operator_review(review: &Value, config: &Config) -> bool {
    text(review, "/author/__typename") == "User" && text(review, "/author/login") == config.operator
}

/// The pull request's reviews of its head.
pub(super) fn reviews_at_head(pull: &Value) -> Vec<&Value> {
    let head = text(pull, "/headRefOid");
    nodes(pull, "/reviews/nodes")
        .iter()
        .filter(|r| !head.is_empty() && text(r, "/commit/oid") == head)
        .collect()
}

/// The review job's newest verdict on the head, whether or not it counts
/// ([`verdicts`] says where it may).
pub(super) fn job_verdict(pull: &Value) -> Verdict<'_> {
    newest_verdict(&reviews_at_head(pull), job_review, true)
}

pub(super) fn job_review(review: &Value) -> bool {
    text(review, "/author/__typename") == "Bot"
        && review.pointer("/author/databaseId").and_then(Value::as_u64) == Some(ACTIONS_BOT_ID)
}

/// The repository and id of the run named by the one gh-aw marker in a
/// review's body, as agentic-job's apply writes it:
/// `<!-- gh-aw-agentic-workflow: review, id: N, ..., run: https://github.com/OWNER/REPO/actions/runs/N -->`.
/// More than one names no run: which is the job's own is not known.
pub(crate) fn cited_run(body: &str) -> Option<(&str, u64)> {
    let mut markers = body.match_indices(RUN_MARKER).map(|(at, _)| {
        let rest = &body[at + RUN_MARKER.len()..];
        rest.find("-->").map(|end| &rest[..end])
    });
    let (Some(Some(marker)), None) = (markers.next(), markers.next()) else {
        return None;
    };
    let url = marker
        .split(", ")
        .find_map(|field| field.strip_prefix("run: "))?
        .trim_end();
    let (repo, id) = url
        .strip_prefix("https://github.com/")?
        .split_once("/actions/runs/")?;
    validate_repository(repo).ok()?;
    let digits = !id.is_empty() && id.bytes().all(|c| c.is_ascii_digit());
    Some((repo, id.parse().ok().filter(|_| digits)?))
}

/// Whether `run`, read from the base repository, is the configured review
/// workflow's run that `review` names, started on `pull_request_target` for
/// the head. That event runs the workflow (and what it calls) as the base
/// branch has it, which the pull request cannot change, and gives the head as
/// the run's `head_sha`; a `/review` comment's run gives the default branch's,
/// so it says nothing of which head it read and does not count. The marker is
/// the review's own text, which any workflow can copy, so the review must also
/// have been submitted while that run's latest attempt ran: a copy of a
/// finished run's marker does not count, and an unfinished run is waited for.
/// What this does not rule out is anyone who can push a branch to the base
/// repository: a push workflow can copy the marker while the run runs, and a
/// branch with its own `review.yml` can be made the base of another pull
/// request with this head. They are trusted with the verdict, as is whoever
/// can change what the workflow calls.
pub(super) fn review_run_matches(
    pull: &Value,
    review: &Value,
    run: Option<&Value>,
    config: &Config,
) -> bool {
    // Ordinary intake uses the general dispatch caller, whose title is not
    // proof of a review job. Merge/fix provenance stays on the dedicated
    // review workflow even in a repository selected for ordinary intake.
    review_run_for_workflow(pull, review, run, config, config.review_workflow.as_deref())
}

pub(super) fn review_run_for_workflow(
    pull: &Value,
    review: &Value,
    run: Option<&Value>,
    config: &Config,
    workflow: Option<&str>,
) -> bool {
    check_review_run(pull, review, run, config, workflow).is_ok()
}

fn check_review_run(
    pull: &Value,
    review: &Value,
    run: Option<&Value>,
    config: &Config,
    workflow: Option<&str>,
) -> std::result::Result<(), &'static str> {
    let (repo, id) = cited_run(text(review, "/body")).ok_or("no unambiguous run citation")?;
    if repo != text(pull, "/baseRepository/nameWithOwner") {
        return Err("cited run is not in the base repository");
    }
    let run = run.ok_or("cited run was not read")?;
    if run["id"].as_u64() != Some(id) || !reviews_head_for_workflow(pull, run, config, workflow) {
        return Err("cited run does not match the configured workflow and head");
    }
    if run["status"] != "completed" {
        return Err("cited run is not complete");
    }
    if !within(review, run) {
        return Err("submission is outside the cited run's attempt or timing is missing");
    }
    Ok(())
}

/// Explain an observed review of the head without quoting its body or making
/// additional requests. This does not participate in verdict selection.
pub(super) fn uncounted_head_review(
    pull: &Value,
    run: Option<&Value>,
    config: &Config,
) -> Option<&'static str> {
    let at_head = reviews_at_head(pull);
    if newest_verdict(&at_head, |r| operator_review(r, config), false).is_some() {
        return None;
    }
    if let Some((_, review)) = newest_verdict(&at_head, job_review, true) {
        if !job_can_review(pull, config) {
            return Some("review job is not eligible on this pull request");
        }
        return check_review_run(pull, review, run, config, config.review_workflow.as_deref())
            .err();
    }
    let head = text(pull, "/headRefOid");
    // A declared head can explain a wait, but cannot stand in for GitHub's
    // review commit. Scan only bounded bodies from known review authors.
    let names_head = nodes(pull, "/reviews/nodes").iter().any(|r| {
        let body = text(r, "/body");
        text(r, "/commit/oid") != head
            && (job_review(r) || operator_review(r, config))
            && body.len() <= REVIEW_TEXT_LIMIT
            && body
                .lines()
                .any(|line| reviewed_head_line(line).is_some_and(|(oid, _)| oid == head))
    });
    if names_head {
        Some("review body names this head but GitHub did not attach it to this commit")
    } else {
        (!at_head.is_empty())
            .then_some("no submitted verdict from the operator or configured review job")
    }
}

/// Whether `run`, read from the base repository, is the configured review
/// workflow's run for the pull request's head ([`review_run_matches`]): on
/// `pull_request_target` for the head, or, only with
/// [`PollPolicy::review_pools`], one the pass started ([`Pass::review_start`]).
/// A dispatched run gives the branch it ran from as its `head_sha`, so it
/// must have run from the base repository's default branch (or a tag of its
/// name, which whoever can push the branch can push), and its title must
/// name the pull request and head
/// ([`review_title`]), which the workflow's `run-name` takes from the inputs
/// the pass gave it. Whoever can dispatch it can write to the repository, and
/// is trusted with the verdict as above.
pub(super) fn reviews_head(pull: &Value, run: &Value, config: &Config) -> bool {
    reviews_head_for_workflow(
        pull,
        run,
        config,
        review_workflow(config, text(pull, "/baseRepository/nameWithOwner")),
    )
}

pub(super) fn reviews_head_for_workflow(
    pull: &Value,
    run: &Value,
    config: &Config,
    workflow: Option<&str>,
) -> bool {
    review_head_run(pull, run, workflow, !config.policy.review_pools.is_empty())
}

/// Shared run identity predicate. Write-authorizing callers pass dispatch
/// admission; health only observes already existing dedicated review runs.
pub(crate) fn review_head_run(
    pull: &Value,
    run: &Value,
    workflow: Option<&str>,
    dispatched: bool,
) -> bool {
    let Some(workflow) = workflow else {
        return false;
    };
    let head = text(pull, "/headRefOid");
    let default = text(pull, "/baseRepository/defaultBranchRef/name");
    let for_head = match text(run, "/event") {
        REVIEW_EVENT => text(run, "/head_sha") == head,
        DISPATCH_EVENT => {
            let title = review_title(pull);
            let named = text(run, "/display_title");
            dispatched
                && !default.is_empty()
                && text(run, "/head_branch") == default
                && named.strip_prefix(&title).is_some_and(|pool| {
                    pool.is_empty()
                        || pool
                            .strip_prefix(" (")
                            .and_then(|p| p.strip_suffix(')'))
                            .is_some_and(|p| !p.is_empty() && !p.contains(['(', ')', '\n']))
                })
        }
        _ => false,
    };
    !head.is_empty()
        && for_head
        && text(run, "/repository/full_name") == text(pull, "/baseRepository/nameWithOwner")
        && text(run, "/path") == format!("{WORKFLOWS_DIR}{workflow}")
}

/// `review OWNER/REPO#N HEAD`, the title (`run-name`) of the review job's run
/// that the pass starts for the pull request's head, which the workflow may
/// follow with ` (POOL)`.
pub(super) fn review_title(pull: &Value) -> String {
    format!(
        "{REVIEW} {}#{} {}",
        text(pull, "/baseRepository/nameWithOwner"),
        pull["number"].as_u64().unwrap_or_default(),
        text(pull, "/headRefOid")
    )
}

/// Whether `review` was submitted between the start of `run`'s latest attempt
/// and its last update. A rerun moves the start, so an earlier attempt's review
/// stops counting.
pub(super) fn within(review: &Value, run: &Value) -> bool {
    ran_during(review["submittedAt"].as_str(), run)
}

/// Whether `at` is while `run`'s latest attempt ran; never for a time
/// either side lacks.
pub(super) fn ran_during(at: Option<&str>, run: &Value) -> bool {
    let submitted = timestamp(at);
    let (Some(from), Some(to)) = (
        timestamp(run["run_started_at"].as_str()),
        timestamp(run["updated_at"].as_str()),
    ) else {
        return false;
    };
    submitted.is_some_and(|at| from <= at && at <= to)
}

/// The newest verdict among `reviews` by whom `by` accepts. Only the review
/// job withholds an approval, so only its comment reads as one (`withheld`).
pub(super) fn newest_verdict<'a>(
    reviews: &[&'a Value],
    by: impl Fn(&Value) -> bool,
    withheld: bool,
) -> Verdict<'a> {
    reviews
        .iter()
        .filter(|r| by(r))
        .filter_map(|r| {
            let submitted = OffsetDateTime::parse(text(r, "/submittedAt"), &Rfc3339).ok()?;
            let verdict = match text(r, "/state") {
                "APPROVED" => Some(Review::Approved),
                "CHANGES_REQUESTED" => Some(Review::ChangesRequested),
                "COMMENTED" if withheld && text(r, "/body").lines().next() == Some(WITHHELD) => {
                    Some(Review::Withheld)
                }
                _ => None,
            }?;
            Some((submitted, verdict, *r))
        })
        .max_by_key(|(submitted, _, _)| *submitted)
        .map(|(_, verdict, review)| (verdict, review))
}
