"""Synthetic observations with known answers, used exclusively by the tests."""

from contextlib import contextmanager
from copy import deepcopy
import json
from pathlib import Path
from unittest.mock import patch

from bench.protocol import Workload, order
from bench.trial import Session, collect

ORIGIN = "http://127.0.0.1:43210"
REVISION = "a" * 40
HOST = {"system": "Darwin", "os": "fixture", "arch": "fixture", "model": "fixture",
        "ram": 10**9, "boot": "0" * 64}
POWER = {"source": "AC", "modes": {"lowpowermode": "0"}}
EXAMPLE = json.loads((Path(__file__).parents[2] / "shared/examples.json").read_bytes())


class Clock:
    def __init__(self, start=10):
        self.now = start

    def monotonic(self):
        return self.now

    def sleep(self, seconds):
        self.now += seconds


class Oracle:
    MANIFEST_SHA256 = "1" * 64

    @staticmethod
    def expression(action=None):
        return action["op"] if action else "read"

    @staticmethod
    def check(task, action, state, previous, *, origin):
        if not state:
            return ["not ready"]
        wanted = {"id": task["id"], "path": task["page"], "origin": origin}
        if action:
            wanted.update(action.get("expected", task["expected"]))
        errors = [key for key, value in wanted.items() if state.get(key) != value]
        if previous and task["protected"] and previous["document"] != state["document"]:
            errors.append("document changed")
        if action and action["op"] == "progress" and state["progress"] <= previous["progress"]:
            errors.append("no progress")
        return errors


def workload(size=24):
    roles = ["active"] * 5 + ["background"] * 3 + ["standby"] * 10 + ["dormant"] * 20
    tasks = []
    for i, role in enumerate(roles[:size], 1):
        task = deepcopy(EXAMPLE["task"])
        protected = role == "background" or i in (1, 3)
        task.update(id=f"t{i:02}", role=role, page=f"/page/{i}", at_ms=(i - 1) * 2000,
                    protected=protected, protection=["test"] if protected else [],
                    reload_safe=not protected, setup=[], check="state")
        if role == "background":
            task["actions"] = [{"op": "progress"}]
        tasks.append(task)
    data = {"workload_version": "1", "tasks": tasks,
            "sessions": {str(size): [t["id"] for t in tasks]},
            "slot_ms": 2000, "settle_ms": 5000, "cycles": 2}
    return Workload(Oracle, data, tasks, "2" * 64)


class Driver:
    def __init__(self, clock):
        self.clock = clock
        self.current = None
        self.selections = []
        self.urls = {}
        self.chrome = False
        self.commands = []
        self.progress = {}
        self.reload = False
        self.select_ms = 50

    def open(self, task, url, deadline):
        self.current = task["id"]
        self.urls[self.current] = url

    def inventory(self, deadline):
        return [{"id": tab, "url": url, **({"target_id": "page-" + tab} if self.chrome else
                  {"load": "ready", "visible": tab == self.current})} for tab, url in self.urls.items()]

    def select(self, task, deadline):
        self.selections.append(task["id"])
        self.current = task["id"]
        self.clock.sleep(self.select_ms / 1000)
        return self.reload

    def evaluate(self, task, script, deadline):
        self.commands.append(script)
        self.clock.sleep(0.1)
        tab = task["id"]
        self.progress[tab] = self.progress.get(tab, 0) + 1
        return {"id": tab, "path": task["page"], "origin": ORIGIN, "document": 1,
                "hidden": tab != self.current, "status": "ready",
                "progress": self.progress[tab]}, False if self.chrome else None

    def release(self, deadline):
        pass


def metadata(w, suite="final"):
    return {"kind": "native", "schema": 1, "quiet_confirmed": True, "revision": REVISION,
            "run_id": "b" * 32, "suite": suite, "host": HOST.copy(), "controls": w.controls(),
            "order": list(order(suite)), "binaries": {"chrome": "3" * 64, "odin": "4" * 64},
            "components": {"manifest.json": w.driver.MANIFEST_SHA256,
                           "libodin_engine.dylib": "5" * 64, "libodin_recovery.dylib": "6" * 64}}


def sample(total):
    return {"pressure": 1, "bytes": total, "processes": [
        {"pid": 10, "ppid": 1, "pgid": 10, "name": "fixture", "source": "root", "start": 1,
         "bytes": total - 30},
        {"pid": 11, "ppid": 10, "pgid": 10, "name": "helper", "source": "group", "start": 2,
         "bytes": 30},
    ]}


@contextmanager
def synthetic_sampling(start, duration_ms, read, samples):
    clock = Clock(start)
    collect(start, duration_ms, read, samples, wait=clock.sleep, now=clock.monotonic)
    yield lambda: None


def make_trial(w, run, index, total, driver=None, origin=ORIGIN):
    slot = run["order"][index]
    variant = slot["variant"]
    info = {"width": 1280, "height": 800}
    if variant == "chrome":
        info.update(build="Chrome/fixture", window="chrome", policy="balanced",
                    memory_saver={"state": 2, "aggressiveness": 1})
    else:
        window, policy = variant.split("-")
        info.update(build=REVISION, window=window, policy=policy)
    clock = Clock(100 + index * 300)
    trial = {**slot, "run_id": run["run_id"], "host": HOST.copy(), "pid": 10, "origin": origin,
             "status": "complete", "power_before": deepcopy(POWER), "power_after": deepcopy(POWER),
             "begin_ns": clock.now * 1_000_000_000, "results": [], "samples": [],
             "info": info, "after": deepcopy(info),
             "components": run["components"].copy(),
             "binary_sha256": run["binaries"]["chrome" if variant == "chrome" else "odin"]}
    session = Session(w, driver(clock) if driver else Driver(clock), origin, trial, clock=clock)
    session.driver.chrome = variant == "chrome"
    with patch("bench.trial.sampling", synthetic_sampling):
        session.prepare()
        session.work(lambda: sample(total() if callable(total) else total))
    trial["end_ns"] = round((clock.now + 1) * 1e9)
    return trial


def series(w, run, reference, candidate):
    totals = iter(zip(reference, candidate, strict=True))
    trials = []
    for i in range(0, len(run["order"]), 2):
        ref, test = next(totals)
        for j in (i, i + 1):
            trials.append(make_trial(w, run, j, ref if run["order"][j]["variant"]
                                     == run["order"][0]["variant"] else test))
    return trials
