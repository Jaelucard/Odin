"""Recompute acceptance from each raw trial and P2's independent action oracle."""

import math
import re

from .final_state import validate_final
from .protocol import (
    HEIGHT, SAMPLE_MS, SAVER, SUITES, TOLERANCE_MS, WIDTH, canonical, integer,
    WINDOWS_MAX_CLOCK_RESOLUTION_S, WINDOWS_MAX_LOAD, WINDOWS_MIN_AVAILABLE,
    order, require, slot_samples,
)
from .trial import actions_for, can_poll, check_deactivation, check_observation, state_errors


def number(value):
    return type(value) in (float, int) and math.isfinite(value) and value >= 0


def validate_run(run, w):
    require(run["schema"] == 1 and run["kind"] == "native" and run["quiet_confirmed"] is True,
            "not a confirmed native run")
    require(re.fullmatch(r"[0-9a-f]{32}", run["run_id"]), "missing series identity")
    require(re.fullmatch(r"[0-9a-f]{40}", run["revision"]), "missing full source revision")
    host = run["host"]
    system = host.get("system")
    require(system in {"Darwin", "Windows"}
            and all(isinstance(host.get(k), str) and host[k].strip() for k in ("model", "arch", "os"))
            and integer(host.get("ram"), 1) and re.fullmatch(r"[0-9a-f]{64}", host.get("boot", "")),
            "missing native host identity")
    require(run["suite"] != "minimal-final" or system == "Windows", "minimal-final requires Windows")
    require(canonical(run["controls"]) == canonical(w.controls(system)), "workload or controls changed")
    require(len(w.tasks) == SUITES[run["suite"]][0] and not w.version.endswith("-dev"),
            "wrong or unfrozen workload")
    require(canonical(run["order"]) == canonical(list(order(run["suite"]))),
            "wrong pair count or order")
    for app in ("chrome", "odin") if "chrome" in SUITES[run["suite"]] else ("odin",):
        require(re.fullmatch(r"[0-9a-f]{64}", run["binaries"][app]), f"missing {app} binary hash")
    # Agreement across trials cannot detect a component missing from the entire series.
    components = run["components"]
    require(isinstance(components, dict) and components.get("manifest.json") == w.driver.MANIFEST_SHA256
            and all(isinstance(h, str) and re.fullmatch(r"[0-9a-f]{64}", h) for h in components.values()),
            "missing or mismatched Odin bundle components")
    if system == "Windows":
        clock = run.get("clock")
        require(isinstance(clock, dict), "missing Windows monotonic clock evidence")
        py = clock.get("python")
        match = isinstance(py, str) and re.fullmatch(r"(\d+)\.(\d+)\.(\d+)", py)
        require(bool(match) and (int(match.group(1)), int(match.group(2))) >= (3, 13),
                "Windows timed runs require Python 3.13 or newer")
        res = clock.get("resolution_s")
        require(clock.get("implementation") == "QueryPerformanceCounter()"
                and clock.get("monotonic") is True and clock.get("adjustable") is False
                and type(res) in (float, int) and math.isfinite(res)
                and 0 < res <= WINDOWS_MAX_CLOCK_RESOLUTION_S,
                "invalid Windows monotonic clock resolution")
        media_keys = {"media:bin", "media:plugins", "media:scanner"}
        require(all(name == "manifest.json" or name in media_keys
                    or re.fullmatch(r"[a-z0-9][a-z0-9._+-]*\.dll", name)
                    for name in components), "non-Windows Odin component")
        for name in ("odin_engine.dll", "odin_recovery.dll", "media:bin", "media:plugins", "media:scanner"):
            require(name in components, f"missing {name} hash")
    else:
        require(not any(name.lower().endswith(".dll") or name.startswith("media:")
                        for name in components), "non-Darwin Odin component")
        require("libodin_engine.dylib" in components, "missing libodin_engine.dylib hash")
        if any(slot["variant"].endswith("-on") for slot in run["order"]):
            require("libodin_recovery.dylib" in components, "missing libodin_recovery.dylib hash")


