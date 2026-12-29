from contextlib import redirect_stderr
from io import StringIO
from pathlib import Path
import sys
import tempfile
import time
import unittest
from unittest.mock import Mock, patch

from bench.__main__ import main
from bench.drivers import Chrome, Odin, Pipe, WindowsPipe, arguments
from bench.protocol import strict_json
from .controls import ORIGIN, REVISION, workload


class BrowserContracts(unittest.TestCase):
    def test_inventory_is_passive_and_keeps_unexpected_pages(self):
        pipe = Mock()
        url = ORIGIN + "/page/1"
        pipe.exchange.return_value = {"ok": True, "value": [
            {"id": "t01", "url": url, "load": "ready", "visible": True}]}
        self.assertEqual(Odin(pipe, "minimal-off").inventory(5)[0]["url"], url)
        pipe.exchange.assert_called_once_with({"op": "inventory"}, 5, "seq")
        chrome = Chrome(Mock(), True)
        chrome.urls = {"t01": url}
        chrome.call = Mock(return_value={"targetInfos": [
            {"type": "page", "targetId": "one", "url": url},
            {"type": "page", "targetId": "two", "url": url},
            {"type": "page", "targetId": "other", "url": "about:blank"},
            {"type": "worker", "targetId": "worker", "url": url},
        ]})
        self.assertEqual([row["id"] for row in chrome.inventory(5)], ["t01", "t01", None])
        chrome.call.assert_called_once_with("Target.getTargets", 5)

    def test_unsupported_os_cannot_run_native_or_smoke(self):
        with patch("sys.platform", "linux"), patch("bench.__main__.launch") as launch:
            for args in (["probe"], ["smoke", "--browser", "chrome", "--out", "test"],
                         ["run", "--suite", "final", "--odin", "Odin", "--revision", REVISION,
                          "--out", "test", "--quiet-confirmed"]):
                with redirect_stderr(StringIO()) as err:
                    self.assertEqual(main(args), 2)
                    self.assertIn("require macOS", err.getvalue())
            launch.assert_not_called()

    def test_odin_command_and_response(self):
        pipe = Mock()
        pipe.exchange.side_effect = [
            {"ok": True, "value": {"window": "minimal", "policy": "off", "build": REVISION}},
            {"ok": True}, {"ok": True, "value": {"deactivated": True}},
            {"ok": True, "value": '{"status":"ready"}'}, {"ok": False, "error": "unsupported"},
            {"ok": True, "value": {"deactivated": 0}},
        ]
        driver = Odin(pipe, "minimal-off")
        self.assertEqual(driver.info(1)["build"], REVISION)
        task = workload().tasks[0]
        driver.open(task, ORIGIN + "/page/1", 2)
        self.assertEqual(pipe.exchange.call_args.args[0], {
            "op": "open", "id": "t01", "role": "active", "protection": ["test"],
            "reload_safe": False, "url": ORIGIN + "/page/1"})
        self.assertIs(driver.select(task, 3), True)
        self.assertEqual(driver.evaluate(task, "probe", 4), ({"status": "ready"}, None))
        with self.assertRaisesRegex(RuntimeError, "unsupported"):
            driver.evaluate(task, "probe", 4)
        with self.assertRaisesRegex(ValueError, "deactivation"):
            driver.select(task, 5)

    def test_odin_cannot_report_a_restore_on_open(self):
        pipe = Mock()
        pipe.exchange.return_value = {"ok": True, "value": {"deactivated": True}}
        with self.assertRaisesRegex(ValueError, "open result"):
            Odin(pipe, "minimal-on").open(workload().tasks[8], ORIGIN + "/page/9", 1)

    def test_disposable_arguments_only(self):
        with tempfile.TemporaryDirectory() as temp:
            profile = Path(temp)
            args = arguments(Path("Odin"), profile, "full-on", True)
            self.assertEqual(args, ["Odin", "--bench", "--profile-dir", temp, "--window", "full",
                                    "--policy", "on", "--width", "1280", "--height", "800"])
            smoke = arguments(Path("Chrome"), profile, "chrome", False)
            self.assertIn(f"--user-data-dir={profile}", smoke)
            self.assertIn("--remote-debugging-pipe", smoke)
            self.assertEqual(list(profile.iterdir()), [])
            timed = arguments(Path("Chrome"), profile, "chrome", True)
            self.assertEqual(timed[-1], "about:blank")
            self.assertNotIn("--disable-background-timer-throttling", timed)
            local = strict_json((profile / "Local State").read_bytes())
            self.assertEqual(local["performance_tuning"]["high_efficiency_mode"],
                             {"state": 2, "aggressiveness": 1})
            with self.assertRaises(FileExistsError):
                arguments(Path("Chrome"), profile, "chrome", True)

    def test_live_saver_verification_is_mandatory_and_detaches(self):
        driver = Chrome(Mock(), True)
        driver.call = Mock(return_value={"sessionId": "settings"})
        for setting in ({"state": 0, "aggressiveness": 1},
                        {"state": 2, "aggressiveness": 0},
                        {"state": 2, "aggressiveness": True}, {}, {"state": 1}):
            driver.js = Mock(return_value=setting)
            with self.assertRaisesRegex(ValueError, "unverified"):
                driver.check_saver("page", 10)
            self.assertIsNone(driver.session)
        driver.js = Mock(return_value={"state": 2, "aggressiveness": 1})
        self.assertEqual(driver.check_saver("page", 10)["state"], 2)
        self.assertIsNone(driver.session)

    def test_discard_belongs_to_one_document_no_background_gesture(self):
        driver = Chrome(Mock(), True)
        driver.urls["t"] = ORIGIN + "/page/t"
        driver.pages = Mock(return_value=[{"targetId": "tab", "url": driver.urls["t"]}])
        driver.call = Mock(return_value={"sessionId": "s"})
        driver.js = Mock(return_value={"state": '{"hidden":true}', "discarded": True,
                                       "hidden": True, "epoch": 125})
        task = {"id": "t"}
        self.assertIs(driver.evaluate(task, "read()", 1)[1], True)
        self.assertIs(driver.js.call_args.args[2], False)
        self.assertIs(driver.evaluate(task, "read()", 1)[1], False)
        driver.release(2)
        self.assertEqual([c.args[0] for c in driver.call.call_args_list],
                         ["Target.attachToTarget", "Target.detachFromTarget"])
        driver.select(task, 3)
        driver.js.return_value.update(epoch=126, hidden=False, state='{"hidden":false}')
        self.assertIs(driver.evaluate(task, "window.odin.step({})", 4)[1], True)
        self.assertIs(driver.js.call_args.args[2], True)
        driver.release(5)
        self.assertIsNone(driver.session)

    def test_framed_transport_handles_partial_reads_stale_replies_and_timeouts(self):
        process = Mock()
        process.stdout.fileno.return_value = 6
        process.stdin.fileno.return_value = 7
        with (patch("bench.drivers.os.set_blocking"), patch("bench.drivers.time.monotonic", return_value=0),
              patch("bench.drivers.select.select", return_value=([6], [7], [])) as ready,
              patch("bench.drivers.os.write", side_effect=lambda _, data: min(len(data), 3)),
              patch("bench.drivers.os.read") as read):
            pipe = Pipe(process, b"\0")
            read.side_effect = [b'{"method":"event"}\0{"i', b'd":1}\0{"id":3}\0']
            self.assertEqual(pipe.exchange({"method": "x"}, 10, "id"), {"id": 1})
            with self.assertRaisesRegex(ValueError, "out-of-order"):
                pipe.exchange({"method": "y"}, 10, "id")
            ready.return_value = ([], [], [])
            with self.assertRaises(TimeoutError):
                pipe.exchange({}, 10, "id")
            with self.assertRaises(TimeoutError):
                pipe.exchange({}, 0, "id")
            pipe = Pipe(process, b"\n")
            ready.return_value = ([6], [7], [])
            read.side_effect = [b'{"seq":1, "ok":true}\n', b""]
            self.assertTrue(pipe.exchange({"op": "info"}, 10, "seq")["ok"])
            with self.assertRaisesRegex(RuntimeError, "closed"):
                pipe.exchange({}, 10, "seq")


