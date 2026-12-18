//! Starting fix rounds, updates and check re-runs.

use super::*;

impl<'a, R: Rest, G: Transport> Pass<'a, R, G> {
    /// Start a fix or continuation run with the caller's workflow, once this
    /// pass holds the claim on the round. The marker goes first: a pass that
    /// dies after it has used the round and cannot start a second run for the
    /// same head.
    ///
    /// A continuation is a fix run in the dispatcher's terms, as that is the
    /// kind that may push to the pull request's branch; its task carries the
    /// checkpoint instead of failures. Its rounds are counted apart, and its
    /// pool may follow the checkpoint's reason ([`Continuation::pools`]).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn start_fix(
        &mut self,
        repo: &str,
        pull: &Value,
        checks: &Checks,
        (marker, read): (&Marker, &[Value]),
        round: u64,
        action: &str,
        review_run: Option<&Value>,
    ) -> Result<String> {
        let continuing = action == "continue";
        // An untested midstream draft's round runs where it can be built and
        // tested, on the runner `continuation.untested` names.
        let midstream = continuing
            && self.config.policy.continuation.untested.is_some()
            && midstream_draft(self.config, pull);
        let mut untested_round = false;
        if let Some(why) = self.dependency_work_hold(repo, pull)? {
            return Ok(format!("not started: {why}"));
        }
        let rebasing = action == "rebase";
        let pools = self
            .apply
            .as_ref()
            .map(|a| &a.pools)
            .or(self.config.policy.preview_fix_pools.as_ref())
            .cloned()
            .context("no fix pools for round")?;
        // After a reset, the counts start again as decide read them.
        let carried = if marker.stopped {
            marker.reset()
        } else {
            marker.clone()
        };
        let checkpoint = if continuing {
            Some(match checkpoint(pull)? {
                Some(at) => at,
                None if self.config.policy.unstall && !undescribed(pull).is_empty() => Checkpoint {
                    reason: "unfinished".into(),
                    done: "The existing branch contains unfinished work.".into(),
                    left: "Finish the issue's scope and write a complete title and description."
                        .into(),
                    next: "Inspect the branch and its issue; finish and test the change.".into(),
                },
                None if midstream => {
                    untested_round = true;
                    Checkpoint {
                        reason: "untested".into(),
                        done: "The branch holds the change its description describes, which says it is unfinished or untested.".into(),
                        left: "Build the change and run the project's own CI steps and tests; fix what fails.".into(),
                        next: "Inspect the branch and its issue; build, test and finish the change.".into(),
                    }
                }
                None => bail!("a continuation without a checkpoint"),
            })
        } else {
            None
        };
        let review = head_review(pull, self.config, review_run);
        let toil = !continuing && toil_only(pull, checks, review);
        let policy = &self.config.policy;
        // A conflict is toil, but its round needs a pool that hands back a
        // rebased series, which not every toil pool does (agent-board#144).
        let toil_pool = if pull["mergeable"] == CONFLICTING && !policy.conflict_fix_pool.is_empty()
        {
            &policy.conflict_fix_pool
        } else {
            &policy.toil_fix_pool
        };
        let after_toil = marker.pool.as_ref().is_some_and(|p| {
            !p.is_empty() && (*p == policy.toil_fix_pool || *p == policy.conflict_fix_pool)
        });
        let rounds = self.config.policy.continuation.rounds;
        // [`PollPolicy::unstall`]'s round past the last, on another pool.
        let refit = continuing && round > rounds;
        let raise = checkpoint.as_ref().filter(|_| !refit).and_then(|at| {
            self.config
                .policy
                .continuation
                .pools
                .get(&at.reason)
                .filter(|_| at.reason != "cap" || !carried.raised)
        });
        let fix_rounds = policy.fix_rounds();
        let diagnostic = !continuing && !rebasing && round > fix_rounds;
        // A rebase is picked for as a first fix round is: the toil pool where
        // one is set, as an approved conflict is toil, else the first pool.
        let pool_round = if rebasing { 1 } else { round };
        // With `pace`, a pool named for the round is still the only one it
        // may take, and the fix pools' turn is whichever has most room.
        let single = |pool: Option<String>| (pool.clone(), pool.into_iter().collect());
        let (pool, candidates): (Option<String>, Vec<String>) = if let Some(raise) = raise {
            single(Some(raise.clone()))
        } else if diagnostic {
            // Decide gives the round only where the pool is set.
            single(Some(self.config.policy.diagnostic_pool.clone()).filter(|p| !p.is_empty()))
        } else if refit {
            // The fix pools but the last round's, unless it is the only one.
            let pools = fix_pools(&pools, self.config);
            let last = marker.pool.as_deref().unwrap_or_default();
            let others: Vec<String> = pools.iter().filter(|p| *p != last).cloned().collect();
            let pools = if others.is_empty() { pools } else { others };
            (pools.first().cloned(), pools)
        } else if !toil_pool.is_empty() && pool_round == 1 && toil {
            single(Some(toil_pool.clone()))
        } else {
            let index = if !continuing && !marker.stopped && after_toil {
                0
            } else {
                pool_round.saturating_sub(1) as usize
            };
            let pools = fix_pools(&pools, self.config);
            (pools.get(index % pools.len().max(1)).cloned(), pools)
        };
        let pool = match self.paced(pool, &candidates) {
            Ok(pool) => pool,
            Err(why) => return Ok(format!("not started: {why}")),
        };
        if self.apply.is_none() {
            if let Err(why) = self.admits() {
                return Ok(format!("not started: {why}"));
            }
            self.dispatched += 1;
            let number = pull["number"].as_u64().unwrap_or_default();
            self.repair_started(repo, number, Some(head_branch(pull)));
            if let Some(pool) = &pool {
                self.rest.preview_pool_start(pool);
            }
            let runner = match &self.config.policy.continuation.untested {
                Some(runner) if untested_round => format!(" runner={runner}"),
                _ => String::new(),
            };
            return Ok(format!(
                "would start {action} round {round} pool={}{runner}",
                pool.as_deref().unwrap_or("default")
            ));
        }
        let apply = self.apply.as_ref().context("not applying")?;
        let (dispatcher, workflow) = (apply.dispatcher, apply.workflow.clone());
        dispatcher.check_request_admission()?;
        let raising = raise.is_some() && checkpoint.as_ref().is_some_and(|at| at.reason == "cap");
        let raised = carried.raised || raising;
        let number = pull["number"]
            .as_u64()
            .context("pull request has no number")?;
        let head = text(pull, "/headRefOid");
        let (name, of) = if refit {
            (
                format!("continuation round {round}"),
                format!(
                    "Fresh continuation round {round}, after {rounds}, for `{}`",
                    short(head)
                ),
            )
        } else if continuing {
            (
                format!("continuation round {round}"),
                format!(
                    "Continuation round {round} of {rounds} for `{}`",
                    short(head)
                ),
            )
        } else if rebasing {
            let rebases = self.config.policy.rebase_rounds;
            (
                format!("rebase round {round}"),
                format!("Rebase round {round} of {rebases} for `{}`", short(head)),
            )
        } else if diagnostic {
            (
                "the diagnostic round".to_owned(),
                format!("Diagnostic round for `{}`", short(head)),
            )
        } else {
            (
                format!("fix round {round}"),
                format!("Fix round {round} of {fix_rounds} for `{}`", short(head)),
            )
        };
        // A stale run may have started since its jobs were read: read them
        // again, and hold where GitHub no longer confirms there are none.
        if let Some(id) = self.stale_fix.take().filter(|id| marker.run == Some(*id)) {
            let url = jobs_probe_url(&self.config.dispatch_repo, id);
            if !self
                .get_url(&url, Value::clone, true)
                .is_ok_and(|(body, next)| next.is_none() && no_jobs(&body))
            {
                return Ok(format!(
                    "not started: stale run {id} may have started since; it holds {name}"
                ));
            }
        }
        let state = json!({"from": claim_from(marker), "round": round, "sha": head});
        let claim = match self.claim(repo, number, marker, read, (state, &of))? {
            Ok(claim) => claim,
            // A claim that won and was never followed by the marker's write:
            // its pass died, and the round may have started a run or not.
            Err((id, at)) if older_than(self.now, at.as_deref(), FIX_RUN_TIMEOUT_SECONDS) => {
                self.needs_human(
                    repo,
                    pull,
                    marker,
                    &format!("{name} was claimed in comment {id} and never recorded"),
                    None,
                )?;
                return Ok(self.human_wait(repo, pull));
            }
            Err((id, _)) => {
                return Ok(format!(
                    "not started: another pass went first with {name}, in comment {id}"
                ));
            }
        };
        // Counted once the round is this pass's to start, whatever follows.
        self.dispatched += 1;
        self.repair_started(repo, number, Some(head_branch(pull)));
        let superseded = marker;
        // A fix round on the head the poll's last fix round started on
        // follows one that pushed nothing ([`next_round`]); a reset, refund
        // or grant has no run on it, so it starts the count again.
        let empty_before = superseded.run.filter(|_| {
            self.config.policy.stop_repeated_empty
                && !continuing
                && !rebasing
                && !diagnostic
                && !superseded.stopped
                && superseded.sha.as_deref() == Some(head)
                && !superseded.continuing
                && !superseded.rebasing
                && !superseded.answering
                && !superseded.diagnosed
                && superseded.comments.is_empty()
        });
        let mut marker = Marker {
            recovery: carried.recovery.clone(),
            id: None,
            rounds: if continuing || rebasing {
                carried.rounds
            } else {
                round
            },
            diagnosed: if continuing || rebasing {
                carried.diagnosed
            } else {
                diagnostic
            },
            sha: Some(head.to_owned()),
            run: None,
            empty_before,
            at: Some(self.now.replace_nanosecond(0)?.format(&Rfc3339)?),
            stopped: false,
            missing_data_run: None,
            reported_run: None,
            pool: pool.clone(),
            queue: marker.queue.clone(),
            continued: if continuing { round } else { carried.continued },
            continued_before_grant: carried.continued_before_grant,
            continuing,
            continued_before: carried.continued_before,
            raised,
            raising,
            comments: Vec::new(),
            pending: Vec::new(),
            answering: false,
            rebased: if rebasing { round } else { carried.rebased },
            rebasing,
            checks_rerun: marker.checks_rerun.clone(),
            checks_runs: marker.checks_runs.clone(),
            checks_recovery: marker.checks_recovery.clone(),
            checks_deferred: marker.checks_deferred.clone(),
            checks_at: marker.checks_at.clone(),
            checks_keys: marker.checks_keys.clone(),
            checks_from: marker.checks_from.clone(),
            review_head: None,
            review_at: None,
        };
        self.mark_claim(
            repo,
            claim,
            &mut marker,
            &format!("{of}: starting."),
            (superseded, read),
        )?;
        let task = match &checkpoint {
            Some(at) => continue_task(repo, pull, at, round, rounds),
            None if rebasing => {
                let approved = matches!(review, Some((Review::Approved, _)));
                rebase_task(
                    repo,
                    pull,
                    approved,
                    round,
                    self.config.policy.rebase_rounds,
                )
            }
            None => {
                let review = match review {
                    Some((Review::ChangesRequested, body)) => Some(body),
                    _ => None,
                };
                fix_task(repo, pull, checks, review, (round, fix_rounds))
            }
        };
        let task = midstream_task(&self.config.policy, repo, task);
        let start = Start {
            issue_repository: None,
            repository: repo,
            item: number,
            kind: "fix",
            brief: &task,
            pool: pool.as_deref(),
            effort: None,
            runner: self
                .config
                .policy
                .continuation
                .untested
                .as_deref()
                .filter(|_| untested_round),
            base: None,
        };
        let run = match self.dispatch(dispatcher, &workflow, &start) {
            Ok(run) => run,
            Err(error) => {
                let why: String = format!("{error:#}").chars().take(200).collect();
                self.needs_human(
                    repo,
                    pull,
                    &marker,
                    &format!("the fix run could not be started ({why})"),
                    None,
                )?;
                return Err(error);
            }
        };
        let Some(run) = run else {
            return Ok("run started".into());
        };
        marker.run = Some(run_number(&run)?);
        self.record_run(repo, &marker, &format!("{of}: [run]({}).", run.url))?;
        Ok(run.url)
    }

    /// The step `decision` names, taken; what it did, or nothing for a step
    /// that is no change (skip, wait).
    pub(super) fn take(
        &mut self,
        repo: &str,
        pull: &Value,
        checks: &Checks,
        (marker, read): (&Marker, &[Value]),
        decision: &Decision,
        review_run: Option<&Value>,
    ) -> Result<Option<String>> {
        let number = pull["number"]
            .as_u64()
            .context("pull request has no number")?;
        // Readiness already made this admission before its final draft read.
        if !matches!(
            decision.action,
            "skip" | "wait" | "refund" | "needs-human" | "ready"
        ) && let Some(why) = self.dependency_work_hold(repo, pull)?
        {
            return Ok(Some(format!("not taken: {why}")));
        }
        let id = pull["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .context("pull request has no id")?;
        let head = text(pull, "/headRefOid");
        // An enqueue whose state the marker already has, as one GitHub refused
        // last pass, is not recorded again.
        let new_queue = marker.stopped || decision.queue != marker.queue;
        let recorded;
        let marker = match &decision.queue {
            Some(queue) => {
                recorded = Marker {
                    queue: Some(queue.clone()),
                    ..marker.clone()
                };
                &recorded
            }
            None => marker,
        };
        match decision.action {
            "ready" => {
                self.mutate(dependencies::READY, json!({"id": id}))?;
                Ok(Some("marked ready for review".into()))
            }
            "merge" => {
                let rules = self.get(&format!(
                    "repos/{repo}/rules/branches/{}",
                    url::form_urlencoded::byte_serialize(text(pull, "/baseRefName").as_bytes())
                        .collect::<String>()
                ))?;
                if merge_queued(&rules)? {
                    // An enqueue is recorded first: a pass that dies after a
                    // re-queue has spent the try, rather than re-queuing for
                    // nothing, and a removal is charged to the head recorded.
                    if let Some(queue) = &decision.queue
                        && new_queue
                    {
                        // After a reset, the rounds start again as decide read them.
                        let mut next = if marker.stopped {
                            Marker {
                                queue: Some(queue.clone()),
                                ..marker.reset()
                            }
                        } else {
                            marker.clone()
                        };
                        self.post_marker(
                            repo,
                            number,
                            &mut next,
                            &format!("Merge queue: {}.", decision.reason),
                            Some(marker),
                        )?;
                    }
                    self.mutate(ENQUEUE, json!({"id": id, "head": head}))?;
                    let base = text(pull, "/baseRefName").to_owned();
                    if let Some((_, entries)) = self.queues.get_mut(&(repo.to_owned(), base)) {
                        entries.push((number, changed(pull)));
                    }
                    self.merged += 1;
                    let done = if pull["autoMergeRequest"].is_object() {
                        "added to the merge queue after auto-merge left it out"
                    } else {
                        "added to the merge queue"
                    };
                    Ok(Some(done.into()))
                } else if pull["autoMergeRequest"].is_object() {
                    Ok(Some(format!("not enqueued: {AUTO_MERGE_QUEUE_REQUIRED}")))
                } else if queue_only(&self.config.policy, repo) {
                    Ok(Some(
                        "not merged: queueOnlyRepository requires a merge queue on the base".into(),
                    ))
                } else if !checks.every {
                    // The queue was removed since the checks were judged on
                    // the required ones alone; the next pass judges them all.
                    Ok(Some(
                        "not merged: the base no longer has a merge queue".into(),
                    ))
                } else if pull["mergeStateStatus"] == BEHIND {
                    // The bot's own, or with `unstall` a `mergeAuthors` one,
                    // which is a skip before it gets here otherwise. The
                    // approval was of the old head and does not carry over.
                    self.update(repo, pull, "not merged: ").map(Some)
                } else {
                    let repo_settings = self.get(&format!("repos/{repo}"))?;
                    let method = [
                        ("allow_rebase_merge", "REBASE"),
                        ("allow_squash_merge", "SQUASH"),
                        ("allow_merge_commit", "MERGE"),
                    ]
                    .into_iter()
                    .find(|(key, _)| repo_settings[*key] == true)
                    .map(|(_, method)| method)
                    .context("no allowed merge method")?;
                    self.mutate(
                        &MERGE.replace("mergeMethod: REBASE", &format!("mergeMethod: {method}")),
                        json!({"id": id, "head": head}),
                    )?;
                    self.merged += 1;
                    self.terminal.insert((repo.to_ascii_lowercase(), number));
                    Ok(Some("merged".into()))
                }
            }
            // A newer marker, written over its claim as every round's is: the
            // next round is claimed from it, not from the one whose claim the
            // refunded round used.
            // The refund is claimed from the marker it gives back, as a round
            // is: two passes that read the same failed run would each post
            // one, and the later, after a round started from the first, would
            // roll that round's marker back and start it a second time.
            "refund" => {
                let round = marker.round_name();
                let of = format!("Refund of {round} for `{}`", short(head));
                let state = json!({"from": claim_from(marker), "refund": round, "sha": head});
                let claim = match self.claim(repo, number, marker, read, (state, &of))? {
                    Ok(claim) => claim,
                    // As for a round: the winner died before its marker.
                    Err((id, at))
                        if older_than(self.now, at.as_deref(), FIX_RUN_TIMEOUT_SECONDS) =>
                    {
                        self.needs_human(
                            repo,
                            pull,
                            marker,
                            &format!("the refund of {round} lost to comment {id}'s claim, which was never recorded"),
                            None,
                        )?;
                        return Ok(Some(self.human_wait(repo, pull)));
                    }
                    Err((id, _)) => {
                        return Ok(Some(format!(
                            "not given back: another pass went first, in comment {id}"
                        )));
                    }
                };
                let mut refunded = marker.refunded();
                self.mark_claim(
                    repo,
                    claim,
                    &mut refunded,
                    &format!("Round given back: {}.", decision.reason),
                    (marker, read),
                )?;
                Ok(Some("round given back".into()))
            }
            "update" => self.update(repo, pull, "not rebased: ").map(Some),
            "needs-human" => {
                let excerpt = checks.diagnosis.as_deref();
                self.stop(
                    repo,
                    pull,
                    marker,
                    (&decision.reason, decision.infrastructure),
                    excerpt,
                )?;
                Ok(Some(
                    if self.config.policy.supervisor_holds
                        && decision.infrastructure.is_some()
                        && self.config.held_in(repo).is_none()
                    {
                        format!("labelled {}", crate::stop::SUPERVISOR_LABEL)
                    } else {
                        self.human_wait(repo, pull)
                    },
                ))
            }
            "triage" => self
                .start_triage(repo, pull, (marker, read), &decision.reason)
                .map(Some),
            "triage-grant" => {
                let (owner, name) = repo.split_once('/').context("triage grant repository")?;
                let current = self.read_pull(owner, name, number)?;
                if current["headRefOid"] != pull["headRefOid"]
                    || !truncated(&current).is_empty()
                    || labelled(&current)
                    || is_held(&current)
                    || review_hold(self.config, &current).is_some()
                {
                    return Ok(Some("not granted: head changed or held".into()));
                }
                if recovery::capped_checkpoint(self.config, &current, marker) {
                    return Ok(Some("not granted: draft is at its continuation cap".into()));
                }
                let state = json!({"from": claim_from(marker), "triage_grant": head});
                let claim = match self.claim(
                    repo,
                    number,
                    marker,
                    read,
                    (state, "Bounded agent triage grant"),
                )? {
                    Ok(claim) => claim,
                    Err((id, _)) => {
                        return Ok(Some(format!(
                            "not granted: already claimed in comment {id}"
                        )));
                    }
                };
                let mut next = recovery::granted(marker);
                self.mark_claim(repo, claim, &mut next, &decision.reason, (marker, read))?;
                Ok(Some("one bounded set of repair rounds granted".into()))
            }
            // The bot's own pull request, so its token may edit it. Not pinned
            // to the head, which an edit cannot be: a push after the read
            // leaves the earlier head's words, which are still a continuation's.
            "retitle" => {
                let (title, body) =
                    head_description(pull).context("the head commit gives no description")?;
                let rest = self.rest;
                self.send(
                    rest,
                    "PATCH",
                    &format!("repos/{repo}/pulls/{number}"),
                    json!({"title": title, "body": body}),
                    0,
                )?;
                Ok(Some("retitled from its head commit".into()))
            }
            action @ ("fix" | "continue" | "rebase") => {
                let round = decision.round.context("a run without a round")?;
                if let Err(why) = self.admits() {
                    return Ok(Some(format!("not started: {why}")));
                }
                self.start_fix(
                    repo,
                    pull,
                    checks,
                    (marker, read),
                    round,
                    action,
                    review_run,
                )
                .map(Some)
            }
            _ => Ok(None),
        }
    }

    /// Rebases `pull`, the bot's or with [`PollPolicy::unstall`] a
    /// `mergeAuthors` one, onto its base, pinned to the head read, once
    /// a pass for each base; the new head waits for its review. `not` starts
    /// the line of one that waits for another pass.
    pub(super) fn update(&mut self, repo: &str, pull: &Value, not: &str) -> Result<String> {
        if let Some(why) =
            self.handover_shared_head(repo, pull["number"].as_u64().unwrap_or_default())
        {
            return Ok(format!("{not}{why}"));
        }
        if let Some(why) = self.dependency_work_hold(repo, pull)? {
            return Ok(format!("{not}{why}"));
        }
        self.update_branch(repo, pull, not)
    }

    /// Take an update after hand-over and dependency admission.
    pub(super) fn update_branch(&mut self, repo: &str, pull: &Value, not: &str) -> Result<String> {
        let id = text(pull, "/id");
        ensure!(!id.is_empty(), "pull request has no id");
        let head = text(pull, "/headRefOid");
        let base = text(pull, "/baseRefName");
        if self
            .updated
            .iter()
            .any(|(r, _)| r.eq_ignore_ascii_case(repo))
        {
            return Ok(format!(
                "{not}behind {base}; another pull request was brought up to date with it this pass, so this one waits"
            ));
        }
        self.updated.insert((repo.to_owned(), base.to_owned()));
        if !pull["autoMergeRequest"].is_null() {
            let settings = self.get(&format!("repos/{repo}"))?;
            if settings["allow_rebase_merge"] == true {
                self.mutate(UPDATE, json!({"id": id, "head": head}))?;
            } else {
                let rest = self.rest;
                self.send(
                    rest,
                    "PUT",
                    &format!("repos/{repo}/pulls/{}/update-branch", pull["number"]),
                    json!({"expected_head_sha": head}),
                    0,
                )?;
            }
        } else {
            self.mutate(UPDATE, json!({"id": id, "head": head}))?;
        }
        Ok(format!(
            "brought up to date with {base}; waits for the review of the new head"
        ))
    }

    /// With [`PollPolicy::rebase_behind`], the [`Self::update`] step for
    /// `pull` where the caller found an eligible operator wait, clean,
    /// and further behind its base than that: otherwise the operator reads
    /// a diff against a base long gone. A midstream draft waits for its
    /// promotion (the update is the bot's own, [`AUTHORED_STEPS`]); any
    /// other wait only in our own space, where the bot maintains.
    ///
    /// This proposes an update; the caller keeps the wait unless the update
    /// passes write admission and is taken (or planned in a preview).
    /// A conflict already takes a rebase round. Reads: one comparison a
    /// candidate, none once its repository had its one update this pass,
    /// and one pull request read past the threshold.
    pub(super) fn stale_for_operator(
        &mut self,
        repo: &str,
        pull: &Value,
        checks: &Checks,
        required: &[Value],
    ) -> Option<Decision> {
        let threshold = self.config.policy.rebase_behind;
        let capped = (self.caps.zip(step_kind("update"))).is_some_and(|(caps, k)| caps.full(k));
        if threshold == 0 || capped {
            return None;
        }
        let number = pull["number"].as_u64()?;
        let head = text(pull, "/headRefOid");
        let base = text(pull, "/baseRefName");
        if !is_harness(pull, self.config)
            || pull.get("autoMergeRequest") != Some(&Value::Null)
            || pull["mergeable"] != "MERGEABLE"
            || head.is_empty()
            || text(pull, "/commits/nodes/0/commit/oid") != head
            || truncated(pull).contains(&"checks")
            || base.is_empty()
            || (self.updated.iter()).any(|(r, _)| r.eq_ignore_ascii_case(repo))
        {
            return None;
        }
        let all_checks;
        let checks = if checks.every {
            checks
        } else {
            // Queue rules can omit non-required checks; this update happens
            // before the queue and must not interrupt those checks either.
            all_checks = self.head_checks(pull, required, false);
            &all_checks
        };
        if !checks.pending.is_empty() || !checks.failed.is_empty() {
            return None;
        }
        let encoded: String = url::form_urlencoded::byte_serialize(base.as_bytes()).collect();
        let (comparison, _) = self
            .get_url(
                &format!("{API_ROOT}repos/{repo}/compare/{encoded}...{head}?per_page=1"),
                |c| json!({"behind_by": c["behind_by"]}),
                false,
            )
            .ok()?;
        let behind = comparison["behind_by"].as_u64()?;
        if behind <= threshold {
            return None;
        }
        // `mergeable` is a merge's answer; a rebase replays each commit.
        let (rest, _) = self
            .get_url(
                &format!("{API_ROOT}repos/{repo}/pulls/{number}"),
                |p| json!({"head": {"sha": p["head"]["sha"]}, "rebaseable": p["rebaseable"]}),
                false,
            )
            .ok()?;
        if rest["head"]["sha"] != head || rest["rebaseable"] != true {
            return None;
        }
        if self.unhanded_publication(repo, number, pull).is_some()
            || !matches!(self.pressure_ahead(repo, pull), Ok(None))
        {
            return None;
        }
        Some(step(
            "update",
            format!(
                "{behind} commits behind {base}, more than rebaseBehind's {threshold}, so it is rebased onto {base} before {} reads it",
                self.config.operator
            ),
        ))
    }

    /// Resolve failed Actions jobs to their runs. Check URLs are untrusted:
    /// only this repository's jobs and runs of this head may be restarted.
    /// Reads are bounded by the already bounded check rollup and pass budget.
    pub(super) fn check_reruns(
        &mut self,
        repo: &str,
        pull: &Value,
        checks: &Checks,
        comments: &[Value],
    ) -> Result<CheckPlan> {
        let head = text(pull, "/headRefOid");
        let mut receipts: Vec<_> = comments
            .iter()
            .filter(|c| text(c, "/user/login") == self.config.bot)
            .filter_map(|c| Some((c["id"].as_u64(), parse_marker(MARKER, text(c, "/body"))?)))
            .filter(|(_, m)| m["checks_rerun"] == head)
            .collect();
        receipts.sort_by_key(|(id, _)| *id);
        let receipts: Vec<_> = receipts.into_iter().map(|(_, m)| m).collect();
        // Older receipts spent the whole head's chance. Never give it back
        // on an upgrade, reset, or return to a previously seen head.
        if receipts.iter().any(|m| nodes(m, "/checks_keys").is_empty()) {
            return Ok(CheckPlan::default());
        }
        let deferred: Option<DeferredReview> = receipts
            .last()
            .and_then(|m| serde_json::from_value(m["checks_deferred"].clone()).ok());
        let mut runs = self.select_check_runs(repo, pull, checks, &receipts, deferred.as_ref())?;
        let mut held = None;
        runs.retain(|_, retry| {
            let Some(review) = &retry.restart else {
                return true;
            };
            let fix = self
                .apply
                .as_ref()
                .map_or(&self.config.policy.rerun_fix_pools, |a| &a.pools)
                .clone();
            // Event review titles come from the PR, not the pool router.
            match self.rerun_pool(None, &fix) {
                Ok(pool) => {
                    retry.pool = pool;
                    true
                }
                Err(why) => {
                    held = Some((review.clone(), why));
                    false
                }
            }
        });
        Ok(CheckPlan { runs, held })
    }

    fn select_check_runs(
        &mut self,
        repo: &str,
        pull: &Value,
        checks: &Checks,
        receipts: &[Value],
        deferred: Option<&DeferredReview>,
    ) -> Result<BTreeMap<u64, CheckRerun>> {
        let head = text(pull, "/headRefOid");
        let mut runs: BTreeMap<u64, CheckRerun> = BTreeMap::new();
        let mut run_data = BTreeMap::new();
        // Resolve the split receipt's jobs first. If a spent check then vetoes
        // the batch, only these independently revalidated keys may survive.
        let mut jobs: Vec<_> = checks
            .failed
            .iter()
            .filter_map(|(name, url)| {
                let id = job_id(repo, url.as_deref()?)?;
                Some((deferred.is_some_and(|r| r.jobs.contains(&id)), name, id))
            })
            .collect();
        if deferred.is_some() {
            jobs.sort_by_key(|(recorded, _, _)| !recorded);
        }
        let mut deferred_keys = BTreeSet::new();
        let mut spent = false;
        for (recorded, name, id) in jobs {
            if spent && !recorded {
                break;
            }
            let job = match self.get(&format!("repos/{repo}/actions/jobs/{id}")) {
                Err(e) if deferred.is_some() && e.is::<crate::github::NotFound>() => continue,
                result => result?,
            };
            let Some(run) = job["run_id"].as_u64().filter(|id| *id > 0) else {
                continue;
            };
            let data = match run_data.entry(run) {
                MapEntry::Occupied(entry) => entry.into_mut(),
                MapEntry::Vacant(entry) => {
                    entry.insert(self.get(&format!("repos/{repo}/actions/runs/{run}"))?)
                }
            };
            let Some(workflow) = data["workflow_id"].as_u64().filter(|id| *id > 0) else {
                continue;
            };
            let event = text(data, "/event");
            if event.is_empty() {
                continue;
            }
            // A fresh run ID or another workflow with a same-named job must
            // not renew this check's chance or spend another check's chance.
            // Keep the identity lossless, but safe inside the marker's HTML
            // comment, including names containing its `} -->` delimiter.
            let key = json!([workflow, event, name])
                .to_string()
                .replace('<', "\\u003c")
                .replace('>', "\\u003e");
            let matching: Vec<_> = receipts
                .iter()
                .filter(|m| nodes(m, "/checks_keys").contains(&json!(key)))
                .collect();
            let eligible = text(data, "/repository/full_name") == repo
                && text(data, "/head_sha") == head
                && data["status"] == "completed"
                && data["conclusion"] == RERUN_CONCLUSION
                && rerun_window(self.now, data);
            let first = data["run_attempt"] == 1;
            // Attempt 2 can fail at registration, changing the check shown
            // in the rollup. Read the agent's outcome for the run, not just
            // the currently failing check.
            let recoverable = data["run_attempt"] == 2
                && matching
                    .iter()
                    .all(|m| nodes(m, "/checks_runs").contains(&json!(run)))
                && !receipts
                    .iter()
                    .any(|m| nodes(m, "/checks_recovery").contains(&json!(run)));
            // History and publication evidence govern only a full restart,
            // not the ordinary failed-job retry on attempt 1.
            let restart = eligible
                && (recoverable
                    || (first && matching.is_empty() && review_starts::review_agent_failed(&job)))
                && self.review_run_can_restart(repo, pull, data, run)
                && self.check_review_restart_allowed(repo, pull, run, data, receipts)?
                && if first {
                    self.unpublished_review_attempt(repo, run, 1)?.is_some()
                } else {
                    self.rerun_before_agent(repo, run)?
                };
            let recovery = restart && recoverable;
            if !matching.is_empty() && !recovery {
                // Recovery was decided for the run, not just this check.
                // Let the fix/stop proceed without depending on later jobs.
                spent = true;
                continue;
            }
            if eligible && (first || recovery) {
                let retry = runs.entry(run).or_default();
                if restart {
                    if recorded
                        && deferred
                            .is_some_and(|r| r.run == run && data["run_attempt"] == r.attempt)
                    {
                        deferred_keys.insert(key.clone());
                    }
                    retry
                        .restart
                        .get_or_insert_with(|| DeferredReview {
                            run,
                            attempt: if first { 1 } else { 2 },
                            jobs: BTreeSet::new(),
                        })
                        .jobs
                        .insert(id);
                }
                retry.checks.insert(key, plain(name));
            }
        }
        if spent {
            runs.retain(|run, retry| {
                retry.checks.retain(|key, _| deferred_keys.contains(key));
                deferred.is_some_and(|r| r.run == *run) && !retry.checks.is_empty()
            });
        }
        Ok(runs)
    }

    /// Dedicated review reruns and failed checks share one full restart per
    /// head. Without complete history, don't upgrade a failed-job retry.
    fn check_review_restart_allowed(
        &mut self,
        repo: &str,
        pull: &Value,
        id: u64,
        run: &Value,
        receipts: &[Value],
    ) -> Result<bool> {
        let history = match self.review_head_runs(repo, pull) {
            Ok(Some((history, true))) => history,
            Ok(_) => return Ok(false),
            Err(error) if reads::optional_run_evidence(&error) => return Ok(false),
            Err(error) => return Err(error),
        };
        Ok(history.first().is_some_and(|r| {
            r["id"].as_u64() == Some(id) && r["run_attempt"] == run["run_attempt"]
        }) && !history.iter().skip(1).any(|r| {
            reviews_head(pull, r, self.config)
                && (r["run_attempt"] != 1
                    || receipts
                        .iter()
                        .any(|m| nodes(m, "/checks_runs").contains(&r["id"])))
        }))
    }

    /// Reconcile the durable reservation, not the possibly stale check rollup.
    /// A missing request/claim is never retried: after a bounded grace period
    /// it is handed to a person. A completed failed second attempt may be fixed.
    pub(super) fn check_retry_wait(
        &mut self,
        repo: &str,
        head: &str,
        comments: &[Value],
        checks: &Checks,
    ) -> Result<Option<Decision>> {
        let from = format!("check-rerun:{head}");
        let reserved: Vec<String> = comments
            .iter()
            .filter(|c| text(c, "/user/login") == self.config.bot)
            .filter_map(|c| parse_marker(MARKER, text(c, "/body")))
            .filter(|m| m["checks_rerun"] == head)
            .map(|m| m["checks_from"].as_str().unwrap_or(&from).to_owned())
            .collect();
        let orphan = comments
            .iter()
            .filter(|c| text(c, "/user/login") == self.config.bot)
            .filter_map(|c| parse_marker(CLAIM, text(c, "/body")))
            .filter_map(|c| c["from"].as_str().map(str::to_owned))
            .filter(|claim| !reserved.contains(claim) && (claim != &from || reserved.is_empty()))
            .find(|claim| claim == &from || claim.starts_with(&format!("{from}:")))
            .and_then(|from| earliest_claim(comments, &self.config.bot, &from));
        let receipt = comments
            .iter()
            .filter(|c| text(c, "/user/login") == self.config.bot)
            .filter(|c| {
                parse_marker(MARKER, text(c, "/body")).is_some_and(|m| m["checks_rerun"] == head)
            })
            .max_by_key(|c| c["id"].as_u64())
            .and_then(|c| parse_marker(MARKER, text(c, "/body")));
        let age = |at: Option<&str>| timestamp(at).map(|at| (self.now - at).whole_seconds());
        if orphan.is_some() || receipt.is_none() {
            return Ok(orphan.map(|(_, at)| {
                if age(at.as_deref()).is_some_and(|age| age < CHECK_RERUN_START_SECONDS) {
                    step("wait", CLAIM_AWAITING).followed(timestamp(at.as_deref()))
                } else {
                    step(
                        "needs-human",
                        "check rerun claim was interrupted; inspect the runs before retrying",
                    )
                }
            }));
        }
        let Some(receipt) = receipt else {
            return Ok(None);
        };
        let runs: Vec<u64> = receipt["checks_runs"]
            .as_array()
            .map(|runs| runs.iter().filter_map(Value::as_u64).collect())
            .unwrap_or_default();
        if runs.is_empty() {
            // Legacy receipts have no progress evidence. Do not retry or infer
            // a second failure from the original check rollup.
            return Ok(Some(step(
                "needs-human",
                "check rerun receipt has no run IDs; inspect the runs",
            )));
        }
        let elapsed = age(receipt["checks_at"].as_str());
        let mut waiting = false;
        let mut active = false;
        let mut unstarted = false;
        let mut failed = false;
        let mut stale = false;
        for run in runs {
            stale |= checks.failed.iter().any(|(_, url)| {
                url.as_deref().is_some_and(|url| {
                    url.starts_with(&format!(
                        "https://github.com/{repo}/actions/runs/{run}/job/"
                    ))
                })
            });
            let data = self.get(&format!("repos/{repo}/actions/runs/{run}"))?;
            if text(&data, "/repository/full_name") != repo || text(&data, "/head_sha") != head {
                return Ok(Some(step(
                    "needs-human",
                    "check rerun no longer matches its repository and head",
                )));
            }
            let expected = if nodes(&receipt, "/checks_recovery").contains(&json!(run)) {
                3
            } else {
                2
            };
            if data["run_attempt"].as_u64().unwrap_or(0) < expected {
                unstarted = true;
                waiting = true;
            } else if data["status"] != "completed" {
                waiting = true;
                active |= run_active(&data);
            } else if data["conclusion"] != "success" {
                failed = true;
            }
        }
        // The run API may show success before replacement check contexts appear.
        waiting |= !failed && stale;
        if !waiting {
            return Ok(None);
        }
        let limit = if unstarted {
            CHECK_RERUN_START_SECONDS
        } else {
            RERUN_WINDOW_SECONDS
        };
        Ok(Some(if elapsed.is_some_and(|age| age < limit) {
            step("wait", RERUN_UNFINISHED)
                .follow_run(active, timestamp(receipt["checks_at"].as_str()))
        } else {
            step(
                "needs-human",
                "reserved check rerun did not finish within its recovery window; inspect the runs",
            )
        }))
    }

    /// Record before restarting: an interruption or ambiguous POST must not
    /// buy another rerun. The existing claim fences overlapping passes too.
    pub(super) fn rerun_checks(
        &mut self,
        repo: &str,
        pull: &Value,
        marker: &Marker,
        read: &[Value],
        plan: &CheckPlan,
    ) -> Result<String> {
        let runs = &plan.runs;
        let number = pull["number"]
            .as_u64()
            .context("pull request has no number")?;
        let head = text(pull, "/headRefOid");
        // Fence on the marker we decided from, not the selected runs: two
        // overlapping passes may see different failed-check rollups.
        let from = format!("check-rerun:{head}:{}", claim_from(marker));
        let claim = match self.claim(
            repo,
            number,
            marker,
            read,
            (json!({"from": from}), CHECK_RERUN),
        )? {
            Ok(claim) => claim,
            Err((id, _)) => {
                return Ok(format!(
                    "not re-run: another pass claimed it in comment {id}"
                ));
            }
        };
        let mut recorded = Marker {
            checks_rerun: Some(head.to_owned()),
            checks_runs: runs.keys().copied().collect(),
            checks_recovery: runs
                .iter()
                .filter_map(|(&id, retry)| {
                    retry
                        .restart
                        .as_ref()
                        .filter(|r| r.attempt == 2)
                        .map(|_| id)
                })
                .collect(),
            checks_at: Some(self.now.format(&Rfc3339)?),
            checks_keys: runs
                .values()
                .flat_map(|retry| retry.checks.keys().cloned())
                .collect(),
            checks_from: Some(from),
            checks_deferred: plan.held.as_ref().map(|(review, _)| review.clone()),
            ..marker.clone()
        };
        self.mark_claim(
            repo,
            claim,
            &mut recorded,
            "Failed checks: one rerun reserved for these checks on this head.",
            (marker, read),
        )?;
        let rest = self.rest;
        for (run, retry) in runs {
            self.send_with_pool(
                rest,
                "POST",
                &format!(
                    "repos/{repo}/actions/runs/{run}/{}",
                    retry.jobs().endpoint()
                ),
                json!({}),
                0,
                retry.pool.as_deref(),
            )?;
        }
        Ok(RE_RUN.into())
    }
}
