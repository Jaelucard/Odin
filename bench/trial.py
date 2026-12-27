"""Run P2's page actions under a monotonic clock, separately from memory sampling."""

from contextlib import contextmanager
import threading
import time

from .final_state import capture, validate_final
from .protocol import SAMPLE_MS, TOLERANCE_MS, Workload, integer, release_eligible, require, slot_samples


def milliseconds(seconds):
    return round(seconds * 1000, 6)


def actions_for(task, cycle):
    if not cycle:
        return [None, *task["setup"]]
    if task["role"] == "background":
        # Inspect progress before touching the tab. Never activate or warm it up.
        return task["actions"]
    return [None, *task["actions"]]


def state_errors(workload, task, cycle, action, state, previous, origin, *, deactivated=False):
    errors = workload.driver.check(task, action, state, previous, origin=origin)
    if isinstance(state, dict):
        if state.get("hidden") is not (cycle > 0 and task["role"] == "background"):
            errors.append("wrong page visibility")
        if cycle and action is None:
            # Inspect the return before a click or scroll can repair lost state.
            if task["protected"] and previous is not None:
                for key in task["expected"]:
                    if (key not in previous or type(state.get(key)) is not type(previous[key])
                            or state.get(key) != previous[key]):
                        errors.append(f"protected {key} changed before first action")
            # The no-store server increments the per-page serial on every GET.
            # A new document alone does not prove the browser discarded a tab.
            if deactivated and not (previous and integer(previous.get("document"), 1)
                                    and integer(state.get("document"), 1)
                                    and state["document"] > previous["document"]):
                errors.append("claimed deactivation without a fresh document")
    return errors


def can_poll(task, cycle, action, state, previous, origin):
    """Wait only for readiness or permitted asynchronous state on the same fixture."""
    if action is None:
        return state is None
    if action.get("poll") is not True:
        return False
    if state is None:
        return True
    return (isinstance(state, dict) and state.get("id") == task["id"]
            and state.get("kind") == task.get("kind") and state.get("origin") == origin
            and state.get("hidden") is (cycle > 0 and task["role"] == "background")
            and not state.get("fault")
            and (not task["protected"] or not previous
                 or previous.get("document") == state.get("document")))


class StateFailure(ValueError):
    pass


def check_deactivation(variant, task, value, *, returning, optional):
    """A release can be reported only when returning to an eligible hidden page."""
    if value is None and optional:
        return
    tab = task["id"]
    if type(value) is not bool:
        raise StateFailure(f"{tab}: missing or malformed deactivation evidence")
    if value and task["protected"]:
        raise StateFailure(f"{tab}: protected tab was deactivated")
    if value and not (returning and release_eligible(variant, task)):
        raise StateFailure(f"{tab}: unexpected deactivation of {task['role']} tab for {variant}")


def check_observation(variant, task, observation, document, *, returning):
    """Only Chrome's first ready read can report a discard. Odin reports on select."""
    chrome = variant == "chrome"
    if "deactivated" not in observation:
        raise StateFailure(f"{task['id']}: missing read deactivation evidence")
    state, discarded = observation["state"], observation["deactivated"]
    check_deactivation(variant, task, discarded,
                       returning=chrome and returning and state is not None,
                       optional=not chrome or state is None)
    if not isinstance(state, dict):
        return document
    if document is not None and state.get("document") != document:
        raise StateFailure(f"{task['id']}: document changed during a task")
    return state.get("document")


