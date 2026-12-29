"""Portable checks on the real failure-injection server, with no web browser."""
from http.client import HTTPConnection, RemoteDisconnected
import threading
import unittest
from unittest.mock import Mock
from urllib.parse import urlsplit

from workload.server import serve
from .native_ordinary import GET_TARGET, POST_TARGET, POST_VALUE, form_destination, ordinary_site
from .native_window import check_fault, site


class WindowFixture(unittest.TestCase):
    def test_disconnect_has_no_http_status_and_preserves_other_pages(self):
        restart = threading.Event()
        with site(restart_fault=restart, disconnect=True) as (origin, archive):
            for signal, tab in ((archive, "t19"), (restart, "t24")):
                signal.set()
                try:
                    with self.assertRaises(RemoteDisconnected):
                        self.get(origin, "/page/" + tab)
                    self.assertEqual(self.get(origin, "/page/t01")[0], 200)
                finally:
                    signal.clear()
                self.assertEqual(self.get(origin, "/page/" + tab)[0], 200)
        for detail, expected in (("HTTP 503", False), ("Could not load the requested page: client error", True)):
            check_fault(detail, expected)
            with self.assertRaises(ValueError):
                check_fault(detail, not expected)
        for mode in (False, True):
            with self.assertRaises(ValueError):
                check_fault("selection timed out", mode)

    def test_form_transition_can_repeat_only_the_read(self):
        stale = "Document changed during JavaScript evaluation"
        ready = ["/page/t22", "complete"]
        for prefix in ("", "Odin eval failed: "):
            evaluate = Mock(side_effect=[RuntimeError(prefix + stale), ready])
            self.assertIsNone(form_destination(evaluate))
            self.assertEqual(form_destination(evaluate), ready)
            self.assertEqual([call.args for call in evaluate.call_args_list],
                             [("JSON.stringify([location.href,document.readyState])",)] * 2)
        for error in ("HTTP 503", "Page changed or closed.", "Servo JavaScript error: " + stale):
            with self.assertRaises(RuntimeError):
                form_destination(Mock(side_effect=RuntimeError(error)))

    def test_ordinary_form_receipts_and_counts_are_local_to_one_profile_run(self):
        with ordinary_site() as (origin, requests):
            self.assertEqual(self.get(origin, GET_TARGET)[0], 200)
            for body, expected in (("wrong", 400), ("note=" + POST_VALUE, 200)):
                client = HTTPConnection(urlsplit(origin).netloc, timeout=5)
                try:
                    client.request("POST", POST_TARGET, body)
                    reply = client.getresponse()
                    self.assertEqual(reply.status, expected)
                    self.assertNotIn(body.encode(), reply.read())
                finally:
                    client.close()
            self.assertEqual(requests(), {"GET " + GET_TARGET: 1, "POST " + POST_TARGET: 2})
        with ordinary_site() as (_, requests):
            self.assertEqual(requests(), {})

    def test_ordinary_post_drains_short_invalid_body_before_400(self):
        import select

        with ordinary_site() as (origin, requests):
            netloc = urlsplit(origin).netloc
            for path, host, expected_body in (
                (POST_TARGET, None, b"Unexpected data"),
                ("/page/t01", None, b"Wrong fixture"),
                (POST_TARGET, "other.invalid:80", b"Wrong fixture"),
            ):
                client = HTTPConnection(netloc, timeout=5)
                try:
                    client.putrequest("POST", path, skip_host=host is not None)
                    if host is not None:
                        client.putheader("Host", host)
                    client.putheader("Content-Length", "5")
                    client.endheaders()
                    readable, _, _ = select.select([client.sock], [], [], 0.35)
                    self.assertEqual(readable, [])
                    client.send(b"wrong")
                    reply = client.getresponse()
                    self.assertEqual(reply.status, 400)
                    self.assertEqual(reply.read(), expected_body)
                finally:
                    client.close()
            for headers in ([("Content-Length", "05")], [("Content-Length", "5"), ("Content-Length", "5")]):
                bad = HTTPConnection(netloc, timeout=5)
                try:
                    bad.putrequest("POST", POST_TARGET)
                    for key, value in headers:
                        bad.putheader(key, value)
                    bad.endheaders()
                    reply = bad.getresponse()
                    self.assertEqual(reply.status, 400)
                    reply.read()
                finally:
                    bad.close()
            self.assertEqual(requests(), {"POST " + POST_TARGET: 3})

    def test_restart_injection_is_independent_of_the_visit_later_fault(self):
        restart_fault = threading.Event()
        with site(restart_fault=restart_fault) as (origin, archive_fault):
            restart_fault.set()
            self.assertEqual(self.get(origin, "/page/t24")[0], 503)
            self.assertEqual(self.get(origin, "/page/t19")[0], 200)
            self.assertEqual(self.get(origin, "/page/t21")[0], 200)
            archive_fault.set()
            restart_fault.clear()
            self.assertEqual(self.get(origin, "/page/t19")[0], 503)
            self.assertEqual(self.get(origin, "/page/t24")[0], 200)

    def get(self, origin, path):
        client = HTTPConnection(urlsplit(origin).netloc, timeout=5)
        try:
            client.request("GET", path)
            reply = client.getresponse()
            return reply.status, reply.read()
        finally:
            client.close()

    def test_fault_is_scoped_to_one_document_and_one_untimed_session(self):
        with site() as (origin, refuse), serve() as unchanged:
            status, body = self.get(origin, "/page/t19")
            self.assertEqual(status, 200)
            self.assertIn(b'data-document="1"', body)
            refuse.set()
            self.assertEqual(self.get(origin, "/page/t19")[0], 503)
            self.assertEqual(self.get(origin, "/page/t01")[0], 200)
            self.assertEqual(self.get(unchanged, "/page/t19")[0], 200)
            refuse.clear()
            status, body = self.get(origin, "/page/t19")
            self.assertEqual(status, 200)
            self.assertIn(b'data-document="2"', body)
            self.assertEqual(self.get(origin, "/page/t02?view=map")[0], 200)


