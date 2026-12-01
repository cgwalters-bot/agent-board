# Usage pacing

> This text is LLM generated.

Stage 1 reads `usage.url`, the broker's `/usage`, without the forge token or
an environment proxy (plain HTTP is allowed for a broker on a private network
that encrypts it, such as a tailnet), and paces each configured pool it reads
(claude from Anthropic's windows, openai from Codex's) as tracker's
[`usage.cjs`][meters] does. Its line is
`usage: claude: 18% used, pace allows 50%, resets T, read T; openai: …`, and
stages 2 to 4 pace by it, pull requests' fix and continuation runs included.
A preview then prints
`usage: publish to OWNER/REPO#N; a preview paces by it unpublished`; an
applying pass edits the bot's comment
there (or adds one, as the bot), only in a private repository, and prints
`usage: published URL`. That is one write step, and the pass's first,
so `--max-writes 1` spends it there. A failed read is one line, and pacing
falls back to the published snapshot under the staleness rules below: with a
fresh one, the line is `usage warning: reading the broker: …` and no failure;
with none, or one that is not fresh, `usage error: reading the broker: …, but` why,
counted as one failure (an unreadable snapshot is counted once, by its own
`usage error` line). Without
`usage.url` the line says pacing reads the published snapshot. Unlike
`usage.cjs`, a pool the broker has no current week for (after a broker
restart) is held (`no-reading`), not carried from the previous snapshot; and
the snapshot has no `windows`, `workers` or Mistral allowance (the control app
reads that from the pools file). Every pool's entry carries the pass's
decision, `hold` and a `reason` (null unless held), and a paced one its
`limit_percent`, `min(allowed_percent + burst, target_percent)`, past which it
holds, so the control app shows that rather than its own. A recording keeps the
broker's answer under no address.

## Banked reset pacing (draft)

`pools.<pool>.resets` is absent by default. Each entry names an RFC 3339
`expires`; optional `useAt` names when the operator plans to press it, before
expiry. For example, to spend the current week before Sunday starts in UTC:

```json
{"pools":{"openai":{"target":0.95,"burst":50,"resets":[
  {"expires":"2026-11-30T20:15:00Z","useAt":"2026-11-15T00:00:00Z"},
  {"expires":"2026-12-01T22:45:00Z"},
  {"expires":"2026-12-12T22:41:00Z"}
]}}}
```

For each future expiry, in order, pacing divides the current window's remaining
capacity, plus one full window per natural reset strictly before that expiry,
plus the banked resets through that entry, by the time remaining. The largest
rate relative to one window per window length wins, never below 1. A future
`useAt` adds a deadline for the capacity *preceding* that reset; it does not
count the reset's own capacity before the operator presses it. Expired entries
and past planned-use deadlines do not contribute a rate. There are at most 32
entries per pool; duplicate expiry instants and invalid dates are refused.

This uses the same multiplied allowance as `pace.speed`, for the pass and its
pull request follow-up alike, but never holds a pool the configured pace leaves
open, by burst say. A live explicit override still wins. Provider exhaustion (including a short window), unknown
holds, missing usage and broker grants remain binding. The `pools:` line prints
the factor, count and earliest expiry, or says the speed is unavailable. A dollar
budget currently holding work is reported without publishing its amount. No
configured WIP, dispatch or request cap is raised.

With private `state`, a GitHub pass that reaches inventory processing reports
configured expiries even without a usage reading. It does not repeat a notice
while the entry and its state are retained. The report says use is unconfirmed:
neither the clock nor a change in usage proves whether the operator pressed a
reset. A preview shows new expiries without recording them. Stateless and
`publicState` passes do not track expiries. Before activation, retain a copy of
the state: older binaries cannot read state containing expiry records. For a
rollback, restore the compatible state before running the older binary.

This is an incomplete slice of #940, not ready for caller activation. Reset asks
and used-reset accounting await #781's trusted resolution. Until then, a spent
reset left in config still counts as capacity until expiry. The pass never
presses a provider reset automatically.

The broker learns a pool's windows only from the responses to requests made
through it, so after a restart a held pool would never get a reading. With
`usage.probe`, a pool with no reading whose count of requests in the broker's
answer (`anthropic.counts`, `codex.counts`, as `mistral.counts`) is zero, and
with no run in flight named for it, takes one run in stage 4, within
`--max-dispatch`: `probe: claude has no reading; one run to take one` before
its start. Its requests give the next pass a reading. A pool with requests and
still no reading, or without a count, stays held, and the published snapshot
holds it either way (`no-reading`).
