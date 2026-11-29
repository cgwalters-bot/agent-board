# A day's agent spend

> This text is LLM generated.

For daily report usage, prerequisites and worked examples, run
`agent-board cost --help` or read the [generated CLI reference](cli.md#agent-board-cost).
This page describes the accounting and publication contracts for
`agent-board/cost-day/v1` ([schema](cost-day.schema.json)). Unlike the
[budget tree](pass/budget.md#budget-tree), it counts every run with an agentic-job
artifact, including reviews, which aren't board items: a review's is named
`agent-run`, a dispatched run's `dispatch-KIND-agent-run`, for each kind
the shared agentic-job workflow (`cgwalters-agentic-job.yml` in
cgwalters-forge/actions, which tracker's dispatch and supervisor workflows
call) takes: `implement`, `triage`, `research`, `review`, `fix` and
`session` (`DISPATCH_KINDS` in `crates/board-forge/src/cost.rs`). A kind that
workflow gains later is not counted until `DISPATCH_KINDS` names it too. A
`research` or [`session`](sessions.md) run is counted under the kind its
workflow or title names, as the report's kinds have no bucket of their own
for them.

## What it reads

For each repository, the completed workflow runs created on the day
(`actions/runs?created=DATE&status=completed`; GitHub lists at most 1000 for
one filter, so a day with more is listed in halves of it, down to an hour),
and, where there are any, the repository's artifacts of each of the names
above, one listing per name (`actions/artifacts?name=NAME`), newest first,
back to the first one created before the day began (at most 2000 a name).
Not the unfiltered listing: in tracker, with some 17,800 artifacts, it reads
other workflows' artifacts too, and GitHub answers a page of it with HTTP 500
now and then, gh and curl as well (agent-board#447). One artifact counts per
run: where a run has several, the shortest name, and of a re-run's same name
the newest attempt's. A run with
such an artifact is downloaded, at most 4 MiB, and only the `summary.json` at
the top of its zip is read, at most 64 KiB unpacked, stored or deflated. From
the summary, `tokens` (`input`, `output`, `cache_read`, `cache_write`; a
missing count is 0), `model`, `repo`, `item`, `outcome`, `duration_s` and
`workflow`, the last only where nothing else names the run's kind. A run
whose artifact expired, is too large or has no readable summary is listed under `unread` with the reason, not counted; a request that
fails, the bounds below or the cache fail the whole day instead, so that a
report never leaves out a run because of a temporary problem. GitHub's server errors
(5xx) on a read are retried first, as every GET of the client is: at most 3
times, 2, 4 and 8 seconds apart, the retries not counted in the bounds
below. A read sends at most 1000
requests, the last 5 of them only for publishing, takes at most 10 minutes,
and sends nothing more once a request is refused under a rate limit.

A run's kind is the first of `review`, `implement`, `triage`, `fix`, `planning`
(`plan`) and `supervisor` (`supervis`) that a word of its artifact's prefix
(`dispatch-fix` of `dispatch-fix-agent-run`) starts with, else a word of its
workflow file name, each split at `-`, `_` and `.`, so a review's plain
`agent-run` from `review.yml` is `review`; otherwise the one the first word of
its title starts with, as in the pass's `implement OWNER/REPO#N (pool)`;
otherwise, from the summary's `workflow`, `implement` for `branch` and
`triage` for `analysis` (`branch` also serves fix runs, and `analysis` also
serves planning runs; only the name or title tells each pair apart); otherwise `other`.
Its repository
is the summary's `repo` where that is a repository name, else the one it ran
in; its item is `REPO#N` for a numeric `item`, else the summary's text.

## Prices

The pass configuration's `prices` map and its fields are documented on
[`Prices` and `Price`](../crates/board-forge/src/cost.rs).
A run's cost is `input` for its input and
cache-write tokens, `cached_input` for its cache-read tokens and `output` for
its output tokens; the four counts are taken as disjoint, so where a provider
counts cached tokens within input too, the cost is an upper bound. A run whose
model has no price is unpriced: its `usd` is null, it counts toward its
groups' `unpriced_runs` and tokens, and its tokens are listed by model under
`unpriced`. It is never counted as $0, and a group none of whose runs is
priced has a null `usd`.

## The report

`agent-board/cost-day/v1` has the `date`, the `repositories` read, `totals`,
and the groups `by_kind`, `by_model` and `by_repository`, each a map of name
to `{runs, tokens, usd, unpriced_runs}`; `top_items`, the ten items with the
highest priced cost, the group's fields with `item`; `unpriced`, by model,
`{runs, tokens}`; `runs`, each `{id, url, kind, repo, item, model, tokens,
usd, outcome, duration_s}`, by run id; and `unread`, each `{id, url, reason}`.
Dollar amounts are rounded to a hundredth of a cent. An example, the
recorded day the tests read, is
[fixtures/cost/report-2026-10-28.json](../fixtures/cost/report-2026-10-28.json).

## Publishing

With `cost` set in the pass configuration (absent, off), the pass publishes
the reports as its last stage:

```json
"cost": {"hourUtc": 6}
```

Nothing is published until the caller's configuration names it: tracker's
`.github/pass.json` had no `cost` (nor `prices`) on 29 Oct 2026, so its
passes never ran the stage, their logs have no `cost` line, and tracker has no
`data` branch (agent-board#447).

From `hourUtc` (0–23) each day, it lists `cost/` on the `data` branch of
`epics.repository`, one request, and reads and publishes each of the last
seven days before today whose `cost/YYYY-MM-DD.json` is not there: yesterday's
once a day, and the whole week on the first run, oldest first. The files go in
one commit through the git data API (a tree with the files' contents on the
branch's tree, a commit, and the branch moved, without force), which creates
the branch where it is missing. The branch is always `data`, never one the
configuration names, so never the default branch; its token, the pass's
`GH_TOKEN`, needs contents write on that repository, and the branch should be
outside rulesets that hold the default branch. The reports name the runs,
items and models of every configured repository, private ones included, so
publish them only to a repository whose readers may see those. A day that cannot be read is a
`cost error:` line, and the days that could are still published; the next
pass tries again.

The stage is one `--max-writes` step. A preview lists what is published and
says what it would publish, reading no runs. Its requests are bounded apart
from the pass's own (1000, the last 5 kept for the commit), so that a week's
backfill takes none of the other stages' budget; its time is what is left of
the pass's 15 minutes, and the commit may take 2 minutes past them. Once
either bound is spent, the days read so far are published and the rest left
to the next pass. It is skipped once a rate
limit has stopped the pass. `cost.cache` is a directory, which must exist,
kept as `--cache` is; like `state`, it saves requests only where the caller
keeps it between passes.

Runs still in progress at `hourUtc` are not in the day's report, and it is not
rewritten later: choose an hour after the day's runs have ended.
