# Release train

> This text is LLM generated.

`agent-board release-train --config FILE [--cache FILE] [--apply]` runs one pass of a release
train: it cuts a release of one Rust repository and then moves the pins of the
repositories that use it, one step a pass. It is tracker's
`.github/release-train/train.cjs` (at 1a550cc) moved here, with the same
decisions, except for the checks before a release, the second listing before
opening a train and the wrappers' commit pins described below. A scheduled workflow in the caller's repository runs it, for example
hourly.

The steps of a train, each a pass:

1. **bump**: a PR on the release repository raising the workspace version in
   `Cargo.toml` and its path packages in `Cargo.lock`. The optional
   `release.files` lists nested Cargo files that `--locked` needs raised with
   them: a crate manifest declaring the workspace's version literally rather
    than inheriting it, and a nested lockfile such as a fuzz crate's. For each
    listed lockfile, `release.lockPackages` names the path packages to raise
    so other workspaces' same-named packages keep their versions. A listed
    file with nothing to raise, or that
   is not a regular file at the edited commit, stalls; an unlisted one is not
   detected, and its crate's lock entry still moves.
2. **release**: once it merges into the default branch, and that branch's
   workspace version is still the train's, dispatch the release repository's
   release workflow with `version`. A tracking comment records the dispatch
   first, and only the bot's run of the workflow at the recorded commit counts
   as its run, so a later pass never dispatches it again; a recorded dispatch
   with no run after an hour stalls. If the train's bump closed unmerged
   because another PR carried the same bump
   ([tracker#1726](https://github.com/cgwalters-forge/tracker/issues/1726)),
   the train follows that PR instead of stalling: the default branch's head
   must have the version in `Cargo.toml` and in a path package of
   `Cargo.lock` raised from the previous version, and the newest commit
   raising `Cargo.toml` to it, among the last ten changing that file, must be
   the merge commit of exactly one merged PR into that branch: a squash merge,
   or a rebase merge whose last commit is the bump. Anything less stalls.
3. **secure-host** (optional, off by default): once the release is out, resolve
   `ghcr.io/cgwalters-forge/secure-host:vX.Y.Z` with `skopeo inspect`, then verify
   the immutable digest with `gh attestation verify`. This stops an unattested
   image, or one built from a different source commit, from being promoted to
   the host. Verification uses the publisher's existing policy: the release
   workflow's certificate identity on `refs/heads/main`, that source ref, the
   reviewed release commit as source digest, and no self-hosted runners. No
   attestation policy, egress or host security boundary changes. A missing tag,
   failed verification or invalid digest stalls and is reported on the tracking
   issue. Open a PR on `cgwalters-forge/actions`, from branch
   `release-train/vX.Y.Z-secure-host`, moving `secure-host/Containerfile.pin` to
   `FROM ghcr.io/cgwalters-forge/secure-host:vX.Y.Z@sha256:…`.
4. **wrappers**: once the release is out (and the optional image PR merged), a PR on the wrappers repository
   moving its pins of the release's workflows to the commit of the release
   tag, checked to be on the default branch, with "`NAME vX.Y.Z`" beside
   them. A pin is never a tag, which could move after its review. A commit
   pin's version is read from the "`NAME vX.Y.Z`" on its line or, failing
   that, from Dependabot's "`# vX.Y.Z`" right after it, which moves with it
   (the release's pins only: beside a caller's pin of the wrappers it is the
   wrappers' tag); pins that disagree or lack a version stall the train.
   The halt comment points to the pass log and asks a person to pin the
   wrappers to one released version. Only the pass log shows the pins,
   with file, line and version information for up to 20 entries and a count
   of the rest. The train doesn't follow a release cut outside the train
   in this case, and logs the same details without making extra API requests.
   With `secureHost` configured, also move secure-host action references on
   `uses:` lines of the configured wrapper files (strings in a test file are
   left alone) directly to `cgwalters-forge/actions/secure-host`
   at the image PR's merge commit. Before doing so, check that commit is on
   actions' default branch and its image pin matches the release's newly
   resolved, verified digest. Subsequent trains move these direct pins too.
   The release-tag forwarder cannot name the image its release has yet to
   publish; bypassing only that forwarder breaks the cycle. All other release
   workflow/action pins remain on the reviewed release commit.
   If the train's wrappers PR closes unmerged, the train can follow a
   replacement. Caller-facing workflows and their local reusable calls must
   declare `workflow_call`. The configured workflows and their local calls must
   pin all declared release references to the reviewed release commit and, if
   `secureHost` is configured, the production wrappers must use the verified
   image PR's action pin. The standalone secure-host smoke workflow may also
   test its own checkout's `./secure-host` action. Both the replacement merge
   and the default branch head must meet those checks on every pass. The train
   checks first-parent history within its request budget for one PR that
   introduced all the release pins, even when GitHub rebased that PR onto the
   default branch as several commits. The train records that merge on the
   tracking issue, then revalidates it directly on later passes instead of
   walking back from the branch head again. Callers pin that merge commit, not
   the current branch head. If no replacement qualifies, reopen and merge the
   train's PR or merge a single PR that introduces all the required pins, then
   remove the stalled label.
   If the release pins are already current but the host pin is stale, a host-only
   fix won't qualify. Reopen and merge the train's PR, or revert the partial
   bump before merging a complete replacement.
5. **callers**: once that merges into the default branch, a PR on each caller
   moving its older commit pins of the configured wrapper workflows to that merge commit.
   A pin at the merge is already current, and so is a descendant whose
   `.github/workflows` tree matches the merge's. A descendant whose workflows
   differ or are gone (it may have reverted the bump), a divergent pin and a pin GitHub
   cannot compare are left alone and, like callers following `main` below,
   hold done: the other callers still get their PRs, and then the train
   stalls naming each such pin. A caller's bump closed unmerged stalls the
   train only while that caller still has a pin to move; a held caller
   stalls on its hold instead. Once a pass has read the inventory, the
   tracking issue names a caller only if both the inventory and a read of
   the repository in that pass say it is public. The list of opened bumps
   counts the other callers, and the held-pin summary those the inventory
   does not report public; any other comment or halt that would name a
   caller that is not public, or a repository the inventory reports
   private, including a held-pin summary naming a caller that turned
   private, is replaced by a generic line. The pass also uses generic text
   if checking visibility would spend a request needed for the issue writes,
   or if that read fails.
   Stalls before the inventory is read, on the release, the wrappers or the
   secure-host stage, are not checked. The pass output names every caller
   and hold, so it is only as private as the log that holds it. A repository the
   train does not track with a fork (a caller whose pins need no move, one
   that only follows `main`, or one with no caller, which may add a stale pin)
   is judged at the commit discovery read. Before closing the train or
   stalling on held pins, the pass reads fresh default-branch heads in GraphQL
   batches of up to 25 repositories, charging one request per batch. A changed
   or unreadable head ends the pass with an error, and the next one retries.
   The other callers' bumps do not wait on that read. A move or first push
   after a repository's re-read is not seen, nor is a repository created
   after the inventory read. For a
   caller with a fork, the head is read individually after its pull request
   and just before its files. The workflows are listed again at a newer head, so a
   bump also moves a caller workflow added since discovery.
   Discover callers across every non-archived, non-fork repository of the
   wrappers repository's owner, not just the configuration's exceptions.
6. **done**: close the tracking issue and comment. A pass that has no
   requests left for both reports the error in preview as well as apply.

A pass doesn't keep state: it reads the stage from the only open tracking issue (an
issue by the bot titled `NAME vX.Y.Z release train`, carrying the tracking
label) and the PRs on `release-train/vX.Y.Z` from the bot's forks. With no open
train, it follows a release cut outside the train whose version the wrappers
are behind, from step 3; otherwise it opens one when a release is due: at once
after a PR labelled urgent merges, or once `threshold` PRs have merged and
`intervalHours` have passed since the last release. A PR labelled breaking makes
a minor rather than a patch release. Before opening a train it lists the open
trains again without GitHub's creator filter, and opens one only if that read
also finds none of the bot's; otherwise it ends the pass without writing
([tracker#882](https://github.com/cgwalters-forge/tracker/issues/882)).

A pass that finds something a person must fix (a PR closed unmerged or merged
into another branch, a failed release run, a reverted or superseded version
bump, a pin it cannot read, a fork that is not the repository's, a release tag
off the default branch) labels the tracking issue with the
stalled label and says why in a comment; the train waits until the label is
removed. If a best-effort read finds that the bot's newest halt comment
already says the same, the pass only restores the label
([tracker#2150](https://github.com/cgwalters-forge/tracker/issues/2150)).
Close the tracking issue to drop a train. Preview and apply both check that
the dispatch record will fit within the bounded comment listing and that the
observed page count leaves enough requests to verify the record and dispatch.
The train checks multi-page dispatch listings twice to catch deletions that
could hide a record; it ignores newer appends in the comparison.

Once a step PR (version bump, secure-host, wrappers, or a caller's bump) has
been open and unchanged for an hour, the train looks for check runs or commit
statuses on its current head if it would otherwise wait on that step. Any
update to the PR, such as a push, restarts the hour. The train then reads the
PR again to confirm it is still open at the checked head and, unless GitHub
found it conflicting, looks on its current
[test merge commit](https://docs.github.com/en/pull-requests/collaborating-with-pull-requests/collaborating-on-repositories-with-code-quality-features/troubleshooting-required-status-checks#conflicts-between-head-commit-and-test-merge-commit)
too. The train reports a wait for missing checks only if every listing
confirms there are none; pending or failed checks still count. If a read fails,
does not state a count, or GitHub has not computed the test merge commit yet,
the train logs that it cannot tell and keeps waiting. It also keeps waiting,
and logs why, unless `requestLimit` leaves room for five reads per PR.

The pass output names the PR; the train neither posts a comment nor sets the
stalled label. An operator can push to the PR or close and reopen it to try to
trigger checks. Once the PR merges, the next pass can advance without anyone
changing the tracking issue
([agent-board#1371](https://github.com/cgwalters-forge/agent-board/issues/1371)).

Before deciding callers or done, each pass lists the owner's repositories with
complete pagination, resolves their current default-branch heads in GraphQL
batches of up to 25, reads their complete recursive trees, and inspects
`.github/workflows/*.yml` and `*.yaml`. Only repositories confirmed empty
may skip the tree read for a missing head; their heads are still rechecked.
Only actual workflow `jobs.<job>.uses` values naming an exact workflow path in
`wrappers.files` count. Each must use a full 40-character lowercase hexadecimal
commit SHA or `main`; other paths and repositories do not count. A caller at
`main` follows the wrappers on purpose and is never edited, and a repository
with only such callers needs no fork. The train stalls unless `main` is the
wrappers' default branch and has no same-named tag, which GitHub would run in
its place. Pinned callers still get their PRs, but the train stalls instead of
closing while the wrappers' `.github/workflows` at `main` differ from the
merged wrappers bump's, as a later commit may have reverted it; any workflow
change there counts, so check what they run and close the issue by hand.
The optional `unreachedWorkflows` lists up to 32 file names in that directory
that no caller runs, directly or as a nested reusable workflow, such as `ci.yml`.
When the trees differ, the train then compares each entry's name, mode, type
and object at both commits, leaving out only files with those names, at the cost of
a tree read per commit compared, counted against `requestLimit`. Listing a file a caller does run lets the train close while it
runs an older release; configured wrapper files are refused. The same comparison
applies to a pinned caller that descends from the bump. The output
is sorted by repository, file, wrapper path and current pin. Multiple files
and different pins in one repository produce one PR. Already-current files
need no edit or PR.

Set `followReleasePins: true` to compare declared release pins for `@main`
callers instead of comparing their workflow trees. The train starts at the
wrappers those callers reference and follows local reusable calls at the same
commit, at both `main` and the merged bump. Commit-pinned release workflows,
release actions and checkouts, and secure-host action pins must match at their
points of use. This checks pins, not whether the workflows behave identically.
A changed pin holds completion, and unreadable files, unsupported reusable
calls, or a missing release pin (or missing secure-host pin with `secureHost`)
refuse completion. The walk reads at most 32 workflow files per commit, each
at most 256 KiB, within the pass's existing request and response byte limits.
The default-branch and tag checks still apply. This option is off by default;
it does not use `unreachedWorkflows` and does not change SHA-pinned callers.

`callers` entries add extra files, including test fixture strings, and select
fork-name overrides; they never restrict discovery. Files are deduplicated.
An entry with `files: []` only overrides a discovered repository's fork. The
train inventories the bot's forks and reads their parent metadata, so a renamed
fork works without an override. A missing fork is allowed only for an
already-current caller without an override. Ambiguous forks, invalid overrides,
unreadable repositories, truncated trees, incomplete inventories and exhausted
request budgets end the pass with an explicit error, not partial coverage or done.
No fork is created. Existing PRs still have to pass the default-branch, fork and
review checks; stale pins after a merged bump require intervention, not done.

## Preview and apply

Without `--apply` a pass only reads, and prints each decision on a line, each
write it would make as `would: ...`. Outside those changed steps the lines
are the ones train.cjs printed, so the two can be diffed on the same state. `--apply` makes the writes with
`GH_TOKEN`, which must be the bot's: it opens the PRs from the bot's forks,
comments on and labels the tracking issue, and dispatches the release workflow.
A pass makes at most `requestLimit` GitHub API requests, 200 unless configured
(at most 2000). The optional image stage and its
wrapper consumer each invoke at most two external commands (no retry), each
limited by GNU `timeout` to 60 seconds plus 5 seconds to kill. They require
`timeout`, `skopeo` and a `gh` supporting attestation verification on the caller's
runner, registry read access and the existing bot token. No image is run by the
train. Run one pass at a time, for example in a
workflow `concurrency` group without `cancel-in-progress`: passes that overlap
race on the same step, though only one of them dispatches a release.

Discovery shares that budget, including pagination and cache revalidation, and
prints `discovery used N of LIMIT requests` once it completes. A pass that runs
out during discovery fails naming the repository it had reached, or the
inventory or bot forks; raise `requestLimit` past what that implies. The next
pass discovers from the start again: completing coverage in one pass is what
lets it decide callers or done, and the cache saves response bytes, not
requests. Full inventory pages always require the next page. Organization
inventories must match the owner's independently reported `public_repos` plus
`owned_private_repos` counts, including archives and forks before filtering.
Missing private-count visibility or a count mismatch refuses completion rather
than accepting a token-filtered subset. Bot fork inventories have the same check.
This requires the existing credential to expose owner-level repository counts;
the train does not change credentials or request broader permissions. If those
counts are unavailable, deployment remains blocked pending an operator decision.
A user owner is supported only when it is
the authenticated bot, using its private-inclusive inventory; another user's
public-only listing cannot establish complete coverage and is refused.

To avoid stale discovery hiding a caller, tree and workflow representations are
keyed by repository, immutable default-branch commit and credential/representation
identity, and revalidated before reuse on another pass. Within a pass those
immutable reads are memoized. `--cache FILE` optionally persists these disposable
responses using the existing bounded response cache (1,024 entries, 8 MiB,
256 KiB per entry); oversized entries are not retained across passes. Without
it, caching is in memory only. Inventories, identity, branch heads, fork metadata
and write checks remain fresh. Every PR edit rereads its inputs at the current
default-branch head and verifies that only workflow `jobs.uses` values change;
the cache never authorizes a push. Restoring a cache saves response bytes, not
the revalidation requests. Neither discovery nor cache use enables writes:
`--apply` remains off by default.
Discovery also limits response representations to 8 MiB per pass and workflow
editing to 128 reference occurrences per file; exceeding either bound is an
explicit error, not a partial edit. Scalar selection checks parsed YAML so an
identical reference in a `run` string is left untouched.

## Configuration

The file comes from the caller's protected default branch; every key is
required except `release.files`, `release.lockPackages` (required for nested
lockfiles), `secureHost`, `callers`, `requestLimit`,
`unreachedWorkflows` and `followReleasePins`, and unknown keys are refused. `callers`
may be omitted or empty. An example with an additive test fixture exception:

```json
{
  "bot": "example-bot",
  "release": {"repository": "example/tool", "fork": "example-bot/tool", "workflow": "release.yml"},
  "tracking": "example/tracker",
  "threshold": 5,
  "intervalHours": 24,
  "labels": {"urgent": "P0", "breaking": "breaking", "tracking": "release-train", "stalled": "needs-human"},
  "wrappers": {"repository": "example/actions", "fork": "example-bot/actions", "files": [".github/workflows/tool.yml"]},
  "callers": [
    {"repository": "example/app", "fork": "example-bot/renamed-app", "files": ["tests/wrapper-pin.txt"]}
  ]
}
```

The shape is train.cjs's `config.json` with `bot` (formerly read from the
poll's `agent-board.json`) added and `pageSize`, `maxRequests` and
`requestTimeoutSeconds` removed: inventory listings paginate in pages of 100
and every request has the client's 30-second timeout. `requestLimit`, a count
from 1 to 2000, replaces `maxRequests`; the cap keeps a mistyped limit from
spending the token's hourly allowance.

### Caller settings

To include the two nested files in agentic-job's version bump,
`cgwalters-forge/tracker` must set `release.files` in
`.github/release-train/config.json` to
`["crates/secure-host/Cargo.toml", "crates/secure-host/fuzz/Cargo.lock"]`
and `release.lockPackages` to
`{"crates/secure-host/fuzz/Cargo.lock": ["secure-host"]}`.
Deploy those settings with a revision in `.github/workflows/release-train.yml`'s
`env.AGENT_BOARD_REV` that includes support for `release.files`. Until both
are deployed, the existing tracker configuration only bumps the root files.

Deployment still requires `cgwalters-forge/tracker` to select a release containing
this change in `.github/workflows/release-train.yml` (`env.AGENT_BOARD_REV` must
be the reviewed commit containing this implementation). In `.github/release-train/config.json`,
remove `.github/workflows/review.yml` from both `callers[].files` lists, retaining
`.github/agentic-job/config-test/tests/config.rs` for tracker and
`.github/agentic-job/test_review.py` for agent-board and their fork overrides.
Existing configurations continue to work before that cleanup. No discovery
enablement key is needed. Optionally append `--cache "$RUNNER_TEMP/release-train-cache.json"`
to the workflow's `agent-board release-train` invocation and restore/save that
file using its existing cache mechanism; no cache wiring is required for correctness.
After deployment run a read-only preview with the bot's token and verify that
the org-site workflow and its real fork are included before applying. The
historical recordings predate discovery and contain no inventory/tree/fork
reads; synthetic extensions exercise discovery, not the deployed org-site
failure or its remediation.

`cgwalters-forge/tracker` sets this optional key in
`.github/release-train/config.json`, asserted by its config test
([tracker#1554](https://github.com/cgwalters-forge/tracker/pull/1554)). It is
supported only for the `cgwalters-forge/agentic-job` release, with the fixed
actions repository and image path:

```json
{"secureHost": {"fork": "cgwalters-bot/actions-1"}}
```

With `secureHost` set, keep `.github/workflows/cgwalters-agent.yml` in
`wrappers.files`: the agent job, and so its secure-host step, moved there from
`cgwalters-agentic-job.yml`. It has no release pin, so without `secureHost` the
wrappers step would stall on it. Each listed file must change through one of the two edits. The
train changes its `uses: ./.agentic-job-source/secure-host` (or an older remote
`cgwalters-forge/agentic-job/secure-host@…` reference) to
`uses: cgwalters-forge/actions/secure-host@<image PR merge commit>` in
`cgwalters-forge/actions`, keeping any comment after it. Keep
`.github/workflows/cgwalters-agentic-job.yml`, `.github/workflows/secure-host.yml`
(its wrapper smoke job) and `lint/tests/review_wrapper.rs` in `wrappers.files`
too; the test file changes only through its release pin, since its secure-host
references are strings, not `uses:` lines. The policy-source checkout and local prepare/run references are not changed.
Update actions' wrapper tests to permit this separate secure-host commit while
continuing to require all other agentic-job pins to match the release commit.
Provision the verification tools in tracker's release-train workflow if absent.

After the image and wrapper PRs merge, validate in a hosted job using that
wrapper: print `agentic-job --version` on the host after secure-host, outside
the agent's container, and compare it with the release. Fixture tests do not
prove which binary a deployed hosted runner has on PATH.
