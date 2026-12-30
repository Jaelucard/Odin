import argparse
import ctypes as c
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time

from bench import platform
from bench.temporary import owned_directory
from .servo_api import Event, engine


ORIGINAL = "c6698196407e042e6402fabfc49ee08c72c849980d7b8b75c5477a89c030ebce"
STEPS = ("ready", "act", "verify", "back", "backVerify")
READS = ("ready", "verify", "backVerify")
STALE = ("Document changed during JavaScript evaluation", "Document is not ready for JavaScript",
         "Document is not ready for inspection")
SELECTORS = {
    "bbc": (
        """links('a[href*="/news/articles/"]')""",
        """all('a[href*="/news/articles/"]').map(a=>a.querySelector('h2,h3,[data-testid="card-headline"]'))"""
        """.filter(e=>shown(e)&&txt(e).length>=10)""",
    ),
    "reddit": (
        """links('a[href*="/comments/"]',18)""",
        """links('a[slot="full-post-link"][href*="/comments/"]',18)"""
        """.filter((a,i,x)=>x.findIndex(b=>b.pathname===a.pathname)===i)""",
    ),
    "ikea": (
        'all("[class*=price]").length>5',
        r'''all("[class*=price]").length>5&&(()=>{
            for(let card=node.parentElement;card;card=card.parentElement){
                if(card.querySelectorAll("a.plp-product__image-link img:not([class*=alt])").length!==1)break;
                const price=card.querySelector(".plp-grid-product-card__price-wrapper");
                if(shown(price)&&/\$\s*\d/.test(price.innerText))return true;
            }
            return false;
        })()''',
    ),
}


def tasks(version):
    raw = Path(__file__).with_suffix("").joinpath("original.json").read_bytes()
    if hashlib.sha256(raw).hexdigest() != ORIGINAL:
        raise ValueError("Original public task manifest changed")
    cases = {case["id"]: case for case in json.loads(raw)}
    if version == "corrected":
        for key, (old, new) in SELECTORS.items():
            scripts = cases[key]["scripts"]
            for step in STEPS:
                if scripts[step].count(old) != 1:
                    raise ValueError(f"Unexpected {key} task selector")
                scripts[step] = scripts[step].replace(old, new)
        for case in cases.values():
            scripts = case["scripts"]
            scripts["ready"] = scripts["ready"].replace(
                "result={status,",
                'result={challenge:/prove your humanity|verify (?:that )?you are human|human verification/i'
                '.test(document.title),status,')
    return cases


def denied(row, status):
    if status == 403:
        row.update(status=403, outcome="access denied")
        return True
    return False


def pump(runtime, page):
    event = Event()
    runtime.tick()
    while runtime.lib.odin_poll(page, c.byref(event)):
        if event.kind == 3:
            raise RuntimeError((event.detail or b"").decode(errors="replace"))


def wait_for_load(runtime, page, task, start, row, corrected, allow_early):
    lib = runtime.lib
    while time.monotonic() - start < 30:
        pump(runtime, page)
        spent = time.monotonic() - start
        if corrected and spent >= 30:
            break
        elapsed = round(spent * 1000)
        if "input_ms" not in row and lib.odin_interactive(page):
            row["input_ms"] = elapsed
            if not lib.odin_ready(page):
                row["wheel_accepted"] = bool(lib.odin_pointer(page, 5, 460, 400, 0, 0, 360, 0))
        if lib.odin_ready(page):
            row.update(load="complete", complete_ms=elapsed,
                       passive=bool(lib.odin_read_identity(page, task["url"].encode())))
            return
        if allow_early and elapsed >= 3000 and lib.odin_interactive(page):
            row["task_started_early"] = True
            return
        time.sleep(.01)
    row["load"] = "timeout"


def run_steps(evaluate, row, corrected):
    early = row.get("task_started_early", False)
    for step in STEPS:
        row["stage"] = step
        budget = 8 if corrected and step == "ready" and row["case"] in ("reddit", "weather") else 3
        deadline = time.monotonic() + budget
        while True:
            left = deadline - time.monotonic()
            if corrected and left <= 0:
                row["outcome"] = "task timeout"
                return
            try:
                data = evaluate(step, left if corrected else 8)
            except TimeoutError:
                row["outcome"] = "task timeout"
                return
            except RuntimeError as error:
                if not corrected or str(error) not in STALE or step not in READS:
                    raise
                row["read_retries"] = row.get("read_retries", 0) + 1
                time.sleep(.05)
                continue
            row["status"] = data.get("status")
            if denied(row, row["status"]):
                return
            if data.get("challenge") is True:
                row["outcome"] = "human verification"
                return
            if corrected and time.monotonic() >= deadline:
                row["outcome"] = "task timeout"
                return
            failed = [k for k in ("visible", "complete", "destination", "matched", "ok")
                      if data.get(k) is not True]
            if early and data.get("interactive") is True and "complete" in failed:
                failed.remove("complete")
            if step == "ready":
                row["destination"] = data.get("destination") is True
            if row["status"] == 200 and not failed:
                row.pop("failed_checks", None)
                break
            row["failed_checks"] = failed
            if step not in READS:
                row["outcome"] = "action failed"
                return
            if time.monotonic() >= deadline:
                row["outcome"] = "task timeout"
                return
            time.sleep(.05)
    row.update(stage="verified", outcome="passed")


