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
