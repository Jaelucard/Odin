"""Exercise the built Servo adapter directly. No product UI, profile or performance data."""
from contextlib import contextmanager
import ctypes as c
import hashlib
import json
import os
from pathlib import Path
import time

from workload.driver import ROOT, check, expression, load_manifest
from workload.server import serve


class Event(c.Structure):
    _fields_ = [("generation", c.c_uint64), ("request", c.c_uint64), ("kind", c.c_int32),
                ("url", c.c_char_p), ("title", c.c_char_p), ("detail", c.c_char_p)]


class Frame(c.Structure):
    _fields_ = [("bytes", c.c_void_p), ("width", c.c_uint32), ("height", c.c_uint32)]


@c.CFUNCTYPE(None)
def wake():
    # The test driver pumps on the main thread at short intervals.
    pass


def interface(path):
    path = Path(path).resolve(strict=True)
    directories = []
    if os.name == "nt":
        directories.append(os.add_dll_directory(str(path.parent)))
        if prefix := os.environ.get("ODIN_MEDIA_PREFIX"):
            sdk = Path(prefix).resolve(strict=True)
            directories.append(os.add_dll_directory(str(sdk / "bin")))
            plugins = str(sdk / "lib" / "gstreamer-1.0")
            os.environ.update(GST_PLUGIN_SYSTEM_PATH_1_0=plugins, GST_PLUGIN_PATH_1_0=plugins,
                              GST_PLUGIN_SCANNER_1_0=str(sdk / "libexec/gstreamer-1.0/gst-plugin-scanner.exe"))
    lib = c.CDLL(str(path))
    lib._dll_directories = directories
    pointer, flag, integer, index, text = c.c_void_p, c.c_bool, c.c_uint32, c.c_uint64, c.c_char_p

    def bind(name, result, *args):
        fn = getattr(lib, "odin_" + name)
        fn.argtypes = args
        fn.restype = result

    bind("last_error", text)
    bind("create", pointer, type(wake))
    bind("destroy", None, pointer)
    bind("pump", flag, pointer)
    bind("open", pointer, pointer, index, text, flag, integer, integer, c.c_float)
    bind("display", flag, pointer, flag, flag)
    bind("resize", flag, pointer, integer, integer, c.c_float)
    bind("close", None, pointer)
    bind("ready", flag, pointer)
    bind("has_edits", flag, pointer)
    bind("script_errors", integer, pointer)
    bind("can_unload", flag, pointer)
    bind("restartable", flag, pointer, text)
    bind("navigate", flag, pointer, index, c.c_int32, text)
    bind("poll", flag, pointer, c.POINTER(Event))
    bind("evaluate", flag, pointer, index, text)
    bind("frame", flag, pointer, c.POINTER(Frame))
    bind("free_pixels", None, pointer, c.c_size_t)
    bind("pointer", flag, pointer, c.c_int32, c.c_float, c.c_float, c.c_uint16,
         c.c_double, c.c_double, integer)
    bind("key", flag, pointer, flag, text, text, integer, flag)
    return lib


def windows_gst_handle():
    if os.name != "nt":
        return None
    kernel32 = c.WinDLL("kernel32", use_last_error=True)
    kernel32.GetModuleHandleW.argtypes = [c.c_wchar_p]
    kernel32.GetModuleHandleW.restype = c.c_void_p
    return kernel32.GetModuleHandleW("gstreamer-1.0-0.dll") or None


def check_windows_media_ready(gst_handle, registry, fresh_registry):
    if not gst_handle:
        return
    from bench.native_windows import Windows

    gst = c.CDLL("gstreamer-1.0-0.dll", handle=gst_handle)
    gst.gst_is_initialized.argtypes = []
    gst.gst_is_initialized.restype = c.c_int
    require(bool(gst.gst_is_initialized()), "GStreamer not initialized at engine create")
    if fresh_registry:
        path = Path(registry)
        require(path.is_file() and path.stat().st_size > 0,
                f"fresh GStreamer registry not ready at engine create: {registry}")
    me = os.getpid()
    scanners = sorted(p for p, proc in Windows({}).processes().items()
                      if proc.ppid == me and proc.name.casefold() == "gst-plugin-scanner.exe")
    require(not scanners, f"plugin scanner still active at engine create: {scanners}")


