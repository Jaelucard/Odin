"""Portable page expressions and an independent, host-side state oracle."""

from hashlib import sha256
import json
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parent
MANIFEST_SHA256 = "57976afc77d02953c9ff540ef9099273c40d7c7f90ea34c6a8536a7c6b186294"


def load_manifest() -> dict:
    content = (ROOT / "manifest.json").read_bytes().replace(b"\r\n", b"\n")
    if sha256(content).hexdigest() != MANIFEST_SHA256:
        raise ValueError("workload v1 manifest changed, use a new version before benchmarking")
    return json.loads(content)


def session(data: dict, size: int) -> list[dict]:
    tasks = {task["id"]: task for task in data["tasks"]}
    return [tasks[key] for key in data["sessions"][str(size)]]


def expression(action: dict | None = None) -> str:
    # Never give the page the oracle or ask it whether it passed.
    if action is None or action["op"] == "progress":
        return "JSON.stringify(window.odin ? window.odin.read() : null)"
    if action["op"] not in {"click", "input", "scroll"}:
        raise ValueError(f"unknown operation {action['op']!r}")
    command = {k: action[k] for k in ("op", "target", "value") if k in action}
    return f"JSON.stringify(window.odin.step({json.dumps(command)}))"


def _counter(value: object) -> bool:
    # Booleans are Python integers but never valid progress counters.
    return type(value) is int and value >= 0


def _progress(state: dict, previous: dict | None) -> list[str]:
    if not previous or not _counter(previous.get("progress")):
        return ["missing previous background sample"]
    if any(previous.get(k) != state.get(k) for k in ("id", "origin", "document", "kind")):
        return ["background sample came from another page or document"]
    n, hidden = state.get("progress"), state.get("hiddenProgress")
    if not (_counter(n) and _counter(hidden) and previous["progress"] < hidden <= n):
        return ["no verified progress while hidden"]
    return []


def check(task: dict, action: dict | None, state: object,
          previous: dict | None = None, *, origin: str | None = None) -> list[str]:
    """Return all mismatches. None as the action checks readiness and identity only.

    Pass the last *verified* state across returns. A preflight or polling sample
    must never replace the reference before the current action is checked.
    """
    if not isinstance(state, dict):
        return ["missing fixture state"]
    expected = {"id": task["id"], "kind": task["kind"], "path": task["page"], "fault": ""}
    errors = []
    if task.get("check") != "state":
        errors.append("unknown success check")
    if not _counter(state.get("document")) or state["document"] == 0:
        errors.append("invalid document number")
    if not isinstance(state.get("origin"), str) or not re.fullmatch(
            r"http://127\.0\.0\.1:[1-9]\d{0,4}", state["origin"]):
        errors.append("unexpected fixture origin")
    if origin is not None:
        expected["origin"] = origin
    if previous is not None and task["protected"]:
        for key in ("id", "origin", "document"):
            if state.get(key) != previous.get(key):
                errors.append(f"protected {key} changed")
    if action is not None:
        expected.update(action.get("expected", task["expected"]))
        if action["op"] == "progress":
            errors.extend(_progress(state, previous))
        elif task["role"] != "background":
            expected["hidden"] = False
        if task["role"] == "background":
            if not all(_counter(state.get(k)) for k in ("progress", "hiddenProgress")):
                errors.append("invalid background counters")
            elif task["kind"] == "transfer" and (
                state["progress"] == 0 or state["progress"] % 4096 or state["hiddenProgress"] % 4096
            ):
                errors.append("expected complete transfer blocks")
    errors.extend(f"{k}: expected {v!r}, observed {state.get(k)!r}"
                  for k, v in expected.items()
                  if type(state.get(k)) is not type(v) or state[k] != v)
    return errors
