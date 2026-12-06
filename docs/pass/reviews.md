# Reviews

> This text is LLM generated.

## Ordinary dispatched reviews (opt-in)

`pr.reviewDispatchRepositories`, absent or `[]` by default, selects exact base
repositories from `follow` (at most 50). It needs `pr.reviewPools` and the existing
`pr.reviewWorkflow` setting; repositories not selected keep the legacy route
below. Nothing in tracker or any live caller is enabled by this change.

The concrete threats are an unassociated author spending the shared inference
budget, a read-only commenter starting paid work, a lost POST response starting
the same work twice, and a review of another head or workflow authorizing a
merge. This route uses the existing pacing, Priority order, WIP, dispatch caps
and claim/reservation protocol, not a second queue or an unpaced fallback.

For selected repositories, stage 2 considers at most ten additional open pull
requests per pass, independent of `mergeAuthors`, and performs ordinary intake
on at most ten PRs total. Existing merge/fix processing is not capped by these
intake limits. Drafts (except the explicit review-only opt-in below), private repositories and human
holds still get no review. Automatic admission reads the base repository's
default-branch `workflow/review.toml`: exact `hosts`, `repos`, `bases`,
`github.trigger.events`, `roles`, `bots` and `forks`. Only the current deployment
policy shape is supported: `roles = ["all"]` plus an author association of
OWNER, MEMBER or COLLABORATOR, or an otherwise-unassociated Bot whose login is
in policy `bots` **and** whose numeric ID is in the base-owned Actions variable
`REVIEW_BOT_IDS` (the pass token needs Actions variables read permission).
No login-only bot exception is added. Both policies, including unreadable or
missing policies, are cached per base repository for the pass. Policies are limited to
64 KiB; unsupported trigger fields and unreadable facts fail closed. Wildcard
host/repository/base policies are not interpreted by this intake. The caller
still independently enforces its full bounds and isolates the head as data.

Polling also reads the whole PR comment history for a person's exact `/review`
comment, but adds at most one REST page of 100 comments per intake PR; if more
pages exist it skips intake, never authorizing from partial history. The bot's
existing complete merge/fix history reads are unchanged. Commands allow surrounding
whitespace. It reads `workflow/review-command.toml` from the same trusted
default branch, checks repo/base/event/forks/commands, and asks the **base**
repository for the actor's current permission. Only admin, maintain or write
listed in policy `roles` counts; association alone does not. Permission reads,
including failures, are cached per actor, with at most ten distinct actors per
pass. An unreadable command policy or actor skips that command route and falls
back to automatic admission, without blocking existing merge/fix processing. A command can
request another review of an already-reviewed head. Requests are taken oldest
unconsumed first; each reservation keys the comment ID **and** head in the
existing `review_head` field as `SHA/COMMENT_ID`, and its claim uses that same
key. A command is consumed once regardless of subsequent head changes; only
automatic admission or a new command can authorize a new head. A preview, paced
hold or dispatch cap consumes nothing. The latest consumed request for the
current head remains observable for its run/retry;
explicit later requests can ask for another run.

Starts go to `dispatch.yml` in the PR's **base repository**, from its default
branch, with string inputs `kind=review`, `repo=OWNER/REPO`, `item=N`, `head=SHA`
(the expected head), `pool=P` and a fixed `task` asking for the base-owned review
task/bounds. Callers must expose these inputs, require a valid pool, reject a
moved head, and publish `review OWNER/REPO#N SHA (POOL)` as their run name. The
pass rechecks open/ready/head/base/hold immediately before taking a deferred
start or rerun. `dispatch.yml` runs are recognized only with the existing
base-repository, workflow, default-branch and exact head-title checks. A caller
workflow already inventoried by pass is not counted a second time as an external
review workflow. Superseded heads' active runs still occupy capacity.

Review intake does **not** widen merge authority. The verdict reader retains
its immutable Actions bot ID, current head, public bot-fork scope, cited run,
dedicated `pr.reviewWorkflow`, base repository and submission-time checks. A
general `dispatch.yml` run is not merge/fix provenance, even with a review-shaped
title; caller kind/title attestation remains unproved. An ordinary review of a
Dependabot, operator or in-repository branch is not new permission to merge it.

