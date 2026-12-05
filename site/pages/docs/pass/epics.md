# Epics

> This text is LLM generated.

Stage 3 reads the open `epic` issues of `epics.repository` (10 a request),
then each one's sub-issues with their board Priority (50 a request), the
board's Priority options, and each live epic's comments, and takes the live
epics in Priority order, an [`epics.focus`](../pass.md#scheduling) epic first. Its first line counts them, such as
`epics: 7 live of 17 open in example/tracker`, then one line an epic:

* `apply epic OWNER/REPO#N plan=ID: Create a sub-issue in example/work (P0);
  Close example/work#9 as not planned` where the newest accepted plan has no
  receipt, applied with `epic apply`'s checks, its comment and change time
  pinned. A new sub-issue gets its final Priority with its create: the plan's
  `set_priority` of it, else the board's last option. An applying pass ends
  the line with what the [receipt](../epic-plans.md#apply) says and
  `receipt=URL`. Its receipt and each action that writes are one write step
  each, held whole by `--max-writes`; `epics.maxAppliesPerPass` epics are
  applied a pass, counting only plans apply accepts, so each epic's unapplied
  plan is read on every pass until one is.
  A refusal or changed-plan precondition during preview validation takes no
  apply slot, so the next valid epic can apply in the same pass. Once validated,
  the slot stays reserved even if a later check races or a write fails; preview
  reserves the same slot and counts the same write steps.
* `recover epic …` where the receipt was cut short (`claimed` or `stopped`)
  and every action's effect is proved by the identities it confirmed and the
  epic now; an applying pass rewrites the receipt as `recovered`, one write.
  Writes after a create that the receipt did not confirm are observed: the
  sub-issue's link, its board Priority and its job plan. One that is not
  proved is held for a person with the actions it cannot prove, and never
  replayed; so is an epic with a receipt that cannot be read.
* `start planning OWNER/REPO#N pool=P: why` for the first due epic: a
  triage run on the epic, started as stage 4 starts one, from `planPools`,
  whose brief asks for an epic plan. It takes a slot from stage 4 and counts
  against `--max-dispatch`; one epic is planned a pass. Its plan comment is
  the bot's last planning request on the epic, edited in place where there
  is one the bot wrote and only the bot edited (agent-board#429): its new
  change time makes it a new plan. Read again just before the edit, a
  comment changed since the pass read it is left as it is, and the epic
  held to the next pass. Its dispatch record is still a comment
  of its own, since the claim protocol orders records by comment.
* Where every sub-issue of a due epic is closed (it has at least one),
  it is not planned: no plan is needed to say it is done. With
  `epics.close`, `close epic OWNER/REPO#N: every sub-issue is closed; why`
  comments so and closes it as completed, two write steps held whole by
  `--max-writes`; else `hold epic …: every sub-issue is closed; why; label
  needs-human, Why Q: …` asks the operator, setting the question in its
  board Why, then commenting and labelling it `needs-human`, three. An epic
  not on the board has no Why to set: the rest is done, the line ends `it is
  not on the board, so it has no Why`, and that fails nothing. Either
  comment's hidden first line, `<!-- agent-board-epic-done: HASH -->`,
  hashes the sub-issues and their states, so it is said once for them
  (`epic …: every sub-issue is closed, as URL says`), the bot's alone
  counting; a write that failed before the comment is made again by the
  next pass. An applying pass lists the epics again just before these
  writes, and holds an epic whose sub-issues or holds changed since
  (`…; not yet: why; the next pass reads it again`). A new sub-issue plans it again once no label holds it. The
  operator's comment after the ask, with no planning request since,
  answers it: where the label is the epic's only hold, `release epic …:
  the operator answered URL; unlabel needs-human` takes it off, one write
  step, and the epic is planned.
* `epic OWNER/REPO#N: plan ID applied; nothing changed since T`, or
  `hold epic OWNER/REPO#N: why`: a planning run in flight, a request waiting
  for its plan, or for its retry six hours after its run ended, an invalid
  newest plan, or a person's hold (`needs-human`, `needs-design`, board
  Blocked), which also says what the epic would otherwise come to.
* A request that got no plan is planned once more (`start planning …: its
  planning request URL got no plan, retried once`), its plan's comment
  naming the request it retries. When the retry gets no plan either, the
  epic is held for the operator: `hold epic …; label needs-human, Why Q: …`
  labels it `needs-human` and sets its board Why to a question with what
  the planner said (the first line of the bot's newest comment since the
  request, else how the run ended), two write steps held whole by
  `--max-writes`. A person takes the label off and comments to plan it
  again; without a comment it is labelled again.

The reads are kept small because GitHub refuses a query it judges too costly
(`RESOURCE_LIMITS_EXCEEDED`), as it refused one read of every epic's
sub-issues once there were 19 epics. An epic whose sub-issues change between
pages is held as unreadable. Where a read fails, the listing's or an epic's
sub-issues', the pass prints `epics error: …` and counts a failure, stage 3
does nothing more that pass, and stages 4 and 5 run as usual.

An applied plan is recognised from its receipt, older receipts (the hidden
claim and fingerprint comment) included, never from titles: a sub-issue
retitled, closed or reprioritised since is not missing. An epic is due when
it has no plan or request; on the operator's comment since its last plan
(for a plan that cannot be applied or recovered, since its last request too,
so a run that answers nothing is not started again);
otherwise, once a day has passed since its last request (its record, or for
an epic planned before this stage, its plan), when a sub-issue was added,
removed, closed or reopened against the receipt's fingerprint; a merged
pull request counts through the issue it closes. That wait doubles for each
applied plan in a row that had no actions, up to `triageFollowUpDays`. So
a plan with nothing to do ends planning until a sub-issue changes, and an
unchanged epic is not planned again (agent-board#383). The wait saves runs
while slots are taken, not while they sit empty: where stage 4 would end
`idle: N slot(s) free and nothing started` and stage 3 planned no epic, the
highest-Priority live epic held only by that wait (`hold epic …: its
sub-issues changed (…); planned again from T, …`) is planned at once, unless
[its last plan had nothing to do](#epic-planning-and-recovery), if
`planPools` and the budget allow a run now, as `start planning OWNER/REPO#N
pool=P: its sub-issues changed (…); early, with N slot(s) free and nothing
started`, and its hold is taken back. Still one epic a pass: the rest keep
their wait, and an epic a person holds (`needs-human`, `needs-design`,
board Blocked) or with a planning run or request in flight is never one.
Where stage 4 starts anything, the wait stands.

Idle capacity is not permission to spend more on planning. To avoid turning
every quiet pass into extra overhead, `idleReplan` is **off by default**.
On GitHub, setting it to `true` lets an otherwise idle stage 4 bring forward
at most **two** changed live epics, in Priority order, even if stage 3 already
planned one. It reuses the existing early-planning path; it does not make a
pending apply, an empty plan's backoff, a human/design/board hold, an unchanged
epic, or an in-flight planning request eligible. Stage 4 must have completed
its candidate checks without failures or unread candidates.

The selected `planPools` pool must have fresh usage from a fixed provider
window (`source: "praxis"`), be unheld, have used less than its positive
`allowed_percent` (not its burst allowance), and reset in more than zero and
at most 48 hours. A rolling grant has no reset deadline and never qualifies.
Each attempt still uses the existing pool choice, dollar budget, WIP, leases,
overlap, request/time reserve and `--max-dispatch` checks; a planning start
makes no write that `--max-writes` counts. No pool is activated and no cap is
raised. An epic an attempt does not start keeps a hold: a fresh one where a
check refuses it, else its wait, so one held by `--max-dispatch` is not
counted as started. The reason is logged as
`pools: P under pace near reset; bounded idle replan (2 per pass)`.
Without this setting or signal, the existing one-epic idle fallback remains.
An otherwise successful pass with free slots, no unread candidate and no start
in any stage prints
`pools: no ready work; unused headroom does not release holds` beside its
`idle:` line, so available quota is not mistaken for ready work.
The idle line also names the candidate count, the count considered, and up to
five hold, failure and `held by --max-…` reasons in candidate order (300
characters each), with the number of remaining reason lines. Full reasons
remain on the candidate lines; the summary makes no additional reads or writes.

The caller is external: in `cgwalters-forge/tracker`, set `.github/pass.json`
`idleReplan` to `true` to enable it after deploying the reviewed revision.
Backlog discovery and automatic activation of heavy pools are not implemented
by this option; effort routing and approval holds are unchanged. Forgejo
refuses the option rather than silently ignoring it.

Neither path plans an epic that nothing changed, or whose last plan had
nothing to do, so a board whose every candidate waits on a person can sit
idle with pools under pace (agent-board#803). `epics.heldPlanHours` (GitHub
only, **off** at `0`, at most 168) covers that case, and only that case. Stage
3 keeps the highest-Priority live epic it leaves unplanned for one of those
two reasons, with no run in flight and no person's hold, once its last
planning request (its record, or its newest plan) is at least that many hours
old. Stage 4 plans that one epic where it would otherwise start nothing: it
must have read and held every candidate, whatever held it (none unread,
failed or deferred; a board with no candidates qualifies too). On a board
with more candidates than a pass reads, stage 4's budget stops it with
candidates unread every pass, so that alone never proves one ready: where
the stop came past a candidate with nothing started, the candidates it left
unread count as held too, and the start spends the requests the stop kept
for one, as a candidate's start would, where they are whole: a candidate's
recheck that held may have spent into them, and then the epic waits, with
`budget: N requests left, fewer than stage 4 keeps for a start (K); planning
OWNER/REPO#N waits`. Stage 3 must
have planned nothing, and a `planPools` pool must be under its pace, with
room left at it. Only such pools are drawn for the run. The pass logs
`pools: P under pace with every candidate held; planning OWNER/REPO#N (one epic a pass)`,
P listing those pools, and then `start planning OWNER/REPO#N pool=P: its last
planning request was at T, H hour(s) or more ago; every candidate is held,
with P under pace and N slot(s) free and nothing started`; past a budget stop
both say `every candidate read held, M unread for the budget` (`every
candidate read is held, M unread for the budget` in the start's line) in
place of `every candidate held`, after the stop's own `budget:` and `idle:`
lines. The epic's backoff
hold, where it has one, is taken back. The start uses the same early-planning
path as above, with all its budget, WIP, overlap and `--max-dispatch` checks.
The start writes a
new planning request, so the next one for that epic waits another
`heldPlanHours` however long the board stays held. The threat it bounds is a
held board turning spare quota into a planning run per epic per pass. The
caller is `cgwalters-forge/tracker`'s `.github/pass.json`; for example
`"epics": {"heldPlanHours": 24}` beside its existing `epics` keys.

Request-budget starvation can also leave ready children unread while the pass
spends requests checking already-held candidates (#803). `readFreeHolds: true`
(GitHub only, off by default) applies existing board-proven holds before reading
assignment history: hold labels, board Blocked, open dependencies, trusted
closing pull requests and known runs in flight. It uses this pass's facts, not
a persistent hold cache, and keeps candidate priority, focus and cursor order.
Incomplete labels or closing references take the normal read path. With
`assignHolds`, `needs-human` still takes the normal migration/release path;
an assignment alone is not a read-free hold because an operator reply may have
released it. Assignment cleanup on an independently held candidate waits until
that other hold clears. `skipActiveWork` still checks research before a run-only
hold and counts trusted PR skips. File overlap still needs the accepted plan
and is not inferred from board facts. No eligibility, start recheck, request/time
reserve, WIP or spending cap changes. The external caller is
`cgwalters-forge/tracker`, `.github/pass.json`, `readFreeHolds: true`.

The opt-in supervisor [`plan_epic`](../supervisor-requests.md#lines) action is an
explicit exception: its executor's exact fixed marker comment, authored by the
configured bot and unedited, newer than the epic's last planning request,
requests an **early** plan on the next pass. It works even after a plan had
nothing to do, or when no sub-issues changed. The next planning request is newer
than the marker, consuming it once; previews or capped starts do not consume it.
Other authors, edited comments, and copies inside an agent's supervisor note or
report do not count. Pending plan apply/recovery and unanswered-request handling
still take precedence, and all existing live-epic, human/board hold, in-flight,
pool, budget and per-pass bounds remain. The supervisor action has its own
off-by-default daily cap and cannot bring one epic forward twice in 24 hours.

Not noticed
(agent-board#429): edits of the epic's or a sub-issue's text, label and
Priority churn, and a comment by anyone but the operator, whose word alone
decides an epic's plan. Other bot comments never count, even where the
operator and the bot are one login: the planner's report and the run's status
comment would otherwise read as direction after every run. Such an operator
moves an epic by replacing its plan, or once its last request is answered by
changing its sub-issues; a comment does not move it, nor answer a completion ask,
whose label they take off by hand. An idle pass
with an unchanged epic starts nothing and logs why (`epic OWNER/REPO#N: plan ID
applied; nothing changed since T, so it is not planned again`).

A pending plan refused only because actions target currently closed sub-issues
is stale: the pass asks for a fresh **whole** epic plan, without touching those
children or applying a subset. Classification requires the whole plan to pass
validation, including configuration opt-ins, with only the closed-target
restriction relaxed. Any other invalidity, including one hidden behind a closed
target in the same action, keeps it held for the operator. A stale plan is
planned again once: while its request waits, no new run starts; an unanswered
request after a day or a replacement that is stale again is held for the operator.
The new request reuses the bot's planning comment, with the usual edit recheck,
and all planning caps and human holds still apply. A claimed or ambiguous apply
is never classified this way: its receipt must be recovered or inspected.

## Epic planning and recovery

Malformed bot-written JSON can strand machine work in the operator's queue.
`replanInvalid: true` (GitHub only, off by default) gives an invalid bot-written
job plan or unparseable epic plan one replacement planning run, quoting the
parser diagnostic as data. It never repairs an operator's plan or a plan last
edited by an untrusted or unidentified account. A second invalid answer waits
on the operator; a valid replacement resets this allowance. The repair request
is an ordinary triage job plan and dispatch record, not a separate retry ledger.
Pending requests wait under the existing run/dispatch recovery rules. Existing
human holds, WIP, pool, budget, request/time and write/dispatch caps still apply;
issue recovery also requires `triage`. Preview starts nothing. Epic plans that
parse but fail apply's policy or relationship checks remain refused as before.
Planning prompts require serializing and strictly parsing the exact JSON before
posting it, including when submitted as a comment safe-output; generated plan
comments already use JSON serialization. A raw control character inside a
JSON string, usually a brief's literal line break, is read as if escaped
rather than failing the plan (agent-board#1023); one outside a string still
does. The independent safe-output checker
in agentic-job is not changed here. In `cgwalters-forge/tracker`, enable this
with `.github/pass.json`'s `replanInvalid` set to `true` after deploying this revision.

A bot-written plan can also name a separate issue that has since closed,
which holds its still-open source issue (`its plan's …: closed`).
`replanClosedTarget: true` (GitHub only, off by default) gives such a plan one
replacement triage on the source issue, an ordinary triage job plan under
`triage` and the usual start checks, whose brief carries the stale plan and
the closed issue as data and asks only for remaining, verified work. Only the
bot's own hosted implement plan, last edited by the bot and not yet
dispatched, qualifies, and only when the target is read as a closed issue with
no person's hold, run or pull request on it: a pull request, an unreadable
target, an operator's plan or another editor's keeps the hold. The pass never
reopens or writes to the closed issue and never dispatches the stale plan.
The request names the closed issue on a hidden line and spends the source's
one request for it: a later plan naming the same closed issue waits on the
operator. A triage that answers partly or not-done with no plan is followed
up as any other with `triageFollowUpDays` (without it, it stays held as
dispatched): with `triageReplans` at 0 it is asked again only once its inputs
change (the bot's own comments, Status and time are not inputs), and a valid
replacement plan goes through the normal checks.

A live, unheld epic is due initially, after changed intent/operator direction
or membership/state changes in its children since its last applied plan's
receipt, and never on a timer alone (agent-board#383), so the early re-plan
of an idle pass needs such a change too; only the retry below runs with none.
Body, label and Priority changes in its children are
churn, not demand (agent-board#429). Coalesce automatic changes for a day
after a request, doubled for each applied plan in a row with no actions,
up to `triageFollowUpDays`; new operator direction may bypass that
interval. An idle pass may cut that wait short (agent-board#499), but not after
a plan with no actions: a change since waits out the doubled interval
(`…; not early, as its last plan had nothing to do`) and then plans it, and a
plan with actions lets the next change go early again. An epic whose children are all closed is closed or asked about
once instead of planned. Ignore
the controller's own comments/timestamps as change triggers. Do not repeatedly
plan an unchanged empty epic. A planning run in flight holds that epic. A plan
must still match its requested intent and target preconditions; drift requires
a new plan, not overwriting changed child text. Read Priority values from the
project, never from a second configured list. New children default to its last
Priority option (the lowest priority); a plan's explicit set_priority overrides
that. Use the same derived default when verifying recovered create effects.

Use the existing dispatch record to identify the planning request/run and the
accepted epic plan's comment ID and change time to identify the answer. Pin
request, comment and change time when applying. No separate `coordinator/v1`
pending checkpoint may override the forge evidence. A completed run gets five
minutes for its answer to arrive; an unconfirmed dispatch gets six hours before
being reported unresolved. An unresolved request is retried once, six hours
after its run ended (or after the request, where GitHub named no run), since
a run that doesn't answer usually failed because of a temporary problem; the retry's
plan comment names the request it retries, so the next pass reads it from the
forge. A retry that is unresolved too is not retried again: the epic is
labelled `needs-human` with a `Q:` in its Why, so that it reaches the
operator's queue. New operator direction or a replacement plan is the
recovery path from there.

An epic's repository is first-party, so its apply receipt follows the
[bookkeeping rule](../architecture.md#bookkeeping): one comment on the epic, the
claim posted before any write and updated as writes are confirmed, readable
first. It has one line per sub-issue saying what the apply did to it, for
example `- Created agentic-job#715 (P0)` or `- Closed #611 as not
planned`, then one fenced
`agent-board-epic-apply` JSON block with the machine detail: the plan comment
ID and change time it claims, each confirmed action with the identity it
produced, the outcome, and the post-apply fingerprint. It replaces the hidden
`agent-board-epic-apply` claim and `agent-board-epic-fingerprint` markers, which
are still read on older epics.

On every pass, examine the trusted receipt **before** deciding that a plan is
still waiting. A claim means “do not replay,”
not “all actions succeeded.” Inspect its confirmed writes and refresh the
census. A successful dated apply result plus its
fingerprint records the post-apply membership/state baseline;
those writes are not fresh demand for planning. That fingerprint does not cover
body or Priority: retain/compare those facts separately from the resolved
request and actual effects.

If the final status was lost, establish completion only by checking every
action's effects against confirmed identities in the receipt and current
complete facts (including board membership, text, Priority, labels and child
plans as applicable). Do not identify a created issue solely by title. If all
effects are proved, resolve the request and use the fresh post-apply baseline.
If partial, ambiguous or unreadable, report the exact unresolved actions for a
person; retain the claim and never replay it. In particular, `Already claimed;
nothing changed.` is not success evidence, and stale local pending state cannot
freeze an epic whose apply is already proved. This observation-based recovery
is part of the first implementation, not deferred cleanup.
