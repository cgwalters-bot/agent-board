# Midstream issue migration

> This text is LLM generated.

The threat is moving an issue out from under a job or retargeting it from
untrusted issue prose. `agent-board migrate midstream-issues` is a standalone
maintenance command, **not** a pass stage. Nothing invokes it automatically.
It previews by default against the caller's existing pass configuration:

```sh
agent-board migrate midstream-issues --config .github/pass.json --max 10
```

Only the currently topic-admitted midstream forks are possible destinations.
The existing organization resolver is reused; issue text cannot enroll a fork.
Open issues in `dispatchRepo` must have exactly one item on the configured
project. Whole `Target:`/`repo:` lines, `target:` labels, the accepted plan's
`repo`/`target_repo`, and a known fork's title prefix contribute evidence.
Unknown or conflicting evidence holds, rather than giving one source precedence.
The `target:` label key is ASCII case-insensitive, like the body-line keys:
`TARGET:ostree` must not be ignored in favor of a conflicting `bootc:` title.
Unknown or empty targets still hold, including with a case-variant label key.
Epics, infrastructure/harness labels, operator decisions and the configured
operator-ask exclusions hold. No prose/model classification is used.
An unlabeled parent can otherwise look like ordinary single-project work and
be moved out of tracker. To prevent that, any issue with sub-issues also holds,
including parents whose children are all closed. The existing source snapshot
reads only `subIssues(first:1).totalCount`, not child bodies or extra pages;
missing, null or invalid counts hold rather than implying a leaf. Apply rechecks
this evidence before recording transfer intent. A leaf with its own parent
remains eligible, subject to the other checks and parent-link preservation.
An epic awaiting its first child can also lack labels: an `agent-board-epic-plan`
fence in the body or a comment weighed by the accepted-writer rules holds it in
tracker, even if the fenced JSON is malformed. Untrusted comment authors do not
gain a migration veto. This uses the existing body/comment reads and is rechecked
during apply preflight, before transfer intent is saved.

Each line identifies the source, destination (or `unresolved`), upstream
association and refusal cause. Only `Upstream: #N` is accepted, using #949's
parser and the validated fork parent for its repository. One distinct issue URL
under that parent can supply a missing association; conflicting references hold.
Repository names in those URLs are matched case-insensitively, as on GitHub:
changing an owner's or repository's letter case cannot hide a missing association,
conflict or malformed issue number. Other repositories do not supply associations.
When only a URL supplies the association, preview holds with the `Upstream: #N`
line the maintenance operator must add before retrying. The command never
rewrites issue bodies: GitHub does not document a conditional issue-body update
that protects concurrent human edits. It never emits the old qualified
`Upstream: OWNER/REPO#N` syntax.
Disabled issues, archived destinations, inaccessible repositories and incomplete
metadata hold; this command never enables issues or changes repository settings.
Partial GraphQL errors in the project issue listing stop the whole command, even
when other items on that page are readable. Otherwise an incomplete inventory
could look like a complete preview or permit transfers from a partial apply list.
Every page must succeed before candidate previews, journal saves or transfers;
the existing 20-page and shared request limits still bound discovery.
Null, redacted or unknown item content and unreadable issue states also stop
discovery: they cannot prove that an entry is unrelated to the migration.
Readable pull requests, draft issues, closed issues and issues outside tracker
remain non-candidates. This uses the same listing, without additional requests.

Apply is an explicit operator maintenance operation, using the configured bot
identity and a durable journal outside version control:

```sh
agent-board migrate midstream-issues --config .github/pass.json --apply --max 1 --state /path/to/migration.json
```

`--max` must be positive; preview defaults to one. Each transfer is one existing
write-cap step. The entire
command shares the pass's 650-request/15-minute envelope. Source content,
accepted plan, admission and destination metadata are rechecked before writing.
Any open PR or active Actions run in the source, destination or upstream parent
holds all work for that repository. Open closing-reference or cross-referenced
PRs in any repository also hold; incomplete reference reads fail closed.
Accepted comment plans and any body plan fence hold: moving them alone would
leave scheduler identity checks stale. Body fences hold even with `bodyPlans`
disabled. There is no automatic plan rewrite or exemption for finished plans.
Regression tests introduce an accepted comment plan between discovery and the
apply reread: even a plan for the same fork stops before saving transfer intent;
a conflicting target or wrong issue identity also stops without a mutation.
Run during a maintenance window with dispatch paused;
these checks are not a distributed lock against another controller starting work.

For a planned issue, the maintenance operator must first retain the old plan and
its dispatch history for reference outside executable plan fences, then retire
all accepted source comment plan fences and any body plan fence using their
authors' normal editing process. Preserve a structured target on the issue before removing its only
routing evidence. Preview again; do not clear a hold by changing admission or
discarding the journal. After a verified transfer, use the journal's canonical
repository and new issue number to review and post a replacement plan under the
[job-plan contract](../job-plans.md), omitting a now-redundant `target_repo`. Keep
dispatch paused until that plan and the retained board/Priority/parent state have
been checked. This handoff is manual; the migration neither edits plan comments
nor posts new ones.