class ServoApiMediaCheck(unittest.TestCase):
    def test_windows_media_ready_check_allows_non_media_and_enforces_fresh_registry(self):
        import os
        from pathlib import Path
        import tempfile
        from unittest.mock import patch

        from bench.native_windows import Process
        from checks import servo_api

        servo_api.check_windows_media_ready(None, None, False)
        servo_api.check_windows_media_ready(None, "missing.db", True)

        with tempfile.TemporaryDirectory() as temp:
            reg = Path(temp) / "gst.db"
            me = os.getpid()
            other_parent = me + 1
            child_pid = me + 2
            other_pid = me + 3
            fake_gst = Mock()
            fake_gst.gst_is_initialized = Mock(return_value=0)
            fake_win = Mock()
            fake_win.processes.return_value = {me: Process(me, other_parent, "python.exe")}

            with patch.object(servo_api.c, "CDLL", return_value=fake_gst), \
                    patch("bench.native_windows.Windows", return_value=fake_win):
                with self.assertRaisesRegex(ValueError, "GStreamer not initialized"):
                    servo_api.check_windows_media_ready(1234, str(reg), True)

                fake_gst.gst_is_initialized.return_value = 1
                with self.assertRaisesRegex(ValueError, "fresh GStreamer registry not ready"):
                    servo_api.check_windows_media_ready(1234, str(reg), True)

                reg.write_bytes(b"")
                with self.assertRaisesRegex(ValueError, "fresh GStreamer registry not ready"):
                    servo_api.check_windows_media_ready(1234, str(reg), True)

                reg.write_bytes(b"registry-bytes")
                fake_win.processes.return_value = {
                    me: Process(me, other_parent, "python.exe"),
                    child_pid: Process(child_pid, me, "GST-Plugin-Scanner.EXE"),
                }
                with self.assertRaisesRegex(ValueError, rf"plugin scanner still active.*{child_pid}"):
                    servo_api.check_windows_media_ready(1234, str(reg), True)

                fake_win.processes.return_value = {
                    me: Process(me, other_parent, "python.exe"),
                    other_pid: Process(other_pid, other_parent, "gst-plugin-scanner.exe"),
                }
                servo_api.check_windows_media_ready(1234, str(reg), True)
