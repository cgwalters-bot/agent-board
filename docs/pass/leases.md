# Leases

> This text is LLM generated.

The pass's WIP limit and pacing bound only what the pass starts; a run
dispatched by hand, by a peer agent or by the control app skips them
(agent-board#382). A lease is a slot of the runs' capacity that a run takes
before any inference, whoever started it. `agent-board admit --config FILE
--pool P --item OWNER/REPO#N --run ID` takes one with GH_TOKEN, and exits
non-zero with one line, `admit refused: …`, when it gets none; `agent-board
release --config FILE --pool P --run ID` frees the run's own. The caller's
`dispatch.yml` is not wired to them yet.

A lease is the ref `refs/agent-board/leases/SLOT` in `dispatchRepo`, SLOT
below 100, at a commit on a tree of one fixed `README` (GitHub refuses
to create an empty tree) whose message is
`{"run", "item", "pool", "taken_at", "expires_at"}`, with `"override": true`
where the operator overrode. Every pool shares the slots, so admit refuses
once there are `wip` live leases, whatever their pools and slots; and it
refuses a run on a pool, however much WIP is free, unless the published
usage snapshot gives that pool room as stage 4 reads it, its holds included
(the five-hour window used up among them), and the weekly budget, where
set, is not spent. A run that holds a live lease of the pool already, as
when admit is retried after its answer was lost, gets that lease back and
takes no second. `--override` takes a slot past `wip` and pacing (at most
100 leases in all), only with the operator's token: any other is an error.
It prints `admit: override by LOGIN, past wip and pacing`, and the lease
says so.

The lease destination `dispatchRepo` must be private: lease commit messages name
work items and remain in Git history after release. Every lease write verifies
visibility before creating any Git objects, including with `--override`.

With `usage.probe`, a fresh snapshot also publishes `probes`, the pool-to-provider
map of no-reading pools with zero requests since the broker started. Admission
lets such a pool probe without a reading, but not past the weekly budget. All
probes contend for slot zero and wait while any lease is live: this deliberately
conservative shared bound admits at most one cold probe at a time, even across
providers and passes. Missing eligibility or a stale snapshot never permits one.

A ref is never deleted. Admit tries the lowest slot no live lease holds,
when capacity remains, by creating its ref, which GitHub refuses while it
exists, or by moving it with `force` off to a child of the commit it read,
which GitHub refuses unless the ref is still there. Release and a reap move
the ref likewise, to a commit that is no lease, which frees the slot. So of
two writers that read the same commit exactly one moves it: of two admits
racing for the last slot exactly one wins, and a stale reap cannot free a
lease taken since. Losing a slot race refuses this attempt; retry admission to
read current ownership rather than risk a second lease for the same run.
Retries of one run can still take two different slots, as when a slot frees
between their reads; after taking one, admit reads the leases again and frees
all but the run's lowest, so the later of the two keeps the run to one.

A lease may be reaped once its `expires_at`, 24 hours after it was taken,
has passed, or its run has ended: completed, or `in_progress` with every job
finished as the [scheduler reads it](../pass.md#scheduling) (agent-board#376). A run
that cannot be read or is not found in `dispatchRepo` keeps its lease until
it expires. Admit reaps the one whose slot it takes; stage 3 or 4 of a pass
with `leases` set reaps every one, each one write step (a preview frees none
and prints `lease: reap NAME: why; a preview does not free it`), and counts
the runs holding the rest toward `wip`, once each with the runs it lists. A
commit there that isn't a lease holds nothing, and a ref that isn't a slot is
ignored. More than 100 lease refs, or a lease that cannot be read, is an
error: capacity read without them would be guessed.

With `leases`, the scheduler also merges validated lease item identities into its
busy map and reads leases again at its final item/capacity recheck. Scheduled
implement, triage, epic and digest dispatches claim a shared slot at the actual
send boundary, so a peer admission after that recheck cannot bypass the bound.
The pending lease has `run: 0`; a named dispatch response binds it to that run by
fast forward. The caller retries admission while binding is pending. A
refused reservation sends nothing: the plan's dispatch records are released
and the item held, so a later pass dispatches it once there is room. A failed,
ambiguous or unnamed response leaves the reservation until expiry; it is never
given to an arbitrary caller merely because its item matches. This can hold
capacity for 24 hours on GitHub versions without named dispatch responses.
Reservation and response binding are part of the existing dispatch step, not
additional write steps. Admission subtracts active unleased caller runs from
available capacity (excluding the requesting run itself); incomplete caller
listings refuse admission. Every path must participate before inference for a
shared bound: arbitrary external work started without admission cannot be bounded.
