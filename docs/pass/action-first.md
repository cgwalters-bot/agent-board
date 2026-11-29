# Action-first pull requests (GitHub)

> This text is LLM generated.

The concrete failure this prevents is spending the PR stage's share on upstream
reads and draft continuations before discovering an approved own-space PR.
`pr.actionFirst: true` is off by default. In a pass it first searches approved,
non-draft, unheld open PRs in the dispatch owner's and bot's space, then takes
fresh decisions on hits in the trusted followed set. This turn comes before
operator intake, authored discovery and activity reads, after resolving midstream
policy. Scheduling reserves cannot defer it: it gets up to 256 requests within
the global request, time and rate limits, retaining the write reserve and the
32-request decision margin. One complete search page (at most 100 results) is
required; incomplete, truncated or malformed results fail explicitly. Search
does not grant author admission or override `noMerge`, holds, current-head
approval, check, fix-round, pacing or dispatch/write caps. Conflicting and red
approved PRs are included, not just mergeable ones. Decisions already taken in
this turn are not repeated by the later walk. This may leave less capacity for
intake and scheduling; it cannot guarantee all actions when a global bound,
cap or policy gate holds them.

An approved auto-merge PR behind its base is not left waiting for GitHub to
refresh it: this turn updates its branch, preferring a rebase where repository
settings allow it, otherwise using `PUT .../update-branch`. Both requests bind
the update to the observed head. At most one branch per repository is updated
per pass, including the later walk; preview reserves the same slot without
writing. Fresh approval, admission, holds, green checks and write caps still
apply. A conflicting (`DIRTY`) auto-merge PR enters the existing bounded fix/rebase
round path rather than being skipped. Clean auto-merge and merge-queued PRs
remain GitHub's to finish. The summary includes `updated N behind auto-merge PR(s)`
(would-update steps in preview). This uses `pr.actionFirst`, not a new setting.

The ordinary walk then screens admitted own-space repositories. Discovery makes one
GraphQL listing per repository, at most 50 repositories and 100 open PRs each,
inside the existing request/time budget. A missing, malformed or incomplete
listing defers that repository, never authorizes an action from partial facts.
Discovery stops before spending the 32-request decision margin; discovered
candidates still run, and unlisted repositories resume on a later applying pass.
The saved `action_first_cursor` rotates discovery independently of the
`share_cursor` decision cut, so neither deferred listings nor priority
candidates can reset the other's progress. Preview advances neither cursor.
If neither cursor is carried and there is more than one repository, both walks
start at a repository chosen by the pass clock. The walk and the red-check turn
spread their ten-minute slots across the available starts without relying on
consecutive slots. A saved cursor takes precedence for the walk and resumes
from the actual cut. The pass logs the clock-selected repository.

Approved, non-draft, mergeable candidates run first across those repositories,
rotating from the saved share cursor within this class. Already queued/auto-merge
heads, `hold` and `noMerge` are not prioritized. Approval in this cheap screen is only
an ordering hint: each candidate takes the existing fresh head, review, check,
hold, operator-approval and admission checks before merging or enqueuing. Then
the remaining own-space PRs take their normal decisions (fix rounds and
continuations included), resuming at the saved cursor. The repository envelope,
dispatch/write caps and the stage's 32-request action margin still apply.

Upstream follow-up comes last and is read-only in this mode, including on the
bot's own upstream PRs: at most two repository listings (200 PRs), printing
candidate summaries but taking no rounds, review starts, markers or merges.
Unread upstream repositories remain undecided. When own-space work finishes,
the share cursor rotates upstream reads; preview never advances it.
The summary is `pull requests: merged/enqueued N, fix rounds N, continuations N,
upstream reads N`. Action counts are taken steps, or would-take steps in preview;
upstream reads count the bot's PR summaries, not HTTP requests. Review-run WIP
accounting retains its existing independent census and bounds.

The approved turn does not need the caller to relax scheduling reserves.
For more capacity for the remaining ordinary walk, in `cgwalters-forge/tracker`, file
`.github/pass.json`, set `pr.actionFirst` to `true`, `reserveScheduling` to
`false` and remove the obsolete `scan` object. With `requestShare` enabled,
stages share the derived budget without the default stage shares;
`reserveScheduling` keeps its shares of it.
No deployed config is changed here.

## Red-check turn (GitHub)

