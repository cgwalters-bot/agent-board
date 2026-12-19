# agent-board

> This text is LLM generated.

agent-board coordinates coding agents through a forge's project board, issues
and pull requests. It is for people and agents managing coding work on the forge.

**Documentation: <https://cgwalters-forge.github.io/agent-board/>**

Read the same [documentation in this checkout](site/index.md) without the network.
`agent-board why --store PATH` shows, offline, what blocks each open pull
request, from a pass's [state store](docs/pass/state-store.md).

On Unix, `agent-board watch` reads unread GitHub notifications until SIGTERM
without marking them read. With a classic PAT in `GH_TOKEN` (`notifications` or
`repo` scope), it prints one TSV line per wake: item, reason, and seconds since
the update. It does not support `--json` or `--jq`. With `--config FILE`, it
instead prints what [`changes`](docs/changes.md#watching-changes) reads: pull
requests opened, reviewed, pushed, merged or closed, and dispatch runs that
finished, each once.

Add `--status` to distinguish a quiet poll from a failed one:

```sh
agent-board watch --config pass.json --json --status
```

Status lines use `agent-board/watch-status/v1`; leave off `--status` to read
only `agent-board/watch-event/v1` activity.

With a plan writer's token, this previews, as JSON, the run a brief would
start; `--apply` posts the plan and starts it
([from a brief](docs/job-plans.md#from-a-brief)):

```sh
agent-board dispatch "$ITEM" --kind implement --pool "$POOL" --brief brief.md \
  --caller "$CALLER" --workflow "$WORKFLOW" --operator "$OPERATOR"
```

To preview an existing plan without a checkout, set `GH_TOKEN` and name the
[configuration repository](docs/pass/configuration.md#the-caller-repository):

```sh
AGENT_BOARD_CALLER=OWNER/REPO agent-board dispatch 'OWNER/PROJECT#123' --dry-run
```

This reads the caller's default-branch `.github/pass.json` for dispatch defaults
and board admission. With `--caller` or `--config`, dispatch ignores the variable.

`agent-board pass --thread 'OWNER/REPO#N'` runs the operator-comment intake for
one issue or pull request, as a preview unless `--apply` ([one thread](docs/pass/one-pr.md#one-threads-operator-intake)).

Apache-2.0 or MIT, at your option.
