"""Replay real *untimed* P2 DOM states with controlled clocks and process data."""

from collections import deque
from importlib.util import find_spec
import json
from pathlib import Path
import shutil
import tempfile
import unittest

from bench.protocol import FIXTURE_REVISION, FREEZE_SHA256, Workload, workload_digest
from bench.validate import validate_trial
from .controls import Driver, make_trial, metadata


@unittest.skipUnless(find_spec("workload"), "P2 is separate. Put its checkout on PYTHONPATH")
class FrozenWorkload(unittest.TestCase):
    def test_reject_changed_fixture_source(self):
        from workload.driver import ROOT

        with tempfile.TemporaryDirectory() as temp:
            target = Path(temp)
            for name in ("freeze.json", "driver.py", "fixtures.py", "manifest.json", "page.js", "server.py"):
                shutil.copyfile(ROOT / name, target / name)
            self.assertEqual(workload_digest(target, "1"), Workload.load(24).fingerprint)
            with (target / "page.js").open("a", encoding="utf-8") as file:
                file.write("\n// changed\n")
            with self.assertRaisesRegex(ValueError, "frozen inputs changed"):
                workload_digest(target, "1")

    def test_jae_states_for_every_action_in_both_cycles(self):
        from workload.driver import MANIFEST_SHA256, ROOT, check, expression

        path = ROOT / "evidence" / "jae-chrome.jsonl"
        if not path.exists():
            self.skipTest("P2 functional evidence is in its follow-up commit")
        sessions = {}
        count = 0
        for line in path.read_bytes().splitlines():
            row = json.loads(line)
            self.assertEqual(row["errors"], [])
            if row["event"] == "environment":
                self.assertEqual(row["manifest_sha256"], MANIFEST_SHA256)
                self.assertEqual(row["fixture_revision"], FIXTURE_REVISION)
                self.assertEqual(row["freeze_sha256"], FREEZE_SHA256)
            elif row["event"] == "session":
                w = Workload.load(row["size"])
                by_id = {t["id"]: t for t in w.tasks}
                origin, observations = row["origin"], deque()
                sessions[row["size"]] = w, origin, observations
            elif row["event"] in {"ready", "action"}:
                task = by_id[row["id"]]
                action = None
                if row["event"] == "action":
                    action = task["setup" if row["phase"] == "setup" else "actions"][row["index"]]
                    count += 1
                elif row["phase"] != "setup" and task["role"] == "background":
                    # P4 reads progress directly, with no extra readiness probe.
                    self.assertEqual(check(task, None, row["state"], origin=origin), [])
                    continue
                observations.append((task["id"], expression(action), row["state"]))
        self.assertEqual(set(sessions), {1, 8, 24, 38})
        self.assertEqual(count, 318)
        for size, (w, origin, observations) in sessions.items():
            with self.subTest(size=size):
                class Replay(Driver):
                    def evaluate(driver, task, script, deadline):
                        tab, expected, state = observations.popleft()
                        self.assertEqual((task["id"], script), (tab, expected))
                        self.assertIs(state["hidden"], driver.current != tab)
                        driver.clock.sleep(0.01)
                        return state, False

                run = metadata(w, "stress" if size == 38 else "final")
                trial = make_trial(w, run, 0, 123456, Replay, origin)
                self.assertFalse(observations)
                self.assertEqual(len(trial["results"]), 3 * size)
                self.assertEqual(len(trial["samples"]), 16 * size)
                validate_trial(trial, run["order"][0], run, w)
                # A success label over a lost draft must also fail the real P2 oracle.
                trial["results"][size]["steps"][1]["state"]["draft"] = ""
                with self.assertRaisesRegex(ValueError, "draft"):
                    validate_trial(trial, run["order"][0], run, w)
