"""Exercise v1 in disposable Chrome. Do not use these checks for performance claims."""

import argparse
from hashlib import sha256
import json
from pathlib import Path
import platform
from time import monotonic, sleep

from .chrome import launch
from .driver import MANIFEST_SHA256, ROOT, check, expression, load_manifest, session
from .server import serve


class Evidence:
    def __init__(self, stream):
        self.stream = stream
        self.failures = 0

    def record(self, event, *, errors=(), **fields):
        row = {"event": event, **fields, "errors": list(errors)}
        print(json.dumps(row, separators=(",", ":")), file=self.stream, flush=True)
        if errors:
            self.failures += 1
            print(f"FAIL {event} {fields.get('id', '')} {fields.get('phase', '')} {errors}")
        return not errors


def observe(tab, action=None):
    return json.loads(tab.evaluate(expression(action), gesture=bool(action and action["op"] != "progress")))


def step(tab, origin, task, action, previous):
    """Act once. Only asynchronous steps may subsequently poll without acting."""
    deadline = monotonic() + task["timeout_ms"] / 1000
    state = observe(tab, action)
    while True:
        errors = check(task, action, state, previous, origin=origin)
        if not errors or not action or not action.get("poll") or monotonic() >= deadline:
            return state, errors
        sleep(0.025)
        state = observe(tab)


def visit(log, origin, task, tab, phase, previous):
    setup = phase == "setup"
    parked = task["role"] == "dormant"
    if setup or task["role"] != "background":
        tab.select()
    if setup or parked:
        tab.navigate(origin + task["page"])
    meta = {"id": task["id"], "phase": phase}
    state, errors = step(tab, origin, task, None, previous)
    if not setup and parked and previous and state and state["document"] <= previous["document"]:
        errors.append("parked tab did not obtain a new document")
    if not log.record("ready", **meta, state=state, errors=errors):
        return None
    if setup:
        previous = state
    for index, action in enumerate(task["setup" if setup else "actions"]):
        state, errors = step(tab, origin, task, action, previous)
        if not log.record("action", **meta, index=index, state=state, errors=errors):
            return None
        previous = state
    if parked and phase != "return-2":
        # Explicit GET reconstruction probe only. This never implies automatic deactivation.
        tab.navigate("about:blank")
        blank = tab.evaluate("location.href")
        if not log.record("park", **meta, url=blank,
                          errors=[] if blank == "about:blank" else ["parking failed"]):
            return None
    return previous


def functional(log, data, size):
    tasks = session(data, size)
    before = log.failures
    with serve() as origin, launch() as browser:
        log.record("session", size=size, chrome=browser.product, origin=origin,
                   dormant="navigate away and reopen original GET in same target")
        tabs, states = {}, {}
        for phase in ["setup", "return-1", "return-2"]:
            if phase != "setup" and size > 1:
                tabs["t01"].select()
                # Let each hidden job run between observations, including in the 8-tab case.
                sleep(data["settle_ms"] / 1000)
            for task in tasks:
                key = task["id"]
                try:
                    if phase == "setup":
                        tabs[key] = browser.tab()
                    if phase != "setup" and key not in states:
                        log.record("blocked", id=key, phase=phase, errors=["no verified setup"])
                        continue
                    result = visit(log, origin, task, tabs[key], phase, states.get(key))
                    if result is not None:
                        states[key] = result
                except (RuntimeError, TimeoutError, ValueError) as exc:
                    log.record("exception", id=key, phase=phase, errors=[type(exc).__name__, str(exc)])
            count = len(browser.pages())
            log.record("tab-count", phase=phase, count=count, errors=[] if count == size else ["tab count"])
        exceptions = sum(browser.exceptions.values())
        log.record("runtime", exceptions=exceptions, errors=[] if not exceptions else ["page exceptions"])
    print(f"{size} tabs, 2 returns, {log.failures - before} failures")


