# Repository PR backpressure

> This text is LLM generated.

The concrete failure is new independent implementations accumulating faster than
their PRs land, wasting fix and rebase runs as shared paths repeatedly conflict.
`openPrCap: 6` opts the GitHub pass into per-destination-repository backpressure;
omitting the key leaves it off. Values must be 1–100. At or above the cap, a new
`implement` plan (including a retry) waits with `open-pr-cap`. Triage and landing
work remain eligible under their existing pools, bounds and dispatch limits.
The pass exempts repositories that its `midstream` discovery verifies have
both the configured topic and GitHub fork status. Drafts there wait for
promotion, not for landing in the fork. A topic alone or `pr.noMerge` alone
does not exempt a repository. The summary shows the cap and observed open bot
PR counts for repositories subject to it, and lists exempt forks separately.

The cap is advice to the coordinator, not a stop it cannot get past
([#1020](https://github.com/cgwalters-forge/agent-board/issues/1020)). An
implementation starts at the cap anyway when its plan says why in
[`past_cap`](../job-plans.md#format), its issue is labelled `harness-repair`, is
at the board's top Priority, or is a child of the live [`epics.focus`](../pass.md#scheduling).
Its start or rerun line then carries `past open-pr-cap (…): REASON`, giving
the count and the reason; the hold of any other start names `past_cap`. An
unread count is overridden the same way, and the start line says the count was
unread. Every other limit and check still applies to such a start.

The `harness-repair` label marks a repair of the harness that runs the board,
such as a failing pass operation: while the harness is broken, the PRs the cap
waits on cannot land (tracker#1973). The supervisor's
[pass-failure bugs](../supervisor-requests.md#opt-in-pass-failure-recovery)
carry it. Anyone who can label issues can apply it, as they can set Priority.

Where the cap applies, counts include all open PRs authored by the configured
bot, including drafts, whether board-linked or not. Followed repositories reuse their complete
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
paths are read once and shared across these phases. Exempt midstream forks
also skip this cap-driven overlap wait; standalone poll has no midstream
discovery and keeps applying its configured cap to the repositories it walks.
Unread path coverage is conservative. The older-PR scan considers at most 100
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

## Landable first (#1351)

The overlap wait above can line a cluster up behind an older PR that cannot
land soon: on 2026-12-06 twenty agent-board PRs waited behind one going
through seven failed fix rounds, and the next line formed behind one that
conflicted with main. Set `pr.landableFirst: true` (off by default; it does
nothing without `openPrCap`) so that only an older PR that can land soon holds
younger work. One whole read of each older, unparked, overlapping PR judges it:

- a draft, one that conflicts with its base, one whose poll marker is a stop,
  or one more than one fix round in without approval does not hold;
- one approved at its head, as the poll reads approval (the operator's newest
  verdict, else the review job's where it counts), holds first, the oldest such;
- otherwise the oldest one at most one fix round in holds. A read that fails
  holds, as does work past the 100-PR scan bound, as without the option.

The wait names the PR, why it holds and those passed over, for example
`open-pr-cap: land o/r#12 first (approved); overlapping paths; passed over
#7 (3 fix rounds), #9 (conflicts with its base)`. A cluster whose older
members all cannot land soon waits on none of them.

With the option, `CHANGELOG.md`, `crates/board-forge/src/pass/features.rs`
and `docs/pass/configuration.md` count as no overlap: nearly every change
appends to them, and a rebase resolves their conflicts mechanically. A merge
step still never waits, and the passed-over PRs still count toward the cap.

## Aged overlap recovery (observation only)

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
ordered commits when opening one checked replacement PR`. The same line gives
the observed default-branch commit and each source as `#N@HEAD` in ascending PR
number order. For a manual rebuild, recheck the base and each source head before
using the list; if any changed, the observation no longer describes the group.
The line is neither a dispatch plan nor authority to close PRs.

Tracker's [checked new-PR handback](https://github.com/cgwalters-forge/agentic-job/blob/cc95cd66706489618c19568a12f7e991520efe02/docs/safe-outputs.md#what-the-agent-does)
makes one patch for one commit. Its replacement-series output updates an
existing PR branch, not a new PR.
The manually coordinated [#4312 rebuild](https://github.com/cgwalters-forge/agentic-job/issues/4312)
already landed as [#4313](https://github.com/cgwalters-forge/agentic-job/pull/4313/commits),
but grouped five source PRs into one commit. It is not evidence of a
commit-preserving new-PR handback.

Until dispatch can return one independently checked new PR containing the
ordered source commits and their original messages and trailers, this option
does not file recovery issues, dispatch work, waive overlap, or close PRs.
Future writes need a trusted recovery record binding the source heads and the
accepted replacement PR; a free-text `Supersedes #N` line is not authority.
