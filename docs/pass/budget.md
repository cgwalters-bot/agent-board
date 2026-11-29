# Weekly budget

> This text is LLM generated.

With `budget.weeklyUsd` set (agent-board#281), stage 1 also records the
broker's `spend.runs`, the trailing week's cost of runs' requests at API list
prices in dollars ([praxis-credential-broker#38][spend]), in the snapshot's
`budget` (`weekly_usd`, `spent_usd`, `prices`, `unpriced_requests`, and the
broker's `since` and `unmetered_requests` where it gives them), and the
published comment ends its list `budget: $412 of $1000 this week at list
prices`. The pass's own `usage:` line leaves dollars out, since a public
repository's run log is public. Spend in another
currency, basis or window is no reading, and so is a broker without `runs`, a
total that leaves runs' requests unpriced
(`budget: $1000 a week, 3 request(s) unpriced (held)`) or does not say how many
it does, and a snapshot without it: never $0. Operators' interactive use
neither counts nor, unpriced, holds. A `since` under a week old does not hold
either: the broker's spend restarts with it until praxis-credential-broker#35,
so the week may read low after a deploy. Once the week's spend reaches the budget,
stages 3 and 4 start no new run (`hold budget: weekly budget reached; new runs
wait`, and `…; budget: weekly budget reached` on an epic stage 3 would plan);
pull requests' fix and continuation rounds go on until it is 10% past,
so that work in flight can land, then wait too (`budget: weekly budget
reached; pull requests' fix rounds wait`). A missing or stale spend reading
holds both, as missing usage does (`hold budget: the usage snapshot has no
spend reading; new runs wait`). Stage 4's stop is a `budget` hold of every
new run in the hold snapshot above, and counts as one in the summary's
`held`. Its reason names no dollar amount, so that what the pass publishes
does not either; the `usage:` line has the figures. It gives no resume time:
the broker's spend is a trailing week with no reset, so new runs go again on
the first pass whose reading is under the budget.
Without `budget` nothing holds on spend.

With `budget.source: "broker"` (agent-board#341), the budget is instead the
broker's grant for this board, `praxis-broker-grant/v1` from `budget.url`
([praxis-credential-broker#41][grant]): a share of each grant pool that the
operator's private policy sets and the broker has already paced, in
percentages, with no dollar amounts. `budget.pools` maps each of `pools` to the
grant pool it draws on (`claude` and `fable` to `anthropic`, `openai` to
`codex`). Stage 1 then writes each pool's entry from the grant, not the
broker's windows: its line reads `claude: 18% used of 32% granted on anthropic
unified_7d, read T`, the window with the least room, which ranks the pools. A
pool is held (`; holds new work (grant)`) when its grant pool or any window
says `hold`, or a window has used what it allows or gives no figures, however
old the grant. A grant that holds, a pool missing from it (no share), a pool
not marked stale without windows, a window used up or without figures, stale
or not, a grant without `observed_at` or observed in the future, and an
unreadable grant
(`usage error: reading the grant: …; every pool holds`, a failure) hold
outright (`claude: held by the grant (grant)`), and are never probed. A pool
the grant marks stale, whose holds are then the staleness, and an otherwise
unheld pool of a grant not observed in the last five hours are no reading,
which `usage.probe` may probe as above, once after a broker restart: one run
for each grant pool, none while a run is in flight on any pool drawing on it.
When `/usage` cannot be read, the pass
paces by the grant alone (`usage error: reading the broker: …; pacing reads
the grant`), never by the published snapshot. Pull requests' fix rounds pace by
the same entries. A `weeklyUsd`, or a pool's `target` or `burst`, beside it
is refused: the grant replaces them.

## Budget tree

`agent-board budget --config FILE` reads the pass configuration and prints
what work has cost so far (agent-board#281). The first line is the board, with its
`budget.weeklyUsd`. Below it come the open epics of `epics.repository`, then
each epic's sub-issues, nested as deep as GitHub nests them. Each item shows its
`Budget ($)` number field on `board` where one is set, and its actual: the cost
of its own runs plus that of its descendants. An epic that sits under another
epic appears only there. The command is read-only and holds nothing.

An item without its own `Budget ($)` under a parent that has a budget, set or
derived, gets a share of what the parent leaves unallocated: the parent's
budget, minus the budgets its children set, minus the cost of the parent's own
runs, split equally among its children without one, open or closed, and never
below $0. Such a budget is marked `shared`. An item with no budget and no
budgeted ancestor shows none. A budgeted item shows its remaining budget,
`remaining $N`, or `over by $N` once its actual has reached its budget; a
parent whose children's set budgets exceed its own shows `over-allocated by
$N`. As actuals are lower bounds, a remaining budget and a share are upper
bounds. Epics do not share the board's `budget.weeklyUsd`: it is a rate over a
week, while actuals cover all time.

A run's cost is the `<!-- agentic-job-cost: RUN usd=N partial=B -->` line that
agentic-job (agentic-job#1945) writes into the run's status comment on its
target. It is the list price in dollars. An item's own runs are those on the
item and on every pull request that closes it (GitHub's closing references,
closed pull requests included), so its implement, fix rounds and reruns all
count. A line counts only if it stands on a line of its own, in a comment by
`bot` that nobody else edited last, and that comment also carries the same
run's `<!-- agentic-job-run: RUN -->` line, as agentic-job's status comment
does. Anyone can comment on a public issue, so this keeps a pasted line from
moving an actual, and the run marker keeps a cost line copied into the agent's
own result comment from counting; it does not stop an agent that writes both
lines on purpose. Each run counts once in the whole tree, at the
first item that names it in the order shown: a pull request that closes two
sub-issues adds its runs to the first of them only. Each actual is a lower
bound, and an `at least` marks one that includes a partial cost. Some costs are
left out without an error: a run with an unknown cost leaves no line, a status
comment written as `github-actions` is not `bot`'s, a rerun that edits a single
marked status comment replaces the line before it, and a pull request that does
not say which issue it closes is not read. Actuals cover all time, not the
week. What it reads, it reads whole: it refuses more than 100 open epics or 300
items, 1000 requests, 1000 comments on an item or pull request, a sub-issue
list, a list of more than 20 closing pull requests or a set of boards that
could not be read whole, and a `Budget ($)` value that is not a dollar amount.

`agent-board budget --config FILE --split --since TIME [--until TIME]`
(agent-board#355) prints instead the share of a window's public spend that
went to upstream work rather than to the harness, as one line of percentages
and never dollars, for example `spend: 62% upstream, 38% harness (14 and 9 runs;
2 without a cost; at least, partial costs)`. A run is in the window when its
status comment last changed in it, and the window runs to now without
`--until`. One search, `commenter:BOT updated:>=SINCE`, finds the issues
and pull requests to read, with no upper bound since an item touched after the
window can still hold a status comment from it; items of private repositories are left out, as
`changes --public-only` leaves them out. The cost lines count under the rules
above, each run once. A run is the harness's when its status comment is on an
item in `budget.harnessRepositories`, and upstream otherwise. The percentages
are of the summed known cost, and the run counts are of priced runs; runs whose
status comment has no cost line are counted apart, and a window with no cost
reads `no priced runs`. `--split` is refused without `budget.harnessRepositories`,
and so is a search that finds more than 1000 items or a read past 1000 requests.
The supervisor's daily status update can carry the same line (see
[supervisor](../supervisor-requests.md#lines), `agent.passConfig`).

For four complete UTC Monday-to-Monday weeks, run this read-only report
(off unless explicitly invoked; no caller configuration or scheduled use):

```sh
agent-board budget --config FILE --four-weeks --until 2026-10-30T12:00:00Z
```

The fixed reference clock makes the intervals repeatable: here they are
`[2026-09-28T00:00:00Z, 2026-10-05T00:00:00Z)` through
`[2026-10-19T00:00:00Z, 2026-10-26T00:00:00Z)`. Without `--until`, the
reference clock is now. This is an alternative to `--split`, not a change
to its single-window output. It uses that same window reader four times,
retaining trusted markers, per-window deduplication, private exclusion and
comment/search bounds. To prevent repeated scans from multiplying request
use, all four reads together have the existing 1000-request allowance.
Any failed or bounded-out read refuses the report whole, with an error and
nonzero exit, never a successful partial report.

Each interval shows upstream/harness shares of known cost, priced run counts,
unpriced run counts, whether either side has partial costs, and its comparison
to 80%. Comparisons use unrounded values: 79.9% displayed as 80% is **not met**.
Zero total known cost, any unpriced run or either side's partial costs makes
that interval's comparison **unknown**. The four-week observed public-cost
criterion requires each week to meet 80%, not a pooled average; an established
failing week makes it not met, otherwise any unknown week leaves it unknown.

These are current **API list prices**, not effective bills, subscription spend
or discounted prices, and **status-comment last-change time**, not run execution
time. Edits can move a run between weeks; replacing a rerun's comment can erase
earlier evidence. Copies are deduplicated within each window, at the first
sorted item, not reconciled into a new cross-window ledger. Private repositories,
unmarked runs, missing/deleted comments and other authors are outside coverage;
even a fully read search is not proof of complete spend. Live reads can change
between invocations. Thus the report explicitly leaves the overall criterion
unknown rather than declaring four weeks successful from known shares alone.

The output reserves `Pass-health evidence links` for linked evidence in a
saved report. It is explicitly unknown, with no links supplied and no
operator-agreed health criterion defined; links alone would not define one.
This command publishes nothing, comments nowhere, and changes neither schedules
nor admission. Defining health and supplying its evidence remain separate work.
