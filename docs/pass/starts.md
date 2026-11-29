# Starting work

> This text is LLM generated.

A triage run is started by posting the bot's `triage` job plan on the issue and
dispatching it with the job-plan protocol, so the dispatch record is the claim.
A pass interrupted between that post and its dispatch leaves an accepted,
unrecorded triage plan, which a later pass dispatches once as any such plan
(see [scheduling](../pass.md#scheduling)).

With `skipActiveWork: true` (off by default, GitHub only), stage 4 avoids
duplicate planning while the work already lives elsewhere. An open closing PR
by the operator or the bot, draft or not, holds the issue as `pr-open`; a
visitor's does not, so that a visitor cannot keep work off an issue. A cross-reference
also holds it when the PR is open, authored by the bot in the issue's repository,
and its `dispatch/implement/agent-run-ID` branch names a recorded run of an
accepted implement plan on that issue. A mere mention by someone else does not.
Drafts never age out of this check; closing the PR releases the hold. This check
precedes triage verdict effects, so a verdict that found that PR does not add
`needs-human`: the operator acts on the PR instead.

The same setting skips an issue whose last accepted plan is research, or whose
recorded research run is answering it. An active research run holds it until it
ends. Then an issue-body edit, a non-bot comment or edit, or any issue update
after the run makes it eligible for triage again; a later bot comment counts too,
as the issue's latest update time cannot tell it from a label or title change
before it. Without a recorded run, the research plan's time is the baseline. The
research run's own answer does not cause another triage. A newer accepted implement plan supersedes completed
research and is considered normally, rather than waiting for another triage.
Existing human holds still apply. These are scheduling
heuristics, not new mutation authority. Cross-references are read at most three
pages of 100 within the existing pass request/time bounds; unreadable or longer
listings hold rather than dispatch. The summary appends
`triages skipped {"pull-request":N,"research":N}` (including zeroes), counting
the candidates suppressed by each rule, once per consideration. Disabled passes
keep their old summary and reads. No caller configuration is changed here; the
tracker caller must set `skipActiveWork: true` in `.github/pass.json` to enable it.

In a GitHub Actions run, stage 4 of an `--apply` pass starts nothing while
another run of the same workflow is in progress (`hold wip: another pass is in
progress`): two passes that both saw a free slot could otherwise both take it.
Give the caller's workflow a `concurrency` group, so that passes queue rather
than hold each other. Outside Actions, `--apply` is refused unless both
`--max-dispatch` and `--max-writes` are given, and the pass prints a warning
that it is not serialized against the scheduled workflow: a capped local apply
is how a person tries new write behavior on a live board one step at a time,
for example `--max-dispatch 1 --max-writes 3`, and the caps bound what a race
with the scheduled pass can cost (writes to N+1, where a pass that made
progress publishes its hold snapshot one past a full `--max-writes`). Both stages start runs from `dispatchRef`, or the caller's
default branch. Past 15 minutes no new request is sent; writes, and a start that
passed its last check in time, have two minutes more to finish, after which
what was written is observed by the next pass.
