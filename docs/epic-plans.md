# Epic plans

> This text is LLM generated.

An epic plan is a coordinator's proposed changes to an epic's sub-issues,
written as a comment on the epic (slice 2 of
[tracker#572](https://github.com/cgwalters-forge/tracker/issues/572)). Like a
[job plan](job-plans.md) it is a proposal: agent-board checks it against bounds
from the caller's configuration, and only those bounds limit what it may change.
`epic plan --dry-run` prints the GitHub mutations a plan would make.
`epic apply ISSUE --config FILE` previews by default; `--apply` acts with the
configured bot's token. Ordering is expressed only by sub-issue Priority.
A child job plan's optional `effort` survives child-plan creation, but omit it
for now: no caller accepts it yet ([model effort](job-plans.md#model-effort-caller-deployment-required)).

Apply and its preview require positive evidence of the parent's `epic` label;
apply checks it again after claiming. This prevents the planner from starting
decompositions on ordinary issues or its own new children. Anyone with triage
access to the repository can add the label, and so can the bot; the plan's
bounds are the limit. With `label_by_operator` in the [configuration](#apply),
the newest `epic` labeling must also be the configured operator's or bot's.
A closed epic refuses every plan, in the dry run, the preview and apply (again
after claiming): closing it is the operator's decision that the decomposition
is finished or dropped, so a plan written before may not add to or change it.
Only where the configuration allows it may a plan close the epic itself
([`close_epic`](#format)).

On a Forgejo board, `agent-board pass` applies the same plans, with
relationship comments in place of sub-issues and `priority/` labels in place
of the board's Priority, and refuses a whole plan with an action Forgejo has
no mechanism for ([Forgejo epics](forges.md#epics)). `epic plan` and
`epic apply` read and write GitHub only.

## Format

One fenced block with the info string `agent-board-epic-plan`, at the start of
a line, holding one JSON object:

````markdown
```agent-board-epic-plan
{
  "schema": "agent-board/epic-plan/v1",
  "request": "coordinator-123",
  "epic": "cgwalters-forge/tracker#572",
  "actions": [
    {"type": "create_sub_issue", "repo": "cgwalters-forge/agent-board",
     "title": "epic apply", "body": "...",
     "plan": {"schema": "agent-board/job-plan/v1", "kind": "implement",
              "runner": "hosted", "brief": "..."}},
    {"type": "set_priority", "new": 1, "value": "P1"},
    {"type": "close_sub_issue", "issue": "cgwalters-forge/tracker#573", "reason": "..."},
    {"type": "rescope_sub_issue", "issue": "cgwalters-forge/agent-board#63",
     "body": "...", "reason": "..."}
  ]
}
```
````

`request` is optional correlation metadata: a string of 1 to 128 ASCII letters,
digits or hyphens (`[A-Za-z0-9-]`). It grants no authority and is not a replay key.
Plans without it remain valid. See [the schema](epic-plans.schema.json) for the
structural format; runtime checks also enforce the bounds and relationships below.

`epic` must be the issue the plan is on. Each action is one of:

| `type` | Fields | Mutations |
|---|---|---|
| `create_sub_issue` | `repo`, `title`, `body`; optional `labels`, `question`, `plan`, `stacks_on`, `blocked_by` | Create the issue, link `blocked_by`, link it to the epic, enroll it in the project with its Priority, and post `plan` as a job plan |
| `attach_sub_issue` | `issue` | Link the existing issue to the epic |
| `post_job_plan` | `issue`, `plan` | Post one job-plan comment on an existing open child; requires `existing_child_plans` |
| `close_sub_issue` | `issue`, `reason` | Comment the reason, close as not planned |
| `rescope_sub_issue` | `issue`, `body`, `reason` | Replace the body, comment the reason |
| `set_priority` | `issue` or `new`, `value` | Set the board's Priority |
| `close_epic` | `reason`; optional `moved_to` | Comment the reason (and where the work moved) on the epic, close it as completed |

`close_epic` lets a plan end an epic with nothing left to do, which would
otherwise be replanned empty on every pass. It must be the plan's last
action, the plan may not create a sub-issue, and every sub-issue must be
closed, before or by an earlier `close_sub_issue` in the plan, unless
`moved_to` (`OWNER/REPO#N`, in a configured repository, neither the epic nor
one of its sub-issues) names the issue now tracking what is left open. Apply
and its preview refuse it unless the configuration sets
[`close_epic`](#apply); the dry run, which has no configuration, shows it.

`issue` is `OWNER/REPO#N`; `new` is the 1-based position of an earlier
`create_sub_issue` in `actions`. A job plan in a create's `plan` has every field of a job
plan except `repo` and `item`, which are the new issue's. In the dry run's
output the new issue's number is `NEW-k`, and project fields are named by field
and option, which apply resolves to node IDs.

`post_job_plan` preserves planning for existing children without filing duplicate
issues. Its `plan` takes `schema`, `kind`, `runner`, `brief`, and optional `pool`
and `effort`, as in the schema's `job` definition; all other fields are refused,
including `repo`, `item`, `target_repo`, `stacks_on` and `past_cap`. The controller
binds repo and item to the action's `issue`. The target must already be an open
child of this open epic, in a configured repository, before and after claiming;
an issue attached by this same plan is not eligible. Duplicate job-plan actions,
closing that child in the same plan, and closing the epic after posting a job
plan are refused. It uses one action of the existing 20-action limit and one
comment write, plus the plan's existing claim and receipt writes. A dry run
shows the bound job-plan comment, and an applying pass charges its write cap.
Only trusted epic-plan writers can propose it; the bot posts it, so child-plan
selection must trust the bot as planner, just as for new children.

Epic-idle planning must answer with exactly one comment on its own epic holding
one `agent-board-epic-plan`, using `post_job_plan` for existing children and
`create_sub_issue` with `plan` only for genuinely new slices. The existing epics
controller applies that proposal. Do not post comments directly on children or
widen fixed-item comment bounds.

The failed [idle run 42561654848](https://github.com/cgwalters-forge/tracker/actions/runs/42561654848)
and [idle run 42561645145](https://github.com/cgwalters-forge/tracker/actions/runs/42561645145)
received the child-comment brief as a `workflow_dispatch` task input in
`dispatch.yml`, at caller revision `38169f45cf43c9e25ef93f93361b7facfd37e4f9`.
Their `run / check / check` jobs refused `item_number` outside the caller's
fixed item. That input is not `pass/epics.rs::planning_brief`: at revision
`549179c05eac95321c5e860e80aaed2c93c7622e` it already requests an epic-level
comment. The caller's poll/supervisor workflow pin at that time was
`7448aaf1deaf840e2833b79d1a61cbb56193ca24`; its installer release record named
`819bb77db70b451874317aff4ea4b61ab174557e`. Neither is evidence that the pass
produced this task. The process that supplied that dispatch input has not been
identified; correcting this library's brief alone cannot establish deployment
recovery. The regression fixture records the observed input separately from a
representative corrected single-comment handback, exercised against fixed-item
admission and controller application for both existing and new children.

`stacks_on` names the slice a new one builds on: `k`, an earlier
`create_sub_issue` with an implement plan, or `OWNER/REPO#N`, an open
sub-issue, in the same repository either way. It needs an implement `plan`,
which gets it as its [`stacks_on`](job-plans.md#stacking) (apply fills in a
new slice's number), so its run starts from the lower slice's pull request
branch and its pull request targets that branch. Slices that change the same
files should stack, in the order they can land; independent slices name no
`stacks_on` and stay on the default branch. The planning brief that asks for
these plans is the caller's, and should say so.

`blocked_by` names the issue a new one waits on: `k`, an earlier
`create_sub_issue`, or `OWNER/REPO#N`, any issue in a configured repository
but the epic (which closes only once its sub-issues are done, so one blocked by
it would never be unblocked). Apply links it with GitHub's blocked-by
dependency right after the create, before the new issue is a sub-issue or on
the board, so no pass finds it schedulable without that dependency, even if
the apply stops there. Unlike `stacks_on` it says nothing about branches.

`attach_sub_issue` links an existing issue, in a configured repository and
not yet a sub-issue of the epic, to it. It keeps the Priority it has; a later
`set_priority` with the same `issue` may set one, and nothing else in the plan
may act on it, since it was not a sub-issue when the plan was checked. Apply
and its preview refuse it unless the configuration sets
[`attach_sub_issue`](#apply); `epic plan --dry-run`, which has no
configuration, shows it.

Apply and its preview read each existing issue an `attach_sub_issue` or a
`blocked_by` names before claiming the plan, so a number that is no issue (a
typo, or a pull request's) stops it with an error before any write rather
than part way, after the new issues are made. An issue that already has
another parent is still refused only by GitHub, when it is attached.

A new issue labelled `needs-human` (any case) needs a `question` (up to 4,000
characters), which apply appends to its body as `Q: ...`. The label is the
[one marker](architecture.md#one-marker-for-the-operator) that the operator
must act, and the question says what for; answering is acting and taking the
label off. It is not a question issue of `agent-board ask create`: it has no
`question` label, assignee or `Blocks:` line, so `ask list` and `ask resolve`
do not see it. A `question` without the label is refused too: the label
without a question holds the issue with nothing to answer, and a question
without the label waits for an answer no one was asked for.

So one operator instruction, such as "make GitLab first class, P0, and get a
test token", is one plan's actions, applied where the configuration sets
`attach_sub_issue`:

```json
[
  {"type": "attach_sub_issue", "issue": "OWNER/agent-board#300"},
  {"type": "set_priority", "issue": "OWNER/agent-board#300", "value": "P0"},
  {"type": "create_sub_issue", "repo": "OWNER/agent-board", "title": "GitLab test token",
   "body": "...", "labels": ["needs-human"],
   "question": "Which GitLab account should own the test token?"},
  {"type": "create_sub_issue", "repo": "OWNER/agent-board", "title": "GitLab live test",
   "body": "...", "blocked_by": 3,
   "plan": {"schema": "agent-board/job-plan/v1", "kind": "implement",
            "runner": "hosted", "brief": "..."}},
  {"type": "set_priority", "new": 4, "value": "P0"}
]
```

## Refusals

The plan is refused if any action is, and every refused action is named with
its position and reason. Only the epic the plan is on is protected as an
epic: a sub-issue that is itself an epic is treated as any sub-issue. Refused are:

- an issue that is neither new nor a current sub-issue of the epic (read from
  GitHub at check time), and a closed sub-issue, which a plan may not revive
  (a `close_sub_issue` or `set_priority` of one is not refused but satisfied:
  it makes no mutations, and the dry run and status list it as `satisfied`, so
  a plan that went stale when its pull request merged still applies; the pass
  plans an epic again, rather than holding it for a person, whose plan is
  refused only for naming sub-issues closed since: while that request waits
  for its plan (a day) the epic is held as `other`, and a stale plan that
  answers such a request, or that request getting no plan in a day, is held
  for the operator);
- a repository not given with `--allow-repo`;
- any change to the epic itself, whose text, priority and labels are the
  operator's, and an `epic` label on a new issue, which would let the planner
  start epics of its own;
- a Priority not given with `--priority-option`;
- unknown fields and action types, anywhere, including in a job plan, and a
  `stacks_on` in a job plan rather than on its action;
- a `stacks_on` without an implement plan, or naming anything but an earlier
  new slice with one or an open sub-issue, of the same repository;
- a `blocked_by` naming anything but an earlier new issue or an issue in a
  configured repository, or naming the epic;
- an `attach_sub_issue` of the epic or of one of its sub-issues, open or
  closed, and any action on an attached issue but its `set_priority`;
- a `needs-human` label (in any case) without a `question`, a `question`
  without the label, and a question holding an `` ```agent-board-plan `` fence;
- two actions of one type on one issue, or any other action on an issue the
  plan closes, a new slice that stacks on it included: its run would start
  unstacked once the pull request it was written to build on is abandoned;
- a `close_epic` that is not the last action, follows a `create_sub_issue`
  or an `attach_sub_issue`, or, without `moved_to`, leaves a sub-issue open
  or closes an epic that never had one;
- a `reason` holding an `` ```agent-board `` fence or a `<!--` marker: it is
  posted as a comment by the applier, which may also be a plan writer, where it
  would count as a plan or a dispatch record;
- a `body` holding an `` ```agent-board-plan `` fence: the pass's `bodyPlans`
  would take it as the issue's plan, unchecked against the issue it names;
- more than 20 actions, titles over 256 characters, bodies over 60,000 and
  reasons over 4,000, and empty text;
- in apply and its preview (before and after claiming), more
  `create_sub_issue` and `attach_sub_issue` actions than the epic has room
  for: GitHub allows 100 sub-issues, closed ones included, and refuses the
  link after the issue is created. Forgejo's relationship list allows 50
  children. The GitHub planning brief gives the planner the remaining room,
  including zero: a full epic can still be replanned to close or rescope
  existing children or change their Priority. If new children are needed on
  a full epic, the operator can file a successor epic.

The pass treats an unclaimed plan whose only validation failures are actions
targeting currently closed sub-issues as stale and requests a fresh whole plan.
It never drops those actions, changes the closed children, or applies a subset.
The classification checks the entire plan again with only the closed-target
restriction relaxed, including the caller's opt-ins; mixed invalidity stays
held for the operator. This does not relax `epic apply` or its preview: both
still refuse the plan. The pass uses its existing planning-comment reuse and
in-flight detection. It asks once for a stale plan to be replaced; an unanswered
request after a day or a replacement that is stale again is held for the
operator, not dispatched on every pass.
Human holds and request, write and dispatch caps remain in force. Partial or
ambiguous apply receipts remain held for recovery or operator inspection.

## Who may write one

As for job plans: only the operator's (`--operator`) and the planner's
(`--planner`) comments count, the newest written or edited wins, and a newest
plan that is invalid or last edited by anyone else stops the check rather than
falling back to an older one. See [job plans](job-plans.md#who-may-write-one).
For apply, the planner is the configuration's `planner`; without one it is the
`bot`, so every comment the bot writes is then a trusted plan writer's. Name a
separate planner when it has its own login. The bot still posts the job plans
of the sub-issues it creates, so dispatching those needs the bot as their
`--planner`.

## Dry run

```sh
agent-board epic plan "$EPIC" --dry-run --operator "$OPERATOR" --planner "$PLANNER" \
  --allow-repo OWNER/REPO ... --priority-option P0 ...
```

prints one JSON object a line per mutation, each tagged with its action's
position, preceded by a `{"request":"..."}` metadata object when supplied
(even for an empty plan). Apply's preview uses the same metadata object;
successful apply and already-claimed output print `Request: ...` when supplied.
The dry run names the plan's comment on stderr. It needs a token that can
read the epic. The caller passes `--allow-repo` and `--priority-option` from its own trusted
epic configuration (the `repositories` and `priorities` names of the
[Apply](#apply) `--config` file; tracker's `agent-board.json` is not one), never
from a plan or a dispatcher's inputs.

## Apply

```sh
agent-board epic apply "$EPIC" --config epic-config.json --dry-run
agent-board epic apply "$EPIC" --config epic-config.json --apply
agent-board epic apply "$EPIC" --config epic-config.json --apply \
  --expect-request "$REQUEST" --expect-comment "$COMMENT_ID" \
  --expect-updated-at "$UPDATED_AT"
```

To avoid applying a replacement or edited plan after checking it, callers can
optionally supply these preconditions. Selection is unchanged: the newest trusted
writer's plan must match every supplied expectation. `--expect-request` requires
that exact request string (a missing field refuses); `--expect-comment` requires
the numeric comment ID; `--expect-updated-at` requires the RFC 3339 last-edit time,
or creation time for an unedited comment, equal as an instant without truncation.
Preview checks them too. A mismatch reports `epic plan precondition failed` and
exits **3**, distinct from an invalid plan (1) and authentication required (4).
With no flags, behavior is unchanged.

Apply checks at selection and performs one additional bounded comment read
immediately before its first write (the claim), then checks again after claiming.
A mismatch before the claim writes nothing; a change after the claim retains it
for inspection. These checks do not make GitHub reads and writes transactional;
callers must still serialize passes. Preconditions do not change replay keys.

The trusted configuration is a file from the caller repository's protected
default-branch checkout. Do not populate it from workflow inputs, a plan, or a
dispatch branch. Its JSON object has these fields (unknown fields are refused):

```json
{
  "operator": "OPERATOR_LOGIN",
  "planner": "PLANNER_LOGIN",
  "bot": "BOT_LOGIN",
  "repositories": ["OWNER/REPO"],
  "project": "PROJECT_NODE_ID",
  "priority_field": "Priority",
  "priority_field_id": "FIELD_NODE_ID",
  "priorities": {"P0": "OPTION_ID_0", "P1": "OPTION_ID_1"},
  "default_priority": "P1",
  "label_by_operator": true,
  "close_epic": true,
  "attach_sub_issue": true,
  "existing_child_plans": true
}
```

`attach_sub_issue` is optional and off by default. Off, a plan with an
`attach_sub_issue` action is refused. On, a plan writer may link any issue in
the configured repositories that has no parent to the epic, and every later
plan may then close or rescope it as any sub-issue: without the opt-in a plan
reaches only the epic's own sub-issues. `agent-board pass` does not set it.

An existing child may already have completed planning or work in flight: letting
a planner post a new dispatchable job plan can re-arm that work. To keep that
authority opt-in, `existing_child_plans` is optional and off by default; off,
`post_job_plan` refuses the whole plan. The pass's corresponding caller setting
is top-level `existingChildPlans: true`. It does not bypass dispatch's approval,
hold or active-work checks. Forgejo refuses the option and action rather than
silently dropping them.

`close_epic` is optional and off by default. Off, a plan with a `close_epic`
action is refused and closing an epic stays the operator's alone; on, a plan
writer may close one whose sub-issues are all closed, or whose remaining
work it says has moved (`moved_to` is its word, not checked further).

`label_by_operator` is optional and off by default. On, the preview and apply
(before and after claiming) read the epic's last 100 labelings and refuse
unless the newest `epic` one was added by a user whose login is `operator` or
`bot`, since the operator files epics through the bot. An
app's labeling never counts, and a newest `epic` labeling older than the last
100 labelings refuses rather than falling back to an older one. This stops
someone with only triage access from starting a decomposition
that the bot then carries out; `operator` and `bot` must then differ. GitHub
names a labeling's label as it is called now, so renaming a label the operator
once added to `epic` (which takes write access) would also pass. It covers
`epic apply` only, not the supervisor's implement gate
([supervisor](supervisor-requests.md)).

`planner` is optional and defaults to `bot`. IDs and names are configuration,
not planner-controlled values. A new sub-issue gets its Priority once, as it is
created: the plan's `set_priority` of it, else `default_priority`; not the
default and then a second change. The
configured field must be a single-select field. The bot needs issue write and
project write access. Neither command dispatches a job or changes Status.

To prevent duplicate creation after a partial or ambiguous write, apply posts
its receipt, which claims the plan `COMMENT-ID@CHANGE-TIME`, before any
mutation and reads it back, as job dispatch does. The oldest claim wins; only
operator/bot-authored claims count, not a separate planner's. Callers must
serialize apply passes, since GitHub comment reads are not a transactional
lock. A claimed plan is a no-op
on re-run. The claim, not validation, is what stops a replay: a close the plan
made is satisfied when it is checked again. A foreign edit to the
plan still refuses it; accepted edits identify a new plan.

A successful apply prints one line per sub-issue saying what it did, then a
`Review: REVIEW-URL GITHUB-URL` line for each issue it wrote to, where the
control app (`https://cgwalters-forge.github.io/review/#issue/OWNER/REPO/N`)
and GitHub show it, then `Receipt: URL`.

Apply stops on the first failed request, records each confirmed write (including
partial actions), and retains the claim. No rollback or automatic retry occurs.
Inspect a failed or interrupted run and edit/replace the plan to continue.
Failure to update the receipt is also an error, not permission to retry.
Receipt deletion by a repository writer can enable replay, as for dispatch.

For `post_job_plan`, a confirmed `comment` write proves completion. An older
job-plan comment on the child is never proof that an ambiguous new write
succeeded. A stopped or incomplete receipt retains the claim for inspection;
re-running it never posts another plan or creates a replacement child.

The receipt is one comment on the epic, readable first: what the apply did,
one line per sub-issue with its final state, then one fenced
`agent-board-epic-apply` block with the machine detail. It is updated after
each new sub-issue is created, so an apply cut short still names what it
made, and once more when the apply ends:

````markdown
<!-- agent-board-epic-apply: 1@2026-10-23T13:34:49Z -->
Applied [this epic plan](https://github.com/OWNER/REPO/issues/7#issuecomment-1) at 2026-10-23T13:41:30Z.

- Created [agentic-job#715](https://github.com/OWNER/agentic-job/issues/715) (P0)
- Closed #611 as not planned

```agent-board-epic-apply
{
  "schema": "agent-board/epic-apply/v1",
  "plan": "1@2026-10-23T13:34:49Z",
  "outcome": "applied",
  "actions": [
    {"action": 1, "type": "create_sub_issue", "issue": "OWNER/agentic-job#715",
     "priority": "P0", "needs": ["create", "link", "priority", "comment"],
     "writes": ["create", "link", "priority", "comment"]},
    {"action": 2, "type": "set_priority", "issue": "OWNER/agentic-job#715",
     "priority": "P0", "needs": ["priority"], "writes": ["folded"]},
    {"action": 3, "type": "close_sub_issue", "issue": "OWNER/REPO#611",
     "needs": ["comment", "patch"], "writes": ["comment", "patch"]}
  ],
  "fingerprint": [["owner/agentic-job#715", "OPEN"], ["owner/repo#611", "CLOSED"]]
}
```
````

`outcome` is `claimed` (under way, or cut short before it could say),
`applied`, `stopped` (a request failed) or `recovered` (cut short, and every
action's effect later proved by [`agent-board pass`](pass/built.md#what-is-built)
from the identities the receipt confirmed). `fingerprint` is the sorted list
of `[lowercase OWNER/REPO#N, OPEN-or-CLOSED]` pairs for all sub-issues once the
apply ended (absent where that read failed): membership and state, not body or
Priority. `needs` names the writes each action was to make, and `writes` the
requests confirmed; a create missing any is shown as `Created X, then stopped
before its ...`, naming them. `folded` is a new sub-issue's
Priority, set by its create's own write, and `blocked_by` its blocked-by link,
which a pass does not read back, so a create with `blocked_by` cut short
before that write is confirmed is never recovered. A sub-issue the apply
created is named only by the identity its create returned, never found by its
title.
The hidden first line is the older receipts' claim, kept so that an earlier
build sees it too. Older receipts, that line with a separate
`<!-- agent-board-epic-fingerprint: JSON -->` comment, are still read as
claims and receipts. A comment by the operator or the bot that looks like a
receipt but cannot be read, or that anyone else edited, claims every plan:
apply refuses until a person inspects it.
