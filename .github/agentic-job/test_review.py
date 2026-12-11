"""Credential-free behavior tests for the review and merge queue."""

import itertools
import json
from pathlib import Path
import re
import subprocess
import unittest


ROOT = Path(__file__).resolve().parents[2]


class ReviewContracts(unittest.TestCase):
    def test_decision_diff_of_one_tree_is_empty(self):
        # The same checkout on both sides: both previews run (the build is
        # the one specs-check already made), nothing differs, exit 0. A
        # preview that fails is shown with its exit status and last lines,
        # still at exit 0; bad arguments exit 1 and say the usage.
        script = ROOT / "workflow/decision-diff.cjs"
        for args, code, expected in (
            ([ROOT, ROOT], 0, ("base: exit 0, summary: dispatched", "head: exit 0, summary: dispatched", "no change in ")),
            ([ROOT, ROOT, "fixtures/pass/config.json", "missing.json"], 0, ("head: exit 1, no summary line", "head output, last 3 line(s):\n  pass: preview\n  features off: ", "]\n  error: read ")),
            ([ROOT], 1, ("usage: node workflow/decision-diff.cjs BASE HEAD",)),
        ):
            with self.subTest(args=len(args)):
                run = subprocess.run(["node", script, *args], cwd=ROOT, text=True, capture_output=True)
                self.assertEqual(run.returncode, code, run.stderr)
                for text in expected:
                    self.assertIn(text, run.stdout if code == 0 else run.stderr)

    def test_decision_diff_resource_bounds(self):
        run = subprocess.run(
            ["node", "--test", "workflow/decision-diff.test.cjs"],
            cwd=ROOT, text=True, capture_output=True, timeout=20,
        )
        self.assertEqual(run.returncode, 0, run.stdout + run.stderr)

    def test_merge_queue_sentinel_fails_closed(self):
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        self.assertIn("merge_group:\n    types: [checks_requested]", ci)
        sentinel = ci.split("\n  ci:\n", 1)[1]
        self.assertIn("if: ${{ always() }}", sentinel)
        jobs = ("specs", "rust", "lint", "build", "forgejo")
        self.assertIn(f"needs: [{', '.join(jobs)}]", sentinel)
        expression = re.search(r"run: jq -e '([^']+)'", sentinel).group(1)
        for results in itertools.product(("success", "failure", "cancelled", "skipped"), repeat=len(jobs)):
            with self.subTest(results=results):
                needs = {job: {"result": result} for job, result in zip(jobs, results)}
                checked = subprocess.run(
                    ["jq", "-e", expression], input=json.dumps(needs), text=True, capture_output=True,
                )
                self.assertEqual(checked.returncode, 0 if set(results) == {"success"} else 1)


if __name__ == "__main__":
    unittest.main()
