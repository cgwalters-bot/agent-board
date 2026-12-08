# One pass

> This text is LLM generated.

This is the v1 compatibility baseline for `agent-board pass`; the operator reviews it
on the pull request that changes it, and the [architecture](architecture.md)
records the decisions it follows. A pass
finishes once; it is not a daemon, a second planner, or a JavaScript compatibility
layer. Existing [PR follow-up](poll.md),
[job-plan](job-plans.md) and [epic-plan](epic-plans.md) protocols remain the
authority for their operations. The differences, one page per feature under
`pass/`, are intentional.

## The pass

[What is built](pass/built.md), the stages' [order and effects](pass/order.md),
[one configuration file](pass/configuration.md) and its
[local defaults](pass/local-defaults.md), [supported features left off](pass/features-left-off.md),
[trying a pass](pass/replay.md) and its replay gate, [the next pass](pass/next-pass.md),
and the [drop list](pass/drop-list.md).

### Operation failures

A failed operation does not stop the pass: the other operations still run and
the report lists it as a `… error: …` or `fail …` line. In GitHub Actions
(`GITHUB_ACTIONS=true`) the pass also prints, on stderr after its report, one
`::warning title=pass operation failed::…` workflow command per failed
operation, at most 10, each cut to 1000 characters and an ellipsis, with `%`,
CR and LF escaped. The same text is already in the log; a write error there is
ignored. GitHub keeps at most 10 warning annotations a step, so keep other
warnings out of the pass's step.

`operationFailures` decides the exit status of a pass that ran:

- `"fail"` (the default): any failed operation makes the pass exit 1 after its
  report, with an `error: N operation(s) of the pass failed` summary.
