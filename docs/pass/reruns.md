# Reruns

> This text is LLM generated.

To avoid enabling failed agent/review recovery and stacked-retarget branch
updates merely to retry CI, set `pr.checkReruns: true` (absent or `false` is
off). It enables only the existing pre-fix failed-check retry and its recovery
wait below, within the same receipts, one retry per head/check and write caps.
It does not enable review-job, fix/rebase/continuation, triage or implement
reruns, or stacked-retarget updates. A completed second check failure follows
the normal fix/stop path. Legacy `reruns: true` retains all its effects,
including check retries even when `pr.checkReruns` is absent or false. Neither
setting classifies infrastructure failures or starts fresh CI. Forgejo refuses
`pr.checkReruns`, like the other stage 2 options.

A run that failed for a reason outside the work waited for a person: a
review job failed during a usage outage left a green pull request at review
required for three hours, and two failed triage runs waited 17 hours for the
operator's “Rerun failed jobs” (agent-board#396). With `reruns: true` (off
unless set), the pass asks GitHub to run a failed run's failed jobs once
more (`POST …/actions/runs/ID/rerun-failed-jobs`): the same run, inputs and
event. The review job's rerun below runs all its jobs once more instead
(`POST …/actions/runs/ID/rerun`), so its registration job mints a fresh
single-use key (#1296); a required-check retry of a review run reruns only
its failed jobs, so it does not replay a successful review or its
publication. It does not tell an outage from the agent's own failure, so it
does this once, on the run's first attempt (`run_attempt` 1). For agent and review
runs a second failure is a person's; the attempt number on the forge records
their rerun. Required-check reruns also record the head in the PR's
`tracker-poll` marker, as described below. Only
a run created in the last day, and so ended in it, is re-run: switching
`reruns` on re-runs no old failure, a refused rerun (`-> not re-run: GitHub
HTTP status 403: …`, such as for a run too old) is not asked for again after
that day, and the workflow a rerun runs, as its first event had it, is at
most a day old. A run created earlier that failed only now, after waiting for
a runner, is a person's. A second failure is a person's at any age.
An agent run is re-run only on the conclusion `failure`: cancelling a run is
how a person stops one. The review job, which pushes nothing, is re-run when
cancelled too.

* **Review job, stage 2.** For the bot's pull request from its fork whose
  head waits with no verdict (`wait: no approving review of the head yet`),
  the pass reads the newest ten `pr.reviewWorkflow` runs on
  `pull_request_target` for the head, one request. Where the newest failed,
  no review at the head cites it, and it was created after the base last
  changed (re-run, an older one would run the old base's workflow), it is
  re-run as the bot:
  `review rerun OWNER/REPO#N SHA: the review job's run URL ended (failure)
  with no review of the head, so all its jobs run once more -> re-run`.
  That is a write step within `--max-writes`, paced as a fix round on the fix
  pools (`-> not re-run: why`). Once a head: where any run read was re-run
  already, it is `needs-human: the review job's run URL ended (failure) again
  after a rerun, …`, and where ten were read, so that an older one re-run may
  have been left out, `needs-human: … which has more runs than the 10 read
  for an earlier rerun; …`. A repository whose runs read answers 404 has no
  such workflow: the head waits for the operator's review, and the pass says
  `OWNER/REPO: no WORKFLOW workflow (404), so only the operator's review
  counts` once, with no error (agent-board#1088). A misnamed
  `pr.reviewWorkflow` reads the same. With `pr.reviewPools` it takes the runs the
  pass started instead, and is a dispatch within `--max-dispatch` and
  `wip` ([reviews](reviews.md#reviews)).
* **Required checks, stage 2 (agent-board#413).** Before spending a fix round
  or stopping the bot's pull request from its fork, rerun the Actions runs
  named by its failed checks once per head and check (workflow ID, event and
  name; [receipt and recovery details](../poll.md#failed-checks-before-fix-rounds)). This uses the existing failed-check
  selection: with a merge queue, required checks (or all checks where none
  are required); without a merge queue, all checks, including optional ones. Each
  job URL must be in the PR's repository; the job's run must be completed with
  `failure`, on attempt 1, created in the last day and for the current head in
  that repository. Distinct runs are rerun once, using the bot's token, with
  reads bounded by the existing check-rollup and pass request limits. An
  operator answer, stack operation, explicit queue stop or running fix round
  is not displaced.
  `check rerun OWNER/REPO#N SHA: failed jobs ci (run ID) at head SHA, … -> re-run`
  logs the jobs and head. The claim, marker and rerun requests together are
  one write step within `--max-writes`, not a fix round or agent dispatch.
  The marker records `checks_rerun: SHA`, selected `checks_runs` IDs, `checks_keys` identities and the
  reservation time `checks_at` **before** the rerun requests, so an
  interrupted pass or refused request cannot buy another retry; authenticated
  older markers also prevent a reset, fresh run ID or return to that head buying one
  for the same check. Legacy head-only receipts reserve the whole head.
  Subsequent polls read those runs: stale attempt 1 results and in-progress
  retries wait rather than spending a fix round or stopping. A completed
  second failure spends a fix round or stops as before; successful retries
  wait for the check rollup to catch up, then use the normal approval and
  merge gates. A request still on attempt 1 after ten minutes, or an orphaned
  claim older than ten minutes (or without a readable time), stops for a
  person without repeating the POST. In-progress retries and stale rollups
  stop after a day from reservation. Legacy receipts without run IDs also
  need a person. A new head gets its own chance.
* **Fix, rebase and continuation rounds, stage 2.** A round whose run failed
  and pushed no new head is re-run with the dispatch token that started it,
  paced on the round's pool and within the fix bounds, before the poll would
  label it `needs-human`:
  `run rerun OWNER/REPO#N SHA: fix round 1's run URL ended (failure) and
  pushed no new head for SHA, so its failed jobs run once more (why) ->
  re-run`. That is a dispatch within `--max-dispatch` and `wip`, so it
  takes a WIP slot from stages 3 and 4. A round a broker outage
  failed is still given back first; one that failed again is counted and the
  next round starts while the budget has room, as any
  [failed round](../poll.md#failed-rounds-count-1294) is, and the last one is
  `needs-human` (`… ended (failure) again after a rerun …`).
* **Triage and implement runs, stage 4.** Stage 4 lists the caller
  workflow's runs created in the last day that failed, the newest page (one
  request). A candidate with no person's hold or run in
  flight, whose newest plan's dispatch record names one of them, gets
  `run rerun OWNER/REPO#N: its implement run URL ended (failure), so its
  failed jobs run once more pool=P run=URL` in its turn, checked as a start
  of its plan is now: the plan's item in a work repository and not held,
  the overlap check, a WIP slot, the pool its run's title names under the
  rule of [scheduling](../pass.md#scheduling), `--max-dispatch`, the recheck of the
  candidate and the plan's item, and with `leases` a lease taken at the
  request and bound to the run once GitHub accepts it. A triage plan's run
  is re-run only where the plan is the candidate's own; any other plan's, a
  stacked plan's, whose base may have moved, and a batch's extra's are held
  for a person (`needs-operator`). A refused rerun holds it (`other`, `…;
  its rerun was refused: HTTP 403: …`). One that failed again holds the
  candidate for that day (`needs-operator`, `hold OWNER/REPO#N: its
  implement run URL ended (failure) again after a rerun, so it waits for a
  person`); after that it is held or followed up as before. An epic's
  planning run keeps stage 3's own retry.

`reruns` also lets a stacked pull request go on once the one below it merged
and it was retargeted: an approval from before its base changed does not
merge it, and where GitHub reports its head behind the new base
(`mergeStateStatus` `BEHIND`, which it does where the base requires branches
to be up to date), stage 2 rebases it onto the base (`update: approved before its base
became main; …, so it is rebased onto main -> brought up to date with
main; …`, one write step, one pull request a base each pass), whose push asks
the review job for a review against the new base. A conflict is a rebase or
fix round as before; a head not behind still goes to `needs-human`.

## Unstall

misctool's review job failed on every run for weeks, for want of the
repository variables its wrapper needs, and five pull requests waited
for a review that could not post; misctool was not in `follow`, so the
pass never saw them. Approved pull requests sat unmerged, and drafts were
held for the operator after one failed continuation (agent-board#666).
`pr.unstall: true` (off unless set) closes those gaps, each where a pull
request would otherwise wait with nothing to say so:

- The configuration is refused unless every `workRepositories` entry is in
  `follow` (case-insensitively), so a repository runs open pull requests
  in is never one whose pull requests nobody merges, fixes or surfaces.
- The review job's failed run is re-run once as with `reruns` (the review
  job bullet [above](#reruns), and with `pr.reviewPools` its runs the pass
  started), without the rest of `reruns`. A failed run too old to re-run,
  which `reruns` leaves to wait, is a stop instead: `needs-human: the
  review job's run URL ended (failure) with no review of SHA, too long ago
  to re-run; re-run or review it`. A second failure is a stop as before, so
  the label puts it on the needs-you list.
- A `mergeAuthors` pull request from a branch of its base repository
  (not a fork, which the bot cannot push to) that is approved, green and
  behind a base that requires it up to date is rebased onto it as the
  bot's own is ([the poll](../poll.md#configuration)), rather than left to its
  author. The rebase rewrites the author's commits, and Dependabot stops
  rebasing a pull request someone else pushed to. The new head needs the
  operator's approval again before it merges. An
  approved, clean pull request is merged or queued in the same pass as
  before.
- A draft whose continuation rounds are used up, or whose continuation
  ended without moving its head, gets one fresh continuation round on a
  fix pool other than the last round's (any fix pool where there is only
  one, paced as a fix round is), before `needs-human`: `continue: … , so
  a fresh continuation round on another pool`. It counts as the round
  after the last, so it is given once until a person resets the rounds; a
  `continuation.rounds` of 0 gets none, and a draft with no checkpoint, or
  an unreadable one, still goes to `needs-human`. A continuation run that
  failed early also takes this round, numbered after the last, so the
  rounds it skipped are not given afterwards; its pool is a fix pool, not
  the checkpoint reason's `continuation.pools` entry.

It adds no new kind of write: re-runs, branch updates and continuation
rounds keep their claims, `--max-dispatch`, `--max-writes`, the fix
bounds and pacing. Forgejo refuses it, as the other stage 2 options.

## Stalled auto-merge

The pass leaves a pull request with auto-merge on to GitHub (`skip: auto-merge
already on`). Approved, green pull requests on a base that requires a merge
queue have still sat outside the queue until someone enqueued them by hand, and
that plain skip could not tell them apart from one whose auto-merge was just
enabled. After auto-merge has been on for 30 minutes, and the head has gone
that long without a new commit (by its committer date) or review, a pull
request with no queue entry on a base that requires a merge queue is checked
against the gates the pass would use to merge it: not a draft, approved at the
head, no operator-path, `noMerge` or ownership hold, required checks green and
not `BEHIND` or `DIRTY`. If it passes, the skip says so:

    OWNER/REPO#N SHA skip: auto-merge on 95m but not queued: head SHA, mergeStateStatus CLEAN, last removed from the merge queue: FAILED_CHECKS at SHA; the base requires a merge queue

The removal clause appears only for a removal since auto-merge was enabled.
The line shows only on a pass that reads the pull request: with
`changeSweepHours`, an unchanged one waits for a sweep pass. A pull request
that `pr.recoverAutoMergeQueue` can recover is enqueued instead of reported.
Whether the queue is required comes from the base rules the pass already read
for its checks, so this costs no request. A followed repository whose pull
request walk the request share cut off before it began gets `OWNER/REPO skip:
deferred, not reached this pass` (with `actionFirst`, the read-only upstream
listing gets none). Between
the two lines, the run log shows whether the pass never reached a pull request
or reached it and left it to GitHub.

This diagnostic writes nothing and needs no setting. The pass does not
re-enqueue or toggle auto-merge here. Only `pr.recoverAutoMergeQueue`
([queue-only admission](../poll.md#queue-only-repository-admission)) enqueues,
and only where it already applied. A bounded re-enqueue under `pr.unstall` is a
separate follow-up, and it needs a captured occurrence of this line as evidence.
