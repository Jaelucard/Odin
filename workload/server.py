"""Serve only synthetic fixtures on a fresh IPv4 loopback origin."""

import argparse
from collections import Counter
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from io import BytesIO
import json
from pathlib import Path
import re
from threading import Event, Lock, Thread
import wave

from .fixtures import PAGES, page

SCRIPT = Path(__file__).with_name("page.js").read_bytes()
CHUNK = bytes(range(256)) * 16


def silent_pcm() -> bytes:
    """Finite 8 kHz unsigned PCM. Playback uses a real decoder and playhead."""
    buffer = BytesIO()
    with wave.open(buffer, "wb") as stream:
        stream.setnchannels(1)
        stream.setsampwidth(1)
        stream.setframerate(8000)
        stream.writeframes(b"\x80" * (8000 * 900))
    return buffer.getvalue()


class FixtureServer(ThreadingHTTPServer):
    request_queue_size = 64

    def __init__(self, port: int):
        self.lock = Lock()
        self.counts = Counter()
        self.audio = silent_pcm()
        super().__init__(("127.0.0.1", port), Handler)

    def visit(self, key: str) -> int:
        with self.lock:
            self.counts[key] += 1
            return self.counts[key]


class Handler(BaseHTTPRequestHandler):
    server: FixtureServer

    def log_message(self, *args):
        # No user agents, request lines or client information in evidence.
        pass

    def reply(self, content: bytes, mime: str, code: int = 200, **headers):
        self.send_response(code)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(content)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Referrer-Policy", "no-referrer")
        self.send_header("Content-Security-Policy",
                         "default-src 'self'; img-src 'self' data:; style-src 'unsafe-inline'; "
                         "object-src 'none'; frame-ancestors 'none'; base-uri 'none'")
        for name, value in headers.items():
            self.send_header(name.replace("_", "-"), value)
        self.end_headers()
        try:
            self.wfile.write(content)
        except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
            # Seeking or closing a media tab may cancel its current byte range.
            pass

    def media(self):
        data = self.server.audio
        size = len(data)
        header = self.headers.get("Range")
        if header is None:
            return self.reply(data, "audio/wav", Accept_Ranges="bytes")
        match = re.fullmatch(r"bytes=(\d{1,12})?-(\d{1,12})?", header)
        if match and any(match.groups()):
            first, last = match.groups()
            start = int(first) if first else max(0, size - int(last))
            end = min(size - 1, int(last)) if first and last else size - 1
            if start <= end:
                return self.reply(data[start:end + 1], "audio/wav", 206, Accept_Ranges="bytes",
                                  Content_Range=f"bytes {start}-{end}/{size}")
        self.reply(b"", "audio/wav", 416, Content_Range=f"bytes */{size}")

    def do_GET(self):
        if self.headers.get("Host") != f"127.0.0.1:{self.server.server_port}":
            return self.reply(b"Invalid fixture origin", "text/plain", 400)
        route, _, query = self.path.partition("?")
        key = route.rsplit("/", 1)[-1]
        html = "text/html; charset=utf-8"
        if route == f"/page/{key}" and key in PAGES:
            if not query or (query == "view=map" and PAGES[key][0] == "route"):
                return self.reply(page(key, self.server.visit(key)), html)
        if self.path == "/page.js":
            return self.reply(SCRIPT, "text/javascript; charset=utf-8")
        if self.path == "/silence.wav":
            return self.media()
        if self.path == "/chunk":
            return self.reply(CHUNK, "application/octet-stream")
        if self.path == "/unavailable":
            return self.reply(b'{"value":"Maintenance"}', "application/json", 503)
        if (self.path == f"/records/{key}" and key in PAGES
                and PAGES[key][0] in ("fetch", "retry")):
            record = json.dumps({"value": PAGES[key][2]}).encode()
            return self.reply(record, "application/json")
        if self.path == "/repro/retry":
            if self.server.visit("retry") == 1:
                return self.reply(b'<!doctype html><title>Unavailable</title><h1>503</h1>'
                                  b'<a href="/repro/retry">Retry</a>', html, 503)
            return self.reply(b"<!doctype html><title>Recovered</title><h1>Recovered</h1>", html)
        if self.path == "/repro/disconnect":
            self.close_connection = True
            return
        if self.path == "/repro/no-bridge":
            return self.reply(b"<!doctype html><title>No bridge</title><h1>Ready</h1>", html)
        self.reply(b"Unknown fixture", "text/plain", 404)


@contextmanager
def serve(port: int = 0):
    """Start one independent instance. Shut down on success or exception."""
    with FixtureServer(port) as server:
        thread = Thread(target=server.serve_forever, kwargs={"poll_interval": 0.05}, daemon=True)
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}"
        finally:
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=0)
    with serve(parser.parse_args().port) as origin:
        print(origin, flush=True)
        try:
            Event().wait()
        except KeyboardInterrupt:
            pass
