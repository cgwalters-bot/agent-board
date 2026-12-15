# Daily sessions

> This text is LLM generated.

With `sessions` set (off unless set), stage 4 starts, before its per-item
starts, [session](../sessions.md#daily-sessions) runs by activity since the last
session, busiest first (agent-board#862). `sessions.activity.threshold` defaults
to 5, `sessions.minHours` floors starts at 12 hours and `sessions.idleDays`
retriages idle repositories after 7 days. Initial idle enrollment is name-hashed
across that interval. `sessions.maxStarts` caps attempts per pass at 1 by default,
under ordinary pool pacing; deferred sessions remain eligible. The first anchor
comment page also reads bounded activity fields, without extra requests; see
[sessions](../sessions.md#daily-sessions) for weights and coverage limits. Every
repository logs its score, last session and start/hold reason, or unread when
the observations are unavailable. A confirmed empty repository waits for a
default-branch commit without using a start slot or daily dispatch claim. The
pass confirms emptiness only when GitHub reports both `isEmpty: true` and an
explicitly null default branch. Missing, inconsistent or failed readiness reads
are reported as unread, not empty. Readiness does not change anchor management
or processing of batches already submitted. `sessions.repositories` names work
repositories (strings or organization entries). The pass finds or creates one
open issue labelled `agent-board-session` in each; duplicate anchors refuse the session and are
logged. For one release `sessions.issues` still names explicit anchors on
the board, with a deprecation warning. The anchor is
left out of the candidates, as the sweep issue is, since its run is the
session's to start. The day's receipt is the dispatch record on the anchor:
a session plan recorded at or after the due time means today's started
(`session OWNER/REPO: today's started at T, URL; the next is due from T2`);
one recorded before it, or no plan, lets today's start as stage 4 starts a
triage run, within WIP, `--max-dispatch`, the weekly budget and pacing
(`start session OWNER/REPO#N pool=P`, its pool drawn from `triagePools`), its
plan posted as the bot's and recorded by the plan protocol. An anchor off
the board (legacy `issues` only) or with a run in flight starts nothing, in one `session
OWNER/REPO: …` line a pass; one whose newest plan is unrecorded, of
another kind or unusable is held for the operator (`hold OWNER/REPO#N: its
session plan ID has no dispatch record; …`), which the hold snapshot lists,
since no pass gets past it by itself. A session run in flight counts for
WIP and holds its anchor by its run name as any dispatch run. The brief names the configured bounds
and the offline check the run must pass before posting its batch.

Once today's session has started, each pass also reads the batch that
answers it: the newest `agent-board-session` comment on the anchor by the
bot or the operator after the day's record. Without `sessions.apply` it
is a person's to read (`session OWNER/REPO: batch ID is a person's to
read; sessions.apply is off`). With it, the batch is checked against the
same bounds the brief named and applied once a day (the day being the
configured `hourUtc`'s, whatever plans and records follow on the anchor),
each issue it names resolved as an issue before the first write, as one
write step for its receipt and one for each writing action, taken whole or held whole by
`--max-writes` (`apply session OWNER/REPO batch=ID: Close …; Set …
receipt=URL`; a preview says what it would do and writes nothing); its
receipt on the anchor is the claim, so later passes say `session
OWNER/REPO: batch ID was applied at T, URL` and write nothing more. A
batch the bounds refuse, an apply cut short, or a receipt that cannot be
read holds the anchor for the operator (`hold OWNER/REPO#N: batch ID is
refused: …; a person reads it`) until the next day's session supersedes
it, as does a writer's comment on the anchor that anyone else edited
since the day's due time; see [applying a batch](../sessions.md#applying-a-batch).
