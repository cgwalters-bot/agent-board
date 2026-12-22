# Threat model

> This text is LLM generated.

## What agent-board trusts

- **The configured operator and bot.** Agent-board uses forge-provided identities
  to recognize operator direction and bot records, not display names or copied
  markers. Each identity has a specific role. An accepted plan from an allowed
  writer is still a proposal subject to the caller's bounds. See
  [operator direction](docs/pass/operator-direction.md#github-operator-direction-intake)
  and [who may write a plan](docs/job-plans.md#who-may-write-one).
- **The configured caller repository and trusted checkout.** The caller sets
  policy, work scope and workflow configuration. When a command loads
  configuration from the caller repository, it reads a commit on the default
  branch, never a pull request head. See
  [caller configuration](docs/pass/configuration.md#the-caller-repository) and
  [repository admission](docs/pass/configuration.md#organization-repository-entries).

## What agent-board treats as hostile

- **Pull request heads and forge text.** A pull request head is untrusted code,
  even when the bot opened the pull request. Titles, bodies, and comments or
  reviews from others may be useful context, but their text does not grant
  authority. A public visitor can't spend runs simply by filing issues; see
  [candidate admission](docs/pass/admission.md#candidate-admission).
- **Agent output.** A patch or a request to write is a proposal. Agentic-job
  independently checks agent output against caller bounds before applying it;
  agents don't receive forge write credentials. The pass's own deterministic
  writes are separate. See [writes](docs/architecture.md#writes) and
  [development checks](docs/setup.md#development-checks) for why unreviewed code
  and privileged credentials stay apart.

## Out of scope

- **Collaborators who can change a PR's head branch.** Agent-board cannot protect
  against a collaborator who can push or force-push to a pull request's head
  branch, including a branch in a bot-owned fork. That person can change the
  head between a check and a write. The residual race in
  [#1535](https://github.com/cgwalters-forge/agent-board/pull/1535#issuecomment-7869835578)
  is accepted on that basis. Marking a PR ready is not approval or merge; the
  [readiness checks](docs/pass/bot-drafts.md#first-party-bot-drafts-github) and the
  separate [merge gates](docs/poll.md#one-pass) still apply.
- **Workflow behavior in a replacement wrappers bump.** With
  [replacement bump support](https://github.com/cgwalters-forge/agent-board/pull/1568),
  the [release train](docs/release-train.md) (step 4) checks the release pins,
  the secure-host pin when configured, and that caller-facing workflows remain
  reusable. It relies on the replacement PR's review for the rest of the
  workflows' behavior. As with any merged wrappers change, the caller bumps'
  own checks and review are the backstop for changes that break callers.
- **Compromise of trusted authority.** Agent-board relies on the operator and
  bot accounts, the caller's reviewed workflow and configuration, and the
  forge's identity and permission checks. It cannot restore that trust if an
  attacker controls those accounts, credentials, or trusted configuration.