GitHub issue transfer preserves comments and redirects; no copy-and-close path
exists. The stable issue node, exact board item/project identity, Priority value,
parent, labels, assignees, milestone and issue content are verified afterward. Destination
labels must contain every source label by name, and a source milestone must
match a destination milestone's title and due date; missing or incomplete
metadata holds before transfer. Apply rereads destination identity, parent,
topic admission, archive state and issue availability before recording intent:
an initially eligible fork is not sufficient if its metadata changes during
preflight. Regression tests change those facts between discovery and revalidation
and require no transfer or pending receipt. These reads are not an atomic GitHub
transaction; a change after the final read remains a race. This follows GitHub's
[transfer retention rules](https://docs.github.com/en/issues/tracking-your-work-with-issues/administering-issues/transferring-an-issue-to-another-repository).
Losing assignment during transfer must not silently turn owned work into unowned
work. The existing snapshot reads at most 100 assignee IDs and requires a complete
connection; missing or incomplete evidence holds. Stable user IDs are compared as
a set before transfer and afterward, so ordering and login renames do not matter.
Changed assignments during preflight stop before intent; changed or unreadable
assignments afterward leave the intent pending and stop further transfers.
To avoid transferring an issue that would lose its owners, the existing destination
metadata query also reads up to 100 assignable user IDs for assigned issues.
Every source assignee must be eligible; missing, malformed or truncated eligibility
evidence holds. This is checked in preview and again before apply records intent,
without an extra request or pagination. Unassigned issues skip this read. A fork
with more than 100 assignable users conservatively holds assigned issues until a
future bounded lookup supports it. Eligibility can still change after preflight;
readback detects loss but does not automatically restore ownership. Investigate
and restore ownership before resuming after a failed preservation check.
Older journals without `before.assignees` are refused, not interpreted as empty
assignments. Retain those journals and reconcile their transfers manually using
the original ownership evidence; do not invent an empty set to bypass the check.
Priority evidence must distinguish an unset value from an unreadable field entry.
The bounded field-value read requires typed entries, readable single-select field
names and a complete Priority option ID/name when set. Missing evidence holds
before intent; unreadable readback or recovery leaves the receipt pending and
stops the batch rather than certifying preservation. Other field types are not
Priority and remain outside this preservation contract. The journal's Priority
representation is unchanged, so existing pending receipts can still reconcile.
Parent links are verified by stable issue node ID, not URL: a parent repository
rename must not strand an otherwise preserved transfer. The journal retains the
original parent object, and pending entries use the same identity comparison on
restart. A removed or different parent still stops verification, as does malformed
parent evidence (a non-null parent requires both an ID and URL). Preflight still
requires the complete source snapshot to be unchanged.
An issue closed after transfer must not strand a pending receipt and block the
remaining batch. Immediate readback and restart reconciliation therefore accept
either `OPEN` or `CLOSED`, while still verifying identity and every preservation
field above. Missing or unknown state remains an error. Source admission and its
last preflight recheck still require `OPEN`; closing an issue never authorizes a
new transfer. Recovery does not reopen issues or retry transfers, and preview
recognizes a closed destination without marking its journal entry complete.
The new URL/number is recorded
as the canonical identity, not assumed equal to the source number. Each
source or destination snapshot accepts owner/repository letter-case differences
between its GitHub issue URL and repository metadata. The HTTPS GitHub host,
`/issues/` path and exact issue number must still match; a different repository,
PR URL or suffixed number remains a hold. This avoids refusing an otherwise
preserved transfer solely because the URL spells the repository differently.
A pending
intent is synced before any forge write. A timeout is reconciled by node ID before
any further transfer; a confirmed transfer is not resent. Open or unreadable PR
references prevent starting a transfer, but do not prevent recognizing one that
already happened: post-transfer
verification and pending-intent recovery still require the original identity and
preservation evidence, not idle work. A PR opened after transfer must not strand
an otherwise preserved issue in recovery. No transfer is retried by this recovery.
Failed preservation or unresolved results stop the run, leaving its intent for
investigation. An unresolved
intent still at the source is **not** automatically retried: inspect GitHub and
resolve that entry before authorizing another attempt. Keep the journal for
retries; do not delete it to work around a hold. An exclusive local journal lock
prevents concurrent applies using the same state; a crashed run can leave a lock
which also requires inspection before removal.

The lock path replaces the journal's extension with `.migration-lock` (for example,
`migration.json` uses `migration.migration-lock`). A refused second apply leaves
the existing lock and journal untouched. Ordinary command errors release only
the lock that command acquired; preview does not acquire or remove an apply lock.
CLI regression tests cover these local failure paths and reject missing apply
bounds, zero caps and apply combined with recording/replay before configuration
or credential lookup. They do not establish live transfer readiness.

