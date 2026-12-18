# One configuration file

> This text is LLM generated.

The v1 JSON field inventory below is exhaustive; reject unknown keys and nulls.
Required means no default. Optional sections are absent/off unless stated.
The file has no `schema` or `version` key: **v1 names this documented baseline**,
not a new field to add to a deployment. It is not the poll/supervisor's
agent-board.json and does not automatically accept the old caller file.
The pinned executable/build reference belongs in the workflow, not this file.

`retryTransport` (GitHub only, default `false`) keeps a dropped connection or
timeout on a read from failing the whole pass. The shared client retries REST
GETs, downloads and GraphQL queries at most twice, after 1 and 2 seconds for
consecutive transport failures, within the existing retry deadline. Transport
retries share the client's retry accounting with rate limits and REST server
errors; they never resend a mutation or otherwise change write retry policy.
The pass logs and defers an individual unreadable PR, a promotion handoff that
runs out of transport retries, or a dynamically discovered midstream whose
parent cannot be read; with `promote.publish`, such a fork
holds repairs and hand-over as a failed publication discovery would. Required
inventory reads, explicitly followed midstream parents and non-transient
failures retain their existing error handling. `--check-config` still requires complete repository resolution.

## Organization repository entries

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
the resolved `follow` list are accepted. See [poll configuration](../poll.md#configuration)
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

## The caller repository

A machine with only a token needs no checkout of the caller: given no
`--config`, `dispatch`, `watch`, `status`, and live `changes` without `--record`
read this file from the repository that `AGENT_BOARD_CALLER` names (`OWNER/REPO`), at
`.github/pass.json` on its default branch, with the command's own token.
The branch's commit is resolved first and the file read at that commit, which
one stderr line names (`pass configuration: OWNER/REPO/.github/pass.json at
COMMIT`). A pull request's head is never read, so a proposed change takes
effect only once merged. Caller reads refuse HTTP redirects, and the
repository's metadata `full_name` must match the variable, case aside.
The file must be inline in the contents API's
answer, at most 1 MiB; nothing is cached beyond the command's run.

An explicit `--config` always wins. `dispatch` also ignores `AGENT_BOARD_CALLER`
when given `--caller`. Otherwise the caller configuration supplies omitted
flags: `dispatchRepo` for `--caller`, `dispatchWorkflow` for
`--workflow`, `dispatchRef` for `--ref`, `operator` for `--operator`, and `bot`
for `--bot`. Without an explicit `--planner`, only the operator may write and
edit plans, including session plans. If `dispatchRef` is absent, the default is
the dispatch repository's default branch. Explicit flags override these
defaults, but [admission](../job-plans.md#the-boards-limits) still applies:
for example, the repository and workflow must match the ones the pass counts.
`--dispatch-routing` cannot be combined with a pass configuration from either source.

With the variable unset or empty, `dispatch` requires `--caller`, `--workflow`,
and `--operator` and defaults `--ref` to `main`. These flag requirements also
apply with an explicit `--config`. Without either configuration source,
`changes` reads `.github/pass.json` in the current directory, `watch` reads
notifications, and `status` requires `--config`. `changes --record`,
`changes --replay`, and `pass` ignore the variable.

## v1 parsing and compatibility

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
[`fixtures/forgejo/pass-contract.json`](../../fixtures/forgejo/pass-contract.json),
which a test keeps complete, so an option added here needs one there
([forges](../forges.md#a-forgejo-pass)).

Regression anchors are `pass::tests::config_table`, `sweep_config_table` and the
cost configuration tests, plus `v1_representative_config`. The latter loads
[`fixtures/pass/config-v1.json`](../../fixtures/pass/config-v1.json), a synthetic,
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
values when work is off. The [architecture's open questions](../architecture.md#open-questions)
remain open; this inventory is not an implementation claim for proposed behavior.

| Key | Meaning; default |
| --- | --- |
| `operator`, `bot` | Direction/plan writer and applying bot logins; required |
| `dispatchRepo`, `dispatchWorkflow`, `dispatchRef` | Caller repository/workflow/ref; required, required, caller default branch |
| `trackingRepo` | The repository that hosts the tracking issues of operator comments on someone else's pull request or outside our own space, their claims, the staged direction of a `midstream` fork with issues disabled and the filing destination triage briefs name, see [operator direction](operator-direction.md#github-operator-direction-intake); run URLs, own-space membership and leases keep following `dispatchRepo`, and `direction.repository` may not be it; `dispatchRepo` |
| `follow` | Exact repositories for existing PR follow-up; `[]` |
| `midstream.owner`, `midstream.topic` | The organization, `dispatchRepo`'s owner, whose repositories with the GitHub topic stage 2 follows and never merges in, as if in `follow` and `pr.noMerge`, read with one listing of at most 5 pages a pass; absent is off with no reads |
| `authored` | The most repositories, 1–10, a pass adds to `follow` from the search for the bot's open pull requests (at most 3 pages a pass), taking turns from a cursor in the state, never merging in them, following only the bot's pull requests there and writing nothing there outside our own space; absent is off with no reads |
| `workRepositories` | Exact allowed planning/implementation repositories; `[]` |
| `board.owner`, `board.project` | Project owner and positive project number; required when work is enabled |
| `board.priorityField` | Priority single-select field; `"Priority"` |
| `epics.repository` | Repository containing live epics; absent disables epic planning |
| `epics.inWorkRepositories` | Also take operator-labelled epics in every work repository as live, for candidates only; `false` |
| `epics.focus` | The one live epic, `OWNER/REPO#N`, whose planning, applies and children go first, everything else starting only as spillover; refused where it is not a live epic, and on a Forgejo board, see [scheduling](../pass.md#scheduling); unset (no focus) |
| `epics.maxAppliesPerPass` | The most accepted epic plans a pass applies (1–10), the focus epic's first, then in Priority order; a refused plan does not count, and `--max-writes` still holds what they write; `1` |
| `epics.close` | Close as completed a due epic whose sub-issues are all closed, rather than ask the operator once, see [what is built](built.md#what-is-built); `false` |
| `epics.heldPlanHours` | GitHub only: where stage 4 held every candidate it read (the rest unread only for its budget) and a `planPools` pool is under pace, plan one unplanned live epic a pass whose last planning request is at least this many hours (0–168) old, see [what is built](built.md#what-is-built); `0` (off) |
| `wip` | Total active-run limit, integer 0–100; `0` (new work off) |
| `requestShare` | GitHub only: estimate the request budget from 1–90% of the smaller remaining REST/GraphQL pool, read free from `GET /rate_limit` before any request; also stop GraphQL at its observed/estimated point share. Not a retained-headroom guarantee: a query can overshoot and missing costs are estimated. Where the read fails the fixed 650 holds, see [the request budget from the rate limit](request-budget.md#the-request-budget-from-the-rate-limit); absent (the fixed 650) |
| `requestWindow` | GitHub only, with `requestShare`: `{"passMinutes": 1–60, "floor": 1–15000}` spreads the remaining allowance over the passes expected before the reset, at least `floor` and at most the share, and holds a pass at 0 requests where the share is under `floor`; see [spreading the budget over the window](request-budget.md#spreading-the-budget-over-the-window); absent (off) |
| `triage` | Permit no-plan triage: `true` (scope `all`, every candidate) or `{"scope": "epics"\|"all"}` (default `epics`: only the children of live epics; needs `epics`), see [scheduling](../pass.md#scheduling); `false` |
| `operatorIntakeFirst` | Consider an operator-opened, unparented Todo issue with no Priority in a followed work repository outside our own space before the ranked candidates, see [followed issue intake](followed-intake.md#followed-issue-intake); needs `issueIntake`; `false` |
| `stopOnAuthenticationLoss` | Stop sending requests with a GitHub credential after [authentication loss](credentials.md#stop-after-authentication-loss); GitHub only; `false` |
| `controllerLease.repository`, `controllerLease.ref` | GitHub only: an applying pass, in Actions or not, writes only while it holds this one controller lease, the ref (under `refs/`, below `agent-board/`, outside the run-slot `leases` and CI repair refs) in this private repository. It sizes its budget first, keeping the lease's take, release and renewals out of it, and with none left defers without taking the lease. It takes the lease before anything else; where another holder's has not expired, or another writer changes it first, the pass writes nothing to the board and ends successfully, saying who holds it until when, while an unreadable lease fails it. A pass that did not take the lease, for either reason, saves no state, store, steps or response cache. It renews the lease while it works and releases it at the end; it reads the lease before every write, and a lease lost or unreadable stops every later write and fails the pass, saying how many were admitted, as does a release another writer moved it before. A start whose send is refused after its dispatch record was posted fails naming the record, which holds its plan until the plan is posted again; its run slot reservation expires. The read before each write is outside the request budget and counted on the release line. Any GraphQL document that is not positively a query counts as a write. Lines and errors name the holder by a random short id only. A preview takes none. Other writers take it the same way: `promote --apply`, which reads this file, keeps the lease's requests out of its budget and checks the lease before its git push too, and `supervise execute` and `supervise restart` given it as `--pass-config` (see [supervisor](../supervisor-requests.md#the-controller-lease)); finding it held, each writes nothing, says who holds it until when, and succeeds without waiting. `dispatch --apply` does not take it: a person runs it by hand, and refusing for the many minutes a pass may hold the lease would cost more than the collision, which its plan claim with read-back (the dispatch record) and its active-run admission check already keep from starting a run twice; those are bounded checks, not a lock. Timing and the clock margin it assumes are in `pass/controller.rs`; section absent (off) |
| `planPools`, `triagePools` | Ordered pool names for epic planning/no-plan triage; `[]`, `planPools` |
| `triageFollowUpDays` | Act on an ended triage's verdict and triage again once its inputs changed; the most (0–30 days) the wait after a run that had nothing to do doubles to, for epic planning too, see [scheduling](../pass.md#scheduling); needs `triage`; `0` (off) |
| `triageReplans` | GitHub only: a triage that planned nothing is asked to plan again once its wait passes, changed inputs or not, at most this many times (0–10) in a row, after which an unchanged issue waits on the operator, see [scheduling](../pass.md#scheduling); needs `triageFollowUpDays`; `0` (off) |
| `triageClose` | Close an issue locked throughout its triage on a `done` (as completed) or `obsolete` (as not planned) triage verdict instead of labelling it `needs-human`, one refused for news since the verdict waiting as `needs-close`, see [scheduling](../pass.md#scheduling); needs `triageFollowUpDays`; `false` |
| `assignHolds` | Stage 4 waits on the operator by assigning them rather than by the `needs-human` label, which it moves to an assignment; any response of theirs (a comment, or an unassignment) releases the wait, and the pass then takes its assignment off, see [scheduling](../pass.md#scheduling). Stage 2 requests their PR review instead of labelling a stop; submitting a review or removing that request releases it, see [poll](../poll.md#one-pass). GitHub only; `false` |
| `readFreeHolds` | GitHub only: apply board-proven holds before assignment reads, leaving request budget for ready candidates; no cached holds or new eligibility; `false` |
| `scheduleRestReads` | GitHub only: use [conditional REST issue and timeline reads](conditional-responses.md#persisting-conditional-responses) in schedule look-ahead; `false` |
| `leanReads` | GitHub only: hold an unchanged candidate's triage cooldown or open-pr-cap again without reading it while the board shows it unchanged, see [lean reads](lean-reads.md#lean-reads-github); `false` |
| `reuseGraphqlItems` | GitHub only: reuse selected GraphQL discovery reads from unchanged current-pass listing evidence, see [GraphQL item reuse](graphql-reuse.md#graphql-item-reuse-github); `false` |
| `idleReplan` | GitHub only: at most two changed live epics planned early by an idle stage 4 when its selected planning pool is under pace and resets within 48 hours; existing holds and caps remain; `false` |
| `existingChildPlans` | GitHub only: let an epic plan post a dispatchable job plan on an existing open child via `post_job_plan`; existing repository, claim and write bounds remain; `false`. See [epic plans](../epic-plans.md). |
| `reserveOperator` | GitHub only: every triage brief states the `operatorAsk` bar for `needs-operator`, a `needs-design` verdict is planned rather than asked, and with `assignHolds` a verdict whose assignment the bot took off is triaged again rather than assigned again, see [reserving the operator](reserve-operator.md#reserving-the-operator); needs `triageFollowUpDays` and `operatorAsk`; `false` |
| `replanInvalid` | GitHub only: request one replacement of an invalid bot-written job plan or unparseable epic plan before asking the operator; existing holds and start caps remain; `false` |
| `replanClosedTarget` | GitHub only: ask one replacement triage of an open issue whose bot-written hosted implement plan names a separate, closed issue, once per closed issue; needs `triage`, and existing holds and start caps remain, see [closed targets](epics.md#epic-planning-and-recovery); `false` |
| `replanIndependentPr` | GitHub only: triage the bot's implement plan comment for its issue's own repository again (hold an operator's), instead of starting it, when another implement run's open pull request linking its issue opened after the plan was written, see [starting work](starts.md#starting-work); needs `triage` (else the plan waits on the operator), and existing holds and start caps remain; `false` |
| `researchPlans` | GitHub only: start accepted research plans on their own issue under existing pacing and caps; `false` |
| `fixPlans` | GitHub only: ask follow-through on promoted work for a fix plan on its upstream pull request, and start accepted fix plans on the bot's open pull requests within `--fix-bounds`, see [scheduling](../pass.md#scheduling). Stage 2 then takes no step outside our own space but the bot's own rounds on a pull request it authored there with no same-head midstream pull request, see [the poll](../poll.md); `false` |
| `sessionPlans` | GitHub only: start the operator's own accepted [session](../sessions.md) plans on their own issue under existing pacing and caps, as `researchPlans` starts research plans; the planner's session plans wait on the operator; `false` |
| `stackHeld` | GitHub only: stack an implement start held only by the issue's own open pull request, the bot's, on that pull request where it is a `dispatch/` branch of the repository itself, see [stacking held work](../job-plans.md#stacking-held-work); `false` |
| `ciRepair` | GitHub only: an implement plan with `ci_repair` starts, or is re-run, only under its repository's one CI repair claim in `dispatchRepo`, bound to the repair's pull request, see [CI repair claims](../job-plans.md#ci-repair-claims); `false` |
| `skipActiveWork` | Skip issue triage/replanning while the operator's or bot's open closing PR, its plan-run's linked PR, or unchanged research work answers it (GitHub only); `false` |
| `replanAfterDays` | Triage an issue still open after its dispatched implement plan's run, this many days (0–30) after the dispatch record, or at once when the run's pull request merged without closing it, see [scheduling](../pass.md#scheduling); needs `triage`; `0` (off) |
| `bodyPlans` | Start a P0 or P1 issue with no plan comment by the plan in its body, see [scheduling](../pass.md#scheduling); `false` |
| `revisit.perPass`, `revisit.afterDays` | Revisit up to this many (1–5) old candidates a pass with spare slots, once untouched this many days (1–90), see [revisits](revisits.md#revisits); needs `triage`; section absent (off) |
| `forgejoIntake.state` | Forgejo only: opt-in operator issue-comment routing with a separate per-instance cursor file, see [native issue intake](../forges.md#native-issue-intake); section absent (off). Caller follow-up: tracker `.github/forgejo-pass.json`, `forgejoIntake: {"state": ".state/forgejo-intake.json"}`, only after #271 prerequisites; not the GitHub pass config |
| `sweep.weekday`, `sweep.hourUtc` | The day of the week (its English name) and hour (0–23 UTC) from which a week's [sweep](weekly-sweep.md#the-weekly-sweep) of the issues outside the epics is due; needs `triage`, either scope; section absent (off) |
| `sweep.max`, `sweep.repository` | The most issues (1–100) one sweep lists; the work repository its issue is filed in; `40`, `epics.repository` |
| `sessions.hourUtc`, `sessions.repositories`, `sessions.issues` | GitHub only: legacy batch-receipt UTC day boundary (0–23, default 0), no longer a start schedule; and work repositories (strings or organization entries). The pass manages each repository's labelled anchor, see [sessions](daily-sessions.md#daily-sessions); needs `triagePools` or `planPools`; section absent (off). Legacy `sessions.issues` remains for one release with a warning; do not combine the keys. |
| `sessions.activity.threshold`, `sessions.idleDays`, `sessions.minHours`, `sessions.maxStarts` | Activity score needed to become due (positive, default 5), idle fallback interval (1–365 days, default 7), minimum interval between sessions (1–8760 hours, default 12), and positive per-pass attempt cap (default 1); busiest due repository first, ordinary pool pace and caps still apply. |
| `sessions.apply` | Apply the batch a day's session answers with on its anchor, once, with a receipt there, within the bounds its brief named and `--max-writes`, see [daily sessions](daily-sessions.md#daily-sessions) and [applying a batch](../sessions.md#applying-a-batch); off, a batch is a person's to read; `false` |
| `sessions.compareAfter` | Optional trusted rollout timestamp, whole-second UTC ending `Z`; log per-repository triage/session dispatch creations in the equal 24-hour windows before and after it, with bounded reads and unknown coverage explicit; see [dispatch comparison](../sessions.md#dispatch-comparison); absent (off) |
| `revisit.heldAfterDays`, `revisit.pools` | Days (1–90) for an issue a person holds; ordered pool names for revisit runs; `afterDays`, `triagePools` |
| `maintain.repos.sinceDays`, `maintain.repos.min`, `maintain.repos.max` | The repositories whose incoming pull requests a daily digest assesses: those with at least `min` (≥ 1) of the operator's opened or reviewed pull requests updated in `sinceDays` (1–365) days, the `max` (1–20) most active, derived once a day, see [maintain](maintain.md#maintain); required |
| `maintain.repos.include`, `maintain.repos.exclude` | Repositories always kept (at most `max`) and never kept, no duplicates across both; `[]`, `[]` |
| `maintain.share` | The share (0 < share < 1) of each pool's allowance the digest keeps while due; needs `pools`; section absent (off). With `pace.speed` or a speed override, reserves from the multiplied allowance, not the original one, for both the digest and the other stages. |
| `maintain.digest.repository`, `maintain.digest.issue` | The digest issue, outside `maintain.repos.include`; its run is dispatched where the repository is public, else only planned; required |
| `maintain.hourUtc` | The hour, 0–23 UTC, from which a day's digest is due; required |
| `maintain.today` | Ask the digest for a ranked `## Today` section, reading CI on each repository's default branch and the digest repository's `review-draft` issues, see [the Today section](maintain.md#the-today-section); `false` |
| `overlap.staleDraftHours` | With `overlap` set, an overlapping draft or PR labelled `needs-human` or `hold` unchanged this many hours (0–168; 0 never) does not hold a start, nor does a documentation-only overlap of a first-Priority issue, see [scheduling](../pass.md#scheduling); `4`; section absent (off) |
| `overlap.staleHours` | With `overlap` set, how long (0–168 hours; 0 off) a pull request that overlap holds name, and that only a person moves, may stand still before it gets one needs-you card in place of its items' stall alarms, see [blockers](blockers.md#blockers); `24`; section absent (off) |
| `pools` | Map of automatic pool names to pacing settings; `{}` (no automatic runs) |
| `pools.NAME.target`, `pools.NAME.burst` | Fraction of paced window to spend (0 < target ≤ 1), burst percentage points (0–100); `0.95`, `0` |
| `pace.speed`, `pace.marginPercent`, `pace.overrides` | Opt-in faster pacing, default speed 1 and margin 0; see [pacing](../poll.md#configuration). Speed is finite and ≥ 1. An override names `pool`, `mode: "speed"`, `factor` ≥ 1 and required RFC 3339 `until` at most 7 days ahead (also supports `spend` and `hold`). Snapshot holds, missing readings and exhausted windows still hold. |
| `usage.url` | Broker usage endpoint; absent reads the published snapshot instead of refreshing |
| `usage.repository`, `usage.issue` | Private snapshot destination; required when pools are configured; writer is `bot` |
| `usage.probe` | Let a pool with no reading and no request since the broker started take one run a pass; `false` |
| `holds.repository`, `holds.issue` | Private destination of the hold snapshot for the control app (`agent-board/holds/v1`), the bot's own comment; may be the usage issue; absent (off) |
| `holds.needsYou` | Add the ranked [needs-you list](built.md#what-is-built) (`agent-board/needs-you/v2`) to the hold snapshot; needs `holds`; `false` |
| `holds.proposals` | `{"repository", "label", "repositories", "org"?}`: list in the needs-you list the operator-action proposals on that repository's open issues with that label, checked as `action check` would with those `repositories` and `org`; needs `holds.needsYou`; absent (off) |
| `holds.drafts` | Repository whose open `review-draft` issues the needs-you list reads with review-send's source rules; needs `holds.needsYou`, GitHub only; absent (off) |
| `holds.approvalEvidence` | Add stage 2's head-bound [approval evidence](needs-you.md#approval-evidence-optional-v2-extension) to the needs-you list; needs `holds.needsYou`, GitHub only; `false` |
| `holds.actNow` | Add the [Act now](needs-you.md#act-now-optional-v2-extension) shortlist to the needs-you list; needs `holds.needsYou` and `holds.approvalEvidence`, GitHub only; `false` |
| `holds.passView` | Add the [pass view](pass-view.md#pass-view) (`agent-board/pass-view/v1`): the last passes, pool pace and runs in flight; needs `holds`, GitHub only; `false` |
| `holds.today` | Add [today's activity](today.md#today) (`agent-board/today/v1`): UTC-day changes and starts, yesterday's private cost; needs `holds`, GitHub only; `false` |
| `holds.epicFocus` | Add the [epic focus](epic-focus.md#epic-focus) (`agent-board/epic-focus/v1`): each open P0 epic's progress, runs and blockers; needs `holds` and `epics`, a GitHub board only; `false` |
| `holds.memoEpicActivity` | Reuse [comment evidence for needs-you epic activity](needs-you.md#epic-activity-comment-memo) when the issue has not changed; requires `holds.needsYou`, `epics`, and trusted private `state`; GitHub only; `false` |
| `holds.requestShare` | The percentage, 1–50, of the pass's request limit that [holds publication](built.md#what-is-built) may spend, still within what work left; `15` |
| `decisions.repository`, `decisions.issue` | Existing decisions document read only with `holds.needsYou`; GitHub only; absent (off) |
| `direction.repository`, `direction.issue` | The issue whose body, the [operator's direction](operator-direction.md#operator-direction), starts every brief the pass writes; a private repository the pass starts no run on; absent (off) |
| `stall.holdHours`, `stall.idleHours` | Tune the [stall alarms](stall-alarms.md#stall-alarms), which are on wherever `holds` is: hours (1–168) the same stuck hold may stay on an epic or a P0 or P1 item, and hours (1–168) an applying pass with candidates may start, apply and merge nothing; needs `holds`; `6`, `4` |
| `leases` | Reap the [leases](leases.md#leases) in `dispatchRepo` and count the rest toward `wip`, listed in the hold snapshot; `false` |
| `reruns` | Re-run failed required checks once per head, or a failed review job, round, triage or implement run once ([reruns](reruns.md#reruns)); `false` |
| `retryRunnerShutdowns` | Dispatch the same hosted plan once more after a [runner shutdown](reruns.md#reruns) before check; GitHub only, `false` |
| `reapOverdueRuns` | Cancel up to three overdue caller-workflow runs within write caps ([overdue dispatch runs](overdue-runs.md#overdue-dispatch-runs)); GitHub only, `false` |
| `starts.breakerRuns`, `starts.stallAfterMinutes` | Re-run a stage 4 run that failed before its agent started and leave its plan unspent; stop starting where this many (2–10) of the newest ended runs failed so with the same first error line; raise an alarm where nothing started for this many minutes (10–10080) with slots free, see [start failures](start-failures.md#start-failures); needs `epics.repository` to be `dispatchRepo`; `3`, `60`; section absent (off) |
| `budget.weeklyUsd` | Weekly spend at API list prices, in dollars, at which new runs wait (0 < budget ≤ 100000); needs `usage`, and without `usage.url` holds on the published snapshot's spend; absent holds nothing on spend |
| `budget.source`, `budget.url`, `budget.pools` | `"broker"` takes the budget from the broker's grant at `url` instead, each pool on the grant pool `pools` maps it to; every pool needs one; refuses `weeklyUsd` and pools' `target`/`burst`; needs `usage.url`; absent (off) |
| `budget.harnessRepositories` | Exact repositories of the harness, against which `budget --split` reports upstream work's share of spend, see [budget tree](budget.md#budget-tree); no duplicates; needs neither `weeklyUsd` nor `usage.url`; absent, the split is not reported |
| `prices` | List prices by model, `{"MODEL": {"input", "cached_input", "output"}}` in dollars per million tokens (0–10000), which [`agent-board cost`](../cost.md#prices) prices runs at; a model left out is unpriced, never $0; `{}` |
| `cost.hourUtc` | The hour (0–23 UTC) from which the pass [publishes](../cost.md#publishing) each of the last seven days' cost reports missing from `epics.repository`'s `data` branch; needs `epics`; section absent (off) |
| `cost.cache` | A directory keeping each read run summary by run id; absent, none |
| `state` | Optional disposable poll-cache path; absent means fresh reads |
| `store` | The [state store](state-store.md#the-state-store)'s SQLite path, distinct from `state` and `livingStatus`, which an applying pass records its dispatch records, triage verdicts, plans, holds and changes watermarks in, and its stage 2 steps beside it in `PATH-steps`; GitHub only; absent (off) |
| `changeSweepHours` | Hours, 1–168, between full [pull request walks](change-walk.md#change-driven-pull-request-walk) and between fresh decisions for unchanged [idle epics](../pass.md#change-driven-epic-replans); needs `store` and `state`; GitHub only; 0 or absent (off) |
| `publicState` | `true`: persist only the PR walk's position, as a number ([public state](public-state.md#public-state)); needs `state`, does not allow `store`; GitHub only; absent (off) |
| `pr.reviewWorkflow` | Existing trusted review workflow; absent counts only operator reviews |
| `pr.reviewPools` | Ordered pools the pass starts the review job on itself, see [reviews](reviews.md#reviews); needs `pr.reviewWorkflow`; `[]` leaves reviews to the job's `pull_request_target` runs |
| `pr.reviewDispatchRepositories` | Exact followed base repositories using ordinary `dispatch.yml` reviews and separate all-author intake; `[]` by default; needs `pr.reviewPools`; at most 50; GitHub only |
| `pr.draftReviewRepositories` | Review-only bot drafts and informational head-bound quick/deep buckets; `[]` by default; subset of `pr.reviewDispatchRepositories` and `pr.noMerge`; at most 50; GitHub only; see [draft buckets](reviews.md#midstream-draft-buckets-opt-in-producer-slice-of-648) |
| `pr.readyFirstPartyDrafts` | Return eligible unheld bot drafts without a checkpoint to normal review; `false` by default; [GitHub only](bot-drafts.md#first-party-bot-drafts-github) |
| `pr.fixPools` | Ordered fix-round pools; `[]` leaves caller default, unpaced, so required when `follow` and `usage` are set |
| `pr.toilFixPool`, `pr.conflictFixPool` | Special fix pools; absent uses ordinary fix choice |
| `pr.mergeAuthors` | Extra authors eligible for existing green-check merge path; `[]` |
| `pr.queueOnlyRepository` | One exact followed `OWNER/REPO` whose ready PRs may only be enqueued; missing queue rules hold rather than falling back to direct merge; absent/null off; see [queue-only admission](../poll.md#queue-only-repository-admission) |
| `pr.recoverAutoMergeQueue` | Enqueue approved, clean own-space PRs that auto-merge did not queue; off by default; see [queue-only admission](../poll.md#queue-only-repository-admission) |
| `pr.headOwners` | Logins whose head repositories the bot may push to, making its PRs there its own for fixes, rebases and merges; only the operator's review counts there; the fix bounds must admit those repositories and branches too; `[]`, the bot's fork alone |
| `pr.noMerge` | Exact `OWNER/REPO` base repositories never directly merged, enqueued or re-enqueued by the pass, while authorized rounds continue; no globs; `[]` |
| `pr.maintainers` | Exact `OWNER/REPO` base repositories whose PR follow-up is handed to another maintainer; `[]` (no handover), at most 50, GitHub only |
| `pr.operatorPaths` | Files, directories ending in `/`, or a JSON file's values other than its `FILE#/json/pointer` exemptions, a pull request changing any of which merges or is enqueued only on the operator's approval of its head, waiting as an approve row naming them, see [the poll](../poll.md#configuration); relative, no globs, at most 50; `[]` |
| `pr.rebaseRounds` | Separate conflict-only round cap, 0–3; `0` charges normal fixes |
| `pr.rebaseBehind` | Rebase an eligible clean bot pull request waiting on the operator (a midstream draft to promote, or an explicit approval gate or withheld review in our own space) once it is more than this many commits behind its base; see [the poll](../poll.md#stale-heads-waiting-on-the-operator); default 0 (off) |
| `pr.fixRounds` | Fix rounds a pull request gets before its budget is exhausted and it goes to `pr.agentRecovery`'s triage, else `needs-human`; 1–5, all within the polling job's approval-free bound; `2`, see [the poll](../poll.md) |
| `pr.staleRunHours` | Count a run still queued this many hours after it was created, with no job listed, as ended, without cancelling it; 31–168, default `48`; see [the poll](../poll.md#configuration) |
| `pr.waitRunnerTimeouts` | Keep confirmed GitHub Actions runner queue timeouts pending instead of spending fix rounds on them; `false`, see [the poll](../poll.md#failed-checks-before-fix-rounds) |
| `pr.stalledHeadReports` | [Fix-limit stop annotations](stall-alarms.md#stalled-head-reporting) per pass; 0–3, default 0 (off) |
| `pr.stalledHeadDiagnoses` | [Diagnosis runs](stall-alarms.md#stalled-head-diagnosis) per pass for those annotations, on the caller's `diagnosis` runner profile; 0 to `pr.stalledHeadReports`, default 0 (off); pass only |
| `pr.ownerBranches` | Skip a round, leaving it to the operator, on a head other than the bot's fork whose repository's default branch has no `.github/agentic-job/accept-owner-branches` naming it and whose admitting `--fix-bounds` file's `own-branch-repos` does not list it, which agentic-job's apply would refuse to push to; one contents read per such round outside that list, see [the poll](../poll.md); `false` |
| `pr.ownSpaceOnly` | Write nothing in a followed repository outside our own space (the organization of the dispatch repository and the bot's own account): no label, claim, marker, merge, rerun, update or lock there; each step that would write, a stop included, is skipped and left to the operator as a `needs-human` wait the inbox lists, decided again each pass; see [the poll](../poll.md). Stage 4 likewise starts no plan whose item is outside our own space: its candidate waits on the operator (`needs-operator`, `hold OWNER/REPO#N: its plan's OWNER/REPO#N is outside our own space …`) and draws no revisit. The bot's own pull requests are exempt: on them stage 2 takes its rounds, rebases and edits of them, and stage 4 starts `fixPlans`' fix runs, writing only on that pull request; a merge or stop there stays held; `false` |
| `pr.operatorReviewFixes` | With `notifications`, route nonempty operator changes-requested reviews on the bot's PR to existing bounded fix rounds instead of intake triage; mixed batches and other intents stay in triage. See [operator intake](../poll.md); `false` |
| `pr.stopReasons` | Quote the checked `noop` or `missing_data` reason of the run that left the head unchanged in its stop, whoever directed the round; it starts, routes or releases nothing and changes no fix round; see [stop reasons](../poll.md#stop-reasons-1119); `false` |
| `pr.stopRepeatedEmpty` | Stop, as at the fix limit, when the poll's second fix round on one head pushes nothing, rather than spend the rest of `pr.fixRounds` on it; a stop that quotes its run's reason quotes both; see [failed rounds count](../poll.md#failed-rounds-count-1294); `false` |
| `pr.landableFirst` | With `openPrCap`, an older bot PR holds younger overlapping work only while it can land soon: approved at its head, or at most one fix round in; a draft, a conflict with its base, a stop or more rounds pass it over, and `CHANGELOG.md`, the features list and this table are no overlap; one PR read per older overlapping PR; see [PR backpressure](pr-backpressure.md#landable-first-1351); `false` |
| `pr.runReports` | Stop, quoting its reason, instead of counting the next fix round on a head the poll's own fix round left unchanged when that round's run succeeded with a checked `noop` reason (or, with `pr.stopReasons`, `missing_data`); up to three reads of the exact run per such pull request a pass. A stop that quotes its run's reason then holds that head after its label or review request comes off, until a new head or the operator's answer or review; see [run reports](../poll.md#run-reports-1301); `false` |
| `pr.reviewFailureReruns` | Where every failed check of the bot's fork head that would otherwise wait for its review is a job of `reviewWorkflow`'s newest `pull_request_target` run, matched by the rollup's run ID, repository, workflow ID and event, re-run that run once instead of a fix round; a second failure stops without one, and any branch CI failure keeps the fix round; needs `pr.reviewWorkflow`, refused with `pr.reviewPools`; see [review run failures](../poll.md#review-run-failures-1119); `false` |
| `pr.baseFailures` | Where every failed check of a harness head that would take a fix round or stop for its checks alone also fails at the tip of its base branch, as the same app's and workflow's check, wait instead (`pre-existing failure on base: …`); one check-rollup read per base branch a pass; see [failures the base has too](../poll.md#failures-the-base-has-too-1312); `false` |
| `pr.stopLapses` | With `assignHolds`, the most review requests of the pass's own stops on a head the PR has since moved off that one pass removes, so the PR is followed again with fresh rounds; skipped where someone else renewed the request or the operator commented or reviewed since the stop; each one `--max-writes` step; see [the poll](../poll.md); 0–20, default 0 (off) |
| `pr.supervisorHolds` | Route recognized PR infrastructure stops to `needs-infra-fix`, not the operator; existing write/request caps apply. See [infrastructure stops](infrastructure-stops.md#infrastructure-stops); `false` |
| `pr.foldRounds` | Minimize as outdated the bot's routine marker each new round, refund, check rerun or review start supersedes, at the end of the pass, so a pull request shows its current round with the earlier ones folded; stops are never folded; at most 20 a pass, one `--max-writes` step; see [the poll](../poll.md); `false` |
| `pr.quietWaits` | Decide a bot pull request unchanged in its listing (head, `updated_at`) since a whole read that left it waiting on the operator alone (a promotion or withheld-approval wait) from that listing, without reading it again, for at most four hours; GitHub only; see [quiet pull request waits](quiet-waits.md#quiet-pull-request-waits-github); `true` |
| `pr.checkReruns` | Only pre-fix failed-check retries and recovery waits ([reruns](reruns.md#reruns)); one retry per head/check, no agent/review recovery or stacked-retarget updates; `false` |
| `pr.unstall` | Keep followed pull requests from waiting unseen, see [unstall](reruns.md#unstall); needs every `workRepositories` entry in `follow`; `false` |
| `pr.stackRecovery` | Leave a [former stack](../poll.md#stacked-pull-requests), or one whose lower branch was force-pushed, to the operator until they review its head after the move, instead of guessing what it inherited; `false` |
| `pr.directionFirst` | Run the intake's search (a standalone poll's `operatorComments` and `notifications`) before the followed repositories' reads, so that they cannot spend stage 2's share first, at the walk's expense, see [the intake](operator-direction.md#github-operator-direction-intake); `false` |
| `pr.mergeQueue.tries` | Opt into existing merge-queue path with bounded attempts, 1–5; section absent/off, present default `3` |
| `pr.staleDays` | Act on a stopped bot pull request the operator left alone this many days, 0–30, see below; a bot pull request not updated this long is no longer In Progress (stage 5); `0` (off) |
| `promote.forks` | Legacy map of fork repository to `{"upstream": "OWNER/REPO", "base": "BRANCH"}`, readable for one release for pinned callers. Every entry needs `origin=fork`, `bot-midstream` and GitHub fork status; upstream must equal GitHub's parent, base overrides its default branch. Without entries, `midstream` discovery supplies candidates from metadata. A non-fork attempt or conflicting parent is a hard error. Publication remains off by default through `promote.publish`. |
 | `promote.publish` | Default `false`: allow standalone `promote --apply --max-writes N` to publish one upstream draft or update one same-head PR after fresh gates and operator current-head approval; three writes reserved (four with a rebase/sign-off branch), and two more can mark a bot-owned head ready with room for recovery ([architecture](../architecture.md#promote)); no approved-ref pushes or fork closure; the pass always remains read-only for promotion |
| `promote.onApproval` | Default `false`: standalone `promote` also evaluates draft fork PRs and, on a draft without a `/promote` command, takes the operator's latest deciding review approving the current head, submitted after its push, as the trigger (never `--human-text`); publication still needs `promote.publish` |
| `promote.carryRebasedApproval` | Default `false`: when the fork base moved after the approved head was pushed, keep the PR's commits cut at the base tip the head was pushed on (the newest of the branch's last 100 pushes before it) instead of holding for a new head, provided every move since was a fast-forward from that tip and the moved tip contains none of the PR's commits; `promote --apply` then publishes only if every outgoing commit, replayed onto the upstream base it goes out on, keeps its `git patch-id --verbatim`. A conflicting replay or a changed patch holds for a new head and approval, saying which (agent-board#1345) |
| `promote.retryTransport` | Default `false`: in the pass's read-only promotion view, retry transient connection failures for individual PRs, then log and defer any still unreadable PR without failing the pass. Discovery and standalone publication are unchanged. |
| `promote.followUpstream` | Default `false`; needs `promote.publish`. Stage 2 hands a verified rewritten publication to its upstream PR only if the poll follows it and admits its rounds. It comments on the source issue and edits the fork receipt (one write step, at most two writes). Once recorded, the hand-over stops fork rounds even if the setting changes. A later poll can spend a separate write step closing the fork draft if upstream still qualifies and no open PR targets the draft branch. Holds and `--pull` prevent both steps; reopened drafts stay open. Until hand-over, the fork retains its repair route and its receipt holds the upstream publication's rounds. See [publication checks and fix bounds](../architecture.md#promote). |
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
