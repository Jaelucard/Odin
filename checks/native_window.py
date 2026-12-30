"""Untimed local AppKit/Servo checks. No desktop capture or accessibility privileges."""

import argparse
import base64
from contextlib import contextmanager
from hashlib import sha256
import json
from pathlib import Path
import threading
import time
import uuid

from bench.__main__ import exclusive
from bench.drivers import launch
from bench.protocol import Workload, require
from workload.driver import check, expression
from workload.server import FixtureServer, Handler


def check_fault(detail, disconnect):
    expected = "a closed connection" if disconnect else "HTTP 503"
    actual = detail.startswith("Could not load the requested page:") if disconnect else detail == "HTTP 503"
    require(actual, f"expected {expected}, observed {detail!r}")


@contextmanager
def site(*, restart_fault=None, disconnect=False):
    # Deliberate failure injection only in this functional suite. Frozen workload
    # content, fixture server and benchmark sessions remain unchanged.
    refuse = threading.Event()

    class Fault(Handler):
        def do_GET(self):
            if self.path == "/checks/denied":
                if refuse.is_set():
                    return self.reply(b"<!doctype html><title>Denied</title>", "text/html", 403)
                return self.reply(b"<!doctype html><title>Access restored</title>", "text/html", 200)
            if self.path == "/checks/keys":
                self.reply(b'<!doctype html><title>Preparing keyboard</title><script src="/checks/keys.js"></script>'
                           b'<p>Keyboard input</p><textarea autofocus></textarea>',
                           "text/html; charset=utf-8")
                return
            if self.path == "/checks/keys.js":
                self.reply(b'let down = null, edited = false; addEventListener("keydown", e => { down = e.key });'
                           b'addEventListener("keyup", e => { if (down === e.key && !edited) document.title = "Key " + e.key });'
                           b'addEventListener("input", e => { const field = document.querySelector("textarea");'
                           b'if (field && e && e.target === field && field.value === "x") { edited = true; document.title = "Edited draft" } });'
                           b'addEventListener("load", () => { document.querySelector("textarea").focus();'
                           b'requestAnimationFrame(() => requestAnimationFrame(() => { document.title = "Key probe" })) })',
                           "text/javascript; charset=utf-8")
                return
            if ((refuse.is_set() and self.path == "/page/t19") or
                    (restart_fault is not None and restart_fault.is_set() and self.path == "/page/t24")):
                if disconnect:
                    # Close before sending any HTTP status, headers or body.
                    self.close_connection = True
                    return
                self.reply(b"<!doctype html><title>Unavailable</title><p>Offline</p>",
                           "text/html; charset=utf-8", 503)
            else:
                super().do_GET()

    with FixtureServer(0) as server:
        server.RequestHandlerClass = Fault
        thread = threading.Thread(target=server.serve_forever, args=(0.05,), daemon=True)
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}", refuse
        finally:
            server.shutdown()
            thread.join()


def until(read, accept, label, seconds=6):
    end = time.monotonic() + seconds
    while True:
        value = read()
        if accept(value):
            return value
        if time.monotonic() >= end:
            raise TimeoutError(f"{label}: last observation {str(value)[:500]}")
        time.sleep(0.05)


