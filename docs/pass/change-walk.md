# Change-driven pull request walk

> This text is LLM generated.

The concrete failure `changeSweepHours` stops is stage 2 spending the pass's
requests on pull requests that nothing has changed since the last pass
(agent-board#1050). It is off at 0, GitHub only, at most 168, and needs
`store` and `state`.

With it, stage 0 runs the [changes diff](../changes.md) of `follow` and the
midstream forks (the forks read once, for stage 2 too; with `pr.actionFirst`
only those in our own space, the ones its walk decides) since the watermarks
in the store, one repository at a time, and says what it found: `changes: N
item(s) changed in R repositories since their watermarks, Q request(s), V
revalidated; …`. Stage 2 then visits, in each repository with a committed
watermark, the pull requests the diff lists and those the last decision left
waiting behind a named merge-queue entry that the diff shows merged or
closed, including one that closed and reopened between passes. The pass
keeps up to 1,000 of these waits in trusted `state`; a woken
PR stays eligible until stage 2 reaches it and no longer holds its step.
This uses the existing diff and request caps, with no extra change-detection
reads.

Stage 2 also visits a pull request whose last decision a base push can
change, where its base branch's tip has moved since or the branch is gone:
a wait behind a merge-queue entry, and with `pr.actionFirst` an auto-merge
skip, which a behind or conflicting base refreshes. A pull request held for
a person is not among them. `state` keeps the base and tip of up to 1,000
such waits on at most 25 branches, and stage 0 reads those tips in one
GraphQL request within its share. A decision records the tip that read
returned; a pull request's own `baseRefOid` is GitHub's snapshot from its
last head push, so a wait first seen on a full walk is visited once more on
the next narrowed pass. Where that request did not return a tip, or the
share refused it, stage 2 visits the waits on that tip, not the repository
whole, and visits them on every pass while the read keeps failing. A wake only
asks stage 2 to decide again; it reads approval, checks, the queue and merge
gates afresh.

Stage 2 counts the rest as unvisited. A repository without a watermark, one
`authored` adds, and one whose diff cannot be read are walked whole; the
last also loses its watermark, so that the next pass reads it from a first
window rather than from an ever older one. Each repository's watermark moves
to the diff's start only where stage 2 walked it to its end and held no step there (a start or
write a cap held, or one turned down): a repository the request share cut,
the envelope left out, or where a pull request's read failed is listed again
by the next diff. Their holds and the narrowed repositories' holds are kept
as last published, as for any repository stage 2 reads in part; so an ask on
a pull request closed since stays until the next full walk.

At least `changeSweepHours` after the last, stage 2 walks every pull
request again. A full walk can span request-share-limited applying passes:
`changes_sweep` in trusted `state` accumulates the followed and midstream
repositories actually walked to their end, held steps or not. A cursor wrap
alone is not coverage: failed reads, unread repositories and those outside
the envelope do not count. Once all are covered, `changes_swept` records the
round's **start** time, so finishing a slow round does not postpone the next
due walk. Configuration or resolved repository scope changes, missing or
corrupt progress, and a clock earlier than the last observation reset it
conservatively to a full walk. Unread midstream membership cannot complete
a round. What does not move a pull
request's `updated_at` waits until then: a timer of its own (a stale draft, a
fix run that ended without a push, a rerun window), or a base that moved under
a pull request no tracked wait covers (one held for a person, or one past the
limits above). Checks that settle at the same head are not among them: the
diff follows a running head's checks until they settle, as `checked`.

The store comes from an Actions cache that unrelated default-branch jobs can
write. A forged store can leave a pull request unvisited only until the next
full walk, whose time and coverage are in the trusted `state`, never in the store. Nor can
it make stage 0 read more than a fresh store does: a watermark or first
window later than the pass's clock, or older than a first window (24 hours)
and `changeSweepHours` before it, is read as none, and the repository walked
whole (a watermark that old is one a held step kept back), numbers kept for a 304
past the 99 a validated list holds are dropped, and pending checks are kept
only for the repositories read, at most 100. A store that cannot be read is a
warning, and the pass walks in full. A preview reads the store and narrows as
an applying pass would, but writes neither the store nor `state`. Stage 0
spends at most 10% of the pass's requests (65 of 650), so a busy or forged
diff leaves stage 2 its share for the full walk; where it stops (`changes:
the stage's request share is spent at R; …`), R and the repositories after
it are walked whole.

### Idle epic replans

Stage 3 can spend its share rereading comment threads for epics that have
nothing to replan. When `changeSweepHours` is on, a previously idle epic may
skip that read. The pass still reads live epics and their complete child
censuses, including Project fields. It checks the diff for the epic and all
its open and closed children, using repository and issue number. A change
to any of them, a different census, epic Project field or child Priority, or
an unread or out-of-scope repository sends the epic through the ordinary
comment read. A child's Status or Why alone does not.
A failed census holds the epic as before; it is never evidence of no change.
Discovery uses the ordinary listing, which is enough to record an idle
observation, unless an earlier observation in the epic repository could be
reused and a successful diff covers it. Stage 3 projects the comment count
and last update only when it has room for two epic starts. On rejection it
falls back to the plain query for that page and the remaining pages.
Reuse needs the same comment count and an update time safely before the
comment read, allowing for clock skew. With `epics.focus`, `requestShare`,
or early discovery for `authored`, discovery stays plain, so no epic skips
its comment read. This keeps the configured focus check and ordinary reads
from depending on the optional query. If early discovery runs out of its
share, stage 3 retries the missing reads within its own share.

Only an idle observation from the last applying pass can be reused. It is
kept in trusted `state`, not in the store, and requires a diff covering the
previous observation. A missed epic check drops the observation instead of
letting the PR walk advance past an unseen change. Cold, lost or changed
scope reads epics normally. Each epic's comment read expires after
`changeSweepHours` (or sooner if its held-board timer is due). Reuse does
not extend this deadline. Epics already reread can skip on the next pass
even if the PR sweep is still in progress, leaving room for later epics.
Pending plans, apply
recovery, in-flight runs, timers and changes to operator direction still get
their usual checks; the diff never authorizes a write or dispatch. The
periodic reread also detects comment changes not surfaced by GitHub's diff or
listing metadata. Caps are unchanged.

Caller: In `cgwalters-forge/tracker`'s `.github/pass.json`, setting
`changeSweepHours` (for example `6`) with `store` and `state` enables the
change walk, but the current `requestShare: 60` and `authored: 3` each keep
epic comment reads on. Epic comment reuse would require leaving
`requestShare` unset and turning off `authored` (`0`), with no `epics.focus`
configured. Review those scheduling trade-offs separately before enabling
epic comment reuse there.
