"""Replay real *untimed* P2 DOM states with controlled clocks and process data."""

from collections import deque
from copy import deepcopy
from importlib.util import find_spec
import json
from pathlib import Path
import shutil
import tempfile
import unittest

from bench.protocol import FIXTURE_REVISION, FREEZE_SHA256, Workload, workload_digest
from bench.final_state import FinalFailure, check_read, validate_final
from bench.validate import validate_smoke, validate_trial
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
                        if not observations:
                            # P2 stops recording at the end of cycle two. Model only
                            # the additional post-interval reads here. The real P4
                            # final observations are checked independently below.
                            self.assertEqual(script, expression())
                            state = dict(driver.last[task["id"]], hidden=driver.current != task["id"])
                            if task["role"] == "background":
                                state["progress"] += 4096
                                state["hiddenProgress"] = state["progress"]
                            driver.clock.sleep(0.01)
                            return state, False
                        tab, expected, state = observations.popleft()
                        self.assertEqual((task["id"], script), (tab, expected))
                        self.assertIs(state["hidden"], driver.current != tab)
                        driver.last[tab] = state
                        driver.clock.sleep(0.01)
                        return state, False

                    def __init__(driver, clock):
                        super().__init__(clock)
                        driver.last = {}

                run = metadata(w, "stress" if size == 38 else "final")
                trial = make_trial(w, run, 0, 123456, Replay, origin)
                self.assertFalse(observations)
                self.assertEqual(len(trial["results"]), 3 * size)
                self.assertEqual(len(trial["samples"]), 16 * size)
                validate_trial(trial, run["order"][0], run, w)
                # Loss on selection cannot be hidden by a later successful action.
                for index, key, lost in ((0, "draft", ""), (2, "y", 0)):
                    if index >= size:
                        continue
                    damaged = deepcopy(trial)
                    damaged["results"][size + index]["steps"][0]["state"][key] = lost
                    with self.assertRaisesRegex(ValueError, f"protected {key} changed"):
                        validate_trial(damaged, run["order"][0], run, w)
                # A success label over a lost draft must also fail the real P2 oracle.
                trial["results"][size]["steps"][1]["state"]["draft"] = ""
                with self.assertRaisesRegex(ValueError, "draft"):
                    validate_trial(trial, run["order"][0], run, w)

    def test_mac_smoke_rejects_loss_before_actions_and_false_restores(self):
        path = Path(__file__).parents[2] / "evidence/mac/a274a48/on07-24.json"
        if not path.exists():
            self.skipTest("Recorded Mac observations omitted from this test snapshot")
        data = json.loads(path.read_bytes())
        w, revision = Workload.load(24), data["info"]["build"]
        validate_smoke(data, w, "full-on", revision)
        for mutate, reason in (
            (lambda d: d["results"][24]["steps"][0]["state"].update(draft=""), "protected draft changed"),
            (lambda d: d["results"][50]["steps"][0]["state"].update(y=0), "protected y changed"),
            (lambda d: d["results"][32].update(deactivated=True), "t09.*fresh document"),
        ):
            altered = deepcopy(data)
            mutate(altered)
            with self.assertRaisesRegex(ValueError, reason):
                validate_smoke(altered, w, "full-on", revision)

    def test_actual_final_chrome_reads_and_protected_losses(self):
        path = Path(__file__).parents[1] / "evidence" / "jae-final-checks.json"
        if not path.exists():
            self.skipTest("P4 Jae observations omitted from this test snapshot")
        sessions = json.loads(path.read_bytes())["sessions"]
        self.assertEqual([s["tabs"] for s in sessions], [1, 8, 24, 38])
        for recorded in sessions:
            w = Workload.load(recorded["tabs"])
            self.assertEqual(w.fingerprint, recorded["freeze_sha256"])
            previous = recorded["last_verified"]
            trial = {"variant": "chrome", "origin": previous["t01"]["origin"],
                     "final": recorded["final"]}
            validate_final(trial, w, previous, timed=False)
            if recorded["tabs"] == 1:
                continue
            for tab, change in (("t01", {"draft": ""}), ("t01", {"document": 2}),
                                ("t01", {"hidden": False}), ("t03", {"y": 0}),
                                ("t06", previous["t06"]), ("t07", {"playing": False}),
                                ("t08", {"hiddenProgress": 0})):
                with self.subTest(tabs=recorded["tabs"], tab=tab, change=change):
                    damaged = deepcopy(trial)
                    row = next(r for r in damaged["final"]["reads"] if r["id"] == tab)
                    row["state"].update(change)
                    with self.assertRaisesRegex(FinalFailure, tab):
                        validate_final(damaged, w, previous, timed=False)

    def test_hidden_draft_loss_in_same_chrome_document_after_all_returns(self):
        path = Path(__file__).parents[1] / "evidence" / "jae-late-draft.json"
        if not path.exists():
            self.skipTest("P4 Jae observations omitted from this test snapshot")
        control = json.loads(path.read_bytes())
        w = Workload.load(24)
        self.assertEqual(control["freeze_sha256"], w.fingerprint)
        self.assertEqual(control["verified_attempts_before_injection"], 72)
        previous, state = control["last_verified"], control["observed"]
        self.assertEqual(previous["document"], state["document"])
        self.assertIs(state["hidden"], True)
        self.assertEqual((previous["draft"], state["draft"]), ("Atlas plan", ""))
        with self.assertRaisesRegex(FinalFailure, "t01.*draft") as failure:
            check_read(w, previous["origin"], True, w.tasks[0], previous,
                       {"id": "t01", "state": state, "deactivated": False})
        self.assertEqual(failure.exception.detail, control["rejected"])
