# Operator interaction

> This text is LLM generated.

How a person answers the board and acts on it. The commands here print a
proposal by default and write only with `--apply` and the operator's own
token; none is delegated to an agent.

## Chat from a terminal

`agent-board chat --config chat.json` previews a hosted session without
contacting GitHub. Add `--apply` to start it. Use a GitHub token with Actions
read/write and issue read access on the caller repository. As with `dispatch`,
`DISPATCH_TOKEN`, if set, is used for the start; `GH_TOKEN` (or `GITHUB_TOKEN`)
is used for reads.

Use a trusted local file like this, replacing the examples with your caller's
settings:

```json
{
  "repository": "example-org/automation",
  "workflow": "supervisor.yml",
  "gitRef": "main",
  "supervisor": true,
  "pool": "claude",
  "idleMinutes": 10,
  "issue": 42,
  "publisher": "github-actions[bot]",
  "tailnetDomain": "example.ts.net"
}
```

Use a workflow that publishes the run link and its backticked address on the
session issue, such as tracker's `supervisor.yml`. Tracker's `session.yml` does
not publish that address. A dedicated workflow with a publisher can omit
`supervisor`; the flag sends the `session: true` workflow input. `--session-issue`
changes where the CLI looks, not where the workflow posts. Use the caller's
default branch.

The command prints the run link, then waits up to 20 minutes for the bot's
address for that run. When the client is installed, the wait also covers the
agent job joining the tailnet and a TLS connection to the listener. On Unix,
Ctrl-C while waiting leaves the run going and shows how to attach later or
cancel it. The CLI prints the address and idle timeout and runs
`agentic-job session connect` (or prints the command if the client isn't
installed). If the session isn't serving yet, check the agent
job's summary and retry the printed command when it is. The terminal client
needs the session capability; to attach with a tailnet user login alone, use
an allowed browser. **The chat is public.** Do not share anything that cannot
be published.

## Asking the operator

