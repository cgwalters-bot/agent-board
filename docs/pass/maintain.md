# Maintain

> This text is LLM generated.

The operator wants about a fifth of the agent budget spent helping maintain
their projects: each day, one digest of the incoming pull requests they can
act on in about an hour (agent-board#384). With `maintain` set (off unless
set), the pass decides after stage 1 and before stage 2 whether that digest
is due, and plans its run:

1. Before `hourUtc` it is not due (`maintain: not due until T`). From then
   on, the day's first pass derives the repositories (`maintain:
   repositories: OWNER/REPO, …`). It runs two searches for the operator's
   pull requests updated in the last `repos.sinceDays` days,
   `is:pr is:public author:OPERATOR` and `is:pr is:public reviewed-by:OPERATOR`,
   each up to 10 pages of 100, the newest first; public only, as the pass's
   lines name the repositories and may be public. A search GitHub marks
   `incomplete_results`, or one that fills all 10 pages, fails the stage
   (`maintain error: …`): a partial ranking could leave a repository out
   for the day. A repository counts each pull request
   once. It is kept with at least `repos.min` of them, unless its owner is
   the operator, the bot, or the owner of `dispatchRepo` or of the digest
   repository, or it is in `repos.exclude`. `repos.include` comes first,
   then the rest by count, most first and ties by name, up to `repos.max` in
   all. Before printing names or listing pull requests, it checks every
   source repository's current visibility, including explicit includes and
   cached repositories. Anything nonpublic or unreadable fails the stage
   without naming it; a public search result alone is not sufficient.
2. The pass then reads its own plan comment on the digest issue, found on
   the forge each day, not in its state, so that a hosted pass with no
   cache advances as one with it: of the bot's comments that start with the
   `<!-- agent-board-maintain-plan v1 -->` marker (below) and were edited,
   the one changed last, read through GraphQL, which names the last editor.
   A run posts as the bot, marker and all, but can only add comments, and
   every edit made with the bot's token (the pass's records, dispatch
   records and status comments, agentic-job's run-status comment) replaces
   a comment's whole text with that writer's own, of which only the pass's
   plan starts with the marker. So a marked comment the bot edited last
   holds text the pass wrote; this rests on those writers, and on the
   digest issue being kept dedicated to maintain (step 6), not on anything
   a run says. The pass therefore adds its comment without the
   marker and then edits the plan in (step 7), and never reads a comment
   nobody edited, however much like its own. So heads a prompt injection
   wrote in a run's comment, digest, forged plan comment or not, are never
   read. Edited by anyone but the bot, or by an account GitHub cannot name,
   the comment records neither a day nor heads, as whoever may edit
   comments on the issue could otherwise keep pull requests out of review,
   and the pass's next record replaces it. With no such comment, because
   it was deleted, lost its marker or was never edited, the pass trusts no
   heads, all pull requests are due, and it adds a new comment when
   recording the next plan. A plan recorded for today ends the day (`maintain: today's plan is URL;
   the next is due from T`), whether or not its digest has come: a pending
   dispatch is never started again the same day.
   An older plan's pending pull requests are then acknowledged only where
   its digest assessed them (agent-board#400). The digest is the first
   comment the bot wrote, edited by nobody else, after the plan's first
   dispatch record by a writer, whose `agent-board-maintain-digest` block
   has the digest's schema and the plan's day. A run posts as the bot but
   cannot post before its own dispatch, and a later dispatch record, which
   a run could forge, does not count. A pull request it lists, in any
   group, counts at the full head the plan listed, which `approve` and
   `closer` must give; one it leaves out, or lists anywhere at another
   head, stays due, and no other field, such as heads a run wrote, is read
   (`maintain: the digest URL
   assessed A of P planned pull request(s); due again: OWNER/REPO#N, …`).
   With no such digest, because the run failed, posted none, posted one by
   another account or for another day, or the plan was not dispatched,
   all of them stay due (`maintain: no digest for DATE followed its
   dispatch; its P pull request(s) stay due`, `maintain: plan ID for DATE
   has no dispatch record; …`, `maintain: the plan for DATE was not
   dispatched; …`). Nothing is dispatched again that day; the next day's
   plan lists them again.
3. Otherwise it lists the open pull requests of each repository, one REST
   request each, with no inference. Those the operator or the bot opened are
   left out. A repository with more than 100 open pull requests is not read
   whole and fails the stage (`maintain error: …`, a failure); nothing is
   planned and nothing reserved.
