# Start failures

> This text is LLM generated.

On 29 October every agent run failed for four and a half hours at the same
step, before the agent session started (agentic-job's `run` said `the run did
not start: …`, its exit state 4). The pass dispatched three runs into it,
recorded each plan as dispatched, held those issues for two days, and told
nobody (agent-board#440). With `starts` set (off unless set; it needs
`epics.repository` to be `dispatchRepo`, as its issues name that
repository's runs), stage 4 does three things.

A run failed before its agent started where, in its latest attempt, the
agent's step (`Run ./.agentic-job-source/run`) failed with an annotation of
agentic-job's that begins `the run did not start` or `agentic-job run ended
with exit state 4`, or where that step did not run and the first failed
job has no failed step (a lost runner), failed at its setup or checkout,
or failed at a step listed before the agent's. An agent's step that ran
otherwise, cancelled at a timeout say, had started, whatever failed after
it. A job of the caller's own that fails at its own steps, such as a
policy refusal, would fail the same way again, so it is not one. Its first
error line is that job's first failure annotation, else the job and step,
and the breaker compares it exactly. Telling costs two reads a run, once a
pass: its jobs and that job's annotations, and for some a third, below.

A run whose agent had started fails on infrastructure too where the
inference proxy lost its token mid-run, as when its broker is redeployed:
the agent's requests are refused from then on, and its plan was not tried
(agent-board#449). agentic-job has no exit state of its own for that, so
where the agent's step failed with exit state 1 or 3 (`agentic-job run
ended with exit state 1` or `3`), the pass reads that job's log, a third
read of at most 4 MiB, for agentic-job's own line `warning: the inference
proxy at URL no longer knows this run's token (HTTP 401; did it
restart?)` at the start of a log line, after the runner's timestamp. A log
that cannot be read, gone or longer, does not say so, and a later pass
reads it again. Its first error line is then always the same, `the
inference proxy no longer knew the run's token (HTTP 401; did it
restart?)`, and lines below say the run `lost its inference token
mid-run` where others say it `failed before the agent started`. The
agent's condensed output in that log has lines of its own, so an agent
that printed that line and failed could earn its run the same one rerun
and its plan a release, each time two runs within WIP and the pass's
caps, as a broker restart would; an annotation of agentic-job's, which
the agent cannot write, would close that. Either is a run that failed on
infrastructure below.

1. **The run is re-run, and its plan not spent.** Stage 4 reads the failed
   runs of the last day as [reruns](reruns.md#reruns) does. A candidate's run that
   failed on infrastructure gets the one rerun of
   [reruns](reruns.md#reruns), checked as it is there, with or without `reruns`:
   `run rerun OWNER/REPO#N: its implement run URL failed before the agent
   started (LINE), so its failed jobs run once more …`. Where the rerun
   failed on infrastructure too, an implement plan's dispatch record is
   released as a refused dispatch's is: the bot edits it to say how the run
   failed, without its marker or the error, which
   readers of the issue's repository may not see. The plan then starts
   again on a later pass as any undispatched plan does (`hold OWNER/REPO#N:
   its implement run URL failed before the agent started again after a
   rerun (LINE), so its record is released and its plan starts again`), one
   write within `--max-writes`; a preview releases nothing. A triage plan's
   run is re-run but not released. A run that
   failed later is left to `reruns` as before. Only the day's failed runs
   are read, so a run that failed earlier stays spent.
2. **A breaker.** Before it starts anything, stage 4 reads the caller
   workflow's newest 20 runs, one request. Where the newest
   `starts.breakerRuns` (default 3) that ended, across issues and kinds,
   all failed on infrastructure with the same first error line, it
   starts nothing (`breaker: the newest 3 runs failed before the agent
   started: LINE (URL, …); stage 4 starts nothing until a run starts
   cleanly, and probes it from T`). A run in flight neither trips nor
   clears it. An hour after the newest run read was created or last
   started (a rerun keeps its creation time), it lets one run start to
   find out whether the cause is gone (`…; one run starts to probe it`);
   one that fails the same way keeps it tripped, and the next probe waits
   another hour. Any run that ends otherwise among those newest,
   succeeded or failed otherwise once its agent started, clears it. Stage 2's fix
   rounds are not stopped. A breaker that cannot be read holds every start,
   as an unreadable hold does.
3. **A stall alarm.** Where stage 4 starts nothing with slots free, stage 2
   and 3 started nothing either, the newest run was created or started at least
   `starts.stallAfterMinutes` (default 60) ago, and a candidate was held as
   `other` or `unreadable` (not a person's hold, nor a wait on a pull request,
   run, date, overlap or pacing, which end by themselves), it says so
   (`stall: nothing started since T, with N slot(s) free and M candidate(s)
   held as unreadable`). A quiet board then does not look like a healthy
   one.

Each alarm is one issue of the bot's in `epics.repository`, labelled
`needs-human`, whose body starts with `<!-- agent-board-alarm: breaker -->`
or `<!-- agent-board-alarm: stall -->`: the breaker's names the error line
and the runs, the stall's the time and the hold kinds but not the
candidates, whose repositories may be private. The pass finds them among
the bot's open issues there, up to three pages of 100 (more is an error,
`alarm KIND error: …`), files one where it is raised and none is open
(`alarm breaker: file "…" in OWNER/REPO`), edits its body where the text
changed (`alarm breaker: update URL`), and closes it as completed once the
breaker clears or nothing stalls (`alarm stall: close URL, cleared`): each
one write within `--max-writes`, only with the bot's token, and none in a
preview. A pass that stops before its candidates (WIP full, no pool, the
budget, another pass) leaves the stall's issue as it is.
