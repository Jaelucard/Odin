"""Exercise normal GET and form safeguards on local pages with fixture recognition disabled."""
import argparse
from collections import Counter
from contextlib import contextmanager
import json
from pathlib import Path
import threading

from bench.__main__ import exclusive
from bench.temporary import owned_directory
from bench.protocol import Workload, require
from workload.server import FixtureServer, Handler
from .native_window import Window, until
from .native_workflow import pages, product, snapshot

DRAFT = "odin-draft-unclassified"
POST_VALUE = "odin-post-unclassified"
GET_TARGET = "/page/t02?view=map"
POST_TARGET = "/page/t22"
# Layout dimensions can be available before the newly inserted button is
# the hit-test target. Wait for the actual centre point before a single click.
FORM_READY = """JSON.stringify((() => {
    const button = document.getElementById("ordinary-submit");
    if (!button) return false;
    const box = button.getBoundingClientRect();
    return box.width > 0 && box.height > 0 &&
        document.elementFromPoint(box.x + box.width/2, box.y + box.height/2) === button;
})())"""


@contextmanager
def ordinary_site(*, refuse=None):
    """One GET and one POST destination. Record counts, never request bodies."""
    counts = Counter()
    lock = threading.Lock()

    class Forms(Handler):
        def count(self):
            with lock:
                counts[self.command + " " + self.path] += 1

        def do_GET(self):
            if self.path.startswith("/page/"):
                self.count()
            if self.path == "/page/t19" and refuse is not None and refuse.is_set():
                return self.reply(b"<!doctype html><title>Unavailable</title>", "text/html", 503)
            super().do_GET()

        def read_body(self, expected=None):
            lengths = self.headers.get_all("Content-Length") or []
            if self.headers.get_all("Transfer-Encoding") or len(lengths) != 1:
                return False
            raw = lengths[0]
            if raw != "0" and not (raw.isascii() and raw.isdigit() and not raw.startswith("0")):
                return False
            length = int(raw)
            if length > 4096:
                return False
            previous = self.connection.gettimeout()
            self.connection.settimeout(1.5)
            try:
                if expected is not None and length == len(expected):
                    data = bytearray()
                    remaining = length
                    while remaining > 0:
                        chunk = self.rfile.read(remaining)
                        if not chunk:
                            return False
                        data.extend(chunk)
                        remaining -= len(chunk)
                    return bytes(data) == expected
                remaining = length
                while remaining > 0:
                    chunk = self.rfile.read(remaining)
                    if not chunk:
                        return False
                    remaining -= len(chunk)
                return False
            except TimeoutError:
                self.close_connection = True
                return False
            finally:
                self.connection.settimeout(previous)

        def do_POST(self):
            failing = refuse is not None and refuse.is_set()
            allowed = self.path == POST_TARGET or (failing and self.path == "/page/t01")
            if self.headers.get("Host") != f"127.0.0.1:{self.server.server_port}" or not allowed:
                self.read_body()
                return self.reply(b"Wrong fixture", "text/plain", 400)
            self.count()
            expected = ("note=" + POST_VALUE).encode()
            if not self.read_body(expected):
                return self.reply(b"Unexpected data", "text/plain", 400)
            if failing:
                return self.reply(b"<!doctype html><title>Unavailable</title>", "text/html", 503)
            self.reply(b"<!doctype html><title>Submission received</title><p>Recorded</p>",
                       "text/html; charset=utf-8")

    def recorded():
        with lock:
            return dict(counts)

    with FixtureServer(0) as server:
        server.RequestHandlerClass = Forms
        thread = threading.Thread(target=server.serve_forever, args=(0.05,), daemon=True)
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}", recorded
        finally:
            server.shutdown()
            thread.join()


def form_script(method):
    target = GET_TARGET if method == "GET" else POST_TARGET
    fields = ("view", "map") if method == "GET" else ("note", POST_VALUE)
    # A real click submits the ordinary HTML form. Only the source document
    # gets this extra control. Never change the frozen files or the responses.
    spec = json.dumps([method, target.split("?")[0], *fields])
    return """JSON.stringify((([method, path, name, value]) => {
        const form = document.createElement("form");
        form.style.cssText = "position:fixed;top:20px;left:20px;z-index:99999";
        form.method = method;
        form.action = path;
        const field = document.createElement("input");
        field.type = "hidden"; field.name = name; field.value = value;
        const button = document.createElement("button");
        button.id = "ordinary-submit"; button.type = "submit"; button.textContent = "Submit";
        form.append(field, button); document.body.append(form);
        return button.getBoundingClientRect().width > 0;
    })(""" + spec + "))"