class Engine:
    def __init__(self, path):
        self.lib = interface(path)
        gst_handle = windows_gst_handle()
        registry = os.environ.get("GST_REGISTRY_1_0")
        fresh_registry = bool(registry) and not Path(registry).exists()
        self.raw = self.must(self.lib.odin_create(wake))
        try:
            check_windows_media_ready(gst_handle, registry, fresh_registry)
        except BaseException:
            self.lib.odin_destroy(self.raw)
            raise
        self.handles = set()
        self.seq = 0
        self.visible = None
        self.frames = {}

    def must(self, result):
        if not result:
            raise RuntimeError((self.lib.odin_last_error() or b"engine call failed").decode())
        return result

    def tick(self):
        self.must(self.lib.odin_pump(self.raw))
        if self.visible:
            frame = Frame()
            if self.lib.odin_frame(self.visible, c.byref(frame)):
                size = 4 * frame.width * frame.height
                try:
                    rgba = c.string_at(frame.bytes, size)
                    self.frames[self.visible] = dict(
                        width=frame.width, height=frame.height, sha256=hashlib.sha256(rgba).hexdigest(),
                        levels=len(set(rgba[::40])))
                finally:
                    self.lib.odin_free_pixels(frame.bytes, size)

    def wait(self, page, request=0, timeout=12):
        end = time.monotonic() + timeout
        event = Event()
        while time.monotonic() < end:
            self.tick()
            while self.lib.odin_poll(page, c.byref(event)):
                if event.kind == 3 or (event.kind == 5 and event.request == request):
                    raise RuntimeError((event.detail or b"page failed").decode())
                if not request and event.kind == 2:
                    return (event.url or b"").decode()
                if request and event.kind == 4 and event.request == request:
                    return json.loads(event.detail)
            time.sleep(0.005)
        raise TimeoutError("navigation" if not request else "evaluation")

    def show(self, page):
        if self.visible and self.visible != page:
            self.must(self.lib.odin_display(self.visible, False, False))
        self.must(self.lib.odin_display(page, True, True))
        self.visible = page

    def open(self, url, *, restore=False, timeout=12):
        page = self.must(self.lib.odin_open(self.raw, 1, url.encode(), restore, 980, 650, 1))
        self.handles.add(page)
        self.show(page)
        return page, self.wait(page, timeout=timeout)

    def evaluate(self, page, code=expression(), timeout=8):
        self.seq += 1
        self.must(self.lib.odin_evaluate(page, self.seq, code.encode()))
        return self.wait(page, self.seq, timeout)

    def inspect_target(self, page, selector, index, timeout=3):
        inspect = self.lib.odin_inspect_target
        inspect.argtypes = [c.c_void_p, c.c_uint64, c.c_char_p, c.c_uint32]
        inspect.restype = c.c_bool
        self.seq += 1
        self.must(inspect(page, self.seq, selector.encode("ascii"), index))
        return self.wait(page, self.seq, timeout)

    def expect(self, page, valid, label, probe=expression()):
        end = time.monotonic() + 8
        while True:
            try:
                value = self.evaluate(page, probe)
            except RuntimeError as error:
                # A read issued just before pushState can become stale. Only
                # retry a read-only observation, never the input or navigation.
                if str(error) != "Document changed during JavaScript evaluation" or time.monotonic() >= end:
                    raise
                time.sleep(0.04)
                continue
            if valid(value):
                return value
            if time.monotonic() > end:
                raise TimeoutError(f"{label}: {value!r}")
            time.sleep(0.04)

    def click(self, page, selector):
        result = self.evaluate(page, "JSON.stringify((b=>[b.x+b.width/2,b.y+b.height/2])("
                               f"document.querySelector({json.dumps(selector)}).getBoundingClientRect()))")
        for action in (1, 2, 3):
            self.must(self.lib.odin_pointer(page, action, *result, 0, 0, 0, 0))

    def close(self, page):
        if page == self.visible:
            self.visible = None
        self.handles.remove(page)
        self.lib.odin_close(page)

    def stop(self):
        for page in list(self.handles):
            self.close(page)
        self.lib.odin_destroy(self.raw)


