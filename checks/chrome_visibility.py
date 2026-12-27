"""Untimed diagnosis of real tab visibility in P4's disposable Chrome process.

Compare the window IDs and observed visibility after P4 selects t01 and t05.
This reads the engine's own document state. It never sets or emulates visibility.
"""
import argparse
from pathlib import Path
import time

from bench.__main__ import CHROME, exclusive, executable, save
from bench.drivers import launch
from bench.protocol import Workload, require
from bench.trial import Session
from workload.server import serve


def observe(driver, w, selected):
    views = []
    for task in w.tasks:
        deadline = time.monotonic() + 5
        target = driver.lookup(task, deadline)
        window = driver.call("Browser.getWindowForTarget", deadline, targetId=target)
        driver.attach(target, deadline)
        try:
            state = driver.js("""(() => {
                const s = window.odin.read();
                return {id:s.id, hidden:document.hidden, visibility:document.visibilityState,
                        focus:document.hasFocus(), progress:s.progress, hiddenProgress:s.hiddenProgress,
                        width:innerWidth, height:innerHeight};
            })()""", deadline)
        finally:
            driver.release(deadline)
        require(state["id"] == task["id"], "target identity changed")
        views.append({**state, "window": window["windowId"], "bounds": window["bounds"]["windowState"]})
    return {"selected": selected, "views": views,
            "visible": [r["id"] for r in views if not r["hidden"]],
            "windows": len({r["window"] for r in views})}


def diagnose(driver, report):
    w = Workload.load(8)
    report["info"] = driver.info(time.monotonic() + 30)
    data = {"variant": "chrome", "results": [], "info": report["info"]}
    with serve() as origin:
        session = Session(w, driver, origin, data)
        session.prepare()
        time.sleep(w.data["settle_ms"] / 1000)
        report["snapshots"].append(observe(driver, w, "t01"))
        for task in w.tasks[:5]:
            session.attempt(task, 1)
        report["snapshots"].append(observe(driver, w, "t05"))
        time.sleep(w.data["slot_ms"] / 1000)
        report["snapshots"].append(observe(driver, w, "t05"))
        for snapshot in report["snapshots"]:
            require(snapshot["windows"] == 1, "fixture tabs occupy multiple windows")
            require(snapshot["visible"] == [snapshot["selected"]], "unexpected visible fixture tabs")
        session.attempt(w.tasks[5], 1)
        report["timer"] = session.previous["t06"]
        report["status"] = "pass"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--chrome", type=Path, default=CHROME)
    parser.add_argument("--balanced", action="store_true", help="use P4's timed Chrome settings without sampling")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    report = {"kind": "untimed-visibility", "status": "failed", "snapshots": []}
    with exclusive():
        args.out.mkdir(parents=True, exist_ok=False)
        try:
            with launch(executable(args.chrome, "chrome"), "chrome", args.balanced) as (_, driver):
                diagnose(driver, report)
                after = driver.info(time.monotonic() + 15)
                require(after == report["info"], "window or Chrome settings changed")
        except (Exception, KeyboardInterrupt) as error:
            report.update(status="failed", error=str(error) or type(error).__name__)
            raise
        finally:
            save(args.out / "visibility.json", report)
            for snap in report["snapshots"]:
                print(snap["selected"], snap["windows"], snap["visible"])


if __name__ == "__main__":
    main()
