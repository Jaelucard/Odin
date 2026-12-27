"""Full product window with a private synthetic site and app-owned test profile."""
import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

from bench.__main__ import exclusive
from bench.drivers import Odin, Pipe
from bench.protocol import Workload, require
from .native_window import Window, site, until


@contextmanager
def product(executable, revision, root, origin, resume, record):
    command = [str(executable.resolve()), "--workflow-origin", origin,
               "--profile-dir", str(root / "profile"), "--window", "full", "--policy", "off"]
    if resume:
        command.append("--resume-workflow")
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0,
                          start_new_session=True, env={**os.environ, "TMPDIR": str(root)}) as process:
        try:
            driver = Odin(Pipe(process, b"\n"), "full-off")
            info = driver.info(time.monotonic() + 30)
            require(info["build"] == revision, "wrong app revision")
            record("relaunch" if resume else "launch", {**info, "pid": process.pid})
            yield driver
            driver.quit(time.monotonic() + 10)
            require(process.wait(timeout=12) == 0, "app did not exit cleanly")
            record("quit", True)
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=5)


def snapshot(win, name, accept=lambda workspace: True):
    workspace = until(lambda: win.op("workspace"), accept, name, seconds=15)
    win.record(name, workspace)
    return workspace


def pages(workspace):
    return {tab["id"]: tab for tab in workspace["pages"]}


def exercise(win, refuse):
    draft = win.open("t01")
    win.enter("t01", "draft", "unsaved")
    win.open("t04")
    win.enter("t04", "query", "a")
    win.op("split", id="t01")
    win.select("t01")
    split = snapshot(win, "split", lambda w: w["split"] and w["current"] == "t01")
    require(all(p["mounted"] and p["visible"] for p in split["pages"]), "both panes must be visible")
    require([p["id"] for p in split["pages"] if p["focused"]] == ["t01"], "wrong pane has focus")
    win.value("t01", "draft", "unsaved")
    win.select("t04")
    win.value("t04", "query", "a")
    win.op("resize", width=650, height=560)
    snapshot(win, "collapsed", lambda w: w["split"] and w["current"] == "t04" and
             [p["id"] for p in w["pages"] if p["visible"]] == ["t04"])
    win.op("resize", width=1280, height=800)
    snapshot(win, "both-panes", lambda w: all(p["visible"] for p in w["pages"]))
    win.op("unlink")
    win.select("t01")
    win.op("library-save", id="t01")
    saved = snapshot(win, "saved-draft-link")
    require(pages(saved)["t01"]["possibleEdits"], "real typing did not protect the draft")
    require("t01" in pages(saved) and len(saved["links"]) == 1, "protected tab closed or link lost")
    win.op("library-open", id=saved["links"][0]["id"])
    require(win.value("t01", "draft", "unsaved")["document"] == draft["document"], "draft replaced")

    previous = win.open("t19")
    win.op("library-save", id="t19")
    archived = snapshot(win, "archived")
    require("t19" not in pages(archived), "verified archive did not release its source")
    entry = next(link for link in archived["links"] if link["url"].endswith("/page/t19"))
    refuse.set()
    try:
        attempt = win.op("library-open", id=entry["id"])
        failed = snapshot(win, "unconfirmed-content", lambda w: bool(pages(w)[attempt]["failure"]))
        require(entry in failed["links"], "failed reopen lost saved entry")
    finally:
        refuse.clear()
    retry = win.op("library-retry", id=attempt)
    ok = snapshot(win, "confirmed-content", lambda w:
                  pages(w)[retry]["load"] == "Loaded" and entry not in w["links"])
    require(ok["current"] == retry and retry != "t19", "saved entry targeted another page")
    result = win.op("eval", id=retry, script="JSON.stringify(window.odin.read())")
    live = json.loads(result)
    win.record("real-retry-document", live)
    require(live["id"] == "t19" and live["document"] != previous["document"] and not live["fault"],
            "wrong result after retry")
    win.select("t01")
    win.value("t01", "draft", "unsaved")
    win.open("t20")
    win.op("keep", id="t20", text="keep_loaded")
    win.open("t21")
    win.op("keep", id="t21", text="keep_running")
    win.open("t24")
    snapshot(win, "before-restart")


def resumed(win):
    ws = snapshot(win, "resumed", lambda w: w["current"] == "t24" and
                  all(pages(w)[tab]["load"] == "Loaded" for tab in ("t21", "t24")))
    index = pages(ws)
    require(set(p["id"] for p in ws["pages"] if p["load"] == "Loaded") == {"t21", "t24"},
            "a deferred tab was loaded on restart")
    require(index["t20"]["load"] == "Unloaded" and index["t20"]["keep"] == "keep_loaded",
            "Keep loaded should resume only on selection")
    require(index["t01"]["load"] == "Failed" and index["t01"]["failure"], "unverified page replayed")
    require(len(ws["links"]) == 1 and ws["links"][0]["url"].endswith("/page/t01"),
            "wrong Visit Later entries after restart")
    inventory = win.op("inventory")
    win.record("resumed-views", inventory)
    require(sorted(r["id"] for r in inventory) == ["t21", "t24"], "unexpected renderer after restart")
    for tab in ("t24", "t21"):
        win.ready(tab)
    win.select("t20", reloaded=True)
    win.ready("t20")
    snapshot(win, "first-activation")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--odin", type=Path, required=True)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    tasks = {task["id"]: task for task in Workload.load(24).tasks}
    with exclusive(), site() as (origin, refuse), tempfile.TemporaryDirectory(prefix="odin-workflow-") as temp:
        args.out.mkdir(parents=True, exist_ok=False)
        with (args.out / "workflow.jsonl").open("x", encoding="utf-8") as stream:
            def record(step, data):
                print(json.dumps(dict(kind="untimed-workflow", revision=args.revision, step=step, value=data),
                                 allow_nan=False, separators=(",", ":")), file=stream, flush=True)
            try:
                for resume in (False, True):
                    with product(args.odin, args.revision, Path(temp), origin, resume, record) as driver:
                        win = Window(driver, tasks, origin, record, args.out)
                        if resume:
                            resumed(win)
                        else:
                            exercise(win, refuse)
                record("passed", True)
                print("PASS live split, protected draft, Visit Later retry, restart and lazy activation")
            except Exception as error:
                record("failure", f"{type(error).__name__}: {error}")
                raise


if __name__ == "__main__":
    main()
