# Candidate admission

> This text is LLM generated.

There is one candidate set: open board issues in explicitly configured work
repositories, excluding epics and the usage issue. An epic child qualifies
only through a live epic whose latest `epic` label event is the operator's
or the bot's: the operator files epics through the bot.
A live epic is in `epics.repository`, or with `epics.inWorkRepositories` in
any work repository; stage 3 plans only the former. A child of any other
parent does not qualify, and is held as `epic-not-live`, so the operator sees
what waits on the label (see the hold snapshot above).
An unparented issue qualifies only when opened by the operator or bot; public
visitors must not be able to spend runs simply by filing issues. Deduplicate by
repository and number. No separate under-pace candidate source exists.

Order by Priority (P0, P1, and so on; unset/unrecognized last), then oldest
creation time, then repository/number for stable ties. For epic children compare
epic Priority first, then child Priority, then age; an unparented issue uses its
own Priority as the first rank. A child in several live epics uses its highest
ranked parent. Priority is the only readiness ordering; there is no Ready step.

`wip` is the total cap on noncompleted caller-workflow runs, including queued,
waiting, planning, triage, implement, review and fix runs. Include starts earlier
in this pass even if the API has not listed them. With `pr.reviewPools`,
the review job's runs the pass started in the followed repositories count
until they complete, whatever head they review, and stage 2 starts and
re-runs reviews only within `wip` ([reviews](reviews.md#reviews)). A pre-existing excess is not
cancelled; it leaves no new slots. PR repair retains its own existing bounds;
if it consumes/exceeds WIP, later stages start nothing. No planning exemption.
GitHub can leave a run `in_progress` after every job has completed
(agent-board#376). Such a run is not in flight, for the slot count, the
run-in-flight and overlap holds, the Status stage and an epic's planning run
alike, once it is over an hour old and its jobs have all completed, the last
over ten minutes ago (a run's next job is not listed until it is due). Age
alone never ends a run. It is then handled as a finished run with no
conclusion. A younger run costs no extra request, an older one's jobs are read
once a pass, and a jobs read that fails or does not fit one page leaves the
run in flight.

GitHub passes reconcile board Status and publish holds before optional
follow-up: stalled-head diagnoses, pull-link refresh, promotion visibility
and living-status maintenance. A slow request or retry in optional work
cannot crowd out either report. The candidate walk and its blocking pull
request reads keep the ordinary 900-second admission window: cutting the
walk earlier could leave the holds snapshot stale on every slow pass. The
`timing:` lines show elapsed time by stage; they do not imply that either
report is guaranteed to finish.
