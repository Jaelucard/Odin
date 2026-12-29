import argparse
import json
from pathlib import Path
import re

from bench.protocol import require


def address(text):
    return re.sub(r"^http://127\.0\.0\.1:\d+(?=/)", "http://127.0.0.1", text)


def workspace(value, keys):
    def tab(key):
        if re.fullmatch(r"t\d+", key):
            return key
        return keys.setdefault(key, f"tab-{len(keys) + 1}")

    current = tab(value["current"])
    pages = {}
    for page in value["pages"]:
        key = tab(page["id"])
        require(key not in pages, "duplicate page in workspace")
        pages[key] = {field: page[field] for field in
                      ("generation", "load", "keep", "visible", "focused", "mounted", "possibleEdits")}
        pages[key].update(url=address(page["url"]), failed=bool(page["failure"]))
    return dict(pages=pages, current=current, address=address(value["address"]),
                editingAddress=value["editingAddress"], split=value["split"], switcher=value["switcher"],
                links=sorted(address(link["url"]) for link in value["links"]))


def read_trace(path):
    with path.open(encoding="utf-8") as file:
        rows = [json.loads(line) for line in file]
    require(rows and rows[0]["step"] == "launch" and rows[-1]["step"] == "passed" and
            rows[-1]["value"] is True, f"{path} is not a passing trace")
    revision, kind = rows[0]["revision"], rows[0]["kind"]
    require(revision and kind in ("untimed-workflow", "untimed-unclassified"), "unknown trace")
    steps, states, keys = [], {}, {}
    for index, row in enumerate(rows):
        step, value = row["step"], row["value"]
        require((row["revision"], row["kind"]) == (revision, kind), "mixed trace")
        require(step != "failure" and (step != "passed" or index == len(rows) - 1), "failed or concatenated trace")
        if step in ("launch", "relaunch"):
            require(value["build"] == revision, "wrong executable revision")
            if step == "launch":
                keys.clear()
        steps.append(step)
        if isinstance(value, dict) and "pages" in value:
            require(step not in states, f"repeated workspace step {step}")
            states[step] = workspace(value, keys)
    require(states, "no workspaces recorded")
    return dict(revision=revision, kind=kind, steps=steps, states=states)


def compare(left, right):
    for field in ("revision", "kind", "steps"):
        require(left[field] == right[field], f"traces have different {field}")
    a, b = left["states"], right["states"]
    return [step for step in dict.fromkeys(left["steps"]) if a.get(step) != b.get(step)]


def main():
    parser = argparse.ArgumentParser(description="Compare two passing native workspace traces from the same build.")
    parser.add_argument("first", type=Path)
    parser.add_argument("second", type=Path)
    args = parser.parse_args()
    try:
        require(not args.first.samefile(args.second), "choose two different trace files")
        first, second = read_trace(args.first), read_trace(args.second)
        different = compare(first, second)
    except (ValueError, OSError, TypeError, KeyError) as error:
        parser.error(str(error))
    if different:
        for step in different:
            print(step)
            for trace in (first, second):
                print(json.dumps(trace["states"].get(step), sort_keys=True))
        raise SystemExit(1)
    print(f"PASS {len(first['steps'])} steps and {len(first['states'])} workspace snapshots match")


if __name__ == "__main__":
    main()