def check(runtime, task, row, corrected):
    lib = runtime.lib
    lib.odin_interactive.argtypes = [c.c_void_p]
    lib.odin_interactive.restype = c.c_bool
    lib.odin_read_identity.argtypes = [c.c_void_p, c.c_char_p]
    lib.odin_read_identity.restype = c.c_uint64
    start = time.monotonic()
    page = runtime.must(lib.odin_open(runtime.raw, 1, task["url"].encode(), False, 1280, 720, 1))
    runtime.handles.add(page)
    runtime.show(page)
    row.update(stage="navigation", load="pending")
    wait_for_load(runtime, page, task, start, row, corrected, task["id"] == "weather" and corrected)
    if row["load"] == "timeout":
        row["outcome"] = "load timeout"
        return

    movement = {}
    early = row.get("task_started_early", False)
    available = lib.odin_interactive if early else lib.odin_ready

    def evaluate(step, timeout):
        if corrected and step in READS and not available(page):
            deadline = time.monotonic() + timeout
            while not available(page):
                pump(runtime, page)
                timeout = deadline - time.monotonic()
                if timeout <= 0:
                    raise TimeoutError("replacement document")
                if not available(page):
                    time.sleep(.005)
        if early:
            from . import forecast
            return forecast.evaluate(runtime, page, step, timeout, movement)
        return runtime.evaluate(page, task["scripts"][step], timeout=timeout)

    run_steps(evaluate, row, corrected)
    row["task_ms"] = round((time.monotonic() - start) * 1000)
    row["exceptions"] = lib.odin_script_errors(page)
    if row["load"] == "pending":
        try:
            wait_for_load(runtime, page, task, start, row, corrected, False)
        except RuntimeError as error:
            row["load"] = "failed"
            status = re.fullmatch(r"HTTP (\d{3})", str(error))
            if status:
                row["load_status"] = int(status[1])


def worker(path, version, name):
    row = {"case": name, "stage": "startup"}
    try:
        with engine(path) as runtime:
            check(runtime, tasks(version)[name], row, version == "corrected")
    except Exception as error:
        if row.get("load") == "pending":
            row["load"] = "failed"
        status = re.fullmatch(r"HTTP (\d{3})", str(error))
        if status:
            row["status"] = int(status[1])
            if not denied(row, row["status"]):
                row["outcome"] = "HTTP error"
        elif str(error) in STALE:
            row["outcome"] = "document changed"
        else:
            row.update(outcome="error", error=type(error).__name__)
    print(json.dumps(row), flush=True)


def isolated(path, version, name):
    with owned_directory(prefix="odin-public-") as root:
        env = dict(os.environ, HOME=root, USERPROFILE=root, LOCALAPPDATA=root, APPDATA=root,
                   TMP=root, TEMP=root, TMPDIR=root, GST_REGISTRY_1_0=os.path.join(root, "gst.db"))
        cmd = [sys.executable, "-B", "-c", "import sys;from checks.public_sites import worker;worker(*sys.argv[1:])",
               str(path), version, name]
        try:
            proc = subprocess.run(cmd, env=env, capture_output=True, timeout=65)
            if proc.returncode:
                return dict(case=name, outcome="process error", exit=proc.returncode)
            return json.loads(proc.stdout.splitlines()[-1])
        except (subprocess.TimeoutExpired, IndexError, ValueError) as error:
            return dict(case=name, outcome="process error", error=type(error).__name__)


def main():
    parser = argparse.ArgumentParser(description="Run public browsing tasks with disposable profiles.")
    parser.add_argument("engine", type=Path)
    parser.add_argument("--version", choices=("original", "corrected"), required=True)
    parser.add_argument("--cases", nargs="+")
    args = parser.parse_args()
    cases = tasks(args.version)
    names = args.cases or list(cases)
    if len(set(names)) != len(names) or not set(names) <= cases.keys():
        parser.error("Use unique case names from " + ", ".join(cases))
    path = args.engine.resolve(strict=True)
    with path.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    manifest = (json.dumps(list(cases.values()), separators=(",", ":")) + "\n").encode()
    with platform.exclusive():
        print(json.dumps(dict(version=args.version, original=ORIGINAL,
                              manifest=hashlib.sha256(manifest).hexdigest(), engine=digest, cases=names)), flush=True)
        results = []
        for name in names:
            row = isolated(path, args.version, name)
            print(json.dumps(row), flush=True)
            results.append(row)
    passed = sum(row["outcome"] == "passed" for row in results)
    complete = sum(row.get("load") == "complete" for row in results)
    print(json.dumps(dict(passed=passed, complete=complete, total=len(results))), flush=True)
    return int(passed != len(results))


if __name__ == "__main__":
    sys.exit(main())
