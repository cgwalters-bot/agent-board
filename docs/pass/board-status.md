# Board status

> This text is LLM generated.

Stage 5 reads the whole board (closed issues and pull requests included, in
about one request per hundred items) besides the runs and open issues that
scheduling reads, and reuses those where scheduling read them. Its first
line counts the changes, such as
`status: 39 change(s) of 46 item(s) read; 2 kept, their own facts not read whole`
(draft issues and redacted items, which the whole-board read cannot see,
are not counted and keep their Status),
then one line per change, `status OWNER/REPO#N: OLD -> NEW (why)`, for
example `status example/work#12: Todo -> In Progress (pull request
example/work#14 is open)`. Each change is one write step; one that
`--max-writes` holds starts `held by --max-writes: `. An applying pass
reads the item's Status again just before writing it, and leaves one a
person changed since (`changed to X since the board was read`); that read
and the write are two of the pass's 650 requests, so once the budget or the
time bound is spent the rest wait for the next pass, on one line. The stage
is not serialized by the hold that keeps two passes from starting work: two
overlapping passes derive the same values, and the read before each write
leaves what the other wrote. More changes than `--max-status-changes` (50
unless given) refuse the stage whole: it writes none, prints each as
`refused: status …`, and fails the pass, a preview too, so that a first
pass over a board that drifted is looked at first and then let through
once with a higher number.

If the pass's request, GraphQL-point or time budget cannot finish the Status
reads, it prints `status deferred: budget` without failing the pass or writing
any Status changes from that partial read. Status is best-effort after scheduling,
not reserved to run every pass; existing statuses remain until a later pass.

If GitHub still cannot execute a membership query at the smallest page size,
Status discards the snapshot without deriving or writing any changes. The pass
prints `status deferred: GitHub membership retries exhausted` with the page
size, whether a cursor was set, and GitHub's error. This does not fail the pass;
the next pass reads the board again as usual. Other snapshot and write errors
still fail the pass unless an existing budget or rate-limit deferral applies.
A standalone snapshot still fails rather than returning a partial board.

Promotion handoff reads likewise defer on budget with `promotion handoff deferred: budget`.
Any partially read promotion conclusions stay unknown, rather than becoming
evidence that no handoff exists; scheduling and Status keep those sources held
until a later pass can verify them.
Invalid promotion handoffs are skipped per PR, reported once
as `needs-supervisor: promotion handoff OWNER/REPO#N: …; skipped`, and surfaced in
the supervisor's `needs-supervisor` infrastructure check. Receipt authentication
and identity failures never authorize a promotion. Multiple active fork PRs
claiming one source attach no verified promotion and report each conflicting PR.
Issues named by a refused candidate's timeline, source or surviving receipt stay
unread for promotion: no replacement run starts and their Status is kept.
With `retryTransport`, handoff reads use the shared GitHub client's bounded
retry. When a fork PR's handoff runs out of transport retries, the pass logs
`promotion handoff deferred: OWNER/REPO#N: …`, keeps affected source issues
unread for promotion for the rest of that pass, and continues with other items.
Failure to read fork metadata or complete the source timelines still refuses
the board read, as do other API errors on the handoff.
