# agent-board review additions

These follow tracker's shared review task and add only what is specific to
agent-board.

## Merge policy

The default branch's rulesets require one approving review and the green `ci`
check, and merge through a rebase merge queue. The tracker poll merges a pull
request on review success and green required checks, so no person approves
after you, including for workflows, bounds and the review's own files. The
owner policy the harness appends after this task, from
`.github/agentic-job/merge.toml`, takes precedence where it differs.

## Decision diff

When the change touches the pass (crates/board-forge/src/pass.rs and pass/,
crates/agent-board/src/pass.rs, the board-core rules they apply, or
fixtures/pass/), also run the decision diff from the base checkout you
started in, never the head's copy of the script:
`node workflow/decision-diff.cjs . HEAD`, HEAD being the admitted head
checkout. The script builds the head, so when the diff also changes a build
hook the shared task names, do not run it; say the decision diff was not run
and why. The base's script builds both checkouts, previews the recorded pass
(fixtures/pass/board-2026-10-23.json with fixtures/pass/config.json) with each
binary, with no token and nothing sent, and prints both summary lines and the
diff of the two previews: starts, holds, writes, not-ready reasons and
requests per stage. Under a `Decision diff` heading, in a code block, show
the script's first line, which names the script that ran, and only the
changed rows; if none changed, follow that line with just `Decision diff: no
change`. Never paste the full output, and always report a failed build or
replay on either side.

If the script reports `no Rust toolchain`, write `Decision diff not run: no
Rust toolchain` under `Decision diff`, not as a finding. This is a runner
setup gap, not a failed build or replay.

If the recording exercises the symptom of a claimed live fix, compare the
targeted decision even if other rows changed and report if the symptom
persists. Treat these findings as important unless the evidence meets a
blocker rule above. The base side is the base branch's tip, not the merge base, so a
head behind it shows the branch's own pass changes too: say so rather than
attribute them.

## PR text blocker

A title or body that claims more than the diff delivers is reworded, not
blocked, and gets no declaration. Declare only when your sole blocker already
meets the shared task's blocker definition and lies wholly in the title or
body, so no change to the branch alone can resolve it: for example, a closing
directive that would close an unfinished issue on merge. Then end your comment
with a single unindented `PR text blocker: ` line after a blank line, outside
any code fence, list, or quote. After the prefix, copy a distinctive
contiguous excerpt of that text verbatim from one line of the title or body
(8–500 UTF-8 bytes, excluding surrounding whitespace); use a shorter excerpt
if the line is too long. Close all code fences before the declaration,
including the decision diff, and do not start narrative lines with raw HTML
or `<` outside fences. The publisher adds its own footer after your comment.
For a declaration, return only the verdict comment: do not submit inline
comments or use the reserved `### Inline findings` heading. Put any
follow-ups above the declaration. Give no declaration with any other blocker.