@unittest.skipUnless(sys.platform == "win32", "requires native Windows pipes")
class WindowsTransport(unittest.TestCase):
    def exchange(self, script, *, payload="hello", timeout=5):
        from bench.win32 import win32_spawn

        with tempfile.TemporaryDirectory() as temp:
            with win32_spawn([sys.executable, "-I", "-c", script], temp) as child:
                with WindowsPipe(child.reader, child.writer, b"\n") as pipe:
                    return pipe.exchange({"data": payload}, time.monotonic() + timeout, "seq")

    def test_live_json_and_rejections(self):
        script = "import sys, json\nrequest = json.loads(sys.stdin.readline())\n"
        reply = self.exchange(script + "print(json.dumps(request))", payload="x" * 65536)
        self.assertEqual(reply, {"data": "x" * 65536, "seq": 1})
        for line, message in (
            ("print('[]')", "invalid browser response"),
            ("print('{\"seq\":2}')", "out-of-order"),
            ("print('{\"seq\":1,\"seq\":1}')", "duplicate"),
            ("print('x' * 4194305)", "oversized"),
        ):
            with self.assertRaisesRegex(ValueError, message):
                self.exchange(script + line)
        with self.assertRaisesRegex(RuntimeError, "closed"):
            self.exchange(script + "sys.exit(0)")

    def test_deadlines_bound_blocking_read_and_write(self):
        for payload in ("small", "x" * 1_000_000):
            start = time.monotonic()
            with self.assertRaises(TimeoutError):
                self.exchange("import time; time.sleep(10)", payload=payload, timeout=0.25)
            self.assertLess(time.monotonic() - start, 5)
