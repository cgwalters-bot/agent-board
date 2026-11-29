# Blockers

> This text is LLM generated.

An overlap hold keeps an issue waiting for the bot's open pull request that
changes what its run would. An idle draft or PR labelled `needs-human` or `hold`
can be waived by `overlap.staleDraftHours`, as above. Other stopped PRs still
hold; the stall alarm used to say the same thing once for every item held
(agent-board#482: a broker pull request conflicting since 19 October held three issues). With
`overlap` set, each pull request stage 4's overlap holds name is looked at
once a pass, however many items it holds, after the candidates, and either
moves on or gets one card. The hold itself stays: its items wait as before.

The pass moves only what it follows. In a repository in `follow`, stage 2
has already decided the pull request's step, and that is its one action
this pass: a fix round where it conflicts or changes were requested (a
rebase round where only a conflict stands on an approved head), within the
fix rounds, `pr.rebaseRounds`, `--fix-bounds` and pacing, a review start
with `pr.reviewPools`, or a merge, under `--max-dispatch` and `--max-writes`.
Its marker keeps a head from getting a second round on a later pass. The
line is `blocker OWNER/REPO#N: stage 2 moves it (ACTION: REASON); it holds
ITEMS`. A wait stage 2 follows by itself (a round's run, checks pending,
mergeability not known yet, ahead in the merge queue, a broker outage, a
check rerun, the review job's run, or a pull request already queued or set
to auto-merge) counts as moving only for `overlap.staleHours` since the later
of the head's last movement (commit or review) and the wait's start, where
known. A round uses the latest of its dispatch marker, run creation and current
attempt's start time; a check rerun or review reservation uses its claim/receipt
time, and a listed review run uses its creation or current attempt's start time.
An outage uses the later of its window's start and the round/run start, so an
old outage does not make fresh work immediately stale. Checks pending,
mergeability and queue waits have no separate start and keep the head's
clock. Wait kinds come from the poll's decision, not its reason text. After
that interval the line is `… stage 2's step has not moved it in
H hours (…)` and its items' holds stall as before. So do they where the
step was not taken (`… stage 2's step did not run this pass (…)`: a cap,
pacing, the poll's dispatch limit, a refused merge, another pass first).
Any other wait needs a person. The pass doesn't start runs or make writes of its own
here.

Otherwise only a person moves it: stage 2 stopped it, left it to its author
(the bot's pull request from a branch of the base repository, which gets no
fix round), it waits on the operator's approval or on a review against a changed
base, or its head waits for a review that has not come (the pass starts
none without `pr.reviewPools`); or its repository is outside
`follow`, so the pass reads it (state, mergeability, review decision and
times, one request, at most ten pull requests a pass) and never acts on it.
Once it has stood still for `overlap.staleHours` (since its head's commit
or its last review, the later, and its opening where the pass reads it
itself; an age that does not read is no younger), it gets one entry of
kind `blocking` in the hold snapshot, on the pull request: `only a person moves it at HEAD (WHY)`, with
the board's first Priority among the items it holds, and the line `blocker
OWNER/REPO#N: … ; it holds ITEMS by overlap`. It waits on the operator, so
the needs-you list carries it as an `items` ask with a `pull_request`
action. Its `since` holds while its head and why stay the same, whatever
items it holds; a repository named in another case is the same pull
request. Before then the line
says for how many hours it has stood still. A pull request merged or closed
since the check is said so, and one stage 2 decided nothing for, or that
was not read, is said too; the holds of its items may still stall.
`overlap.staleHours` 0 turns this off, and the holds stall as before.
