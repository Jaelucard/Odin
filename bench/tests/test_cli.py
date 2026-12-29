from contextlib import contextmanager, nullcontext, redirect_stderr, redirect_stdout
from io import StringIO
import json
from pathlib import Path
from types import SimpleNamespace
import tempfile
import unittest
from unittest.mock import Mock, patch

from bench.__main__ import main
from bench.protocol import METRIC, WINDOWS_METRIC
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
        self.enterContext(patch("bench.platform.system", return_value="Darwin"))
        self.enterContext(patch("bench.platform.collector", return_value=self.native))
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
        driver.job = 44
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

    def test_plan_selects_metric_without_starting_a_browser(self):
        for platform, expected in (("Darwin", METRIC), ("Windows", WINDOWS_METRIC)):
            with redirect_stdout(StringIO()) as stream:
                self.assertEqual(main(["plan", "--system", platform]), 0)
            plans = json.loads(stream.getvalue())
            self.assertEqual("minimal-final" in plans, platform == "Windows")
            self.assertEqual(plans["baseline"]["controls"]["metric"], expected)
            self.assertEqual(plans["baseline"]["order"][0]["variant"], "chrome")
            if platform == "Windows":
                self.assertEqual(len(plans["minimal-final"]["order"]), 10)
                self.assertEqual(plans["minimal-final"]["order"][1]["variant"], "minimal-on")
        self.assertEqual(main(["plan", "--system", "Darwin", "--suite", "minimal-final"]), 2)
        self.assertEqual(self.events, [])
        self.native.check.assert_not_called()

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
        self.assertEqual(main([*verify, "--system", "Darwin"]), 0)
        self.assertEqual(main([*verify, "--system", "Windows"]), 2)
        self.assertEqual(main([*verify[:-1], "c" * 40]), 2)
        data = json.loads(path.read_bytes())
        for corrupt in (lambda x: x.update(system="Unknown"),
                        lambda x: x["results"].pop(),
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

    def test_windows_smoke_tags_and_legacy_darwin_replay_work_without_timed_clock(self):
        with patch("bench.platform.system", return_value="Windows"), \
                patch("bench.platform.timed_clock", side_effect=AssertionError("clock used")), \
                patch("bench.platform.execution_guard", side_effect=AssertionError("guard used")):
            self.assertEqual(main(["smoke", "--browser", "odin", "--tabs", "24", *self.args]), 0)
            path = self.out / "smoke.json"
            data = json.loads(path.read_bytes())
            self.assertEqual(data["system"], "Windows")
            verify = ["verify-smoke", str(path), "--tabs", "24", "--variant", "minimal-off",
                      "--revision", REVISION]
            with redirect_stdout(StringIO()) as stream:
                self.assertEqual(main(verify), 0)
            self.assertEqual(json.loads(stream.getvalue())["system"], "Windows")
            self.assertEqual(main([*verify, "--system", "Windows"]), 0)
            self.assertEqual(main([*verify, "--system", "Darwin"]), 2)
            legacy = dict(data)
            del legacy["system"]
            legacy_path = self.out / "legacy.json"
            legacy_path.write_text(json.dumps(legacy), encoding="utf-8")
            legacy_verify = ["verify-smoke", str(legacy_path), "--tabs", "24",
                             "--variant", "minimal-off", "--revision", REVISION]
            self.assertEqual(main([*legacy_verify, "--system", "Darwin"]), 0)
            self.assertEqual(main([*legacy_verify, "--system", "Windows"]), 2)

    def test_windows_timed_run_requires_clock_and_scopes_execution_guard(self):
        win_host = {**HOST, "system": "Windows", "ram": 16 * 1024 * 1024 * 1024}
        win_power = {
            "source": "AC",
            "modes": {
                "scheme": "381b4222-f694-41f0-9685-ff5bb260df2e",
                "overlay": "ded574b5-45a0-4f42-8737-46345c09c238",
                "battery_saver": False,
            },
        }
        win_clock = {
            "python": "3.13.14",
            "implementation": "QueryPerformanceCounter()",
            "monotonic": True,
            "adjustable": False,
            "resolution_s": 1e-7,
        }
        win_components = {
            "manifest.json": self.w.driver.MANIFEST_SHA256,
            "odin_engine.dll": "5" * 64,
            "odin_recovery.dll": "6" * 64,
            "media:bin": "7" * 64,
            "media:plugins": "8" * 64,
            "media:scanner": "9" * 64,
        }
        guard_events = []

        @contextmanager
        def track_guard():
            guard_events.append("enter")
            try:
                yield
            finally:
                guard_events.append("exit")

        def win_sample(_owner):
            total = 1000 if self.browser == "chrome" else 740
            return {
                "pressure": 1, "memory_load_pct": 42,
                "available_phys_bytes": 4 * 1024 * 1024 * 1024, "retries": 0,
                "bytes": total,
                "processes": [
                    {"pid": 10, "ppid": 1, "name": "fixture", "source": "root", "start": 1,
                     "bytes": total - 30, "private_bytes": (total - 30) * 2, "shared_commit": 10},
                    {"pid": 11, "ppid": 10, "name": "helper", "source": "job", "start": 2,
                     "bytes": 30, "private_bytes": 60, "shared_commit": 5},
                ],
            }

        with patch("bench.platform.system", return_value="Windows"), \
                patch("bench.__main__.host", return_value=win_host), \
                patch("bench.__main__.odin_components", return_value=win_components), \
                patch("bench.platform.execution_guard", track_guard):
            with patch("bench.platform.timed_clock", side_effect=ValueError("require Python 3.13")):
                self.assertEqual(main(self.run_args), 2)
                self.assertFalse(self.out.exists())
                self.assertEqual(self.events, [])
                self.assertEqual(guard_events, [])

            self.native.check.side_effect = RuntimeError("defer trials, locked")
            with patch("bench.platform.timed_clock", return_value=win_clock):
                self.assertEqual(main(self.run_args), 1)
                self.assertEqual(guard_events, [])

            self.native.check.side_effect = None
            self.native.check.return_value = win_power
            self.native.sample.side_effect = win_sample
            out2 = self.out.parent / "win-series"
            run_args2 = [*self.run_args[:-1], str(out2)]
            with patch("bench.platform.timed_clock", return_value=win_clock):
                self.assertEqual(main(run_args2), 0, self.stderr.getvalue())
                self.assertEqual(guard_events, ["enter", "exit"] * 10)
                saved_run = json.loads((out2 / "run.json").read_bytes())
                self.assertEqual(saved_run["clock"], win_clock)
                saved_trial = json.loads((out2 / "trial-01.json").read_bytes())
                self.assertEqual(saved_trial["clock"], win_clock)
            with patch("bench.platform.timed_clock", side_effect=AssertionError("replay checked live clock")):
                self.assertEqual(main(["report", str(out2), "--json"]), 0)
