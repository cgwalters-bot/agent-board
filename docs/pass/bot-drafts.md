# First-party bot drafts (GitHub)

> This text is LLM generated.

Ordinary review starts only once a pull request is ready. Set
`pr.readyFirstPartyDrafts: true` to return unheld bot PRs opened as drafts with
no checkpoint to normal review in the caller's own space, on heads from the
bot's fork or `pr.headOwners`. The fix bounds and `ownerBranches` limit
repairs, not readiness. A PR deliberately converted
to draft stays draft, regardless of who converted it. The standalone poll reads
`readyFirstPartyDrafts` at top level. The default is off.

Readiness only replaces the `needs-human` a clean no-checkpoint draft gets
without the option; checkpoint drafts keep their bounded continuation path and
failing checks their fix, rerun and rebase rounds. Unread checkpoint
evidence, unfinished or unverified hand-backs, unsuccessful, unidentified or
unreadable rounds, claims never recorded and holds cannot authorize readiness:
such a draft keeps that `needs-human`, which `pr.agentRecovery` may turn into a
triage dispatch as for any other. A running previous-head round or a fresh
claim is waited on. Midstream and `pr.noMerge` are
unchanged. Readiness uses the existing write cap and rechecks the draft and
its holds before writing. It does not remove holds, approve or merge the PR.

Caller: after previewing the updated pass, set `pr.readyFirstPartyDrafts` to
`true` in `cgwalters-forge/tracker`'s `.github/pass.json`.

Upstream mirrors are drafts for pre-review, not bot work to repair or land.
Any one of the [mirror markers](one-pr.md) keeps a PR out of the draft review
buckets, Status, and `openPrCap`. The pass starts no rounds on it and does not
mark it ready or merge it.
