"""Optional untimed P4 adapter check using P2's disposable Chrome test transport.

Run separately on Jae. No macOS code, process accounting, or performance output.
"""

import argparse
import json
from pathlib import Path
import platform
import time
from unittest.mock import patch

from workload import chrome
from workload.server import serve

from bench.drivers import Chrome, arguments, remaining
from bench.protocol import Workload, require
from bench.trial import Session
from bench.validate import validate_info


class Transport:
    def __init__(self, browser):
        self.browser = browser

    def exchange(self, request, deadline, key):
        return {"result": self.browser.call(request["method"], request.get("params"),
                                            request.get("sessionId"), remaining(deadline))}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sizes", type=int, nargs="+", choices=(1, 8, 24, 38), default=[1, 8, 24, 38])
    parser.add_argument("--out", type=Path, help="write new functional evidence, excluding timings")
    args = parser.parse_args()
    original = chrome.Popen
    evidence = {"kind": "functional-only", "host": platform.system(),
                "python": platform.python_version(), "transport": "P2 disposable headless CDP",
                "sessions": []}

    def launch_local(argv, **kwargs):
        # Reuse P2's temporary profile, lifetime and socket. Exercise the actual P4
        # preference seed and flags without attempting the POSIX pipe on Windows.
        profile = Path(next(a.split("=", 1)[1] for a in argv if a.startswith("--user-data-dir=")))
        require(profile.name.startswith("odin-p2-") and not list(profile.iterdir()),
                "expected an empty disposable P2 profile")
        flags = arguments(Path(argv[0]), profile, "chrome", True)
        start = flags.index(f"--user-data-dir={profile}")
        local = [a for a in flags[start:] if a != "--remote-debugging-pipe"]
        return original([argv[0], "--headless=new", "--remote-debugging-port=0",
                         "--remote-debugging-address=127.0.0.1", *local], **kwargs)

    for size in args.sizes:
        w = Workload.load(size)
        with (patch.object(chrome, "Popen", launch_local), chrome.launch() as browser,
              serve() as origin):
            driver = Chrome(Transport(browser), True)
            info = driver.info(time.monotonic() + 15)
            validate_info(info, "chrome", "")
            data = {"info": info, "variant": "chrome", "results": []}
            session = Session(w, driver, origin, data)
            session.prepare()
            session.work()
            after = driver.info(time.monotonic() + 15)
            require(after == info, "browser controls changed")
            require(len(data["results"]) == 3 * size, "missing action outcomes")
            evidence["sessions"].append({
                "tabs": size, "freeze_sha256": w.fingerprint, "before": info, "after": after,
                "completed_by_phase": [sum(r["cycle"] == i and r["outcome"] == "success"
                                           for r in data["results"]) for i in (0, 1, 2)],
                "checks": sum(len(r["steps"]) for r in data["results"]),
                "final": data["final"],
                "last_verified": {row["id"]: session.previous[row["id"]]
                                  for row in data["final"]["reads"]},
            })
            driver.quit(time.monotonic() + 5)
            print(f"Functional only | {info['build']} | Balanced before and after | "
                  f"{size} tabs, setup and both returns verified", flush=True)
    if args.out:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        with args.out.open("x", encoding="utf-8") as output:
            json.dump(evidence, output, indent=2)
            output.write("\n")


if __name__ == "__main__":
    main()
