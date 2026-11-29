# Reserving the operator

> This text is LLM generated.

The concrete failure `reserveOperator: true` (GitHub only, off by default, needs
`triageFollowUpDays` and `operatorAsk`) stops is routine engineering parked on
the operator by triage verdicts (agent-board#1040). It does three things.

Every triage brief that asks for a verdict carries the caller's
`operatorAsk.text` and domains, not only harness work's, and states the bar:
answer `needs-operator` only for a decision in one of those domains, and
otherwise take the recommended option and post a plan. The domains stay caller
policy, as described for `operatorAsk` below; only harness work also checks the
verdict's `operator` domain.

A `needs-design` verdict no longer asks the operator: the issue is triaged
again at once, its plan starting "The board pass asks a triage run to plan the
design", and a `needs-design` verdict answering that plan waits as `partly`
does, sharing its doubling wait, so the two cannot loop. A design the run cannot
decide reaches the operator only as a `needs-operator` verdict. A `needs-design`
hold from before the option is still released as before, its answer the new
triage's context.

With `assignHolds` and without `operatorQuestionsOnly` (which labels), an
asking verdict assigns the operator once: where the bot's
hold comment for it stands on the issue but the assignment was taken off without
a response of the operator's (the bot's own unassignment, as a controller
release makes), the issue is triaged again rather than assigned again from that
verdict, so a fresh verdict supersedes it. A new verdict from that triage may
still ask. The operator's comment after a `needs-design` verdict, which holds
nothing, triages the issue again at once. On the label path a label removal without a writer's answer still
releases nothing, and harness work keeps its `replanText`. A forged hold comment
can only start that triage. Standing holds are not released by this option, and
starts and writes stay under the existing caps.

Caller: `cgwalters-forge/tracker`, `.github/pass.json`, set `reserveOperator`
to `true`.
