# Overdue dispatch runs

> This text is LLM generated.

The concrete failure is an orphaned Actions run keeping a WIP slot forever,
even while provider quota is available. `reapOverdueRuns: true` opts the GitHub
pass into cancelling runs older than the existing seven-hour dispatch timeout;
it is off by default and refused on Forgejo. Use it only when the configured
dispatch workflow's legitimate attempts fit that timeout. `agent-board status`
always flags these runs as `OVERDUE (>7h timeout)` and includes `overdue` in each
agent run's JSON record; this diagnostic itself authorizes no cancellation.

After refreshing usage, cleanup lists only `dispatchRepo`'s `dispatchWorkflow`,
using the existing complete-list, request and time bounds. It rechecks at most
three overdue runs per pass, oldest run ID first, verifying the run and workflow
IDs before acting. Running attempts are timed from `run_started_at`; queued,
waiting, requested and pending runs from `created_at`. Unknown, malformed and
future clocks do not authorize cancellation. A completed or restarted young
attempt on the recheck is left alone. Each attempted cancel, including a failed
or ambiguous request, consumes one `--max-writes` step, not a dispatch. Preview
prints what it would cancel without writing. A cancellation request does not
free capacity: normal run/lease checks still hold the slot until completion
(or the existing all-jobs-ended proof above). Failures are reported, not counted
as reclaimed slots; more overdue runs wait for another pass.

PR follow-up remains the existing stage 2 mechanism: approved eligible clean
heads are enqueued when branch rules require a merge queue, with an expected-head
guard; conflicts use bounded rebase/fix rounds and failing checks use bounded
fix rounds. Stage 2 prints per-PR decisions or errors for the PRs it considers,
including approval, author, review, pacing, cap and exhausted-round holds;
unread or capped work waits. Status's `APPROVED` rollup
alone is not authorization to bypass those gates. Spare quota does not release
issue holds either; stage 4's `idle:` line names why capacity was unused.

Caller: in `cgwalters-forge/tracker`, `.github/pass.json`, set
`reapOverdueRuns` to `true`. No deployed caller configuration changes here.

Respect `needs-human`, `needs-design`, board Blocked, open dependencies, an open
PR for the issue or plan target, a run in flight, and the existing bot-PR/path
overlap hold, including draft rescue PRs. Keep explicit stacking semantics;
never guess a stack from overlap. An unreadable hold is not permission to start.
Check both the board issue and a plan's target; neither may escape configured
repositories. A plan names the issue it implements: one whose `item` is a
pull request is held for the operator (`needs-operator`, `its plan's
OWNER/REPO#N is a pull request; a plan names the issue it implements`), not
read as an unreadable issue; that is known only from one more read where
the issue read fails with `NOT_FOUND`. To avoid duplicate/conflicting work, pass always enables the
existing bot overlap check and conservatively waits when it cannot complete it;
this is stricter than standalone dispatch's best-effort heuristic. An implement
plan's stack and overlap are checked before a start's recheck, in an apply as
in a preview, so that a plan waiting on either is held for those reads alone,
never stopped by the budget a start needs; the dispatch checks both again on
what it reads then. Those overlap reads (a repository's open pull requests,
the runs in flight, a draft's facts and activity, an issue's text) are kept
for the next candidate that needs them until the pass writes anything, a
start included, so each is read once between writes rather than once a candidate.

