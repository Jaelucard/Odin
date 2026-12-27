from copy import deepcopy
import unittest
from unittest.mock import Mock

from bench.trial import Session
from .controls import Clock, Driver, EXAMPLE, ORIGIN, REVISION, workload


class Attempts(unittest.TestCase):
    def setUp(self):
        self.clock = Clock()
        self.driver = Driver(self.clock)
        self.trial = {"info": {"build": REVISION}, "variant": "minimal-on", "results": []}
        self.session = Session(workload(), self.driver, ORIGIN, self.trial, clock=self.clock)
        self.task = self.session.workload.tasks[8]

    def test_read_reload_poll_first_correct_action_only(self):
        self.task["actions"] = [{"op": "first", "poll": True}, {"op": "second"}]
        self.session.attempt(self.task)
        self.driver.commands.clear()
        self.driver.reload = True
        original = self.driver.evaluate

        def respond(task, script, deadline):
            state, discarded = original(task, script, deadline)
            state["document"] = 2
            if script == "first":
                state["status"] = "loading"
            if len(self.driver.commands) == 1:
                return None, None
            return state, discarded

        self.driver.evaluate = respond
        r = self.session.attempt(self.task, 1)
        self.assertTrue(set(EXAMPLE["result"]) <= set(r))
        self.assertEqual(r["role"], "standby")
        self.assertIs(r["deactivated"], True)
        self.assertEqual(self.driver.commands, ["read", "read", "first", "read", "second"])
        self.assertEqual(r["timings_ms"], {"resume": 470, "total": 570})

    def test_late_success_is_timeout(self):
        self.driver.select_ms = 4990
        with self.assertRaisesRegex(RuntimeError, "timeout"):
            self.session.attempt(self.task, 1)
        r = self.trial["results"][-1]
        self.assertEqual(r["outcome"], "timeout")
        self.assertIsNone(r["timings_ms"]["resume"])

    def test_failed_state_and_deactivated_protected_tasks_are_blocking(self):
        task = self.session.workload.tasks[0]
        task["expected"] = {"status": "impossible"}
        with self.assertRaisesRegex(RuntimeError, "state_failure"):
            self.session.attempt(task, 1)
        r = self.trial["results"][-1]
        self.assertTrue(r["state_failure"] and r["protected_failure"])
        self.assertEqual(self.driver.commands, ["read", "click"])
        task["expected"] = {"status": "ready"}
        self.driver.reload = True
        with self.assertRaisesRegex(RuntimeError, "protected tab"):
            self.session.attempt(task, 2)

    def test_failed_driver_never_counts_as_success(self):
        for reason in (TimeoutError("no response"), RuntimeError("closed pipe")):
            self.driver.select = Mock(side_effect=reason)
            with self.assertRaises(RuntimeError):
                self.session.attempt(self.task, 1)
            self.assertIn(self.trial["results"][-1]["outcome"], {"timeout", "driver_error"})

    def test_background_progress_has_no_selection_poll_or_resume(self):
        task = self.session.workload.tasks[5]
        self.session.attempt(task)
        self.driver.current = "t01"
        self.driver.commands.clear()
        r = self.session.attempt(task, 1)
        self.assertFalse(r["selected"])
        self.assertEqual(self.driver.selections, [])
        self.assertEqual(self.driver.commands, ["progress"])
        self.assertIsNone(r["timings_ms"]["resume"])
        self.driver.progress[task["id"]] = 0
        with self.assertRaisesRegex(RuntimeError, "no progress"):
            self.session.attempt(task, 2)

    def test_manifest_rejects_bad_roles_paths_ids_and_timings(self):
        for key, value in (("id", "t02"), ("role", "standby"), ("at_ms", -1),
                           ("page", "//external.invalid"), ("timeout_ms", True),
                           ("expected", {}), ("actions", [])):
            with self.subTest(key=key):
                w = deepcopy(self.session.workload)
                w.tasks[0][key] = value
                with self.assertRaises(ValueError):
                    w.__post_init__()
