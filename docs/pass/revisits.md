# Revisits

> This text is LLM generated.

Triage runs once per plan, and `prune` only lists heuristic close
candidates, so an old issue done or overtaken elsewhere, or a held question
that answered itself, is otherwise never looked at again (agent-board#374).
With `revisit` set (off unless set), stage 4 ends by spending the slots its
starts left free on a sample of old candidates:

1. It does nothing with no slot free (`revisit: no slot free`), no room on
   a revisit pool, `revisit.pools` or else `triagePools`, by the rule of
   [scheduling](../pass.md#scheduling) (`revisit: no pool: why`), or past the pass's
   time bound. A pass that held every new run earlier (WIP, pools, budget,
   another pass) never gets here.
2. Of stage 4's candidates, an issue is due once nobody has touched it (its
   `updatedAt`, which the board read asks for only with `revisit`) for
   `revisit.afterDays`, or for `revisit.heldAfterDays` where a person holds
   it (`needs-human`, `needs-design`, board Blocked). A closed issue, one
   whose labels or pull requests could not all be read, one with an open
   pull request of the bot's or the operator's and one with a run in
   flight, this pass's starts included, are not; nor is one stage 4 held
   for the operator this pass (`needs-operator`), such as a plan it never
   starts, which would otherwise win every draw and wait to start
   (agent-board#701). A person's hold and open dependencies do not keep it
   off.
3. Up to three times the most `revisit.perPass` may be (15) of them are drawn in order without
   replacement, each by weight: focus, times its own Priority, times its
   silence. With N Priority options, focus is (N + 2) to the power of its
   live epic's Priority counted down from the board's first option (with
   P0 to P3: 6⁵ for P0 down to 6¹ for unset), so at equal silence one step
   of the epic's Priority outweighs any difference of its own; an issue outside a live
   epic has focus 1, the least, but stays eligible (not under the triage
   scope `epics`, which revisits only the children of live epics). Its own Priority counts
   down likewise (5 to 1 with P0 to P3), and silence is how many of its days
   it has been untouched, 1 to 4. The draw is seeded by the pass's run id
   (the clock outside Actions) with a generator in the code, and logged as
   `revisit: 9 due, seed 4242, drawn: OWNER/REPO#N (weight 38880), …`, so
   the seed and the board the pass read (`--record`) reproduce it.
4. Each drawn issue in turn, until `revisit.perPass` are revisited or no
   slot is left, reads its comments and is left alone, the next draw
   taking its turn,
   (`revisit OWNER/REPO#N: why`) where a writer's revisit plan comment
   changed less than its days ago, where its newest plan has not been
   dispatched (a revisit's plan would replace it) or is invalid, where its
   last revisit gave a verdict less than 90 days ago and its inputs are
   those that revisit's plan carries (`nothing changed since its revisit`,
   see [scheduling](../pass.md#scheduling); the code it is checked against may have
   changed, so not for longer), or where no revisit pool
   has room. Otherwise it gets a triage run as
   [scheduling](../pass.md#scheduling) starts one, `start revisit OWNER/REPO#N
   pool=P`: rechecked just before (with the same holds as step 2), its plan
   posted after `The board pass asks a triage run to revisit this issue`
   and dispatched by the plan protocol, within `--max-dispatch`, WIP and
   pacing. That comment is the record of the revisit; the dispatch record
   keeps it from running twice.

The run's brief asks it to check the issue against today's code and board
and do one of: close it as done or obsolete, citing the evidence; post an
implement plan for what is left; or, for a held issue, restate its question
with today's facts, or say how the evidence answers it. Its outputs go
through agentic-job's check and apply like any triage run's, so a close
happens only where the caller's bounds for its triage runs allow one; the
pass itself closes nothing for it but on a verdict with `triageClose`. With
`triageFollowUpDays` the brief also asks for a verdict, and the revisit's
plan is then followed up as any triage plan is.

## Repairing questionless holds

The concrete failure this addresses is a needs-you card that says only
`labelled needs-human`, or repeats a question superseded by a newer verdict.
On GitHub, `revisit.repairQuestions: true` also admits recently active
person-held candidates to the existing revisit draw (default false). After
reading their complete bounded comment thread, the pass uses the same
authenticated summary parser as needs-you, then the board's `Q:` question.
If that contains a question mark, a recent issue is left alone; otherwise
it can receive repair triage. This is a heuristic, not proof of a real decision.

Repair uses the same maximum 15 draws, `perPass` cap (1–5), spare WIP slots,
pool selection, request/time/write limits, pending-plan check, revisit
cooldown (`heldAfterDays`, else `afterDays`) and unchanged-input deduplication.
Missing update times, future update times and unreadable threads cannot
admit a repair. No hold is cleared by this path. The brief asks for a
`Decision needed:` line with the decision and options, or evidence proposing
release through existing policy, never an invented question. The posted
revisit plan and dispatch record are the pending repair's provenance.

The option does not expand stage 4's candidate or epic scope, inspect held
pull requests outside it, or guarantee every placeholder gets a run in one
pass. Existing needs-you quality diagnostics remain until a question is
recovered or the hold is released. Forgejo rejects this option; its existing
age-based revisits are unchanged. Deployment and a later live health report
are required to prove queue-wide improvement.
