"""Read-only checks after the sampler stops, shared by collection and replay."""

from .protocol import integer, release_eligible


class FinalFailure(ValueError):
    def __init__(self, tab, reason, *, timeout=False):
        super().__init__(f"final {tab or 'inventory'}: {reason}")
        self.detail = {"id": tab, "reason": reason, "timeout": timeout}


def selected(w):
    return next(task["id"] for task in reversed(w.tasks) if task["role"] != "background")


def required_reads(w):
    active = selected(w)
    return [task for task in w.tasks if task["protected"] or task["id"] == active]


def check_inventory(w, origin, variant, rows, prior=None):
    """Match all tab identities independently of order. Never wake eligible unloaded tabs."""
    if not isinstance(rows, list) or any(not isinstance(r, dict) for r in rows):
        raise FinalFailure(None, "missing or malformed tab list")
    active = selected(w)
    targets = {}
    for task in w.tasks:
        tab = task["id"]
        matches = [r for r in rows if r.get("id") == tab]
        if len(matches) != 1:
            raise FinalFailure(tab, f"expected one tab, found {len(matches)}")
        row = matches[0]
        if row.get("url") != origin + task["page"]:
            raise FinalFailure(tab, "wrong URL")
        if variant == "chrome":
            # CDP's page list lacks visibility/load state. Check the selected and
            # protected documents directly instead of attaching to dormant pages.
            target = row.get("target_id")
            if not isinstance(target, str) or not target or target in targets.values():
                raise FinalFailure(tab, "missing or duplicate Chrome page target")
            if prior is not None and (task["protected"] or tab == active) and prior[tab] != target:
                raise FinalFailure(tab, "Chrome replaced a checked page during final reads")
            targets[tab] = target
        else:
            if row.get("visible") is not (tab == active):
                raise FinalFailure(tab, "wrong visibility")
            can_unload = tab != active and release_eligible(variant, task)
            if row.get("load") != "ready" and not (can_unload and row.get("load") == "unloaded"):
                raise FinalFailure(tab, f"invalid load state {row.get('load')!r} for {variant}")
    if len(rows) != len(w.tasks):
        raise FinalFailure(None, "unexpected additional tab")
    return targets


def check_read(w, origin, chrome, task, previous, observation):
    tab = task["id"]
    if not isinstance(observation, dict) or observation.get("id") != tab:
        raise FinalFailure(tab, "missing or out-of-order document read")
    deactivated = observation.get("deactivated", True)
    if deactivated is not False and (chrome or deactivated is not None):
        raise FinalFailure(tab, "unexpected deactivation")
    state = observation.get("state")
    if not isinstance(state, dict):
        raise FinalFailure(tab, "missing page state")
    if state.get("hidden") is not (tab != selected(w)):
        raise FinalFailure(tab, "wrong page visibility")
    if not integer(state.get("document"), 1) or state["document"] != previous.get("document"):
        raise FinalFailure(tab, "document changed since last verified action")

    # The P2 action oracle normally expects foreground controls to be visible.
    # These are passive reads. Check identity and every typed final field as
    # observed, without falsifying visibility or replaying a form/scroll action.
    action = task["actions"][-1] if task["role"] == "background" else None
    errors = w.driver.check(task, action, state, previous, origin=origin)
    for key, expected in task["expected"].items():
        if type(state.get(key)) is not type(expected) or state[key] != expected:
            errors.append(f"changed {key}")
    if errors:
        raise FinalFailure(tab, "; ".join(errors))


def capture(w, driver, origin, trial, previous, clock, *, timed):
    """Bracket passive observations with complete inventories. Never select or mutate."""
    final = trial["final"] = {"reads": []}
    variant = trial["variant"]
    tab = None
    try:
        if timed:
            final["started_ns"] = round(clock.monotonic() * 1e9)
        final["before"] = driver.inventory(clock.monotonic() + 5)
        targets = check_inventory(w, origin, variant, final["before"])
        for task in required_reads(w):
            tab = task["id"]
            deadline = clock.monotonic() + task["timeout_ms"] / 1000
            row = {"id": tab}
            final["reads"].append(row)
            state, discarded = driver.evaluate(task, w.driver.expression(), deadline)
            row.update(state=state, deactivated=discarded)
            if timed:
                row["observed_ns"] = round(clock.monotonic() * 1e9)
            driver.release(deadline)
            if clock.monotonic() >= deadline:
                raise TimeoutError("late final read")
            check_read(w, origin, variant == "chrome", task, previous[tab], row)
        tab = None
        final["after"] = driver.inventory(clock.monotonic() + 5)
        check_inventory(w, origin, variant, final["after"], targets)
        if timed:
            final["finished_ns"] = round(clock.monotonic() * 1e9)
    except FinalFailure as exc:
        final["failure"] = exc.detail
        raise
    except Exception as exc:
        error = FinalFailure(tab, str(exc), timeout=isinstance(exc, TimeoutError))
        final["failure"] = error.detail
        raise error from exc


def validate_final(trial, w, previous, *, timed):
    """Recompute every final check using verified cycle-two states as the references."""
    final = trial.get("final")
    if not isinstance(final, dict) or "failure" in final:
        raise FinalFailure(None, "missing or failed end-of-trial checks")
    variant = trial["variant"]
    targets = check_inventory(w, trial["origin"], variant, final.get("before"))
    check_inventory(w, trial["origin"], variant, final.get("after"), targets)
    reads = final.get("reads")
    tasks = required_reads(w)
    if not isinstance(reads, list):
        raise FinalFailure(None, "missing final reads")
    if timed:
        last = final.get("started_ns")
        end = final.get("finished_ns")
        if not (integer(last) and integer(end)
                and trial["interval_end_ns"] <= last <= end <= trial["end_ns"]):
            raise FinalFailure(None, "final checks outside post-sampling interval")
    for index, task in enumerate(tasks):
        tab = task["id"]
        row = reads[index] if index < len(reads) else None
        check_read(w, trial["origin"], variant == "chrome", task, previous[tab], row)
        if timed:
            stamp = row.get("observed_ns")
            if not integer(stamp) or not last < stamp <= end:
                raise FinalFailure(tab, "stale or unordered final read")
            last = stamp
    if len(reads) != len(tasks):
        raise FinalFailure(None, "extra final reads")
