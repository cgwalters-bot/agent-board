# Needs you

> This text is LLM generated.

With `holds.needsYou` set (off unless set; tracker#976), the snapshot also
has `needs_you`, after `pass` and any `leases`: the ranked list of what waits
on the operator, for the control app's needs-you view, so that the control app need not work
out its own. It goes only where the hold snapshot goes, the bot's own
comment in a private repository, and is made from the published holds and
from what the pass read of its followed pull requests, proposals and
digest, nothing inferred. Its schema is `agent-board/needs-you/v2` (v1 had
only the holds; a reader that knows only v1 treats v2 as unknown):

```json
{"schema":"agent-board/needs-you/v2","complete":true,"validated_at":"2026-10-30T09:30:00Z","changed_at":"2026-10-30T09:00:00Z","sources":{"epics":"complete","items":"complete","reviews":"complete","proposals":"complete","digest":"off"},"summaries":"complete","omitted":0,"count":2,"items":[
{"key":"cgwalters-forge/tracker#446","item":"cgwalters-forge/tracker#446","source":"items","kind":"needs-human","priority":"P0","waiting_since":"2026-10-29T18:24:18Z","ask":"Ship 1.0 today?","recommendation":"Yes, CI is green.","target":"https://github.com/cgwalters-forge/tracker/issues/446","head":null,"action":{"type":"issue","repository":"cgwalters-forge/tracker","number":446},"source_ref":{"type":"hold","repository":"cgwalters-forge/tracker","number":446}},
{"key":"cgwalters-forge/bot-ops#5/comment-21","item":"cgwalters-forge/bot-ops#5","source":"proposals","kind":"operator-action","priority":null,"waiting_since":"2026-10-20T00:00:00Z","ask":"Label tracker#3","recommendation":"Because.","target":"https://github.com/cgwalters-forge/bot-ops/issues/5#issuecomment-21","head":null,"action":{"type":"operator_action","repository":"cgwalters-forge/bot-ops","number":5,"comment":21},"source_ref":{"type":"comment","repository":"cgwalters-forge/bot-ops","number":5,"comment":21}}]}
```

The asks come from five sources, each named by an item's `source`:

- `epics` (stage 3), `items` (stage 4) and `pass` (an alarm on the holds
  issue): a [hold](holds.md) with `operator` true on an issue that is not
  `closed`; not a hold the pass releases itself (a run in flight or rerun, a
  cooldown, an epic it retries), nor `needs-design` or board Blocked. An
  answered question stays listed until its hold goes (its label is removed
  or its Why changes): the holds record no answer. `kind` is the hold's.
- `reviews` (stage 2, where `follow` is set): each followed pull request
  whose step waits on the operator, at the head the poll read: `review-approve`
  (labelled `needs-operator-approval`, it waits on the operator's approval of
  the head), `review-withheld` (the review job withheld its approval, so a
  person approves), `review-promote` (a clean, green draft of the bot on a
  `pr.noMerge` base, which only the operator promotes), `review-untested`
  (such a draft that says it is untested, with `continuation.untested` off;
  listed alone, not grouped with promotions) and
  `review-needs-human` (labelled `needs-human`, or
  stopped so by this pass's step, a draft with no checkpoint outside
  `pr.noMerge` among them, or
   a round outside the fix bounds it leaves to the operator, labelled or not).
   Stranded `review-needs-human` pull requests are grouped by repository and
   reason (drafts to inspect/promote, blocked fix rounds, exhausted fix rounds,
   otherwise the step's reason), and `review-promote` ones by repository as
   drafts waiting for promotion. Approval and withheld-review decisions stay
   separate. A group uses its lowest numbered PR's existing key, item and
   action, the earliest wait, and optional `group: {"reason", "numbers"}`
   metadata with sorted PR numbers. Its `target` links the repository's open
   PR list (drafts only for draft groups); that list may include other PRs,
   but also includes stops not yet labelled. Existing v2 readers, including the control app's
   `src/github/holds.ts`, ignore the optional field and still open the
   representative PR via `action`; group-aware readers can show the full list.
  What the poll goes on with by itself is not listed: a run, check, review,
   queue or rerun it waits for, or an answer it already acts on.
   A controller PR in a followed repository also produces `review-approve`
   when its current head has the review workflow's authenticated approval,
   green checks and known mergeability, and only the operator's review counts
   for merging it. This is read-only inbox metadata: the poll's merge gate
   still refuses to use that branch's own job approval as authorization.
- `proposals` (with `holds.proposals`): each
  [operator-action](../cli.md#agent-board-action-check) proposal, `operator-action`, on the open issues of
  `holds.proposals.repository` labelled `holds.proposals.label`, oldest
  first, at most 10 issues and 10 proposals an issue. A proposal counts only
  in a comment by the operator or the bot, last edited by them, and only
  where `action check` would accept it under `holds.proposals.repositories`
  and `org`. Each proposal is its own ask, keyed by its comment, so one
  issue's three proposals are three asks to act on one by one.
- `digest` (with `maintain`): each entry of the newest
  [maintain digest](maintain.md#maintain) the bot wrote and last edited on the digest
  issue, at most 50, `digest-approve`, `digest-closer`, `digest-waiting` or
  `digest-stale` by its group, on a pull request of the day's maintain
  repositories (an entry on another is left out).

`key` is the same for an ask from pass to pass: the issue's or pull
request's `OWNER/REPO#N` in lower case for a hold or a review wait,
`…/comment-ID` for a proposal and `…/digest` for a digest entry. An issue
held twice (the holds issue's two [stall alarms](stall-alarms.md#stall-alarms)) is listed
once, where it ranks first, its asks joined by `; `. An issue held on the
operator's approval of its pull request (`approve pull request REPO#N to
merge`) and that pull request's review wait, read this pass or carried, are
one ask, the review's, with the hold's Priority and question and the earlier
`waiting_since`. Two such holds on one pull request are one ask too, the one
with the most urgent Priority, waiting since the earlier.

`ask` is the one-line question and `recommendation` the one-line advice, or
null. For a hold, they are the newest summary comment on its issue (a
`blocking` hold's pull request) that the bot wrote and last edited, read
as data: the rest of its first
`Decision needed:`, `Question for the operator:`, `Question:` or `Q:` line, and
`Recommendation:` or `Recommended:` line. Labels are case-insensitive, may
be plain or bold (the colon inside or outside the bold), and may be list
items. Lines inside fenced code blocks and unlabelled opening sentences do
not count. A newer authenticated triage verdict supersedes older summaries
even when it asks nothing: done/obsolete prose is not made into a question
and does not itself release a hold. Such a line left
empty is absent, and the ask falls back to the
board Why's question (a Why starting `Q:`), else the hold's reason. The
summaries of every listed held issue are read, and `summaries`
says whether they all were (`complete` or `partial`). A hold whose summary
was not read (the pass's request/time bound was reached, or the read failed) keeps the `ask` and
`recommendation` published for it, while its `kind`, `since` and Why
question stay the same, rather than fall back. Summaries
are cached in optional v2 `summary_cache` metadata for the listed holds.
Each pass validates all comment identities, edit times, authors and editors
with bounded, paginated metadata reads; unchanged bodies are not downloaded
again. New comments, deletions and edits invalidate the cached summary,
including edits by someone other than the bot. Metadata still costs API
reads; a cache miss additionally reads bodies within the same existing pass
bounds, reserving room for both reads and hold publication. This adds no
option or mutation authority; it remains off unless `holds.needsYou` is set.
Summaries add detail to asks but don't create them, so they do not make the list incomplete. A review
wait asks its step's reason; a proposal its title, recommending the first
line of its `why`; a digest entry what its group asks, recommending its
reason, concern or drafted reply. Every text is its first line, cut to 500
characters.

`action` says what to act on and `source_ref` where the ask was read, each
`{"type", "repository", "number"}` with `comment` and `head` where they
apply: `issue`, `pull_request`, `approve_pull_request`,
`review_pull_request`, `reply_pull_request`, `close_pull_request` or
`operator_action` for an action, and `hold`, `pull_request` or `comment` for
a source. They are data: the pass makes each from validated parts, and
`target` is the address it makes from `action`, never a link read from a
comment. `head` is the full head commit an approval or review is at: the
head stage 2 read, or the head the digest assessed, else null. `priority` is
the hold's board Priority; the other sources' asks have none, unless joined
with a hold. `waiting_since` is a hold's `since`; for a review wait, when the
list first had it at that head (a new head starts it again); for a proposal
or a digest entry, its comment's time. Items are sorted by Priority in the
board's option order (one the board does not list after, none last; where
the pass did not read the board, the order the published list had), then
the longest waiting, then `key`. There is no 100-decision cap. `identities` is
the ranked lightweight inventory, each entry with `key`, `item`,
`detail_key`, `source`, `kind`, `priority`, `waiting_since`, `carried`, `epic` and
`topEpic`. It is published compact, leaving out what is derivable or default:
`key` where it is `item` in lower case, `detail_key` where it is `key`, `topEpic`
where it is `epic`, `priority` where there is none (null) and `carried` where false.
The pass reads back the compact and the earlier full form alike. The control app's
`src/github/holds.ts` does not read `identities` yet.
`count` is the number of decisions; normally it is the inventory's length.
`items` is the detailed projection joined by
identity `detail_key` to item `key`, and may be shorter. Grouped PR cards retain
an identity and independent epic context for every member.
Consumers must render identities even when no detail record fits. `omitted`
is normally zero; where even the compact inventory cannot fit, it counts the
lowest ranked identities left out of publication and `complete` is false. `count`
remains every decision, so `count = identities.length + omitted`. `details_omitted`
counts decisions without a detail card, including any omitted identities.

Each identity and detailed item has `epic` (nearest live epic, including the
item itself if live) and `topEpic` (highest live ancestor), resolved through
native sub-issue parents across repositories. `none` means no live epic;
`unknown` means the chain could not be read whole, was cyclic, or a PR had
multiple closing issues with no unique parent. A PR uses its closing issue's
chain. `epics` maps live epic identities to `active`, `activeWhy` and
`complete`. Activity reasons are `focus` (this epic is `epics.focus`),
`recent-run` (a descendant's dispatched run started or completed within 48
hours), `open-pr` (a descendant has an open closing PR), and
`operator-comment` (the operator commented on this epic or a descendant in
the last seven days). Windows include their boundary and exclude future
timestamps. Completed runs use GitHub's `updated_at` completion clock.

Context reads share the existing pass request/time budget, reserving publication
requests. Lightweight state, labels and upward parent/closing-issue reads run
first, before summaries and downward activity expansion. They batch at most
100 distinct identities per request, breadth-first across repositories, and
deduplicate parents across all identities, including carried decisions and
members whose detail card was evicted. A missing node, incomplete labels or
closing-issue connection, ambiguous PR parent or cycle is `unknown`, never
`none`. A complete chain without a live epic proves `none`; no membership is
inferred from a percentage target. Epic label provenance checks still apply.
Only after upward resolution does spare budget expand epic activity.
Label connections are capped at 100 and PR closing issues at two (only zero
or one gives an unambiguous chain).
Each issue activity context reads at most 100 children and the latest 100
comments; incomplete connections and unread descendants make epic activity
`complete: false`, not proof of inactivity. All live epics already found by the
pass remain listed even when their context is unread. This adds no option or
mutation authority and remains off behind existing `holds.needsYou`; callers
already publishing the inbox need no setting change.

## Epic activity comment memo

`holds.memoEpicActivity` saves work in the optional needs-you epic activity
walk. With trusted private state, the pass batches current issue reads and
reuses the saved operator comment dates and dispatch run IDs only when the
issue ID, `updatedAt`, and comment count still match. It reads full comments
on a miss or incomplete read. It never saves comment bodies in this memo.

An update in the same second can leave `updatedAt` unchanged, so recent or
clock-skewed versions are not reused. A full read is due again after four
hours even if GitHub still reports the same version. Epic membership,
open PR counts, run status, and the activity time windows are evaluated in
the current pass. Scheduling and pre-dispatch reads do not use this memo.
Use the [trusted response cache](conditional-responses.md#persisting-conditional-responses)
to carry it across passes; a public state export cannot warm it. Upgrading
or enabling the memo does not reset saved scheduling waits.

## Approval evidence (optional v2 extension)

With `holds.approvalEvidence` (off unless set; needs `holds.needsYou`, GitHub
only), the list also has `approval_evidence`, so that a compact approval row
can show its size, CI and review without the app reading the pull request
itself. The threat it stops is a row that shows green or reviewed for a head
other than the one approval would apply to: evidence is bound to one head, read
in this pass, and never inferred from labels or prose.

```json
"approval_evidence":{"schema":"agent-board/approval-evidence/v1","observed_at":"2026-11-05T12:00:00Z","omitted":0,"items":{
"cgwalters-forge/tracker#1261":{"assessed_head":"aaaa…","diff":{"additions":12,"deletions":3},"ci":{"state":"green","complete":true},"review":{"verdict":"approved","at":"2026-11-05T11:00:00Z"}}}}
```

`items` is keyed by a `reviews` row's `key`. An entry exists only for an
uncarried, ungrouped `approve_pull_request` row of stage 2 whose `head` is the
entry's `assessed_head`; a row carried from the published list, read at another
head, or past the bounds below has none, and none means unknown, never green or
reviewed. Nothing of it is carried from one pass to the next. Its facts are those
stage 2 already read of the pull request for its step, at no extra request:
`diff` is the pull request's `additions` and `deletions`, or `"unavailable"`.
`ci.state` judges every check on the head, as a direct merge does: `unknown`
where the checks read are another commit's, else `failing` if any failed, else
`unknown` unless `ci.complete` (every check page read, of the head commit), else
`pending` or `green`. A head with no checks and none required is `green`, as a
direct merge judges it. `review` is the review job's newest
verdict on the head (`approved`, `changes_requested` or `withheld`) and when it
was submitted, only where its run was verified as the review workflow's run for
the head, else null.

At most 50 rows (`MAX_APPROVAL_EVIDENCE`) are described, highest ranked first.
Over the comment limit, entries are left out after the summary cache and context
and before any hold or detail card, lowest ranked first; `omitted` counts both
kinds, among rows still qualifying after identity revalidation. Retired, carried,
grouped or moved-head rows neither consume the cap nor add to `omitted`; freed
slots are filled from this pass's existing observations, without another read.
The identity inventory, counts and order are unchanged by it. The schema
is versioned inside the extension; needs-you stays v2, and readers that do not
know it, including the control app's current `src/github/holds.ts`, ignore it.
`observed_at` is this pass's clock, and alone neither moves `changed_at` nor
forces a write. No request, write, action or permission is added: stage 2's
existing pull request query now also asks for `additions` and `deletions`, and
the evidence is made for every approve wait but published only with the option.
The [shared fixture](../../fixtures/approval-evidence-needs-you.json) has current,
non-green, moved-head and evicted rows; a producer test binds and serializes
those entries into exactly its `approval_evidence`, and poll tests build the
evidence itself from pull request reads.

## Act now (optional v2 extension)

With `holds.actNow` (off unless set; needs `holds.needsYou` and
`holds.approvalEvidence`, GitHub only; agent-board#760), the list also has `act_now`, the shortlist the control app's Act now
section shows above the rest. The threat it stops is the app showing as the
operator's to act on what waits on CI, an agent or an upstream author, or
guessing from prose what one decision unblocks: the pass picks the records
from its own typed facts, and the app only renders them.

```json
"act_now":[{"key":"o/t#20","unblocks":63,"priority":"P2","waiting_since":"2026-11-06T12:00:00Z","action":{"type":"issue","repository":"o/t","number":20}},
{"key":"o/a#1","unblocks":1,"priority":null,"waiting_since":"2026-10-28T08:00:00Z","action":{"type":"approve_pull_request","repository":"o/a","number":1,"head":"aaaa…"}}]
```

Each record joins the `items` card of the same `key`, which has the question;
`priority`, `waiting_since` and `action` are that card's, `action` with the
full `head` where an approval or review is bound to one. A card qualifies
where it is not carried, its kind is neither `stalled` (the pass is stuck;
there is no one action) nor `digest-waiting` (the pull request waits on its
author), and every [request](#semantic-operator-requests-optional-v2-extension)
it has is of quality `decision` (fresh and concrete, so not a hold's bare
reason or a generic question). An approval among them also needs this pass's
[approval evidence](#approval-evidence-optional-v2-extension) for the card,
with `ci.state` `green` and a `review` verdict: otherwise it may still wait
on CI, a fix round or the review job, and an approval without evidence (past
its 50 rows, read at another head, or a digest's) is left out rather than
guessed at, as is a hold on the operator's approval of a pull request
(`approve pull request REPO#N to merge`) that stage 2 did not join to that
pull request's approval wait. `unblocks` is how many items wait on the decision, from what the
pass decided, never from a reason's text: a group's members, the open
children held under a parent that is not a live epic, the items a
[blocker](blockers.md#blockers) holds by overlap, and 1 otherwise, at most 10,000. Some
of those may have other holds besides. Records are ranked by `unblocks`,
most first, then in the list's order (Priority, then the longest waiting),
and at most 10 are kept. An empty array means nothing qualifies; absent, the
option is off. A card left out to fit the comment takes its record along,
and no other takes its place. The records are at most a few
kilobytes, and are made again each pass from what it read, never carried.
They are display and ranking data, not authority: the app re-reads the
target before any write. The [schema](../act-now.schema.json) describes the
array, and the [shared fixture](../../fixtures/act-now-needs-you.json) is a
producer test's publication of a list with a 63-child epic, a blocker, a
question, a green and reviewed approval and the asks it leaves out.

## Semantic operator requests (optional v2 extension)

`needs_you.requests` is optional list-level metadata. Each descriptor joins a legacy
card by `key`; multiple distinct decisions can describe one combined legacy card.
New readers identify decisions by `identity` plus `revision`, not by card key;
`requests.length` counts decisions and `count` still counts legacy cards. Each
descriptor includes its own clipped question and recommendation. It adds no fields to the strict v2 `Ask` record: old consumers,
including the control app's `src/github/holds.ts`, can keep reading `items`, `action` and
`source_ref`. Existing grouping, summary parsing, cache validation and request/time
caps remain in force. Descriptors derive only from existing reads; the publication
size cap cuts descriptors with their detail card, preserving inventory identities
unless the last resort below is needed.
Optional `request_sources` retains validated source-specific asks (including digest
aliases hidden by deduplication), observation clocks and source edit times, so an
unread source can still carry its own wait. Source records take precedence over
combined legacy display cards during recovery; a refreshed equivalent review does
not refresh an unread digest's clock. Grouped records retain their full membership.

Each descriptor has a canonical `identity`, independent of source and revision,
plus `forge` (including a Forgejo instance's scheme, port and path), `target` and
`revision` (full PR head, summary metadata revision, or proposal
edit time where known). Live PR and digest approvals at the same head count once;
different heads do not. Distinct proposal comments stay independent even with
identical titles. Issue question identities hash whitespace-normalized question
text before display clipping: typed-action/exact-question equivalence, not fuzzy language matching. Distinct
questions are not collapsed merely because they share an issue. Pass alarms keep
their combined card. Priority then oldest-wait ordering remains; a live decision
supplies the representative when a digest duplicates it.

`requested_operator` names the configured operator. `requester` describes the
known role (pass policy, authenticated bot digest, or authenticated operator-or-bot
proposal author), without guessing the proposal author's login. `ownership_evidence`
explains the existing policy/author check; `sources` retains equivalent references.
`facts` is the hold reason or source question, not an inference from a bot verdict.
`observed_at` is the read clock (the last matching decision observation for carried
data, or null if unknown; repeated unread publications never advance it);
`source_time` is the proposal/digest edit time when known. Null revision or source
time means unknown: publication time and wait age do not prove target freshness.

`quality` is `decision`, `missing-concrete-decision`, `unknown-request`, or
`unverified-carried`. Generic asks stay visible as diagnostics, not silently
discarded or marked complete. This is not a general-language question validator.
A `needs-human` hold with a bot **done** verdict stays pending until its underlying
label/Why/policy changes; a verdict is not human acceptance. Reruns, in-flight work,
design/bot parking, and waits the poll already acts on remain machine work, not new
human cards. Unknown/unread sources retain the existing completeness indicators.

`actions` and `resolution` describe next steps, not write authority. Fresh head-bound
PR reviews and scoped `action check` proposals use existing backend paths.
Promotion, merge/enqueue, reply and close are explicitly unavailable here with
reasons: promotion writes are not implemented, the poll alone revalidates merge
policy, and publication has no checked reply/close endpoint or acknowledgement
protocol. Manual source inspection is still possible. Approval only releases its
approval wait, not checks or merge policy. The concrete threat avoided is treating
stale digest/bot prose or a done verdict as operator authorization for a changed
head or an unresolved human hold. No option, endpoint, credential or write is added.

Caller/control app compatibility: publication stays off by default behind existing
`holds.needsYou`; deployments already using it need no config change. The control app can
adopt descriptors independently, must retain legacy rendering when absent, show
quality diagnostics, and re-read targets before acting. No caller option is added.
Replay tests cover generic holds, digest/live equivalence, distinct proposal
comments, changed heads and answered waits. Authorized live
`cgwalters-forge/bot-ops` data was inaccessible (HTTP 404) during implementation;
acceptance uses existing synthetic/redacted offline fixtures, not a saved live
publication or authenticated control app rendering. Live parity checks, including the
#621 done-verdict-held-for-human pattern, remain unverified.

## Decisions and review-draft inbox sources

With `holds.needsYou`, the existing top-level `decisions: {repository, issue}`
also supplies outstanding `### D<n>` entries before `## Done`. The document
must be open, authored and last edited by the configured operator or bot.
Fenced examples do not count; duplicate IDs, malformed headings and unclosed
fences leave the source unread. Checked answers stay pending until the entry
moves to Done. At most 50 entries are published; a longer document is partial.
Its issue's edit clock is `source_time`, not the creation time of every entry.
Document keys include the stable decision ID, so two entries on one issue
remain distinct. No resolution or answer-application mechanism is added.

`holds.drafts: "OWNER/REPO"` optionally adds open `review-draft` issues from
that repository. The concrete threat this scope control stops is collecting
unrelated draft threads as requests for this operator; it gives no send
authority. It requires `holds.needsYou` and supports GitHub only. One listing
of at most 100 issues is read, oldest first, with at most 10 threads read
within the pass's existing request/time reserve. A full listing page or a
skipped/failed thread is partial. Draft selection, author/editor checks and
parsing reuse the review-send path. Closed/unlabelled issues and threads with
a send claim supply no new ask. A draft's PR head is quoted as source data,
not represented as a freshly validated PR head or permission to send it.

The optional `decisions` and `drafts` source statuses use the same complete,
partial, unread and carry-forward contracts as the other sources; absent
configuration omits these statuses. No collector runs without `holds.needsYou`.

`counts: {decisions, groups, members}` gives canonical known totals of the
asks read or carried this pass, before fitting: distinct semantic requests,
grouped requests, and their represented membership (an ungrouped request
contributes one member). These totals are not a census of unread sources and
do not imply completeness; fitting never changes them. `omitted_sources`
splits `omitted`, the identities fitting left out, by each one's `source`,
and is absent when nothing is left out.

`context` is the non-actionable status beside the asks, from what the pass
already read; nothing is read again for it. It has WIP and `items`, each with
a `source`, `item`, `kind`, clipped `reason`, `url`, `since` (when it began,
where known) and `observed_at`, in source order:

- `hold`: at most 20 holds that do not wait on the operator, `kind` the
  hold's. Carried holds retain their previous observation time, or null if
  unknown.
- `step`: at most 10 of stage 2's controller decisions on followed pull
  requests that no person takes, `kind` `moving`, `waiting`, `held` or
  `unreviewed` and `reason` the step's action and reason; one only a person
  takes is a review ask instead.
- `run`: at most 10 of the caller's runs that failed in the last day (with
  `reruns` or `starts`), `kind` their conclusion, `reason` their title and
  `url` made from their repository and id.

`limits` lists, by pool name, each pool of the usage snapshot that holds new
runs, with its reason, used and limit percentages, reset, next dispatch and
observation time, and, under `budget`, the weekly budget and trailing spend
where a budget hold holds. `context.sources` says whether stage 2's steps,
the failed-run listing and the usage snapshot were read this pass
(`complete`, `partial`, `unread`, `off`): an unread one lists nothing, which
says nothing of what it would have. Its own `omitted` counts facts left out,
not decisions; context never changes actionable counts. Context is cut,
runs first and holds last, before actionable cards when fitting the private
comment. The context's facts, observation clocks and the limits' readings
alone do not change `changed_at` or force a write, or a step's checks would
write every pass; a source read or unread, or a pool that starts or stops
holding, does, and hourly confirmation still refreshes the rest.

`fixtures/needs-you-real-2026-11-03.json` is the control app's redacted copy of the
real 3 November publication and holds, spend removed. `real_publication_replay`
replays it: Priority/age order, canonical counts, fitting, an unchanged pass
that keeps `changed_at` while `validated_at` advances, and one source read and
then failing, its ask carried. The saved publication was itself partial and
truncated, so this does not validate a complete live inbox or frontend
rendering. There is no per-source age field beyond each request source's
`observed_at` and the context facts' own clocks.

For #668, the private `bot-ops` comments endpoint again returned HTTP 404;
the 4 November snapshot and complete historical state/label/parent responses
were not accessible. The 3 November fixture above has no complete parent
evidence and cannot establish an epic-unknown percentage.
`fixtures/needs-you-approval-fit-174.json` is derived, not recorded: the
published snapshot of a public, synthetic board shaped like tracker#976's
inbox, 174 decisions with mixed Priorities, two groups, large holds and
descriptors, and a `pr.operatorPaths` approval ranked last. The test
`approvals_survive_fitting_the_174_decision_board` builds it from stage 2's
waits, fits it past the cap and checks that every approval keeps its card,
head, descriptor and source record, that the totals stay, and that the same
board next pass writes nothing. The control app can replay the fixture with its parser;
this repository does not run the control app's parser.
`fixtures/needs-you-chains-sanitized.json` is an explicitly representative
model, not a historical API recording. It asserts the reported
`composefs-rs#33` → `tracker#160` assignment and synthetic cross-repository
and proven-none cases. Its complete modeled parent evidence and the full-pass
transport regression require fewer than 5% unknown (currently zero); missing
evidence must instead become unknown. This is not proof of the percentage on
the real 214-identity inbox. Deployment acceptance still requires a complete
authenticated historical replay and comparison after updating tracker's
`.github/workflows/poll.yml` `env.AGENT_BOARD_REV` to the reviewed commit.

Caller follow-up is in `cgwalters-forge/tracker`, not this repository:
`.github/pass.json` needs `decisions = {"repository":
"cgwalters-forge/operator", "issue": 1}` (already present only in the
separate poll config), and `holds.drafts = "cgwalters-forge/tracker"`;
keep `holds.needsYou = true`. Its `.github/workflows/poll.yml`
`env.AGENT_BOARD_REV` must advance to the reviewed commit containing this
change, not a moving branch. A producer merge alone is not deployment or
acceptance; compare the private publication with the control app's authenticated
rendering after that caller change.

`sources` says how much of each source the pass read: `complete`;
`partial`, read but not whole: an issue it could not read (an `unreadable`
hold), in stage 4 a candidate it did not consider (the WIP limit, pools or
the time bound stopped it partway, or the consideration failed), a followed
repository outside the pass's envelope or not read, a labelled issue past
the bound or not read, the proposals' listing left unread for the request
or time bound, or a proposal or digest entry it did not accept, any
of which may wait on the operator; `unread`, where it was not read at all
(`live_epics` or `candidates` null, stage 2 failed, the proposals' listing
failed, or no maintain day is known); or `off` (stage 3 without `epics`,
stage 2 without `follow`, no `holds.proposals`, no `maintain`). Where a
source is `unread`, the asks it published before are kept, and where it is
`partial`, those of the repositories and issues it did not read; each has
`"carried": true`, and is listed again only while well formed. Each pass also
revalidates carried identities against current state and labels: closed or merged
targets are dropped, as are label-backed `needs-human` waits whose label was cleared and
operator-action proposals whose configured proposal label was cleared. Other
hold causes still depend on their source's full read. Review identities record
`label_backed` before grouping: an unlabelled policy refusal (or an older identity
without that evidence) needs a full review-source decision, not just a cleared label.
State/labels alone cannot
prove, for example, that a board question has been answered. A missing, failed,
truncated or budget-skipped check keeps the identity and its source records as
unverified carry data, leaves the list incomplete, and retries next pass; it never
refreshes stale carry data as current. Detail cards,
group membership and source carry records are pruned with the inventory. If a group's
representative is removed, its semantic request follows the surviving representative
without carrying over facts or authority bound to the removed PR's head.
No part of a published list is carried, including its `waiting_since`, questions or
`changed_at`, unless GitHub says the bot both wrote and last edited its
comment (one GraphQL read): anyone with write access may edit it. Stage 4's
holds are carried as above.

Before publication, the lightweight batch revalidates the carried targets'
state and labels, ahead of optional summary/activity reads and within the
existing request/time and publication reserves. Closed/merged targets retire;
`needs-human` item/epic holds retire on proven label removal, approval holds
on removal of `needs-operator-approval`, and review drafts on removal of
`review-draft`. Other poll stops, proposals, digests and policy holds are not
cleared merely because they lack `needs-human`: only their own source/policy
read or a closed target can prove retirement. A newly reread digest or comment
cannot resurrect an ask on a target proven closed in the same pass.
Cards, group representatives,
source evidence, inventory and counts are rebuilt together. This adds no
control or write authority, and stays off unless `holds.needsYou` is set.

An unchecked carried hold is never a fresh decision. `carried` remains true
even on a hold projected from the previous snapshot. Optional list-level
`carry_validation`, keyed by target identity, records `status` as
`state-labels-checked` or `unknown` and `checked_at`, the last successful cheap
check's clock (null if unknown). A failed, truncated or budget-skipped check
keeps the old clock and decision evidence, marks the list incomplete, and
does not imply resolution. Consumers must show unknown/stale evidence and
age it from `checked_at` and the decision's separate `observed_at`, not the
new publication clock. A successful state/label check does not refresh an
old policy decision, summary or head-bound approval: its carried quality and
decision observation time remain unchanged. Detail fitting can omit the check
along with its inventory identity; absence means unknown, not fresh.

`complete` is true only where each source is
`complete` or `off` and none was omitted, so an empty list is "nothing
waits" only then. A pass whose stage 3 or 4 failed publishes nothing, as
above. A read that fails is a `needs-you … error: …` line, not a failure:
the list says it. These reads leave the hold snapshot's own requests, and
stop where the pass's request or time bound would not.
`validated_at` is the clock of the pass that last wrote the list, and
`changed_at` that of the pass that last changed it (`validated_at` and
`summaries` aside), carried over while it stays the same. An unchanged list is written again,
with the snapshot's `at`, once the published `validated_at` is an hour old,
so a reader treats a list whose `validated_at` is older than that and a pass
interval as unknown, not as current. So does a reader that finds no
`needs_you` where it is on, as after a pass whose stages failed.

The JSON is compact, one entry a line. A snapshot of up to 60,000 characters
(under GitHub's 65,536 for a comment) is that comment as it is. A longer one
(agent-board#774) is gzipped and its standard base64 cut into pieces of
59,000 characters, across at most 4 comments: the first, found by its usual
first line, says `{"schema": "agent-board/holds-parts/v1", "at": T,
"encoding": "gzip+base64", "parts": N}` in its `json` block and has the
first piece in a `text` block; each other has the first line
`<!-- agent-board-holds part v1 -->`, `{"schema":
"agent-board/holds-parts/v1", "at": T, "part": I}` and its piece. A reader
joins the pieces in order, decodes them and inflates at most 8,000,000
bytes, the plain comment the snapshot would be, whose `at` must be T. The
pass writes the new parts last to first, to the bot's part comments that the
published header does not use, or new comments, and then the first comment
last. A failed write leaves the published snapshot whole, clocks and all.
A reader that finds a part missing or of another `at` has no snapshot
rather than a mix of two. That can happen while a pass writes, or if
someone edits a comment. Unused parts are left as they are, so the issue
holds at most 6 part comments. A publication that would add a comment past
the first 100 is refused before any write. The pass reads only the first page of 100 comments on
the holds issue, as the control app does, and past it publishes nothing
(`holds error: …more than 1 pages of comments`). Its needs-you list carries
over only where the bot last edited the first comment and every part used.
The pass's line adds `, compressed across N comments`
where there is more than one; it is still one write step. Forgejo's pass
publishes one plain comment as before. The snapshot is also capped at
4 comments, and at 2,000,000 characters plain: past that, the `summary_cache` goes first, which only costs the
next pass the bodies' downloads; then item holds that do not wait on the operator are left
out until it fits, those without a Priority first, then the lowest Priority
(`P3` before `P0`), then the newest (the highest number), and `truncated`
counts them (otherwise 0). Then the [pass view](pass-view.md#pass-view) is cut down, and
last left out. The holds a [stall alarm](stall-alarms.md#stall-alarms) watches
are left out only after the rest, then the alarms, each together with its
hold, and the alarms on the holds issue last. The operator's holds and the holds of every new
run are kept ahead of the needs-you list's detail cards. The lowest ranked detail
records are then left out and counted in `details_omitted`, each card with its
descriptors and source records. Actionable approvals go last
(agent-board#722): a card whose own descriptor offers a supported
`review-at-head` at the card's full head is left out only once no other card
is left, lowest ranked first. Only that descriptor marks it, never a path or
kind, so a card without one, or carried, ranks and goes as any other. The
cards left keep their Priority, then age, order. Where approvals alone do
not fit, the highest ranked keep their cards and the rest are counted in
`details_omitted` as any card; an approval without its card is no action.
The identities, kinds, priorities and epic context of the decisions whose
cards were left out remain published and can be carried when their source
is unread on a later pass. A fresh review wait whose card was left out keeps
the age its identity published, as its head was not published: otherwise
each pass would restart it and so change the list. It keeps that age even if
its head moves while it has no card. Detail eviction alone does not make the
inventory incomplete, and the compact inventory keeps a few hundred
decisions within the cap. Each card costs about 3,000 characters with its
descriptor and source record, about 1,000 of them the descriptor's fixed
action reasons and resolution text, so that few cards fit beside a large
inventory and many operator holds. Sharing that text between descriptors
would need a new contract with the control app, so it is not done here.
Should the inventory and protected holds still not
fit once every detail card is gone, a last resort leaves out, in order, the
source carry records no card is left for, then the lowest ranked identities,
counted in `needs_you.omitted` (`count` stays every decision), each batch
followed by the `epics` entries no kept identity names, then the protected holds in the order
above, each with its alarms, counted in `truncated`; `complete` is then false.
Last, oversized optional lease and accounting metadata is left out (unknown).
Size never keeps the snapshot from being published, and never fails the pass.
