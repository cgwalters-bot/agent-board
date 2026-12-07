# Local GitHub credentials

> This text is LLM generated.

`pass --config FILE` uses the first nonempty token from `GH_TOKEN`, then
`GITHUB_TOKEN`, then `gh auth token --hostname github.com`. Install `gh` and log
in to github.com first to use the last fallback. An explicit environment token
is never replaced because a forge request fails. `DISPATCH_TOKEN`, when set,
still overrides the pass token for starts; otherwise starts use the pass token.
The fallback does not export credentials or change other commands' token lookup.
`--check-config` uses it only when repository sources require live resolution;
ordinary config checks and unseeded `--replay` remain credential-free.

The explicit hostname prevents a `GH_HOST` enterprise login's credential from
being sent to this client's github.com API. Helper output and errors are never
printed. Preview remains the default; `--apply` still checks the configured bot's
identity and requires the existing local caps outside Actions. Caller configs
and reviewed bounds files still come from a trusted checkout; fetching them
without a checkout is not implemented yet.

## Stop after authentication loss

A credential can stop working after a pass has already made changes. Sending
more requests with it only repeats the refusal. `stopOnAuthenticationLoss: true`
opts a GitHub pass into stopping requests with that credential for the rest of
the pass. It defaults to `false`.

An HTTP 401 from the authenticated GitHub API is the stop signal, including
GitHub's `Bad credentials` response. Repository-scoped 403/404 responses and
authorization errors inside an HTTP 200 GraphQL response do not trip it.
There is no probe, retry on 401, token fallback, or permission change. The
stop follows the credential even if the main and dispatch clients were
configured separately with the same token. A different dispatch token is not
marked failed, but it still cannot start work without the usual evidence.
Broker calls use neither credential and are unaffected.

The pass keeps completed receipts, exits nonzero, and, with `--passes-out`,
reports one [typed degraded outcome](outcome.md#pass-outcome) for the caller.
Tracker enablement and outcome handling are tracked in
[tracker#2029](https://github.com/cgwalters-forge/tracker/issues/2029).

Pull recovery checks dispatch admission before reserving triage. With or
without the pass-wide stop, a confirmed HTTP 401 on the dispatch releases
only that pass's reservation by editing its comment in place. This keeps
other comments on the same pages for overlapping passes. The previous marker
stays in force, so a later pass can recheck and admit the work after credentials
are restored. Explicit rate-limit refusals use the normal bounded backoff
without switching credentials. If cleanup fails (for example, the same rejected
credential is needed to write the comment), the pass reports the failure separately and
doesn't assume the reservation was released. An ambiguous dispatch stays held
and is never replayed.

## PAT expiry and manual rotation

The concrete failure is a PAT silently expiring and stopping the caller's external
actions. `holds.patExpiry` opts into a credential-health projection; it is off
unless configured and requires `holds.needsYou` on GitHub:

```json
"patExpiry": {
  "repository": "cgwalters-forge/tracker",
  "secret": "CGWALTERS_BOT_PAT"
}
```

Place this object inside the existing `holds` object. The repository and secret
name identify the **manual update destination**, not a token to fetch. The pass
observes its own API credential, never `DISPATCH_TOKEN` or an unrelated stored
secret. Only enable it where that credential is the PAT being rotated. In
particular, an Octo STS installation token's expiry is not the bot PAT's expiry;
a future split read/write client must observe the PAT client's responses.

The shared GitHub client records the `github-authentication-token-expiration`
header from its first response, including an absent or invalid header. Both REST
and GraphQL paths use it, including conditional responses. Parsing accepts GitHub's
`YYYY-MM-DD HH:MM:SS UTC` and RFC 3339 timestamps, with a 64-byte parsing bound.
No probe or secret read is added. Missing/invalid headers publish an unknown
expiry, not an assertion that the credential never expires. An already expired
credential cannot reliably publish its own warning.

The holds status payload gains `pat_expiry` with `expires_at` (RFC 3339 or null),
`threshold_days`, `repository`, `secret` and `settings_url`. At fewer than 30 days,
then at 7 days and 1 day, needs-you contains one `operator-action` card from source
`pat-expiry`. Its key and semantic identity include the expiry and threshold:
repeated passes retain that one card and its age, rather than append reminders.
Each threshold replaces the previous card. Rotation to a later expiry clears it;
an expired token stays at the 1-day urgency if it can still report. The usual
holds publication write/request/size limits apply, including preview's no-write
behavior and hourly confirmation. There is no unbounded reminder ledger.

The recommendation links to <https://github.com/settings/personal-access-tokens>
and says to log in as the bot, mint a replacement, then run:

```sh
gh secret set CGWALTERS_BOT_PAT -R cgwalters-forge/tracker
```

`gh` reads the replacement from stdin; do not put the token in a command argument,
issue, pass config or recording. The request descriptor's `rotate-token` action
is unsupported for automation: this is an operator action, **not** an executable
operator-action proposal or permission to read/write secrets. Secret names are
limited to 100 uppercase ASCII letters, digits and underscores (no leading digit)
to keep the copyable command shell-inert. No credential or mutation authority is
introduced. Recordings retain only the parsed expiry, never the header or token.

Prefer a **fine-grained PAT with a 60-day lifetime**, restricted to the resource
owner and selected repositories still needing it, where GitHub supports those
external operations. Do not assume a fine-grained token can act across unrelated
owners or on public repositories where the bot is only an outside collaborator;
verify the remaining upstream operations before replacing the current token.
The exact post-cutover permission list is not available in this checkout:
[tracker#1679](https://github.com/cgwalters-forge/tracker/issues/1679) is producing
that inventory. Do not substitute the pass's current broad in-org permissions
for the retained external PAT's scopes. Final scope documentation remains blocked
on that inventory.

Caller activation: `cgwalters-forge/tracker`, `.github/pass.json`, set
`holds.patExpiry` to the object above, retaining `holds.needsYou: true`, only while
the pass credential is `CGWALTERS_BOT_PAT`. The external control app in
`cgwalters-forge/review`, `src/github/holds.ts`, must parse `pat_expiry` and render
its `expires_at` (null as unknown) in status, and render `pat-expiry` cards as
manual rotation actions, not proposal application. That consumer is not in this
repository; its actual rendering and the final permission inventory remain
acceptance work for agent-board#998.
