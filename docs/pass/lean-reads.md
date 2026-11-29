# Lean reads (GitHub)

> This text is LLM generated.

The concrete failure `leanReads` stops is scheduling spending the pass on
candidates it then holds. tracker's pass of 2026-11-19 (agent-board#1110) spent
1098 of its 2019 requests in stage 4 and admitted nothing: 72 candidates were
on a triage cooldown and 50 at `openPrCap`, each read whole (comments, plan,
body) to find that out again. The option is GitHub-only and off unless set to
`true`. With it:

- A candidate stage 4 held on a triage cooldown (a follow-up, an earlier
  verdict or a replan waiting for its days, or nothing changed since its
  triage), or on its own implement plan's repository at `openPrCap`, is kept
  in the poll state under `carried_holds` with a digest of the board's facts
  of it: `updatedAt`, labels, assignees, Status, Priority, Why, parent and
  closing pull requests. While the next passes read the same facts, they hold
  it again without reading its comments, plan or body: the cooldown with its
  reason as read, the cap only where its repository is still in `work` and
  writable and its count, read once a pass, still holds it. The candidate's
  own hold checks (closed, labels, Blocked,
  dependencies, open pull requests, runs in flight) and its epic's still come
  first. A comment, edit, label or assignment moves `updatedAt` and reads it
  whole. What the board does not show waits at most four hours, or until the
  cooldown ends if sooner: a pull request merging without closing the issue,
  or an edit of its epic's text. Holds read from a plan on another issue,
  issues in a promotion fork or midstream (whose upstream's completion
  replans them), and passes with `reruns`, `starts` or `skipActiveWork`,
  carry nothing. Stage 4
  says how many it carried (`schedule: N hold(s) carried from an earlier
  read, their board facts unchanged since`), and the structured preview and
  the [per-repository work](holds.md#per-repository-work) mark each such hold
  `"carried": true` with `"reused": "hold"` (the
  cooldown as read) or `"reused": "plan"` (the accepted plan as read, the
  open pull request count this pass's).
- Stage 4 names the repositories at the cap (`open-pr-cap: at the cap:
  OWNER/REPO 7/6, ...`).

The state keeps at most 2,000 entries, validated on load. A cooldown's entry
keeps its reason, at most 1,000 bytes; an open-pr-cap entry keeps the
repository whose count is asked again. The state file is already trusted (see
[persisting conditional responses](conditional-responses.md#persisting-conditional-responses)); a
forged entry can only hold a candidate, for at most four hours and only while
the board shows the facts it names, never start one. A pass without the option,
or with another configuration or token, drops them. A binary older than this
one refuses a state file with `carried_holds`; set `leanReads: false` or
delete the file to roll back. Without `state` nothing is carried. The pass
keeps a separate configuration digest for `carried_holds` and `quiet_waits`:
a policy change drops those decisions without invalidating fetched responses.
Both digests travel in the opaque `response_scope` field, so an older binary
can still read the state and starts with cold reads.
