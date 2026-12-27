"""Opt-in, read-only checks of public pages in disposable Chrome. No fixture injection."""

import argparse
from datetime import datetime, timezone
import json
from pathlib import Path
import platform
from urllib.parse import urlsplit

from .chrome import launch
from .driver import ROOT


def assess(case, http, matches, state, exceptions):
    errors = []
    if http != 200:
        errors.append(f"HTTP {http}")
    if not matches:
        errors.append("unexpected destination")
    if not isinstance(state, dict):
        errors.append("no probe result")
    else:
        for name, expected in case["expected"].items():
            if state.get(name) is not expected:
                errors.append(name)
    if exceptions:
        errors.append("uncaught page exception")
    return errors


def inspect(browser, case, timeout):
    url = case["url"]
    if urlsplit(url).scheme != "https" or urlsplit(url).username is not None:
        raise ValueError("only public HTTPS pages")
    tab = browser.tab(network=True)
    tab.select()
    row = {"id": case["id"], "url": url, "chrome": browser.product}
    try:
        row["http"] = tab.navigate(url, timeout)
        # Keep only a boolean. Never persist a redirected URL, page text or site identifiers.
        matches = tab.evaluate("location.origin + location.pathname === " + json.dumps(url))
        row["destination"] = matches
        state = json.loads(tab.evaluate(case["expression"])) if matches else None
        row["observed"] = ({k: state.get(k) is True for k in case["expected"]}
                           if isinstance(state, dict) else None)
        row["exceptions"] = browser.exceptions.get(tab.sid, 0)
        row["errors"] = assess(case, row["http"], matches, row["observed"], row["exceptions"])
    except TimeoutError:
        row["errors"] = ["navigation or evaluation timeout"]
    except (RuntimeError, TypeError, ValueError) as exc:
        row["errors"] = [str(exc) if str(exc).startswith("net::ERR_") else "probe unavailable"]
    row["outcome"] = "failed" if row["errors"] else "passed"
    return row


def main():
    data = json.loads((ROOT / "public.json").read_text(encoding="utf-8"))
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True, help="New JSONL file, never overwritten")
    parser.add_argument("--case", choices=[c["id"] for c in data["cases"]], help="One public repro")
    args = parser.parse_args()
    args.output.parent.mkdir(exist_ok=True, parents=True)
    failures = 0
    with args.output.open("x", encoding="utf-8", newline="\n") as stream:
        for case in data["cases"]:
            if args.case and case["id"] != args.case:
                continue
            with launch() as browser:
                row = inspect(browser, case, data["timeout_ms"] / 1000)
            row.update(compatibility_version=data["compatibility_version"], host=platform.system(),
                       date_utc=datetime.now(timezone.utc).date().isoformat())
            print(json.dumps(row, separators=(",", ":")), file=stream, flush=True)
            print(row["id"], row["outcome"], ", ".join(row["errors"]))
            failures += bool(row["errors"])
    return int(failures > 0)


if __name__ == "__main__":
    raise SystemExit(main())
