# Changelog

User-visible changes to the `agent-board` and `gh-agent-board` binaries,
their configuration files and the records they write on the forge, newest
first. agent-board has no release yet; deployments pin a reviewed commit
(docs/setup.md#pinned-callers). The [v1 readiness checklist](docs/release.md)
lists what v1.0 waits on and what a caller may rely on.

## Unreleased

The first release will be v1.0.0, once every gate in docs/release.md is met.
Since the workspace started at 0.1.0 it has gained:

- `agent-board watch --config FILE` reads the `changes` diff of the pass
  configuration's repositories and dispatch workflow in a loop, read-only,
  and prints one line for each pull request opened, verdict on its current
  or an earlier head, new head, failed checks without a verdict, merge or
  close, and finished dispatch run, each once; `--json` prints JSON lines,
  and `--once` exits after the first read that prints. Its watermarks are its
  own, in `watch.json`, and it paces reads to 300 requests an hour on
  average. The `changes` diff gains each pull request's `head` and, under
  `watch` only, each review's `commit` and a top-level `runs`
  (agent-board#1472).

- With `"effectiveness": true`, `supervise health` reports scheduler passes,
  dispatches by pool, merges, skips and holds by reason, and stopped pull
  requests. The measurement only warns (agent-board#1433).

- The poll and scheduler stop waiting for a run still queued past
  `pr.staleRunHours` (default 48) with no job listed. It releases its issue
  and scheduler slot, and its fix round counts toward the fix limit
  (agent-board#1416).

- On Unix, `agent-board watch` reads the token's unread GitHub notifications until
  SIGTERM, revalidating one URL by ETag at GitHub's `X-Poll-Interval`, and
  prints a line for each thread it would wake for: the item, the reason and
  the seconds since the update. It holds no write path and marks nothing read
  (agent-board#1434).

- With `pr.rebaseBehind: N`, a clean bot pull request waiting on the operator
  (a midstream draft to promote, or an approve or withheld wait in our own
  space) more than N commits behind its base is rebased onto it first where
  GitHub says it rebases, at most one a repository each pass, logging
  `update: C commits behind BASE, …` (agent-board#1419).

- After a step PR has been open and unchanged for an hour, the release train
  logs a wait if GitHub confirms neither its current head nor its test merge
  commit has check runs or commit statuses. It does not halt the train, and
  pending or failed checks do not trigger the diagnostic (agent-board#1371).

- With `pr.stopLapses` and `assignHolds`, a pass stop whose review request
  still holds a pull request after its head moved lapses: the pass removes its
  own request, unless someone else renewed it or the operator commented or
  reviewed since, and follows
  the pull request again with fresh rounds, logging `stop lapse: …`
  (agent-board#1329).

- With `pr.landableFirst` and `openPrCap`, only an older bot pull request
  that is approved or at most one fix round in holds overlapping younger
  work: the wait names it, why, and the older ones it passed over. Registry
  files (CHANGELOG, features list, configuration table) are no overlap
  (agent-board#1351).

- With `pr.stopRepeatedEmpty`, the poll stops a pull request, as at the fix
  limit, when its second fix round on the same head pushes nothing, instead
  of spending the rest of `fixRounds` there. The marker records the earlier
  run as `empty_before` (agent-board#1169).

- With `pr.runReports`, a head that the poll's own fix round left unchanged,
  whose run succeeded with a checked reason for pushing nothing, stops with that reason
  quoted instead of taking the next counted fix round, and a stop quoting its
  run's reason is not started again on that head when its label comes off
  (agent-board#1301).

- With `pr.baseFailures`, a pull request whose failed checks all fail as the
  same checks at the tip of its base branch waits, logging `pre-existing failure
  on base: CHECK (BASE RUN)`, instead of taking a fix round or a stop
  (agent-board#1312).

- With `changeSweepHours`, a narrowed walk also revisits a pull request
  waiting behind a merge-queue entry, or with `pr.actionFirst` an auto-merge
  skip, when its base branch's tip has moved, from one bounded read of the
  tracked tips per pass. Before, such a pull request waited for the next full
  walk (agent-board#1075).

- A fix round the poll started whose run failed or pushed no new head is
  counted toward `fixRounds` and the next fix round starts, instead of
  stopping for the operator. A spent budget, the diagnostic round, a cancelled
  run and an operator-directed round still stop (agent-board#1294).

- With `pr.agentRecovery`, a draft still checkpointed at its continuation cap
  goes to re-planning triage rather than getting a fresh continuation budget.
  Prior rounds still count toward the checkpoint cap after a recovery grant
  (agent-board#1105).

- `agent-board pass --passes-out FILE` writes the outcome of a live GitHub
  pass that failed to a new local file as an `agent-board/passes/v1`
  document: its run, mode, result and confirmed starts. Nothing is written
  to the forge (agent-board#1015).

- The release train's optional `unreachedWorkflows` names wrappers workflow
  files no caller runs, such as `ci.yml`. Edits to them no longer stop a
  train closing for callers following the wrappers' `main` (agent-board#1123).

- A job plan's new `members` names up to five more issues and pull requests
  for one implement run. No caller takes such a run yet, so the pass holds
  the plan and `agent-board dispatch` refuses it (agent-board#1082).

- The pass's new GitHub-only `ciRepair` and the job plan's `ci_repair: true`
  admit at most one CI repair per repository at a time. The claim is a ref in
  `dispatchRepo`, taken atomically at the dispatch and bound to the repair's
  pull request. Another repair's start or rerun waits until that pull request
  closes (agent-board#1173).

- The pass's new `trackingRepo` (`dispatchRepo` unless set) names the host
  for tracking issues and `midstream` direction staged when a fork has no
  issues. Dispatch can move within the same owner while tracking receipts
  stay in place. Run URLs, own-space membership and leases still follow
  `dispatchRepo` (agent-board#1157).

- The release train's optional `requestLimit` (default 200, at most 2000)
  raises a pass's GitHub request bound. A pass that runs caller discovery
  prints how many requests discovery used, and running out during discovery
  names the repository it had reached (agent-board#1166).

- The pass's new GitHub-only `changeSweepHours` (off at 0, needs `store`
  and `state`) runs the changes diff as stage 0 from watermarks kept in the
  store, and stage 2 then visits only the pull requests it lists, every one
  at least that many hours apart; the store's schema goes to version 3 and
  its stderr line counts watermarks too (agent-board#1050).

- The pass's new GitHub-only `store` (off unless set) names a SQLite
  database in which an applying pass records the dispatch records, triage
  verdicts and accepted plans it makes or reads, and the holds of the
  snapshot it publishes, before they are fitted to the comment. Nothing reads
  it for a decision yet. A missing or unusable database is rebuilt from the
  comments later passes read (agent-board#1052).

- The pass's new GitHub-only `requestWindow` (off unless set, with
  `requestShare`) spreads the token's remaining allowance over the passes
  expected before the reset, at least a floor, and holds a pass that would
  get less than the floor instead of running it starved; its limit also
  stops GraphQL at that many points (agent-board#1042).

- Stage 2's fix, rebase, continuation, answer and triage runs share the
  pass's `wip` with its other starts instead of a fixed three a pass, which
  remains only where there is no `wip` (a standalone poll, or a pass with no
  work to schedule); a full `wip` now holds them
  (`not started: wip: N of M runs active`), counting the review job's runs
  in every followed repository before the first. Fix rounds are
  `pr.fixRounds` (`fixRounds` in standalone poll), 1 to 5, default the
  fixed 2 as before; a diagnostic round, recorded in the marker, still ends
  them (agent-board#1025).

- The pass's `reserveScheduling` keeps its stage shares under `requestShare`
  instead of being disabled by it, and stage 4 says once when the stages
  before it left less than a start takes. The new GitHub-only
  `pr.quietWaits` (on unless set to `false`) decides a bot pull request
  unchanged in its listing since a read that left it waiting on the operator
  alone, a clean midstream draft waiting for promotion or a withheld
  approval, without reading it again, for at most four hours
  (agent-board#1022, #1019).

- A plan, epic plan, triage verdict or other fenced record whose JSON strings hold raw line
  breaks or other control characters now reads as if they were escaped,
  rather than holding as "not valid JSON" (agent-board#1023).

- `agent-board eval summarize MANIFEST RUNS`, agenthome's offline three-arm
  role evaluation summarizer, moved here with its protocol (docs/eval.md),
  pending manifest, preflight report and opt-in arm bundles under `eval/`
  (agent-board#1016). Its pending summary and manifest digests match
  agenthome's byte for byte. A measurement now starts under agentic-job's per-run limits and
  the board's leases with its cell count frozen first, not a new reservation.

- `agent-board changes` without `--since`, the read-only diff of the
  followed and midstream repositories since each one's watermark, the
  first step of a change-driven pass (agent-board#894, #895): from a
  caller checkout with no flags, it reads the configuration's `follow`
  list plus the `midstream` owner's forks discovered from the
  organization's listing, one conditional list read per repository and
  detail only for what changed, and prints a summary of at most 20 lines
  or `--json`; `--commit` moves the watermarks, kept with the ETags under
  `~/.cache/agent-board/changes.json`. The `--since` list of the live
  project is unchanged (docs/changes.md). A bare `--json`, every field,
  now passes the field check of the commands that select fields, which
  refused it before.

- Session batch writes guarded by the version they were decided from
  (agent-board#849): every batch action on an issue now carries the
  issue's `updated_at` as the session read it, which the offline check
  and the pass require; the apply reads each issue's `updatedAt` before
  its first write and skips an action whose issue changed since, with
  the reason on the receipt (`skipped`) and in the pass line, applying
  the rest. A batch without the field is refused, a batch posted before
  this change included, which holds its anchor for a person until the
  next session as any refused batch does. The pass's session brief tells
  the run to carry it (docs/sessions.md#format).

- Session batches applied, the third slice of agent-board#830
  (agent-board#845): with `"apply": true` in the pass configuration's
  `sessions` section (off by default), each pass after a day's session
  started applies the batch answering it once a day, within the bounds
  its brief named and `--max-writes`, posting the receipt on the anchor
  as the claim before any write, resolving each issue named as an issue
  (never a pull request) before the first write, and applying no second
  batch on a day with a receipt; a refused batch, a cut-short apply or an
  unreadable receipt holds the anchor for the operator until the next
  session. Closes, rescopes, Priorities, epic links and posted plans are
  written as the bot; questions are listed on the receipt for the
  operator (docs/sessions.md#applying-a-batch).

- Daily sessions, the second slice of agent-board#830: with the pass
  configuration's `sessions` section (`hourUtc` and the anchor issue of
  each work repository that gets one, off by default), stage 4 starts one
  `session` run a day on each anchor, before its per-item starts and
  within the same WIP, pacing, budget and `--max-dispatch`, its brief
  naming the caller's bounds and the offline batch check; the dispatch
  record on the anchor is the day's receipt, the anchor is no candidate
  of its own, and a session run in flight now counts as a dispatch run
  (docs/sessions.md#daily-sessions).

- A `session` job plan kind, the first slice of triage per repository in
  one long run instead of many one-comment item triages (agent-board#830,
  the per-repository maintainer of tracker#1356): a session answers with
  one `agent-board-session` batch of at most 20 typed actions, each kind
  capped (5 closes, 5 rescopes, 10 Priorities, 5 epic links, 5 posted
  plans, 3 one-line questions to the operator) and checked against the
  caller's repositories, the board's Priority options and the
  `operatorAsk` domains; `agent-board check session-batch` validates one
  offline. The pass starts accepted session plans only with `sessionPlans`
  (off by default), and then only the operator's own, never the planner's;
  no batch is applied yet (docs/sessions.md).

- Harness work, issues in the work repositories of `dispatchRepo`'s owner
  outside `pr.noMerge` and the midstream forks, no longer waits on the
  operator but for their own decisions (agent-board#778): an asking triage
  verdict there is triaged again with a brief to plan it, unless it names
  `"operator"` (credentials, budget, ruleset, upstream or bounds), is a
  close to confirm, or the issue carries an operator label. With
  `assignHolds`, the bot's existing assignments and `needs-human` labels on
  such work are released, at most 5 a pass, each with one
  `<!-- agent-board-release -->` comment (docs/pass.md#scheduling).

- The hold snapshot on GitHub is no longer cut to one 65,536-character
  comment, which had left out every needs-you detail card and the pass view
  (agent-board#774): one longer than a comment is gzipped, in base64, across
  at most 4 of the bot's comments on the holds issue, the first with its
  usual marker and a header that counts them, the others with
  `<!-- agent-board-holds part v1 -->`. Readers must assemble it; the review
  app does from its matching release (docs/pass.md).

- The pass's `authored` sweep works without `state`, as the hosted pass
  runs: the repositories live epics name are read in the same pass, from
  stage 3's listing read early, so they come first every pass, and the rest
  take turns by the pass's clock, the next N each 10-minute slot, rather than
  from a cursor that was never kept. The poll state's `authored_priority` is
  read no more. Without `state` the pass also warns on stderr what the
  intake and `maintain` lose between passes (docs/pass.md).

- The pass's `notifications` intake no longer fails every pass on one
  thread: a midstream fork with issues disabled has its upstream's direction
  staged in `dispatchRepo`, a write GitHub always refuses (404, 410) leaves
  its direction to a person with a `warning:` receipt, recorded in the poll
  state's `intake_refused` so it is not tried again, other errors are
  warnings retried next pass, and direction the bot already answered by hand
  on the thread starts nothing (docs/pass.md).

- The pass's `assignHolds` (off by default) makes stage 4 wait on the
  operator by assigning them instead of labelling `needs-human`, and moves
  existing labels to assignments. Any response of theirs releases the wait,
  and the pass takes the assignment off (docs/pass.md#scheduling).

- Disposable Forgejo live coverage for opt-in Status labels and private
  append-only usage/hold snapshots, with preview, write/status caps, human
  holds, unchanged readings and public-publication refusal checked against
  the pinned service. No caller is activated (docs/forges.md#live-ci).

- The Forgejo weekly sweep no longer stops at four pages of the bot's issues:
  it reads every page within half of the pass's requests left. An unusable
  issue or epic record (an edited comment, a pull request, a malformed
  children list) is left for the operator instead of aborting every apply.
  Only recorders' comments count toward a start's proof, and receipt lines
  can no longer form a fence (docs/forges.md#the-weekly-sweep).

- Forgejo weekly sweep liveness fixes: bounded summary receipts, per-issue
  read-error holds, and retry of a plan left before its dispatch claim. The
  existing opt-in and write set are unchanged.

- An idle pass no longer re-plans an epic early after a plan that had nothing
  to do: the change waits out the backoff, then plans it
  (docs/pass/epics.md#epic-planning-and-recovery).

- An epic asked about that is not on the board is still commented on and
  labelled, and no longer fails the pass on every run for having no Why to
  set (docs/pass/built.md#what-is-built).

- Stage 2 no longer reads a `needs-human` pull request that only a person
  could move, and takes a pull request's comments with its query: a replay of
  the board of 31 October spends 98 requests there, down from 173
  (docs/pass/configuration.md#one-configuration-file).

- Optional native Forgejo revisits after normal stage 4 work, using bounded
  issue/comment reads, shared seeded sampling and the existing claim, lease,
  start and recovery path. Off by default, with no caller activation;
  PR follow-up remains refused (docs/forges.md#native-revisits).

- The weekly sweep on a Forgejo board, behind the existing `sweep` setting
  (off unless set). The bot's earliest unedited list comment, not the
  issue body, records what the sweep lists. Its run starts through stage 4's
  claim path. Its reply is applied once under an appended
  `agent-board-sweep-apply` claim and receipt, attaching issues with stage
  3's relationship comments. An apply cut short completes only half-made
  relationships. Edited or missing records label the sweep issue
  `needs-human` (docs/forges.md#the-weekly-sweep).

- A live Forgejo v17.0.1 proof in CI (docs/forges.md#live-ci). It found that
  Forgejo starts were all cancelled as wrong runs, since the server reports a
  dispatched run's `event` as empty; the adapter now accepts that, and
  `trigger_event` still has to name the dispatch.
  The Forgejo token also needs `read:organization` for label writes.

- Forgejo pass `--record` and `--replay`: a preview's forge and broker reads
  saved in order, with 404s, totals and failures, to a fixture pinned to its
  instance, and replayed offline with no token or client
  (docs/forges.md#recording-and-replay). Seeded recordings stay GitHub-only.

- Forge-aware pass name admission: dotted Forgejo logins and repository owners
  now reach identity preview, without widening GitHub rules or allowing names
  to alter API paths. Recorder-id verification and preview-only behavior remain.
- Forgejo Status label reads behind `board.statusLabels` (off by default),
  and edit-provenance checks for recorder Run/Result markers. The library
  has bounded, previewable board label/state/comment primitives and
  append-only plan claims and receipts with a recovery read; no Forgejo
  CLI write path, plan apply or dispatch is enabled yet (docs/forges.md).
- `agent-board pass`, one scheduled pass from one configuration file
  (docs/pass.md): pull request follow-up with bounded fix, rebase and
  continuation rounds, epic planning and apply, scheduled starts by
  Priority, WIP and pool pacing, board Status, reviews, reruns, start-failure
  and stall alarms, the weekly sweep, the maintain digest, leases and the
  hold snapshot for the review app. It previews unless `--apply`, within
  `--max-dispatch` and `--max-writes`, and `--replay` previews a recorded
  pass offline.
- The pull request poll, `agent-board poll` (docs/poll.md), and the
  supervisor's health pass, trigger and executor, `agent-board supervise`
  (docs/supervisor-requests.md).
- Job and epic plans, `agent-board dispatch`, `epic plan` and `epic apply`
  (docs/job-plans.md, docs/epic-plans.md), and operator actions and asks
  (docs/operator.md).
- Read-only reports: `budget`, `cost` (docs/cost.md), `prune`
  (docs/prune.md), `changes` and `status`.
- `release-train`, `broker probe`, `apps create` and `review send`
  (docs/release-train.md, docs/broker-probe.md, docs/apps.md,
  docs/review-drafts.md).
- Offline board snapshots, item queries with gh-style `--json` and `--jq`,
  and preview-only reconciliation (docs/cli.md).