@contextmanager
def engine(path):
    runtime = Engine(path)
    try:
        yield runtime
    finally:
        runtime.stop()


def require(condition, message):
    if not condition:
        raise ValueError(message)


def exercise(runtime, case, record):
    tasks = {t["id"]: t for t in load_manifest()["tasks"]}
    if case == "forms":
        from .native_ordinary import FORM_READY, GET_TARGET, POST_TARGET, form_destination, form_script, ordinary_site
        with ordinary_site() as (origin, requests):
            for source, method, path in [("t03", "GET", GET_TARGET), ("t04", "POST", POST_TARGET)]:
                view, address = runtime.open(origin + tasks[source]["page"])
                require(runtime.lib.odin_restartable(view, address.encode()), "initial GET lost")
                require(runtime.evaluate(view, form_script(method)), "form missing")
                runtime.expect(view, lambda ok: ok is True, "submit button hit target", FORM_READY)
                runtime.click(view, "#ordinary-submit")
                target = origin + path
                deadline = time.monotonic() + 12
                event = Event()
                # Page-driven navigation has an updated event, no second
                # terminal event for the already completed open command.
                while time.monotonic() < deadline:
                    runtime.tick()
                    while runtime.lib.odin_poll(view, c.byref(event)):
                        if event.kind == 3:
                            raise RuntimeError((event.detail or b"navigation failed").decode())
                    if requests().get(method + " " + path) and runtime.lib.odin_ready(view):
                        result = form_destination(lambda script: runtime.evaluate(
                            view, script, timeout=min(8, deadline - time.monotonic())))
                        if result == [target, "complete"]:
                            break
                    time.sleep(0.01)
                else:
                    raise TimeoutError(f"form navigation {method}, requests {requests()}, "
                                       f"ready {runtime.lib.odin_ready(view)}")
                require(requests()[method + " " + path] == 1, "unexpected form request count")
                require(not runtime.lib.odin_restartable(view, target.encode()), "submission is replayable")
                record(method, {"destination": path, "restartable": False, "counts": requests()})
                runtime.close(view)
        return
    with serve() as origin:
        def load(tab, restore=False):
            url = origin + tasks[tab]["page"]
            view, actual = runtime.open(url, restore=restore)
            require(url == actual, "destination mismatch")
            state = runtime.evaluate(view)
            require(not check(tasks[tab], None, state, origin=origin), "document identity mismatch")
            record("open", {"state": state, "frame": runtime.frames.get(view),
                            "restartable": runtime.lib.odin_restartable(view, url.encode())})
            return view, state

        if case == "input":
            a, first = load("t01")
            runtime.click(a, "#draft")
            for char in "odin":
                for down in (True, False):
                    runtime.must(runtime.lib.odin_key(a, down, char.encode(), b"Unidentified", 0, False))
            record("typed", runtime.expect(a, lambda v: v["draft"] == "odin", "draft"))
            b, _ = load("t03")
            require(runtime.lib.odin_has_edits(a) and not runtime.lib.odin_has_edits(b), "edits crossed tabs")
            require(not runtime.lib.odin_restartable(a, (origin + tasks["t01"]["page"]).encode())
                    and not runtime.lib.odin_can_unload(a), "edited document was eligible for release or replay")
            record("protected-input", True)
            runtime.must(runtime.lib.odin_resize(b, 760, 520, 1))
            def sized(size):
                frame = runtime.frames.get(b, {})
                return size == [760, 520] == [frame.get("width"), frame.get("height")] and frame["levels"] > 3
            record("resized", runtime.expect(b, sized, "resize", "JSON.stringify([innerWidth,innerHeight])"))
            runtime.must(runtime.lib.odin_pointer(b, 1, 180, 140, 0, 0, 0, 0))
            runtime.must(runtime.lib.odin_pointer(b, 5, 180, 140, 0, 0, 380, 0))
            record("wheel", runtime.expect(b, lambda v: v["y"] > 0, "scroll"))
            runtime.show(a)
            value = runtime.evaluate(a)
            require(first["document"] == value["document"] and value["draft"] == "odin", "draft lost")
            require(runtime.frames.get(a, {}).get("levels", 0) > 3, "no nonblank frame")
            record("reselected", dict(state=value, frame=runtime.frames[a]))
        elif case == "release":
            a, previous = load("t19")
            b, _ = load("t04")
            require(runtime.lib.odin_can_unload(a) and not runtime.lib.odin_can_unload(b),
                    "visible or hidden unload guard")
            runtime.close(a)
            a, current = load("t19", restore=True)
            require(previous["document"] != current["document"], "same document after close")
            record("new-view", current)
        elif case == "diagnostics":
            from .native_window import check_fault, site
            with site(disconnect=True) as (local, refuse):
                target = local + "/page/t19"
                for restore in (False, True):
                    refuse.set()
                    try:
                        runtime.open(target, restore=restore)
                    except RuntimeError as error:
                        check_fault(str(error), True)
                        record("disconnect", {"restore": restore, "detail": str(error)})
                    else:
                        raise ValueError("closed connection reported success")
                    finally:
                        refuse.clear()
                    view = runtime.visible
                    runtime.must(runtime.lib.odin_navigate(view, 2, 1, target.encode()))
                    require(runtime.wait(view) == target, "retry changed address")
                    state = runtime.evaluate(view)
                    require(not check(tasks["t19"], None, state, origin=local), "wrong content after disconnect")
                    record("connected", state)
                    runtime.close(view)
            url = origin + "/repro/retry"
            try:
                runtime.open(url, restore=True)
            except RuntimeError as error:
                require(str(error) == "HTTP 503", "missing status from actual document: " + str(error))
                record("rejected", str(error))
            else:
                raise ValueError("maintenance page accepted as a successful restore")
            a, actual = runtime.open(url, restore=True)
            require(actual == url, "wrong retry destination")
            reply = runtime.evaluate(a, "JSON.stringify([performance.getEntriesByType('navigation')[0].responseStatus,"
                                     "document.querySelector('h1').textContent])")
            require(reply == [200, "Recovered"], "missing 200 on retry")
            record("recovered", reply)
            require(runtime.lib.odin_script_errors(a) == 0, "unexpected initial exception")
            runtime.evaluate(a, "setTimeout(()=>{throw new Error('synthetic control')},0);JSON.stringify(true)")
            end = time.monotonic() + 3
            while runtime.lib.odin_script_errors(a) == 0 and time.monotonic() < end:
                runtime.tick()
                time.sleep(0.01)
            count = runtime.lib.odin_script_errors(a)
            require(count == 1, f"expected one asynchronous script exception, received {count}")
            b, _ = load("t01")
            require(runtime.lib.odin_script_errors(b) == 0, "exception crossed into another page")
            record("isolated-errors", [count, runtime.lib.odin_script_errors(b)])
        elif case == "history":
            a, first = load("t02")
            url = (origin + tasks["t02"]["page"]).encode()
            for generation, action in [(2, 2), (3, 3)]:
                require(not runtime.lib.odin_navigate(a, generation, action, None), "unexpected traversal")
                require(runtime.lib.odin_restartable(a, url), "unavailable traversal lost confirmed GET")
            runtime.must(runtime.lib.odin_navigate(a, 4, 4, None))
            require(runtime.wait(a) == url.decode() and runtime.lib.odin_restartable(a, url),
                    "reload did not revalidate the GET")
            first = runtime.evaluate(a)
            record("revalidated", first)
            runtime.click(a, "#open")
            record("link", runtime.expect(a, lambda v: v["status"] == "Map", "route"))
            for generation, action, title in [(5, 2, "Index"), (6, 3, "Map"), (7, 4, "Map")]:
                runtime.must(runtime.lib.odin_navigate(a, generation, action, None))
                runtime.wait(a)
                state = runtime.expect(a, lambda v: v["status"] == title, "traverse")
                record(str(action), state)
                require((first["document"] == state["document"]) == (action != 4), "bad history lifetime")
        else:
            task = tasks[case]
            a, _ = load(case)
            runtime.evaluate(a, "window.observedVisibility=[];document.addEventListener('visibilitychange',"
                             "e=>observedVisibility.push([document.visibilityState,e.isTrusted]));JSON.stringify(true)")
            runtime.click(a, "#start")
            begun = runtime.expect(a, lambda v: not check(task, task["setup"][0], v, origin=origin), "start")
            record("started", begun)
            load("t04")
            done = runtime.expect(a, lambda v: not check(task, task["actions"][0], v, begun, origin=origin),
                                  "progress while hidden")
            record("hidden", done)
            runtime.show(a)
            observed = runtime.expect(a, lambda v: v == [["hidden", True], ["visible", True]],
                                      "trusted page visibility events", "JSON.stringify(observedVisibility)")
            record("visibility-events", observed)


