# Dispatch

> This text is LLM generated.

agent-board decides what job to start; something else runs it. The runner of
agent jobs is meant to be pluggable: [agentic-job](https://github.com/cgwalters-forge/agentic-job)
on a CI runner is one backend, and any tooling that can run an agent job for an
issue should be able to take its place. In code, every caller below starts a
job through one interface (`board_forge::dispatch`): a start request (target
repository, item, kind, brief, pool, runner, optional base) and a trusted route
from configuration, answered with a run handle, a start without one, a refusal
that started nothing, or an unknown outcome. Existing callers use GitHub
Actions `workflow_dispatch`. The Forgejo pass's stage 4 also uses native
Forgejo adapters (see below); closed
[agent-board#295](https://github.com/cgwalters-forge/agent-board/issues/295)
delivered only the start request.
This page describes the current interface.

## Who dispatches

- `dispatch ISSUE --apply` starts the job the issue's newest accepted
  [job plan](job-plans.md#dispatch) describes. The caller repository, workflow
  and ref come from `--caller`, `--workflow` and `--ref` (default `main`).
- `poll --apply` starts fix, rebase, continuation and diagnostic rounds on the
  bot's pull requests, and triage or research runs for operator comments and
  notifications ([pull request follow-up](poll.md)). It uses `dispatchRepo` and
  `dispatchWorkflow` from the caller's `agent-board.json`, at `main`.
- `supervise execute` starts the triage, research and implement runs the
  [supervisor](supervisor-requests.md) requests, with the same two settings.
- [Pass](pass.md) uses the same settings plus `dispatchRef`.

Every route, identity and pool allowlist comes from the caller's trusted
configuration, never from a plan, an issue or a dispatcher's inputs.

## Opt-in operator routing (first slice)

`dispatch ISSUE --dispatch-routing FILE` adds **one** trusted namespace route
to operator plan dispatch, in both `--dry-run` and `--apply`. Without the flag,
behavior is unchanged. This is not a production cutover or complete bootc-dev
routing. The file must be deployment-owned, not supplied by an agent or taken
from the target checkout. The [test fixture](../fixtures/dispatch-routing.json)
shows the current sandbox contract; it is not loaded automatically.

The concrete threats and the corresponding bounds are:

* A plan targeting a different repository than its tracking issue could choose
  the wrong caller. Selection uses the plan's actual `repo`, not `ISSUE`.
* A namespace match could accidentally grant every repository in an organization.
  The route also requires an exact, case-insensitive `repositories` allowlist
  (1–10 entries), kept within the selected `namespace`. Deployment must keep it
  no broader than the caller's independently enforced bounds.
* Agent text could choose an expensive runner or unsupported caller inputs.
  Only trusted JSON supplies `target` (`caller`, `workflow`, `gitRef`),
  `runnerConfig` and `cores`. Cores defaults to **4** and only 4 is accepted in
  this slice, even though the sandbox also offers 16 and 64. Supported kinds are
  research/triage/implement; fix/review, stacked/base and batched work are refused
  rather than sent to tracker. Routed pools are openai/claude/mistral; an omitted
  plan pool becomes openai. Nonmatching namespaces keep their existing route
  and pool behavior. Job-plan fields and admission are not expanded.
* A new caller could hide old active work and start overlapping jobs. Before a
  routed dispatch, and again before each POST, read both the legacy and selected
  workflow's active runs. Any active run targeting the same repository holds the
  dispatch, conservatively including other items and kinds. The sandbox title
  suffix `(openai, 4c)` is accepted. Each check lists one page of up to 100
  runs for each active status (requested, pending, waiting, queued,
  in_progress), in that order and then again: ten listings per workflow,
  whatever the length of its history. Neither paging the whole history nor
  GitHub's filtered `total_count`, which stops at 2500, bounds a busy caller
  such as the tracker. A run that only moves forward between the reads is
  listed by the first pass, and one that moves back once (a gate taking it
  from queued or in_progress to waiting) by the second; one that moves back twice
  during the reads, or that GitHub's run index has not listed yet, can be
  missed. Completed runs do not hold work, judged by each run's current
  status. An unavailable or malformed listing, an unknown status, or more
  than 100 runs in one active status fails closed. Active runs are identified
  by their title's second word, `OWNER/NAME#N`, as both callers' `run-name`
  writes it today; changing that format needs this check changed with it.
  This is a bounded admission check, **not an atomic cross-workflow
  lock**: the operator must serialize invocations across both callers. The
  caller must keep `cancel-in-progress: false`.

An inventory failure or active-work blocker at the final route admission check,
before any dispatch POST, is a definitely unsent refusal. The existing refusal
cleanup removes the plan claim marker so a later invocation can retry the
unchanged plan after recovery. If cleanup fails, its error is reported and the
remaining marker still holds the plan; a later invocation cannot assume release.
This prevents a transient final inventory failure from permanently consuming an
unsent plan without weakening duplicate prevention.

The existing plan claim/read-back protocol still records an ambiguous or failed
POST and never automatically retries it. In particular, an admission failure
before a compatibility retry (after a POST with `return_run_details` received
HTTP 422) retains the claim: it is not classified as definitely unsent. This
correction does not reclassify other dispatch errors or change caller bounds.
The selected caller's repository is
used in the returned run URL and dispatch receipt. Subsequent invocations poll
both workflows for active work; no cancellation, migration or redispatch is
performed. A receipt remains a receipt when routing configuration changes.
For manual board joins use `run record --run URL` with the selected receipt;
automatic `run record --caller` discovery still assumes `dispatch.yml` and is
not supported for the sandbox's `agent.yml`.

### Audited coverage and remaining callers

Audited default branches on 2026-10-26: agent-board
`c75baf11ad9ae28db701ecded66deb705bdd1f54`, tracker
`1fcad43b7c653bbd116f9f880abf6828479fd6f5`, sandbox
`b486c06ff82e22013cf888caa66dd39117197797`, forge-infra
`9896d511523f5cbbeb3e9f20b5ef71bb0ed85d23`. Tracker still contains the deployed
Rust pass/poll/supervisor configuration; forge-infra does not yet contain those
callers. No obsolete JavaScript scheduler was changed.

| Path | This slice |
|---|---|
| CLI `dispatch ISSUE`, `dispatch::from_plan` → `plan::dispatch_with` | Opt-in routing, preview/apply, dual-workflow admission and selected receipt |
| `request dispatch`, `run record` | Unchanged operator joins; use explicit selected run URL |
| Scheduled Rust pass, stages 3/4 (epics, implement, triage/revisit) | Not wired to routing; needs dual-workflow WIP/pool/overlap/Status reads and caller-aware completion reads before adoption |
| Pass stage 2 and standalone poll (fix/rebase/continuation, comments/notifications) | Not wired; needs selected caller in round marker lookup, in-flight checks and follow-up dispatch, plus sandbox fix support |
| Supervisor execute/judgment and health/status | Not wired; needs policy routing, daily caps/receipts, dual-workflow duplicate detection, health and org-status accounting |

Do not add bootc-dev work to these automatic callers or call them a routed path
until those follow-ups land. They have no new routing option in this slice;
they must not be used as a workaround for an operator route refusal. Independent
review of their eventual wiring must check old tracker receipts remain visible
and WIP/probe accounting cannot count a newly listed run twice.

### Dependent sandbox support (separate change)

Sandbox main currently admits exactly `bootc-dev/bootc` and
`bootc-dev/cgwalters-devspace-sandbox` in
`.github/agentic-job/dispatch.toml`. It has no `fix.toml`, and `agent.yml` exposes
only research/triage/implement. A dependent change must add fix/review workflow
inputs and their corresponding bounds/profiles, not merely expand the choice
list. Match the existing fix caller contract (including PR identity and the
bot-owned head branch, expected head SHA/lease and round marker inputs) and the
review caller contract. Preserve safe-output branch ownership checks, guarded
lease updates, independent review and check/apply, named token handoff and
protected apply environment; do not give the agent a direct write path. Test
foreign branches, stale leases, disallowed repositories, rejected review/apply
and ambiguous dispatches. Then separately teach agent-board those supported
input contracts; this route deliberately continues to reject fix/review until
that work is reviewed. Existing bootc#2531 tracker run 40404019996 is untouched.

### Production activation prerequisites

No live sandbox/CNCF run was started by this implementation. Before enabling
even the operator route, independently review the deployment-owned route file,
token access to both workflows, exact caller bounds and serialization policy.
Run a separately approved **no-mutation research smoke** through sandbox
`agent.yml`, with `pool=openai`, `cores=4`, `config=rhel10`: verify actual CNCF
RHEL runner selection, pool → agent/model/budget resolution, selected run receipt,
queued/in-progress/completed status accounting, and no safe-output mutation.
Use neither a live rebase nor an existing active job as that smoke. Keep all
current jobs visible through completion. Automatic production activation also
requires the remaining caller integrations above; fix/review requires the
separate sandbox support and its review first.

## The request

Each of them sends `POST /repos/{caller}/actions/workflows/{workflow}/dispatches`
with a `ref` and these string inputs, which the caller workflow must accept:

| Input | Meaning |
|---|---|
| `task` | The brief: a plan's `brief`, or the task agent-board writes for a fix or triage round |
| `repo` | Target repository, `OWNER/NAME`; the caller's bounds must allow it |
| `item` | Issue or pull request number in `issue_repo` if supplied, otherwise in `repo` |
| `issue_repo` | Optional source issue repository for a staged implement plan; omitted for existing same-repository dispatch |
| `kind` | `implement`, `triage`, `research`, `fix` or [`session`](sessions.md): the profile the run gets |
| `pool` | Inference pool, or empty to leave it to the caller |
| `effort` | Optional: exactly `heavy`; omitted for the existing default. Carried unchanged even when routing supplies a default pool |
| `base` | Only for a [stacked](job-plans.md#stacking) plan: the branch to start from |

A plan's `runner` accepts `hosted` or a caller-owned profile name matching
`[a-z0-9][a-z0-9_-]{0,31}`. Hosted/absent sends no input, preserving the
existing request; a non-hosted name is forwarded only as `runner`, never
resolved here. Non-hosted refusals are terminal, including HTTP 422; no retry
as hosted is made. Caller workflow failures remain recorded runs, not reasons
to redispatch. The reviewed tracker resolver is not yet available (tracker#1489);
live profile support is [gated](job-plans.md#runner-profiles-caller-integration-gated).
Batched plans add their briefs to `task`.

### Staged issue caller contract

An optional plan `target_repo` sends the work target as `repo` and the source
as `issue_repo`. Omission sends no new input. The receiving workflow must accept
`issue_repo` (string, default empty), validate its repository syntax, and use
`issue_repo || repo` for get-an-issue and source task data. Only unstacked,
unbatched implement plans support it. Do not treat an issue's labels or body as
authority to bypass caller bounds.

Keep checkout, safe-output check/apply, PR creation, target bounds and midstream
rules on `repo`, not the issue repository. A midstream result must be a draft
PR in that fork, with a fully qualified source issue reference in the body;
never close an unrelated target issue with the same number. Preserve run titles
`implement TARGET#N (POOL)` for existing WIP/target routing accounting, even
though N belongs to the source; do not use that title to fetch a target issue.
The source identity must be kept for reporting and issue context. Existing fix
rounds keep using their PR as the item. This repository does not deploy the
tracker workflow; the caller change and live checkout/draft-PR smoke remain
deployment prerequisites.

### Multi-item group caller contract (not deployed)

A plan with `members` is never sent: `agent-board dispatch` refuses it, the
pass holds it, and no path sends it as an ordinary one-item run, which would
drop its members. The caller is to take the draft request and return the
receipt described in [caller contract](job-plans.md#caller-contract-draft):
ordered step identities, each step validated and published on its own, a
partial publication kept as a published prefix, and the rest resumed only as
a group. Its publication mode, one pull request of ordered commits or a
series, is a caller capability of its own, not something read from a
stack-steps bound or `create_pull_request.max`. No workflow input carries it
yet. This needs [agentic-job#3438](https://github.com/cgwalters-forge/agentic-job/issues/3438),
the receiving tracker workflow and tracker's implement bounds, followed by a
reviewed capability setting. Until then, the pass's `memberGroups` is only a
preview.

### Heavy model caller contract

The concrete threat is a plan choosing an arbitrary model, escaping a pool's
budget/holds, or silently running a weaker model than requested. The only new
control is an optional, bounded enum input, `effort=heavy`; omission is off and
sends no new input. Plans cannot supply a model or a pools file. No new usage
reading, target, slot, hold bypass, price fallback or admission mechanism is
introduced.

The caller resolves over its own deployment-owned pools file through
[`agent-board pools resolve`](cli.md#agent-board-pools-resolve). Nothing invokes
the command automatically, and dispatch still sends `pool` and `effort`
unchanged; it does not select models itself. The caller contract is:

1. Accept string workflow input `effort`, default empty, on every receiving
   workflow (including routed backends). Reject values other than empty or
   `heavy` before inference. Pass the input to the pool resolver, not merely
   into the task brief. The native Forgejo pass refuses heavy plans for now:
   Forgejo drops inputs a workflow does not declare, and its caller's inputs
   are not yet configurable.
2. Invoke `pools resolve --pools .github/agentic-job/pools.json --pool "$POOL"
   --effort "$EFFORT" --kind "$KIND" --fallback-agent "$AGENT"
   --fallback-model "$AGENT_MODEL" >> "$GITHUB_OUTPUT"`, with the caller's
   wrapper fallback agent (default `opencode`) and model (possibly empty).
   Load only the deployment-owned file, never target-checkout or agent-provided
   configuration. With heavy and no pool, exactly one pool must match both
   fallback values, and the fallback model must be nonempty. Without heavy
   or an explicit pool, agent, model and budget outputs are empty, leaving
   the wrapper's fallbacks intact. Inherited heavy also leaves agent and
   budget empty. `skilled` reports whether the effective agent is `claude`,
   `opencode` or `fake`.
3. With empty effort, use the existing pool model unchanged. With `heavy`,
   require that exact pool's `heavy` object with a nonempty valid `model`
   string, and replace **only** the resolved model. Fail clearly, e.g.
   `pool standard has no configured valid heavy.model`, before launching inference
   when absent or invalid. Never fall back to the default model or another
   pool. Models must match `^[A-Za-z0-9][A-Za-z0-9_./:+-]{0,199}$`, without
   trimming. Every pool's base model and budget (`^[1-9][0-9]*$`, a string)
   are validated on load; `heavy.model` is checked only when requested.
   Errors exit nonzero with a diagnostic and no stdout outputs. The command
   performs no inference, network requests or forge writes. A caller needing
   a particular agent must still check the resolved agent itself.
4. Retain the pool's name, agent, budget, usage reading, target, holds and slot
   accounting. Pace and enforce weekly spend on the original pool. Batch
   members must have identical effort as well as runner and pool.
5. Record the actual model used in the run's summary. Existing cost accounting
   prices the summary model, not requested effort or a pool's default model;
   a missing price stays unpriced, not zero or a default-model estimate.
   Verify broker weekly spend also prices the actual model and still holds
   new runs at the weekly budget.

The caller passes the selected `model` through the same inference input used
for the default model. Release and pin the command before replacing caller
steps; no workflow or deployment is changed here. Inventory all deployed and
pinned pools-file consumers before adding `heavy` to a shared file, and verify
the caller's actual-model summary, pricing and admission behavior separately.
The clearly marked example deployment in
[`fixtures/pools-example.json`](../fixtures/pools-example.json) demonstrates
the file shape without naming a production model or pool.

## What comes back

- **Run handle.** The request asks for `return_run_details`; where GitHub
  answers with a `workflow_run_id`, agent-board records the run's Actions URL
  on the issue (the dispatch record) or in the pull request's round marker.
  Where the API refuses that field (HTTP 422) it asks again without it, and
  there is no handle.
- **Status.** There is no status call on a handle. Runs in flight are found by
  listing the caller workflow's queued and in-progress runs and matching their
  title, `KIND OWNER/REPO#N`, optionally followed by ` (POOL)`. The caller
  workflow must set its `run-name` that way. The overlap hold, the supervisor's
  in-flight check, `status` and `run record --caller` all read runs like this;
  the poll reads a round's run by the id in its marker.
- **Ambiguity.** A request whose outcome is unknown is recorded and never
  retried automatically; a writer edits or replaces the plan to try again.

agentic-job's [dispatch caller](https://github.com/cgwalters-forge/agentic-job/blob/main/docs/dispatch.md)
is a workflow of this shape.

### Native Forgejo adapters (not activated)

`board_forge::dispatch::Forgejo` sits alongside `GitHub`. A Forgejo board's
`pass --apply` selects it for stage 4 only; other CLI dispatch paths remain
GitHub-only. No deployed caller is activated. Construction takes the trusted
instance `forgejo::Config`, `dispatch::Target`, accepted input names and bot
recorder id; `/user` must confirm that id. No response supplies routing or
credentials. Unsupported kinds (including PR follow-up), runners and inputs
refuse before dispatch. The client refuses redirects and requests outside the
configured API root, including port and subpath, and never uses GitHub tokens.

The concrete threat is duplicate or wrongly attributed work after an uncertain
start. One POST sends `return_run_info`, never `return_run_details`; 204,
missing ids, lost replies and server errors hold without retry. A 201's id is
read and checked against the [identity protocol](forges.md#dispatch-and-runs),
including the explicit workflow-dispatch trigger, the configured ref (the
run's `prettyref`), nonempty sent inputs and exact title/pool. A start is
refused before admission while the workflow's history already fills the
500-run listing cap, since its confirmation could not list it. A named mismatch
gets best-effort cancellation and stays held; a status or transport read error
stays ambiguous without cancellation. Creation time is compared at whole-second
precision, matching Forgejo's timestamp. Confirmation requires exactly one
verified match in two complete inventories with the same ids, then a fresh run
read. Read-only recovery uses
the same protocol; zero or duplicate verified matches never authorize POST.
Run URLs use `index_in_repo`, not the global API id.
Concurrent starts can change those inventories and turn even verified starts
ambiguous, so the caller must serialize starts.

Active inventory uses `/actions/runs`, never `/actions/tasks`: `waiting` is
queued, `blocked` includes approval and `running` is active. Each active status
is paged twice in lifecycle order. Terminal states are success, failure,
cancelled and skipped; unknown statuses hold. Pages use `limit=50`, body
`total_count`, and at most ten pages per listing. Moving totals, duplicate ids,
empty incomplete pages and oversized inventories hold. One backend shares
500 requests and 15 minutes, including mutations and lease I/O. Two sweeps
are bounded observation, not a lock or protection against arbitrary backward
transitions or indexing delays. Rerun accepts only a verified failed run with
a complete nonempty array of at most 500 terminal jobs, all at attempt 1.
Forgejo reuses its id; jobs, not runs, supply attempts.

The other concrete threat is two schedulers spending one capacity slot, or a
late release freeing a replacement owner. Admission uses one contents-file
protocol ([atomicity evidence](forges.md#admission-and-release)), not
read-PATCH-read. Slots must already exist on a dedicated branch in the private
caller repository: `leases/SLOT.json`, initially `{"free":"initial"}`.
The ceiling is 100 slots, as for GitHub WIP. Admit takes a free observed slot;
bind attaches a returned run id to its `run: 0` reservation; release requires
the observed claim/run and a terminal run or expiry. Unreadable runs hold
until expiry. Leases last exactly 24 hours and serialize to at most 1 KiB, so
every write stays readable. Admit reads the caller's privacy before its final
callback, leaving only the write after it. Writes carry the observed blob
SHA; stale ownership loses with 409. Lost write replies and other failures
hold, even if read-back shows the proposed value. Free markers retain the old
owner, and claims must be globally unique and never reused, preventing ABA.
Slots sharing a branch can fail each other's non-forced push even when updating
different files. Such failures hold the reservation: this affects liveness,
not ownership safety, and is another reason for the caller to serialize starts.

The Forgejo pass now supplies stage 4's durable journal through board claims
and append-only receipts ([apply](forges.md#stage-4-apply)). Final admission
callbacks must preserve WIP, pool pacing, dispatch/write caps, one lease per
run, unexpired ownership and durable plan/rerun claims immediately before POST.
A lost rerun reply holds even if jobs still show attempt 1. Ambiguous
reservations must not be released or reused. Missing slots, unsupported
transports and deployments without the pinned contents-write guarantees
refuse, with no GitHub fallback. The [caller and live CI prerequisites](forges.md#the-caller)
remain. Offline source-shaped fixtures validate the pinned API contract, not
a deployed server, runner or production activation.

Stage 4 reserves `run: 0`, claims the newest accepted recorder plan, rereads
it, starts, binds a confirmed id, then appends its receipt. An ambiguous start
is receipted and never retried. Only an unreceipted claim invokes read-only
recovery; zero or multiple matches hold for a person. The selected pool is
kept in the reservation so recovery does not choose a different request.
Reruns record the run and job attempt 1 before POST, so a lost reply cannot
grant a second rerun even if the jobs still report attempt 1. Terminal runs'
leases are released; unbound reservations wait until expiry. Every mutation,
including best-effort cancellation, shares the pass's caps and request bound.

## Recording a run on the board

`request dispatch` and `run record` are an operator-driven join for a board
with Run and Result fields (`project init` creates them). Both read offline
snapshots. `request dispatch` prints the `gh workflow run` argv for an item and
never writes. `run record` proposes the Run/Result update, and `--apply` writes
the validated update with the operator's `GH_TOKEN`. Routing comes from explicit
operator flags, not item prose. Eligibility rejects incomplete or non-issue
inputs to avoid launching work from unknown state. URL grammar excludes
unrelated result targets, but is not evidence of authorship or success: the
operator verifies run/item correlation and the applied result, and an editable
snapshot is never write authority.

When no Run is recorded, `run record --caller` searches one page of at most 100
of the caller's `dispatch.yml` runs for the single one titled `KIND OWNER/REPO#N`
and needs `--yes` (or an explicit `--run`) to use it. No scheduled admission,
automatic Run/Result recording, refusal-to-Blocked conversion or stuck-run
recovery is implemented. Agent output reaches the board only through
independent check and apply; the pass's own writes are direct
([architecture](architecture.md#writes)).

A post-run controller would need the caller to expose applied pull request and
comment URLs and refusal reasons as trusted workflow outputs, with run identity
and attempt, so it can correlate results without parsing model prose or picking
the latest run by title.
