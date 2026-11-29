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
Rows no pass has seen for 90 days are dropped, which keeps the file bounded;
each published hold snapshot replaces the last, as each stage 0 read
replaces the last watermarks.
Each applying pass ends with `store: N dispatch record(s), M triage verdict(s),
P plan(s), H hold(s)` on stderr, and `, W watermark(s)` where stage 0 ran.