- `"warn"`: a pass whose only problems are failed operations exits 0 after its
  report, annotations and a `warning: N operation(s) of the pass failed`
  summary listing them. The supervisor's
  [`pass-errors` check](supervisor-requests.md#opt-in-pass-failure-recovery)
  counts only failed runs, so it no longer finds a recurring failed operation.

Either way, an invalid configuration, a missing token, failed input validation,
[authentication loss](pass/credentials.md#stop-after-authentication-loss), a
failed Forgejo identity or privacy preflight, or another error that stops the
pass from running exits nonzero with its usual
exit code, and `--passes-out` and state saving are unchanged. Authentication
loss is only recognised with `stopOnAuthenticationLoss: true`; without it, a
credential rejected part way counts as failed operations, which `"warn"` lets
exit 0. Enable both together.

## Scheduling

[Starting work](pass/starts.md), [candidate admission](pass/admission.md),
[top-down discovery](pass/discovery.md) and its scan bounds, the
[change-driven pull request walk](pass/change-walk.md), [public state](pass/public-state.md),
[the request budget](pass/request-budget.md), [persisting conditional responses](pass/conditional-responses.md),
[the state store](pass/state-store.md), [lean reads](pass/lean-reads.md),
[GraphQL item reuse](pass/graphql-reuse.md), [pool routing](pass/pools.md),
[usage pacing](pass/usage.md), [the weekly budget](pass/budget.md) and budget tree,
[leases](pass/leases.md), [reserving the operator](pass/reserve-operator.md),
[overdue dispatch runs](pass/overdue-runs.md), [repository guidance](pass/repository-guidance.md)
and the [prompt and policy migration audit](#prompt-and-policy-migration-audit) below.

## Holds and stops

[Operator questions](pass/operator-questions.md), [infrastructure stops](pass/infrastructure-stops.md),
[blockers](pass/blockers.md), [revisits](pass/revisits.md), [reruns](pass/reruns.md),
[start failures](pass/start-failures.md) and [stall alarms](pass/stall-alarms.md).

## Pull requests

[Repository PR backpressure](pass/pr-backpressure.md), [one pull request on demand](pass/one-pr.md),
[first-party bot drafts](pass/bot-drafts.md), [quiet waits](pass/quiet-waits.md),
[action-first pull requests](pass/action-first.md) and [reviews](pass/reviews.md).

## Issues, epics and intake

[Epics](pass/epics.md), [operator direction](pass/operator-direction.md),
[followed issue intake](pass/followed-intake.md), [living issue status](pass/issue-status.md),
[midstream issue migration](pass/midstream-migration.md), [board status](pass/board-status.md),
[maintain](pass/maintain.md), [daily sessions](pass/daily-sessions.md) and
[the weekly sweep](pass/weekly-sweep.md).

## What the operator sees

[The holds snapshot](pass/holds.md), [needs you](pass/needs-you.md), [today](pass/today.md),
[pass view](pass/pass-view.md), [pass outcome](pass/outcome.md) and [epic focus](pass/epic-focus.md).

## Credentials and setup

[Local GitHub credentials](pass/credentials.md) and PAT rotation, and the
[review setup diagnostic](pass/review-setup.md).

## Prompt and policy migration audit

Audit for agent-board#788 after operator-ask and harness extraction, by runtime string family (test fixtures
and historical comments are not shipped guidance). Paths below are relative to
`crates/board-forge/src/`. The remaining families are candidates for later slices,
not migrated by this change:

| Location / family | Source or next disposition |
| --- | --- |
| `pass.rs`: former `HARNESS_ASK` and `OPERATOR_DOMAINS` | Moved in #802 to optional `operatorAsk.text` and `.domains`; absent means no harness delegation. |
| `pass.rs`: former `MECHANICAL` and the verdict's “never done or needs-operator” instruction | Mechanical escalation and trailer policy now live only in the caller example's `operatorAsk.text`; neutral defaults retain verdict meanings, not that policy. |
| `pass/wait.rs`: `RELEASE_TEXT` | Removed the compiled credentials/budget/ruleset/upstream/bounds list; the receipt now describes the configured policy decision without inventing its domains. |
| `pass.rs`: former `HARNESS`, `OPERATOR_LABELS`, `TARGET_LABEL_PREFIX`, same-owner classification | Moved to optional `operatorAsk.harness`: `replanText`, `excludedLabels`, `foreignTargetLabelPrefix` and explicit `repositories`. No delegation without it; complete-label, work-scope, noMerge and verified-midstream checks remain enforced. |
| Where a run finds repository procedure (no compiled string moved yet) | Optional `guidance` names each repository's file (its own `AGENTS.md`, or an agenthome midstream path pinned by commit); triage briefs end by naming it. |
| `pass.rs`: `PROMOTED`, `NO_UPSTREAM_COMMENT`, `verdict_ask` | Promoted-work routing and upstream-silence policy remain behind `fixPlans`. Move wording together with the checked fix-plan contract, never remove its bounds as a prose-only migration. |
| `pass.rs`: `verdict_ask` active-work and follow-up-issue instructions | Routing guidance remains coupled to `skipActiveWork` and the verdict/plan protocol. Separate caller preference from required output shape. |
| `pass/epics.rs`: GitHub planning task | Removed the compiled “create implement-sized sub-issues, each with an implement job plan” and “rescope or close sub-issues that no longer fit” procedure. Repository norms now belong in the existing `guidance` file; agent-board's are in its `AGENTS.md`. Epic-plan format, Priority ordering, operator-comment precedence, repository scope and epic-edit restrictions remain protocol. |
| `pass/forgejo/epics.rs`: Forgejo planning task | Planning procedure remains built in; `guidance` is not yet supported on Forgejo. Migration there is deferred rather than silently accepting an unsupported mapping. |
| `pass/revisit.rs`, `pass/forgejo.rs`, `pass/sweep.rs`: revisit/sweep tasks | Evidence, close/plan/question and epic-attachment guidance remain built in. Feature controls select work, not caller prose. |
| `pass/maintain.rs`: digest task and `PLAN_PLACEHOLDER` | Digest format, assessment and reply-drafting instructions remain built in; caller config selects the digest, not its editorial policy. |
| `poll.rs` and `poll/`: continuation, rebase, fix, queue-diagnostic and review tasks | Remaining task procedure should use repository or midstream guidance. Existing poll settings choose routing and bounds, not replacement prompts. |
| `pass/holds.rs`: hold/inbox asks and recommendations | Derived review/promotion/approval and digest wording remains built in. It describes controller decisions, not agent instructions; separate presentation policy from schemas and action identities before moving any of it. |

Neutral protocol text stays: plan/verdict fences and schemas, receipt markers,
attribution/data boundaries, validated repository identities, request/write caps
and checks of approvals, heads and bounds. A caller's prose cannot authorize a
write. Labels, status names and numeric scheduling defaults are also controller
policy, not repository prompts; making them configurable is separate work.
The existing `direction` issue is authenticated cross-run direction, not a
repository-guidance loader. [`guidance`](pass/repository-guidance.md#repository-guidance) points triage
briefs at a repository's `AGENTS.md` or a pinned agenthome midstream path; it
is where the procedure in the families above moves as each is cut down to its
protocol. Still unimplemented for #788: the pass neither fetches nor checks
those files (the brief asks the run to say when it cannot read one), an
unpinned entry records no revision, there is no precedence between sources,
and a fork whose issues are tracked in the tracker (`trackingRepo`, else
`dispatchRepo`) gets that repository's entry, not its own. This audit is
recorded here because
the worker handback cannot post a comment directly to that issue.

Work already promoted upstream is the exception (agent-board#735). Its
midstream pull request is closed, and an implement run can only open another
one from a new `dispatch/` branch, as composefs-rs#56's did. With `fixPlans`
(GitHub only, off by default), both briefs instead ask for a `fix` job plan,
posted on the issue as any plan is, naming the open upstream pull request
whose head is our fork's `bot/` branch, its brief ending with "Do not comment
on the pull request or anywhere else upstream." A fix run rewrites that
branch in place. The pass starts an
accepted fix plan as it starts an implement plan, without the overlap,
stacking and work-repository checks, which are about issues. If the brief
lacks that sentence or the target pull request reads as closed or merged
in a repository read as public, the pass treats the fix plan as stale; a
closed or merged one elsewhere holds as before. With `triage` it supersedes the plan
on the original issue using ordinary triage limits, asking it to plan only
what remains. Without `triage`, or if a replacement was already requested
for that target on this issue, the pass skips the stale plan without a hold.
With `pr.ownSpaceOnly`, it holds a stale plan on an issue outside our own
space for the operator rather than writing there.
It neither falls back to an older plan nor writes to the target pull request.
An unreadable state does not make a plan stale.

A fix start still needs `--fix-bounds` admitting the pull request's
repository and head branch, an open pull request authored by the bot from
a head it may push to (its fork, or a `pr.headOwners` repository), neither
`hold` nor `needs-human`, and no run in flight. It reads the pull request
again just before its first write, and then
checks `pr.ownerBranches` and the same fail-closed associated-PR guard as
stage 2: every open PR sharing the head must be in a followed repository.
It charges the next stage 2 fix round in our own space. For upstream work,
the ledger is the unique same-head midstream PR (including one closed by
promotion), verified as the bot's and not frozen. Both repositories must be
followed. With `fixPlans`, stage 2 leaves upstream PRs read-only but the
bot's own with no same-head midstream PR, on which it takes the bot's own
rounds directly ([the poll](poll.md)); a plan's pull request always has one,
so the two never start on the same pull request. Its midstream
rounds and planned fixes share that ledger's `pr.fixRounds` (2 by default). Missing or
ambiguous ledgers, unread facts, and legacy upstream markers or claims hold
the plan for operator migration rather than resetting the allowance. Neither
the claim nor the marker is posted upstream. A confirmed-unsent lease refusal
restores only its own charged comment; ambiguous sends keep their charge.
The plan is held where rounds are used or a round already started on the
head. `pr.ownSpaceOnly` does not hold it: its pull request is the bot's own,
which the bot may act on in any repository.
Without a pool of its own the plan runs on `pr.fixPools`. Its dispatch record
keeps it from starting twice; a failed run is re-run by hand, and after the
run the issue stays held as dispatched until the operator closes it or
posts another plan.

The controller can accept a triage-posted verdict list with
`agent-board triage apply --verdicts decisions.json --operator LOGIN --dry-run`.
The file is an operator-reviewed JSON array, for example
`[{"item":"OWNER/REPO#123","verdict":"proceed","decision":"Use the recommended option."}]`.
`item` accepts issue URLs, `OWNER/REPO#N`, or numbers with `--repo`.
This is explicit operator acceptance, not an automatic consumer of agent comments:
the list has no authority on its own. Preview is the default; `--apply` writes
with the controller's `GH_TOKEN`. It posts the verdict and decision, its hidden
first line `<!-- agent-board-verdict-apply -->`, then removes
`needs-human` and `needs-operator` if present, and unassigns only the named operator.
It does not close issues or interpret the verdict as another mutation. With
`assignHolds` the pass takes that comment, by a writer and not a run's
output, followed by its unassignment, as the operator's response to its
assignment (below), so that the next pass does not hold the issue again for
the verdict it answered (agent-board#826: 28 of 46 releases were undone so,
and those released before the marker existed need `triage apply` again); a
comment without the marker, or the bot's unassignment alone, releases
nothing.
To bound an accidentally oversized batch, `--max-writes` defaults to 20 and accepts
0 through 100. Each comment, label removal and unassignment costs one write;
the entire list is read and checked against the cap before the first write.
Input is limited to 1 MiB, with at most one issue read per available write.
Preview requires a read token. Duplicate items and pull requests are refused.
Errors stop the batch; completed requests are printed as JSON lines. Inspect
partial results before retrying: comments are not deduplicated on rerun, and
concurrent changes to labels or assignments are not transactionally isolated.

With `assignHolds` (off by default; agent-board#727), stage 4 waits on the
operator by assignment instead of the `needs-human` label, so that the wait
shows in GitHub's own assignment lists and notifications and the operator
never edits a label. An asking verdict assigns the operator in place of the
label (`assign OPERATOR`), with the same hold comment, three writes under
`--max-writes`: the pass unassigns the operator before it assigns them,
since GitHub records no event for a login already assigned and only the
bot's assignment is a wait. The assignment's response must name the
operator, or the step fails rather than leave a wait no one sees. A
candidate waits while the bot's newest assignment of the operator stands:
the operator is still assigned and no one has assigned or unassigned them
since, with no comment of theirs created after it, unedited or edited by a
writer only (`hold OWNER/REPO#N: assigned to OPERATOR since T; any response
of theirs releases it`, kind `needs-human`). Any response releases it: such
a comment, a close by the operator (a closed issue is no candidate, so a
close counts once the issue is open again; an issue's author may close and
reopen it, which does not count), an unassignment by anyone but the bot,
which takes triage access, or the controller's `triage apply` decision
comment (above), created after the assignment, with the bot's unassignment
of the operator since it: a writer's comment whose first line is
`<!-- agent-board-verdict-apply -->` and that is not a run's output, the one
bot comment that counts, and only with the unassignment, two signals as the
label path's answer and removal, since an agent's comment posted as the bot
can carry the marker but not unassign anyone (agent-board#826).
The board read then reads each issue's assignees too, and a candidate the
operator is not assigned to costs no read of its assignment events, which no
assignment of theirs can stand without (agent-board#789: those reads were a
request per candidate, and spent a live pass's scheduling share on held
candidates before it reached one it could start). Where the board shows the
operator assigned, or did not read every assignee, the events are read as before.
While the assignment stands, the pass takes it off itself, one write under
`--max-writes` (`…; URL answered its assignment (assigned T), so unassigned
OPERATOR`), and considers the issue as before; an asking verdict is then
answered by that comment, as by a removal above, or triaged again with no
answer on an unassignment or close. An assignment that is not the bot's,
such as the operator's own, is no wait, but an ask replaces it with the
bot's, which their response then takes off. A candidate
labelled `needs-human` is moved over: the operator assigned, then the label
taken off, three writes (`hold OWNER/REPO#N: labelled needs-human; assign
OPERATOR in its place and take it off`); should the removal fail, the next
pass moves it again. A write that fails is the candidate's `fail` line, a
read that fails an `unreadable` hold. Everything is read from GitHub: one
more GraphQL read per candidate considered, for its assignees and its newest
100 assignment, unassignment and close events, and for an assigned
candidate its comments, which its consideration reads again, as it reads
the events again to follow up an asking verdict. Where the bot's assignment
is not among those events, more of them exist and the operator is assigned,
the wait cannot be told, so that a flood of events (an author closing and
reopening their issue) cannot release it: the candidate is held
`unreadable` until the operator is unassigned. A plan's destination, and
each issue a plan's start reads again just before it, is held by an unanswered
assignment as by the label, read only: its assignment is taken off when it
is itself a candidate. The operator must be assignable in
the work repositories. Stage 5 shows an open issue assigned to the operator
as Needs human (`assigned to the operator`), whoever assigned them: the
board read has no timeline. Only stage 4's candidates move to assignments:
epics, the sweep issue and the poll's pull request stops still use the
label. On harness work (above), a standing assignment of the bot's
or a `needs-human` label whose newest verdict is not the operator's (no
verdict at all included) is released instead: the operator unassigned, or
the label taken off, and one comment starting `<!-- agent-board-release -->`,
two writes under `--max-writes`, at most 5 a pass (`…, harness work: unassign
OPERATOR, released for planning`; past that, `released in a later pass`), and
the issue considered as above. The bot's own unassignment is no response
and its comment no answer, so the next pass neither assigns it again nor
takes the release as the operator's word. The needs-you list's carried `needs-human` waits are still retired by
the label's removal, so a moved wait stage 4 did not reach in a pass drops
from it until stage 4 holds it again; and the supervisor's `/release` and
`release_listed` find nothing to release on a moved item, which only the
operator's response releases. These are left for follow-ups. GitHub only: a
Forgejo pass refuses the option.

With `triageClose` (agent-board#428), `done` instead closes the issue as
completed and `obsolete` as not planned, and the pass posts one line
linking the verdict, so the operator can reopen it: the line, then the
close, again one step of two writes under `--max-writes`, and no label.
No review follows a close, so, as the supervisor's `close` does
(agent-board#111), it closes only an issue locked from before its triage
plan was posted until now, so that no visitor could add or delete text the
triage read, and whose body and every comment were written, and edited if
at all, by the operator or the bot, none of them a supervisor agent's note
(one more read, for the body and lock events). An unlocked issue, or one
locked only later, is never closed this
way, nor is one on an earlier verdict (below), whose run start the pass does
not know. Neither is one whose body or title was edited after the verdict,
nor one with any comment posted or edited after it, an earlier comment the
operator edited, a later word or an `ask create` hold alike, but for the
triage's own dispatch record and its run's agentic-job status comment, and
the bookkeeping of any other run, which says only that it started or ended
(agent-board#724): the bot's dispatch records, and its status comments
without a hand-back reason (an agent wrote that), edited by no one else. The
verdict was about the issue as triage read it. The newest lock, unlock,
title edit and reopen are each read on their own, so that no number of other
events hides one. It also closes once:
reopened after the verdict, whoever closed it, or left open by a failed
close, which leaves the pass's line for that verdict. A close refused for a
later comment or edit waits as `needs-close` (above); the verdict labels one
any other check refuses as above, the line and the hold comment saying why.
Harness work is planned again instead. Without
`triageClose` the pass never closes an issue on a verdict; the
supervisor's `close` may, and takes the label as the pass's hold of a
`done` verdict only with that comment, and refuses any bot comment after its
triage run ended, other runs' bookkeeping included. Before opening a question,
`ask create --apply` comments on the
blocked item to invalidate any earlier verdict, even if its additive labeling
leaves the pass's existing label and event unchanged
([supervisor requests](supervisor-requests.md)). Any other verdict had
nothing to do, and the issue is triaged again only once its inputs changed
(agent-board#383), and no sooner than a day after the verdict, doubled for
each follow-up triage in a row before it (one the operator's comment
started included), up to `triageFollowUpDays`. An unchanged issue waits
for a change or the operator (`hold …: triage verdict partly, URL; nothing
changed since its triage, triaged again once something does, or once
OPERATOR comments`).

With `triageReplans` (0–10, off at 0, needs `triageFollowUpDays`), the
issue is instead triaged again once that wait passes, changed or not, at
most that many times in a row (`hold …: triaged again from T, or once
OPERATOR comments`, then `start triage …`, the brief asking again); an
unchanged issue after them waits on the operator as `needs-operator`
(`hold …: nothing changed since its triage, the N in a row that planned
nothing (triageReplans); the operator decides, or it is triaged again once
something changes or OPERATOR comments`), and a change or the operator's
comment triages it again as before. The count is of the pass's re-requests
in a row, as the backoff counts them, whatever asked for each: one a
change or the operator's comment started counts too. The concrete failure it stops is an
issue whose triage planned nothing waiting for a change nothing outside
the issue makes, such as another repository's pull request merging, while
the pools are under pace: of the 34 `triage-cooldown` holds of tracker's
pass 43003938732, 32 were such verdicts (18 `partly`, 10 `not-done`), 22
of them past their day with nothing changed (agent-board#864). Each
re-request spends a triage run, so the bound is low, and the backoff
between them stands. Caller settings in `cgwalters-forge/tracker`: set
`.github/pass.json`'s `triageReplans` to `2`. With no verdict, where the run may have
failed, the issue is triaged again `triageFollowUpDays` after the record,
changed or not, as is one whose triage plan predates this and carries no
fingerprint.

An issue triaged before the pass's own triage, as by a supervisor's
dispatch, can already carry a verdict. With `triageFollowUpDays`, before a
first triage the pass reads the newest verdict the bot posted on the issue,
unedited but by a writer. Asking verdicts use the same answer-plus-removal
rule above; the pass's own hold marker does not invalidate them, nor does
an answer without a later removal. A body or title edit still invalidates
an earlier verdict. For other verdicts it takes the verdict as the triage's
when nothing happened after it: no comment posted or edited since but agentic-job's status
comments, the bot's own other comments included (an `ask create` hold is
one), and no edit of the issue's body or title (one more read, made only
when such a verdict exists). It is then
acted on as above, but labels rather than closes the issue. Any other verdict holds
it (`earlier triage verdict …; nothing changed since`) until
`triageFollowUpDays` after the verdict, as a follow-up holds an issue whose
plan carries no fingerprint, or until someone comments or edits a comment, the body or the title;
then the first triage starts.

With `epics.focus` set to `OWNER/REPO#N`, one epic comes first; unset, every
live epic ranks as above. Exactly one epic is the default only as far as a
caller's `pass.json` sets it: agent-board has no way to guess which matters, so
leaving it unset keeps today's order. The focus epic's plan is applied and its
planning asked for ahead of every other epic's, and in stage 4 its children
(its direct sub-issues, in any work repository) are considered ahead of every
other candidate, each keeping its rank among its own. Everything else is
spillover. A candidate beyond the children is considered only with a slot still
free once they have been; another epic's planning, which is a run too, waits as
a hold of kind `focus` (`due (WHY); the focus epic OWNER/REPO#N goes first`, not
the operator's and no stall) and starts at the end of stage 4 only on the terms
of the early re-plan below: no start this pass, a slot free, one a pass, with the
epic's retry or stale intro kept. An accepted plan of another epic still applies
after the focus epic's, within `epics.maxAppliesPerPass`, since that starts no
run. A [revisit](pass/revisits.md#revisits) goes only to the focus epic's children, since nothing
asked for it. The [weekly sweep](pass/weekly-sweep.md#the-weekly-sweep)'s run is spillover.

A child held only for a pool, its plan's named pool having no room, is ready but
cannot use a slot now, and the same pool holds any other plan naming it; so
spillover starts on the pools that do have room, and held focus work never idles
the board. WIP is the pass's one slot count; there is no per-pool slot. A child
that could not be read is held or failed as any candidate is, and does not count
as ready: it may stay unreadable, and that must not idle the board. Stage 2 is
not touched: pull requests already open keep their fix and review rounds and
merge, since finishing open work is the point. The maintain digest, planned
before either stage, is not held back either.

Each pass with a focus logs one line, for example `focus:
cgwalters-forge/tracker#786: 3 ready, 2 started, 40 held; spillover allowed:
no`: children judged able to start (started, failed to start, held by
`--max-dispatch` or only for a pool), those started, and candidates this pass did
not reach, children or not, with no slot left. Where stage 4 reached no candidate,
it says so after `no`. It costs no request for a focus in `epics.repository`,
whose listing stage 3 reads anyway. One in another work repository, which needs
`epics.inWorkRepositories`, takes a read of its labels and state, and the read of
its label's author that its children need anyway; stage 3 plans only
`epics.repository`'s epics, so only such a focus's children go first. A focus that is not a live epic (closed, unlabelled, labelled by
someone else, or not an issue) is refused, not ignored: `focus error: epics.focus:
…`, a failed pass, and stages 3 and 4 plan, apply and start nothing until
`pass.json` names a live epic or drops the setting, while stage 2 and the later
stages go on. So a finished focus epic, once closed, by a person or by the pass with
`epics.close`, stops new work until the setting moves: on purpose, since falling
back would be silently ignoring it. A focus whose liveness this pass did not
read is unknown, not refused (agent-board#1045): a listed epic whose labels,
label author or sub-issues could not be read, one in a work repository whose
read the budget or the rate limit refused, or any focus once stage 3
[stopped at its share](pass/order.md#order-and-effects) before judging it. The pass goes on as
without a focus and fails nothing for it, saying `schedule: epics.focus
OWNER/REPO#N is unread this pass; candidates start as without a focus`, after
`focus: epics.focus OWNER/REPO#N is unread this pass, so nothing goes first: WHY`
where stage 3 got that far; the next pass reads it again.
`--replay` shows all of this: a config naming a live epic of the recording. The
setting is refused at parse on a malformed value, on a repository that could
never hold a live epic, and on a Forgejo board, whose stages do not read it yet.

Work starts from the epics (agent-board#431). Under the triage scope
`epics`, triage, its follow-ups above, re-planning below, a triage's rerun
and [revisits](pass/revisits.md#revisits) are only for the children of live epics. An
issue outside every live epic, an unparented one the operator or the bot
opened, still runs an accepted plan (its own plan comment, or with
`bodyPlans` its body's), but is otherwise held as `outside-epics`
(`outside every live epic, so not triaged (triage scope epics)`), not the
operator's; an ended triage's verdict is still acted on: it labels the
issue, or with `triageClose` may close it.
The `candidates:` line then counts these issues too (`, N unparented: run
only with a plan`), and with `sweep` set the hold adds `; the weekly sweep
lists it`: the [weekly sweep](pass/weekly-sweep.md#the-weekly-sweep) looks at them as one batch.
The scope `all`, or `triage: true` as before scopes, triages every candidate.

The inputs are a fingerprint of what the pass reads of the issue: its title
and body, the comments of anyone but the bot, its labels, Priority, open dependencies
and open closing pull requests. The bot's own comments (plans, dispatch
records, verdicts) are left out, so they never make an issue due; its other
writes, such as a Priority an epic's apply sets, do. With
`triageFollowUpDays` or `revisit`, each triage plan comment the pass posts
carries the fingerprint as read just before its start, on a hidden line
`<!-- agent-board-inputs: HASH -->` after its intro; the forge stays the only
state. A pass compares it with a fresh read only once the wait is over, at
the cost of a request for the body each pass while such an issue stays
unchanged. The sub-issues of an issue outside an epic are not read for it.

With `replanAfterDays` (agent-board#347), an issue whose newest plan is an
implement plan that was dispatched, whose run is no longer in flight, and that
is still open with no open bot or operator pull request, is triaged again to
plan the rest of it, through the same triage run and dispatch-record protocol,
with no other scheduler marker. It is due `replanAfterDays` after the plan's
dispatch record last changed: the pass does not read when the run ended, and
the run-in-flight hold already waits while it runs. Until then the issue is
held with its due time. The triage posts its own plan, which becomes the
newest and gets its own record, so each implement run is re-planned at most
once; once that triage ends, it is handled as any triage above.

Before either, when the dispatched implement plan is for the issue itself
and the issue is not held outside every live epic, the pass looks for the
pull request its run opened (agent-board#484): one GraphQL read of the
plan's repository for a pull request by the bot from the run's head branch,
`dispatch/implement/agent-run-ID`, `ID` being the run its dispatch record
names, merged into the default branch. One merged into another branch, as a
stacked slice's base, has not landed. Without one, nothing above changes; a
failed read holds the issue as unreadable. A batch's extra is left to its
batch, whose pull request is asked only to name the extras it left
unfinished. The job plan has no field saying whether a run finishes its
issue, but the run's pull request declares it: agentic-job's apply adds
`Closes #N` to every implement pull request unless the agent writes
`Part of #N` because its plan covered only part, and a reviewer merging
only an incremental part removes the closing line
([agentic-job's dispatch](https://github.com/cgwalters-forge/agentic-job/blob/main/docs/dispatch.md)).
So:

- A merged pull request that still closes the issue, as GitHub reads it (a
  closing keyword then `#N`, `OWNER/REPO#N` or the issue's URL, by number,
  so `Closes #410` is not #41), said it finishes it, and the issue stayed
  open only because the close did not happen. The pass posts one comment
  linking the pull request, on a hidden first line
  `<!-- agent-board-merged: PULL-URL -->`, and closes the issue as
  completed, logging `hold OWNER/REPO#N: its dispatched pull request URL
  merged and finishes it; close as completed`. This needs no setting. It is
  two writes under `--max-writes`, or one where the comment is there
  already, as when an earlier pass's close failed, so the comment is never
  posted twice; a preview logs the same line and writes nothing. An issue
  closed already gets no comment, and one reopened since the pull request
  merged is a person's call: it is not closed again, and is handled as
  above.
- Anything short of a close (`Part of`, `Refs`, or no reference at all) is
  re-planned at once with `replanAfterDays`, rather than when the days are
  due, its triage plan's intro naming the pull request; without
  `replanAfterDays` it stays held as dispatched. A re-plan's triage may
  still find the issue done and say so in its verdict.

Before this, a finished issue whose close did not happen stayed open: a
plan stacked on it waited, and `replanAfterDays` spent a triage run to find
it done. A merged slice that did only part of an issue waited the whole
`replanAfterDays` before the rest was planned.

With `bodyPlans` (agent-board#342), an issue in the board's first two Priority
options (P0 and P1) that has no plan comment is first read for a plan in its
own body: one `agent-board-plan` block, weighed as a plan comment is. The
body must be the operator's or the bot's, if edited last edited by one of
them, and its plan must pass the plan checks. Such a plan is treated as the
issue's accepted plan, with the same holds, target repository and pool checks.
At its start the pass reads the body and comments again, and holds the issue
if the body changed or a plan comment appeared. It then posts a copy as the
issue's plan comment and dispatches and records that copy through the plan
protocol, only while it is still the newest plan, so it runs once; from
then on the copy is the plan, and a later edit of the body changes nothing. A
body with no such block, or another author's, leaves the issue to triage. A
body plan that is invalid, or that someone else edited last, holds the issue.
An epic plan may not put a plan block in a body it writes.

The one automatic rerun is meant for infrastructure: a scheduled run that
failed before the agent's work could succeed or fail on its own (runner lost,
setup or checkout failed, broker or forge outage). With `starts`, a run that
failed before its agent session started, or whose inference token its
broker lost mid-run, is that, by the rule of
[start failures](pass/start-failures.md#start-failures); without it, [`reruns`](pass/reruns.md#reruns) re-runs
any failed run once, and a second failure is left for a person.

With an accepted implement or triage plan, dispatch precisely that plan once,
its brief and kind as written (agent-board#643): an operator or planner triage
plan that steers a triage, for example with a decision as context, starts as
`start triage OWNER/REPO#N plan=ID pool=P` within the same work-repository
and target checks, WIP, pool choice (its own pool, or without one the
`triagePools`), `--max-dispatch`, lease and recheck as an implement plan, and
counts as a triage start. A triage run changes no files, so it is not checked
for overlap, stacked or batched. An invalid
newest plan does not mean “no plan”; report it, never fall back. Recorded plans
do not run again, except by the rerun above, or with `starts` once an
implement plan's run and its rerun failed on infrastructure; an operator/planner
edit or replacement is needed. A recorded triage plan whose run has ended is
never started again: with `triageFollowUpDays` it is followed up as the pass's
own triage plans are, else held as `dispatched`. Research plans remain manual
by default. `researchPlans: true` (GitHub only) starts accepted, unrecorded
research plans on their own issue through the same start path, pacing, WIP,
leases and caps as implement and triage plans. The opt-in prevents unexpected
spending on research that previously required manual dispatch. An explicit pool
is respected; without one, `triagePools` (or `planPools`) applies. Research
changes no files, so overlap/stack/batch checks do not apply. Its dispatch record
prevents another start; report follow-up and automatic research reruns remain
manual. `skipActiveWork` retains precedence as described by that setting.
`sessionPlans: true` (GitHub only, off by default) starts accepted, unrecorded
[session](sessions.md) plans the same way, but only from a comment the
operator wrote and last edited: a session is a long run over a whole
repository, so starting one is the operator's decision, not a planner's,
and the planner's session plan holds its issue (`hold OWNER/REPO#N: plan ID
is a session plan the operator did not write; …`), as does one in an issue
body, whose `bodyPlans` copy would be the planner's. Its batch is a
proposal the pass does not apply yet. The pass's own session plans, one a
day on each configured anchor issue, are [daily sessions](pass/daily-sessions.md#daily-sessions)'
and need no `sessionPlans`; an anchor is no candidate here.
Plans for a different issue stay manual (`needs-operator`): a triage plan of another issue than the
one it is on (`hold OWNER/REPO#N: plan ID triages OWNER/REPO#M, not this
issue; …`), whose run's verdict or plan would land where this issue's
follow-up does not look; likewise a research plan for a different issue.
The maintain digest's research run is
the pass's own, not an issue's plan.

Draw among the eligible configured automatic pools, each in proportion to its
room (`target_percent * elapsed_fraction - used_percent`, or a grant's allowed
past used), counted from a floor of 1 point to a cap of 100, so a pool just
past its pace, still within its burst, keeps a small share: room 23 against
room -3 draws about 96% and 4%. The draw stays random, so every eligible pool
keeps being exercised; config order does not weight it, a duplicated name
counts once, and a draw that cannot get entropy waits.
Exclude held, exhausted, reset, missing or stale readings (snapshot older than
45 minutes or paced observation older than 30 hours), and readings more than five
minutes in the future. If none qualifies, wait;
do not fall back to a held/unknown pool. Negative room alone does not exclude a
pool if its normalized burst-aware hold is false. An explicit plan pool is
respected, not silently replaced, and must pass the same checks. Pacing applies
to planning and triage too. Capacity is filled by this same rule whether under
or over pace; there is no fill mode, retry pool or shortened planning interval.

This covers implementation from pool-less saved/body plans, epic planning,
no-plan triage and revisits; stage 2's fixes and continuations use poll pacing.
Explicit plan pools remain singleton choices and wait when unavailable. Generated
triage/revisit plans carry the selected pool through to workflow inputs; the
dispatch protocol refuses a conflicting saved plan rather than replacing the
checked pool. Manual dispatch and supervisor requests still name explicit pools,
as does the supervisor agent's own configured runtime: they are not automatic
candidate draws. No manual-only pool is newly opted in. Existing bounded cold
usage probes remain a separate opt-in path, not a missing-usage fallback added
by this selection change. Eligibility is based on known snapshots and cannot
guarantee freedom from provider 429s. In-flight jobs are not changed.
