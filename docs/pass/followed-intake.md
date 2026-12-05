# Followed issue intake

> This text is LLM generated.

The concrete risks are a busy repository spending the whole pass on enrollment,
and a stranger's new issue being mistaken for implementation authorization.
`issueIntake: true` opts GitHub passes into incremental enrollment; it is off by
default and requires a GitHub board, `state`, `triage` and scheduling. Before
stage 4's WIP/pool gates, intake lists open issues updated since each followed
repository's watermark, one GraphQL call per repository, with issue facts and
project memberships batched. It does not read each issue separately for discovery.
Only the explicit `follow` list is used, not repositories discovered through PRs.

An absent member is added with Status Todo and the highest matching Priority
option from its labels (`P0` or `priority/P0`, case-insensitive), otherwise unset.
Existing members with a Status keep their fields, except that a Done card whose
issue was reopened since the watermark returns to Todo, keeping its Priority.
A member with unset Status is repaired as an interrupted enrollment only when
the bot created it since the watermark, which a failed write retains; a Status
cleared by hand, or on an older or someone else's card, is left alone. Issues
are found by their update time, but only those created or reopened since the
watermark are added: an update to an older issue, or to one whose card someone
removed, does not enroll it.
The summary says `intake: N new issue(s) (repo#n, ...)`.

The listing reads at most 100 issues per repository, oldest update first, and
the listings and enrollments share at most 15% of the pass request limit, inside
its time limit; the board read before them, which later stages reuse, and the
board's field schema are outside that share. Every mutation consumes
`--max-writes`, including failed attempts; admission requires room for the add
and initial fields together. Oldest watermarks go first. First use looks back
two days; after that, saved watermarks do not expire.
Incomplete or refused reads, a listed issue of another repository, closed, or
with a timestamp missing or out of the page's order, exhausted shares/caps and
failed writes retain the repository's watermark. An issue with truncated or
unreadable labels or memberships (more than 50 labels, more than 100 cards) is
skipped with an `intake warning: repo#n: ... skipped` line and the watermark
passes it, so that it does not hold back every later issue; being older than
the watermark then, it is not enrolled later, and needs adding by hand. A full
page advances only to its final timestamp minus one second; a page full at that
boundary reports timestamp overflow for a person instead of silently skipping
issues. Preview writes nothing and advances no
watermarks. Losing state repeats discovery, not recorded triage dispatches.

`intakeLookbackDays: N` (3 to 365, off by default, needs `issueIntake`)
backfills open issues that predate intake. The first listing of a
`workRepositories` member without a saved watermark looks back N days instead
of two, so the issues created since then are enrolled as above; followed-only
repositories keep two days, and a saved watermark is never moved back. The
concrete risks are a backfill taking most of `--max-writes` from the later
stages, and pushing the board past the 2,000 open issues every pass reads.
So a pass adds at most 10 backfilled issues (in a work repository, created
and not reopened in the last two days or since the watermark), up to 30 writes;
the next one stops the repository with an `intake warning: repo: ...;
watermark retained` line, as an exhausted cap does, and its newer issues wait
until the backfill catches up, a few issues per pass, since cards already
added are skipped. Once the board has 1,000 open issues a backfilled issue is
skipped with an `intake warning: repo#n: ...; skipped` line and the watermark
passes it, so that no repository waits for the board to shrink; it needs
adding by hand. While the option is set, these limits also apply to a work
repository whose saved watermark fell more than two days behind. The lookback
only finds missing issues: a card already on the board is judged from the last
two days or the watermark, whichever is later, so that a long lookback cannot
reset a Status set since; an older reopening of a Done card, or an older
interrupted enrollment, is left for the operator. Issues created before the
lookback, and closed ones, are not enrolled. Backfilled issues opened by the
operator or the bot enter scheduling as below.

In work repositories, enrolled issues opened by the operator or the bot enter
normal scheduling, even outside the `triage.scope: epics` scope. Issues opened
by anyone else are enrolled for the operator to see but stay visitors, never
triaged: a triage runs as the bot, whose plans the writer checks accept.
Its brief asks it to name the best-fitting live epic for the operator to attach
the issue to, or to propose one. Epic plans' `attach_sub_issue` stays off: it
would let any plan the bot posts make some other issue, a stranger's included,
a candidate child. Existing dispatch records prevent duplicate initial triage,
and per-item triage stays where repository sessions are configured
([sessions](../sessions.md)). Existing holds, WIP, pool pacing, scan bounds, focus and dispatch
caps still apply; intake cannot promise a start while those gates hold it.
Followed repositories outside `workRepositories` can be enrolled, but this does
not grant permission to start work there.

An issue with no Priority ranks last, and until something triages it nothing
gives it one: behind candidates that take every WIP slot it is never reached,
and only counted in the `wip: no slot left` line ([#1260](https://github.com/cgwalters-forge/agent-board/issues/1260)).
`operatorIntakeFirst: true` (off by default, needs `issueIntake`) orders such
an issue ahead of the ranked candidates when the operator opened it, it is
unparented, Todo with no Priority, and in a followed work repository outside
our own space; a `schedule: operatorIntakeFirst: …` line names each one. If
WIP is already full, that line names qualifying candidates on the board
already read by the pass, without another read. Due
sessions, the focus epic's children and a scan resumed after a budget stop
still come before it. Only the operator's issues qualify, so that no one else,
the bot included, can put work ahead of what the board ranks; until someone
gives the issue a Priority it stays ordered first, its plan included. It only
reorders: holds, dispatch records, runs in flight, WIP, pacing and caps decide
as for any candidate, and its triage runs through the existing checked plan
path.

Caller activation: in `cgwalters-forge/tracker`, `.github/pass.json`, set
`issueIntake` to `true` after updating the agent-board revision, and
`intakeLookbackDays` to backfill on its first pass, and `operatorIntakeFirst`
to `true` for the operator's upstream issues. No deployed configuration
is changed here.
