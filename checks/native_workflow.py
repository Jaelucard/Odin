"""Full product window with a private synthetic site and app-owned test profile."""
import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time

from bench.__main__ import exclusive
from bench.drivers import Odin, Pipe
from bench.protocol import Workload, require
from .native_window import Window, check_fault, site, until


@contextmanager
def product(executable, revision, root, origin, resume, record, *, unclassified=False):
    command = [str(executable.resolve()), "--workflow-origin", origin,
               "--profile-dir", str(root / "profile"), "--window", "full", "--policy", "off"]
    if resume:
        command.append("--resume-workflow")
    if unclassified:
        command.append("--unclassified-pages")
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


def exercise(win, refuse, *, disconnect=False):
    draft = win.open("t01")
    win.enter("t01", "draft", "unsaved")
    win.open("t04")
    win.enter("t04", "query", "a")
    win.op("split", id="t01")
    win.select("t01")
    split = snapshot(win, "split", lambda w: w["split"] and w["current"] == "t01")
    require(all(p["mounted"] and p["visible"] for p in split["pages"]), "both panes must be visible")
    require([p["id"] for p in split["pages"] if p["focused"]] == ["t01"], "wrong pane has focus")
    require(split["stripTitle"].startswith(pages(split)["t01"]["title"] + " + "),
            "tab strip does not lead with the active right pane")
    win.value("t01", "draft", "unsaved")
    require(win.op("get-intent", id="t01") is False, "typed page still eligible for an ordinary restart")
    win.frame("t01", workspace=True)
    win.op("shortcut", id="t01", text="address")
    snapshot(win, "address-selected", lambda w: w["editingAddress"] and w["address"] == win.origin + "/page/t01")
    win.op("shortcut", id="t01", text="cancel")
    snapshot(win, "draft-refocused", lambda w: not w["editingAddress"] and pages(w)["t01"]["focused"])
    win.op("shortcut", id="t01", text="pane")
    peer = snapshot(win, "peer-focus", lambda w: w["current"] == "t04" and pages(w)["t04"]["focused"] and
                    w["address"] == win.origin + "/page/t04")
    require(peer["stripTitle"].startswith(pages(peer)["t04"]["title"] + " + "),
            "tab strip did not follow focus to the left pane")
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
        check_fault(pages(failed)[attempt]["failure"], disconnect)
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


def failed_restart(win, *, disconnect=False):
    def failed(w):
        index = pages(w)
        return (w["current"] == "t24" and index["t24"]["load"] == "Failed" and
                bool(index["t24"]["failure"]) and index["t21"]["load"] == "Loaded")

    fault = "disconnect" if disconnect else "503"
    initial = snapshot(win, "restart-" + fault, failed)
    selected = pages(initial)["t24"]
    check_fault(selected["failure"], disconnect)
    require(selected["url"] == win.origin + "/page/t24", "fallback replaced the saved address")
    require(pages(initial)["t20"]["load"] == "Unloaded", "failed restart woke a deferred tab")
    require(len(initial["links"]) == 1, "failed restart changed the library")
    win.op("restart-retry", id="t24")
    retry = snapshot(win, "restart-retry-" + fault, lambda w:
                     failed(w) and pages(w)["t24"]["generation"] == selected["generation"] + 1)
    check_fault(pages(retry)["t24"]["failure"], disconnect)
    require(pages(retry)["t24"]["url"] == selected["url"], "Retry replaced the saved address")
    return pages(retry)["t24"]["generation"]


def resumed(win, last_attempt):
    ws = snapshot(win, "resumed", lambda w: w["current"] == "t24" and
                  all(pages(w)[tab]["load"] == "Loaded" for tab in ("t21", "t24")))
    index = pages(ws)
    require(index["t24"]["generation"] == last_attempt + 1, "a failed reservation was reused or lost")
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
    win.op("shortcut", id="t24", text="overview")
    snapshot(win, "overview-shown", lambda w: w["switcher"])
    require(sorted(win.op("inventory"), key=lambda r: r["id"]) == sorted(inventory, key=lambda r: r["id"]),
            "opening overview woke or replaced a tab")
    win.op("shortcut", id="t24", text="cancel")
    snapshot(win, "overview-closed", lambda w: not w["switcher"] and pages(w)["t24"]["focused"])
    win.select("t20", reloaded=True)
    win.ready("t20")
    snapshot(win, "first-activation")
    # Drive the actual AppKit field editor and menu shortcuts, without the
    # command that creates a prepared fixture tab in the benchmark harness.
    new_id = win.op("shortcut", id="t20", text="new-tab")
    require(new_id not in index, "new tab reused an identity")
    snapshot(win, "new-tab", lambda w: w["current"] == new_id and w["editingAddress"])
    require(win.op("enter-address", id="t23") == new_id, "address submission changed tabs")
    url = win.origin + "/page/t23"
    snapshot(win, "address-opened", lambda w: w["current"] == new_id and w["address"] == url and
             pages(w).get(new_id, {}).get("load") == "Loaded" and pages(w)[new_id]["focused"])
    result = json.loads(win.op("eval", id=new_id, script="JSON.stringify(window.odin.read())"))
    require(result["id"] == "t23" and not result["fault"], "field editor did not reach t23")
    require(win.op("get-intent", id=new_id) is True, "typed address lacked an observed GET")
    win.op("shortcut", id=new_id, text="bookmark")
    snapshot(win, "bookmark-added", lambda w: len(w["links"]) == 2 and any(l["url"] == url for l in w["links"]))
    win.op("shortcut", id=new_id, text="bookmark")
    snapshot(win, "bookmark-removed", lambda w: w["links"] == ws["links"])
    win.op("shortcut", id=new_id, text="close-tab")
    snapshot(win, "tab-closed", lambda w: new_id not in pages(w))
    require(new_id not in {row["id"] for row in win.op("inventory")}, "closed tab retained a renderer")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--odin", type=Path, required=True)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--disconnect", action="store_true", help="drop each failed request before HTTP")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    tasks = {task["id"]: task for task in Workload.load(24).tasks}
    restart_fault = threading.Event()
    with (exclusive(), site(restart_fault=restart_fault, disconnect=args.disconnect) as (origin, refuse),
          tempfile.TemporaryDirectory(prefix="odin-workflow-") as temp):
        args.out.mkdir(parents=True, exist_ok=False)
        with (args.out / "workflow.jsonl").open("x", encoding="utf-8") as stream:
            def record(step, data):
                print(json.dumps(dict(kind="untimed-workflow", revision=args.revision, step=step, value=data),
                                 allow_nan=False, separators=(",", ":")), file=stream, flush=True)
            try:
                for stage in ("initial", "offline", "recovered"):
                    if stage == "offline":
                        restart_fault.set()
                    else:
                        restart_fault.clear()
                    with product(args.odin, args.revision, Path(temp), origin, stage != "initial", record) as driver:
                        win = Window(driver, tasks, origin, record, args.out)
                        if stage == "initial":
                            exercise(win, refuse, disconnect=args.disconnect)
                        elif stage == "offline":
                            last_attempt = failed_restart(win, disconnect=args.disconnect)
                        else:
                            resumed(win, last_attempt)
                record("passed", True)
                print("PASS live split, shortcuts, protected draft, Visit Later retry, offline restart, overview and lazy activation")
            except Exception as error:
                record("failure", f"{type(error).__name__}: {error}")
                raise


if __name__ == "__main__":
    main()