def validate_info(info, variant, revision, timed=True):
    require(info["width"] == WIDTH and info["height"] == HEIGHT, "window dimensions changed")
    if variant == "chrome":
        require(info["window"] == "chrome" and isinstance(info["build"], str)
                and info["build"].startswith("Chrome/"),
                "missing Chrome version")
        if timed:
            require(canonical(info["memory_saver"]) == canonical(SAVER)
                    and info["policy"] == "balanced", "unverified Chrome Memory Saver Balanced")
    else:
        window, policy = variant.split("-")
        require(info["build"] == revision and info["window"] == window and info["policy"] == policy,
                "wrong Odin build, window or policy")


def validate_samples(trial, w):
    windows = trial["host"]["system"] == "Windows"
    pid = trial["pid"]
    require(integer(pid, 1), "invalid browser PID")
    samples = trial["samples"]
    require(len(samples) == w.duration_ms // SAMPLE_MS, "missing or excess memory samples")
    previous = {}
    for i, sample in enumerate(samples):
        require(number(sample["at_ms"]) and 0 <= sample["at_ms"] - i * SAMPLE_MS <= TOLERANCE_MS
                and number(sample["took_ms"]) and sample["took_ms"] <= TOLERANCE_MS,
                f"missed sample window {i}")
        require(integer(sample["pressure"]) and sample["pressure"] == 1, "unexpected pressure")
        if windows:
            require(integer(sample["memory_load_pct"]) and sample["memory_load_pct"] <= WINDOWS_MAX_LOAD
                    and integer(sample["available_phys_bytes"], WINDOWS_MIN_AVAILABLE)
                    and sample["available_phys_bytes"] <= trial["host"]["ram"], "unexpected Windows pressure")
            require(integer(sample.get("retries"), 0), "invalid Windows retry count")
        else:
            require("retries" not in sample, "unexpected Darwin retry count")
        require(integer(sample["bytes"], 1), "invalid total bytes")
        rows = sample["processes"]
        by_pid = {row["pid"]: row for row in rows}
        require(len(rows) == len(by_pid) and pid in by_pid, "duplicate PID or missing root")
        if trial["variant"] == "chrome":
            require(len(rows) > 1, "Chrome helpers missing")
        root = by_pid[pid]
        require(root["source"] == "root" and (windows or root["pgid"] == pid)
                and (not previous or root["start"] == previous[pid]), "browser root changed")
        # Validate the chain of attribution as well as the numeric total.
        anchored = {pid}
        for row in rows:
            p, start = row["pid"], row["start"]
            valid_memory = ("pgid" not in row and integer(row.get("private_bytes"), 1)
                            and integer(row.get("shared_commit"), 0)
                            if windows else integer(row["pgid"]) and "private_bytes" not in row
                            and "shared_commit" not in row)
            require(integer(p, 1) and integer(row["ppid"]) and valid_memory
                    and integer(row["bytes"], 1) and integer(start, 1)
                    and start >= root["start"], "invalid process evidence")
            if windows:
                require(isinstance(row.get("name"), str)
                        and row["name"].casefold() != "gst-plugin-scanner.exe",
                        "unexpected Windows plugin scanner in scored sample")
            if p == pid:
                continue
            match row["source"]:
                case "job" if windows:
                    pass
                case "group" if not windows:
                    require(row["pgid"] == pid, "wrong process group")
                case "tracked" if not windows:
                    require(previous.get(p) == start, "stale helper identity")
                case "bundle" if not windows:
                    require(row["name"] != root["name"], "competing browser root")
                case "child" if not windows:
                    continue
                case _:
                    raise ValueError("invalid process attribution")
            anchored.add(p)
        while descendants := {p for p, row in by_pid.items()
                              if p not in anchored and row["ppid"] in anchored}:
            anchored.update(descendants)
        require(anchored == by_pid.keys(), "unattributed helper")
        require(sum(row["bytes"] for row in rows) == sample["bytes"], "process sum mismatch")
        previous = {p: row["start"] for p, row in by_pid.items()}


def validate_actions(result, task, cycle, trial, w, previous):
    """Replay one attempt in order, independent of any sampling or timing data."""
    tab = task["id"]
    selected = cycle > 0 and task["role"] != "background"
    require(result["id"] == tab and integer(result["cycle"]) and result["cycle"] == cycle
            and result["role"] == task["role"], f"{tab}: wrong task, role or cycle")
    require(result["workload_version"] == w.version and result["build"] == trial["info"]["build"],
            f"{tab}: wrong build or workload")
    require(result["outcome"] == "success" and result["state_failure"] is False
            and result["protected_failure"] is False and not result.get("reason"),
            f"{tab}: {result['outcome']} {result.get('reason', '')}")
    require(result["selected"] is selected, f"{tab}: invalid selection")
    variant = trial["variant"]
    chrome = variant == "chrome"
    deactivated = result["deactivated"]
    check_deactivation(variant, task, deactivated, returning=selected,
                       optional=not selected and not chrome)
    document = None
    actions = actions_for(task, cycle)
    require(len(result["steps"]) == len(actions), f"{tab}: missing or extra action")
    for action, step in zip(actions, result["steps"], strict=True):
        require(step["op"] == (action["op"] if action else "read"), f"{tab}: wrong action")
        require(isinstance(step["pending"], list), f"{tab}: missing poll history")
        for observed in step["pending"]:
            document = check_observation(variant, task, observed, document, returning=False)
            pending = observed["state"]
            mismatches = state_errors(w, task, cycle, action, pending, previous, trial["origin"],
                                      deactivated=deactivated)
            require(mismatches and mismatches == observed["errors"] and
                    can_poll(task, cycle, action, pending, previous, trial["origin"]),
                    f"{tab}: unexpected polling")
        state = step["state"]
        document = check_observation(variant, task, step, document,
                                     returning=selected and action is None)
        if chrome and selected and action is None:
            require(step["deactivated"] is deactivated, f"{tab}: inconsistent Chrome discard evidence")
        errors = state_errors(w, task, cycle, action, state, previous, trial["origin"],
                              deactivated=deactivated)
        require(not errors and step["errors"] == [], f"{tab} {step['op']}: {', '.join(errors)}")
        if action is not None or not cycle:
            previous = state
    return state


def validate_result(result, task, cycle, offset, trial, w, previous):
    """Timed replay always requires the complete schedule, samples and first action."""
    state = validate_actions(result, task, cycle, trial, w, previous)
    tab = task["id"]
    selected = cycle > 0 and task["role"] != "background"
    total = result["timings_ms"]["total"]
    require(number(total) and total < task["timeout_ms"], f"{tab}: invalid total or timeout")
    if cycle:
        require(integer(result["scheduled_ms"]) and result["scheduled_ms"] == offset
                and number(result["started_ms"]) and 0 <= result["started_ms"] - offset <= TOLERANCE_MS
                and result["started_ms"] + total <= w.duration_ms, f"{tab}: wrong working interval")
        expected_samples = slot_samples(trial["samples"], offset, w.data["slot_ms"])
        require(canonical(result["samples"]) == canonical(expected_samples),
                f"{tab}: raw samples do not match task")
    else:
        require(result["scheduled_ms"] is None and result["started_ms"] is None
                and result["samples"] == [], f"{tab}: setup included in working interval")
    last, resume = 0, None
    for action, step in zip(actions_for(task, cycle), result["steps"], strict=True):
        for observed in step["pending"]:
            require(number(observed["elapsed_ms"]) and last <= observed["elapsed_ms"] <= total,
                    f"{tab}: inconsistent poll timing")
            last = observed["elapsed_ms"]
        elapsed = step["elapsed_ms"]
        require(number(elapsed) and last <= elapsed <= total, f"{tab}: invalid action time")
        if selected and action is not None and resume is None:
            resume = elapsed
        last = elapsed
    observed = result["timings_ms"]["resume"]
    require((number(observed) if selected else observed is None) and observed == resume,
            f"{tab}: resume does not end at first successful action")
    return state


def validate_smoke(data, w, variant, revision):
    """A functional file can never certify the timing, ledger or Memory Saver gates."""
    require(data["kind"] == "functional-only" and data["status"] == "functional-success"
            and not data.get("error"), "incomplete or mixed smoke run")
    require(data.get("system", "Darwin") in {"Darwin", "Windows"}, "unknown functional platform")
    # Check all levels, including pending observations and the final inventory.
    # The frozen page fields contain no timing or sampling keys.
    stack = [data]
    while stack:
        value = stack.pop()
        if isinstance(value, dict):
            require(not any(key == "samples" or key.endswith(("_ms", "_ns")) for key in value),
                    "mixed evidence in functional run")
            stack.extend(value.values())
        elif isinstance(value, list):
            stack.extend(value)
    require(data["variant"] == variant and data["workload_version"] == w.version,
            "unexpected variant or workload")
    require(re.fullmatch(r"[0-9a-f]{64}", data["binary_sha256"]), "invalid executable hash")
    if variant != "chrome":
        require(re.fullmatch(r"[0-9a-f]{40}", revision or ""), "provide the full Odin build revision")
    validate_info(data["info"], variant, revision, timed=False)
    require(re.fullmatch(r"http://127\.0\.0\.1:[1-9][0-9]{0,4}", data["origin"]), "nonlocal fixture")
    require(data["focus"] == w.tasks[0]["id"], "wrong initial selection")
    check_deactivation(variant, w.tasks[0], data["focus_deactivated"],
                       returning=False, optional=variant == "chrome")
    planned = [(0, t, None) for t in w.tasks] + list(w.schedule())
    require(len(data["results"]) == len(planned), "missing or duplicate task attempts")
    previous = {}
    for result, (cycle, task, _) in zip(data["results"], planned, strict=True):
        tab = task["id"]
        previous[tab] = validate_actions(result, task, cycle, data, w, previous.get(tab))
    validate_final(data, w, previous, timed=False)


def validate_trial(trial, expected, run, w):
    # Only the series metadata has a kind in the native schema.
    require("kind" not in trial, "unexpected trial kind or mixed evidence")
    require(all(trial[key] == value for key, value in expected.items())
            and trial["run_id"] == run["run_id"], "mixed series, pair or order")
    require(trial["status"] == "complete" and not trial.get("error"), "trial did not complete")
    require(trial["host"] == run["host"], "machine or boot changed")
    require(re.fullmatch(r"http://127\.0\.0\.1:[1-9][0-9]{0,4}", trial["origin"]),
            "nonlocal fixture origin")
    app = "chrome" if trial["variant"] == "chrome" else "odin"
    require(trial["binary_sha256"] == run["binaries"][app], "executable changed")
    if app == "odin":
        require(trial["components"] == run["components"], "Odin bundle components changed")
    validate_info(trial["info"], trial["variant"], run["revision"])
    require(canonical(trial["info"]) == canonical(trial["after"]), "browser settings changed")
    require(trial["power_before"] == trial["power_after"]
            and trial["power_before"]["source"] in {"AC", "battery"}, "power conditions changed")
    if run["host"]["system"] == "Windows":
        require(trial.get("clock") == run["clock"], "monotonic clock changed")
        modes = trial["power_before"]["modes"]
        uuid_re = r"[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}"
        require(isinstance(modes, dict)
                and isinstance(modes.get("scheme"), str) and re.fullmatch(uuid_re, modes["scheme"])
                and isinstance(modes.get("overlay"), str) and re.fullmatch(uuid_re, modes["overlay"])
                and type(modes.get("battery_saver")) is bool, "invalid Windows power scheme")
    require(trial["focus"] == w.tasks[0]["id"], "wrong initial selection")
    check_deactivation(trial["variant"], w.tasks[0], trial["focus_deactivated"],
                       returning=False, optional=app == "chrome")
    start, end = trial["interval_start_ns"], trial["interval_end_ns"]
    require(all(integer(trial[k], 1) for k in ("begin_ns", "end_ns", "interval_start_ns",
                                               "interval_end_ns", "setup_end_ns")),
            "missing monotonic clock evidence")
    require(trial["begin_ns"] < trial["setup_end_ns"] < start < end <= trial["end_ns"]
            and abs(start - trial["setup_end_ns"] - w.data["settle_ms"] * 1_000_000) <= 10
            and 0 <= end - start - w.duration_ms * 1_000_000 <= TOLERANCE_MS * 1_000_000,
            "invalid settle period or sampling window")
    validate_samples(trial, w)
    previous = {}
    planned = [(0, t, None) for t in w.tasks] + list(w.schedule())
    require(len(trial["results"]) == len(planned), "missing or duplicate task attempts")
    last_end = 0
    for result, (cycle, task, offset) in zip(trial["results"], planned, strict=True):
        tab = task["id"]
        previous[tab] = validate_result(result, task, cycle, offset, trial, w, previous.get(tab))
        if cycle:
            require(result["started_ms"] + 0.000001 >= last_end, "overlapping actions")
            last_end = result["started_ms"] + result["timings_ms"]["total"]
    validate_final(trial, w, previous, timed=True)
