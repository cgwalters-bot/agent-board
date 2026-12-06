# GitHub operator-direction intake

> This text is LLM generated.

The concrete threat is a stranger mentioning the bot to turn unrelated operator
conversation into work, or thread text choosing a repository the bot may write.
`notifications: true` opts the GitHub pass into bounded search-backed intake
in stage 2, even with no `follow` entries. The historical setting name is retained.
It is off by default, needs `triagePools` or `planPools`, and uses the pass token;
it needs no new credential or notifications scope. It makes three queries, each
sorted by update oldest first: `commenter:OPERATOR updated:>=LAST mentions:BOT`
finds the threads where the operator addressed the bot in a body or issue
comment, and `commenter:OPERATOR updated:>=LAST author:BOT` the bot's own issues and pull
requests the operator commented on, a draft the poll stopped following
included (agent-board#840). The second is its own search so that the
operator's unrelated conversation, which a query without the `author:`
qualifier would list, cannot take the mention search's pages.
GitHub's `mentions:` does not index inline review comments, so
`reviewed-by:OPERATOR updated:>=LAST "BOT"` lists the pull requests the
operator reviewed whose text names the bot (agent-board#1093). Text search
alone is not enough: it misses some issue-comment mentions that `mentions:`
finds. Its hits get the same history read and admission as the others.
Search is discovery, not authority: the pass loads each thread and reads its
complete comment history before routing it; one GitHub answers for another
(its repository or number differ from the hit's, as after a transfer) is left
to a person with a line, as often as the search finds it, not retried as an
error. Search/API denial is a pass failure, not an empty inbox. The standalone poll's optional [`notifications` source](../poll.md)
still uses `/notifications` for callers with a classic token; the pass never
calls that endpoint or marks threads read.

Only comments, reviews and inline review comments authored by the configured
operator supply direction, and only those **mentioning the bot** unless the
loaded item's author is the bot: on its own issue or pull request, what the
operator says within the last two days is to it. Once a thread is retained for
retry, its saved update time anchors that admission window, so a question does
not expire while waiting for a fork, a complete read or dispatch capacity.
A pull request of the bot's in a followed repository leaves reviews to the
walk until the poll stops at it. Ordinary issue comments go through intake
even without a stop marker: waiting for review approval does not answer an
operator's question. The separate `operatorAnswers` setting still
authorizes the walk to treat comments on a stop as permission to restart;
this intake does not grant that permission.

In [#970](https://github.com/cgwalters-forge/agent-board/issues/970), the
operator's unmentioned question on tracker#1619 met the bot-author search but
the admission predicate excluded followed PRs without a stop marker. The
[first pass after the comment](https://github.com/cgwalters-forge/tracker/actions/runs/43537485047)
and [later pass](https://github.com/cgwalters-forge/tracker/actions/runs/43545101905)
listed the PR waiting for review approval. That exclusion treated ordinary
questions as though the review walk handled them. The pass does not consume
notifications, so their later absence does not establish a mark-read bug.
The regression covers both search and the standalone notification source:
an exhausted history read leaves direction pending, and the next turn records
and dispatches it once. This changes admission under the existing off-by-default
`notifications` option, not search/request bounds or review/fix permissions.

A thread-level search hit
is insufficient: another author's mention cannot activate an unrelated operator
comment, including a natural-language ask or a bare `/bot` command, and a
mention by anyone but the operator starts nothing. Mentions are
case-insensitive whole logins, not email addresses or longer login prefixes.
These asks start a **triage planner**, not
an implement run; its brief quotes the comment as data and asks it to plan or
answer. Other search hits, including review requests and replies without an
operator ask, produce a decision line without authorizing work. The standalone
poll's optional peer-research behavior is not enabled by this pass setting.

Our issues are planned directly; questions on the bot's own PRs go to
read-only triage on a verified tracking issue, including stopped drafts with
or without `needs-human`. Claims and dispatch records stay on the tracking
issue; the intake neither resets fix rounds nor removes holds. Its brief
permits an answer or plan on the tracking issue, not source-PR writes or code
changes. The existing acknowledgement is allowed only in repositories the
pass may write. Operator direction runs before the followed repositories'
activity and pull request reads (below).
Other public upstream threads are staged as issues in the matching
`midstream` topic-selected fork. Matching uses GitHub's verified fork `parent`,
not the thread body, title or a guessed repository name. One metadata read per
selected repository (at most 50) resolves those routes; ambiguity or unreadable
metadata fails stage 2. A matching fork with issues disabled cannot hold the
staging issue, so its upstream's direction is staged in the tracker instead,
with a `notifications:` line saying so. The tracker is `trackingRepo`, and
`dispatchRepo` unless it is set. It hosts tracking issues for operator comments
on someone else's pull request or outside our own space, including claims on
outside-space requests. It is also the tracker named in cross-project triage
filing advice (agent-board#1157). It must be in our own space, `dispatchRepo`'s
owner or the bot's account, so the pass does not track its own tracking issues.

For issues-disabled routes, operator-comment triage gets the verified parent-to-fork
mapping, including on a reply to a bot-authored operator-request issue. If
implementation is requested and both repositories are in `workRepositories`, the
planner keeps the existing tracking issue and names the fork in `target_repo`;
it does not ask for a fork issue first. A genuine missing follow-up issue is
reported with the concrete blocker and a `needs-issue` verdict. If stage 4 already
schedules that tracker issue with
`triageFollowUpDays`, it can surface the existing controller hold; intake does not
enroll the issue or create the proposed follow-up.

To move dispatch **within the same owner** without losing tracking receipts,
first pin `trackingRepo` to the old issue host, then change `dispatchRepo` in a
later change. A bare tracking issue number resolves only in the current
tracker. This is not a receipt migration across owners: changing the own-space
boundary can switch claim lookup between the source thread and the tracking
issue and cause an already handled request to run again. Run URLs, own-space
membership and leases still follow `dispatchRepo`, as does the
[standalone poll](../poll.md), which has no such setting. A run that a stored
receipt or marker names is read only on `dispatchRepo` or `trackingRepo`, so
pinning the old caller there keeps its in-flight runs followed; anyone with
write access can edit those records, so no other repository they name is
read. Keep that pin, and the old caller, until no open record names it:
an item whose record names a repository that is not read is held with an
error. The supervisor reads only `dispatchRepo`. Leases held in the old caller
stop counting once it moves, so move when its leased runs have finished.

A thread with no matching fork waits for one; see below. Private upstream
threads are never copied into a fork.
Direction the bot already answered by hand on the thread (a later comment of
the bot's that carries no marker, so neither the poll's nor a run's) starts
nothing; within one second, issue comment ids order them, and direction that
cannot be ordered is kept.
There is no new fork-creation or direct agent mutation path. The triage's plan
still needs the normal checked plan/scheduling path; its fork must also be in
`workRepositories` for stage 4 to schedule that plan.

The reader reuses the operator-comment search's bounds (three pages of 20 per
pass for each of the three queries, at most 1,000 searchable hits each),
request/time budget and resumable page cursor: one time cursor is shared, and
each query keeps its own page of it (the poll state's `operator_page`,
`intake_page` and `review_page`), resumed where that query's own next read is the earliest, else
from its first page again.
It overlaps the cursor by ten minutes for search-index lag. First use, with
no cursor saved, searches from two days back, as the operator-comment search
does; after that there is no two-day cutoff, and a saved cursor is kept however
old (but never searched before 1970, which GitHub's search refuses). A failed
search is a `warning:` line, not a failure of the pass, and keeps the cursor
for the next pass; with `operatorComments`, whose search it shares, it is
that step's error. The time cursor moves past the
threads each pass is done with, so GitHub's 1,000-result cap only bounds one
search, not how far back the history reaches. Where more than 1,000 threads
fall within one overlap, so that reading the search to its cap leaves the
cursor where it was, the next search starts at the last thread read, without
the overlap, but still including that last timestamp. If that timestamp alone
overflows the cap, discovery retains its cursor and reports an unresolved search
overflow requiring human intervention; it never skips the hidden hits and
reports completion.
Search is still not a complete inventory: lag beyond the overlap, or within
such a skipped overlap, can hide direction.

When enabled, intake runs first within stage 2, before the followed
repositories' activity and pull requests, hence before epics and scheduling.
`pr.directionFirst` no longer changes a pass's ordering; the standalone poll
retains that option. With `notifications`, maintain leaves at least 100
requests (plus the write reserve), and intake and its routing setup get their
own turn of up to 100 requests, or all remaining read capacity if less, before
authored-PR discovery (including its epic reads) and review ranking.
Later stages cannot reserve that share away, even with `reserveScheduling`.
The retries of waiting threads share at most half of that turn, as they do of
the standalone poll's budget, so one long history leaves the searches theirs.
This fixes passes that never read operator answers because scheduling kept
all the remaining requests (agent-board#876). Intake remains off by default;
its existing search, history, dispatch and write bounds remain in force, as
do the pass's global request and time limits. Verified midstream routing
still precedes the searches. Comment decision lines name the thread, comment
IDs and action or reason it was not started; a dispatch line includes its run URL.
The walk takes what is left, and the share cursor carries what it does not
reach to the next pass as before. The trade-off is the
mirror image: an intake with many waiting threads to retry can leave the
walk too little to reach a repository, a `pull requests: the stage's request
share is spent` line, until those threads settle. The intake's starts come
before the walk's within the pass's `wip`. `operatorAnswers` on a
followed pull request is still read in the walk. A claim records admission,
not an answer.

With `notifications`, applying intake also retains up to 100 operator-direction
receipts in the poll state's `operator_direction`, outside the disposable response
cache. The concrete failure this stops is a successful dispatch advancing the
search cursor while the operator's unanswered question disappears from view.
Receipts only report: they never schedule reads, retry or admit work. Each names
the source comment, creation and first-observed times, first intake pass, last
complete history read and, when returned by dispatch, its run URL. A receipt is
refreshed whenever intake completely reads its thread anyway, as discovery or a
waiting retry, even if an edited or deleted source comment no longer counts as
new direction; a reply updates the thread, so search usually finds it again.
Incomplete reads do not clear receipts. When full, the oldest answered receipt
is evicted, else the oldest unanswered one, and the snapshot's sticky
`overflow: true` records that unanswered receipts were dropped.

The existing holds publication gains an optional `operator_direction` extension
(`agent-board/operator-direction/v1`): unanswered requests first, oldest first,
with `failure: true` after a subsequent applying intake pass is saved without a
reply. `unanswered_passes` counts saved intake attempts, including attempts whose
reads were deferred, not elapsed wall time. It cannot measure passes during which
intake was disabled or never reached. `complete` is always false: search lag,
initial lookback, history limits and budgets preclude a complete inbox guarantee.
A missing extension means unavailable, not zero failures. No new option is added;
`notifications: true`, persisted `state`, and a `holds` destination supply it.

Reply receipts currently use intake's existing conservative manual-answer rule:
a later nonempty bot issue comment carrying no HTML marker. Status, claim and
acknowledgement comments cannot clear a failure. This is evidence of a reply,
not a semantic judgment that it satisfied the request. Correlating checked-job
answers on tracking issues back to source questions remains unfinished, so those
can still be reported unanswered. The external control app
(`cgwalters-forge/review`, `src/github/holds.ts`) must parse this extension and
render its failures above normal work; its existing parser ignores the extension.
That consumer change and a complete live inventory with checked answer delivery
remain acceptance work for agent-board#840, not claims made by this projection.

One thread's error is a `warning:` line, never a failure of the pass. A write
GitHub will always refuse (HTTP 404 or 410, such as an issue in a repository
whose issues are disabled) leaves the direction it was for to a person, the
line its receipt: the poll state's `intake_refused` records those comment IDs
(the newest 100), so neither the search's overlap nor a later unrelated update
of the thread tries them again, while new direction there still is. Without
`state` both that record and the waiting threads below are lost each pass:
the search starts from its two-day lookback, a waiting thread is retried only
while it finds it, and refused direction is tried again each time it does.
The pass says so on stderr once a pass (`warning: no state in …`), as it does
for `maintain`, which then derives its repositories again each pass. A thread
the pass is not done with (no matching fork, a cap, any other error, including
a 422, which GitHub also answers for a temporary spam restriction, a pending
claim) does not hold the time cursor: it is kept in the poll state, up
to 20 threads, and retried at the start of a pass when there is capacity. Waiting
retries share at most half the remaining request budget, with history reads divided
equally among waiting threads not yet retried, even when the queue is nearly full.
When an issue's comment count exceeds its slice, the retry saves that slice's
unspent requests instead of reading a partial history.
After discovery and the followed pull requests' walk and review starts, one
history that ran out of room can get a larger retry from the unused retry share.
Only an issue whose comment count says its whole history fits the remaining
slice gets that turn; pull request review counts are not known. The first
fitting thread in the saved order gets the turn and moves to the back. Threads
that do not fit keep their place, and new threads join at the back. A preview
does not advance the order.
Incomplete histories remain waiting without admitting partial direction. A newly
found thread may use what is left but the listing's remaining pages. Past 20,
the one updated longest ago of those waiting for a fork is left to a person
with a diagnostic, until that thread is updated again; where none waits for a
fork, the new thread holds the cursor instead, so that nothing stuck for another
reason is dropped. Incomplete search responses retain the cursor; vanished
threads are retired. Durable comment-ID claims suppress redelivery even after
local cursor state is lost. A successful dispatch followed by a failed
acknowledgement is recovered without replanning. An ambiguous pending dispatch
is **not retried on timeout**: it waits and asks for its claim to be reconciled,
rather than risk starting the same work twice. Explicit dispatch
refusals retain the existing bounded retry policy. Preview writes nothing and
does not advance cursors.

Each attempted intake write, including claim receipts and any link reply,
consumes `--max-writes`;
each dispatch POST consumes `--max-dispatch`. Admission reserves room for eight
writes before staging, and the existing poll limit is three starts per pass.
Acknowledgements are bot-authored comment-ID receipts on the source thread.
A settled triage claim there is the acknowledgement, including its tracking
link; intake does not add a second routine reply for the same comment IDs.
When the claim lives on a tracking issue instead, intake still posts one source
link reply per new batch. Legacy notification receipts remain readable, and
pending/refused claims retain their locks, retry state and failure messages.
No state is migrated to reactions or local files.
`pr.ownSpaceOnly` still suppresses upstream replies, without suppressing fork
staging. An interrupted claim, exhausted cap,
failed reply or missing fork leaves it for a later pass. GitHub has no atomic
conditional comment POST: concurrent updates or an ambiguous reply
POST remain subject to the existing API race window.

Caller: in `cgwalters-forge/tracker`, `.github/pass.json`, set `notifications`
to `true`, set `midstream: {"owner":"cgwalters-forge","topic":"bot-midstream"}`,
and keep the existing pass token. No deployed config or token is changed here.

## Operator direction

With `direction` (agent-board#395), the operator's direction is state on the
forge: the body of one issue, a short distillation the operator and the bot
edit in place. The pass reads it once a pass and puts it, under the heading
`## The operator's direction`, in front of every brief it writes: triage and
its follow-ups, revisits, epic planning and the maintain digest. A plan written
by hand, in a comment or an issue body, is dispatched as it is.

A run that could edit the direction could steer every brief after it, so the
pass uses it only where its repository is private, is none it starts runs on
(`dispatchRepo`, `workRepositories`, `follow`, `epics.repository`) and is
outside every `--fix-bounds` file given, and where the body was last edited
by `operator` or `bot` (its author where it was never edited). The pass
cannot read the caller's bounds for other kinds; keep the repository out of
them. A body over 4,000 characters is refused, not cut short. Any of these is
a `direction error:` line and a failure, and the pass goes on with no
direction.

The briefs are posted in plan comments, so the direction is as public as the
issues they are posted on. The record of each plan the pass writes carries the
direction's hash on a second hidden line, `<!-- agent-board-direction: HASH
-->`. An epic whose last planning request carries a hash other than this
pass's is due again, `the operator's direction changed since it was last
planned`; the request that plans it carries the new hash, so each change plans
it once. A request with no hash, from before `direction` was set, plans
nothing.