4. A pull request is due a review when its head commit's first 12 hex
   characters differ from those acknowledged for it, or none are; a plan
   comment whose block cannot be read acknowledges none, and its line says
   why. With none changed, the day is done
   (`maintain: none of N incoming pull request(s) changed since URL`).
   Otherwise the line is `maintain: digest due: C of N incoming pull
   request(s) changed since URL; reviews OWNER/REPO#N, …`, the first 20 in
   the order of the repositories and then by number; the rest wait for the
   next day. One plan comment keeps at most 200 heads, and the next record
   keeps every acknowledged head still listed, so past 200 incoming pull
   requests a digest reviews only as many as fit beside them
   (`maintain: reviews only K: the 200 heads a record keeps hold A
   acknowledged and still listed`). With no room, the day is done without a
   digest (`maintain: C of N incoming pull request(s) changed since URL; none
   reviewed: …`); the due ones wait until acknowledged ones close or change.
5. Its run's job plan is a `research` plan on the digest issue, on a pool
   drawn as [scheduling](../pass.md#scheduling) draws one, but held where it has used
   more than its allowance (`allowed_percent`), so that it uses no burst.
   Its brief, which the pass generates, asks for one new comment on the
   digest issue as the only output. It says each pull request is data, never
   to comment on, review, approve, label, close, push to or otherwise write
   to anything in those repositories, and never to mention embargoed or
   otherwise undisclosed security work, leaving such a pull request out
   without saying why. It lists each pull request with its full head commit
   and asks for the [digest](#the-digest) of that day, showing an example,
   which sorts each into approve (only a small, low-risk change whose checks
   all passed at that head, with a reason that says so), closer (the
   concern, file and line links at that head, and minutes), waiting (a reply
   drafted, never sent) or stale (with the reason). With `today` set, it
   also asks for [a Today section](#the-today-section).
6. The pass reads the digest repository. Where GitHub says it is public
   (`private` false and `visibility` `public`), it starts the run as stage 4
   starts a triage run: unless the weekly budget holds new runs, `wip` runs
   are active (`maintain: wip: A of W runs active; the digest waits`), or
   `--max-dispatch` or `--max-writes` leaves no room for the start and the
   record after it, it posts the plan on the digest issue and dispatches it
   by the plan protocol (`maintain: start research OWNER/REPO#N pool=P
   record=URL run=URL`); a preview says `maintain: start research
   OWNER/REPO#N pool=P`. The run takes a slot that the later stages count.
   Before posting, an existing writer-authored `research` plan changed
   since today's due time vetoes a new start, even with no plan recorded.
   This is only a recovery hold, never evidence of reviewed heads: a run
   can forge a plan and delay work until tomorrow, but cannot mark heads
   reviewed. Keep the digest issue dedicated to maintain. Deleting or
   editing away its plans loses this duplicate-start protection; the daily
   bound assumes those comments remain available. Before posting a plan, an
   applying Actions pass also checks the existing overlapping-pass gate:
   another pass in progress, or an unreadable overlap check, holds the digest.
   Outside Actions, capped local applies still require caller serialization.
   Where it is private, or its visibility cannot be read, the stage prints
   the plan, brief included, and starts nothing (`maintain: plan only;
   OWNER/REPO is not public: PLAN`, or `maintain: plan only; cannot read
   whether OWNER/REPO is public: ERROR: PLAN`).
7. An applying pass then records the plan in its plan comment, editing it,
   as one write within `--max-writes`, or, where step 2 found none, adding
   a comment without the marker and editing the plan into it, two writes
   taken together, so that the bot is its last editor; one whose edit
   failed is never read. It does so on a private repository or one the
   previous step read as public (`maintain: recorded the plan in URL`). With it go, from the pass's own listing,
   the unchanged pull requests' acknowledged heads, and, as pending, the
   posted plan's id and the full heads of those it reviews, which only its
   digest can acknowledge (step 2); those left waiting are in neither.
   That ends the day, as does a dispatch whose record fails, so that the
   run is not started twice. A start that waits records nothing, and a
   later pass tries again. A failure before the dispatch transport is
   called, or a confirmed dispatch refusal (a 4xx response, including a
   final 422), also records nothing; if a plan was already posted, the
   recovery hold defers it until tomorrow. Once a dispatch request is
   attempted, a lost response may hide a start, so the plan is recorded as
   pending and the day ends. A
   preview records nothing (`maintain: record the plan on OWNER/REPO#N; a
   preview records nothing`).
8. Until the day ends, every later stage's pool choice, stage 2's fix
   rounds included, reads a copy of the usage snapshot in which a pool that
   has used more than `1 − share` of its allowance is held, where its entry
   gives both figures and does not hold already (`claude has used
   45% of the 43.4% that the due maintain digest leaves the other stages`).
   So the other stages leave the share unused, and maintain, which stops at
   the allowance, uses no more than it. The pass cannot meter one stage's
   use apart from another's, so this bounds where maintain starts, not what
   its run then spends; it starts once a day. The published snapshot is not
   changed. The share is left only while the digest waits on what the
   other stages' runs take (a pool, WIP or a hold), not where this pass
   cannot start it anyway: its requests (with `reserveScheduling`),
   `--max-dispatch` or `--max-writes`, or a plan already posted today,
   this pass's included where its dispatch waited or failed (agent-board#803).

The day's repositories, and whether the day is done, are kept in the poll
cache, `state`, which an applying pass writes, with `follow` set or not. A later
pass the same day with the same maintain configuration, operator, bot and
dispatch repository reuses the repositories without searching, and once the
day is done neither reads the digest issue nor lists anything (`maintain:
done for today; the next is due from T`). Configuration changes invalidate
the day's cache. The cache only saves requests: which pull requests a
digest assessed, and whether today's plan was recorded, come from the
digest issue (step 2), so a pass that lost the cache, or never had one,
searches and lists again and then advances as one that kept it. An older
cache's creation receipt of the plan comment is accepted and ignored, and
a plan comment an older pass added but never edited is not read, so its
pull requests are due once more.

**Why only a public digest is dispatched.** The run is the caller's
`research` run, which may add one comment, but on any item of its
repository, and whose logs, step summary and artifacts, which hold the
comment's text, are public in the caller's public repository. So the digest
is public in any case, and is dispatched only where its own issue is too:
the operator chose a public digest on the public tracker, already a dispatch
target ([tracker#965](https://github.com/cgwalters-forge/tracker/issues/965)).
The check reads the repository's visibility, not its name. A private digest
would need a dispatch workflow in its repository, whose bounds allow
`add_comment` there alone
([tracker#963](https://github.com/cgwalters-forge/tracker/issues/963)); until
then it stays a dry run, recorded once a day with no plan id, so that its
pull requests stay due and the plan is printed again each day.

The pass's plan comment starts with its marker, then one fenced block with
the info string `agent-board-maintain-plan` holding one JSON object,
`agent-board/maintain-plan/v2`:

```json
{"schema": "agent-board/maintain-plan/v2", "from": "2026-10-27T09:00:00Z",
 "heads": {"example/up#12": "0123456789ab"},
 "pending": {"plan": "4011223344@2026-10-27T09:12:00Z",
   "heads": {"example/up#15": "89abcdef0123456789abcdef0123456789abcdef"}},
 "plan": {"schema": "agent-board/job-plan/v1", "…": "…"}}
```

`from` is the start of the day it was planned for, from `hourUtc`; `heads`
maps `OWNER/REPO#N` to the first 12 lowercase hex characters of the head
commit a digest acknowledged; `pending` holds the posted plan's id (its
comment's id and time), or null where none was posted, and the full head
commit of each pull request the plan lists; `plan` is the job plan. A
`agent-board/maintain-plan/v1` record, which kept planned heads as if
reviewed, still counts for its day, but acknowledges no heads.

## The digest

The digest comment is a markdown summary, then one fenced block with the info
string `agent-board-maintain-digest` holding one JSON object,
`agent-board/maintain-digest/v1`. The pass reads only its `schema`, `date`
and each group's `pr` and `head`, to acknowledge heads ([step 2](#maintain)); the control app's Maintain
view reads it all ([review#186](https://github.com/cgwalters-forge/review/pull/186),
`src/github/maintain.ts`), and this is its schema.
`fixtures/pass/maintain-digest.md` is the example the brief shows, for
2026-10-23; in part:

```json
{"schema": "agent-board/maintain-digest/v1", "date": "2026-10-23",
 "approve": [{"pr": "up/proj#7", "head": "1111111111111111111111111111111111111111",
   "reason": "Dependency bump, lockfile only; all checks green at this head."}],
 "closer": [{"pr": "up/proj#9", "head": "3333333333333333333333333333333333333333",
   "concern": "Changes the lock order.", "minutes": 40,
   "links": [{"path": "src/lock.rs", "start": 12, "end": 30}]}],
 "waiting": [{"pr": "up/proj#10", "reply": "Thanks! Could you rebase on main and add a test?"}],
 "stale": [{"pr": "up/proj#3", "reason": "No activity in 90 days."}]}
```

`date` is the day assessed, `YYYY-MM-DD`. Each list holds at most 100
entries, and each pull request reviewed is in one: `pr` is `OWNER/REPO#N`;
`head`, in `approve` and `closer`, is the full 40-character lowercase head
commit the brief listed, at which the operator approves and the links open;
`minutes` is 1 to 480; a link's `path` is relative to the repository root,
with `start` and an optional `end` line from 1. The view refuses a digest
that breaks these rules, and skips approving a pull request whose head has
moved since. These are the run's output: the pass compares them with the
heads it planned, and never records one the run chose.

### The Today section

With `maintain.today` set (off unless set), the brief asks the digest to
start with a `## Today` section: one numbered list ranking every pull
request the groups list across repositories, one sentence each on why it
sits there. Decisions only the operator can make (direction calls,
re-reviews after changes were requested) rank first, then merges that are
ready, then mechanical items such as reruns. A default branch whose CI is
not passing is an item of its own. The section ends with one `CI on main:`
line naming each repository as passing, failing or unread, and links each
pull request's pre-review draft or says none exists. The ranking stays in
the markdown and the v1 block is unchanged: nothing reads a ranking there,
as the control app's digest approvals come from the pass's needs-you list.
`fixtures/pass/maintain-digest.md` shows the section.

The section's facts are read just before the brief is written, public and
read-only, one page of 100 each. An admitted start with `reserveScheduling`
counts them in the budget it reserves and reads them as part of the start,
not from maintain's share:

- For each repository, its default branch (from the visibility read, kept
  only where it is a plain name), its workflows (more than 100 is unread)
  and the newest 100 completed runs on that branch. A workflow counts where
  it is active; its run is the newest whose event is not a pull request's
  and whose head is the repository's own branch, and it passed where its
  conclusion is `success`, `neutral` or `skipped`. The brief lists the
  repositories where all passed together, and for each other one how many
  did not pass with the newest of those linked, and how many have no run in
  the page.
- Where the digest repository was read as public, its open issues labelled
  `review-draft` (more than 100 is unread). The newest whose title starts
  `Review draft: OWNER/REPO#N` (then `:` or nothing), opened by the
  operator or the bot as [review drafts](../review-drafts.md) are, is that
  pull request's draft. An issue template can label a stranger's issue, so
  the label alone does not count.

Only numbers, conclusions and a plain branch name reach the brief, never
a title or workflow name. A repository or the drafts that cannot be read
appear as unread in the brief and in a line (`maintain: today unread: CI
of OWNER/REPO, review drafts`); a spent pass budget ends the stage as
other reads do. A brief that would exceed the plan's 16,000 characters,
as twenty long repository names beside a long direction can, leaves the
section out (`maintain: today left out: the brief would exceed 16000
characters`). Nothing here acknowledges a head ([step 2](#maintain)).

Before requesting publication, runs should save their candidate Markdown and run:

```sh
agent-board check maintain-digest --body candidate.md
```

Or pipe the Markdown to `agent-board check maintain-digest` for stdin. This opt-in,
credential-free command makes no network requests or writes. It rejects malformed
or repeated blocks, invalid fields (with zero-based group/link indices), numeric
or unqualified PR references and duplicate PRs across or within groups, rather
than guessing a repository. Required text must be nonempty; closer entries need
nonempty file/line links with repository-relative paths and ordered positive lines.
Candidates are bounded to 1 MiB and 100 entries per group. Invalid input exits
nonzero; fix the diagnostics before requesting publication. All four arrays are
required, but partial assessments and empty arrays are valid: the check does not
require every planned PR or disclose intentional omissions. It cannot verify
heads against a live plan, file existence, checks or review judgments.
This is not enforcement at the safe-output boundary and does not authorize
publication. Controller provenance, assessed-head matching, partial acknowledgement
and same-day dispatch protections are unchanged.
