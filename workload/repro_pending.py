"""Standalone reproduction of an interactive page waiting for a child document."""

from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Event, Thread

HTML = b"""<!doctype html>
<html lang="en"><meta charset="utf-8"><title>Pending frame</title>
<h1 id="state">Parsing</h1>
<button id="toggle" aria-expanded="false" aria-controls="panel">Toggle details</button>
<p id="panel" hidden>The panel is open.</p>
<button id="finish">Finish frame</button>
<iframe hidden src="/child" title="Delayed child"></iframe>
<script>
const pick = id => document.getElementById(id);
document.addEventListener("DOMContentLoaded", () => pick("state").textContent = "Interactive");
window.addEventListener("load", () => pick("state").textContent = "Loaded");
pick("toggle").onclick = function () {
  const panel = pick("panel");
  panel.hidden = !panel.hidden;
  this.setAttribute("aria-expanded", String(!panel.hidden));
};
pick("finish").onclick = () => fetch("/release", {method: "POST"});
</script></html>"""


@contextmanager
def pending_frame():
    """One case per origin. No other files, browsing data or external requests."""
    release = Event()

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def reply(self, body):
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Cache-Control", "no-store")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            if self.headers.get("Host") != server.server_address[0] + ":" + str(server.server_port):
                return self.send_error(400)
            if self.path == "/":
                return self.reply(HTML)
            if self.path == "/child":
                release.wait(60)
                return self.reply(b"<!doctype html><title>Child ready</title>")
            self.send_error(404)

        def do_POST(self):
            if self.path != "/release" or self.headers.get("Origin") != origin:
                return self.send_error(403)
            release.set()
            self.reply(b"")

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        origin = f"http://127.0.0.1:{server.server_port}"
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield origin
        finally:
            release.set()
            server.shutdown()
            thread.join()


if __name__ == "__main__":
    with pending_frame() as url:
        print(url, flush=True)
        try:
            Event().wait()
        except KeyboardInterrupt:
            pass
