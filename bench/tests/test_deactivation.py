"""Controlled release signals at each collection and replay boundary."""

from copy import deepcopy
import unittest
from unittest.mock import Mock

from bench.final_state import FinalFailure
from bench.report import compare
from bench.trial import Session
from bench.validate import validate_trial
from .controls import Clock, Driver, ORIGIN, REVISION, make_trial, metadata, series, workload


def session(variant):
    clock = Clock()
    driver = Driver(clock)
    driver.chrome = variant == "chrome"
    trial = {"variant": variant, "info": {"build": REVISION}, "results": []}
    return Session(workload(), driver, ORIGIN, trial, clock=clock)


class Collection(unittest.TestCase):
    def test_false_restoration_fails_before_the_first_mutation(self):
        for variant in ("full-on", "chrome"):
            run = session(variant)
            task = run.workload.tasks[8]
            run.attempt(task)
            run.driver.commands.clear()
            if variant == "chrome":
                evaluate = run.driver.evaluate
                run.driver.evaluate = lambda *args: (evaluate(*args)[0], True)
            else:
                run.driver.reload = True
            with self.assertRaisesRegex(RuntimeError, "fresh document"):
                run.attempt(task, 1)
            self.assertEqual(run.driver.commands, ["read"])

    def test_protected_read_stops_before_an_action_can_hide_the_loss(self):
        run = session("full-on")
        task = run.workload.tasks[0]
        run.attempt(task)
        run.driver.commands.clear()
        evaluate = run.driver.evaluate

        def lose_state(*args):
            state, flag = evaluate(*args)
            if args[1] == "read":
                state["status"] = "lost"
            return state, flag

        run.driver.evaluate = lose_state
        with self.assertRaisesRegex(RuntimeError, "status"):
            run.attempt(task, 1)
        self.assertEqual(run.driver.commands, ["read"])
        self.assertTrue(run.trial["results"][-1]["protected_failure"])

    def test_illegal_odin_select_stops_before_read_or_mutation(self):
        for variant, tab in (("minimal-off", 9), ("full-off", 19),
                             ("minimal-on", 4), ("full-on", 4)):
            with self.subTest(variant=variant, tab=tab):
                run = session(variant)
                run.driver.reload = True
                with self.assertRaisesRegex(RuntimeError, "unexpected deactivation"):
                    run.attempt(run.workload.tasks[tab - 1], 1)
                self.assertEqual(run.driver.commands, [])
                self.assertTrue(run.trial["results"][0]["state_failure"])

    def test_unsafe_standby_cannot_restore_even_with_policy_on(self):
        for flags in ({"reload_safe": False}, {"protected": True, "protection": ["test"]}):
            with self.subTest(flags=flags):
                run = session("full-on")
                task = run.workload.tasks[8]
                task.update(flags)
                run.driver.reload = True
                with self.assertRaisesRegex(RuntimeError, "state_failure"):
                    run.attempt(task, 1)

    def test_initial_focus_and_setup_or_action_reads_cannot_claim_a_release(self):
        for variant in ("minimal-off", "full-on", "chrome"):
            with self.subTest(variant=variant, phase="focus"):
                run = session(variant)
                run.driver.reload = True
                with self.assertRaisesRegex(ValueError, "protected tab"):
                    run.prepare()
            for cycle, op in ((0, "read"), (1, "read"), (1, "click")):
                if variant == "chrome" and cycle and op == "read":
                    continue  # The legal Chrome signal is covered by the paired test.
                with self.subTest(variant=variant, cycle=cycle, op=op):
                    run = session(variant)
                    evaluate = run.driver.evaluate

                    def discard(task, script, deadline):
                        state, flag = evaluate(task, script, deadline)
                        return state, True if script == op else flag

                    run.driver.evaluate = discard
                    with self.assertRaisesRegex(RuntimeError, "unexpected deactivation"):
                        run.attempt(run.workload.tasks[8], cycle)
                    self.assertIs(run.trial["results"][0]["steps"][-1]["deactivated"], True)

    def test_smoke_rejects_illegal_hidden_load_or_final_read(self):
        for variant, tab in (("minimal-off", "t09"), ("full-on", "t04"),
                             ("full-on", "t24"), ("minimal-on", "t01")):
            with self.subTest(variant=variant, tab=tab):
                run = session(variant)
                run.prepare()
                inventory = run.driver.inventory

                def unloaded(deadline):
                    rows = inventory(deadline)
                    next(row for row in rows if row["id"] == tab)["load"] = "unloaded"
                    return rows

                run.driver.inventory = unloaded
                with self.assertRaisesRegex(FinalFailure, f"{tab}.*unloaded"):
                    run.work()

        run = session("full-on")
        run.prepare()
        original = run.driver.inventory
        evaluate = run.driver.evaluate

        def begin_audit(deadline):
            run.driver.evaluate = Mock(side_effect=lambda *args: (evaluate(*args)[0], True))
            return original(deadline)

        run.driver.inventory = begin_audit
        with self.assertRaisesRegex(FinalFailure, "t01.*deactivation"):
            run.work()


