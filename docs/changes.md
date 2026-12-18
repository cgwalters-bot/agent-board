# Changes

> This text is LLM generated.

`agent-board changes` lists what changed in the followed and midstream
repositories since each one's watermark, read-only. It is the first step of
a change-driven pass (agent-board#894): a pass that starts from the diff
rather than from every open item again. The pass runs the same diff as its
stage 0 with [`changeSweepHours`](pass/change-walk.md#change-driven-pull-request-walk),
keeping its watermarks in the store rather than in `changes.json`.

With `--since`, the command is instead the earlier list of what landed,
closed, opened or changed hold on the live project, which
`project status-update` posts ([CLI reference](cli.md#agent-board-changes)).

## Running it

From a caller checkout, with no flags:

```sh
agent-board changes
```

reads `.github/pass.json` (`--config FILE` names another), takes the token
from `GH_TOKEN`, `GITHUB_TOKEN` or `gh auth token --hostname github.com` as
the pass does ([local credentials](pass/credentials.md#local-github-credentials)), and
keeps its state in `changes.json` under `$XDG_CACHE_HOME/agent-board` or
`~/.cache/agent-board` (`--state DIR` names another directory). The output is
a summary of at most 20 lines: the totals, then a line per changed repository
with its items counted by change, operator comments and reviews counted
last. `--json` prints the whole diff, with `--json schema,repositories` and
`--jq` selecting from it as elsewhere.

The watermarks move only with `--commit`: without it, the next run lists the
same changes again, reading their detail again. The first read of a
repository covers the last 24 hours, and every read before its commit the
same window: the state keeps where it started, so that a later run does not
narrow it to its own clock and drop changes the earlier run listed. A read
after a commit starts five minutes before the watermark, for clocks that
disagree, so a change near the watermark may be listed twice rather than
never. State is replaced atomically only after the output is generated and
flushed successfully; invalid JSON selections, jq errors and output failures
do not advance watermarks.

`--record FILE` saves a live read as a replay fixture and `--replay FILE`
reads one instead of the forge, with no token, as the pass's do; a replay
needs `--state`, so that a fixture's watermarks never land in the cache.
Both modes ignore `AGENT_BOARD_CALLER`. For a live read without `--record`,
`AGENT_BOARD_CALLER=OWNER/REPO` lets you read
[the caller repository's configuration](pass/configuration.md#the-caller-repository)
without a checkout. `--config FILE` still wins.

## Repositories

Every repository of the configuration's `follow` list, whatever its
visibility (a private repository is read only when named there), plus the
midstream forks of the `midstream` owner, discovered from the organization's
public listing with no allowlist: a fork (GitHub's `parent`, as the listing
reports it), neither archived nor private, with the configured topic or the
custom property `origin: fork`. Without a `midstream` section, only the
`follow` list is read.

## What is listed

For each issue or pull request updated since the watermark:

- opened, closed, reopened, merged, edited (body or title) and labelled;
- comments, the configured `operator`'s flagged;
- reviews and review dismissals;
- pushes to a pull request, and the check state of an open pull request's
  head as GitHub rolls it up;
- sub-issue and parent links;
- project membership and Status changes;
- converted to a draft or marked ready for review.

A pull request's JSON carries its `head`, the abbreviated head commit at the
read. Under `watch` each review also carries its `commit`, so that a review of
an earlier head is not taken for one of the current head; `changes` and the
pass do not ask for it, so their query stays the one existing recordings
answer.

Review dismissals count as `reviewed`, with a separate `review_dismissals`
list in JSON: the actor, time, event URL and previous review state, plus the
review URL and reviewer when GitHub still exposes them. The operator flag
on a dismissal identifies who dismissed it, not who wrote the review. A
dismissed approval is not a fresh approval; consumers must re-read current
approval and check state before acting. This adds no writes or pass dispatch
and uses the bounded timeline reads below.

A pull request whose head checks were absent or still running is read again
on later runs until they settle, so that their result is a change too (`checked`),
although it updates nothing GitHub lists; at most a hundred are followed at a
time, including settled results not yet acknowledged with `--commit`. A
settled result remains replayable until commit, even after the pull request
ages out of the update window. Pending entries outside the current repository
scope do not consume its cap, but are kept for other caller checkouts sharing
the state directory. An absent check rollup is not success: CI can register
after the first read without updating the pull request. Such a PR stays in
the same bounded pending set until checks settle or the PR closes, including
across `--commit`. If CI never registers, it continues to occupy a slot and
cost a batched detail read; the existing hundred-PR cap also bounds this case.
An item whose update the timeline does not explain is listed as
`updated`.

## Reads

Each repository costs one conditional REST read of its issues and pull
requests updated since the watermark, which GitHub answers with 304 when
the list is as it was and does not count against the rate limit; the
summary's `revalidated` counts those, and the state keeps the numbers the
list held, which a 304 confirms. A list of more than one page, or of one
full page, is read whole each time, as a later page's change leaves the
first page's ETag as it was, and a full page can gain a successor the same
way.
The numbers listed are then read in detail, 25 to a GraphQL request, with
their timeline since the same time. A run after a commit with nothing
changed reads one list per repository and nothing else; the recorded
fixture under `fixtures/changes/` shows both runs.

A repository with more than ten pages, a thousand updated items, or an
item with more than ten pages of timeline events in the window, refuses the
read rather than report part of it. Most items use only the batched detail
read. When its timeline exceeds 100 events, the command rereads that item's
timeline with cursors, at most ten pages of 100 events each (up to ten extra
requests). This keeps busy issues and PRs readable without an unbounded
request loop; repeated or missing cursors and incomplete responses refuse
the read too. No watermark advances on failure. The command stays
read-only; the pass's stage 0 is off unless `changeSweepHours` is set.

## Watching changes

`agent-board watch --config FILE`, or `agent-board watch` with
`AGENT_BOARD_CALLER` set, reads the same diff in a loop until
SIGTERM, read-only: the client it reads through refuses every write and
every GraphQL operation but a query. It also lists the configuration's
`dispatchWorkflow` runs in `dispatchRepo` that finished in the window, as the
diff's `runs`, which `changes` and the pass leave null. That is one page of
the 100 completed runs created last, read conditionally once the last page
held none in the window. When `dispatchRepo` or `dispatchWorkflow` changes,
the runs' watermark starts afresh, with the first window.

Each read prints one line for each change a controller follows, the bot's own
included, which never notify it: the item, what changed and a link, tab
separated, or with `--json` a JSON object a line. What changed is one of
`opened by LOGIN` (a pull request, as a dispatched run opens one),
`verdict STATE by LOGIN on HEAD` (a review of the current head),
`old_verdict STATE by LOGIN on COMMIT, head HEAD` (a review of an earlier
head), `verdict STATE by LOGIN, commit unknown` (where GitHub gave the
review's commit or the head as unknown), `comment STATE by LOGIN` (a review
without a verdict), `head HEAD`,
`checks_failed HEAD`, `merged`, `closed`, and `run_ended CONCLUSION: TITLE`.
`checks_failed` is printed once for an open pull request's head when its
checks, which the diff follows until they settle, settle as failed and the
same read lists no verdict on that head: that is how a reader learns of a
review job that died without a verdict. Watch treats approvals and requests
for changes as verdicts; it does not read review bodies. `--once` exits after
the first read that prints activity, not status, so a session can wait on it.

Repeat `--repo OWNER/REPO` to watch only the selected repositories, for example
`agent-board watch --config pass.json --repo example/api --repo example/web`.
Names are matched case-insensitively against the repositories the configuration
follows; the command refuses any other repository. Finished dispatch runs are
included only if their run title identifies a target in the selection, even when
the workflow runs in another repository. Runs without a recognized target are
omitted only when using `--repo`.

`watch` reports the state at each read, not every step between two reads. A
head that goes back to an earlier commit, or a pull request closed and
reopened between two reads, may not be printed, nor may a run that finishes
behind 100 newer ones. A pull request opened in a followed repository is
printed with its author; nothing ties it to the run that opened it.

Its state is `watch.json` beside `changes.json` (`--state DIR` names another
directory), so it never acknowledges what `changes` has not listed. Each
distinct `--repo` selection has its own state file in that directory, independent
of `watch.json` and other selections, even when selections overlap. Order and
case do not change the selection. Do not run two watches using the same state
file concurrently. Each repository, and the
runs, are read on their own, as the pass reads them: one that fails is
reported on stderr and read again next time, and the rest go on. A part's
watermark moves, after its lines are printed, only when its read listed
something, so an unchanged part keeps the same list URL, which GitHub answers
304 at no charge. As a read starts five minutes before the watermark, each
line printed is remembered until no window of its part can list its change
again, and is not printed again, across restarts too. The first run covers
the last 24 hours, like `changes`, so a first `--once` prints that day.
Repositories are discovered once, at the start. After each read it waits
long enough for the requests it sent, retries and 304s included, to keep to
300 an hour on average, as the API limit is shared with the hosted pass, and
at least a minute: one busy read may send more than 300, and the wait after
it makes up for them. A client that does not count what it sent is paced by
the requests GitHub charged instead (all but the 304s). A rate limit ends the read, which waits ten minutes. A part that
never reads, such as a pull request with more than a page of timeline events
in the window, is reported again on each read. A rejected token or closed
output ends it.

### JSON lines

Each activity line has `schema: "agent-board/watch-event/v1"`, `item`, `change`,
`detail`, and `url`. `change` is one of `opened`, `verdict`, `old_verdict`,
`comment`, `head`, `checks_failed`, `merged`, `closed`, or `run_ended`.
`detail` is human-readable. When applicable, `by` gives the author or
reviewer, `state` the review or check state or run conclusion, `commit` the
abbreviated commit, and `head` the observed head alongside a review.

With `--status`, watch also prints `error` on failed reads and `recovered`
on the first successful read of the same part. A part is a repository name,
`runs`, or `state`; terminal setup errors can also name `config`, `client`,
or `scope`. A state save failure reports `state` and exits with an error.
Diagnostics still go to stderr. Status does not advance watermarks and its
history does not survive a restart.

Status JSON lines have `schema: "agent-board/watch-status/v1"`, `part`, and
`status`. In TSV the same three fields appear in that order. Without
`--status`, stdout contains only activity lines.

## Limits

- A Project field change alone, such as a Priority edit, does not update the
  item on GitHub and so does not surface it; Status changes are listed only
  on items that changed otherwise.
- A check result on a pull request the diff never saw pushed is not read.
- The pass uses the diff to narrow its pull request walk and its
  [epic replan reads](pass.md#change-driven-epic-replans), not to authorize
  actions. The live epic and child Project reads detect field-only edits.
  Per-repository session activity and the `changes: … → actions` summary
  are not driven by the diff.