def public_cases():
    contents = (ROOT / "public.json").read_bytes().replace(b"\r\n", b"\n")
    require(hashlib.sha256(contents).hexdigest() == "60f237542d32dde00420c90edbf256456943e3869c2f6ecaf8d6ac5fcba176a9",
            "unrecognized public sample")
    data = json.loads(contents)
    return {case["id"]: case for case in data["cases"]}


def public(runtime, case):
    # Never export page text, redirect locations, credentials, or site identifiers.
    result = {"id": case["id"], "url": case["url"], "outcome": "failed", "http": None,
              "exceptions": None, "destination": False, "observed": None}
    phase = "load"
    try:
        page, _ = runtime.open(case["url"], timeout=20)
        phase = "origin"
        info = runtime.evaluate(page, "JSON.stringify({matches:location.origin+location.pathname==="
                                + json.dumps(case["url"]) + ",status:globalThis.performance?."
                                "getEntriesByType?.('navigation')?.[0]?.responseStatus})")
        result["destination"] = info.get("matches") is True
        status = info.get("status")
        if type(status) is int and 100 <= status <= 599:
            result["http"] = status
        if not result["destination"]:
            result["error"] = "unexpected destination"
            return result
        phase = "action"
        state = runtime.evaluate(page, case["expression"])
        result["observed"] = {k: state.get(k) is True for k in case["expected"]}
        runtime.tick()
        result["exceptions"] = runtime.lib.odin_script_errors(page)
        if result["observed"] == case["expected"] and result["http"] == 200 and result["exceptions"] == 0:
            result["outcome"] = "passed"
        else:
            result["error"] = "HTTP, exception or action check failed"
    except TimeoutError:
        result["error"] = "navigation or evaluation timeout"
    except (RuntimeError, TypeError, ValueError, AttributeError) as exc:
        categories = {"Could not load the requested page:": "network failure",
                      "Certificate error": "certificate failure", "Servo page crashed": "renderer crash",
                      "Document URL disagrees": "history mismatch", "Document changed": "document change",
                      "Document is not complete": "incomplete document", "Page stopped loading": "load stopped",
                      "Document verification failed": "document verification", "HTTP ": "HTTP failure",
                      "Servo JavaScript error": "JavaScript failure"}
        category = next((code for prefix, code in categories.items() if str(exc).startswith(prefix)), type(exc).__name__)
        result["error"] = phase + " / " + category
    return result
