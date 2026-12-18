# Pull request follow-up

> This text is LLM generated.

What `agent-board poll` does today, and every option of the caller's
`agent-board.json` it reads. [Pass](pass.md) runs this as its stage 2;
`poll` stays a separate command only until the cutover, when it becomes that
stage ([architecture](architecture.md#two-loops)). Runs it starts go through
the caller's dispatch workflow ([dispatch](dispatch.md)).

## One pass

### Agent recovery instead of operator parking (#992)

The concrete failure is a moving merge queue or an exhausted engineering budget
turning ordinary bot work into an operator review request, after which the poll
stops following it. `pr.agentRecovery: true` in pass (`agentRecovery: true` in
standalone poll) enables one recovery path; it is **off by default**. Existing
explicit labels, requested operator reviews, missing-data holds, dependencies,
head/author scope, review provenance and merge gates remain gates. Removing a
historical parking label or review request resumes following the PR using the
existing stopped-marker reset; the poll does not remove anybody's hold itself.

With recovery enabled, a queue `merge_conflict` is a failed rebase-fix task, not
another queue retry, even when GitHub currently reports the head clean. The task
explicitly rebases onto its base and stays within the fix budget. A changed head
needs fresh review/checks before requeueing. Before admitting an overlapping PR,
the poll waits for the earlier entry to leave the queue, also for clean approved
heads. The existing bounded queue/file reads treat incomplete listings as overlap;
entries admitted earlier in this pass participate too. Disjoint entries still
proceed. Applying callers must continue serializing passes. Manual/unknown queue
removals remain explicit stops, not permission to requeue.

Exhausted fix, continuation, rebase and queue-retry budgets dispatch `kind=triage`
through the existing caller workflow instead of writing `needs-human` or requesting
operator review. This replaces the diagnostic/refit extra round when recovery is
enabled. Triage uses the existing triage pool selection and pacing, dispatch/write
caps, shared-head and fix scope checks. Its bot-owned marker is claimed and written
**before** dispatch; an ambiguous dispatch is never sent again. At most two triage
runs and one grant of fresh configured repair budgets are permitted between
explicit human resets. A failed first triage or an exhausted grant can use the
second triage; it cannot grant rounds twice. Corrupt reservation data fails closed.
Grants can renew continuation rounds for untested midstream drafts without a
checkpoint, but do not erase prior rounds from the checkpoint cap. If a draft
has a checkpoint at its continuation cap, recovery triage may close it as
obsolete or re-plan it into a smaller verifiable issue, but cannot grant more
rounds. It does not mark the draft ready or merge it. Only a genuine
architectural question takes the existing operator path. If triage asks for
more rounds anyway, the poll uses the remaining triage attempt to ask for
replanning, or waits if both attempts were used.

The brief asks triage to record evidence and choose obsolete (close), replan (open
a fresh issue with an implement plan, then close linking it), more rounds, or a
truly architectural question. Closure and issue creation remain proposals for
**agentic-job's independent safe-output check/apply**, not new poll mutation paths.
The caller must support those checked outputs for PR-targeted triage. The agent
has no forge credentials. Its checked comment starts with:

````markdown
```agent-board-pr-triage
{"head":"<reserved PR head>","run":1234,"decision":"more-rounds","reason":"Evidence and why","question":null}
```
````

Decisions are `obsolete`, `replan`, `more-rounds`, or `architecture`. Unknown fields
or decisions, a missing/nonmatching head or run, an empty/multiline reason, and an
architecture decision without a concrete one-line question do not authorize work.
The comment must be bot-authored and newer than the reservation; only the newest
result counts. It is at most 4 KiB; reason/question are at most 1,024 bytes each.
PR bodies and visitor comments cannot grant rounds. The exact recorded caller run
must have succeeded on the configured default-branch dispatch workflow, and the
PR must still have the reserved head. A grant is claimed once, resets only bounded
round/retry counters, preserves the seen-removal receipt, and rechecks the head and
holds before writing. Only `architecture` creates an operator hold, naming the
question. Other outcomes wait for the caller's checked closure/replanning outputs.
A replacement head follows its own review/check gates without refunding triage
spend; the old disposition cannot grant it rounds. Incomplete hold coverage never
authorizes recovery, including on the final reread. Existing CI retry arbitration
still precedes exhaustion triage, but never displaces an already-pending triage.
Unknown dispatch outcomes, missing dispositions and the final failed triage remain
visible machine waits, with no automatic extra spend and no operator parking.
As with existing poll markers, trusted writers acting as the configured bot can
impersonate a disposition; this is not protection from a compromised caller.

Deployment is caller-side: `cgwalters-forge/tracker`, `.github/pass.json`, key
`pr.agentRecovery`, value `true`. Standalone poll, if still used, needs
`.github/poll/agent-board.json`, key `agentRecovery`, value `true`. Update the pin
and verify that a PR-targeted triage returns a checked disposition before
enabling; see [tracker#1729](https://github.com/cgwalters-forge/tracker/issues/1729)
for rollout. No caller configuration or workflow permissions are changed here.

### Missing-data recovery holds

The concrete failure prevented is spending another fix or continuation round on
an unchanged head after its run explicitly handed back missing required data.
`pr.holdMissingData: true` in pass (`holdMissingData: true` in standalone poll)
enables this hold; it is off by default. This does not prevent the first dispatch
from prose, authorize a branch refresh, or turn a failed workflow into success.

The bot-owned round marker must bind the current PR head to the exact completed,
failed caller run in the configured dispatch repository, dispatched on `main`.
The reader fetches that run attempt's jobs and only the failed
`run / apply / apply` job's same-repository check annotations. It requires the exact
standard agentic-job missing-data failure annotation. PR prose, agent comments,
other jobs and other attempts are not evidence. There are at most two additional
fresh reads per eligible PR, each capped at one 100-entry page within the poll's
request budget; incomplete or unreadable responses stop processing that PR rather
than authorize recovery. Missing or nonmatching evidence retains existing policy.

The existing `needs-human` label (or operator-review request for ready PRs with
`assignHolds`) and stopped marker hold the PR before reruns, outage refunds, stale
recovery or `unstall` continuations. Later passes, including cold restarts, use
that durable hold. Existing explicit label-removal and operator-answer/review
release gates still apply; a changed head is not classified by the old run.
No workflow semantics, permissions, approval gates or recovery budgets change.

Regression replays use the apply annotations from tracker runs `43244188959` and
`43158561643` with a synthetic poll snapshot. They are not hosted acceptance or a
live dispatch test. Deployment requires tracker `.github/pass.json` key
`pr.holdMissingData` set to `true`; no caller configuration is changed here.

### Stop reasons (#1119)

The concrete failure prevented is a fix round's stop that does not say why
(tracker#1781). `pr.stopReasons: true` in the pass (`stopReasons: true` in
standalone poll) enables it; it is off by default. It changes no fix round: it
spends, saves and reruns none.

A stop because a completed fix or continuation run left the head unchanged
quotes that run's checked `noop` or `missing_data` reason as a bounded,
unverified excerpt, as [infrastructure stops](pass/infrastructure-stops.md#infrastructure-stops) do,
whoever directed the round; a stop for another cause on that head, such as a
broken stack, keeps its own reason alone. A plain stop puts the excerpt on its
own line after the release instructions, and bidirectional formatting
characters are dropped from it so that it cannot reorder the bot's text. It is
read the same way, only where the stop is posted: one artifact of the first
attempt of a public caller's run, quoted only if a fresh read of the run after
it still shows that attempt completed and unchanged. A plain stop's excerpt has
its own bound, not what the stop's reason leaves of a supervisor hold's. Like a
supervisor hold, such a stop is posted only on an open pull request still at
that head, with no hold and all its labels read, whether or not its reason
could be read. The reason starts, routes or releases nothing. Stopping rounds
whose fix is out of the pull request's reach needs a reason code the run's
checked report does not carry yet; the reason's prose is no basis for it. A
failure of the review job's own run takes a fix round unless
[`reviewFailureReruns`](#review-run-failures-1119) is on.

Deployment requires tracker `.github/pass.json` key `pr.stopReasons` set to
`true`; no caller configuration is changed here. There is no `pr.blockedRounds`
key: the pass rejects its configuration with it.

### Failed rounds count (#1294)

The concrete failure prevented is a pull request parked on the operator after
one bad round. On 2026-12-03, 57 open pull requests were held this way and
passes dispatched almost nothing. A fix round the poll started whose run failed,
timed out or pushed no new head is counted toward `fixRounds`. The next fix
round then starts on the same head instead of a stop. This is the default; no
setting turns it on. Rebase rounds keep their own rules.

The poll still stops when the budget is spent, after the diagnostic round, on
a cancelled run (a person's way to stop one), and on a round an operator's
answer or comments started. A dispatch whose run never got an ID still times
out to a stop. [`holdMissingData`](#missing-data-recovery-holds) still holds a run
that handed back missing data before any of this; without it, such a run is
counted like any other. Reruns and broker-outage refunds come first, as before. A round that started
stays bounded by the fix scope, caps and pacing checks of any fix round.

Pull requests already parked by the old rule are not released: their label or
review request is a hold the poll does not lift (agent-board#1294). A review job run that fails
again after its rerun still stops for the operator.

`stopRepeatedEmpty` (pass: `pr.stopRepeatedEmpty`, off by default,
agent-board#1169) stops rounds that repeat a run with nothing to push: without
it, a head whose fix runs each end in a `noop` uses up the whole budget. When
the poll starts a fix round on the head its previous fix round started on,
the new round's marker records that round's run (`empty_before`). If this
round's run also pushes nothing for the head, the poll stops instead of
starting another round, even with budget left. The stop is classified as the
fix limit, so [`agentRecovery`](#agent-recovery-instead-of-operator-parking-992)
triage and [stalled-head receipts](pass/stall-alarms.md#stalled-head-reporting)
take it as they take a spent budget. A stop that quotes its run's reason
(`stopReasons`, or a `supervisorHolds` empty-fix stop) quotes both runs'
checked reasons, each named by its round, the current one first. It reads the
earlier run best effort, at up to four more reads within the same request
margin. Only ordinary rounds the poll
started count. Continuation, rebase, diagnostic and operator-directed rounds
do not, and neither does a round after a reset, a refund or a recovery grant.
A new head starts the count again.

### Run reports (#1301)

The concrete failure prevented is a fix round spent on a head whose previous
round's run already said there was nothing it could fix. On
cgwalters-forge/bootc-dev-actions#9, round 1 (tracker run 47243131684) reported
that the only failing check never ran because no runner has its labels, and the
poll stopped quoting that. When the label came off twelve hours later, the poll
started round 1 again on the same head (run 47359108426), which found the same.
`pr.runReports: true` in the pass (`runReports: true` in standalone poll)
enables it; it is off by default.

A plain stop (not a supervisor's) that quotes its run's checked reason, as
[stop reasons](#stop-reasons-1119) or the stop below do, records that run in
its marker next to the head (`reported_run`), and its release instructions say
so. Once its label or review request is off, a fix, continuation or rerun round
on that same head waits for the operator instead (`run … reported nothing it
could fix on HEAD before its stop was released`), and stale-stop recovery
skips it, as a [missing-data hold](#missing-data-recovery-holds)'s. The wait
writes and reads nothing. A new head, the operator's answer while it is still
labelled, or the operator's review of the head submitted after the stop starts
fresh rounds as before; a marker without the field holds nothing.

It also applies where [failed rounds count](#failed-rounds-count-1294) would
start the next fix round on the head a round the poll started left unchanged,
and only when that round's run succeeded. The poll reads that exact run's checked
report as [stop reasons](#stop-reasons-1119) do: one artifact of the first
attempt of a public caller's run, quoted only if a fresh read still shows that
attempt completed and unchanged. If it is a single `noop` with its reason
(or, with `stopReasons`, a `missing_data` one), the head stops instead, with
the usual label or review request and the reason quoted below the release
instructions, with or without `stopReasons`; with `supervisorHolds` it is an
empty-fix infrastructure stop, as any empty round's. A run that failed, a report without such a
reason, a private caller, a rerun, or a round an operator directed keeps the
existing decision. So does a read that fails, such as a broken archive; the
pass's line for the pull request says why. The reads are repeated each pass
the round would be counted, whether or not the stop can be written.

The run's report is the only evidence: no comment, by the bot or anyone else,
and no PR text is read; the poll's own marker binds the head to the exact run.
The reason only withholds rounds on that head; it routes, releases or grants
nothing, and its prose decides nothing else. Acting on what the reason
names, such as a check with no runner (agent-board#1300), is not done here; nor
is reading the run's comment on its item, which needs agentic-job to bind it to
the run before it can stand in for the report.

Deployment requires tracker `.github/pass.json` key `pr.runReports` set to
`true`; no caller configuration is changed here.

### Review run failures (#1119)

The concrete failure prevented is a fix round charged to the branch when only
the review job's own run failed before it posted a verdict (tracker review run
[44524923928](https://github.com/cgwalters-forge/tracker/actions/runs/44524923928)):
the agent cannot repair that, and the round is spent. `pr.reviewFailureReruns:
true` in the pass (`reviewFailureReruns: true` in standalone poll) enables it;
it is off by default, needs `reviewWorkflow` and is refused with `reviewPools`,
whose review runs from the default branch and are not among the head's checks.

It applies to the bot's pull request from its fork that would wait for its
review but for failed checks, with no round of its own at that head. Attribution
considers only current checks, after the usual supersession rules have dropped
older entries. Every remaining failed check must be attributed to the review
workflow's run by the head's rollup: the check's suite must name the exact newest
`pull_request_target` run of the configured workflow file for this head, matching
its repository and run ID as well as its workflow ID and event. Missing run IDs,
repository mismatches, current failures from older runs, and current failures
split across runs keep the usual decision. A check's name, link or title is never
evidence of attribution. A name another current
check also failed under, a status context, a merge-group entry or a check
pending past `redChecks`, an operator approval, a conflict, any branch CI
failure, and any check still pending keep the usual fix or stop decision, so a
branch's own failure is never hidden. A job of the review workflow that fails
because of the head itself is treated as the review's failure too: it is re-run
once and then goes to a person, not to a fix round.

Such a head then takes the existing review rerun path: all the newest run's
jobs run once more within a day of its creation, as a write step, so its
registration job mints a fresh single-use tailnet key (#1296). While the
newest run is still going the head waits. A run that fails again after a rerun
goes to a person without a fix round; a run too old to re-run does too with
`unstall`, and otherwise keeps the fix round. GitHub's run attempt is the
single-use record: a second POST for a run already re-running is refused, and a
later pass reads attempt 2 as used. A refused POST is said and asked again by
later passes within that day, as the existing review rerun is. Fix-round caps,
pacing, scope, holds and approval gates are unchanged. Typed out-of-scope waits
and lost-claim recovery remain open in #1119.

Deployment requires tracker `.github/pass.json` key `pr.reviewFailureReruns` set
to `true`; no caller configuration is changed here.

### Failures the base has too (#1312)

The concrete failure prevented is a fix round spent, and then a stop, on a check
that fails on the base branch as well (cgwalters-forge/ostree#7, whose "Debian
Stable 32 bit" job could not resolve its package mirror on main either): the
head cannot fix it. `pr.baseFailures: true` in the pass (`baseFailures: true` in
standalone poll) enables it; it is off by default.

Where a harness head would take a fix round or stop for its failed checks
alone (nothing else, such as a conflict, a review asking for changes, a stack
step or an operator answer, would), and no check is pending, the poll reads the
check rollup of its base branch's tip once a pass for each base. If every
failed check of the head is also failing there as the same check with the same
conclusion, the head waits with `pre-existing failure on base: CHECK (BASE RUN)`
instead, also on the head a round left unchanged: no round, label or stop. With
`checkReruns` or `reruns`, the failed jobs still run once more first. A check
run is the same check only by its name, app and workflow, a status by its
context; the base's newest run of it, whatever its event, counts, a cancelled
run is no failure to share, a check run without an app matches nothing, and a
base rollup past one page matches nothing. A failure the base does not
share or a merge-group failure keeps the usual decision. A head's failure of a
check the base fails too is taken as the base's, even where the head broke it
another way or set out to fix it; the wait says so each pass, and once the
base's check passes, the next pass decides as before. A fix run's report that
says the same carries no reason code, so its prose decides nothing here.

Deployment requires tracker `.github/pass.json` key `pr.baseFailures` set to
`true`; no caller configuration is changed here.

### Stale heads waiting on the operator

The pass rebased a pull request only once the operator had approved it, so a
midstream draft waiting for its first read fell far behind its base (one was
119 commits behind main) and the operator read a stale diff or asked for a
rebase by hand (#1419). `pr.rebaseBehind: N` in the pass (`rebaseBehind` in
standalone poll) enables the fix; 0, the default, leaves it off.

For a clean (`MERGEABLE`) PR from the bot's fork or a configured `headOwners`
branch that the bot authored, eligible waits are a midstream draft waiting
for promotion and, in our own space, an explicit approval gate or a withheld
review. A needs-you approval row shown only because the review agent approved
a head whose review doesn't count is not an approval gate for this update.
The poll compares the head with its base once checks have settled, without an
in-flight fix (including a round marked on this head whose run is not yet
named, within the fix run timeout) or unresolved round claim, and only when
GitHub auto-merge is off. More than N commits behind,
and where the pull request's REST read says it is `rebaseable` at that head,
it takes the same head-pinned rebase update as
a behind auto-merge head instead (`update: C commits behind BASE, more than
rebaseBehind's N, …`), at most one a repository each pass; no comparison is
read in a repository once it had its update. The update also takes the round's
branch admission: fix bounds, `ownerBranches` and shared heads. If a read
fails, GitHub says it does not rebase, or a hold or older overlapping work would refuse the update, the wait stays on the
needs-you list.
The new head goes through its checks and review again, and the next pass
decides the wait as before. A conflict still takes its rebase or fix round. A
quiet wait is compared again on its next whole read. GitHub's rebase update
replays the branch's commits onto the base; dropping one whose change the base
already has is left to it and not checked here.

Deployment requires tracker `.github/pass.json` key `pr.rebaseBehind` set to a
threshold such as `20`; no caller configuration is changed here.

### Declared PR dependencies (first slice of #936)

The concrete failure prevented is spending review and recovery rounds on a head
whose prerequisite has not landed. `pr.holdDependencies: true` in the pass (or
`holdDependencies: true` in standalone poll configuration) enables one mechanism;
it is off by default. It applies only to followed bot PRs with admitted harness
heads, and writes only in the configured own space. No workflow, token permission,
or caller configuration is changed here.

The poll unions GitHub's native `blocked_by` relationships with body references
following `Depends on: OWNER/REPO#N`, `Depends on #N`, `blocked by`, `waiting on`
or `waiting for`. Canonical GitHub issue/PR URLs and repeated declarations work;
references are sorted and deduplicated. Batching shares the dependency wording.
At most ten distinct blockers are read (up to two REST reads each); native
relationships must fit one page. Reads use the existing poll request budget and
fresh responses. Missing/incomplete facts, malformed declarations and inaccessible
relationships do not authorize readiness. A PR must merge; an issue must close
with reason `completed`, not `not_planned`.

An unmet dependency keeps the PR draft and labelled `blocked`, before draft
review intake, fixes, rebases, continuations or queue admission. One bot-authored
`agent-board-dependencies` comment is the durable marker, edited only when state
changes, not a new comment every pass. The pass line and hold snapshot's machine
step context name the blockers. A closed-unmerged PR or abandoned issue instead
adds `needs-supervisor` and emits the existing person-wait snapshot with its cause.
Human holds, requested operator review, incomplete labels and write caps remain
gates. Existing stop labels are never removed.

After a recorded hold clears, a fresh comparison must show that the head includes
the default branch before the poll marks it ready. Otherwise it reserves and asks
GitHub for one head-pinned REBASE update, keeping the draft; a later pass verifies
the result before readiness triggers review. An ambiguous or conflicting update
is not automatically retried and goes to `needs-supervisor`; a person can update
the branch and remove that label. A released marker prevents the poll from
promoting a later human-created draft again. Unfinished checkpoints, partial work
and placeholder titles stay draft. A draft with no recorded dependency hold is
not automatically promoted. The poll itself retargets an eligible bot PR when
its lower PR merges ([stack follow-up](#stacked-pull-requests)); that needs no
supervisor. Only a draft with a recorded dependency hold differs: its release
takes precedence and does not retarget, so a non-default base there goes to
`needs-supervisor` for a person to retarget.

Remaining #936 work: derived pin blockers and minimum-revision CI diagnostics,
pin workflow starts and `depends_on` plan/dispatch plumbing. This is not the
full dependency feature. For tracker deployment,
update the pin and set `cgwalters-forge/tracker` `.github/pass.json` key
`pr.holdDependencies` to `true` (and `.github/poll/agent-board.json` key
`holdDependencies` to `true` if standalone poll is still used). Verify these in a
read-only preview before applying. The controller skill is in the caller, not
this checkout.

### Disposable REST responses (partial #794)

The concrete threats are reusing one credential's private representation with
another credential, and treating corrupt or stale local data as write authority.
The GitHub pass extends the existing `state` response map and shared request
budget; no control-app service is contacted. With no `state` path it is off.
The full REST representation index is rebuilt from URL keys ending in
`#agent-board-rest-v1`; poll's slim responses retain their distinct URL keys.
The response scope hashes the fetch context (API root, REST Accept/API version
and credential identity), the cache representation version, and whether
`reuseGraphqlItems` changes the GraphQL projection. Decision settings do not
invalidate fetched responses. Credentials themselves are never serialized.
Dispatcher reads participate only with the same credential context as the
primary client; a distinct or contextless dispatcher always reads directly.
An older unscoped state starts cold on activation; its pending intake, refusal
records, fairness cursors and maintain state are retained. A primary client
without a credential context cannot confirm a scoped state's responses, since a
304 is no identity check, so its pass discards them and their scope and reads
cold, keeping the rest as above. A read-only consumer
of the [decision seam](architecture.md#proposed-read-only-persistent-consumer)
gets the same index back in memory and carries it itself; the state it carries
goes through the same decode as a file before the next pass.

The index holds at most 1,024 responses, 24 MiB of serialized response data,
and 256 KiB per entry. When a bound is reached, the pass evicts least-recently
used responses first. Older unstamped entries come first, with URL order as a
stable tie breaker. Saving leaves room for the other state fields within the
32 MiB file limit; the summary reports the resulting effective save limit.
Scoped passes keep full REST bodies and any revalidated comment-editor evidence
together rather than duplicating them in the legacy pass map. Eviction drops
responses only. Newly
written entries include a SHA-256 corruption checksum; this is **not** writer
authentication. Invalid responses are discarded with diagnostics. An incompatible
response scope also starts cold; the log says whether the scope was absent or
changed, never the scope digest. Each pass logs one
eviction summary against these caps, counts oversized responses rejected at
admission, and splits its misses into responses it evicted itself and ones not
cached. Legacy poll states still decode. A malformed
whole state or incompatible *poll-state* schema remains an error, rather than
silently losing waiting asks: do not delete that state to repair its disposable
responses. The file is parsed before the response bounds are applied; these are
retained-data bounds, not an input file allocation bound.

Full shared REST reads revalidate their own ETags on every access. A 304 replaces
the body with the validated representation; a present Link replaces pagination
metadata, while an absent Link retains it. There is no TTL or issue-`updatedAt`
shortcut for comments, timelines, reviews, checks or relationships. GraphQL
item reuse is [opt-in](pass/graphql-reuse.md#graphql-item-reuse-github). The existing `Kept` hold-only read deduplication is
retained; it does not authorize starts. Explicit live poll reads bypass the
shared cache, as do shared reads during start/recovery admission. Writes,
including ambiguous failures and GraphQL mutations, keep REST validators: a
cached REST body is served only after a conditional read, so a resource a
write changed answers 200 with its new body. Poll writes still discard their
local response index; a pass that wrote does not carry old slim responses into
its next state. All pagination,
coverage errors, per-pass time/request reserves and the existing 304-refund cap
remain in force. No action ledger or budget counter is stored in this cache.

The `cache:` line separates validator hits/misses (misses split as above), observed 304s, transport
network sends (including retries), charged requests and GraphQL points. Network
sends count API transport calls and explicit download redirects, not broker
traffic, TCP attempts or redirects internal to an HTTP library. A transport
without counters reports `unavailable`, not an inferred wire count. The existing
summary's 304 count is the capped number of refunded requests, not all 304s.

#### Measurement and remaining acceptance

`cargo test --locked -p board-forge response_cache_recorded_steady_state_comparison -- --nocapture`
traces a representative October 23 pass recording, with **synthetic** ETags over
the recorded bodies. Cold: 49 charged requests. Equivalent repeated steady
states: warm 43 charged requests, 56 transport sends, 13 refunded 304s and 43
GraphQL points; response data lost: 49 charged, 56 sends, 7 refunded 304s and 43
points. Decisions and planned starts agree. The lost-cache pass can still obtain
304s from responses read earlier in that same pass. These are offline transport
measurements, not hosted GitHub rate readings or evidence of deployed savings.
Applying replay coverage now compares the exact emitted writes for serialized
cold, warm and lost-response state, preserves pending intake/refusal records,
and proves a rerun after response loss does not repeat a dispatch. It also
injects a new hold label or occupied capacity after the first start, verifies
the final capacity read bypasses validators, checks that the writes keep the
warm representations while a REST resource changed after the start reads
fresh, and loses a dispatch reply to exercise forge-receipt recovery from a cold
rerun. Applying merge and stop-label replays cover cold, warm and lost responses too: a hold added between discovery
and the final live GraphQL recheck prevents both writes. Unheld controls actually
merge the pinned head or post the stop label, and stop-comment evidence bypasses
validators. This covers concurrent holds, not every possible concurrent change
to reviews, checks, head or label ownership.
The test prints the hottest exact GraphQL queries and REST URLs; repeated
dispatch-run status listings are among the REST hot spots. GraphQL dominates
this fixture. No hot issue-state/labels/assignees/timeline conversion is shipped
by this partial change; proving equivalent complete REST semantics and measuring
those conversions is still needed. The well-under-half target against roughly
645 charged requests, reduced wire traffic, and comparable hosted applying-pass
logs are **not met**. Service options (b)/(c) remain deferred.

#### Caller deployment follow-up (tracker)

This checkout cannot carry a change or file an issue in the caller repository.
The concrete follow-up for `cgwalters-forge/tracker` is:

* `.github/pass.json`: set `state` to `.state/agent-board-poll.json` only after
  the confidentiality and writer conditions below have been established. Update
  the agent-board pin to the reviewed version.
* `.github/workflows/poll.yml`: restore that path immediately before the serialized
  applying default-branch pass, and save it only after that pass. Use pinned
  `actions/cache/restore` and `actions/cache/save`, a new immutable key per run,
  and a compatible-version restore prefix. Missing/evicted/refused restore or
  failed save means cold response reads, not skipped gates. Do not grant preview,
  fork, PR or agent-produced code access to the poll's writable state.
* Audit **all** default-branch cache writers and reusable workflow callers, not
  merely poll.yml's key prefix. Only the serialized applying poll may write
  trusted response state. Set other jobs to `cache-mode: read` or `none` as
  appropriate, and do not opt low-trust triggers into cache writes.

GitHub's [cache access reference](https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching#cache-access-for-low-trust-workflow-triggers)
(checked November 8, 2026) grants default-branch writes by default to push,
workflow_dispatch, repository_dispatch, delete, registry_package, page_build
and schedule runs. Other default-branch triggers default to read-only but can
explicitly opt into writes. Caches are shared between workflows on the same
ref; a key prefix is not authorization. PR merge-ref caches are not restored by
the default branch, **but fork PRs can read base/default-branch caches**. Cache
contents are not authenticated. Scope hashes and checksums do not fix this.

**Do not upload this entire state to a broadly readable Actions cache.** REST
responses and pending intake can include private payloads and repository names.
Option (a) deployment remains blocked until tracker provides a reviewed storage
confidentiality/writer boundary or an explicitly public-only export that leaves
pending intake out of that disposable archive. No encryption protocol, second
cache or private-payload export is added here. Keep existing protected durable
state separate from disposable archive loss; losing an archive must not erase
waiting asks. The caller follow-up must verify actual cache-mode enforcement,
restore provenance, concurrent-run serialization, cold failure behavior and
comparable cold/warm hosted logs before claiming savings.

### Dispatching machine work

With `unstall: true` (the pass's `pr.unstall`, still off by default), a
completed rebase run that published no new head gets a fresh rebase run
after the successful-push grace period only while `rebaseRounds` has room.
Exhausting that budget stops for the operator without spending fix rounds.
Running and ambiguously dispatched runs still wait;
outage refunds and operator-answer gates are unchanged.

The same setting continues a harness-placeholder or partial PR even without a
checkpoint, within `continuation.rounds`. Its implement/fix-kind brief asks it
to finish the issue's work, test it, and write a commit message fit for the
whole PR's title and description. `unstall` also enables the existing retitle
step, which copies that message only after the changed, ready head
is approved and green. Foreign authors, explicit holds, operator approval,
scope and fix bounds still apply. Existing `needs-human` labels are not
automatically removed: their stop markers discarded round/queue evidence,
and label ownership is not proved by the PR's title. A person must release
those historical stops; new machine work takes the recovery paths instead.

An approved clean head is enqueued even when an earlier queue entry touches
the same files or its file listing is incomplete. GitHub orders and tests
the merge groups. A conflicting head can still wait for that entry before
rebasing; human removals, review requirements and merge policy still hold.

The concrete threat addressed by `mergeQueue.fixedFlakes` is treating an
arbitrary failed check or a person's removal as permission to reset queue
retries. This optional trusted configuration (empty by default) names exact
marker job/step signatures and a fix PR in the same repository:

```json
{"mergeQueue":{"tries":3,"fixedFlakes":[{"repository":"owner/repo","number":99,"jobs":["job rust failed at step Run cargo test"]}]}}
```

At most 20 declarations, each with at most the existing queue job bound, are
accepted. Only recorded repeated failures or exhausted retries qualify; all
recorded failed signatures must match one declaration, and a recorded list
that fills the queue job bound (20) is not matched: it may have been cut, in
this pass or in a marker written before, and the job left out may be a real
failure, so the removal keeps normal handling. An open fix holds as
machine work. Its merge must be read from GitHub, onto this PR's base branch,
after the removal. Then the head gets one recovery, recorded before enqueue
in `queue.flake_retried`; it cannot reset again at that head. Unknown jobs,
closed-unmerged fixes, older fixes, other bases and manual removals retain
normal handling. Reads and writes use the existing pass budgets and caps.

`agent-board poll` follows the bot's pull requests, one pass a run:
it prints the operator's and the bot's activity from the events of every
repository on the board (given by `--owner`/`--project` or `--snapshot`) and of
`--watch`/`--follow`, a step for each of the bot's open pull requests in the
`--follow` repositories (keyed on the latest submitted review of the head by the
operator, or else, with `--review-workflow`, by the review job as
`github-actions[bot]`, matched by its fixed user id; not a status and a VERDICT
comment), and when the next pass is due
(five minutes while anything changed or a pull request is in flight, doubling
while idle, at most six hours apart). GETs are conditional against a disposable
state file; the pull request query is GraphQL and is not. `--dry-run` takes no
step. `--apply` takes its steps with the bot's `GH_TOKEN` (checked to be
`--bot`'s, as only the bot's markers and claims are read back):
merge an approved green head (pinned to the head that was read), enqueuing it
when the base branch's rules require a merge queue, otherwise using an allowed
repository merge method (rebase, squash, then merge in preference order).
Queue admission also uses `expectedHeadOid`; GitHub owns revalidation after
admission. Already queued and auto-merge-enabled requests are skipped, never
enabled as a fallback. Label `needs-human` with the marker comment, and start a fix run
through the caller's `--dispatch-workflow` with `DISPATCH_TOKEN`, within the
pass's `--max-dispatch`, pool pacing and `wip`, counting the runs in flight
and every run the pass started, as stage 4's starts are (agent-board#1025).
With `reviewPools` the review job's runs in every followed repository are
counted before the first start, the approved and intake turns' included,
with the starts reserved in the last ten minutes whose run is not listed yet
(one more read of the repository's recent comments), and before those turns
the runs in every repository with the bot's open pull requests that `authored`
may add. Without a `wip`, as a standalone poll or a pass with no work to schedule, it
starts at most three a pass. A pass claims each fix round with a
comment naming the marker comment it decided from, and only the earliest claim on
that comment, while that marker is still the newest, starts a run. The winner
writes the round's marker over its claim, so a round is one comment. A claim
that lost is kept: the read-back pages by number, so a deletion while another
pass reads would shift a page past the claim it must see. Markers are otherwise only added: each
`needs-human` stop is a new comment, and the one later write is a round's run
id, into its own comment. A round's comment is a person's to keep: deleting it
leaves the marker it was claimed from as the newest, and the round is counted
again. Readers use the newest round or stop marker by creation id, so a
late result cannot roll back a newer round or stop, and each removal of the
label is claimed from a stop of its own. Queue-only markers carry `queue_only`:
their newer queue state is read separately, without replacing the round's
identity or accounting, including while its winning claim is being patched.
A queue write after a reset records `queue_reset_from`, clearing only that
stop's state without changing the identity a concurrent reset claim names.

With the pass's [`pr.foldRounds: true`](pass/configuration.md#one-configuration-file) (off
by default; a standalone poll's `foldRounds`), routine progress leaves one current
comment on the thread rather than one per event (agent-board#691). Once a
pass writes a marker over its claim, for a fix, rebase, continuation or
operator-comment round, a refund, a check rerun or a review start, the bot's
marker that claim was decided from is minimized as outdated, at the end of the
pass and after its other writes, so that it never spends a request a round
needs. A folded marker is still read back as every marker is, and GitHub shows
it collapsed with its date, so the thread keeps the history. A comment that
asks a person to act is never folded: a `needs-human` stop or a stale close is
added as before and left visible, and a round started from a stop (a reset or
an answer) folds nothing. A pass folds at most 20 markers, as one write under
`--max-writes`; a fold that fails or is held is a line, not an error, and is
not tried again. A claim that lost, a queue-only marker, and agentic-job's own
run-status comment are not folded; agentic-job keeps that one comment per item
edited in place (cgwalters-forge/agentic-job#3057). gh-aw's
`hide-older-comments` hides older comments the same way.

A pass with `assignHolds: true` (off by default) requests the operator's PR
review instead of adding `needs-human` when it stops on a ready PR. GitHub
rejects review requests on drafts, so draft stops keep their existing label
hold; the poll never marks unfinished work ready to request review. The request precedes the
stop marker, so an interrupted write still holds the PR. While that review is
requested, no poll work runs on the PR; a missing or truncated reviewer list
also holds it. Submitting a review or removing the request releases the stop
and permits fresh rounds. Comments alone do not release a review-request hold;
`operatorAnswers` and `staleDays` still apply only to labelled stops. Existing
labels remain holds and are not automatically migrated. A standalone poll
takes the same top-level `assignHolds` in its `agent-board.json`, so a pass and
a standalone poll of the same PR hold it alike.

The hold diagnostic says `operator review pending; requester unknown`: the
requested reviewer is not evidence of who asked. Bot-created requests still
hold. When the existing authenticated bot marker records a stop, the diagnostic
also names that recorded pass stop, links its comment where available, and
distinguishes the current head from an older head (or an unknown recorded head).
This is stop evidence, not attribution of the review request. A request written
before an interrupted stop-marker write still holds without recorded-stop
evidence. Missing or truncated reviewer reads retain their incomplete-read hold.
No timeline reads or additional settings are used; labels, release/reset rules,
and typed operator-wait/status routing are unchanged.

A stop is added after its label or review request, and
`--apply` reads the comments before the label and without the response cache,
so a stop another pass is still writing is not taken for a reset. Steps are taken in `--follow`
repositories only, besides the runs `operatorComments` starts (below); the board widens what is read, not what is changed. The
workflow, its bounds and the tokens stay in the caller's repository. Promotion
is now the standalone [`agent-board promote`](cli.md#agent-board-promote)
command, not a poll or pass stage: only the operator's `/promote` command after
the observed current-head push is a trigger, never an approving review.
Preview evaluates command/head, policy, stack, provenance, distance and DCO.
Explicit caller opt-in plus `--apply --max-writes` can publish one upstream
draft or update a same-head PR, after fresh gates and current-head operator
approval. No ready changes, pushes or fork closure; DCO rewrites hold, and
bot-fork staging remains unverified ([contract](architecture.md#promote)).
Every workflow of a repository reviews as the Actions bot, and a
branch of the repository could add one that approves its own pull request, so
the bot's review counts only where the pull request's own workflows cannot
review (the bot's pull request from its fork into a public repository, on
any branch of the fork, `dispatch/` or another such as the release train's,
which also get fix and rebase rounds (agent-board#142); its workflows get a
read-only token) and only where the run its marker names
is a `pull_request_target` run of `--review-workflow` for that head that ran
while the review was submitted, which keeps out the repository's other
workflows. With the pass's `pr.reviewPools`, a `workflow_dispatch` run of it
from the repository's default branch whose title names the pull request and
head counts too ([pass](pass/reviews.md#reviews)); whoever can dispatch it can write
to the repository. The pass claims each such start with the same protocol, a
claim of `review:HEAD`, and writes its reservation over the claim before it
dispatches, so no pass sends a head's start twice. Anyone who can push a branch to the repository (or change what the
review workflow calls) can still produce a verdict that counts: a push workflow
can copy the marker while the job runs, and a branch can be the base of a pull
request with the same head. Without the flag, and elsewhere,
only the operator's verdict counts; a `review` commit status is not a verdict.
The bot's own pull request from a branch of the base repository, or of a fork
it does not own, gets no fix round either, so without the operator's approval
it is not waited on as if a verdict were coming (tracker#968): its step is
`skip: no approving review of the head yet, and only OPERATOR's counts: not a
pull request from the bot's fork, left to its author`, or `…, and the review
job's change request does not count: …` where the job asked for changes.
The operator's verdict of the head outranks the job's either way. A pull
request labelled `needs-operator-approval` (any case), or that closes an issue
so labelled, is not merged or re-queued on the job's approval: it waits for the
operator's own approval of its head (agent-board#293). The label is read from
the pull request and the issues it closes, so anyone with triage access to
either can set it; the operator creates it in each followed repository. The
bot's token can remove labels too, so it guards against a merge by default,
not against a hostile bot. Activity is
printed, not yet handed to a controller pass, and
the events API serves one page of 100 a pass, so a busier gap is reported as
such. A pull request with more labels, reviews or commits than its one query
reads, or that closes more than 10 issues or one with more than 50 labels,
waits rather than being decided on part of them; its head's checks are read on
for up to 5 pages of 100, and past them, or if the head moves or the count changes between pages, it waits too. Of a check that ran more than once
(by the same app, workflow and event), only the newest run counts. Required checks come from the base branch's rulesets and its classic
protection; a required check that never reported is pending, and a protected
branch whose requirements cannot be read is an error. Where the base has no
merge queue, the poll's own merge is the last gate, so every check on the head,
required or not, must have passed, been skipped or be neutral, but for an optional
`review` status (agent-board#163); a failed optional check gets fix rounds as a
required one does. It has been exercised against recorded responses only.

## Draft review result contract

The [pass's opt-in draft route](pass/reviews.md#midstream-draft-buckets-opt-in-producer-slice-of-648)
is the producer slice of #648. The result producer must submit an Actions-bot
`COMMENTED` (or `APPROVED`) review at the inspected head, containing exactly one
JSON fence named `agent-board-draft-review` and the existing single gh-aw run
marker. The pass reads the Actions bot's newest `APPROVED` or
`CHANGES_REQUESTED` review of the head, its approval-withheld comment, or a
`COMMENTED` one that cites a run in the draft's repository and whose fence
names this repository, pull request and head; other comments neither supersede
a result nor steer review intake. A change request, a withheld approval, or a
newer approval without a valid result, means deep. The actions wrapper does
not publish an approving review for a classifier, since a ruleset that accepts Actions-bot
approvals could count it toward merging. Accepting a comment widens who can
post one: any base-repository workflow with `pull-requests: write`, even where
Actions may not approve. The run, writer-job and submission-window checks still
apply, and a forged result buys only a label. The review state never decides quick
or deep, and a commented result is not read as a merge approval: the pass never
marks ready, merges or approves from a classification.
This is not a PR-body annotation, label or arbitrary comment. For example
(the title/description must be the exact current PR strings):

````markdown
```agent-board-draft-review
{
  "schema": "agent-board/draft-review/v1",
  "repository": "cgwalters-forge/bootc",
  "pr": 1,
  "reviewed_head": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
  "title": "docs: Correct spelling",
  "description": "Correct a spelling error in README.",
  "semantic_diff": "pass",
  "description_assessment": "matches",
  "change_category": "docs",
  "risk": "none",
  "evidence": "Inspected README diff: spelling only; no behavior changes",
  "reason": "Small mechanical correction with a matching description"
}
```
````

Unknown fields, duplicate fences, unsupported versions, mismatching repo/PR/head
or edited title/description invalidate it. `semantic_diff` must be `pass`,
`description_assessment` must be `matches`, and `risk` must be `none` to allow
quick. Any other value, including unknown/failed semantic review, forces deep.
`change_category` must be `docs`, `dependencies`, `ci`, `mechanical` or
`narrow_fix_with_test`; categories are attestations, not inferred from paths.
The reviewer must actually inspect the diff/description and supply concrete
evidence/reason, each nonempty, single-line and at most 1024 bytes
(`MAX_REASON_BYTES`). The whole review body is at most 8192 bytes
(`MAX_RESULT_BYTES`); larger evidence is deep, not silently truncated into quick.

The optional `architecture_findings` field is the architecture reviewer's
section (tracker#1228), a list of strings: absent when that pass skipped the
PR, `[]` when it ran and found nothing. Either way the criteria above decide.
Any finding makes the draft deep whatever the other criteria say, and the
published reason is `architecture review found N finding(s): ` followed by
the first finding (agent-board#651).

Provenance requires the immutable Actions bot identity, a review of the current
head, a real successful completed run of the configured per-repository review
dispatch workflow, matching repository/default branch/head title, submission
within its latest attempt, and a bot-authored durable reservation for that head
preceding the run. It also reads **one page**, at most 100 jobs
(`MAX_REVIEW_JOBS`), of that exact attempt. Exactly one job must match the
reserved name `agent-board-review-result-v1` (`RESULT_JOB`) or GitHub's
reusable-workflow form `CALLER-JOB / agent-board-review-result-v1`, with one
nonblank caller job name and the exact ` / ` separator. Nested caller prefixes
and other names that merely contain the reserved name do not count. That one
job must be completed and successful, name the same run ID and contain the
review's submission time in its start/end interval.
The trusted default-branch caller must reserve that job name for the independently
checked review-result writer, conditional on `kind=review`, and must not execute
the untrusted head with its write token. A general implementation job with a
review-shaped title cannot attest a classifier result. Missing/partial jobs or
an old caller without this writer contract means deep. As with existing review
provenance, trusted base-repository workflow writers can impersonate a job;
this is not protection from a compromised configured caller. These checks do
not widen the dedicated workflow/public-bot-fork merge-verdict boundary.

Deterministic vetoes apply **after** verified semantics. Named conservative
limits are `MAX_QUICK_FILES = 5` and `MAX_QUICK_LINES = 150` added/deleted lines
total. Read one page of up to 100 PR files; require its length to match
`changed_files`, no next page, recognized statuses, nonzero known changes and
a textual patch. Check both names of a rename. Binary/missing diffs, unknown
paths or size, and incomplete reads are deep. Known-safe candidates by base
repository name are deliberately narrow:

| Repository | Candidate paths, still subject to semantic/risk/size/CI vetoes |
| --- | --- |
| bootc | `README.md`, `CONTRIBUTING.md`, `Cargo.toml`, `Cargo.lock`, Markdown under `docs/` or `site/src/content/docs/`, `.github/workflows/docs.yml` |
| composefs-rs | same four root files, Markdown under `docs/`, `.github/workflows/rust.yml` |
| bcvk | same four root files, Markdown under `docs/`, `.github/workflows/ci.yml` |
| rpm-ostree | same four root files, Markdown under `docs/` or `man/`, `.github/workflows/docs.yml` |

All other repositories/paths are deep, including source/test paths: a narrow fix
with a test is **not automatically quick**. Before the allowlist, case-insensitive
path substrings `boot`, `install`, `gc`, `garbage`, `lock`, `disk`, `format`,
`security`, `policy`, `selinux`, `ima`, `signature`, `privilege` veto quick;
the exact root dependency lockfile `Cargo.lock` alone is exempt from the `lock`
substring veto. This intentionally overclassifies docs about risky areas too.
Source trees are unknown/deep for each repository, so boot/install/GC/locking,
on-disk and security-policy implementations cannot slip through an unlisted
repository-specific source layout. A reviewer must additionally veto these
semantic changes even in an allowlisted manifest or CI file. These rules can
only reject quick; they cannot attest semantic correctness.

CI must have a complete nonempty current-head check inventory, a SUCCESS
rollup and no failed/pending/missing required checks. Read pagination through
the existing five-page check bound and the base's classic protection/rulesets;
unknown rules, missing counts or a changing head force deep. Reevaluate each
pass, not just on pushes. Retargets require a review run started after the
last base change. Missing/stale evidence and review failures remain deep/pending;
the classifier never starts fix work to make a draft quick.

## Failed checks before fix rounds

`pr.waitRunnerTimeouts: true` in pass (`waitRunnerTimeouts: true` in standalone
poll) keeps confirmed GitHub Actions runner queue timeouts pending on the bot's
PRs in its own organization. It is off by default. The poll looks for GitHub's
24-hour runner queue timeout annotation on a cancelled Actions check and
confirms that the job for that head had no assigned runner and no steps. A
cancellation alone does not qualify. It examines at most five candidates per
PR within the normal request budget. A confirmed timeout won't trigger a fix
round or a stop, but it doesn't make CI green. Other failures still count;
existing operator holds aren't released.

For a midstream fork, fix the workflow on the fork as well: skip the job before
runner selection if the fork doesn't serve its `runs-on` labels, and record the
job, labels, and reason in the fork's notes. For example, in
`cgwalters-forge/bootc-dev-actions`, the `test-bootc-host-setup-rhel10` job in
`.github/workflows/test-actions-pr.yml` requests `rhel10-x86_64-16c-64g`.
Keep such a skip fork-only; don't carry it upstream or treat it as a passing
RHEL test.

A transient CI or infrastructure failure can spend the paid fix rounds on
work the agent cannot repair, then leave the PR at `needs-human`. The pass's
[`pr.checkReruns: true`](pass/reruns.md#reruns) (off by default; a standalone poll's `checkReruns`)
offers the failed Actions checks one rerun before a fix round or stop. This
extends the existing rerun path, not a new workflow dispatch or failure classifier.
It enables only check retries and their recovery wait, not failed agent or
review-run recovery or stacked-retarget branch updates. Omission and `false`
leave it off. Legacy `reruns: true` still enables this path and all its other
effects, even with `pr.checkReruns: false`.
Only completed `failure` runs on attempt 1, created within the last day, in
the PR's repository and for its current head qualify. Status contexts and
runs without a workflow ID or event do not qualify. The existing check
selection, bot-fork scope, holds, review gates and per-pass caps still apply;
an in-flight fix round, operator answer, stack operation or explicit queue
stop is not displaced.

The chance belongs to the head and check (workflow ID, event and check name),
not its run ID and not the whole head. A different check failing later on the
same head may get its chance; a fresh run of an already retried check cannot
get another. If any failed check has already used its chance, the failure
goes to the normal fix/stop decision instead of retrying its peers, after a
failed review run's full restart, which still comes first. Failed
jobs in a shared run are rerun together, once; attempt 2 is never rerun.
A full restart of a failed review run waits while the pace holds the pool the
run's title names or, for a legacy `pull_request_target` run whose workflow
picks its own pool, `reviewPools` or else the fix pools, and the head waits
with it rather than take a fix or stop ([reruns](pass/reruns.md#reruns)).

As with rounds, the poll claims and records the reservation before the POST.
Its authenticated `tracker-poll` comment records `checks_rerun` (head),
`checks_runs`, `checks_keys` (the check identities), `checks_at` and `checks_from`
(the claim identity). Older comments remain receipts through resets and returns to a head; legacy
receipts without identities conservatively spend the whole head's chance.
The claim names the head and preceding marker, so overlapping passes deciding
from that marker contend even if they read different failed-check rollups.
An ambiguous or refused POST never buys another try. These writes and the
rerun POSTs form one write step under `--max-writes`, not an agent dispatch
or a charged fix round; reads use the existing check and request limits.

The existing recovery wait applies: attempt 1 or an orphaned claim waits up
to ten minutes; an in-progress retry or stale failed rollup of its run waits
up to a day from reservation, then needs a person. A successful old retry
does not wait on a different run's later failure. A completed second failure
returns to the usual fix/stop decision. Green results still need the normal
review and merge gates. No new fix-round delay is added.

The motivating [actions#154](https://github.com/cgwalters-forge/actions/pull/154)
is evidence for avoiding premature fix work, not proof that this rerun heals
its egress refusal: its same-run second attempt also failed, while fresh CI
after a merge from main passed. This rule tries once without diagnosing the
failure; it does not start fresh CI or weaken the egress policy.

## Configuration

`poll --config PATH` reads the caller's repository-owned `agent-board.json`:
`operator`, `bot`, `dispatchRepo`, `follow`, `dispatchWorkflow`, `reviewWorkflow`, `fixPools`, and
optional `maintainerReport`, `mergeAuthors`, `queueOnlyRepository`, `toilFixPool`, `conflictFixPool`, `kindPools`, `mergeQueue`, `continuation`, `diagnosticPool`, `operatorComments`, `notifications`, `brokerOutage`, `operatorAnswers`, `rebaseRounds`, `pace`, `lockCollaboratorItems`, `repositoriesPerPass`, `generatedBy`, the pass's top-level `assignHolds` and `openPrCap`, and the pass's `pr` keys below. File settings override the
corresponding flags. Every reader of the file (poll, supervisor, `ask`,
`--board-config`, `reconcile plan --config`) refuses a top-level key that is none
of these and none of the other commands' sections (`board`, `statusReconcile`,
`epics`, `decisions`, `schedule`) or the caller's scheduler's (`coordinator`,
`source`, `branch`, which agent-board ignores): every option ships off, so a
misspelt one would otherwise leave its feature off silently. The supervisor's
`agent` object likewise refuses unknown keys, and `agent.kinds` a kind it
cannot dispatch. The
workflow must check this file out from its trusted
default branch, never a dispatched head or dispatcher-controlled workflow input.
The board and `watch` still only widen activity reads. No account or repository
is built into these settings. `mergeAuthors` defaults to empty; these authors
are merge-only, cannot start fix or continuation runs, read fix markers/runs,
or receive `needs-human`, even on harness-shaped branches. Existing review
provenance requirements are unchanged: outside the public bot-fork harness,
only the operator's head approval counts.
Unfollowed authors are reported as skips, including when the pull request query
disagrees with the open-list author; they do not count as pass errors. API and
repository failures still count as errors, without stopping other repositories.
A repository whose events or open pull requests answer 404, as one a merged
configuration change named by mistake (agent-board#683), is not an error: the
pass prints `warning: OWNER/REPO was not found (404); fix its entry in the
configuration`, decides nothing there, and goes on.

The file's top level also takes the keys of the pass's
[`pr`](pass/configuration.md) that change what the poll decides, read by the same code with
the same names, types, defaults, bounds and meaning, so one `pr` block gives one
policy either way: `maintainers`, `checkReruns`, `unstall`, `stackRecovery`, `directionFirst` (`operatorComments`
and `notifications` read before the followed repositories rather than after
them), `ownerBranches`, `ownSpaceOnly`,
`foldRounds`, `reviewPools`, `reviewDispatchRepositories`,
`draftReviewRepositories`, `readyFirstPartyDrafts`, `headOwners`, `noMerge`, `operatorPaths`,
`staleDays`, `fixRounds` and `stalledHeadReports`, besides `mergeAuthors`, `toilFixPool`, `conflictFixPool`,
`mergeQueue` and `rebaseRounds` above. As in the pass, `reviewPools` needs
`reviewWorkflow`, and `reviewDispatchRepositories` names only followed
repositories. Under the pass, `unstall` also refuses a configuration that
leaves a work repository unfollowed, so no work repository's pull requests go
unseen. A standalone poll has no work repositories, so it checks nothing of the
kind: `unstall` acts on the pull requests of its `follow` list only, and those of
a repository left out of it are still never seen.

The pass's top-level `assignHolds` (a boolean) and `openPrCap` (1 to 100) are
read the same way, with the same types, bounds and PR follow-up decisions;
omitted, both stay off as before. `assignHolds` holds a stopped ready PR on
the operator's review request ([above](#one-pass)). In a standalone poll
`openPrCap` covers PR follow-up only: the oldest-first wait behind older
overlapping PRs described in
[repository PR backpressure](pass/pr-backpressure.md#repository-pr-backpressure), and a merge
waiting behind a queued one. Its open PR read is bounded, so a repository with
more than 1000 open PRs, or a malformed list, is an error rather than a walk. It does
not schedule issues or hold implements, which only the pass starts, and no
summary prints the counts.

`maintainers` is a top-level list in `agent-board.json` (`pr.maintainers` in
`pass.json`). It prevents the central poll from competing with a repository's
own PR maintainer. Entries must be exact `OWNER/REPO` names (no globs or
organization objects) in the resolved `follow` list, matched without regard to
case. Omit the key or use `[]` to keep ordinary follow-up. Preview and apply
both log one summary of the handover and take no PR steps there, even for a
single-PR selection. In particular there are no rounds, reruns, merge or
queue actions, unstall, markers, or status comments from PR follow-up.
Activity and maintainer-report queue reads still include the repositories,
and the pass's Status, holds, promotion and sessions keep their usual scope.
Drain in-flight central rounds before enabling an applying maintainer; this
setting does not cancel existing runs or disable the pass's separate
`fixPlans` scheduling. Check pending fix plans before handover as well.

#### Check overlap decisions offline

Run from the agent-board root:

```sh
cargo test --locked -p agent-board --bin agent-board standalone_and_pass_preview_the_same_open_pr_cap
```

The test loads [the single-repository config](../fixtures/poll/maintain-shadow.json)
generated by `just maintain-shadow-config .github/pass.json cgwalters-forge/agentic-job`
in `cgwalters-forge/tracker` at `032ce2095ccaedabf2dd5af44ef9e57e96d45b19`.
It parses the real standalone `poll --dry-run --config` arguments and uses the
normal poll runner. A central pass preview uses the matching PR settings
narrowed to the same repository. Both start with empty state and read the same
synthetic responses at a fixed clock, with the same synthetic fix bounds.

All 12 open bot PRs have complete changed paths. An older PR has a fix round
running; two younger PRs have requested changes. Both previews must hold only
the overlapping candidate behind the named older PR and propose a fix for the
disjoint candidate. With only `openPrCap` removed, the standalone preview must
propose both fixes. The test transport fails on unexpected reads and writes
and cannot fall back to the network. This checks decision parity for those
inputs, not live GitHub responses, the historical cap of 6, or the behavior of
the full deployed pass or an applying poll.

### Maintainer report

`maintainerReport` is absent by default: no report reads or writes. Set it to
`{"repository": "OWNER/REPO", "issue": 1356}` in the trusted caller's
`agent-board.json` to publish a machine-readable readout after each standalone
`poll` pass. The hosted `pass` builds its poll policy from defaults and its `pr`
keys, which have no `maintainerReport`.
The target must be an issue, not a pull request. By default it must be private
and gets the decision report described below, with any follow set. Set
`"publicQueues": true` inside `maintainerReport` to publish a smaller snapshot
to a **public** destination instead. The fence and `schema` are both
`agent-board/public-merge-queues/v1`, and the only other fields are
`generated_at` and `merge_queues`. The queue map uses the entry format below
but covers the entire resolved follow set, even repositories the poll didn't
decide this pass. The public snapshot includes no poll decisions, wait reasons,
queue events, coverage or error counts. These can reflect private activity
even when the affected pull requests are public.

For public publication, each queue read must also confirm the repository is
public. A non-public, unreadable or incomplete source refuses the entire
publication with a poll error without changing any pull request decision.
Watch-only repositories aren't sources. The configured mode determines the
payload and never falls back to the full report. The poll checks destination
visibility just before publication. This cannot prevent a visibility change
between the final check and the write, nor remove an older comment. Never make
a repository containing a private report public; editing a comment does not
erase its history. Use a fresh public issue in a repository that does not
contain private reports.

The bot finds its comment by the leading marker
`<!-- agent-board-maintainer-report -->` (private report) or
`<!-- agent-board-public-merge-queues -->` (public queues), creates it if absent, and otherwise
edits it only when the full body changes. It ignores another author's marker.
Like the holds publisher this is an edited snapshot, not an event log; callers
should serialize passes targeting the same issue to avoid racing creation.
The generated time is part of the content, so a later pass normally updates it.
Publication runs last within the poll's 500-request budget. A refused read or
write is reported as a poll error, not a reason to undo or reconsider PR steps.
A body over 60,000 bytes is refused rather than silently publishing a partial
inventory.

In `--dry-run` the fenced block is printed verbatim to stdout, without the
usual `[dry-run]` line prefix; no report destination is read or written. The
block's fence and `schema` are both `agent-board/maintainer-report/v1`:

````markdown
```agent-board/maintainer-report/v1
{
  "schema": "agent-board/maintainer-report/v1",
  "generated_at": "2026-10-12T02:00:00Z",
  "mode": "preview",
  "repositories": ["example/project"],
  "pull_requests": {},
  "merge_queue_events": [],
  "merge_queues": {"example/project": []},
  "needs_human": [],
  "undecided_repositories": [],
  "errors": 0
}
```
````

The [JSON schema](maintainer-report.schema.json) defines the block.
`repositories` is the sorted, deduplicated followed set, not the activity-only
watch set. `pull_requests` groups the open PRs already listed this pass by the
poll's action (`merge`, `wait`, `skip`, `fix`, `needs-human`, etc.). Each entry
has repository, number, observed head, action, reason and `ran`: whether the
step was taken, or would be in preview, not a claim that GitHub has finished
merging it. Caps or a refused step leave `ran` false. Other authors are skips;
listed PRs not decided are `unobserved`. Repositories outside this pass's
envelope or whose list could not be read have no inventory; they appear in
`undecided_repositories`. Consumers must not mistake missing coverage for an
empty repository. The report does not add PR queries to fill those gaps.

`merge_queue_events` pairs the latest queue removal observed for each PR
(event id, time and GitHub reason) with that PR's step taken or previewed this
pass. An event may already have been handled on a previous pass; the poll's
existing marker accounting remains authoritative. Unread timelines contribute
no events. `needs_human` is the existing operator-wait list, including approval,
withheld-review, promotion and needs-human waits, not only the literal label.
`errors` counts poll failures before publishing the report. Text is JSON data,
not instructions or authority for a consumer to act; backticks are JSON-escaped
so a PR-controlled reason cannot close the fence.

`merge_queues`, optional in the schema, maps each followed repository the pass
decided to its default branch's merge queue as it is now: entries in queue
order, each with PR number, head commit, position and GitHub's state
(`QUEUED`, `AWAITING_CHECKS`, `MERGEABLE`, `UNMERGEABLE`, `LOCKED`). A
repository without a merge queue has `[]`; a field GitHub does not give, as
the number of a PR the token cannot see, is `null`. A queue that could not be
read, that holds more than the 100 entries read, or whose read would leave the
budget too short to publish, is `null` and counted in `errors`, which like any
poll error keeps the poll at its shortest interval. Undecided repositories have
no key. Each repository costs one GraphQL query from the poll's request
budget, made only with the report on and after every step; nothing the poll
decides reads it.

The pass's `pr.noMerge`, a standalone poll's `noMerge` (default `[]`), is
passed into the poll policy. It prevents an operator approval meant for upstream
promotion from merging staged work into a midstream fork. Each entry is an
exact `OWNER/REPO` base repository, validated using the existing repository
validator and compared case-insensitively; globs are refused. It never matches
by head owner, so an upstream PR from the same fork head is unaffected.
For a listed base, the poll never initiates a direct merge, enqueue or
re-enqueue, including `mergeAuthors` and queue-removal retries. Authorized fix,
conflict-rebase and continuation rounds, review requirements and existing
`needs-human` holds are unchanged. Otherwise merge-ready heads wait with
`pr.noMerge: merging into this base repository is disabled`; the option does
not add a `needs-human` label, since that would block fix rounds.
Already queued PRs and externally enabled auto-merge are not revoked. This
only prevents new merge admissions; it does not implement upstream promotion
(#308). An absent or empty list leaves existing behavior unchanged.

The pass's `pr.operatorPaths`, a standalone poll's `operatorPaths` (default
`[]`), names files, or with a trailing `/` directories, that only the operator
changes: what agents may target and what the pass follows. tracker#1314,
merged on the review job's approval, added a followed repository that did not
exist, and every pass failed on it (agent-board#683). A pull request that
changes a listed path, or whose changed files were not all read, merges or is
enqueued only on the operator's approval of its head, as under
`needs-operator-approval`; until then it waits with `pr.operatorPaths: it
changes PATHS; it needs OPERATOR's approval of the head`, one `approve` row on
the needs-you list. Paths are relative, without globs or dot segments, at most
50. Since GraphQL does not report a rename's previous filename, any rename
also waits for that approval, even if its destination is not protected.
Unread or unknown file change types likewise hold the pull request.
Rounds and reviews are unchanged.

An entry `FILE#/json/pointer` instead gates the JSON file `FILE` except the
value it names, including that value's whole subtree (agent-board#745). This
lets ordinary review change listed feature switches while every other value,
including one a later release adds, still waits on the operator. It is opt-in:
entries without `#` keep their meaning, and `[]` performs no reads or checks.
Use JSON Pointer escapes `~0` for `~` and `~1` for `/`; a pointer must start
with `/` and name an object member. The `#` separates the filename and pointer,
not a glob or URL fragment. Every entry also keeps its literal path meaning, so
an entry such as `config#/budget` that once gated a file of that name still
does, and only adds a gate on `config`. A whole-file entry for the same file
leaves nothing exempt. Never exempt `/operator` or `/pr/operatorPaths`: they
decide who approves and what is gated.

The poll compares parsed JSON at the exact base and head commit OIDs, less the
exempt values, reading each changed file at most twice, regardless of its number
of exemptions. Files must be regular JSON objects of at most 64 KiB; these reads
also count toward the poll's 500-request limit. Formatting and object-key order
do not matter; array order does. Missing and `null` differ. Added/deleted files,
unreadable or invalid JSON, missing commits and incomplete file information
still wait for operator approval; no patch-text inference releases a gate.
Review, current-head operator approval, and merge-queue admission otherwise
work as for whole-file entries.

For tracker `.github/pass.json`, replace only its whole-file entry in
`pr.operatorPaths` with exemptions for the switches ordinary review may change,
retaining the other entries (in particular the bounds TOML files):

```json
[
  ".github/pass.json#/assignHolds",
  ".github/pass.json#/pr/unstall",
  ".github/pass.json#/pr/foldRounds"
]
```

The caller-side setting is in `cgwalters-forge/tracker`, not this repository;
until it changes, tracker continues to gate the entire pass file.

An absent/empty `toilFixPool` leaves normal fix-round pool selection unchanged.
When set, only a first round with no failed check and either no rejected review
or wholly toil findings uses it. Review classification conservatively accepts
simple top-level formatting, rebase and message findings, rejecting ambiguous
prose, severe findings, code references, stale or cut reviews and conflicts
alongside rejected reviews. This is cost routing under the same fix bounds,
not an authorization decision. The pool is recorded in the marker so the next
round after toil uses `fixPools[0]`. An optional `conflictFixPool` takes such
a round, and a rebase round, where the pull request conflicts with its base;
absent/empty, those stay on `toilFixPool`. `kindPools.fix` supplies a pool only when
the fix-round list is empty; other kinds are not dispatched by poll.

`pace` (absent by default, which leaves pool selection as above) names the
usage snapshot the supervisor's pace check reads (`repository`, `issue`, `bot`)
and an optional `marginPercent` (0 to 100, default 0). With it, a fix round
takes a uniform random draw among eligible `fixPools` instead of the
next in turn, and a round, triage or continuation whose single configured pool
is held waits; so does every run with a configured pool while the snapshot is
missing or older than 45 minutes. A pool is held when its snapshot entry says
`hold: true` (shown until its `next_dispatch_at`), whatever the reason, or gives
a `hold` that is not a boolean; its room is `allowed_percent + burst -
used_percent`. Only an entry without `hold`, from an older snapshot, is held
here when its share used exceeds the share of its window passed by more than
the margin. Claude/OpenAI with no current reading wait, including under a spend
override. Other explicitly configured unpaced pools retain their eligibility;
none is added by the selector. Headroom, turn, configured order and duplicate
mentions do not weight a pool's chance. Each pass ends
with a `pools:` line naming every pool's mode.

`pace.speed` is a finite number at least 1 (default 1, unchanged pacing).
For a faster but still spread-out pace, set it to 5: the allowance becomes
`min(100, speed × elapsed%)`, and a pool waits when
`used% > allowance + marginPercent`. This opt-in calculation replaces the
snapshot's allowance, including for an explicit non-grant `reason: "pace-only"`
hold; the default retains the snapshot's burst-aware behavior above. Exhaustion,
missing usage and all other snapshot holds still hold. The `pools:` line names a non-default
multiplier (with no expiry for the global setting).

`pace.overrides` (absent by default) changes one pool's pacing for a while
from the committed file rather than by editing the margin and pool lists and
remembering to revert (agent-board#235). Each entry has a `pool`, a required
`until` (RFC 3339, at most 7 days ahead), a `mode` and an optional one-line
`reason`. In force, `spend` means the pool is not held by the poll's own pacing
and eligible spend pools are drawn uniformly before ordinary pools; a used-up window still holds
it until a fresh reading, even after its reset, and so does missing
usage, since an override lifts pacing, not caps. `hold` holds the pool
until `until` whatever its pace. `speed` uses a required finite `factor` ≥ 1
in place of `pace.speed`, without spend's selection priority. For example:

```json
{"pace":{"repository":"example/ops","issue":1,"bot":"usage-bot",
  "overrides":[{"pool":"claude","mode":"speed","factor":5,
    "until":"2026-11-15T00:00:00Z","reason":"use quota before reset"}]}}
```

Choose an `until` within seven days of the pass's clock. This bound prevents a
forgotten temporary speed-up from persisting indefinitely. An entry past its `until` is ignored and named
in the `pools:` line (`override for claude expired at …`), so a forgotten one
shows rather than pins behavior. A missing or past-the-bound `until`, an unknown
`mode` or field, a pool named twice, or a pool no setting names (each tier as
its pools) refuses the poll's configuration. The `pools:` line names each
override in force with its reason, and the supervisor's pace check shows it
as evidence, warning rather than failing for spend/hold; speed is checked against
the multiplied allowance. The pass's direct usage refresh reports pace and cap
reasons separately: an explicit non-grant `hold: true, reason: "pace-only"` with
usage below 100% can be released by speed or spend. The producer emits that
reason only when no window is exhausted. A legacy `"pace"` reason can conceal
an exhausted short window and remains authoritative, as do `"window"`, missing
or unknown reasons and non-boolean holds. An exhausted short window reports
`"window"` even when the pool is also over pace or its reset has passed without
a fresh reading. Window length and reset, with
`used_percent`, suffice to recompute speed allowance. Broker
consumer grants remain authoritative: neither speed nor spend enlarges their
allowance, and their entries lack provider window timing for recomputing speed.

Pools have tiers (agent-board#228): `fixPools` and each `kindPools` entry may
name a tier, `tier-1` or `tier-2`, instead of a pool, so that tier-1 work
spreads over claude and openai rather than going to one hardcoded pool. `poll
--pools PATH` reads the caller's repository-owned pools file (from the same
trusted checkout), where each pool has its `tier`
(1 to 9) and `"auto": false` keeps a hand-dispatch pool out of its tier. A
tier stands for its automatic pools: with `pace`, the run draws uniformly,
skipping held ones and waiting with the usual
message when all are held; without it, fix rounds take the tier's pools in
turn as listed `fixPools` do, and a `kindPools` run takes the tier's first pool. The dispatched run's `pool` input and its marker name the pool
chosen, never the tier. A tier the file does not give, a tier with no automatic
pool, a tier named without `--pools`, or a tier in `toilFixPool`,
`conflictFixPool`, `diagnosticPool` or `continuation.pools` (which name the
one pool a round must take) refuses the configuration. A configuration that
names no tier doesn't need a pools file and behaves as before. The supervisor's
executor reads its kind's tier from the pools file it already takes, and admits
a request for any automatic pool of it.

This changes new selections only, never an active job's pool. An explicit
operator/plan pool restricts the candidate set, not a preference to replace when
held. Non-pace snapshot holds and exhausted caps win over spend; administrative hold
always excludes its pool. Eligibility describes known usage, not a promise the
provider's next request cannot return 429. There are no new retries or dispatches.

`poll --fix-bounds PATH` (and `pass --fix-bounds PATH`) reads the caller's
agentic-job bounds file for its `fix` kind, tracker's
`.github/agentic-job/fix.toml`, from the same trusted checkout, never from a
dispatched head or a workflow input (agent-board#264). Every round the poll
starts is dispatched as that kind: fix, rebase (a conflict's included),
diagnostic, continuation and answer rounds, and a fix round on the operator's
comments. A pull request whose base repository is not in the file's `repos`,
or whose head branch is not in its `outputs.push_to_pull_request_branch.branches`,
gets none of them: no claim, marker, label or dispatch (only an earlier
answer round's interrupted stop is still finished), and the line says
`skip: left to the operator: head branch "ci-drop-grub-cc" is outside the fix bounds`
(or `repository OWNER/REPO is outside …`). It is not counted in flight, and
it is a `needs-human` wait on the operator, as the pass's needs-you list
reads it. On the
operator's comments the thread's line says the same and the comments are
handled, as for a `left to a person` thread. Merges and every other step are
unchanged. With `own_author = "LOGIN"` beside those `branches`
(agentic-job#3164), a pull request LOGIN authored is inside in a repository
`repos` does not list, as agentic-job's policy step admits it; the login
compares case-insensitively and the branch globs still apply. Without it, the
bot's own pull request in an unlisted repository is outside, as before.
Only those three keys are read; the rest is agentic-job's. A glob is
read only as `OWNER/*` in `repos` (owner and name compare case-insensitively)
and `PREFIX/**` in `branches` (any branch starting `PREFIX/`), and any other
`*`, `?`, `[` or `{`, a missing key or a value that is not an array of strings
refuses the file. This only saves the run the policy step would refuse; it
reads the bounds file and does not replace that step, which stays the
boundary. Without the flag nothing is checked, as before.

The flag repeats, as tracker picks one bounds file per repository
(`midstream-fix.toml` for its midstream forks, `fix.toml` for the rest). A
pull request is then inside where any one file admits both its repository
and its head branch; a repository one file admits paired with a branch only
another admits is refused, since no single file allows that run, and so is
an `own_author` from one file with a branch only another admits. The line
names the repository where no file admits it, and otherwise the head branch.
The pass's direction check refuses a repository that any of the files admits.

With the pass's [`pr.ownerBranches: true`](pass/configuration.md#one-configuration-file) (off by
default; a standalone poll's `ownerBranches`), a round is also skipped where
agentic-job's apply step would refuse its push (agent-board#598). Apply pushes
to a head other than the bot's own fork only where that head repository's
default branch has `.github/agentic-job/accept-owner-branches` naming it
(`owner/repo`) on a line of its own, as that repository's own workflows would
run the agent's commit with their secrets; a file a fork inherited names its
parent, not the fork. So for a round on any head but the bot's own fork, such
as a branch of the base repository itself or of a `headOwners` fork, the poll
reads that file (one request, cached by ETag) as apply does: a file of at most
4096 bytes, its lines compared case-insensitively. Where it is missing or does
not name the head repository, the round is skipped as above, its line saying
`skip: left to the operator: its head is a branch of OWNER/REPO, not the bot's fork, and apply pushes there only once OWNER/REPO's default branch has .github/agentic-job/accept-owner-branches naming it`;
where it cannot be read, the line says so and the round is skipped too. A fix
round on the operator's comments is checked the same way. This only saves the
run apply would refuse, after which the pull request was labelled
`needs-human` anyway; apply reads the file again and stays the check. Adding
the file is the head repository's own decision, made in a commit to its
default branch; the poll never writes it.

A repository whose default branch cannot carry the file, such as a fork kept
equal to its upstream, can be accepted by the caller instead, as apply accepts
it: the `--fix-bounds` file whose `repos` lists the pull request's repository
and whose `branches` admit its head branch lists the head repository, as
`owner/repo` or `owner/*`, in its `[github.outputs]` `own-branch-repos`
(agentic-job#5300). Then the poll accepts the round without reading the file
(agent-board#1305). Neither another file's list nor one admitting only by
`own_author` counts, since the caller picks the run's file by its target
repository. A glob in any other form is left out, so such a head's file is
read as before; apply checks the list again and stays the check.

With the pass's [`pr.ownSpaceOnly: true`](pass/configuration.md#one-configuration-file) (off
by default; a standalone poll's `ownSpaceOnly`), the poll writes nothing in a
followed repository outside our own space, the organization of `dispatchRepo`
and the bot's own account (agent-board#675). The bot has no say in an upstream
repository such as `bootc-dev/bootc`: creating `needs-human` there was refused
with a 404 that failed every pass, and a label or comment that went through
would be the bot's noise in someone else's project. So any step there that
writes, a fix round, merge, update, rerun, retarget or stop, is skipped instead,
its line saying `skip: left to the operator: OWNER/REPO is outside our own space
(pr.ownSpaceOnly), so the pass writes nothing there (STEP: REASON)`. That is a
`needs-human` wait, which the pass's inbox lists: the hold lives in the pass's
own state, decided again each pass, not in a label. An operator's comment there
starts no round, and `lockCollaboratorItems` locks nothing there. Every REST
write the poll makes is checked once more before it is sent.

The bot's own pull requests are the exception: the bot may always act on what
it authored, in any repository. On a pull request whose author is the bot, a
fix, continuation, rebase or answer round (with its claim and marker
comments), a rerun of the caller's run, a round given back, bringing it up to
date with its base, a retarget, and retitling it from its head are taken as in
our own space, as is a round on the operator's comments there. Their writes are
let through only on that pull request (its issue's comments and labels, the
pull request itself, and the edit of a comment), never elsewhere in the
repository. A merge, a stop's label or review request, a close, and a rerun of
the repository's own checks or review stay the operator's, as does every step
on someone else's pull request there. Where such a round cannot start, the
stop it would label is left to the operator with nothing written for it. The
same holds in a repository only the pass's `authored` sweep added.

With the pass's [`fixPlans`](pass.md#scheduling), stage 2 leaves a pull
request outside our own space to fix plans, its line saying `skip: fixPlans
follows upstream fixes through the midstream pull request`, unless the bot
authored it. On the bot's own, such as one it opened upstream from its fork,
it takes the same steps as above with or without `ownSpaceOnly`: its fix,
continuation, rebase and answer rounds start on its reviews and failing
checks, and a merge, stop, close or rerun of the repository's checks is left
to the operator as a `needs-human` wait, the reason saying `OWNER/REPO is
outside our own space, where fixPlans takes only the bot's own rounds (STEP:
REASON)` where `ownSpaceOnly` is off. The exception is a promoted one: where the head
repository is in our own space and a pull request there, open or closed,
shares the head, that midstream pull request is the round ledger fix plans
charge, and the line names it (`skip: fixPlans follows upstream fixes through
the midstream pull request OWNER/REPO#N`). So stage 2 and a fix plan never
start on the same pull request: the plan needs exactly one such midstream
pull request, and stage 2 starts nothing where there is one. Where they could
not be read, stage 2 starts nothing either.

`fixRounds` (1 to 5, default 2) is the fix rounds a pull request gets before
its budget is exhausted (agent-board#1025); each round stays one bounded agent
run. The polling job's approval-free bound is the caller's `fixRounds`, at most
five (agent-board#1141, [AGENTS.md](../AGENTS.md), [design](design.md)), so a
caller may set up to five without per-run approval. Every round past the old
two goes through the same checks as the first; a labelled or queued pull
request, for one, starts none. Exhausted, the pull request goes
to [agent recovery](#agent-recovery-instead-of-operator-parking-992) where
`agentRecovery` is on, else to `needs-human`. In pass it is `pr.fixRounds`.

`expireQueuedFixes` (pass: `pr.expireQueuedFixes`, off by default) reports a
fix dispatch that is still queued with no jobs past the existing seven-hour
run timeout, instead of reporting it as work in flight forever. The poll reads
at most one jobs page per candidate and requires a complete empty result.
Running jobs and unreadable or inconclusive results do not expire. The existing
round stays charged and the operator sees a wait without a label or a new
marker. Keeping the receipt prevents a replacement while the original can
still start, including if it starts late and pushes a new head before finishing.
The poll neither cancels the run nor refunds the round.

`expireQueuedReviews` (pass: `pr.expireQueuedReviews`, off by default,
agent-board#1416) does the same for the review job's run a head waits on: the
newest run of the dispatched review (`reviewPools`) or of the
`pull_request_target` review (`reruns`, `unstall` or `reviewFailureReruns`)
that is attributed to the head as before, by workflow, head and, for a
dispatched run, title. Where that run is still queued with no jobs past the
same seven-hour timeout, and was created after the base last changed, the
head's wait says so as an infrastructure stop that only a person moves,
listed for the operator as an expired fix is. It
uses the fix path's evidence check, so a run that started, has jobs, started
late or whose jobs read is unreadable or incomplete keeps its ordinary wait.
The stop writes nothing: no label, marker, cancellation, rerun, replacement,
fix round, released review slot or reservation, or merge. The review stays
required, failing branch CI still takes its own step, and each pass decides
again, so a run that starts or a review that counts ends the stop.

`staleRunHours` (pass: `pr.staleRunHours`, 31 to 168, default 48,
agent-board#1416) counts a run as ended, without a cancel attempt, once it
is still queued more than that many hours after it was created (and after
its latest attempt started, where GitHub gives that) and GitHub lists no job
for it at all, queued or started. GitHub can leave such a run queued for
days and refuse to cancel it. The check reads the same single jobs page as
`expireQueuedFixes`, and only for such an old queued run that the step would
otherwise wait on, so an approved, green pull request merges without it; a
run with any job, or whose jobs page is unreadable, keeps its ordinary
handling (agent-board#1450 tracks runs stuck with jobs). A stale fix run is
decided as a round that pushed nothing, charged like any other, so the next
round starts only within `fixRounds`; on the operator's answer or comments
it stops for them, never for `agentRecovery`'s triage. `waitPriorFix` and
`expireQueuedFixes` do not hold a new head's round for the previous head's
stale run. In the pass, a stale run holds neither its issue nor a WIP slot
nor lease admission. Just before a replacement starts, the poll and the
pass's fresh start checks read the stale run's jobs again; one that now
lists a job, or cannot be read, holds the round, or its issue and a WIP
slot, again. Review runs are not covered.

`waitPriorFix` (pass: `pr.waitPriorFix`, off by default, agent-board#1169)
keeps the ordinary walk from starting a fix, continuation or rebase round on a
new head while the fix recorded for the previous head may still be running. A
fix run can push its replacement series before it finishes, and the review job
can judge that head first; without the option a change request there starts a
second run on the same branch. The pass reads the marker's run and waits while
it is not completed, or, with no run id, until the round's timeout from the
marker's time, as the red-check and review turns already do. A marker older
than that timeout, a stopped marker, a legacy marker without a time and one on
the current head are not read. It spends no round and writes nothing; bringing
a branch up to date and stops are not held by it.

`stopLapses` (pass: `pr.stopLapses`, 0 to 20, default 0 for off,
agent-board#1329) lets a stop lapse once the PR's head has moved. With
`assignHolds`, a stop requests the operator's review, and that request held
the PR on every later pass even after a new head was pushed and approved. When
the bot's newest marker is a stop that requested the
operator's review for a head other than the current one, the operator's review
is still requested, and the operator has neither commented on the PR nor
reviewed it since the stop, and the newest of the PR's last 20 review request
events for the operator is the bot's request, made no later than the stop was
posted, the pass removes the request and decides the PR as
if the operator had removed it: merge if approved and green, otherwise review
or fix with fresh rounds. It logs `OWNER/REPO#N stop lapse: pass stop for older
head SHA removed OPERATOR's review request` for each one. It removes at most
`stopLapses` requests a pass, each one `--max-writes` step in a preview as in
apply; a preview says `would remove` and writes nothing. One either holds back
logs `stop lapse: held by …` and is a held step, so a
[change-driven walk](pass/change-walk.md#change-driven-pull-request-walk)
visits the PR again. A request someone
renewed after the stop, one the bot made after it (a later stop whose marker
was not written), or one whose event is not among those read, stays. A
PR with a person's `hold` or `needs-human` label, or more labels than one read
shows, a draft, a repository the pass does not write in and a stop without a
readable time stay held. A priority review turn does not take a PR under a
review hold, so its lapse waits for the ordinary walk.

`fixRecommendations` (pass: `pr.fixRecommendations`, off by default,
agent-board#1189) reports the recommendation a blocked fix run leaves, in the
format of the tracker's fix profile (tracker#1898): one comment with an
`agent-board-recommendation` block of schema `agent-board/recommendation/v1`
naming the pull request, its full head commit, one of `narrow_text`, `split`,
`close_superseded`, `rebase`, `needs_permission` or `operator_question`, a
reason and a `detail` object. Only a bot pull request's decision line changes:
before any started run's link, it gains the accepted action and, for a public
repository, a bounded excerpt of the reason, or why the bot's comments carrying a block since the
marker's round were ignored; anyone else's are not mentioned. The
decision, its writes and the fix rounds stay the same, and the recommendation
grants no authority to act. As a display-only setting it is not part of the
scope of saved holds, so neither adding the option nor turning it on resets
them.

A bot login is not provenance, since the poll posts as the bot too. A comment
counts only where the run is the one the poll's marker recorded for the
current head, already read for that head and completed; the comment is the
bot's and ends with agentic-job's apply footer naming that run and attempt,
and it was posted and last edited while that attempt ran. A pull request
whose head the run moved, or one already labelled or stopped, has no run read
for its head, so its recommendation is reported as unsupported provenance; so
is one without the footer. More
than one comment from the run, a wrong pull request, a stale or short head, an
unknown action, schema or field, or more than one block is reported and not
taken, as is everything while the pull request is read in part or the run is
still going. Nothing is recorded between passes, so each pass reports the
same comment again; a later slice that acts on it must not act twice.

Live recommendations need two rollout steps first: the fix arm of
`jobs.policy.with.outputs` in cgwalters-forge/actions'
`.github/workflows/cgwalters-agentic-job.yml` must opt in to `add_comment`
(with the caller's one-comment cap and fixed pull request target), and the
tracker must pin that wrapper. Until then the fix profile records its blocker
in the run report and there is nothing to read here.

`holdRecurringBlockers` (pass: `pr.holdRecurringBlockers`, off by default)
pauses automatic fixes on a public bot-fork PR in our own space when the
last fix round's head and the current head received consecutive trusted
change requests whose sole blocker is the same PR text. Each verdict declares
it in a final, standalone `PR text blocker: PHRASE` line before the publisher
footer, quoting a short, verbatim excerpt of the title or body
([review task](../workflow/review.md)); review prose or quoted examples never
match. At the fix cap the same wait takes the place of a stop, recovery triage,
or a grant of further rounds, without changing the existing CI or queue gates.
The verdict producer is the review task in the target repository's base
branch. This change updates agent-board's task only. Before expecting the
Tracker setting to work for another repository, roll out the same declaration
protocol there as part of [#1139](https://github.com/cgwalters-forge/agent-board/issues/1139).
Enabling the poll setting alone cannot make existing verdicts match.
Failed CI, a conflict or a placeholder commit, incomplete verdict history,
a phrase the two verdicts quote differently, and historical review jobs that
cannot be verified or started before the last base change leave the ordinary
decision unchanged. It reports the wait to the operator but does not spend a
round, write a hold, or launch a diagnosis. Editing the title or body alone
does not start a review, so the wait clears when the PR text no longer
contains the quoted phrase, or when the operator submits a verdict on the
current head.
A diagnosis run and automatic application need a PR-pinned checked output
contract from tracker; the ordinary research profile is not that contract.

`diagnosticPool` (absent by default, which labels a pull request `needs-human`
once its fix rounds are used) gives a pull request that still fails one more
round, the diagnostic round, on that pool, before `needs-human`
(tracker#649). It is counted as the fix round after the last in the marker, claimed and recorded
like any round, and given once: the marker records it (`diagnosed`), so it ends
the rounds even if `fixRounds` is raised later, and a marker from before
`fixRounds` with more than two rounds reads as having had it. Its task also carries the first failed check
that is an Actions job of the repository, the step it failed at, and the last
2000 characters of the first 50 failure annotations of its check run, besides
the review's text as every fix task does; the merge queue's failure, where that
is the one, is its own excerpt. These are annotations, not the log, which the
API serves only from a redirect off the API, so for a plain test failure they
may say little more than the exit code. A failure after it goes to
`needs-human`, and the stop comment quotes the same excerpt in a fenced block,
its backticks and `<!--` defused.
Setting it lets the poll start one run more than `fixRounds` for a pull request.

`rebaseRounds` (0 to 3; absent or 0 by default, which charges a conflict to the
fix rounds as any failure) gives a pull request of the bot's whose
only failure is a conflict with its base that many
rebase rounds apart from its fix rounds (agent-board#109): a base that moved
is not the change's failure, and an approved pull request that used its fix
rounds on review changes went to `needs-human` for a rebase alone. A rebase
round is a fix-kind run whose task asks only for the rebase, counted in the
marker as `rebased`, claimed, recorded, waited for, refunded after an outage
and stopped like a fix round; its pool is picked as a first fix round's is.
The rebased head needs approval before it merges. A conflict-only head gets a
rebase round even without a verdict: resolving a moved base does not spend a
review-fix round. Once the rebase budget is exhausted, a conflict-only head
stops for the operator rather than consuming fix rounds. A conflict alongside
a failed check or requested changes still uses the fix budget. Setting it lets the poll start
up to that many more runs for a pull request; the cap bounds runs on a base
that keeps moving under it or a rebase that never lands.

A head that is approved and green but behind a base without a merge queue
whose rules require it up to date (`mergeStateStatus` `BEHIND`) is not merged:
GitHub refuses that merge (agent-board#273). The bot's own pull request is
instead rebased onto its base with `updatePullRequestBranch`, pinned to the
approved head, at most one per base per pass; the rest on that base wait for a
later pass, and the base moving again means another update. Updates are not
counted against `rebaseRounds` or any cap but `--max-writes`. As after a rebase
round, the new head needs the review's (or the operator's) approval again
before it merges. A `mergeAuthors` pull request that is behind is a skip, left
to its author, unless the pass's [`pr.unstall`](pass/reruns.md#unstall) has it
updated the same way. Only `BEHIND` is read: a head GitHub reports with another state,
such as `BLOCKED`, is merged as before, and a refusal is an error.

### Stacked pull requests

For stacked pull requests ([job plans](job-plans.md#stacking), agent-board#133),
the poll merges or queues a pull request only into its repository's default
branch (`defaultBranchRef`; one not read waits), so an approved, green pull
request stacked on another's branch waits rather than landing on an
unreviewed head. For the bot's pull request on a `dispatch/` base, it reads
the bot's pull requests from that branch of the repository itself (at most
10; a fork's branch of the same name is another branch): while one is open it
decides as usual; once the newest has merged, it retargets the upper pull
request to the branch that one merged into, the default branch or a
`dispatch/` one, with a `PATCH` of its base and no round; with the newest
closed unmerged, none at all, or a merge into anything else, it labels it
`needs-human`. A conflict with the new base is then a rebase round under
`rebaseRounds`, or a fix round, as any conflict is. A head whose verdict
predates its newest recorded base change, or whose review job run
started before it, is not merged on it: that review read the change against
the branch below, with that branch's review workflow. Nothing asks the review
job to run again, so the bot's pull request goes to `needs-human` for the
operator to review the head against the new base; with the pass's
[`reruns`](pass/reruns.md#reruns), a head behind its new base is rebased onto it
instead, and its push asks for that review. If that refresh is not taken,
opt-in [supervisor holds](pass/infrastructure-stops.md) route stale automated
approvals to `needs-infra-fix`, not to the operator.

`pr.stackRecovery: true` (`stackRecovery: true` in standalone poll) detects
a former or rewritten stack; it does not repair one. An unchanged current
stack is handled as above. The poll reads up to 100 retargets, including
GitHub's automatic retargets, and separately up to 100 base force-pushes, so
that default-branch force-pushes cannot crowd out a retarget; retargets and
force-pushes of a stack branch then also count for review freshness. Once the
bot's pull request moved off any `dispatch/` branch other than the default, by
the poll's own retarget, a person or GitHub, or that branch below it was
force-pushed under the same name (as the lower PR's own rebase round does), it
may still carry the lower PR's obsolete commits, which neither event can
identify. Until the operator reviews its head after that move or rewrite, the
poll puts it in the operator's `needs-human` list without labelling it or
starting a review, update, or repair round. A push alone does
not clear it, since a round started before the move can still push those
commits. Incomplete history waits the same way, since it could hide such a
move; with more than 100 force-pushes, only a review after the oldest one read
clears it. A force-push of a branch GitHub no longer names, or unread
force-pushes, count only when complete retarget history leaves a stack base
possible by then. Recordings with the option enabled need to include the poll's
current query, which reads both force-push history and the live base ref.

Verify the inherited work, rebasing it away if needed, then review the head.
The hold is computed from the PR, not a label. When auto-merge or a
merge queue entry is active, the operator's wait asks them to cancel it on
GitHub first; the poll does not cancel it. The option is off by default and
grants no new permission.

With the option on, the poll compares a current stack's live base commit
(a `dispatch/` base other than the default) at decision time and at the
existing stack admission check for the ordinary PR walk, draft reconciliation,
deferred review, dependency release or branch update, and recovery triage
starts. A changed, deleted or unread base discards that decision but does not
prevent imposing a dependency hold. This comparison is not part of
comment-triggered fixes, publication hand-over, or the additional triage-grant
read. It catches only a move between the two reads; it cannot tell a force-push
from a fast-forward or prove which commits the upper PR inherited.

### Outage refunds

`brokerOutage` (absent by default, which charges every failed run) keeps a
broker outage from using a round (agent-board#108):
`{"repository": "OWNER/REPO", "author": "LOGIN", "leadSeconds": N}`, all
required, `N` 0 to 25200 (the run timeout). Only for a fix or continuation run
the marker names that completed other than `success`, the pass reads one page
of 30 each of the open and the last two days' closed issues labelled `outage`
in that repository, and keeps those `author` opened whose body starts with
`<!-- tracker-broker-outage -->`, as the [broker probe](broker-probe.md) writes them. Each is an outage from `N` seconds before it was opened until it
was closed. A run whose `updated_at` falls in an open one waits; in a closed
one, the round is given back in a new marker (fix rounds or continuation
rounds one fewer, no head or run named), so the next pass starts it again
under the usual rules and the run is not given back twice. The refund is
claimed from the marker it gives back, as a round is, so a pass that read the
same run late cannot roll back a round started since. A cap raise that run
used is given back with it. The decision names the issue. A read that fails or
fills a page charges the run as before and says so. A run that succeeded
without a push, a round with no run id that timed out, or a round started on
the operator's comments (which stay handled) is charged during an outage too.
Anyone who can open
issues as `author` in that repository can give rounds back; one outage can
cost at most one extra run a round, as a run that fails while it is still open
waits for it to close.

### Queue-only repository admission

The concrete threat is an absent or removed merge-queue rule turning an approved
PR's enqueue into a direct merge. `queueOnlyRepository: "OWNER/REPO"` (pass:
`pr.queueOnlyRepository`) prevents that fallback for exactly one followed
repository, matched without case. Absent or null is off; globs, lists, malformed
names and repositories outside `follow` are refused. Other repositories retain
their existing behavior.

This is the first admission component of #257, inside the existing poll rather
than a second controller. A ready PR waits if its base has no merge-queue rule;
the executor checks the rules again before admission and never calls
`mergePullRequest` for this repository, even if the rule disappeared after the
decision. With a queue it uses the existing `enqueuePullRequest` mutation pinned
to the approved head. Existing author eligibility, current-head review, check,
hold, default-branch and `noMerge` gates still apply. Preview does not write.
There are no new requests, dispatch authority or retries: the existing 500-request
poll limit and the pass's stage share and `--max-writes` still bound each run.

This does not establish exclusive authority over other credentials. Configure
GitHub's default-branch rules to require the queue without bypass, and retire
other callers' direct-merge/auto-merge paths before deployment as the sole merge
manager. This option does not cancel or repair existing auto-merge requests;
all-author discovery, attribution of incompatible auto-merge requests, conflict
ordering and a dedicated workflow remain follow-up work. `mergeQueue` below is
the separate existing bounded recovery policy, not enabled by this option.

`recoverAutoMergeQueue: true` (pass: `pr.recoverAutoMergeQueue`) is off by
default. It addresses a PR that auto-merge never queued after approval arrived.
For followed own-space PRs with auto-merge on, `CLEAN` merge state and no queue
entry, the poll uses its normal approval, check and hold gates. It rechecks the
PR before writing and enqueues the approved head only while the base has a queue
rule. A removal since auto-merge was enabled is not a missed admission and this
option does not retry it. Recovery never falls back to direct merge or toggles
auto-merge. The same request, queue and write limits apply, and preview does not write.

`mergeQueue` (absent by default, which leaves a removed pull request to be
enqueued again like any other) has the poll own the merge queue
(agent-board#91). `{"tries": N}` (1 to 10, default 3) bounds the re-queues of
one head. For the bot's pull requests from its fork the newest
`RemovedFromMergeQueueEvent` the marker has not seen is read once:
`stack_invalidated`, `merge_conflict` on a head that no longer conflicts, and a
`failed_checks` or `checks_timed_out` whose merge-group run is gone or failed in
setup or checkout are re-queued; a job that fails the head's merge-group run
twice at the same step becomes a failed check (only a run created after the head's commit and
the previous removal, and not the run already read, counts; runs are told apart
by id, as a head re-queued onto an unchanged base gets a group on the same
branch), so the head gets a fix round whose task names the
job and step and carries its failure annotations; any other reason, even
where a fix round is due, or a removal past the tries, goes to `needs-human`
with the reasons. GitHub's `beforeCommit` of a removal is the merge-group
commit, not the head (agent-board#254), so a removal is attributed by the
poll's own record: every enqueue first records its head in the marker as
`queued`. A removal whose `beforeCommit` is the current head, or whose
recorded `queued` is, is charged to it; when the marker's head has changed,
one recorded for another head whose `beforeCommit` names another commit is
marked seen and not charged. With no record, as for a head queued by a person
or before enqueues were recorded, or no `beforeCommit`, missing attribution preserves the stop;
commit dates are not evidence of when a head was queued. Each enqueue, re-queue,
fix and stop records the queue state in the marker, and the decision line says
why. A merge, or a rebase fix round, of any followed pull request waits while
an entry of the base branch's queue changes one of its files, compared by exact
path, or while the files or the queue were not read whole. A job that also
failed for other entries is not read as shared, because the groups behind an
entry carry its change. Re-queuing only goes through the normal merge decision,
pinned to the approved head; the setting adds no write the poll did not
already make.

`operatorComments` (absent by default, which reads none) picks up the
operator's comments outside the followed repositories (agent-board#104):
`{"repositories": ["OWNER/*", "OWNER/REPO"]}`, 1 to 10 entries, each an
organization or a repository. Each pass makes one search
(`commenter:OPERATOR updated:>=CURSOR` in those scopes, oldest update first,
three pages of 20 threads), resuming from a cursor and page in the state file
at the first thread not done with (a resumed search read to its end is read
once more from its start where threads updated meanwhile may have moved one
not yet read before where it resumed), and reads the
comments, reviews and review comments of each thread found. The operator's
comments from the last two days that no round's marker or triage claim of
the bot's names start at most one run a thread: on an open pull request the bot
opened (upstream or in its fork), a fix round counted in its marker like any other (within
the `fixRounds`, not while one runs for the head, not once labelled
`needs-human`), whose task quotes them; on any other issue or pull request,
a `triage` run whose task quotes them, says the operator wrote them, and says
whether a `/bot` or `@BOT` line asks for action (a `research` run where such a
line asks for research or an investigation). The dispatch workflow takes only
review and fix runs on a pull request, so on someone else's pull request the
run's item is a tracking issue in the dispatch repository, titled
`OWNER/REPO#N: operator request`, that quotes the comments and links the pull
request (agent-board#106). Only a public repository's pull request gets one, so
nothing private is copied to the tracker; any other is left. The claim on the
pull request records its number and links it once the run is dispatched; later
comments are quoted on the issue the newest claim names, if the bot opened it
for that pull request and it is open, else (also where it is gone) on a new one.
A thread outside our own space (the dispatch repository's organization and the
bot's own account) gets no write from a triage at all (agent-board#283): an
issue there, like a pull request, is triaged on a tracking issue, so only a
public repository's, and the claim goes on that issue instead of the thread. As
nothing on the thread links to it, the issue is found by its exact title among
the bot's issues in the dispatch repository: the 100 it opened last, a list that
is always current, and the first 10 of a search for the title, which finds older
ones but may lag. Later comments are quoted on the oldest open one, else on a
new one; a pass that opened one goes on with the oldest open one, so two passes
that overlap claim on the same issue. A claim already on such a thread is still
honoured. The brief says that the result stays on the tracking issue, and that
a comment may be direction or feedback on the bot's own earlier comments, which
is no reason to triage the item again. When none of the new comments on a thread
outside our own space has a `/bot` or `@BOT` line, they are only quoted on its
tracking issue: no run is dispatched, no priority or project write is made, and
nothing is posted upstream. Its claim names the comments as done (`comments`,
with outcome `tracked`), never pending, so later passes skip them and advance
the search. The issue waits for the board pass like any other issue. A later
addressed comment dispatches one run on the same open tracking issue, quoting
only the new comments. This applies equally to comments, reviews and review
comments. Comments in our own space keep their existing behavior, and a fix
round on the bot's own pull request is as anywhere else. Each comment is claimed
first, on its thread or its tracking issue, as a fix round is, so a comment is
acted on once whether or not the cursor survives. A run GitHub refuses (a 4xx) is recorded on its claim or
marker, without using the round, and tried again on later passes, three times
at most. For a run, the claim or marker names the comments as pending until a
write after the dispatch records its outcome. One still pending after the run timeout
counts as a refusal, so a refusal whose record could not be written, or a
started run whose record could not, is tried again too, within those tries
and the fix rounds (agent-board#185). A
fix round's claim that no marker followed within the run timeout is
superseded by a marker restating the state. The runs count against the pass's `wip` (the three a pass without one) and
go through
`--dispatch-workflow` and its bounds. Followed repositories are left to the
steps above. Each thread acted on gets a decision line; a preview does not
advance the cursor.

An intake question can quote an imperative without asking for a code change;
treating those words as authorization would start an unwanted fix run.
`operatorReviewFixes: true` (off by default; the pass's
`pr.operatorReviewFixes`) instead uses the authenticated operator's GitHub
`CHANGES_REQUESTED` review state. When all new, unhandled direction on the
bot's own PR consists of nonempty changes-requested reviews, intake starts a
fix round on that PR in the same pass, without a tracking issue or a
topic-selected midstream fork. Its decision line logs
`intent=requested-changes (review state)`. Existing fix bounds, ownership,
`needs-human` holds, running-round exclusion, two-round limit, per-pass caps
and comment-ID receipts still apply; `ownSpaceOnly` permits these fixes on
the bot's own PR outside our space as before. Apply reads the PR without a
cache validator and requires it to still be open and bot-authored before
claiming or dispatching the fix. Existing tracking receipts are
read too, so enabling this cannot replay reviews already triaged.
A later operator review that no longer requests changes, including a bodyless
approval, prevents the older review from authorizing a fix, even if a newer
changes-requested review arrives. Unhandled withdrawn reviews remain triage
direction, so a mixed batch cannot silently revive the withdrawn request.

This is the first slice of agent-board#884: mixed batches, comments, approvals,
shipping/DCO requests (including “...whatever let's ship. It can always clean
it up later. You can add my DCO”), and ambiguous prose retain intake triage.
No classifier, sign-off rewriting or merge override is implemented here.
Caller: in `cgwalters-forge/tracker`, `.github/pass.json`, set
`pr.operatorReviewFixes` to `true` alongside `notifications: true`.

`notifications` (absent by default, which reads none) reads the bot's GitHub
notifications, which reach no automation otherwise (agent-board#227):
`{"reasons": [...], "peers": [{"login": L, "repositories": ["OWNER/REPO"], "kind": "research"}]}`.
`reasons` is 1 or more of `assign`, `author`, `comment`, `manual`, `mention`,
`review_requested`, `state_change`, `subscribed`, `team_mention`; `peers` is
at most 10, each with 1 to 10 repositories, and neither the operator nor the
bot. After `operatorComments`, each pass lists the bot's unread threads
(`GET /notifications`, 20 a page) updated since a cursor in the state file,
reaching back at most the same two days: one page, or where the last pass left
pages, three more before the oldest it listed, so that threads left unread
cannot keep older ones out of reach. Where all of those were updated in one
second, the listing's only position within it is its pages, so the pass reads
on to that second's end (at most ten pages) before moving past it, and else
reads it again next time. A page unchanged since the last pass is revalidated with its
`Last-Modified`, which costs no rate budget; `X-Poll-Interval` (60 s) is under
the poll's five-minute floor and is not read. A thread on an issue or pull
request with a named reason, outside the followed repositories, is routed.
The operator's new comments go to the `operatorComments` handling above, with
its claims, so a comment both find starts one run; outside that setting's
scope only where one of them has a `/bot` or `@BOT` line, as anyone can notify
the bot on a thread the operator commented on, and only in a public
repository, as the brief is copied to the dispatch repository. A peer's new comments (and
opening post) on an open issue in that peer's public repositories start one
`research` run on it, claimed as a triage is, whose brief asks for one
answering comment of facts, links and documentation, no action, no secret or
deployment detail, and quotes the peer as data (with `<` escaped); after
three runs on a thread (counting each claim not refused, as one written before
its dispatch may have started a run) a peer's next question there is left to a person, so
two bots cannot answer each other without end. Anything else (a peer
elsewhere, on a pull request or a closed issue, anyone else, a review request
with no comment) starts nothing and is a
`notification (REASON) from LOGIN: left to a person, URL` line in the pass's
output. That line, not a board item, is the record: the notifications of
anyone who can mention the bot would otherwise become writes on the board.
A thread that is gone is left with a line. Threads are marked read after the
last page is read (marking one read moves the later ones up a page), only
once done (its run started, its line printed, or left to the rest of the
poll, so that those do not fill every later page) and only where the thread
was not updated since it was listed. One whose claim or dispatch failed stays
unread, and the cursor stays before it, as it does before one that could not
be marked read (from the budget or an error); so does any other subject (an alert,
an invitation, a release), for a person reading the bot's inbox. The
three-run cap is per thread: a peer opening many issues is bounded only by
the pass's `wip`, or three runs a pass without one.
The token is the poll's `GH_TOKEN`: listing notifications needs the bot's
classic token with the `notifications` (or `repo`) scope, as fine-grained
tokens and App tokens cannot read them. A preview neither marks a thread read
nor advances the cursor.

`lockCollaboratorItems` (1 to 100; absent by default, which locks nothing)
is an opt-in left from when `supervise execute` took only a locked item
(agent-board#139); dispatch no longer needs it (agent-board#155), but a
supervisor `close` still takes only a locked, collaborator-only issue. Each pass, after its other steps, it
checks up to that many open, unlocked issues of the
followed repositories with the input check `dispatch` makes, and with
`--apply` locks those with input only from collaborators (`lock_reason`
`resolved`). An item with anyone else's input stays unlocked, with a line
saying why, and waits behind the others until it changes. A line counts the
items locked, left unlocked and not checked. Pull requests are excluded: the supervisor
does not dispatch them, and locking them can prevent job tokens from reviewing.

`repositoriesPerPass` (1 to 50; absent by default, which takes steps in every
followed repository) bounds one pass's pull request steps to a deterministic
admission envelope over the followed repositories (agent-board#182, after
gh-cao's control precompute): the followed set sorted and deduplicated, a
`sha256:` digest of it as its version, the first that many repositories from
the cursor the last pass left in the state file, and the repository after
them as the next cursor (none at the end, so the next pass starts over). The
pass prints the envelope before its steps, as
`envelope: inventory=sha256:… count=N cap=C admitted=A,B next=R|start`, so two
passes' envelopes can be compared; a followed repository outside it gets a
`skip: outside this pass's envelope` line, its pull requests are not read, and
a step in it is refused. As with `operatorComments`, a preview keeps the
cursor; an applying pass moves it past the admitted repositories, one whose
step failed included, and a pass without the option drops it. The envelope
bounds the per-repository pull request steps only: activity reads,
`operatorComments` and `lockCollaboratorItems` keep their own bounds.

`generatedBy` (one trimmed line of at most 200 characters; absent by default,
which keeps `Generated-by: https://github.com/cgwalters/#llms`) is the
attribution the poll's comments and the supervisor executor's writes end
with, and the one the executor strips from the agent's text before signing
it once (agent-board#226).

`operatorAnswers` (`true`; absent or `false` by default, which leaves a
`needs-human` pull request to a person taking the label off) takes the
operator's comment as the answer the label waits for (agent-board#113). On
a followed pull request of the bot's whose newest marker is the poll's stop,
which still carries the label and whose newest `labeled` event for it is the
bot's, the operator's comments, reviews and review comments with text, from
the stop on and named by no marker, start fix round 1, with fresh counts as
a person's reset gives: claimed from the stop (the claim a reset's round
makes, so one of them goes on), then the round's marker, which names the
comments, and the run, whose task quotes them; the label comes off last, so
a pass that dies first leaves it on, and only while that bot's `labeled`
event is still the newest, so a person who puts it back meanwhile keeps
their hold; their `labeled` event seen after the removal puts it back on. A review comment is dated by its review's submission. Any comment of theirs counts, a "wait"
too: the rounds then go as after a reset, which may merge a head that is
approved and green. The task lets the run close the pull request with a
comment saying where the work goes, where the operator says it belongs
elsewhere; that needs `close_pull_request` in the dispatch workflow's bounds
for a fix run, which is not this repository's to set. Only `operator`'s
comments count; a label a person put on is theirs. A run that cannot
start, or a claim never recorded, adds a new stop, after which the operator
answers again. Issues are not followed, so a `needs-human` issue is left as
before.

Since agentic-job v0.5.1
(agentic-job#691) opens complete work ready and only a
[checkpoint](https://github.com/cgwalters-forge/agentic-job/blob/v0.5.1/docs/safe-outputs.md#ready-or-draft)
as a draft, a draft of the bot's pull requests from its fork whose head commit
message or body holds one gets a continuation: a `fix`-kind run on its branch
whose task carries the checkpoint, before any fix round (its checks are of
unfinished work). Its decision line reads `continue: continuing (round N): its
checkpoint says REASON`. Continuation rounds are counted in the marker apart
from fix rounds; `continuation.rounds` (0 to 5, default 2) caps them, past
which, or for a malformed checkpoint, the pull request gets `needs-human`
with the reason (the pass's [`pr.unstall`](pass/reruns.md#unstall) gives one fresh
round on another pool first). By default a draft with no checkpoint goes to
`needs-human`; [`readyFirstPartyDrafts`](pass/bot-drafts.md#first-party-bot-drafts-github)
instead returns eligible first-party bot drafts to normal review. With
`pr.noMerge`, a draft is the finished state: its fix
and rebase rounds run as for any other (a conflict is rebased without the
approval the review job never gives a draft), and once clean and green it
waits with `a midstream draft, waiting for promotion`, unlabelled.
Such a draft whose description, or once a continuation round ran on its
branch the head commit's message, says `partial work`, `incomplete`,
`untested`, `not tested` or that something could not be or was not run is
not ready to promote. The words match whole, not after `no`, `not`,
`nothing`, `none` or `never` among the two words before them in their
clause, nor right after `fix`, `fixes` or `fixed`, so "no longer incomplete"
or "Fix incomplete decoding" do not count. A rebase or fix round does not
end what the description says (after a continuation its commit, as the head,
is the message read), and an operator reset, which gives fresh rounds, keeps
that a continuation ran. With `continuation.untested` absent (the default),
it waits with `a midstream draft that says it is untested, waiting for the
operator`, unlabelled, listed as `review-untested`, neither promoted nor
continued, until the operator promotes it, a new head or description no
longer says so, or the setting is on. `continuation.untested` is `hosted` or a
runner profile, such as a devspace that can build what a sandbox cannot. With
it, the draft is continued instead, within `continuation.rounds`, as
`continue: an untested midstream draft: its description says "WORD", so
continuation round N of M`, dispatched on that runner. Other continuations
keep their runner. A word match only waits for the operator or starts
bounded rounds on the bot's own draft, so a false one costs that wait, or a
round and a `needs-human` hold.
`continuation.pools` (absent by default) names a pool for a `budget`,
`runtime` or `cap` checkpoint, as pools are how a run gets more budget, time or a higher cap; the `cap` pool
is used once a pull request. Agentic-job, not this poll, marks a continuation
ready after a verified push when its readiness checks allow it.

If no content edits are needed, the continuation brief allows a history-only
fold after required verification and review pass, on a clean checkout at the
pinned head. The tip must be a standalone checkpoint whose parent is an ordinary
commit in the same PR series. The checkpoint can carry file edits, but they must
belong in that parent, not in a separate commit. Keep earlier commits and the
parent's full message and trailers; the result must have the pinned head's tree
and one fewer commit. Opening commits, body-only checkpoints and ambiguous history
are not foldable.

This is a push, not a `noop`. The trusted fix handback must already admit a
[bounded replacement push](https://github.com/cgwalters-forge/agentic-job/blob/v0.6.24/docs/safe-outputs.md#replacing-the-complete-series),
which is off by default. The runner checks the full series from the admitted PR
base, leases the push to the pinned head and applies its existing
[readiness checks](https://github.com/cgwalters-forge/agentic-job/blob/v0.6.24/docs/safe-outputs.md#ready-or-draft).
The brief adds no permission and does not establish live caller readiness.

If verification is incomplete or the replacement is unavailable or refused,
keep the draft and checkpoint. A no-push result may report completed work but
does not authorize readiness. Neither a missing checkpoint marker nor green CI
is completion evidence. Head messages without a checkpoint still fall back to
the body's, even an old one. Once the pull request is ready, a leftover body
checkpoint and a failed continuation are not by themselves merge holds. The
current head still needs approval and green checks, and the usual poll holds
still apply. A local replay proves the replacement shape, not live acceptance.

agentic-job does not rewrite the title or description from continuation commits.
With `continuation.retitle: true` (off by default) the poll
does: a ready pull request of the bot still titled or described as partial
work (or with the placeholder title), where the newest round is a
continuation or fix and the head moved since, is approved and has green checks,
gets the head commit's subject as its
title and the rest of its message as its description, with the old
description's closing references (`Closes #N`) kept. A failure is fixed first,
hence no failing or pending checks authorize this edit. A message that is the
harness's own words, carries a checkpoint, has no body, or does not fit
GitHub's bounds (256 and 65536 characters) is not copied, and the pull request
goes to `needs-human` as before. The edit cannot be pinned to the head.

`statusReconcile` (absent by default) previews whole-board Status drift on
every poll:

```json
{
  "statusReconcile": {
    "enabled": true,
    "project": "https://github.com/orgs/example/projects/1",
    "repositories": ["example/intake", "example/code"],
    "runRepositories": ["example/runners"]
  }
}
```

Supply the board with `--owner`/`--project` or `--snapshot`; it must match the
configured project. Each poll prints a `status-preview=` plan to stderr, even
with `poll --apply`; the poll never writes Status. The pass's Status stage
([pass](pass/order.md#order-and-effects)) replaces this preview; the two share the
rules' precedence, while the pass reads its own facts (no review request or
linked-field rule) and also releases Done.
`reconcile plan --config agent-board.json` uses the same rules; `--emit` lowers
proposals, retaining issue versus PR identity. There are at most 500 additional
read requests per pass; exceeding the bound fails without publishing a partial
status plan. Preview errors are reported on stderr and in the final exit status,
but do not stop the PR poll. Run URLs are only read in `runRepositories`, so
editable board text cannot send token-bearing reads to arbitrary repositories or
API paths.

The rules inspect every in-scope issue and PR without Lead, Workflow or
assignment exemptions: closed/merged content or a nonempty set of all-merged
linked PRs becomes Done; an open `needs-human` label (any case) or an outstanding
operator review request becomes Needs human; otherwise a draft PR or active
recorded Run becomes In Progress. A completed recorded Run releases In Progress
or Needs human to Todo, and sets an unset Status to Todo; without one, the
default rules still propose Triage for an unset Status. Terminal facts win, then human asks, then active work.
Missing run data is unknown, not proof that no live job exists. Linked PR facts
come from complete native PR-valued project fields. Coverage and status schema
checks still block incomplete or ambiguous repairs. This mode maps all closed
content to Done, including `NOT_PLANNED`; the default rules keep Cancelled.
Closure with a reason, Draft-item actions, complete live-job absence detection,
epic classification, Priority defaults and off-board inventory are not
inferred.

## Organization status

`agent-board status --owner ORG --config .github/pass.json [--job-limit N]`
summarizes GitHub organization load: hosted jobs, queued and running agent
runs, pools against pace, merge queues, and the published needs-you count.
It reads the trusted [pass config](pass/configuration.md#one-configuration-file) without
applying its scheduling or write policy. It also accepts the standalone poll
config's `pace` location; with a pass config it reads the bot's snapshot from
`usage.repository` and `usage.issue` and uses the pass's `pace` settings.

Queue totals cover the resolved `follow` list. The count of approved PRs
not in a queue is partial if more than 100 open PRs need inspection in a
repository. The needs-you count comes from the bot's existing holds publication
when `holds.needsYou` is set. The header and its parts must be written by the
bot and, if edited, last edited by the bot. An incomplete count is marked
partial; a missing, unverifiable, or stale snapshot is not counted as zero.

Use `--verbose` for repository resolution, per-label jobs, individual agent
runs with their age and pool, last-hour outcomes, and per-repository queue
details. `--project` adds board Status counts; with `--verbose` it also lists
open P0 items with no Run, Result or linked pull request. `--json` still returns
the detailed fields independently of `--verbose`. A section that cannot be
read is shown as unavailable and the command exits 1. Source discovery and
report collection each admit up to 600 reads over 120 seconds. Retries within
a read are not counted separately, and an in-flight read may finish later. A project
snapshot, if requested, has its own existing limits. Runner census requests grow with load
(one job listing per active run, with pagination), and run one at a time.
