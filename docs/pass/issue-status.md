# Living issue status (GitHub)

> This text is LLM generated.

The concrete risk when replacing dispatch and apply comments is losing their
replay guards and starting the same work twice. `livingStatus` is an optional
**durable state file path**, off by default. With it, pass-owned job-plan
comments, dispatch notices and epic apply receipts share one bot-owned status
comment per issue. Its sections show the current plan's prose, the last dispatch
and run link, and the last apply's prose. Machine plans, confirmed actions and
fingerprints stay in that local ledger, not in the comment. A small hidden
state reference identifies the ledger revision; it contains no action lists or
closed-issue inventory. A missing or stale ledger causes refusal, not a fresh
start that could repeat a dispatch or apply.
Existing issue bodies, sub-issue links, labels and Project writes are unchanged.

The pass writes the ledger atomically and syncs it before sending each comment
write. Its existing protocol readers see the saved records, each linked to the
same public comment. A no-change pass sends no comment write; a new plan or
dispatch edits that comment. `writes saved by edit: N` counts comment POSTs
replaced by PATCHes, **not** API requests avoided: edits still consume the existing
write and request caps, and the normal overhead counts their actual HTTP methods.
Discovery uses the existing bounded comment scan. Failed public edits remain pending in the
ledger and are retried within the write/request caps after re-reading the issue's
bounded comment history to verify ownership; this never replays apply actions.
Public prose is limited to 2,000 characters per
section; the ledger is limited to 1,000 records, 1,000 known comment references
and 4 MiB and the comment to 60,000
bytes, and refuses further
growth rather than evict replay guards.

The first bot-authored marker comment determines the public id, not the cached id. Both
`<!-- agent-board-status -->` and the original versioned marker are recognized.
Old embedded-record comments are imported on the bounded GitHub scan, then edited
to remove the full records. Later duplicates
are merged into the first before being minimized, within the existing request and
write caps. Their last validated references remain in the ledger so a minimized
duplicate cannot block discovery after the authoritative comment advances.
Foreign or unknown editors still cause refusal: this prevents someone
else's edits from becoming trusted machine records. Legacy prose-only comments
keep their sections, but machine records lost before this format cannot be recovered.
Keep applying passes serialized (discovery and POST are not atomic), and retain
and back up the ledger across runs. After migration GitHub cannot recover lost
machine state: restore the durable file before continuing. Failed public edits
can be retried without replaying apply actions. State paths may not be symlinks and
their canonical destinations must differ. Standalone dispatch
and epic apply refuse a living-status issue without its configured pass. Do not
turn the option off on an issue that has adopted it.

## Historical comment cleanup

The concrete threat is hiding the only dispatch/apply replay evidence, or hiding
a human's or foreign editor's words as though they were obsolete bot protocol.
`cleanupHistory: true` is a separate, default-off GitHub option and requires
`livingStatus`. It only cleans issues whose authoritative status was discovered
in the pass's existing bounded comment reads; it does not launch a history sweep.
Preview lists `would minimize OUTDATED` candidates without changing the forge or
the ledger.

After a complete history read, authenticated bot-owned, self-contained dispatch
records, fenced epic-apply receipts and valid job plans are copied verbatim into
the ledger, with their original URLs and timestamps. This preserves logical plan
identities and full replay guards, not just the last displayed prose. Missing edit
facts, unknown/foreign editors, mixed protocols and unrecognized or malformed
records are not admitted. Historical job plans need a strictly newer trusted plan;
ambiguous plan evidence holds plan cleanup. The current plan and authoritative
status are never minimized.

Legacy split epic applies are eligible only for a complete `Applied.` receipt
with a timestamped plan identity and completion line, followed in comment order
by exactly one separate fingerprint with that same completion line. The ledger
keeps both original comments and their provenance, not a converted receipt. Both
must independently be authored by the bot and either explicitly unedited or last
edited by the bot. Supported action lines are issue creation, comment POST, issue
PATCH, link, enrollment, Priority, and already-closed confirmations. The
fingerprint must be a sorted, unique list of lowercase issue references and
`OPEN`/`CLOSED` states. Its completion line can stand alone or repeat the receipt's
exact action log. Bare/in-flight claims, stopped applies, competing claims or
matches, unmatched fingerprints, mixed or malformed content, and human or
unverified edits are not cleaned up. A competing claim can be another live
comment or a receipt kept only in the ledger. An unreadable claim by the operator
or bot holds the issue's pairs, just as it holds apply replay. Other authors'
comments do not compete. A split marker on any other record keeps that record
visible too. Epic-plan cleanup is deferred.

When the latest apply is a split receipt, the public status shows its completion
and action lines under **Last apply**. If the action log does not fit, the status
notes that it was shortened and links to the full original receipt.

