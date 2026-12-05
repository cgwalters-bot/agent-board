# Stall alarms

> This text is LLM generated.

Holds the pass logs accurately on every run can still be a stall nobody
sees: one refused epic plan once held nine others for over 30 hours
(agent-board#453). So, wherever `holds` is set (agent-board#454), the pass
reads its published snapshot before it builds the next, and carries two
times over from it. Each hold's `since` is the published one's where the
same hold was there: the same `item`, `epic` and `kind`, and the same
`reason` once each RFC 3339 time in it (`2026-10-28T18:24:18Z`, with or
without fractional seconds or an offset) is set aside, so that a hold whose
only change is a time is not new, while a new plan (`plan 6477159836@T`
after `6477159835@T`) is. Otherwise `since` is the snapshot's `at`. A pass
whose stage 4 did not get as far as its candidates (`candidates` null: the
WIP limit, pools or the budget held every new run) keeps the published
item holds, and the entries for parents that are not live epics, as they
were, as the last it read, with any alarms already raised on them, so that
a WIP-full pass does not start their `since` again; it raises no new alarm
on a hold it did not read. The pass's `progress_at` is the snapshot's `at`
where this pass, applying, started a run that did not fail to start and
that `--max-dispatch` did not hold (stages 2 to 4, `started` above), applied an epic plan that changed something, or merged
a pull request or added it to a merge queue; otherwise the published
one's, or `at` where there is none. A time that does not parse, or is later than
`at`, carries nothing over. Either alarm is one more entry of kind
`stalled`, with `operator` true so that the control app shows it as the
operator's, and a `stall …` line in the pass's log:

- **The same hold too long.** A hold of kind `other`, `unreadable` or
  `overlap`, the ones that say the pass itself is stuck, on an epic stage 3
  holds or on a candidate at the board's first two Priority options (P0
  and P1; those names where stage 4 did not read the board), that has had
  the same `since` for `stall.holdHours` or more. Its alarm follows it, on
  the same `item`, `url`, `epic` and `priority`, `since` the hold's, and
  says `stall hold [epic ]OWNER/REPO#N: the same hold for H hours or more,
  since T: REASON`, the reason with its times as `<time>` and cut to 300
  characters. Past ten such alarms, one more entry on the holds issue
  counts and names the rest, which have their lines. Holds that wait by design are exempt: every hold that
  already waits on the operator, and `needs-human`, `needs-issue`, `needs-close`,
  `needs-design`, `blocked`, `closed`, `waiting-on`, `pr-open`, `in-flight`, `dispatched`,
  `triage-cooldown`, `epic-not-live`, `outside-epics` and
  `overlap-ignored`. So is an `overlap` hold whose every pull request this
  pass saw move, or wait on a person ([blockers](blockers.md#blockers)): the pull
  request's own line, and then its one card, says it in place of an alarm
  on each item it holds.
- **No progress.** Where stage 4 has candidates free to start and
  `progress_at` is `stall.idleHours` or more before `at`, one entry on the holds issue
  itself (`item` `holds.repository#holds.issue`, its `url`), `since`
  `progress_at`: `stall idle: no apply, dispatch or merge for H hours or
  more, since T, with N candidate(s) free to start; see the pass log URL`.
  A candidate is one stage 4 ranked (not a child under a parent that is
  not a live epic, nor an item it could not read before ranking), and it
  is free unless held for a reason that waits by design, or on the
  operator, as above: one in flight, with a pull request open, or
  waiting on another is no stall. Past a hold of every new run (`pools`
  partway through, say) only those held for a reason that stalls count. The log is the
  GitHub Actions run of the pass that first said so (none outside one),
  kept while the alarm stands, since the control app links only an
  item's own issue.

Neither reason counts the hours gone by, so a snapshot that stays stalled
stays the same and is not published again. Each pass works the alarms out
afresh, so one clears itself once its hold changes, or once a pass makes
progress or has no candidate free to start. A preview says them too but never makes
progress of its own.

Past the snapshot's [cap](needs-you.md#decisions-and-review-draft-inbox-sources), the holds the first alarm watches
(of a kind that stalls, on an epic or at P0 or P1, not waiting on the
operator) are left out only after every other hold that does not wait on
the operator, and the alarms after them, each together with the hold it is
on, then the two on the holds issue, so that alarms never keep the holds
from being published and no alarm is kept without its hold. A hold left out
loses its `since`, so its clock starts again, but only once every hold that
goes before it is out. The stalled holds past ten, which only the holds
issue's alarm counts, go with the watched holds, before any alarm, and that
alarm's count falls as they are left out.

`progress_at` is kept only in the published comment, so the holds publish
of a pass that made progress may go one past `--max-writes`
([what is built](built.md#what-is-built)), which an epic plan's apply often fills.
A pass that made progress and publishes nothing all the same (stage 3 or 4
failed, its request or time budget is spent, `--max-writes 0` held it, the
write failed) loses it: the next pass that publishes may raise an idle
alarm from the older `progress_at`, which the next pass that makes progress
clears.

## Stalled-head reporting

On GitHub, `pr.stalledHeadReports` adds a `; stalled-head: ` JSON suffix to the logs
of up to that many (at most three) ordinary `needs-human` stops per pass, in
poll order. It is off by default. A stop is reported when the PR's ordinary
fix rounds are spent: the budget is exhausted with checks still failing, or
the last ordinary round's run ended without pushing a new head. The
diagnostic round does not count as an ordinary round. The record names the
repository, PR, exact head, ordinary fix rounds used and their configured
limit, the fix marker's `diagnosed` flag, any run ID already in the bot's fix
marker, the failed checks, and `linked_issue`: the number of the one issue in
the PR's repository that the PR closes, by a complete closing-references
page, else null. `diagnosed` records that the diagnostic round
was given, and is set before its dispatch, so it is not evidence that a run
started. The failed checks are those the stop judged; for a promoted fork PR
they may be the upstream publication's, named with an `upstream owner/repo#N: `
prefix, so the receipt does not attest that they ran at `head`. A check's `untrusted_reported_url` is the
integration's reported URL, or null if none was reported. It need not point to
a job log or even to GitHub; do not fetch it automatically. The `mode` field
distinguishes `preview` (a stop the pass would take) from `apply` (a stop it took).
Only public PRs in the caller's own space are reported. Apply omits the
receipt if the existing pre-write reread cannot confirm the same open,
public head and a complete label page without `needs-human` or a hold. Explicit `--pull`
runs and already held or labelled PRs are not reported. An empty last round
that `pr.supervisorHolds` turns into a supervisor stop is reported too. Read
receipts from the command's stdout, not a combined job log. The stdout
renderer escapes the delimiter's colon as `\x3a` in all diagnostic prose,
even when there are no receipts. A receipt starts at the delimiter's first
occurrence on its line. Parse the JSON after that delimiter; Actions command
introducers are escaped on the wire without changing decoded string values.

The receipts are a lossy, capped sample, not a complete feed: stops past the
cap and stops a pass caps or holds are not reported, a PR already stopped is
not reported again, and nothing records which heads were reported. The log is
informational, not authorization to act on a PR.

This only annotates the poll's output. It adds no API reads, PR writes, or
start reservations. Repeated-review classification is deferred.

## Stalled-head diagnosis

`pr.stalledHeadDiagnoses`, a pass option of at most `pr.stalledHeadReports`
that defaults to 0 (off), implements the PR-head part of the
[stalled-item diagnosis](../design.md#stalled-item-diagnosis) contract. After
stage 4's last start, the pass takes the pass's receipts in order. It starts a
diagnosis for up to that many of them, and each start counts against
`--max-dispatch`. A receipt with a null `linked_issue` starts nothing. For the
others, the pass reads the linked issue's comments. A receipt is skipped when
the bot already left a comment there that starts with
`<!-- agent-board-diagnosis: owner/repo#PULL@HEAD -->`, so each PR head is
diagnosed at most once, and a new head is a new subject. Otherwise apply posts
that marker comment first, then dispatches a `research` run on the issue with
runner profile `diagnosis`. If the caller refuses the start, the pass deletes
the marker again. If the start's outcome is unknown, the marker stays. A
preview reads the comments and writes nothing. The pass does not read the
issue's state, so a closed linked issue is diagnosed too. Receipts come only
from our own space, and the stage checks that again before it writes.
The run's brief names only the PR, its head and its round counts, never PR,
review or check text, and it asks for one advisory comment that names an
option from the design's fixed menu.

The ordinary research job can publish to arbitrary items in the target
repository. The option is therefore safe to enable only once the caller defines
a `diagnosis` profile whose only outputs are one comment on the dispatched
issue and noop. The pass acts on no PR. A `Part of` link, hold-class subjects
and issue creation are not implemented.