def form_destination(evaluate):
    """Read a form result once. A replaced document invalidates just this observation."""
    try:
        return evaluate("JSON.stringify([location.href,document.readyState])")
    except RuntimeError as error:
        # The ABI and AppKit use the same diagnostics. Only the control pipe
        # adds a prefix. Never retry an input, a script error or a failed load.
        if str(error).removeprefix("Odin eval failed: ") not in {
                "Document changed during JavaScript evaluation",
                "Document is not ready for JavaScript",
                "No ready document for this request."}:
            raise
        return None


def submit(win, source, method):
    target = GET_TARGET if method == "GET" else POST_TARGET
    win.open(source)
    require(win.op("get-intent", id=source) is True, "source did not start with an observed GET")
    inserted = win.js(source, form_script(method))
    require(inserted is True, "missing submit button")
    until(lambda: win.js(source, FORM_READY), lambda ok: ok is True, "submit button hit target")
    win.click(source, "#ordinary-submit")
    snapshot(win, method + "-form", lambda w: pages(w)[source]["url"] == win.origin + target and
             pages(w)[source]["load"] == "Loaded" and
             (method == "GET" or pages(w)[source]["title"] == "Submission received"))
    # The URL update can precede the engine's document verification. Only
    # retry the read. A second click would submit the form twice.
    actual = until(lambda: form_destination(lambda script: win.js(source, script)),
                   lambda s: s == [win.origin + target, "complete"], "form destination")
    require(win.op("get-intent", id=source) is False, f"{method} form incorrectly restartable")
    win.op("keep", id=source, text="keep_running")
    win.record(method + "-result", {"document": actual, "restartable": False})


def first_run(win):
    win.open("t01")
    win.enter("t01", "draft", DRAFT)
    require(win.op("get-intent", id="t01") is False, "edited page still restartable")
    win.op("keep", id="t01", text="keep_running")
    submit(win, "t03", "GET")
    submit(win, "t04", "POST")

    original = win.open("t19")
    win.op("library-save", id="t19")
    stored = snapshot(win, "ordinary-save")
    require("t19" in pages(stored) and len(stored["links"]) == 1, "unclassified tab was released")
    link = stored["links"][0]
    require(win.op("library-open", id=link["id"]) == "t19", "duplicate changed keys")
    require(win.read("t19")["document"] == original["document"], "duplicate navigated the original")
    win.op("shortcut", id="t19", text="close-tab")
    snapshot(win, "explicit-close", lambda s: "t19" not in pages(s))
    reopened = win.op("library-open", id=link["id"])
    unverified = snapshot(win, "kept-link", lambda s: pages(s)[reopened]["load"] == "Loaded" and
                          bool(pages(s)[reopened]["failure"]))
    require(unverified["links"] == [link], "unconfirmed library link consumed")
    require(win.op("get-intent", id=reopened) is True, "unconfirmed link lost ordinary GET intent")
    win.op("keep", id=reopened, text="keep_loaded")

    win.open("t20")
    win.op("keep", id="t20", text="keep_running")
    win.open("t21")
    state = snapshot(win, "before-quit")
    require(all(pages(state)[key]["keep"] == "keep_running" for key in ("t01", "t03", "t04", "t20")),
            "Keep running control missing")
    return reopened, link


def second_run(win, deferred, link):
    state = snapshot(win, "ordinary-restart", lambda w: w["current"] == "t21" and
                     all(pages(w)[key]["load"] == "Loaded" for key in ("t20", "t21")))
    index = pages(state)
    require(state["links"] == [link], "relaunch lost the ordinary saved entry")
    require(sorted(p["id"] for p in win.op("inventory")) == ["t20", "t21"], "unexpected automatic renderer")
    for key in ("t01", "t03", "t04"):
        require(index[key]["load"] == "Failed" and index[key]["failure"] and not index[key]["mounted"],
                "edited page or submitted form replayed")
    require(index[deferred]["load"] == "Unloaded", "Keep loaded started without selection")
    require(win.op("select", id=deferred) == {"deactivated": True}, "deferred GET refused")
    snapshot(win, "selected-ordinary-link", lambda w: pages(w)[deferred]["load"] == "Loaded")
    require(json.loads(win.op("eval", id=deferred, script="JSON.stringify(window.odin.read())"))["id"] == "t19",
            "wrong document after lazy activation")


