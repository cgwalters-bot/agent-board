# Infrastructure stops

> This text is LLM generated.

The concrete risk is treating a refusal about credentials, security, spending or
target authority as permission for the framework to release an operator hold.
`pr.supervisorHolds: true` opts GitHub PR follow-up into routing recognized
infrastructure stops to `needs-infra-fix` (not the dependency hold's
`needs-supervisor`, which keeps its own meaning); it is off by default. The standalone
poll reads `supervisorHolds` at top level. Existing pass write/request caps apply.
Exhausted conflict-only rebase rounds and completed rounds that leave no new head
go to the supervisor; a fix round with budget left after it is
[counted instead](../poll.md#failed-rounds-count-1294). So does an automated approval invalidated by a dated base
change, if the poll cannot take its normal branch-refresh step. Stale operator
approvals, unreadable base change timestamps and upstream posting stay human.
The hold does not make an old approval valid again, and a fresh approval does
not lift it: with no framework fix to merge, the operator removes the label and
the next poll reads the new approval. An unrecognised removal from the merge
queue, such as a person's, stays a human stop even where the step would
otherwise have been a hold.
Routing uses typed controller outcomes, not infrastructure-looking check names
or checkpoint prose. Other failures stay human; this initial slice does not route
dispatch/setup refusals, pin mismatches or non-PR scheduling stops. It is not
authority to widen bounds, spend more money or change posture. Existing human
holds are not migrated automatically. A `needs-infra-fix` label always blocks follow-up,
including after the setting is disabled, and is excluded from the operator inbox.

The stop comment is short: `Held for the supervisor: [<cause>] <reason>; tracking pending.`
An empty fix can leave a checked `noop` explaining, for example, that the fix
needs protected paths or belongs on the base branch. With supervisor holds on,
the poll posts the stop with that reason as a bounded, unverified excerpt from
the recorded run's checked-output report; it never edits the stop afterwards,
which the supervisor alone does to link its bug. It reads one
artifact of the first attempt, only from a public caller's run on the ref it was
dispatched from; missing, ambiguous or unreadable evidence leaves the plain
hold. Where `agentRecovery` also applies and the pull request has no recovery
reservation, recovery's triage takes the empty fix first, and no stop is posted.
The pass's own output and the supervisor's infrastructure bug keep the
typed reason without it. The excerpt cannot authorize an apply, a new fix dispatch, a bounds change or
release of a human hold. In particular, a diff in a PR body is not a hand-back
the controller can apply. Protected changes still need a separately reviewed,
independently checked write path.

The supervisor's capped `supervisor_hold` action edits that comment with the bug
link and removes only its infrastructure label after verifying a merged fix.
See [supervisor holds](../supervisor-requests.md#infrastructure-holds).
