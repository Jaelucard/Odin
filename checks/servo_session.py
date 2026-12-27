"""Replay the frozen functional workload against a live, policy-free Servo adapter.

No sampling and no Mac claims. The driver owns every handle and queries the
real document for identity and visibility in both inventory snapshots.
"""
import time

from bench.protocol import Workload, require
from bench.trial import Session
from workload.server import serve


def remaining(deadline):
    budget = deadline - time.monotonic()
    if budget <= 0:
        raise TimeoutError("deadline before adapter request")
    return budget


class Driver:
    monotonic = staticmethod(time.monotonic)

    def __init__(self, runtime):
        self.runtime = runtime
        self.views = {}

    def sleep(self, seconds):
        # Like the native event loop, service pending frames while the
        # fixture driver is waiting for timers, playback or a transfer.
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            self.runtime.tick()
            time.sleep(min(0.01, max(0, end - time.monotonic())))

    def open(self, task, url, deadline):
        view, actual = self.runtime.open(url, timeout=remaining(deadline))
        require(actual == url and task["id"] not in self.views, "unexpected destination or reused id")
        self.views[task["id"]] = view

    def select(self, task, deadline):
        remaining(deadline)
        self.runtime.show(self.views[task["id"]])
        return False  # No unload operation exists on this policy-free path.

    def evaluate(self, task, script, deadline):
        return self.runtime.evaluate(self.views[task["id"]], script, remaining(deadline)), None

    def inventory(self, deadline):
        require(set(self.views.values()) == self.runtime.handles, "adapter handle mismatch")
        rows = []
        for key, view in self.views.items():
            state = self.runtime.evaluate(view, "JSON.stringify([location.href,!document.hidden])",
                                          remaining(deadline))
            require(self.runtime.lib.odin_ready(view), "unready tab " + key)
            rows.append(dict(id=key, url=state[0], visible=state[1], load="ready"))
        return rows

    def release(self, deadline):
        remaining(deadline)


def smoke(runtime, size, record):
    workload = Workload.load(size)
    driver = Driver(runtime)
    data = {"info": {"build": "servo-abi", "window": "adapter"}, "variant": "adapter",
            "results": [], "freeze_sha256": workload.fingerprint}
    with serve() as origin:
        session = Session(workload, driver, origin, data, clock=driver)
        try:
            session.prepare()
            session.work()
        finally:
            for result in data["results"]:
                for key in ("timings_ms", "samples", "scheduled_ms", "started_ms"):
                    result.pop(key, None)
                for step in result["steps"]:
                    step.pop("elapsed_ms", None)
                    for pending in step["pending"]:
                        pending.pop("elapsed_ms", None)
            record("functional-only", data)
