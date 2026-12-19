# v1 release readiness

> This text is LLM generated.
Evidence observed **3 November 2026**, at the default branch (`main` in each
repository): [agent-board `c343eae54bf4ddb8bc60e870c5509040b043f45a`](https://github.com/cgwalters-forge/agent-board/tree/c343eae54bf4ddb8bc60e870c5509040b043f45a),
[tracker `72564da07de0d2e9294975185d8e0c3ef0947682`](https://github.com/cgwalters-forge/tracker/tree/72564da07de0d2e9294975185d8e0c3ef0947682),
[review `fa9f1954fad81c5de78fffcfc330840421ca69d4`](https://github.com/cgwalters-forge/review/tree/fa9f1954fad81c5de78fffcfc330840421ca69d4) and
[actions `1b4539dd00edff3f89cb130e72e535e8d9c6a67a`](https://github.com/cgwalters-forge/actions/tree/1b4539dd00edff3f89cb130e72e535e8d9c6a67a).
This is a read-only evidence refresh, not a release or live trial.

[v0.1.0](https://github.com/cgwalters-forge/agent-board/releases/tag/v0.1.0)
was published on 2 November, and green main commits now have binary
prereleases. Neither is v1.0 or acceptance of its gates. v1.0 is criterion 3 of
[tracker#939](https://github.com/cgwalters-forge/tracker/issues/939), and
[#466](https://github.com/cgwalters-forge/agent-board/issues/466) prepares it.
This page is the checklist the release waits on, and the
[changelog](../CHANGELOG.md) is where its notes collect.

A merged implementation, a successful live run and a satisfied criterion are
different kinds of evidence. A closed issue proves none of them. A gate is `met` only
when its row links the merged implementation and the live evidence (or
says `n/a` where there is nothing live to show); otherwise it is `blocked`,
with what is missing. The test below only sees that a link is there;
whether it proves the gate is the reviewer's call.

The rows keep four kinds of evidence apart. **Source** is a merged pull
request, linked with its merge commit. **Offline tests** run that source in
CI against fixtures and fake transports, with no credentials. A **live trial**
is one recorded run against real GitHub with its report linked. **Installed
recurrence** is a caller that is installed and has run on its schedule. Each
kind proves only itself: a closed issue or merged source never makes a live
or recurrence column met.

## Gates

`cargo test` checks this table (`crates/agent-board/tests/release.rs`): every
gate below must be present and each `met` row must link its evidence. For a
release of 1.0.0 or later, every gate must be `met` and the changelog must have
that version's section, `## vX.Y.Z`. The release workflow runs this test with
the selected release version before publishing.

| Gate | Requirement | Merged implementation | Live evidence | Status |
| --- | --- | --- | --- | --- |
| `config-contract` | `pass.json` and the supervisor's configuration are stable and documented: a v1 baseline of keys, defaults, refusals and migration policy, with compatibility tests ([#463](https://github.com/cgwalters-forge/agent-board/issues/463)) | [#475](https://github.com/cgwalters-forge/agent-board/pull/475), [`8fe53fd`](https://github.com/cgwalters-forge/agent-board/commit/8fe53fd3177902c10b849e1afea4cc6896fed72b): the baselines ([pass](pass/configuration.md#v1-parsing-and-compatibility), [supervisor](supervisor-requests.md#v1-compatibility-baseline)), migration policy and `v1_` fixtures/tests. [#504](https://github.com/cgwalters-forge/agent-board/issues/504)'s follow-up is merged in [#506](https://github.com/cgwalters-forge/agent-board/pull/506), [`fb1f8b6`](https://github.com/cgwalters-forge/agent-board/commit/fb1f8b61c175bce16c099e7a7de7d201bbd80c80): `pace.overrides` inventory/parser assertions and explicit omission defaults and decoded integer health-limit boundaries/interiors. Offline compatibility evidence, not approval. Still missing: cgwalters's approval of both baselines, including subsequent optional additions | n/a | blocked |
| `readme-trial` | A fresh agent with only the README sets up a board, runs `pass` and reads its output ([#462](https://github.com/cgwalters-forge/agent-board/issues/462)) | [#473](https://github.com/cgwalters-forge/agent-board/pull/473), [`025389c`](https://github.com/cgwalters-forge/agent-board/commit/025389cb5509aa8a73096d2f52b53880eef98e7b): the README's offline rehearsal ([setup](setup.md#try-it-offline)), run by CI's `setup_credential_free_rehearsal` test | None: the rehearsal is offline tests only; no fresh-agent live trial is recorded, and setup's live steps wait on #282 | blocked |
| `fresh-deploy` | A scheduled job deploys the harness from scratch in cgwalters-forge-stage and reports a pass, a dispatch and a status update end to end, green ([#282](https://github.com/cgwalters-forge/agent-board/issues/282), [#464](https://github.com/cgwalters-forge/agent-board/issues/464), [#465](https://github.com/cgwalters-forge/agent-board/issues/465)) | The read-only preflight `test deploy`, [#478](https://github.com/cgwalters-forge/agent-board/pull/478), [`319d251`](https://github.com/cgwalters-forge/agent-board/commit/319d251d8e934a00dd4a0de8ce772b520792b3fe); the smoke runner `test deploy --apply`, [#480](https://github.com/cgwalters-forge/agent-board/pull/480), [`4e075c1`](https://github.com/cgwalters-forge/agent-board/commit/4e075c186e9dcf70da362127a38cae77f9a1873c) ([setup](setup.md#the-stage-deploy-smoke-path)). The default engine remains fake; the opt-in `actions: true` path installs a fixed model-free task in the scratch repository and verifies its run and result. Both paths are tested only against fake transports; neither proves an installed scheduler round trip | None: no stage run and no `agent-board.deploy-smoke.v1` report | blocked |
| `deploy-recurrence` | That fresh deploy is installed to run weekly and on each release ([#282](https://github.com/cgwalters-forge/agent-board/issues/282)) | The uninstalled template [`live/stage-deploy.yml`](../live/stage-deploy.yml) from [#480](https://github.com/cgwalters-forge/agent-board/pull/480), with live mutation off until `STAGE_DEPLOY_APPLY` is `true` | None: nothing installed or scheduled; #282 is open, `needs-human`, with its credential and trigger decisions unanswered | blocked |
| `deployment-logic` | The deployment's logic lives in agent-board, not in tracker's workflows ([tracker#890](https://github.com/cgwalters-forge/tracker/issues/890)) | The port's closed sub-issues are source history, not completion proof. Current tracker calls `agent-board pass` and installs verified binaries ([installation evidence](#install-and-build-today)). Remaining caller work: supervisor artifact hand-back ([#420](https://github.com/cgwalters-forge/agent-board/pull/420)), ordinary-review rollout ([below](#ordinary-review-rollout)), and operator-owned infra placement | [Tracker poll run 41632827663](https://github.com/cgwalters-forge/tracker/actions/runs/41632827663) succeeded at tracker `72564da`; that checkout pins `7ecc57cec045ce1be7798a92fd00a0168513327c`. It does not prove all port acceptance: supervisor still passes `--result-url`, reviews remain event-driven with no `pr.reviewPools`, and no complete deployment-logic acceptance record was found | blocked |
| `shared-logic` | One logic, two frontends: the control app renders what the pass decides ([#307](https://github.com/cgwalters-forge/agent-board/issues/307)) | [#360](https://github.com/cgwalters-forge/agent-board/pull/360), [#372](https://github.com/cgwalters-forge/agent-board/pull/372), [#373](https://github.com/cgwalters-forge/agent-board/pull/373) publish holds; [review#183](https://github.com/cgwalters-forge/review/pull/183) consumes them. [#477](https://github.com/cgwalters-forge/agent-board/pull/477), [`b9228a1`](https://github.com/cgwalters-forge/agent-board/commit/b9228a1b0e5f5bb74a745b99091db5a25692b08b), and [review#212](https://github.com/cgwalters-forge/review/pull/212), [`ea38559`](https://github.com/cgwalters-forge/review/commit/ea38559ac7b3882a4f19cae66fd2ab798b72b8dc), add needs-you. [#621](https://github.com/cgwalters-forge/agent-board/issues/621)/[#623](https://github.com/cgwalters-forge/agent-board/pull/623) fix summary aliases, bounded all-listed reads/cache and stranded-PR grouping; reuse that producer, not another engine | Still missing: a saved live pass publication and matching authenticated control-app rendering of its holds, questions, grouping and completeness/freshness. #621's offline done verdict is not that parity trial | blocked |
| `backlog` | Every open agent-board issue is a sub-issue of tracker#939 or P2, and none is `needs-design` | The [3 November inventory](prune.md#readiness-inventory--3-november-2026) supersedes the historical [#470](https://github.com/cgwalters-forge/agent-board/pull/470) audit for current metadata | Still missing: accepted/applied dispositions and recheck. Of 14 open issues, #257 and #294 retain `needs-design`; several are outside #939 and not P2 or not on the board | blocked |
| `release-path` | A tagged release with binaries and their SHA-256 checksums, built from the tagged commit on main | [#567](https://github.com/cgwalters-forge/agent-board/issues/567)/[#568](https://github.com/cgwalters-forge/agent-board/pull/568), [`8989d44`](https://github.com/cgwalters-forge/agent-board/commit/8989d44c2588e0c1abfe2bb0dc4bbf58cdb7f5f5), implement the manual path with refusal tests and static builds | [v0.1.0](https://github.com/cgwalters-forge/agent-board/releases/tag/v0.1.0), [successful release run 41492239224](https://github.com/cgwalters-forge/agent-board/actions/runs/41492239224), at [`d22b8ded172058721b0f0e159b11705da0f64ee3`](https://github.com/cgwalters-forge/agent-board/commit/d22b8ded172058721b0f0e159b11705da0f64ee3), published 2 November 17:38 UTC with both musl binaries, `SHA256SUMS`, `release.json`, `provenance.jsonl`. This proves the 0.1 release path, not v1 readiness or a v1 release; v1 publication/verification remains with the release maintainer | blocked |
| `changelog` | A changelog with the v1 section | The [changelog](../CHANGELOG.md)'s Unreleased section ([#472](https://github.com/cgwalters-forge/agent-board/pull/472), [`8d3e136`](https://github.com/cgwalters-forge/agent-board/commit/8d3e13600434df0bea5cbb7186b36a1934f453ec)); no v1 section | n/a | blocked |

Two of tracker#939's slices are not gates. [#471](https://github.com/cgwalters-forge/agent-board/issues/471)'s
stall-alarm replay ([#474](https://github.com/cgwalters-forge/agent-board/pull/474),
[`f745db3`](https://github.com/cgwalters-forge/agent-board/commit/f745db355dca6893b05f74887ad8dd8db2522621))
is an offline test of alarms across applying passes, and says nothing about a
live board. [#467](https://github.com/cgwalters-forge/agent-board/issues/467)'s
report is the measure [beyond the release](#beyond-the-release).

## Waiting on the operator

These stay blocked until the operator decides them; changes here cannot resolve them.

- **Stage credential and triggers** ([#282](https://github.com/cgwalters-forge/agent-board/issues/282)):
  where the stage-only administrative token and protected environment live,
  which capabilities it has, whether the weekly run needs required reviewers,
  who authorizes release-triggered use, and where reports go without giving
  stage credentials production authority. [Setup](setup.md#the-stage-deploy-smoke-path)
  lists the installation steps that follow those answers.
- **v1 release:** the release maintainer must gather the blocked evidence before
  proposing a v1 version/changelog and publication. The manual workflow has merged
  and v0.1.0 has shipped; release-train enrollment remains a separate operator
  decision ([below](#manual-release-path)).
- **Pass health and spend coverage:** what “a board healthy without the
  operator's hands” means for tracker#939, and which repositories tracker's
  `budget.harnessRepositories` names so the four-week report can run
  ([below](#beyond-the-release)).
- **Configuration baseline:** whether the #475 baselines are the v1
  contract (`config-contract` above).

## Pending backlog decisions

The [current inventory](prune.md#readiness-inventory--3-november-2026) records
all 14 open issues, actual parents, labels and directly read Priority, with
proposed dispositions and decision owners. #282/#283 are now #939 children;
#244/#271/#308 belong to tracker#786. Those facts do not accept the old deferral
proposals. #257 and #294 still need an explicit scope/deferral decision and
`needs-design` resolution; #489/#492 still have no parent or board item.
No issue, label, Priority or parent is changed here.

## Ordinary-review rollout

[#618](https://github.com/cgwalters-forge/agent-board/issues/618) shipped dormant
ordinary routing/intake in [#620](https://github.com/cgwalters-forge/agent-board/pull/620),
[`2b8ea1b`](https://github.com/cgwalters-forge/agent-board/commit/2b8ea1b43945d690b01fc41098ce57b4ab1fe8c1).
This is not deployed review acceptance. [actions#174](https://github.com/cgwalters-forge/actions/issues/174)
still owns the ordinary wrapper's expected-head, credential-free execution and
checked real-review submission; [tracker#1171](https://github.com/cgwalters-forge/tracker/issues/1171)
owns reviewed callers, pilot/cutover and rollback. Tracker's pinned config still
sets `reviewWorkflow: review.yml`, with neither `reviewPools` nor ordinary routes.
The old #439 rollout wording must not generate a duplicate implementation.

The pilot `cgwalters-forge/review`, retained admission rules, pool selection and
fail-closed outage recovery are **bot controller recommendations** in
[this comment](https://github.com/cgwalters-forge/tracker/issues/1171#issuecomment-6591272323),
not a cgwalters-authored decision. cgwalters must confirm policy/pools and the
broker/tailnet admission; caller maintainers must record same-head real verdicts,
bot identity, all admitted author classes, authorized `/review`, retries and outage
catch-up before removing legacy callers. Private live admissions are unknown.

## Supported interfaces

These are what v1 would ask callers to rely on; the `config-contract` gate's
baselines say how configuration may change compatibly.

- **Binaries:** `agent-board` and `gh-agent-board` (the same CLI, run as
  `gh agent-board`), with the commands and flags of the
  [CLI reference](cli.md), which a test keeps equal to the binary's help.
  Writes preview unless `--apply`, within `--max-dispatch` and
  `--max-writes`. Exit codes: 0 success, 1 failure or invalid invocation,
  3 an epic plan's precondition failed ([epic plans](epic-plans.md)), 4
  authentication required, as gh's where they overlap.
- **Configuration:** the pass's one file ([pass](pass/configuration.md#one-configuration-file)),
  the poll's ([poll](poll.md)), the supervisor's
  ([supervisor](supervisor-requests.md#configuration)), the release train's
  ([release train](release-train.md#configuration)) and the board's
  `agent-board.json` (`--board-config`). Unknown keys are refused.
- **Records on the forge**, each versioned by its `schema`:
  `agent-board/job-plan/v1` ([job plans](job-plans.md)),
  `agent-board/epic-plan/v1` and `agent-board/epic-apply/v1`
  ([epic plans](epic-plans.md)), `agent-board/operator-action/v1`
  ([operator](operator.md)), `agent-board/holds/v1`,
  `agent-board/maintain-plan/v2`, `agent-board/maintain-digest/v1`,
  `agent-board/sweep/v1` and `agent-board/sweep-verdicts/v1` ([pass](pass/weekly-sweep.md)), `agent-board/supervisor-ledger/v1`
  ([supervisor](supervisor-requests.md)), `agent-board/cost-day/v1`
  ([cost](cost.md)), and the snapshot and plan files `board-snapshot/v1` and
  `board-plan/v1`.
- **Forges:** GitHub fully, Forgejo read-only, GitLab not at all
  ([forges](forges.md)).

Not supported, and not part of v1 unless a later decision adds them:
`output check` and `output apply` (agentic-job's independent check is the
path for agent output), sweeping of the test projects and scratch issues
the CLI creates, Forgejo writes and dispatch, and GitLab.

## Install and build today

Source installation remains available to developers ([setup](setup.md#install)).
Tracker's existing `just build-agent-board` downloads and verifies the
`build-<AGENT_BOARD_REV>` prerelease; it no longer compiles or falls back to source.
[Tracker#956 / #1164](https://github.com/cgwalters-forge/tracker/pull/1164),
[`469ac2c`](https://github.com/cgwalters-forge/tracker/commit/469ac2c5a312b6a890b531ec851a56d1ab4238df),
migrated the shared installer and bump selection. Its receipt reports a real
5.573-second verified install and version smoke check, not scheduled recurrence.
That installer requires published, verified release assets before proposing a
bump and must migrate to the artifact contract below. [Tracker#1167](https://github.com/cgwalters-forge/tracker/issues/1167)
remains open: provision the binary in the actual session agent (not only its profile
job), add real signed negative-verification cases and nonempty token-isolation
sentinels, and correct the inherited bump-token documentation. The artifact
producer change does not establish those follow-ups.

CI's `rust` job runs
`just check` and the CLI against the fixture on every pull request and on
main. CI also builds the static release target and uploads
[main CI artifacts](#main-ci-artifacts) for green main pushes.
[Setup](setup.md#download-and-verify-a-release) documents versioned release
verification and [CI artifact verification](setup.md#download-and-verify-a-main-ci-artifact).

## Main CI artifacts

[CI](../.github/workflows/ci.yml) uploads `agent-board-main` after its `ci`
sentinel succeeds on a push to main: specs, Rust, workflow lint, static build and
Forgejo must all pass. A separate OIDC job checks binary checksums, attests
`release.json`, verifies the provenance without a token and uploads both static
binaries, `SHA256SUMS`, `release.json` and `provenance.jsonl` together. The manifest
keeps schema `agent-board.release.v1` with an empty `tag` for CI builds. Versioned
manual releases still record their tag.

The intermediate `agent-board` artifact exists on PR/merge-group runs too; it
is **not** the consumer bundle. Only main pushes can upload `agent-board-main`.
The OIDC job never checks out or executes project code or a built binary. CI no
longer has `contents: write` and creates no tags or releases. Each main SHA keeps
its own concurrency group so subsequent pushes do not cancel its upload.

Consumers select the latest successful main push run of `ci.yml`, capture its
run ID and head SHA, and download `agent-board-main` from that exact run. They
verify CI's main-branch attestation against that SHA, check manifest identity and
checksums, and log the selected SHA before executing. This stops substitution of
PR, other-workflow or different-commit bytes; checksums alone cannot do that.
See the [download recipe](setup.md#download-and-verify-a-main-ci-artifact), including
the optional manual `AGENT_BOARD_REV` rollback pin. No new runtime security option
or automatic pin PR is needed.

Artifact retention is requested at 90 days, subject to repository/organization
limits. Missing, expired or deleted artifacts fail closed, including rollback
pins; no backfill or alternative installer is added. Existing `build-*` tags and
releases are left alone; deletion is separate cleanup. If retention failures or
Actions API rate limits actually disrupt consumers, revisit a roughly weekly
real GitHub release. That is a documented fallback trigger, not a schedule or
second delivery mechanism implemented now. `release.yml` remains manual-only.

Tracker migration is still required: its shared `Justfile` installer must use
this contract for poll, promote and supervisor, defaulting to latest successful
main and reserving `AGENT_BOARD_REV` for explicit rollback. Disable the automatic
`agent-board-pin.yml` bump workflow in that consumer change. This producer change
alone does not migrate tracker or establish a live verified artifact install.

## Manual release path

[release.yml](../.github/workflows/release.yml) and the shared static
[build.yml](../.github/workflows/build.yml) adapt cgwalters-forge/agentic-job's
workflows, without its secure-host image steps. The release is manual-only.

Dispatch `release.yml` on `main` with `version=MAJOR.MINOR.PATCH`, or leave it
empty for the next patch after the highest `vMAJOR.MINOR.PATCH` tag. The first
release needs an explicit version. The `0.0.0` workspace version in `Cargo.toml`
is a placeholder, not the release version. Releases do not change the manifest
or lockfile and never push a commit.

`just release-check VERSION` selects the version and the previous tag for the
release notes. It rejects malformed versions or `v*` tags and versions that
are not newer than every version tag. A commit can have only one release tag:
Git cannot tell which tag was checked out when two tags point to the same
commit. The workflow passes the selected version
as `AGENT_BOARD_RELEASE_VERSION` to the locked readiness check and static build.
Without that override, Cargo builds from a Git checkout at an exact `vX.Y.Z`
tag report the tag's version; other builds report the Cargo version with
`-dev` appended.

One release runs at a time. The read-only build runs `just build-static` for
`x86_64-unknown-linux-musl` without a build cache. A separate job attests
`release.json` and verifies its bundle without a token against the workflow on
main and the dispatch SHA. The manifest records that same SHA and the release
tag, and staging checks that both binaries report the selected version. See
[release verification](setup.md#download-and-verify-a-release).
Only the publish job can tag and publish; it executes no project code. It
rechecks the tag inventory, creates `vVERSION` at the dispatch SHA (never reuses
a tag), and publishes `agent-board-x86_64-unknown-linux-musl`,
`gh-agent-board-x86_64-unknown-linux-musl`, `SHA256SUMS`, `release.json` and
`provenance.jsonl`.

These checks stop accidental off-main releases, stale/ambiguous version upgrades,
tag reuse and substitution of release assets. They do not protect against a
maintainer editing the workflow on another branch: restrict creation of `v*`
tags with a repository ruleset. If tagging succeeds but publication fails, a
maintainer must inspect and clean up that tag/draft before retrying; no force
replacement is attempted. v0.1.0 is publication evidence for that version only.
The [release train](release-train.md) can dispatch this interface, but enrolling
agent-board is a separate operator decision and is not configured here.

## Beyond the release

tracker#939's goal, four weeks running with at least 80% of public agent
spend on upstream work and a board healthy without the operator's hands, is
the epic's measure, not a gate of this release. agentic-job's own release work is
[tracker#596](https://github.com/cgwalters-forge/tracker/issues/596).

[#476](https://github.com/cgwalters-forge/agent-board/pull/476)
([`71ac97e`](https://github.com/cgwalters-forge/agent-board/commit/71ac97e7a136bc551314c77f3cfe99420dd3571e))
closed #467 with a read-only report of the last four complete UTC
Monday-to-Monday weeks ([pass](pass/budget.md#budget-tree)):

```sh
agent-board budget --config FILE --four-weeks --until TIME
```

It needs `budget.harnessRepositories` in the pass's configuration, which
tracker's `pass.json` does not set yet; which repositories count as harness
is the caller's choice. To collect it repeatably, run it with that
configuration and a fixed RFC 3339 `--until`, and keep its output with that
time and the agent-board commit that produced it. A failed or bounded-out
read refuses the whole report with a nonzero exit, so only an exit-0 output
is evidence. The same `--until` gives the same four weeks, but the live reads
can still change between runs, so a saved output is the evidence, not a
rerun. It publishes nothing and is not scheduled.

Each week is compared with 80% unrounded, so 79.9% shown as 80% is not met.
A week with no known cost, an unpriced run or partial costs is unknown. The
criterion needs every week at 80% or more, not a pooled average: one week
below it makes the criterion not met, and otherwise any unknown week leaves
it unknown. Even four weeks met covers only list prices of marked public runs,
not complete spend, so the report leaves the overall criterion unknown.
Its pass-health line stays unknown until the operator defines health; no
link or report here defines it.
