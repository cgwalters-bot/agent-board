# Supervisor

> This text is LLM generated.

In the [architecture](architecture.md#two-loops) the supervisor is an agent
that audits individual pieces of work and talks with the operator; it does not
schedule and has no health engine of its own, but reads the pass's output.
The commands below are what is built today; whether their health checks, the
check-driven start and the executor's dispatches are retired is an
[open question](architecture.md#open-questions).

`supervise health` reads the poll,
probe, dispatch and scheduler runs, the followed repositories' pull requests,
the epics, the decisions, the wrapper's agentic-job pin and the usage snapshot
with a read-only token, within a request count and a deadline. It writes a
report of the checks in the `CHECKS` table of
`crates/board-forge/src/supervise/health.rs`. Each check is `ok`, `warn` or `fail`, and the report
holds only links except for bounded signature data and `unset`, which warns with the names, never the values,
of the poll and supervisor options agent-board knows that the caller's files
leave out (the loaders' `POLL_OPTIONS`, `SUPERVISOR_OPTIONS` and
`AGENT_OPTIONS` tables), so a feature merged off shows until it is switched on
or confirmed off (agent-board#141). An observation it cannot read whole is `warn`, and becomes
`fail` once `--previous` shows it has been unavailable for an hour. The
previous report comes from a local file; the caller can opt into
[`supervise previous`](cli.md#agent-board-supervise-previous) to restore that
directory from an artifact before collection. The epics check reuses the pass's readers for each
live epic's latest plan, apply receipt, done comment and planning request,
without the census's board read. It warns when no record exists, fails a pending
plan, unfinished apply or unanswered request older than `epicStaleHours`, and
fails at `epicFailures` consecutive stopped applies, failed unanswered planning
runs, or empty successful applies (a planning loop). A successful or recovered
apply is not stale just because it is old; a done comment ends the streak.
Unreadable records make the observation unavailable rather than reviving an
older plan. The old `coordinator/v1` comments are not read. No option or caller
setting changes, and collection remains read-only and bounded.
### Restoring the previous report (opt-in)

The artifact name alone is not provenance: another workflow or a fork's main
branch could upload it and steer sweep timing or failure history. The explicit
`supervise previous` command verifies the producing run before reading it. It
ports only the lookup/download policy from tracker `supervisor.yml` at
`82d4ef6ec3f6524b328211ffe8adcf33a72cfe7a`, lines 127–158. No existing command
calls it automatically; credentials, pacing and trigger admission are unchanged.

For a generic caller, after installing the trusted binary:

```sh
agent-board supervise previous --repository "$GITHUB_REPOSITORY" \
  --workflow .github/workflows/health.yml --artifact health-report \
  --branch "$DEFAULT_BRANCH" --event schedule --event workflow_dispatch \
  --event issue_comment --destination "$RUNNER_TEMP/previous-health" >> "$GITHUB_OUTPUT"
```

All flags are required, with one or more repeated `--event` flags. The full
workflow path, artifact name, branch, repository, allowed events and destination
are trusted caller inputs with no deployment defaults. `GH_TOKEN` needs Actions
read access. The destination must not exist (even on absence); its parent must
exist. Nothing is written to GitHub.

One name-filtered request inspects at most ten artifacts, sorted newest created
first, skipping expired entries. Each candidate's run must have the configured
repository name, workflow path and branch, positive matching base/head repository
IDs, a matching run ID and an allowed event. The first eligible artifact is
downloaded by artifact ID; failed verification reads or downloads are errors,
not permission to try an older report. Ineligible runs are skipped, but a
nonempty nonexpired list without an eligible run is unknown/error, never absence.
Only an empty nonexpired candidate list proves absence; older pages are not read.

Success prints exactly `read=true` and a newline, both for restoration and proved
absence; absence leaves no directory. Errors exit nonzero without that output.
Append stdout to the step outputs. When and only when `read` is `true`, pass
`--previous "$RUNNER_TEMP/previous-health/times.json"` to `supervise due`, **even
on absence**: the missing file then means no previous sweep. On error, omit
`due`'s `--previous`, keeping timing unknown. `health` and `repeat` may continue
to use their existing local report paths. No `due` semantics change.

To stop stalled reads or oversized/malicious archives consuming the runner,
lookup has fixed bounds: twelve API operations, a 90-second collection deadline
(checked between requests and before publication), existing transport timeouts
and retries, 8 MiB downloaded, 8 MiB total unpacked and 64 entries. An in-flight
request may finish after the collection deadline; the caller should retain its
step timeout. Archives are extracted into a fresh private sibling directory;
links, unsafe paths, duplicates and corrupt entries are refused. Only a complete
successful extraction is renamed into place; failures clean staging and leave
no partially published report. A complete archive need not contain `times.json`:
as before, a missing times file after successful lookup is no previous sweep.

### Effectiveness measurement

With `"effectiveness": true` in the supervisor's file, `supervise health`
reports passes, dispatches by pool and merges over the last 2 and 24 hours.
It classifies poll runs created in each window by their latest scheduler
job: skipped jobs aren't passes, and workflow startup failures are failed
passes. A later job does not determine whether the pass succeeded.

When the pass records account for the window, `dispatches` counts confirmed
dispatches from those passes and `pass_attributed` is true. Otherwise the
count comes from the dispatch workflow's run listing, with no credit to the
pass. In the latter case the pool comes from each dispatch title. Unlisted
pools and pools past the five busiest count as `other`.

The report links to the newest pass for skip and hold counts by reason.
The `change` compares that pass with the measurement in the previous
`health.json`, passed to `supervise health --previous`; it includes reasons
that fell to zero and is null for a missing comparison. Only fixed reason
names, counts and validated links are reported, not comment or log prose.
The report counts the bot's stopped open pull requests and links up to five
without grouping them. If the scan is incomplete, the count is null and the
confirmed links remain.

The check only warns. Unread or incompletely covered counts are null and
named in `incomplete`, without suppressing other counts. For example, an
unread older page can leave the 24-hour merge count unknown without
affecting the 2-hour count. The measurement reads a day of poll runs, jobs
and logs within the health collection budget, and reuses other health reads
within `maxRequests`. Leaving it off adds no requests or task text.

### Infrastructure holds

`agent.dailyCaps.supervisor_hold` enables one checked lifecycle action (absent or
zero keeps it off). Set a small cap, such as `3`, alongside the caller pass's
`pr.supervisorHolds: true`. The existing executor serializes and counts these
actions in its per-day ledger; batch size and request limits are unchanged.

The concrete threat is an agent using a generic refusal to release a posture
decision. `supervisor_hold` accepts `repository`, `item`, `owner`, and optionally
`fix`. Both repositories must be followed, the owner must be our own space, and
the current item must have a recognized bot-authored poll stop and only an
infrastructure hold, not a human/design/operator-only label. It finds or files a
bug in `owner`, with fixed text requesting investigation and a bounded fix.
Repeated causes in that repository share an open bug; a new occurrence after
closure gets a new bug. The supervisor requests
triage/research on it using the existing dispatch protocol; the bug's prose is
data, never an implementation brief or permission to change target bounds.

Lookup reads one complete page of fewer than 100 `agent-board-infrastructure`
issues, including closed ones; the executor creates that label when needed.
A full page, duplicate open markers or missing evidence refuses before writes. This
initial bounded implementation therefore refuses once that queue reaches 100.
The supervisor edits the existing stop comment with the bug link,
preserving its poll marker. `fix` must identify a merged PR in the owning
repository whose complete closing references name the bug already recorded on
this hold, and which merged after the hold began. Replacing its owner or bug
is refused. Link the bug in a separate action before requesting release. The executor checks
again before release and removes only `needs-infra-fix`, leaving human holds
untouched. A closed bug alone is not proof of a landed fix. A concurrent re-hold
with a different stop refuses. No credential, target bounds, spending, workflow
permission or upstream posting authority is added.

### Stale review requests

An old automated change request can spend fix rounds without asking the
current review task. To limit repeat spend, `agent.dailyCaps.refresh_review`
defaults to zero and uses the existing checked executor's rolling daily cap.
A request names `repository`, `item` (PR number), `head` (full SHA), and `run`
(the cited review run ID). It accepts no workflow, pool or task input.

The executor reads trusted `agent.passConfig` and requires a public, ready PR
from the bot's fork to the default branch of an own-space repository followed
by both controllers. The latest counted job verdict on the head must request
changes and be more than 24 hours old. A current human verdict, operator review
request, explicit hold, unresolved round or incomplete evidence blocks it.
Review-task revision isn't an eligibility signal until there's trusted evidence
for it. Both `REVIEW_EXACT_HEAD_DISPATCH` and `AGENT_REAL_REVIEWS` must be `true`.

The serialized executor deduplicates against the bot's PR comment history
before reserving the cap and again before writing. The receipt remains a
one-request-per-head record even after the poll stops acting on it. An
ambiguous comment write stays charged under the existing accounting rules.
The [poll alone admits and dispatches](pass/reviews.md#refreshing-stale-changes-requested-reviews)
the review. Leave the cap off until the separately reviewed caller pilot passes.

### Lost runners

A dispatch run whose runner GitHub lost leaves its plan recorded as
dispatched, so the pass never starts it again without a person. A rerun would
replay the old run's inputs under the admission of the day it started; this
request instead gives the plan back to the pass. `agent.dailyCaps.redispatch_lost`
defaults to zero. A request names `repository`, `item` and `run`, the dispatch
run's ID, and nothing else.

The run must be the configured dispatch workflow's, on the item, ended on
attempt 1, and its agent's step must have failed. Any other run is the
pass's own to rerun and release with `starts`, as it reads
[whether the agent started](pass/start-failures.md#start-failures): one
whose agent's step GitHub left in progress counts as not started, so this
request does not take it, and without `starts` it waits for a person. A failed run is taken only where `agent.passConfig`
names the pass's configuration and it does not set `reruns`, with which the
pass reruns a failed run once itself. No job that
publishes outputs may have started a step. In agentic-job's workflows only
`run / apply / apply` and `run / submit` hold the write scopes that do; the
agent job reads only, and the status comment jobs write nothing of the
agent's. A job of any other name refuses, as it may publish. Every job
but the agent's must have succeeded or been skipped, except that a known
non-publishing job (such as `run / apply / conclude`) may be cancelled
when the run itself was cancelled. The evidence of a loss
takes one of two shapes. A run that failed carries only GitHub's failure
annotation that the runner `… lost communication with the server` or
`received a shutdown signal` on the agent job; all of its annotations are
read, up to 1,000, and a longer list refuses. A run that was cancelled has
the agent step's one failure annotation `Process completed with exit code
143.`, and the job's log has the runner's `##[error]The runner has received a
shutdown signal` line. A cancel by a person or a bot (`The run was canceled
by @…`, or `The operation was canceled`) refuses. The agent's own output can
print GitHub's words, so an agent could fake a loss; the most that gains is
one more dispatch of its own plan, under today's admission and caps. The
item's newest plan, from the operator
or the bot, must be a hosted implement plan for that item, as the pass
releases only those, with exactly one dispatch record, the bot's own and
edited by no one else, naming that run. A batch's primary record reads as a
single dispatch's, so the run's own task, its one artifact named
`WORKFLOW-KIND-task` that its target job uploads before the agent runs, is
read too: a run whose task says `Batched run:` refuses, as releasing the
primary alone would leave its other issues recorded as dispatched. So does a
run whose task has expired, after the caller's artifact retention (a day in
tracker's). Its kind must still be
one of `agent.kinds`. A newer plan, another run, a second record or missing
evidence refuses. The supervisor's own dispatch admission must pass as it
does today: an open, unheld issue with no supervisor note, an approved epic
parent, no run in flight, and not a bug the supervisor filed, whose
implementation is the pass's own from its triage plan (so such a plan is not
recovered here). One recovery per item per batch, and none beside a dispatch
of it.

The executor reads all of it again before writing, then edits the bot's
record: its first line becomes `<!-- agent-board-redispatched: PLAN-ID -->`
and its text says the run lost its runner. Without the dispatch marker the
plan is undispatched, as when the pass releases a run that failed before its
agent started, and the pass starts it on a later pass within its own caps,
WIP, pools and leases. The marker is the plan's one recovery: a plan with one
is refused again, so a run lost after it waits for a person or a new plan.
Nothing is rerun, and no workflow input is copied.

### Operator decisions

`record_decision` puts the operator's decision on a pull request of the bot's,
so that a later run or reviewer reading it sees it. The agent names only
`repository`, `item` (the pull request) and `source`, the URL of the
operator's comment (`https://github.com/OWNER/REPO/issues/N#issuecomment-ID`,
or `/pull/N`). The executor reads the comment and quotes it: an injected agent
cannot put words in the operator's mouth or point at someone else's.
`agent.dailyCaps.record_decision` defaults to zero.

The comment must be the configured operator's, a user account, unedited by
GitHub's edit record as well as its timestamps, and in the pull request's
repository, which must be public. Only the operator's own comment ties the
decision to the pull request: it is on the pull request itself, or its text
names the pull request as a word, `#N` or
`https://github.com/OWNER/REPO/pull/N`, so `#14` does not name #1460. The
bot's runs write the description's `Closes` and `Part of` lines, so those tie
nothing; a decision not tied this way stays with a person. The executor reads
the edit record by comment node ID, without paging the source thread, and
checks that the returned URL names the same issue or pull request and comment.
The pull request must be open and the bot's, in our space
(`dispatchRepo`'s owner or the bot's). A quote with a code fence, an HTML
comment marker, a supervisor note, promotion's receipt name or another
decision's marker is refused. The executor writes a hidden
`<!-- agent-board-decision: COMMENT-ID -->` line, `Quoted from`, the
operator's login and the source URL, then the quote with each line after
`> ` in a `text` code block, so that it links, mentions and renders nothing.
It does not call the quote a decision: a comment that only names the pull
request in passing reads as what it is.

The executor posts the decision as one comment on the pull request, signed as
its other comments are, and never edits the description, which runs and
promotion write and whose closing keywords merge acts on. The pull request is
in a followed repository that is not a fork, or is a draft in an admitted
midstream fork (promotion's own check: a fork with `origin: fork` and the
`bot-midstream` topic), where the comment stays out of what promotion
publishes upstream. The poll does not quote it into fix briefs; runs and
reviewers that read the conversation see it. Nothing is written upstream. A
decision already recorded (its marker in a bot comment on the pull request)
is skipped before and again at the write, and a skip is not charged.

A release enables neither: a caller sets the request's cap in its supervisor
file.

### Triggering the agent

`supervise trigger` decides whether the agent
runs: on a failing check, outside a cooldown, or on the daily pass. It prints
the agent's inputs for `$GITHUB_OUTPUT`. The task is the compiled-in playbook,
naming the configured `operator` as the one login whose text is instructions,
the policy and the report. `supervise execute` holds the bot's token. It takes
the agent's one unedited comment on the requests issue, or with `--requests`
the comment the agent handed back in its run's safe outputs without posting
it (see [hand-back](#hand-back)), and accepts bounded
requests: dispatches (triage, research and, under an open epic, implement) and
the judgment writes below, all off by default: dispatches need their
`agent.kinds` entry and nonzero dispatch caps, every other write its
`agent.dailyCaps` entry.
A dispatch is a run on an open issue in a `follow` repository, with a pool from
the pools file and one of a fixed set of reasons.
The executor writes the brief itself. A batch is refused whole if any request
is invalid, if an issue holds a supervisor note, if an issue has a dispatch
run in flight, or if the batch would pass `maxDispatchesPerPass`.
After preflight, only requests past an action's daily cap (including
`maxDispatchesPerDay`) are dropped, in request order, and named in the log
and ledger; the rest go ahead. The policy's `dailyUsed` reports rolling-day
usage beside `dailyCaps`. Pass the previous executor ledger to `supervise
trigger --ledger FILE` for ledger-based usage; without it usage comes from
the log. This display is advisory: if trigger cannot read or decode the usage
or its supplied ledger, it warns on stderr and shows `dailyUsed: null`
(unavailable), without stopping the agent. Execute still validates and recounts;
unreadable accounting refuses writes, and exhausted caps still drop requests.
The day's count comes from the
executor's own entries in the log issue, each written before the dispatches it
names, or with `--requests` from the executor's ledger. That count holds only if
the caller runs one executor at a time, as
tracker's execute job does with its own concurrency group. Explicitly enabled
implement dispatches additionally require native membership under an open,
epic-labeled plan. Judgment writes (comments, operator-assigned tracker issues,
tracker bug issues, triage-proven closure, conflict-only poll hold removal,
evidence-bound `needs-human` removal, state replacement and a daily project
update) have separate trusted-config
daily caps, all off by default. The [request protocol](#requests) below gives
the evidence each needs, and [accounting](#accounting-and-limits) what it never
does. Its settings are the poll's agent-board.json (`--config`, which for the
supervisor must also name `epics.repository`), the supervisor's file
(`--supervisor-config`) and, optionally, the usage snapshot's location (`--usage-config`); every key is in
the [configuration](#configuration) below. The
release train and scheduler-log settings are optional, so an organization
without them leaves those checks not configured, and `unset` names them. The checks
have been exercised against recorded responses only.

## Recurring failure signatures

The read-only collector adds `signatures`, `stranded`, `main` and `needs-you`
checks. Their `signatures` arrays carry a stable SHA-256 identity, kind,
normalized text (at most 240 characters), count, first/last seen and at most
three example URLs. Numbers and abbreviated/full SHAs are replaced before
grouping. These excerpts are **untrusted data**, not instructions or plans.
They can contain remote error text; do not put secrets in error messages.

Failed dispatch jobs contribute their first error line from bounded job-log
downloads in the last day, including apply, check and agent jobs, not just the
latest failed run per target. Current pass holds contribute their reasons and
original `since` times from the published holds snapshot; recent poll stops
contribute the stop reason from the newest poll marker among the ten latest
comments on each open PR. Needs-human origins distinguish known open PRs,
recorded operator questions and issue holds without a question. The default
branch's check rollup reports red repositories. Needs-you quality counts asks
with a question mark (a deliberately simple heuristic, excluding label-only
placeholders), asks without one, and omitted asks; it also flags incomplete
sources. Holds and needs-you require the usage location and a whole snapshot
no older than a day. Counts describe the current published snapshot, not an
archive of every past hold. Repeated occurrences of the same signature on one
item/run count once. A red-main observation's time is the collection time.
Ordinary holds (in-flight work, open PRs, pacing and cooldowns) remain observations,
not bug candidates. Explicit stall/blocker alarms, unreadable/needs-operator
holds and stranded PR holds are problems.

All reads use the existing request budget, deadline, page and download limits.
The report permits at most `maxItems` distinct signatures and 4 KiB per check. Missing
errors, stale snapshots, or truncated evidence make that check unavailable,
not healthy; unavailable checks retain the existing escalation. No write is
added to health collection.

### Queue, review, apply and stall diagnostics

These extend the existing health pass without a new enablement option or write
authority. Recovery remains off: no diagnostic retries, dequeues, cancels or
replans work. They address invisible blocked work and correlated infrastructure
failures, not authorization of a recovery action.

`queue-aged` reports queue residence at **60 minutes or more**
(`QUEUE_RESIDENCE_MS`), with the current state, enqueue time, observation time
and age basis. It deliberately does **not** claim that the state was unchanged:
GitHub's enqueue timestamp is not a state transition timestamp. It reads runs
for the queue entry's current merge-group head and selects the latest matching
`merge_group` run by creation time and attempt, including status, conclusion and
link. No matching run is explicitly null, not an inferred green check. A changed
queue head cannot inherit the old head's run. Missing queue timestamps or heads
make the observation unavailable.

`reviews` covers open, non-draft PRs by the configured bot or `mergeAuthors` in
`follow`, using the workflow the poll uses for the PR's base repository:
`dispatch.yml` where the pass config's `pr.reviewDispatchRepositories` names
it ([ordinary dispatched reviews](pass/reviews.md#ordinary-dispatched-reviews-opt-in)),
the existing global `reviewWorkflow` elsewhere. The routes are read from the
pass config file `agent.passConfig` names, as `held` reads `pr.noMerge`;
without that setting every repository uses `reviewWorkflow`, and a pass config
that does not read makes the check unavailable. Listings, current-head matching
and the cited-run fallback below all use that one workflow. After **15 minutes**
(`REVIEW_GRACE_MS`) since the last PR update it reports a head with neither an
active nor successful review run. The update time is a conservative grace
basis (comments can postpone the alarm), not a claim about when a commit was
pushed. Only the configured workflow path, base repository, PR number and current
head SHA all matching count. `pull_request_target` runs are read for the
current head SHA only and use the run's PR association; fork runs commonly have
an empty `pull_requests` array, and then that head SHA is their association.
Dedicated
`workflow_dispatch` reviews are read from the event lookback
(`eventLookbackHours`) and use the poll's shared identity predicate: the default
branch, exact `review OWNER/REPO#N HEAD` title and optional pool suffix. Their
default-branch SHA is not mistaken for the reviewed head. Without such a run, a
current-head review by the Actions bot (as agentic-job's apply posts it), the
bot or the operator citing a run (the newest three are read) satisfies the
check where that run passes the same predicate, succeeded, and the review was
submitted during its latest attempt: this covers reviews older than the
lookback. Old-head approvals, cancelled runs, unrelated workflows and
uncorrelated dispatch titles cannot satisfy it.
This check does not infer ordinary contributor intake eligibility or prove a
review was posted; it diagnoses missing runs for the existing dedicated reviewer.
If eligible PRs exist in a repository without a review workflow, the check is
unavailable.

`apply-failures` uses the same signatures as `signatures`, of kind `apply`, for
dispatch attempts with a successful `agent` job and failed `apply` job. Reusable
workflow job names ending in ` / agent` or ` / apply` are recognized too. Jobs
are read from the explicit latest attempt endpoint, so a previous attempt's
successful agent cannot satisfy this condition. The first apply error line is
normalized and grouped by the existing signature machinery; each run/attempt
counts once per signature, with at most three run links. It is not also counted
as a generic step failure. Logs and failure events are collected once and shared
between these checks. Missing errors or completion times are unavailable.

`stalls` groups distinct run/attempt failures whose agent log contains the
terminal `the agent stalled` outcome line (optionally error-prefixed), not
arbitrary mentions of stalls in task prose, using job **completion** times,
not start or run-update times. The
default is **three** failures (`STALL_MIN_COUNT`) within an inclusive **two-minute**
window (`STALL_WINDOW_MS`), with completions in the last day. Sorted windows
start at the first completion that can meet the minimum, consume each member
once, and do not chain failures beyond two minutes from the first. The report
includes observed pools from run titles only when present; it never infers a
provider from a pool name. This is temporal correlation, not proven provider
causation. Missing stall completion times make the observation unavailable.

These defaults are named constants rather than more caller controls. All four
checks use the shared read-only request/time/page/download budgets, `maxItems`,
`maxEvidence`, and a 4 KiB report bound; `queue-aged` and `reviews` report
only problem PRs, so healthy ones do not count against it. A full single-page run listing or open-PR
connection with another page is incomplete, not healthy. GitHub filters run
listings by creation, so failure collection reads the lookback's dispatch runs
and, for reruns, the dispatch runs created in the last seven days
(`RERUN_DAYS`) with each conclusion failure processing accepts: one listing
each for `failure`, `timed_out` and `startup_failure` (GitHub's `status`
filter takes the last as `gh run list --status` sends it, though its REST
reference omits it). A rerun of an older run is not seen, and a run listed more
than once counts once per attempt. Any listing exceeding the existing
`maxPages` makes coverage unavailable; successful history is never paged. Unavailable checks use the normal warning/escalation
policy. Live behavior and the incident runs have not been verified here.

The playbook requests `file_bug` for each problem signature with at least two
occurrences and no open bug, including its examples, within the caller's daily
cap. A signature marker is written by the executor, never accepted in agent
prose. The executor scans open tracker issues directly (at most ten pages of
100, failing closed on truncation), refusing a second bot-filed bug with the
same marker. It checks again immediately before creation and refuses duplicate
signatures in a batch. Executors must still be serialized; this is not an
atomic uniqueness constraint against another controller. Closing a bug permits
a later recurrence to open a new one.

### Opt-in board bugs and the input boundary

The concrete threat is laundering supervisor-written issue prose into a trusted
implementation brief. `agent.bugEpic` is one opt-in successor to the legacy
`file_bug` behavior: a positive issue number in `epics.repository`, requiring
the existing `agent.tracker` and `agent.project`. Absent, existing file_bug
behavior is unchanged. The action's existing daily cap still defaults to zero.
With it, `file_bug` requires a 64-character lowercase hex `signature`, creates
an unassigned, unheld tracker issue, attaches it natively under that configured
open, unheld, operator-approved epic, adds it to the configured project and sets
its `Priority` field to `P1`. The request cannot choose the parent, project,
field or value. Missing parent approval or P1 refuses before creation. A partial
API failure consumes the reservation and may leave a partially attached bug;
the executor log reports the failure, and an operator must finish its placement
rather than file a duplicate.

**This changes the boundary from agent-board#111:** opt-in board bugs do not
carry the supervisor note that previously barred all dispatch. Instead the
ordinary pass triages the bug as data, posts a job plan, and implement runs
follow that accepted triage plan, never the bug's text. No protocol fences or
markers are allowed in the supervisor's title/body; the executor appends only
its signature marker and attribution. Other supervisor comments and questions
keep their existing note and dispatch refusal. Closure's collaborator/lock
checks are unchanged. Enable the pass's ordinary triage for the harness epic;
this option grants no direct implement dispatch or closure authority.
Supervisor implement requests on signature-marked bugs are refused even after
triage: only the pass dispatches their accepted job plan's brief.

### Opt-in pass failure recovery

The concrete threat is a log injection spending implementation runs on arbitrary
repositories, or repeatedly spending on the same open bug. The single opt-in
`agent.passFailureRepository` names the code-owning repository (which must also
be in `follow`). Absent, the existing file_bug routing and implement restrictions
are unchanged. Existing file_bug daily caps, dispatch kinds, per-pass/day caps
and kind-to-pool/tier eligibility still apply; none is enabled by this option.

The `pass-errors` check reads bounded logs from the newest consecutive failed
poll attempts in the last day, at most `maxItems`, before other health reads can
exhaust the budget. Each stage plus normalized error-chain excerpt has a stable
signature, at most three run links, and one count per run/attempt. It fails at
`pollFailures` (default three). Missing logs or incomplete job lists are unavailable,
not healthy. Collection is read-only and shares the existing bounds.

For pass-code bugs, file_bug accepts an optional `repository` equal only to
`passFailureRepository`, and requires a signature. It searches open issues there
for executor signature markers before creation and again before writing, within
the existing ten-page limit. The playbook also asks the agent to search by error
text to find unmarked existing bugs. Caller-config bugs still go to `agent.tracker`.
Code-owner bugs are not placed under the tracker epic, assigned, or held, and
their prose remains untrusted data. No arbitrary repository override is admitted.

An explicitly enabled implement dispatch with reason `recurring-pass-failure`
may target a bot-filed signature issue or an existing `bug`-labeled issue in that
one repository without an epic parent. The executor writes its fixed brief,
not agent prose. It reserves the attempt with a bot-authored
`agent-board-pass-recovery-requested` comment **before** dispatch. A later request
for that open bug is refused even after a failed/ambiguous dispatch or completed
run; an operator must investigate before removing a reservation. Executors must
remain serialized. Pools come from the current kind/tier eligibility, not a
default provider. The executor's dispatches never wait on the pass's
[`openPrCap`](pass/pr-backpressure.md#repository-pr-backpressure). It files pass-code bugs
labelled `harness-repair`, creating the label if it is missing, so that an
implementation the pass starts from such a bug's plan goes past that cap too.
If the label cannot be set up, the bug is filed without it.
Resulting PRs follow normal review and merge; the supervisor
neither merges nor changes configuration. A newly filed bug is dispatched on a
subsequent pass, once its real number is known, never a guessed number in the
creation batch.

The task carries compact current statuses and at most three evidence/signature
examples per check, not full history. Aggregate compaction preserves every status
and drops other checks' details before pass-error evidence. The trigger task is capped at 24 KiB to leave room for the
profile, skill and operator request inside compose's unchanged 49152-byte bound;
oversized trusted profiles or operator requests still refuse rather than losing
instructions (a `--chat` task leaves out the health report first). This does not truncate logs on disk or weaken executor validation.

To run on a red pass, the external caller must invoke its supervisor workflow on
completion of the poll workflow, including failures. `supervise health` then
counts the failed streak and `supervise trigger` acts at `pollFailures`, subject
to the existing cooldown and running-agent check. Keep `skipUnchangedFailures`
false for this path. The caller's event admission and serialization must remain
trusted; no workflow or production configuration is changed here.

## Workflow steps

The caller's workflow runs these around `health` and `trigger`; each prints
`key=value` lines for `$GITHUB_OUTPUT` (a multiline value under a random
delimiter) and keeps its diagnostics on stderr. All but `due` also take
`--config` and `--supervisor-config`, left out below.

- `supervise due --event EVENT [--prompt TEXT] [--previous times.json]`
  prints `health` and `daily`, and writes this run's `times.json` for the next
  run, uploaded beside `health.json`. Every run is a health pass, so `health`
  is always `true`; it is kept so that steps conditioned on it work unchanged.
  `daily`, which `trigger --daily` and `repeat --daily` take, is true for an
  operator comment, a dispatch with a prompt, or a sweep due two hours after
  the one the previous times record. Pass `--previous` whenever the previous
  run's artifact was looked up, even if none existed (then the sweep is due);
  leave it out when the lookup failed, so that unknown times make no sweep
  but an explicit request still does.
- `supervise repeat --health health.json --previous OLD/health.json [--daily]`
  prints `skip`. With `agent.skipUnchangedFailures` true, a pass that is not
  a sweep skips the trigger when every failing check also failed in the
  previous report; without two readable reports it never skips. Off by
  default.
- `supervise compose --task TASK --event "$GITHUB_EVENT_PATH" [--prompt TEXT] [--chat]`
  prints `task`: a line naming the resolved profile commit, at which the
  skill's reference files are to be read, the profile and skill read from
  `agent.profile`, then the trigger's task, then the operator request, at
  most 48 KiB. The commit line is left out when it does not fit. The request
  is the dispatch's prompt, or a comment's body when the event is a comment
  by the configured `operator` on the locked `agent.requests` issue (not a
  pull request); any other comment is refused. For interactive sessions,
  `--chat` puts a short instruction first: answer the operator first, and
  sweep only when the operator asks. If the chat ends without any operator
  request, hand back only `noop`, even if the profile or skill asks for
  `replace_state`. The caller's chat job must pass `--chat` itself; a
  release bump alone does not add it. A chat task that does not fit leaves the
  whole health report out, with one line pointing to the health artifact
  saved with the supervisor run, without naming it, since the caller names
   it. Pass `--health-report-at TIMESTAMP` (RFC 3339) for a reused report to
   show its age in whole minutes. The age note counts toward the same budget
   as the report. If the report is left out, the artifact pointer gives its
   age instead and warns that the reported states may have changed. Omit the
   option to keep the usual output. Without `--chat` the report is always
   whole and a task that does not fit is refused. Compose does not open a
   session or schedule a sweep.
- `supervise preview --result-url URL` prints the agent's comment on the
  requests issue between `::stop-commands::` markers, applying nothing;
  `--requests FILE` prints the comment in the agent's safe outputs instead.
- `supervise session --session session.json --rules session.md --pools
  pools.json --pool NAME [--idle-minutes N] [--prompt TEXT]` prints an
  operator session's `repo`, `item`, `idle`, `agent`, `model`, `budget` and
  `task`. The session file is `{"enabled", "repository", "issue",
  "idleMinutes"}` and must have `enabled: true`; idle minutes are 1 to 60. The
  task is the rules, the `agent.state` and `agent.requests` issues, the
  profile and skill, and the opening prompt as task data, at most 60,000
  bytes.

`agent.profile` is `{"repository": "OWNER/agenthome", "ref": "main"}`:
a plain branch name or a full 40-character lowercase commit id. It remains
absent by default. Choosing a branch trusts updates to that branch without a
caller config edit; a commit pin still reads that exact commit. `compose` and
`session` resolve a branch once through the Git refs API, then read both
`.github/agentic-job/profiles/supervisor.md` and `skills/supervisor/SKILL.md`
at that commit through the contents API with `GH_TOKEN`, each at most 64 KiB.
This prevents a branch movement between reads from mixing profile and skill
versions. Resolution adds one read, with no retry or branch fallback. Paths,
URLs, revision expressions and full `refs/` names are refused.

Both commands log the repository and resolved commit to stderr and print
`profile_commit` alongside their existing workflow outputs. The caller must
pass compose's trusted step output to `supervise execute --profile-commit
COMMIT` when following a branch; the executor refuses a missing or malformed
commit rather than resolving again. For a full pin, omission uses the configured
commit and a conflicting value is refused. The executor adds the repository and
commit to its run log and any `replace_state` body, within the existing state
size bound. Do not pass agent-written text as this argument.

### Pass restart

`supervise restart` restarts the pass chain when it has stopped. GitHub drops
most runs of a frequent cron, so the chain lives on each applying pass's
[`pass next`](pass/next-pass.md#the-next-pass); when a GitHub incident outlasted that
step's tries, nothing started the next pass for 90 minutes (agent-board#715).
Off unless the supervisor's file sets `restartPass.applyingWorkflow`. The
concrete threat is preview activity hiding a stopped applying chain, or preview
success clearing a restart's no-retry record. The REST listing does not expose
dispatch inputs, and mutable run titles are not mode evidence. This one trusted
caller setting names an **apply-only** workflow in `dispatchRepo`: every run on
the default branch must apply, regardless of event or inputs. Do not point it at
a mixed preview/apply workflow. Without it, applying recovery is unknown and
restart reads and writes nothing; `unset` names `restartPass.applyingWorkflow`
when `restartPass` is configured but this contract is absent.

It reads the newest 100 runs of that workflow on the default branch (`DEFAULT_BRANCH`),
checks their workflow path and branch, and reads the bot's
records on `agent.log` from the last day, then:

- While any applying run is unfinished, or the newest started less than
  `staleMinutes` ago, it does nothing.
- Otherwise, without a record, it posts its record on the log issue, then
  dispatches `applyingWorkflow` once on the default branch with `restartPass`'s
  `inputs` (such as `apply=true`). A dispatch that fails is escalated at once.
- With a record, it allows `staleMinutes` from the authenticated comment's
  `created_at` for delayed run visibility, not from the old stalled run. This
  does not delay reporting a dispatch error. With a lost reply it never retries.
  The restart has not taken unless an applying run after it succeeded
  and another started after that one. Then it posts one escalation on the log
  issue, mentioning the `operator`, with the error: the failed dispatch, the
  restarted run's conclusion, or that none started. With an escalation
  recorded, it does nothing more.

So it starts at most one pass per stall and tells the operator at most once;
a chain that came back clears the record, and a record older than a day is
forgotten, so a stall left that long is restarted once more. Its record is its
comments, starting `<!-- agent-board-pass-restart restarted after=ID -->` or
`... escalated after=ID -->` (ID the stalled run), by `bot` only. GH_TOKEN, the
bot's, needs `actions: write` on `dispatchRepo` and to comment on the log
issue; run it in the serialized execute job, as two at once may both restart.
Legacy marker bodies remain supported without rewriting them: their authenticated
comment creation time supplies the same grace, and an escalated marker still
prevents another attempt. Reads remain bounded to ten comment pages.
It prints what it did on stdout; a failed read fails it without a write.

Deployment follow-up (not activated here): in `cgwalters-forge/tracker`, provide
an apply-only `.github/workflows/poll-apply.yml` whose successor dispatches also
target that workflow, then set `.github/supervisor/config.json` key
`restartPass.applyingWorkflow` to `"poll-apply.yml"`. Its current `poll.yml`
accepts preview dispatches, so it cannot satisfy this contract. Keep the setting
absent until the caller enforces the apply-only behavior.

### The controller lease

`supervise execute` and `supervise restart` take `--pass-config FILE`, the
pass's configuration from the same trusted checkout. Where it sets
[`controllerLease`](pass/configuration.md), each holds that lease while it
writes, as `pass --apply` does, so that it does not write beside an applying
pass. Where another holder has it, the command writes nothing to the forge,
prints who holds it until when, and succeeds without waiting. That run's
requests are dropped; `execute` still writes its ledger, counting nothing, so
that the next run does not take its execute job for one whose ledger was lost.
`restart` takes the lease only when `restartPass` sets `applyingWorkflow`,
as otherwise it writes nothing. Where the lease is lost or its release
fails after the work, the command still prints what it did, then fails. Without
`--pass-config`, or where the file does not set `controllerLease`, neither
takes it.

### Hand-back

By default the agent's comment is posted on the requests issue, and the
executor posts an entry on the log issue for every pass: a person's issue
used as a message bus, which on tracker#656 reached 170 comments
(agent-board#398). With `supervise execute --requests FILE --ledger-out
LEDGER [--ledger PREVIOUS --ledger-run ID]` neither issue gets those
comments:

- `FILE` is the agent run's safe outputs, the JSON Lines it handed back,
  which the caller downloads from the agent job of the same workflow run
  and does not apply. Its one `add_comment` output (more refuse the batch,
  none asks for nothing) is read exactly like the comment, at most 1 MiB.
  Only the agent job, whose requests are already treated as the attacker's,
  could have written it. There is no comment to check for edits.
  Framing uses agentic-job's pinned `safe-outputs` read-only decoder: the
  shared 1 MiB bound, UTF-8, JavaScript whitespace trimming, and JSON objects
  with a string `type`. Unlike the former local reader, missing/non-string
  types are refused, a BOM is trimmed, and Rust-only whitespace is not blank.
  Decoder refusals quote no input. This does **not** call the sanitizing
  collector: the report body is passed through byte-for-byte after JSON escape
  decoding. The supervisor still owns the single-report rule, ignores all
  other string types (including no-write outcomes), and owns request admission,
  configured repositories/targets, operator decisions, caps, dispatch claims
  and lost-ledger accounting below. Sharing framing grants no write authority
  and adds no option or caller setting.
- The day's counts come from a ledger, `agent-board/supervisor-ledger/v1`,
  that each executor run writes to `LEDGER` for the caller to upload as an
  artifact. It holds the run's number and each write of the last 24 hours:
  its time, action, run and log line, reserved before the first write and
  kept unless it was not attempted. The caller passes the newest earlier
  ledger and the id of the run it came from. That run must be a run of
  `supervisorWorkflow` in this repository, on the default branch, started
  by a schedule, a dispatch or a comment, with the ledger's number, so an
  artifact by the same name from another workflow or from a pull request's
  copy of this one is refused. Only the execute job may upload it: the
  agent job must not be able to upload an artifact by that name.
- A lost ledger must not reset the caps. An executor writes only within 6
  hours of its run's creation, and its writes end within the 6-hour job
  limit of GitHub-hosted runners (give a self-hosted execute job a
  `timeout-minutes` of at most 360), so whatever was written in the last day came from runs created in
  the last 36 hours. Each run lists those runs of its workflow, but for a
  pull request's or a fork's. One numbered after
  the ledger's, later ones included since only the execute jobs are
  serialized, whose `execute` job (or `execute / ...`) ran in any attempt,
  may have written what the ledger does not count, and so may a finished
  run with jobs none of which has that name. No write then starts until 36
  hours after that run was created. The ledger carries that time forward
  as `blockedUntil`, so a refused run's own ledger does not hide the gap.
  Without a previous ledger, every such run of the window counts. A
  previous ledger that cannot be read or checked, and a run's later
  attempts, write no ledger. A lost ledger costs at most a day and a half
  of writes.
- The log issue holds one status comment by the bot, starting
  `<!-- agent-board-supervisor-status -->`, which each run replaces: this
  run's entry and up to 30 earlier entries of the ledger's day. It is
  found among the comments updated in the last week, and posted anew if
  there is none. Existing comments are left as they are.

Without `--requests`, all of this is off and the log issue counts as before.
Going back from `--requests` to `--result-url` undercounts the day's writes,
which the log entries do not hold: switch back with the caps at zero for a
day.

## Requests

`supervise execute` treats the supervisor's comment as attacker-controlled data.
It accepts one `supervisor-actions` fenced block containing JSON Lines, at most
ten requests and 32 KiB total. Every line has `"type":"supervisor_action"`.
Unknown actions, unknown fields and incomplete evidence refuse the whole batch
before any write, including its reservation in the log. No request can select an
API endpoint, configuration file, credential, assignee or arbitrary label.

## Configuration

### v1 compatibility baseline

Here **v1** names the current loader contract, not a new `schema` or `version`
field. `Settings::from_json` in `crates/board-forge/src/supervise.rs` reads the
poll file and supervisor file, not the pass's distinct configuration format.
The required/optional names below, all `agent` keys in the example, and the
threshold table are the supported field inventory. `agent.dailyCaps` accepts only
the judgment action names shown in the example; dispatch kinds are `triage`,
`research` and `implement`, never `fix` or arbitrary job kinds.

Compatibility includes the loader's current asymmetries, not an invented strict
schema: unknown poll-file top-level keys and unknown `agent` keys are rejected;
unknown supervisor top-level keys and extra issue-reference/usage fields are
ignored. `profile` rejects extra keys. Unknown request fields still refuse the
request batch; that is a different parser. Do not depend on ignored fields as
extensions: tightening them requires an explicit migration, not an undocumented
patch. `unset` lists only its known option tables, not every threshold or typo.

Missing or null optional supervisor strings are absent; empty strings are errors.
The release group must still be complete. Missing limits use the defaults below;
null limits, wrong types, quoted numbers and negative values fail. Count limits
require integers. Threshold numbers must be finite and nonnegative, with no
additional policy maximum; zero is valid for them. JSON itself rejects NaN and
infinity. Required names have no defaults: workflows and repositories are
validated, wrapper paths are relative repository paths (at most 200 bytes, no
empty/dot components or query), and the nonempty implement prefix is at most
100 ASCII letters/digits or `._-/` characters.

Missing/null `agent`, or either missing/null agent issue, disables the agent.
Unknown agent keys and provided issue references are checked before that early
return, but the remaining unused agent settings are not validated when off.
When on, missing kinds/caps mean no executor dispatches or judgment writes;
`skipUnchangedFailures` defaults false, and tracker, state, project, profile and
passConfig are absent. Null is not a general substitute for omission: null
state/profile is absent, but null kinds, caps, tracker, project, passConfig or
skipUnchangedFailures fails for an enabled agent. Issue references accept
`repository` (preferred) or `repo`, with a positive integer `issue`; when both
names are strings, `repository` wins. The profile ref is a full lowercase commit
id or a plain branch name, at most 200 bytes. Pool availability/kind assignments and tracker/state membership
in `follow` are checked by the executor, not all by this settings loader. An
agent being enabled is not permission for any write without its matching caps
and the request's evidence checks.

Sanitized representative fixtures
[`board-v1.json`](../fixtures/supervise/board-v1.json) and
[`config-v1.json`](../fixtures/supervise/config-v1.json) pin the existing test
configuration, with synthetic repository/logins, issue numbers and profile pin.
They are not fetched production settings. The existing `supervise::tests`
settings/optional/unset/name tests load them; `v1_pace_overrides` pins the shared
override parser and the supervisor's narrower read. `v1_limit_boundaries` checks
every integer health limit's explicit omission default and decoded boundary and
interior values, as well as refusals; `v1_legacy_tolerance_and_disabled_defaults`
pins disabled executor defaults.
Requests and ledger replay tests continue to test the independent write boundary.

These files, the optional usage file and `agent.passConfig` must come from the
caller's trusted default-branch checkout, with a pinned executable. Loading JSON
does not authenticate its source. Never substitute agent-controlled files, PR
checkouts or workflow inputs; keep credentials out of configuration. The example's
repositories, pools and nonzero caps are caller choices, not defaults or new
authority. Health collection is read-only; the executor's writes remain off by
default, even though health checks have working defaults.

Compatible additions preserve omission behavior and the old fixtures. Changes to
accepted input, defaults, authority or write semantics require an explicit
successor contract and documented caller migration, retaining a pinned old reader
during transition rather than silently reinterpreting an unversioned file. The
successor's version selector is not chosen here. No settings are removed or
deployment migrated in this baseline. The old closure receipt described below
is already unsupported; it is not a configuration alias to revive.

Unresolved (not stability promises): retirement of health/check-driven starts or
executor dispatches, stricter unknown-field/null handling, policy maxima for
numeric thresholds, and the cross-controller concurrency model. Existing caller
serialization, evidence and accounting requirements remain necessary. See the
[architecture's open questions](architecture.md#open-questions).

### Files and supported fields

Every `supervise` command reads two files: the poll's agent-board.json
(`--config`) and the supervisor's own file (`--supervisor-config`). `health`,
`trigger` and `execute` may also take `--usage-config`, the usage snapshot's
`{"repo", "issue", "bot"}` (`repository` may stand for `repo`); without it the `pace` check is unavailable.

From agent-board.json the supervisor requires `operator`, `bot`,
`dispatchRepo`, `dispatchWorkflow` and `epics.repository`: the repository whose
open `epic`-labeled issues are the plans, which the poll does not read. It
also reads `follow`, `schedule.repositories` (whose implement runs the dispatch
check reads), `mergeAuthors`, `kindPools`, `generatedBy` and `pace.overrides` when
they are set.

`pace.overrides` reuses the [poll's pace contract](poll.md#configuration) and its
`poll::pace::overrides` parser, not a second override format. Its accepted shape
is an array of objects like
`{"pool":"small","until":"2026-10-18T00:00:00Z","mode":"spend","reason":"Use allowance"}`.
Each object allows only `pool`, `until`, `mode` and `reason`: `pool` must be a
nonempty string, `until` an RFC 3339 timestamp, and `mode` exactly `spend` or
`hold`. `reason` is optional (default empty string); when present it must be a
string of at most 200 bytes with no control characters. Empty reasons are valid;
null is not. Duplicate pool names are rejected, as are non-object entries.

Omitting `pace`, setting it to null, or omitting its `overrides` yields no
overrides; an empty array does too. Explicit `overrides: null` or any other
non-array value fails. Unlike the poll's full `Pace` reader, the supervisor reads
only this nested key: it does not require or validate `pace.repository`, `issue`,
`bot`, `marginPercent` or other pace fields, and a non-object `pace` with no
`overrides` also yields none. These are current loader tolerances, not extensions
to rely on. The supervisor does not check configured-pool membership or the
poll's seven-day future bound; those require the poll's clock/configuration
check. Expired and far-future timestamps therefore decode here.

With a fresh usage snapshot from `--usage-config`, the supervisor's `pace` check
matches each snapshot pool by name to an override whose `until` is later than
the report time. It shows the mode, expiry and reason as evidence and warns
rather than fails for that pool; expired overrides contribute no such evidence.
This read does not select pools, enable pacing or authorize executor writes.

A complete supervisor file:

```json
{
  "pollWorkflow": "poll.yml",
  "probeWorkflow": "broker-probe.yml",
  "supervisorWorkflow": "supervisor.yml",
  "implementBranchPrefix": "dispatch/implement/agent-run-",
  "schedulerJob": "board",
  "releaseRepository": "OWNER/agentic-job",
  "wrapperRepository": "OWNER/actions",
  "wrapperPath": ".github/workflows/wrapper.yml",
  "releaseTrainWorkflow": "release-train.yml",
  "maxRequests": 500,
  "agent": {
    "pool": "large",
    "cooldownHours": 1,
    "sessionJob": "session-endpoint",
    "requests": {"repository": "OWNER/tracker", "issue": 5},
    "log": {"repository": "OWNER/operator", "issue": 7},
    "kinds": ["triage", "research"],
    "maxDispatchesPerPass": 2,
    "maxDispatchesPerDay": 3,
    "dailyCaps": {
      "comment": 4,
      "create_issue": 2,
      "file_bug": 10,
      "plan_epic": 1,
      "close": 2,
      "remove_needs_human": 1,
      "clear_needs_human": 4,
      "release_listed": 10,
      "refresh_review": 0,
      "redispatch_lost": 0,
      "record_decision": 0,
      "replace_state": 4,
      "status_update": 1
    },
    "tracker": "OWNER/tracker",
    "bugEpic": 939,
    "state": {"repository": "OWNER/tracker", "issue": 123},
    "project": "PVT_CONFIGURED_NODE_ID",
    "profile": {"repository": "OWNER/agenthome", "ref": "0123456789abcdef0123456789abcdef01234567"},
    "skipUnchangedFailures": false,
    "passConfig": ".github/pass.json",
    "releaseList": [
      {"item": "OWNER/repo#7", "holdEvent": 123456, "reason": "Answered on OWNER/tracker#12."},
      {"item": "OWNER/repo#8", "holdEvent": 123457, "reason": "Obsolete since the rewrite.", "close": "not_planned"}
    ]
  }
}
```

Required:

- `pollWorkflow`, `probeWorkflow`: the workflow files, in `dispatchRepo`, of
  the poll and the broker probe, whose default-branch runs the `poll` and
  `broker` checks read.
- `supervisorWorkflow`: the supervisor's own workflow file, whose recent
  agent runs the cooldown counts.
- `implementBranchPrefix`: the head-branch prefix of agentic-job's implement
  pull requests, which the `stuck` and `unclosed` checks match.

Optional, each switching off only the checks that need it. Such a check
reports `ok` with "Not configured." and makes no request, and the `unset`
check names `schedulerJob`, `releaseRepository` or `capacityMarginPercent`
while it is left out, so a dropped or misspelled key is seen:

- `schedulerJob`: the poll workflow's scheduler job, whose log the `idle`,
  `stuck` and `capacity` checks read.
- `capacityMarginPercent`: a finite number ≥ 0, with no default; null is
  left out. With it, the `capacity` check warns when a pool of the usage
  snapshot is more than this many points under its `allowed_percent` while
  one of the scheduler's newest passes (`idlePasses`) logged `idle: N slot(s)
  free`. Its evidence is links only: first the pull requests those passes'
  `blocker O/R#N: ...` lines name, then the usage snapshot comment and the
  idle passes' runs. The percentages stay out of the report, as the snapshot
  is private. It needs `--usage-config` and `schedulerJob`; without them the
  check is unavailable.
- `releaseRepository`, `wrapperRepository` and `wrapperPath`, all three or
  none: the repository whose latest release the `release` check compares with
  the pin in the wrapper workflow at that path.
- `releaseTrainWorkflow`: the release train's workflow file in `dispatchRepo`;
  with it, the `release` check also fails a due release the train has not run
  for. It needs `releaseRepository`.
- The check thresholds and request bounds (`pageSize`, `maxRequests`,
  `collectionTimeoutSeconds`, `pollFailures`, `runTimeoutMinutes`,
  `probeStaleMinutes`, `epicStaleHours`, `epicFailures`, `approvedWaitHours`,
  `decisionWaitHours`, `eventLookbackHours`, `maxPages`, `maxItems`,
  `maxEvidence`, `maxDownloadBytes`, `unavailableFailHours`, `idlePasses`,
  `holdWaitHours`, `unqueuedWaitHours`, `unclosedWaitHours`,
  `paceMarginPercent`, `usageStaleMinutes`, `releaseIntervalHours`,
  `releaseOverdueHours`), each with a working default (`Limits::default` in
  `crates/board-forge/src/supervise.rs`).
- `agent`: the agent and the executor. It is off unless both `agent.requests`
  (the issue the agent posts its one comment of requests on) and `agent.log`
  (the operator's log, where the executor records every pass) are set. With
  either one missing it is off without an error, and `trigger` says "the
  requests and log issues are not configured". When it is on, `agent.pool`
  (the pools file's pool the agent's run uses) and `agent.cooldownHours` (how
  long after an agent run a failing check may start another, a positive number) are
  required. The cooldown applies outside the daily pass. Optional `agent.sessionJob`
  is the exact name of a job that runs only in chats. A completed run with that
  job not skipped does not count toward the cooldown. Omit it (or set it to null)
  to keep counting chats as before. An ongoing chat still blocks other agent runs,
  including on the daily pass; a queued session job does not mark a chat until
  it starts. Setting it does not make chats compose with `--chat`. `kinds`, `maxDispatchesPerPass`, `maxDispatchesPerDay`,
  `dailyCaps`, `tracker`, `state`, `project`, `passConfig` and `releaseList` are described below;
  `profile` and `skipUnchangedFailures` under [workflow steps](#workflow-steps).
  The health pass reads `passConfig` too: the `held` check leaves out a draft
  pull request whose base repository is in its `pr.noMerge`, the operator's
  promote queue; a file that does not read leaves `held` unavailable.
- `restartPass`: `{"staleMinutes": 25, "inputs": {"apply": "true"}, "applyingWorkflow": "poll-apply.yml"}`, the
  [pass restart](#pass-restart). `staleMinutes` is an integer from 20 to
  1440; `inputs`, at most 10 string inputs of at most 256 bytes, defaults to
  none. `applyingWorkflow` is an optional workflow filename (at most 100 bytes),
  absent/null by default; it asserts the apply-only caller contract above and is
  required before restart can act. Other keys are refused. It needs `agent`, whose log issue holds its
  record. Absent or null, `supervise restart` reads and writes nothing, and
  `unset` names it.
- `effectiveness`: `true` turns on the [effectiveness
  measurement](#effectiveness-measurement); absent, null or `false` leaves
  it off without changing existing checks.

Two checks leave out what nothing can change. The `runs` check leaves out a
run still listed as unfinished seven days after it started: GitHub has
refused both cancel and force-cancel on such runs. The `broker` check reports
`ok`, saying the probe is off, when every listed probe run was skipped: the
probe's job condition is false, so nothing observes the broker, and that is
not a token's missing access.

All new daily caps default to zero (disabled), accept integers from zero to 100,
and `status_update` accepts at most one. Dispatches of all admitted kinds share
the existing `maxDispatchesPerPass` and `maxDispatchesPerDay`, both defaulting to
zero; `agent.kinds` must explicitly enable each kind. The operator, bot,
dispatcher/workflow, `follow` repositories and epics repository still come from
`--config`; requests, log, state, tracker, project and caps come from
`--supervisor-config`. These files must be the caller's trusted default-branch
files, never agent-provided files or workflow inputs. Tracker and state must
belong to `follow`; the project is a trusted Projects v2 node ID, not a request
field. State must be distinct from requests and log.

### Health defaults and finite collection bounds

These are omission defaults, not recommendations to copy into every caller file.
Integer bounds are inclusive and positive (unlike executor caps, which allow zero).
The collection deadline and request cap also bound checks whose time thresholds
have no policy maximum.

| Key | Default | Accepted range |
| --- | --- | --- |
| `pageSize` | 100 | integer 1–100 |
| `maxRequests` | 500 | integer 1–10000 |
| `collectionTimeoutSeconds` | 420 | integer 1–3600 |
| `pollFailures` | 3 | integer 1–10000 |
| `maxPages` | 6 | integer 1–10000 |
| `maxItems` | 25 | integer 1–10000 |
| `maxEvidence` | 10 | integer 1–10000 |
| `idlePasses` | 2 | integer 1–10000 |
| `maxDownloadBytes` | 8388608 (8 MiB) | integer 1–67108864 (64 MiB) |
| `runTimeoutMinutes` | 360 | finite number ≥ 0 |
| `probeStaleMinutes`, `usageStaleMinutes` | 45 each | finite number ≥ 0 |
| `epicStaleHours` | 48 | finite number ≥ 0 |
| `epicFailures` | 3 | finite number ≥ 0 (not integer-only) |
| `approvedWaitHours` | 2 | finite number ≥ 0 |
| `decisionWaitHours`, `eventLookbackHours`, `releaseIntervalHours` | 24 each | finite number ≥ 0 |
| `unavailableFailHours`, `unqueuedWaitHours`, `unclosedWaitHours`, `releaseOverdueHours` | 1 each | finite number ≥ 0 |
| `holdWaitHours` | 12 | finite number ≥ 0 |
| `paceMarginPercent` | 25 | finite number ≥ 0 |
| `capacityMarginPercent` | none (check off) | finite number ≥ 0 |

## Lines

The examples below show all fields for each action; none accepts extra fields.

```jsonl
{"type":"supervisor_action","action":"dispatch","repository":"OWNER/repo","item":1,"kind":"triage","pool":"small","reason":"no-plan"}
{"type":"supervisor_action","action":"comment","repository":"OWNER/repo","item":1,"body":"Investigation and links."}
{"type":"supervisor_action","action":"create_issue","title":"Decision needed","body":"Question and evidence."}
{"type":"supervisor_action","action":"file_bug","title":"Failure class","body":"Failure and evidence.","signature":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}
{"type":"supervisor_action","action":"plan_epic","epic":123,"reason":"no-runnable-work"}
{"type":"supervisor_action","action":"close","repository":"OWNER/repo","item":1,"triage_run":"https://github.com/OWNER/tracker/actions/runs/456","triage_comment":789}
{"type":"supervisor_action","action":"remove_needs_human","repository":"OWNER/repo","item":2}
{"type":"supervisor_action","action":"clear_needs_human","repository":"OWNER/repo","item":5,"evidence":"operator_comment","comment":901}
{"type":"supervisor_action","action":"clear_needs_human","repository":"OWNER/repo","item":6,"evidence":"closed"}
{"type":"supervisor_action","action":"release_listed","repository":"OWNER/repo","item":7}
{"type":"supervisor_action","action":"redispatch_lost","repository":"OWNER/repo","item":1,"run":456}
{"type":"supervisor_action","action":"record_decision","repository":"OWNER/repo","item":8,"source":"https://github.com/OWNER/repo/issues/1#issuecomment-901"}
{"type":"supervisor_action","action":"replace_state","body":"Arbitrary memory, including structured state.","updated_at":"2026-10-16T09:00:00Z"}
{"type":"supervisor_action","action":"status_update","status":"on-track","summary":"What it means.","notes":{"OWNER/repo#1":"Why it matters."}}
```

Dispatch uses the configured pool allowlist and kind-to-pool assignments, and
the fixed reasons/brief in the playbook. Triage and research require an open,
non-held ordinary issue with no supervisor note and no run in flight. Its
authors and lock are not checked: the run reads the issue as data in its
sandbox, writes only through bounded safe outputs, and its pull request needs
review before merge (agent-board#155, operator decision on #138). Implement requires those checks **and** native parentage under an
open `epic`-labeled issue in the configured epics repository. A body link claiming
approval does not suffice. The `epic` label is the approval; this executor
cannot add it or create parentage, but anyone with triage access can add it
(who did is not checked here; see [epic plans](epic-plans.md)).

`plan_epic` asks the epic's existing coordinator to plan it on the next pass,
even after a no-op plan or without a sub-issue change. To prevent injected
supervisor prose becoming trusted planning input, it accepts only `epic` (an
issue number in configured `epics.repository`) and the fixed reason
`no-runnable-work`, never a title, body or brief. Nothing from the agent is
posted: the executor writes exactly `<!-- agent-board-plan-epic -->`, a blank
line and the built-in attribution. This protocol body is fixed even with a
custom `generatedBy`. Its own `agent.dailyCaps.plan_epic` is zero by default
and accepts 0–100. The epic must be open, not a pull request, labelled `epic`,
with its newest epic label/unlabel event an addition by the configured operator
(the live-epic rule). `needs-human`, `needs-design`, a dispatch run in flight,
or an executor marker from the last rolling 24 hours refuse it. Duplicate epics
in a batch refuse it too. Evidence pagination is bounded and fails closed;
the executor rereads these facts before writing. Caller executors must remain
serialized. The pass consumes the marker once through its newer planning
request; it does not bypass pending-plan apply/recovery, unanswered-request
handling, human or board holds, planning pools, budget or dispatch caps.

Comments target issues or pull requests in `follow`. New issues go only to
`tracker`. `create_issue` is a question for the operator: assigned to the
configured operator and labeled `needs-human`. `file_bug` files a failure with
neither, so it is not an operator question; its own cap keeps it off unless
configured. Both bodies carry the supervisor note below unless `agent.bugEpic`
opts file_bug into board placement and the data-to-triage boundary above.
The executor ends every comment, new issue and status update with the
attribution poll uses (agent-board.json's `generatedBy`), rather than trusting
the agent to.
Titles are nonempty and at most 256 characters; public bodies are nonempty and
at most 4,000 characters. They cannot contain triple-backtick fences, HTML
comment markers or the triage-done receipt phrase below: an injected request
must not forge a bot-authored plan, poll marker or closure receipt. State alone
allows arbitrary text (including empty memory), bounded by 60,000 characters
and the batch byte limit. Its action replaces only the configured issue body.
Read the state issue body and its timestamp together, using `agent.state`'s
repository and issue number:

```sh
gh api "repos/$repository/issues/$issue" --jq '{body, updated_at}'
```

Use that response's `body` as the basis for the replacement and pass its
`updated_at` unchanged. With `updated_at`, the
executor checks that the issue still has that time in preflight and again
just before the write. If the time differs or is unreadable, the executor
logs which happened and skips only that replacement; the other requests in
the batch still run. The check is
best effort: GitHub has no conditional issue update, so an edit between the
final read and the write can still be lost, as can one made in the same
second the agent read the issue. Omit `updated_at` or send `null` to replace
state without the timestamp check. A malformed value refuses the whole batch.
Status accepts `on-track`, `at-risk` or `off-track`. The executor writes the
body itself, as `project status-update` does: the project's changes since its
last status update (see [operator](operator.md#project-status-updates)), under
the agent's `summary` (at most 1,000 characters, every full `owner/repo#N`
linked, and a short `repo#N` when one covered repository has that name) and
with each of its `notes` (at most 20, one line and 280 characters each, keyed
by ref) on that item's line, or under **Also** when the item is not listed.
The changes are read before the first write of the batch. A body that cannot
be read or fit refuses that request alone, with its reason in the log; the
batch's other requests, dispatches included, still go ahead.
With `agent.passConfig`, the path of the pass configuration (docs/pass.md)
from the caller's checkout, the body ends with the
[spend split](pass/budget.md#budget-tree) of the same window, from the changes'
start to now, in percentages only; the sections are trimmed to make room for
it under the bound. A split that cannot be read leaves out only
its line, with the reason on the update's line in the log. Absent, off.

With `--usage-config`, the executor also reads the pass's hold snapshot
(`agent-board/holds/v1`, the usage bot's comment on the usage issue starting
`<!-- agent-board-holds v1 -->`; see [pass](pass.md)) and adds one line under
the summary: `**Needs human:** N`, how many more or fewer than the newest
status update's own such line counted, the snapshot's time, and its first
five `needs-human` holds by board Priority (in the order of the project's
`Priority` field options, as the pass ranks; those without one, or with one
the field no longer has, last), each a linked ref. The count is what the snapshot lists, which is the
items the pass considered, not a search of every repository. Without a usage
config or a snapshot there is no line, and the next update has no count to
compare with; an update by another tool, or one without the line, gives none
either. A snapshot that names no item for a hold refuses the update as an
unreadable body does. The agent's summary cannot contain `**Needs human:**`,
so the count the next update reads is the executor's.

A comment or new issue is the agent's text posted as the bot, so the executor appends the
fixed visible note, an `agent-board-supervisor-note` fenced JSON block (the
agent's text cannot hold a fence, so it cannot write one). Readers still
recognise the hidden `<!-- agent-board-supervisor-note -->` earlier comments
hold; the executor no longer writes it. Both the supervisor's
dispatch preflight and the scheduler's optional collaborator-only input check
refuse a conversation holding it in its body or a comment, so one agent pass cannot brief the next run
in its own words around the closed brief. A batch cannot comment on and dispatch the same item,
and a comment is refused while a dispatch run on its target is in flight.

Closing requires both a successful completed triage run of the configured
dispatch workflow targeting this exact issue and an unedited comment by the
configured bot on that issue. It must contain exactly one `schedule-triage`
fenced JSON block, parsed like tracker's `.github/poll/schedule.cjs` `readTriage`,
with a `done` verdict, for example:

````text
Completed, with links to evidence.
```schedule-triage
{"verdict":"done"}
```
````

Fences are case-sensitive and start in column zero, with optional trailing
spaces or tabs. Prose and other fields (including a scheduler `request`) are
allowed; malformed JSON, multiple matching blocks, or any other verdict refuse.
The supervisor's triage dispatch brief asks for this answer. The named run and
issue bind it here, rather than a scheduler question's request ID.

The comment must have been created within that run's start/end timestamps.
The finding must still describe the issue: no reopen or rename event, body
edit, or comment may follow the receipt, except the bot's own comments before
the triage run ended.
Like a dispatch, a close refuses an issue that carries `epic` or `question`
when the request runs, however long after the receipt the hold was added. It
refuses `needs-human` too, unless that is the pass's own hold of this receipt
(`triageFollowUpDays`, agent-board#363): the label (in any case) was added once
after the triage run ended, by the bot, and the one comment after the run's
end is the bot's, unedited, whose first line is
`<!-- agent-board-hold: verdict COMMENT-ID -->` naming `triage_comment`. A
marker naming another verdict, a label with no marker, one the operator added,
one last added before the run ended or taken
off and put back since, and any other comment after the run's end, the operator's
included, all refuse.
Before opening a question, `ask create --apply` must comment on the blocked
item, invalidating the earlier verdict even when `needs-human` is already
present and adding it produces no new label event. A failed comment prevents
ask creation; a later failure may leave the conservative comment hold in place.
Use the updated ask command with this closure protocol; older clients that only
add the label cannot invalidate an existing marker.
Nothing reviews a closure, so unlike a dispatch it keeps agent-board#111's
input check: the issue must have been locked since before the triage run
started, and every author and editor of its body and comments, the bot
included, must be a user with write access. A verdict from a triage that could
have read an outsider's body or comment text does not close the issue.
`triage_comment` names its comment ID, not an issue number. A run link alone is
not a done finding. The old exact-body `Triage found this issue done: URL`
receipt is no longer accepted.

`remove_needs_human` is only for an open pull request of the bot's: the newest
label-add event must be the bot's, preceding its newest unedited poll stop
marker on the same head. Current review must be approved, checks successful,
the pull request not a draft, and its mergeability conflicting. Missing facts,
another head, a human's later label event, or any other failed check leave the
hold alone. The poll now retains the stopped head in its marker; older markers
without that evidence remain ineligible. Check contexts must be complete, and
the poll's required-check evaluation also reads both rulesets and classic branch
protection, including missing required checks and expected integrations.
Provenance and current facts are reread immediately before removal.

`clear_needs_human` removes `needs-human` from an issue or pull request the
operator has already settled, so that the queue holds only what still waits
on them (agent-board#350). It takes one of two kinds of evidence, which the
executor reads itself, and the log line links it:

- `operator_comment`, with `comment` the ID of a comment by the configured
  `operator` on this issue whose whole text, trimmed, is `/release`, created
  after the newest `labeled needs-human` event. An answer, a comment that
  restates the hold ("waiting on legal"), or `/release` quoted or among other
  text releases nothing. A label added again after it, an event without a
  time, no such event, or events past the page limit refuse. Not on a pull
  request: taking the poll's hold off one starts its fix rounds again, and
  the poll's own `operatorAnswers` reads the operator's answer there.
- `closed`: the item is a merged pull request, or closed by the operator or
  the bot, and its `closed_at` is after the newest `labeled needs-human`
  event, so that a hold put on a closed item survives its reopening. An
  issue or pull request its author closed is refused, because its author
  could reopen it with the hold gone.

The item must still carry the label. The facts are read again immediately
before removal. The agent's own reading (an answer in someone else's comment,
a decision made elsewhere) is not evidence: without this rule, a
prompt-injected agent could release any of the operator's holds and so get
the work dispatched. The action has no text and sets no project field: it never answers a
question for the operator nor writes Priority.

`release_listed` releases holds the operator has approved in bulk
(agent-board#704), so that one approval of the list replaces a `/release`
comment per item. Its authority is `agent.releaseList` in the supervisor
file: at most 200 entries, each `item` (`owner/repo#N`, once), `holdEvent`
(the positive REST issue-event ID of the approved `needs-human` label addition), `reason` (one
line of at most 280 characters, without fences or HTML comment markers) and
optionally `close` (`completed` or `not_planned`), for an issue that is
resolved or obsolete. The caller must make that file a `pr.operatorPaths`
entry, so that a change to the list needs the operator's approval; nothing
here checks that. The agent only
chooses which listed items to ask for, and sees their refs, not their
reasons. Off unless `dailyCaps.release_listed` is set. A request for an
item the list does not name is refused, as is one whose item carries a
label of a topic only the operator decides (`credentials`, `upstream`,
`ruleset`, `security`, `budget`, `bounds`, `scope`, `operator-action`,
`needs-operator` or `needs-operator-approval`, exactly, in any case), an
epic, or a `close` entry naming a pull request. Immediately before writing,
the executor reads the item again: one no longer open or no longer held
`needs-human` is skipped, logged as such and not a failure. Otherwise it
posts the entry's reason on the item, with `close` closes the issue with
that reason, and then removes the label, so that a failed close leaves the
issue held. Both preflight and apply require the newest `needs-human` label
addition to match `holdEvent`; missing or incomplete event history fails closed.
Read the ID from the item's paginated `/repos/OWNER/REPO/issues/N/events`
REST endpoint when preparing the list. A later hold, including an exhausted-round
PR or a reopened issue, needs a separately approved entry with its new event ID.
The comment is the bot's, from the list,
not the agent's text, so it carries no supervisor note.
No other label change is supported.

## Accounting and limits

Epics and the requests, log and state issues are never ordinary request targets;
only the text-free `plan_epic` may request an epic's planning.
Only `replace_state` can edit state. The executor never merges, enqueues,
changes variables, reads secrets, edits other issue bodies, or closes pull
requests; `redispatch_lost` only edits the bot's dispatch record. The
existing first-attempt gate and stop-on-first-write-failure apply
to every kind. A failed or interrupted write consumes its reserved cap, because
it may have reached GitHub.

The rolling 24-hour counts come only from bot-authored executor entries on the
configured log issue, or with a [hand-back](#hand-back) from the executor's
ledger. All requests are recorded as `starting` before any action
and their outcomes are recorded as before. No user-supplied text is copied into
those accounting lines. Comment/evidence pagination and the log census fail
closed at their existing finite page limits. The caller must serialize executors
against the same log, as the hosted execute job already does; this is not an
atomic transaction with concurrent human edits or other controllers. Project
updates by other tools do not consume the supervisor's daily cap.
