# Job plans

> This text is LLM generated.

For proposals of human-executed issue and PR mutations, see
[operator actions](operator.md#operator-actions).

A job plan is a proposed agent run, written as a comment on the issue it
serves ([#46](https://github.com/cgwalters-forge/agent-board/issues/46)).
Dispatch starts exactly the job the newest accepted plan describes and doesn't
add anything. The issue records where and how a job runs; the controller
doesn't make that decision.

A follow-up PR is opened as a draft with `Depends on: OWNER/REPO#N`, never ready
while its prerequisite is open; automatic `depends_on` dispatch support is pending.

## Format

A plan is one fenced block with the info string `agent-board-plan`, at the
start of a line, holding one JSON object:

````markdown
```agent-board-plan
{
  "schema": "agent-board/job-plan/v1",
  "repo": "ostreedev/ostree",
  "item": 3665,
  "kind": "implement",
  "runner": "hosted",
  "pool": "claude",
  "brief": "Follow up on the review of ostreedev/ostree#3665: ..."
}
```
````

| Field | Required | Meaning |
|---|---|---|
| `schema` | yes | `agent-board/job-plan/v1` |
| `repo` | yes | Repository containing the issue, `OWNER/NAME`; also the work target unless `target_repo` is set |
| `target_repo` | no | Checkout and draft PR target for an implement plan staged elsewhere, `OWNER/NAME`; omitted keeps existing dispatch. Not supported with stacking or batching |
| `item` | yes | Positive issue number in `repo`; for `fix`, the pull request whose branch it rewrites |
| `kind` | yes | `implement`, `triage`, `research`, `fix` or `session`: the profile the run gets; the pass starts `fix` only with [`fixPlans`](pass.md#scheduling) and `session` only with [`sessionPlans`](sessions.md), and then only the operator's own session plan |
| `runner` | yes | `hosted` (the default planners emit), or a caller-owned profile name: `[a-z0-9][a-z0-9_-]{0,31}`, like `pool`'s syntax and length |
| `pool` | no | Inference pool named in the caller's `pools.json`: lowercase letters, digits, `-` and `_`, starting with a letter or digit, at most 32 bytes (`gpt5`, `claude-opus`), and not a `tier-` name; absent leaves it to the caller's variables |
| `effort` | no | Only `"heavy"`: request the selected pool's optional heavy model; omit for the existing default model. Null, empty, `"default"` and other values are refused |
| `brief` | yes | The task, at most 16,000 characters; the run gets it after the kind's profile |
| `stacks_on` | no | Another issue number in `repo` whose pull request this implement run builds on ([stacking](#stacking)) |
| `past_cap` | no | Why this implement plan starts although its repository is at the pass's [`openPrCap`](pass/pr-backpressure.md#repository-pr-backpressure): one line of at most 200 characters, which the start line records |
| `ci_repair` | no | Only `true`: this implement plan repairs its repository's red CI, and with the pass's `ciRepair` starts only under that repository's one [CI repair claim](#ci-repair-claims). Not with `target_repo` or `stacks_on` |
| `members` | no | 1 to 5 more items of one implement run, in order: `{"issue": N}` or `{"pull": N, "head": "SHA"}` in `repo` ([multi-item plans](#multi-item-plans)). Not with `target_repo`, `stacks_on` or `ci_repair`; no caller takes one yet, so it is held |

Every field but `schema`, `past_cap`, `ci_repair` and `members` maps onto one input of the caller's dispatch workflow
([dispatch](dispatch.md#the-request); `brief` is `task`; `stacks_on` becomes
`base`, a branch dispatch finds).
Anything else, including `null` for a field, is refused: the caller has no inputs
for the base branch, budget or allowed outputs yet, so a plan must not appear to
set them. One plan per comment; a comment with two is refused.

### CI repair plans

If stacked or sibling repairs would each leave CI red on causes another repair
fixes, use one plan for the verified causes of the same incident. Callers can
put this policy in the file selected by the GitHub pass's
[`guidance` mapping](pass/repository-guidance.md#repository-guidance) for the repository holding
the tracking issue or epic. For example:

> For a CI incident in the work repository that the current issue or epic
> covers, verify the failures and group only causes shown to belong to that
> incident into one implement plan. List each cause and its evidence in the
> brief and ask the implement job to document each separately in its PR.
> Do not disable checks. If the evidence links a new cause to a repair already
> in progress for the same incident, report it for operator follow-up instead
> of proposing a sibling repair. An open PR or a body marker alone is not proof
> of a shared incident.

This is planner guidance, not a lock or a routing rule. By itself it does not
prevent concurrent or rerun jobs from opening sibling repairs, send later
causes to a repair PR, or change ordinary fix rounds. The operator starts any
follow-up. Initial publication still carries one patch as one commit.

#### CI repair claims

The concrete failure is two passes, or a pass and a rerun, each starting a
repair of the same red CI, so that neither PR can pass alone. With the GitHub
pass's `ciRepair` (off by default), an implement plan with `ci_repair: true`
starts only under its repository's one claim: the ref
`refs/agent-board/ci-repairs/HEX` in the private `dispatchRepo`, HEX the
lowercase `OWNER/REPO` in hexadecimal. Its commit message is
`{"repo", "item", "pull", "taken_at", "expires_at"}`. It is written as a
[lease](pass/leases.md#leases) is: created where GitHub refuses an existing ref, or
moved by a fast forward from the commit read. Of two starts that read the
claim free, at most one takes it.

The claim is the incident. The dispatch takes it at the send, with the
start's lease, and gives it back where the start sent nothing (a refused
lease or an HTTP 4xx). An ambiguous answer keeps it. Before binding, a claim
holds for 24 hours against repairs of other issues. If GitHub names a fresh
dispatch's run, the pass records it in the claim commit's tree so older versions
can still read the message during rollback. The pass prefers the bot's open pull
request from the named run's standard publication branch, even if its issue
link was edited. Otherwise it looks for one from a `dispatch/` branch that
closes or is part of the claimed issue. A missing match never shortens the
timeout: a configured publisher can use another branch, even if the run ended
in failure.
The claim is then bound to that pull request by number and holds while that
pull request is open, whatever its body says later. A repository with more than
100 open pull requests cannot show the claim has none, so the start fails
and is reported rather than freeing it. A start of another issue's repair
waits on the claim, as does a rerun, which checks again. A start or rerun of the
claim's own issue retakes it unless its pull request is open. A preview reads
the claim and holds as a start would, but writes nothing. An applying pass
binds a pull request it finds as one write step.

This slice does not send later causes to the repair PR: a waiting plan says
which PR holds the claim, and the operator or planner folds the cause into
it. Nor does it change how the first repair is published, or ordinary fix
rounds. `stackHeld` never stacks a CI repair. Only the pass takes the claim:
`agent-board dispatch` does not. The field and option are GitHub only.

### Multi-item plans

One implement run may take several related items and land them together
rather than one run per issue, each waiting on and conflicting with the
next ([agent-board#1082](https://github.com/cgwalters-forge/agent-board/issues/1082)).
`members` names them after the plan's own `item`: issues the run also does
and pull requests it supersedes, six items in all at most, each number once.
Unlike [batching](#batching), the plan names its items itself, and they need
not be small siblings of one epic. Only the plan contract, a
[preview](#group-previews) and a draft [caller contract](#caller-contract-draft)
exist so far. Without a caller that takes such a run, starting it as an ordinary run would
drop its members. So the pass holds the plan for the operator, the Forgejo pass
holds it too, and every other reader of an issue's newest plan, such as
`agent-board dispatch`, batching and promotion's stack gate, refuses it as it
would an invalid plan. Epic and session plans may
not name members, since their lowering would drop them.

An issue member is work and context for the run: the run gets its brief, and
the issue is closed only by its own linkage, such as the run's pull request
closing it, never by agent-board because it was a member. A pull member is
superseded: `head` is the commit the plan saw, and naming it is the plan's
explicit intent. A `Supersedes` line or other thread text is not.

#### Group previews

The concrete threat is a group run that touches or supersedes work nobody
accepted for it: an issue without its own accepted plan, another person's
pull request, a pull request pushed to since the plan saw it, or an item two
groups take, or a group and its own single run. With the GitHub pass's
`memberGroups` (off by default), an accepted plan with members is held with
its group's verdict rather than the generic hold, at the point where it would
otherwise start: after work and write admission, and before `openPrCap`,
pools, pacing and every other start check, none of which it bypasses. The
pass first claims the plan's issue and members for the pass. An item another
group already claimed, directly or through a chain or cycle of plans, makes
membership ambiguous and refuses the plan. It then reads every member fresh,
within the pass's request budget:

* An issue member needs no hold of its own (closed, parked, blocked, open
  dependencies, a run in flight), not counting its open pull requests the group
  supersedes. It also needs its own newest accepted implement plan, not yet
  dispatched, that names itself in the same repository with the primary's
  runner, pool and effort, and no `members`, `target_repo`, `stacks_on` or
  `ci_repair`.
* A pull member needs a pinned `head`. It must be open, the bot's from a head
  it may push to, merge into the plan's repository, have no run in flight and
  no `hold` or `needs-human` label, and still be at that head.
* All briefs together fit the batch task limit of 32,000 characters.

A plan or member that is wrong is the operator's (`needs-operator`). A
member's own hold waits (`waiting-on`), and a failed read is retried
(`unreadable`). The whole group waits; no member is dropped. A ready group is
held too, on its caller: `plan ID's group 1:issue:N, 2:issue:M, 3:pull:P is
ready; no caller publishes a multi-item implement run yet`. While the
pass holds a group, an item the group claimed whose own plan has no members is
held as its member rather than started on its own. Triage may still plan such
an item. The claims last one pass and are kept nowhere, so a member taken
earlier in the same pass is not held, and only the later of two groups that
share an item is refused. A primary held by its own open pull request is held
`pr-open` before the preview, even when the group supersedes that pull request.
Members are also not run through the primary's epic, active-work and stale-plan
checks. The dispatch slice must claim every member in the existing plan record,
across all candidates, before it starts a group, and must close these gaps. Grouping comes only
from plans' explicit `members`; the pass does not infer it from shared paths.
`agent-board dispatch` and batching still refuse a plan with members, and no
manual or automatic path sends one as an ordinary one-item run.

The shared check for waiving overlap ([`group::Group::supersedes`](../crates/board-forge/src/group.rs))
waives only an admitted pull member still at the checked head with no run in
flight, never an unrelated pull request or work in flight. Nothing calls it
yet: the group never starts, and
[agent-board#1081](https://github.com/cgwalters-forge/agent-board/issues/1081)'s
recovery is to use the same check. Nothing closes a superseded pull request.
No agent output closes source pull requests, and post-merge cleanup is left to
#1081's trusted recovery linkage.

#### Caller contract (draft)

A caller that runs a group is to take the draft request
`agent-board/group-request/v0` and return the receipt
`agent-board/group-receipt/v0`, both in [`crate::group`](../crates/board-forge/src/group.rs)
and its [fixtures](../fixtures/group/). Neither is a deployed workflow input.
The request names the plan revision, runner, pool, effort and ordered steps,
each `INDEX:KIND:NUMBER` (`1:issue:446`). An issue step carries its plan
revision and brief; a pull step carries the head repository, branch, head and
base it supersedes. Publication is a capability of its own: `commits`, one
replacement pull request with one commit per step in order, or `series`, a
pull request per step based on the one before. Neither is inferred from an
experimental stack-steps bound or from `create_pull_request.max` above one.

The receipt repeats the plan revision, the publication and every step in
order, each `published` with its pull request, branch, base and commit, or
`failed` or `unpublished`. Unknown and null fields are refused, and no step is
published after one that was not. A partial receipt keeps its published prefix
as ordinary pull requests under their usual review and fix rounds. The group
stays claimed, and the rest resumes only as a group run of the plan, restacked
on the last published branch, never member by member. A fix round on a series
step restacks the steps above it.

Until [agentic-job#3438](https://github.com/cgwalters-forge/agentic-job/issues/3438)
and the receiving tracker workflow implement and verify this contract, there
is no capability to configure. `memberGroups` is only a preview, and a ready
group is never started.

### Issues staged outside the work repository

The concrete threat is checking the tracking repository's bounds while changing
a different repository, or reading an unrelated issue with the same number in
the fork. `target_repo` is the one opt-in mechanism: `repo` and `item` still name
the real issue; the checkout, PR, routing, overlap and work/write admission use
`target_repo`. No synthetic issue is read in the target. The pass accepts only
its configured work repositories, and retains its
own-space write restriction. The caller independently checks the target bounds
and keeps midstream PRs as drafts; this field grants no authority.

For an issues-off fork, take the target from the staging `target:` label or
the body's `Target:` line, resolving an upstream name to the admitted midstream
fork. The pass's midstream triage brief asks the planner to do this and list
`target_repo` explicitly; an ambiguous label is not a reason to guess. Existing
plans without the field are not retargeted implicitly. For example, work on
tracker#1574 for the ostree midstream uses `repo: "cgwalters-forge/tracker"`,
`item: 1574`, `target_repo: "cgwalters-forge/ostree"`.

[Operator-direction triage](pass/operator-direction.md) also receives the
issues-disabled mapping from verified GitHub parent metadata. For an implementation
request on an already tracked upstream thread, it can propose that same staged
plan without waiting for a fork issue. It does not retarget cross-project or
controller work.

GitHub dispatch sends `repo=TARGET`, `issue_repo=SOURCE`, `item=N`; claims and
receipts remain on the tracking issue. Deploy the receiving workflow's
[`issue_repo` contract](dispatch.md#staged-issue-caller-contract) before using
the field. Native Forgejo does not accept this input and refuses it. Fix plans
on existing fork PRs keep their existing same-repository protocol.

The pass appends promotion guidance to the brief of an implement or fix plan
working in a topic-admitted midstream fork: a draft PR whose source is one
full-URL line, with no bare `#N` or forge-internal references
([the source line](architecture.md#promote)). A staged plan's line names its
tracker issue as it is; no fork issue is invented for it.

### Runner profiles (caller integration gated)

The threat is a plan redirecting execution to credential-bearing runner labels
or an attacker's workflow. Board carries only a bounded profile name, never
external repository, workflow, ref, configuration path or resource selectors.
The caller alone resolves profiles, credentials, deployment and admission from
its trusted configuration. A profile grants no target authority.

Manual and scheduled GitHub dispatch forward a non-hosted name as `runner`.
`hosted` sends no new input, preserving existing callers and dedupe. Planners
must keep emitting `hosted`; existing child plans are unchanged. Namespace
routing and native Forgejo currently refuse non-hosted profiles.

The [tracker resolver contract](https://github.com/cgwalters-forge/agentic-job/blob/main/docs/dispatch.md#runner-profiles)
requires unknown and disabled names to fail, with no fallback to hosted. A
non-hosted HTTP refusal is terminal, including 422: board does not retry it
without run details or replace the runner. A successfully started caller run
may itself refuse the profile; its failed run remains the recorded result,
not a new hosted dispatch. Until a reviewed caller refusal signal exists, the
pass conservatively holds every recorded non-hosted dispatch for a person,
including records without a run URL. This is independent of automatic reruns
or early-start recovery settings and blocks automatic replanning and follow-up
triage, even for successful runs: edit or replace the plan after checking the
caller's result. Research plans with a non-hosted runner also cannot turn into
automatic hosted triage. Records still identify the plan by comment and edit
time, and in-flight holds remain per item, independent of runner selection.

At implementation, tracker#1489 is open and tracker `dispatch.yml` has no runner
input or reviewed resolver. Tests exercise name transport and refusal with
mocks, not an invented resolver wire protocol. Live support remains gated on
that reviewed caller change and runtime integration. No profile is enabled by
this change; do not submit a non-hosted plan to the current caller.

### Model effort (caller deployment required)

Planners must omit `effort` for now: no caller accepts it yet, so GitHub
refuses a heavy plan's dispatch and the native Forgejo pass holds it. Once the
[caller contract](dispatch.md#heavy-model-caller-contract) is deployed and
verified, `effort: "heavy"` is meant for architecture/design, large or
cross-cutting changes, a second attempt after a failed or blocked run, and
substantial research. It is one model variant within the same pool, not a
second pool or a free-form model override. No effort input is sent when
omitted, preserving existing callers' default behavior.

agent-board carries the choice in manual and scheduled plan dispatch, including
routed requests; it does not own the caller's pools file or resolve its model.
A heavy request must fail before inference if the effective pool has no heavy
model, including when the pool was inherited.

## Who may write one

A plan counts only in a comment by the operator (`--operator`) or the login the
planning run comments as (`--planner`); anyone else's is ignored, so a visitor
can neither start work nor block it. A writer replaces a plan by replying with
another or by editing one: the plan most recently written or edited wins. If
that plan is malformed, or was last edited by someone other than a writer
(anyone with write access can edit others' comments) or by an account GitHub
no longer names, dispatch stops instead of falling back to the plan it
replaced. A writer's comment edited by someone else counts as such a plan even
if the edit removed its fence. A plan quoted in a reply (`> `), or shown
inside another fenced block or an HTML comment, is not a plan. An issue
with more than 1,000 comments is refused, since its newest plan could be
unread.

The planner login is trusted as a whole: any run that comments as it could
write a plan. The caller's bounds still check every dispatched run, so a plan
can ask only for what they allow; a plan is a proposal, not write authority.

## Dispatch

```sh
agent-board dispatch "$ISSUE" --dry-run \
  --caller "$CALLER" --workflow "$WORKFLOW" --operator "$OPERATOR" --planner "$PLANNER"
```

prints the `workflow_dispatch` REST request (method, URL and JSON body) that
would start the caller's `--workflow` at `--ref` (default `main`), and names
the plan's comment on stderr. It needs a token that can read the issue. The
caller, workflow and logins come from the caller's own configuration (its
repository variables), never from a plan or a dispatcher's inputs.

`--apply` sends that request, once per plan. A plan is its comment and the
time that comment last changed, so a writer's edit, or a reply with a plan, is
a new plan. Before sending, dispatch posts one comment on the issue whose
hidden first line names the plan (`<!-- agent-board-dispatch: COMMENT-ID@TIME -->`),
reads the comments again, and goes on only if the plan is unchanged and no
earlier comment names it, so
two dispatches racing on the same plan start one run as long as GitHub's reads
show the comments posted before them; a caller that runs dispatch in one
concurrency group does not rely on that. The comment is then edited to link
the run, or to say why it was not started, and `record=` and (where GitHub
names it) `run=` lines go to stdout; with `--bot`, a run held back writes no
record and prints `waiting=true` instead ([overlap](#overlap)).

Records count only from the writers, so a visitor's copied marker does not
block a plan, and `GH_TOKEN` must be a writer's user token (dispatch asks
GitHub whose it is): two accounts that each read only their own records would
both dispatch. A plan with a record is refused, including one whose
dispatch failed or whose dispatcher died between record and request: an
ambiguous dispatch is not retried, and a writer edits or replaces the plan to
try again. Anyone who can delete comments on the issue can remove a record and
so have its plan dispatched again. The run is started with `DISPATCH_TOKEN` if
it is set, else with `GH_TOKEN`.

The scheduled [pass](pass.md#scheduling) dispatches the newest accepted,
unrecorded `implement` or `triage` plan by this protocol, once per plan, so a
run that has ended does not start its plan again. A `triage` plan is not
checked for [overlap](#overlap), [stacked](#stacking) or
[batched](#batching), as its run changes no files. A `triage` plan targeting an
issue other than the one it is on, and a `research` or `session` plan, stay manual dispatches
unless [`researchPlans`](pass/configuration.md#one-configuration-file) or
[`sessionPlans`](sessions.md) is set: the pass would not follow up either run's output.
Even then a `session` plan starts only as the operator's own, written and last
edited by them: a run over a whole repository is never an agent's to start.

### Without a plan comment

A fully specified issue need not wait for triage and planning
([#1083](https://github.com/cgwalters-forge/agent-board/issues/1083)):

```sh
agent-board dispatch "$ISSUE" --apply --kind implement --task-from-body \
  --pool "$POOL" --config "$PASS_CONFIG" \
  --caller "$CALLER" --workflow "$WORKFLOW" --operator "$OPERATOR" --planner "$PLANNER"
```

builds a hosted `implement` plan for the issue itself, with `--task TEXT` or
the issue's body as its brief, validated as a plan comment is, so it has the
same bounds. The body counts only when a
writer wrote it and no one else edited it since, as for a plan. Dispatch posts
that plan as the token's own comment and then starts exactly it by the
protocol above: the same record, read back and edited, and the same overlap
and collaborator checks. A later pass sees a recorded plan and does not start
the issue again; the [state store](pass/state-store.md#the-state-store) indexes the record
when a pass reads it, as any other.

It refuses an issue with a writer's plan (dispatch that without `--kind`) or
any writer's dispatch record. The threat is a start outside the pass skipping
its WIP limit and pacing, so `--config`, the pass configuration, must have
[`leases`](pass/leases.md#leases) on and name `--caller` and `--workflow` as its
`dispatchRepo` and `dispatchWorkflow`, and `--pool` must be one of its pools:
the send takes a lease, with `GH_TOKEN`, as the pass's own starts do. Where
the lease is refused, or the run waits on overlap, nothing is sent: the
record is released and the posted plan removed, so neither a retry nor a pass
starts it without a lease. Two planless dispatches of one issue at the same
moment can each post and start a plan; run them one at a time. `--dry-run`
checks the arguments, the plan and the issue's comments and prints the
request, but takes no lease and does not ask whose the token is. Batching and
routing are not supported.

## Collaborator input

`--collaborators-only` (off by default; from the caller's configuration)
refuses a plan unless every issue the run reads (the one holding the plan, the
one it targets, and each batched extra) has a locked conversation and was
written only by accounts with `write`, `maintain` or `admin` permission on its
repository: its body and the body's edits (`userContentEdits`), every comment
and its last editor, and on a pull request every review and review comment
([#111](https://github.com/cgwalters-forge/agent-board/issues/111)). It stops a
visitor's text from reaching a run as task data. The error names the login and
where it wrote; `--dry-run` checks the same. Nothing requires it: the
supervisor's dispatches do not (agent-board#155), as the sandbox, the bounded
safe outputs and the review before merge are the boundary.

It requires complete reads: an item with more than 100 of any of those, or more
than 30 distinct writers, is refused, as is a deleted or unnamed account, any
app bot, or an issue whose repository's collaborators `GH_TOKEN` cannot read
(a target in a repository we do not own).

`--status-app-id ID` (with `--collaborators-only`; off by default; from the
caller's configuration, never from a plan) admits the status app's run-status
comments ([per-role apps](apps.md)): an issue comment whose author is an app's
bot counts when REST's `performed_via_github_app.id` on it is `ID`, and so do
that bot's edits of it, at one request per bot. The bot's login is not
evidence: another app's bot, or a user account of the same name, is refused
as before, and so is a bot anywhere else (a body, review or review comment).
The poll's `lockCollaboratorItems` admits no app. Titles and a pull request's commits
are not checked, nor a comment's editors before its last.
Locking new items, the poll's backstop and fix-round check, and the dispatched
agent's own sanity check are not implemented here.

## Batching

`--batch N` (0 to 5, default 0: off; take N from the caller's configuration)
lets one implement run and its pull request also do up to N other sub-issues of
the issue's epic ([#86](https://github.com/cgwalters-forge/agent-board/issues/86)),
so small fixes stop paying a runner, a review and a merge round each, and stop
conflicting with each other while they wait. The issue and every extra must be:

- open, in the same repository, labelled `small` and not `no-batch`: the label
  is the size, so an unlabelled issue, large or P0, runs alone;
- unblocked: no open dependency, and no "blocked by", "depends on" or
  "waiting on/for" in its body; batch members cannot depend on each other;
- without a pull request that closes it, open, merged or closed;
- for an extra, planned by its own accepted implement plan for that issue, with
  the primary's runner, pool and effort (including omission), and not recorded already.

Extras are taken oldest first, from at most ten candidates read, while the
whole task stays within 32,000 characters. An epic or a sibling that cannot be
read only leaves extras out, and the issue runs alone. The task is the primary plan's brief,
then a request for one commit per issue and one pull request with a
`Closes #N` line for each issue finished (and the unfinished ones named, with
why), then each extra's brief. Every extra gets the same kind of record as the primary,
with a hidden second line `<!-- agent-board-batch: OWNER/REPO#N -->` naming the
primary, and all are read back before the run starts. A conflict on the
primary's record starts nothing; a conflict on an extra's leaves only that extra
out, and its record says so. An extra whose record cannot be read back is left
out too, and its record loses its marker, so a later dispatch may take it. While a record is in place, the plan is not dispatched again.
GitHub closes the finished issues when the pull request merges. Once the primary
is closed, an extra still open was not finished, and its batch record no longer
holds its plan, so a later dispatch may take it, unless an open pull request
still closes it (the primary was closed before the batch's pull request merged). `--dry-run` prints the batched
request and names the extras and the candidates it left out on stderr.

## Overlap

`--bot LOGIN` (off by default; the login that opens the implement runs' pull
requests, from the caller's configuration) checks an issue against that
login's open pull requests and the implement runs in flight on the repository
the plan changes (its `repo`, which may not be the issue's) before it is dispatched
([#88](https://github.com/cgwalters-forge/agent-board/issues/88)), since runs
that change the same files end in rebase fix rounds, and a pull request can run
out of them. The overlap is a coarse guess: the paths the issue's title, body
and plan brief name (tokens with a file extension, dotfiles, or ending in `/`;
not abbreviations such as `e.g.`), against the files each of the newest 50 open
pull requests changes (100 each) and the paths each of up to ten running issues
names (the same bare `.name`, such as `.patch`, in both texts is taken for an
extension, not a shared file). Runs in flight are the caller workflow's queued
and running runs whose name is `implement OWNER/REPO#N`.
Then:

- a run in flight or an open pull request overlaps: dispatch waits. Nothing is
  written, `waiting=true` goes to stdout, and the next pass decides again;
- otherwise the issue runs independently.

The run is not stacked on an overlapping pull request it was not planned to
stack on: a guess from named paths does not choose a base. A run that
[stacks](#stacking) is not checked for overlap.

Each record (the primary's and each extra's) ends with the decision. A check
that cannot read runs the issue independently, as without `--bot`: it is a
scheduling heuristic, not a boundary. `--dry-run` prints the decision on stderr.

The scheduled pass can opt into [overlap waivers](pass.md#scheduling): a draft
or PR labelled `needs-human` or `hold` does not block once its head is proved
idle for `overlap.staleDraftHours`, using the same bounded branch-activity
check. Recent pushes still hold, including on labelled PRs; an unlabelled ready
PR still holds. The waiver is off without the pass's `overlap` setting, and
runs in flight are never waived.

### The overlap command

`agent-board overlap -R OWNER/REPO --caller OWNER/REPO --workflow FILE` with
one of `--paths P…`, `--branch B` or `--pr N` answers the same question for a
change before anyone starts it ([#297](https://github.com/cgwalters-forge/agent-board/issues/297)):
which open pull requests in the repository, by any author, and which implement
runs in flight on the caller's workflow share a path with it. It reads them as
the check above does, with the same function: each pull request's first 100
files (of the newest 250 open ones, said when there are more), and the paths
each of up to ten running issues names. The change is the given paths, the
files `--pr N` changes (at most 100; that pull request is not listed), or what
`--branch B` changes against the default branch. Each one found is listed with
its item, the paths it shares, its age and its last activity; a draft is
flagged stale by the pass's rule for waiving a draft's overlap (head proved
unchanged by complete branch activity for `--stale-draft-hours`, 4 by
default), within the same allowance of forty reads; a draft past it is shown
as not checked (`"stale": null`).
`--json repository,paths,pulls,runs,complete` prints the report as JSON. It
only reads, with `GH_TOKEN`.

## Stacking

Slices of one piece of work that change the same files stack instead of
conflicting while they wait
([#133](https://github.com/cgwalters-forge/agent-board/issues/133)). An
implement plan with `stacks_on: N` (an issue of its own `repo`, usually set by
an [epic plan](epic-plans.md)) is dispatched only with `--bot`, and then:

- with one open pull request of the bot from a `dispatch/` branch of `repo`
  itself whose description closes #N as GitHub reads it (a closing keyword
  anywhere in the text, such as `Closes`, `fixes:` or `resolved`, then `#N`,
  `OWNER/REPO#N` or the issue's URL), among the repository's newest 50
  open ones, the request carries that branch as the `base` input, the
  run's task says what it stacks
  on and asks the pull request description to begin with `Stacks on #P.`, and
  the record says `Stacked on URL (branch)`. The run is neither checked for
  overlap, as it shares the files of the stack below it by design, nor batched;
- with #N open and no open pull request of the bot from a `dispatch/` branch,
  from its fork or not, that closes #N or has a line beginning `Part of #N`
  (or `OWNER/REPO#N`, or the issue's URL), but a merged one of the bot from a
  `dispatch/` branch into the default branch, among the repository's 50 most
  recently updated merged ones, with such a `Part of` line, it runs on the
  default branch, and the record names that pull request: a slice that does
  not finish #N says `Part of`, so its merge leaves #N open. One from the
  bot's fork counts here, as its branch is not used. A merged one that closes
  #N does not count, since #N open again was reopened as unfinished;
- with #N open and neither, it waits, as an overlap does, naming why; with two
  open ones, it is refused;
- with #N closed, it runs on the default branch like any plan, and the record
  says it was not stacked.

The pass also waits while #N has a run in flight, of any kind, including when
a previous `Part of #N` slice merged but the next run has no pull request yet.
It uses the same bounded active-run and lease reads that hold an issue's own
run; once that hold ends it resolves the stack again. This run-in-flight hold
is enforced by the pass, not the standalone `dispatch` command.

A read that fails refuses the dispatch rather than running it unstacked. The
base is never the plan's to name: only the bot's own `dispatch/` branch can
become the code a run starts from, so a visitor's pull request that claims to
close #N, or a release branch, cannot. A pull request's base is a branch of
its own repository, so a lower pull request from the bot's fork, where
dispatch pull requests come from today, is not one to stack on: the upper
slice waits. A plan without `stacks_on` sends no `base`, so a caller without
that input is unaffected; a stacked one needs the caller to take `base`, to
open the lower slice's pull request from a `dispatch/` branch of the target
repository, and its bounds to allow such bases. That is the caller's part.

The poll keeps the stack moving: it never merges or queues a pull request
whose base is not the repository's default branch, and when the bot's newest
pull request from that base has merged it retargets the upper one to the
branch that one merged into. An approval from before the base changed does
not merge it (see [pull request follow-up](poll.md#configuration)).

### Stacking held work

With the pass's `stackHeld` (GitHub only, off by default,
[#1144](https://github.com/cgwalters-forge/agent-board/issues/1144)), an
accepted, undispatched implement plan for the issue it is on, with no
`stacks_on` or `target_repo`, is stacked by the pass instead of held, as if
it said `stacks_on: N` for its own issue N, when the issue's own open pull
request holds it (`pr-open`): the only one of the operator's or the bot's
among the issue's complete closing pull requests, and the bot's.

That pull request must then be the base the stacking rules above accept (the
bot's, from a `dispatch/` branch of the repository itself). Otherwise it
keeps holding as before: a run in flight on the issue or on that pull request
(such as a fix round), two or more pull requests, a pull request from a fork
or by the operator, a read that fails, a plan of another kind, or an issue in
a promotion or midstream fork (or any, while the midstream forks are unread),
since promotion reads the stored plan, which names no `stacks_on`, and would
publish the run's pull request without waiting for its base to merge. An overlap or an open
blocker issue is never stacked past. Unlike a plan's own `stacks_on`, the run
is still checked for overlap: any overlap but its base's (by number) holds it,
whatever the pass's `overlap` waivers would release, as does a run waiting,
requested or pending, and a read its bounds cut short (more than one page of
open pull requests, a pull request with as many files as are read or one
whose name is not a plain path, more runs
than are read, or a brief or issue text, its own or a run's, naming more paths
than are read). When the start reads the issue again, its own pull request
must still be all that holds it. The start line ends ` stacked=OWNER/REPO#P`; the dispatch checks the
base and the overlap again, and waits if the base is a different pull request
or none. That check compares the pull request number, not its head: a push
to P since the pass read it is not caught, and the run starts from P's
branch as it is then. Each `pr-open` candidate
the option could stack costs a read of its comments before it holds, as most
such issues have already dispatched their plan. With `skipActiveWork`, its
active-work holds (an open pull request included) are not stacked past.

The record of any stacked run, whether its plan or the pass stacked it,
carries a hidden `<!-- agent-board-stacked: P -->` line, and the pass's
`reruns` and `starts` recovery leave such a run, once it failed, to a person:
its inputs name a base that may since have moved. As for any implement run,
a rerun that again failed before its agent started releases the record
instead, so a later dispatch resolves the base again.
