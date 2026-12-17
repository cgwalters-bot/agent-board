# One pull request or thread on demand (GitHub)

> This text is LLM generated.

The concrete risk is an on-demand fix started by raw workflow dispatch bypassing
the pass's policy. The optional `--pull OWNER/REPO#N` selects one open PR through
the existing stage-2 decision and start path; without the flag nothing changes.
It previews by default, and may propose a wait, merge, review or bounded round,
not necessarily a fix:

```sh
agent-board pass --config .github/pass.json --pull 'OWNER/REPO#123'
agent-board pass --config .github/pass.json --pull 'OWNER/REPO#123' --apply --max-dispatch 1 --max-writes 3
```

The repository must be in the trusted followed set (explicit `follow` or resolved
midstream topic membership); selection does not enroll authored repositories.
Unknown or closed targets and issue numbers are refused, as are unsupported
forges. Selection skips rotation, activity, intake, maintenance, epic planning,
scheduling, Status and publication, including a promoted fork PR's hand-over
(`promote.followUpstream`): until a scheduled pass hands it over, neither that
fork PR nor its upstream PR moves under selection. It still reads other PRs'
paths and runs when needed for overlap and the full review-run census. Those reads authorize no steps
on other PRs. Existing pacing (from the published usage snapshot), budget, WIP,
leases, current-head reviews, fix bounds and request/time/dispatch/write caps
remain in force. It never releases a human hold or resets round budgets. Local
apply still needs explicit dispatch and write caps and is not serialized against
the scheduled pass: use a trusted checkout and avoid concurrent appliers.

This is a CLI invocation, not a persistent pass configuration key. A controller
must replace raw dispatch with this command; no workflow or credentials change.

## One thread's operator intake

`--thread OWNER/REPO#N` runs the [operator-direction intake](operator-direction.md)
for one issue or pull request and nothing else, so a controller can answer an
operator comment without waiting for the scheduled pass. It uses the intake's
claims on that thread. With `--apply` it is refused unless
[`controllerLease`](configuration.md) is set, as a `--thread` run without the
setting is not protected from another controller, and it holds that lease like
any applying pass. That keeps it from writing beside another controller only
where every applying pass, scheduled or `--thread`, names the same
`controllerLease`. Where it does not take the lease, because another controller
holds it or no budget is left for it, it writes nothing and fails saying why:
unlike a skipped scheduled pass, nothing runs it again. A preview needs no lease.

```sh
agent-board pass --config .github/pass.json --thread 'OWNER/REPO#123'
agent-board pass --config .github/pass.json --thread 'OWNER/REPO#123' --apply --max-dispatch 1 --max-writes 8
```

It is refused, naming why and exiting nonzero, unless `notifications` is on and
the repository is followed (as for `--pull`). What the intake itself leaves to
a person (a private upstream, a handed-over pull request, a moved thread) is a
`left` line, exit 0, as in a scheduled pass. Only the operator's comments are
direction, with the intake's lookback, privacy, hand-reply and refusal rules;
WIP, pacing, budget, `stopOnAuthenticationLoss` and request, dispatch
and write caps apply as in a scheduled pass. The WIP census counts live leases
without releasing any. It reads the same broker usage and grants as the
scheduled pass without publishing a usage snapshot. A failed setup or retryable
intake error exits nonzero so the caller can retry. It previews by default and writes
only with `--apply`; a preview of a triage or research start shows the pool an
apply would use, or why it would not start (WIP, a held pool). Like every pass it prints text lines only, a started run's
URL among them; `--json` is refused. It saves no pass state, store or cache and skips every
other stage: cursors, waiting threads, epics, scheduling and merges stay the
scheduled pass's, and a refusal it records is not kept. Its intake turn is
capped at 100 requests: a directly handled thread takes three or four with
nothing to do and eight to start a run; a separately tracked reply can cost
more. The shared setup reads (dispatch ref, midstream routes, usage, and the
WIP census) count against the pass's overall request bound, not the intake's
100 requests. The review census reads runs, and reservations when enabled, for
each repository with a review workflow.