class Window:
    def __init__(self, driver, tasks, origin, record, out):
        self.driver, self.tasks, self.origin = driver, tasks, origin
        self.record, self.out = record, out

    def op(self, op, **args):
        return self.driver.request(op, time.monotonic() + 12, **args)

    def js(self, tab, script):
        value, _ = self.driver.evaluate(self.tasks[tab], script, time.monotonic() + 8)
        return value

    def read(self, tab):
        return self.js(tab, expression())

    def ready(self, tab):
        state = until(lambda: self.read(tab),
                      lambda v: not check(self.tasks[tab], None, v, origin=self.origin),
                      "document identity " + tab)
        self.record("ready", state)
        return state

    def open(self, tab):
        task = self.tasks[tab]
        self.record("opening", tab)
        self.driver.open(task, self.origin + task["page"], time.monotonic() + 20)
        self.select(tab)
        return self.ready(tab)

    def select(self, tab, reloaded=False):
        deactivated = self.driver.select(self.tasks[tab], time.monotonic() + 15)
        view = self.op("view", id=tab)
        self.record("selected", dict(id=tab, deactivated=deactivated, **view))
        require(deactivated is reloaded, f"unexpected deactivation ({tab})")
        require(view["attached"] and view["focused"] and min(view["width"], view["height"]) > 0,
                "selected surface must be mounted, sized and first responder")

    def click(self, tab, selector):
        rect = self.js(tab, "JSON.stringify((r=>[r.x+r.width/2,r.y+r.height/2])("
                       f"document.querySelector({json.dumps(selector)}).getBoundingClientRect()))")
        self.op("click", id=tab, x=rect[0], y=rect[1])
        self.record("native-click", [tab, selector, rect])

    def enter(self, tab, field, text):
        self.click(tab, "#" + field)
        until(lambda: self.js(tab, "JSON.stringify(document.activeElement.id)"),
              lambda value: value == field, "DOM focus " + field)
        self.op("type", id=tab, text=text)
        return self.value(tab, field, text)

    def value(self, tab, field, text):
        state = until(lambda: self.read(tab), lambda v: v.get(field) == text, "input " + field)
        self.record("input", state)
        return state

    def settled(self, tab):
        until(lambda: self.js(tab, "JSON.stringify(document.visibilityState)"),
              lambda value: value == "visible", "visible document " + tab)
        key = json.dumps(f"__odin_raf_{uuid.uuid4().hex}")
        self.js(tab, (
            f"(()=>{{const k={key},s={{done:false,id:0}};globalThis[k]=s;"
            "s.id=requestAnimationFrame(()=>{if(globalThis[k]!==s)return;"
            "s.id=requestAnimationFrame(()=>{if(globalThis[k]===s)s.done=true})});"
            "return JSON.stringify(true)})()"
        ))
        completed = False
        try:
            until(lambda: self.js(tab, (
                f"JSON.stringify([document.visibilityState,Boolean(globalThis[{key}]&&globalThis[{key}].done)])"
            )), lambda value: value == ["visible", True], "painted frame " + tab)
            completed = True
        finally:
            try:
                self.js(tab, (
                    f"(()=>{{const k={key},s=globalThis[k];"
                    "if(s&&s.id)cancelAnimationFrame(s.id);delete globalThis[k];"
                    "return JSON.stringify(true)})()"
                ))
            except Exception:
                if completed:
                    raise

    def frame(self, tab, *, workspace=False, panes=()):
        for pane in dict.fromkeys((*panes, tab)):
            self.settled(pane)
        operation = "workspace-frame" if workspace else "frame"
        image = until(lambda: self.op(operation, id=tab), lambda v: v["ink"] > 20,
                      "expected foreground ink in native frame")
        png = base64.b64decode(image.pop("png"), validate=True)
        require(png.startswith(b"\x89PNG\r\n\x1a\n"), "missing PNG")
        path = self.out / (("workspace-" if workspace else "") + tab + ".png")
        with path.open("xb") as output:
            output.write(png)
        self.record(operation, dict(id=tab, sha256=sha256(png).hexdigest(), **image))

    def input(self):
        a = self.open("t01")
        self.enter("t01", "draft", "odin")
        self.frame("t01")
        b = self.open("t04")
        self.enter("t04", "query", "a")
        self.frame("t04")
        try:
            self.op("type", id="t01", text="leak")
        except RuntimeError as err:
            require("focused" in str(err).lower(), "unexpected hidden page rejection")
            self.record("hidden-input-refused", str(err))
        else:
            raise RuntimeError("hidden page accepted input")
        self.select("t01")
        require(self.value("t01", "draft", "odin")["document"] == a["document"], "lost draft")
        self.select("t04")
        require(self.value("t04", "query", "a")["document"] == b["document"], "lost filter")
        self.open("t03")
        before = self.js("t03", "JSON.stringify([innerWidth,innerHeight])")
        self.op("resize", width=880, height=640)
        after = until(lambda: self.js("t03", "JSON.stringify([innerWidth,innerHeight])"),
                      lambda v: v[0] < before[0] and v[1] < before[1], "page resize")
        view = self.op("view", id="t03")
        self.record("resize", dict(before=before, after=after, view=view))
        require(abs(after[0] - view["width"]) <= 2 and abs(after[1] - view["height"]) <= 2,
                "Servo CSS and AppKit point dimensions disagree")
        self.op("scroll", id="t03", x=140, y=170, dy=420)
        self.record("scrolled", until(lambda: self.read("t03"), lambda v: v["y"] > 0, "native scroll"))
        self.op("close", id="t03")
        remaining = self.op("inventory")
        require(sorted(t["id"] for t in remaining) == ["t01", "t04"], "close changed other tabs")
        self.select("t01")
        self.value("t01", "draft", "odin")

    def history(self):
        a = self.open("t02")
        destination = self.tasks["t02"]["actions"][0]["expected"]
        self.click("t02", "#open")
        for op, expected in [(None, "Map"), ("back", "Index"), ("forward", "Map")]:
            if op:
                self.op(op, id="t02")
            state = until(lambda: self.read("t02"), lambda v: v["status"] == expected, "history")
            self.record(op or "link", state)
            require(state["document"] == a["document"], "same-page history replaced the document")
            target = a if op == "back" else destination
            require(all(state[key] == target[key] for key in ("path", "heading", "status")),
                    "wrong same-page history entry")
        self.op("reload", id="t02")
        state = until(lambda: self.read("t02"), lambda v: v and v["document"] != a["document"],
                      "fresh GET on reload")
        self.record("reloaded", state)
        require(all(state[key] == destination[key] for key in ("path", "heading", "status")),
                "reload landed on the wrong history entry")

    def recovery(self, enabled, refuse, *, disconnect=False):
        self.open("t01")
        a = self.enter("t01", "draft", "preserve")
        old = self.open("t19")
        self.select("t01")
        require(self.op("pressure", level="normal") == "", "unexpected ordinary release")
        choice = self.op("pressure", level="critical")
        inventory = {t["id"]: t for t in self.op("inventory")}
        self.record("pressure", dict(chosen=choice, tabs=inventory))
        require(choice == ("t19" if enabled else ""), "wrong pressure selection")
        require(inventory["t19"]["load"] == ("unloaded" if enabled else "ready"), "unconfirmed release")
        require(inventory["t01"]["load"] == "ready", "protected draft lost")
        if enabled:
            refuse.set()
            try:
                self.driver.select(self.tasks["t19"], time.monotonic() + 15)
            except RuntimeError as error:
                self.record("rejected-restore", str(error))
                check_fault(str(error).removeprefix("Odin select failed: "), disconnect)
                require(any(t["id"] == "t19" and t["load"] == "failed" for t in self.op("inventory")),
                        "restore failure did not reach window")
            else:
                raise RuntimeError("failed request incorrectly confirmed as restored")
            finally:
                refuse.clear()
            retry = self.op("restore", id="t19")
            require(retry["deactivated"] is True, "expected a real restore")
        self.select("t19")
        new = self.ready("t19")
        require((old["document"] != new["document"]) is enabled, "unexpected restore document identity")
        self.select("t01")
        require(self.value("t01", "draft", "preserve")["document"] == a["document"], "draft replaced")

    def background(self, tab):
        self.open(tab)
        task = self.tasks[tab]
        self.click(tab, "#start")
        started = until(lambda: self.read(tab),
                        lambda v: not check(task, task["setup"][0], v, origin=self.origin),
                        "start " + tab)
        self.record("started", started)
        self.open("t01")
        hidden = until(lambda: self.read(tab),
                       lambda v: not check(task, task["actions"][0], v, started, origin=self.origin),
                       "background continuity " + tab, seconds=9)
        self.record("continued-hidden", hidden)


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--odin", type=Path, required=True)
    cli.add_argument("--revision", required=True)
    cli.add_argument("--window", choices=("minimal", "full"), default="minimal")
    cli.add_argument("--policy", choices=("on", "off"), default="off")
    cli.add_argument("--disconnect", action="store_true", help="close the recovery connection before HTTP")
    cli.add_argument("--case", choices=("input", "history", "recovery", "t06", "t07", "t08"),
                     nargs="+", default=["input", "history", "recovery", "t06", "t08", "t07"])
    cli.add_argument("--out", type=Path, required=True)
    args = cli.parse_args()
    tasks = {t["id"]: t for t in Workload.load(24).tasks}
    failed = []
    if args.disconnect and (args.policy != "on" or "recovery" not in args.case):
        cli.error("--disconnect requires policy on and the recovery case")
    with exclusive(), site(disconnect=args.disconnect) as (origin, refuse):
        args.out.mkdir(parents=True, exist_ok=False)
        with (args.out / "checks.jsonl").open("x", encoding="utf-8") as stream:
            for case in args.case:
                def record(step, data):
                    entry = dict(kind="untimed-window", case=case, revision=args.revision,
                                 window=args.window, policy=args.policy, step=step, value=data)
                    print(json.dumps(entry, allow_nan=False, separators=(",", ":")), file=stream, flush=True)

                try:
                    with launch(args.odin, f"{args.window}-{args.policy}", False) as (pid, driver):
                        info = driver.info(time.monotonic() + 30)
                        record("launch", dict(pid=pid, info=info))
                        require(info["build"] == args.revision, "binary revision mismatch")
                        win = Window(driver, tasks, origin, record, args.out)
                        if case == "recovery":
                            win.recovery(args.policy == "on", refuse, disconnect=args.disconnect)
                        elif case.startswith("t"):
                            win.background(case)
                        else:
                            getattr(win, case)()
                    record("quit", True)
                    print("PASS", case, flush=True)
                except (Exception, SystemExit) as error:
                    failed.append(case)
                    record("failure", f"{type(error).__name__}: {error}")
                    print("FAIL", case, str(error)[:500], flush=True)
                    if case == "recovery" and args.policy == "on":
                        break
    return int(bool(failed))


if __name__ == "__main__":
    raise SystemExit(main())
