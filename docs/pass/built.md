# What is built

> This text is LLM generated.

The GitHub pass implements the [configuration](configuration.md) and stages 1 to 5, except
that the one rerun is the plain [`reruns`](reruns.md#reruns) rather than one only of
infrastructure failures, and stage 2 still writes poll's claim
and marker comments in every followed repository, external ones included,
unless `pr.ownSpaceOnly` keeps every write out of them but those on the bot's
own pull requests ([the poll](../poll.md)).
After Status and holds, the pass reports approved promotion candidates and their
first held gate using the standalone [`agent-board promote`](../cli.md#agent-board-promote) evaluator.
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

The [maintain](maintain.md#maintain) digest is dispatched only where its repository is
public; elsewhere it is planned and recorded but not dispatched.

A [Forgejo pass](../forges.md#a-forgejo-pass) now accepts the same file with a
`board` tagged `"forge": "forgejo"`, reusing the read-only board's instance
configuration. Preview is the default: verify the bot login and recorder id, resolve
the operator and require its recorder id, then read broker usage and grants
with the shared pacing and `usage:` line. Identity failure stops immediately.
Stage 4 then reads the caller's runs in flight, the work repositories' open
issues, their dependencies and the bot's and operator's matching pull
requests, and prints the `hold wip|pools|budget`, `candidates:`, `hold
OWNER/REPO#N` and `wip: no slot left` lines a GitHub pass would, with
`would start OWNER/REPO#N pool=P` where GitHub would start a run: it reads no
plan yet ([stage 4 in preview](../forges.md#stage-4-in-preview)). With `epics`,
stage 3 runs this page's [epic rules](epics.md#epic-planning-and-recovery) over
relationship comments ([Forgejo epics](../forges.md#epics)); without, it prints
`stage 3 epics: off (no epics)`. With `board.statusLabels`, stage 5 derives
Status as below and writes it as one `status/` label
([labels and Status](../forges.md#labels-and-status)); without, it prints
`stage 5 status: off (no board.statusLabels)`. Stages 2 and 6 each print one
not-built line. Preview writes and dispatches nothing; `--apply` implements stage 3's
applies and planning starts, stage 4's
[claim/start/recover protocol](../forges.md#stage-4-apply), stage 5's labels and
the usage and hold snapshots.
The end-to-end Forgejo pass remains unbuilt. A preview can be
[recorded and replayed](../forges.md#recording-and-replay) offline, on its own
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
stage 1 ([comments](../forges.md#comments-recorders-and-editors)). Broker errors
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
[weekly sweep](../forges.md#the-weekly-sweep) runs where `sweep` is set.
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
[native issue intake](../forges.md#native-issue-intake) for bounds and source rechecks.
PR fix routing and deployment/caller configuration after #271 remain unfinished.