`--record FILE` captures a read-only preview; `--replay FILE` repeats it without
credentials. Both conflict with apply. Recordings contain issue/comment bodies:
review them before publishing. Synthetic failure tests cover timeouts, refusal,
stale sources, incomplete reads, cap exhaustion and changed destination numbers;
they do not prove GitHub preserves board state in a live transfer.
Upstream URL evidence must not silently truncate a malformed issue path to a
different issue number: `/issues/42oops`, `/issues/42/43` and encoded suffixes
hold even when `Upstream: #42` is present. Query strings and fragments directly
after the number, trailing prose punctuation, Markdown link destinations and
angle-bracket autolinks remain accepted. Bare URLs wrapped in emphasis are
conservatively held; use a Markdown link or autolink instead. Correct malformed links before
retrying; preview and apply both hold without editing the body or recording
transfer intent.
Batch recovery tests restart from the bytes accepted by the journal save callback,
including a failed completion save after GitHub has already moved the issue. A
pending first transfer blocks the second candidate until preservation is verified;
reconciliation never resends the first transfer. Preview can report reconciliation
without saving it or transferring the next candidate. Apply saves the reconciled
canonical identity before advancing, and only new transfers consume `--max`.
If that reconciliation save fails, the command stops before the next transfer.
The regression matrix also rejects this save on two successive process restarts:
the durable pending bytes remain unchanged and no new transfer occurs until saving
succeeds. A `reconciled` output line reports readback, not proof that
the subsequent journal save succeeded; retain the journal and check the exit status.

## Live caller preview

On 2026-12-01, the migration at agent-board `b03851d` completed a read-only
preview against the [pinned tracker caller configuration][preview-config]. It
ran with `--max 650` and without `--apply` or a journal. No issues were eligible
and no writes occurred. This is a snapshot of the configured project's open
tracker issues, not an inventory of every issue in tracker or a rollout approval.

Only three issues resolved to a destination. All three stayed in tracker because
their source plans require a replacement-plan handoff; their upstream
associations were not resolved by the preview.

| Tracker issue | Selected destination |
| --- | --- |
| [#163](https://github.com/cgwalters-forge/tracker/issues/163) | `cgwalters-forge/osbuild` |
| [#982](https://github.com/cgwalters-forge/tracker/issues/982) | `cgwalters-forge/ostree` |
| [#1243](https://github.com/cgwalters-forge/tracker/issues/1243) | `cgwalters-forge/ostree` |

The remaining holds are grouped below by the reason reported first. Their
destinations and upstream associations were unresolved. A hold is not a
recommendation to clear it: cross-project epics, operator decisions and forge
infrastructure stay in tracker.

| Hold reason | Tracker issue numbers |
| --- | --- |
| Epic plan | 15, 57, 160, 330, 331, 332, 333, 596, 674, 677, 680, 766, 786, 890, 939, 976, 1215, 1224, 1311, 1356, 1396, 1456, 1599, 1671, 1694, 1724, 1727, 1736, 1973 |
| Parent with sub-issues | 25, 33, 42, 97, 571, 1171, 1572, 1787, 1919 |
| `needs-design` exclusion | 693, 768, 769, 770, 771 |
| Ambiguous or unadmitted target | 16, 27, 37, 40, 68, 84, 103, 104, 185, 208, 235, 252, 258, 266, 281, 313, 315, 383, 384, 452, 519, 524, 569, 633, 634, 1160, 1430, 1439, 1497, 1522, 1523, 1623, 1754, 1785, 1814, 1824, 1884, 1885, 1893, 1894, 1923, 1946, 1955 |
| Conflicting target evidence | 90, 99 |
| No structured target evidence | 584, 1005, 1022, 1205, 1223, 1227, 1228, 1229, 1231, 1232, 1242, 1245, 1246, 1284, 1289, 1324, 1342, 1358, 1360, 1384, 1429, 1458, 1465, 1490, 1526, 1581, 1614, 1679, 1687, 1712, 1714, 1730, 1732, 1733, 1739, 1758, 1760, 1832, 1843, 1844, 1846, 1854, 1858, 1869, 1871, 1881, 1920, 1922, 1953, 1957, 1991, 1992, 2012, 2017 |
| Accepted plan issue number mismatch | 21, 24, 52, 66, 86, 102, 247, 248, 249, 485, 1189, 1212, 1268, 1309, 1519, 1527, 1769 |
| In-flight or unreadable linked PRs | 1550 |
| In-flight cross-referenced PR | 1574, 1638, 1725, 1729, 1731, 1813, 1966, 1967, 1975 |

No transfer was attempted. Keep [agent-board#942][acceptance-issue] open until a
separately authorized, journaled transfer with `--max 1` in a paused-dispatch
maintenance window verifies that the old URL redirects and that comments, the
board item, Priority, the parent epic and the upstream association survive.
Record any failure and reconcile the journal before attempting another transfer.
Rollout also needs operator-enabled fork issues where disabled, admission of
missing work targets through the existing configuration process, and manual plan
handoff for planned issues. The `target_repo` staging contract remains necessary
for issues-off forks. This is part of
[tracker#1599](https://github.com/cgwalters-forge/tracker/issues/1599).

[preview-config]: https://github.com/cgwalters-forge/tracker/blob/9cda5750ef5c08b08a0357a5b7371f8064e13587/.github/pass.json
[acceptance-issue]: https://github.com/cgwalters-forge/agent-board/issues/942
