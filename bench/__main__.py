"""Run locally from the repository root. Native commands never use an existing profile."""

import argparse
from contextlib import contextmanager
from datetime import datetime, timezone
import json
from pathlib import Path
import re
import select
import subprocess
import sys
import tempfile
import time
import uuid

from .drivers import launch
from .native import Attribution, Darwin, host
from .protocol import SUITES, Workload, digest, odin_components, order, require, strict_json
from .report import markdown, replay
from .trial import Session
from .validate import validate_info, validate_run, validate_smoke, validate_trial

CHROME = Path("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")


def save(path, value):
    with path.open("x", encoding="utf-8") as file:
        json.dump(value, file, allow_nan=False, separators=(",", ":"))
        file.write("\n")


@contextmanager
def exclusive():
    if sys.platform != "darwin":
        raise RuntimeError("native trials, probe and functional smoke require macOS")
    import fcntl

    with (Path(tempfile.gettempdir()) / "odin-bench.lock").open("a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError as exc:
            raise RuntimeError("another Odin benchmark owns the Mac") from exc
        yield


def executable(path, app):
    require(path is not None and path.is_file(), f"provide --{app} with the {app} executable")
    return path.resolve()


@contextmanager
def probe_processes():
    """Hold two known, disposable Python processes until both have been checked."""
    child = (
        "import subprocess, sys\n"
        "p = subprocess.Popen([sys.executable, '-I', '-c', 'import sys; sys.stdin.read()'],"
        " stdin=subprocess.PIPE)\n"
        "print(p.pid, flush=True)\n"
        "sys.stdin.read()\n"
        "p.stdin.close()\n"
        "p.wait(timeout=5)\n"
    )
    with subprocess.Popen([sys.executable, "-I", "-c", child], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, start_new_session=True) as process:
        try:
            require(select.select([process.stdout], [], [], 5)[0], "probe helper failed to start")
            helper = int(process.stdout.readline())
            yield process.pid, helper
        finally:
            process.stdin.close()
            process.wait(timeout=10)


def probe():
    """Require trial conditions as well as valid process attribution."""
    native = Darwin({})
    power = native.check()
    with probe_processes() as (root, helper):
        snapshot = native.sample(Attribution(root, "probe"))
        require({r["pid"] for r in snapshot["processes"]} == {root, helper},
                "native probe failed process attribution")
        print(json.dumps({"kind": "collector-probe", "host": host(), "power": power,
                          "sample": snapshot}, indent=2))


def smoke(args):
    from workload.server import serve

    w = Workload.load(args.tabs)
    variant = "chrome" if args.browser == "chrome" else f"{args.window}-{args.policy}"
    if variant != "chrome":
        require(re.fullmatch(r"[0-9a-f]{40}", args.revision or ""), "provide --revision <full git SHA>")
    binary = executable(getattr(args, args.browser), args.browser)
    args.out.mkdir(parents=True, exist_ok=False)
    data = {"kind": "functional-only", "status": "invalid", "variant": variant,
            "workload_version": w.version, "binary_sha256": digest(binary), "results": []}
    try:
        with serve() as origin, launch(binary, variant, False) as (_, driver):
            data["info"] = driver.info(time.monotonic() + 30)
            validate_info(data["info"], variant, args.revision, timed=False)
            session = Session(w, driver, origin, data)
            session.prepare()
            session.work()
            require(driver.info(time.monotonic() + 10) == data["info"], "browser controls changed")
        data["status"] = "functional-success"
    except (Exception, KeyboardInterrupt) as exc:
        data["error"] = str(exc) or type(exc).__name__
        raise
    finally:
        # Explicitly keep this evidence outside the timed result schema.
        for result in data["results"]:
            for key in ("timings_ms", "samples", "scheduled_ms", "started_ms"):
                result.pop(key, None)
            for step in result["steps"]:
                step.pop("elapsed_ms", None)
                for pending in step["pending"]:
                    pending.pop("elapsed_ms", None)
        save(args.out / "smoke.json", data)
    print(f"Functional smoke succeeded for {variant}, {args.tabs} tabs. No performance result.")


def run_trial(trial, w, run, binaries, native):
    from workload.server import serve

    variant = trial["variant"]
    app = "chrome" if variant == "chrome" else "odin"
    trial.update(begin_ns=time.monotonic_ns(), status="started", samples=[], results=[])
    try:
        trial["host"] = host()
        trial["power_before"] = native.check()
        trial["binary_sha256"] = digest(binaries[app])
        require(trial["binary_sha256"] == run["binaries"][app], "binary changed since preflight")
        require(Workload.load(len(w.tasks)).fingerprint == w.fingerprint, "frozen workload changed")
        if app == "odin":
            trial["components"] = odin_components(binaries["odin"])
            require(trial["components"] == run["components"], "Odin bundle changed")
        with serve() as origin, launch(binaries[app], variant, True) as (pid, driver):
            trial.update(origin=origin, pid=pid)
            trial["info"] = driver.info(time.monotonic() + 30)
            validate_info(trial["info"], variant, run["revision"])
            owner = Attribution(pid, app)
            # Check access before setup, excluding this point from the working interval.
            native.sample(owner)
            session = Session(w, driver, origin, trial)
            session.prepare()
            # Reset tracking at the interval boundary for independently replayable attribution.
            owner = Attribution(pid, app)
            session.work(lambda: native.sample(owner))
            trial["after"] = driver.info(time.monotonic() + 15)
        trial["power_after"] = native.check()
        trial["status"] = "complete"
    except (Exception, KeyboardInterrupt) as exc:
        trial.update(status="failed", error=str(exc) or type(exc).__name__)
    finally:
        trial["end_ns"] = time.monotonic_ns()


def live(args):
    w = Workload.load(SUITES[args.suite][0])
    binaries = {"odin": executable(args.odin, "odin")}
    if "chrome" in SUITES[args.suite]:
        binaries["chrome"] = executable(args.chrome, "chrome")
    native = Darwin(binaries)
    run = {
        "schema": 1, "kind": "native", "suite": args.suite, "run_id": uuid.uuid4().hex,
        "revision": args.revision, "host": host(), "order": list(order(args.suite)),
        "created_utc": datetime.now(timezone.utc).isoformat(), "controls": w.controls(),
        "binaries": {app: digest(path) for app, path in binaries.items()},
        "components": odin_components(binaries["odin"]),
        "quiet_confirmed": args.quiet_confirmed,
    }
    validate_run(run, w)
    args.out.mkdir(parents=True, exist_ok=False)
    save(args.out / "run.json", run)
    power = None
    versions = {}
    for i, expected in enumerate(run["order"], 1):
        print(f"Trial {i}/{len(run['order'])} | {expected['variant']}", flush=True)
        trial = {**expected, "run_id": run["run_id"]}
        run_trial(trial, w, run, binaries, native)
        save(args.out / f"trial-{i:02}.json", trial)
        try:
            validate_trial(trial, expected, run, w)
            power = power or trial["power_before"]
            if trial["power_before"] != power:
                break
            build = trial["info"]["build"]
            if versions.setdefault(trial["variant"], build) != build:
                break
        except (ValueError, KeyError, TypeError, IndexError, AttributeError, OverflowError):
            break  # preserve the bad trial and report the exact replay failure below
    report = replay(args.out)
    save(args.out / "report.json", report)
    with (args.out / "report.md").open("x", encoding="utf-8") as file:
        file.write(markdown(report))
    print(markdown(report))
    return report["status"]


def parser():
    cli = argparse.ArgumentParser(description=__doc__)
    commands = cli.add_subparsers(dest="command", required=True)
    commands.add_parser("probe", help="macOS libproc preflight with a known helper")
    plan = commands.add_parser("plan", help="print the frozen schedule without launching browsers")
    run = commands.add_parser("run", help="collect a new native series in a new output folder")
    smoke = commands.add_parser("smoke", help="macOS functional checks only, no RAM/timing report")
    verify = commands.add_parser("verify-smoke", help="replay a functional record offline on any host")
    verify.add_argument("file", type=Path)
    verify.add_argument("--tabs", type=int, choices=(1, 8, 24, 38), required=True)
    verify.add_argument("--variant", choices=("chrome", "minimal-off", "minimal-on", "full-off", "full-on"),
                        required=True)
    verify.add_argument("--revision", help="full Git SHA of the Odin binary")
    report = commands.add_parser("report", help="validate and recompute from original trial files")
    report.add_argument("folder", type=Path)
    report.add_argument("--json", action="store_true")
    for sub in (plan, run):
        sub.add_argument("--suite", choices=SUITES, required=True)
    for sub in (run, smoke):
        sub.add_argument("--out", type=Path, required=True)
        sub.add_argument("--odin", type=Path, required=sub is run)
        sub.add_argument("--chrome", type=Path, default=CHROME)
        sub.add_argument("--revision", required=sub is run, help="full Odin build git SHA")
    run.add_argument("--quiet-confirmed", action="store_true", required=True,
                     help="operator confirms matched conditions, no competing builds/automation")
    smoke.add_argument("--tabs", type=int, choices=(1, 8, 24, 38), default=1)
    smoke.add_argument("--browser", choices=("odin", "chrome"), required=True)
    smoke.add_argument("--window", choices=("minimal", "full"), default="minimal")
    smoke.add_argument("--policy", choices=("off", "on"), default="off")
    return cli


def main(argv=None):
    args = parser().parse_args(argv)
    try:
        if args.command == "verify-smoke":
            data = strict_json(args.file.read_bytes())
            validate_smoke(data, Workload.load(args.tabs), args.variant, args.revision)
            returns = [(r["id"], r["cycle"]) for r in data["results"] if r["deactivated"]]
            print(json.dumps({"kind": "functional-replay", "variant": args.variant, "tabs": args.tabs,
                              "build": data["info"]["build"], "attempts": len(data["results"]),
                              "deactivated_returns": returns}))
            return 0
        if args.command == "plan":
            w = Workload.load(SUITES[args.suite][0])
            print(json.dumps({"order": list(order(args.suite)), "controls": w.controls(),
                              "schedule": [[c, t["id"], t["role"], at] for c, t, at in w.schedule()]},
                             indent=2))
            return 0
        if args.command == "report":
            report = replay(args.folder)
            print(json.dumps(report, indent=2) if args.json else markdown(report))
            status = report["status"]
        else:
            with exclusive():
                if args.command == "probe":
                    probe()
                    return 0
                if args.command == "smoke":
                    smoke(args)
                    return 0
                status = live(args)
        return 0 if status in {"pass", "descriptive"} else 1
    except (Exception, KeyboardInterrupt) as exc:
        print(f"Benchmark unavailable or invalid. {exc or type(exc).__name__}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
