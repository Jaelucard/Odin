from copy import deepcopy
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from bench.__main__ import save
from bench.protocol import strict_json
from bench.report import compare, markdown, replay
from bench.validate import validate_trial
from .controls import metadata, series, workload


def windows_clock():
    return {
        "python": "3.13.14",
        "implementation": "QueryPerformanceCounter()",
        "monotonic": True,
        "adjustable": False,
        "resolution_s": 1e-7,
    }


def windows_series(w, suite, candidate, *, candidate_commit_factor=2, reference_commit_factor=2):
    run = metadata(w, suite)
    run["host"]["system"] = "Windows"
    run["host"]["ram"] = 16 * 1024 * 1024 * 1024
    run["controls"] = w.controls("Windows")
    run["clock"] = windows_clock()
    run["components"] = {
        "manifest.json": w.driver.MANIFEST_SHA256,
        "odin_engine.dll": "5" * 64,
        "odin_recovery.dll": "6" * 64,
        "media:bin": "7" * 64,
        "media:plugins": "8" * 64,
        "media:scanner": "9" * 64,
    }
    trials = series(w, run, [1000] * len(candidate), candidate)
    for trial in trials:
        trial["host"] = run["host"].copy()
        trial["clock"] = run["clock"].copy()
        factor = reference_commit_factor if trial["variant"] == run["order"][0]["variant"] else candidate_commit_factor
        for phase in ("power_before", "power_after"):
            trial[phase]["modes"] = {
                "scheme": "381b4222-f694-41f0-9685-ff5bb260df2e",
                "overlay": "ded574b5-45a0-4f42-8737-46345c09c238",
                "battery_saver": False,
            }
        for sample in trial["samples"]:
            sample.update(memory_load_pct=42, available_phys_bytes=4 * 1024 * 1024 * 1024, retries=0)
            for row in sample["processes"]:
                row.pop("pgid")
                row["private_bytes"] = row["bytes"] * factor
                row["shared_commit"] = row["bytes"] // 2
                if row["source"] == "group":
                    row["source"] = "job"
    return run, trials


