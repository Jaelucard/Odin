"""Offline verdict and evidence checks. No public network requests."""

import json
import unittest

from .check_public import assess
from .driver import ROOT


class CompatibilityTests(unittest.TestCase):
    def setUp(self):
        self.data = json.loads((ROOT / "public.json").read_text(encoding="utf-8"))
        self.case = self.data["cases"][0]

    def test_public_verdict_needs_exact_destination_and_all_observations(self):
        expected = self.case["expected"]
        self.assertFalse(assess(self.case, 200, True, expected, 0))
        for status, matches, observed, exceptions in [
            (503, True, expected, 0), (200, False, expected, 0), (200, True, None, 0),
            (200, True, {}, 0), (200, True, expected | {"link": False}, 0),
            (200, True, expected | {"link": 1}, 0), (200, True, expected, 1),
        ]:
            with self.subTest(status=status, matches=matches, observed=observed):
                self.assertTrue(assess(self.case, status, matches, observed, exceptions))

    def test_all_public_attempts_preserve_every_site_and_failure(self):
        for version in (1, 2, 3):
            manifest_path = ROOT / "evidence" / f"public-v{version}.json"
            data = self.data if version == 3 else json.loads(manifest_path.read_text(encoding="utf-8"))
            suffix = "" if version == 1 else f"-v{version}"
            log = ROOT / "evidence" / f"jae-public{suffix}.jsonl"
            rows = [json.loads(line) for line in log.read_text(encoding="utf-8").splitlines()]
            self.assertEqual(len({row["id"] for row in rows}), 8)
            for case, row in zip(data["cases"], rows, strict=True):
                self.assertEqual((row["id"], row["url"]), (case["id"], case["url"]))
                self.assertEqual(row["compatibility_version"], data["compatibility_version"])
                self.assertEqual(row["outcome"], "failed" if row["errors"] else "passed")
                if "observed" in row:
                    reasons = assess(case, row["http"], row["destination"],
                                     row["observed"], row["exceptions"])
                    self.assertEqual(reasons, row["errors"])
                else:
                    self.assertTrue(row["errors"])


if __name__ == "__main__":
    unittest.main()
