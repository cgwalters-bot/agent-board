# The next pass

> This text is LLM generated.

GitHub drops most scheduled runs of a frequent cron, so a caller can make each
applying pass start the next: `agent-board pass next`, in a job after the
pass, with the run's own `GITHUB_REPOSITORY` and `GITHUB_RUN_ID` and a
`GH_TOKEN` that has `actions: write` on that repository. Every name and
interval comes from its flags ([CLI](../cli.md#agent-board-pass-next)); none
has a default. Before waiting or dispatching, it checks that the run's own
metadata matches `--branch` and `--workflow`. It resolves a workflow filename
to its numeric ID with a workflow lookup. Then, in order, it:

1. Waits until `--wait-minutes` after this run started, never longer than
   `--wait-minutes` from now.
2. With `--supervisor-workflow`, starts it with its `--supervisor-input`s when
   its newest run on `--branch`, `issue_comment` runs aside (any comment in
   the repository starts one), is at least `--supervisor-stale-minutes` old or
   there is none among its newest 100. An unreadable listing is unknown, not
   absent; a failure here only warns, and the chain goes on.
3. Independently, with `--train-workflow` and `--train-stale-minutes`, wakes a
   release-train workflow with its repeatable `--train-input NAME=VALUE`s by
   the same bounded path. All run events count for the train. The workflow and
   staleness flags require each other, and inputs require the workflow; omitting
   them leaves train waking off and existing supervisor behavior unchanged.
   Both auxiliary workflows can be enabled together, with different thresholds
   and inputs. Either one's unreadable listing or exhausted retries only warns;
   it does not prevent the other wake or the next pass.
4. Dispatches `--workflow` on `--branch` with its `--input`s, unless a newer
   applying run of it on that branch is still queued, waiting, pending,
   requested or in progress: that run continues the chain, so two chains a
   few minutes apart become one. A run applies when it is a `schedule` run, or
   a `workflow_dispatch` run titled `--apply-title`; newer means created later,
   or in the same second with a higher ID. The direct lookup gives this run's
   ID and creation time; this run need not appear in the listing. It lists
    runs created at or after that time, up to two pages of 100. It defers as
    soon as a page shows a newer owner. With no owner found, it only dispatches
    if the listing accounts for a consistent total of distinct runs within
    that bound and `total_count` and the `Link` header agree on pagination.
   A dispatch that failed may still have started a run, so it lists the runs
   again before each of ten tries; that narrows, but cannot rule out, a
   second chain, as can a run arriving between the listing and the dispatch.
   A listing that fails is one failed try, and the tries wait 2, 4, 8 and so
   on seconds apart, at most two minutes, about eight minutes in all: a
   GitHub incident of a few minutes does not end the chain (agent-board#715).
   A longer one is the [supervisor's restart](../supervisor-requests.md#pass-restart)
   to catch.

Each other GitHub call gets four tries, 2, 4 and 8 seconds apart, and each request
at most 30 seconds, so one server error does not end the chain; it waits out
no rate limit beyond those tries, and `--wait-minutes` is at most six hours,
a hosted job's limit, so the caller's job timeout bounds it. It fails when
it cannot read this run's metadata, or cannot start the pass in its ten tries. `--dry-run` reads as above but waits for and starts nothing,
printing what it would wait and start. Only the caller's job conditions
decide that a pass applied and the chain should go on; cancelling the waiting
job ends the chain. Dry-run skips retry waits too, even on failed reads, and
never sends a POST. Each enabled auxiliary workflow adds at most four listing
GETs (one page of 100 runs) and four dispatch POSTs, with no extra pagination or
scheduler. Workflow names retain the API-path-segment validation; all listings
and dispatches target the caller-supplied default `--branch`. There are no
production workflow names, inputs or wake intervals compiled in, and this
capability changes no caller configuration or deployment.