GitHub still returns minimized comments to receipt readers. The reader keeps the
sources in their original order, without adding a second copy from the ledger.
On a later complete scan, if either archived source is missing or changed after a
confirmed public status covered the import, the pass refuses that history rather
than dropping the claim or reviving a superseded fingerprint. This also holds if
publication was interrupted after it was attempted. Restore or inspect the
original evidence before applying on the issue again. An import for which no
status write was attempted is dropped and judged again from its sources.
If only the status is missing and the archived sources still match, the pass can
recreate the status; no further minimization occurs without publication.
A new competing comment does not invalidate unchanged sources for readers, but
does hold further minimization of the pair.

Cleanup waits until the ledger is synced and its authoritative public status edit
is confirmed. Each candidate is re-read with its ownership, editor, body and
identity facts before reversible **OUTDATED** minimization. For split receipts,
that final read checks both sources and the authoritative status together.
Uniqueness is checked on the preceding bounded history scan; a concurrent
comment can arrive after it. GitHub does not offer a conditional minimization,
so the reads and mutation are not atomic. Nothing is deleted.
The existing request/time limits and write caps include publication, failed writes
and minimizations. Ledger limits refuse growth rather than evicting replay guards;
incomplete pagination holds cleanup. Interrupted publication or minimization can
be retried; already-minimized comments consume no further writes. Keep the ledger
backed up and applying passes serialized, as for living status itself.
Confirmed minimizations are retained within the ledger's 1,000-ID bound so a
completed prefix cannot spend every later pass's read budget; a comment manually
restored afterward stays restored. A recovered receipt's newer durable revision
takes precedence over its unchanged historical source, which then stays visible
unless exact coverage can be confirmed again.

Caller follow-up in `cgwalters-forge/tracker`, `.github/pass.json`: retain the
durable `livingStatus` path and set `cleanupHistory` to `true` only after adopting
this revision and reviewing preview candidates. No caller configuration,
credentials, permissions or agent-output mutation authority is changed here.

Agent-board#880 remains open for caller activation, the conservative exclusions
above, and agentic-job/agenthome run-findings and verdict integration. This does
not change agentic-job run hand-backs or publish findings/triage verdicts into the
status. Forgejo refuses both options. Caller activation for living status:
`cgwalters-forge/tracker`, `.github/pass.json`, set `livingStatus` to
`.state/living-status.json`; applying passes must still be serialized.

The supervisor's public epic-health census reports an explicit warning for these
issues: it cannot infer machine progress from prose without the pass's ledger.

## Observed issue pull requests

With `livingStatus` configured, stage 4 records each considered issue's linked
PRs in that same durable ledger and shows their URLs and observed open, closed
or merged state in its status comment. Discovery combines closing references,
GitHub's cross-reference timeline (including `Part of`, `Fixes` and ordinary
PR-body mentions) and the open upstream PR from verified promotion handoff
evidence. Links are sorted and deduplicated. This is an observation, not a
pushability claim: a visitor's mention must not become authority to stop work or
write a branch. Existing scheduling and promotion guards remain unchanged.

This uses the existing off-by-default `livingStatus` setting, not another switch.
Only issues reached by scheduling are refreshed, after all scheduling decisions
and starts, so optional discovery cannot spend their read capacity. WIP, pacing
and scan bounds may defer others. Each observation reads at most
three timeline pages of 100 events within the pass's existing request/time
budget. Missing, malformed or incomplete reads leave a warning without
replacing its last complete inventory. Tracking failures are warnings, not new
scheduling holds: visitor-controlled history cannot veto an authorized start.
Cross-repository links are published only after a bounded metadata read confirms
the repository is public; private sources are omitted, and missing visibility
evidence keeps the prior inventory. These reads share the same pass budget and
are made once per distinct linked repository in an observation.
The ledger permits at most 400 PRs per
issue, 1,000 issue entries and its existing 4 MiB total; the public comment
keeps its existing 60,000-byte cap. Tracking edits and tracking-only status
creation use the existing ownership recheck and write caps. Preview reads the
links but does not update the inventory or public comment.

This is the tracking-first slice of agent-board#961. It does not dispatch onto
these PRs or grant new write access. Read/write attachments, direct continuation
of an upstream PR through its fork head, and a checked run-output protocol for
registering an otherwise undiscoverable PR remain follow-ups to agentic-job#3692.
The inventory includes a verified open upstream promotion target, but does not
yet persist the promotion's fork-to-upstream relationship as a separate edge.
Caller: `cgwalters-forge/tracker`, `.github/pass.json`, `livingStatus` =
`.state/living-status.json`, with the same durable storage and serialization
requirements as above.
