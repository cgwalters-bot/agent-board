# Quiet pull request waits (GitHub)

> This text is LLM generated.

The concrete failure `pr.quietWaits` stops is the PR walk spending the
pass's requests reading, pass after pass, pull requests that nothing has
changed and only a person can move. On 2026-11-15 about 110 clean midstream
drafts (`wait: a midstream draft, waiting for promotion`) were read whole each
pass, and the walk left scheduling 4 requests (agent-board#1022). The option
is GitHub-only and on unless set to `false` (agent-board#1019).

With it, a whole read of a bot pull request that waits on the operator alone,
a promotion wait or a head whose approval the review withheld, at the head its
repository's listing (or `pr.actionFirst`'s) shows, is kept in the poll state
under `quiet_waits`. While the listing still shows that head and `updated_at`,
the next passes decide it from the listing alone, with the same line, wait and
step, and no request or share of their own. Anything else is read whole as
before, other waits on a person included: they depend on other pull requests
(one brought up to date or to land first), the configuration or a read that
failed, none of which moves the listing. A push, comment, review or label
moves `updated_at`. What the listing does not show waits at most four hours,
when each entry is read whole again: a base that moved under a draft so that
it conflicts, or checks rerun red at its head, start their rebase or fix round
up to four hours later than the next pass, and a review job rerun past a
withheld approval is seen as late. That is the cost of the option.
The walk says how many it decided so (`pull requests: quietWaits decided N
unchanged pull request(s) waiting on the operator from their listings`).

The state keeps at most 1,000 entries, validated on load; they hold no text,
only the head, times and which of the two waits. A pass with the option set
to `false`, or with another configuration or fetch context, drops them. The
state file is already trusted (see
[persisting conditional responses](conditional-responses.md#persisting-conditional-responses)); a
forged entry could only repeat one of these waits, which takes no step. Only
an applying pass writes the state, so a preview decides from what the last
applying pass kept. A binary older than this one refuses a state file with
`quiet_waits`; set `pr.quietWaits: false` to stop writing them, or delete the
file to roll back. Without a `state` setting nothing is kept between passes,
so the option decides nothing.
