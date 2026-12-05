# Persisting conditional responses

> This text is LLM generated.

The concrete trust threat is a forged cached body steering scheduling after
GitHub validates only its ETag, not the body in the local file. The existing
`state` path opts into persistence; absent it, nothing is kept across passes.
Only an applying, non-recording pass writes that file. Preview can read it;
replay remains entirely offline. Missing, unreadable, oversized or malformed
state starts cold with a warning. The CLI reads at most 32 MiB.

The file now keeps raw REST validators, pagination headers and bodies for all
budgeted stages, separately from the PR poll's slimmed responses and cursors.
Each read still reaches GitHub. A 304 restores the matching body and missing
pagination headers and refunds the request within the existing 650-refund cap;
changed responses replace it. Only this pass's successful reads are carried,
at most 1 MiB per response and 16 MiB of raw responses. The summary retains
charged requests by phase and its 304 count. Projects v2 and closing-PR
relationships still need GraphQL and cannot be conditionally cached.
Claim reads and reads inside a start bypass conditional caching. A full final
array page is also read unconditionally: its body can remain unchanged while
new comments add a successor page.

On GitHub, `scheduleRestReads: true` lets schedule look-ahead use conditional
issue GETs for the issue-versus-PR fallback, and conditional timeline GETs for
assignment and verdict label-removal evidence. It uses the existing response
cache; cross-pass revalidation needs persisted `state` and a matching
credential context. The REST reads are charged to an allowance of 20
requests per pass apart from the pass's request budget: what they spend is
given back to it, so a fallback or a two-GET assignment lookup leaves later
reads and starts the request budget they would have without the option, and
the pass may be charged up to 20 requests more than its budget. The REST
reads still take time and the token's hourly REST requests. A timeline must fit on one short page: treating a
first page as complete could miss a later reassignment or label removal.
Incomplete or ambiguous REST evidence falls back to GraphQL. Joined issue
facts, editor provenance, close checks, start rechecks and a batch primary's
state keep their existing reads: a lagging REST `open` on a closed primary
would keep a stale batch record and send its extra to triage instead of its
own plan. An applying pass reads assignment waits with GraphQL only, since
any answer can release, unassign or hold, and reads a verdict's answers (its
label removal, and with `assignHolds` its assignment) with GraphQL while it
can still write or dispatch. Since the CLI persists only an applying pass's
state, the timeline reads that can warm across passes are those verdict
answers in a pass whose write and dispatch caps are both full; issue-kind
GETs warm in any applying pass.
A REST refusal under the primary hourly limit, one whose message names a
rate limit that is not a secondary one, falls back to GraphQL's separate pool
and ends REST look-ahead for the pass; any other rate limit still stops the
pass. The schedule log counts REST resolutions, charged
REST requests, 304s and fallbacks needed by operation; a cold assignment lookup
costs two GETs, and three requests where it falls back.

Tracker's public-only export keeps no timelines, so with it assignment and
verdict timeline reads start cold every pass and only issue GETs can
revalidate. Warming timelines needs a reviewed private state store, which
does not exist yet; raw timelines must not enter the public export.

Issue plan comments use REST to revalidate a complete history shorter than
100 comments. The cold read also reads GraphQL: REST does not identify the
last editor, and treating an edited plan as its author's word would let an
untrusted editor authorize work. Only matching URL, body, author, creation
and edit times bind that GraphQL evidence to the REST page. A later 304 can
reuse the evidence; a 200 reads GraphQL again, even if its body looks equal.
Longer histories still use bounded GraphQL pagination. The evidence travels
inside the corresponding REST cache entry, so tracker's public-only export
can retain public issue comments without allowing private usage, timelines
or unpublished reviews. This is not general GraphQL caching or incremental
Projects discovery; large boards still require a full project scan.

**The caller must supply trusted state.** Do not restore it from an Actions
cache writable by unrelated default-branch jobs. Tracker should upload the
state as a short-lived artifact of the applying `poll.yml` pass and pass its
run ID through `next` to the next invocation. Download only that exact run's
artifact after verifying it belongs to this repository's `poll.yml` workflow
on the default branch; missing or unreadable artifacts mean cold state. Do
not search for the newest artifact by name across workflows. Keep this
potentially private response data out of public logs and artifacts.

To keep response bodies out of that handoff, opt in on the GitHub pass with
`--cache pass-responses.json`. The configuration must still name `state`:
cursors, scope and other pass state stay there. A live preview reads the
response file; only `--apply` replaces it. A missing, corrupt, oversized or
out-of-scope response file means cold reads without losing the cursors. The
first pass after switching ignores any embedded responses and starts cold.
Without `--cache` the embedded format and its limits are unchanged.
Use a distinct path. When a SQLite `store` is configured, avoid the reserved
`-journal`, `-wal` and `-shm` suffixes, including case variants. With
`--cache`, the pass refuses to start if the response file or any other pass
file path it compares by name (`state`, `store`, `living_status`,
`--fix-bounds`) is a symlink, even a dangling one, since a link can hide an
alias; the configuration may be a link and is compared by its target. The
response cache is written only after the state file and store are saved. The
pass runs on Linux runners: aliases through a case-insensitive filesystem are
out of scope.

`--cache-bytes` sets the separate file's response byte budget (24 MiB by
default, excluding small JSON framing). For example, use
`--cache pass-responses.json --cache-bytes 536870912` for 512 MiB. Each
entry, including its key, counts against that budget; there is no separate
entry-count limit. Least-recently-used responses are evicted to fit the
budget, and the 256 KiB per-entry cap still applies. Files larger than the
budget plus framing are refused before parsing. Choose a budget that fits
the runner's memory and storage: decoded responses can take more memory
than the file. The cache budget is independent of the 32 MiB pass state limit.

The same trust requirement applies to the separate file: a GitHub 304 does
not authenticate cached content, and local checksums only detect corruption.
Restore only a file written by the trusted preceding applying pass. For an
Actions cache that unrelated jobs can populate, verify the restored file
against a digest recorded in the trusted handoff before passing it to the
CLI. An exact key alone is not proof of provenance: another job could fill
that key after eviction. Save only the response file in that cache and keep
`state` in the trusted artifact. Do not put private responses in a cache
readable by untrusted jobs.
