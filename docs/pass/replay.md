# Trying a pass

> This text is LLM generated.

The replay gate below is partly met: there is one recorded board, from 23
October, with a synthetic usage snapshot and an empty whole-board read, and
stage 3's reads of the epics tracker#596, #766 and #890 that evening appended
to it. Scenario tests edit that recording; on it #596, frozen by a title
match until tracker#851, is planned, and #890's applied plan is not applied
again. Stage 5 has its own recording of the
same day's board, trimmed to items that show each rule
(`fixtures/pass/status-2026-10-23.json`). No staging run has happened.

Try a pass without credentials, against the recorded board:

```sh
agent-board pass --config fixtures/pass/config.json --replay fixtures/pass/board-2026-10-23.json
```

Each decision is one line: `start triage|implement|planning|revisit|session OWNER/REPO#N … pool=P`,
`revisit: …` and `revisit OWNER/REPO#N: why`, `maintain: …`, `session OWNER/REPO: …`,
`apply|recover epic OWNER/REPO#N …`, `epic OWNER/REPO#N: …`, `usage: …`, `holds: …`,
`hold [epic] OWNER/REPO#N: why`, `hold wip|pools|budget: why`,
`review rerun|check rerun|run rerun OWNER/REPO#N …`,
`held by --max-dispatch: start …`, `status OWNER/REPO#N: …`, `fail …` or
`… error: …`; a pull request's
step that a cap held ends `-> held by --max-dispatch` or
`-> held by --max-writes`. With `--apply`, a started line also names its
dispatch record and run. The last line is a summary such as
`summary: dispatched 1/1, writes 3/5, held 12, requests 80 (pull requests 20, epics 25, schedule 30, status 5), points ~95, starts {"triage":1}, comments created 2, edited 1, stopped bot PRs 0`, which
counts what a preview plans and what an apply did (an uncapped kind has no
`/N`), the steps the caps held plus stage 4's stop on the weekly budget, and the pass's budgeted requests, with each
stage's share where it spent any (`setup` is the direction and dispatch-ref
reads before stage 1, `maintain` the maintain digest, `holds` the hold
snapshot), then where those requests went, and GraphQL points; `~` marks
points estimated as 1 a query and 5 a mutation where the
response reads no `rateLimit { cost }`. Where the requests went is
`endpoints {"graphql repository.issue":31,"issues comments":12,…}, causes
{"schedule":10,"cgwalters-forge/tracker#527":5,"epic cgwalters-forge/tracker#596":2,…}`
(agent-board#864): every endpoint class (a REST path's segments after the
repository, without numbers, or a GraphQL query's first nested fields), and
the ten causes that spent the most, the rest as one `"... N more"` count. A
cause is a candidate stage 4 considered, an epic stage 3 planned or whose
liveness was read, or else the stage whose own reads they were, by its name.
Both add up to `requests`, 304s refunded as for the stages. The `starts`, `comments created`
and `edited` after them are confirmed per-pass effects as defined above, also available
on the pass's `Report.effects`. Then come the bot's
[stopped pull requests](../poll.md#stopped-pull-requests-in-the-summary-1105),
in every summary. Where a GitHub stage 4 held a candidate,
`not ready {"overlap":6,"pr-open":5,"needs-human":4,…}` then counts the
candidates it screened out or read and did not start, by their hold kind's
name (the hold snapshot's `kind` above), or `error` where their consideration
failed, most first: one pass says why nothing was startable (agent-board#864).
A preview leaves the effects zero (`starts {}`)
and appends separately labelled `planned starts {"triage":1}`
(`Report.planned_starts`); it does not estimate individual planned comment
writes. The earlier caps figures still describe planned steps in a preview.
A request GitHub still refuses under a rate limit after the client's
retries stops the pass from sending anything more, as more requests only
prolong a secondary limit: the refused operation fails as usual, the
requests not sent are left out, and one `rate-limited: …` line says why,
before the summary, which includes `, rate-limited` before its final effect
 counts. The next pass carries on.
An explicit primary GraphQL point refusal is not retried. During Status, on
any of its reads or edits, it discards the snapshot or defers the remaining
edits with one `status deferred: …` line. The breaker still prevents further
requests. A recording keeps the refusal typed, so its replay defers alike.
 A limit first met by the overlap recovery
 checks, after all ordinary work, adds no failure: its `rate-limited: …` line
 says the census is incomplete, and the summary still says `, rate-limited`.
`--record FILE` previews live and saves every read as a new fixture. Add
`--replay SEED` to answer reads the token cannot make, such as a private usage
snapshot or the broker's `/usage`. A preview counts only the PR runs that stage 2 actually starts, so it
can show more free slots than an applying pass would.

## Replay and release gate

Record sanitized, complete live facts with injected clock and expected actions,
holds, writes and dispatch count; replay the contract, not every JavaScript unit
test. Include idle/free-slot boards on **22 and 23 October**, frozen epics with
completed applies but stale pending state, partial/ambiguous applies, overlap
behind rescue drafts, under-pace and over-pace pools, and Status derivation
on every rule above. Also exercise full WIP, an infrastructure failure rerun
once and a second one left for a person, missing/stale usage, invalid latest
plans, incomplete pages, lost dispatch responses and reruns after each write
boundary. Reruns must never duplicate creates or dispatches. Document
intentional differences under the drop list; zero dispatches on an idle board
with eligible free slots and usable pools is a regression, not success.

Before production, run preview then apply in a separate staging organization
with isolated repositories/project and credentials. Verify actual receipts,
recovery after interruption, capacity and overlap holds, and a second idle pass;
compare the recorded action trace with replay expectations. This document does
not claim those fixtures or the staging run have happened.

Cut over only after approval and that gate. One caller PR replaces the old
`poll.yml` jobs with a cron, serialized apply job, pinned agent-board build and
`agent-board pass --config … --apply`; delete the replaced scripts, their tests
and Justfile recipes, and disable their wake/chain triggers. No dual apply
actors. Move supervisor/release-train starts to their own crons first, preserving
their independent authorization. Keep existing receipts; optional caches may be
discarded. Rollback is reverting that single caller PR and stopping any queued
new pass before restoring the old actor; inspect ambiguous writes, never erase
claims to force a retry.

**Deployment examples only:** the source audit below is from
`cgwalters-forge/tracker` main at `1a550cc7d5089b30b5bd1e383a2efc7a9c27759c`;
the required staging deployment for that caller is `cgwalters-forge-stage`.
Neither name is a default or an agent-board policy.
