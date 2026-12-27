"""Run from the repository root with python -m unittest workload.test_workload."""

from collections import Counter
from hashlib import sha256
from http.client import HTTPConnection, RemoteDisconnected
import json
import unittest
from urllib.parse import urlsplit

from .driver import ROOT, check, expression, load_manifest, session
from .fixtures import PAGES
from .server import serve


class WorkloadTests(unittest.TestCase):
    def setUp(self):
        self.data = load_manifest()
        self.tasks = {t["id"]: t for t in self.data["tasks"]}

    def test_frozen_inputs(self):
        frozen = json.loads((ROOT / "freeze.json").read_text(encoding="utf-8"))
        self.assertEqual(frozen["workload_version"], self.data["workload_version"])
        self.assertEqual(frozen["fixture_revision"], 2)
        self.assertEqual(set(frozen["sha256"]), {
            "driver.py", "fixtures.py", "manifest.json", "page.js", "server.py"
        })
        for filename, expected in frozen["sha256"].items():
            content = (ROOT / filename).read_bytes().replace(b"\r\n", b"\n")
            self.assertEqual(sha256(content).hexdigest(), expected, filename)

    def test_counts_roles_and_schedule(self):
        self.assertEqual(self.data["cycles"], 2)
        self.assertEqual(self.data["settle_ms"], 5000)
        self.assertEqual(self.data["slot_ms"], 2000)
        self.assertEqual(len(self.data["tasks"]), 38)
        self.assertEqual(set(self.tasks), set(PAGES))
        roles = ("active", "background", "standby", "dormant")
        for size, counts in [(1, (1, 0, 0, 0)), (8, (5, 3, 0, 0)),
                             (24, (5, 3, 10, 6)), (38, (5, 3, 10, 20))]:
            tasks = session(self.data, size)
            self.assertEqual(len({t["id"] for t in tasks}), size)
            self.assertEqual(Counter(t["role"] for t in tasks), Counter(dict(zip(roles, counts))))
            self.assertEqual([t["at_ms"] for t in tasks], list(range(0, size * 2000, 2000)))
        with self.assertRaises(KeyError):
            session(self.data, 9)

    def test_action_contract_and_fixture_eligibility(self):
        for key, task in self.tasks.items():
            with self.subTest(key=key):
                self.assertEqual(task["kind"], PAGES[key][0])
                self.assertEqual(task["timeout_ms"], 5000)
                self.assertEqual(task["page"], "/page/" + key)
                self.assertEqual(task["expected"]["id"], key)
                self.assertEqual(task["expected"]["path"], task["page"])
                self.assertEqual(task["protected"], key in {"t01", "t03", "t06", "t07", "t08"})
                self.assertEqual(task["protected"], bool(task["protection"]))
                self.assertNotEqual(task["protected"], task["reload_safe"])
                self.assertTrue(task["actions"])
                for step in task["setup"] + task["actions"][:-1]:
                    self.assertTrue(step["expected"])
                self.assertNotIn("expected", task["actions"][-1])
                for step in task["setup"] + task["actions"]:
                    self.assertNotIn("expected", expression(step))
                    if step["op"] == "progress":
                        self.assertEqual(task["role"], "background")
                        self.assertEqual(expression(step), expression())
        with self.assertRaises(ValueError):
            expression({"op": "unknown"})

    def test_identity_types_document_and_protected_state(self):
        task = self.tasks["t01"]
        action = task["actions"][0]
        state = dict(id="t01", document=1, path="/page/t01", kind="draft",
                     origin="http://127.0.0.1:8081", status="Reviewing", hidden=False,
                     draft="Atlas plan", preview="Atlas plan", fault="")
        self.assertEqual(check(task, action, state, previous=state), [])
        for change in [dict(id="t02"), dict(draft=""), dict(preview="Atlas"),
                       dict(path="/page/t01#other"), dict(document=2), dict(document=True),
                       dict(origin="http://127.0.0.1:8082"), dict(hidden=0),
                       dict(hidden=True), dict(fault="script error"), dict(kind="journal")]:
            with self.subTest(change=change):
                self.assertTrue(check(task, action, state | change, previous=state))
        self.assertTrue(check(task, action, state, origin="http://127.0.0.1:8082"))
        self.assertTrue(check(task, action, None))

    def test_progress_requires_same_hidden_running_document(self):
        task = self.tasks["t08"]
        action = task["actions"][0]
        prior = dict(id="t08", document=1, path="/page/t08", kind="transfer", hidden=False,
                     origin="http://127.0.0.1:8081", status="Receiving", progress=4096,
                     hiddenProgress=0, fault="")
        state = prior | dict(hidden=True, progress=8192, hiddenProgress=8192)
        self.assertFalse(check(task, action, state, prior))
        self.assertTrue(check(task, action, state))
        self.assertTrue(check(task, action, state, state))
        for change in [dict(progress=8191), dict(hidden=False), dict(document=2),
                       dict(hiddenProgress=4096), dict(hiddenProgress=12288),
                       dict(progress="8192"), dict(status="Paused")]:
            with self.subTest(change=change):
                self.assertTrue(check(task, action, state | change, prior))