def review_post_address(win, requests, expected):
    # Press the real saved-address button and leave the field editor unchanged.
    # Preparing the address must not load a document or resubmit anything.
    fresh = win.op("review-address", id="t04")
    prepared = snapshot(win, "review-prepared", lambda w: w["current"] == fresh and w["editingAddress"])
    require(fresh not in pages(prepared) and pages(prepared)["t04"]["load"] == "Failed",
            "review replaced the original placeholder")
    require(requests() == dict(expected), "review sent a request before explicit submission")
    require(win.op("accept-address", id="t22") == fresh, "Return left the new tab")
    opened = snapshot(win, "review-opened", lambda w: w["current"] == fresh and
                      pages(w).get(fresh, {}).get("load") == "Loaded" and pages(w)[fresh]["focused"])
    require(pages(opened)["t04"]["load"] == "Failed" and not pages(opened)["t04"]["mounted"],
            "the original POST acquired a renderer")
    result = json.loads(win.op("eval", id=fresh, script="JSON.stringify(window.odin.read())"))
    require(result["id"] == "t22" and not result["fault"] and win.op("get-intent", id=fresh) is True,
            "the reviewed URL did not open as an independent GET")


def retry_with_draft(win):
    win.open("t01")
    win.op("library-save", id="t01")
    saved = snapshot(win, "draft-saved", lambda w: len(w["links"]) == 1)
    link = saved["links"][0]
    win.op("shortcut", id="t01", text="close-tab")
    attempt = win.op("library-open", id=link["id"])
    initial = snapshot(win, "draft-unconfirmed", lambda w: pages(w)[attempt]["load"] == "Loaded" and
                       bool(pages(w)[attempt]["failure"]))
    win.tasks[attempt] = {"id": attempt}
    original = win.enter(attempt, "draft", DRAFT)
    require(win.op("library-open", id=link["id"]) == attempt, "selecting a saved draft opened a duplicate")
    require(win.value(attempt, "draft", DRAFT)["document"] == original["document"],
            "selecting the saved link replaced the draft")
    fresh = win.op("shortcut", id=attempt, text="reload")
    require(fresh != attempt, "retry overwrote the edited page")
    copied = snapshot(win, "draft-retry", lambda w: pages(w)[fresh]["load"] == "Loaded" and
                      bool(pages(w)[fresh]["failure"]))
    require(copied["current"] == fresh and copied["links"] == [link], "unverified copy lost the saved link")
    require(set(pages(copied)) == {attempt, fresh} and pages(copied)[attempt]["possibleEdits"] and
            pages(copied)[attempt]["generation"] == pages(initial)[attempt]["generation"],
            "retry changed the original draft or another tab")
    clean = json.loads(win.op("eval", id=fresh, script="JSON.stringify(window.odin.read())"))
    require(clean["id"] == "t01" and not clean["draft"] and clean["document"] != original["document"],
            "the copy was not an independent blank note")
    win.select(attempt)
    require(win.value(attempt, "draft", DRAFT)["document"] == original["document"], "retry lost the draft")


def open_unconfirmed_link(win, label, source="t02"):
    win.open(source)
    win.op("library-save", id=source)
    link = snapshot(win, label + "-saved")["links"][0]
    win.op("shortcut", id=source, text="close-tab")
    key = win.op("library-open", id=link["id"])
    win.tasks[key] = {"id": key}
    opened = snapshot(win, label + "-unconfirmed", lambda w: pages(w)[key]["load"] == "Loaded" and
                      bool(pages(w)[key]["failure"]))
    return key, link, opened


