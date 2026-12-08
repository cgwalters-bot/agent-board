# The state store

> This text is LLM generated.

Machine state is moving out of issue comments into a SQLite database
(agent-board#1052): the caller restores it from the Actions cache under a
rolling key, uploads it as an artifact of each applying pass, and restores the
newest such artifact when the cache misses. It records dispatch records (the
pass's own, with their kind, pool and run, and those it reads, with their
plan) and the triage verdicts the pass trusts (the bot's, unedited but by a
writer), each keyed by its comment's URL; the plan stage 4 accepted for each
issue, with its id and kind; and, where `holds` publishes a hold snapshot, its
entries before they are fitted to the comment. Leases follow, as does reading
the store.

Beside the store, in a SQLite database of their own named like it with
`-steps` appended (`.state/pass.db-steps` for `.state/pass.db`), each
applying pass keeps stage 2's last step for each of the bot's open pull
requests. They stay out of the store's schema so that a build from before
them, which replaces a store of a newer schema, keeps the store's records;
the caller carries the steps database as it does the store. Each step is
keyed `OWNER/REPO#N`: its head, action, reason,
whether it ran, who advances its wait (`person`, `unreviewed`, `followed`,
`run` for an observed active run, or `queue`), when followed work began if
known, the kind of its wait on the
operator where it has one, and, for an `open-pr-cap` wait, the older pull
request it waits to land (`blocked_by`). Each applying pass upserts the
steps it decided, so a [narrowed walk](change-walk.md#change-driven-pull-request-walk)
keeps the last step of a pull request it left unvisited; a repository that
stage 2 walked to its end in full loses the rows it did not decide. Confirmed
closures and merges remove their rows, but queue admissions don't. A complete
`authored` search also clears rows for repositories no longer configured or
discovered. `agent-board why --store PATH` reads the steps, read
only and with no forge reads: it follows each `blocked_by` chain to its
root, with cycle detection and a depth bound, and groups the pull requests
by what holds the root (operator review, a failing check, a run in flight,
a midstream draft waiting for promotion, or the root's own step). It is
display only: no pass reads the steps, so a forged row can mislead a reader
of `why`, never a decision. `why` says so, and when a pass last recorded the
steps; every output, `--json` and `--jq` included, drops stored control
and bidirectional formatting characters, as does its diagnostic for an
unusable database. A `--pull` pass updates only its selected pull request's row.
The steps database gets the store's checks below, with a bound
of 4 MiB: a pass's steps that would take it past that are not recorded, and
the pass warns. Its path is derived, not configured, so it is opened or
rebuilt only as a regular file the pass created, marked by its SQLite
`application_id`, and never while a journal is beside it: anything else
there, a link included, is left alone, and the steps are not recorded. A
steps database that cannot be saved only warns. If a pass input or output
uses the same path, the pass keeps that file and skips step recording.
`why` refuses a stored pull request key over 512 bytes.

Until then the comments stay the source of every decision, and the store is
written, never read for one. That is the answer to the concern in
[persisting conditional responses](conditional-responses.md): an
Actions cache that unrelated default-branch jobs can write could otherwise
hand the pass a forged database. Before the store steers anything, a later
slice must check its rows against what they index. For the same reason the
pass's cursors stay in `state`, which the caller must supply as trusted
state ([conditional responses](conditional-responses.md#persisting-conditional-responses)); they can move only once
the store is restored the same way. The plan comments and the hold snapshot comment keep their fenced
JSON: the job's claims name plan comments and the control app's `src/github/holds.ts`
reads the snapshot, so those fences end only with a change on their side.
The one exception is the changes diff's watermarks, which
[`changeSweepHours`](change-walk.md#change-driven-pull-request-walk) reads; why a forged
one does no more than delay a pull request is explained there.

`store` names the file; it is off unless set and GitHub only. Only an applying
pass writes it, after its other writes, and a failed save only warns. A
missing file, a symlink, a database over 64 MiB, one with a journal beside it
that SQLite would play back, one whose header is not a
rollback-journal database of whole pages, one of a newer schema, one whose
tables, indexes or triggers differ from its version's, or one failing SQLite's
quick check is replaced by an empty database, logged as `store: rebuilt PATH
(REASON)`, its directory created where missing; the comments each later pass
reads refill it. The checks run in that order, so a planted schema is refused
before the quick check would evaluate its expressions. A batch's
extra issues are recorded once a pass reads them on their own issue. A file
that is not a SQLite database is never replaced: a mistaken `store` path warns
instead of deleting it. The schema is versioned by SQLite's `user_version` and
migrated forward in place.
Rows no pass has seen for 90 days are dropped, steps among them, which keeps
the file bounded; each published hold snapshot replaces the last, as each
stage 0 read replaces the last watermarks.
Each applying pass ends with `store: N dispatch record(s), M triage verdict(s),
P plan(s), H hold(s)` on stderr, and `, W watermark(s)` where stage 0 ran,
then `store: S step(s)` where stage 2 finished.
