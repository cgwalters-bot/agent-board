# Pass view

> This text is LLM generated.

With `holds.passView` set (off unless set; GitHub only; agent-board#726), the snapshot
also has `pass_view`, what the control app's pass view reads (review
`src/github/passview.ts`), so the operator can see what the poller is doing:

```json
"pass_view":{"schema":"agent-board/pass-view/v1","observed_at":"2026-11-05T12:00:00Z","complete":true,"omitted":0,
"passes":[{"at":"2026-11-05T12:00:00Z","result":"success","sections":[],"started":[{"item":"o/work#11","kind":"implement","pool":"claude","run":{"repository":"o/runner","id":42}}],"reasons":[],"omitted":0}],
"pools":[{"name":"claude","used_percent":45,"allowed_percent":50,"resets_at":"2026-11-05T13:00:00Z","ready":null,"under_pace":true}],
"in_flight":[{"state":"running","item":"o/work#9","kind":"fix","pool":"openai","run":{"repository":"o/runner","id":41},"started_at":"2026-11-05T11:40:00Z"}]}
```

It is built from what the pass already read, with no read of its own.
`passes` has this pass first, then up to four of the published view's.
A pass's `started` lists the runs whose dispatch named its run, at most 8.
Where it started nothing, `reasons` counts the pass's holds by kind, most
first, at most 8: `held` with `N held as KIND`, and `capped` with
`new runs held: wip|pools|budget`, never the hold's reason, so no spend
amount appears. `omitted` counts what was left out. `result` is `partial`
where the pass had a failure; `sections` is empty.
`pools` gives the usage snapshot's percentages, rounded, where the pass read
it, and no address; a pool is under pace where it has used less than it is
allowed, and `ready` is null, as ready work is not known by pool.
`in_flight` lists at most 32 of the caller's active runs that the pass listed
and whose title names an item; `complete` is false where it listed none,
and the view's `omitted` counts the rest. Kinds and pools the reader would
refuse are left out or `unknown`.

A view whose newest pass, pools and runs are as published is no change for
30 minutes, so an idle pass does not write every time; a pass not written
is not in `passes`. Past the snapshot's size the view gives way only after
the item holds that do not wait on the operator, and before any other hold
or needs-you card: first its older passes, then the newest pass's last
starts and reasons, counted in its `omitted`, then the last runs in flight,
counted in the view's. Only where even that leaves no room is it left out
whole. The pass's line says `holds: published URL, with the pass view`.
