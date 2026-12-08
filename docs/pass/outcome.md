# Pass outcome

> This text is LLM generated.

With `--passes-out FILE` (off unless given; GitHub live passes only;
agent-board#1015), a pass that fails writes its outcome to FILE as an
`agent-board/passes/v1` document of one record, the shape the control app's
pass history reads (review `src/github/passes.ts`, `docs/passes.md`):

```sh
agent-board pass --config pass.json --apply --passes-out "$RUNNER_TEMP/passes.json"
```

```json
{"schema":"agent-board/passes/v1","published_at":"2026-11-05T12:03:00Z","retention":1,"omitted":0,
"passes":[{"run":{"repository":"o/runner","id":42,"attempt":1},"started_at":"2026-11-05T12:00:00Z",
"finished_at":"2026-11-05T12:03:00Z","mode":"actions","result":"partial","sections":[],
"starts":[{"item":"o/work#11","kind":"implement","pool":"claude","run":{"repository":"o/runner","id":7},"state":"confirmed"}],
"no_start":[],"candidates":null,"omitted":{"sections":0,"starts":0,"no_start":3}}],
"pools":null,"in_flight":null}
```

Only a failed pass writes one: `result` is `failure` where the pass returned
an error after it began, and `partial` where an operation of it failed; the
command exits non-zero either way, except that with
[`operationFailures: "warn"`](../pass.md#operation-failures) a `partial` pass
exits 0, so upload the file whatever the step's outcome. A pass with no failed operation writes
nothing, as its request and time bounds can cut it short at many points
without failing it, so `success` is not yet something the pass can claim.

With [`stopOnAuthenticationLoss`](credentials.md#stop-after-authentication-loss),
a record gains `"degraded": "credential-authentication-lost"` when GitHub
rejects a credential. This is a single reason for the pass, not one per
request or client. The field is otherwise absent. `result` and `starts`
keep their meanings: a pass with a report is `partial` and includes its
confirmed starts; a pass that failed during setup is `failure`.

It writes nothing to the forge, so it takes no request, write or dispatch
budget. Publishing the file is for the caller. FILE must not exist when the
pass starts, or the pass refuses to run, so a file left by an earlier pass is
never taken for this one's; the file is created new and owner-only (it can
name private repositories' issues), never replacing a file or written
through a link. As with `--cache`, FILE must differ from the
configuration, state, store, living status, fix bounds and `--cache`, and
must not be named like a SQLite companion of the store (`-wal`, `-shm`,
`-journal`), which would make the store look damaged and be rebuilt. Paths
that differ only in ASCII case are refused too, as case-folding storage
makes them one file before either exists. The pass writes FILE last, after
any state, store and cache it saves, so another alias of a file it saved is
already there and the new file is refused. Where it cannot be written, the
pass warns on stderr.

`run` is the Actions run with `GITHUB_RUN_ATTEMPT`, null for a preview, a
local pass or where the attempt is not known. `mode` is `actions`, `local` or
`preview`. Starts are those the dispatch answer confirmed whose dispatch named
its run, at most 20. The other confirmed starts, such as a dedicated review
workflow's or a rerun of failed jobs, are counted in `omitted.starts`, so the
list is a lower bound. `omitted.no_start` counts the candidates stage 4 did
not start, whose reasons are not listed. A preview started nothing, so it
lists and counts no starts. A `failure` lists and counts nothing, as the pass
left no report.

There is no error text, so no address or upstream message can appear.
`sections` and `no_start` are empty and `candidates`, `pools` and `in_flight`
are null, as these are not yet recorded at their decision sites; sections are
not counted in `omitted`. Starts sent with no answer are not listed. A pass
refused before it begins, such as one without credentials or with a
configuration it cannot parse, writes nothing; so do a replay, a recording
and `--check-config`, which refuse the option.

The `pass_outcome_writes_live_failure` CLI test runs the live apply path
without contacting GitHub. It checks that a failed pass writes nothing by
default and that `--passes-out` writes one record with the Actions run and
attempt. A compatibility check wrapped the CLI's file in the
`<!-- agent-board-passes v1 -->` marker and a `json` fence, then passed it to
[`parsePasses` at review revision `9b24c37`](https://github.com/cgwalters-forge/review/blob/9b24c37e28095fb723d88c5c243f08ff9643ed7e/src/github/passes.ts).
It returned one `failure`, zero unreadable records, and no `nothingReady`
signal.
