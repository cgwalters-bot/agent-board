# Top-down discovery

> This text is LLM generated.

The concrete failure `topDown: true` prevents is spending scheduling's
requests proving unrelated parents live before reading a ready P0 child's
plan. It is off by default and GitHub-only. It walks epic groups by board
Priority (P0 first), then epic creation time and identity; within each group,
children retain Priority/age order. Unparented work follows epics at the same
Priority. Explicit `epics.focus` still takes precedence.

The board read keeps the fields needed to screen and rank, including batched
closing-PR facts. Omitting those facts added one GraphQL read for every held
candidate reached, exhausting the live pass before ready work. Only overflow
connections need separate closing-PR reads; parent authorization happens only
when the walk reaches a child, after slot and pool admission. The walk starts
ready work immediately and stops at WIP, pool, time or request bounds, rather
than validating all parents before starting anything. Parent authorization
uses revalidatable REST issue events, at most three pages of 100; an unreadable
or longer history holds work, never authorizes it. A present `epic` label
alone still cannot authorize a stranger's children. Existing plan, dependency,
freshness, lease and write/dispatch checks are unchanged.
Closing-PR facts are also available for held-question revisits and Status,
including candidates the normal start walk never visits. Incomplete coverage
still cannot reset an issue to Todo on an assumed absence of activity.

Caller activation in `cgwalters-forge/tracker`: set `.github/pass.json`'s
`topDown` to `true` and `state` to `.state/pass.json`, and pair the state setting
with the trusted previous-run artifact handoff in `.github/workflows/poll.yml`.
No tracker settings or workflow are changed here.

## Scan bounds

Stage 4 walks candidates until the pass's request/time budget or available
starts run out. Held candidates do not consume a separate candidate quota,
and an expensive candidate uses the same request budget as the rest of the
walk. The obsolete `scan` object (`candidates`, `candidateRequests` and
`reserve`) is rejected; remove it from caller configurations.

With `requestShare` enabled, the request budget is derived from rate-limit
headroom as below. Without it the legacy pass request limit remains. Pool
pace, WIP, runner availability and optional `--max-*` overrides still apply.
No new option, read, write permission or dispatch authority is added.

When the request/time budget stops the walk, `state.scan_cursor` keeps the last
candidate whose consideration began. The next pass rotates after it, across
priority tiers if needed, but still considers focus children before other work.
An interrupted candidate waits for the walk to wrap rather than blocking cheaper
ready work. With `shuffleWalk`, `state.scan_seed` keeps the original scheduling
order across the cut; each fresh scan shuffles peers within priority tiers.

A completed walk or capacity stop within the walk clears the continuation. A
pass that does not reach the walk, or runs out of budget before attempting a
candidate, keeps a valid continuation. A stale cursor or a change of shuffle
mode starts a fresh scan. Without `state`, every pass starts fresh. The cursor
affects ordering only, never admission.

With `shuffleWalk: true` (GitHub, off by default), the pass draws one seed and
shuffles scheduling candidates within their existing priority tiers, so the
same early candidates do not always spend the budget before their peers get a
turn. Repository walks (followed and authored repositories) keep their cursor
and clock rotation, which bound how many passes cover every repository; a
fresh shuffle each pass would not. There is no change to admission, request or
action caps.

The `summary:` line includes `seed N` when shuffling. A GitHub `--record`
keeps it; `--replay` uses it only while the config enables `shuffleWalk`, and
`--replay FILE --seed N` explicitly selects a seed even if the config leaves the
shuffle off. A legacy recording without a seed uses seed 0 if the setting is on.
A different seed may ask for reads the recording did not capture. Replay starts
without the live pass's saved cursors; the seed reproduces the shuffle for the
same inputs, not a stateful live walk.

Caller migration: in `cgwalters-forge/tracker`, `.github/pass.json`, delete
the `scan` key, retaining the existing `requestShare` and `state` settings.
No tracker configuration is changed here.