With `overlap` set (agent-board#426), an open pull request of the bot's that
overlaps a start does not hold it when it is a draft or labelled `needs-human`
or `hold`, opened and last pushed to at least `overlap.staleDraftHours` before
the pass's clock (a draft or parked PR nobody moves races no run), or when every
path it shares is documentation (`*.md` or under `docs/`) and the issue is in the board's first
Priority option (such a conflict is cheap to resolve, and P0 work should not
wait on it). Commit authored/committed dates do not date head movement: an old
commit pushed now is fresh, including a force push. The idle rule reads GitHub's
authenticated repository activity for the current head repository and branch,
without actor, activity-type or time filters. It requires a complete single page
(fewer than 100 entries, no pagination link), an ordered change chain back to
branch creation, and the newest activity's resulting commit matching the PR head.
Missing, unreadable, truncated or inconsistent history retains the hold; labels,
comments and their update times are not head-change evidence. Each overlapping
pull request is judged alone, and any one not waived still holds the start;
a run in flight is never waived. A waived overlap is said as
`overlap ignored: OWNER/REPO#N: open pull request … changes …, but …`, kept
in the hold snapshot as kind `overlap-ignored` (not blocking, not the
operator's), and the dispatch record says it too, with a distinct reason naming
the parking label or draft state. The idle rule spends the allowance of forty
requests: one for a PR's draft/label/head facts (first 100 labels, no extra
pagination) and one for its branch activity, so at most twenty idle PRs can be
waived. A start's request reservation covers these reads; any past the allowance, and one that cannot
read, holds the start, as any unreadable overlap check does. The overlap
holds that remain move their pull requests on, or ask a person to, as
[blockers](blockers.md#blockers) says.

With no accepted plan, start one triage run if enabled and a slot/pool is
available, for an issue in the triage scope (below). It proposes an
implement plan, or explains a needs-design/human hold; it does not close
the issue itself. Record the question using the
existing dispatch claim protocol, not another scheduler marker. A completed run
without a usable plan remains visible for a person; do not automatically retry,
unless `triageFollowUpDays` is set. Then the triage brief asks for a
`schedule-triage` verdict, and once the run is no longer in flight the pass
reads the newest one the bot posted after the dispatch record, unedited but by
a writer; a visitor's comment is never a verdict. A comment by the operator
after a non-asking verdict (or after the record, with no verdict) triages the issue again.
Without `triageClose`, `done` and `obsolete` still ask the operator whether
to close. With it enabled, a close refused outside delegated harness routing
only for news since the verdict, a comment posted or edited or the issue
edited (below), instead publishes `needs-close`, with `operator: false`, the
verdict's receipt URL and the refusal reason: a triage can read that news,
the operator need not. Supervisor health raises this as a problem within its
existing bounded hold collection. It writes no comment, label or assignment,
including with `assignHolds`, and previews and retries retain the same
receipt. As with `needs-issue` below, a subsequent writer response, such as
the controller saying what remains, triages the issue again with that
response as its context, without a label removal; the brief names it. Run
bookkeeping and run output do not count (a supervisor note is run output),
nor does an operator question's hold (`ask create`). Any other refusal, an
issue not locked throughout its triage, no lock known for an earlier verdict,
a reopen, a visitor's or the supervisor agent's text, no triage settles, so
it still asks the operator as below, where `release_listed` can act on it.
No close check changes, and an old hold, labelled or assigned before, waits
on its person as before. Existing delegated harness routing is unchanged.

Otherwise `done`, `obsolete`, `needs-design` and `needs-operator` label it
`needs-human`, so it shows as the operator's ask, and post one comment
whose hidden first line, `<!-- agent-board-hold: verdict COMMENT-ID -->`,
names the verdict comment it holds, then a `**Decision needed:**` line with
the one decision wanted and its options (agent-board#826), then a sentence
linking the verdict and saying what releases the hold: one step of
two writes under `--max-writes`, neither made in a preview. For `done` and
`obsolete` the decision is whether to close the issue (close it, or comment
what remains), ending with why the pass did not (`triageClose` off, or the
check that refused it, below). For `needs-design` and `needs-operator` it is
the verdict's own `Decision needed:` line, which the brief asks the run to
put its one decision and options on, one line of at most 500 characters as
the needs-you list (above) reads a bot summary, with the verdict's
`Recommendation:` line after it where it has one, else a pointer to the
verdict. The needs-you list reads the hold comment, the newest summary, as
the hold's ask and recommendation. The label then
keeps the issue out of the follow-up. An asking verdict is answered when a
later comment by the operator or bot, unedited except by those writers,
is followed by removal of `needs-human`. Run status, hold, dispatch and plan
comments do not count as answers. This sequence uses the answer's creation time,
not its last edit: a later writer edit (including removing a plan block) does
not undo the answer and removal. A comment posted before the verdict does not
become an answer just by being edited afterward. With no newer plan, the issue goes back to
triage at once, the brief linking the newest such answering comment as its
decision context. A newer plan still dispatches normally. The pass reads at
most the last 100 label-removal events, within its existing request/time bounds;
without evidence of a removal after the answer, the same verdict labels it
and posts the hold comment again. The decision line names `rule answered-verdict`
when released for triage or `rule unanswered-verdict` when held again. This
uses the existing off-by-default `triageFollowUpDays`; it adds no option.

A `needs-issue` verdict means a plan needs a follow-up issue number, not a
human decision (agent-board#647). The brief asks for its repository, title
and body in the triage comment, without inventing a number. The pass
publishes a `needs-issue` hold with `operator: false` for the controller,
even after the cooldown; it neither labels nor assigns the source, including
with `assignHolds`. Supervisor health reports the hold as a problem, so the
supervisor sees it although the operator's queue does not. A subsequent
writer response releases the wait for triage, without a label removal. Run
bookkeeping and run output do not: status and cost lines, an agent's safe
output and a supervisor note. Its brief names that
response rather than a label removal or assignment. A newer accepted plan
takes precedence as usual. This is a
fallback only: it does not create an issue, enroll one on the board, or
resolve a temporary ID in a plan. A triage run cannot do that either:
tracker's triage bounds allow no `create_issue`, and agentic-job holds
`create_issue` to the run's own repository and refuses temporary IDs
(`#aw_`), so a plan cannot name an issue the same run creates. The pass must
not bypass that boundary by executing an agent's proposed issue creation
itself.

Mechanical follow-through policy (agent-board#728) is caller guidance, not a
default instruction in every triage brief. The example `operatorAsk.text` in
[`fixtures/operator-ask.json`](../../fixtures/operator-ask.json) asks harness work
to plan rebases, CI reruns, conflict fixes and stale-branch refreshes as implement
jobs, preserving existing `Signed-off-by` trailers and adding none. Without that
config, or outside its harness scope without
[`reserveOperator`](reserve-operator.md#reserving-the-operator), none of that project-specific
prose is added. The verdict protocol still defines `follow-through`: for work the run
did not plan, it labels
nothing: the issue is triaged again at once, the plan and brief saying it is
for that follow-through. A `follow-through` verdict on such a plan waits as
`partly` does, the two counting as one streak for its doubling wait, so they
cannot loop. An earlier `follow-through` verdict on an issue without the
pass's plan also waits. A run that still answers `done` for such work is
closed or held as before: only the brief steers it.

The concrete failure `operatorAsk` prevents is applying one caller's delegation
policy to another caller, or releasing an ask whose domain the brief requested
but the scheduler does not recognize. This optional trusted config key holds
both `text` (the policy prose) and `domains` (accepted `operator` verdict values),
plus an optional `harness` delegation policy.
It currently supports only GitHub and is refused on Forgejo.
It is off by default: an absent key adds no repository-specific ask policy and
never releases a wait merely because the repository is our own infrastructure.
Invalid config fails validation, with no fallback to a compiled policy. Text
must be nonblank and at most 4,000 characters; there must be 1–16 distinct domains,
each 1–64 bytes of lowercase ASCII letters or hyphens. Unknown fields are refused.
This is brief guidance and wait classification, not a grant of mutation authority;
existing dispatch, write and release caps are unchanged.

The concrete failure `operatorAsk.harness` prevents is automatically releasing
unrelated waits merely because a repository shares `dispatchRepo`'s owner.
Without this explicit opt-in, even a configured `operatorAsk` delegates no work.
The required fields of `harness` are:

- `repositories`: an explicit allowlist of 1–50 repository identities, distinct
  ignoring ASCII case. Listing one does not add it to `workRepositories`.
- `excludedLabels`: at most 32 labels, distinct ignoring ASCII case (an empty
  list is allowed). Each is nonblank, at most 50 bytes and contains no controls.
- `foreignTargetLabelPrefix`: a nonblank prefix, at most 50 bytes without
  controls. A label with this prefix and a nonempty suffix naming another owner
  than the issue repository's owner excludes the issue. Prefix and owner match
  ignoring ASCII case; the dispatch repository's owner is irrelevant.
- `replanText`: nonblank guidance of at most 4,000 characters. It starts the
  replan comment and identifies that replan for the existing once-then-backoff
  behavior. Changing it can start a new replan streak.

With `operatorAsk.harness` set, delegated harness work waits on
the operator only for the caller's domains (agent-board#778, #787, first policy
moved under #788). A harness repository
is an allowlisted work repository that is neither in
`pr.noMerge` nor a midstream fork stage 2 read (none where `midstream` is set
and its read failed). All labels must have been read, with none matching
`excludedLabels` or the foreign-target rule. The example retains
`operator-action`, `decision`, `question`, `review-draft` and `target:`;
these conventions are not defaults in the binary. On harness work (on every
item with `reserveOperator`) the triage brief adds the configured text, and says that an operator-domain
decision is answered `needs-operator` with `"operator"` in the same JSON
block, one of the configured domains. A `needs-operator` or
`needs-design` verdict without one, as a follow-up or an earlier verdict,
labels and assigns nothing: the issue is triaged again at once, its plan
starting with `replanText`, and a verdict on such a
plan waits as `partly` does, sharing its doubling wait (`…, harness work held
for no one; triaged again from …`). Only a verdict naming its domain is asked
of the operator. `done` and `obsolete` are not a close for them to confirm
(agent-board#826): as a follow-up, with `triageClose` the issue is closed as
below. A close a check below refuses is planned again once, with
`replanText`, so that a fresh verdict with nothing after it may close;
refused again, or not made without `triageClose`, it waits as `partly` does,
saying why (`…, harness work held for no one; not closed: why; triaged again
from …`), and with nothing changing it waits so until someone comments or
closes it: a hold for no one, published but not in the operator's queue. As
an earlier verdict, whose run no lock is known to have covered, the issue is
triaged again with `replanText`, and the pass's own triage then closes it. A
standing hold on such a verdict is released as any other harness wait
(below).

For [tracker#1445](https://github.com/cgwalters-forge/tracker/issues/1445), set
`cgwalters-forge/tracker`'s `.github/pass.json` key `operatorAsk` to the object in
[`fixtures/operator-ask.json`](../../fixtures/operator-ask.json), after bumping its
agent-board pin to a release containing the harness-policy extraction. The caller
must review `operatorAsk.harness.repositories` as its explicit delegation list;
the example does not automatically include other same-owner repositories.
The value asks only about big-picture architecture for our own
infrastructure, plus the unchanged posture list: upstream posting (`upstream`),
midstream promotion (`promotion`), credentials (`credentials`), broker policy
(`broker`), rulesets and bypasses (`ruleset`), spending caps (`budget`), security
disclosure (`security`), and target repository bounds (`bounds`). Architecture
uses `architecture`. Everything else takes the recommended option and records
why. The fixture is an example caller value tested here, not a built-in default;
no tracker config or pin is changed in this repository.
