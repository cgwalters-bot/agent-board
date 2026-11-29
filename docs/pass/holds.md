# The holds snapshot

> This text is LLM generated.

With `holds` set (off unless set; agent-board#307), the pass also publishes
the holds of stages 3 and 4, so that the control app renders the pass's
verdicts rather than deriving its own from labels. Each hold is decided as a
typed value, a kind, a reason and whether it waits on the operator, and its
`hold …` line is made from that
value, so the line and the snapshot cannot say different things. Each
candidate stage 4 holds (`hold OWNER/REPO#N: R`), each epic stage 3 holds
(`hold epic OWNER/REPO#N: R`) and each hold of every new run (`hold
wip|pools|budget: R`) is one entry:

```json
{"item":"cgwalters-forge/tracker#596","url":"https://github.com/cgwalters-forge/tracker/issues/596","epic":true,"kind":"epic-unplanned","reason":"its planning request URL got no plan, nor did URL0 before it; a person comments on the epic to plan it again; label needs-human, Why Q: Planning this epic got no plan twice (its run 77 ended failure). What should change?","operator":true,"priority":"P1","question":null,"since":"2026-10-28T18:24:18Z"}
```

`reason` is the text after `hold …: ` on its line, `priority` the item's board
Priority and `question` what its board Why asks after a leading `Q:`, each null
where there is none; `since` is when the snapshots first had the hold
([stall alarms](stall-alarms.md#stall-alarms)); a hold of every new run has a null `item`, `url`,
`priority` and `question`. `operator` is true for the kinds only the operator
releases: `needs-human` (labelled so, by a person or a triage verdict),
`epic-unplanned` (an epic's planning request got no plan) and
`needs-operator` (an invalid or refused plan, a plan that names a pull
request, an apply cut short and not
proved, a plan dispatched by hand (an issue's research plan without `researchPlans`, or a triage plan
of another issue), no plan with triage off, or a run that failed again after
its [rerun](reruns.md#reruns)), and `pr-open` on an issue labelled
`needs-operator-approval` (below). The one
exception the other way is an epic whose first planning request got no plan and that the
pass retries once by itself after the cooldown (`… got no plan; planned once
more from T`): `epic-unplanned` with `operator` false. When the retry gets no
plan either, the hold is `epic-unplanned` with `operator` true; once its
`needs-human` label is on, it is `needs-human`, its Why's question in
`question`.
A candidate whose parent is not a live epic (see [Scheduling](../pass.md#scheduling))
is held `epic-not-live` with a line of its own after the `candidates:` line
(`hold OWNER/REPO#N: its parent OWNER/REPO#E is not a live epic …`), but the
snapshot has one entry per such parent instead of one per child: the
parent's `item` and `url`, `epic` true, the highest Priority among its held
children, a reason that counts them and names up to three at the board's
first two Priority options (P0 and P1), and `operator` true only where there
is one, so that the control app asks the operator once to label the epic.
The other kinds are `closed`, `needs-design` (labelled so: a parked design,
which still blocks dispatch but asks the operator nothing), `needs-close`
(an enabled triage close refused for news since its verdict, waiting on the
controller, not the operator), `needs-issue`
(a triage verdict waiting on the controller for a follow-up issue, see
[Scheduling](../pass.md#scheduling)), `blocked`
(board Blocked), `waiting-on` (open
dependencies, or a lower stacked slice not yet open), `pr-open` (the bot's or
the operator's; on an issue labelled `needs-operator-approval`, read
case-insensitively, its reason is `approve pull request REPO#N to merge` and
`operator` is true, since the poll merges the bot's pull request for it only
on the operator's approval; the pass reads the issue's labels, not the pull
request's, nor whether the review job has approved yet),
`in-flight`, `dispatched` (its plan's run has ended, or an
epic's planning request waits for its plan), `triage-cooldown` (triaged or
planned too recently to ask again), `focus` (an epic due to be planned, behind
`epics.focus`, see [Scheduling](../pass.md#scheduling)), `outside-epics` (no triage under the
triage scope `epics`, see [Scheduling](../pass.md#scheduling)), `overlap`, `overlap-ignored` (not a hold:
an overlap the `overlap` setting let start, see [Scheduling](../pass.md#scheduling)),
`blocking` (not a hold of an item but a card on the open pull request that
overlap holds name and that only a person moves, with `operator` true and
a `url` in the `/issues/N` form like every hold's, which GitHub
redirects to the pull request; see [blockers](blockers.md#blockers)),
`unreadable` (labels, pull
requests, a parent epic, a plan's target or the runs not read whole), `wip`,
`pools`, `budget` (the week's spend reached `budget.weeklyUsd`, or has no
reading; see below), `other` and `stalled` (not a hold but a
[stall alarm](stall-alarms.md#stall-alarms), with `operator` true); a reader shows a kind it does not know as
`other`. Entries are sorted by repository and number, the holds of every new
run first. A candidate whose consideration failed (`fail …`) or that the pass
did not reach has none.
After stage 5, unless stage 3 or 4 failed or stopped early (`epics error: …`,
`schedule error: …`, `epics: the pass's request or time budget is low`), the
snapshot `{"schema": "agent-board/holds/v1", "at": T, "truncated": N,
"wip": {…}, "pass": {…}, "holds": […]}`, T the clock of the pass that last
changed them, goes to the bot's own comment on
`holds.repository`'s issue `holds.issue`, found again by its first line
`<!-- agent-board-holds v1 -->`, under the same checks as the usage
comment's: a private repository, and a new comment only as the bot. It is one
write step within `--max-writes` (`holds: published URL`), except that a
pass that made progress ([stall alarms](stall-alarms.md#stall-alarms)) may publish one past
a cap above zero, so the summary may read `writes 21/20` (`holds: published
URL, one past --max-writes: it has this pass's progress`): its `progress_at`
is kept nowhere else. `--max-writes 0` still writes nothing, and a preview
says what its apply would. Where the comment
already has the same holds the line is `holds: unchanged` and nothing is
written, and a preview prints
`holds: publish to OWNER/REPO#N; a preview does not write it`. An applying
pass that waited for another in progress, or that has spent its request
budget or time bound, publishes nothing (`holds: not published; why`). A
failure is one line, `holds error: …`, counted as a failure, and the pass
goes on. The holds issue, like the usage issue, is never a candidate.

`wip` is `{"limit", "in_flight"}`: the `wip` setting, and the runs holding
a slot once stage 4 counted them, its own starts included (null where it
did not get that far). `pass` is `{"mode", "candidates", "started",
"live_epics", "progress_at"}`: `preview`, `actions` or `local`; stage 4's
`candidates: N …`; the runs stages 2 to 4 started, or in a preview would
start; the sum of stage 3's `epics: N live …`; and when an applying pass
last made progress ([stall alarms](stall-alarms.md#stall-alarms)). `candidates` and
`live_epics` are null where their stage did not get that far. With
`revisit` set, `pass` also has `revisited`, the [revisits](revisits.md#revisits) among
`started` (null where stage 4 did not get that far); without it the key is
absent, so a pass without it publishes what it did before. `wip` and
`pass` were added to v1 later, so a reader treats them as absent in an
older comment, and a change in either publishes as a change of the holds
does. With `leases` set, the snapshot also has `leases`, after `pass`: the
live [leases](leases.md#leases) the pass read, each `{"slot", "run", "item", "pool",
"taken_at", "expires_at"}` and `"override": true` where the operator took
it so; absent otherwise, and where stage 3 or 4 did not get as far as
reading them. It too was added to v1 later, and a reader treats
it as absent in an older comment.

## Per-repository work

On GitHub, with `holds` and `follow` configured (off otherwise), the same
private comment also publishes `dispatchable_work`, a read-only projection
of this pass's decisions, not a second scheduler or dispatch authority:

```json
{"schema":"agent-board/dispatchable-work/v1","repositories":{"owner/repo":{"reviews_complete":true,"issues_complete":false,"count":1,"counts":{"continue":1},"omitted":0,"items":[{"item":"owner/repo#8","kind":"continue","reason":"finish the work","operator":false,"head":"head-oid","taken":false}]}}}
```

Every followed or work repository has a section. PR kinds are `fix`,
`rebase`, `continue`, `merge` (approved and eligible for merge/enqueue), or
`held`. `taken` distinguishes decisions executed (or previewed) this pass
from work left by caps or admission. `head` binds PR observations to the
head read. `accepted-plan` entries have `plan_kind`; issue and epic holds
have `hold_kind`, `reason`, `operator` and `carried`, and `reused` where
[lean reads](lean-reads.md#lean-reads-github) took it from an earlier pass's read; a
`plan_kind` with `"reused": "plan"` is that read's plan. A held issue whose plan
stage 4 accepted stays one `held` entry that keeps `plan_kind`, and is
counted under both `held` and `accepted-plan`, so `counts` can sum past
`count`. Global holds remain in
the enclosing `holds` array. Counts include every observed entry before
the limit; at most 200 entries total are included, with each repository's
`omitted` count. Reasons are clipped to 500 characters. Repositories and
item identities sort deterministically.

`reviews_complete` is true only for a followed repository that stage 2 read
and decided; it is false for an unread or partly decided one, and for a work
repository that is not followed, whose pull requests stage 2 does not read.
`issues_complete` is currently always false: stage 4 can stop before reading
plans at WIP, pool or request limits. Accepted plans are those the existing
schedule reads and admits by scope, not a census of every issue with a plan.
No extra issue reads are made to fill the view. Carried holds remain marked;
PR and plan work is never carried as current across an unread pass. The
enclosing snapshot's `at` is the observation clock. If the comment cannot
fit, this optional section is omitted before any existing hold or operator
inbox detail is evicted; absence means unavailable, not zero work. Unchanged
work alone causes no publication. Forgejo and the control app renderer are
not implemented by this extension.

The recovery and queue rules are in [PR follow-up](../poll.md#dispatching-machine-work).
Callers already publishing holds need no new publication option. In
`cgwalters-forge/tracker`'s `.github/pass.json`, recovery needs
`pr.unstall = true` (including retitling after completion). Known flakes additionally
need `pr.mergeQueue.fixedFlakes` entries with the exact recorded job/step
signatures and their fix PRs; no signature is guessed from issue prose.

An applying pass also adds optional `pass.overhead` (added to holds/v1 later):
`{"today":{"day":"2026-10-31","complete":false,"passes":2,"starts":{"planning":1,"triage":3},"comments_created":8,"comments_edited":4},"history":[]}`.
`day` is the pass clock's UTC calendar day. `today` accumulates published
applying passes, and `history` keeps at most the seven preceding calendar
days, newest first. Starts use the decision lines' kinds: stage 2's `fix`,
`rebase`, `continue`, `answer`, `review`, `review rerun`, `check rerun` and
`run rerun`; stage 3's `planning`; stage 4's `implement`, `triage`, `research`,
`revisit`, `sweep` and `run rerun`. The maintain digest's `research` starts
also count. Missing kinds mean zero confirmed starts, not an unknown kind.
`comments_created` and `comments_edited` count the pass's own issue-comment
POSTs and PATCHes, including PR issue comments, usage, plans, receipts and
append-only dispatch records. They count once per final successful (2xx)
REST response after the client's retries; a failed, ambiguous or capped
write counts nothing. Starts count when dispatch or rerun is accepted, even
if a later bookkeeping write fails. These are effects, not the caps' write
steps. Labels, issue edits/creates, reviews, merges, board fields, reads,
agents' comments and other actors' runs are not comment writes here.
The hold snapshot's own publication is excluded, both from per-pass figures
and daily totals.

The previous published snapshot carries the aggregate. A missing, unreadable,
older (without overhead), malformed or future snapshot starts today's
observed counts with `complete: false`, never a claim of zero prior effects.
That flag persists for the day. UTC rollover moves the old day into history
and starts a new day; after a gap longer than a day the new day is incomplete
too. `complete` means the available published history carried whole, not
that every pass was observed: **a pass whose holds are not published loses
its counts from the aggregate**, including a no-effect pass left unchanged,
a capped/failed publish, or an interrupted pass. No local state or extra
reporter fills those gaps. Counts and rollover alone never make an idle pass
write; otherwise unchanged holds still say `holds: unchanged`. Previews have no
`overhead` and never add to it.