class Replay(unittest.TestCase):
    def test_illegal_odin_release_invalidates_every_affected_pair(self):
        w = workload()
        for suite, count, variant, tab in (("policy", 2, "minimal-off", "t09"),
                                           ("final", 5, "full-on", "t04")):
            run = metadata(w, suite)
            originals = series(w, run, [1000] * count, [700] * count)
            for channel in ("select", "before", "after"):
                with self.subTest(variant=variant, tab=tab, channel=channel):
                    trials = deepcopy(originals)
                    for trial in trials:
                        if trial["variant"] != variant:
                            continue
                        if channel == "select":
                            result = next(r for r in trial["results"]
                                          if r["cycle"] == 2 and r["id"] == tab)
                            result["deactivated"] = True
                        else:
                            rows = trial["final"][channel]
                            next(row for row in rows if row["id"] == tab)["load"] = "unloaded"
                    report = compare(run, w, trials)
                    self.assertEqual(report["status"], "invalid")
                    self.assertNotIn("savings_pct", report)
                    self.assertEqual(len(report["errors"]), count)
                    self.assertTrue(all(tab in error for error in report["errors"]))

    def test_setup_focus_action_poll_and_final_are_checked_individually(self):
        w = workload()
        run = metadata(w)
        for index in (0, 1):
            slot = run["order"][index]
            original = make_trial(w, run, index, 700)
            # A real readiness poll can legitimately return no document yet.
            first = original["results"][24 + 8]["steps"][0]
            first["pending"].append({"state": None, "elapsed_ms": 60,
                                     "errors": ["not ready"], "deactivated": None})
            validate_trial(original, slot, run, w)
            changes = {
                "setup": lambda t: t["results"][8].update(deactivated=True),
                "setup read": lambda t: t["results"][8]["steps"][0].update(deactivated=True),
                "focus": lambda t: t.update(focus_deactivated=True),
                "background": lambda t: t["results"][29].update(deactivated=True),
                "ready": lambda t: t["results"][32]["steps"][0].update(deactivated=True),
                "poll": lambda t: t["results"][32]["steps"][0]["pending"][0].update(deactivated=True),
                "action": lambda t: t["results"][32]["steps"][1].update(deactivated=True),
                "unknown": lambda t: t["results"][32]["steps"][1].pop("deactivated"),
                "numeric": lambda t: t["results"][32]["steps"][1].update(deactivated=0),
                "action reload": lambda t: t["results"][32]["steps"][1]["state"].update(document=2),
                "final": lambda t: t["final"]["reads"][-1].update(deactivated=True),
            }
            for channel, mutate in changes.items():
                with self.subTest(variant=slot["variant"], channel=channel):
                    trial = deepcopy(original)
                    mutate(trial)
                    with self.assertRaises(ValueError):
                        validate_trial(trial, slot, run, w)

    def test_eligible_odin_restores_and_chrome_memory_saver_have_distinct_rules(self):
        class Released(Driver):
            def select(driver, task, deadline):
                super().select(task, deadline)
                if driver.chrome:
                    return None
                return task["id"] in {"t09", "t19"}

            def evaluate(driver, task, script, deadline):
                state, flag = super().evaluate(task, script, deadline)
                tab = task["id"]
                if driver.chrome and tab == "t04" and tab in driver.selections:
                    # Chrome may discard a hidden, reload-safe frequent-use page.
                    state["document"] += driver.selections.count(tab)
                    flag = script == "read"
                if not driver.chrome and tab in {"t09", "t19"}:
                    state["document"] += driver.selections.count(tab)
                return state, flag

            def inventory(driver, deadline):
                rows = super().inventory(deadline)
                if not driver.chrome:
                    for row in rows:
                        if row["id"] in {"t10", "t20"}:
                            row["load"] = "unloaded"
                return rows

        w = workload()
        run = metadata(w)
        trials = [make_trial(w, run, i, 1000 if slot["variant"] == "chrome" else 750, Released)
                  for i, slot in enumerate(run["order"])]
        result = compare(run, w, trials)
        self.assertEqual(result["status"], "pass", result["errors"])
        self.assertEqual(result["summary"]["full-on"]["deactivations"], 20)
        self.assertEqual(result["summary"]["chrome"]["deactivations"], 10)
        self.assertEqual(result["summary"]["full-on"]["standby"]["attempts"], 100)
