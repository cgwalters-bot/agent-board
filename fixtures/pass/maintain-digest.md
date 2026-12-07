Maintain digest for 2026-10-23.

## Today

1. [up/proj#9](https://github.com/up/proj/pull/9): changes the lock order, a direction call only you can make; pre-review [example/tracker#40](https://github.com/example/tracker/issues/40).
2. [other/lib#2](https://github.com/other/lib/pull/2): adds public API, a re-review after the changes you requested; no pre-review draft exists.
3. [up/proj#7](https://github.com/up/proj/pull/7): ready to merge, lockfile only and green; no pre-review draft exists.
4. [up/proj#8](https://github.com/up/proj/pull/8): ready to merge, a docs typo; no pre-review draft exists.
5. [up/proj CI on main](https://github.com/up/proj/actions/runs/123): one flaky job failed on main; rerun it before merging the two above.
6. [up/proj#10](https://github.com/up/proj/pull/10): waits on its author, reply drafted below; no pre-review draft exists.
7. [up/proj#3](https://github.com/up/proj/pull/3): stale for 90 days; no pre-review draft exists.

CI on main: up/proj failing ([run](https://github.com/up/proj/actions/runs/123)); other/lib passing.

```agent-board-maintain-digest
{
  "schema": "agent-board/maintain-digest/v1",
  "date": "2026-10-23",
  "approve": [
    {"pr": "up/proj#7", "head": "1111111111111111111111111111111111111111", "reason": "Dependency bump, lockfile only; all checks green at this head."},
    {"pr": "up/proj#8", "head": "2222222222222222222222222222222222222222", "reason": "Typo fix in docs; all checks green at this head."}
  ],
  "closer": [
    {"pr": "up/proj#9", "head": "3333333333333333333333333333333333333333", "concern": "Changes the lock order.", "minutes": 40,
     "links": [{"path": "src/lock.rs", "start": 12, "end": 30}]},
    {"pr": "other/lib#2", "head": "4444444444444444444444444444444444444444", "concern": "New public API.", "minutes": 25,
     "links": [{"path": "src/lib.rs", "start": 5}]}
  ],
  "waiting": [
    {"pr": "up/proj#10", "reply": "Thanks! Could you rebase on main and add a test?"}
  ],
  "stale": [
    {"pr": "up/proj#3", "reason": "No activity in 90 days."}
  ]
}
```
