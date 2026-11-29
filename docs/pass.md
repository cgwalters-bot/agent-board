# One pass

> This text is LLM generated.

This is the v1 compatibility baseline for `agent-board pass`; the operator reviews it
on the pull request that changes it, and the [architecture](architecture.md)
records the decisions it follows. A pass
finishes once; it is not a daemon, a second planner, or a JavaScript compatibility
layer. Existing [PR follow-up](poll.md),
[job-plan](job-plans.md) and [epic-plan](epic-plans.md) protocols remain the
authority for their operations. The differences below are intentional.

## Operator questions, not engineering parking

The concrete failure is a bot parking engineering work on the operator with an
assignment or a fallback “decide what this verdict asks” card. On GitHub,
`operatorQuestionsOnly: true` opts into agent-owned engineering decisions; it is
off by default. It never assigns the operator. Generic `needs-operator` and
`needs-design` verdicts return to triage; malformed bot plans use the existing
one-repair path even without `replanInvalid`, and a session anchor carrying a
different kind of plan goes to triage rather than asking a person to move it.
Once that recorded repair run ends with a replacement plan or a verdict without
an operator question, the next eligible session day supersedes it with a
controller-generated session. The agent's implement plan is not dispatched on
the session anchor; a repair without output retains normal triage follow-up.

An issue hold enters needs-you only with a trusted, explicit question: a summary
written and last edited by the operator, or a bot summary whose `schedule-triage`
fence has `"operator":"architecture"`. Use the existing **Decision needed:**
line for the concrete question. Known generic fallback wording is not a question.
The pass does not classify arbitrary issue prose as architectural. Generated hold
receipts cannot replace that source evidence. Review approvals and configured
decision/proposal inboxes retain their existing explicit decision protocols.

Existing pass-owned assignments without such a question are unassigned, with a
comment recording why; operator-made and other controllers' assignments are
untouched. Ownership requires an unedited bot receipt explicitly recording the
assignment of this operator, linked to an unedited bot verdict no newer than the
assignment. Label receipts and agent run output cannot prove ownership, and a
newer assignment invalidates an older receipt. Unquestioned
`needs-human` labels return to planning instead of becoming assignments. Cleanup
uses the existing per-pass release and write caps, authenticated assignment
timeline and complete comment reads; unknown ownership never authorizes cleanup.
No new credentials, permissions or agent mutation path are introduced. Starts,
including repair and triage, keep the existing WIP, pool and dispatch bounds.

Needs-you and Act now rank the configured focus epic (including its descendants)
first, then board Priority, with existing stable tie-breaks. This ordering happens
before the ten-card Act now limit. Summary reads use the existing publication
share; unread question evidence is omitted, and the list is incomplete, rather
than falling back to an engineering reason. This does not make the bounded
inventory a complete inbox.

Caller: `cgwalters-forge/tracker`, `.github/pass.json`, set
`operatorQuestionsOnly` to `true`. Keep `triage` enabled, configure `triagePools`
or `planPools`, and include `architecture` in the existing `operatorAsk.domains`
when using that brief policy. No deployed caller or live assignments are changed
by this patch.

## Reserving the operator

The concrete failure `reserveOperator: true` (GitHub only, off by default, needs
`triageFollowUpDays` and `operatorAsk`) stops is routine engineering parked on
the operator by triage verdicts (agent-board#1040). It does three things.

Every triage brief that asks for a verdict carries the caller's
`operatorAsk.text` and domains, not only harness work's, and states the bar:
answer `needs-operator` only for a decision in one of those domains, and
otherwise take the recommended option and post a plan. The domains stay caller
policy, as described for `operatorAsk` below; only harness work also checks the
verdict's `operator` domain.

A `needs-design` verdict no longer asks the operator: the issue is triaged
again at once, its plan starting "The board pass asks a triage run to plan the
design", and a `needs-design` verdict answering that plan waits as `partly`
does, sharing its doubling wait, so the two cannot loop. A design the run cannot
decide reaches the operator only as a `needs-operator` verdict. A `needs-design`
hold from before the option is still released as before, its answer the new
triage's context.

With `assignHolds` and without `operatorQuestionsOnly` (which labels), an
asking verdict assigns the operator once: where the bot's
hold comment for it stands on the issue but the assignment was taken off without
a response of the operator's (the bot's own unassignment, as a controller
release makes), the issue is triaged again rather than assigned again from that
verdict, so a fresh verdict supersedes it. A new verdict from that triage may
still ask. The operator's comment after a `needs-design` verdict, which holds
nothing, triages the issue again at once. On the label path a label removal without a writer's answer still
releases nothing, and harness work keeps its `replanText`. A forged hold comment
can only start that triage. Standing holds are not released by this option, and
starts and writes stay under the existing caps.

Caller: `cgwalters-forge/tracker`, `.github/pass.json`, set `reserveOperator`
to `true`.

## Infrastructure stops

The concrete risk is treating a refusal about credentials, security, spending or
target authority as permission for the framework to release an operator hold.
`pr.supervisorHolds: true` opts GitHub PR follow-up into routing recognized
infrastructure stops to `needs-infra-fix` (not the dependency hold's
`needs-supervisor`, which keeps its own meaning); it is off by default. The standalone
poll reads `supervisorHolds` at top level. Existing pass write/request caps apply.
Exhausted conflict-only rebase rounds and completed rounds that leave no new head
go to the supervisor, while operator review and upstream posting stay human.
Routing uses typed controller outcomes, not infrastructure-looking check names
or checkpoint prose. Other failures stay human; this initial slice does not route
dispatch/setup refusals, pin mismatches or non-PR scheduling stops. It is not
authority to widen bounds, spend more money or change posture. Existing human
holds are not migrated automatically. A `needs-infra-fix` label always blocks follow-up,
including after the setting is disabled, and is excluded from the operator inbox.

The stop comment is short: `Held for the supervisor: [<cause>] <reason>; tracking pending.`
An empty fix can leave a checked `noop` explaining, for example, that the fix
needs protected paths or belongs on the base branch. With supervisor holds on,
the poll posts the stop with that reason as a bounded, unverified excerpt from
the recorded run's checked-output report; it never edits the stop afterwards,
which the supervisor alone does to link its bug. It reads one
artifact of the first attempt, only from a public caller's run on the ref it was
dispatched from; missing, ambiguous or unreadable evidence leaves the plain
hold. Where `agentRecovery` also applies and the pull request has no recovery
reservation, recovery's triage takes the empty fix first, and no stop is posted.
The pass's own output and the supervisor's infrastructure bug keep the
typed reason without it. The excerpt cannot authorize an apply, a new fix dispatch, a bounds change or
release of a human hold. In particular, a diff in a PR body is not a hand-back
the controller can apply. Protected changes still need a separately reviewed,
independently checked write path.

The supervisor's capped `supervisor_hold` action edits that comment with the bug
link and removes only its infrastructure label after verifying a merged fix.
See [supervisor holds](supervisor-requests.md#infrastructure-holds).

## Supported features left off

The concrete failure this diagnostic exposes is a supported live-problem fix
merging but never being enabled by its caller. Each pass prints exactly one
stderr line, in preview, apply and replay:
`features off: unconfigured [NAME, ...]; disabled [NAME, ...]`.
Each list is lexicographically sorted; an empty list says `none`. Only catalog
names are printed, never config values, paths, identities or endpoint addresses.
`--check-config` is validation, not a pass, and prints no feature diagnostic.
This is advisory: no additional forge reads, activation, scheduling changes,
recovery rounds, writes or approval authority.

The deterministic catalog is in `pass/features.rs`. It includes behavioral
opt-ins, not every optional key. The GitHub catalog consists of:

- Boolean switches: `notifications`, `issueIntake`, `reserveScheduling`,
  `poolHeadroom`, `skipActiveWork`, `idleReplan`, `existingChildPlans`,
  `researchPlans`, `fixPlans`, `sessionPlans`, `stackHeld`, `ciRepair`, `triageClose`, `replanInvalid`, `operatorQuestionsOnly`,
  `reserveOperator`, `assignHolds`, `readFreeHolds`, `scheduleRestReads`, `leanReads`, `bodyPlans`, `leases`,
  `reruns`, `reapOverdueRuns`, `cleanupHistory`, `topDown`, `usage.probe`,
  `holds.needsYou`, `holds.approvalEvidence`, `holds.actNow`, `holds.passView`,
  `holds.today`, `holds.epicFocus`, `epics.close`, `epics.inWorkRepositories`,
  `sessions.apply`, `promote.onApproval`,
  `revisit.repairQuestions`, and the false-default boolean fields of the shared
  `PrOptions` metadata (including `pr.agentRecovery`). `pr.directionFirst` is
  excluded because it no longer changes a pass. Missing is unconfigured;
  explicit false is disabled; true is enabled.
- Positive-value activators: `authored`, `openPrCap`, `triageFollowUpDays`,
  `triageReplans`, `replanAfterDays`, `changeSweepHours`, `epics.heldPlanHours`,
  `pr.rebaseRounds`, `pr.staleDays`. Zero disables where accepted; `openPrCap`
  instead rejects zero and accepts only 1–100; `authored` also rejects zero.
  Missing is unconfigured.
- Nonempty collections: `mix`, `follow`, `pr.reviewPools`,
  `pr.reviewDispatchRepositories`, `pr.draftReviewRepositories`,
  `pr.operatorPaths`, `promote.botAuthorEmails`. Explicit empty collections
  are disabled, not unconfigured.
- Presence activators: `midstream`, `revisit`, `sweep`, `sessions`, `maintain`,
  `overlap`, `holds`, `holds.patExpiry`, `holds.proposals`, `holds.drafts`,
  `decisions`, `starts`, `direction`, `cost`, `requestShare`, `requestWindow`,
  `epics`, `epics.focus`, `store`, `livingStatus`, `sessions.compareAfter`,
  `pr.mergeQueue`. A valid object, including an accepted empty object such as
  `overlap: {}`, enables the feature with its defaults. Missing is unconfigured.
- `triage`: missing is unconfigured, false is disabled, true or a valid scope
  object enables it (an empty object selects epic scope).

Explicit null is rejected everywhere by the pass parser, not classified as an
off setting. The classifier treats absent/null as unconfigured defensively;
it does not make null acceptable. Existing types, prerequisites and negative
validation still apply. Enabled here means configured on, not that dependencies,
current work, budget or approvals permit an action this pass. Nested features
are listed even if their parent is absent, so they remain discoverable.

Working-default tuning such as `pr.fixRounds` and default-on `pr.quietWaits`,
required identities, destination/pool preferences, ordinary caps, state-cache
paths, legacy `promote.forks` hints, standalone-only `promote.publish` and policy data are not opt-in features in
this catalog. Forgejo uses only its implemented subset: `triage`,
`triageFollowUpDays`, `triageClose`, `leases`, `reruns`, `revisit`, `sweep`,
`holds`, `holds.needsYou`, `epics`, `epics.close`,
`epics.inWorkRepositories`, plus its native `forgejoIntake` presence activator.
GitHub never lists `forgejoIntake`; Forgejo never advertises GitHub PR recovery
or other unsupported capabilities. Extend the catalog when adding a feature.

### Caller rollout

Follow the existing caller follow-up rule in [AGENTS.md](../AGENTS.md): a fix
for a live problem defaults on only when safe within existing authority and
bounds. Otherwise name its setting and link a caller enablement PR or tracked
deployment dependency before calling the fix deployed. Do not bypass wrapper,
recovery, write or approval gates to make a diagnostic disappear.

On 2026-11-17 the caller's
[configuration at 0a8206d](https://github.com/cgwalters-forge/tracker/blob/0a8206d8692a4d1af08d383b5fc3fac1d9113874/.github/pass.json)
already sets `openPrCap: 6` and omits `pr.agentRecovery`. The
[merged recovery route](https://github.com/cgwalters-forge/tracker/pull/1709)
explicitly deferred activation until wrapper support. The
[existing deployment follow-up](https://github.com/cgwalters-forge/tracker/issues/1729)
tracks the wrapper refusal and caller pin update; its historical claim that
recovery is enabled is not the current config. Keep activation gated: caller
repository `cgwalters-forge/tracker`, file `.github/pass.json`, key
`pr.agentRecovery`, value `true`, only after the wrapper supports the scoped
route and its reviewed caller pin is updated. This diagnostic does not deploy
that recovery fix or complete its rollout.

## Local configuration defaults

From the root of a trusted caller checkout, `agent-board pass` reads
`.github/pass.json` in the current directory. It does not search parent directories
or inspect workflows. `--config FILE` selects a different file. Preview remains the
default; discovering a config never enables writes.

The config may set `fixBounds`, `maxDispatch`, `maxWrites` and `maxStatusChanges`:

```json
{
  "fixBounds": ["agentic-job/fix.toml", "agentic-job/midstream-fix.toml"],
  "maxDispatch": 8,
  "maxWrites": 20,
  "maxStatusChanges": 50
}
```

These are optional fields in the existing pass config, not a complete config.
Bounds paths are relative to the **config file's directory**, not the current
directory; absolute paths also work. Every listed file must be readable and valid,
including with `--check-config`. Explicit `--fix-bounds` flags replace the entire
configured list and retain their current-directory-relative behavior. Moving a
config to a temporary directory therefore requires moving its bounds too or passing
the explicit bounds flags.

Each cap flag overrides its corresponding config field, including a value of zero.
Omitted dispatch/write caps remain uncapped, and Status keeps its default of 50.
Local `--apply` requires both dispatch and write caps from either source: these
existing caps bound a local pass that is not serialized against the hosted one.
Bounds still only avoid dispatches the policy step would refuse; they do not
replace that boundary. Use only reviewed config and bounds from a trusted checkout,
never a dispatched head. No new authorization or credentials are introduced.

This first defaults slice does not change explicit state paths or detailed output.
Default cache state, short summaries, `--caller`, SQLite/history and interval runs
remain separate work.

## One pull request on demand (GitHub)

The concrete risk is an on-demand fix started by raw workflow dispatch bypassing
the pass's policy. The optional `--pull OWNER/REPO#N` selects one open PR through
the existing stage-2 decision and start path; without the flag nothing changes.
It previews by default, and may propose a wait, merge, review or bounded round,
not necessarily a fix:

```sh
agent-board pass --config .github/pass.json --pull 'OWNER/REPO#123'
agent-board pass --config .github/pass.json --pull 'OWNER/REPO#123' --apply --max-dispatch 1 --max-writes 3
```

The repository must be in the trusted followed set (explicit `follow` or resolved
midstream topic membership); selection does not enroll authored repositories.
Unknown or closed targets and issue numbers are refused, as are unsupported
forges. Selection skips rotation, activity, intake, maintenance, epic planning,
scheduling, Status and publication. It still reads other PRs' paths and runs when
needed for overlap and the full review-run census. Those reads authorize no steps
on other PRs. Existing pacing (from the published usage snapshot), budget, WIP,
leases, current-head reviews, fix bounds and request/time/dispatch/write caps
remain in force. It never releases a human hold or resets round budgets. Local
apply still needs explicit dispatch and write caps and is not serialized against
the scheduled pass: use a trusted checkout and avoid concurrent appliers.

This is a CLI invocation, not a persistent pass configuration key. A controller
must replace raw dispatch with this command; no workflow or credentials change.

## Repository PR backpressure

The concrete failure is new independent implementations accumulating faster than
their PRs land, wasting fix and rebase runs as shared paths repeatedly conflict.
`openPrCap: 6` opts the GitHub pass into per-destination-repository backpressure;
omitting the key leaves it off. Values must be 1–100. At or above the cap, a new
`implement` plan (including a retry) waits with `open-pr-cap`. Triage and landing
work remain eligible under their existing pools, bounds and dispatch limits.
The summary shows the cap and observed open bot PR counts by repository.

The cap is advice to the coordinator, not a stop it cannot get past
([#1020](https://github.com/cgwalters-forge/agent-board/issues/1020)). An
implementation starts at the cap anyway when its plan says why in
[`past_cap`](job-plans.md#format), its issue is at the board's top Priority, or
it is a child of the live [`epics.focus`](#scheduling). Its start or rerun line
then carries `past open-pr-cap (…): REASON`, giving the count and the reason;
the hold of any other start names `past_cap`. An unread
count is overridden the same way, and the start line says the count was unread.
Every other limit and check still applies to such a start.

Counts include drafts and all open PRs authored by the configured bot, not other
authors or only board-linked PRs. Followed repositories reuse their complete
stage-2 census; other destinations read at most ten pages of 100 PRs once per
pass. Failed or incomplete counts hold implementations, never assume zero.
Counts are a per-pass snapshot, not a cross-pass reservation or a forecast of
PRs from runs already in flight; a merge does not release new work until the
next census. No extra credentials or mutation authority are introduced.

The PR walk keeps oldest PR number order (GitHub creation order), retaining its
resume cursor so parked older work cannot starve disjoint younger work. Fix/rebase,
automatic fix retries, continuation and update steps wait behind older open bot PRs with overlapping paths;
disjoint PRs can proceed. A merge step does not wait: a ready head lands, and
the older PR rebases onto it, which is cheaper than the reverse when the older
one cannot land yet. The existing merge-queue overlap check also applies.
The approved-first phase uses the same policy. Repository censuses and older-PR
paths are read once and shared across these phases. Unread path coverage is
conservative. The older-PR scan considers at most 100
older PRs, within the poll's shared request/time budget; further older work holds
the step. An older PR parked on a person does not hold younger work: one labelled
`hold` or `needs-human`, or whose newest poll marker is a stop still held by an
operator review request, or a draft whose newest poll marker is a stop even with
no label or review request left (it cannot merge, and only a person moves it).
It still counts toward the cap. Releasing the hold puts a non-draft back in the
order, and a stopped draft returns once it is ready or its newest poll marker is
not a stop; a stop marker that cannot be read counts as not parked.
This setting does not automatically close PRs or
grant more fix rounds. Explicit stage-4 `fixPlans` retain their existing policy.

Stacked multi-issue runs remain deferred until the stacked-output dependencies
in #750 and agentic-job#3438 are usable. This option does not synthesize stacks.

### Aged overlap recovery (observation only)

When several approved bot pull requests conflict with the base and the cap
holds their repairs behind one another, fixing them separately can spend
rounds without reducing the backlog. Set `overlapRecoveryHours: 72` at the
top level to diagnose this pattern (1–720 hours, absent means off). It needs
`openPrCap` and a persisted `state`; leave `changeSweepHours` off. Narrowed
walks skip unchanged PRs, so they cannot maintain the continuous full census
that cluster aging requires. The oldest repair can still run and a
ready head can still merge; path overlap by itself is not a deadlock.

The pass uses its existing complete cap census and whole PR decisions for
public own-space repositories that the pass follows explicitly; a repository
added only by `authored` is merge-free and never qualifies, so list each one
to watch under `follow`. It checks branch eligibility for repairs the cap
would otherwise skip only after the pass's ordinary forge work, using leftover
request and GraphQL budgets. A rate limit on those checks stops them and
leaves the observation incomplete, resetting its repository's ages, but does
not fail the pass; checks skipped for too little budget reset those ages too,
and are counted in an `overlap recovery: N scope check(s) deferred` line. A pass that merges or
queues any PR in a repository, or starts a run on one of its open PRs or on
any PR whose head branch a member shares (a `fixPlans` start through a paired
upstream PR, say), in any turn including operator-comment intake, resets that repository's ages rather than judging them on
evidence it has since outdated. It tracks connected groups of two to eight eligible PRs
against the same default-branch commit, with at least one actual cap wait on a
member whose paths overlap. Drafts, parked work,
active rounds and PRs without approval of the current head do not qualify; a
pending operator review parks a PR only with `assignHolds`, as in the poll.
Missing or truncated evidence defers the observation. The scan considers up to
100 open PRs per repository and retains at most 64 groups. Each age starts on
the first complete observation, not from a PR's creation or update time.
Membership or head/base changes, an incomplete observation, a pass that saves
state without reaching the census, or a gap of more than an hour reset the age. A preview can read but does not save this history.
Hosted callers that project state into a public artifact must preserve the
`overlap_recovery` map of digests and timestamps; it has no response bodies
and does not need the credential-scoped response cache. Tracker's current
`pass-state export` omits it, so setting the option there alone cannot age a
group across hosted runs.
Before rolling back to a binary that does not recognize `overlap_recovery`,
disable the option and remove that map from the saved state (or drop the state
cache). Disabling the option alone does not remove a previously saved map.

An aged group prints `overlap recovery for #N, #M held: caller must preserve
ordered commits when opening one checked replacement PR`. Tracker's dispatch
wrapper pins agentic-job v0.6.14, whose [new-PR handback makes one patch from
one commit](https://github.com/cgwalters-forge/agentic-job/blob/489c69d53cc23b989131952c9e3ca4d5add4e2b5/docs/safe-outputs.md#what-the-agent-does).
Its replacement-series output updates an existing PR branch, not a new PR.
The manually coordinated [#4312 rebuild](https://github.com/cgwalters-forge/agentic-job/issues/4312)
already landed as [#4313](https://github.com/cgwalters-forge/agentic-job/pull/4313/commits),
but grouped five source PRs into one commit. It is not evidence of a
commit-preserving new-PR handback.

Until dispatch can return one independently checked new PR containing the
ordered source commits and their original messages and trailers, this option
does not file recovery issues, dispatch work, waive overlap, or close PRs.
Future writes need a trusted recovery record binding the source heads and the
accepted replacement PR; a free-text `Supersedes #N` line is not authority.

## First-party bot drafts (GitHub)

Ordinary review starts only once a pull request is ready. Set
`pr.readyFirstPartyDrafts: true` to return unheld bot PRs opened as drafts with
no checkpoint to normal review in the caller's own space, on heads from the
bot's fork or `pr.headOwners`. The fix bounds and `ownerBranches` limit
repairs, not readiness. A PR deliberately converted
to draft stays draft, regardless of who converted it. The standalone poll reads
`readyFirstPartyDrafts` at top level. The default is off.

Readiness only replaces the `needs-human` a clean no-checkpoint draft gets
without the option; checkpoint drafts keep their bounded continuation path and
failing checks their fix, rerun and rebase rounds. Unread checkpoint
evidence, unfinished or unverified hand-backs, unsuccessful, unidentified or
unreadable rounds, claims never recorded and holds cannot authorize readiness:
such a draft keeps that `needs-human`, which `pr.agentRecovery` may turn into a
triage dispatch as for any other. A running previous-head round or a fresh
claim is waited on. Midstream and `pr.noMerge` are
unchanged. Readiness uses the existing write cap and rechecks the draft and
its holds before writing. It does not remove holds, approve or merge the PR.

Caller: after previewing the updated pass, set `pr.readyFirstPartyDrafts` to
`true` in `cgwalters-forge/tracker`'s `.github/pass.json`.

## Quiet pull request waits (GitHub)

The concrete failure `pr.quietWaits` stops is the PR walk spending the
pass's requests reading, pass after pass, pull requests that nothing has
changed and only a person can move. On 2026-11-15 about 110 clean midstream
drafts (`wait: a midstream draft, waiting for promotion`) were read whole each
pass, and the walk left scheduling 4 requests (agent-board#1022). The option
is GitHub-only and on unless set to `false` (agent-board#1019).

With it, a whole read of a bot pull request that waits on the operator alone,
a promotion wait or a head whose approval the review withheld, at the head its
repository's listing (or `pr.actionFirst`'s) shows, is kept in the poll state
under `quiet_waits`. While the listing still shows that head and `updated_at`,
the next passes decide it from the listing alone, with the same line, wait and
step, and no request or share of their own. Anything else is read whole as
before, other waits on a person included: they depend on other pull requests
(one brought up to date or to land first), the configuration or a read that
failed, none of which moves the listing. A push, comment, review or label
moves `updated_at`. What the listing does not show waits at most four hours,
when each entry is read whole again: a base that moved under a draft so that
it conflicts, or checks rerun red at its head, start their rebase or fix round
up to four hours later than the next pass, and a review job rerun past a
withheld approval is seen as late. That is the cost of the option.
The walk says how many it decided so (`pull requests: quietWaits decided N
unchanged pull request(s) waiting on the operator from their listings`).

The state keeps at most 1,000 entries, validated on load; they hold no text,
only the head, times and which of the two waits. A pass with the option set
to `false`, or with another configuration or fetch context, drops them. The
state file is already trusted (see
[persisting conditional responses](#persisting-conditional-responses)); a
forged entry could only repeat one of these waits, which takes no step. Only
an applying pass writes the state, so a preview decides from what the last
applying pass kept. A binary older than this one refuses a state file with
`quiet_waits`; set `pr.quietWaits: false` to stop writing them, or delete the
file to roll back. Without a `state` setting nothing is kept between passes,
so the option decides nothing.

## Lean reads (GitHub)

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
  the [per-repository work](#per-repository-work) mark each such hold
  `"carried": true` with `"reused": "hold"` (the
  cooldown as read) or `"reused": "plan"` (the accepted plan as read, the
  open pull request count this pass's).
- Stage 4 names the repositories at the cap (`open-pr-cap: at the cap:
  OWNER/REPO 7/6, ...`).

The state keeps at most 2,000 entries, validated on load. A cooldown's entry
keeps its reason, at most 1,000 bytes; an open-pr-cap entry keeps the
repository whose count is asked again. The state file is already trusted (see
[persisting conditional responses](#persisting-conditional-responses)); a
forged entry can only hold a candidate, for at most four hours and only while
the board shows the facts it names, never start one. A pass without the option,
or with another configuration or token, drops them. A binary older than this
one refuses a state file with `carried_holds`; set `leanReads: false` or
delete the file to roll back. Without `state` nothing is carried. The pass
keeps a separate configuration digest for `carried_holds` and `quiet_waits`:
a policy change drops those decisions without invalidating fetched responses.
Both digests travel in the opaque `response_scope` field, so an older binary
can still read the state and starts with cold reads.

## GraphQL item reuse (GitHub)

Repeated item reads can exhaust the request budget before scheduling reaches
ready work. `reuseGraphqlItems` saves selected discovery reads (issue body
plans and item kind checks) when a listing read in this
pass reports the same node ID and `updatedAt`, plus the same head OID for a
PR, and that `updatedAt` is over five minutes older than the pass clock when
the saved read was made: `updatedAt` has whole seconds, so an edit in the
read's own second would not change it, and the runner's clock may be up to
that far ahead of GitHub's. It is off by default and needs `state`
and an authenticated cache scope.
An issues listing that includes a PR but omits its head OID cannot establish
reuse by itself; it need not erase an earlier current-pass head observation
when it reports the same node ID and `updatedAt`. Missing or different evidence
means a live read. A write attempt makes older
listing observations unusable, even when the write fails. Start/recovery and
pre-write rechecks stay live; PR eligibility, reviews, mergeability and
checks aren't reused. A change not yet reflected by a listing can still
affect discovery until a later read sees it, but a reused body showing no
plan is read again live, so a body plan added since is not outranked by a
triage plan comment.

`listed N/M item reads` counts discovery reads with usable current-pass listing
evidence out of those that tried the GraphQL cache, even if the saved body was
missing or its version did not match.

The responses share the [existing state bounds](poll.md#disposable-rest-responses-partial-794).
The pass's `cache:` summary line reports `GraphQL reuses` separately from REST
validator hits and 304s.
Changing `reuseGraphqlItems` starts with a cold cache because it changes the
item representation. Unrelated config edits keep the response cache.

## Local GitHub credentials

`pass --config FILE` uses the first nonempty token from `GH_TOKEN`, then
`GITHUB_TOKEN`, then `gh auth token --hostname github.com`. Install `gh` and log
in to github.com first to use the last fallback. An explicit environment token
is never replaced because a forge request fails. `DISPATCH_TOKEN`, when set,
still overrides the pass token for starts; otherwise starts use the pass token.
The fallback does not export credentials or change other commands' token lookup.
`--check-config` uses it only when repository sources require live resolution;
ordinary config checks and unseeded `--replay` remain credential-free.

The explicit hostname prevents a `GH_HOST` enterprise login's credential from
being sent to this client's github.com API. Helper output and errors are never
printed. Preview remains the default; `--apply` still checks the configured bot's
identity and requires the existing local caps outside Actions. Caller configs
and reviewed bounds files still come from a trusted checkout; fetching them
without a checkout is not implemented yet.

## PAT expiry and manual rotation

The concrete failure is a PAT silently expiring and stopping the caller's external
actions. `holds.patExpiry` opts into a credential-health projection; it is off
unless configured and requires `holds.needsYou` on GitHub:

```json
"patExpiry": {
  "repository": "cgwalters-forge/tracker",
  "secret": "CGWALTERS_BOT_PAT"
}
```

Place this object inside the existing `holds` object. The repository and secret
name identify the **manual update destination**, not a token to fetch. The pass
observes its own API credential, never `DISPATCH_TOKEN` or an unrelated stored
secret. Only enable it where that credential is the PAT being rotated. In
particular, an Octo STS installation token's expiry is not the bot PAT's expiry;
a future split read/write client must observe the PAT client's responses.

The shared GitHub client records the `github-authentication-token-expiration`
header from its first response, including an absent or invalid header. Both REST
and GraphQL paths use it, including conditional responses. Parsing accepts GitHub's
`YYYY-MM-DD HH:MM:SS UTC` and RFC 3339 timestamps, with a 64-byte parsing bound.
No probe or secret read is added. Missing/invalid headers publish an unknown
expiry, not an assertion that the credential never expires. API authentication
failures still fail normally: an already expired credential cannot reliably
publish its own warning.

The holds status payload gains `pat_expiry` with `expires_at` (RFC 3339 or null),
`threshold_days`, `repository`, `secret` and `settings_url`. At fewer than 30 days,
then at 7 days and 1 day, needs-you contains one `operator-action` card from source
`pat-expiry`. Its key and semantic identity include the expiry and threshold:
repeated passes retain that one card and its age, rather than append reminders.
Each threshold replaces the previous card. Rotation to a later expiry clears it;
an expired token stays at the 1-day urgency if it can still report. The usual
holds publication write/request/size limits apply, including preview's no-write
behavior and hourly confirmation. There is no unbounded reminder ledger.

The recommendation links to <https://github.com/settings/personal-access-tokens>
and says to log in as the bot, mint a replacement, then run:

```sh
gh secret set CGWALTERS_BOT_PAT -R cgwalters-forge/tracker
```

`gh` reads the replacement from stdin; do not put the token in a command argument,
issue, pass config or recording. The request descriptor's `rotate-token` action
is unsupported for automation: this is an operator action, **not** an executable
operator-action proposal or permission to read/write secrets. Secret names are
limited to 100 uppercase ASCII letters, digits and underscores (no leading digit)
to keep the copyable command shell-inert. No credential or mutation authority is
introduced. Recordings retain only the parsed expiry, never the header or token.

Prefer a **fine-grained PAT with a 60-day lifetime**, restricted to the resource
owner and selected repositories still needing it, where GitHub supports those
external operations. Do not assume a fine-grained token can act across unrelated
owners or on public repositories where the bot is only an outside collaborator;
verify the remaining upstream operations before replacing the current token.
The exact post-cutover permission list is not available in this checkout:
[tracker#1679](https://github.com/cgwalters-forge/tracker/issues/1679) is producing
that inventory. Do not substitute the pass's current broad in-org permissions
for the retained external PAT's scopes. Final scope documentation remains blocked
on that inventory.

Caller activation: `cgwalters-forge/tracker`, `.github/pass.json`, set
`holds.patExpiry` to the object above, retaining `holds.needsYou: true`, only while
the pass credential is `CGWALTERS_BOT_PAT`. The external control app in
`cgwalters-forge/review`, `src/github/holds.ts`, must parse `pat_expiry` and render
its `expires_at` (null as unknown) in status, and render `pat-expiry` cards as
manual rotation actions, not proposal application. That consumer is not in this
repository; its actual rendering and the final permission inventory remain
acceptance work for agent-board#998.

## Review setup diagnostic

The concrete failure this check catches is a dispatch target whose review wrapper
cannot start or post because its required Actions variables were never provisioned.
`agent-board test review-setup --config .github/pass.json` is an explicit, read-only
config test; normal passes do not run it or need Variables access. Run it from a
trusted checkout with a separate token that can read Actions workflows and Variables
in every `workRepositories` target (`GH_TOKEN`, falling back to `GITHUB_TOKEN`).
It uses `pr.reviewWorkflow` to identify the wrapper (`dispatch.yml` for targets in
`pr.reviewDispatchRepositories`), not issue text or workflow contents, and checks
each distinct target once. Repositories without that workflow
are reported as not applicable. A disabled workflow fails the check.

For targets with that workflow, `INFERENCE_URL`, `INFERENCE_AUDIENCE`, `AGENT_RUNNER`
and `AGENT_REAL_REVIEWS` must be nonempty; the last must be exactly `true`.
Repository variables override organization variables shared with that repository.
Values and raw API errors are never printed, and no inference address is compiled
in or contacted. This checks provisioning, not reachability, runner availability,
environment-level variables, wrapper contents or permission to post reviews.

The command refuses more than 50 distinct targets before token lookup. It reads
one workflow page (100 entries) and at most two variable pages (30 entries each)
per target, at most 150 logical GETs, with the shared transport's bounded retries.
Incomplete, malformed, denied and missing API responses fail as unverified, never
as successful setup. New reads stop after 120 seconds (an in-progress read may
finish later); remaining targets are reported unverified. All targets get a line,
and any failed target makes the command exit nonzero. It creates no forge comments,
dispatches or local state. Adoption in tracker's trusted config-test workflow with
a Variables-read token is separate from merging this command.

## GitHub operator-direction intake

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
error. Search/API denial is a pass failure, not an empty inbox. The standalone poll's optional [`notifications` source](poll.md)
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

To move dispatch **within the same owner** without losing tracking receipts,
first pin `trackingRepo` to the old issue host, then change `dispatchRepo` in a
later change. A bare tracking issue number resolves only in the current
tracker. This is not a receipt migration across owners: changing the own-space
boundary can switch claim lookup between the source thread and the tracking
issue and cause an already handled request to run again. Run URLs, own-space
membership and leases still follow `dispatchRepo`, as does the
[standalone poll](poll.md), which has no such setting.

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
to 20 threads, and retried at the start of each pass until it is done. Waiting
retries share at most half the remaining request budget, with history reads divided
equally among the waiting threads not yet retried, so one that needs less leaves
the rest to those after it; incomplete histories remain waiting without admitting
partial direction, leaving requests for discovery and other retries. A newly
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

## Followed issue intake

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

In work repositories, enrolled issues opened by the operator or the bot enter
normal scheduling, even outside the `triage.scope: epics` scope. Issues opened
by anyone else are enrolled for the operator to see but stay visitors, never
triaged: a triage runs as the bot, whose plans the writer checks accept.
Its brief asks it to name the best-fitting live epic for the operator to attach
the issue to, or to propose one. Epic plans' `attach_sub_issue` stays off: it
would let any plan the bot posts make some other issue, a stranger's included,
a candidate child. Existing dispatch records prevent duplicate initial triage,
and per-item triage stays where repository sessions are configured
([sessions](sessions.md)). Existing holds, WIP, pool pacing, scan bounds, focus and dispatch
caps still apply; intake cannot promise a start while those gates hold it.
Followed repositories outside `workRepositories` can be enrolled, but this does
not grant permission to start work there.

Caller activation: in `cgwalters-forge/tracker`, `.github/pass.json`, set
`issueIntake` to `true` after updating the agent-board revision. No deployed
configuration is changed here.

## Action-first pull requests (GitHub)

The concrete failure this prevents is spending the PR stage's share on upstream
reads and draft continuations before discovering an approved own-space PR.
`pr.actionFirst: true` is off by default. In a pass it first searches approved,
non-draft, unheld open PRs in the dispatch owner's and bot's space, then takes
fresh decisions on hits in the trusted followed set. This turn comes before
operator intake, authored discovery and activity reads, after resolving midstream
policy. Scheduling reserves cannot defer it: it gets up to 256 requests within
the global request, time and rate limits, retaining the write reserve and the
32-request decision margin. One complete search page (at most 100 results) is
required; incomplete, truncated or malformed results fail explicitly. Search
does not grant author admission or override `noMerge`, holds, current-head
approval, check, fix-round, pacing or dispatch/write caps. Conflicting and red
approved PRs are included, not just mergeable ones. Decisions already taken in
this turn are not repeated by the later walk. This may leave less capacity for
intake and scheduling; it cannot guarantee all actions when a global bound,
cap or policy gate holds them.

An approved auto-merge PR behind its base is not left waiting for GitHub to
refresh it: this turn updates its branch, preferring a rebase where repository
settings allow it, otherwise using `PUT .../update-branch`. Both requests bind
the update to the observed head. At most one branch per repository is updated
per pass, including the later walk; preview reserves the same slot without
writing. Fresh approval, admission, holds, green checks and write caps still
apply. A conflicting (`DIRTY`) auto-merge PR enters the existing bounded fix/rebase
round path rather than being skipped. Clean auto-merge and merge-queued PRs
remain GitHub's to finish. The summary includes `updated N behind auto-merge PR(s)`
(would-update steps in preview). This uses `pr.actionFirst`, not a new setting.

The ordinary walk then screens admitted own-space repositories. Discovery makes one
GraphQL listing per repository, at most 50 repositories and 100 open PRs each,
inside the existing request/time budget. A missing, malformed or incomplete
listing defers that repository, never authorizes an action from partial facts.
Discovery stops before spending the 32-request decision margin; discovered
candidates still run, and unlisted repositories resume on a later applying pass.
The saved `action_first_cursor` rotates discovery independently of the
`share_cursor` decision cut, so neither deferred listings nor priority
candidates can reset the other's progress. Preview advances neither cursor.
If neither cursor is carried and there is more than one repository, both walks
start at a repository chosen by the pass clock. The walk and the red-check turn
spread their ten-minute slots across the available starts without relying on
consecutive slots. A saved cursor takes precedence for the walk and resumes
from the actual cut. The pass logs the clock-selected repository.

Approved, non-draft, mergeable candidates run first across those repositories,
rotating from the saved share cursor within this class. Already queued/auto-merge
heads, `hold` and `noMerge` are not prioritized. Approval in this cheap screen is only
an ordering hint: each candidate takes the existing fresh head, review, check,
hold, operator-approval and admission checks before merging or enqueuing. Then
the remaining own-space PRs take their normal decisions (fix rounds and
continuations included), resuming at the saved cursor. The repository envelope,
dispatch/write caps and the stage's 32-request action margin still apply.

Upstream follow-up comes last and is read-only in this mode, including on the
bot's own upstream PRs: at most two repository listings (200 PRs), printing
candidate summaries but taking no rounds, review starts, markers or merges.
Unread upstream repositories remain undecided. When own-space work finishes,
the share cursor rotates upstream reads; preview never advances it.
The summary is `pull requests: merged/enqueued N, fix rounds N, continuations N,
upstream reads N`. Action counts are taken steps, or would-take steps in preview;
upstream reads count the bot's PR summaries, not HTTP requests. Review-run WIP
accounting retains its existing independent census and bounds.

The approved turn does not need the caller to relax scheduling reserves.
For more capacity for the remaining ordinary walk, in `cgwalters-forge/tracker`, file
`.github/pass.json`, set `pr.actionFirst` to `true`, `reserveScheduling` to
`false` and remove the obsolete `scan` object. With `requestShare` enabled,
stages share the derived budget without the default stage shares;
`reserveScheduling` keeps its shares of it.
No deployed config is changed here.

### Red-check turn (GitHub)

A bot PR with failed CI can repeatedly miss the ordinary walk when earlier
repositories spend its request share. Set `pr.redChecks` to `{}` to opt in to
a turn before the walk. It searches the configured bot's open PRs for
`status:failure`, then `status:pending` (one page of at most 100 results each).
It rotates the returned candidates by clock and stops admitting decisions within
half the remaining request share (up to 192 requests). A decision's reads stop
at that floor; once it writes, such as posting a claim, it finishes under the
normal pass bounds. It logs skips and
incomplete search coverage. It considers only followed,
admitted own-space PRs; fresh checks and round markers decide whether a hit
needs attention. It does not override holds, fix-round limits, dispatch caps,
or request and time bounds, so a hit is not a guarantee of a dispatch.

With the option enabled, a pending check with a recorded start, or a pending
commit status with a recorded creation time, is treated as failed once it is
older than six hours. Use `pr.redChecks: {"pendingHours": 12}` to change the
threshold (1–168 hours). A check with no timestamp or a required context that
has not reported at all still waits; the age of the PR alone does not prove the
check is stuck. A fix can push a new head before its run ends, so neither the
turn nor such a timeout starts another fix while the marker's run is still in
flight, or, for a dispatch without a run id, within the fix-run timeout of the
marker's time. Before acting on failed or overdue checks, the poll re-reads the
PR and its checks; if the head or failure evidence has changed, it leaves the
decision to a later pass.

### Changes-requested review turn (GitHub)

Set `pr.reviewTurn` to `{}` to give the bot's PRs with a fresh formal change
request a turn before the ordinary walk. It is off by default. After any
approved and red-check turns, the poll searches `review:changes_requested`
on one page of at most 100 results. Only followed, admitted own-space PRs
enter the turn. It rotates them by the pass clock so persistent search hits
cannot always take the first slots, and reserves at least half the remaining
request share for the walk (up to 192 requests for the turn). A claimed
round finishes under the normal pass bounds.

Search is only an ordering hint. The latest eligible formal review must
request changes on the current head, and the poll reads it again before
writing. The existing round ledger, holds, fix scope, pacing and dispatch
caps still apply. The turn starts only ordinary fix rounds; skipped PRs
remain eligible for the ordinary walk under its existing rules.

The hosted client gives the PR walk the pass's remaining read share, after the approved
turn, intake and discovery, rather than the standalone poll's 500-request ceiling.
It leaves the decision margin before starting another PR. Exhaustion during a
read also defers that PR: the share cursor names the first unfinished decision,
and the next applying walk starts there. This is logged as a deferral, not an
operation error; genuine API and validation errors still fail. The early approved
own-space turn retains its priority and existing bounds. No new setting is needed.
Already claimed operations and the review-run census can finish beyond the read
share, within the pass's global bounds, without a second stage-local ceiling.

The original preview on 2026-11-12 against tracker's config (main
`777e84db3923f08b8bc8dbe36c5004b035a6c0e0`), with `pr.actionFirst: true`,
`reserveScheduling: false`, `scan.reserve: true`, a three-candidate scan cap and
no saved state, proposed merges for agent-board#901 and tracker#1553/#1554 before
the draft walk stopped: `pull requests: merged/enqueued 3, fix rounds 2,
continuations 3, upstream reads 0`. It reached agentic-job, but could not
demonstrate a merge there: approved #3420's author was not followed, #3260's
checkpoint required continuation, and the other approved PRs were drafts.
The preview exited 1 because this run cannot read the private bot-ops usage
and holds issue (404); it made no forge writes. With only `pr.actionFirst`
changed, the original reserve settings stopped before the walk. Offline
coverage without scan caps merges both approved PRs in repository 25 of 30
before an eligible draft continuation in one applying pass, with upstream
traffic and a saved upstream cursor. Repeated applying walks cover discovery
deferral and persistent priority false positives. Forgejo
refuses `pr.actionFirst`.

For #903, the unchanged live tracker config still had `reserveScheduling: true`
and `scan: {candidateRequests: 8, candidates: 30, reserve: true}`. Its preview
on 2026-11-12 reserved 739 requests after PRs and 500 after epics, explaining
why the old repository discovery could fall below its 32-request margin before
reaching an approved head. With the early search, that preview found and admitted
all **16** then-current matches (not the issue's earlier 17) before intake:
eight already had auto-merge enabled; actions#220 requested operator review;
actions#245/#246/#247 lacked a current-head approval; agentic-job#3420 and
atomic-linux-sandbox#3 were red but outside fix-author admission; tracker#1502
proposed a rebase and tracker#1543 a fix. No forge writes were made. The preview
exited 1 because private bot-ops usage/holds reads returned 404, so live pacing
and dispatch admission remain unverified. The offline regression merges 17
approved heads in one applying pass with those scheduling-reserve settings.

## Largest-headroom pool routing

The concrete failure this prevents is repeatedly loading one allowed account
while another has substantially more pace allowance left. `poolHeadroom: true`
opts GitHub passes into largest-headroom routing; it is off by default. Existing
`planPools`, `triagePools` and `pr.fixPools` become allowlists, not preferences.
Each start chooses the eligible pool with the largest allowed share minus used
share, breaking ties by pool name. Held, unreadable and nonpositive-headroom
pools are skipped, even when burst would otherwise admit them. Explicit plan,
toil, continuation and rerun pools remain restricted to their named account;
`mix` remains an explicit variant override for matching hard items.

One start reserves **one percentage point** on its account for the rest of this
pass, including preview starts and mixed variants on their parent account.
This is an estimate, not measured run cost or extra allowance; the next pass
reads actual usage again. It prevents a pass from repeatedly choosing by an
unchanged snapshot. The log explains each start, for example
`pool: openai (headroom 51%) over claude (12%)`; an explicit pool or mix override
is labelled as such. No additional network reads, durable state or authorization
are introduced. Existing request/time, WIP, dispatch and write bounds still
apply. Forgejo refuses the setting.

Caller activation: in `cgwalters-forge/tracker`, `.github/pass.json`, set
`poolHeadroom` to `true`. No deployed caller configuration is changed here.

## Hard-item pool mixing

The concrete risk is a model variant bypassing its shared account's pace.
On GitHub, `mix` is off by default and opts hard-item starts into sampling:

```json
"mix": {
  "fable": {"share": 0.25, "when": ["P0", "review:deep", "epic"]},
  "astra": {"share": 0.25, "when": ["P0", "review:deep", "epic"]}
}
```

Only these two variant names are supported: `fable` draws on `pools.claude`,
`astra` on `pools.openai`. Keep the variants out of pass `pools` and leave
their caller pools-file `auto` settings false. Shares must be positive and
sum to at most one; `when` is a nonempty OR of the listed selectors. `P0`
matches board Priority, `review:deep` and `epic` match complete issue labels,
and epic planning also matches `epic`. No title or body text is a selector.

After ordinary pool admission, one bounded random draw assigns each variant
its configured share of matching starts. A selected variant starts only if
its parent account has a fresh, unheld reading and strictly positive room
below pace (burst alone does not qualify). Otherwise the ordinary pool is
kept; shares are not redistributed. Missing entropy also keeps that pool.
This applies to stage 3 epic planning and stage 4 triage and unpinned job
plans, not PR follow-up, maintenance, revisits or an explicit plan pool.
Existing WIP, budget, lease and dispatch/write caps are unchanged; there are
no extra network reads. Forgejo refuses the option rather than ignoring it.

The generated plan, dispatch input, pass line, lease and caller run title
keep the variant name. Reruns keep that name and pace by its parent account.
Run conclusions remain in Actions alongside that title; the existing cost
reader records the run summary's actual `model` and `outcome` for later model
comparison, without a second outcome ledger. This change does not enable
cost publication or change artifact retention.

Caller activation is separate: in `cgwalters-forge/tracker`, file
`.github/pass.json`, set `mix` to the object above. The caller's `pools.json`
continues to resolve the variant models; no deployed configuration changes here.

## Living issue status (GitHub)

The concrete risk when replacing dispatch and apply comments is losing their
replay guards and starting the same work twice. `livingStatus` is an optional
**durable state file path**, off by default. With it, pass-owned job-plan
comments, dispatch notices and epic apply receipts share one bot-owned status
comment per issue. Its sections show the current plan's prose, the last dispatch
and run link, and the last apply's prose. Machine plans, confirmed actions and
fingerprints stay in that local ledger, not in the comment. A small hidden
state reference identifies the ledger revision; it contains no action lists or
closed-issue inventory. A missing or stale ledger causes refusal, not a fresh
start that could repeat a dispatch or apply.
Existing issue bodies, sub-issue links, labels and Project writes are unchanged.

The pass writes the ledger atomically and syncs it before sending each comment
write. Its existing protocol readers see the saved records, each linked to the
same public comment. A no-change pass sends no comment write; a new plan or
dispatch edits that comment. `writes saved by edit: N` counts comment POSTs
replaced by PATCHes, **not** API requests avoided: edits still consume the existing
write and request caps, and the normal overhead counts their actual HTTP methods.
Discovery uses the existing bounded comment scan. Failed public edits remain pending in the
ledger and are retried within the write/request caps after re-reading the issue's
bounded comment history to verify ownership; this never replays apply actions.
Public prose is limited to 2,000 characters per
section; the ledger is limited to 1,000 records, 1,000 known comment references
and 4 MiB and the comment to 60,000
bytes, and refuses further
growth rather than evict replay guards.

The first bot-authored marker comment determines the public id, not the cached id. Both
`<!-- agent-board-status -->` and the original versioned marker are recognized.
Old embedded-record comments are imported on the bounded GitHub scan, then edited
to remove the full records. Later duplicates
are merged into the first before being minimized, within the existing request and
write caps. Their last validated references remain in the ledger so a minimized
duplicate cannot block discovery after the authoritative comment advances.
Foreign or unknown editors still cause refusal: this prevents someone
else's edits from becoming trusted machine records. Legacy prose-only comments
keep their sections, but machine records lost before this format cannot be recovered.
Keep applying passes serialized (discovery and POST are not atomic), and retain
and back up the ledger across runs. After migration GitHub cannot recover lost
machine state: restore the durable file before continuing. Failed public edits
can be retried without replaying apply actions. State paths may not be symlinks and
their canonical destinations must differ. Standalone dispatch
and epic apply refuse a living-status issue without its configured pass. Do not
turn the option off on an issue that has adopted it.

### Historical comment cleanup

The concrete threat is hiding the only dispatch/apply replay evidence, or hiding
a human's or foreign editor's words as though they were obsolete bot protocol.
`cleanupHistory: true` is a separate, default-off GitHub option and requires
`livingStatus`. It only cleans issues whose authoritative status was discovered
in the pass's existing bounded comment reads; it does not launch a history sweep.
Preview lists `would minimize OUTDATED` candidates without changing the forge or
the ledger.

After a complete history read, authenticated bot-owned, self-contained dispatch
records, fenced epic-apply receipts and valid job plans are copied verbatim into
the ledger, with their original URLs and timestamps. This preserves logical plan
identities and full replay guards, not just the last displayed prose. Missing edit
facts, unknown/foreign editors, mixed protocols and unrecognized or malformed
records are not admitted. Historical job plans need a strictly newer trusted plan;
ambiguous plan evidence holds plan cleanup. The current plan and authoritative
status are never minimized.

Legacy split epic applies are eligible only for a complete `Applied.` receipt
with a timestamped plan identity and completion line, followed in comment order
by exactly one separate fingerprint with that same completion line. The ledger
keeps both original comments and their provenance, not a converted receipt. Both
must independently be authored by the bot and either explicitly unedited or last
edited by the bot. Supported action lines are issue creation, comment POST, issue
PATCH, link, enrollment, Priority, and already-closed confirmations. The
fingerprint must be a sorted, unique list of lowercase issue references and
`OPEN`/`CLOSED` states. Its completion line can stand alone or repeat the receipt's
exact action log. Bare/in-flight claims, stopped applies, competing claims or
matches, unmatched fingerprints, mixed or malformed content, and human or
unverified edits are not cleaned up. A competing claim can be another live
comment or a receipt kept only in the ledger. An unreadable claim by the operator
or bot holds the issue's pairs, just as it holds apply replay. Other authors'
comments do not compete. A split marker on any other record keeps that record
visible too. Epic-plan cleanup is deferred.

When the latest apply is a split receipt, the public status shows its completion
and action lines under **Last apply**. If the action log does not fit, the status
notes that it was shortened and links to the full original receipt.

GitHub still returns minimized comments to receipt readers. The reader keeps the
sources in their original order, without adding a second copy from the ledger.
On a later complete scan, if either archived source is missing or changed after a
confirmed public status covered the import, the pass refuses that history rather
than dropping the claim or reviving a superseded fingerprint. This also holds if
publication was interrupted after it was attempted. Restore or inspect the
original evidence before applying on the issue again. An import for which no
status write was attempted is dropped and judged again from its sources.
If only the status is missing and the archived sources still match, the pass can
recreate the status; no further minimization occurs without publication.
A new competing comment does not invalidate unchanged sources for readers, but
does hold further minimization of the pair.

Cleanup waits until the ledger is synced and its authoritative public status edit
is confirmed. Each candidate is re-read with its ownership, editor, body and
identity facts before reversible **OUTDATED** minimization. For split receipts,
that final read checks both sources and the authoritative status together.
Uniqueness is checked on the preceding bounded history scan; a concurrent
comment can arrive after it. GitHub does not offer a conditional minimization,
so the reads and mutation are not atomic. Nothing is deleted.
The existing request/time limits and write caps include publication, failed writes
and minimizations. Ledger limits refuse growth rather than evicting replay guards;
incomplete pagination holds cleanup. Interrupted publication or minimization can
be retried; already-minimized comments consume no further writes. Keep the ledger
backed up and applying passes serialized, as for living status itself.
Confirmed minimizations are retained within the ledger's 1,000-ID bound so a
completed prefix cannot spend every later pass's read budget; a comment manually
restored afterward stays restored. A recovered receipt's newer durable revision
takes precedence over its unchanged historical source, which then stays visible
unless exact coverage can be confirmed again.

Caller follow-up in `cgwalters-forge/tracker`, `.github/pass.json`: retain the
durable `livingStatus` path and set `cleanupHistory` to `true` only after adopting
this revision and reviewing preview candidates. No caller configuration,
credentials, permissions or agent-output mutation authority is changed here.

Agent-board#880 remains open for caller activation, the conservative exclusions
above, and agentic-job/agenthome run-findings and verdict integration. This does
not change agentic-job run hand-backs or publish findings/triage verdicts into the
status. Forgejo refuses both options. Caller activation for living status:
`cgwalters-forge/tracker`, `.github/pass.json`, set `livingStatus` to
`.state/living-status.json`; applying passes must still be serialized.

The supervisor's public epic-health census reports an explicit warning for these
issues: it cannot infer machine progress from prose without the pass's ledger.

### Observed issue pull requests

With `livingStatus` configured, stage 4 records each considered issue's linked
PRs in that same durable ledger and shows their URLs and observed open, closed
or merged state in its status comment. Discovery combines closing references,
GitHub's cross-reference timeline (including `Part of`, `Fixes` and ordinary
PR-body mentions) and the open upstream PR from verified promotion handoff
evidence. Links are sorted and deduplicated. This is an observation, not a
pushability claim: a visitor's mention must not become authority to stop work or
write a branch. Existing scheduling and promotion guards remain unchanged.

This uses the existing off-by-default `livingStatus` setting, not another switch.
Only issues reached by scheduling are refreshed, after all scheduling decisions
and starts, so optional discovery cannot spend their read capacity. WIP, pacing
and scan bounds may defer others. Each observation reads at most
three timeline pages of 100 events within the pass's existing request/time
budget. Missing, malformed or incomplete reads leave a warning without
replacing its last complete inventory. Tracking failures are warnings, not new
scheduling holds: visitor-controlled history cannot veto an authorized start.
Cross-repository links are published only after a bounded metadata read confirms
the repository is public; private sources are omitted, and missing visibility
evidence keeps the prior inventory. These reads share the same pass budget and
are made once per distinct linked repository in an observation.
The ledger permits at most 400 PRs per
issue, 1,000 issue entries and its existing 4 MiB total; the public comment
keeps its existing 60,000-byte cap. Tracking edits and tracking-only status
creation use the existing ownership recheck and write caps. Preview reads the
links but does not update the inventory or public comment.

This is the tracking-first slice of agent-board#961. It does not dispatch onto
these PRs or grant new write access. Read/write attachments, direct continuation
of an upstream PR through its fork head, and a checked run-output protocol for
registering an otherwise undiscoverable PR remain follow-ups to agentic-job#3692.
The inventory includes a verified open upstream promotion target, but does not
yet persist the promotion's fork-to-upstream relationship as a separate edge.
Caller: `cgwalters-forge/tracker`, `.github/pass.json`, `livingStatus` =
`.state/living-status.json`, with the same durable storage and serialization
requirements as above.

## Midstream issue migration

The threat is moving an issue out from under a job or retargeting it from
untrusted issue prose. `agent-board migrate midstream-issues` is a standalone
maintenance command, **not** a pass stage. Nothing invokes it automatically.
It previews by default against the caller's existing pass configuration:

```sh
agent-board migrate midstream-issues --config .github/pass.json --max 10
```

Only the currently topic-admitted midstream forks are possible destinations.
The existing organization resolver is reused; issue text cannot enroll a fork.
Open issues in `dispatchRepo` must have exactly one item on the configured
project. Whole `Target:`/`repo:` lines, `target:` labels, the accepted plan's
`repo`/`target_repo`, and a known fork's title prefix contribute evidence.
Unknown or conflicting evidence holds, rather than giving one source precedence.
The `target:` label key is ASCII case-insensitive, like the body-line keys:
`TARGET:ostree` must not be ignored in favor of a conflicting `bootc:` title.
Unknown or empty targets still hold, including with a case-variant label key.
Epics, infrastructure/harness labels, operator decisions and the configured
operator-ask exclusions hold. No prose/model classification is used.
An unlabeled parent can otherwise look like ordinary single-project work and
be moved out of tracker. To prevent that, any issue with sub-issues also holds,
including parents whose children are all closed. The existing source snapshot
reads only `subIssues(first:1).totalCount`, not child bodies or extra pages;
missing, null or invalid counts hold rather than implying a leaf. Apply rechecks
this evidence before recording transfer intent. A leaf with its own parent
remains eligible, subject to the other checks and parent-link preservation.
An epic awaiting its first child can also lack labels: an `agent-board-epic-plan`
fence in the body or a comment weighed by the accepted-writer rules holds it in
tracker, even if the fenced JSON is malformed. Untrusted comment authors do not
gain a migration veto. This uses the existing body/comment reads and is rechecked
during apply preflight, before transfer intent is saved.

Each line identifies the source, destination (or `unresolved`), upstream
association and refusal cause. Only `Upstream: #N` is accepted, using #949's
parser and the validated fork parent for its repository. One distinct issue URL
under that parent can supply a missing association; conflicting references hold.
Repository names in those URLs are matched case-insensitively, as on GitHub:
changing an owner's or repository's letter case cannot hide a missing association,
conflict or malformed issue number. Other repositories do not supply associations.
When only a URL supplies the association, preview holds with the `Upstream: #N`
line the maintenance operator must add before retrying. The command never
rewrites issue bodies: GitHub does not document a conditional issue-body update
that protects concurrent human edits. It never emits the old qualified
`Upstream: OWNER/REPO#N` syntax.
Disabled issues, archived destinations, inaccessible repositories and incomplete
metadata hold; this command never enables issues or changes repository settings.
Partial GraphQL errors in the project issue listing stop the whole command, even
when other items on that page are readable. Otherwise an incomplete inventory
could look like a complete preview or permit transfers from a partial apply list.
Every page must succeed before candidate previews, journal saves or transfers;
the existing 20-page and shared request limits still bound discovery.
Null, redacted or unknown item content and unreadable issue states also stop
discovery: they cannot prove that an entry is unrelated to the migration.
Readable pull requests, draft issues, closed issues and issues outside tracker
remain non-candidates. This uses the same listing, without additional requests.

Apply is an explicit operator maintenance operation, using the configured bot
identity and a durable journal outside version control:

```sh
agent-board migrate midstream-issues --config .github/pass.json --apply --max 1 --state /path/to/migration.json
```

`--max` must be positive; preview defaults to one. Each transfer is one existing
write-cap step. The entire
command shares the pass's 650-request/15-minute envelope. Source content,
accepted plan, admission and destination metadata are rechecked before writing.
Any open PR or active Actions run in the source, destination or upstream parent
holds all work for that repository. Open closing-reference or cross-referenced
PRs in any repository also hold; incomplete reference reads fail closed.
Accepted comment plans and any body plan fence hold: moving them alone would
leave scheduler identity checks stale. Body fences hold even with `bodyPlans`
disabled. There is no automatic plan rewrite or exemption for finished plans.
Regression tests introduce an accepted comment plan between discovery and the
apply reread: even a plan for the same fork stops before saving transfer intent;
a conflicting target or wrong issue identity also stops without a mutation.
Run during a maintenance window with dispatch paused;
these checks are not a distributed lock against another controller starting work.

For a planned issue, the maintenance operator must first retain the old plan and
its dispatch history for reference outside executable plan fences, then retire
all accepted source comment plan fences and any body plan fence using their
authors' normal editing process. Preserve a structured target on the issue before removing its only
routing evidence. Preview again; do not clear a hold by changing admission or
discarding the journal. After a verified transfer, use the journal's canonical
repository and new issue number to review and post a replacement plan under the
[job-plan contract](job-plans.md), omitting a now-redundant `target_repo`. Keep
dispatch paused until that plan and the retained board/Priority/parent state have
been checked. This handoff is manual; the migration neither edits plan comments
nor posts new ones.

GitHub issue transfer preserves comments and redirects; no copy-and-close path
exists. The stable issue node, exact board item/project identity, Priority value,
parent, labels, assignees, milestone and issue content are verified afterward. Destination
labels must contain every source label by name, and a source milestone must
match a destination milestone's title and due date; missing or incomplete
metadata holds before transfer. Apply rereads destination identity, parent,
topic admission, archive state and issue availability before recording intent:
an initially eligible fork is not sufficient if its metadata changes during
preflight. Regression tests change those facts between discovery and revalidation
and require no transfer or pending receipt. These reads are not an atomic GitHub
transaction; a change after the final read remains a race. This follows GitHub's
[transfer retention rules](https://docs.github.com/en/issues/tracking-your-work-with-issues/administering-issues/transferring-an-issue-to-another-repository).
Losing assignment during transfer must not silently turn owned work into unowned
work. The existing snapshot reads at most 100 assignee IDs and requires a complete
connection; missing or incomplete evidence holds. Stable user IDs are compared as
a set before transfer and afterward, so ordering and login renames do not matter.
Changed assignments during preflight stop before intent; changed or unreadable
assignments afterward leave the intent pending and stop further transfers.
To avoid transferring an issue that would lose its owners, the existing destination
metadata query also reads up to 100 assignable user IDs for assigned issues.
Every source assignee must be eligible; missing, malformed or truncated eligibility
evidence holds. This is checked in preview and again before apply records intent,
without an extra request or pagination. Unassigned issues skip this read. A fork
with more than 100 assignable users conservatively holds assigned issues until a
future bounded lookup supports it. Eligibility can still change after preflight;
readback detects loss but does not automatically restore ownership. Investigate
and restore ownership before resuming after a failed preservation check.
Older journals without `before.assignees` are refused, not interpreted as empty
assignments. Retain those journals and reconcile their transfers manually using
the original ownership evidence; do not invent an empty set to bypass the check.
Priority evidence must distinguish an unset value from an unreadable field entry.
The bounded field-value read requires typed entries, readable single-select field
names and a complete Priority option ID/name when set. Missing evidence holds
before intent; unreadable readback or recovery leaves the receipt pending and
stops the batch rather than certifying preservation. Other field types are not
Priority and remain outside this preservation contract. The journal's Priority
representation is unchanged, so existing pending receipts can still reconcile.
Parent links are verified by stable issue node ID, not URL: a parent repository
rename must not strand an otherwise preserved transfer. The journal retains the
original parent object, and pending entries use the same identity comparison on
restart. A removed or different parent still stops verification, as does malformed
parent evidence (a non-null parent requires both an ID and URL). Preflight still
requires the complete source snapshot to be unchanged.
An issue closed after transfer must not strand a pending receipt and block the
remaining batch. Immediate readback and restart reconciliation therefore accept
either `OPEN` or `CLOSED`, while still verifying identity and every preservation
field above. Missing or unknown state remains an error. Source admission and its
last preflight recheck still require `OPEN`; closing an issue never authorizes a
new transfer. Recovery does not reopen issues or retry transfers, and preview
recognizes a closed destination without marking its journal entry complete.
The new URL/number is recorded
as the canonical identity, not assumed equal to the source number. Each
source or destination snapshot accepts owner/repository letter-case differences
between its GitHub issue URL and repository metadata. The HTTPS GitHub host,
`/issues/` path and exact issue number must still match; a different repository,
PR URL or suffixed number remains a hold. This avoids refusing an otherwise
preserved transfer solely because the URL spells the repository differently.
A pending
intent is synced before any forge write. A timeout is reconciled by node ID before
any further transfer; a confirmed transfer is not resent. Open or unreadable PR
references prevent starting a transfer, but do not prevent recognizing one that
already happened: post-transfer
verification and pending-intent recovery still require the original identity and
preservation evidence, not idle work. A PR opened after transfer must not strand
an otherwise preserved issue in recovery. No transfer is retried by this recovery.
Failed preservation or unresolved results stop the run, leaving its intent for
investigation. An unresolved
intent still at the source is **not** automatically retried: inspect GitHub and
resolve that entry before authorizing another attempt. Keep the journal for
retries; do not delete it to work around a hold. An exclusive local journal lock
prevents concurrent applies using the same state; a crashed run can leave a lock
which also requires inspection before removal.

The lock path replaces the journal's extension with `.migration-lock` (for example,
`migration.json` uses `migration.migration-lock`). A refused second apply leaves
the existing lock and journal untouched. Ordinary command errors release only
the lock that command acquired; preview does not acquire or remove an apply lock.
CLI regression tests cover these local failure paths and reject missing apply
bounds, zero caps and apply combined with recording/replay before configuration
or credential lookup. They do not establish live transfer readiness.

`--record FILE` captures a read-only preview; `--replay FILE` repeats it without
credentials. Both conflict with apply. Recordings contain issue/comment bodies:
review them before publishing. Synthetic failure tests cover timeouts, refusal,
stale sources, incomplete reads, cap exhaustion and changed destination numbers;
they do not prove GitHub preserves board state in a live transfer.
Upstream URL evidence must not silently truncate a malformed issue path to a
different issue number: `/issues/42oops`, `/issues/42/43` and encoded suffixes
hold even when `Upstream: #42` is present. Query strings and fragments directly
after the number, trailing prose punctuation, Markdown link destinations and
angle-bracket autolinks remain accepted. Bare URLs wrapped in emphasis are
conservatively held; use a Markdown link or autolink instead. Correct malformed links before
retrying; preview and apply both hold without editing the body or recording
transfer intent.
Batch recovery tests restart from the bytes accepted by the journal save callback,
including a failed completion save after GitHub has already moved the issue. A
pending first transfer blocks the second candidate until preservation is verified;
reconciliation never resends the first transfer. Preview can report reconciliation
without saving it or transferring the next candidate. Apply saves the reconciled
canonical identity before advancing, and only new transfers consume `--max`.
If that reconciliation save fails, the command stops before the next transfer.
The regression matrix also rejects this save on two successive process restarts:
the durable pending bytes remain unchanged and no new transfer occurs until saving
succeeds. A `reconciled` output line reports readback, not proof that
the subsequent journal save succeeded; retain the journal and check the exit status.

Rollout remains blocked on operator-enabled fork issues where disabled,
admission of any missing work targets through the existing configuration process,
the manual plan handoff for planned issues, a maintenance window, and a controlled
transfer verifying real project/Priority/parent preservation. This change neither transfers live issues nor retires tracker
staging. The `target_repo` staging contract remains necessary for issues-off forks.
Part of [tracker#1599](https://github.com/cgwalters-forge/tracker/issues/1599).

## What is built

The GitHub pass implements the configuration below and stages 1 to 5, except
that the one rerun is the plain [`reruns`](#reruns) rather than one only of
infrastructure failures, and stage 2 still writes poll's claim
and marker comments in every followed repository, external ones included,
unless `pr.ownSpaceOnly` keeps every write out of them but those on the bot's
own pull requests ([the poll](poll.md)).
Stage 4b reports approved promotion candidates and their first held gate using
the standalone [`agent-board promote`](cli.md#agent-board-promote) evaluator.
It never publishes, even in an applying pass. Shared `promote` settings with
`midstream` discovery or legacy `promote.forks` hints enable these reads.
Publication requires both `origin=fork` and `bot-midstream` metadata and the
actual GitHub fork parent; the legacy map cannot authorize a destination.

For open issues in admitted `midstream` or `promote.forks` repositories,
the pass reads an optional whole `Upstream: #N` body line when scheduling
considers the candidate, not eagerly for every board item. No new
option is needed; without those fork settings this path is off. Intake adds the
line when staging an upstream issue in its matching fork, not for PR threads or
an issues-off fallback tracker. Triage briefs ask for the same representation.
The repository is derived from GitHub's verified fork parent, never duplicated
in the line. Source, parent and upstream-issue reads share the existing pass
request/time budget; no upstream writes are added. Malformed/ambiguous links,
missing parent evidence and failed reads hold that candidate as unreadable.
The dispatchable-work item view records the observed upstream item, state,
reason, closing actor/time, or the named read error, within its existing item cap.
An upstream issue closed as completed by someone other than the bot asks for
triage again, unless an accepted plan already postdates that completion.
Invalid or untrusted plan evidence retains the normal hold/repair policy. This
does not close the fork issue automatically, bypass active-work holds or enable
triage where it is off. No association leaves existing scheduling unchanged.

The [maintain](#maintain) digest is dispatched only where its repository is
public; elsewhere it is planned and recorded but not dispatched.

A [Forgejo pass](forges.md#a-forgejo-pass) now accepts the same file with a
`board` tagged `"forge": "forgejo"`, reusing the read-only board's instance
configuration. Preview is the default: verify the bot login and recorder id, resolve
the operator and require its recorder id, then read broker usage and grants
with the shared pacing and `usage:` line. Identity failure stops immediately.
Stage 4 then reads the caller's runs in flight, the work repositories' open
issues, their dependencies and the bot's and operator's matching pull
requests, and prints the `hold wip|pools|budget`, `candidates:`, `hold
OWNER/REPO#N` and `wip: no slot left` lines a GitHub pass would, with
`would start OWNER/REPO#N pool=P` where GitHub would start a run: it reads no
plan yet ([stage 4 in preview](forges.md#stage-4-in-preview)). With `epics`,
stage 3 runs this page's [epic rules](#epic-planning-and-recovery) over
relationship comments ([Forgejo epics](forges.md#epics)); without, it prints
`stage 3 epics: off (no epics)`. With `board.statusLabels`, stage 5 derives
Status as below and writes it as one `status/` label
([labels and Status](forges.md#labels-and-status)); without, it prints
`stage 5 status: off (no board.statusLabels)`. Stages 2 and 6 each print one
not-built line. Preview writes and dispatches nothing; `--apply` implements stage 3's
applies and planning starts, stage 4's
[claim/start/recover protocol](forges.md#stage-4-apply), stage 5's labels and
the usage and hold snapshots.
The end-to-end Forgejo pass remains unbuilt. A preview can be
[recorded and replayed](forges.md#recording-and-replay) offline, on its own
instance only. `--fix-bounds`, `--record` with `--replay`,
contract-refused options and temporarily unbuilt
settings are refused before token lookup. Only `board.tokenEnv` is read,
never `GH_TOKEN`, `GITHUB_TOKEN` or `DISPATCH_TOKEN`.

Name admission follows the trusted board forge, not issue data. Forgejo accepts
dotted local logins and owners (and underscores), using v17.0.1's username
syntax with dots enabled; the instance decides whether such accounts exist.
Board, work and dispatch repositories share the Forgejo validator. Repository
segments use ASCII letters, digits, `-`, `_` and `.`, excluding `.` and `..`.
These are existing-object lookups, not creation: Forgejo's creation-only reserved
names and suffixes are not applied. The pinned rules are
[`IsValidUsername`](https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/modules/validation/helpers.go)
and [`IsUsableRepoName`](https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/models/repo/repo.go).
Separators, traversal segments, percent escapes, query/fragment/control characters
and host-shaped inputs are refused before token lookup. The operator is appended
as an encoded API path segment beneath the configured instance's API root;
both logins still require verified recorder ids. GitHub admission is unchanged.
The same forge-selected repository check covers `epics.repository`,
`usage.repository` and `holds.repository`.

On Forgejo, `usage` needs only `url`; `usage.repository` and `usage.issue`,
both or neither, and `holds` publish the snapshots as new bot comments on an
issue of a repository the instance says is private, or the pass stops before
stage 1 ([comments](forges.md#comments-recorders-and-editors)). Broker errors
never read a GitHub snapshot or a published one. Missing readings hold pools,
and failed reads count as failures. `usage.probe` and `holds.proposals` are
refused.
Applying work requires `leases: true` and preprovisioned `leases/0.json` through
`leases/(wip-1).json` on the private caller's `agent-board-leases` branch.
Each begins as `{"free":"initial"}`; a pass never provisions it. `reruns: true`
opts into one attempt-guarded rerun of a failed plan run. Both settings remain
off by default. Forgejo starts are serialized within the pass. In Forgejo Actions,
the pass checks its Actions server URL against `board.url`, takes its repository
and run id from `FORGEJO_*` (or `GITHUB_*` compatibility variables), and lists
its own workflow's active runs on that instance. Another running pass holds
all stage 4 mutations. Outside Actions, both caps are required and a warning
says it is not serialized against the scheduled pass. Each attempted lease,
claim, bind, receipt and cancellation write consumes `--max-writes`; each
start or rerun POST consumes `--max-dispatch`, including lost replies. A new
start needs room for its four normal writes before admission; partial failures
hold rather than bypass a cap. Optional `revisit` now uses spare stage 4 capacity
after normal work, with native issue timestamps and unedited recorder comments;
it starts through the same claim/admit/start/receipt/recovery path. It retains
`perPass`, `afterDays`, `heldAfterDays` and pool selection, the seeded weighted
sample and unchanged-input cooldown. It needs `triage: true`.
A held issue may be revisited, but unreadable facts, a run
or matching pull request still hold it. Preview reports revisits without writes;
apply needs room for the plan comment plus the four normal writes. The
[weekly sweep](forges.md#the-weekly-sweep) runs where `sweep` is set.
Existing GitHub JSON,
publication requirements and replays are unchanged. No deployed caller config,
workflow or secrets are changed.

Native Forgejo issue intake is separately off by default behind
`forgejoIntake: {"state": ".state/forgejo-intake.json"}`. It reuses `board.intake`
selectors and pass-resolved recorder ids, requires distinct bot/operator accounts
and a matching `board.intake.operatorId`, and routes only unedited operator asks
on eligible board/work issues to triage or research. New issues remain normal
author-admitted candidates, never automatic implement authorization. Source-ID
bot plans are durable pending work through the existing native stage 4 machinery;
asks without such a plan keep their repository cursor at capacity/caps. Preview
and replay use no local cursor state and never write or dispatch. See
[native issue intake](forges.md#native-issue-intake) for bounds and source rechecks.
PR fix routing and deployment/caller configuration after #271 remain unfinished.

Stage 1 reads `usage.url`, the broker's `/usage`, without the forge token or
an environment proxy (plain HTTP is allowed for a broker on a private network
that encrypts it, such as a tailnet), and paces each configured pool it reads
(claude from Anthropic's windows, openai from Codex's) as tracker's
[`usage.cjs`][meters] does. Its line is
`usage: claude: 18% used, pace allows 50%, resets T, read T; openai: …`, and
stages 2 to 4 pace by it, pull requests' fix and continuation runs included.
A preview then prints
`usage: publish to OWNER/REPO#N; a preview paces by it unpublished`; an
applying pass edits the bot's comment
there (or adds one, as the bot), only in a private repository, and prints
`usage: published URL`. That is one write step, and the pass's first,
so `--max-writes 1` spends it there. A failed read is one line, and pacing
falls back to the published snapshot under the staleness rules below: with a
fresh one, the line is `usage warning: reading the broker: …` and no failure;
with none, or one that is not fresh, `usage error: reading the broker: …, but` why,
counted as one failure (an unreadable snapshot is counted once, by its own
`usage error` line). Without
`usage.url` the line says pacing reads the published snapshot. Unlike
`usage.cjs`, a pool the broker has no current week for (after a broker
restart) is held (`no-reading`), not carried from the previous snapshot; and
the snapshot has no `windows`, `workers` or Mistral allowance (the control app
reads that from the pools file). Every pool's entry carries the pass's
decision, `hold` and a `reason` (null unless held), and a paced one its
`limit_percent`, `min(allowed_percent + burst, target_percent)`, past which it
holds, so the control app shows that rather than its own. A recording keeps the
broker's answer under no address.

#### Banked reset pacing (draft)

`pools.<pool>.resets` is absent by default. Each entry names an RFC 3339
`expires`; optional `useAt` names when the operator plans to press it, before
expiry. For example, to spend the current week before Sunday starts in UTC:

```json
{"pools":{"openai":{"target":0.95,"burst":50,"resets":[
  {"expires":"2026-11-30T20:15:00Z","useAt":"2026-11-15T00:00:00Z"},
  {"expires":"2026-12-01T22:45:00Z"},
  {"expires":"2026-12-12T22:41:00Z"}
]}}}
```

For each future expiry, in order, pacing divides the current window's remaining
capacity, plus one full window per natural reset strictly before that expiry,
plus the banked resets through that entry, by the time remaining. The largest
rate relative to one window per window length wins, never below 1. A future
`useAt` adds a deadline for the capacity *preceding* that reset; it does not
count the reset's own capacity before the operator presses it. Expired entries
and past planned-use deadlines do not contribute a rate. There are at most 32
entries per pool; duplicate expiry instants and invalid dates are refused.

This uses the same multiplied allowance as `pace.speed`, for the pass and its
pull request follow-up alike, but never holds a pool the configured pace leaves
open, by burst say. A live explicit override still wins. Provider exhaustion (including a short window), unknown
holds, missing usage and broker grants remain binding. The `pools:` line prints
the factor, count and earliest expiry, or says the speed is unavailable. A dollar
budget currently holding work is reported without publishing its amount. No
configured WIP, dispatch or request cap is raised.

This is an incomplete slice of #940, not ready for caller activation. #781's
checkbox-resolution mechanism is not implemented yet. Reset asks, recording used
resets, once-only wasted-reset logging, predictive budget warnings and throughput
cap evidence remain to be integrated. In particular, do not leave a consumed reset
in an activated config without used-reset accounting: this slice would count it
as capacity until expiry. It never presses a provider reset automatically.

The broker learns a pool's windows only from the responses to requests made
through it, so after a restart a held pool would never get a reading. With
`usage.probe`, a pool with no reading whose count of requests in the broker's
answer (`anthropic.counts`, `codex.counts`, as `mistral.counts`) is zero, and
with no run in flight named for it, takes one run in stage 4, within
`--max-dispatch`: `probe: claude has no reading; one run to take one` before
its start. Its requests give the next pass a reading. A pool with requests and
still no reading, or without a count, stays held, and the published snapshot
holds it either way (`no-reading`).

With `holds` set (off unless set; agent-board#307), the pass also publishes
the holds of stages 3 and 4, so that the control app renders the pass's
verdicts rather than deriving its own from labels. Each hold is decided as a
typed value, a kind, a reason and whether it waits on the operator, and its
`hold …` line is made from that
value, so the line and the snapshot cannot say different things. Each
candidate stage 4 holds (`hold OWNER/REPO#N: R`), each epic stage 3 holds
(`hold epic OWNER/REPO#N: R`) and each hold of every new run (`hold
wip|pools|budget: R`) is one entry:

```json
{"item":"cgwalters-forge/tracker#596","url":"https://github.com/cgwalters-forge/tracker/issues/596","epic":true,"kind":"epic-unplanned","reason":"its planning request URL got no plan, nor did URL0 before it; a person comments on the epic to plan it again; label needs-human, Why Q: Planning this epic got no plan twice (its run 77 ended failure). What should change?","operator":true,"priority":"P1","question":null,"since":"2026-10-28T18:24:18Z"}
```

`reason` is the text after `hold …: ` on its line, `priority` the item's board
Priority and `question` what its board Why asks after a leading `Q:`, each null
where there is none; `since` is when the snapshots first had the hold
([stall alarms](#stall-alarms)); a hold of every new run has a null `item`, `url`,
`priority` and `question`. `operator` is true for the kinds only the operator
releases: `needs-human` (labelled so, by a person or a triage verdict),
`epic-unplanned` (an epic's planning request got no plan) and
`needs-operator` (an invalid or refused plan, a plan that names a pull
request, an apply cut short and not
proved, a plan dispatched by hand (an issue's research plan without `researchPlans`, or a triage plan
of another issue), no plan with triage off, or a run that failed again after
its [rerun](#reruns)), and `pr-open` on an issue labelled
`needs-operator-approval` (below). The one
exception the other way is an epic whose first planning request got no plan and that the
pass retries once by itself after the cooldown (`… got no plan; planned once
more from T`): `epic-unplanned` with `operator` false. When the retry gets no
plan either, the hold is `epic-unplanned` with `operator` true; once its
`needs-human` label is on, it is `needs-human`, its Why's question in
`question`.
A candidate whose parent is not a live epic (see [Scheduling](#scheduling))
is held `epic-not-live` with a line of its own after the `candidates:` line
(`hold OWNER/REPO#N: its parent OWNER/REPO#E is not a live epic …`), but the
snapshot has one entry per such parent instead of one per child: the
parent's `item` and `url`, `epic` true, the highest Priority among its held
children, a reason that counts them and names up to three at the board's
first two Priority options (P0 and P1), and `operator` true only where there
is one, so that the control app asks the operator once to label the epic.
The other kinds are `closed`, `needs-design` (labelled so: a parked design,
which still blocks dispatch but asks the operator nothing), `needs-close`
(an enabled triage close refused for news since its verdict, waiting on the
controller, not the operator), `needs-issue`
(a triage verdict waiting on the controller for a follow-up issue, see
[Scheduling](#scheduling)), `blocked`
(board Blocked), `waiting-on` (open
dependencies, or a lower stacked slice not yet open), `pr-open` (the bot's or
the operator's; on an issue labelled `needs-operator-approval`, read
case-insensitively, its reason is `approve pull request REPO#N to merge` and
`operator` is true, since the poll merges the bot's pull request for it only
on the operator's approval; the pass reads the issue's labels, not the pull
request's, nor whether the review job has approved yet),
`in-flight`, `dispatched` (its plan's run has ended, or an
epic's planning request waits for its plan), `triage-cooldown` (triaged or
planned too recently to ask again), `focus` (an epic due to be planned, behind
`epics.focus`, see [Scheduling](#scheduling)), `outside-epics` (no triage under the
triage scope `epics`, see [Scheduling](#scheduling)), `overlap`, `overlap-ignored` (not a hold:
an overlap the `overlap` setting let start, see [Scheduling](#scheduling)),
`blocking` (not a hold of an item but a card on the open pull request that
overlap holds name and that only a person moves, with `operator` true and
a `url` in the `/issues/N` form like every hold's, which GitHub
redirects to the pull request; see [blockers](#blockers)),
`unreadable` (labels, pull
requests, a parent epic, a plan's target or the runs not read whole), `wip`,
`pools`, `budget` (the week's spend reached `budget.weeklyUsd`, or has no
reading; see below), `other` and `stalled` (not a hold but a
[stall alarm](#stall-alarms), with `operator` true); a reader shows a kind it does not know as
`other`. Entries are sorted by repository and number, the holds of every new
run first. A candidate whose consideration failed (`fail …`) or that the pass
did not reach has none.
After stage 5, unless stage 3 or 4 failed or stopped early (`epics error: …`,
`schedule error: …`, `epics: the pass's request or time budget is low`), the
snapshot `{"schema": "agent-board/holds/v1", "at": T, "truncated": N,
"wip": {…}, "pass": {…}, "holds": […]}`, T the clock of the pass that last
changed them, goes to the bot's own comment on
`holds.repository`'s issue `holds.issue`, found again by its first line
`<!-- agent-board-holds v1 -->`, under the same checks as the usage
comment's: a private repository, and a new comment only as the bot. It is one
write step within `--max-writes` (`holds: published URL`), except that a
pass that made progress ([stall alarms](#stall-alarms)) may publish one past
a cap above zero, so the summary may read `writes 21/20` (`holds: published
URL, one past --max-writes: it has this pass's progress`): its `progress_at`
is kept nowhere else. `--max-writes 0` still writes nothing, and a preview
says what its apply would. Where the comment
already has the same holds the line is `holds: unchanged` and nothing is
written, and a preview prints
`holds: publish to OWNER/REPO#N; a preview does not write it`. An applying
pass that waited for another in progress, or that has spent its request
budget or time bound, publishes nothing (`holds: not published; why`). A
failure is one line, `holds error: …`, counted as a failure, and the pass
goes on. The holds issue, like the usage issue, is never a candidate.

`wip` is `{"limit", "in_flight"}`: the `wip` setting, and the runs holding
a slot once stage 4 counted them, its own starts included (null where it
did not get that far). `pass` is `{"mode", "candidates", "started",
"live_epics", "progress_at"}`: `preview`, `actions` or `local`; stage 4's
`candidates: N …`; the runs stages 2 to 4 started, or in a preview would
start; the sum of stage 3's `epics: N live …`; and when an applying pass
last made progress ([stall alarms](#stall-alarms)). `candidates` and
`live_epics` are null where their stage did not get that far. With
`revisit` set, `pass` also has `revisited`, the [revisits](#revisits) among
`started` (null where stage 4 did not get that far); without it the key is
absent, so a pass without it publishes what it did before. `wip` and
`pass` were added to v1 later, so a reader treats them as absent in an
older comment, and a change in either publishes as a change of the holds
does. With `leases` set, the snapshot also has `leases`, after `pass`: the
live [leases](#leases) the pass read, each `{"slot", "run", "item", "pool",
"taken_at", "expires_at"}` and `"override": true` where the operator took
it so; absent otherwise, and where stage 3 or 4 did not get as far as
reading them. It too was added to v1 later, and a reader treats
it as absent in an older comment.

#### Per-repository work

On GitHub, with `holds` and `follow` configured (off otherwise), the same
private comment also publishes `dispatchable_work`, a read-only projection
of this pass's decisions, not a second scheduler or dispatch authority:

```json
{"schema":"agent-board/dispatchable-work/v1","repositories":{"owner/repo":{"reviews_complete":true,"issues_complete":false,"count":1,"counts":{"continue":1},"omitted":0,"items":[{"item":"owner/repo#8","kind":"continue","reason":"finish the work","operator":false,"head":"head-oid","taken":false}]}}}
```

Every followed or work repository has a section. PR kinds are `fix`,
`rebase`, `continue`, `merge` (approved and eligible for merge/enqueue), or
`held`. `taken` distinguishes decisions executed (or previewed) this pass
from work left by caps or admission. `head` binds PR observations to the
head read. `accepted-plan` entries have `plan_kind`; issue and epic holds
have `hold_kind`, `reason`, `operator` and `carried`, and `reused` where
[lean reads](#lean-reads-github) took it from an earlier pass's read; a
`plan_kind` with `"reused": "plan"` is that read's plan. A held issue whose plan
stage 4 accepted stays one `held` entry that keeps `plan_kind`, and is
counted under both `held` and `accepted-plan`, so `counts` can sum past
`count`. Global holds remain in
the enclosing `holds` array. Counts include every observed entry before
the limit; at most 200 entries total are included, with each repository's
`omitted` count. Reasons are clipped to 500 characters. Repositories and
item identities sort deterministically.

`reviews_complete` is true only for a followed repository that stage 2 read
and decided; it is false for an unread or partly decided one, and for a work
repository that is not followed, whose pull requests stage 2 does not read.
`issues_complete` is currently always false: stage 4 can stop before reading
plans at WIP, pool or request limits. Accepted plans are those the existing
schedule reads and admits by scope, not a census of every issue with a plan.
No extra issue reads are made to fill the view. Carried holds remain marked;
PR and plan work is never carried as current across an unread pass. The
enclosing snapshot's `at` is the observation clock. If the comment cannot
fit, this optional section is omitted before any existing hold or operator
inbox detail is evicted; absence means unavailable, not zero work. Unchanged
work alone causes no publication. Forgejo and the control app renderer are
not implemented by this extension.

The recovery and queue rules are in [PR follow-up](poll.md#dispatching-machine-work).
Callers already publishing holds need no new publication option. In
`cgwalters-forge/tracker`'s `.github/pass.json`, recovery needs
`pr.unstall = true` (including retitling after completion). Known flakes additionally
need `pr.mergeQueue.fixedFlakes` entries with the exact recorded job/step
signatures and their fix PRs; no signature is guessed from issue prose.

An applying pass also adds optional `pass.overhead` (added to holds/v1 later):
`{"today":{"day":"2026-10-31","complete":false,"passes":2,"starts":{"planning":1,"triage":3},"comments_created":8,"comments_edited":4},"history":[]}`.
`day` is the pass clock's UTC calendar day. `today` accumulates published
applying passes, and `history` keeps at most the seven preceding calendar
days, newest first. Starts use the decision lines' kinds: stage 2's `fix`,
`rebase`, `continue`, `answer`, `review`, `review rerun`, `check rerun` and
`run rerun`; stage 3's `planning`; stage 4's `implement`, `triage`, `research`,
`revisit`, `sweep` and `run rerun`. The maintain digest's `research` starts
also count. Missing kinds mean zero confirmed starts, not an unknown kind.
`comments_created` and `comments_edited` count the pass's own issue-comment
POSTs and PATCHes, including PR issue comments, usage, plans, receipts and
append-only dispatch records. They count once per final successful (2xx)
REST response after the client's retries; a failed, ambiguous or capped
write counts nothing. Starts count when dispatch or rerun is accepted, even
if a later bookkeeping write fails. These are effects, not the caps' write
steps. Labels, issue edits/creates, reviews, merges, board fields, reads,
agents' comments and other actors' runs are not comment writes here.
The hold snapshot's own publication is excluded, both from per-pass figures
and daily totals.

The previous published snapshot carries the aggregate. A missing, unreadable,
older (without overhead), malformed or future snapshot starts today's
observed counts with `complete: false`, never a claim of zero prior effects.
That flag persists for the day. UTC rollover moves the old day into history
and starts a new day; after a gap longer than a day the new day is incomplete
too. `complete` means the available published history carried whole, not
that every pass was observed: **a pass whose holds are not published loses
its counts from the aggregate**, including a no-effect pass left unchanged,
a capped/failed publish, or an interrupted pass. No local state or extra
reporter fills those gaps. Counts and rollover alone never make an idle pass
write; otherwise unchanged holds still say `holds: unchanged`. Previews have no
`overhead` and never add to it.

#### Today

With `holds.today: true` (off by default; GitHub only), an applying pass adds
`today` to the existing private holds snapshot, not the public `data` branch.
The [fixture](../fixtures/today.json) is the `agent-board/today/v1` consumer
contract. It contains no item titles, links, model names or per-run records.
The Today UI is a separate change in the control app; this publishes its data.

`day` is the injected pass clock's UTC calendar date and `observed_at` is its
RFC 3339 time. `changes` counts `landed`, `closed` and `opened` from 00:00 UTC
through that time, using [changes](digest.md)' board membership and classification:
each item appears only in its first matching section, issues closed by a landed
PR are not counted again as closed, and dependency-bot/app PR counts are included.
Covered repositories are the board's repositories, not all repositories the
token can read. A failed or incomplete read gives `changes: null`, never zero.

`runs` is the current UTC day's `overhead` start counts as `by_kind` and
`by_pool`, with overhead's `complete` flag and its coverage limitations above:
these are confirmed starts by observed applying passes, not all Actions runs
or completions. Pool accounting is an additive `starts_by_pool` field in overhead;
old history without it gives `by_pool: null`, not an empty map. Missing kinds
and pools mean zero only within that observed coverage. Reruns without an
explicit pool count under `unknown`. At most 15 named pool buckets and one
`unknown` bucket are carried; additional, invalid or over-64-byte pool names
are folded into `unknown`. No per-run list is carried.

When `prices` is configured, `cost` summarizes the **previous UTC calendar day**
using the existing [cost reader](cost.md), without enabling `cost` publication.
Its `weekly_budget_usd` is `budget.weeklyUsd`, or null when unset: it is a
comparison target, **not** a daily allowance or a claim of remaining weekly
budget. `usd` is the list-price total only when every read run is priced and
no artifact is unread; otherwise it is null and `complete` is false.
`priced_usd` is the known subtotal, with `unpriced_runs` and `unread_runs`
making the gaps explicit. A successfully read empty day costs zero. Runs still
in progress are outside the cost reader's coverage; the next pass re-reads
yesterday, so late completions can enter it. Without prices, or when the day's
read fails, `cost` is absent. Diagnostics say which read was unavailable.

Activity reads share one additional bound of 100 requests and 30 seconds,
inside the pass's request/time bounds, preserving its holds publication reserve.
This prevents a busy day's project/artifact pagination from consuming the
requests needed to publish the operator inbox. Existing cost download and
unpacked-summary limits still apply. The optional section is dropped whole
**before** other optional detail if the comment would exceed its existing size
bound; it cannot evict holds or operator actions. Observation time alone does
not cause a write; changed counts, availability or UTC day do. Previews do no
activity reads and publish no `today`. An absent or old section is unavailable,
not a zero-activity day.

Caller activation is separate: in `cgwalters-forge/tracker`, move the
`AGENT_BOARD_REV` pin to a release containing this producer and set
`.github/pass.json`'s `holds.today` to `true`; configure `prices` for a cost
line and `budget.weeklyUsd` for its comparison target. Keep public `cost`
publication off unless public spend has separately been approved.

#### Pass view

With `holds.passView` set (off unless set; GitHub only; agent-board#726), the snapshot
also has `pass_view`, what the control app's pass view reads (review
`src/github/passview.ts`), so the operator can see what the poller is doing:

```json
"pass_view":{"schema":"agent-board/pass-view/v1","observed_at":"2026-11-05T12:00:00Z","complete":true,"omitted":0,
"passes":[{"at":"2026-11-05T12:00:00Z","result":"success","sections":[],"started":[{"item":"o/work#11","kind":"implement","pool":"claude","run":{"repository":"o/runner","id":42}}],"reasons":[],"omitted":0}],
"pools":[{"name":"claude","used_percent":45,"allowed_percent":50,"resets_at":"2026-11-05T13:00:00Z","ready":null,"under_pace":true}],
"in_flight":[{"state":"running","item":"o/work#9","kind":"fix","pool":"openai","run":{"repository":"o/runner","id":41},"started_at":"2026-11-05T11:40:00Z"}]}
```

It is built from what the pass already read, with no read of its own.
`passes` has this pass first, then up to four of the published view's.
A pass's `started` lists the runs whose dispatch named its run, at most 8.
Where it started nothing, `reasons` counts the pass's holds by kind, most
first, at most 8: `held` with `N held as KIND`, and `capped` with
`new runs held: wip|pools|budget`, never the hold's reason, so no spend
amount appears. `omitted` counts what was left out. `result` is `partial`
where the pass had a failure; `sections` is empty.
`pools` gives the usage snapshot's percentages, rounded, where the pass read
it, and no address; a pool is under pace where it has used less than it is
allowed, and `ready` is null, as ready work is not known by pool.
`in_flight` lists at most 32 of the caller's active runs that the pass listed
and whose title names an item; `complete` is false where it listed none,
and the view's `omitted` counts the rest. Kinds and pools the reader would
refuse are left out or `unknown`.

A view whose newest pass, pools and runs are as published is no change for
30 minutes, so an idle pass does not write every time; a pass not written
is not in `passes`. Past the snapshot's size the view gives way only after
the item holds that do not wait on the operator, and before any other hold
or needs-you card: first its older passes, then the newest pass's last
starts and reasons, counted in its `omitted`, then the last runs in flight,
counted in the view's. Only where even that leaves no room is it left out
whole. The pass's line says `holds: published URL, with the pass view`.

#### Epic focus

With `holds.epicFocus: true` (off by default; needs `epics` and a GitHub
board; agent-board#813), the snapshot also has `epic_focus`, what the control app's
Focus view (review#298) reads: a card for each open epic of
`epics.repository` whose board Priority is `P0`. The
[fixture](../fixtures/epic-focus.json) is the consumer contract; its test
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
[pass view](#pass-view)'s run records, on the epic or a child, at most 8,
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
  issue): a hold above with `operator` true on an issue that is not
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
  [operator-action](cli.md#agent-board-action-check) proposal, `operator-action`, on the open issues of
  `holds.proposals.repository` labelled `holds.proposals.label`, oldest
  first, at most 10 issues and 10 proposals an issue. A proposal counts only
  in a comment by the operator or the bot, last edited by them, and only
  where `action check` would accept it under `holds.proposals.repositories`
  and `org`. Each proposal is its own ask, keyed by its comment, so one
  issue's three proposals are three asks to act on one by one.
- `digest` (with `maintain`): each entry of the newest
  [maintain digest](#maintain) the bot wrote and last edited on the digest
  issue, at most 50, `digest-approve`, `digest-closer`, `digest-waiting` or
  `digest-stale` by its group, on a pull request of the day's maintain
  repositories (an entry on another is left out).

`key` is the same for an ask from pass to pass: the issue's or pull
request's `OWNER/REPO#N` in lower case for a hold or a review wait,
`…/comment-ID` for a proposal and `…/digest` for a digest entry. An issue
held twice (the holds issue's two [stall alarms](#stall-alarms)) is listed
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

#### Approval evidence (optional v2 extension)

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
The [shared fixture](../fixtures/approval-evidence-needs-you.json) has current,
non-green, moved-head and evicted rows; a producer test binds and serializes
those entries into exactly its `approval_evidence`, and poll tests build the
evidence itself from pull request reads.

#### Act now (optional v2 extension)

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
[blocker](#blockers) holds by overlap, and 1 otherwise, at most 10,000. Some
of those may have other holds besides. Records are ranked by `unblocks`,
most first, then in the list's order (Priority, then the longest waiting),
and at most 10 are kept. An empty array means nothing qualifies; absent, the
option is off. A card left out to fit the comment takes its record along,
and no other takes its place. The records are at most a few
kilobytes, and are made again each pass from what it read, never carried.
They are display and ranking data, not authority: the app re-reads the
target before any write. The [schema](act-now.schema.json) describes the
array, and the [shared fixture](../fixtures/act-now-needs-you.json) is a
producer test's publication of a list with a 63-child epic, a blocker, a
question, a green and reviewed approval and the asks it leaves out.

#### Semantic operator requests (optional v2 extension)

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

#### Decisions and review-draft inbox sources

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
counts them (otherwise 0). Then the [pass view](#pass-view) is cut down, and
last left out. The holds a [stall alarm](#stall-alarms) watches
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

With `budget.weeklyUsd` set (agent-board#281), stage 1 also records the
broker's `spend.runs`, the trailing week's cost of runs' requests at API list
prices in dollars ([praxis-credential-broker#38][spend]), in the snapshot's
`budget` (`weekly_usd`, `spent_usd`, `prices`, `unpriced_requests`, and the
broker's `since` and `unmetered_requests` where it gives them), and the
published comment ends its list `budget: $412 of $1000 this week at list
prices`. The pass's own `usage:` line leaves dollars out, since a public
repository's run log is public. Spend in another
currency, basis or window is no reading, and so is a broker without `runs`, a
total that leaves runs' requests unpriced
(`budget: $1000 a week, 3 request(s) unpriced (held)`) or does not say how many
it does, and a snapshot without it: never $0. Operators' interactive use
neither counts nor, unpriced, holds. A `since` under a week old does not hold
either: the broker's spend restarts with it until praxis-credential-broker#35,
so the week may read low after a deploy. Once the week's spend reaches the budget,
stages 3 and 4 start no new run (`hold budget: weekly budget reached; new runs
wait`, and `…; budget: weekly budget reached` on an epic stage 3 would plan);
pull requests' fix and continuation rounds go on until it is 10% past,
so that work in flight can land, then wait too (`budget: weekly budget
reached; pull requests' fix rounds wait`). A missing or stale spend reading
holds both, as missing usage does (`hold budget: the usage snapshot has no
spend reading; new runs wait`). Stage 4's stop is a `budget` hold of every
new run in the hold snapshot above, and counts as one in the summary's
`held`. Its reason names no dollar amount, so that what the pass publishes
does not either; the `usage:` line has the figures. It gives no resume time:
the broker's spend is a trailing week with no reset, so new runs go again on
the first pass whose reading is under the budget.
Without `budget` nothing holds on spend.

With `budget.source: "broker"` (agent-board#341), the budget is instead the
broker's grant for this board, `praxis-broker-grant/v1` from `budget.url`
([praxis-credential-broker#41][grant]): a share of each grant pool that the
operator's private policy sets and the broker has already paced, in
percentages, with no dollar amounts. `budget.pools` maps each of `pools` to the
grant pool it draws on (`claude` and `fable` to `anthropic`, `openai` to
`codex`). Stage 1 then writes each pool's entry from the grant, not the
broker's windows: its line reads `claude: 18% used of 32% granted on anthropic
unified_7d, read T`, the window with the least room, which ranks the pools. A
pool is held (`; holds new work (grant)`) when its grant pool or any window
says `hold`, or a window has used what it allows or gives no figures, however
old the grant. A grant that holds, a pool missing from it (no share), a pool
not marked stale without windows, a window used up or without figures, stale
or not, a grant without `observed_at` or observed in the future, and an
unreadable grant
(`usage error: reading the grant: …; every pool holds`, a failure) hold
outright (`claude: held by the grant (grant)`), and are never probed. A pool
the grant marks stale, whose holds are then the staleness, and an otherwise
unheld pool of a grant not observed in the last five hours are no reading,
which `usage.probe` may probe as above, once after a broker restart: one run
for each grant pool, none while a run is in flight on any pool drawing on it.
When `/usage` cannot be read, the pass
paces by the grant alone (`usage error: reading the broker: …; pacing reads
the grant`), never by the published snapshot. Pull requests' fix rounds pace by
the same entries. A `weeklyUsd`, or a pool's `target` or `burst`, beside it
is refused: the grant replaces them.

Stage 3 reads the open `epic` issues of `epics.repository` (10 a request),
then each one's sub-issues with their board Priority (50 a request), the
board's Priority options, and each live epic's comments, and takes the live
epics in Priority order, an [`epics.focus`](#scheduling) epic first. Its first line counts them, such as
`epics: 7 live of 17 open in example/tracker`, then one line an epic:

* `apply epic OWNER/REPO#N plan=ID: Create a sub-issue in example/work (P0);
  Close example/work#9 as not planned` where the newest accepted plan has no
  receipt, applied with `epic apply`'s checks, its comment and change time
  pinned. A new sub-issue gets its final Priority with its create: the plan's
  `set_priority` of it, else the board's last option. An applying pass ends
  the line with what the [receipt](epic-plans.md#apply) says and
  `receipt=URL`. Its receipt and each action that writes are one write step
  each, held whole by `--max-writes`; `epics.maxAppliesPerPass` epics are
  applied a pass, counting only plans apply accepts, so each epic's unapplied
  plan is read on every pass until one is.
  A refusal or changed-plan precondition during preview validation takes no
  apply slot, so the next valid epic can apply in the same pass. Once validated,
  the slot stays reserved even if a later check races or a write fails; preview
  reserves the same slot and counts the same write steps.
* `recover epic …` where the receipt was cut short (`claimed` or `stopped`)
  and every action's effect is proved by the identities it confirmed and the
  epic now; an applying pass rewrites the receipt as `recovered`, one write.
  Writes after a create that the receipt did not confirm are observed: the
  sub-issue's link, its board Priority and its job plan. One that is not
  proved is held for a person with the actions it cannot prove, and never
  replayed; so is an epic with a receipt that cannot be read.
* `start planning OWNER/REPO#N pool=P: why` for the first due epic: a
  triage run on the epic, started as stage 4 starts one, from `planPools`,
  whose brief asks for an epic plan. It takes a slot from stage 4 and counts
  against `--max-dispatch`; one epic is planned a pass. Its plan comment is
  the bot's last planning request on the epic, edited in place where there
  is one the bot wrote and only the bot edited (agent-board#429): its new
  change time makes it a new plan. Read again just before the edit, a
  comment changed since the pass read it is left as it is, and the epic
  held to the next pass. Its dispatch record is still a comment
  of its own, since the claim protocol orders records by comment.
* Where every sub-issue of a due epic is closed (it has at least one),
  it is not planned: no plan is needed to say it is done. With
  `epics.close`, `close epic OWNER/REPO#N: every sub-issue is closed; why`
  comments so and closes it as completed, two write steps held whole by
  `--max-writes`; else `hold epic …: every sub-issue is closed; why; label
  needs-human, Why Q: …` asks the operator, setting the question in its
  board Why, then commenting and labelling it `needs-human`, three. An epic
  not on the board has no Why to set: the rest is done, the line ends `it is
  not on the board, so it has no Why`, and that fails nothing. Either
  comment's hidden first line, `<!-- agent-board-epic-done: HASH -->`,
  hashes the sub-issues and their states, so it is said once for them
  (`epic …: every sub-issue is closed, as URL says`), the bot's alone
  counting; a write that failed before the comment is made again by the
  next pass. An applying pass lists the epics again just before these
  writes, and holds an epic whose sub-issues or holds changed since
  (`…; not yet: why; the next pass reads it again`). A new sub-issue plans it again once no label holds it. The
  operator's comment after the ask, with no planning request since,
  answers it: where the label is the epic's only hold, `release epic …:
  the operator answered URL; unlabel needs-human` takes it off, one write
  step, and the epic is planned.
* `epic OWNER/REPO#N: plan ID applied; nothing changed since T`, or
  `hold epic OWNER/REPO#N: why`: a planning run in flight, a request waiting
  for its plan, or for its retry six hours after its run ended, an invalid
  newest plan, or a person's hold (`needs-human`, `needs-design`, board
  Blocked), which also says what the epic would otherwise come to.
* A request that got no plan is planned once more (`start planning …: its
  planning request URL got no plan, retried once`), its plan's comment
  naming the request it retries. When the retry gets no plan either, the
  epic is held for the operator: `hold epic …; label needs-human, Why Q: …`
  labels it `needs-human` and sets its board Why to a question with what
  the planner said (the first line of the bot's newest comment since the
  request, else how the run ended), two write steps held whole by
  `--max-writes`. A person takes the label off and comments to plan it
  again; without a comment it is labelled again.

The reads are kept small because GitHub refuses a query it judges too costly
(`RESOURCE_LIMITS_EXCEEDED`), as it refused one read of every epic's
sub-issues once there were 19 epics. An epic whose sub-issues change between
pages is held as unreadable. Where a read fails, the listing's or an epic's
sub-issues', the pass prints `epics error: …` and counts a failure, stage 3
does nothing more that pass, and stages 4 and 5 run as usual.

An applied plan is recognised from its receipt, older receipts (the hidden
claim and fingerprint comment) included, never from titles: a sub-issue
retitled, closed or reprioritised since is not missing. An epic is due when
it has no plan or request; on the operator's comment since its last plan
(for a plan that cannot be applied or recovered, since its last request too,
so a run that answers nothing is not started again);
otherwise, once a day has passed since its last request (its record, or for
an epic planned before this stage, its plan), when a sub-issue was added,
removed, closed or reopened against the receipt's fingerprint; a merged
pull request counts through the issue it closes. That wait doubles for each
applied plan in a row that had no actions, up to `triageFollowUpDays`. So
a plan with nothing to do ends planning until a sub-issue changes, and an
unchanged epic is not planned again (agent-board#383). The wait saves runs
while slots are taken, not while they sit empty: where stage 4 would end
`idle: N slot(s) free and nothing started` and stage 3 planned no epic, the
highest-Priority live epic held only by that wait (`hold epic …: its
sub-issues changed (…); planned again from T, …`) is planned at once, unless
[its last plan had nothing to do](#epic-planning-and-recovery), if
`planPools` and the budget allow a run now, as `start planning OWNER/REPO#N
pool=P: its sub-issues changed (…); early, with N slot(s) free and nothing
started`, and its hold is taken back. Still one epic a pass: the rest keep
their wait, and an epic a person holds (`needs-human`, `needs-design`,
board Blocked) or with a planning run or request in flight is never one.
Where stage 4 starts anything, the wait stands.

Idle capacity is not permission to spend more on planning. To avoid turning
every quiet pass into extra overhead, `idleReplan` is **off by default**.
On GitHub, setting it to `true` lets an otherwise idle stage 4 bring forward
at most **two** changed live epics, in Priority order, even if stage 3 already
planned one. It reuses the existing early-planning path; it does not make a
pending apply, an empty plan's backoff, a human/design/board hold, an unchanged
epic, or an in-flight planning request eligible. Stage 4 must have completed
its candidate checks without failures or unread candidates.

The selected `planPools` pool must have fresh usage from a fixed provider
window (`source: "praxis"`), be unheld, have used less than its positive
`allowed_percent` (not its burst allowance), and reset in more than zero and
at most 48 hours. A rolling grant has no reset deadline and never qualifies.
Each attempt still uses the existing pool choice, dollar budget, WIP, leases,
overlap, request/time reserve and `--max-dispatch` checks; a planning start
makes no write that `--max-writes` counts. No pool is activated and no cap is
raised. An epic an attempt does not start keeps a hold: a fresh one where a
check refuses it, else its wait, so one held by `--max-dispatch` is not
counted as started. The reason is logged as
`pools: P under pace near reset; bounded idle replan (2 per pass)`.
Without this setting or signal, the existing one-epic idle fallback remains.
An otherwise successful pass with free slots, no unread candidate and no start
in any stage prints
`pools: no ready work; unused headroom does not release holds` beside its
`idle:` line, so available quota is not mistaken for ready work.
The idle line also names the candidate count, the count considered, and up to
five hold, failure and `held by --max-…` reasons in candidate order (300
characters each), with the number of remaining reason lines. Full reasons
remain on the candidate lines; the summary makes no additional reads or writes.

The caller is external: in `cgwalters-forge/tracker`, set `.github/pass.json`
`idleReplan` to `true` to enable it after deploying the reviewed revision.
Backlog discovery and automatic activation of heavy pools are not implemented
by this option; effort routing and approval holds are unchanged. Forgejo
refuses the option rather than silently ignoring it.

Neither path plans an epic that nothing changed, or whose last plan had
nothing to do, so a board whose every candidate waits on a person can sit
idle with pools under pace (agent-board#803). `epics.heldPlanHours` (GitHub
only, **off** at `0`, at most 168) covers that case, and only that case. Stage
3 keeps the highest-Priority live epic it leaves unplanned for one of those
two reasons, with no run in flight and no person's hold, once its last
planning request (its record, or its newest plan) is at least that many hours
old. Stage 4 plans that one epic where it would otherwise start nothing: it
must have read and held every candidate, whatever held it (none unread,
failed or deferred; a board with no candidates qualifies too). On a board
with more candidates than a pass reads, stage 4's budget stops it with
candidates unread every pass, so that alone never proves one ready: where
the stop came past a candidate with nothing started, the candidates it left
unread count as held too, and the start spends the requests the stop kept
for one, as a candidate's start would, where they are whole: a candidate's
recheck that held may have spent into them, and then the epic waits, with
`budget: N requests left, fewer than stage 4 keeps for a start (K); planning
OWNER/REPO#N waits`. Stage 3 must
have planned nothing, and a `planPools` pool must be under its pace, with
room left at it. Only such pools are drawn for the run. The pass logs
`pools: P under pace with every candidate held; planning OWNER/REPO#N (one epic a pass)`,
P listing those pools, and then `start planning OWNER/REPO#N pool=P: its last
planning request was at T, H hour(s) or more ago; every candidate is held,
with P under pace and N slot(s) free and nothing started`; past a budget stop
both say `every candidate read held, M unread for the budget` (`every
candidate read is held, M unread for the budget` in the start's line) in
place of `every candidate held`, after the stop's own `budget:` and `idle:`
lines. The epic's backoff
hold, where it has one, is taken back. The start uses the same early-planning
path as above, with all its budget, WIP, overlap and `--max-dispatch` checks.
The start writes a
new planning request, so the next one for that epic waits another
`heldPlanHours` however long the board stays held. The threat it bounds is a
held board turning spare quota into a planning run per epic per pass. The
caller is `cgwalters-forge/tracker`'s `.github/pass.json`; for example
`"epics": {"heldPlanHours": 24}` beside its existing `epics` keys.

Request-budget starvation can also leave ready children unread while the pass
spends requests checking already-held candidates (#803). `readFreeHolds: true`
(GitHub only, off by default) applies existing board-proven holds before reading
assignment history: hold labels, board Blocked, open dependencies, trusted
closing pull requests and known runs in flight. It uses this pass's facts, not
a persistent hold cache, and keeps candidate priority, focus and cursor order.
Incomplete labels or closing references take the normal read path. With
`assignHolds`, `needs-human` still takes the normal migration/release path;
an assignment alone is not a read-free hold because an operator reply may have
released it. Assignment cleanup on an independently held candidate waits until
that other hold clears. `skipActiveWork` still checks research before a run-only
hold and counts trusted PR skips. File overlap still needs the accepted plan
and is not inferred from board facts. No eligibility, start recheck, request/time
reserve, WIP or spending cap changes. The external caller is
`cgwalters-forge/tracker`, `.github/pass.json`, `readFreeHolds: true`.

The opt-in supervisor [`plan_epic`](supervisor-requests.md#lines) action is an
explicit exception: its executor's exact fixed marker comment, authored by the
configured bot and unedited, newer than the epic's last planning request,
requests an **early** plan on the next pass. It works even after a plan had
nothing to do, or when no sub-issues changed. The next planning request is newer
than the marker, consuming it once; previews or capped starts do not consume it.
Other authors, edited comments, and copies inside an agent's supervisor note or
report do not count. Pending plan apply/recovery and unanswered-request handling
still take precedence, and all existing live-epic, human/board hold, in-flight,
pool, budget and per-pass bounds remain. The supervisor action has its own
off-by-default daily cap and cannot bring one epic forward twice in 24 hours.

Not noticed
(agent-board#429): edits of the epic's or a sub-issue's text, label and
Priority churn, and a comment by anyone but the operator, whose word alone
decides an epic's plan. Other bot comments never count, even where the
operator and the bot are one login: the planner's report and the run's status
comment would otherwise read as direction after every run. Such an operator
moves an epic by replacing its plan, or once its last request is answered by
changing its sub-issues; a comment does not move it, nor answer a completion ask,
whose label they take off by hand. An idle pass
with an unchanged epic starts nothing and logs why (`epic OWNER/REPO#N: plan ID
applied; nothing changed since T, so it is not planned again`).

A pending plan refused only because actions target currently closed sub-issues
is stale: the pass asks for a fresh **whole** epic plan, without touching those
children or applying a subset. Classification requires the whole plan to pass
validation, including configuration opt-ins, with only the closed-target
restriction relaxed. Any other invalidity, including one hidden behind a closed
target in the same action, keeps it held for the operator. A stale plan is
planned again once: while its request waits, no new run starts; an unanswered
request after a day or a replacement that is stale again is held for the operator.
The new request reuses the bot's planning comment, with the usual edit recheck,
and all planning caps and human holds still apply. A claimed or ambiguous apply
is never classified this way: its receipt must be recovered or inspected.

Stage 5 reads the whole board (closed issues and pull requests included, in
about one request per hundred items) besides the runs and open issues that
scheduling reads, and reuses those where scheduling read them. Its first
line counts the changes, such as
`status: 39 change(s) of 46 item(s) read; 2 kept, their own facts not read whole`
(draft issues and redacted items, which the whole-board read cannot see,
are not counted and keep their Status),
then one line per change, `status OWNER/REPO#N: OLD -> NEW (why)`, for
example `status example/work#12: Todo -> In Progress (pull request
example/work#14 is open)`. Each change is one write step; one that
`--max-writes` holds starts `held by --max-writes: `. An applying pass
reads the item's Status again just before writing it, and leaves one a
person changed since (`changed to X since the board was read`); that read
and the write are two of the pass's 650 requests, so once the budget or the
time bound is spent the rest wait for the next pass, on one line. The stage
is not serialized by the hold that keeps two passes from starting work: two
overlapping passes derive the same values, and the read before each write
leaves what the other wrote. More changes than `--max-status-changes` (50
unless given) refuse the stage whole: it writes none, prints each as
`refused: status …`, and fails the pass, a preview too, so that a first
pass over a board that drifted is looked at first and then let through
once with a higher number.

If the pass's request, GraphQL-point or time budget cannot finish the Status
reads, it prints `status deferred: budget` without failing the pass or writing
any Status changes from that partial read. Status is best-effort after scheduling,
not reserved to run every pass; existing statuses remain until a later pass.
Promotion handoff reads likewise defer with `promotion handoff deferred: budget`.
Any partially read promotion conclusions stay unknown, rather than becoming
evidence that no handoff exists; scheduling and Status keep those sources held
until a later pass can verify them.
Invalid promotion handoffs are skipped per PR, reported once
as `needs-supervisor: promotion handoff OWNER/REPO#N: …; skipped`, and surfaced in
the supervisor's `needs-supervisor` infrastructure check. Receipt authentication
and identity failures never authorize a promotion. Multiple active fork PRs
claiming one source attach no verified promotion and report each conflicting PR.
Issues named by a refused candidate's timeline, source or surviving receipt stay
unread for promotion: no replacement run starts and their Status is kept.
Failed API requests and incomplete source timelines still refuse the board read.

The replay gate below is partly met: there is one recorded board, from 23
October, with a synthetic usage snapshot and an empty whole-board read, and
stage 3's reads of the epics tracker#596, #766 and #890 that evening appended
to it. Scenario tests edit that recording; on it #596, frozen by a title
match until tracker#851, is planned, and #890's applied plan is not applied
again. Stage 5 has its own recording of the
same day's board, trimmed to items that show each rule
(`fixtures/pass/status-2026-10-23.json`). No staging run has happened.

Try a pass without credentials, against the recorded board:

```sh
agent-board pass --config fixtures/pass/config.json --replay fixtures/pass/board-2026-10-23.json
```

Each decision is one line: `start triage|implement|planning|revisit|session OWNER/REPO#N … pool=P`,
`revisit: …` and `revisit OWNER/REPO#N: why`, `maintain: …`, `session OWNER/REPO: …`,
`apply|recover epic OWNER/REPO#N …`, `epic OWNER/REPO#N: …`, `usage: …`, `holds: …`,
`hold [epic] OWNER/REPO#N: why`, `hold wip|pools|budget: why`,
`review rerun|check rerun|run rerun OWNER/REPO#N …`,
`held by --max-dispatch: start …`, `status OWNER/REPO#N: …`, `fail …` or
`… error: …`; a pull request's
step that a cap held ends `-> held by --max-dispatch` or
`-> held by --max-writes`. With `--apply`, a started line also names its
dispatch record and run. The last line is a summary such as
`summary: dispatched 1/1, writes 3/5, held 12, requests 80 (pull requests 20, epics 25, schedule 30, status 5), points ~95, starts {"triage":1}, comments created 2, edited 1`, which
counts what a preview plans and what an apply did (an uncapped kind has no
`/N`), the steps the caps held plus stage 4's stop on the weekly budget, and the pass's budgeted requests, with each
stage's share where it spent any (`setup` is the direction and dispatch-ref
reads before stage 1, `maintain` the maintain digest, `holds` the hold
snapshot), then where those requests went, and GraphQL points; `~` marks
points estimated as 1 a query and 5 a mutation where the
response reads no `rateLimit { cost }`. Where the requests went is
`endpoints {"graphql repository.issue":31,"issues comments":12,…}, causes
{"schedule":10,"cgwalters-forge/tracker#527":5,"epic cgwalters-forge/tracker#596":2,…}`
(agent-board#864): every endpoint class (a REST path's segments after the
repository, without numbers, or a GraphQL query's first nested fields), and
the ten causes that spent the most, the rest as one `"... N more"` count. A
cause is a candidate stage 4 considered, an epic stage 3 planned or whose
liveness was read, or else the stage whose own reads they were, by its name.
Both add up to `requests`, 304s refunded as for the stages. The `starts`, `comments created`
and `edited` after them are confirmed per-pass effects as defined above, also available
on the pass's `Report.effects`. Where a GitHub stage 4 held a candidate,
`not ready {"overlap":6,"pr-open":5,"needs-human":4,…}` then counts the
candidates it screened out or read and did not start, by their hold kind's
name (the hold snapshot's `kind` above), or `error` where their consideration
failed, most first: one pass says why nothing was startable (agent-board#864).
A preview leaves the effects zero (`starts {}`)
and appends separately labelled `planned starts {"triage":1}`
(`Report.planned_starts`); it does not estimate individual planned comment
writes. The earlier caps figures still describe planned steps in a preview.
A request GitHub still refuses under a rate limit after the client's
retries stops the pass from sending anything more, as more requests only
prolong a secondary limit: the refused operation fails as usual, the
requests not sent are left out, and one `rate-limited: …` line says why,
before the summary, which includes `, rate-limited` before its final effect
 counts. The next pass carries on.
An explicit primary GraphQL point refusal is not retried. During Status, on
any of its reads or edits, it discards the snapshot or defers the remaining
edits with one `status deferred: …` line. The breaker still prevents further
requests. A recording keeps the refusal typed, so its replay defers alike.
 A limit first met by the overlap recovery
 checks, after all ordinary work, adds no failure: its `rate-limited: …` line
 says the census is incomplete, and the summary still says `, rate-limited`.
`--record FILE` previews live and saves every read as a new fixture. Add
`--replay SEED` to answer reads the token cannot make, such as a private usage
snapshot or the broker's `/usage`. A preview counts only the PR runs that stage 2 actually starts, so it
can show more free slots than an applying pass would.

A triage run is started by posting the bot's `triage` job plan on the issue and
dispatching it with the job-plan protocol, so the dispatch record is the claim.
A pass interrupted between that post and its dispatch leaves an accepted,
unrecorded triage plan, which a later pass dispatches once as any such plan
(see [scheduling](#scheduling)).

With `skipActiveWork: true` (off by default, GitHub only), stage 4 avoids
duplicate planning while the work already lives elsewhere. An open closing PR
by the operator or the bot, draft or not, holds the issue as `pr-open`; a
visitor's does not, so that a visitor cannot keep work off an issue. A cross-reference
also holds it when the PR is open, authored by the bot in the issue's repository,
and its `dispatch/implement/agent-run-ID` branch names a recorded run of an
accepted implement plan on that issue. A mere mention by someone else does not.
Drafts never age out of this check; closing the PR releases the hold. This check
precedes triage verdict effects, so a verdict that found that PR does not add
`needs-human`: the operator acts on the PR instead.

The same setting skips an issue whose last accepted plan is research, or whose
recorded research run is answering it. An active research run holds it until it
ends. Then an issue-body edit, a non-bot comment or edit, or any issue update
after the run makes it eligible for triage again; a later bot comment counts too,
as the issue's latest update time cannot tell it from a label or title change
before it. Without a recorded run, the research plan's time is the baseline. The
research run's own answer does not cause another triage. A newer accepted implement plan supersedes completed
research and is considered normally, rather than waiting for another triage.
Existing human holds still apply. These are scheduling
heuristics, not new mutation authority. Cross-references are read at most three
pages of 100 within the existing pass request/time bounds; unreadable or longer
listings hold rather than dispatch. The summary appends
`triages skipped {"pull-request":N,"research":N}` (including zeroes), counting
the candidates suppressed by each rule, once per consideration. Disabled passes
keep their old summary and reads. No caller configuration is changed here; the
tracker caller must set `skipActiveWork: true` in `.github/pass.json` to enable it.

In a GitHub Actions run, stage 4 of an `--apply` pass starts nothing while
another run of the same workflow is in progress (`hold wip: another pass is in
progress`): two passes that both saw a free slot could otherwise both take it.
Give the caller's workflow a `concurrency` group, so that passes queue rather
than hold each other. Outside Actions, `--apply` is refused unless both
`--max-dispatch` and `--max-writes` are given, and the pass prints a warning
that it is not serialized against the scheduled workflow: a capped local apply
is how a person tries new write behavior on a live board one step at a time,
for example `--max-dispatch 1 --max-writes 3`, and the caps bound what a race
with the scheduled pass can cost (writes to N+1, where a pass that made
progress publishes its hold snapshot one past a full `--max-writes`). Both stages start runs from `dispatchRef`, or the caller's
default branch. Past 15 minutes no new request is sent; writes, and a start that
passed its last check in time, have two minutes more to finish, after which
what was written is observed by the next pass.

## Order and effects

`agent-board pass --config FILE` previews by default. Only `--apply` permits
writes, and then pass makes them itself with the bot's token: Status, labels,
comments, closes, merges and dispatches. These are deterministic consequences
of forge facts, not agent output, so they do not go through agentic-job's
check and apply; that boundary is for what agents produce. Their guards are
preview by default, caps per pass, and the replay gate below. The caps are
two flags, unset by default: `--max-dispatch N` bounds the agent runs a pass
starts, stage 2's fix, rebase, continuation and answer rounds and their
reruns and its [review](#reviews) starts and reruns, stage 3's planning run and stage 4's starts and reruns together, and `--max-writes N` bounds its
other write steps, forge writes such as comments, labels and merges (stage
1's usage comment, stage 2's comments, labels, retitles, retargets, enqueues,
merges, branch updates, review reruns without `pr.reviewPools` and required-check reruns, stage 3's
epic apply, a step for its receipt and each action that writes, taken whole,
and its recovery, stage 4's released records and alarm issues
([start failures](#start-failures)), and stage 5's Status changes).
The unit is a step, not a request: a fix round's claim, marker and dispatch
are one dispatch, and a stop's label and marker one write. A step is checked
before its first write and taken whole or held whole; a held step is
reported on its line and left to the next pass.
A held start takes the slot it would have had, so a capped pass reads no
further than an uncapped one. The numbers for the scheduled pass are an
[open question](architecture.md#open-questions).
The caller uses trusted default-branch configuration and a pinned build, and
supplies credentials through the environment, never the file. Issue text, PR
bodies, run names and comments other than authenticated operator direction are
data, not instructions.

`--fix-bounds FILE`, absent by default, names the caller's agentic-job bounds
file for its `fix` kind (tracker's `.github/agentic-job/fix.toml`), from the
same trusted checkout as `--config`. With it, stage 2 starts no fix, rebase
or continuation round, all dispatched as that kind, on a pull request
whose repository or head branch the file's `repos` and
`outputs.push_to_pull_request_branch.branches` leave out (its `own_author`,
where set, admits that login's own pull requests in any repository, the
branches still applying, as agentic-job's policy step does); its line says
`skip: left to the operator: head branch "B" is outside the fix bounds`, and
nothing is claimed, marked, labelled or dispatched. Merges are unchanged.
The flag repeats, one file per bounds tracker dispatches with (`fix.toml`
and the midstream forks' `midstream-fix.toml`): a pull request is inside
where any one file admits both its repository and its head branch, never a
repository from one file with a branch from another.
The [poll](poll.md) says which globs it reads. It does not replace
agentic-job's policy step, which stays the boundary; it saves the run that
step would refuse.

A pass captures one clock and performs these stages in order:

1. Refresh usage from the configured broker, retaining the existing normalized
   paced-window calculation (target, burst, short-window exhaustion and original
   observation time). Read the previous trusted snapshot and publish the new
   `bot-usage/v1` snapshot to the configured private issue. Preview computes it
   without publishing, and paces by it all the same. A failed refresh is
   visible; it cannot turn missing or stale readings into spare capacity.
2. Follow up PRs using today's `poll` decisions: read followed repositories,
   PR heads, reviews, checks, comments and runs; dispatch bounded fixes/reviews,
   merge only an approved head with green required checks, or comment/label for
   a person. A harness PR is the bot's PR from its fork, or, with
   `pr.headOwners`, the bot's PR whose head repository one of those owners
   holds, such as a midstream organization whose forks the bot pushes to:
   a promoted upstream PR from that organization's fork, or a branch within
   the fork itself. Only the bot's own fork makes the review job's approval
   count, as a branch within a repository could approve itself. For a
   harness PR, an `APPROVED`
   review by the configured `operator` at the current head suffices in place
   of the review job's approval. An operator approval at an older head and a
   visitor's approval count for nothing. This uses the same merge path,
   including enqueueing where a merge queue is required: required checks,
   head rechecks and per-pass write caps still gate it. Its log is
    `merge OWNER/REPO#N: approved by the operator at <head>`.
    With `pr.noMerge`, listed base repositories never get a direct merge,
    enqueue or re-enqueue from the pass, including `pr.mergeAuthors` and
    queue-removal retries. This prevents an approval meant for upstream
    promotion from landing staged work on a midstream fork. The list defaults
    to `[]`; entries are exact `OWNER/REPO` names (case-insensitive, no globs),
    validated like other repositories. It matches the base repository, not
    the head owner: an upstream PR using the same fork head is unaffected.
    Authorized fix, conflict-rebase and continuation rounds, review requirements
    and existing `needs-human` holds stay unchanged. An otherwise merge-ready
    head waits with `pr.noMerge: merging into this base repository is disabled`,
    without labelling it `needs-human`, which would block fix rounds.
    There every pull request of the bot is a draft by design, so a draft with
    no checkpoint is finished work, never marked ready: its fix and rebase
    rounds run within the usual limits (a conflict alone takes a rebase round
    without an approval, as the review job skips drafts), and once its checks
    are green and it merges cleanly it waits with `a midstream draft, waiting
    for promotion`, unlabelled, listed as `review-promote`, unless its own
    words say it is untested ([poll](poll.md), `continuation.untested`).
    Elsewhere such a
    draft still goes to `needs-human`. A midstream draft already labelled
    `needs-human` keeps its label until the operator removes it.
    Already queued PRs and externally enabled auto-merge are not revoked;
    this option prevents new merge admissions only. Upstream promotion (#308)
    remains unbuilt.
    With `midstream: {"owner": "ORG", "topic": "TOPIC"}`, absent by default,
    the midstreams come from the repositories rather than these lists
    (#731): stage 2 lists ORG's repositories once, and each with TOPIC is
    followed and treated as in `pr.noMerge`. ORG must be `dispatchRepo`'s
    owner, as whoever can set a topic there chooses what the pass follows.
    A listing that fails, or runs past 5 pages of 100, fails stage 2 rather
    than follow without it: a midstream also in `follow` would otherwise be
    merged in. Its line is `midstream: N repositories with topic TOPIC in ORG`.
    `pr.unstall`'s need for every work repository to be followed is then
    checked there for ORG's, once they are read, as is the refusal of the
    direction repository. A `promote.forks` entry may also be in `follow` only
    under the midstream owner and with verified topic membership; a missing
    topic fails stage 2 before any merge admission. The listing holds only
    the repositories the pass's token can read.
    With `authored: N`, absent by default, stage 2 also follows up to N
    (1 to 10) more repositories a pass where the bot has an open pull
    request (#737), so its pull requests upstream and in forks no list
    names get the same rebase, fix, answer, promotion wait and stale close
    as those in `follow`. Each pass searches `author:BOT is:pr is:open`, up
    to 3 pages of 100, leaving out archived repositories. N bounds what they
    spend of the poll's one request budget, which `follow` needs too: the
    repositories not already followed take turns, N a pass, in sorted order.
    Without `state`, as the hosted pass runs, the turn is the pass's clock:
    each 10-minute slot the next N, wrapping around, so any ceil(M/N)
    consecutive slots sweep all M, with nothing kept: as many passes at the
    hosted interval of 10 minutes (`pass next --wait-minutes 10`). A late
    pass skips a window for one round; a longer interval that is a multiple
    of the slot could skip some for good, so keep the two equal. The
    rotating set changes as pull requests open and close and as the
    priority set moves. With `state`, it is a cursor (`authored_cursor`) that only
    an applying pass moves, as with `repositoriesPerPass`. One out of its turn counts as undecided, so
    what the last pass held there is kept. Ahead of that rotation, and in
    addition to its N, each pass first follows the repositories that matter
    now, at most 10: those the live epics name, in an epic's body as
    `OWNER/REPO#N` or a `github.com/OWNER/REPO` link (prose such as
    `ostree PR 3690` names none) or as the repository of an open
    sub-issue; those of threads whose operator direction the intake keeps
    waiting; and, with `notifications`, the upstream of any `midstream`
    fork so named, so an epic naming `ORG/ostree#5` puts `ostreedev/ostree`
    first, even when that fork has issues disabled and its upstream's
    direction is staged in the tracker (an epic naming the tracker,
    `trackingRepo` or else `dispatchRepo`, puts no upstream first). Stage 2
    reads stage 3's listing of the open
    epics for this, in the same pass, and stage 3 takes that listing rather
    than read it again, so no request is added; its requests still count to
    stage 3, which therefore sees the epics as they were before stage 2's
    merges (a sub-issue a merge closes counts from the next pass). That line is `authored: E live epics name R repositories (Q
    requests, stage 3's listing read early)`, or, where the listing fails,
    `authored: the live epics could not be read, so none is prioritized: …`
    and stage 3 reports the failure. The waiting threads are kept only with
    `state`. Its line is `authored: F repositories
    with the bot's open pull requests, M not followed, K of them this
    pass, P prioritized`, K counting the P, followed where P is not 0 by
    `authored: first: REPO, …`. A repository only the search added is treated as in
    `pr.noMerge`, as no one chose to let the pass merge there; only the
    bot's own pull requests are followed there, not `pr.mergeAuthors`'; and
    outside our own space it is written in as with `pr.ownSpaceOnly`, set
    or not, so a step there waits on the operator with nothing written
    upstream, but for the rounds and edits the bot may make on its own pull
    requests anywhere ([the poll](poll.md)). The direction repository and
    promotion forks outside midstream ownership are never added, nor more
    than the poll's limit of 50 repositories in all. A
    search that fails, is incomplete or runs past 3 pages fails stage 2
    (`follow error: authored pull requests: …`), as a midstream listing
    does: followed without it, the repositories it added would be decided
    as gone.
   Retain its claim and head-recheck rules, but follow the
   [bookkeeping rule](architecture.md#bookkeeping): in an external repository
   the claims and markers become one hidden comment the bot edits in place, and
   it posts no claim or status comments there. Count every dispatch made
   here against capacity before starting anything later. Pacing here reads
   stage 1's reading, or where the refresh failed or is not configured, the
   previous trusted snapshot; missing/stale readings hold new PR runs,
   including on a cold start.
3. Read the complete board, Priority options, live epics, their children,
   authenticated operator comments, accepted plans, apply receipts and current
   runs. Recover completed epic applies, apply an accepted pending epic plan,
   or start at most one due epic-planning run. Epic apply may create/link issues,
   set Priority, rescope or close children and post plans/receipts within the
   existing epic bounds; planning itself only dispatches a triage run. Refresh
   affected board/issue facts after an apply before scheduling.
4. With [`reruns`](#reruns), rerun once a candidate's failed run, then
   choose and dispatch work by the rule below. Dispatch writes the existing
   plan claim and run link, and the existing board Run update where supported;
   it does not close issues from guessed outcomes.

    4b. Read-only promotion visibility. With `promote.forks`, one bounded GraphQL
    query per fork discovers the bot's open PRs with an operator command or,
    under `promote.onApproval`, a draft's latest deciding approval of its current
    head. Non-selected PRs print nothing and get no per-PR gate reads. Discovery
    accepts at most 100 open PRs and 100 reviews/comments per PR; truncation is
    an error, never an empty list. Each selected PR is independently re-read
    and evaluated, printing `promote awaiting OWNER/REPO#N: REASON` for its first
    hold, already-promoted observation, or `ready to publish`. Reasons include
    needs-human, behind distance, missing policy, DCO rewrite required and
    unverified bot-fork staging. Reads share the pass's request/time budget and
    reserve; unfinished known candidates print `promote: N candidate(s) not
    evaluated (budget)`. If even discovery cannot finish, its incomplete fork
    is named instead of claiming a candidate count. Read failures print
    `promote error:` and count as pass failures. No publication, label, notice,
    rewrite or fork closure occurs here. Status stays stage 5. Do not use pass
    `--apply` to promote. The shared preview checks operator command/head evidence,
    then candidate upstream PRs, distance, accepted-plan stacks, GitHub DCO
    facts and title/body references, then the upstream's contribution-policy
     record and human-text provenance. Passing says `would promote`, not that
     publication is permitted. Standalone `--apply` also needs caller opt-in,
     a whole-step write cap and the operator's current-head approval; it
     revalidates all gates, creates an upstream draft or updates a same-head PR,
     and edits one fork status comment. Sign-off/rebase may publish a new ref;
     it never marks ready or closes a fork. Its verified success comment carries
     the machine handoff described in the [architecture](architecture.md#promote).
     Status and scheduling reuse that record plus live upstream identity,
     including when the fork is closed: open upstream work holds scheduling and
     derives In Progress; only a matching closing merge derives Done. A merged
     `Part of` slice leaves the source unfinished. An abandoned closed attempt
     without a publication marker is ignored; invalid first-party publication
     evidence holds only the affected sources for supervisor inspection. Failed
     API reads still fail the board read safely. The scan and start
     rechecks share existing pagination/request/time bounds; no new caller
     option is added. Capped recoverable fork closure remains separate
     acceptance work after replay proof. A
    separate tracker schedule and recorded bot-fork staging verification are
    still required (tracker#1464); neither is enabled or claimed here.

5. Derive Status for every board item, closed issues and merged pull
   requests included (this stage reads those, which earlier stages skip),
   from this pass's facts and its own starts, and write each one that differs:

    * closed issue, or merged or closed pull request: **Done**;
    * otherwise, the `needs-human` label on the item, or with `assignHolds`
      an open issue assigned to the operator ([scheduling](#scheduling)):
      **Needs human**;
    * otherwise, our work moving on it: a run in flight for it, or an open
      pull request of ours for it (the item itself, or one that says it closes
      the issue, in any repository; draft or not): **In Progress**. Ours means
      by `operator`, or by `bot` and updated within the last `pr.staleDays`
      days (any age where that is 0); a bot pull request standing still longer
      waits on someone, not on us. Anyone else's open pull request, a
      dependency bot's or an upstream contributor's, is not our work under
      way: such an item falls through to the rules below;
    * otherwise, a derived value that no longer holds (Needs human, In
      Progress, or Done on an issue open again), or no Status at all, goes
      to **Todo**;
    * otherwise the Status stays. **Blocked** and **Backlog** are a person's
      holds: only Done replaces them, so neither the label, a run nor a pull
      request moves them (the label still holds scheduling). The legacy
      columns (Triage, Draft, In Review, Cancelled) give way to any rule
      above; a person's **Todo** stays. An item added to the board without a
      Status, by `gh project item-add` or by the pass when it files one,
      thus becomes Todo on the next pass that reads its runs and pull
      requests whole.

    The rules' precedence is shared with poll's `statusReconcile` preview,
    whose work under way is its own (a draft pull request or a run in flight).
    No person or agent sets the derived values, `agent-board ask` included,
    which only sets and clears the label; an edit to one is overwritten on the
    next pass. An item whose facts were not read whole keeps its Status:
    its own fields, labels or state incomplete, or, for the fall back to Todo,
    runs that could not all be listed or an open issue's closing pull requests
    that could not all be read.

6. With `cost`, from its hour each day, publish the last days' cost reports
   that are not on `epics.repository`'s `data` branch yet, as one write step
   within request bounds of its own (see [cost](cost.md#publishing)).

The result names actions, holds, incomplete reads and failures, with a nonzero
exit for an operational failure. The GitHub pass's final failure diagnostic lists
each counted failed operation with its reason; request, stage-share and time
exhaustion defer unresolved work instead of counting as operation failures.
Independent PRs may still be followed when an
epic cannot be read. Do not schedule from an incomplete candidate set or missing
hold facts. Re-read the chosen plan, holds and capacity before each dispatch;
reserve its slot before sending, including when the response is ambiguous.
There is no transaction across stages: preserve receipts for writes already
made, stop the affected operation, and recover by observation on the next pass.
Deleting a local cache must never authorize replay.

To stop an unbounded board scan or runaway dispatch loop, use one fixed pass
budget: at most 650 forge requests and 15 minutes, including existing subcommand
work; existing tighter read/action bounds still apply. With `requestShare`
the request budget is estimated from the token's rate-limit headroom instead of
the fixed 650 ([the request budget from the rate limit](#the-request-budget-from-the-rate-limit));
the counts below that are shares of the budget then follow it. Report exhaustion and
defer unresolved decisions, never interpret truncated data as empty.
Starting ready work is the pass's main job, so stage 4 keeps what a start may
take for one: once it has ranked its candidates and until it is done, no read
outside a start is sent once 73 requests (a start's recheck, 5, and the 68 a
start may take after it; 2 more for each lease held, which the recheck reads
again) and the 4 kept for writes are all that is left. Writes are not refused
for it. A start may spend them, so a candidate found ready has what its start
takes. Stage 4 stops considering candidates there, as it
stops for a full WIP, with `budget: N requests left, only what a start may take
(73); M more candidate(s) wait`, rather than read on into requests no start it
found could use; the rest wait for the next pass without failing it, even when
no candidate was considered. Past a candidate, the line also says how many
were considered and the requests they took, starts included (`K candidate(s)
considered, starts included, for R requests`), to tell them from the stage's own
reads: the board, run listings and leases (agent-board#789). After scheduling,
each pool with positive paced headroom gets one `schedule: POOL under pace;`
outcome. It lists the items started (or proposed in preview), or says why
none started on that pool. If the scan stops early, the outcome reports how
many candidates remain unread and names the first deferred item; unread
candidates are not counted as holds. Whenever no candidate started,
stage 4 also says which candidate came first in its order and what became of
it, and the first found ready, which only `--max-dispatch` leaves unstarted
(`schedule: no candidate started; first candidate OWNER/REPO#N: held: …; first
ready to start: none`): whether its order reached ready work at all, or only
held items, before its budget or the slots ran out (agent-board#864).
There are no separate [scan bounds](#scan-bounds). Where every candidate it did read
was held, `epics.heldPlanHours` may then plan an epic with what the stop kept
([what is built](#what-is-built)). Revisits, daily sessions, the weekly sweep and blocker reads
that meet the reserve wait too, saying so (`sweep: budget: …`); none holds,
labels or fails an item for it, nor fails the pass.
Stage 5 and the hold snapshot, which come after every start, spend what is left. There is
no second fill-page budget.

Stage 4 comes after the pull requests and the epics, so each of those stages
reads only its share (agent-board#748): by default, stage 2's reads leave 58% of the
pass's requests (377) to the stages after it, and stage 3's leave 38% (247) to
scheduling, Status and the holds, so stage 3 has at least 130. Stage 2 has at
most 269, setup, usage and maintain included. A write, and a read of a start,
an epic apply or a fix round whose claim is posted, is never refused for a
share, nor are a review start's that the walk queued within it. An epic apply
is admitted on what the whole pass has left, not on stage 3's share, so a plan
larger than the share still applies on a busy pass; the applies a pass takes
bound what it spends of the later stages'. Stage 2 checks its share before each followed repository and pull
request, and stops there once less than one pull request's walk (32) is left;
it says `pull requests: the stage's request share is spent at OWNER/REPO#N; M
repositories wait for the next pass, which starts there`. The repositories it
did not reach are undecided, so what the last pass held there is kept, and
their review runs are still read and counted toward `wip`. An applying pass's
next walk starts at that pull request (`share_cursor` in the poll state), goes
on through the repositories after it and before it, and ends with that
repository's pull requests before it, so a share too small for every followed
pull request leaves none out pass after pass. Stage 2's share, spent when it
searches the bot's pull requests (`authored`), defers the stage to the next pass
(`budget: pull requests stopped at its share; authored pull requests wait for
the next pass`). Spent when it reads the followed repositories' events, it
defers the rest of them, keeping their last page (`activity: the stage's
request share is spent at OWNER/REPO; M repositories' events wait for the next
pass`). Stage 3 defers the live epics it
has no share left for, its census included (`budget: epics stopped at its
share`). A stage whose reads were refused by its share says so (`budget: STAGE
stopped at its share`). None of these is a failure.

The concrete failure `reserveScheduling: true` stops is a busy PR/maintain
sweep or epic census leaving scheduling too few requests to start work with
slots free and pools under pace. This GitHub-only option is off by default.
It uses the same discovery-share mechanism: maintain and PR discovery leave
80% of the pass request limit, and epic discovery leaves 60% (390 of 650),
for scheduling and the later Status/holds stages. Unused requests remain
available to later stages; neither the total limit nor mutation authority
changes. The existing finish exceptions above still apply, so this is not a
hard partition for writes or a guarantee of starts. With `requestShare`, the
default stage shares are disabled, but these keep their fractions of the
limit it sets, and never less than a start's reserve and the writes' where
the limit holds that much: when they were disabled too, the PR walk spent 568
of a 765-request pass and left scheduling 4, with pools under pace and every
live epic deferred (agent-board#1022). Where the stages before it leave
scheduling less than a start takes, stage 4 says so once (`budget: the pull
request walk used N of M requests, maintain P and epics E; scheduling got K,
less than a start takes (S)`). A deferred
maintain read keeps its cached state for the next pass, not a successful
empty digest.
Maintain checks visibility, concurrency, WIP and duplicate plans within the
discovery share, then checks the remaining pass budget for the whole start
and receipt before posting a plan (`budget:
maintain stopped; a digest start and record need N requests, M left, before
the time bound`); an admitted start may finish. Like an epic apply, the start
is charged to what the pass has left rather than to maintain's share. If
discovery runs out of share or the whole start does not fit, the digest
defers without reserving inference capacity from later stages. It starts
at most once a day.
Concurrency reads refused by an earlier stage's share are retried by later
stages, not cached as pass-wide failures.
Scheduling also keeps one start's recheck/write reserve, plus room to read its
candidate's plan, before discovering candidates' live parents. The pass logs
the number of requests held back. At that bound it stops discovery and starts
the best candidate read so far in the normal priority/focus order, still ranking
unparented candidates and cached parents without more requests, rather than
spending the start's requests reading more parents. Unread items wait without
new holds; existing per-start checks, caps and the total request bound still apply.

Caller: in `cgwalters-forge/tracker`, `.github/pass.json`, set
`reserveScheduling` to `true`. No caller settings are changed here.

A 304 to a revalidated read (`If-None-Match` or `If-Modified-Since`) is not
charged to the pass's requests, as GitHub does not count it against the rate
limit; at most 650 a pass are free, so they still bound a runaway loop. The
summary line counts them apart (`304s N`). Preview performs no forge writes or dispatches and
does not change the apply cache.

## Scheduling

### Persisting conditional responses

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

### The state store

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
written, never read for one. That is the answer to the concern above: an
Actions cache that unrelated default-branch jobs can write could otherwise
hand the pass a forged database. Before the store steers anything, a later
slice must check its rows against what they index. For the same reason the
pass's cursors stay in `state`, which the caller must supply as trusted
state ([above](#persisting-conditional-responses)); they can move only once
the store is restored the same way. The plan comments and the hold snapshot comment keep their fenced
JSON: the job's claims name plan comments and the control app's `src/github/holds.ts`
reads the snapshot, so those fences end only with a change on their side.
The one exception is the changes diff's watermarks, which
[`changeSweepHours`](#change-driven-pull-request-walk) reads; why a forged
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

### Change-driven pull request walk

The concrete failure `changeSweepHours` stops is stage 2 spending the pass's
requests on pull requests that nothing has changed since the last pass
(agent-board#1050). It is off at 0, GitHub only, at most 168, and needs
`store` and `state`.

With it, stage 0 runs the [changes diff](changes.md) of `follow` and the
midstream forks (the forks read once, for stage 2 too; with `pr.actionFirst`
only those in our own space, the ones its walk decides) since the watermarks
in the store, one repository at a time, and says what it found: `changes: N
item(s) changed in R repositories since their watermarks, Q request(s), V
revalidated; …`. Stage 2 then visits, in each repository with a committed
watermark, only the pull requests the diff lists, and counts the rest (`pull
requests: changeSweepHours left N pull request(s) the changes diff did not
list unvisited`). A repository without a watermark, one `authored` adds, and
one whose diff cannot be read are walked whole; the last also loses its
watermark, so that the next pass reads it from a first window rather than
from an ever older one. Each repository's watermark moves to the diff's start
only where stage 2 walked it to its end and held no step there (a start or
write a cap held, or one turned down): a repository the request share cut,
the envelope left out, or where a pull request's read failed is listed again
by the next diff. Their holds and the narrowed repositories' holds are kept
as last published, as for any repository stage 2 reads in part; so an ask on
a pull request closed since stays until the next full walk.

At least `changeSweepHours` after the last, stage 2 walks every pull
request again. A full walk can span request-share-limited applying passes:
`changes_sweep` in trusted `state` accumulates the followed and midstream
repositories actually walked to their end, held steps or not. A cursor wrap
alone is not coverage: failed reads, unread repositories and those outside
the envelope do not count. Once all are covered, `changes_swept` records the
round's **start** time, so finishing a slow round does not postpone the next
due walk. Configuration or resolved repository scope changes, missing or
corrupt progress, and a clock earlier than the last observation reset it
conservatively to a full walk. Unread midstream membership cannot complete
a round. What does not move a pull
request's `updated_at` waits until then: a timer of its own (a stale draft, a
fix run that ended without a push, a rerun window) or a base that moved under
it. Checks that settle at the same head are not among them: the diff follows
a running head's checks until they settle, as `checked`.

The store comes from an Actions cache that unrelated default-branch jobs can
write. A forged store can leave a pull request unvisited only until the next
full walk, whose time and coverage are in the trusted `state`, never in the store. Nor can
it make stage 0 read more than a fresh store does: a watermark or first
window later than the pass's clock, or older than a first window (24 hours)
and `changeSweepHours` before it, is read as none, and the repository walked
whole (a watermark that old is one a held step kept back), numbers kept for a 304
past the 99 a validated list holds are dropped, and pending checks are kept
only for the repositories read, at most 100. A store that cannot be read is a
warning, and the pass walks in full. A preview reads the store and narrows as
an applying pass would, but writes neither the store nor `state`. Stage 0
spends at most 10% of the pass's requests (65 of 650), so a busy or forged
diff leaves stage 2 its share for the full walk; where it stops (`changes:
the stage's request share is spent at R; …`), R and the repositories after
it are walked whole. Epic replans are not narrowed yet: the diff does not say which epic a
changed sub-issue belongs to.

Caller: `cgwalters-forge/tracker`, `.github/pass.json`, set
`changeSweepHours` (for example `6`) where `store` and `state` are set.

### Top-down discovery

The concrete failure `topDown: true` prevents is spending scheduling's
requests proving unrelated parents live before reading a ready P0 child's
plan. It is off by default and GitHub-only. It walks epic groups by board
Priority (P0 first), then epic creation time and identity; within each group,
children retain Priority/age order. Unparented work follows epics at the same
Priority. Explicit `epics.focus` still takes precedence.

The board read keeps the fields needed to screen and rank, including batched
closing-PR facts. Omitting those facts added one GraphQL read for every held
candidate reached, exhausting the live pass before ready work. Only overflow
connections need separate closing-PR reads; parent authorization happens only
when the walk reaches a child, after slot and pool admission. The walk starts
ready work immediately and stops at WIP, pool, time or request bounds, rather
than validating all parents before starting anything. Parent authorization
uses revalidatable REST issue events, at most three pages of 100; an unreadable
or longer history holds work, never authorizes it. A present `epic` label
alone still cannot authorize a stranger's children. Existing plan, dependency,
freshness, lease and write/dispatch checks are unchanged.
Closing-PR facts are also available for held-question revisits and Status,
including candidates the normal start walk never visits. Incomplete coverage
still cannot reset an issue to Todo on an assumed absence of activity.

Caller activation in `cgwalters-forge/tracker`: set `.github/pass.json`'s
`topDown` to `true` and `state` to `.state/pass.json`, and pair the state setting
with the trusted previous-run artifact handoff in `.github/workflows/poll.yml`.
No tracker settings or workflow are changed here.

### Scan bounds

Stage 4 walks candidates until the pass's request/time budget or available
starts run out. Held candidates do not consume a separate candidate quota,
and an expensive candidate uses the same request budget as the rest of the
walk. The obsolete `scan` object (`candidates`, `candidateRequests` and
`reserve`) is rejected; remove it from caller configurations.

With `requestShare` enabled, the request budget is derived from rate-limit
headroom as below. Without it the legacy pass request limit remains. Pool
pace, WIP, runner availability and optional `--max-*` overrides still apply.
No new option, read, write permission or dispatch authority is added.

When the request/time budget stops the walk, `state.scan_cursor` keeps the last
visited candidate. The next pass resumes after it, with focus children still
first and earlier candidates last. An interrupted candidate rotates to the
end and is retried when the walk wraps: one candidate too expensive for the
current headroom must not indefinitely block cheaper ready work. A completed
walk or capacity stop clears the cursor so the
next pass reconsiders priority order; a pass that visits
nothing preserves it. A stale cursor starts in order. Without `state`, every
pass starts in order. The cursor affects ordering only, never admission.

Caller migration: in `cgwalters-forge/tracker`, `.github/pass.json`, delete
the `scan` key, retaining the existing `requestShare` and `state` settings.
No tracker configuration is changed here.

### The request budget from the rate limit

The pass summary's `stage operations` map keys are `stage/operation`. Each
row contains, in order: requests charged, alias slots sent, aliases returned,
reused read projections, HTTP 304s, GraphQL points, and GraphQL calls with
estimated points. A REST request's operation is its endpoint class; a GraphQL
query's is its projection name, or its class where it has none. Requests are
counted where the pass budget charges them (reads, live reads, writes and
downloads), not HTTP retries, and a refunded 304 is taken off it again, so
each stage's charged counts add up to its `requests` count. A 304 is still
listed as a send; it is not the same as reusing a read without sending it.
The alias columns cover only Holds ancestry reads, not other aliased queries
such as the change sweep's item and timeline reads. Alias return counts are
transport coverage, not proof that each item decoded completely.

The concrete failure `requestShare` stops is a pass starved by a fixed
request count that matches nothing real: the 650 (646 for reads) stopped
stages at their shares with slots free and ready work waiting, while the
token's hourly allowance sat unspent, and each hand-tuning of the count or
the shares moved the bottleneck (agent-board#898). It is off by default and
GitHub-only; Forgejo reports no rate limit.

`requestShare` (1–90) estimates a request budget from a percentage of the
token's remaining primary rate-limit allowance. It is not a guarantee of
retained token headroom. Before any request of
the pass, it reads `GET /rate_limit`, which GitHub does not count, and takes
the smaller of the REST core pool's remaining requests and the GraphQL
pool's remaining points, since the pass counts both as requests in one
budget. That share, rounded down, is the pass's request limit in place of
the fixed 650, and the pass says so first (`budget: requestShare keeps the
pass to 1203 requests, 25% of the 4812 the token has left until
2026-11-11T13:00:00Z (core; core 4812, graphql 4990); GraphQL share is an
estimate, not a retained-headroom guarantee`). With it, stages share the
remaining budget without the default stage shares; `reserveScheduling`'s
shares are of this limit. A start's reserve, the writes'
reserve and 304 refunds remain counts. The 15-minute time bound is unchanged,
and the optional `--max-*` flags remain overrides. A pass may be larger
than 650. The combined request ceiling is strict, including the cost stage's
reads, downloads and writes (which retain their tighter 1,000-request cap).
GraphQL also stops admitting calls once its observed points reach the share
of that pool's remaining points. Query costs are known only after execution:
one multi-point query can overshoot that share. Missing costs use the summary's
estimates (one point per query, five per mutation), which can undercount.
Transport retries and concurrent token users can consume additional allowance.
The 90% maximum therefore targets headroom for other users, not a guaranteed
tenth left for the standalone poll, supervisor or people's `gh`.
A token with nothing left gets a limit of 0. The pass logs a deferral and
returns without discovering repositories or running any stage; it does not
wait for the reset. If the point budget runs out during Status edits, the
remaining edits wait for the next pass, with one line and no failure. Where
the read fails, including a replay that did not record it, the fixed 650
holds and the pass says so (`warning: requestShare: the budget was not sized
from the token's rate limit, so the fixed 650 holds: …`), without a failure.
Each pass reads the headroom again; the poll's own request budget is not changed.

Caller settings in `cgwalters-forge/tracker`: `.github/pass.json` is to set
`requestShare` to `25`, targeting more than a sixth of the initial allowance
after six passes in the ideal one-point-per-call case; the pull request names the
setting, and no tracker settings are changed here.

#### Spreading the budget over the window

The concrete failure `requestWindow` stops is a pass that outspends the
token's hourly allowance by itself: a full pass took 1,000 to 2,200 requests
while `pass next` chained one every 10 to 15 minutes, so the first passes
after a reset did the work and the later ones, held to a share of what was
left, stopped epics and stage 4 part way and started nothing, still spending
on Status (agent-board#1042). It is off by default, GitHub-only and requires
`requestShare`.

`requestWindow` (`{"passMinutes": 10, "floor": 1200}`) divides the smaller
pool's remaining by the passes expected before that pool resets, this one
included (the minutes to the reset over `passMinutes`, rounded up, at least
one), raises it to `floor` and caps it at `requestShare`'s percentage. Where
that percentage is under `floor`, the pass is held: its limit is 0, it
spends nothing and says so (`budget: requestWindow holds the pass until
2026-11-16T15:00:00Z: 50% of the 1400 the token has left, 700, is under the
floor of 1200, so it spends nothing (…)`), deferring as with a token that has
nothing left. `pass next` still starts the next pass at its
interval, which reads the headroom again; after the reset it runs. The
window also stops GraphQL at that many points, since the GraphQL pool counts
points, not calls; the summary already reports a pass's points
(`points ~N`). `passMinutes` is 1–60 and `floor` 1–15,000; set
`passMinutes` to the caller's `pass next --wait-minutes` (a smaller value
only holds earlier), and keep `floor` under `requestShare`'s percentage of
the token's full hourly allowance, or every pass is held. Where the rate
limit cannot be read, the fixed 650 holds as without the window. Standalone
promotion is not a pass of the window, so `requestShare` alone sizes it.

Caller settings in `cgwalters-forge/tracker`: `.github/pass.json` is to set
`requestShare` to `50` and `requestWindow` to
`{"passMinutes": 10, "floor": 1200}`, its `pass next --wait-minutes`; with
5,000 an hour that is three passes of 1,200, then holds until the reset.
No tracker settings are changed here.

### Candidate admission

There is one candidate set: open board issues in explicitly configured work
repositories, excluding epics and the usage issue. An epic child qualifies
only through a live epic whose latest `epic` label event is the operator's
or the bot's: the operator files epics through the bot.
A live epic is in `epics.repository`, or with `epics.inWorkRepositories` in
any work repository; stage 3 plans only the former. A child of any other
parent does not qualify, and is held as `epic-not-live`, so the operator sees
what waits on the label (see the hold snapshot above).
An unparented issue qualifies only when opened by the operator or bot; public
visitors must not be able to spend runs simply by filing issues. Deduplicate by
repository and number. No separate under-pace candidate source exists.

Order by Priority (P0, P1, and so on; unset/unrecognized last), then oldest
creation time, then repository/number for stable ties. For epic children compare
epic Priority first, then child Priority, then age; an unparented issue uses its
own Priority as the first rank. A child in several live epics uses its highest
ranked parent. Priority is the only readiness ordering; there is no Ready step.

`wip` is the total cap on noncompleted caller-workflow runs, including queued,
waiting, planning, triage, implement, review and fix runs. Include starts earlier
in this pass even if the API has not listed them. With `pr.reviewPools`,
the review job's runs the pass started in the followed repositories count
until they complete, whatever head they review, and stage 2 starts and
re-runs reviews only within `wip` ([reviews](#reviews)). A pre-existing excess is not
cancelled; it leaves no new slots. PR repair retains its own existing bounds;
if it consumes/exceeds WIP, later stages start nothing. No planning exemption.
GitHub can leave a run `in_progress` after every job has completed
(agent-board#376). Such a run is not in flight, for the slot count, the
run-in-flight and overlap holds, the Status stage and an epic's planning run
alike, once it is over an hour old and its jobs have all completed, the last
over ten minutes ago (a run's next job is not listed until it is due). Age
alone never ends a run. It is then handled as a finished run with no
conclusion. A younger run costs no extra request, an older one's jobs are read
once a pass, and a jobs read that fails or does not fit one page leaves the
run in flight.

### Overdue dispatch runs

The concrete failure is an orphaned Actions run keeping a WIP slot forever,
even while provider quota is available. `reapOverdueRuns: true` opts the GitHub
pass into cancelling runs older than the existing seven-hour dispatch timeout;
it is off by default and refused on Forgejo. Use it only when the configured
dispatch workflow's legitimate attempts fit that timeout. `agent-board status`
always flags these runs as `OVERDUE (>7h timeout)` and includes `overdue` in each
agent run's JSON record; this diagnostic itself authorizes no cancellation.

After refreshing usage, cleanup lists only `dispatchRepo`'s `dispatchWorkflow`,
using the existing complete-list, request and time bounds. It rechecks at most
three overdue runs per pass, oldest run ID first, verifying the run and workflow
IDs before acting. Running attempts are timed from `run_started_at`; queued,
waiting, requested and pending runs from `created_at`. Unknown, malformed and
future clocks do not authorize cancellation. A completed or restarted young
attempt on the recheck is left alone. Each attempted cancel, including a failed
or ambiguous request, consumes one `--max-writes` step, not a dispatch. Preview
prints what it would cancel without writing. A cancellation request does not
free capacity: normal run/lease checks still hold the slot until completion
(or the existing all-jobs-ended proof above). Failures are reported, not counted
as reclaimed slots; more overdue runs wait for another pass.

PR follow-up remains the existing stage 2 mechanism: approved eligible clean
heads are enqueued when branch rules require a merge queue, with an expected-head
guard; conflicts use bounded rebase/fix rounds and failing checks use bounded
fix rounds. Stage 2 prints per-PR decisions or errors for the PRs it considers,
including approval, author, review, pacing, cap and exhausted-round holds;
unread or capped work waits. Status's `APPROVED` rollup
alone is not authorization to bypass those gates. Spare quota does not release
issue holds either; stage 4's `idle:` line names why capacity was unused.

Caller: in `cgwalters-forge/tracker`, `.github/pass.json`, set
`reapOverdueRuns` to `true`. No deployed caller configuration changes here.

Respect `needs-human`, `needs-design`, board Blocked, open dependencies, an open
PR for the issue or plan target, a run in flight, and the existing bot-PR/path
overlap hold, including draft rescue PRs. Keep explicit stacking semantics;
never guess a stack from overlap. An unreadable hold is not permission to start.
Check both the board issue and a plan's target; neither may escape configured
repositories. A plan names the issue it implements: one whose `item` is a
pull request is held for the operator (`needs-operator`, `its plan's
OWNER/REPO#N is a pull request; a plan names the issue it implements`), not
read as an unreadable issue; that is known only from one more read where
the issue read fails with `NOT_FOUND`. To avoid duplicate/conflicting work, pass always enables the
existing bot overlap check and conservatively waits when it cannot complete it;
this is stricter than standalone dispatch's best-effort heuristic. An implement
plan's stack and overlap are checked before a start's recheck, in an apply as
in a preview, so that a plan waiting on either is held for those reads alone,
never stopped by the budget a start needs; the dispatch checks both again on
what it reads then. Those overlap reads (a repository's open pull requests,
the runs in flight, a draft's facts and activity, an issue's text) are kept
for the next candidate that needs them until the pass writes anything, a
start included, so each is read once between writes rather than once a candidate.

With `overlap` set (agent-board#426), an open pull request of the bot's that
overlaps a start does not hold it when it is a draft or labelled `needs-human`
or `hold`, opened and last pushed to at least `overlap.staleDraftHours` before
the pass's clock (a draft or parked PR nobody moves races no run), or when every
path it shares is documentation (`*.md` or under `docs/`) and the issue is in the board's first
Priority option (such a conflict is cheap to resolve, and P0 work should not
wait on it). Commit authored/committed dates do not date head movement: an old
commit pushed now is fresh, including a force push. The idle rule reads GitHub's
authenticated repository activity for the current head repository and branch,
without actor, activity-type or time filters. It requires a complete single page
(fewer than 100 entries, no pagination link), an ordered change chain back to
branch creation, and the newest activity's resulting commit matching the PR head.
Missing, unreadable, truncated or inconsistent history retains the hold; labels,
comments and their update times are not head-change evidence. Each overlapping
pull request is judged alone, and any one not waived still holds the start;
a run in flight is never waived. A waived overlap is said as
`overlap ignored: OWNER/REPO#N: open pull request … changes …, but …`, kept
in the hold snapshot as kind `overlap-ignored` (not blocking, not the
operator's), and the dispatch record says it too, with a distinct reason naming
the parking label or draft state. The idle rule spends the allowance of forty
requests: one for a PR's draft/label/head facts (first 100 labels, no extra
pagination) and one for its branch activity, so at most twenty idle PRs can be
waived. A start's request reservation covers these reads; any past the allowance, and one that cannot
read, holds the start, as any unreadable overlap check does. The overlap
holds that remain move their pull requests on, or ask a person to, as
[blockers](#blockers) says.

With no accepted plan, start one triage run if enabled and a slot/pool is
available, for an issue in the triage scope (below). It proposes an
implement plan, or explains a needs-design/human hold; it does not close
the issue itself. Record the question using the
existing dispatch claim protocol, not another scheduler marker. A completed run
without a usable plan remains visible for a person; do not automatically retry,
unless `triageFollowUpDays` is set. Then the triage brief asks for a
`schedule-triage` verdict, and once the run is no longer in flight the pass
reads the newest one the bot posted after the dispatch record, unedited but by
a writer; a visitor's comment is never a verdict. A comment by the operator
after a non-asking verdict (or after the record, with no verdict) triages the issue again.
Without `triageClose`, `done` and `obsolete` still ask the operator whether
to close. With it enabled, a close refused outside delegated harness routing
only for news since the verdict, a comment posted or edited or the issue
edited (below), instead publishes `needs-close`, with `operator: false`, the
verdict's receipt URL and the refusal reason: a triage can read that news,
the operator need not. Supervisor health raises this as a problem within its
existing bounded hold collection. It writes no comment, label or assignment,
including with `assignHolds`, and previews and retries retain the same
receipt. As with `needs-issue` below, a subsequent writer response, such as
the controller saying what remains, triages the issue again with that
response as its context, without a label removal; the brief names it. Run
bookkeeping and run output do not count (a supervisor note is run output),
nor does an operator question's hold (`ask create`). Any other refusal, an
issue not locked throughout its triage, no lock known for an earlier verdict,
a reopen, a visitor's or the supervisor agent's text, no triage settles, so
it still asks the operator as below, where `release_listed` can act on it.
No close check changes, and an old hold, labelled or assigned before, waits
on its person as before. Existing delegated harness routing is unchanged.

Otherwise `done`, `obsolete`, `needs-design` and `needs-operator` label it
`needs-human`, so it shows as the operator's ask, and post one comment
whose hidden first line, `<!-- agent-board-hold: verdict COMMENT-ID -->`,
names the verdict comment it holds, then a `**Decision needed:**` line with
the one decision wanted and its options (agent-board#826), then a sentence
linking the verdict and saying what releases the hold: one step of
two writes under `--max-writes`, neither made in a preview. For `done` and
`obsolete` the decision is whether to close the issue (close it, or comment
what remains), ending with why the pass did not (`triageClose` off, or the
check that refused it, below). For `needs-design` and `needs-operator` it is
the verdict's own `Decision needed:` line, which the brief asks the run to
put its one decision and options on, one line of at most 500 characters as
the needs-you list (above) reads a bot summary, with the verdict's
`Recommendation:` line after it where it has one, else a pointer to the
verdict. The needs-you list reads the hold comment, the newest summary, as
the hold's ask and recommendation. The label then
keeps the issue out of the follow-up. An asking verdict is answered when a
later comment by the operator or bot, unedited except by those writers,
is followed by removal of `needs-human`. Run status, hold, dispatch and plan
comments do not count as answers. This sequence uses the answer's creation time,
not its last edit: a later writer edit (including removing a plan block) does
not undo the answer and removal. A comment posted before the verdict does not
become an answer just by being edited afterward. With no newer plan, the issue goes back to
triage at once, the brief linking the newest such answering comment as its
decision context. A newer plan still dispatches normally. The pass reads at
most the last 100 label-removal events, within its existing request/time bounds;
without evidence of a removal after the answer, the same verdict labels it
and posts the hold comment again. The decision line names `rule answered-verdict`
when released for triage or `rule unanswered-verdict` when held again. This
uses the existing off-by-default `triageFollowUpDays`; it adds no option.

A `needs-issue` verdict means a plan needs a follow-up issue number, not a
human decision (agent-board#647). The brief asks for its repository, title
and body in the triage comment, without inventing a number. The pass
publishes a `needs-issue` hold with `operator: false` for the controller,
even after the cooldown; it neither labels nor assigns the source, including
with `assignHolds`. Supervisor health reports the hold as a problem, so the
supervisor sees it although the operator's queue does not. A subsequent
writer response releases the wait for triage, without a label removal. Run
bookkeeping and run output do not: status and cost lines, an agent's safe
output and a supervisor note. Its brief names that
response rather than a label removal or assignment. A newer accepted plan
takes precedence as usual. This is a
fallback only: it does not create an issue, enroll one on the board, or
resolve a temporary ID in a plan. A triage run cannot do that either:
tracker's triage bounds allow no `create_issue`, and agentic-job holds
`create_issue` to the run's own repository and refuses temporary IDs
(`#aw_`), so a plan cannot name an issue the same run creates. The pass must
not bypass that boundary by executing an agent's proposed issue creation
itself.

Mechanical follow-through policy (agent-board#728) is caller guidance, not a
default instruction in every triage brief. The example `operatorAsk.text` in
[`fixtures/operator-ask.json`](../fixtures/operator-ask.json) asks harness work
to plan rebases, CI reruns, conflict fixes and stale-branch refreshes as implement
jobs, preserving existing `Signed-off-by` trailers and adding none. Without that
config, or outside its harness scope without
[`reserveOperator`](#reserving-the-operator), none of that project-specific
prose is added. The verdict protocol still defines `follow-through`: for work the run
did not plan, it labels
nothing: the issue is triaged again at once, the plan and brief saying it is
for that follow-through. A `follow-through` verdict on such a plan waits as
`partly` does, the two counting as one streak for its doubling wait, so they
cannot loop. An earlier `follow-through` verdict on an issue without the
pass's plan also waits. A run that still answers `done` for such work is
closed or held as before: only the brief steers it.

The concrete failure `operatorAsk` prevents is applying one caller's delegation
policy to another caller, or releasing an ask whose domain the brief requested
but the scheduler does not recognize. This optional trusted config key holds
both `text` (the policy prose) and `domains` (accepted `operator` verdict values),
plus an optional `harness` delegation policy.
It currently supports only GitHub and is refused on Forgejo.
It is off by default: an absent key adds no repository-specific ask policy and
never releases a wait merely because the repository is our own infrastructure.
Invalid config fails validation, with no fallback to a compiled policy. Text
must be nonblank and at most 4,000 characters; there must be 1–16 distinct domains,
each 1–64 bytes of lowercase ASCII letters or hyphens. Unknown fields are refused.
This is brief guidance and wait classification, not a grant of mutation authority;
existing dispatch, write and release caps are unchanged.

The concrete failure `operatorAsk.harness` prevents is automatically releasing
unrelated waits merely because a repository shares `dispatchRepo`'s owner.
Without this explicit opt-in, even a configured `operatorAsk` delegates no work.
The required fields of `harness` are:

- `repositories`: an explicit allowlist of 1–50 repository identities, distinct
  ignoring ASCII case. Listing one does not add it to `workRepositories`.
- `excludedLabels`: at most 32 labels, distinct ignoring ASCII case (an empty
  list is allowed). Each is nonblank, at most 50 bytes and contains no controls.
- `foreignTargetLabelPrefix`: a nonblank prefix, at most 50 bytes without
  controls. A label with this prefix and a nonempty suffix naming another owner
  than the issue repository's owner excludes the issue. Prefix and owner match
  ignoring ASCII case; the dispatch repository's owner is irrelevant.
- `replanText`: nonblank guidance of at most 4,000 characters. It starts the
  replan comment and identifies that replan for the existing once-then-backoff
  behavior. Changing it can start a new replan streak.

With `operatorAsk.harness` set, delegated harness work waits on
the operator only for the caller's domains (agent-board#778, #787, first policy
moved under #788). A harness repository
is an allowlisted work repository that is neither in
`pr.noMerge` nor a midstream fork stage 2 read (none where `midstream` is set
and its read failed). All labels must have been read, with none matching
`excludedLabels` or the foreign-target rule. The example retains
`operator-action`, `decision`, `question`, `review-draft` and `target:`;
these conventions are not defaults in the binary. On harness work (on every
item with `reserveOperator`) the triage brief adds the configured text, and says that an operator-domain
decision is answered `needs-operator` with `"operator"` in the same JSON
block, one of the configured domains. A `needs-operator` or
`needs-design` verdict without one, as a follow-up or an earlier verdict,
labels and assigns nothing: the issue is triaged again at once, its plan
starting with `replanText`, and a verdict on such a
plan waits as `partly` does, sharing its doubling wait (`…, harness work held
for no one; triaged again from …`). Only a verdict naming its domain is asked
of the operator. `done` and `obsolete` are not a close for them to confirm
(agent-board#826): as a follow-up, with `triageClose` the issue is closed as
below. A close a check below refuses is planned again once, with
`replanText`, so that a fresh verdict with nothing after it may close;
refused again, or not made without `triageClose`, it waits as `partly` does,
saying why (`…, harness work held for no one; not closed: why; triaged again
from …`), and with nothing changing it waits so until someone comments or
closes it: a hold for no one, published but not in the operator's queue. As
an earlier verdict, whose run no lock is known to have covered, the issue is
triaged again with `replanText`, and the pass's own triage then closes it. A
standing hold on such a verdict is released as any other harness wait
(below).

For [tracker#1445](https://github.com/cgwalters-forge/tracker/issues/1445), set
`cgwalters-forge/tracker`'s `.github/pass.json` key `operatorAsk` to the object in
[`fixtures/operator-ask.json`](../fixtures/operator-ask.json), after bumping its
agent-board pin to a release containing the harness-policy extraction. The caller
must review `operatorAsk.harness.repositories` as its explicit delegation list;
the example does not automatically include other same-owner repositories.
The value asks only about big-picture architecture for our own
infrastructure, plus the unchanged posture list: upstream posting (`upstream`),
midstream promotion (`promotion`), credentials (`credentials`), broker policy
(`broker`), rulesets and bypasses (`ruleset`), spending caps (`budget`), security
disclosure (`security`), and target repository bounds (`bounds`). Architecture
uses `architecture`. Everything else takes the recommended option and records
why. The fixture is an example caller value tested here, not a built-in default;
no tracker config or pin is changed in this repository.

### Repository guidance

The optional `guidance` key maps a repository to the file holding its own
instructions, so that a brief points at them rather than restating them
(agent-board#788). Every GitHub triage brief the pass writes for an issue of a
named repository (issue, epic, revisit and sweep triage) ends with a paragraph
naming that file: to read it before acting, say so if it cannot, follow it
where the brief leaves a choice open, and name the same file in any job plan
brief the run writes there. The key is the repository holding the triaged
issue. The pass does not read the file; the run does, and the brief records
which one, with its revision where `ref` pins it.

GitHub epic-planning briefs leave sub-issue sizing, whether to include child
implement plans, and when to rescope or close children to that guidance.
The compiled brief specifies the epic-plan output format, Priority ordering,
allowed repositories and the prohibition on editing the epic's own text,
labels or Priority; it does not prescribe a repository's decomposition norms.
For agent-board itself those norms live in `AGENTS.md`, under “Planning work
in this repository”. Callers that want the former procedure must put it in
their own guidance file and configure its mapping; without one, the brief
has only the neutral planning task and protocol. This reuses the existing
off-by-default mapping and its validation bounds, with no new reads or authority.

For example, callers can use it to guide planners on grouping
[CI repairs](job-plans.md#ci-repair-plans) without changing dispatch or fix rounds.

```json
"guidance": {
  "cgwalters-forge/agent-board": {"path": "AGENTS.md"},
  "cgwalters-forge/composefs-rs": {
    "repository": "cgwalters/agenthome",
    "path": "midstream/composefs-rs/AGENTS.md",
    "ref": "0123456789abcdef0123456789abcdef01234567"
  }
}
```

Without `repository`, the file is in the repository itself, at the run's
checkout unless `ref` pins it. A midstream fork, which carries upstream's tree
unchanged, names agenthome's per-upstream path instead, and such a file in
another repository must be pinned by `ref` to a full lowercase commit: unpinned,
whoever can write there would change every brief that names it, and the brief
would not say which text it was built from. A `path` is relative, at most 200
bytes of letters, digits, `.`, `_`, `-` and `/`, with no empty, `.` or `..`
part, so it can neither leave the repository nor carry markup into the brief.
At most 50 repositories, distinct ignoring ASCII case; unknown fields are
refused. It is off by default and supports only GitHub. It only adds text to a
brief: it grants no scope, and a guidance file cannot authorize a write.

### Prompt and policy migration audit

Audit for agent-board#788 after operator-ask and harness extraction, by runtime string family (test fixtures
and historical comments are not shipped guidance). Paths below are relative to
`crates/board-forge/src/`. The remaining families are candidates for later slices,
not migrated by this change:

| Location / family | Source or next disposition |
| --- | --- |
| `pass.rs`: former `HARNESS_ASK` and `OPERATOR_DOMAINS` | Moved in #802 to optional `operatorAsk.text` and `.domains`; absent means no harness delegation. |
| `pass.rs`: former `MECHANICAL` and the verdict's “never done or needs-operator” instruction | Mechanical escalation and trailer policy now live only in the caller example's `operatorAsk.text`; neutral defaults retain verdict meanings, not that policy. |
| `pass/wait.rs`: `RELEASE_TEXT` | Removed the compiled credentials/budget/ruleset/upstream/bounds list; the receipt now describes the configured policy decision without inventing its domains. |
| `pass.rs`: former `HARNESS`, `OPERATOR_LABELS`, `TARGET_LABEL_PREFIX`, same-owner classification | Moved to optional `operatorAsk.harness`: `replanText`, `excludedLabels`, `foreignTargetLabelPrefix` and explicit `repositories`. No delegation without it; complete-label, work-scope, noMerge and verified-midstream checks remain enforced. |
| Where a run finds repository procedure (no compiled string moved yet) | Optional `guidance` names each repository's file (its own `AGENTS.md`, or an agenthome midstream path pinned by commit); triage briefs end by naming it. |
| `pass.rs`: `PROMOTED`, `NO_UPSTREAM_COMMENT`, `verdict_ask` | Promoted-work routing and upstream-silence policy remain behind `fixPlans`. Move wording together with the checked fix-plan contract, never remove its bounds as a prose-only migration. |
| `pass.rs`: `verdict_ask` active-work and follow-up-issue instructions | Routing guidance remains coupled to `skipActiveWork` and the verdict/plan protocol. Separate caller preference from required output shape. |
| `pass/epics.rs`: GitHub planning task | Removed the compiled “create implement-sized sub-issues, each with an implement job plan” and “rescope or close sub-issues that no longer fit” procedure. Repository norms now belong in the existing `guidance` file; agent-board's are in its `AGENTS.md`. Epic-plan format, Priority ordering, operator-comment precedence, repository scope and epic-edit restrictions remain protocol. |
| `pass/forgejo/epics.rs`: Forgejo planning task | Planning procedure remains built in; `guidance` is not yet supported on Forgejo. Migration there is deferred rather than silently accepting an unsupported mapping. |
| `pass/revisit.rs`, `pass/forgejo.rs`, `pass/sweep.rs`: revisit/sweep tasks | Evidence, close/plan/question and epic-attachment guidance remain built in. Feature controls select work, not caller prose. |
| `pass/maintain.rs`: digest task and `PLAN_PLACEHOLDER` | Digest format, assessment and reply-drafting instructions remain built in; caller config selects the digest, not its editorial policy. |
| `poll.rs`: continuation, rebase, fix, queue-diagnostic and review tasks | Remaining task procedure should use repository or midstream guidance. Existing poll settings choose routing and bounds, not replacement prompts. |
| `pass/holds.rs`: hold/inbox asks and recommendations | Derived review/promotion/approval and digest wording remains built in. It describes controller decisions, not agent instructions; separate presentation policy from schemas and action identities before moving any of it. |

Neutral protocol text stays: plan/verdict fences and schemas, receipt markers,
attribution/data boundaries, validated repository identities, request/write caps
and checks of approvals, heads and bounds. A caller's prose cannot authorize a
write. Labels, status names and numeric scheduling defaults are also controller
policy, not repository prompts; making them configurable is separate work.
The existing `direction` issue is authenticated cross-run direction, not a
repository-guidance loader. [`guidance`](#repository-guidance) points triage
briefs at a repository's `AGENTS.md` or a pinned agenthome midstream path; it
is where the procedure in the families above moves as each is cut down to its
protocol. Still unimplemented for #788: the pass neither fetches nor checks
those files (the brief asks the run to say when it cannot read one), an
unpinned entry records no revision, there is no precedence between sources,
and a fork whose issues are tracked in the tracker (`trackingRepo`, else
`dispatchRepo`) gets that repository's entry, not its own. This audit is
recorded here because
the worker handback cannot post a comment directly to that issue.

Work already promoted upstream is the exception (agent-board#735). Its
midstream pull request is closed, and an implement run can only open another
one from a new `dispatch/` branch, as composefs-rs#56's did. With `fixPlans`
(GitHub only, off by default), both briefs instead ask for a `fix` job plan,
posted on the issue as any plan is, naming the open upstream pull request
whose head is our fork's `bot/` branch, its brief ending with "Do not comment
on the pull request or anywhere else upstream." A fix run rewrites that
branch in place. The pass starts an
accepted fix plan as it starts an implement plan, without the overlap,
stacking and work-repository checks, which are about issues. It holds the
plan for the operator unless `--fix-bounds` is given and admits the pull
request's repository and head branch, the pull request is open and the bot's
from a head it may push to (its fork, or a `pr.headOwners` repository),
labelled neither `hold` nor `needs-human`, with no run in flight on it, and
the brief carries that sentence (a check of the plan, not of what the run
does). It reads the pull request again just before its first write, and then
checks `pr.ownerBranches` and the same fail-closed associated-PR guard as
stage 2: every open PR sharing the head must be in a followed repository.
It charges the next stage 2 fix round in our own space. For upstream work,
the ledger is the unique same-head midstream PR (including one closed by
promotion), verified as the bot's and not frozen. Both repositories must be
followed. With `fixPlans`, stage 2 leaves upstream PRs read-only but the
bot's own with no same-head midstream PR, on which it takes the bot's own
rounds directly ([the poll](poll.md)); a plan's pull request always has one,
so the two never start on the same pull request. Its midstream
rounds and planned fixes share that ledger's `pr.fixRounds` (2 by default). Missing or
ambiguous ledgers, unread facts, and legacy upstream markers or claims hold
the plan for operator migration rather than resetting the allowance. Neither
the claim nor the marker is posted upstream. A confirmed-unsent lease refusal
restores only its own charged comment; ambiguous sends keep their charge.
The plan is held where rounds are used or a round already started on the
head. `pr.ownSpaceOnly` does not hold it: its pull request is the bot's own,
which the bot may act on in any repository.
Without a pool of its own the plan runs on `pr.fixPools`. Its dispatch record
keeps it from starting twice; a failed run is re-run by hand, and after the
run the issue stays held as dispatched until the operator closes it or
posts another plan.

The controller can accept a triage-posted verdict list with
`agent-board triage apply --verdicts decisions.json --operator LOGIN --dry-run`.
The file is an operator-reviewed JSON array, for example
`[{"item":"OWNER/REPO#123","verdict":"proceed","decision":"Use the recommended option."}]`.
`item` accepts issue URLs, `OWNER/REPO#N`, or numbers with `--repo`.
This is explicit operator acceptance, not an automatic consumer of agent comments:
the list has no authority on its own. Preview is the default; `--apply` writes
with the controller's `GH_TOKEN`. It posts the verdict and decision, its hidden
first line `<!-- agent-board-verdict-apply -->`, then removes
`needs-human` and `needs-operator` if present, and unassigns only the named operator.
It does not close issues or interpret the verdict as another mutation. With
`assignHolds` the pass takes that comment, by a writer and not a run's
output, followed by its unassignment, as the operator's response to its
assignment (below), so that the next pass does not hold the issue again for
the verdict it answered (agent-board#826: 28 of 46 releases were undone so,
and those released before the marker existed need `triage apply` again); a
comment without the marker, or the bot's unassignment alone, releases
nothing.
To bound an accidentally oversized batch, `--max-writes` defaults to 20 and accepts
0 through 100. Each comment, label removal and unassignment costs one write;
the entire list is read and checked against the cap before the first write.
Input is limited to 1 MiB, with at most one issue read per available write.
Preview requires a read token. Duplicate items and pull requests are refused.
Errors stop the batch; completed requests are printed as JSON lines. Inspect
partial results before retrying: comments are not deduplicated on rerun, and
concurrent changes to labels or assignments are not transactionally isolated.

With `assignHolds` (off by default; agent-board#727), stage 4 waits on the
operator by assignment instead of the `needs-human` label, so that the wait
shows in GitHub's own assignment lists and notifications and the operator
never edits a label. An asking verdict assigns the operator in place of the
label (`assign OPERATOR`), with the same hold comment, three writes under
`--max-writes`: the pass unassigns the operator before it assigns them,
since GitHub records no event for a login already assigned and only the
bot's assignment is a wait. The assignment's response must name the
operator, or the step fails rather than leave a wait no one sees. A
candidate waits while the bot's newest assignment of the operator stands:
the operator is still assigned and no one has assigned or unassigned them
since, with no comment of theirs created after it, unedited or edited by a
writer only (`hold OWNER/REPO#N: assigned to OPERATOR since T; any response
of theirs releases it`, kind `needs-human`). Any response releases it: such
a comment, a close by the operator (a closed issue is no candidate, so a
close counts once the issue is open again; an issue's author may close and
reopen it, which does not count), an unassignment by anyone but the bot,
which takes triage access, or the controller's `triage apply` decision
comment (above), created after the assignment, with the bot's unassignment
of the operator since it: a writer's comment whose first line is
`<!-- agent-board-verdict-apply -->` and that is not a run's output, the one
bot comment that counts, and only with the unassignment, two signals as the
label path's answer and removal, since an agent's comment posted as the bot
can carry the marker but not unassign anyone (agent-board#826).
The board read then reads each issue's assignees too, and a candidate the
operator is not assigned to costs no read of its assignment events, which no
assignment of theirs can stand without (agent-board#789: those reads were a
request per candidate, and spent a live pass's scheduling share on held
candidates before it reached one it could start). Where the board shows the
operator assigned, or did not read every assignee, the events are read as before.
While the assignment stands, the pass takes it off itself, one write under
`--max-writes` (`…; URL answered its assignment (assigned T), so unassigned
OPERATOR`), and considers the issue as before; an asking verdict is then
answered by that comment, as by a removal above, or triaged again with no
answer on an unassignment or close. An assignment that is not the bot's,
such as the operator's own, is no wait, but an ask replaces it with the
bot's, which their response then takes off. A candidate
labelled `needs-human` is moved over: the operator assigned, then the label
taken off, three writes (`hold OWNER/REPO#N: labelled needs-human; assign
OPERATOR in its place and take it off`); should the removal fail, the next
pass moves it again. A write that fails is the candidate's `fail` line, a
read that fails an `unreadable` hold. Everything is read from GitHub: one
more GraphQL read per candidate considered, for its assignees and its newest
100 assignment, unassignment and close events, and for an assigned
candidate its comments, which its consideration reads again, as it reads
the events again to follow up an asking verdict. Where the bot's assignment
is not among those events, more of them exist and the operator is assigned,
the wait cannot be told, so that a flood of events (an author closing and
reopening their issue) cannot release it: the candidate is held
`unreadable` until the operator is unassigned. A plan's destination, and
each issue a plan's start reads again just before it, is held by an unanswered
assignment as by the label, read only: its assignment is taken off when it
is itself a candidate. The operator must be assignable in
the work repositories. Stage 5 shows an open issue assigned to the operator
as Needs human (`assigned to the operator`), whoever assigned them: the
board read has no timeline. Only stage 4's candidates move to assignments:
epics, the sweep issue and the poll's pull request stops still use the
label. On harness work (above), a standing assignment of the bot's
or a `needs-human` label whose newest verdict is not the operator's (no
verdict at all included) is released instead: the operator unassigned, or
the label taken off, and one comment starting `<!-- agent-board-release -->`,
two writes under `--max-writes`, at most 5 a pass (`…, harness work: unassign
OPERATOR, released for planning`; past that, `released in a later pass`), and
the issue considered as above. The bot's own unassignment is no response
and its comment no answer, so the next pass neither assigns it again nor
takes the release as the operator's word. The needs-you list's carried `needs-human` waits are still retired by
the label's removal, so a moved wait stage 4 did not reach in a pass drops
from it until stage 4 holds it again; and the supervisor's `/release` and
`release_listed` find nothing to release on a moved item, which only the
operator's response releases. These are left for follow-ups. GitHub only: a
Forgejo pass refuses the option.

With `triageClose` (agent-board#428), `done` instead closes the issue as
completed and `obsolete` as not planned, and the pass posts one line
linking the verdict, so the operator can reopen it: the line, then the
close, again one step of two writes under `--max-writes`, and no label.
No review follows a close, so, as the supervisor's `close` does
(agent-board#111), it closes only an issue locked from before its triage
plan was posted until now, so that no visitor could add or delete text the
triage read, and whose body and every comment were written, and edited if
at all, by the operator or the bot, none of them a supervisor agent's note
(one more read, for the body and lock events). An unlocked issue, or one
locked only later, is never closed this
way, nor is one on an earlier verdict (below), whose run start the pass does
not know. Neither is one whose body or title was edited after the verdict,
nor one with any comment posted or edited after it, an earlier comment the
operator edited, a later word or an `ask create` hold alike, but for the
triage's own dispatch record and its run's agentic-job status comment, and
the bookkeeping of any other run, which says only that it started or ended
(agent-board#724): the bot's dispatch records, and its status comments
without a hand-back reason (an agent wrote that), edited by no one else. The
verdict was about the issue as triage read it. The newest lock, unlock,
title edit and reopen are each read on their own, so that no number of other
events hides one. It also closes once:
reopened after the verdict, whoever closed it, or left open by a failed
close, which leaves the pass's line for that verdict. A close refused for a
later comment or edit waits as `needs-close` (above); the verdict labels one
any other check refuses as above, the line and the hold comment saying why.
Harness work is planned again instead. Without
`triageClose` the pass never closes an issue on a verdict; the
supervisor's `close` may, and takes the label as the pass's hold of a
`done` verdict only with that comment, and refuses any bot comment after its
triage run ended, other runs' bookkeeping included. Before opening a question,
`ask create --apply` comments on the
blocked item to invalidate any earlier verdict, even if its additive labeling
leaves the pass's existing label and event unchanged
([supervisor requests](supervisor-requests.md)). Any other verdict had
nothing to do, and the issue is triaged again only once its inputs changed
(agent-board#383), and no sooner than a day after the verdict, doubled for
each follow-up triage in a row before it (one the operator's comment
started included), up to `triageFollowUpDays`. An unchanged issue waits
for a change or the operator (`hold …: triage verdict partly, URL; nothing
changed since its triage, triaged again once something does, or once
OPERATOR comments`).

With `triageReplans` (0–10, off at 0, needs `triageFollowUpDays`), the
issue is instead triaged again once that wait passes, changed or not, at
most that many times in a row (`hold …: triaged again from T, or once
OPERATOR comments`, then `start triage …`, the brief asking again); an
unchanged issue after them waits on the operator as `needs-operator`
(`hold …: nothing changed since its triage, the N in a row that planned
nothing (triageReplans); the operator decides, or it is triaged again once
something changes or OPERATOR comments`), and a change or the operator's
comment triages it again as before. The count is of the pass's re-requests
in a row, as the backoff counts them, whatever asked for each: one a
change or the operator's comment started counts too. The concrete failure it stops is an
issue whose triage planned nothing waiting for a change nothing outside
the issue makes, such as another repository's pull request merging, while
the pools are under pace: of the 34 `triage-cooldown` holds of tracker's
pass 43003938732, 32 were such verdicts (18 `partly`, 10 `not-done`), 22
of them past their day with nothing changed (agent-board#864). Each
re-request spends a triage run, so the bound is low, and the backoff
between them stands. Caller settings in `cgwalters-forge/tracker`: set
`.github/pass.json`'s `triageReplans` to `2`. With no verdict, where the run may have
failed, the issue is triaged again `triageFollowUpDays` after the record,
changed or not, as is one whose triage plan predates this and carries no
fingerprint.

An issue triaged before the pass's own triage, as by a supervisor's
dispatch, can already carry a verdict. With `triageFollowUpDays`, before a
first triage the pass reads the newest verdict the bot posted on the issue,
unedited but by a writer. Asking verdicts use the same answer-plus-removal
rule above; the pass's own hold marker does not invalidate them, nor does
an answer without a later removal. A body or title edit still invalidates
an earlier verdict. For other verdicts it takes the verdict as the triage's
when nothing happened after it: no comment posted or edited since but agentic-job's status
comments, the bot's own other comments included (an `ask create` hold is
one), and no edit of the issue's body or title (one more read, made only
when such a verdict exists). It is then
acted on as above, but labels rather than closes the issue. Any other verdict holds
it (`earlier triage verdict …; nothing changed since`) until
`triageFollowUpDays` after the verdict, as a follow-up holds an issue whose
plan carries no fingerprint, or until someone comments or edits a comment, the body or the title;
then the first triage starts.

With `epics.focus` set to `OWNER/REPO#N`, one epic comes first; unset, every
live epic ranks as above. Exactly one epic is the default only as far as a
caller's `pass.json` sets it: agent-board has no way to guess which matters, so
leaving it unset keeps today's order. The focus epic's plan is applied and its
planning asked for ahead of every other epic's, and in stage 4 its children
(its direct sub-issues, in any work repository) are considered ahead of every
other candidate, each keeping its rank among its own. Everything else is
spillover. A candidate beyond the children is considered only with a slot still
free once they have been; another epic's planning, which is a run too, waits as
a hold of kind `focus` (`due (WHY); the focus epic OWNER/REPO#N goes first`, not
the operator's and no stall) and starts at the end of stage 4 only on the terms
of the early re-plan below: no start this pass, a slot free, one a pass, with the
epic's retry or stale intro kept. An accepted plan of another epic still applies
after the focus epic's, within `epics.maxAppliesPerPass`, since that starts no
run. A [revisit](#revisits) goes only to the focus epic's children, since nothing
asked for it. The [weekly sweep](#the-weekly-sweep)'s run is spillover.

A child held only for a pool, its plan's named pool having no room, is ready but
cannot use a slot now, and the same pool holds any other plan naming it; so
spillover starts on the pools that do have room, and held focus work never idles
the board. WIP is the pass's one slot count; there is no per-pool slot. A child
that could not be read is held or failed as any candidate is, and does not count
as ready: it may stay unreadable, and that must not idle the board. Stage 2 is
not touched: pull requests already open keep their fix and review rounds and
merge, since finishing open work is the point. The maintain digest, planned
before either stage, is not held back either.

Each pass with a focus logs one line, for example `focus:
cgwalters-forge/tracker#786: 3 ready, 2 started, 40 held; spillover allowed:
no`: children judged able to start (started, failed to start, held by
`--max-dispatch` or only for a pool), those started, and candidates this pass did
not reach, children or not, with no slot left. Where stage 4 reached no candidate,
it says so after `no`. It costs no request for a focus in `epics.repository`,
whose listing stage 3 reads anyway. One in another work repository, which needs
`epics.inWorkRepositories`, takes a read of its labels and state, and the read of
its label's author that its children need anyway; stage 3 plans only
`epics.repository`'s epics, so only such a focus's children go first. A focus that is not a live epic (closed, unlabelled, labelled by
someone else, or not an issue) is refused, not ignored: `focus error: epics.focus:
…`, a failed pass, and stages 3 and 4 plan, apply and start nothing until
`pass.json` names a live epic or drops the setting, while stage 2 and the later
stages go on. So a finished focus epic, once closed, by a person or by the pass with
`epics.close`, stops new work until the setting moves: on purpose, since falling
back would be silently ignoring it. A focus whose liveness this pass did not
read is unknown, not refused (agent-board#1045): a listed epic whose labels,
label author or sub-issues could not be read, one in a work repository whose
read the budget or the rate limit refused, or any focus once stage 3
[stopped at its share](#order-and-effects) before judging it. The pass goes on as
without a focus and fails nothing for it, saying `schedule: epics.focus
OWNER/REPO#N is unread this pass; candidates start as without a focus`, after
`focus: epics.focus OWNER/REPO#N is unread this pass, so nothing goes first: WHY`
where stage 3 got that far; the next pass reads it again.
`--replay` shows all of this: a config naming a live epic of the recording. The
setting is refused at parse on a malformed value, on a repository that could
never hold a live epic, and on a Forgejo board, whose stages do not read it yet.

Work starts from the epics (agent-board#431). Under the triage scope
`epics`, triage, its follow-ups above, re-planning below, a triage's rerun
and [revisits](#revisits) are only for the children of live epics. An
issue outside every live epic, an unparented one the operator or the bot
opened, still runs an accepted plan (its own plan comment, or with
`bodyPlans` its body's), but is otherwise held as `outside-epics`
(`outside every live epic, so not triaged (triage scope epics)`), not the
operator's; an ended triage's verdict is still acted on: it labels the
issue, or with `triageClose` may close it.
The `candidates:` line then counts these issues too (`, N unparented: run
only with a plan`), and with `sweep` set the hold adds `; the weekly sweep
lists it`: the [weekly sweep](#the-weekly-sweep) looks at them as one batch.
The scope `all`, or `triage: true` as before scopes, triages every candidate.

The inputs are a fingerprint of what the pass reads of the issue: its title
and body, the comments of anyone but the bot, its labels, Priority, open dependencies
and open closing pull requests. The bot's own comments (plans, dispatch
records, verdicts) are left out, so they never make an issue due; its other
writes, such as a Priority an epic's apply sets, do. With
`triageFollowUpDays` or `revisit`, each triage plan comment the pass posts
carries the fingerprint as read just before its start, on a hidden line
`<!-- agent-board-inputs: HASH -->` after its intro; the forge stays the only
state. A pass compares it with a fresh read only once the wait is over, at
the cost of a request for the body each pass while such an issue stays
unchanged. The sub-issues of an issue outside an epic are not read for it.

With `replanAfterDays` (agent-board#347), an issue whose newest plan is an
implement plan that was dispatched, whose run is no longer in flight, and that
is still open with no open bot or operator pull request, is triaged again to
plan the rest of it, through the same triage run and dispatch-record protocol,
with no other scheduler marker. It is due `replanAfterDays` after the plan's
dispatch record last changed: the pass does not read when the run ended, and
the run-in-flight hold already waits while it runs. Until then the issue is
held with its due time. The triage posts its own plan, which becomes the
newest and gets its own record, so each implement run is re-planned at most
once; once that triage ends, it is handled as any triage above.

Before either, when the dispatched implement plan is for the issue itself
and the issue is not held outside every live epic, the pass looks for the
pull request its run opened (agent-board#484): one GraphQL read of the
plan's repository for a pull request by the bot from the run's head branch,
`dispatch/implement/agent-run-ID`, `ID` being the run its dispatch record
names, merged into the default branch. One merged into another branch, as a
stacked slice's base, has not landed. Without one, nothing above changes; a
failed read holds the issue as unreadable. A batch's extra is left to its
batch, whose pull request is asked only to name the extras it left
unfinished. The job plan has no field saying whether a run finishes its
issue, but the run's pull request declares it: agentic-job's apply adds
`Closes #N` to every implement pull request unless the agent writes
`Part of #N` because its plan covered only part, and a reviewer merging
only an incremental part removes the closing line
([agentic-job's dispatch](https://github.com/cgwalters-forge/agentic-job/blob/main/docs/dispatch.md)).
So:

- A merged pull request that still closes the issue, as GitHub reads it (a
  closing keyword then `#N`, `OWNER/REPO#N` or the issue's URL, by number,
  so `Closes #410` is not #41), said it finishes it, and the issue stayed
  open only because the close did not happen. The pass posts one comment
  linking the pull request, on a hidden first line
  `<!-- agent-board-merged: PULL-URL -->`, and closes the issue as
  completed, logging `hold OWNER/REPO#N: its dispatched pull request URL
  merged and finishes it; close as completed`. This needs no setting. It is
  two writes under `--max-writes`, or one where the comment is there
  already, as when an earlier pass's close failed, so the comment is never
  posted twice; a preview logs the same line and writes nothing. An issue
  closed already gets no comment, and one reopened since the pull request
  merged is a person's call: it is not closed again, and is handled as
  above.
- Anything short of a close (`Part of`, `Refs`, or no reference at all) is
  re-planned at once with `replanAfterDays`, rather than when the days are
  due, its triage plan's intro naming the pull request; without
  `replanAfterDays` it stays held as dispatched. A re-plan's triage may
  still find the issue done and say so in its verdict.

Before this, a finished issue whose close did not happen stayed open: a
plan stacked on it waited, and `replanAfterDays` spent a triage run to find
it done. A merged slice that did only part of an issue waited the whole
`replanAfterDays` before the rest was planned.

With `bodyPlans` (agent-board#342), an issue in the board's first two Priority
options (P0 and P1) that has no plan comment is first read for a plan in its
own body: one `agent-board-plan` block, weighed as a plan comment is. The
body must be the operator's or the bot's, if edited last edited by one of
them, and its plan must pass the plan checks. Such a plan is treated as the
issue's accepted plan, with the same holds, target repository and pool checks.
At its start the pass reads the body and comments again, and holds the issue
if the body changed or a plan comment appeared. It then posts a copy as the
issue's plan comment and dispatches and records that copy through the plan
protocol, only while it is still the newest plan, so it runs once; from
then on the copy is the plan, and a later edit of the body changes nothing. A
body with no such block, or another author's, leaves the issue to triage. A
body plan that is invalid, or that someone else edited last, holds the issue.
An epic plan may not put a plan block in a body it writes.

The one automatic rerun is meant for infrastructure: a scheduled run that
failed before the agent's work could succeed or fail on its own (runner lost,
setup or checkout failed, broker or forge outage). With `starts`, a run that
failed before its agent session started, or whose inference token its
broker lost mid-run, is that, by the rule of
[start failures](#start-failures); without it, [`reruns`](#reruns) re-runs
any failed run once, and a second failure is left for a person.

With an accepted implement or triage plan, dispatch precisely that plan once,
its brief and kind as written (agent-board#643): an operator or planner triage
plan that steers a triage, for example with a decision as context, starts as
`start triage OWNER/REPO#N plan=ID pool=P` within the same work-repository
and target checks, WIP, pool choice (its own pool, or without one the
`triagePools`), `--max-dispatch`, lease and recheck as an implement plan, and
counts as a triage start. A triage run changes no files, so it is not checked
for overlap, stacked or batched. An invalid
newest plan does not mean “no plan”; report it, never fall back. Recorded plans
do not run again, except by the rerun above, or with `starts` once an
implement plan's run and its rerun failed on infrastructure; an operator/planner
edit or replacement is needed. A recorded triage plan whose run has ended is
never started again: with `triageFollowUpDays` it is followed up as the pass's
own triage plans are, else held as `dispatched`. Research plans remain manual
by default. `researchPlans: true` (GitHub only) starts accepted, unrecorded
research plans on their own issue through the same start path, pacing, WIP,
leases and caps as implement and triage plans. The opt-in prevents unexpected
spending on research that previously required manual dispatch. An explicit pool
is respected; without one, `triagePools` (or `planPools`) applies. Research
changes no files, so overlap/stack/batch checks do not apply. Its dispatch record
prevents another start; report follow-up and automatic research reruns remain
manual. `skipActiveWork` retains precedence as described by that setting.
`sessionPlans: true` (GitHub only, off by default) starts accepted, unrecorded
[session](sessions.md) plans the same way, but only from a comment the
operator wrote and last edited: a session is a long run over a whole
repository, so starting one is the operator's decision, not a planner's,
and the planner's session plan holds its issue (`hold OWNER/REPO#N: plan ID
is a session plan the operator did not write; …`), as does one in an issue
body, whose `bodyPlans` copy would be the planner's. Its batch is a
proposal the pass does not apply yet. The pass's own session plans, one a
day on each configured anchor issue, are [daily sessions](#daily-sessions)'
and need no `sessionPlans`; an anchor is no candidate here.
Plans for a different issue stay manual (`needs-operator`): a triage plan of another issue than the
one it is on (`hold OWNER/REPO#N: plan ID triages OWNER/REPO#M, not this
issue; …`), whose run's verdict or plan would land where this issue's
follow-up does not look; likewise a research plan for a different issue.
The maintain digest's research run is
the pass's own, not an issue's plan.

Draw among the eligible configured automatic pools, each in proportion to its
room (`target_percent * elapsed_fraction - used_percent`, or a grant's allowed
past used), counted from a floor of 1 point to a cap of 100, so a pool just
past its pace, still within its burst, keeps a small share: room 23 against
room -3 draws about 96% and 4%. The draw stays random, so every eligible pool
keeps being exercised; config order does not weight it, a duplicated name
counts once, and a draw that cannot get entropy waits.
Exclude held, exhausted, reset, missing or stale readings (snapshot older than
45 minutes or paced observation older than 30 hours), and readings more than five
minutes in the future. If none qualifies, wait;
do not fall back to a held/unknown pool. Negative room alone does not exclude a
pool if its normalized burst-aware hold is false. An explicit plan pool is
respected, not silently replaced, and must pass the same checks. Pacing applies
to planning and triage too. Capacity is filled by this same rule whether under
or over pace; there is no fill mode, retry pool or shortened planning interval.

This covers implementation from pool-less saved/body plans, epic planning,
no-plan triage and revisits; stage 2's fixes and continuations use poll pacing.
Explicit plan pools remain singleton choices and wait when unavailable. Generated
triage/revisit plans carry the selected pool through to workflow inputs; the
dispatch protocol refuses a conflicting saved plan rather than replacing the
checked pool. Manual dispatch and supervisor requests still name explicit pools,
as does the supervisor agent's own configured runtime: they are not automatic
candidate draws. No manual-only pool is newly opted in. Existing bounded cold
usage probes remain a separate opt-in path, not a missing-usage fallback added
by this selection change. Eligibility is based on known snapshots and cannot
guarantee freedom from provider 429s. In-flight jobs are not changed.

## Revisits

Triage runs once per plan, and `prune` only lists heuristic close
candidates, so an old issue done or overtaken elsewhere, or a held question
that answered itself, is otherwise never looked at again (agent-board#374).
With `revisit` set (off unless set), stage 4 ends by spending the slots its
starts left free on a sample of old candidates:

1. It does nothing with no slot free (`revisit: no slot free`), no room on
   a revisit pool, `revisit.pools` or else `triagePools`, by the rule of
   [scheduling](#scheduling) (`revisit: no pool: why`), or past the pass's
   time bound. A pass that held every new run earlier (WIP, pools, budget,
   another pass) never gets here.
2. Of stage 4's candidates, an issue is due once nobody has touched it (its
   `updatedAt`, which the board read asks for only with `revisit`) for
   `revisit.afterDays`, or for `revisit.heldAfterDays` where a person holds
   it (`needs-human`, `needs-design`, board Blocked). A closed issue, one
   whose labels or pull requests could not all be read, one with an open
   pull request of the bot's or the operator's and one with a run in
   flight, this pass's starts included, are not; nor is one stage 4 held
   for the operator this pass (`needs-operator`), such as a plan it never
   starts, which would otherwise win every draw and wait to start
   (agent-board#701). A person's hold and open dependencies do not keep it
   off.
3. Up to three times the most `revisit.perPass` may be (15) of them are drawn in order without
   replacement, each by weight: focus, times its own Priority, times its
   silence. With N Priority options, focus is (N + 2) to the power of its
   live epic's Priority counted down from the board's first option (with
   P0 to P3: 6⁵ for P0 down to 6¹ for unset), so at equal silence one step
   of the epic's Priority outweighs any difference of its own; an issue outside a live
   epic has focus 1, the least, but stays eligible (not under the triage
   scope `epics`, which revisits only the children of live epics). Its own Priority counts
   down likewise (5 to 1 with P0 to P3), and silence is how many of its days
   it has been untouched, 1 to 4. The draw is seeded by the pass's run id
   (the clock outside Actions) with a generator in the code, and logged as
   `revisit: 9 due, seed 4242, drawn: OWNER/REPO#N (weight 38880), …`, so
   the seed and the board the pass read (`--record`) reproduce it.
4. Each drawn issue in turn, until `revisit.perPass` are revisited or no
   slot is left, reads its comments and is left alone, the next draw
   taking its turn,
   (`revisit OWNER/REPO#N: why`) where a writer's revisit plan comment
   changed less than its days ago, where its newest plan has not been
   dispatched (a revisit's plan would replace it) or is invalid, where its
   last revisit gave a verdict less than 90 days ago and its inputs are
   those that revisit's plan carries (`nothing changed since its revisit`,
   see [scheduling](#scheduling); the code it is checked against may have
   changed, so not for longer), or where no revisit pool
   has room. Otherwise it gets a triage run as
   [scheduling](#scheduling) starts one, `start revisit OWNER/REPO#N
   pool=P`: rechecked just before (with the same holds as step 2), its plan
   posted after `The board pass asks a triage run to revisit this issue`
   and dispatched by the plan protocol, within `--max-dispatch`, WIP and
   pacing. That comment is the record of the revisit; the dispatch record
   keeps it from running twice.

The run's brief asks it to check the issue against today's code and board
and do one of: close it as done or obsolete, citing the evidence; post an
implement plan for what is left; or, for a held issue, restate its question
with today's facts, or say how the evidence answers it. Its outputs go
through agentic-job's check and apply like any triage run's, so a close
happens only where the caller's bounds for its triage runs allow one; the
pass itself closes nothing for it but on a verdict with `triageClose`. With
`triageFollowUpDays` the brief also asks for a verdict, and the revisit's
plan is then followed up as any triage plan is.

### Repairing questionless holds

The concrete failure this addresses is a needs-you card that says only
`labelled needs-human`, or repeats a question superseded by a newer verdict.
On GitHub, `revisit.repairQuestions: true` also admits recently active
person-held candidates to the existing revisit draw (default false). After
reading their complete bounded comment thread, the pass uses the same
authenticated summary parser as needs-you, then the board's `Q:` question.
If that contains a question mark, a recent issue is left alone; otherwise
it can receive repair triage. This is a heuristic, not proof of a real decision.

Repair uses the same maximum 15 draws, `perPass` cap (1–5), spare WIP slots,
pool selection, request/time/write limits, pending-plan check, revisit
cooldown (`heldAfterDays`, else `afterDays`) and unchanged-input deduplication.
Missing update times, future update times and unreadable threads cannot
admit a repair. No hold is cleared by this path. The brief asks for a
`Decision needed:` line with the decision and options, or evidence proposing
release through existing policy, never an invented question. The posted
revisit plan and dispatch record are the pending repair's provenance.

The option does not expand stage 4's candidate or epic scope, inspect held
pull requests outside it, or guarantee every placeholder gets a run in one
pass. Existing needs-you quality diagnostics remain until a question is
recovered or the hold is released. Forgejo rejects this option; its existing
age-based revisits are unchanged. Deployment and a later live health report
are required to prove queue-wide improvement.

## The weekly sweep

Under the triage scope `epics` no issue outside every live epic is triaged
on its own (see [scheduling](#scheduling)), so one sweep a week looks at
them together (agent-board#431). Under the scope `all` the sweep runs too
(agent-board#755): those issues are triaged on their own as well, and its
batch still offers each a live epic to attach to. Without `triage` the
configuration is refused (`sweep needs triage`). With `sweep` set (off unless set), stage 4
ends, after its starts and revisits, with the sweep. Where stage 4 starts
nothing (every slot taken, no pool, the weekly budget reached), an open
sweep is still applied, finished or labelled (step 4), which takes
no run, on a board read for it; its run is not started, no new sweep is
filed, and an epic its reply names is read as stage 4 would read it, where
it is a parent on the board. A Forgejo pass keeps these steps but holds its
records in unedited bot comments instead of the issue body and an edited
comment ([Forgejo](forges.md#the-weekly-sweep)):

1. Before stage 4 reads its candidates, the pass looks in
   `sweep.repository` for the newest issue of the bot's whose body starts
   with `<!-- agent-board-sweep v1 -->`: among its open issues first, else
   among those filed since this week's due time, open or closed, each up
   to three pages of 100, pull requests included. It leaves that issue out
   of the candidates: its run is the sweep's to start. A list that cannot
   be read, or that goes on past three pages, fails the stage's sweep
   (`sweep error: …`): no sweep is filed or started, and the issue is then
   not left out.
2. With none open, a sweep is due from `sweep.weekday` at `sweep.hourUtc`
   each week, unless one was filed since (`sweep: this week's, URL, is
   closed; the next is due from T`). It then files one issue in
   `sweep.repository`, `Weekly sweep: N issues outside the epics`, one
   write within `--max-writes`, nothing in a preview (`sweep: file …; a
   preview files nothing`). It lists the candidates outside every live
   epic, those nobody touched for longest first (the board's `updatedAt`,
   which the board read then asks for, else when they were opened), at
   most `sweep.max`, each as a link and in one `agent-board-sweep` JSON
   block, `{"schema": "agent-board/sweep/v1", "due": T, "issues":
   ["OWNER/REPO#N", …]}`. It lists only issues of `sweep.repository` and
   of repositories read as public: an issue of another, private or of
   unread visibility, is left out (`sweep: N issue(s) outside the epics
   are in repositories not read as public, …`), since the sweep issue and
   its run's reply would show it to other readers. Only the bot's token
   files it, as only the bot's issues are found again. The pass does not
   put the issue on the board and gives it no parent; its marker, not its
   Priority, keeps it apart. So at most one sweep is filed in each weekly
   window, and none while one is open.
3. While it is open and has no plan, its one triage run starts below all
   other work, unless it lists an issue of another repository not read as
   public (`it lists an issue of OWNER/REPO, not read as public; no run
   starts`, labelled `needs-human`): with a slot left (`sweep URL: no slot free; it waits`),
   every pool of `triagePools` under its pace, room above zero by the rule
   of [scheduling](#scheduling) (`sweep URL: waits for every pool to be
   under its pace: …`), and the weekly budget not reached. It is started
   as stage 4 starts a triage run, within `--max-dispatch`, WIP and
   pacing, its plan posted after `The board pass asks a triage run to
   sweep the issues outside the epics listed here.` and recorded by the
   plan protocol (`start sweep OWNER/REPO#N pool=P`). Its brief asks for
   exactly one comment on the sweep issue, with a line per listed issue
   and one `agent-board-sweep-verdicts` JSON block, `{"schema":
   "agent-board/sweep-verdicts/v1", "items": [{"issue": "OWNER/REPO#N",
   "verdict": "done|obsolete|attach|question", "epic": …, "reason": …,
   "question": …}]}`, naming the live epics the pass read of
   `sweep.repository` and of repositories read as public (the plan is
   posted on the sweep issue), and no write to the listed issues.
4. Once its run is no longer in flight, the pass reads the newest comment
   after its dispatch record that the bot wrote, edited by nobody else,
   holding that block; a body somebody else edited, or no such reply, is
   left for a person (`sweep URL: …; a person …; label needs-human`), as
   are comments that cannot be read (past their page bound, say), a plan
   that cannot be used (invalid, or edited by another account), one with
   no dispatch record and a reply that cannot be read: the
   label, one write, is how the operator learns it is stuck. Only listed
   issues count, the first item for each, and a listed issue the reply
   has none for is a question (`the sweep gave it no verdict`). `attach` to a live epic the brief named
   attaches the issue, still open and without a parent on the board, to
   it through the sub-issue API (one that is a sub-issue of that epic
   already counts as attached); an `attach` to anything else, and an
   unknown verdict, become questions. `done` and `obsolete` are not
   closed by the pass: they are listed for the operator to close, with
   their reasons, as are the questions. A closed issue is left out; as the
   board holds open issues only, the pass reads the state of one it does
   not hold, and lists one not read as closed with its verdict, unapplied.
   The visibility of each listed issue's repository is read again: one no
   longer read as public is listed without its verdict, which may hold
   what the run read there after it turned private, and not attached.
   Then one comment on the sweep issue, whose hidden first line
   `<!-- agent-board-sweep-applied: ID N -->` names the reply and counts
   what is left, says what was attached and what is left. The pass adds
   it and then edits it, and reads only one the bot edited last: the run
   posts as the bot too, but cannot edit a comment, so a marked comment of
   its own is not taken for the pass's. With
   something left the sweep issue is labelled `needs-human`, else it is
   closed as completed. The attaches, the comment's two writes and the
   label or close are taken together within `--max-writes`, or none of
   them, and only with the bot's token; a preview writes nothing (`sweep:
   attach …; a preview writes nothing`). The
   comment ends the sweep: later passes only say it waits for the operator
   to close the issue, after labelling or closing it where a pass stopped
   between the comment and that write, and no new sweep is filed while it
   is open. The live epics are those stage 3 read in `epics.repository`
   and the parents stage 4 read.

## Daily sessions

With `sessions` set (off unless set), stage 4 starts, before its per-item
starts, [session](sessions.md#daily-sessions) runs by activity since the last
session, busiest first (agent-board#862). `sessions.activity.threshold` defaults
to 5, `sessions.minHours` floors starts at 12 hours and `sessions.idleDays`
retriages idle repositories after 7 days. Initial idle enrollment is name-hashed
across that interval. `sessions.maxStarts` caps attempts per pass at 1 by default,
under ordinary pool pacing; deferred sessions remain eligible. The first anchor
comment page also reads bounded activity fields, without extra requests; see
[sessions](sessions.md#daily-sessions) for weights and coverage limits. Every
repository logs its score, last session and start/hold reason, or unread when
the pass cannot reach it. `sessions.repositories` names work repositories (strings
or organization entries). The pass finds or creates one open issue labelled
`agent-board-session` in each; duplicate anchors refuse the session and are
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
since the day's due time; see [applying a batch](sessions.md#applying-a-batch).

## Reruns

To avoid enabling failed agent/review recovery and stacked-retarget branch
updates merely to retry CI, set `pr.checkReruns: true` (absent or `false` is
off). It enables only the existing pre-fix failed-check retry and its recovery
wait below, within the same receipts, one retry per head/check and write caps.
It does not enable review-job, fix/rebase/continuation, triage or implement
reruns, or stacked-retarget updates. A completed second check failure follows
the normal fix/stop path. Legacy `reruns: true` retains all its effects,
including check retries even when `pr.checkReruns` is absent or false. Neither
setting classifies infrastructure failures or starts fresh CI. Forgejo refuses
`pr.checkReruns`, like the other stage 2 options.

A run that failed for a reason outside the work waited for a person: a
review job failed during a usage outage left a green pull request at review
required for three hours, and two failed triage runs waited 17 hours for the
operator's “Rerun failed jobs” (agent-board#396). With `reruns: true` (off
unless set), the pass asks GitHub to run a failed run's failed jobs once
more (`POST …/actions/runs/ID/rerun-failed-jobs`): the same run, inputs and
event. It does not tell an outage from the agent's own failure, so it does
this once, on the run's first attempt (`run_attempt` 1). For agent and review
runs a second failure is a person's; the attempt number on the forge records
their rerun. Required-check reruns also record the head in the PR's
`tracker-poll` marker, as described below. Only
a run created in the last day, and so ended in it, is re-run: switching
`reruns` on re-runs no old failure, a refused rerun (`-> not re-run: GitHub
HTTP status 403: …`, such as for a run too old) is not asked for again after
that day, and the workflow a rerun runs, as its first event had it, is at
most a day old. A run created earlier that failed only now, after waiting for
a runner, is a person's. A second failure is a person's at any age.
An agent run is re-run only on the conclusion `failure`: cancelling a run is
how a person stops one. The review job, which pushes nothing, is re-run when
cancelled too.

* **Review job, stage 2.** For the bot's pull request from its fork whose
  head waits with no verdict (`wait: no approving review of the head yet`),
  the pass reads the newest ten `pr.reviewWorkflow` runs on
  `pull_request_target` for the head, one request. Where the newest failed,
  no review at the head cites it, and it was created after the base last
  changed (re-run, an older one would run the old base's workflow), it is
  re-run as the bot:
  `review rerun OWNER/REPO#N SHA: the review job's run URL ended (failure)
  with no review of the head, so its failed jobs run once more -> re-run`.
  That is a write step within `--max-writes`, paced as a fix round on the fix
  pools (`-> not re-run: why`). Once a head: where any run read was re-run
  already, it is `needs-human: the review job's run URL ended (failure) again
  after a rerun, …`, and where ten were read, so that an older one re-run may
  have been left out, `needs-human: … which has more runs than the 10 read
  for an earlier rerun; …`. A repository whose runs read answers 404 has no
  such workflow: the head waits for the operator's review, and the pass says
  `OWNER/REPO: no WORKFLOW workflow (404), so only the operator's review
  counts` once, with no error (agent-board#1088). A misnamed
  `pr.reviewWorkflow` reads the same. With `pr.reviewPools` it takes the runs the
  pass started instead, and is a dispatch within `--max-dispatch` and
  `wip` ([reviews](#reviews)).
* **Required checks, stage 2 (agent-board#413).** Before spending a fix round
  or stopping the bot's pull request from its fork, rerun the Actions runs
  named by its failed checks once per head and check (workflow ID, event and
  name; [receipt and recovery details](poll.md#failed-checks-before-fix-rounds)). This uses the existing failed-check
  selection: with a merge queue, required checks (or all checks where none
  are required); without a merge queue, all checks, including optional ones. Each
  job URL must be in the PR's repository; the job's run must be completed with
  `failure`, on attempt 1, created in the last day and for the current head in
  that repository. Distinct runs are rerun once, using the bot's token, with
  reads bounded by the existing check-rollup and pass request limits. An
  operator answer, stack operation, explicit queue stop or running fix round
  is not displaced.
  `check rerun OWNER/REPO#N SHA: failed jobs ci (run ID) at head SHA, … -> re-run`
  logs the jobs and head. The claim, marker and rerun requests together are
  one write step within `--max-writes`, not a fix round or agent dispatch.
  The marker records `checks_rerun: SHA`, selected `checks_runs` IDs, `checks_keys` identities and the
  reservation time `checks_at` **before** the rerun requests, so an
  interrupted pass or refused request cannot buy another retry; authenticated
  older markers also prevent a reset, fresh run ID or return to that head buying one
  for the same check. Legacy head-only receipts reserve the whole head.
  Subsequent polls read those runs: stale attempt 1 results and in-progress
  retries wait rather than spending a fix round or stopping. A completed
  second failure spends a fix round or stops as before; successful retries
  wait for the check rollup to catch up, then use the normal approval and
  merge gates. A request still on attempt 1 after ten minutes, or an orphaned
  claim older than ten minutes (or without a readable time), stops for a
  person without repeating the POST. In-progress retries and stale rollups
  stop after a day from reservation. Legacy receipts without run IDs also
  need a person. A new head gets its own chance.
* **Fix, rebase and continuation rounds, stage 2.** A round whose run failed
  and pushed no new head is re-run with the dispatch token that started it,
  paced on the round's pool and within the fix bounds, before the poll would
  label it `needs-human`:
  `run rerun OWNER/REPO#N SHA: fix round 1's run URL ended (failure) and
  pushed no new head for SHA, so its failed jobs run once more (why) ->
  re-run`. That is a dispatch within `--max-dispatch` and `wip`, so it
  takes a WIP slot from stages 3 and 4. A round a broker outage
  failed is still given back first; one that failed again is `needs-human`
  (`… ended (failure) again after a rerun …`).
* **Triage and implement runs, stage 4.** Stage 4 lists the caller
  workflow's runs created in the last day that failed, the newest page (one
  request). A candidate with no person's hold or run in
  flight, whose newest plan's dispatch record names one of them, gets
  `run rerun OWNER/REPO#N: its implement run URL ended (failure), so its
  failed jobs run once more pool=P run=URL` in its turn, checked as a start
  of its plan is now: the plan's item in a work repository and not held,
  the overlap check, a WIP slot, the pool its run's title names under the
  rule of [scheduling](#scheduling), `--max-dispatch`, the recheck of the
  candidate and the plan's item, and with `leases` a lease taken at the
  request and bound to the run once GitHub accepts it. A triage plan's run
  is re-run only where the plan is the candidate's own; any other plan's, a
  stacked plan's, whose base may have moved, and a batch's extra's are held
  for a person (`needs-operator`). A refused rerun holds it (`other`, `…;
  its rerun was refused: HTTP 403: …`). One that failed again holds the
  candidate for that day (`needs-operator`, `hold OWNER/REPO#N: its
  implement run URL ended (failure) again after a rerun, so it waits for a
  person`); after that it is held or followed up as before. An epic's
  planning run keeps stage 3's own retry.

`reruns` also lets a stacked pull request go on once the one below it merged
and it was retargeted: an approval from before its base changed does not
merge it, and where GitHub reports its head behind the new base
(`mergeStateStatus` `BEHIND`, which it does where the base requires branches
to be up to date), stage 2 rebases it onto the base (`update: approved before its base
became main; …, so it is rebased onto main -> brought up to date with
main; …`, one write step, one pull request a base each pass), whose push asks
the review job for a review against the new base. A conflict is a rebase or
fix round as before; a head not behind still goes to `needs-human`.

### Unstall

misctool's review job failed on every run for weeks, for want of the
repository variables its wrapper needs, and five pull requests waited
for a review that could not post; misctool was not in `follow`, so the
pass never saw them. Approved pull requests sat unmerged, and drafts were
held for the operator after one failed continuation (agent-board#666).
`pr.unstall: true` (off unless set) closes those gaps, each where a pull
request would otherwise wait with nothing to say so:

- The configuration is refused unless every `workRepositories` entry is in
  `follow` (case-insensitively), so a repository runs open pull requests
  in is never one whose pull requests nobody merges, fixes or surfaces.
- The review job's failed run is re-run once as with `reruns` (the review
  job bullet [above](#reruns), and with `pr.reviewPools` its runs the pass
  started), without the rest of `reruns`. A failed run too old to re-run,
  which `reruns` leaves to wait, is a stop instead: `needs-human: the
  review job's run URL ended (failure) with no review of SHA, too long ago
  to re-run; re-run or review it`. A second failure is a stop as before, so
  the label puts it on the needs-you list.
- A `mergeAuthors` pull request from a branch of its base repository
  (not a fork, which the bot cannot push to) that is approved, green and
  behind a base that requires it up to date is rebased onto it as the
  bot's own is ([the poll](poll.md#configuration)), rather than left to its
  author. The rebase rewrites the author's commits, and Dependabot stops
  rebasing a pull request someone else pushed to. The new head needs the
  operator's approval again before it merges. An
  approved, clean pull request is merged or queued in the same pass as
  before.
- A draft whose continuation rounds are used up, or whose continuation
  ended without moving its head, gets one fresh continuation round on a
  fix pool other than the last round's (any fix pool where there is only
  one, paced as a fix round is), before `needs-human`: `continue: … , so
  a fresh continuation round on another pool`. It counts as the round
  after the last, so it is given once until a person resets the rounds; a
  `continuation.rounds` of 0 gets none, and a draft with no checkpoint, or
  an unreadable one, still goes to `needs-human`. A continuation run that
  failed early also takes this round, numbered after the last, so the
  rounds it skipped are not given afterwards; its pool is a fix pool, not
  the checkpoint reason's `continuation.pools` entry.

It adds no new kind of write: re-runs, branch updates and continuation
rounds keep their claims, `--max-dispatch`, `--max-writes`, the fix
bounds and pacing. Forgejo refuses it, as the other stage 2 options.

## Start failures

On 29 October every agent run failed for four and a half hours at the same
step, before the agent session started (agentic-job's `run` said `the run did
not start: …`, its exit state 4). The pass dispatched three runs into it,
recorded each plan as dispatched, held those issues for two days, and told
nobody (agent-board#440). With `starts` set (off unless set; it needs
`epics.repository` to be `dispatchRepo`, as its issues name that
repository's runs), stage 4 does three things.

A run failed before its agent started where, in its latest attempt, the
agent's step (`Run ./.agentic-job-source/run`) failed with an annotation of
agentic-job's that begins `the run did not start` or `agentic-job run ended
with exit state 4`, or where that step did not run and the first failed
job has no failed step (a lost runner), failed at its setup or checkout,
or failed at a step listed before the agent's. An agent's step that ran
otherwise, cancelled at a timeout say, had started, whatever failed after
it. A job of the caller's own that fails at its own steps, such as a
policy refusal, would fail the same way again, so it is not one. Its first
error line is that job's first failure annotation, else the job and step,
and the breaker compares it exactly. Telling costs two reads a run, once a
pass: its jobs and that job's annotations, and for some a third, below.

A run whose agent had started fails on infrastructure too where the
inference proxy lost its token mid-run, as when its broker is redeployed:
the agent's requests are refused from then on, and its plan was not tried
(agent-board#449). agentic-job has no exit state of its own for that, so
where the agent's step failed with exit state 1 or 3 (`agentic-job run
ended with exit state 1` or `3`), the pass reads that job's log, a third
read of at most 4 MiB, for agentic-job's own line `warning: the inference
proxy at URL no longer knows this run's token (HTTP 401; did it
restart?)` at the start of a log line, after the runner's timestamp. A log
that cannot be read, gone or longer, does not say so, and a later pass
reads it again. Its first error line is then always the same, `the
inference proxy no longer knew the run's token (HTTP 401; did it
restart?)`, and lines below say the run `lost its inference token
mid-run` where others say it `failed before the agent started`. The
agent's condensed output in that log has lines of its own, so an agent
that printed that line and failed could earn its run the same one rerun
and its plan a release, each time two runs within WIP and the pass's
caps, as a broker restart would; an annotation of agentic-job's, which
the agent cannot write, would close that. Either is a run that failed on
infrastructure below.

1. **The run is re-run, and its plan not spent.** Stage 4 reads the failed
   runs of the last day as [reruns](#reruns) does. A candidate's run that
   failed on infrastructure gets the one rerun of
   [reruns](#reruns), checked as it is there, with or without `reruns`:
   `run rerun OWNER/REPO#N: its implement run URL failed before the agent
   started (LINE), so its failed jobs run once more …`. Where the rerun
   failed on infrastructure too, an implement plan's dispatch record is
   released as a refused dispatch's is: the bot edits it to say how the run
   failed, without its marker or the error, which
   readers of the issue's repository may not see. The plan then starts
   again on a later pass as any undispatched plan does (`hold OWNER/REPO#N:
   its implement run URL failed before the agent started again after a
   rerun (LINE), so its record is released and its plan starts again`), one
   write within `--max-writes`; a preview releases nothing. A triage plan's
   run is re-run but not released. A run that
   failed later is left to `reruns` as before. Only the day's failed runs
   are read, so a run that failed earlier stays spent.
2. **A breaker.** Before it starts anything, stage 4 reads the caller
   workflow's newest 20 runs, one request. Where the newest
   `starts.breakerRuns` (default 3) that ended, across issues and kinds,
   all failed on infrastructure with the same first error line, it
   starts nothing (`breaker: the newest 3 runs failed before the agent
   started: LINE (URL, …); stage 4 starts nothing until a run starts
   cleanly, and probes it from T`). A run in flight neither trips nor
   clears it. An hour after the newest run read was created or last
   started (a rerun keeps its creation time), it lets one run start to
   find out whether the cause is gone (`…; one run starts to probe it`);
   one that fails the same way keeps it tripped, and the next probe waits
   another hour. Any run that ends otherwise among those newest,
   succeeded or failed otherwise once its agent started, clears it. Stage 2's fix
   rounds are not stopped. A breaker that cannot be read holds every start,
   as an unreadable hold does.
3. **A stall alarm.** Where stage 4 starts nothing with slots free, stage 2
   and 3 started nothing either, the newest run was created or started at least
   `starts.stallAfterMinutes` (default 60) ago, and a candidate was held as
   `other` or `unreadable` (not a person's hold, nor a wait on a pull request,
   run, date, overlap or pacing, which end by themselves), it says so
   (`stall: nothing started since T, with N slot(s) free and M candidate(s)
   held as unreadable`). A quiet board then does not look like a healthy
   one.

Each alarm is one issue of the bot's in `epics.repository`, labelled
`needs-human`, whose body starts with `<!-- agent-board-alarm: breaker -->`
or `<!-- agent-board-alarm: stall -->`: the breaker's names the error line
and the runs, the stall's the time and the hold kinds but not the
candidates, whose repositories may be private. The pass finds them among
the bot's open issues there, up to three pages of 100 (more is an error,
`alarm KIND error: …`), files one where it is raised and none is open
(`alarm breaker: file "…" in OWNER/REPO`), edits its body where the text
changed (`alarm breaker: update URL`), and closes it as completed once the
breaker clears or nothing stalls (`alarm stall: close URL, cleared`): each
one write within `--max-writes`, only with the bot's token, and none in a
preview. A pass that stops before its candidates (WIP full, no pool, the
budget, another pass) leaves the stall's issue as it is.

## Stall alarms

Holds the pass logs accurately on every run can still be a stall nobody
sees: one refused epic plan once held nine others for over 30 hours
(agent-board#453). So, wherever `holds` is set (agent-board#454), the pass
reads its published snapshot before it builds the next, and carries two
times over from it. Each hold's `since` is the published one's where the
same hold was there: the same `item`, `epic` and `kind`, and the same
`reason` once each RFC 3339 time in it (`2026-10-28T18:24:18Z`, with or
without fractional seconds or an offset) is set aside, so that a hold whose
only change is a time is not new, while a new plan (`plan 6477159836@T`
after `6477159835@T`) is. Otherwise `since` is the snapshot's `at`. A pass
whose stage 4 did not get as far as its candidates (`candidates` null: the
WIP limit, pools or the budget held every new run) keeps the published
item holds, and the entries for parents that are not live epics, as they
were, as the last it read, with any alarms already raised on them, so that
a WIP-full pass does not start their `since` again; it raises no new alarm
on a hold it did not read. The pass's `progress_at` is the snapshot's `at`
where this pass, applying, started a run that did not fail to start and
that `--max-dispatch` did not hold (stages 2 to 4, `started` above), applied an epic plan that changed something, or merged
a pull request or added it to a merge queue; otherwise the published
one's, or `at` where there is none. A time that does not parse, or is later than
`at`, carries nothing over. Either alarm is one more entry of kind
`stalled`, with `operator` true so that the control app shows it as the
operator's, and a `stall …` line in the pass's log:

- **The same hold too long.** A hold of kind `other`, `unreadable` or
  `overlap`, the ones that say the pass itself is stuck, on an epic stage 3
  holds or on a candidate at the board's first two Priority options (P0
  and P1; those names where stage 4 did not read the board), that has had
  the same `since` for `stall.holdHours` or more. Its alarm follows it, on
  the same `item`, `url`, `epic` and `priority`, `since` the hold's, and
  says `stall hold [epic ]OWNER/REPO#N: the same hold for H hours or more,
  since T: REASON`, the reason with its times as `<time>` and cut to 300
  characters. Past ten such alarms, one more entry on the holds issue
  counts and names the rest, which have their lines. Holds that wait by design are exempt: every hold that
  already waits on the operator, and `needs-human`, `needs-issue`, `needs-close`,
  `needs-design`, `blocked`, `closed`, `waiting-on`, `pr-open`, `in-flight`, `dispatched`,
  `triage-cooldown`, `epic-not-live`, `outside-epics` and
  `overlap-ignored`. So is an `overlap` hold whose every pull request this
  pass saw move, or wait on a person ([blockers](#blockers)): the pull
  request's own line, and then its one card, says it in place of an alarm
  on each item it holds.
- **No progress.** Where stage 4 has candidates free to start and
  `progress_at` is `stall.idleHours` or more before `at`, one entry on the holds issue
  itself (`item` `holds.repository#holds.issue`, its `url`), `since`
  `progress_at`: `stall idle: no apply, dispatch or merge for H hours or
  more, since T, with N candidate(s) free to start; see the pass log URL`.
  A candidate is one stage 4 ranked (not a child under a parent that is
  not a live epic, nor an item it could not read before ranking), and it
  is free unless held for a reason that waits by design, or on the
  operator, as above: one in flight, with a pull request open, or
  waiting on another is no stall. Past a hold of every new run (`pools`
  partway through, say) only those held for a reason that stalls count. The log is the
  GitHub Actions run of the pass that first said so (none outside one),
  kept while the alarm stands, since the control app links only an
  item's own issue.

Neither reason counts the hours gone by, so a snapshot that stays stalled
stays the same and is not published again. Each pass works the alarms out
afresh, so one clears itself once its hold changes, or once a pass makes
progress or has no candidate free to start. A preview says them too but never makes
progress of its own.

Past the snapshot's [cap](#decisions-and-review-draft-inbox-sources), the holds the first alarm watches
(of a kind that stalls, on an epic or at P0 or P1, not waiting on the
operator) are left out only after every other hold that does not wait on
the operator, and the alarms after them, each together with the hold it is
on, then the two on the holds issue, so that alarms never keep the holds
from being published and no alarm is kept without its hold. A hold left out
loses its `since`, so its clock starts again, but only once every hold that
goes before it is out. The stalled holds past ten, which only the holds
issue's alarm counts, go with the watched holds, before any alarm, and that
alarm's count falls as they are left out.

`progress_at` is kept only in the published comment, so the holds publish
of a pass that made progress may go one past `--max-writes`
([what is built](#what-is-built)), which an epic plan's apply often fills.
A pass that made progress and publishes nothing all the same (stage 3 or 4
failed, its request or time budget is spent, `--max-writes 0` held it, the
write failed) loses it: the next pass that publishes may raise an idle
alarm from the older `progress_at`, which the next pass that makes progress
clears.

### Stalled-head reporting

On GitHub, `pr.stalledHeadReports` adds a `; stalled-head: ` JSON suffix to the logs
of up to that many (at most three) ordinary `needs-human` stops per pass, in
poll order. It is off by default. A stop is reported when the PR's ordinary
fix rounds are spent: the budget is exhausted with checks still failing, or
the last ordinary round's run ended without pushing a new head. The
diagnostic round does not count as an ordinary round. The record names the
repository, PR, exact head, ordinary fix rounds used and their configured
limit, the fix marker's `diagnosed` flag, any run ID already in the bot's fix
marker, and the failed checks. `diagnosed` records that the diagnostic round
was given, and is set before its dispatch, so it is not evidence that a run
started. The failed checks are those the stop judged; for a promoted fork PR
they may be the upstream publication's, named with an `upstream owner/repo#N: `
prefix, so the receipt does not attest that they ran at `head`. A check's `untrusted_reported_url` is the
integration's reported URL, or null if none was reported. It need not point to
a job log or even to GitHub; do not fetch it automatically. The `mode` field
distinguishes `preview` (a stop the pass would take) from `apply` (a stop it took).
Only public PRs in the caller's own space are reported. Apply omits the
receipt if the existing pre-write reread cannot confirm the same open,
public head and a complete label page without `needs-human` or a hold. Explicit `--pull`
runs and already held or labelled PRs are not reported. An empty last round
that `pr.supervisorHolds` turns into a supervisor stop is reported too. Read
receipts from the command's stdout, not a combined job log. The stdout
renderer escapes the delimiter's colon as `\x3a` in all diagnostic prose,
even when there are no receipts. A receipt starts at the delimiter's first
occurrence on its line. Parse the JSON after that delimiter; Actions command
introducers are escaped on the wire without changing decoded string values.

The receipts are a lossy, capped sample, not a complete feed: stops past the
cap and stops a pass caps or holds are not reported, a PR already stopped is
not reported again, and nothing records which heads were reported. The log is
informational, not authorization to act on a PR.

This only annotates the poll's output. It adds no API reads, PR writes, or
start reservations. Repeated-review classification and agent diagnosis are
deferred: the ordinary research job can publish to arbitrary items in the
target repository, so it is not suitable for automated diagnosis of PR text.
The [stalled-item diagnosis](design.md#stalled-item-diagnosis) design proposes
a bounded replacement.

## Blockers

An overlap hold keeps an issue waiting for the bot's open pull request that
changes what its run would. An idle draft or PR labelled `needs-human` or `hold`
can be waived by `overlap.staleDraftHours`, as above. Other stopped PRs still
hold; the stall alarm used to say the same thing once for every item held
(agent-board#482: a broker pull request conflicting since 19 October held three issues). With
`overlap` set, each pull request stage 4's overlap holds name is looked at
once a pass, however many items it holds, after the candidates, and either
moves on or gets one card. The hold itself stays: its items wait as before.

The pass moves only what it follows. In a repository in `follow`, stage 2
has already decided the pull request's step, and that is its one action
this pass: a fix round where it conflicts or changes were requested (a
rebase round where only a conflict stands on an approved head), within the
fix rounds, `pr.rebaseRounds`, `--fix-bounds` and pacing, a review start
with `pr.reviewPools`, or a merge, under `--max-dispatch` and `--max-writes`.
Its marker keeps a head from getting a second round on a later pass. The
line is `blocker OWNER/REPO#N: stage 2 moves it (ACTION: REASON); it holds
ITEMS`. A wait stage 2 follows by itself (a round's run, checks pending,
mergeability not known yet, ahead in the merge queue, a broker outage, a
check rerun, the review job's run, or a pull request already queued or set
to auto-merge) counts as moving only for `overlap.staleHours` since the later
of the head's last movement (commit or review) and the wait's start, where
known. A round uses the latest of its dispatch marker, run creation and current
attempt's start time; a check rerun or review reservation uses its claim/receipt
time, and a listed review run uses its creation or current attempt's start time.
An outage uses the later of its window's start and the round/run start, so an
old outage does not make fresh work immediately stale. Checks pending,
mergeability and queue waits have no separate start and keep the head's
clock. Wait kinds come from the poll's decision, not its reason text. After
that interval the line is `… stage 2's step has not moved it in
H hours (…)` and its items' holds stall as before. So do they where the
step was not taken (`… stage 2's step did not run this pass (…)`: a cap,
pacing, the poll's dispatch limit, a refused merge, another pass first).
Any other wait needs a person. The pass doesn't start runs or make writes of its own
here.

Otherwise only a person moves it: stage 2 stopped it, left it to its author
(the bot's pull request from a branch of the base repository, which gets no
fix round), it waits on the operator's approval or on a review against a changed
base, or its head waits for a review that has not come (the pass starts
none without `pr.reviewPools`); or its repository is outside
`follow`, so the pass reads it (state, mergeability, review decision and
times, one request, at most ten pull requests a pass) and never acts on it.
Once it has stood still for `overlap.staleHours` (since its head's commit
or its last review, the later, and its opening where the pass reads it
itself; an age that does not read is no younger), it gets one entry of
kind `blocking` in the hold snapshot, on the pull request: `only a person moves it at HEAD (WHY)`, with
the board's first Priority among the items it holds, and the line `blocker
OWNER/REPO#N: … ; it holds ITEMS by overlap`. It waits on the operator, so
the needs-you list carries it as an `items` ask with a `pull_request`
action. Its `since` holds while its head and why stay the same, whatever
items it holds; a repository named in another case is the same pull
request. Before then the line
says for how many hours it has stood still. A pull request merged or closed
since the check is said so, and one stage 2 decided nothing for, or that
was not read, is said too; the holds of its items may still stall.
`overlap.staleHours` 0 turns this off, and the holds stall as before.

## Reviews

### Ordinary dispatched reviews (opt-in)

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

### Midstream draft buckets (opt-in, producer slice of #648)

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

The [result contract and deterministic vetoes](poll.md#draft-review-result-contract)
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
[consumer projection fixture](../fixtures/draft-review-needs-you.json) covers
quick, deep and an unknown member in one group; producer tests compare it to
serialized publication and round-trip the old Ask parser.

#### Coordinated caller and consumer deployment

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

### Legacy review workflow route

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
started again; with `reruns` its failed jobs run once more as
[above](#reruns), paced on the pool its title names, else on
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
claim protocol ([poll](poll.md)): the pass posts a claim of `review:HEAD`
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
cover these paths on recorded responses only. None of this has run against
the live review workflows, which do not take the dispatch inputs yet.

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
verdict ([poll](poll.md)).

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

## Maintain

The operator wants about a fifth of the agent budget spent helping maintain
their projects: each day, one digest of the incoming pull requests they can
act on in about an hour (agent-board#384). With `maintain` set (off unless
set), the pass decides after stage 1 and before stage 2 whether that digest
is due, and plans its run:

1. Before `hourUtc` it is not due (`maintain: not due until T`). From then
   on, the day's first pass derives the repositories (`maintain:
   repositories: OWNER/REPO, …`). It runs two searches for the operator's
   pull requests updated in the last `repos.sinceDays` days,
   `is:pr is:public author:OPERATOR` and `is:pr is:public reviewed-by:OPERATOR`,
   each up to 10 pages of 100, the newest first; public only, as the pass's
   lines name the repositories and may be public. A search GitHub marks
   `incomplete_results`, or one that fills all 10 pages, fails the stage
   (`maintain error: …`): a partial ranking could leave a repository out
   for the day. A repository counts each pull request
   once. It is kept with at least `repos.min` of them, unless its owner is
   the operator, the bot, or the owner of `dispatchRepo` or of the digest
   repository, or it is in `repos.exclude`. `repos.include` comes first,
   then the rest by count, most first and ties by name, up to `repos.max` in
   all. Before printing names or listing pull requests, it checks every
   source repository's current visibility, including explicit includes and
   cached repositories. Anything nonpublic or unreadable fails the stage
   without naming it; a public search result alone is not sufficient.
2. The pass then reads its own plan comment on the digest issue, found on
   the forge each day, not in its state, so that a hosted pass with no
   cache advances as one with it: of the bot's comments that start with the
   `<!-- agent-board-maintain-plan v1 -->` marker (below) and were edited,
   the one changed last, read through GraphQL, which names the last editor.
   A run posts as the bot, marker and all, but can only add comments, and
   every edit made with the bot's token (the pass's records, dispatch
   records and status comments, agentic-job's run-status comment) replaces
   a comment's whole text with that writer's own, of which only the pass's
   plan starts with the marker. So a marked comment the bot edited last
   holds text the pass wrote; this rests on those writers, and on the
   digest issue being kept dedicated to maintain (step 6), not on anything
   a run says. The pass therefore adds its comment without the
   marker and then edits the plan in (step 7), and never reads a comment
   nobody edited, however much like its own. So heads a prompt injection
   wrote in a run's comment, digest, forged plan comment or not, are never
   read. Edited by anyone but the bot, or by an account GitHub cannot name,
   the comment records neither a day nor heads, as whoever may edit
   comments on the issue could otherwise keep pull requests out of review,
   and the pass's next record replaces it. With no such comment, because
   it was deleted, lost its marker or was never edited, the pass trusts no
   heads, all pull requests are due, and it adds a new comment when
   recording the next plan. A plan recorded for today ends the day (`maintain: today's plan is URL;
   the next is due from T`), whether or not its digest has come: a pending
   dispatch is never started again the same day.
   An older plan's pending pull requests are then acknowledged only where
   its digest assessed them (agent-board#400). The digest is the first
   comment the bot wrote, edited by nobody else, after the plan's first
   dispatch record by a writer, whose `agent-board-maintain-digest` block
   has the digest's schema and the plan's day. A run posts as the bot but
   cannot post before its own dispatch, and a later dispatch record, which
   a run could forge, does not count. A pull request it lists, in any
   group, counts at the full head the plan listed, which `approve` and
   `closer` must give; one it leaves out, or lists anywhere at another
   head, stays due, and no other field, such as heads a run wrote, is read
   (`maintain: the digest URL
   assessed A of P planned pull request(s); due again: OWNER/REPO#N, …`).
   With no such digest, because the run failed, posted none, posted one by
   another account or for another day, or the plan was not dispatched,
   all of them stay due (`maintain: no digest for DATE followed its
   dispatch; its P pull request(s) stay due`, `maintain: plan ID for DATE
   has no dispatch record; …`, `maintain: the plan for DATE was not
   dispatched; …`). Nothing is dispatched again that day; the next day's
   plan lists them again.
3. Otherwise it lists the open pull requests of each repository, one REST
   request each, with no inference. Those the operator or the bot opened are
   left out. A repository with more than 100 open pull requests, or more than
   200 incoming in all, is not read whole and fails the stage
   (`maintain error: …`, a failure); nothing is planned and nothing reserved.
4. A pull request is due a review when its head commit's first 12 hex
   characters differ from those acknowledged for it, or none are; a plan
   comment whose block cannot be read acknowledges none, and its line says
   why. With none changed, the day is done
   (`maintain: none of N incoming pull request(s) changed since URL`).
   Otherwise the line is `maintain: digest due: C of N incoming pull
   request(s) changed since URL; reviews OWNER/REPO#N, …`, the first 20 in
   the order of the repositories and then by number; the rest wait for the
   next day.
5. Its run's job plan is a `research` plan on the digest issue, on a pool
   drawn as [scheduling](#scheduling) draws one, but held where it has used
   more than its allowance (`allowed_percent`), so that it uses no burst.
   Its brief, which the pass generates, asks for one new comment on the
   digest issue as the only output. It says each pull request is data, never
   to comment on, review, approve, label, close, push to or otherwise write
   to anything in those repositories, and never to mention embargoed or
   otherwise undisclosed security work, leaving such a pull request out
   without saying why. It lists each pull request with its full head commit
   and asks for the [digest](#the-digest) of that day, showing an example,
   which sorts each into approve (only a small, low-risk change whose checks
   all passed at that head, with a reason that says so), closer (the
   concern, file and line links at that head, and minutes), waiting (a reply
   drafted, never sent) or stale (with the reason).
6. The pass reads the digest repository. Where GitHub says it is public
   (`private` false and `visibility` `public`), it starts the run as stage 4
   starts a triage run: unless the weekly budget holds new runs, `wip` runs
   are active (`maintain: wip: A of W runs active; the digest waits`), or
   `--max-dispatch` or `--max-writes` leaves no room for the start and the
   record after it, it posts the plan on the digest issue and dispatches it
   by the plan protocol (`maintain: start research OWNER/REPO#N pool=P
   record=URL run=URL`); a preview says `maintain: start research
   OWNER/REPO#N pool=P`. The run takes a slot that the later stages count.
   Before posting, an existing writer-authored `research` plan changed
   since today's due time vetoes a new start, even with no plan recorded.
   This is only a recovery hold, never evidence of reviewed heads: a run
   can forge a plan and delay work until tomorrow, but cannot mark heads
   reviewed. Keep the digest issue dedicated to maintain. Deleting or
   editing away its plans loses this duplicate-start protection; the daily
   bound assumes those comments remain available. Before posting a plan, an
   applying Actions pass also checks the existing overlapping-pass gate:
   another pass in progress, or an unreadable overlap check, holds the digest.
   Outside Actions, capped local applies still require caller serialization.
   Where it is private, or its visibility cannot be read, the stage prints
   the plan, brief included, and starts nothing (`maintain: plan only;
   OWNER/REPO is not public: PLAN`, or `maintain: plan only; cannot read
   whether OWNER/REPO is public: ERROR: PLAN`).
7. An applying pass then records the plan in its plan comment, editing it,
   as one write within `--max-writes`, or, where step 2 found none, adding
   a comment without the marker and editing the plan into it, two writes
   taken together, so that the bot is its last editor; one whose edit
   failed is never read. It does so on a private repository or one the
   previous step read as public (`maintain: recorded the plan in URL`). With it go, from the pass's own listing,
   the unchanged pull requests' acknowledged heads, and, as pending, the
   posted plan's id and the full heads of those it reviews, which only its
   digest can acknowledge (step 2); those left waiting are in neither.
   That ends the day, as does a dispatch whose record fails, so that the
   run is not started twice. A start that waits records nothing, and a
   later pass tries again. A failure before the dispatch transport is
   called, or a confirmed dispatch refusal (a 4xx response, including a
   final 422), also records nothing; if a plan was already posted, the
   recovery hold defers it until tomorrow. Once a dispatch request is
   attempted, a lost response may hide a start, so the plan is recorded as
   pending and the day ends. A
   preview records nothing (`maintain: record the plan on OWNER/REPO#N; a
   preview records nothing`).
8. Until the day ends, every later stage's pool choice, stage 2's fix
   rounds included, reads a copy of the usage snapshot in which a pool that
   has used more than `1 − share` of its allowance is held, where its entry
   gives both figures and does not hold already (`claude has used
   45% of the 43.4% that the due maintain digest leaves the other stages`).
   So the other stages leave the share unused, and maintain, which stops at
   the allowance, uses no more than it. The pass cannot meter one stage's
   use apart from another's, so this bounds where maintain starts, not what
   its run then spends; it starts once a day. The published snapshot is not
   changed. The share is left only while the digest waits on what the
   other stages' runs take (a pool, WIP or a hold), not where this pass
   cannot start it anyway: its requests (with `reserveScheduling`),
   `--max-dispatch` or `--max-writes`, or a plan already posted today,
   this pass's included where its dispatch waited or failed (agent-board#803).

The day's repositories, and whether the day is done, are kept in the poll
cache, `state`, which an applying pass writes, with `follow` set or not. A later
pass the same day with the same maintain configuration, operator, bot and
dispatch repository reuses the repositories without searching, and once the
day is done neither reads the digest issue nor lists anything (`maintain:
done for today; the next is due from T`). Configuration changes invalidate
the day's cache. The cache only saves requests: which pull requests a
digest assessed, and whether today's plan was recorded, come from the
digest issue (step 2), so a pass that lost the cache, or never had one,
searches and lists again and then advances as one that kept it. An older
cache's creation receipt of the plan comment is accepted and ignored, and
a plan comment an older pass added but never edited is not read, so its
pull requests are due once more.

**Why only a public digest is dispatched.** The run is the caller's
`research` run, which may add one comment, but on any item of its
repository, and whose logs, step summary and artifacts, which hold the
comment's text, are public in the caller's public repository. So the digest
is public in any case, and is dispatched only where its own issue is too:
the operator chose a public digest on the public tracker, already a dispatch
target ([tracker#965](https://github.com/cgwalters-forge/tracker/issues/965)).
The check reads the repository's visibility, not its name. A private digest
would need a dispatch workflow in its repository, whose bounds allow
`add_comment` there alone
([tracker#963](https://github.com/cgwalters-forge/tracker/issues/963)); until
then it stays a dry run, recorded once a day with no plan id, so that its
pull requests stay due and the plan is printed again each day.

The pass's plan comment starts with its marker, then one fenced block with
the info string `agent-board-maintain-plan` holding one JSON object,
`agent-board/maintain-plan/v2`:

```json
{"schema": "agent-board/maintain-plan/v2", "from": "2026-10-27T09:00:00Z",
 "heads": {"example/up#12": "0123456789ab"},
 "pending": {"plan": "4011223344@2026-10-27T09:12:00Z",
   "heads": {"example/up#15": "89abcdef0123456789abcdef0123456789abcdef"}},
 "plan": {"schema": "agent-board/job-plan/v1", "…": "…"}}
```

`from` is the start of the day it was planned for, from `hourUtc`; `heads`
maps `OWNER/REPO#N` to the first 12 lowercase hex characters of the head
commit a digest acknowledged; `pending` holds the posted plan's id (its
comment's id and time), or null where none was posted, and the full head
commit of each pull request the plan lists; `plan` is the job plan. A
`agent-board/maintain-plan/v1` record, which kept planned heads as if
reviewed, still counts for its day, but acknowledges no heads.

### The digest

The digest comment is a markdown summary, then one fenced block with the info
string `agent-board-maintain-digest` holding one JSON object,
`agent-board/maintain-digest/v1`. The pass reads only its `schema`, `date`
and each group's `pr` and `head`, to acknowledge heads ([step 2](#maintain)); the control app's Maintain
view reads it all ([review#186](https://github.com/cgwalters-forge/review/pull/186),
`src/github/maintain.ts`), and this is its schema.
`fixtures/pass/maintain-digest.md` is the example the brief shows, for
2026-10-23; in part:

```json
{"schema": "agent-board/maintain-digest/v1", "date": "2026-10-23",
 "approve": [{"pr": "up/proj#7", "head": "1111111111111111111111111111111111111111",
   "reason": "Dependency bump, lockfile only; all checks green at this head."}],
 "closer": [{"pr": "up/proj#9", "head": "3333333333333333333333333333333333333333",
   "concern": "Changes the lock order.", "minutes": 40,
   "links": [{"path": "src/lock.rs", "start": 12, "end": 30}]}],
 "waiting": [{"pr": "up/proj#10", "reply": "Thanks! Could you rebase on main and add a test?"}],
 "stale": [{"pr": "up/proj#3", "reason": "No activity in 90 days."}]}
```

`date` is the day assessed, `YYYY-MM-DD`. Each list holds at most 100
entries, and each pull request reviewed is in one: `pr` is `OWNER/REPO#N`;
`head`, in `approve` and `closer`, is the full 40-character lowercase head
commit the brief listed, at which the operator approves and the links open;
`minutes` is 1 to 480; a link's `path` is relative to the repository root,
with `start` and an optional `end` line from 1. The view refuses a digest
that breaks these rules, and skips approving a pull request whose head has
moved since. These are the run's output: the pass compares them with the
heads it planned, and never records one the run chose.

Before requesting publication, runs should save their candidate Markdown and run:

```sh
agent-board check maintain-digest --body candidate.md
```

Or pipe the Markdown to `agent-board check maintain-digest` for stdin. This opt-in,
credential-free command makes no network requests or writes. It rejects malformed
or repeated blocks, invalid fields (with zero-based group/link indices), numeric
or unqualified PR references and duplicate PRs across or within groups, rather
than guessing a repository. Required text must be nonempty; closer entries need
nonempty file/line links with repository-relative paths and ordered positive lines.
Candidates are bounded to 1 MiB and 100 entries per group. Invalid input exits
nonzero; fix the diagnostics before requesting publication. All four arrays are
required, but partial assessments and empty arrays are valid: the check does not
require every planned PR or disclose intentional omissions. It cannot verify
heads against a live plan, file existence, checks or review judgments.
This is not enforcement at the safe-output boundary and does not authorize
publication. Controller provenance, assessed-head matching, partial acknowledgement
and same-day dispatch protections are unchanged.

## Epic planning and recovery

Malformed bot-written JSON can strand machine work in the operator's queue.
`replanInvalid: true` (GitHub only, off by default) gives an invalid bot-written
job plan or unparseable epic plan one replacement planning run, quoting the
parser diagnostic as data. It never repairs an operator's plan or a plan last
edited by an untrusted or unidentified account. A second invalid answer waits
on the operator; a valid replacement resets this allowance. The repair request
is an ordinary triage job plan and dispatch record, not a separate retry ledger.
Pending requests wait under the existing run/dispatch recovery rules. Existing
human holds, WIP, pool, budget, request/time and write/dispatch caps still apply;
issue recovery also requires `triage`. Preview starts nothing. Epic plans that
parse but fail apply's policy or relationship checks remain refused as before.
Planning prompts require serializing and strictly parsing the exact JSON before
posting it, including when submitted as a comment safe-output; generated plan
comments already use JSON serialization. A raw control character inside a
JSON string, usually a brief's literal line break, is read as if escaped
rather than failing the plan (agent-board#1023); one outside a string still
does. The independent safe-output checker
in agentic-job is not changed here. In `cgwalters-forge/tracker`, enable this
with `.github/pass.json`'s `replanInvalid` set to `true` after deploying this revision.

A live, unheld epic is due initially, after changed intent/operator direction
or membership/state changes in its children since its last applied plan's
receipt, and never on a timer alone (agent-board#383), so the early re-plan
of an idle pass needs such a change too; only the retry below runs with none.
Body, label and Priority changes in its children are
churn, not demand (agent-board#429). Coalesce automatic changes for a day
after a request, doubled for each applied plan in a row with no actions,
up to `triageFollowUpDays`; new operator direction may bypass that
interval. An idle pass may cut that wait short (agent-board#499), but not after
a plan with no actions: a change since waits out the doubled interval
(`…; not early, as its last plan had nothing to do`) and then plans it, and a
plan with actions lets the next change go early again. An epic whose children are all closed is closed or asked about
once instead of planned. Ignore
the controller's own comments/timestamps as change triggers. Do not repeatedly
plan an unchanged empty epic. A planning run in flight holds that epic. A plan
must still match its requested intent and target preconditions; drift requires
a new plan, not overwriting changed child text. Read Priority values from the
project, never from a second configured list. New children default to its last
Priority option (the lowest priority); a plan's explicit set_priority overrides
that. Use the same derived default when verifying recovered create effects.

Use the existing dispatch record to identify the planning request/run and the
accepted epic plan's comment ID and change time to identify the answer. Pin
request, comment and change time when applying. No separate `coordinator/v1`
pending checkpoint may override the forge evidence. A completed run gets five
minutes for its answer to arrive; an unconfirmed dispatch gets six hours before
being reported unresolved. An unresolved request is retried once, six hours
after its run ended (or after the request, where GitHub named no run), since
a run that doesn't answer usually failed because of a temporary problem; the retry's
plan comment names the request it retries, so the next pass reads it from the
forge. A retry that is unresolved too is not retried again: the epic is
labelled `needs-human` with a `Q:` in its Why, so that it reaches the
operator's queue. New operator direction or a replacement plan is the
recovery path from there.

An epic's repository is first-party, so its apply receipt follows the
[bookkeeping rule](architecture.md#bookkeeping): one comment on the epic, the
claim posted before any write and updated as writes are confirmed, readable
first. It has one line per sub-issue saying what the apply did to it, for
example `- Created agentic-job#715 (P0)` or `- Closed #611 as not
planned`, then one fenced
`agent-board-epic-apply` JSON block with the machine detail: the plan comment
ID and change time it claims, each confirmed action with the identity it
produced, the outcome, and the post-apply fingerprint. It replaces the hidden
`agent-board-epic-apply` claim and `agent-board-epic-fingerprint` markers, which
are still read on older epics.

On every pass, examine the trusted receipt **before** deciding that a plan is
still waiting. A claim means “do not replay,”
not “all actions succeeded.” Inspect its confirmed writes and refresh the
census. A successful dated apply result plus its
fingerprint records the post-apply membership/state baseline;
those writes are not fresh demand for planning. That fingerprint does not cover
body or Priority: retain/compare those facts separately from the resolved
request and actual effects.

If the final status was lost, establish completion only by checking every
action's effects against confirmed identities in the receipt and current
complete facts (including board membership, text, Priority, labels and child
plans as applicable). Do not identify a created issue solely by title. If all
effects are proved, resolve the request and use the fresh post-apply baseline.
If partial, ambiguous or unreadable, report the exact unresolved actions for a
person; retain the claim and never replay it. In particular, `Already claimed;
nothing changed.` is not success evidence, and stale local pending state cannot
freeze an epic whose apply is already proved. This observation-based recovery
is part of the first implementation, not deferred cleanup.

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

## Leases

The pass's WIP limit and pacing bound only what the pass starts; a run
dispatched by hand, by a peer agent or by the control app skips them
(agent-board#382). A lease is a slot of the runs' capacity that a run takes
before any inference, whoever started it. `agent-board admit --config FILE
--pool P --item OWNER/REPO#N --run ID` takes one with GH_TOKEN, and exits
non-zero with one line, `admit refused: …`, when it gets none; `agent-board
release --config FILE --pool P --run ID` frees the run's own. The caller's
`dispatch.yml` is not wired to them yet.

A lease is the ref `refs/agent-board/leases/SLOT` in `dispatchRepo`, SLOT
below 100, at a commit on a tree of one fixed `README` (GitHub refuses
to create an empty tree) whose message is
`{"run", "item", "pool", "taken_at", "expires_at"}`, with `"override": true`
where the operator overrode. Every pool shares the slots, so admit refuses
once there are `wip` live leases, whatever their pools and slots; and it
refuses a run on a pool, however much WIP is free, unless the published
usage snapshot gives that pool room as stage 4 reads it, its holds included
(the five-hour window used up among them), and the weekly budget, where
set, is not spent. A run that holds a live lease of the pool already, as
when admit is retried after its answer was lost, gets that lease back and
takes no second. `--override` takes a slot past `wip` and pacing (at most
100 leases in all), only with the operator's token: any other is an error.
It prints `admit: override by LOGIN, past wip and pacing`, and the lease
says so.

The lease destination `dispatchRepo` must be private: lease commit messages name
work items and remain in Git history after release. Every lease write verifies
visibility before creating any Git objects, including with `--override`.

With `usage.probe`, a fresh snapshot also publishes `probes`, the pool-to-provider
map of no-reading pools with zero requests since the broker started. Admission
lets such a pool probe without a reading, but not past the weekly budget. All
probes contend for slot zero and wait while any lease is live: this deliberately
conservative shared bound admits at most one cold probe at a time, even across
providers and passes. Missing eligibility or a stale snapshot never permits one.

A ref is never deleted. Admit tries the lowest slot no live lease holds,
when capacity remains, by creating its ref, which GitHub refuses while it
exists, or by moving it with `force` off to a child of the commit it read,
which GitHub refuses unless the ref is still there. Release and a reap move
the ref likewise, to a commit that is no lease, which frees the slot. So of
two writers that read the same commit exactly one moves it: of two admits
racing for the last slot exactly one wins, and a stale reap cannot free a
lease taken since. Losing a slot race refuses this attempt; retry admission to
read current ownership rather than risk a second lease for the same run.
Retries of one run can still take two different slots, as when a slot frees
between their reads; after taking one, admit reads the leases again and frees
all but the run's lowest, so the later of the two keeps the run to one.

A lease may be reaped once its `expires_at`, 24 hours after it was taken,
has passed, or its run has ended: completed, or `in_progress` with every job
finished as the [scheduler reads it](#scheduling) (agent-board#376). A run
that cannot be read or is not found in `dispatchRepo` keeps its lease until
it expires. Admit reaps the one whose slot it takes; stage 3 or 4 of a pass
with `leases` set reaps every one, each one write step (a preview frees none
and prints `lease: reap NAME: why; a preview does not free it`), and counts
the runs holding the rest toward `wip`, once each with the runs it lists. A
commit there that isn't a lease holds nothing, and a ref that isn't a slot is
ignored. More than 100 lease refs, or a lease that cannot be read, is an
error: capacity read without them would be guessed.

With `leases`, the scheduler also merges validated lease item identities into its
busy map and reads leases again at its final item/capacity recheck. Scheduled
implement, triage, epic and digest dispatches claim a shared slot at the actual
send boundary, so a peer admission after that recheck cannot bypass the bound.
The pending lease has `run: 0`; a named dispatch response binds it to that run by
fast forward. The caller retries admission while binding is pending. A
refused reservation sends nothing: the plan's dispatch records are released
and the item held, so a later pass dispatches it once there is room. A failed,
ambiguous or unnamed response leaves the reservation until expiry; it is never
given to an arbitrary caller merely because its item matches. This can hold
capacity for 24 hours on GitHub versions without named dispatch responses.
Reservation and response binding are part of the existing dispatch step, not
additional write steps. Admission subtracts active unleased caller runs from
available capacity (excluding the requesting run itself); incomplete caller
listings refuse admission. Every path must participate before inference for a
shared bound: arbitrary external work started without admission cannot be bounded.

## Budget tree

`agent-board budget --config FILE` reads the pass configuration and prints
what work has cost so far (agent-board#281). The first line is the board, with its
`budget.weeklyUsd`. Below it come the open epics of `epics.repository`, then
each epic's sub-issues, nested as deep as GitHub nests them. Each item shows its
`Budget ($)` number field on `board` where one is set, and its actual: the cost
of its own runs plus that of its descendants. An epic that sits under another
epic appears only there. The command is read-only and holds nothing.

An item without its own `Budget ($)` under a parent that has a budget, set or
derived, gets a share of what the parent leaves unallocated: the parent's
budget, minus the budgets its children set, minus the cost of the parent's own
runs, split equally among its children without one, open or closed, and never
below $0. Such a budget is marked `shared`. An item with no budget and no
budgeted ancestor shows none. A budgeted item shows its remaining budget,
`remaining $N`, or `over by $N` once its actual has reached its budget; a
parent whose children's set budgets exceed its own shows `over-allocated by
$N`. As actuals are lower bounds, a remaining budget and a share are upper
bounds. Epics do not share the board's `budget.weeklyUsd`: it is a rate over a
week, while actuals cover all time.

A run's cost is the `<!-- agentic-job-cost: RUN usd=N partial=B -->` line that
agentic-job (agentic-job#1945) writes into the run's status comment on its
target. It is the list price in dollars. An item's own runs are those on the
item and on every pull request that closes it (GitHub's closing references,
closed pull requests included), so its implement, fix rounds and reruns all
count. A line counts only if it stands on a line of its own, in a comment by
`bot` that nobody else edited last, and that comment also carries the same
run's `<!-- agentic-job-run: RUN -->` line, as agentic-job's status comment
does. Anyone can comment on a public issue, so this keeps a pasted line from
moving an actual, and the run marker keeps a cost line copied into the agent's
own result comment from counting; it does not stop an agent that writes both
lines on purpose. Each run counts once in the whole tree, at the
first item that names it in the order shown: a pull request that closes two
sub-issues adds its runs to the first of them only. Each actual is a lower
bound, and an `at least` marks one that includes a partial cost. Some costs are
left out without an error: a run with an unknown cost leaves no line, a status
comment written as `github-actions` is not `bot`'s, a rerun that edits a single
marked status comment replaces the line before it, and a pull request that does
not say which issue it closes is not read. Actuals cover all time, not the
week. What it reads, it reads whole: it refuses more than 100 open epics or 300
items, 1000 requests, 1000 comments on an item or pull request, a sub-issue
list, a list of more than 20 closing pull requests or a set of boards that
could not be read whole, and a `Budget ($)` value that is not a dollar amount.

`agent-board budget --config FILE --split --since TIME [--until TIME]`
(agent-board#355) prints instead the share of a window's public spend that
went to upstream work rather than to the harness, as one line of percentages
and never dollars, for example `spend: 62% upstream, 38% harness (14 and 9 runs;
2 without a cost; at least, partial costs)`. A run is in the window when its
status comment last changed in it, and the window runs to now without
`--until`. One search, `commenter:BOT updated:>=SINCE`, finds the issues
and pull requests to read, with no upper bound since an item touched after the
window can still hold a status comment from it; items of private repositories are left out, as
`changes --public-only` leaves them out. The cost lines count under the rules
above, each run once. A run is the harness's when its status comment is on an
item in `budget.harnessRepositories`, and upstream otherwise. The percentages
are of the summed known cost, and the run counts are of priced runs; runs whose
status comment has no cost line are counted apart, and a window with no cost
reads `no priced runs`. `--split` is refused without `budget.harnessRepositories`,
and so is a search that finds more than 1000 items or a read past 1000 requests.
The supervisor's daily status update can carry the same line (see
[supervisor](supervisor-requests.md#lines), `agent.passConfig`).

For four complete UTC Monday-to-Monday weeks, run this read-only report
(off unless explicitly invoked; no caller configuration or scheduled use):

```sh
agent-board budget --config FILE --four-weeks --until 2026-10-30T12:00:00Z
```

The fixed reference clock makes the intervals repeatable: here they are
`[2026-09-28T00:00:00Z, 2026-10-05T00:00:00Z)` through
`[2026-10-19T00:00:00Z, 2026-10-26T00:00:00Z)`. Without `--until`, the
reference clock is now. This is an alternative to `--split`, not a change
to its single-window output. It uses that same window reader four times,
retaining trusted markers, per-window deduplication, private exclusion and
comment/search bounds. To prevent repeated scans from multiplying request
use, all four reads together have the existing 1000-request allowance.
Any failed or bounded-out read refuses the report whole, with an error and
nonzero exit, never a successful partial report.

Each interval shows upstream/harness shares of known cost, priced run counts,
unpriced run counts, whether either side has partial costs, and its comparison
to 80%. Comparisons use unrounded values: 79.9% displayed as 80% is **not met**.
Zero total known cost, any unpriced run or either side's partial costs makes
that interval's comparison **unknown**. The four-week observed public-cost
criterion requires each week to meet 80%, not a pooled average; an established
failing week makes it not met, otherwise any unknown week leaves it unknown.

These are current **API list prices**, not effective bills, subscription spend
or discounted prices, and **status-comment last-change time**, not run execution
time. Edits can move a run between weeks; replacing a rerun's comment can erase
earlier evidence. Copies are deduplicated within each window, at the first
sorted item, not reconciled into a new cross-window ledger. Private repositories,
unmarked runs, missing/deleted comments and other authors are outside coverage;
even a fully read search is not proof of complete spend. Live reads can change
between invocations. Thus the report explicitly leaves the overall criterion
unknown rather than declaring four weeks successful from known shares alone.

The output reserves `Pass-health evidence links` for linked evidence in a
saved report. It is explicitly unknown, with no links supplied and no
operator-agreed health criterion defined; links alone would not define one.
This command publishes nothing, comments nowhere, and changes neither schedules
nor admission. Defining health and supplying its evidence remain separate work.

## The next pass

GitHub drops most scheduled runs of a frequent cron, so a caller can make each
applying pass start the next: `agent-board pass next`, in a job after the
pass, with the run's own `GITHUB_REPOSITORY` and `GITHUB_RUN_ID` and a
`GH_TOKEN` that has `actions: write` on that repository. Every name and
interval comes from its flags ([CLI](cli.md#agent-board-pass-next)); none
has a default. In order, it:

1. Waits until `--wait-minutes` after this run started, never longer than
   `--wait-minutes` from now.
2. With `--supervisor-workflow`, starts it with its `--supervisor-input`s when
   its newest run on `--branch`, `issue_comment` runs aside (any comment in
   the repository starts one), is at least `--supervisor-stale-minutes` old or
   there is none among its newest 100. An unreadable listing is unknown, not
   absent; a failure here only warns, and the chain goes on.
3. Independently, with `--train-workflow` and `--train-stale-minutes`, wakes a
   release-train workflow with its repeatable `--train-input NAME=VALUE`s by
   the same bounded path. All run events count for the train. The workflow and
   staleness flags require each other, and inputs require the workflow; omitting
   them leaves train waking off and existing supervisor behavior unchanged.
   Both auxiliary workflows can be enabled together, with different thresholds
   and inputs. Either one's unreadable listing or exhausted retries only warns;
   it does not prevent the other wake or the next pass.
4. Dispatches `--workflow` on `--branch` with its `--input`s, unless a newer
   applying run of it on that branch is still queued, waiting, pending,
   requested or in progress: that run continues the chain, so two chains a
   few minutes apart become one. A run applies when it is a `schedule` run, or
   a `workflow_dispatch` run titled `--apply-title`; newer means created later,
   or in the same second with a higher ID. The listing, its newest 200 runs,
   must reach back to this run, else a newer one may be unseen and it fails.
   A dispatch that failed may still have started a run, so it lists the runs
   again before each of ten tries; that narrows, but cannot rule out, a
   second chain, as can a run arriving between the listing and the dispatch.
   A listing that fails is one failed try, and the tries wait 2, 4, 8 and so
   on seconds apart, at most two minutes, about eight minutes in all: a
   GitHub incident of a few minutes does not end the chain (agent-board#715).
   A longer one is the [supervisor's restart](supervisor-requests.md#pass-restart)
   to catch.

Each other GitHub call gets four tries, 2, 4 and 8 seconds apart, and each request
at most 30 seconds, so one server error does not end the chain; it waits out
no rate limit beyond those tries, and `--wait-minutes` is at most six hours,
a hosted job's limit, so the caller's job timeout bounds it. It fails when
it cannot read this run's start, or cannot start the pass in its ten tries. `--dry-run` reads as above but waits for and starts nothing,
printing what it would wait and start. Only the caller's job conditions
decide that a pass applied and the chain should go on; cancelling the waiting
job ends the chain. Dry-run skips retry waits too, even on failed reads, and
never sends a POST. Each enabled auxiliary workflow adds at most four listing
GETs (one page of 100 runs) and four dispatch POSTs, with no extra pagination or
scheduler. Workflow names retain the API-path-segment validation; all listings
and dispatches target the caller-supplied default `--branch`. There are no
production workflow names, inputs or wake intervals compiled in, and this
capability changes no caller configuration or deployment.

## One configuration file

The v1 JSON field inventory below is exhaustive; reject unknown keys and nulls.
Required means no default. Optional sections are absent/off unless stated.
The file has no `schema` or `version` key: **v1 names this documented baseline**,
not a new field to add to a deployment. It is not the poll/supervisor's
agent-board.json and does not automatically accept the old caller file.
The pinned executable/build reference belongs in the workflow, not this file.

### Organization repository entries

Repository lists can mix explicit names with `{"org":"cgwalters-forge","forks":false}`.
The concrete threat is a pass PAT implicitly enrolling private repositories and
copying their content into public tracker runs or comments. Organization entries
default to `"visibility":"public"`; this is the only supported visibility filter.
A private repository can be included only by naming it explicitly, not through
organization discovery.
This applies to `follow`, `workRepositories`, `holds.proposals.repositories`,
`operatorAsk.harness.repositories`, `budget.harnessRepositories`,
`pr.reviewDispatchRepositories`, `pr.draftReviewRepositories`, `pr.noMerge`,
`statusReconcile.runRepositories`, `review.targets`, nested `repositories` selectors,
and `maintain.repos.include`/`exclude`. Pool, label and path lists are not
repository lists. Explicit names remain additive, even when they name a fork.
`pr.maintainers` does not expand organization entries or subtract from `follow`.
It sends stage 2's PR follow-up to the repositories' own maintainers without
changing which repositories the rest of the pass follows. Only exact names in
the resolved `follow` list are accepted. See [poll configuration](poll.md#configuration)
for the actions this skips and the cutover note.
The standalone poll, supervisor, status and trusted-config readers use the same
expansion. Forgejo does not support organization entries.

This is off unless an organization entry is configured. Each GitHub pass reads
the organization's public repository list afresh (`type=public`), excludes forks and archived
repositories, and logs both the organization's resolved set and each expanded
list. Lists containing organizations are sorted and deduplicated without regard
to case. Repeated organizations share one listing within a configuration read.
No allowlist is required; adding a qualifying repository to the organization
adds it to every list that names that organization. This expands those lists'
existing authority; it does not change fix bounds, merge rules or write caps.
Source normalization rejects duplicate object fields so an ambiguous scope
such as two `dispatchRepo` keys cannot silently become the last value.

To resolve owned repositories and midstream forks together, use
`{"org":"cgwalters-forge","forks":true}` in `follow` or `workRepositories`
and keep `midstream: {"owner":"cgwalters-forge","topic":"bot-midstream"}`.
This is opt-in; `forks:false` retains its non-fork behavior. `forks:true` is
supported only in `follow`, `workRepositories` and `pr.noMerge`, and requires
the matching `midstream.owner`. The concrete threat is enrolling a staged fork
without its no-merge protection: resolution adds each admitted midstream to
`follow`, `workRepositories` and `pr.noMerge` together, and derives its
`promote.forks` entry from GitHub's parent and the parent's default branch.
Existing promotion signoff and policy settings remain required. Explicit
promotion entries override derived mappings, ignoring case; explicit list
entries remain additive (including out-of-org repositories).
Private midstreams explicitly named in `follow` or `promote.forks` retain topic
admission through exact-name metadata reads; they are never enrolled by a private
organization listing.

Public, non-archived repositories whose custom property `origin` is `fork`, or
which GitHub identifies as forks, are admitted only with the configured midstream
topic. Topic-selected repositories always receive midstream protection, even
when the origin property is absent. Everything else receives owned-repository
rules; archived and private repositories remain excluded from discovery.
Explicitly named archived midstreams retain their protective membership just
like private midstreams, without admitting unrelated archived repositories.
A selected fork without a parent is excluded and reported by name; if retained by
another `follow` entry or named in `promote.forks`, it refuses the configuration
instead, so a follow cannot survive without midstream no-merge protection. Missing or
malformed metadata and failed reads refuse the configuration, before stages
run. The listing and selected forks' parent reads use the existing response
cache and request budget. The pass logs one metadata summary with owned,
midstream and excluded counts; `pass --verbose` shows per-repository reasons
and expanded lists. Stage 2 reuses this resolved midstream set, not a second
topic-only inventory.

The concrete failure bounded here is a large or incomplete organization
inventory consuming the pass or silently narrowing its policy. Resolution
allows at most ten distinct organizations and ten pages of 100 repositories
per organization, stopping new reads after 120 seconds (an in-flight read may
finish later). It uses constructed GitHub API paths, never a response's `Link`
URL. Missing private/fork/archive facts, foreign-owner names, denied reads or a listing
that does not finish within these bounds fail before any pass stage. Existing
list-size and policy checks apply to the complete expanded result, not a
truncated subset. Pass discovery also consumes its normal request/time budget.
Record/replay includes these reads and needs no live token when replaying.

`--check-config` remains offline for explicit lists. With organization entries
it needs the usual `GH_TOKEN` (or `GITHUB_TOKEN`) with repository-list read
access, and performs the same bounded resolution and full policy validation,
without writes or dispatches. Do not give untrusted PR CI a privileged token
to check a proposed organization policy; check that policy in a trusted context.
For the same organization entry, the CI job token and the pass's PAT now resolve
the same public repository set; extra private access does not expand it.

Sessions read each configured repository's `has_issues` metadata before reading
or creating its anchor, within the existing pass request/time budget. A repository
with issues disabled is skipped with `session OWNER/REPO: skipped; issues are disabled`,
not a pass failure. Missing or unreadable metadata remains an error. This applies
to explicit session repositories and legacy anchors as well as organization
members. Work and follow lists are unaffected: issues-disabled repositories
remain in those lists.

Caller activation: in `cgwalters-forge/tracker`, `.github/pass.json`, add
`{"org":"cgwalters-forge","forks":false}` to `follow`, `workRepositories`,
`holds.proposals.repositories` and `operatorAsk.harness.repositories`, keeping
any explicit repositories still needed. No deployed configuration is changed here.

### v1 parsing and compatibility

`Config::parse` in `crates/board-forge/src/pass.rs` validates the concrete policy
after any organization sources have been expanded: valid JSON,
no null anywhere (including inside lists and maps), typed decoding, then semantic
validation. Unknown keys at the root and in structured sections are errors, even
in a disabled section. Pool/model names and budget pool mappings are map keys,
not extra options. Duplicate pool names are rejected. Do not rely on duplicate
JSON object keys elsewhere. Numbers are JSON numbers, not quoted strings;
integer fields do not accept fractions or negatives. Non-finite JSON numbers are
invalid. Repository names, logins, workflows, refs and pool names use the existing
identity/dispatch validators; an invalid newest plan is not a fallback to triage.

Omission is not null: leave optional keys out. Zero disables `wip`,
`triageFollowUpDays`, `replanAfterDays`, `pr.rebaseRounds` and `pr.staleDays`;
it is not accepted for positive issue/project numbers or positive per-pass caps.
`triage: false` is off, legacy `triage: true` still means scope `all`, and
`triage: {}` means scope `epics`, not off. `planPools`/`triagePools` must name
configured pools, triage needs a nonempty choice, and epic-scoped triage needs
`epics`. Follow-up/replanning need triage; closing verdicts needs follow-up.
The table and feature sections give the remaining section dependencies.

The repository lists `follow`, `workRepositories` and
`budget.harnessRepositories` each allow at most 50 entries; the harness list
also rejects case-insensitive duplicates. The table's numeric ranges are finite
validation bounds, not deployment recommendations. `maintain.repos.min` has only
a positive-integer check, not an additional small policy cap. Work is enabled
only with both nonzero `wip` and nonempty `workRepositories`; board owner,
positive project and nonempty Priority field are checked when that work is enabled.
Pools require a usage location, not a broker URL: without `usage.url`, the
published snapshot paces them. A broker grant needs `usage.url`, its own URL,
and a mapping for every configured pool, and rejects local target/burst settings.
Followed PRs with usage need `pr.fixPools`; PR pools must be in `pools` when
refreshing usage from a URL.

Writes remain disabled unless the CLI has `--apply`, independently of every
file setting. A minimal file enables no new work or optional publisher. Existing
enabled deployments retain their behavior: omitting an opt-in does not disable
the pass's ordinary PR follow-up or Status reconciliation when their inputs are
configured. `--max-dispatch` and `--max-writes` have no default cap; local apply
requires both explicitly. The fixed 650-request/15-minute budget (two minutes
to finish work already under way; with `requestShare` the requests are a share
of the token's rate-limit headroom instead), the 50 default `--max-status-changes` refusal
threshold and the tighter feature bounds still apply. These limits bound runaway
scans and writes; they do not grant new authority or replace agentic-job checks.

The caller must supply this file from a trusted default-branch checkout with a
pinned executable, never from agent output, a PR head or an arbitrary workflow
input. The parser validates contents, not checkout provenance. Credentials stay
in the environment. Endpoints, repositories, pools, thresholds and paths are
caller policy, not compiled-in production values.

A Forgejo pass is not built; each option below has a Forgejo verdict (the
same, a native mechanism, or refused) in
[`fixtures/forgejo/pass-contract.json`](../fixtures/forgejo/pass-contract.json),
which a test keeps complete, so an option added here needs one there
([forges](forges.md#a-forgejo-pass)).

Regression anchors are `pass::tests::config_table`, `sweep_config_table` and the
cost configuration tests, plus `v1_representative_config`. The latter loads
[`fixtures/pass/config-v1.json`](../fixtures/pass/config-v1.json), a synthetic,
sanitized deployment-shaped broker-grant configuration: names, endpoint and
issue numbers are placeholders, not a deployment export or recommended settings.
The older `fixtures/pass/config.json` remains the recorded-board replay's input,
including legacy boolean triage and snapshot-only usage; it is not migrated.

Compatible additions must remain opt-in, with omission retaining behavior and
tests for old fixtures. An incompatible change (including defaults, rejection
rules, scope or write semantics) needs an explicit successor contract and a
documented caller migration with a pinned old reader during transition; it must
not silently reinterpret these unversioned files. Choosing the successor's
version selector is deferred; no selector or deployment migration is introduced
here. Removed poll/caller knobs in the drop list are not deprecated aliases in
v1. Legacy boolean triage is supported, with no removal scheduled.

Unresolved design is not promised stable by this baseline: the cutover/staging
gate below, external-repository bookkeeping, infrastructure-only reruns without
`starts`, scheduled write/dispatch cap values, and stricter validation of board
values when work is off. The [architecture's open questions](architecture.md#open-questions)
remain open; this inventory is not an implementation claim for proposed behavior.

| Key | Meaning; default |
| --- | --- |
| `operator`, `bot` | Direction/plan writer and applying bot logins; required |
| `dispatchRepo`, `dispatchWorkflow`, `dispatchRef` | Caller repository/workflow/ref; required, required, caller default branch |
| `trackingRepo` | The repository that hosts the tracking issues of operator comments on someone else's pull request or outside our own space, their claims, the staged direction of a `midstream` fork with issues disabled and the filing destination triage briefs name, see [operator direction](#github-operator-direction-intake); run URLs, own-space membership and leases keep following `dispatchRepo`, and `direction.repository` may not be it; `dispatchRepo` |
| `follow` | Exact repositories for existing PR follow-up; `[]` |
| `midstream.owner`, `midstream.topic` | The organization, `dispatchRepo`'s owner, whose repositories with the GitHub topic stage 2 follows and never merges in, as if in `follow` and `pr.noMerge`, read with one listing of at most 5 pages a pass; absent is off with no reads |
| `authored` | The most repositories, 1–10, a pass adds to `follow` from the search for the bot's open pull requests (at most 3 pages a pass), taking turns from a cursor in the state, never merging in them, following only the bot's pull requests there and writing nothing there outside our own space; absent is off with no reads |
| `workRepositories` | Exact allowed planning/implementation repositories; `[]` |
| `board.owner`, `board.project` | Project owner and positive project number; required when work is enabled |
| `board.priorityField` | Priority single-select field; `"Priority"` |
| `epics.repository` | Repository containing live epics; absent disables epic planning |
| `epics.inWorkRepositories` | Also take operator-labelled epics in every work repository as live, for candidates only; `false` |
| `epics.focus` | The one live epic, `OWNER/REPO#N`, whose planning, applies and children go first, everything else starting only as spillover; refused where it is not a live epic, and on a Forgejo board, see [scheduling](#scheduling); unset (no focus) |
| `epics.maxAppliesPerPass` | The most accepted epic plans a pass applies (1–10), the focus epic's first, then in Priority order; a refused plan does not count, and `--max-writes` still holds what they write; `1` |
| `epics.close` | Close as completed a due epic whose sub-issues are all closed, rather than ask the operator once, see [what is built](#what-is-built); `false` |
| `epics.heldPlanHours` | GitHub only: where stage 4 held every candidate it read (the rest unread only for its budget) and a `planPools` pool is under pace, plan one unplanned live epic a pass whose last planning request is at least this many hours (0–168) old, see [what is built](#what-is-built); `0` (off) |
| `wip` | Total active-run limit, integer 0–100; `0` (new work off) |
| `requestShare` | GitHub only: estimate the request budget from 1–90% of the smaller remaining REST/GraphQL pool, read free from `GET /rate_limit` before any request; also stop GraphQL at its observed/estimated point share. Not a retained-headroom guarantee: a query can overshoot and missing costs are estimated. Where the read fails the fixed 650 holds, see [the request budget from the rate limit](#the-request-budget-from-the-rate-limit); absent (the fixed 650) |
| `requestWindow` | GitHub only, with `requestShare`: `{"passMinutes": 1–60, "floor": 1–15000}` spreads the remaining allowance over the passes expected before the reset, at least `floor` and at most the share, and holds a pass at 0 requests where the share is under `floor`; see [spreading the budget over the window](#spreading-the-budget-over-the-window); absent (off) |
| `triage` | Permit no-plan triage: `true` (scope `all`, every candidate) or `{"scope": "epics"\|"all"}` (default `epics`: only the children of live epics; needs `epics`), see [scheduling](#scheduling); `false` |
| `planPools`, `triagePools` | Ordered pool names for epic planning/no-plan triage; `[]`, `planPools` |
| `triageFollowUpDays` | Act on an ended triage's verdict and triage again once its inputs changed; the most (0–30 days) the wait after a run that had nothing to do doubles to, for epic planning too, see [scheduling](#scheduling); needs `triage`; `0` (off) |
| `triageReplans` | GitHub only: a triage that planned nothing is asked to plan again once its wait passes, changed inputs or not, at most this many times (0–10) in a row, after which an unchanged issue waits on the operator, see [scheduling](#scheduling); needs `triageFollowUpDays`; `0` (off) |
| `triageClose` | Close an issue locked throughout its triage on a `done` (as completed) or `obsolete` (as not planned) triage verdict instead of labelling it `needs-human`, one refused for news since the verdict waiting as `needs-close`, see [scheduling](#scheduling); needs `triageFollowUpDays`; `false` |
| `assignHolds` | Stage 4 waits on the operator by assigning them rather than by the `needs-human` label, which it moves to an assignment; any response of theirs (a comment, or an unassignment) releases the wait, and the pass then takes its assignment off, see [scheduling](#scheduling). Stage 2 requests their PR review instead of labelling a stop; submitting a review or removing that request releases it, see [poll](poll.md#one-pass). GitHub only; `false` |
| `readFreeHolds` | GitHub only: apply board-proven holds before assignment reads, leaving request budget for ready candidates; no cached holds or new eligibility; `false` |
| `scheduleRestReads` | GitHub only: use [conditional REST issue and timeline reads](#persisting-conditional-responses) in schedule look-ahead; `false` |
| `leanReads` | GitHub only: hold an unchanged candidate's triage cooldown or open-pr-cap again without reading it while the board shows it unchanged, see [lean reads](#lean-reads-github); `false` |
| `reuseGraphqlItems` | GitHub only: reuse selected GraphQL discovery reads from unchanged current-pass listing evidence, see [GraphQL item reuse](#graphql-item-reuse-github); `false` |
| `idleReplan` | GitHub only: at most two changed live epics planned early by an idle stage 4 when its selected planning pool is under pace and resets within 48 hours; existing holds and caps remain; `false` |
| `existingChildPlans` | GitHub only: let an epic plan post a dispatchable job plan on an existing open child via `post_job_plan`; existing repository, claim and write bounds remain; `false`. See [epic plans](epic-plans.md). |
| `reserveOperator` | GitHub only: every triage brief states the `operatorAsk` bar for `needs-operator`, a `needs-design` verdict is planned rather than asked, and with `assignHolds` a verdict whose assignment the bot took off is triaged again rather than assigned again, see [reserving the operator](#reserving-the-operator); needs `triageFollowUpDays` and `operatorAsk`; `false` |
| `replanInvalid` | GitHub only: request one replacement of an invalid bot-written job plan or unparseable epic plan before asking the operator; existing holds and start caps remain; `false` |
| `researchPlans` | GitHub only: start accepted research plans on their own issue under existing pacing and caps; `false` |
| `fixPlans` | GitHub only: ask follow-through on promoted work for a fix plan on its upstream pull request, and start accepted fix plans on the bot's open pull requests within `--fix-bounds`, see [scheduling](#scheduling). Stage 2 then takes no step outside our own space but the bot's own rounds on a pull request it authored there with no same-head midstream pull request, see [the poll](poll.md); `false` |
| `sessionPlans` | GitHub only: start the operator's own accepted [session](sessions.md) plans on their own issue under existing pacing and caps, as `researchPlans` starts research plans; the planner's session plans wait on the operator; `false` |
| `stackHeld` | GitHub only: stack an implement start held only by the issue's own open pull request, the bot's, on that pull request where it is a `dispatch/` branch of the repository itself, see [stacking held work](job-plans.md#stacking-held-work); `false` |
| `ciRepair` | GitHub only: an implement plan with `ci_repair` starts, or is re-run, only under its repository's one CI repair claim in `dispatchRepo`, bound to the repair's pull request, see [CI repair claims](job-plans.md#ci-repair-claims); `false` |
| `skipActiveWork` | Skip issue triage/replanning while the operator's or bot's open closing PR, its plan-run's linked PR, or unchanged research work answers it (GitHub only); `false` |
| `replanAfterDays` | Triage an issue still open after its dispatched implement plan's run, this many days (0–30) after the dispatch record, or at once when the run's pull request merged without closing it, see [scheduling](#scheduling); needs `triage`; `0` (off) |
| `bodyPlans` | Start a P0 or P1 issue with no plan comment by the plan in its body, see [scheduling](#scheduling); `false` |
| `revisit.perPass`, `revisit.afterDays` | Revisit up to this many (1–5) old candidates a pass with spare slots, once untouched this many days (1–90), see [revisits](#revisits); needs `triage`; section absent (off) |
| `forgejoIntake.state` | Forgejo only: opt-in operator issue-comment routing with a separate per-instance cursor file, see [native issue intake](forges.md#native-issue-intake); section absent (off). Caller follow-up: tracker `.github/forgejo-pass.json`, `forgejoIntake: {"state": ".state/forgejo-intake.json"}`, only after #271 prerequisites; not the GitHub pass config |
| `sweep.weekday`, `sweep.hourUtc` | The day of the week (its English name) and hour (0–23 UTC) from which a week's [sweep](#the-weekly-sweep) of the issues outside the epics is due; needs `triage`, either scope; section absent (off) |
| `sweep.max`, `sweep.repository` | The most issues (1–100) one sweep lists; the work repository its issue is filed in; `40`, `epics.repository` |
| `sessions.hourUtc`, `sessions.repositories`, `sessions.issues` | GitHub only: legacy batch-receipt UTC day boundary (0–23, default 0), no longer a start schedule; and work repositories (strings or organization entries). The pass manages each repository's labelled anchor, see [sessions](#daily-sessions); needs `triagePools` or `planPools`; section absent (off). Legacy `sessions.issues` remains for one release with a warning; do not combine the keys. |
| `sessions.activity.threshold`, `sessions.idleDays`, `sessions.minHours`, `sessions.maxStarts` | Activity score needed to become due (positive, default 5), idle fallback interval (1–365 days, default 7), minimum interval between sessions (1–8760 hours, default 12), and positive per-pass attempt cap (default 1); busiest due repository first, ordinary pool pace and caps still apply. |
| `sessions.apply` | Apply the batch a day's session answers with on its anchor, once, with a receipt there, within the bounds its brief named and `--max-writes`, see [daily sessions](#daily-sessions) and [applying a batch](sessions.md#applying-a-batch); off, a batch is a person's to read; `false` |
| `sessions.compareAfter` | Optional trusted rollout timestamp, whole-second UTC ending `Z`; log per-repository triage/session dispatch creations in the equal 24-hour windows before and after it, with bounded reads and unknown coverage explicit; see [dispatch comparison](sessions.md#dispatch-comparison); absent (off) |
| `revisit.heldAfterDays`, `revisit.pools` | Days (1–90) for an issue a person holds; ordered pool names for revisit runs; `afterDays`, `triagePools` |
| `maintain.repos.sinceDays`, `maintain.repos.min`, `maintain.repos.max` | The repositories whose incoming pull requests a daily digest assesses: those with at least `min` (≥ 1) of the operator's opened or reviewed pull requests updated in `sinceDays` (1–365) days, the `max` (1–20) most active, derived once a day, see [maintain](#maintain); required |
| `maintain.repos.include`, `maintain.repos.exclude` | Repositories always kept (at most `max`) and never kept, no duplicates across both; `[]`, `[]` |
| `maintain.share` | The share (0 < share < 1) of each pool's allowance the digest keeps while due; needs `pools`; section absent (off). With `pace.speed` or a speed override, reserves from the multiplied allowance, not the original one, for both the digest and the other stages. |
| `maintain.digest.repository`, `maintain.digest.issue` | The digest issue, outside `maintain.repos.include`; its run is dispatched where the repository is public, else only planned; required |
| `maintain.hourUtc` | The hour, 0–23 UTC, from which a day's digest is due; required |
| `overlap.staleDraftHours` | With `overlap` set, an overlapping draft or PR labelled `needs-human` or `hold` unchanged this many hours (0–168; 0 never) does not hold a start, nor does a documentation-only overlap of a first-Priority issue, see [scheduling](#scheduling); `4`; section absent (off) |
| `overlap.staleHours` | With `overlap` set, how long (0–168 hours; 0 off) a pull request that overlap holds name, and that only a person moves, may stand still before it gets one needs-you card in place of its items' stall alarms, see [blockers](#blockers); `24`; section absent (off) |
| `pools` | Map of automatic pool names to pacing settings; `{}` (no automatic runs) |
| `pools.NAME.target`, `pools.NAME.burst` | Fraction of paced window to spend (0 < target ≤ 1), burst percentage points (0–100); `0.95`, `0` |
| `pace.speed`, `pace.marginPercent`, `pace.overrides` | Opt-in faster pacing, default speed 1 and margin 0; see [pacing](poll.md#configuration). Speed is finite and ≥ 1. An override names `pool`, `mode: "speed"`, `factor` ≥ 1 and required RFC 3339 `until` at most 7 days ahead (also supports `spend` and `hold`). Snapshot holds, missing readings and exhausted windows still hold. |
| `usage.url` | Broker usage endpoint; absent reads the published snapshot instead of refreshing |
| `usage.repository`, `usage.issue` | Private snapshot destination; required when pools are configured; writer is `bot` |
| `usage.probe` | Let a pool with no reading and no request since the broker started take one run a pass; `false` |
| `holds.repository`, `holds.issue` | Private destination of the hold snapshot for the control app (`agent-board/holds/v1`), the bot's own comment; may be the usage issue; absent (off) |
| `holds.needsYou` | Add the ranked [needs-you list](#what-is-built) (`agent-board/needs-you/v2`) to the hold snapshot; needs `holds`; `false` |
| `holds.proposals` | `{"repository", "label", "repositories", "org"?}`: list in the needs-you list the operator-action proposals on that repository's open issues with that label, checked as `action check` would with those `repositories` and `org`; needs `holds.needsYou`; absent (off) |
| `holds.drafts` | Repository whose open `review-draft` issues the needs-you list reads with review-send's source rules; needs `holds.needsYou`, GitHub only; absent (off) |
| `holds.approvalEvidence` | Add stage 2's head-bound [approval evidence](#approval-evidence-optional-v2-extension) to the needs-you list; needs `holds.needsYou`, GitHub only; `false` |
| `holds.actNow` | Add the [Act now](#act-now-optional-v2-extension) shortlist to the needs-you list; needs `holds.needsYou` and `holds.approvalEvidence`, GitHub only; `false` |
| `holds.passView` | Add the [pass view](#pass-view) (`agent-board/pass-view/v1`): the last passes, pool pace and runs in flight; needs `holds`, GitHub only; `false` |
| `holds.today` | Add [today's activity](#today) (`agent-board/today/v1`): UTC-day changes and starts, yesterday's private cost; needs `holds`, GitHub only; `false` |
| `holds.epicFocus` | Add the [epic focus](#epic-focus) (`agent-board/epic-focus/v1`): each open P0 epic's progress, runs and blockers; needs `holds` and `epics`, a GitHub board only; `false` |
| `holds.requestShare` | The percentage, 1–50, of the pass's request limit that [holds publication](#what-is-built) may spend, still within what work left; `15` |
| `decisions.repository`, `decisions.issue` | Existing decisions document read only with `holds.needsYou`; GitHub only; absent (off) |
| `direction.repository`, `direction.issue` | The issue whose body, the [operator's direction](#operator-direction), starts every brief the pass writes; a private repository the pass starts no run on; absent (off) |
| `stall.holdHours`, `stall.idleHours` | Tune the [stall alarms](#stall-alarms), which are on wherever `holds` is: hours (1–168) the same stuck hold may stay on an epic or a P0 or P1 item, and hours (1–168) an applying pass with candidates may start, apply and merge nothing; needs `holds`; `6`, `4` |
| `leases` | Reap the [leases](#leases) in `dispatchRepo` and count the rest toward `wip`, listed in the hold snapshot; `false` |
| `reruns` | Re-run failed required checks once per head, or a failed review job, round, triage or implement run once ([reruns](#reruns)); `false` |
| `reapOverdueRuns` | Cancel up to three overdue caller-workflow runs within write caps ([overdue dispatch runs](#overdue-dispatch-runs)); GitHub only, `false` |
| `starts.breakerRuns`, `starts.stallAfterMinutes` | Re-run a stage 4 run that failed before its agent started and leave its plan unspent; stop starting where this many (2–10) of the newest ended runs failed so with the same first error line; raise an alarm where nothing started for this many minutes (10–10080) with slots free, see [start failures](#start-failures); needs `epics.repository` to be `dispatchRepo`; `3`, `60`; section absent (off) |
| `budget.weeklyUsd` | Weekly spend at API list prices, in dollars, at which new runs wait (0 < budget ≤ 100000); needs `usage`, and without `usage.url` holds on the published snapshot's spend; absent holds nothing on spend |
| `budget.source`, `budget.url`, `budget.pools` | `"broker"` takes the budget from the broker's grant at `url` instead, each pool on the grant pool `pools` maps it to; every pool needs one; refuses `weeklyUsd` and pools' `target`/`burst`; needs `usage.url`; absent (off) |
| `budget.harnessRepositories` | Exact repositories of the harness, against which `budget --split` reports upstream work's share of spend, see [budget tree](#budget-tree); no duplicates; needs neither `weeklyUsd` nor `usage.url`; absent, the split is not reported |
| `prices` | List prices by model, `{"MODEL": {"input", "cached_input", "output"}}` in dollars per million tokens (0–10000), which [`agent-board cost`](cost.md#prices) prices runs at; a model left out is unpriced, never $0; `{}` |
| `cost.hourUtc` | The hour (0–23 UTC) from which the pass [publishes](cost.md#publishing) each of the last seven days' cost reports missing from `epics.repository`'s `data` branch; needs `epics`; section absent (off) |
| `cost.cache` | A directory keeping each read run summary by run id; absent, none |
| `state` | Optional disposable poll-cache path; absent means fresh reads |
| `store` | The [state store](#the-state-store)'s SQLite path, distinct from `state` and `livingStatus`, which an applying pass records its dispatch records, triage verdicts, plans, holds and changes watermarks in; GitHub only; absent (off) |
| `changeSweepHours` | Hours, 1–168, between full pull request walks; between them stage 2 visits only what the stage 0 changes diff lists ([change-driven walk](#change-driven-pull-request-walk)); needs `store` and `state`; GitHub only; 0 or absent (off) |
| `pr.reviewWorkflow` | Existing trusted review workflow; absent counts only operator reviews |
| `pr.reviewPools` | Ordered pools the pass starts the review job on itself, see [reviews](#reviews); needs `pr.reviewWorkflow`; `[]` leaves reviews to the job's `pull_request_target` runs |
| `pr.reviewDispatchRepositories` | Exact followed base repositories using ordinary `dispatch.yml` reviews and separate all-author intake; `[]` by default; needs `pr.reviewPools`; at most 50; GitHub only |
| `pr.draftReviewRepositories` | Review-only bot drafts and informational head-bound quick/deep buckets; `[]` by default; subset of `pr.reviewDispatchRepositories` and `pr.noMerge`; at most 50; GitHub only; see [draft buckets](#midstream-draft-buckets-opt-in-producer-slice-of-648) |
| `pr.readyFirstPartyDrafts` | Return eligible unheld bot drafts without a checkpoint to normal review; `false` by default; [GitHub only](#first-party-bot-drafts-github) |
| `pr.fixPools` | Ordered fix-round pools; `[]` leaves caller default, unpaced, so required when `follow` and `usage` are set |
| `pr.toilFixPool`, `pr.conflictFixPool` | Special fix pools; absent uses ordinary fix choice |
| `pr.mergeAuthors` | Extra authors eligible for existing green-check merge path; `[]` |
| `pr.queueOnlyRepository` | One exact followed `OWNER/REPO` whose ready PRs may only be enqueued; missing queue rules hold rather than falling back to direct merge; absent/null off; see [queue-only admission](poll.md#queue-only-repository-admission) |
| `pr.headOwners` | Logins whose head repositories the bot may push to, making its PRs there its own for fixes, rebases and merges; only the operator's review counts there; the fix bounds must admit those repositories and branches too; `[]`, the bot's fork alone |
| `pr.noMerge` | Exact `OWNER/REPO` base repositories never directly merged, enqueued or re-enqueued by the pass, while authorized rounds continue; no globs; `[]` |
| `pr.maintainers` | Exact `OWNER/REPO` base repositories whose PR follow-up is handed to another maintainer; `[]` (no handover), at most 50, GitHub only |
| `pr.operatorPaths` | Files, directories ending in `/`, or a JSON file's values other than its `FILE#/json/pointer` exemptions, a pull request changing any of which merges or is enqueued only on the operator's approval of its head, waiting as an approve row naming them, see [the poll](poll.md#configuration); relative, no globs, at most 50; `[]` |
| `pr.rebaseRounds` | Separate conflict-only round cap, 0–3; `0` charges normal fixes |
| `pr.fixRounds` | Fix rounds a pull request gets before its budget is exhausted and it goes to `pr.agentRecovery`'s triage, else `needs-human`; 1–5, all within the polling job's approval-free bound; `2`, see [the poll](poll.md) |
| `pr.stalledHeadReports` | [Fix-limit stop annotations](#stalled-head-reporting) per pass; 0–3, default 0 (off) |
| `pr.ownerBranches` | Skip a round, leaving it to the operator, on a head other than the bot's fork whose repository's default branch has no `.github/agentic-job/accept-owner-branches` naming it, which agentic-job's apply would refuse to push to; one contents read per such round, see [the poll](poll.md); `false` |
| `pr.ownSpaceOnly` | Write nothing in a followed repository outside our own space (the organization of the dispatch repository and the bot's own account): no label, claim, marker, merge, rerun, update or lock there; each step that would write, a stop included, is skipped and left to the operator as a `needs-human` wait the inbox lists, decided again each pass; see [the poll](poll.md). Stage 4 likewise starts no plan whose item is outside our own space: its candidate waits on the operator (`needs-operator`, `hold OWNER/REPO#N: its plan's OWNER/REPO#N is outside our own space …`) and draws no revisit. The bot's own pull requests are exempt: on them stage 2 takes its rounds, rebases and edits of them, and stage 4 starts `fixPlans`' fix runs, writing only on that pull request; a merge or stop there stays held; `false` |
| `pr.operatorReviewFixes` | With `notifications`, route nonempty operator changes-requested reviews on the bot's PR to existing bounded fix rounds instead of intake triage; mixed batches and other intents stay in triage. See [operator intake](poll.md); `false` |
| `pr.stopReasons` | Quote the checked `noop` or `missing_data` reason of the run that left the head unchanged in its stop, whoever directed the round; it starts, routes or releases nothing and changes no fix round; see [stop reasons](poll.md#stop-reasons-1119); `false` |
| `pr.reviewFailureReruns` | Where every failed check of the bot's fork head that would otherwise wait for its review is a job of `reviewWorkflow`'s `pull_request_target` run, by the rollup's workflow ID and event, re-run that run once instead of a fix round; a second failure stops without one, and any branch CI failure keeps the fix round; needs `pr.reviewWorkflow`, refused with `pr.reviewPools`; see [review run failures](poll.md#review-run-failures-1119); `false` |
| `pr.supervisorHolds` | Route recognized PR infrastructure stops to `needs-infra-fix`, not the operator; existing write/request caps apply. See [infrastructure stops](#infrastructure-stops); `false` |
| `pr.foldRounds` | Minimize as outdated the bot's routine marker each new round, refund, check rerun or review start supersedes, at the end of the pass, so a pull request shows its current round with the earlier ones folded; stops are never folded; at most 20 a pass, one `--max-writes` step; see [the poll](poll.md); `false` |
| `pr.quietWaits` | Decide a bot pull request unchanged in its listing (head, `updated_at`) since a whole read that left it waiting on the operator alone (a promotion or withheld-approval wait) from that listing, without reading it again, for at most four hours; GitHub only; see [quiet pull request waits](#quiet-pull-request-waits-github); `true` |
| `pr.checkReruns` | Only pre-fix failed-check retries and recovery waits ([reruns](#reruns)); one retry per head/check, no agent/review recovery or stacked-retarget updates; `false` |
| `pr.unstall` | Keep followed pull requests from waiting unseen, see [unstall](#unstall); needs every `workRepositories` entry in `follow`; `false` |
| `pr.stackRecovery` | Leave a [former stack](poll.md#stacked-pull-requests) to the operator until they review its head after the move, instead of guessing what it inherited; `false` |
| `pr.directionFirst` | Run the intake's search (a standalone poll's `operatorComments` and `notifications`) before the followed repositories' reads, so that they cannot spend stage 2's share first, at the walk's expense, see [the intake](#github-operator-direction-intake); `false` |
| `pr.mergeQueue.tries` | Opt into existing merge-queue path with bounded attempts, 1–5; section absent/off, present default `3` |
| `pr.staleDays` | Act on a stopped bot pull request the operator left alone this many days, 0–30, see below; a bot pull request not updated this long is no longer In Progress (stage 5); `0` (off) |
| `promote.forks` | Legacy map of fork repository to `{"upstream": "OWNER/REPO", "base": "BRANCH"}`, readable for one release for pinned callers. Every entry needs `origin=fork`, `bot-midstream` and GitHub fork status; upstream must equal GitHub's parent, base overrides its default branch. Without entries, `midstream` discovery supplies candidates from metadata. A non-fork attempt or conflicting parent is a hard error. Publication remains off by default through `promote.publish`. |
| `promote.publish` | Default `false`: allow standalone `promote --apply --max-writes N` to publish one upstream draft or update one same-head PR after fresh gates and operator current-head approval; three writes reserved; no pushes, ready changes or fork closure; the pass always remains read-only for promotion |
| `promote.onApproval` | Default `false`: standalone `promote` also evaluates draft fork PRs and, on a draft without a `/promote` command, takes the operator's latest deciding review approving the current head, submitted after its push, as the trigger (never `--human-text`); publication still needs `promote.publish` |
| `promote.botAuthorEmails` | Default `[]`: up to 16 exact former Git author emails allowed for promotion replay and sign-off, only when the author is explicitly unmapped and the committer login is the configured bot or `github-actions[bot]`. Does not relax approval or other promotion gates. |
| `promote.signoff.name`, `promote.signoff.email` | Reserved operator sign-off identity; both non-empty; required with `promote.forks`, no default; no sign-off is performed in the preview |
| `promote.policyRepository` | Repository whose default branch supplies upstream policy records, never written; required with `promote.forks`; read only after earlier candidate gates pass |
| `promote.policyPath` | Directory of the records in it, one `OWNER/REPO.md` per upstream; absent, its top level |

The PR stage otherwise uses today's default poll policy, including two fix
rounds and existing default continuation handling. Its runs use the same inline
pool definitions for pacing, by stage 1's refreshed usage like later
starts; no tiers or second pools file.

`pr.staleDays` (agent-board#325) ends the hold a stopped pull request keeps
on every item that overlaps it. A pull request of the bot's from its fork
that the poll labelled `needs-human`, and that conflicts with its base or has
changes requested (the operator's, or the review job's by its run), is stale
once the poll's stop is that many days old and the operator has not acted
since: no comment, review or review comment of theirs with text, no new head,
and the label's newest `labeled` event still the bot's. If no fix round ran
before the stop, it gets fix round 1, claimed from the stop and started as
the round on an operator's answer is (`fix: … so it gets a fix round`): the
label comes off once the run is recorded, and the old head's approval
cannot merge it until the round succeeds with a new head. Otherwise the poll
reads the label, head and operator's comments again, claims the close from the
stop as a reset or answer round is claimed, posts a new stop saying why and
closes it (`close: … so it is closed`), one `--max-writes` step; reopened, it
is left for another `staleDays`. A pull request with more reviews, checks or
labels than one query reads is left alone, as the poll waits on one otherwise. A round
on a stale stop counts as fix round 1, so a pull request gets at most one
such round before it is closed, unless a person resets it. The round
respects `--fix-bounds`, `--max-dispatch` and pacing like any other.

`needs-human` cannot tell a stop no one looked at from one that waits on a
decision, so a person holds a followed pull request with the label `hold`,
in any case (agent-board#562). Nothing in this stage takes it off: a held
pull request gets no stale round or close, no reset on the operator's
answer, no continuation, fix or rebase round, no merge or merge queue entry
and no other step, and its line is `skip: labelled hold`. The label is read
again just before a step's first write, and the stale close reads it a third
time with the head; one put on in between turns the step into `not taken:
labelled hold`. A review start that `reviewPools` defers to the end of the
pass is not read again. The hold reaches only what this stage starts: a
merge queue entry already made stays, and a run already dispatched can still
mark its draft ready, until agentic-job's apply honors the label.

Before a continuation, fix, rebase or answer round, or a rerun of a round's
run, one query lists the open pull requests whose head is the same branch of
the same repository. If one of them is in a repository the pass does not
follow, such as an upstream that only an approved promote may push to, no
round starts: `skip: left to the operator: its head is also the head of
OWNER/REPO#N, which this pass does not follow`. A query that fails, a head
branch that is gone, or more than the 20 pull requests it reads, skip the
round too. Merged and closed pull requests do not count.

A pull request labelled `needs-human` is otherwise only skipped, so the pass
does not pay for it: one query per repository with such a pull request lists
them, and only one with a conflict (or mergeability not known yet) or a change
request, which a stale stop could act on, is read whole, as all of them are
where that query fails. A pull request's comments come with its query, the REST
list being read only past its last 100; that query reads the label too, not
after the stop that needs-human writes after the label, so a stop less than a
minute old with no label reads the label again. Together these took a replay
of the board of 31 October from 173 requests to 98 in this stage.

No additional poll optional switches are exposed in this initial pass schema;
`poll` becomes this stage rather than a separate command, so the switches
not listed here go with it at the cutover unless a need adds them.
Credentials and transport-specific provider normalization are not
per-deployment config keys. The caller enables new work by setting
`workRepositories`, `wip`, pools and usage; triage additionally needs
`triage`, epic planning `epics.repository`, and the daily maintain
digest a `maintain` section, whose run is dispatched only where
`maintain.digest.repository` is public and `wip` leaves a slot. The cutover
PR must supply those settings explicitly; merely upgrading the binary
enables none of them.

## Replay and release gate

Record sanitized, complete live facts with injected clock and expected actions,
holds, writes and dispatch count; replay the contract, not every JavaScript unit
test. Include idle/free-slot boards on **22 and 23 October**, frozen epics with
completed applies but stale pending state, partial/ambiguous applies, overlap
behind rescue drafts, under-pace and over-pace pools, and Status derivation
on every rule above. Also exercise full WIP, an infrastructure failure rerun
once and a second one left for a person, missing/stale usage, invalid latest
plans, incomplete pages, lost dispatch responses and reruns after each write
boundary. Reruns must never duplicate creates or dispatches. Document
intentional differences under the drop list; zero dispatches on an idle board
with eligible free slots and usable pools is a regression, not success.

Before production, run preview then apply in a separate staging organization
with isolated repositories/project and credentials. Verify actual receipts,
recovery after interruption, capacity and overlap holds, and a second idle pass;
compare the recorded action trace with replay expectations. This document does
not claim those fixtures or the staging run have happened.

Cut over only after approval and that gate. One caller PR replaces the old
`poll.yml` jobs with a cron, serialized apply job, pinned agent-board build and
`agent-board pass --config … --apply`; delete the replaced scripts, their tests
and Justfile recipes, and disable their wake/chain triggers. No dual apply
actors. Move supervisor/release-train starts to their own crons first, preserving
their independent authorization. Keep existing receipts; optional caches may be
discarded. Rollback is reverting that single caller PR and stopping any queued
new pass before restoring the old actor; inspect ambiguous writes, never erase
claims to force a retry.

**Deployment examples only:** the source audit below is from
`cgwalters-forge/tracker` main at `1a550cc7d5089b30b5bd1e383a2efc7a9c27759c`;
the required staging deployment for that caller is `cgwalters-forge-stage`.
Neither name is a default or an agent-board policy.

## Drop list

These are deliberate removals from the audited caller, not implied parity;
the operator decided the list on 23 October 2026
([architecture](architecture.md#reruns-and-the-drop-list)). Everything here is
dropped except the one infrastructure rerun kept from the retry entry.
Links are immutable source locations; retained semantics are described above.

* [Fill mode, issue-page/candidate caps and accelerated planning][fill]: used
  spare pace to scan outside epics; one complete board candidate set and one
  scheduling rule remove starvation and the second set of limits.
* [Requested items][requested] and [enqueue][enqueue]: reordered work, wrote
  Priority/Todo and woke poll; use ordinary board Priority and the next cron,
  with no `items` bypass or `just enqueue` recipe.
* [Operator retry pools][operator-retry] and [recorded-plan outcome retries][retry]:
  retried failed runs, inferred blockers, closed merged outcomes and escalated
  exhaustion; retain receipts, but require a replacement plan/person instead
  of another retry state machine. GitHub closing keywords remain effective.
  Kept: one rerun of a run that failed for an infrastructure reason
  ([scheduling](#scheduling)), not of an agent's failure.
* [Scheduler triage verdicts, short-body heuristic and lost-question retries][triage]:
  guessed done/design from body length and answers, closed issues, retried then
  escalated; triage now only proposes a plan/hold, once per recorded request.
* [Automatic batching and batch-release probes][batch]: bundled sibling plans
  and recycled extras; one issue per scheduled run makes capacity and recovery
  unambiguous. Existing standalone dispatch batching is not removed.
* [Coordinator checkpoints, daily UTC boundary, failure counters and empty retry][checkpoint]:
  maintained a second pending/applied history; existing request/apply receipts
  plus observed effects replace it, elapsed intervals replace the wall-clock
  boundary, and unresolved runs require inspection rather than three retries.
* [Model-written status briefs/project health updates][status]: sampled PR/run
  history and published prose; not needed to start work or recover applies.
  Keep factual pass diagnostics, not a second reporting agent.
* [Title-based missing-effect matching][effects]: inferred created identities
  after a retained claim; use confirmed receipt identities or stop as ambiguous.
* [Approved-plan assignment/label choreography][approval]: special-cased an
  assigned needs-human plan and removed its label; explicit human removal of
  holds and operator epic designation suffice, with no implicit hold removal.
* [Broker probe/outage-issue lifecycle and global preview hold][broker]: opened,
  refreshed and closed outage issues, held all actors; fresh usable usage and
  ordinary dispatch failure reporting, plus the one infrastructure rerun,
  suffice for this pass. Outage monitoring
  belongs outside scheduling, in the [broker probe](broker-probe.md); no outage-based fix-round refunds are configured.
* [Encrypted private Decisions baseline][decisions]: read/compared private
  answers on every poll; the decisions document folds into the `needs-human`
  label, which is already a scheduling hold.
* [Supervisor starts][starts] and its [due][due], [profile][profile] and
  [repeat-failure][repeat] helpers: woke/paced a separate health actor and packed
  operator tasks; relocate with that actor's own cron, not into pass.
  [Release-train starts][starts] likewise move to its own cron.
* [Comment wakes][wake], [completion wakes, successor chain and dual jobs][workflow]:
  reduced cron latency but created several clocks and capacity races; one cron
  and serialized pass suffice. Remove separate BOARD_DISPATCH/COORDINATOR modes,
  stderr parsing and inter-job dispatched-item files.
* [Branch-head builds and revision-keyed artifact restore/backoff][workflow]:
  rebuilt twice and restored cached state to sustain a chain; pin once, make
  cache optional, and let the caller cron supply cadence. Never restore fork
  artifacts as trusted cache if a caller later adds persistence.
* [Usage freshness-only workflow wake][usage-refresh], [first-page publication
  restriction][publish] and [provider cost/empty machine meters][meters]:
  skip/wake optimization and UI compatibility fields are not scheduler rules;
  refresh inline, locate the trusted comment with bounded complete reads, omit
  cost estimates and machine-only meters. Keep private-only publication,
  authenticated writer, paced-window/burst/exhaustion calculation and original
  timestamps. Do not carry an old paced reading as proof that a missing short
  window is safe; a restart without current hold facts waits.
* [Old caller configuration][config]: remove source/branch, coordinator/status,
  fill/batch/retry/tier knobs and the separate usage/pools config files. The
  initial pass also does not expose optional standalone-poll operator-comment
  relays, notification subscriptions, operator-answer label clearing,
  collaborator locking, admission envelopes, diagnostic/continuation overrides
  or custom attribution. With `poll` folded into pass they go at the cutover;
  adding them to pass later requires a demonstrated need, not silent migration.

[fill]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/poll/schedule.cjs#L572-L659
[requested]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/poll/schedule.cjs#L693-L774
[enqueue]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/poll/enqueue.cjs#L88-L142
[operator-retry]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/poll/schedule.cjs#L467-L538
[retry]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/poll/schedule.cjs#L890-L929
[triage]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/poll/schedule.cjs#L813-L848
[batch]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/poll/schedule.cjs#L336-L385
[checkpoint]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/poll/coordinator.cjs#L107-L184
[status]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/poll/coordinator.cjs#L450-L519
[effects]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/poll/coordinator.cjs#L335-L380
[approval]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/poll/epics.cjs#L46-L72
[broker]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/poll/broker.cjs#L14-L100
[decisions]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/poll/decisions.cjs#L9-L78
[starts]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/workflows/poll.yml#L171-L191
[due]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/poll/supervisor-due.cjs#L4-L49
[profile]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/poll/supervisor-profile.cjs#L5-L68
[repeat]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/poll/supervisor-repeat.cjs#L4-L48
[wake]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/poll/comment-wake.test.cjs#L13-L65
[workflow]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/workflows/poll.yml#L8-L266
[usage-refresh]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/usage/usage.cjs#L232-L264
[publish]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/usage/usage.cjs#L266-L295
[spend]: https://github.com/cgwalters-bot/praxis-credential-broker/issues/38
[grant]: https://github.com/cgwalters-bot/praxis-credential-broker/issues/41
[meters]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/usage/usage.cjs#L123-L187
[config]: https://github.com/cgwalters-forge/tracker/blob/1a550cc7d5089b30b5bd1e383a2efc7a9c27759c/.github/poll/agent-board.json#L1-L62
