# Repository guidance

> This text is LLM generated.

The optional `guidance` key maps a repository to the file holding its own
instructions, so that a brief points at them rather than restating them
(agent-board#788). Every GitHub triage brief the pass writes for an issue of a
named repository (issue, epic, revisit and sweep triage) ends with a paragraph
naming that file: to read it before acting, say so if it cannot, follow it
where the brief leaves a choice open, and name the same file in any job plan
brief the run writes there. The key is the repository holding the triaged
issue. The pass does not read the file; the run does, and the brief records
which one, with its revision where `ref` pins it.

GitHub epic-planning briefs leave sub-issue sizing, whether to include child
implement plans, and when to rescope or close children to that guidance.
The compiled brief specifies the epic-plan output format, Priority ordering,
allowed repositories and the prohibition on editing the epic's own text,
labels or Priority; it does not prescribe a repository's decomposition norms.
For agent-board itself those norms live in `AGENTS.md`, under “Planning work
in this repository”. Callers that want the former procedure must put it in
their own guidance file and configure its mapping; without one, the brief
has only the neutral planning task and protocol. This reuses the existing
off-by-default mapping and its validation bounds, with no new reads or authority.

For example, callers can use it to guide planners on grouping
[CI repairs](../job-plans.md#ci-repair-plans) without changing dispatch or fix rounds.

```json
"guidance": {
  "cgwalters-forge/agent-board": {"path": "AGENTS.md"},
  "cgwalters-forge/composefs-rs": {
    "repository": "cgwalters/agenthome",
    "path": "midstream/composefs-rs/AGENTS.md",
    "ref": "0123456789abcdef0123456789abcdef01234567"
  }
}
```

Without `repository`, the file is in the repository itself, at the run's
checkout unless `ref` pins it. A midstream fork, which carries upstream's tree
unchanged, names agenthome's per-upstream path instead, and such a file in
another repository must be pinned by `ref` to a full lowercase commit: unpinned,
whoever can write there would change every brief that names it, and the brief
would not say which text it was built from. A `path` is relative, at most 200
bytes of letters, digits, `.`, `_`, `-` and `/`, with no empty, `.` or `..`
part, so it can neither leave the repository nor carry markup into the brief.
At most 50 repositories, distinct ignoring ASCII case; unknown fields are
refused. It is off by default and supports only GitHub. It only adds text to a
brief: it grants no scope, and a guidance file cannot authorize a write.
