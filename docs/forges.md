# Forges

> This text is LLM generated.

agent-board is meant to work on any forge that has issues and something that
can hold a board. Each forge is read into the same normalized snapshot, so
`item list`, `item view` and `reconcile plan` work unchanged on top of it. What
works today:

| Forge | Board reads | Writes, plans and dispatch |
|---|---|---|
| GitHub | Projects v2 | Yes |
| Forgejo | Issues of configured repositories, fields from labels; pass identity and broker pacing | Stage 3 epics; stage 4 apply: claims, starts, recovery, leases and one rerun; no activation ([contract](#a-forgejo-pass)) |
| GitLab | Issues of configured projects, fields from labels | No; reads only ([#294](https://github.com/cgwalters-forge/agent-board/issues/294)) |

Existing dispatch callers still use GitHub Actions. The backend boundary also
offers opt-in native Forgejo start, recovery, active inventory, status, rerun,
admission, reservation binding and release ([dispatch](dispatch.md#native-forgejo-adapters-not-activated)).
The Forgejo pass selects them for stage 4; other dispatch callers remain GitHub-only.
The design's approach to other forges, capability
negotiation rather than weakened guarantees, is in
[Rust boundaries](design.md#7-rust-boundaries).

## GitHub

The board is an organization Project v2, chosen with `--owner ORG --project N`
and read with a `GH_TOKEN` that has project and issue read. Status, Priority,
Turn, Run and Result are project fields ([setup](setup.md#connect-one-lane)).
Every command works here. Only `github.com` is supported for live reads.

## Forgejo

Forgejo's API has no projects, so `--board-config agent-board.json` (trusted,
default branch) can make the board the issues of some Forgejo repositories
instead. It is read by `snapshot create`, `project view`, `item list`,
`item view` and `reconcile plan`; these commands do not write to Forgejo.

```json
{
  "board": {
    "forge": "forgejo",
    "url": "https://forge.example/",
    "tokenEnv": "FORGEJO_TOKEN",
    "repositories": ["example/intake"],
    "membership": {"label": "agent-board"},
    "recorders": [1234]
  }
}
```

`membership` is `{"label": NAME}` (open and closed issues with that label) or
`"open"` (every open issue). Priority comes from one `priority/P0`..`priority/P3`
label and Turn from one `turn/coordinator`, `turn/operator`, `turn/worker`,
`turn/external`, `turn/none` or `turn/<policy identity>` (read as Worker) label;
zero, two or an unknown value leaves the item's fields incomplete and
`reconcile plan` says why. `blocked/<reason>` labels fill a Blocked list. Run and
Result come from the newest comment by a `recorders` user id (not login, which
can be renamed and re-registered) whose first line is
`<!-- agent-board-run: URL -->` or `<!-- agent-board-result: URL -->`; with no
recorders, comments are not read. A recorder marker must have valid, equal
`created_at` and `updated_at` timestamps; an edited marker makes the item
incomplete rather than falling back to an older record. This stops an ordinary
issue writer editing a recorder's comment; the administrator and same-second
limitations [below](#comments-recorders-and-editors) still apply.
Coverage is complete only when the issues read match the listing's
`X-Total-Count`. Close reasons are null. Status is also null by default;
`board.statusLabels: true` opts into the six [Status labels](#labels-and-status).
Missing Status is null, while duplicate or unknown Status labels make the item
incomplete. Old boards ignore Status labels and retain `status_field_absent`.
The GitHub token variables are never sent to the Forgejo host.
Without `board`, or with `"forge": "github"`, the board is a GitHub project.

`url` may be `https://` or `http://` and may carry a port, as for a Forgejo
reached inside a cluster (`http://forgejo-http.forgejo.svc:3000/`); it may not
carry credentials, a query or a fragment. Plain HTTP sends the token
unencrypted with each request, so the CLI warns on stderr when an `http://` URL
names a host that is not loopback, a private, link-local or unique-local
address, a single-label name, or a name ending in `.svc`, `.cluster.local`,
`.local` or `.internal`. Item identities keep only the host name, without
scheme or port, so two instances on one host cannot share a board. Run and Result
marker URLs must still be `https://`.

Forgejo drops a label name the repository does not have from `labels=`, and
with none left lists every issue ([issue.go#L448-L461][fj-labels-filter]), so
the reader refuses a listed issue without the membership label rather than
let a deleted or renamed label widen the board. The write side keeps that.

### Read-only intake

`agent-board intake --board-config agent-board.json --state intake-state.json`
reports new issues and comments, one metadata line per item. This standalone
command remains read-only: it does not route asks, start jobs, or write to Forgejo.
The pass has a separate opt-in [issue routing path](#native-issue-intake).
Standalone intake is off unless explicitly invoked
with `board.intake` configured, reusing the board's `url` and `tokenEnv`:

```json
"intake": {
  "repositories": ["example/work", "another-owner/*"],
  "operatorId": 1234
}
```

The concrete scope threat is reading unrelated repositories or spending
unbounded requests on a large instance. Only the intake list is read (not the
board repository list); `owner/*` expands through `GET /users/{owner}/repos`
and includes only repositories owned by that owner. There are at most 100
selectors and 100 resolved repositories. Each owner listing and each repository's
issue and comment listing has a cap of 10 pages of 50, following totals when
present, otherwise continuing to an empty page. A truncated listing is refused,
not accepted as complete. Owner expansion failures are reported for that selector;
other selectors still run. A repository error, including 401 or 404, is reported
on its own line without stopping other repositories.

`--since RFC3339` overrides stored cursors. Without it, each repository uses its
own cursor from the optional `--state FILE`, or 1970-01-01T00:00:00Z when absent
(the first read may therefore need a more recent `--since` to fit the cap).
Only items created at or after that time and through invocation start are reported;
an old issue updated since then is not a new issue. After both listings finish
completely, that repository's cursor advances to invocation start, including
when no new items were found. A failed repository emits no partial items and
keeps its cursor. Reads overlap the cursor second so an item arriving after its
endpoint was read within that second is not lost; boundary items may repeat.
State is a JSON map of lowercased repository to RFC3339 cursor; use a
separate file per instance and serialize invocations. Output is flushed before
atomic state replacement using a fresh temporary name; interrupted runs can
repeat items and leave a temporary file. Offset pagination
is not an atomic snapshot; duplicate ids and inconsistent totals are refused,
but concurrent changes that preserve totals may still shift pages.

Bare `--json` emits newline-delimited JSON with `repository`, `kind` (`issue` or
`comment`), `number`, `url`, `authorId`, `authorLogin`, `isOperator` and
`generatedBy`; errors have `repository` and `error`. No bodies or titles are
printed. Operator matching compares the numeric `operatorId`, not the login,
which can be renamed or reused. `generatedBy` means the trimmed body ends in
the configured top-level `generatedBy` line (the usual `Generated-by:` trailer
by default), outside a fenced or indented code block. This is descriptive
metadata, not proof of human authorship or permission to act.

### Board-write library boundary

`Forge::board_write` is a deterministic controller primitive, not an
agent-output publisher. It refuses by default on other backends. Forgejo
implements one scoped label replacement (or the unscoped `needs-human`
label added beside the others), issue open/close, append-only
comments, and plan claims with their receipts. The Forgejo pass's applying
stage 4 calls its claim and receipt operations; no deployed caller is activated. Its explicit
`apply` argument previews when false; each attempted mutation consumes the
caller's remaining write cap, including an ambiguous failure. Each operation
has at most 32 read requests and each comment at most 16,000 characters.

The authenticated `/user` id must be a configured recorder. Targets must be
configured issue identities, not pull requests. Membership labels remain
required. Label names resolve to one exclusive id from complete bounded
repository and organization listings; no labels are created. Labels are read
again immediately before writing and read back afterward, preserving unrelated
labels. State and comments are also read back. Repeating an observed effect
does not write again; errors hold rather than retrying automatically. Any
edited recorder comment on the issue holds every comment, claim and receipt
write, a replay included, and open membership is checked on the last issue
read before the write. There is no atomic compare-and-swap in Forgejo, so a
concurrent change after the final read is still possible.

A claim names a recorder's unedited plan comment, a job plan with
`agent-board-dispatch` or an epic plan with `agent-board-epic-apply`, as
`COMMENT-ID@CREATED`, its creation time in UTC
([below](#claims-and-recovery)). It is refused where any
recorder already claimed that plan, a repeated or ambiguous claim included,
and after writing it counts only if the thread read again shows it as the
earliest. A concurrent writer's comment can get a lower id and become visible
only later, so this needs one pass per board, as the pass's lease gives.
Receipts are further comments by the claim's author whose first line
is `<!-- agent-board-receipt: CLAIM-ID -->`; plain comments may not start with
a claim or receipt line. `Forge::plan_claim` reads a plan's earliest claim and
its receipts back for recovery. Stage 4 chooses and claims job plans and
uses the native dispatch adapters. Stage 3 claims epic plans, and creates
issues with `Forgejo::create_issue`, which reads the new issue back (number,
repository, poster id, title, body and labels) and never repeats the POST.
Its writer reaches the work repositories and `epics.repository` without the
membership label, open issues only ([epics](#epics)). Arbitrary
agent proposals must still go through independent check/apply; the CLI's
`output check` and `output apply` remain unsupported. No caller settings or
deployment are changed here.

## A Forgejo pass

This is the contract for a second, separate `agent-board pass` that drives a
Forgejo board ([#271](https://github.com/cgwalters-forge/agent-board/issues/271),
tracker#786). **The end-to-end pass is not built**. `agent-board pass --config FILE`
now accepts a Forgejo board: identity checks, then stage 1's
broker usage and grants, stage 3's epics where `epics` is set (#514,
[below](#epics)), and stage 4's candidates, holds and runs in flight
(#522, [below](#stage-4-in-preview)) with the [weekly sweep](#the-weekly-sweep)
where `sweep` is set, stage 5's [Status labels](#labels-and-status) where
`board.statusLabels` is set, and the usage and hold
[snapshots](#comments-recorders-and-editors) where `usage.repository` and
`holds` are set (#523), with one `not built on Forgejo yet` line
for each of stages 2 and 6. Preview writes and dispatches nothing;
`--apply` supports stages 3, [4](#stage-4-apply) and 5 and the snapshots. A preview can be
[recorded and replayed](#recording-and-replay). `--fix-bounds`, and
`--record` with `--replay` (a seeded recording), are refused before
credentials are read.
The library board primitives above implement only part of the write contract;
native dispatch/run/lease primitives implement the sections below independently
of scheduler wiring. Offline tests are not live proof; [Live CI](#live-ci)
runs the pass against a disposable instance.
[`fixtures/forgejo/pass-contract.json`](../fixtures/forgejo/pass-contract.json)
holds its per-stage capability inventory and a verdict for every
[pass option](pass/configuration.md#one-configuration-file); add a verdict there
when adding an option, since no test compares the two.

Native semantics were checked against Forgejo
[v17.0.1][fj-tag] (`363f3dc30beef902b187af5a5244ff7af44901e6`, the newest
stable release on 30 October 2026; v15.0 is the LTS) and its v17.0 Actions
docs; the links below are that commit. A deployment on another version proves
these again before it is enabled. Nothing assumes GitHub's GraphQL, Projects,
sub-issues, `lastEditedBy` or ref updates; where Forgejo has no equivalent,
the feature is refused, not approximated.

### One instance, one host, one token

The instance is the configuration's `board`, as for the reads (`url`,
`tokenEnv`, `repositories`, `membership`, `recorders`), in the pass's own
trusted file, with `"forge": "forgejo"`. Its
scope is fixed by that file alone:

* **Host.** Every request goes to the canonical `url` (scheme, host and port
  as given, under its path). A URL from a response (an `html_url`, a run link,
  a marker) is data: it is checked to be on that instance before it is
  followed or written anywhere, and it never carries the token elsewhere. There
  is no GitHub request, no GitHub fallback and no GitHub token: the token
  variables `GH_TOKEN` and `GITHUB_TOKEN` are neither read nor sent, as today.
  The broker's `/usage` and grant are read without any forge token, as today.
* **Repositories.** Reads and writes stay within the board's `repositories`,
  `workRepositories`, `epics.repository`, `dispatchRepo` and the publication
  issues, all repositories of this instance. A plan, issue, comment or run that
  names anything else is held, not followed.
* **Token.** One bot user's access token from `tokenEnv`, with the scopes
  `read:user`, `read:issue`, `write:issue`, `read:repository`,
  `write:repository` and `read:organization` ([scopes][fj-scopes], [route groups][fj-api-scopes]) and
  no admin, organization write or `all` scope. `read:organization` is for
  label resolution's `GET /orgs/{owner}`, which answers 403 without it even
  for a personal owner ([Live CI](#live-ci)). At the start of every preview or applying pass,
  `GET /user` must name `bot` with an id in `recorders`; otherwise nothing is
  written. Not the Actions automatic token: its user's id is negative, so
  it cannot be a recorder, and its comments don't wake workflows
  ([notifier_helper.go#L137-L150][fj-actions-user]).
* **Identities.** `operator` and `bot` stay logins, each resolved to its user
  id once a pass (bot through `GET /user`, operator through `GET /users/{login}`), and each id must be in `recorders`, or
  nothing the pass reads counts as theirs: a login can be renamed and
  registered again, an id cannot. Every trust decision compares ids.

Two instances are two configurations, crons, callers and tokens. A Forgejo
pass doesn't read a GitHub board or publish anything there, and vice versa.
Its usage and hold snapshots, where set, go only to an issue
of a private repository on its own instance.

### Capabilities by stage

Each verdict is `same` (forge-independent), `native` (the Forgejo mechanism
below, to be built) or `refused`: a Forgejo pass refuses a configuration that
sets a refused option, and what depends on a refused capability holds until a
reviewed mechanism replaces it.

The preview rejects every explicitly supplied refused option, even `false`,
an empty collection or a nested setting, with
`unsupported_capability: OPTION: REASON` from the contract, before token lookup.
It also temporarily rejects `usage.probe`. Leases and reruns
are accepted, and so is `sweep` ([below](#the-weekly-sweep)). Optional
spare-capacity revisits are built on the same stage 4 path
([below](#native-revisits)). Nothing activates a caller.

Stage 1 accepts broker-only `usage: {"url": "http://broker.internal/usage"}`;
GitHub still requires its publication repository and issue. It reuses the
GitHub pass's snapshot, grants, pacing and `usage:` rendering, but never its
snapshot fallback. With `usage.repository` and `usage.issue` (both or
neither), and with `holds`, the snapshots are published as the
[comments section](#comments-recorders-and-editors) says. Missing readings hold pools; failed reads
report failures, with grants still deciding when available. Without a broker,
there is no reading; that is never a reason to access GitHub. The Forgejo
transport and separate credential-free broker share the 500-request/15-minute
pass bound. The preview
is opt-in through a trusted config file, with no caller or adapter activation.

| Stage | Forgejo | Refused |
| --- | --- | --- |
| 1 Usage | Broker read unchanged; the snapshot is a new comment in a private repository (`GET /repos` `private`) | |
| 2 Follow pull requests | Nothing | All of it: fix, rebase, continuation and answer rounds, reviews, required checks and their reruns, merges and merge queues, `--fix-bounds` |
| 3 Epics | `epic` issues, children from relationship comments (below), plan and receipt comments, creating issues, Priority labels, closing, a planning run | Sub-issue APIs (none exist) |
| 4 Schedule | Candidates, Priority, holds from labels and [dependencies][fj-deps], WIP from complete run listings, pool pacing, plan claims, dispatch, one rerun, file-based leases, the [weekly sweep](#the-weekly-sweep) | Overlap waivers, the start breaker, `replanAfterDays`, `bodyPlans`, direction |
| 5 Status | Derived as on GitHub, round-tripped through `status/` labels | Close reasons |
| 6 Cost | Nothing | Publishing to a `data` branch |

PR follow-up is the largest gap: a Forgejo pass follows no pull request, and
every option of it (`follow`, `pr.*`, `state`) is refused, with `maintain`,
whose digest reads the operator's pull requests across GitHub, and
`sessions`, whose daily starts are built on GitHub only. Work whose run
opens a pull request must still hold its issue until a person merges or closes
it. GitHub names a pull request's closing issues; no such field was found in
Forgejo's pull request API, so stage 4 matches them itself (#522, below), and
an item whose match cannot be read is held, as an unreadable hold is today.

### Stage 4 in preview

A preview's stage 4 applies the GitHub pass's rules to what it reads of this
instance, in the same order, and prints the same lines: `hold wip|pools|budget: …`,
`candidates: N (…)`, `hold OWNER/REPO#N: why`, and `wip: no slot left; …`.
Without `revisit` it reads no plan, so where GitHub would print `start triage|implement …`, it
prints `would start OWNER/REPO#N pool=P` (or `held by --max-dispatch: would
start …`), choosing the pool from stage 1's snapshot.

* **Runs in flight.** The caller's `waiting`, `blocked` and `running` runs,
  listed twice by the dispatch adapter's
  [active inventory](#dispatch-and-runs) within its page cap. Each counts
  toward `wip`, and its title (`KIND OWNER/REPO#N (POOL)`, from the caller's
  `run-name`) holds that issue. A listing that fails, or is cut short, holds
  every new start and is a failure.
* **Candidates.** The open issues (with `membership`'s label, if any) of each
  board repository that is also a work repository, at most 4 pages of 50; a
  longer or shifting listing is an incomplete board, which starts nothing.
  Issues labelled `epic` or `question` are not work. A live epic's child
  ([below](#epics)) is a candidate whoever opened it, ranked first by its
  epic's Priority; any other issue only where its poster's id is the bot's or
  the operator's, and others are counted as opened by others. With `epics`
  set, a candidate's own newest parent comment is read before it starts: one
  naming an epic that is not live, or that does not list it back, holds it
  as `epic-not-live`.
* **Rank.** By the one `priority/` label, P0 first, unlabelled last, then age.
  Two `priority/` labels, or an unknown value, hold the issue.
* **Holds.** As on GitHub: `needs-human` and `needs-design`, `status/blocked`
  where `statusLabels` is set, and a run in flight, which hold before anything
  more is read; then open [dependencies][fj-deps] and a matching pull request.
  The dependency listing has no total, so it is read to an empty page, at
  most 4 pages of 50; more holds, a blocker the token cannot read counts as
  open, and a repository without dependencies enabled (404) has none. A read
  that fails holds the issue and is a failure.
* **Matching pull requests.** The open pull requests of the issue's
  repository (`GET /repos/{o}/{r}/pulls?state=open`, at most 4 pages of 50,
  read once a pass) whose poster's id is the bot's or the operator's, and whose
  body closes the issue as [`stacks_on`](job-plans.md#stacking) reads GitHub's:
  a closing keyword (`close`, `closes`, `closed`, `fix`, `fixes`, `fixed`,
  `resolve`, `resolves` or `resolved`, any case, with an optional colon), then
  `#N`, `OWNER/REPO#N` or the issue's URL on this instance. `Part of #N` does
  not match, and a visitor's pull request never holds an issue. A listing that
  fails or has more holds the issue too. Unlike GitHub's closing references,
  a pull request in another repository is not read.

An issue is keyed by its instance URL and `OWNER/REPO#N`, so two
configurations for two instances never share one, and every request goes to
the configuration's own instance.

### Recording and replay

`--record FILE` previews live, as without it, and saves the pass's reads to
FILE: the GitHub pass's replay fixture (`agent-board/pass-replay/v1`, its
clock and one request with its answer a line) with `"forge": "forgejo"` and
the canonical `instance` added. Every forge read and broker read is kept in
the order the pass made it, with its body and `X-Total-Count`, a 404 as
`{"status": 404}`, or a failure's message; a broker read by its endpoint
only, as on GitHub. Request headers, and so the token, are never kept, and a
recording makes no write: it is a preview, and refuses `--apply`.
A fixture keeps what the reads answered, such as the bot's `/user` record, so
look at it before committing it.

`--replay FILE` previews the recording at its clock with no client, broker
or credential variable: it reads only the file, and sends nothing. It runs
the same stages under the same request bound, so a stage built later is
recorded and replayed with no change here. The time bound is the replay's
own: a recording cut short by it does not replay. A fixture of another instance, or a GitHub
one, is refused before any read, and a GitHub pass refuses a Forgejo fixture.
Each read must be the next one recorded: a missing or different request
fails that read, every read after it, and the pass, as does a request
recorded but never read. A seeded recording (`--record` with `--replay`)
stays GitHub-only.

### Stage 4 apply

`--apply` is off by default. No deployment, token or caller is provisioned or
activated. Applying work requires the existing `leases: true` setting, with
one preprovisioned slot per WIP unit on the private caller's
`agent-board-leases` branch. Slots are `leases/0.json` through
`leases/(wip-1).json`, initially `{"free":"initial"}`. No lease means no start.

The concrete threat is duplicate work after a pass races or dies around a
dispatch. Stage 4 uses one existing claim/reservation protocol, in order:

1. Read the newest job-plan comment by a recorder id, unedited under the
   comment rules below. Validate its target, kind, runner and configured pool.
   No plan holds for a person in normal scheduling; only an enabled, due
   [revisit](#native-revisits) synthesizes a triage plan. Stacked
   plans are held because Forgejo stack resolution is not wired.
2. Admit a unique `run: 0` lease reservation, then `BoardOperation::Claim`.
3. Reread the thread and claim, membership, labels, dependencies, matching
   pull requests, WIP, leases and pool/budget pacing before the start POST.
4. Call the native dispatch adapter once, bind a confirmed id, then append
   `BoardOperation::Receipt` with the run link or refusal/ambiguity.

A 204, lost reply or unverifiable 201 is receipted and never retried. A claim
without a receipt is recovered read-only, even when WIP is full or pacing
holds. Exactly one matching run is bound and receipted as found; no match,
several matches, a missing reservation or an edited recorder record holds
for a person without another claim or POST. The reservation preserves the
chosen pool. Starts run serially, not concurrently.

`reruns: true` enables one rerun of a failed receipted run. The adapter checks
all jobs' attempts; stage 4 records run id and attempt 1 before POST. Attempt
2 or an existing rerun record holds, even after a lost rerun reply. Completed
runs release their leases; expired leases are reaped with the existing
ownership checks. Ambiguous unbound reservations are not released early.

Every attempted mutation is capped: starts/reruns by `--max-dispatch`, other
writes (lease operations, claims, receipts and cancellation) by `--max-writes`.
A start needs space for four normal writes before admission. A cap reached
after an unexpected failure never authorizes another write; recovery observes
what remains. All I/O shares the 500-request/15-minute pass bound.

To prevent two scheduled passes observing the same free capacity, an applying
Forgejo Actions pass lists its **own pass workflow's** active runs on the
configured instance, not GitHub. Actions `SERVER_URL` must match `board.url`;
`REPOSITORY` and `RUN_ID` identify its run (`FORGEJO_*`, with `GITHUB_*`
compatibility aliases). Another running pass holds stage 4. Outside Actions,
both caps are required and serialization against the schedule is not promised.
These bounded observations are not an atomic cross-workflow lock: deployments
must serialize pass invocations. Other refusals remain in force.

### Native issue intake

The concrete threats are treating a bot's prose as operator authorization and
starting the same ask twice after a crash. The single native plan/claim protocol
handles these; there is no second dispatcher or trailer-based authority.
`forgejoIntake` is absent/off by default. A dedicated Forgejo pass config can set:

```json
"forgejoIntake": {"state": ".state/forgejo-intake.json"}
```

It reuses `board.url`, `board.tokenEnv` and `board.intake.repositories`, including
bounded `owner/*` expansion. `operator` is the only operator login: the pass's
resolved id must match `board.intake.operatorId`, both operator and bot must be
pinned in `board.recorders`, and their ids must differ. A missing, present or
quoted Generated-by trailer changes no authority. No credentials belong in config.

The per-repository issue and comment feeds use the standalone reader's complete
bounded pagination and one-second since overlap, under the pass's shared
500-request/15-minute bound. A 401/404 or incomplete repository is isolated,
keeps its cursor and counts as a pass failure. Internal facts retain stable ids,
bodies and creation/update times; diagnostic lines never print bodies. New operator issues are only normal
candidates under existing author admission, not implement authorization. All other
discoveries are metadata unless an unedited operator comment addresses `/bot` or
`@BOT` using the existing `operatorComments` grammar: triage by default, research
when the addressed line says research or investigation.

Only open issues in both board and work repositories, satisfying membership,
normal author/candidate admission and holds, qualify. PR requests and targets
outside that intersection are rejected, with no upstream write or start. Targets
use the board's configured repository spelling after case-insensitive matching.
The bot appends an unedited job plan with the stable first-line marker
`<!-- agent-board-intake: COMMENT-ID -->`, the pinned issue id and source facts,
and source prose quoted as untrusted data. Pools come from `triagePools`, falling
back to `planPools`. A pending prior plan is never replaced by the next ask.
An existing bot source plan is reused, including after local state loss; foreign
markers provide no deduplication evidence. Edited, changed or conflicting records
hold rather than creating a replacement plan.

Plan creation consumes `--max-writes`. A repository cursor advances only when
every ask is durably planned or rejected as unsupported (an edited source, PR,
closed issue or ineligible board candidate); the saved cursor accounts for rejected
discoveries without authorizing work. Otherwise its old cursor remains. Pending
plans, unavailable pools and write caps produce structured holds; actual read or
planning errors count as pass failures. Durable plans are then ordinary native
stage 4 work, even when WIP, pools, budget or dispatch
caps defer their start. They use leases, admission, claims, receipts and read-only
ambiguous-start recovery. Before dispatch the source author, exact body and times,
issue id, target eligibility and plan are rechecked. A lost plan reply is found
by its marker, and a lost dispatch reply is never retried. The usual Forgejo
administrator/backdating and same-second edit limitations still apply.

`forgejoIntake.state` is a separate per-instance cursor file (instance plus
repository cursors), not the standalone intake file or the refused PR cache
`state`. Applying passes atomically replace it; serialize invocations and retain
the file between passes. Preview, recording and replay neither read nor mutate
this local state: they discover from the epoch, write nothing and dispatch
nothing. A large historical feed may exceed bounds and must be inspected before
deployment; a partial feed never advances a cursor.

PR fix routing, tracking-issue fanout, merges and deployment are unfinished.
Existing capability refusals remain. Caller configuration is also unfinished:
after #271's execution prerequisites, the proposed tracker-side follow-up is a
dedicated `cgwalters-forge/tracker` `.github/forgejo-pass.json` with
`forgejoIntake: {"state": ".state/forgejo-intake.json"}`, alongside that instance's
operator, recorder ids, intake selectors and provisioned native leases. Do not add
this to the existing GitHub `.github/pass.json`. No caller, token or live job is
activated here; this runner cannot file an issue in the caller repository.

### Native revisits

`revisit` is absent/off by default. After normal work, spare WIP capacity may
take at most `perPass` revisits (1–5), using `afterDays` and `heldAfterDays`
(1–90) and `pools`, falling back to `triagePools`. The shared weight/sample
rules draw at most three candidates per requested revisit, seeded by the
Actions pass id or injected pass clock. Native issue listings supply
`updated_at`; a missing or invalid time never becomes silence. Held issues
use the held interval and may be triaged despite human holds or dependencies,
but unreadable Priority, labels, dependencies or pull requests, an active run
or matching pull request still prevent a revisit. Revisit triage scope must
be `all` (`triage: true`).

With revisits configured, both preview and apply read plans to separate normal
work from revisits before spending capacity. A missing normal plan holds
without failing the pass. A revisit admission attempt keeps its per-pass
allowance and slot if a later bind or receipt write fails: that failure cannot
authorize another start.

The concrete record threat is an issue writer editing or impersonating a
prior plan/verdict to suppress or repeat work. The bounded native thread read
requires recorder ids and unedited recorder comments, as claims already do.
The newest recorder revisit request enforces its interval; a subsequent
unedited bot verdict plus unchanged input fingerprint holds it for up to 90
days. Foreign records cannot supply either fact. Pending, malformed or
ambiguously started plans hold rather than being replaced. No GitHub comment
or identity I/O is reused.

Preview reads these facts but writes nothing. Apply appends an unedited triage
plan carrying its fingerprint, then calls the existing stage 4
claim/admit/start/receipt/recovery path, including final rechecks, serialization,
WIP, leases, pacing and caps. Plan plus normal start needs five write slots;
an interrupted unclaimed plan waits for a person, and an ambiguous start is
never dispatched again. There is no new dispatch implementation, deployment,
secret or caller activation. PR follow-up remains refused. The
[weekly sweep](#the-weekly-sweep) requires `triage`, either scope; revisits
run only under the scope `all`.

### Labels and Status

Priority, Turn and Status are one label each in an exclusive scope:
`priority/P0`..`priority/P3`, `turn/…` and `status/todo`, `status/backlog`,
`status/blocked`, `status/in-progress`, `status/needs-human`, `status/done`.
The labels must exist, with `exclusive` set, before a pass writes: Forgejo
silently drops a name it does not know ([issue_label.go#L359-L368][fj-label-names]),
so a pass resolves names to ids from the repository's and its organization's
labels, refuses a missing or non-exclusive one, and never creates labels.
Adding a label to an exclusive scope removes the others in it
([RemoveDuplicateExclusiveIssueLabels][fj-exclusive]), but one path swallows
that removal's error, so every label write is read back: the write counts only
when the issue then has exactly the one label of its scope. Priority and Turn
read with two labels of their scope, none or an unknown value are incomplete,
as today. The API takes no If-Match and labels have no version: the pass reads
the issue's labels again just before a write and leaves one a person changed,
as stage 5 does with Status.

Status round-trips through its label when `board.statusLabels` is true:
the snapshot reads `status/…` as Status. No `status/` label is no Status,
which stage 5 makes Todo;
two, or an unknown value, is incomplete and keeps whatever is there. Stage 5
derives Status as the GitHub pass does, from the board's open issues, their
labels, the runs in flight (this pass's starts included) and the bot's and
operator's open closing pull requests, and, with a membership label, from its
closed issues updated in the last seven days, which are Done (an open board's
closed issues are off it). It writes each change with the label
write above, which reads it back, counted against `--max-status-changes` and
`--max-writes`; without `statusLabels` it prints one `off` line.
Blocked and Backlog stay a person's holds, which stage 5 never replaces, Done
included; `status/blocked` is the board's
Blocked, and the `blocked/<reason>` labels keep filling the Blocked list. Forgejo
has no close reason ([issue.go#L121][fj-close]), so a closed issue is Done and
nothing reads Cancelled from it; `triageClose` closes with a comment that says
the verdict. Closing an issue with open dependencies fails with 412
([issue.go#L939-L940][fj-close-412]) and is reported, not forced.

### Comments, recorders and editors

Forgejo's API names a comment's author but not who last edited it; the edit
history is only in the web UI ([content_history.go#L20-L29][fj-history]), and
any user with issue write access may edit anyone's comment
([issue_comment.go#L596][fj-edit]). So a comment counts as a record (a plan, a
dispatch claim, a receipt, a run or result marker, a snapshot) only where its
author's id is in `recorders` (for an operator plan, the operator's id) and its
`updated_at` equals its `created_at`: never edited, by anyone. A recorder's
comment edited since is held as edited by someone else, as GitHub's
`lastEditedBy` check holds a writer's plan edited by another. That check stops
an ordinary writer, not an administrator: a repository's admins and owners,
and site admins, may edit a comment and set its `updated_at` to any time since
the issue opened ([issue.go#L329-L346][fj-backdate], used by
[issue_comment.go#L611][fj-edit-backdate]). So a Forgejo board trusts its
repositories' admins and owners as it trusts the operator; provisioning keeps
those to the operator and the bot, which the pass cannot check. The times are
whole seconds, so an edit within the second the comment was made is not seen
either. [Live CI](#live-ci) logs whether a fresh comment's two times
differ; none did in the runs made when it was added. The pass
therefore never edits a record: where the GitHub pass edits in place (the
claim's outcome, the usage and hold snapshots, the planning request, the
sweep's applied comment and its list in the issue body), a Forgejo
pass appends a new comment and reads the newest valid one. The usage and hold
snapshots go to issues of repositories this instance's `GET /repos` says are
private, or the pass stops before stage 1; each is the bot's new comment,
with the GitHub pass's marker and rendering, posted only where it changed:
for holds by the GitHub pass's change rule, for usage when anything but its
times and the pace figures that move with the clock changed. Unlike the
GitHub pass, the hold snapshot is published even where stage 4 failed, and
never one write past `--max-writes`. `holds.needsYou`
lists the epics', items' and pass's asks; its reviews, proposals and digest
sources are off. A writer replaces a
plan by replying with another, not by editing it. Run and Result reads now
check both the author id and matching creation/update timestamps.
The issue body has the same problem, and an issue's `updated_at` moves with
every comment and label too, so an edit of its body cannot be told apart:
direction (`direction.*`), which needs its body last edited by the operator or
the bot, and `bodyPlans` are refused.

A comment deleted by someone with write access takes its record with it, as on
GitHub; recovery reads what remains.

### Epics

Forgejo has no sub-issues or projects ([api.go][fj-api]). An epic is a live
one when it is an open issue labelled `epic` in `epics.repository` (or, with
`inWorkRepositories`, in a work repository) and the newest `epic` label event
in its whole [timeline][fj-timeline] added the label, by the operator's or the
bot's id. The timeline is read to its end, at most 10 pages of 50 events
(comments count too); a longer one makes the epic unreadable rather than
fall back to an older event. Forgejo lists every issue for a label name a
repository does not have, so each listed epic must carry the label.

Its children are the epic's own relationship comments: the bot's newest
comment whose first line is `<!-- agent-board-epic-children: N -->`, `N`
the epic's own number, followed by a line holding a JSON list of
`OWNER/REPO#N` in the work repositories, at most 50. It is appended with each
change, never edited. Each child carries a back-reference in its own newest
bot comment, `<!-- agent-board-epic-parent: OWNER/REPO#N -->`, and a child
counts only where both sides agree, so a person cannot attach work to an
epic by editing one issue. An edited relationship comment, as any edited
record, makes the epic unreadable rather than fall back to an older one.
Each child costs two reads a pass (its issue and its comments). Forgejo's
dependency links ([`/dependencies`, `/blocks`][fj-deps]) keep their meaning,
blocking, and are never used as parentage.

Stage 3 then applies the GitHub pass's [epic rules](pass/epics.md#epic-planning-and-recovery)
to each live epic of `epics.repository`, in Priority order: the newest
accepted `agent-board/epic-plan/v1` is applied once, an apply cut short is
recovered from its receipts, and at most one due epic a pass is planned. The
operator and the bot are the plan writers, decided by id. The bot's planning
request is a triage job plan it posts on the epic, which is claimed and
started by stage 4's [claim and start path](#stage-4-apply) (leases, caps and
recovery included); the dispatch adapter accepts `epics.repository` for it.
These parts of the GitHub stage are left out: a planning request that got no
plan holds the epic for a person (`epic-unplanned`) rather than being retried
after six hours, a stale plan holds for a person rather than asking for a
new one, and an epic whose children are all closed is closed (with
`epics.close`, a comment then the state change, no close reason) or held for
the operator, without the question label or a board Why.

A plan is applied under the existing bounds: the work repositories, the
`priority/P0`..`priority/P3` options, `epics.maxAppliesPerPass`, and the
writes counted against `--max-writes`. Forgejo has a native mechanism only
for creating, linking, setting Priority and closing, so a plan with any other
action (`attach_sub_issue`, `rescope_sub_issue`, `close_epic`, a create with
`blocked_by` or `stacks_on`, or a new issue labelled in the `priority/`,
`turn/` or `status/` scope) is refused whole, before its claim, and held for
the operator; no part of it is applied. Applying claims the plan, reads the
epic again (still live, the plan unchanged, valid against the children now),
and then for each action:

* **create**: `POST /repos/{o}/{r}/issues` with the plan's labels and the
  board's membership label, read back; then a receipt naming the new issue;
* **link**: the child's parent comment, then the epic's new children
  comment, each read back;
* **Priority**: one `priority/` label write, read back ([labels](#labels-and-status)),
  for a new issue its plan's `set_priority` or `priority/P3`;
* **close**: the reason as a comment, then `PATCH` the state to closed,
  each read back; a child closed already is satisfied, as on GitHub.

A new issue's job plan is a further bot comment on it. A write that fails
stops the apply; its final receipt says `stopped` and what was confirmed.
A create whose reply is lost or cannot be read back is ambiguous: nothing
names the issue, so recovery cannot prove it and holds the epic for a
person, and the create is never sent again.

### The weekly sweep

The [weekly sweep](pass/weekly-sweep.md#the-weekly-sweep) runs on a Forgejo board with
the same `sweep` settings, the same week, due time, list order, verdicts,
spare-capacity pacing and lines. Only its records are different. On GitHub
the pass trusts the sweep issue's body because its last editor is the bot,
and it trusts its own applied comment because the bot edited it last.
Forgejo shows neither who last edited a body nor who edited a comment
([above](#comments-recorders-and-editors)). So on Forgejo the issue body is
only for people to read, and every record is an unedited bot comment,
appended, never edited:

* **Finding it.** The sweep issue is the newest issue in `sweep.repository`
  posted by the bot's id whose body starts with
  `<!-- agent-board-sweep v1 -->`. The pass looks first among the open
  issues (`created_by` the bot), then among all issues updated since this
  week's due time. Each listing is read whole, every page of 50 matching one
  `X-Total-Count`, so an open sweep filed weeks ago is found behind any
  number of newer bot issues. The two listings together may read at most
  half of the requests the pass has left when the first begins, and they
  stop at the pass's time bound. Every pass with `sweep` set reads the open
  listing whole, so its cost grows with the open bot issues there, a page
  for each 50. A listing that is cut short, fails, or whose first
  page counts more pages than that is a `sweep error:`, and then no sweep is
  filed or started. With the pass's 500 requests, that is room for about
  10,000 open bot issues in `sweep.repository`, fewer where earlier stages
  spent more; past that the sweep errs on every pass until there are fewer. Stage 4 leaves the issue out of its candidates.
* **The list.** The pass files the issue with `create_issue` (no labels,
  never sent again) and then appends the list record:
  `<!-- agent-board-sweep-list: N -->`, where `N` is the issue's own number,
  followed by the `agent-board-sweep` block (`{"schema": "agent-board/sweep/v1",
  "due": T, "issues": […]}`). Only the bot's earliest such comment counts. It
  comes before the run's dispatch, so a run posting as the bot cannot replace
  it. The issue's server-set `created_at` decides whether this week's sweep
  was filed, so at most one is filed in each week. The pass files only with
  the requests left for both writes, so an issue is not left without its
  record for want of them. The list's `due` is
  informational; the server-set creation time decides the week. If the create's reply is
  lost, or the pass stops before the record, the next pass finds an open
  sweep with no list. That sweep is stuck: nothing is filed again, and
  nothing is guessed.
* **Its run.** The bot posts a triage job plan on the sweep issue, then
  claims and starts it through [stage 4's path](#stage-4-apply) with its
  leases, caps, final recheck and recovery. The run starts only after
  stage 4's own starts, and only with a slot free, every `triagePools` pool
  under its pace and the budget not reached. A claim with no receipt is
  recovered and never started again. An unclaimed plan is reused only if it
  is the issue's only plan fence, posted by the bot with the sweep intro and
  the exact sweep brief, a triage kind, hosted runner and a `triagePools`
  pool, with no recorder's dispatch claim or receipt on the issue. Otherwise
  a person dispatches it. Only recorders' comments count here, as they do
  for claims and plans: a marker or plan fence from anyone else neither
  blocks a start nor proves one. Reuse checks slots and pools again, without
  another plan; a run cannot post a plan to start another run itself. A
  claim and receipt the bot deleted leave no trace on Forgejo, so a run that
  deleted its own would be started again, within the same slots, pools,
  budget hold and `--max-dispatch`.
* **The reply.** Once the run is no longer in flight, the reply is the
  bot's newest comment after the dispatch claim that holds the
  `agent-board-sweep-verdicts` block.
* **Applying.** The pass claims the reply as a plan:
  `<!-- agent-board-sweep-apply: REPLY-ID@CREATED -->`, under the
  [claim rules](#claims-and-recovery). Then it makes each `attach` with
  stage 3's relationship comments: first the child's parent comment, then
  the epic's new children comment, each read back. Only an open issue whose
  newest parent comment names no epic is attached, and only to a live epic
  that lists fewer than 50 children. An issue whose comment names another
  epic is left with that conflict. One whose comment names this epic but is
  not listed back gets only the epic's comment. After that, one receipt
  holds the `agent-board-sweep-applied` block
  (`{"schema": "agent-board/sweep-applied/v1", "reply": ID, "outcome":
  "applied|recovered", "attached": […], "left": N}`), followed by the sweep
  issue's `needs-human` label if anything is left, or its close if nothing
  is.
  A later pass reads the claim's receipt. It then adds the label or close
  where a pass stopped before it, and otherwise waits for the operator.
  Receipt lines summarise long reasons/questions on one line each, with
  backticks and line breaks replaced, so no text from the reply can open a
  fence; the reply keeps the full text. An oversized receipt leaves
  `attached` empty and adds `attached_count`.
  An issue or epic whose records the shared validation refuses is left for
  the operator, not attached: missing, permission-denied, a closed epic, an
  edited recorder comment, a pull request or another issue where the issue
  was asked for, a comment listed twice, or an epic's children comment that
  cannot be read. A refused read is made once more first, so a comment
  posted between the issue's read and its thread's (which the comment count
  refuses) does not leave the item. Where a request itself failed (the transport, or the
  pass's request or time budget), the apply stops before its first write,
  with the cause in its error line, and a later pass retries it. Non-attach
  verdicts need no issue thread read.
* **Recovery.** A claim with no receipt is an apply that was cut short. The
  pass reads the claimed reply again and checks each attach against both
  issues as they are now. An attach with both sides is done. One where only
  the child's side is there gets the epic's comment. One with neither side
  is listed for the operator and is never sent again. The pass then writes
  the receipt (`recovered`) and the label or close.

`done` and `obsolete` verdicts and questions are listed for the operator,
and the pass closes no listed issue. Before applying, the pass reads again
whether each listed issue's repository is public, as on GitHub. It never
calls a sub-issue API and never falls back to GitHub. On Forgejo a
repository counts as public only where `GET /repos/{o}/{r}` shows
`private: false` and `internal: false` and its owner's `visibility` is
`public`. Otherwise, including when a field is missing, its issues are not
copied into the sweep issue.

Anything the pass cannot use leaves the sweep stuck: an edited record by a
recorder (which makes the whole thread unreadable), a missing list, a list
naming another issue, a plan or claim that cannot be read, no reply, or
verdicts that cannot be read. A stuck sweep gets the `needs-human` label,
one write that is added and read back beside the issue's other labels
(`BoardOperation::Label` takes `needs-human` as its own scope). A sweep issue
requires the `needs-human` label to already exist in `sweep.repository`; the
pass never creates labels. A sweep issue
outside `board.repositories` may have neither the membership label nor the
board's other rules. Its writes therefore go through stage 3's writer, which
reaches the work repositories' open issues.

The run posts as the bot, so its comments carry the bot's trust, as a
planning run's do on an epic. GitHub tells the pass's applied comment from
the run's by who edited it last. Forgejo cannot, so the protection here is
order. The list comes before the dispatch. A claim counts only as the
earliest one, so a claim the run forged makes the pass's own claim fail.
The next pass then reads the forged claim as an apply that was cut short,
which sends no new attach. A run that forged a claim together with its
receipt could still settle its own sweep, which is no more than its verdicts
already decide.

Each step's writes are checked against `--max-writes` before any of them is
made: the list record's two (create and record), the run's plan with
stage 4's start writes, and an apply's three (claim, receipt, label or close)
plus two for each attach. A preview writes nothing.

### Claims and recovery

The job-plan claim is unchanged in shape: before dispatch, the bot appends
`<!-- agent-board-dispatch: COMMENT-ID@TIME -->`, reads the comments again and
dispatches only if the plan is unchanged, unedited and no earlier valid record
names it. The run link or refusal is a second comment, never an edit of the
first. A pass that died between the two leaves a claim with no outcome: the
next pass looks for its run (below) and records it if found, and holds the
plan for a person if not; it never dispatches it again. An epic's planning
request is recovered the same way. An epic plan's claim is
`<!-- agent-board-epic-apply: COMMENT-ID@TIME -->` and its receipts further
comments, each with the whole `agent-board-epic-apply` detail of
[epic plans](epic-plans.md#apply): one after each new issue is created and one
when the apply ends. The claim's newest receipt by its author is its state,
as GitHub's one receipt, edited in place, would be. Epic receipts are
recovered as on GitHub, from the identities they confirmed and the issues as
read now, and a proved apply gets one more receipt saying `recovered`.

### Dispatch and runs

The caller is a Forgejo Actions workflow in `dispatchRepo` on the same
instance. A start is `POST /repos/{caller}/actions/workflows/{workflow}/dispatches`
with `{"ref", "inputs", "return_run_info": true}` ([workflow.go#L8-L18][fj-dispatch-body])
and the same string inputs as on GitHub: `task`, `repo`, `item`, `kind`,
`pool` and, for a stacked plan, `base` ([dispatch](dispatch.md#the-request)).
With `return_run_info`, Forgejo answers 201 with the run's `id`, `run_number`
and job names ([action.go#L862-L872][fj-dispatch-answer]). Forgejo has
created the run before it chooses between that and a bare 204, so a 204, or a
201 without an id, is a start with no handle: ambiguous, like a lost response,
never a refusal that would let the plan be dispatched again.

A 201 is not proof of the right start either: Forgejo creates the run even
when the workflow has no `workflow_dispatch` trigger, and drops inputs it does
not declare ([workflows.go#L100-L160][fj-dispatch-inputs]). So the pass reads
the new run (`GET …/actions/runs/{id}`) right after, and it is the start only
where its `trigger_user` is the bot's id, its `workflow_id` is the caller's
workflow, and its `event_payload`'s `inputs`, which hold only the inputs the
workflow declared, agree with those sent: each one sent non-empty is there with
its value. Forgejo fills an input sent empty or not sent with its declared
default, or drops it ([workflows.go#L55-L76][fj-dispatch-defaults]), so those
may be absent or anything; the run's title, below, still has to carry the pool
sent. Forgejo evaluates `run-name` when it
creates the run ([workflows.go#L251-L266][fj-run-name]), so the caller's
`run-name` is `KIND OWNER/REPO#N (POOL)` from its inputs, as on GitHub, for the
listings below; the title alone proves nothing, as anyone who may dispatch the
caller can choose it. A mismatch is recorded as a start that went wrong, the
run is cancelled (`POST …/runs/{id}/cancel`) and the item held for a person.

Runs in flight are the caller's runs with status `waiting`, `blocked` or
`running` (`unknown` is unreadable; [status.go#L17-L37][fj-status]), listed by
`workflow_id` and `status` ([action.go#L941-L969][fj-runs]). Pages hold at most
50 and the total is the body's `total_count`, not a header, so each status is
read whole, page by page to that total, then once more, as the GitHub
admission reads twice; a listing whose total moves, that does not fit 10 pages
a status, or that fails is unreadable and holds new starts. `waiting` is a job
queued for a runner, not yet on one: `actions/tasks` lists only picked-up jobs
and must not be used for WIP. `blocked` also covers a run waiting on
approval (`need_approval`), which holds a slot like any other.

A rerun is `POST …/actions/runs/{id}/rerun` ([rerun.go][fj-rerun]): it reuses
the run's id and resets it to `waiting`, and each job's `attempt` grows by
one; the run has no attempt of its own ([run.go#L284-L298][fj-rerun-run]). The
one rerun a failed run gets is therefore recorded as a comment naming the run
and the attempt seen in `…/runs/{id}/jobs`, and a run whose jobs already show
attempt 2 is never rerun again. A run still running refuses a rerun with 400.

An ambiguous POST (a timeout, a 5xx, a dropped connection, a start with no
handle) is recorded as ambiguous and never retried, as on GitHub. The next pass
lists the caller's runs titled for the item and created after the claim, and
checks each as above; exactly one that passes is recorded as found, and none
or several hold the plan for a person.

### Admission and release

Forgejo has no API that moves a git ref against an expected value: `git/refs`
is read-only and creating a branch fails only when it exists
([api.go#L1080-L1081][fj-refs], [branch.go#L253-L256][fj-branch]). The leases
are instead one file a slot, `leases/SLOT.json`, on a branch of the private
`dispatchRepo`, written through the contents API with the blob `sha` read
before: a stale `sha` is refused with 409, and an existing path refuses a
create with 422 ([update.go#L298-L321][fj-contents-sha], [update.go#L388-L391][fj-contents-create]).
The blob check alone is not CAS. In this pinned version `ChangeRepoFiles`
clones the old branch, checks its blob SHA, creates a commit with that snapshot
as parent, then [`TemporaryUploadRepository.Push`][fj-contents-push] performs a
**non-forced Git push**. The ref update decides the atomic winner: sibling
commits cannot both fast-forward the branch. A writer cloning after replacement
instead fails its blob check. The adapter supplies only `branch`, `sha`,
`content` and `message`: no `last_commit_id`, `new_branch` or force flag that
could change that argument. Refuse deployments without these guarantees;
never substitute an unguarded PATCH followed by read-back.
So of two admits racing for one slot exactly one writes it. A branch that moved
between the read and the commit fails as 500 ([file.go#L775-L781][fj-contents-errors]):
that is ambiguous, and the admit reads the slot again rather than assume either
outcome. Release and reap write the slot back to free with the `sha` they
read, so a stale reap cannot free a lease taken since. The `sha` names content,
not a version, so every lease body is unique: it names its run, claim and
`taken_at`, and a free slot names the run it freed. A lease's content then
never comes back for a slow writer to match; a free slot's may, which is
harmless, as a stale admit that read it free finds it still free. The rest of the
[lease rules](pass/leases.md#leases) carry over: never delete, one lease a run, expiry
after 24 hours, a run that cannot be read keeps its lease until expiry, and the
send-boundary reservation with `run: 0` bound by the confirmed run id.
The library requires preprovisioned free slots and refuses missing ones; it
never creates a branch or deletes a slot. Unknown write outcomes hold without
retry, rather than treating read-back as proof of winning ownership. Race and
expiry tests use an offline conditional-write model; [Live CI](#live-ci) races
two admits on the container.

### The caller

agentic-job now has a Forgejo Actions caller example at
[`workflow/forgejo/dispatch.yml`](https://github.com/cgwalters-forge/agentic-job/blob/main/workflow/forgejo/dispatch.yml).
It declares the six inputs and matching `run-name`, uses caller-provided
runner labels and bounds, refuses an unsuitable sandbox host, and then
**unconditionally stops** before the unwired session. Session, check and apply
integration remains unresolved (#271; agentic-job#2399 delivered the skeleton
and is closed); this is not an activated
caller or proof of an agent sandbox. Its separate `apply --forge forgejo`
and disposable-service CI do not supply that integration either.

Before any Forgejo dispatch is enabled, these are needed, and none is in this
repository:

1. A caller workflow on Forgejo Actions taking the inputs above, with the
   `run-name` above, runner labels from its own configuration, and no
   `concurrency` group shared by its runs: Forgejo queues a group's runs one
   behind another ([workflows.go#L268-L302][fj-concurrency]), so with a fixed
   group every run but one would sit `waiting`, holding a slot without running.
   A group keyed by item,
   with `cancel-in-progress: false`, is allowed.
2. Its collect, check and apply jobs, with apply's token on a separate machine
   the agent cannot reach, and fork pushes separate from upstream writes
   (agentic-job#2130, tracker#766).
3. The agent sandbox on a Forgejo host runner (see below), and a registered,
   disposable runner for CI.
4. A bot user and its scoped token, the `recorders` ids, the exclusive labels
   and the private lease and publication repositories, provisioned by the
   operator, with admin and owner rights on the board's repositories kept to
   the operator and the bot. A run does not provision them.

#### Remaining integration contract

The proposed engineering choice for #271, pending the operator's acceptance of
its caller forge and transport, is to retain agentic-job's existing
policy → agent → collect/check → apply boundary, not add another output
publisher to agent-board. This is an implementation handoff, **not a claim
that the caller works or permission to provision credentials**. The evidence
below was read at agentic-job commit
[`cfd9512`](https://github.com/cgwalters-forge/agentic-job/tree/cfd9512712386acf11166766ee37c7972cde1881)
on 14 November 2026. Caller integration belongs in that repository's
`workflow/forgejo/dispatch.yml`; no open Forgejo caller PR was found there.

The concrete threat is a prompt-injected agent substituting its own policy,
checked output or credentials for the trusted caller's. Keep one checked
handoff, with these requirements:

* Policy, bounds, binary and configuration come from one pinned trusted caller
  revision, never from the target checkout or a proposal artifact. Task text and
  all six dispatch inputs remain data. Check runs on a fresh machine, executes
  no target code, and applies the existing profile, path, size and output-count
  limits. Agent-board's own `output check` and `output apply` stay unsupported.
* Carry proposal bytes by an exact upload id and SHA-256 digest, associated with
  the configured instance, caller repository, run and job attempt. Check owns
  the checked upload's id and digest; apply accepts only that release from its
  own successful check. A name such as `latest`, a digest supplied inside the
  proposal, or a green run title proves neither provenance nor acceptance.
  Missing attempt association, ambiguous uploads, digest mismatch and stale
  reruns refuse. Port the existing
  [GitHub handoff](https://github.com/cgwalters-forge/agentic-job/blob/cfd9512712386acf11166766ee37c7972cde1881/.github/workflows/check.yml),
  but prove Forgejo's artifact API and runner transport separately; GitHub's
  artifact actions and digest/attempt semantics are not Forgejo evidence.
* Apply runs on another fresh machine with the protected bot credential, never
  merely a later step on the agent's machine. It executes only pinned trusted
  code, revalidates the checked bytes and target head under the caller's bounds,
  and retains apply idempotency. A target is allowed only if pinned policy and
  the dispatched item permit it; the proposal cannot widen that set. Its token
  reaches only this instance; fork pushes and upstream publication retain their
  existing separate permissions.
  No new token scope, cross-instance publication or upstream write is authorized.

Use a disposable, managed **host** runner for the first integration, with
agentic-job's existing setup and `sandbox check`; do not weaken the skeleton's
container refusal or implement a new sandbox here. Labels alone are not proof
of isolation. The current
[runner model](https://github.com/cgwalters-forge/agentic-job/blob/cfd9512712386acf11166766ee37c7972cde1881/docs/sandbox.md)
puts the agent and `run` under the same uid. An environment filter, another
process or a later cleanup step cannot hide a credential from that agent.
That includes the job's own Forgejo token and the runner's registration: prove
on the pinned Forgejo version that the agent job's token cannot write
`dispatchRepo` (the caller workflow, its pin and the lease branch), or use a
token-less or separate-repository structure, and give each agent job a
registration destroyed after that job, with labels and registrations disjoint
from check's and apply's runners. A refusal test covers each.

Inference endpoints come only from runtime deployment configuration. Forgejo
must not impersonate a GitHub OIDC caller, use `plain` registration to skip
identity, or put a provider key or broker lifecycle token on the agent host.
Use the credentialless endpoint and off-agent lifecycle work already owned by
[agentic-job#2999](https://github.com/cgwalters-forge/agentic-job/issues/2999),
and retain the fail-closed readiness gate owned by
[agentic-job#3000](https://github.com/cgwalters-forge/agentic-job/issues/3000).
Both were open at the revision above. Neither a Forgejo registration identity
nor its broker admission is delivered by this contract; an unadmitted identity
must refuse, not fall back. Credential provisioning remains tracker#766.

Once that acceptance is recorded on #271, deliver the caller work in order:
first prove the bounded artifact handoff offline and against a disposable
Forgejo service; then wire policy, the session and independent check without
an apply credential; finally wire protected apply, still disabled in deployed
callers. Each slice must include positive controls and refusals for
substituted policy, another instance/run/attempt, missing or duplicate uploads,
changed bytes, a target outside that set, failed check, unavailable readiness
and changed target head. Use the caller's existing artifact and checker limits;
do not introduce an unbounded download or retry loop. A missing Forgejo API
guarantee blocks that slice rather than weakening the handoff.

This leaves the separately approved [caller smoke](#live-ci) and activation
outstanding. Disposable API CI is not that smoke. No production pass config,
runner registration, broker admission, secret or deployment changes here.

### Live CI

Two proofs, kept apart (#515):

* **API proof, in CI.** CI's `forgejo` job runs
  [`forgejo_live.rs`](../crates/agent-board/tests/forgejo_live.rs) against a
  Forgejo v17.0.1 service container pinned by digest, in a job with only
  `contents: read`, no repository secret and no persisted credentials, as
  agentic-job#2109 runs one. The test makes the admin (also the operator),
  the bot and their tokens with the server's CLI at run time, with passwords
  nobody keeps; nothing leaves the job. It provisions the work repository
  with the exclusive labels, a private caller with the lease branch and its
   free slots, and a private publication repository with usage and holds
   issues. Its caller is an inert
  workflow: `workflow_dispatch` with the six inputs and the `run-name`
  above, and one job that prints them, waits ten seconds and fails when its
  task is `fail`. A second workflow has no `workflow_dispatch`. A Forgejo
  Runner v13.2.1 container (`host` label, for the caller only) is registered
  through the API once the first start has been seen `waiting`.
  `cargo test` skips it (`#[ignore]`, and it needs `AGENT_BOARD_TEST_FORGEJO`).

    It proves, against the real server: label (exclusive scope replacement),
    comment, claim, receipt and state round trips through `Forge::board_write`
    and `plan_claim`; `agent-board pass` preview, then `--apply --max-dispatch 1`,
    starting the planned issue with a 201 that the adapter confirms by reading
    the run back, binding its lease and receipting it; the run listed
    `waiting`, then `running`, then ended (`failure`); a second pass starting
    nothing while it is in flight; one rerun, receipted with attempt 1, after
    which the jobs show attempt 2 on the same run id, and no second rerun; the
    ended run's lease released; a start on the workflow
    without `workflow_dispatch`, which Forgejo answers with 201 and a run
    without the inputs, recorded as ambiguous, cancelled and never sent again;
    and two concurrent admits on one slot, of which exactly one wins. It also
    logs how many of 24 fresh comments have `created_at` differing from
    `updated_at`, without failing on it: a differing pair makes a record read
    as edited, which holds rather than trusts. None did in the runs made when
    it was added.

    Then stage 3 (#544), with `epics.repository` a fourth repository, whose
    `epic` label the operator makes and adds, so its timeline names the
    operator's id. Two fixture children of the work repository, each with a
    job plan, are related on both sides by bot comments; the second is blocked
    by an open issue. The operator posts an unedited epic plan: a create with
    an implement job plan, its `set_priority`, and the close of the first
    child. The preview names the apply and changes nothing in the fixture
    repositories (each issue's state, labels and comment count, and the
    caller's runs). With `--max-dispatch 0`, `--max-writes` one short of the
    plan's ten writes holds it whole, unclaimed; the full ten apply it. The
    test reads back the bot's new issue, its `priority/P1` label, its parent
    comment and job plan, the epic's children comment, the closed child with
    its reason, and the bot's claim with its two receipts (`claimed` naming
    the create, then `applied`). A second pass writes nothing, and stage 4
    holds the new issue, an agreeing child, only by the dispatch cap. A second
    plan's close of the blocked child gets Forgejo's 412 after its reason
    comment: the apply stops with the create confirmed. The next pass holds
    it as not proved and writes nothing; once the operator closes the blocker
    and the child, a pass records `recovered` with one write and creates
    nothing, and the pass after it writes nothing.

    An isolated membership-labelled fixture then opts into `statusLabels` and
    private usage/holds publication, with dispatch capped at zero. Preview
    changes nothing. A low `--max-status-changes` refuses both derived changes;
    successive `--max-writes 1` applies publish usage, derive and read back Todo
    and Done, then publish holds. A person's Blocked and closed Backlog stay
    unchanged. The census compares every fixture issue's state, labels and
    comment count and all caller runs after each pass, not only the targets.
    Snapshot comments read back with the bot's id, valid equal creation/update
    times and the expected markers. A controlled broker reading proves an
    unchanged pass posts nothing; a changed reading appends usage while leaving
    both old comments intact. Either publication option targeting the existing
    public work repository is refused before stage 1 without mutation.

    Three things only the live server showed. v17.0.1 serializes a dispatched
    run's `event` as `""` (`HookEventType.Event()` has no case for
    `workflow_dispatch`); only `trigger_event` names it. The adapter had
    required `event` to name it too, so every real start was cancelled as a
    wrong run; it now accepts `""` or `workflow_dispatch` there. And
    label resolution's `GET /orgs/{owner}` needs `read:organization`, now in
    the token's scopes above. And v17.0.1 answers a timeline page past its end
    with `null`, not `[]`, and an `X-Total-Count` of that page alone, so every
    epic read as unreadable; the timeline read now takes `null` as its end.

    It proves nothing about agents, the real caller or a
    pass inside Forgejo Actions (it runs as a local pass, with both caps), and
    nothing about other Forgejo or runner versions. Of stage 3 it leaves out
    the planning run, closing a finished epic, the sweep and every refusal:
    a lost or ambiguous create, edited or foreign records, unsupported
    actions and plans cut short at a chosen write are proved offline, against
    fakes, rather than by timing races here. Status relabelling races, duplicate
    labels, edited/foreign snapshots, lost writes and readback mismatches also
    stay offline; no timestamp, recorder, privacy or readback check is relaxed.

* **Caller smoke, separately approved.** One no-mutation research run through
  the real caller above, once it exists, on an isolated instance and
  repositories, checking the receipt, run accounting and that check and apply
  wrote nothing. Not in CI, and not production activation.

### I/O

The write side extends today's sync `Transport` (ureq) with the other methods,
under the read side's request budget and the pass's 500 requests and 15
minutes. It does not wait for, or take part in, the async migration of the
GitHub reads ([architecture](architecture.md#async-forge-io)).

[fj-tag]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6
[fj-api]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/routers/api/v1/api.go
[fj-api-scopes]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/routers/api/v1/api.go#L293-L300
[fj-scopes]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/models/auth/access_token_scope.go#L56-L84
[fj-actions-user]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/services/actions/notifier_helper.go#L137-L150
[fj-labels-filter]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/routers/api/v1/repo/issue.go#L448-L461
[fj-label-names]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/routers/api/v1/repo/issue_label.go#L359-L368
[fj-exclusive]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/models/issues/issue_label.go#L66-L110
[fj-close]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/modules/structs/issue.go#L121
[fj-close-412]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/routers/api/v1/repo/issue.go#L939-L940
[fj-history]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/models/issues/content_history.go#L20-L29
[fj-edit]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/routers/api/v1/repo/issue_comment.go#L596
[fj-backdate]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/services/issue/issue.go#L329-L346
[fj-edit-backdate]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/routers/api/v1/repo/issue_comment.go#L611
[fj-timeline]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/routers/api/v1/api.go#L1183
[fj-deps]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/routers/api/v1/api.go#L1223-L1230
[fj-dispatch-body]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/modules/structs/workflow.go#L8-L18
[fj-dispatch-answer]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/routers/api/v1/repo/action.go#L862-L872
[fj-dispatch-inputs]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/services/actions/workflows.go#L100-L160
[fj-dispatch-defaults]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/services/actions/workflows.go#L55-L76
[fj-run-name]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/services/actions/workflows.go#L251-L266
[fj-concurrency]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/services/actions/workflows.go#L268-L302
[fj-status]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/models/actions/status.go#L17-L37
[fj-runs]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/routers/api/v1/repo/action.go#L941-L969
[fj-rerun]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/services/actions/rerun.go#L54-L63
[fj-rerun-run]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/models/actions/run.go#L284-L298
[fj-refs]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/routers/api/v1/api.go#L1080-L1081
[fj-branch]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/routers/api/v1/repo/branch.go#L253-L256
[fj-contents-sha]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/services/repository/files/update.go#L298-L321
[fj-contents-create]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/services/repository/files/update.go#L388-L391
[fj-contents-errors]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/routers/api/v1/repo/file.go#L775-L781
[fj-contents-push]: https://codeberg.org/forgejo/forgejo/src/commit/363f3dc30beef902b187af5a5244ff7af44901e6/services/repository/files/temp_repo.go

## GitLab

Reads only, the first slice of [#294](https://github.com/cgwalters-forge/agent-board/issues/294):
`--board-config agent-board.json` (trusted, default branch) makes the board the
issues of some GitLab projects, exactly as for Forgejo. It is read by
`snapshot create`, `project view`, `item list`, `item view` and
`reconcile plan`; every other command, the pass and intake included, is
refused, and the backend has no write path at all.

```json
{
  "board": {
    "forge": "gitlab",
    "url": "https://gitlab.example/",
    "tokenEnv": "GITLAB_TOKEN",
    "repositories": ["group/subgroup/project"],
    "membership": {"label": "agent-board"},
    "recorders": [1234]
  }
}
```

`url` defaults to `https://gitlab.com/` and is otherwise held to the same
canonical HTTP(S) rules as Forgejo's, with the same plain-HTTP warning; item
identities keep only the host name. `repositories` are project paths
`NAMESPACE/PROJECT`, where the namespace may be a chain of subgroups; only
unreserved path characters are admitted, and the `/` separators are sent
percent-encoded as `%2F`, which GitLab's API requires (the URL parser
preserves `%2F` through a parse, so request URLs are built as whole strings
rather than relative joins). The token is sent as a `PRIVATE-TOKEN` header
from `tokenEnv`
(never the GitHub token variables) and only to URLs under the configured
instance's `/api/v4/` root, with redirects refused.

`membership` is `{"label": NAME}` (open and closed issues with that label) or
`"open"` (every open issue; GitLab spells the state `opened`, which the
snapshot normalizes to `open`). Labels and notes mean what they mean on
Forgejo: one `priority/P0`..`priority/P3` label and one `turn/...` label,
`blocked/<reason>` labels for the Blocked list, and `board.statusLabels: true`
to opt into the six [Status labels](#labels-and-status) (otherwise
`status_field_absent`). Zero, two or an unknown value leaves the item's
fields incomplete and `reconcile plan` says why.

Run and Result come from the newest note by a `recorders` user id whose first
line is `<!-- agent-board-run: URL -->` or
`<!-- agent-board-result: URL -->`; with no recorders, notes are not read.
GitLab's project issues API lists issues only, never merge requests, and the
reader proves it per item through the issue's `web_url` ending
`/-/issues/IID` or, on newer projects that serve issues as work items,
`/-/work_items/IID` (the same iid namespace); `references.full` still
cross-checks the project and number. The note listing is paginated
(`per_page=50`) and includes
GitLab's system notes; the user notes among them must match the issue's
`user_notes_count`, or the item is marked incomplete rather than trusting a
thread that changed mid-read. A recorder marker must be unedited
(`created_at` equal to `updated_at`); an edited marker holds the item rather
than falling back to an older record. Coverage is complete only when every
page of a listing reported one `X-Total` equal to the items read, and the
whole snapshot stays inside the shared request budget. Close reasons are
null; GitLab records none on issues.