def request(origin, route, **headers):
    conn = HTTPConnection(urlsplit(origin).netloc, timeout=3)
    try:
        conn.request("GET", route, headers=headers)
        response = conn.getresponse()
        return response.status, response.headers, response.read()
    finally:
        conn.close()


class ServerTests(unittest.TestCase):
    def setUp(self):
        self.origin = self.enterContext(serve())

    def test_all_entries_are_real_pages(self):
        for task in session(load_manifest(), 38):
            code, headers, body = request(self.origin, task["page"])
            self.assertEqual(code, 200)
            self.assertEqual(headers["Cache-Control"], "no-store")
            self.assertIn(f'data-id="{task["id"]}"'.encode(), body)
            self.assertIn(b'src="/page.js"', body)
            for action in task["setup"] + task["actions"]:
                if "target" in action:
                    self.assertIn(f'id="{action["target"][1:]}"'.encode(), body)
        for path in ["/page/t00", "/page/t39", "/manifest.json", "/records/t01",
                     "/page/t01?bad=1", "/../README.md", "/page.js?url=external"]:
            self.assertEqual(request(self.origin, path)[0], 404)
        self.assertEqual(request(self.origin, "/page/t01", Host="example.org")[0], 400)

    def test_document_numbers_and_http_retry_are_per_server(self):
        with serve() as second:
            self.assertNotEqual(second, self.origin)
            for site, number in [(self.origin, 1), (self.origin, 2), (second, 1)]:
                self.assertIn(f'data-document="{number}"'.encode(), request(site, "/page/t01")[2])
                self.assertEqual(request(site, "/repro/retry")[0], 503 if number == 1 else 200)
            self.assertEqual(request(self.origin, "/unavailable")[0], 503)
            self.assertEqual(json.loads(request(self.origin, "/records/t05")[2]), {"value": "Gate 4"})
            self.assertNotIn(b"window.odin", request(self.origin, "/repro/no-bridge")[2])
            with self.assertRaises(RemoteDisconnected):
                request(self.origin, "/repro/disconnect")

    def test_real_pcm_bytes_ranges_and_transfer_payload(self):
        code, headers, wav = request(self.origin, "/silence.wav")
        self.assertEqual((code, headers["Content-Type"]), (200, "audio/wav"))
        self.assertEqual((wav[:4], wav[8:12]), (b"RIFF", b"WAVE"))
        self.assertEqual(wav[44:], b"\x80" * 8000 * 900)
        for header, expected in [("bytes=0-43", wav[:44]), ("bytes=-9", wav[-9:]),
                                 ("bytes=7200000-", wav[-44:])]:
            code, headers, body = request(self.origin, "/silence.wav", Range=header)
            self.assertEqual(code, 206)
            self.assertIn("/7200044", headers["Content-Range"])
            self.assertEqual(body, expected)
        for header in ["bytes=-", "bytes=2-1", "bytes=7200044-", "bytes=-0", "bytes=0-1,4-5"]:
            self.assertEqual(request(self.origin, "/silence.wav", Range=header)[0], 416)
        self.assertEqual(request(self.origin, "/chunk")[2], bytes(range(256)) * 16)


if __name__ == "__main__":
    unittest.main()