def reload_after_navigation(win):
    key, link, opened = open_unconfirmed_link(win, "route")
    original = win.read(key)
    win.click(key, "#open")
    route = win.tasks["t02"]["actions"][0]["expected"]["path"]
    moved = snapshot(win, "route-changed", lambda w: pages(w)[key]["url"] == win.origin + route)
    require(win.read(key)["document"] == original["document"] and
            pages(moved)[key]["generation"] == pages(opened)[key]["generation"], "expected in-page navigation")
    require(win.op("shortcut", id=key, text="reload") == key, "Reload revisited an obsolete saved address")
    generation = pages(moved)[key]["generation"]
    done = snapshot(win, "route-reloaded", lambda w: pages(w)[key]["generation"] > generation and
                    pages(w)[key]["load"] == "Loaded")
    live = win.read(key)
    require(not pages(moved)[key]["failure"] and not pages(done)[key]["failure"],
            "stale retry warning followed a different address")
    require(done["current"] == key and set(pages(done)) == {key} and moved["links"] == done["links"] == [link],
            "Reload changed the saved link or opened an extra tab")
    require(live["path"] == route and live["document"] != original["document"] and not live["fault"],
            "Reload did not fetch the current location")


def review_failed_navigation(win, refuse, requests, label, source, target):
    if source == target:
        win.open(source)
        key, links, opened = source, [], snapshot(win, label + "-ready")
    else:
        key, link, opened = open_unconfirmed_link(win, label, source)
        links = [link]
    destination = win.origin + win.tasks[target]["page"]
    if label in ("submission", "same-address"):
        win.enter(key, "draft", POST_VALUE)
        snapshot(win, label + "-typed", lambda w: pages(w)[key]["possibleEdits"])
        inserted = win.js(key, """JSON.stringify((path => {
            const form = document.createElement("form"), field = document.getElementById("draft");
            form.style.cssText = "position:fixed;top:20px;left:20px;z-index:99999";
            form.method = "POST"; form.action = path; form.id = "send-note";
            field.setAttribute("form", form.id); field.name = "note";
            const button = document.createElement("button");
            button.id = "ordinary-submit"; button.type = "submit"; button.textContent = "Send";
            form.append(button); document.body.append(form);
            return form.action;
        })(""" + json.dumps(destination) + "))")
    else:
        inserted = win.js(key, """JSON.stringify((() => {
            const a = document.createElement("a");
            a.style.cssText = "position:fixed;top:20px;left:20px;z-index:99999";
            a.href = "/page/t19"; a.id = "ordinary-submit"; a.textContent = "Follow";
            document.body.append(a);
            return a.href;
        })())""")
    require(inserted == destination, "wrong destination")
    until(lambda: win.js(key, FORM_READY), bool, "navigation hit target")
    generation = pages(opened)[key]["generation"]
    if label == "reload":
        win.click(key, "#ordinary-submit")
        until(lambda: form_destination(lambda script: win.js(key, script)),
              lambda result: result == [destination, "complete"], "linked destination")
        require(win.op("get-intent", id=key) is False, "followed link acquired host GET status")
        snapshot(win, "reload-linked", lambda w: pages(w)[key]["url"] == destination)
    refuse.set()
    try:
        if label == "reload":
            require(win.op("shortcut", id=key, text="reload") == key, "Reload replaced the linked page")
            generation += 1
        else:
            win.click(key, "#ordinary-submit")
        failed = snapshot(win, label + "-failed", lambda w: pages(w)[key]["load"] == "Failed")
    finally:
        refuse.clear()
    page = pages(failed)[key]
    require(page["url"] == destination and "503" in page["failure"] and
            page["generation"] == generation, "wrong failed navigation")
    require(not page["possibleEdits"] and not page["mounted"], "failed document kept a stale edit warning or view")
    before = requests()
    fresh = win.op("shortcut", id=key, text="reload")
    prepared = snapshot(win, label + "-prepared", lambda w: w["current"] == fresh and w["editingAddress"])
    require(fresh != key and prepared["address"] == destination and set(pages(prepared)) == {key} and
            prepared["links"] == links, "Reload must prepare the failed destination for review")
    require(requests() == before, "Reload sent a request before review")
    require(win.op("accept-address", id=target) == fresh, "Return replaced the failed page")
    done = snapshot(win, label + "-opened", lambda w: pages(w).get(fresh, {}).get("load") == "Loaded" and
                    pages(w)[fresh]["focused"])
    require(done["current"] == fresh and set(pages(done)) == {key, fresh} and
            pages(done)[key]["load"] == "Failed" and pages(done)[fresh]["url"] == destination and
            done["links"] == links and win.op("get-intent", id=fresh) is True,
            "review did not open an independent GET with the original link retained")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--odin", type=Path, required=True)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    tasks = {t["id"]: t for t in Workload.load(24).tasks}
    args.out.mkdir(parents=True, exist_ok=False)
    refuse = threading.Event()
    with (exclusive(), ordinary_site(refuse=refuse) as (origin, requests),
          owned_directory(prefix="odin-ordinary-") as folder,
          (args.out / "ordinary.jsonl").open("x", encoding="utf-8") as stream):
        def record(step, data):
            print(json.dumps(dict(kind="untimed-unclassified", revision=args.revision, step=step, value=data),
                             allow_nan=False, separators=(",", ":")), file=stream, flush=True)

        root = Path(folder)
        try:
            with product(args.odin, args.revision, root, origin, False, record, unclassified=True) as driver:
                deferred, link = first_run(Window(driver, tasks, origin, record, args.out))
            before = requests()
            record("requests-before", before)
            require(before.get("GET " + GET_TARGET) == 1 and before.get("POST " + POST_TARGET) == 1,
                    "expected exactly two form submissions")
            files = [p for p in (root / "profile").rglob("*.json") if p.is_file()]
            require(len(files) >= 2, "missing recovery or library metadata")
            for path in files:
                payload = path.read_bytes()
                require(all(v.encode() not in payload for v in (DRAFT, POST_VALUE)), "form data stored in metadata")
            record("checked-metadata-files", len(files))
            expected = Counter(before)
            expected.update(["GET /page/t20", "GET /page/t21", "GET /page/t19"])
            with product(args.odin, args.revision, root, origin, True, record, unclassified=True) as driver:
                win = Window(driver, tasks, origin, record, args.out)
                second_run(win, deferred, link)
                record("requests-after-restart", requests())
                require(requests() == dict(expected), "restart sent an unexpected request")
                review_post_address(win, requests, expected)
            expected.update(["GET " + POST_TARGET])
            record("requests-after", requests())
            require(requests() == dict(expected), "explicit address review must add exactly one GET")
            draft_root = root / "saved-draft"
            draft_root.mkdir()
            with product(args.odin, args.revision, draft_root, origin, False, record, unclassified=True) as driver:
                retry_with_draft(Window(driver, tasks.copy(), origin, record, args.out))
            expected.update(["GET /page/t01"] * 3)
            require(requests() == dict(expected), "retrying a saved draft made unexpected requests")
            route_root = root / "changed-address"
            route_root.mkdir()
            with product(args.odin, args.revision, route_root, origin, False, record, unclassified=True) as driver:
                reload_after_navigation(Window(driver, tasks.copy(), origin, record, args.out))
            expected.update(["GET /page/t02", "GET /page/t02", "GET " + GET_TARGET])
            record("route-requests", requests())
            require(requests() == dict(expected), "Reload requested the wrong address after in-page navigation")
            for label, source, target, calls in (
                ("follow", "t02", "t19", ["GET /page/t02"] * 2 + ["GET /page/t19"] * 2),
                ("submission", "t01", "t22", ["GET /page/t01"] * 2 + ["POST /page/t22", "GET /page/t22"]),
                ("same-address", "t01", "t01", ["GET /page/t01", "POST /page/t01", "GET /page/t01"]),
                ("reload", "t02", "t19", ["GET /page/t02"] * 2 + ["GET /page/t19"] * 3),
            ):
                profile = root / label
                profile.mkdir()
                with product(args.odin, args.revision, profile, origin, False, record, unclassified=True) as driver:
                    win = Window(driver, tasks.copy(), origin, record, args.out)
                    review_failed_navigation(win, refuse, requests, label, source, target)
                expected.update(calls)
                record(label + "-requests", requests())
                require(requests() == dict(expected), "wrong requests after " + label)
            record("passed", True)
            print("PASS unclassified pages, retained link, no form replay, lazy GET, "
                  "reviewed address, live draft retry, in-page navigation, failed link and form review")
        except Exception as error:
            record("failure", f"{type(error).__name__}: {error}")
            record("requests-at-failure", requests())
            raise


if __name__ == "__main__":
    main()
