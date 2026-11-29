# The request budget from the rate limit

> This text is LLM generated.

The pass summary's `stage operations` map keys are `stage/operation`. Each
row contains, in order: requests charged, alias slots sent, aliases returned,
reused read projections, HTTP 304s, GraphQL points, and GraphQL calls with
estimated points. A REST request's operation is its endpoint class; a GraphQL
query's is its projection name, or its class where it has none. Requests are
counted where the pass budget charges them (reads, live reads, writes and
downloads), not HTTP retries, and a refunded 304 is taken off it again, so
each stage's charged counts add up to its `requests` count. A 304 is still
listed as a send; it is not the same as reusing a read without sending it.
The alias columns cover only Holds ancestry reads, not other aliased queries
such as the change sweep's item and timeline reads. Alias return counts are
transport coverage, not proof that each item decoded completely.

The concrete failure `requestShare` stops is a pass starved by a fixed
request count that matches nothing real: the 650 (646 for reads) stopped
stages at their shares with slots free and ready work waiting, while the
token's hourly allowance sat unspent, and each hand-tuning of the count or
the shares moved the bottleneck (agent-board#898). It is off by default and
GitHub-only; Forgejo reports no rate limit.

`requestShare` (1–90) estimates a request budget from a percentage of the
token's remaining primary rate-limit allowance. It is not a guarantee of
retained token headroom. Before any request of
the pass, it reads `GET /rate_limit`, which GitHub does not count, and takes
the smaller of the REST core pool's remaining requests and the GraphQL
pool's remaining points, since the pass counts both as requests in one
budget. That share, rounded down, is the pass's request limit in place of
the fixed 650, and the pass says so first (`budget: requestShare keeps the
pass to 1203 requests, 25% of the 4812 the token has left until
2026-11-11T13:00:00Z (core; core 4812, graphql 4990); GraphQL share is an
estimate, not a retained-headroom guarantee`). With it, stages share the
remaining budget without the default stage shares; `reserveScheduling`'s
shares are of this limit. A start's reserve, the writes'
reserve and 304 refunds remain counts. The 15-minute time bound is unchanged,
and the optional `--max-*` flags remain overrides. A pass may be larger
than 650. The combined request ceiling is strict, including the cost stage's
reads, downloads and writes (which retain their tighter 1,000-request cap).
GraphQL also stops admitting calls once its observed points reach the share
of that pool's remaining points. Query costs are known only after execution:
one multi-point query can overshoot that share. Missing costs use the summary's
estimates (one point per query, five per mutation), which can undercount.
Transport retries and concurrent token users can consume additional allowance.
The 90% maximum therefore targets headroom for other users, not a guaranteed
tenth left for the standalone poll, supervisor or people's `gh`.
A token with nothing left gets a limit of 0. The pass logs a deferral and
returns without discovering repositories or running any stage; it does not
wait for the reset. If the point budget runs out during Status edits, the
remaining edits wait for the next pass, with one line and no failure. Where
the read fails, including a replay that did not record it, the fixed 650
holds and the pass says so (`warning: requestShare: the budget was not sized
from the token's rate limit, so the fixed 650 holds: …`), without a failure.
Each pass reads the headroom again; the poll's own request budget is not changed.

Caller settings in `cgwalters-forge/tracker`: `.github/pass.json` is to set
`requestShare` to `25`, targeting more than a sixth of the initial allowance
after six passes in the ideal one-point-per-call case; the pull request names the
setting, and no tracker settings are changed here.

## Spreading the budget over the window

The concrete failure `requestWindow` stops is a pass that outspends the
token's hourly allowance by itself: a full pass took 1,000 to 2,200 requests
while `pass next` chained one every 10 to 15 minutes, so the first passes
after a reset did the work and the later ones, held to a share of what was
left, stopped epics and stage 4 part way and started nothing, still spending
on Status (agent-board#1042). It is off by default, GitHub-only and requires
`requestShare`.

`requestWindow` (`{"passMinutes": 10, "floor": 1200}`) divides the smaller
pool's remaining by the passes expected before that pool resets, this one
included (the minutes to the reset over `passMinutes`, rounded up, at least
one), raises it to `floor` and caps it at `requestShare`'s percentage. Where
that percentage is under `floor`, the pass is held: its limit is 0, it
spends nothing and says so (`budget: requestWindow holds the pass until
2026-11-16T15:00:00Z: 50% of the 1400 the token has left, 700, is under the
floor of 1200, so it spends nothing (…)`), deferring as with a token that has
nothing left. `pass next` still starts the next pass at its
interval, which reads the headroom again; after the reset it runs. The
window also stops GraphQL at that many points, since the GraphQL pool counts
points, not calls; the summary already reports a pass's points
(`points ~N`). `passMinutes` is 1–60 and `floor` 1–15,000; set
`passMinutes` to the caller's `pass next --wait-minutes` (a smaller value
only holds earlier), and keep `floor` under `requestShare`'s percentage of
the token's full hourly allowance, or every pass is held. Where the rate
limit cannot be read, the fixed 650 holds as without the window. Standalone
promotion is not a pass of the window, so `requestShare` alone sizes it.

Caller settings in `cgwalters-forge/tracker`: `.github/pass.json` is to set
`requestShare` to `50` and `requestWindow` to
`{"passMinutes": 10, "floor": 1200}`, its `pass next --wait-minutes`; with
5,000 an hour that is three passes of 1,200, then holds until the reset.
No tracker settings are changed here.
