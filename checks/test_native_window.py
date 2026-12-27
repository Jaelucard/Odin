"""Portable checks on the real failure-injection server, with no web browser."""
from http.client import HTTPConnection
import threading
import unittest
from urllib.parse import urlsplit

from workload.server import serve
from .native_window import site


class WindowFixture(unittest.TestCase):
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
        with self.subTest(path=path):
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