A bot PR with failed CI can repeatedly miss the ordinary walk when earlier
repositories spend its request share. Set `pr.redChecks` to `{}` to opt in to
a turn before the walk. It searches the configured bot's open PRs for
`status:failure`, then `status:pending` (one page of at most 100 results each).
It rotates the returned candidates by clock and stops admitting decisions within
half the remaining request share (up to 192 requests). A decision's reads stop
at that floor; once it writes, such as posting a claim, it finishes under the
normal pass bounds. It logs skips and
incomplete search coverage. It considers only followed,
admitted own-space PRs, and drops hits from unfollowed or other-space
repositories without logging them, since the search also sees private ones the
pass output must not name.
Fresh checks and round markers decide whether a hit
needs attention. It does not override holds, fix-round limits, dispatch caps,
or request and time bounds, so a hit is not a guarantee of a dispatch.

With the option enabled, a pending check with a recorded start, or a pending
commit status with a recorded creation time, is treated as failed once it is
older than six hours. Use `pr.redChecks: {"pendingHours": 12}` to change the
threshold (1–168 hours). A check with no timestamp or a required context that
has not reported at all still waits; the age of the PR alone does not prove the
check is stuck. A fix can push a new head before its run ends, so neither the
turn nor such a timeout starts another fix while the marker's run is still in
flight, or, for a dispatch without a run id, within the fix-run timeout of the
marker's time. A run that answers 404 counts as deleted when the poll's token
can list the dispatch repository's runs; otherwise it may be live and hidden
from the token, and the PR waits. Before acting on failed or overdue checks, the
poll re-reads the PR and its checks; if the head or failure evidence has
changed, it leaves the decision to a later pass.

## Changes-requested review turn (GitHub)

Set `pr.reviewTurn` to `{}` to give the bot's PRs with a fresh formal change
request a turn before the ordinary walk. It is off by default. After any
approved and red-check turns, the poll searches `review:changes_requested`
on one page of at most 100 results. Only followed, admitted own-space PRs
enter the turn. It rotates them by the pass clock so persistent search hits
cannot always take the first slots, and reserves at least half the remaining
request share for the walk (up to 192 requests for the turn). A claimed
round finishes under the normal pass bounds.

Search is only an ordering hint. The latest eligible formal review must
request changes on the current head, and the poll reads it again before
writing. The existing round ledger, holds, fix scope, pacing and dispatch
caps still apply. The turn starts only ordinary fix rounds; skipped PRs
remain eligible for the ordinary walk under its existing rules.

The hosted client gives the PR walk the pass's remaining read share, after the approved
turn, intake and discovery, rather than the standalone poll's 500-request ceiling.
It leaves the decision margin before starting another PR. Exhaustion during a
read also defers that PR: the share cursor names the first unfinished decision,
and the next applying walk starts there. This is logged as a deferral, not an
operation error; genuine API and validation errors still fail. The early approved
own-space turn retains its priority and existing bounds. No new setting is needed.
Already claimed operations and the review-run census can finish beyond the read
share, within the pass's global bounds, without a second stage-local ceiling.

The original preview on 2026-11-12 against tracker's config (main
`777e84db3923f08b8bc8dbe36c5004b035a6c0e0`), with `pr.actionFirst: true`,
`reserveScheduling: false`, `scan.reserve: true`, a three-candidate scan cap and
no saved state, proposed merges for agent-board#901 and tracker#1553/#1554 before
the draft walk stopped: `pull requests: merged/enqueued 3, fix rounds 2,
continuations 3, upstream reads 0`. It reached agentic-job, but could not
demonstrate a merge there: approved #3420's author was not followed, #3260's
checkpoint required continuation, and the other approved PRs were drafts.
The preview exited 1 because this run cannot read the private bot-ops usage
and holds issue (404); it made no forge writes. With only `pr.actionFirst`
changed, the original reserve settings stopped before the walk. Offline
coverage without scan caps merges both approved PRs in repository 25 of 30
before an eligible draft continuation in one applying pass, with upstream
traffic and a saved upstream cursor. Repeated applying walks cover discovery
deferral and persistent priority false positives. Forgejo
refuses `pr.actionFirst`.

For #903, the unchanged live tracker config still had `reserveScheduling: true`
and `scan: {candidateRequests: 8, candidates: 30, reserve: true}`. Its preview
on 2026-11-12 reserved 739 requests after PRs and 500 after epics, explaining
why the old repository discovery could fall below its 32-request margin before
reaching an approved head. With the early search, that preview found and admitted
all **16** then-current matches (not the issue's earlier 17) before intake:
eight already had auto-merge enabled; actions#220 requested operator review;
actions#245/#246/#247 lacked a current-head approval; agentic-job#3420 and
atomic-linux-sandbox#3 were red but outside fix-author admission; tracker#1502
proposed a rebase and tracker#1543 a fix. No forge writes were made. The preview
exited 1 because private bot-ops usage/holds reads returned 404, so live pacing
and dispatch admission remain unverified. The offline regression merges 17
approved heads in one applying pass with those scheduling-reserve settings.
