from contextlib import contextmanager, nullcontext, redirect_stderr, redirect_stdout
from io import StringIO
import json
from pathlib import Path
from types import SimpleNamespace
import tempfile
import unittest
from unittest.mock import Mock, patch

from bench.__main__ import main
from bench.trial import Session
from .controls import (
    Clock, Driver, HOST, ORIGIN, POWER, REVISION, metadata, sample, synthetic_sampling, workload,
)


class CommandFlow(unittest.TestCase):
    """Exercise the CLI and evidence writer with controlled environment boundaries."""

    def setUp(self):
        self.out = Path(self.enterContext(tempfile.TemporaryDirectory())) / "series"
        self.events, self.clock, self.w = [], Clock(), workload()
        self.failure = False
        self.driver_class = Driver
        self.browser = None
        self.stdout = self.enterContext(redirect_stdout(StringIO()))
        self.stderr = self.enterContext(redirect_stderr(StringIO()))
        self.native = Mock()
        self.native.check.return_value = POWER
        self.native.sample.side_effect = lambda owner: sample(1000 if self.browser == "chrome" else 740)

        def nanos():
            self.clock.sleep(0.001)
            return round(self.clock.now * 1e9)

        self.enterContext(patch.dict("sys.modules", {
            "workload.server": SimpleNamespace(serve=lambda: nullcontext(ORIGIN))}))
        self.enterContext(patch("bench.__main__.Workload.load", return_value=self.w))
        self.enterContext(patch("bench.__main__.host", return_value=HOST))
        self.enterContext(patch("bench.__main__.Darwin", return_value=self.native))
        self.enterContext(patch("bench.__main__.time", SimpleNamespace(
            monotonic=self.clock.monotonic, monotonic_ns=nanos)))
        self.enterContext(patch("bench.__main__.exclusive", nullcontext))
        self.enterContext(patch("bench.__main__.launch", self.launch))
        self.components = metadata(self.w)["components"]
        self.enterContext(patch("bench.__main__.odin_components", return_value=self.components))
        self.enterContext(patch("bench.__main__.Session",
                                lambda *args: Session(*args, clock=self.clock)))
        self.enterContext(patch("bench.trial.sampling", synthetic_sampling))
        self.args = ["--odin", __file__, "--chrome", __file__,
                     "--revision", REVISION, "--out", str(self.out)]
        self.run_args = ["run", "--suite", "final", "--quiet-confirmed", *self.args]

    @contextmanager
    def launch(self, binary, variant, timed):
        self.assertIsNone(self.browser)
        self.events.append(variant)
        self.browser = variant
        driver = self.driver_class(self.clock)
        driver.chrome = variant == "chrome"
        info = {"width": 1280, "height": 800}
        if variant == "chrome":
            info.update(window="chrome", policy="balanced", build="Chrome/fixture",
                        memory_saver={"state": 2, "aggressiveness": 1})
        else:
            window, policy = variant.split("-")
            info.update(build=REVISION, window=window, policy=policy)
        driver.info = lambda _: info.copy()
        if self.failure:
            driver.reload = True
        try:
            yield 10, driver
        finally:
            self.browser = None

    def test_collect_replay_and_refuse_to_overwrite(self):
        self.assertEqual(main(self.run_args), 0, self.stderr.getvalue() + self.stdout.getvalue())
        self.assertEqual(self.events, ["chrome", "full-on", "full-on", "chrome"] * 2
                         + ["chrome", "full-on"])
        self.assertEqual(len(list(self.out.glob("trial-*"))), 10)
        report = json.loads((self.out / "report.json").read_bytes())
        self.assertEqual(report["savings_pct"], 26)
        self.assertEqual(main(["report", str(self.out), "--json"]), 0)
        self.assertEqual(main(self.run_args), 2)
        self.assertEqual(len(self.events), 10)
        self.assertEqual(report, json.loads((self.out / "report.json").read_bytes()))

    def test_policy_suite_requires_recovery_library_before_any_launch(self):
        del self.components["libodin_recovery.dylib"]
        self.assertEqual(main(self.run_args), 2)
        self.assertIn("libodin_recovery.dylib", self.stderr.getvalue())
        self.assertEqual(self.events, [])

    def test_guard_preserves_preflight_failure_and_never_launches(self):
        self.native.check.side_effect = RuntimeError("defer trials, pressure")
        self.assertEqual(main(self.run_args), 1)
        self.assertEqual(self.events, [])
        self.assertIn("defer trials", (self.out / "report.md").read_text(encoding="utf-8"))
        self.assertEqual(main(["report", str(self.out)]), 1)

    def test_stop_series_after_protected_loss(self):
        self.failure = True
        self.assertEqual(main(self.run_args), 1)
        self.assertEqual(self.events, ["chrome"])
        report = json.loads((self.out / "report.json").read_bytes())
        self.assertNotIn("savings_pct", report)
        self.assertIn("protected", report["errors"][0])
        self.assertEqual(report["trials"][0]["protected_failures"], 1)
        trial = json.loads((self.out / "trial-01.json").read_bytes())
        self.assertEqual(trial["status"], "failed")
        self.assertEqual(len(trial["results"]), 24)

    def test_smoke_is_functional_only(self):
        self.assertEqual(main(["smoke", "--browser", "odin", "--tabs", "24", *self.args]), 0)
        data = json.loads((self.out / "smoke.json").read_bytes())
        self.assertEqual(data["kind"], "functional-only")
        self.assertEqual(len(data["results"]), 72)
        for key in ("samples", "elapsed_ms", "timings_ms"):
            self.assertNotIn(key, json.dumps(data))
        self.native.sample.assert_not_called()
        self.assertEqual(main(["report", str(self.out)]), 2)

    def test_replay_smoke_checks_the_actual_observations_offline(self):
        self.assertEqual(main(["smoke", "--browser", "odin", "--tabs", "24", *self.args]), 0)
        path = self.out / "smoke.json"
        verify = ["verify-smoke", str(path), "--tabs", "24", "--variant", "minimal-off", "--revision", REVISION]
        self.assertEqual(main(verify), 0, self.stderr.getvalue())
        self.assertEqual(main([*verify[:-1], "c" * 40]), 2)
        data = json.loads(path.read_bytes())
        for corrupt in (lambda x: x["results"].pop(),
                        lambda x: x["results"][0]["steps"][0]["state"].update(id="wrong"),
                        lambda x: x["results"][24].update(scheduled_ms=0),
                        lambda x: x["results"][24].update(started_ms=0),
                        lambda x: x["results"][0]["steps"][0].update(elapsed_ms=5001),
                        lambda x: x.update(interval_end_ns=10),
                        lambda x: x["final"].update(started_ns=10, finished_ns=1),
                        lambda x: x["final"]["reads"][0].update(observed_ns=0),
                        lambda x: x["final"]["after"].pop(),
                        lambda x: x["final"]["reads"][0]["state"].update(document=99),
                        lambda x: x.update(samples=[])):
            broken = json.loads(json.dumps(data))
            corrupt(broken)
            path.write_text(json.dumps(broken), encoding="utf-8")
            self.assertEqual(main(verify), 2)
        self.assertEqual(self.events, ["minimal-off"])
        self.native.sample.assert_not_called()

    def test_t01_disappears_at_50_seconds_after_its_last_action(self):
        lost = []

        class Lost(Driver):
            def select(driver, task, deadline):
                if not driver.chrome and task["id"] == "t02" and driver.selections.count("t02") == 1:
                    del driver.urls["t01"]
                    lost.append(driver.clock.monotonic())
                return super().select(task, deadline)

        self.driver_class = Lost
        self.assertEqual(main(self.run_args), 1)
        self.assertEqual(self.events, ["chrome", "full-on"])
        trial = json.loads((self.out / "trial-02.json").read_bytes())
        self.assertAlmostEqual(lost[0] - trial["interval_start_ns"] / 1e9, 50)
        self.assertEqual(len(trial["samples"]), 384)
        self.assertEqual(len(trial["results"]), 72)
        self.assertEqual(len(trial["final"]["before"]), 23)
        self.assertEqual(trial["final"]["failure"]["id"], "t01")
        report = json.loads((self.out / "report.json").read_bytes())
        self.assertEqual(report["trials"][1]["protected_failures"], 1)
        self.assertNotIn("savings_pct", report)
        self.assertEqual(main(["report", str(self.out)]), 1)

        smoke = self.out.parent / "smoke"
        self.assertEqual(main(["smoke", "--browser", "odin", "--tabs", "24",
                               *self.args[:-1], str(smoke)]), 2)
        data = json.loads((smoke / "smoke.json").read_bytes())
        self.assertEqual(data["status"], "invalid")
        self.assertEqual(data["final"]["failure"]["id"], "t01")

    def test_protected_final_read_timeout_is_counted_and_stops_the_series(self):
        class Late(Driver):
            auditing = False

            def inventory(driver, deadline):
                driver.auditing = True
                return super().inventory(deadline)

            def select(driver, task, deadline):
                self.assertFalse(driver.auditing, "a final check activated a tab")
                return super().select(task, deadline)

            def evaluate(driver, task, script, deadline):
                if driver.auditing:
                    self.assertEqual(script, "read")
                    if task["id"] == "t03":
                        driver.clock.sleep(task["timeout_ms"] / 1000)
                return super().evaluate(task, script, deadline)

        self.driver_class = Late
        self.assertEqual(main(self.run_args), 1)
        self.assertEqual(self.events, ["chrome"])
        report = json.loads((self.out / "report.json").read_bytes())
        self.assertNotIn("savings_pct", report)
        trial = report["trials"][0]
        self.assertEqual((trial["protected_failures"], trial["timeouts"]), (1, 1))
        self.assertEqual(trial["standby"]["timeouts"], 0)
        self.assertEqual(trial["failures"], [
            {"cycle": "final", "id": "t03", "outcome": "timeout", "reason": "late final read"}])