class WindowsReports(unittest.TestCase):
    def test_minimal_is_descriptive_and_final_still_needs_full_window(self):
        w = workload()
        for value in (750, 751):
            run, trials = windows_series(w, "minimal-final", [value] * 5)
            report = compare(run, w, trials)
            self.assertEqual(report["status"], "descriptive", report["errors"])
            self.assertIs(report["minimal_target_met"], value == 750)
            self.assertEqual(report["summary"]["minimal-on"]["median_private_bytes"], value * 2)
            self.assertEqual(report["summary"]["minimal-on"]["median_shared_commit_bytes"],
                             (value - 30) // 2 + 15)
            self.assertAlmostEqual(report["private_savings_pct"], report["savings_pct"])
            self.assertEqual(report["platform"], "Windows")
            md = markdown(report)
            self.assertIn("private working set", md)
            self.assertIn("private commit", md)
            self.assertIn("shared commit", md)
            self.assertIn("Windows", md)
            self.assertEqual(report["summary"]["minimal-on"]["standby"]["attempts"], 100)
        run, trials = windows_series(w, "final", [750] * 5)
        self.assertEqual(compare(run, w, trials)["status"], "pass")
        run, trials = windows_series(w, "minimal-final", [500, 748, 750, 750, 750])
        report = compare(run, w, trials)
        self.assertEqual(report["status"], "inconclusive")
        self.assertNotIn("minimal_target_met", report)

    def test_inflated_private_commit_makes_resident_win_inconclusive(self):
        w = workload()
        for suite in ("final", "minimal-final"):
            with self.subTest(suite=suite):
                run, trials = windows_series(w, suite, [750] * 5,
                                             candidate_commit_factor=50, reference_commit_factor=2)
                report = compare(run, w, trials)
                self.assertEqual(report["status"], "inconclusive", report["errors"])
                self.assertEqual(report["savings_pct"], 25)
                self.assertLess(report["private_savings_pct"], 0)
                self.assertNotIn("minimal_target_met", report)
                self.assertTrue(any("private commit" in reason for reason in report["inconclusive_reasons"]))
                md = markdown(report)
                self.assertIn("private commit did not fall", md)
                self.assertIn("higher median private commit", md)
        run, trials = windows_series(w, "final", [750] * 5,
                                     candidate_commit_factor=4, reference_commit_factor=3)
        report = compare(run, w, trials)
        self.assertEqual(report["savings_pct"], 25)
        self.assertEqual(report["private_savings_pct"], 0)
        self.assertEqual(report["status"], "inconclusive")

    def test_windows_mistagging_components_power_clock_and_memory_corruption(self):
        w = workload(1)
        run, trials = windows_series(w, "scale-1", [750])
        mac = metadata(w, "scale-1")
        self.assertEqual(compare(run, w, trials)["status"], "descriptive")
        extra_dll_run = deepcopy(run)
        extra_dll_run["components"]["vcruntime140.dll"] = "a" * 64
        extra_dll_trials = deepcopy(trials)
        for trial in extra_dll_trials:
            trial["components"] = extra_dll_run["components"].copy()
        self.assertEqual(compare(extra_dll_run, w, extra_dll_trials)["status"], "descriptive")
        for mismatch in (
            {"host": mac["host"]},
            {"host": {**run["host"], "model": "   "}},
            {"host": {**run["host"], "os": 10}},
            {"host": {**run["host"], "boot": "not-hex"}},
            {"components": mac["components"]},
            {"controls": mac["controls"]},
            {"components": run["components"] | mac["components"]},
            {"clock": None},
            {"clock": {**run["clock"], "python": "3.12.13"}},
            {"clock": {**run["clock"], "implementation": "GetTickCount64()"}},
            {"clock": {**run["clock"], "resolution_s": 0.015625}},
            {"clock": {**run["clock"], "resolution_s": 0}},
            {"clock": {**run["clock"], "monotonic": False}},
            {"clock": {**run["clock"], "adjustable": True}},
        ):
            with self.assertRaises(ValueError):
                compare(run | mismatch, w, trials)
        for key in ("odin_engine.dll", "odin_recovery.dll", "media:bin", "media:plugins", "media:scanner"):
            missing = deepcopy(run)
            del missing["components"][key]
            with self.assertRaisesRegex(ValueError, key):
                compare(missing, w, trials)
        mac_with_media = deepcopy(mac)
        mac_with_media["components"]["media:bin"] = "7" * 64
        with self.assertRaisesRegex(ValueError, "non-Darwin"):
            compare(mac_with_media, w, trials)
        for corrupt in (
            lambda t: t["host"].update(system="Darwin"),
            lambda t: t["clock"].update(resolution_s=0.0005),
            lambda t: t["power_before"]["modes"].update(battery_saver=True),
            lambda t: t["power_before"]["modes"].update(overlay="00000000-0000-0000-0000-000000000000"),
            lambda t: t["power_before"]["modes"].pop("overlay"),
            lambda t: t["samples"][0].update(pressure=2),
            lambda t: t["samples"][0].update(memory_load_pct=81),
            lambda t: t["samples"][0].update(available_phys_bytes=2 * 1024 * 1024 * 1024 - 1),
            lambda t: t["samples"][0].update(available_phys_bytes=run["host"]["ram"] + 1),
            lambda t: t["samples"][0].update(retries=-1),
            lambda t: t["samples"][0].pop("retries"),
            lambda t: t["samples"][0]["processes"][0].update(pgid=10),
            lambda t: t["samples"][0]["processes"][0].update(private_bytes=0),
            lambda t: t["samples"][0]["processes"][0].pop("private_bytes"),
            lambda t: t["samples"][0]["processes"][0].update(shared_commit=-1),
            lambda t: t["samples"][0]["processes"][0].pop("shared_commit"),
            lambda t: t["samples"][0]["processes"][1].update(source="group"),
            lambda t: t["samples"][0]["processes"][1].update(source="child"),
            lambda t: t["samples"][1]["processes"][1].update(source="tracked"),
            lambda t: t["samples"][0]["processes"][1].update(source="bundle"),
            lambda t: t["samples"][0]["processes"][1].update(source="root"),
            lambda t: t["samples"][0]["processes"].pop(),
        ):
            altered = deepcopy(trials)
            corrupt(altered[0])
            report = compare(run, w, altered)
            self.assertEqual(report["status"], "invalid")
            self.assertNotIn("savings_pct", report)
        self.assertEqual(compare(mac, w, trials)["status"], "invalid")

    def test_windows_rejects_plugin_scanner_in_scored_sample(self):
        w = workload(1)
        run, trials = windows_series(w, "scale-1", [750])
        for name in ("gst-plugin-scanner.exe", "GST-Plugin-Scanner.EXE"):
            with self.subTest(name=name):
                altered = deepcopy(trials)
                altered[1]["samples"][-1]["processes"][1]["name"] = name
                with self.assertRaisesRegex(ValueError, "plugin scanner"):
                    validate_trial(altered[1], run["order"][1], run, w)
                report = compare(run, w, altered)
                self.assertEqual(report["status"], "invalid")
                self.assertNotIn("savings_pct", report)


class PairedReports(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.w = workload()
        cls.run_data = metadata(cls.w)
        cls.trials = series(cls.w, cls.run_data, [1000, 960, 1020, 980, 1010],
                            [750, 720, 755, 746, 752])

    def test_alternating_pairs_and_ratio_of_medians(self):
        result = compare(self.run_data, self.w, self.trials)
        self.assertEqual(result["status"], "pass", result["errors"])
        self.assertEqual(result["savings_pct"], 25)
        self.assertEqual(result["summary"]["full-on"]["range_bytes"], [720, 755])
        self.assertEqual(result["summary"]["chrome"]["median_bytes"], 1000)
        self.assertEqual(result["summary"]["full-on"]["median_bytes"], 750)
        self.assertEqual(result["summary"]["full-on"]["standby"],
                         {"attempts": 100, "within_250_ms": 100, "median_ms": 250,
                          "range_ms": [250, 250], "timeouts": 0})
        self.assertEqual([pair["order"][0] for pair in result["pairs"]],
                         ["chrome", "full-on", "chrome", "full-on", "chrome"])
        self.assertAlmostEqual(result["pairs"][2]["savings_pct"], 100 * (1 - 755 / 1020))
        self.assertIn("100/100", markdown(result))

    def test_cannot_score_a_series_with_consistently_missing_library_hashes(self):
        for library in ("libodin_engine.dylib", "libodin_recovery.dylib"):
            with self.subTest(library=library):
                run = deepcopy(self.run_data)
                del run["components"][library]
                damaged = [trial | {"components": run["components"].copy()} for trial in self.trials]
                with self.assertRaisesRegex(ValueError, library):
                    compare(run, self.w, damaged)

        # A minimal, policy-off baseline can predate the separate recovery library.
        run = metadata(self.w, "baseline")
        del run["components"]["libodin_recovery.dylib"]
        trials = series(self.w, run, [1000] * 2, [750] * 2)
        self.assertEqual(compare(run, self.w, trials)["status"], "descriptive")

    def test_not_pooled_samples_or_median_of_percentages(self):
        # 191 very low observations per trial shift the pooled median toward
        # the first candidate. Each of the five trial medians remains unchanged.
        def skew(value):
            return iter([100] * 191 + [value] * 193).__next__

        trials = series(self.w, self.run_data, [980, 980, 1000, 1020, 1020],
                        [skew(v) for v in (730, 745, 760, 750, 760)])
        result = compare(self.run_data, self.w, trials)
        self.assertEqual(result["summary"]["full-on"]["median_bytes"], 750)
        self.assertEqual(result["savings_pct"], 25)
        self.assertNotAlmostEqual(sorted(p["savings_pct"] for p in result["pairs"])[2], 25)

    def test_miss_volatile_and_descriptive(self):
        def report(odin):
            return compare(self.run_data, self.w, series(self.w, self.run_data, [1000] * 5, odin))

        self.assertEqual(report([751] * 5)["status"], "miss")
        volatile = report([600, 740, 750, 740, 770])
        self.assertEqual(volatile["status"], "inconclusive")
        self.assertGreater(volatile["savings_pct"], 25)
        self.assertTrue(volatile["volatility"])
        for suite, size, count in (("scale-1", 1, 1), ("scale-8", 8, 1), ("baseline", 24, 2),
                                   ("ui", 24, 2), ("policy", 24, 2), ("stress", 38, 1)):
            w = workload(size)
            run = metadata(w, suite)
            trials = series(w, run, [1000] * count, [500] * count)
            result = compare(run, w, trials)
            self.assertEqual(result["status"], "descriptive", result["errors"])
            self.assertIn(suite, markdown(result))

    def test_subthreshold_standby_is_reported_but_is_not_a_gate(self):
        trials = deepcopy(self.trials)
        for trial in trials:
            for row in trial["results"]:
                if row["role"] == "standby" and row["cycle"]:
                    row["timings_ms"].update(resume=251, total=251)
                    row["steps"][1]["elapsed_ms"] = 251
        result = compare(self.run_data, self.w, trials)
        self.assertEqual(result["summary"]["full-on"]["standby"]["within_250_ms"], 0)
        self.assertEqual(result["status"], "pass")

    def test_deliberate_failures_cannot_pass_even_with_favorable_memory(self):
        for mutate in (
            lambda t: t["results"][32].update(outcome="timeout"),
            lambda t: t["results"][24].update(outcome="state_failure", state_failure=True,
                                               protected_failure=True),
            lambda t: t["results"][24]["steps"][-1]["state"].update(status="lost"),
            lambda t: t["results"][24]["steps"][0]["state"].update(document=2),
            lambda t: t["results"][24]["steps"][0]["state"].update(status="lost"),
            lambda t: t["results"][32].update(deactivated=True),
            lambda t: t.update(kind="functional-only"),
            lambda t: t["results"][29]["steps"][0]["state"].update(progress=0),
            lambda t: t["results"].pop(8),
            lambda t: t.update(status="failed", error="native failure"),
        ):
            trial = deepcopy(self.trials[1])
            mutate(trial)
            result = compare(self.run_data, self.w, [self.trials[0], trial, *self.trials[2:]])
            self.assertEqual(result["status"], "invalid")
            self.assertNotIn("savings_pct", result)
        trial = deepcopy(self.trials[1])
        trial["results"][32].update(outcome="timeout", protected_failure=False)
        trial["results"][24].update(outcome="state_failure", state_failure=True, protected_failure=True)
        trial["results"].pop()
        partial = compare(self.run_data, self.w, [self.trials[0], trial])
        stat = partial["trials"][1]
        self.assertEqual((stat["standby"]["attempts"], stat["standby"]["within_250_ms"],
                          stat["standby"]["timeouts"]), (20, 19, 1))
        self.assertEqual((stat["state_failures"], stat["protected_failures"]), (1, 1))
        self.assertEqual(stat["missing"], ["2/t24"])
        self.assertIn("No comparison", markdown(partial))

    def test_reject_individual_result_and_raw_trace_corruption(self):
        # A success label is never an assertion that data can bypass.
        for label, mutate in {
            "duplicate": lambda t: t["results"].__setitem__(10, t["results"][9]),
            "role": lambda t: t["results"][32].update(role="active"),
            "build": lambda t: t["results"][32].update(build="other"),
            "version": lambda t: t["results"][32].update(workload_version="other"),
            "malformed": lambda t: t["results"][32]["timings_ms"].update(resume=False),
            "infinite": lambda t: t["results"][32]["timings_ms"].update(total=float("inf")),
            "late": lambda t: t["results"][32]["timings_ms"].update(total=5000),
            "wrong action": lambda t: t["results"][32]["steps"].pop(),
            "wrong page": lambda t: t["results"][32]["steps"][1]["state"].update(id="t10"),
            "wrong origin": lambda t: t["results"][32]["steps"][1]["state"].update(origin="other"),
            "foreign sample": lambda t: t["results"][32]["samples"][0].update(bytes=1),
            "bad deadline": lambda t: t["results"][24].update(started_ms=101),
            "late samples": lambda t: t["samples"][0].update(at_ms=101),
            "missing samples": lambda t: t["samples"].pop(),
            "missing helper": lambda t: t["samples"][0]["processes"].pop(),
            "duplicate PID": lambda t: t["samples"][0]["processes"][1].update(pid=10),
            "unattributed": lambda t: t["samples"][0]["processes"][1].update(source="tracked"),
            "wrong total": lambda t: t["samples"][0].update(bytes=999999),
            "pressure": lambda t: t["samples"][1].update(pressure=2),
            "power": lambda t: t["power_after"].update(source="battery"),
            "different host": lambda t: t["host"].update(model="other"),
            "memory saver off": lambda t: t["info"]["memory_saver"].update(state=0),
            "memory saver changed": lambda t: t["after"]["memory_saver"].update(aggressiveness=2),
            "width": lambda t: t["info"].update(width=1279),
            "short interval": lambda t: t.update(interval_end_ns=t["interval_start_ns"] + 1),
        }.items():
            with self.subTest(label=label):
                trial = deepcopy(self.trials[0])
                mutate(trial)
                with self.assertRaises(ValueError):
                    validate_trial(trial, self.run_data["order"][0], self.run_data, self.w)

    def test_reject_overlap_extra_missing_mixed_and_mistagged(self):
        for trials in (self.trials[:-1], self.trials + [self.trials[0]],
                       self.trials[::-1], [None, *self.trials[1:]]):
            self.assertEqual(compare(self.run_data, self.w, trials)["status"], "invalid")
        for change in ({"run_id": "other"}, {"begin_ns": 1},
                       {"power_before": {"source": "battery"}, "power_after": {"source": "battery"}}):
            altered = [self.trials[0], {**self.trials[1], **change}, *self.trials[2:]]
            self.assertEqual(compare(self.run_data, self.w, altered)["status"], "invalid")
        for change in ({"kind": "functional-only"}, {"host": {"system": "Windows"}},
                       {"quiet_confirmed": False}, {"controls": {}}, {"order": []}):
            with self.assertRaises(ValueError):
                compare(self.run_data | change, self.w, self.trials)

    def test_replay_counts_missing_protected_tab_in_every_odin_trial(self):
        damaged = deepcopy(self.trials)
        for trial in damaged:
            if trial["variant"] == "full-on":
                trial["final"]["after"].pop(0)
        report = compare(self.run_data, self.w, damaged)
        self.assertEqual(report["status"], "invalid")
        self.assertNotIn("savings_pct", report)
        self.assertEqual(len(report["errors"]), 5)
        self.assertTrue(all("t01" in error for error in report["errors"]))
        self.assertEqual([t["protected_failures"] for t in report["trials"]
                          if t["variant"] == "full-on"], [1] * 5)

    def test_raw_final_checks_are_mandatory_and_outside_the_sample_window(self):
        mutations = {
            "no final checks": lambda f: f.clear(),
            "duplicate": lambda f: f["before"].append(f["before"][0]),
            "wrong url": lambda f: f["after"][0].update(url="http://127.0.0.1:1/other"),
            "missing unprotected tab": lambda f: f["after"].pop(12),
            "missing final read": lambda f: f["reads"].pop(0),
            "duplicated final read": lambda f: f["reads"].append(f["reads"][0]),
            "stale protected edit": lambda f: f["reads"][0]["state"].update(status="lost"),
            "changed document": lambda f: f["reads"][0]["state"].update(document=2),
            "stale background": lambda f: f["reads"][2]["state"].update(progress=1),
            "unobserved": lambda f: f["reads"][0].pop("observed_ns"),
            "before final sample": lambda f: f.update(started_ns=f["started_ns"] - 1_000_000_000),
            "stale read": lambda f: f["reads"][1].update(observed_ns=f["started_ns"]),
            "deactivated": lambda f: f["reads"][0].update(deactivated=True),
        }
        for i in (0, 1):
            specific = ({
                "alias": lambda f: f["after"][0].update(target_id=f["after"][1]["target_id"]),
                "replaced": lambda f: f["after"][0].update(target_id="replacement"),
                "unknown discard": lambda f: f["reads"][0].update(deactivated=None),
            } if i == 0 else {
                "missing load": lambda f: f["after"][1].pop("load"),
                "protected asleep": lambda f: f["before"][0].update(load="unloaded"),
                "failed": lambda f: f["after"][1].update(load="failed"),
                "lost focus": lambda f: f["after"][-1].update(visible=False),
                "extra visible tab": lambda f: f["before"][0].update(visible=True),
            })
            for label, alter in (mutations | specific).items():
                with self.subTest(trial=i, mutation=label):
                    trial = deepcopy(self.trials[i])
                    alter(trial["final"])
                    with self.assertRaises(ValueError):
                        validate_trial(trial, self.run_data["order"][i], self.run_data, self.w)
        # The automatic policy may leave an eligible, hidden tab unloaded.
        trial = deepcopy(self.trials[1])
        trial["final"]["after"][8].update(load="unloaded")
        validate_trial(trial, self.run_data["order"][1], self.run_data, self.w)

    def test_replay_from_disk_uses_raw_files_not_stale_report(self):
        with tempfile.TemporaryDirectory() as folder, patch(
                "bench.report.Workload.load", return_value=self.w):
            root = Path(folder)
            save(root / "run.json", self.run_data)
            save(root / "report.json", {"status": "pass"})
            for n, trial in enumerate(self.trials, 1):
                save(root / f"trial-{n:02}.json", trial)
            self.assertEqual(replay(root)["status"], "pass")
            invalid = deepcopy(self.trials[3])
            invalid["results"][0]["steps"][0]["state"]["id"] = "wrong"
            (root / "trial-04.json").write_text(json.dumps(invalid), encoding="utf-8")
            self.assertEqual(replay(root)["status"], "invalid")
            save(root / "trial-extra.json", {})
            with self.assertRaises(ValueError):
                replay(root)
        for bad in ('{"x":1,"x":2}', '{"x":NaN}', '{"x":Infinity}'):
            with self.assertRaises(ValueError):
                strict_json(bad)