def controls(log, data):
    """Cause real local failures. Preserve each rejection and the observed values."""
    tasks = {t["id"]: t for t in data["tasks"]}
    before = log.failures
    with serve() as origin, launch() as browser:
        log.record("controls", chrome=browser.product, origin=origin)
        tab = browser.tab(network=True)

        def require(name, result, **fields):
            log.record("control", name=name, **fields, errors=[] if result else ["unexpected outcome"])

        def reject(name, task, action, state, previous, reason):
            reasons = check(task, action, state, previous, origin=origin)
            require(name, any(reason in r for r in reasons), state=state, rejections=reasons)

        draft = tasks["t01"]
        tab.navigate(origin + draft["page"])
        # Exercise native focus and text insertion, independently of the JS input helper.
        tab.call("Input.dispatchKeyEvent", {"type": "keyDown", "key": "Tab", "windowsVirtualKeyCode": 9})
        tab.call("Input.dispatchKeyEvent", {"type": "keyUp", "key": "Tab", "windowsVirtualKeyCode": 9})
        tab.call("Input.insertText", {"text": "Atlas plan"})
        typed = observe(tab)
        require("keyboard draft", not check(draft, draft["setup"][0], typed, origin=origin),
                state=typed)
        review = draft["actions"][0]
        reject("skipped click", draft, review, typed, typed, "status")
        tab.navigate(origin + "/page/t04")
        reject("wrong page", draft, None, observe(tab), None, "id")
        tab.navigate(origin + draft["page"])
        lost = observe(tab, review)
        reject("lost draft", draft, review, lost, typed, "draft")
        reject("replaced protected document", draft, review, lost, typed, "protected document")
        route = tasks["t02"]
        tab.navigate(origin + route["page"])
        reject("wrong route", route, None, observe(tab, route["actions"][0]), None, "path")
        timer = tasks["t06"]
        tab.navigate(origin + timer["page"])
        started = observe(tab, timer["setup"][0])
        other = browser.tab()
        other.select()
        sleep(2)
        progress = timer["actions"][0]
        running = observe(tab)
        require("hidden progress", not check(timer, progress, running, started, origin=origin),
                state=running)
        reject("stale progress", timer, progress, running, running, "no verified progress")
        paused = observe(tab, {"op": "click", "target": "#pause"})
        reject("paused job", timer, progress, paused, running, "status")
        tab.select()
        tab.navigate(origin + "/repro/no-bridge")
        reject("missing bridge", draft, None, observe(tab), None, "missing fixture state")
        for name, code, heading in [("failed load", 503, "503"), ("retry", 200, "Recovered")]:
            observed = tab.navigate(origin + "/repro/retry")
            title = tab.evaluate("document.querySelector('h1').textContent")
            require(name, observed == code and title == heading, http=observed, heading=title)
        try:
            tab.navigate(origin + "/repro/disconnect")
        except RuntimeError as exc:
            require("transport error", str(exc) == "net::ERR_EMPTY_RESPONSE", error=str(exc))
        else:
            require("transport error", False)
    print(f"Failure controls, {log.failures - before} unexpected outcomes")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True, help="New JSONL file, never overwritten")
    parser.add_argument("--sizes", type=int, choices=(1, 8, 24, 38), nargs="*",
                        default=[1, 8, 24, 38], help="Supply no sizes to run only the controls")
    args = parser.parse_args()
    data = load_manifest()
    freeze = (ROOT / "freeze.json").read_bytes().replace(b"\r\n", b"\n")
    inputs = json.loads(freeze)
    for filename, digest in inputs["sha256"].items():
        content = (ROOT / filename).read_bytes().replace(b"\r\n", b"\n")
        if sha256(content).hexdigest() != digest:
            raise ValueError(f"fixture source changed: {filename}")
    args.output.parent.mkdir(exist_ok=True, parents=True)
    with args.output.open("x", encoding="utf-8", newline="\n") as stream:
        log = Evidence(stream)
        log.record("environment", host=platform.system(), python=platform.python_version(),
                   workload_version=data["workload_version"], manifest_sha256=MANIFEST_SHA256,
                   fixture_revision=inputs["fixture_revision"], freeze_sha256=sha256(freeze).hexdigest(),
                   mode="untimed headless Chrome, new disposable profile per session")
        for size in args.sizes:
            functional(log, data, size)
        controls(log, data)
        log.record("summary", failures=log.failures)
        return int(log.failures != 0)


if __name__ == "__main__":
    raise SystemExit(main())