class Session:
    def __init__(self, workload: Workload, driver, origin, trial, *, clock=time):
        self.workload, self.driver, self.clock = workload, driver, clock
        self.origin, self.trial = origin, trial
        self.trial["origin"] = origin
        self.previous = {}

    def attempt(self, task, cycle=0, scheduled=None, start=None):
        tab, role = task["id"], task["role"]
        selecting = cycle > 0 and role != "background"
        variant = self.trial["variant"]
        chrome = variant == "chrome"
        result = {
            "build": self.trial["info"]["build"], "workload_version": self.workload.version,
            "id": tab, "role": role, "cycle": cycle, "outcome": "interrupted",
            "scheduled_ms": scheduled, "selected": selecting, "deactivated": None,
            "steps": [], "timings_ms": {"resume": None}, "samples": [],
            "state_failure": False, "protected_failure": False,
        }
        self.trial["results"].append(result)
        previous = self.previous.get(tab)
        # P2 checks protected continuity across returns. An unprotected navigation
        # between tasks is not itself evidence that the browser unloaded a tab.
        document = None
        # Start before even the lookup/selection command. Any reload belongs to the return.
        now = self.clock.monotonic
        began = now()
        deadline = began + task["timeout_ms"] / 1000
        result["started_ms"] = milliseconds(began - start) if start is not None else None
        try:
            if not cycle:
                opened = self.driver.open(task, self.origin + task["page"], deadline)
                require(opened is None, "unexpected open result during setup")
            elif selecting:
                result["deactivated"] = self.driver.select(task, deadline)
                check_deactivation(variant, task, result["deactivated"],
                                   returning=not chrome, optional=chrome)
            for action in actions_for(task, cycle):
                step = {"op": action["op"] if action else "read", "pending": []}
                result["steps"].append(step)
                script = self.workload.driver.expression(action)
                while True:
                    if now() >= deadline:
                        raise TimeoutError("task deadline before page check")
                    state, discarded = self.driver.evaluate(task, script, deadline)
                    errors = state_errors(self.workload, task, cycle, action, state, previous, self.origin,
                                          deactivated=result["deactivated"] or discarded)
                    observation = {"state": state, "elapsed_ms": milliseconds(now() - began),
                                   "errors": errors, "deactivated": discarded}
                    step.update(observation)
                    document = check_observation(variant, task, observation, document,
                                                 returning=selecting and action is None)
                    if chrome and discarded is not None:
                        result["deactivated"] = result["deactivated"] or discarded
                    if now() >= deadline:
                        result["state_failure"] = bool(errors)
                        raise TimeoutError("late page response")
                    if not errors:
                        break
                    if not can_poll(task, cycle, action, state, previous, self.origin):
                        raise StateFailure("; ".join(errors))
                    step["pending"].append(observation)
                    self.clock.sleep(min(0.01, max(0, deadline - now())))
                    # Never repeat a mutation to make an assertion pass.
                    script = self.workload.driver.expression()
                if selecting and action is not None and result["timings_ms"]["resume"] is None:
                    result["timings_ms"]["resume"] = step["elapsed_ms"]
                if action is not None or not cycle:
                    previous = state
            if selecting:
                require(type(result["deactivated"]) is bool, "missing deactivation evidence")
            self.driver.release(deadline)
            if now() >= deadline:
                raise TimeoutError("task exceeded manifest timeout")
            self.previous[tab] = state
            result["outcome"] = "success"
        except (TimeoutError, StateFailure, RuntimeError, OSError, ValueError, KeyError, TypeError) as exc:
            if isinstance(exc, TimeoutError):
                result["outcome"] = "timeout"
                if result["steps"] and result["steps"][-1].get("errors"):
                    result["state_failure"] = True
            elif isinstance(exc, StateFailure):
                result.update(outcome="state_failure", state_failure=True)
            else:
                result["outcome"] = "driver_error"
            result["reason"] = str(exc)
            result["protected_failure"] = task["protected"]
            # Stop on an uncertain browser state, preserving the failed attempt. A
            # separate report enumerates all missing attempts instead of imputing success.
            raise RuntimeError(f"{tab} cycle {cycle}: {result['outcome']}: {exc}") from exc
        finally:
            result["timings_ms"]["total"] = milliseconds(now() - began)
        return result

    def prepare(self):
        for task in self.workload.tasks:
            self.attempt(task)
        first = self.workload.tasks[0]
        deadline = self.clock.monotonic() + first["timeout_ms"] / 1000
        self.trial["focus"] = first["id"]
        deactivated = self.driver.select(first, deadline)
        self.trial["focus_deactivated"] = deactivated
        self.driver.release(deadline)
        variant = self.trial["variant"]
        check_deactivation(variant, first, deactivated, returning=False, optional=variant == "chrome")

    def work(self, sample=None):
        """Fixed slots for both cycles. Functional smoke skips timing and sample collection."""
        w = self.workload
        ready = self.clock.monotonic()
        start = ready + w.data["settle_ms"] / 1000
        if sample is None:
            self.clock.sleep(w.data["settle_ms"] / 1000)
            for cycle, task, offset in w.schedule():
                if cycle > 1 and offset == w.cycle_ms:
                    self.clock.sleep(w.data["slot_ms"] / 1000)
                self.attempt(task, cycle)
            # An unpaced 8-tab smoke ends immediately after the transfer read.
            # Give hidden jobs a chance to advance before observing them again.
            if any(t["role"] == "background" for t in w.tasks):
                self.clock.sleep(w.data["slot_ms"] / 1000)
            capture(w, self.driver, self.origin, self.trial, self.previous, self.clock, timed=False)
            validate_final(self.trial, w, self.previous, timed=False)
            return
        self.trial["interval_start_ns"] = round(start * 1e9)
        self.trial["setup_end_ns"] = round(ready * 1e9)
        try:
            with sampling(start, w.duration_ms, sample, self.trial["samples"]) as check:
                for cycle, task, offset in w.schedule():
                    self.clock.sleep(max(0, start + offset / 1000 - self.clock.monotonic()))
                    check()
                    result = self.attempt(task, cycle, offset, start)
                    require(result["started_ms"] - offset <= TOLERANCE_MS,
                            f"{task['id']} missed its scheduled slot")
                end = start + w.duration_ms / 1000
                require(self.clock.monotonic() <= end, "last return fell outside sampling window")
                self.clock.sleep(max(0, end - self.clock.monotonic()))
            self.trial["interval_end_ns"] = round(self.clock.monotonic() * 1e9)
        finally:
            for result in self.trial["results"]:
                if result["cycle"]:
                    result["samples"] = slot_samples(self.trial["samples"], result["scheduled_ms"],
                                                     w.data["slot_ms"])
        capture(w, self.driver, self.origin, self.trial, self.previous, self.clock, timed=True)


def collect(start, duration_ms, sample, samples, *, wait, now):
    for offset in range(0, duration_ms, SAMPLE_MS):
        if wait(max(0, start + offset / 1000 - now())):
            return
        at = milliseconds(now() - start)
        require(0 <= at - offset <= TOLERANCE_MS, "late memory sampling point")
        point = sample()
        took = milliseconds(now() - start) - at
        samples.append({"at_ms": at, "took_ms": round(took, 6), **point})
        require(took <= TOLERANCE_MS, "memory enumeration exceeded tolerance")


@contextmanager
def sampling(start, duration_ms, sample, samples):
    stop = threading.Event()
    failed = []

    def worker():
        try:
            collect(start, duration_ms, sample, samples, wait=stop.wait, now=time.monotonic)
        except Exception as exc:
            failed.append(exc)

    def check():
        if failed:
            raise RuntimeError(f"memory sampling failed: {failed[0]}") from failed[0]

    thread = threading.Thread(target=worker, name="physical-footprint")
    thread.start()
    try:
        yield check
    finally:
        stop.set()
        thread.join()
    check()
