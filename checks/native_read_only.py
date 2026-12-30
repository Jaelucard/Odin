import argparse
from contextlib import contextmanager
import os
from pathlib import Path
import subprocess
import threading
import time

from bench.__main__ import exclusive
from bench.protocol import Workload, require
from bench.temporary import owned_directory
from workload.server import FixtureServer, Handler
from .native_window import Window
from .native_workflow import pages, product, session_contains, snapshot


PROTECTED = {
    "t01": "<form><input></form>",
    "t02": "<audio controls></audio>",
    "t03": '<script src="/remove.js"></script>',
    "t04": "<div contenteditable>Draft</div>",
    "t05": '<p onclick="void 0">Clickable</p>',
    "t06": '<body onload="window.active = true">',
}


@contextmanager
def articles():
    class Articles(Handler):
        def do_GET(self):
            if self.path == "/remove.js":
                return self.reply(b"document.currentScript.remove()", "text/javascript")
            if not self.path.startswith("/page/"):
                return self.reply(b"", "text/plain", 404)
            tab = self.path.removeprefix("/page/")
            count = self.server.visit(tab)
            text = "Replaced" if tab == "t20" and count == 2 else "Original"
            body = f"<!doctype html><title>Article {tab}</title>{PROTECTED.get(tab, '')}<p>{text}</p>"
            self.reply(body.encode(), "text/html; charset=utf-8")

    with FixtureServer(0) as server:
        server.RequestHandlerClass = Articles
        thread = threading.Thread(target=server.serve_forever, args=(0.05,), daemon=True)
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}"
        finally:
            server.shutdown()
            thread.join()


def exercise(win, profile):
    for tab in [*PROTECTED, "t21", "t19", "t20"]:
        task = win.tasks[tab]
        url = win.origin + task["page"]
        win.driver.open(task, url, time.monotonic() + 20)
        win.select(tab)
        if tab == "t21":
            win.op("keep", id=tab, text="keep_loaded")
        win.op("library-save", id=tab)
        saved = snapshot(win, "saved-" + tab)
        entry = next(link for link in saved["links"] if link["url"] == url)
        if tab in PROTECTED or tab == "t21":
            require(tab in pages(saved), f"protected page closed: {tab}")
            continue
        require(tab not in pages(saved), f"passive page stayed open: {tab}")
        reopened = win.op("library-open", id=entry["id"])
        if tab == "t20":
            changed = snapshot(win, "changed", lambda w: bool(pages(w)[reopened]["failure"]))
            require(entry in changed["links"] and pages(changed)[reopened]["load"] == "Loaded",
                    "a changed document consumed the saved entry")
            reopened = win.op("library-retry", id=reopened)
        ok = snapshot(win, "returned-" + tab, lambda w:
                      pages(w)[reopened]["load"] == "Loaded" and entry not in w["links"])
        require(session_contains(profile, reopened, pages(ok)[reopened]["generation"], url),
                "saved entry consumed before checkpoint")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--odin", type=Path, required=True)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--pressure-test", type=Path)
    args = parser.parse_args()
    binary = args.odin.resolve(strict=True)
    with exclusive(), owned_directory(prefix="odin-read-only-") as temp:
        root = Path(temp)
        if args.pressure_test:
            profile = root / "pressure"
            profile.mkdir()
            with articles() as origin:
                env = dict(os.environ, ODIN_TEST_DIR=str(binary.parent),
                           ODIN_TEST_PROFILE=str(profile), ODIN_TEST_ORIGIN=origin)
                result = subprocess.run([args.pressure_test, "--ignored", "--exact",
                                         "runtime::memory_test::passive_pressure", "--nocapture"],
                                        env=env, check=True, stdout=subprocess.PIPE, text=True, timeout=100)
                require("1 passed" in result.stdout, result.stdout)
                print("Pressure release, changed content and retry passed")
        tasks = {t["id"]: t for t in Workload.load(24).tasks}

        def record(step, data):
            print(step, flush=True)

        with articles() as origin, product(binary, args.revision, root, origin, False, record,
                                          unclassified=True) as driver:
            exercise(Window(driver, tasks, origin, record, root), root / "profile")
        print("Visit Later, protected pages and durable reopen passed")


if __name__ == "__main__":
    main()
