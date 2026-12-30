import argparse
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import threading
import time

from bench.platform import exclusive
from bench.protocol import require
from checks.windows_ui import isolated_workspace, until


@contextmanager
def pages():
    seen = []
    main = b"""<!doctype html><title>Link source</title>
        <a style="display:block;height:60vh" href="/dest"><b>Odin one</b> Odin two</a>
        <p hidden>Odin not shown</p><div style="height:160vh"></div>
        <p>Odin three [brackets]</p>
        <script>document.addEventListener('selectionchange',()=>{
        const text=getSelection().toString();
        if(text==='Odin')fetch('/selected');
        if(!text)fetch('/cleared');
        });</script>"""

    class Site(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_GET(self):
            if self.headers.get('Host') != authority:
                return self.send_error(400)
            seen.append(self.path)
            body = main if self.path == '/' else b"<!doctype html><title>Destination</title><p>Other needle</p>"
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(body)

    with ThreadingHTTPServer(('127.0.0.1', 0), Site) as server:
        authority = f'127.0.0.1:{server.server_port}'
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield f'http://{authority}', seen
        finally:
            server.shutdown()
            thread.join()


def link(ui, item=None):
    pos = (295 << 16) | 212
    if item is None:
        ui.post(0, 0x0207, 16, pos)
        ui.post(0, 0x0208, 0, pos)
        return
    ui.post(0, 0x0204, 2, pos)
    ui.post(0, 0x0205, 0, pos)
    until(ui.menu_popup, bool, "link context menu")
    for key in [40] * (item + 1) + [13]:
        ui.post(0, 0x0100, key, 1)
        ui.post(0, 0x0101, key, 0xc0000001)
    until(ui.menu_popup, lambda handle: not handle, "closed link menu")


def find(ui, text):
    ui.menu_item(146, 2)
    ui.panel("Commands")
    ui.enter(158, "Find in page")
    ui.has_result("Find in page")
    ui.click(165)
    ui.wait_focus(158)
    ui.wait_text(158, "")
    ui.enter(158, text)


def exercise(binary):
    with isolated_workspace(binary, "page-tools") as (ui, profile), pages() as (origin, seen):
        ui.enter(143, origin + "/", 13)
        ui.wait_text(103, "Link source", 15)
        ui.wait_focus(0)
        time.sleep(0.35)
        link(ui, 2)
        ui.wait_text(176, "Link saved to Visit Later.")
        records = json.loads((profile / "library-v1.json").read_text(encoding="utf8"))
        require(origin + "/dest" in json.dumps(records), "wrong saved link")
        require("/dest" not in seen, "save fetched a link")
        link(ui)
        ui.wait_text(104, "Destination", 12)
        ui.wait_text(143, origin + "/")
        require(seen.count("/dest") == 1, "middle click should open one tab")
        pos = (295 << 16) | 212
        ui.post(0, 0x0201, 9, pos)
        ui.post(0, 0x0202, 8, pos)
        ui.wait_text(105, "Destination", 12)
        ui.wait_text(143, origin + "/")
        require(seen.count("/dest") == 2, "Ctrl-click should open one tab")
        link(ui, 1)
        ui.visible(169)
        ui.visible(170)
        until(lambda: seen.count("/dest"), lambda n: n == 3, "one request in other pane")
        ui.wait_text(143, origin + "/")
        find(ui, "odin")
        ui.wait_text(162, "1 of 3")
        until(lambda: "/selected" in seen, bool, "selected text in source")
        ui.post(158, 0x0100, 13, 1)
        ui.wait_text(162, "2 of 3")
        ui.click(166)
        ui.wait_text(162, "1 of 3")
        ui.click(166)
        ui.wait_text(162, "3 of 3")
        ui.enter(158, "[brackets]")
        ui.wait_text(162, "1 of 1")
        ui.enter(158, "Other needle")
        ui.wait_text(162, "No matches")
        ui.post(158, 0x0100, 27, 1)
        ui.visible(158, False)
        ui.click(170)
        ui.wait_text(143, origin + "/dest")
        find(ui, "Other needle")
        ui.wait_text(162, "1 of 1")
        ui.click(152)
        ui.visible(158, False)
        ui.wait_text(143, origin + "/dest")
        ui.close()
        return {"savedWithoutRequest": True, "targetRequests": seen.count("/dest"), "findBothPanes": True}


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--odin", type=Path, required=True)
    with exclusive():
        print(json.dumps(exercise(parser.parse_args().odin.resolve(strict=True))))
