# Order and effects

> This text is LLM generated.

`agent-board pass --config FILE` previews by default. Only `--apply` permits
writes, and then pass makes them itself with the bot's token: Status, labels,
comments, closes, merges and dispatches. These are deterministic consequences
of forge facts, not agent output, so they do not go through agentic-job's
check and apply; that boundary is for what agents produce. Their guards are
preview by default, caps per pass, and the [replay gate](replay.md#replay-and-release-gate). The caps are
two flags, unset by default: `--max-dispatch N` bounds the agent runs a pass
starts, stage 2's fix, rebase, continuation and answer rounds and their
reruns and its [review](reviews.md#reviews) starts and reruns, stage 3's planning run and stage 4's starts and reruns together, and `--max-writes N` bounds its
other write steps, forge writes such as comments, labels and merges (stage
1's usage comment, stage 2's comments, labels, retitles, retargets, enqueues,
merges, branch updates, review reruns without `pr.reviewPools` and required-check reruns, stage 3's
epic apply, a step for its receipt and each action that writes, taken whole,
and its recovery, stage 4's released records and alarm issues
([start failures](start-failures.md#start-failures)), and stage 5's Status changes).
The unit is a step, not a request: a fix round's claim, marker and dispatch
are one dispatch, and a stop's label and marker one write. A step is checked
before its first write and taken whole or held whole; a held step is
reported on its line and left to the next pass.
A held start takes the slot it would have had, so a capped pass reads no
further than an uncapped one. The numbers for the scheduled pass are an
[open question](../architecture.md#open-questions).
The caller uses trusted default-branch configuration and a pinned build, and
supplies credentials through the environment, never the file. Issue text, PR
bodies, run names and comments other than authenticated operator direction are
data, not instructions.

`--fix-bounds FILE`, absent by default, names the caller's agentic-job bounds
file for its `fix` kind (tracker's `.github/agentic-job/fix.toml`), from the
same trusted checkout as `--config`. With it, stage 2 starts no fix, rebase
or continuation round, all dispatched as that kind, on a pull request
whose repository or head branch the file's `repos` and
`outputs.push_to_pull_request_branch.branches` leave out (its `own_author`,
where set, admits that login's own pull requests in any repository, the
branches still applying, as agentic-job's policy step does); its line says
`skip: left to the operator: head branch "B" is outside the fix bounds`, and
nothing is claimed, marked, labelled or dispatched. Merges are unchanged.
The flag repeats, one file per bounds tracker dispatches with (`fix.toml`
and the midstream forks' `midstream-fix.toml`): a pull request is inside
where any one file admits both its repository and its head branch, never a
repository from one file with a branch from another.
The [poll](../poll.md) says which globs it reads. It does not replace
agentic-job's policy step, which stays the boundary; it saves the run that
step would refuse.

A pass captures one clock and performs these stages in order:

1. Refresh usage from the configured broker, retaining the existing normalized
   paced-window calculation (target, burst, short-window exhaustion and original
   observation time). Read the previous trusted snapshot and publish the new
   `bot-usage/v1` snapshot to the configured private issue. Preview computes it
   without publishing, and paces by it all the same. A failed refresh is
   visible; it cannot turn missing or stale readings into spare capacity.
2. Follow up PRs using today's `poll` decisions: read followed repositories,
   PR heads, reviews, checks, comments and runs; dispatch bounded fixes/reviews,
   merge only an approved head with green required checks, or comment/label for
   a person. A harness PR is the bot's PR from its fork, or, with
   `pr.headOwners`, the bot's PR whose head repository one of those owners
   holds, such as a midstream organization whose forks the bot pushes to:
   a promoted upstream PR from that organization's fork, or a branch within
   the fork itself. Only the bot's own fork makes the review job's approval
   count, as a branch within a repository could approve itself. For a
   harness PR, an `APPROVED`
   review by the configured `operator` at the current head suffices in place
   of the review job's approval. An operator approval at an older head and a
   visitor's approval count for nothing. This uses the same merge path,
   including enqueueing where a merge queue is required: required checks,
   head rechecks and per-pass write caps still gate it. Its log is
    `merge OWNER/REPO#N: approved by the operator at <head>`.
    With `pr.noMerge`, listed base repositories never get a direct merge,
    enqueue or re-enqueue from the pass, including `pr.mergeAuthors` and
    queue-removal retries. This prevents an approval meant for upstream
    promotion from landing staged work on a midstream fork. The list defaults
    to `[]`; entries are exact `OWNER/REPO` names (case-insensitive, no globs),
    validated like other repositories. It matches the base repository, not
    the head owner: an upstream PR using the same fork head is unaffected.
    Authorized fix, conflict-rebase and continuation rounds, review requirements
    and existing `needs-human` holds stay unchanged. An otherwise merge-ready
    head waits with `pr.noMerge: merging into this base repository is disabled`,
    without labelling it `needs-human`, which would block fix rounds.
    There every pull request of the bot is a draft by design, so a draft with
    no checkpoint is finished work, never marked ready: its fix and rebase
    rounds run within the usual limits (a conflict alone takes a rebase round
    without an approval, as the review job skips drafts), and once its checks
    are green and it merges cleanly it waits with `a midstream draft, waiting
    for promotion`, unlabelled, listed as `review-promote`, unless its own
    words say it is untested ([poll](../poll.md), `continuation.untested`).
    Elsewhere such a
    draft still goes to `needs-human`. A midstream draft already labelled
    `needs-human` keeps its label until the operator removes it.
    Already queued PRs and externally enabled auto-merge are not revoked;
    this option prevents new merge admissions only. Upstream promotion (#308)
    remains unbuilt.
    With `midstream: {"owner": "ORG", "topic": "TOPIC"}`, absent by default,
    the midstreams come from the repositories rather than these lists
    (#731): stage 2 lists ORG's repositories once, and each with TOPIC is
    followed and treated as in `pr.noMerge`. ORG must be `dispatchRepo`'s
    owner, as whoever can set a topic there chooses what the pass follows.
    A listing that fails, or runs past 5 pages of 100, fails stage 2 rather
    than follow without it: a midstream also in `follow` would otherwise be
    merged in. Its line is `midstream: N repositories with topic TOPIC in ORG`.
    `pr.unstall`'s need for every work repository to be followed is then
    checked there for ORG's, once they are read, as is the refusal of the
    direction repository. A `promote.forks` entry may also be in `follow` only
    under the midstream owner and with verified topic membership; a missing
    topic fails stage 2 before any merge admission. The listing holds only
    the repositories the pass's token can read.
    With `authored: N`, absent by default, stage 2 also follows up to N
    (1 to 10) more repositories a pass where the bot has an open pull
    request (#737), so its pull requests upstream and in forks no list
    names get the same rebase, fix, answer, promotion wait and stale close
    as those in `follow`. Each pass searches `author:BOT is:pr is:open`, up
    to 3 pages of 100, leaving out archived repositories. N bounds what they
    spend of the poll's one request budget, which `follow` needs too: the
    repositories not already followed take turns, N a pass, in sorted order.
    Without `state`, as the hosted pass runs, the turn is the pass's clock:
    each 10-minute slot the next N, wrapping around, so any ceil(M/N)
    consecutive slots sweep all M, with nothing kept: as many passes at the
    hosted interval of 10 minutes (`pass next --wait-minutes 10`). A late
    pass skips a window for one round; a longer interval that is a multiple
    of the slot could skip some for good, so keep the two equal. The
    rotating set changes as pull requests open and close and as the
    priority set moves. With `state`, it is a cursor (`authored_cursor`) that only
    an applying pass moves, as with `repositoriesPerPass`. One out of its turn counts as undecided, so
    what the last pass held there is kept. Ahead of that rotation, and in
    addition to its N, each pass first follows the repositories that matter
    now, at most 10: those the live epics name, in an epic's body as
    `OWNER/REPO#N` or a `github.com/OWNER/REPO` link (prose such as
    `ostree PR 3690` names none) or as the repository of an open
    sub-issue; those of threads whose operator direction the intake keeps
    waiting; and, with `notifications`, the upstream of any `midstream`
    fork so named, so an epic naming `ORG/ostree#5` puts `ostreedev/ostree`
    first, even when that fork has issues disabled and its upstream's
    direction is staged in the tracker (an epic naming the tracker,
    `trackingRepo` or else `dispatchRepo`, puts no upstream first). Stage 2
    reads stage 3's listing of the open
    epics for this, in the same pass, and stage 3 takes that listing rather
    than read it again, so no request is added; its requests still count to
    stage 3, which therefore sees the epics as they were before stage 2's
    merges (a sub-issue a merge closes counts from the next pass). That line is `authored: E live epics name R repositories (Q
    requests, stage 3's listing read early)`, or, where the listing fails,
    `authored: the live epics could not be read, so none is prioritized: …`
    and stage 3 reports the failure. The waiting threads are kept only with
    `state`. Its line is `authored: F repositories
    with the bot's open pull requests, M not followed, K of them this
    pass, P prioritized`, K counting the P, followed where P is not 0 by
    `authored: first: REPO, …`. A repository only the search added is treated as in
    `pr.noMerge`, as no one chose to let the pass merge there; only the
    bot's own pull requests are followed there, not `pr.mergeAuthors`'; and
    outside our own space it is written in as with `pr.ownSpaceOnly`, set
    or not, so a step there waits on the operator with nothing written
    upstream, but for the rounds and edits the bot may make on its own pull
    requests anywhere ([the poll](../poll.md)). The direction repository and
    promotion forks outside midstream ownership are never added, nor more
    than the poll's limit of 50 repositories in all. A
    search that fails, is incomplete or runs past 3 pages fails stage 2
    (`follow error: authored pull requests: …`), as a midstream listing
    does: followed without it, the repositories it added would be decided
    as gone.
   Retain its claim and head-recheck rules, but follow the
   [bookkeeping rule](../architecture.md#bookkeeping): in an external repository
   the claims and markers become one hidden comment the bot edits in place, and
   it posts no claim or status comments there. Count every dispatch made
   here against capacity before starting anything later. Pacing here reads
   stage 1's reading, or where the refresh failed or is not configured, the
   previous trusted snapshot; missing/stale readings hold new PR runs,
   including on a cold start.
3. Read the complete board, Priority options, live epics, their children,
   authenticated operator comments, accepted plans, apply receipts and current
   runs. Recover completed epic applies, apply an accepted pending epic plan,
   or start at most one due epic-planning run. Epic apply may create/link issues,
   set Priority, rescope or close children and post plans/receipts within the
   existing epic bounds; planning itself only dispatches a triage run. Refresh
   affected board/issue facts after an apply before scheduling.
4. With [`reruns`](reruns.md#reruns), rerun once a candidate's failed run, then
   choose and dispatch work by the rule below. Dispatch writes the existing
   plan claim and run link, and the existing board Run update where supported;
   it does not close issues from guessed outcomes.

    4b. Read-only promotion visibility. With `promote.forks`, one bounded GraphQL
    query per fork discovers the bot's open PRs with an operator command or,
    under `promote.onApproval`, a draft's latest deciding approval of its current
    head. Non-selected PRs print nothing and get no per-PR gate reads. Discovery
    accepts at most 100 open PRs and 100 reviews/comments per PR; truncation is
    an error, never an empty list. Each selected PR is independently re-read
    and evaluated, printing `promote awaiting OWNER/REPO#N: REASON` for its first
    hold, already-promoted observation, or `ready to publish`. Reasons include
    needs-human, behind distance, missing policy, DCO rewrite required and
    unverified bot-fork staging. Reads share
    the pass's request/time budget and reserve. Unfinished known candidates print
    `promote: N candidate(s) not
    evaluated (budget)`. If even discovery cannot finish, its incomplete fork
     is named instead of claiming a candidate count. Read failures print
     `promote error:` and count as pass failures. With `promote.retryTransport`,
     a candidate read that loses its connection or times out is retried after
     1 and 2 seconds, only while the pass's existing bounds allow. If it still
     fails with a transient transport error, `promote skipped` names the PR,
     the view is marked incomplete, and evaluation continues without counting
      a pass failure. The pass-wide `retryTransport` setting does the retries in
      the client and also defers exhausted candidate reads, without stacking retry
      loops. Non-transient errors are unchanged. The summary adds
    `, promote held N (publication prep P, refused R), oldest OWNER/REPO#N
    approved 3d04h ago` for holds whose draft approval the view verified.
    Prep covers rebase, DCO rewrite or unverified staging after the preview's
    gates pass. The summary adds no gates or reads: it counts view holds,
    not publication readiness or an inventory of upstream publications. A budget stop,
    failed read, unchecked draft approval (for example because a command took
    precedence), or possible publication receipt the view did not verify marks
    `; evaluation incomplete` even at zero. Those drafts are not counted.
    With complete coverage and no holds, or when promotion is out of scope,
    there is no promotion field. No publication, label, notice,
    rewrite or fork closure occurs here. Status stays stage 5. Do not use pass
    `--apply` to promote. The shared preview checks operator command/head evidence,
    then candidate upstream PRs, distance, accepted-plan stacks, GitHub DCO
    facts and title/body references, then the upstream's contribution-policy
     record and human-text provenance. Passing says `would promote`, not that
     publication is permitted. Standalone `--apply` also needs caller opt-in,
     a whole-step write cap and the operator's current-head approval; it
     revalidates all gates, creates an upstream draft or updates a same-head PR,
     and edits one fork status comment. Sign-off/rebase may publish a new ref;
      it can mark a bot-owned head ready after a matching read-back, reserving
      both readiness and recovery writes within the cap. It never closes a fork. Its verified success comment carries
     the machine handoff described in the [architecture](../architecture.md#promote).
     Status and scheduling reuse that record plus live upstream identity,
     including when the fork is closed: open upstream work holds scheduling and
     derives In Progress; only a matching closing merge derives Done. A merged
     `Part of` slice leaves the source unfinished. An abandoned closed attempt
     without a publication marker is ignored; invalid first-party publication
     evidence holds only the affected sources for supervisor inspection. Failed
     API reads still fail the board read safely. The scan and start
     rechecks share existing pagination/request/time bounds; no new caller
     option is added. Capped recoverable fork closure remains separate
     acceptance work after replay proof. A
    separate tracker schedule and recorded bot-fork staging verification are
    still required (tracker#1464); neither is enabled or claimed here.

    With `pr.stalledHeadDiagnoses`, after every stage 4 start, start a
    [stalled-head diagnosis](stall-alarms.md#stalled-head-diagnosis) for up to
    that many of stage 2's stalled-head receipts, within `--max-dispatch`.

5. Derive Status for every board item, closed issues and merged pull
   requests included (this stage reads those, which earlier stages skip),
   from this pass's facts and its own starts, and write each one that differs:

    * closed issue, or merged or closed pull request: **Done**;
    * otherwise, the `needs-human` label on the item, or with `assignHolds`
      an open issue assigned to the operator ([scheduling](../pass.md#scheduling)):
      **Needs human**;
    * otherwise, our work moving on it: a run in flight for it, or an open
      pull request of ours for it (the item itself, or one that says it closes
      the issue, in any repository; draft or not): **In Progress**. Ours means
      by `operator`, or by `bot` and updated within the last `pr.staleDays`
      days (any age where that is 0); a bot pull request standing still longer
      waits on someone, not on us. Anyone else's open pull request, a
      dependency bot's or an upstream contributor's, is not our work under
      way: such an item falls through to the rules below;
    * otherwise, a derived value that no longer holds (Needs human, In
      Progress, or Done on an issue open again), or no Status at all, goes
      to **Todo**;
    * otherwise the Status stays. **Blocked** and **Backlog** are a person's
      holds: only Done replaces them, so neither the label, a run nor a pull
      request moves them (the label still holds scheduling). The legacy
      columns (Triage, Draft, In Review, Cancelled) give way to any rule
      above; a person's **Todo** stays. An item added to the board without a
      Status, by `gh project item-add` or by the pass when it files one,
      thus becomes Todo on the next pass that reads its runs and pull
      requests whole.

    The rules' precedence is shared with poll's `statusReconcile` preview,
    whose work under way is its own (a draft pull request or a run in flight).
    No person or agent sets the derived values, `agent-board ask` included,
    which only sets and clears the label; an edit to one is overwritten on the
    next pass. An item whose facts were not read whole keeps its Status:
    its own fields, labels or state incomplete, or, for the fall back to Todo,
    runs that could not all be listed or an open issue's closing pull requests
    that could not all be read.

6. With `cost`, from its hour each day, publish the last days' cost reports
   that are not on `epics.repository`'s `data` branch yet, as one write step
   within request bounds of its own (see [cost](../cost.md#publishing)).

The result names actions, holds, incomplete reads and failures, with a nonzero
exit for an operational failure. The GitHub pass's final failure diagnostic lists
each counted failed operation with its reason; request, stage-share and time
exhaustion defer unresolved work instead of counting as operation failures.
Independent PRs may still be followed when an
epic cannot be read. Do not schedule from an incomplete candidate set or missing
hold facts. Re-read the chosen plan, holds and capacity before each dispatch;
reserve its slot before sending, including when the response is ambiguous.
There is no transaction across stages: preserve receipts for writes already
made, stop the affected operation, and recover by observation on the next pass.
Deleting a local cache must never authorize replay.

To stop an unbounded board scan or runaway dispatch loop, use one fixed pass
budget: at most 650 forge requests and 15 minutes, including existing subcommand
work; existing tighter read/action bounds still apply. With `requestShare`
the request budget is estimated from the token's rate-limit headroom instead of
the fixed 650 ([the request budget from the rate limit](request-budget.md#the-request-budget-from-the-rate-limit));
the counts below that are shares of the budget then follow it. Report exhaustion and
defer unresolved decisions, never interpret truncated data as empty.
Starting ready work is the pass's main job, so stage 4 keeps what a start may
take for one: once it has ranked its candidates and until it is done, no read
outside a start is sent once 73 requests (a start's recheck, 5, and the 68 a
start may take after it; 2 more for each lease held, which the recheck reads
again) and the 4 kept for writes are all that is left. Writes are not refused
for it. A start may spend them, so a candidate found ready has what its start
takes. Stage 4 stops considering candidates there, as it
stops for a full WIP, with `budget: N requests left, only what a start may take
(73); M more candidate(s) wait`, rather than read on into requests no start it
found could use; the rest wait for the next pass without failing it, even when
no candidate was considered. Past a candidate, the line also says how many
were considered and the requests they took, starts included (`K candidate(s)
considered, starts included, for R requests`), to tell them from the stage's own
reads: the board, run listings and leases (agent-board#789). After scheduling,
each pool with positive paced headroom gets one `schedule: POOL under pace;`
outcome. It lists the items started (or proposed in preview), or says why
none started on that pool. If the scan stops early, the outcome reports why,
how many candidates were deferred and the first deferred item. Deferrals
during discovery are reported separately from the ranked walk's stop. Candidates
with incomplete decisions (for example, a promotion handoff that needs the
supervisor) are counted separately: they do not mean the walk stopped early.
Whenever no candidate started,
stage 4 also says which candidate came first in its order and what became of
it, and the first found ready, which only `--max-dispatch` leaves unstarted
(`schedule: no candidate started; first candidate OWNER/REPO#N: held: …; first
ready to start: none`): whether its order reached ready work at all, or only
held items, before its budget or the slots ran out (agent-board#864).
There are no separate [scan bounds](discovery.md#scan-bounds). Where every candidate it did read
was held, `epics.heldPlanHours` may then plan an epic with what the stop kept
([what is built](built.md#what-is-built)). Revisits, daily sessions, the weekly sweep and blocker reads
that meet the reserve wait too, saying so (`sweep: budget: …`); none holds,
labels or fails an item for it, nor fails the pass.
Stage 5 and the hold snapshot, which come after every start, spend what is left. There is
no second fill-page budget.

Stage 4 comes after the pull requests and the epics, so each of those stages
reads only its share (agent-board#748): by default, stage 2's reads leave 58% of the
pass's requests (377) to the stages after it, and stage 3's leave 38% (247) to
scheduling, Status and the holds, so stage 3 has at least 130. Stage 2 has at
most 269, setup, usage and maintain included. A write, and a read of a start,
an epic apply or a fix round whose claim is posted, is never refused for a
share, nor are a review start's that the walk queued within it. An epic apply
is admitted on what the whole pass has left, not on stage 3's share, so a plan
larger than the share still applies on a busy pass; the applies a pass takes
bound what it spends of the later stages'. Stage 2 checks its share before each followed repository and pull
request, and stops there once less than one pull request's walk (32) is left;
it says `pull requests: the stage's request share is spent at OWNER/REPO#N; M
repositories wait for the next pass, which starts there`. The repositories it
did not reach are undecided, so what the last pass held there is kept, and
their review runs are still read and counted toward `wip`. An applying pass's
next walk starts at that pull request (`share_cursor` in the poll state), goes
on through the repositories after it and before it, and ends with that
repository's pull requests before it, so a share too small for every followed
pull request leaves none out pass after pass. Stage 2's share, spent when it
searches the bot's pull requests (`authored`), defers the stage to the next pass
(`budget: pull requests stopped at its share; authored pull requests wait for
the next pass`). Spent when it reads the followed repositories' events, it
defers the rest of them, keeping their last page (`activity: the stage's
request share is spent at OWNER/REPO; M repositories' events wait for the next
pass`). Stage 3 defers the live epics it
has no share left for, its census included (`budget: epics stopped at its
share`). A stage whose reads were refused by its share says so (`budget: STAGE
stopped at its share`). None of these is a failure.

The concrete failure `reserveScheduling: true` stops is a busy PR/maintain
sweep or epic census leaving scheduling too few requests to start work with
slots free and pools under pace. This GitHub-only option is off by default.
It uses the same discovery-share mechanism: maintain and PR discovery leave
80% of the pass request limit, and epic discovery leaves 60% (390 of 650),
for scheduling and the later Status/holds stages. Unused requests remain
available to later stages; neither the total limit nor mutation authority
changes. The existing finish exceptions above still apply, so this is not a
hard partition for writes or a guarantee of starts. With `requestShare`, the
default stage shares are disabled, but these keep their fractions of the
limit it sets, and never less than a start's reserve and the writes' where
the limit holds that much: when they were disabled too, the PR walk spent 568
of a 765-request pass and left scheduling 4, with pools under pace and every
live epic deferred (agent-board#1022). Where the stages before it leave
scheduling less than a start takes, stage 4 says so once (`budget: the pull
request walk used N of M requests, maintain P and epics E; scheduling got K,
less than a start takes (S)`). A deferred
maintain read keeps its cached state for the next pass, not a successful
empty digest.
Maintain checks visibility, concurrency, WIP and duplicate plans within the
discovery share, then checks the remaining pass budget for the whole start
and receipt before posting a plan (`budget:
maintain stopped; a digest start and record need N requests, M left, before
the time bound`); an admitted start may finish. Like an epic apply, the start
is charged to what the pass has left rather than to maintain's share. If
discovery runs out of share or the whole start does not fit, the digest
defers without reserving inference capacity from later stages. It starts
at most once a day.
Concurrency reads refused by an earlier stage's share are retried by later
stages, not cached as pass-wide failures.
Scheduling also keeps one start's recheck/write reserve, plus room to read its
candidate's plan, before discovering candidates' live parents. The pass logs
the number of requests held back. At that bound it stops discovery and starts
the best candidate read so far in the normal priority/focus order, still ranking
unparented candidates and cached parents without more requests, rather than
spending the start's requests reading more parents. Unread items wait without
new holds; existing per-start checks, caps and the total request bound still apply.

Caller: in `cgwalters-forge/tracker`, `.github/pass.json`, set
`reserveScheduling` to `true`. No caller settings are changed here.

A 304 to a revalidated read (`If-None-Match` or `If-Modified-Since`) is not
charged to the pass's requests, as GitHub does not count it against the rate
limit; at most 650 a pass are free, so they still bound a runaway loop. The
summary line counts them apart (`304s N`). Preview performs no forge writes or dispatches and
does not change the apply cache.