The `needs-human` label is the only marker that the operator must act
([architecture](architecture.md#one-marker-for-the-operator)): the operator
answers on the labelled item and takes the label off, or on the `question`
issue `ask create` opens, which `ask resolve` closes and unlabels. The
[pass](pass/order.md#order-and-effects) derives the Needs human status from the
label, never set by hand, and holds labelled work. This replaces the decisions
document used by `ask add` and `ask read`. With the pass's `assignHolds`
(off by default), a stage 4 candidate waits on the operator by assignment
instead, and an open issue assigned to the operator is Needs human. Any
response of theirs releases the bot's assignment, which the pass then takes
off; one the operator made themselves stays theirs to remove
([scheduling](pass.md#scheduling)).

The [pass](pass.md)'s hold snapshot marks `needs-human`,
`needs-operator` and unplanned-epic holds as the operator's. A `needs-design`
hold still keeps the pass off the work but is not an operator decision.

## Operator actions

An operator action is a proposal, not permission to write. The schema in
`operator-actions.schema.json` is shared with the control app; the Rust checker
also enforces configured repository scope and comment provenance. This implements
the schema half of tracker#582, not its execution UI.

One unquoted, unindented `agent-board-action` fence holds one object. Its
`schema` is `agent-board/operator-action/v1`, `title` is one line (200 characters),
`why` is a nonblank reason (4,000 characters), and `actions` holds 1–50 mutations
in execution order. Unknown fields and nulls are refused, except the
[expected prior state](#organisation-actions) of the organisation kinds.
Numbers are positive JavaScript-safe integers. Text lengths count Unicode
characters.

Every mutation has `type`. Those on one issue or pull request also have `repo`
(`OWNER/NAME`) and `number`; the two organisation kinds have `org` instead, and
neither `repo` nor `number`. The types are:

| Type | Additional required fields | Intended mutation |
|---|---|---|
| `close_issue` | `reason` | Post the reason comment, then close the issue |
| `reopen_issue` | none | Reopen the issue |
| `add_label`, `remove_label` | `label` | Add or remove this exact label |
| `set_project_field` | `project`, `field`, `value` | Set Priority on the item's GitHub project URL; the schema still accepts Status, which is derived, not set by hand ([architecture](architecture.md#status)) |
| `add_sub_issue` | `parent_repo`, `parent_number` | Attach the issue to this parent |
| `move_sub_issue` | `parent_repo`, `parent_number`, `previous_parent_repo`, `previous_parent_number` | Remove from the named old parent, then attach to the new one |
| `approve_pull_request` | `head_sha` | Approve exactly this 40-character lowercase hex head |
| `merge_pull_request` | `head_sha`, `method` | Merge exactly this head using merge, squash or rebase |
| `set_org_variable` | `org`, `name`, `value`, `visibility`, `repositories` with `selected`, `expected_current` | Create or update this Actions variable of the organisation |
| `apply_org_ruleset` | `org`, `source` (`repo`, `path`, `sha`), `ruleset_name`, `expected_current_sha256` | Create or replace the organisation ruleset of this name with the body of a reviewed file |

Labels and field values are nonblank, at most 200 characters; reasons are at
most 4,000. Project URLs use the existing GitHub project identity rules.
Project numbers have at most 15 decimal digits, without leading zeroes. Integer
numbers accept equivalent JSON spellings such as `1.0` and `1e0`, as JSON Schema
and JavaScript do. Each parent repository must also be on the allowlist. These are typed mutations,
not arbitrary API requests; a consumer must not infer an issue is a PR or vice
versa from its number.

### Organisation actions

The organisation kinds exist for org-wide settings that the bot, an org member
only, may propose but not make (cgwalters-forge/actions#129); the operator, an
org owner, executes them. `org` must be the configured one ([check](#check)).
There is no secret kind, by design: a proposal is a
public comment, and a secret's value cannot be shown for review.

A variable `name` is upper case, as GitHub stores it: letters, digits and
underscores, not starting with a digit or `GITHUB_`, at most 100 characters.
`value` is shown in full, never trimmed or truncated: 1–49,152 characters in the
schema, and the checkers also refuse more than 49,152 UTF-8 bytes, GitHub's
48 KB limit. A GitHub comment holds at most 65,536 characters, so a value and
`expected_current` both near the limit cannot be proposed together.
`visibility` is `all`, or `selected` with `repositories` (1–100 repositories of
`org`, each on the allowlist, none twice); there is no `private`.

A ruleset body is never inline. `source` names a JSON file at a 40-hex commit of
an allowlisted repository: a relative `/`-separated path of
`[A-Za-z0-9_.-]` segments, none `.` or `..`, ending in `.json`, at most 200
characters. The executor applies it only if that commit is reachable from the
repository's default branch, so the body is reviewed code, not a branch a member
pushed. The file holds the writable body only: `name` (equal to `ruleset_name`),
`target` (`branch`, `tag` or `push`), `enforcement` (`evaluate` or `active`;
`disabled` is refused), `rules` (objects with a string `type`), and optionally
`conditions` and `bypass_actors`, with integer numbers only, at most 64 KiB. It
may not add a bypass actor: each actor must already be in the live ruleset,
compared as normalised objects, so a create has none. Removing actors is allowed.
`check_ruleset_source` in `board-forge` implements these file checks; agent-board
itself never fetches the file.

Unlike the other kinds, these two carry the prior state the proposer saw:
`expected_current` (the variable's value, or null for unset) and
`expected_current_sha256` (the live ruleset's digest, or null for none of that
name). The proposal replaces org state that is itself its input, and there is
no issue or head to re-read; the operator must know the value being replaced is
still the one the proposal was written against, and the control app flags the
action stale otherwise. These are the only fields that may be null.
A proposer that is only an org member can read a variable's current value
through a repository it is visible to, but generally not the owner's view of a
ruleset (its `bypass_actors` are hidden). So `expected_current_sha256` for an
update normally comes from the operator: the control app shows the live digest
when it refuses a stale action. A wrong expectation only makes the action
stale; it never applies it.

A ruleset is normalised by keeping only its writable fields, `name`, `target`,
`enforcement`, `bypass_actors`, `conditions` and `rules`, that are present
(dropping `id`, `source`, `source_type`, `node_id`, `_links`, `created_at`,
`updated_at`, `current_user_can_bypass` and anything else), sorting object keys
recursively by UTF-16 code unit (JavaScript's default sort, so `"10"` precedes
`"2"`; `JSON.stringify` of an object would not keep that order), keeping arrays in
order, and serialising as compact JSON with `JSON.stringify` string escaping.
Numbers must be integers in JavaScript's safe range, spelled as integers. The digest is the lowercase hex SHA-256 of its
UTF-8 bytes (`ruleset_digest` in `board-forge`); `ruleset_digests` in the
shared fixture pins it for both sides.

### Check

```sh
agent-board action check "$ISSUE" --config /trusted-checkout/operator-actions.json
```

The repository-owned file, read from a protected default-branch checkout, has
`writers` (operator and bot logins) and `repositories` (explicit allowed
repositories), both nonempty arrays of at most 100 strings, and optionally `org`:
the one organisation the organisation kinds may change, compared without case.
Missing or empty values are refused. There is no implicit organisation repository
allowlist, no default configuration and no execution switch. Do not
source this file or its path from proposal content or dispatcher workflow inputs.
To widen repository scope, the operator changes that file through normal review.

The checker reads at most 1,000 issue comments using the job-plan reader and
applies the same newest-writer and foreign-edit rules as [job plans](job-plans.md).
This stops a visitor's copied proposal or a collaborator's edit being accepted
as the operator's proposal; a foreign edit that removes the fence still blocks
fallback. It prints each validated mutation as JSON Lines, preserving order,
and identifies the source comment on stderr. No writes occur.

Checking does not inspect current target state, project membership/options, old
parent relationships, PR heads, live organisation variables or rulesets, or
ruleset source files and their reachability. The control app must check these
before acting, flag stale actions, use the viewer's credentials, stop on the
first failure and record execution once. Project scope is not write authority:
repository scope alone does not authorize changes to any project. Execution and
result markers are deliberately left to that separate implementation.

`fixtures/operator-actions.json` contains shared accepted/rejected schema cases
and configuration. Both validators should run every case; provenance checks are
separate because they require GitHub comment metadata.

Run `just test-action-schema` with Ajv 8 available on `NODE_PATH` for the
JavaScript schema fixture check, and `cargo test --locked -p board-forge action::`
for the Rust contract and provenance tests.

## Project status updates

`agent-board project status-update --owner my-org --project 7 --status on-track`
publishes one update using the operator's project-write token. Status is required:
`on-track`, `at-risk`, or `off-track`. This is an explicit operator write; the
supervisor's `status_update` ([requests](supervisor-requests.md#lines)) is the
only automatic one.

Pass `--body FILE` to publish a UTF-8 body verbatim. Without it, the command
posts the project's changes since its latest update (the week before now for a
first update): `agent-board changes --since TIME` prints the same list, as
Markdown or `--format json`. Its sections are **Landed** (pull requests merged,
with the issues each closes), **Closed** (issues and pull requests closed
without a merge), **Opened**, and **Held** (a `needs-human` or `needs-design`
label added or removed, marked released when none is left). Besides the
project's items, it searches each repository they are in for pull requests
merged or opened in the window. Every merged one counts as Landed; a new one
counts as Opened only when the token's own login or the `operator` of
`--board-config` wrote it. Apps' and dependency bots' pull requests (a `Bot`
author, a login ending in `[bot]`, renovate or dependabot) get one count line
at the end of their section instead of lines of their own; project items are
always listed. Landed is grouped by repository past eight lines. Each item appears
once, in the first of Landed, Closed, Opened and Held it fits, and every line is
`[owner/repo#N](url) title`, sorted by repository and number. Empty sections are
left out; with no changes the body says `No changes since TIME`.

For a list that is published somewhere other than the project, such as the
weekly notes on the organization site, `changes --public-only` leaves out the
issues and pull requests of private repositories, does not search those
repositories, and drops a private issue from a landing's `closes`. It doesn't need
an extra request: the reads already carry each repository's `isPrivate`, and one
that was not read counts as private. `--max-chars N` trims the Markdown to at
most N characters as a generated status update is trimmed (the sections with
the most lines lose their last lines first, ending with `+K more`). Status
updates themselves stay unfiltered: they are posted on the project.
`--until TIME` ends the window there instead of at the read, for a fixed
period such as a week: what merged, closed, opened or changed hold after it is
left out, and the searches take the window as a range. Labels are read as they
are now, so a hold released after the end may show as released.

Apart from those pull requests, the list describes current members, not a
historical board diff: removed members, project-field changes and draft issues
are not in it. Incomplete reads,
redacted members and invalid timestamps fail rather than publish a misleading
list. Reads use the existing pagination request limit. Bodies are at most 4,000
Unicode characters; a longer list trims its longest sections, each ending with
`+K more`.

The command rejects offline snapshots and JSON rendering and prints the created
update node ID. It requires project write permission, checks the requested project
identity before writing, and checks the returned body/status receipt. It does not
add a reporting-interval gate, retry a failed mutation, or prevent concurrent
operator publications. No workflow, credential store or delegated authority is
introduced.

## Repository brief

`agent-board brief -R OWNER/REPO --config .github/pass.json` is a repository
controller's starting point. It prints three things for the one repository:
each open pull request of the pass's `bot` with the one thing it needs next, the
runs of the pass's dispatch workflow that are queued or running for its items,
and its open issues that have a plan waiting or no open pull request that
closes them, newest first. `--json` prints the whole brief as one object with
`"schema": "agent-board/brief/v1"`, and `--jq` filters it. Credentials are
taken as `changes` takes them.

For each pull request it shows the head, whether it conflicts with its base,
the newest verdict of the operator or the review job and the commit it
reviewed, the head's combined check state, whether it is a draft, in the merge
queue or has auto-merge set, and the dispatch run for it that is in flight. The
next step (`next` in JSON) is one of `wait-run`, `wait-review`,
`rerun-review`, `fix`, `rebase`, `merge`, `queue` or `person`, with the reason.
It is the step the [poll](pass.md) would take: the brief runs the poll's
preview on the repository with the configuration's `pr` settings, and on a
midstream fork never merges, as the pass does. So an approved head that
conflicts says `rebase` only with `pr.rebaseRounds`, and `fix` otherwise. The
poll's own reruns, triage, readiness and bookkeeping steps show as `wait-run`.
The preview turns on the poll's `recoverAutoMergeQueue`, so that the poll
judges a head in our own space with auto-merge set but not in the merge queue
through all its merge gates. Where the poll would then enqueue it, the brief
says `queue`. Only two rules are the brief's own. A dispatch run in flight for
the pull request is waited on unless the poll leaves the pull request to a
person. A pull request the poll decided nothing for, because a
read failed or its request budget ran out, needs a person, and the brief lists
the error. The poll's operator-comment, notification, locking and
maintainer-report reads are left out, because they reach beyond the
repository, as is the pass's promotion setup.

It writes nothing to GitHub and keeps no state: its client refuses every write.
It reads one page each of 100 open pull requests, 50 open issues with their
last 20 comments, and 100 dispatch runs of each active status, and says
`more not read` (`more_pulls`, `more_issues`, `more_runs`) when a page is full.
An issue's plan waits when the plan `dispatch` would take from the operator or
the bot has no dispatch record after it among those comments.
