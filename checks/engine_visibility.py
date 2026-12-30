import ctypes as c
import json
from pathlib import Path
import sys
import time

from .servo_api import Event, engine, require
from .windows_early_input import delayed_frame


SETUP = """JSON.stringify((() => {
  document.body.innerHTML = '<div id="clip" style="height:120px;overflow:auto">' +
    '<div style="height:250px"></div><div id="target" style="height:60px">Result</div>' +
    '<div style="height:250px"></div></div>'
  window.changes = []
  const target = document.getElementById('target')
  window.observer = new IntersectionObserver(entries => {
    for (const entry of entries) changes.push(entry.isIntersecting)
  })
  observer.observe(target)
  return true
})())"""


def observer(runtime):
    page, _ = runtime.open("about:blank")
    runtime.must(runtime.evaluate(page, SETUP))
    expected = []
    for offset, visible in ((0, False), (235, True), (400, False)):
        runtime.evaluate(page, f"JSON.stringify(document.getElementById('clip').scrollTop = {offset})")
        expected.append(visible)
        runtime.expect(page, lambda log: log == expected, "clipped target", "JSON.stringify(changes)")
    peer, _ = runtime.open("about:blank")
    runtime.expect(page, lambda state: state == "hidden", "hidden observer page",
                   "JSON.stringify(document.visibilityState)")
    runtime.show(page)
    runtime.evaluate(page, "JSON.stringify(document.getElementById('clip').scrollTop = 240)")
    expected.append(True)
    runtime.expect(page, lambda log: log == expected, "observer after resuming", "JSON.stringify(changes)")
    runtime.close(page)
    runtime.show(peer)
    require(runtime.evaluate(peer, "JSON.stringify(typeof window.changes)") == "undefined",
            "observer state crossed pages")
    runtime.close(peer)
    return expected


def pending(runtime):
    with delayed_frame() as (origin, release, markers):
        lib = runtime.lib
        lib.odin_interactive.argtypes = [c.c_void_p]
        lib.odin_interactive.restype = c.c_bool
        page = runtime.must(lib.odin_open(runtime.raw, 1, origin.encode(), False, 980, 650, 1))
        runtime.handles.add(page)
        runtime.show(page)
        end = time.monotonic() + 12
        event = Event()
        while time.monotonic() < end:
            runtime.tick()
            while lib.odin_poll(page, c.byref(event)):
                require(event.kind not in (2, 3), "unexpected navigation result")
            if lib.odin_interactive(page) and markers["painted"].is_set():
                break
            time.sleep(.01)
        require(markers["child"].is_set() and lib.odin_interactive(page), "no early input")
        require(not lib.odin_ready(page), "pending page reported as loaded")
        require(not lib.odin_evaluate(page, 10, b"JSON.stringify(true)"), "allowed general evaluation")
        target = runtime.inspect_target(page, "textarea", 0)
        require(target["hit"] and target["state"] == "interactive" and target["status"] == 200,
                "could not inspect the pending document")
        runtime.must(lib.odin_display(page, False, False))
        require(not lib.odin_can_unload(page), "pending page eligible for unloading")
        require(not lib.odin_inspect_target(page, 11, b"textarea", 0), "hidden inspection")
        runtime.show(page)
        release.set()
        require(runtime.wait(page) == origin, "failed to finish after inspecting")
        runtime.close(page)
        return target["state"]


if __name__ == "__main__":
    with engine(Path(sys.argv[1]).resolve(strict=True)) as run:
        print(json.dumps(dict(observer=observer(run), pending=pending(run))))
