# Public state

> This text is LLM generated.

`publicState: true` is for cursor-only publication. It keeps a GitHub pass's PR walk moving without
putting repository names, item numbers or data in the published `state` file.
It is off by default. The file holds one number, `{"turn":N}`, in place of
the private cursor that names a pull request.

`turn` counts applying passes whose PR walk ran. It picks the repository in the
fixed `follow` list that starts the PR walk, and rotates that repository's
open pull requests, in number order, one further each time it starts the
walk again. So while its open pull requests stay the same, one that older
ones keep out of the share gets its turn within as many of that
repository's starts as there are open pull requests, and each repository
starts one pass in as many as `follow` names. That is slower than the
private `share_cursor`, which resumes where the share ran out.
`turn` does not depend on where the walk stopped, and a pass that reports a
failure in another stage, and so exits nonzero, still saves it, so a failure
that recurs on every pass cannot pin the walk. A missing file or one in
another format starts at the first configured repository. `turn` reserves no
requests: a pass can run out of requests before the walk begins.

Stage 4's scan position is not kept: its candidates come from the Projects
board, which may hold private items, so even an ordinal would say something
about them. Each public pass's scan starts in order, so a scan that a tight
budget always stops can keep reaching the same first candidates.

This mode does not export response caches, holds, watermarks, or other
repository-derived state, even for public repositories. A visibility check by
name cannot say where an earlier read came from, and a hold on a public item
can still describe a private child, so the pass caches no responses in this
mode, not even public ones, and refuses `--cache`. The public file uses a
separate format, and only an applying pass that validated its inputs and ran
writes it, truncating whatever the file held and writing in place, as the
private state is written: a symlink writes its target, and a read-only file
fails the pass. A pass that stops before saving can leave an old, private
state file. Never upload the input file itself. Read exactly one position
object and serialize only its field into a fresh staging file. For example,
with `state` set to the local state path:

```sh
publish_dir=$(mktemp -d) || exit 1
jq -sce '
  def ordinal: type == "number" and . >= 0 and . <= 9007199254740991 and floor == .;
  if length == 1 and (.[0] | type == "object" and keys == ["turn"] and (.turn | ordinal))
  then .[0] | {turn: (.turn | floor)}
  else error("expected exactly one public pass position") end
' -- "$state" > "$publish_dir/state.json" || exit 1
```

Upload only `"$publish_dir/state.json"` after this command succeeds, never a
glob or the original `state` file. The integer limit keeps the field exactly
representable in jq. Do not substitute a stream predicate: its exit status can
reflect only the last result. Run this export after an applying pass even if
the pass reported failures; dropping all positions saved by failing passes
would let a recurring failure pin the walk again. If export fails, skip the
upload. A recording and its replay both start at the first configured
repository and ignore the saved position; a plain live preview reads it.

Set `state` and a fixed `follow` list of unique lowercase names. Do not set `store`, `changeSweepHours`,
organization repository sources, `midstream`, `authored`, `pr.actionFirst`,
`notifications`, `issueIntake`, `maintain`, or `holds`: they either use a different
rotation or need state this file does not preserve. A targeted `--apply --pull`
is also unsupported. Only the `state` file is covered, not
other pass outputs or SQLite files left by earlier runs.

This is not a drop-in replacement for a private `state` and `store`. In
particular, do **not** enable it on Tracker's operational pass by adding the
key to `.github/pass.json`. If the pass needs its store, change sweep, holds
publication or other operational state, keep that pass's state and store on
private storage and leave `publicState` off. This option neither migrates nor
sanitizes those files.

For a pass that needs only walk positions, change the caller workflow before
enabling public uploads: stop restoring private state and store files into
that pass, remove any restored copies from its workspace, and remove all
uploads of those paths. Remove the incompatible config keys above, enable
`publicState`, and check the configuration with `pass --check-config`. Only
then enable upload of the separate export produced above. To turn the mode
off, stop the public export first: without the setting the pass writes its
full private state to the configured path.

Upgrading from
a version without `publicState` can cause one cold cache and full change sweep
even with the option off, because the stored configuration scopes change.
