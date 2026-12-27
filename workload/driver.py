"""Portable page expressions and an independent, host-side state oracle."""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent


def load_manifest() -> dict:
    return json.loads((ROOT / "manifest.json").read_text(encoding="utf-8"))


def session(data: dict, size: int) -> list[dict]:
    tasks = {task["id"]: task for task in data["tasks"]}
    return [tasks[key] for key in data["sessions"][str(size)]]


def expression(action: dict | None = None) -> str:
    # Never give the page the oracle or ask it whether it passed.
    if action is None or action["op"] == "progress":
        return "JSON.stringify(window.odin ? window.odin.read() : null)"
    command = {k: action[k] for k in ("op", "target", "value") if k in action}
    return f"JSON.stringify(window.odin.step({json.dumps(command)}))"


def check(task: dict, action: dict | None, state: object,
          previous: dict | None = None) -> list[str]:
    if not isinstance(state, dict):
        return ["missing fixture state"]
    expected = {"id": task["id"], "path": task["page"]}
    if action is not None:
        expected.update(action.get("expected", task["expected"]))
    return [f"{k}: expected {v!r}, observed {state.get(k)!r}"
            for k, v in expected.items()
            if type(state.get(k)) is not type(v) or state[k] != v]
