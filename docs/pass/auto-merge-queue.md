# Auto-merge without a queue entry (GitHub)

> This text is LLM generated.

Auto-merge turned on while a head is still pending (`gh pr merge` on a PR
that is not green yet) can leave an approved, green PR outside the merge queue,
and the pass skips any PR with auto-merge on (`auto-merge already on`). Set
`pr.landAutoMerge: true` to decide such a PR, on a base with a merge queue, as
if auto-merge were off, and take the result only when it is the ordinary merge
step: an enqueue pinned to the head, re-queued after a removal within
`mergeQueue.tries` as any other. Every gate of that step applies, including
holds, `pr.noMerge`, operator approval and the write cap. Anything short of it,
including a pending check, a missing approval, a conflict, a fix round or a
stop on a queue removal, keeps the skip, so the PR stays with auto-merge as
before. Such a removal is not recorded as seen, so it keeps the skip until a
later queue event or a new head. Without a merge queue GitHub's auto-merge merges a green PR itself, and
one it has not merged waits on something the pass does not judge, so there too
the skip stays. A PR already in the queue is skipped as `already queued`, which
is the confirmation the next pass reads. The standalone poll reads
`landAutoMerge` at top level. The default is off.

Caller: after previewing the updated pass, set `pr.landAutoMerge` to `true` in
`cgwalters-forge/tracker`'s `.github/pass.json`.
