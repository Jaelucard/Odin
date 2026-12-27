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
    Clock, Driver, HOST, ORIGIN, POWER, REVISION, sample, synthetic_sampling, workload,
)


class CommandFlow(unittest.TestCase):
    """Exercise the CLI and evidence writer with controlled environment boundaries."""

    def setUp(self):
        self.out = Path(self.enterContext(tempfile.TemporaryDirectory())) / "series"
        self.events, self.clock, self.w = [], Clock(), workload()
        self.failure = False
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
        self.enterContext(patch("bench.__main__.odin_components",
                                return_value={"manifest.json": self.w.driver.MANIFEST_SHA256}))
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
        driver = Driver(self.clock)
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
