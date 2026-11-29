# Epic focus

> This text is LLM generated.

With `holds.epicFocus: true` (off by default; needs `epics` and a GitHub
board; agent-board#813), the snapshot also has `epic_focus`, what the control app's
Focus view (review#298) reads: a card for each open epic of
`epics.repository` whose board Priority is `P0`. The
[fixture](../../fixtures/epic-focus.json) is the consumer contract; its test
builds it from mixed blocked, moving and done children, a child shared by
two epics, and an epic the listing could not read.

It is built from what the pass already read and adds no request: stage 3's
listing of the epics and their sub-issues (with each issue's `title` and
`updatedAt`, which the option adds to that listing's queries), the runs in
flight and those the pass started, stage 2's pull request steps, stage 4's
board read and the hold snapshot. It schedules nothing and is no authority
for a write.

A card has the epic's `item`, `url`, `title` and `goal` (the first sentence
of its body's first paragraph), `changed_at` (the latest `updatedAt` of the
epic and its sub-issues), `progress` (`done` of `total` children),
`operator_blocked`, the epic's own `blocker`, its `runs` (the
[pass view](pass-view.md#pass-view)'s run records, on the epic or a child, at most 8,
the rest in `runs_omitted`) and `children`, open first, at most 50, the
rest in `omitted` (progress and `operator_blocked` count them all). A
child is a sub-issue, open or closed, or a task line of the body (`- [ ]`
or `- [x]`, outside code and HTML blocks, at most 100) naming an item
(`#N`, `OWNER/REPO#N` or its GitHub URL) or none. A task naming a
sub-issue is that sub-issue (`source` `both`) and its state counts, not the
box; tasks alike are one. A child is `done` once its sub-issue is closed,
or, as a task alone, once ticked.

An open child with a run is moving: its `blocker` is null. Otherwise its
`blocker` is `{"type", "kind", "reason", "since", "pull"}`, its type the
first that holds:

- `operator`: a hold that waits on the operator; `reason` is its Why's
  question where it has one;
- `ci`: a `pr-open` hold whose pull request (`pull`) stage 2 decided on
  with a failing check;
- `review`: any other `pr-open` hold, a pull request waiting on review or
  merge;
- `hold`: any other hold of the pass, with its `kind` and `reason`;
- `not-started`: stage 4 read it on the board this pass with nothing under
  way (no hold, open dependency or open pull request that closes it) and no
  run was listed on it: nothing is moving it now, not that nothing ever ran;
- `unknown`: the pass has no fact about it, as for a task outside the
  board, or wherever the runs or the board were not read.

`kind`, `reason` (at most 240 characters), and `since` (when the snapshots
first had the hold) come from the hold, null otherwise. Cards are ordered by
`operator_blocked`, most first, then by `changed_at`, oldest first; at
most 10 are listed, the rest counted in `omitted`. `sources` says which
were read: `epics` is `partial` where an epic could not be read whole
(counted in `unread_epics`, as its Priority is unknown) and `unread` where
stage 3 did not list them; `runs` and `board` are `complete` or `unread`.
`complete` is true only where all three are complete. `observed_at` alone is
no change; past the snapshot's size the section goes whole before any
other, and the line says `without the epic focus, over the comments' size`.

The concrete failure bounded here is optional report enrichment spending hundreds
of requests on old holds and dispatch records. GitHub holds publication, including
all its optional sections, gets by default at most 15% of the pass's request
limit (97 of 650 requests), or what remains after work, whichever is smaller. Conditional
reads count even when a 304 refunds the main budget. Its final writes fit inside
that share; no requests are reserved from starts or merges for reporting.
Publication remains off without `holds`. A pass that ends with requests left
can raise the share with `holds.requestShare` (1–50%) so that the needs-you
list is read whole rather than cut short. The cap of half the limit keeps a
typo from handing reporting most of the pass, and the refusal still says
`holds publication's N% request share is spent`.

Publication reuses successful REST and identical GraphQL reads made earlier in
this pass, within a bounded in-memory cache. These observations are for reporting
only; scheduling, merge and start rechecks never use this cache. Optional epic
activity reads one page of recent runs (100) for the configured dispatch workflow,
not one request per dispatch record. A missing run means unknown activity, never
proof of inactivity. Incomplete context remains explicitly incomplete.

When enrichment reaches the share, the snapshot publishes what was read and uses
the existing verified carry rules for unread asks and summaries. With `state`,
`holds_summary_cursor` rotates summary reads and `holds_pending` keeps up to 1,000
unread descendant-context item names, attempted first on the next pass. Neither
is evidence or authority to act; losing the state starts enrichment over. Summary
reads leave half their remaining share for optional context. Private publication,
editor checks, write caps and time bounds are unchanged. No caller setting is
needed for callers already publishing holds.