There is no event cursor to lose: after an outage the next visit rescans waiting
heads and unconsumed comments, through the same bounded machinery. A run that
failed gets the existing one failed-jobs rerun with `reruns`; another failure,
a completed run with no verified verdict, or a stranded claim/reservation is
reported for human recovery, not blindly redispatched. Such intake holds on the
bot's or `mergeAuthors` PRs fall through to their normal decision, so they cannot
hide conflicts, fix rounds or existing needs-human handling. The existing one-page
run-history window and ten-minute ambiguous-start wait below still apply.
If reads cannot finish within a pass, the error is reported and the next visit
tries again; no partial history authorizes a start.

Offline transport tests cover the author classes, commands/permissions,
duplicate passes, new heads, failed-job retries, lost dispatch responses,
cache-free outage catch-up, and shared WIP. **Still unproved:** the actions
wrapper's expected-head contract and real checked review submission, deployed
`dispatch.yml` inputs/run names and reviewed pins, token permissions, broker and
tailnet admission, live cancellation, and a live outage/cutover/rollback. The
actions wrapper slice (actions#174) and caller changes must land before enabling
this option. No live review workflow has exercised this route. Tracker's future
pilot setting is `.github/pass.json`: `pr.reviewDispatchRepositories =
["cgwalters-forge/review"]`, together with a nonempty `pr.reviewPools` drawn from
its configured pools. Do not turn it on before the coordinated caller cutover.

## Midstream draft buckets (opt-in, producer slice of #648)

The concrete threat is presenting a forged, stale or merely small draft as
semantically reviewed, or giving its review new merge/fix authority.
`pr.draftReviewRepositories` is an exact base-repository allowlist, absent/`[]`
by default, limited to 50 entries. Every entry must already be in `follow`,
`pr.reviewDispatchRepositories` and `pr.noMerge`; ordinary intake also requires
`pr.reviewPools` and `pr.reviewWorkflow`. It selects only public drafts by the
configured `bot`, not all bots. This route never marks ready, promotes, fixes,
merges or enqueues. Other authors and non-drafts keep their previous behavior.
Human holds suppress writes and dispatch. Rescue is not a hold and is preserved.

Admission still reads the base-owned automatic review policy. Drafts do not
consume `/review` commands. Starts use the existing per-repository dispatch,
pacing, WIP, Priority, caps and durable head reservations, including ambiguous
POST recovery. At most ten PRs per pass receive semantic-result/file/CI reads
and intake; excess drafts are deep/pending, not passed to continuation/fix.
Each visited eligible draft gets fresh head checks and bounded label
reconciliation. Exactly one `review:quick`/`review:deep` is desired: remove the
other, then add the desired one, as one write step under `--max-writes`, with
no writes in preview. Do not replace the whole label set: `rescue` and unrelated
labels remain independent. An interrupted pair is repaired on the next pass.
Caps or unavailable reads can delay label repair; published evidence is never
inferred from the labels. Preview lines show the bucket, inspected head and reason.

The [result contract and deterministic vetoes](../poll.md#draft-review-result-contract)
require semantic evidence from a verified review-result writer job, not a run
title alone. This classifier provenance is deliberately separate from
merge-approval provenance: an in-repository branch can receive an informational
quick classification without a job review becoming merge or fix permission.
Every pass rechecks CI even without a push. Any observed head change invalidates
quick immediately; deep/pending is published until fresh matching evidence exists.
Heads are read uncached before reconciliation and again before publication;
a race demotes the result and repairs quick where the write cap permits. GitHub
has no conditional label write, so a push after the final read is observed on
the next pass, not atomically prevented. Consumers must enforce displayed-head
approval independently.

Needs-you v2 adds optional list-level `review_buckets`, keyed by lower-case
`owner/repo#N`. Each value has `bucket` (`quick`/`deep`), `assessed_head`, `reason`,
`summary` (review evidence, or pending), and `ci` (`green`/`unknown`). The extension
does not change strict Ask records. Grouped draft cards keep their old
`group.numbers`; look up **each member**, not the representative's bucket or
head. Missing metadata, evicted detail, a mismatching displayed head, and all
carried/unread asks mean unknown/deep. Assessment metadata is never carried
from a previous list, even when the ask itself is retained. The offline
[consumer projection fixture](../../fixtures/draft-review-needs-you.json) covers
quick, deep and an unknown member in one group; producer tests compare it to
serialized publication and round-trip the old Ask parser.

### Coordinated caller and consumer deployment

Nothing is enabled here. The tracker follow-up is repository
`cgwalters-forge/tracker`, file `.github/pass.json`, key
`pr.draftReviewRepositories`, value
`["cgwalters-forge/bootc", "cgwalters-forge/composefs-rs", "cgwalters-forge/bcvk", "cgwalters-forge/rpm-ostree"]`.
Keep the existing `pr.noMerge` entries; add those same four repositories to
`pr.reviewDispatchRepositories` and set `pr.reviewPools` to `["openai", "claude"]`
only in the coordinated deployment change. `follow` already includes them.
The supervisor's unset inventory names `pr.draftReviewRepositories` until set.
Do not enable live controllers just to test this producer patch.

Before that caller change: land the actions#174 expected-head wrapper and the
base-owned dispatch/task/bounds changes in all four repositories. The result
writer must implement the exact job/fence contract below; old review jobs
without it remain deep. Ensure the poll token can read Actions runs/jobs,
contents, complete checks and branch rules and write only the existing PR
labels/comments; review tokens remain in the reviewed caller's independent
bounds/apply boundary. Exercise preview, stale-head and interrupted-write
fixtures before rollout. Rollback is removing the draft opt-in; manually
created or last-published quick labels are not authority after rollback.

Request the matching **cgwalters-forge/review** consumer slice through approved
parent-epic planning in [tracker#976](https://github.com/cgwalters-forge/tracker/issues/976),
not a new unrelated issue. This producer PR is **Part of #648**, not a closure:
the app remains outstanding. Consumer acceptance/handoff:

- Group midstream members into quick, deep and unknown/deep. Missing/invalid
  metadata, carried asks and stale `assessed_head` must never enter quick.
  Show the summary, CI state, reason and inspected head for **each** PR;
  fetch current heads/CI before enabling an action, not from labels/prose.
- Reuse review#222/#229's one-PR approval bound to the **displayed** head.
  Never bulk approve a group or silently switch the approved head on refresh;
  refuse stale heads and require redisplay/reinspection.
- Provide fast next/previous navigation with stable member identity; do not
  lose a PR when CI moves it between groups. Quick is informational, never
  ready/promotion/merge/queue authority.
- Use the shared fixture to render all three groups (including a mixed grouped
  draft card), add legacy-without-extension and unknown-schema cases, and
  test refresh/push/CI-change races, carried asks and stale-head refusal
  offline against the existing displayed-head approval tests.

## Legacy review workflow route

The review job starts on every `pull_request_target` push, on the model the
repository's variables fix, out of sight of the pass's pacing, pools and
WIP: on 28 October about 95 reviews took a subscription to 79% of its weekly
limit with six days left (agent-board#439). With `pr.reviewPools` (off
unless set), stage 2 starts reviews itself.

In each followed repository stage 2 reads the `pr.reviewWorkflow` runs on
`workflow_dispatch` created since the start of the previous day (UTC), one
page of 100, one request a repository a pass, whether or not a head waits
for a review. Every one of them not completed whose title names a pull
request of the repository (`review OWNER/REPO#…`) counts toward `wip`, the
run of a head pushed over since or of a pull request closed since included,
until GitHub says it completed or it was created before the read (one still
running then is no longer counted, and one GitHub leaves `in_progress` after
its jobs ended is not checked as stage 4's are); stage 4 lists only the
caller's workflow, so stage 2 counts them, once.

For the bot's pull request from its fork into a public repository, the only
one whose review job's verdict counts, whose head waits with no verdict
(`wait: no approving review of the head yet`), the pass keeps the runs whose
title is `review OWNER/REPO#N HEAD` for the current head, optionally
followed by ` (POOL)`. A run in flight is waited for (`wait: the review
job's run URL reviews the head`). A run that ended with no review is not
started again; with `reruns` all its jobs run once more as
in [reruns](reruns.md#reruns), paced on the pool its title names, else on
`pr.reviewPools`. Where the runs fill more than a page the head waits,
rather than get a second review. With no run for the head, it is due a
start, unless one was reserved for it already (below).

Starts and reruns are taken after every followed pull request is decided,
in the board's Priority order: a pull request takes the best rank of the
board issues it closes (`closingIssuesReferences`, the first 10), by the
issue's own Priority option, its epic's not considered; an issue on the
board with no Priority the board knows ranks after every option, and a pull
request that closes no issue on the board goes after those; ties go by
repository and number. The board is read for this before stage 2
(and again by stage 4, as stage 3 may change it); where it cannot be read
the line `review order: the board could not be read (…); by repository and
number` says so. Each is a dispatch, a rerun as a start, admitted before
anything is written: within `--max-dispatch` (`-> held by
--max-dispatch`) and, where the pass schedules work, `wip`; without
`wip`, the poll's three a pass. Its `wip` count is the caller's runs listed and leased before
stage 2, as stage 4 counts them, the runs earlier stages started, the
review runs above, a start reserved and not listed yet, and every run
stage 2 started so far, fix rounds included; full, the line ends `-> not
started: wip: N of M runs active` (a rerun's `-> not re-run: …`). There, a
pass that finds another in progress, cannot list the runs in flight, or
reads a repository's review runs cut short or not at all, starts and re-runs
none (`-> not started: another pass is in progress, URL`). A repository
whose open pull requests could not be listed, or outside
`repositoriesPerPass`'s envelope, has its review runs neither read nor
counted, which this does not catch. Without work to schedule (`wip` 0 or no
`workRepositories`) only the dispatch caps bound them, as before.

A start is claimed and reserved before it is sent, with the fix rounds'
claim protocol ([poll](../poll.md)): the pass posts a claim of `review:HEAD`
on the pull request, reads the comments back without the cache, goes on
only where its claim is the earliest (else `-> not started: another pass
claimed it in comment ID`), writes the reservation (`review_head`,
`review_at`) over its claim, and then dispatches it as the bot from the
repository's default branch, with the inputs `pr`, `head` and `pool`:
`review OWNER/REPO#N SHA: no run of the review job for the head, so it
starts -> started on POOL`. The pool is chosen among `pr.reviewPools` as a
fix round's is among `pr.fixPools`, by stage 1's reading; where every pool
is held the line ends `-> not started: every pool is held (…)` and the head
waits for a later pass. A start whose answer was lost may have started, so
it is never sent again: while no run for the head is listed, a later pass
finds the reservation and waits for ten minutes (`wait: the review job's
start for the head is reserved, its run not listed yet`), holding a `wip`
slot, then stops it for a person (`needs-human: the review job was started
for SHA and no run of it for the head is listed; …`). So does a claim whose
pass died before the reservation (`review start claim is awaiting its
reservation`, then `needs-human: a review start for SHA was claimed and
never recorded; …`), and so does a head still without a verdict once its
run is older than the read, 24 to 48 hours, which before reservations got
another start. A start GitHub refused outright, such as a workflow that does
not take the inputs, is reserved all the same and ends the same way, though
the stop's wording says it was started. The reservation is read from every
marker of the bot's on the pull request, so removing the label of such a
stop does not start the head again; a push does. A rerun has no claim of
its own: GitHub refuses to re-run a run still running, and a run re-run
once is a person's, as above.

The replay tests (`apply_starts_reviews_by_priority_within_wip` and
`apply_sends_a_review_start_once` in `crates/board-forge/src/pass/tests.rs`)
cover these paths on recorded responses only.

The pass starts only the head it has just read. A later push leaves that
run reviewing a superseded head, whose verdict counts for nothing; the
workflow stops it (below). The merge rule's checks stay as they are: the
approval must be the review job's, at the head, citing its run and submitted
while that run ran. A `workflow_dispatch` run counts in place of a
`pull_request_target` one only with `pr.reviewPools`, only where its
`head_branch` is the repository's default branch (a tag of that name passes
too; whoever can push one can push the branch), and only where its title
names the pull request and the head. The title is the
workflow's `run-name`, made from the inputs; whoever can dispatch the
workflow can write to the repository, and is already trusted with the
verdict ([poll](../poll.md)).

### Dedicated dispatch pilot in agent-board

The concrete threat is a refresh reviewing a replacement head, or a newer
verdict from an uncounted workflow displacing a verdict the poll could use.
Agent-board's `review.yml` takes the dedicated dispatch inputs above and
uses the pinned exact-head review kind from [actions#198][dispatch-wrapper].
The wrapper checks the open, ready PR against the expected head and
base-owned bounds, and checks the head again before submitting its checked
verdict. The repository, review kind and task source are not dispatch inputs.
The `pull_request_target` and `/review` jobs still use the event wrapper.

`REVIEW_EXACT_HEAD_DISPATCH=true` opts the repository in only after its poll is ready
to count dispatched verdicts. The job also requires `AGENT_REAL_REVIEWS=true`.
Each approved pool in `REVIEW_POOLS` needs an explicit agent and model; set
its `config` to `.github/agentic-job/hosted.toml` to provision Cargo for the
decision diff. No live settings change here. The dispatch wrapper pin is
separate from the event wrapper pin.

Before enabling the supervisor cap, separately review and run an isolated
caller pilot against a public bot-fork PR. Use an isolated poll config with
only the pilot repository in `follow` and the configured pool in
`pr.reviewPools`; do not set Tracker's shared `pr.reviewPools` for this test.
Verify broker and tailnet admission, then dispatch the existing workflow on
the default branch with `pr`, `head` and `pool`. Check that the poll counts the
native verdict on that head, and that a dispatch naming a superseded head
publishes none. Record the config revision and run links on
[#1258](https://github.com/cgwalters-forge/agent-board/issues/1258). The local
workflow tests and recorded poll tests do not verify live admission.

[dispatch-wrapper]: https://github.com/cgwalters-forge/actions/pull/198

### Refreshing stale changes-requested reviews

The supervisor can [request one fresh review per head](../supervisor-requests.md#stale-review-requests).
This replaces the proposed rerun of the original event: a rerun would reuse
the old workflow instead of reading the current base-owned task. A comment is
only accounting and coordination between controllers, not a workflow trigger.
The poll dispatches the existing dedicated workflow on the default branch,
using the ordinary priority order, dispatch cap, WIP, pool pacing and claim
protocol. It never uses the general `dispatch.yml` intake route for a refresh.

While an eligible request waits for admission or a review is active, the poll
waits instead of taking the fix or stop that the stale verdict would cause. It
checks the head, base, verdict, round marker and holds again before launch. A
fresh verdict or changed head goes back through ordinary decisions; a completed
run without a counted verdict does not get another dispatch. A request stops
admitting starts after one day, but still prevents another supervisor request on
that head. A replacement already running holds the stale decision until it ends.
A claim or reservation without a visible run waits the ordinary ten minutes and
then stops for inspection while the request is live. No approval is dismissed,
no label is removed, and no check is made green by a request. GitHub does not provide an
atomic precondition on dispatch; the workflow itself checks the exact head at
admission and before publishing its verdict.

### Coordinated rollout

The callers turn it on, together (cgwalters-forge/agentic-job#2163):

* Each followed repository's review workflow takes `workflow_dispatch` with
  the string inputs `pr`, `head` and `pool`, and for it sets
  `run-name: review ${{ github.repository }}#${{ inputs.pr }} ${{ inputs.head }} (${{ inputs.pool }})`.
  It maps the pool to its agent and model as the caller's dispatch workflow
  does, reviews pull request `pr` only while `head` is its head, and submits
  its review on `head`; a `concurrency` group a pull request with
  `cancel-in-progress` stops the run of a superseded head. On
  `pull_request_target`, for the bot's pull requests from its fork, it only
  records that the head needs a review, its status, and runs no agent;
  other authors' pull requests, which the pass does not review, keep their
  review there. The bot's token needs `actions: write` there, as review
  reruns already do.
* tracker's pass configuration sets `pr.reviewPools`, in the same change
  that switches the workflows' `pull_request_target` mode: before it, the
  head gets a review on both events; after it without the key, none.
