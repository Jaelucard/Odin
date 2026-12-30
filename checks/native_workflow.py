"""Full product window with a private synthetic site and app-owned test profile."""
import argparse
from contextlib import contextmanager
import json
from pathlib import Path
import threading
import time

from bench.__main__ import exclusive
from bench.temporary import owned_directory
from bench.drivers import launch_command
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
    with launch_command(command, "full-off", False, root, quit_timeout=10, exit_timeout=12) as (pid, driver):
        info = driver.info(time.monotonic() + 30)
        require(info["build"] == revision, "wrong app revision")
        record("relaunch" if resume else "launch", {**info, "pid": pid})
        yield driver
    record("quit", True)


def snapshot(win, name, accept=lambda workspace: True):
    workspace = until(lambda: win.op("workspace"), accept, name, seconds=15)
    win.record(name, workspace)
    return workspace


def pages(workspace):
    return {tab["id"]: tab for tab in workspace["pages"]}


def session_contains(profile, tab, generation, url):
    file = profile / "recovery" / "odin-74657374.json"
    if not file.is_file():
        return False
    saved = json.loads(file.read_text(encoding="utf-8"))["session"]["pages"]
    found = [page["record"] for page in saved if page["record"]["key"] == {"profile": "test", "tab": tab}]
    return len(found) == 1 and found[0]["generation"] == generation and found[0]["url"] == url


def retry_with_duplicate(win, refuse, profile):
    win.open("t19")
    win.op("library-save", id="t19")
    saved = snapshot(win, "duplicate-saved", lambda w: len(w["links"]) == 1 and not w["pages"])
    entry = saved["links"][0]
    refuse.set()
    try:
        attempt = win.op("library-open", id=entry["id"])
        failed = snapshot(win, "duplicate-refused", lambda w: bool(pages(w)[attempt]["failure"]))
        check_fault(pages(failed)[attempt]["failure"], False)
    finally:
        refuse.clear()
    other = win.op("shortcut", id=attempt, text="new-tab")
    snapshot(win, "duplicate-address", lambda w: w["current"] == other and w["editingAddress"])
    require(win.op("enter-address", id="t19") == other, "failed page intercepted a new address")
    opened = snapshot(win, "duplicate-opened", lambda w: pages(w).get(other, {}).get("load") == "Loaded")
    require(opened["links"] == [entry] and set(pages(opened)) == {attempt, other},
            "an independent visit consumed the link or replaced the failed page")
    win.tasks[other] = {"id": other}
    original = win.read(other)
    require(win.op("library-open", id=entry["id"]) == attempt, "the ready copy hid the failed attempt")
    require(win.op("library-retry", id=attempt) == attempt, "retry abandoned the failed attempt")
    done = snapshot(win, "duplicate-verified", lambda w: pages(w)[attempt]["load"] == "Loaded")
    page = pages(done)[attempt]
    require(done["current"] == attempt and set(pages(done)) == {attempt, other} and
            not page["failure"] and not done["links"], "the independent visit blocked the verified retry")
    require(page["generation"] == pages(failed)[attempt]["generation"] + 1 and
            session_contains(profile, attempt, page["generation"], entry["url"]), "wrong retry on disk")
    result = json.loads(win.op("eval", id=attempt, script="JSON.stringify(window.odin.read())"))
    require(result["id"] == original["id"] == "t19" and not result["fault"] and
            result["document"] != original["document"], "retry selected the pre-existing document")
    win.select(other)
    require(win.read(other)["document"] == original["document"], "retry replaced the independent visit")


def checkpoint_fault(win, profile):
    win.open("t19")
    win.op("library-save", id="t19")
    archived = snapshot(win, "fault-archived", lambda w: "t19" not in pages(w) and len(w["links"]) == 1)
    require(not archived["pages"] and archived["editingAddress"] and not archived["address"],
            "archiving the last page did not focus the empty address field")
    entry = archived["links"][0]
    library = profile / "library-v1.json"
    before = library.read_bytes()
    stage = profile / "recovery" / "odin-74657374.next"
    stage.mkdir()
    try:
        tab = win.op("library-open", id=entry["id"])
        shown = snapshot(win, "fault-reopened", lambda w: pages(w)[tab]["load"] == "Loaded")
        generation = pages(shown)[tab]["generation"]
        live = json.loads(win.op("eval", id=tab, script="JSON.stringify(window.odin.read())"))
        require(live["id"] == "t19" and not live["fault"], "expected a verified reopen during storage failure")
        require(not session_contains(profile, tab, generation, entry["url"]), "fixture failed to block the session write")
        require(bool(pages(shown)[tab]["failure"]), "the failed session save did not warn about the unconfirmed reopen")
        require(entry in shown["links"] and library.read_bytes() == before,
                "failed checkpoint lost the only saved link")
    finally:
        stage.rmdir()
    until(lambda: session_contains(profile, tab, generation, entry["url"]), bool,
          "session checkpoint retry after storage recovery", seconds=15)
    recovered = snapshot(win, "checkpoint-reconciled", lambda w: not pages(w)[tab]["failure"])
    page = pages(recovered)[tab]
    require(recovered["current"] == tab and page["generation"] == generation and page["load"] == "Loaded",
            "recovering the session save replaced the reopened page")
    require(entry in recovered["links"] and library.read_bytes() == before,
            "recovering the session save consumed the retained link")
    after = json.loads(win.op("eval", id=tab, script="JSON.stringify(window.odin.read())"))
    require(after["id"] == "t19" and after["document"] == live["document"] and not after["fault"],
            "recovering the session save navigated the live document")
    win.record("checkpoint-recovered", True)


def exercise(win, refuse, profile, *, disconnect=False):
    draft = win.open("t01")
    win.enter("t01", "draft", "unsaved")
    win.open("t04")
    win.enter("t04", "query", "a")
    win.op("split", id="t01")
    win.select("t01")
    split = snapshot(win, "split", lambda w: w["split"] and w["current"] == "t01")
    require(set(pages(split)) == {"t01", "t04"} and all(p["mounted"] and p["visible"] for p in split["pages"]),
            "both panes must be visible")
    require([p["id"] for p in split["pages"] if p["focused"]] == ["t01"], "wrong pane has focus")
    require(split["stripTitle"].startswith(pages(split)["t01"]["title"] + " + "),
            "tab strip does not lead with the active right pane")
    win.value("t01", "draft", "unsaved")
    require(win.op("get-intent", id="t01") is False, "typed page still eligible for an ordinary restart")
    win.frame("t01", workspace=True, panes=("t04", "t01"))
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
        rejected = pages(failed)[attempt]
        check_fault(rejected["failure"], disconnect)
        require(rejected["load"] == "Failed" and not rejected["mounted"] and not rejected["possibleEdits"],
                "expected a failed load without a live draft")
    finally:
        refuse.clear()
    retry = win.op("library-retry", id=attempt)
    ok = snapshot(win, "confirmed-content", lambda w:
                  pages(w)[retry]["load"] == "Loaded" and entry not in w["links"])
    require(ok["current"] == retry and retry != "t19", "saved entry targeted another page")
    require(set(pages(ok)) == set(pages(failed)) and retry == attempt,
            "retrying a failed saved page left a duplicate or replaced another tab")
    require(pages(ok)[retry]["generation"] == rejected["generation"] + 1,
            "retry did not reserve a fresh navigation generation")
    require(session_contains(profile, retry, pages(ok)[retry]["generation"], entry["url"]),
            "saved link consumed before the reopened page was durable")
    win.record("reopened-page-on-disk", True)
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
    return retry, pages(ok)[retry]["generation"]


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


def resumed(win, last_attempt, reopened):
    ws = snapshot(win, "resumed", lambda w: w["current"] == "t24" and
                  all(pages(w)[tab]["load"] == "Loaded" for tab in ("t21", "t24")))
    index = pages(ws)
    require(index["t24"]["generation"] == last_attempt + 1, "a failed reservation was reused or lost")
    require(set(p["id"] for p in ws["pages"] if p["load"] == "Loaded") == {"t21", "t24"},
            "a deferred tab was loaded on restart")
    require(index["t20"]["load"] == "Unloaded" and index["t20"]["keep"] == "keep_loaded",
            "Keep loaded should resume only on selection")
    require(index["t01"]["load"] == "Failed" and index["t01"]["failure"], "unverified page replayed")
    recovered = [(p["id"], p["generation"], p["load"]) for p in ws["pages"] if p["url"] == win.origin + "/page/t19"]
    require(recovered == [(*reopened, "Unloaded")],
            "restart lost the recovered page, opened it early or revived a failed attempt")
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
    win.select("t20")
    win.op("split", id="t24")
    win.select("t24")
    pair = {"t20", "t24"}
    linked = snapshot(win, "split-before-close", lambda w: w["split"] and w["current"] == "t24")
    require(all(not pages(linked)[key]["possibleEdits"] for key in pair), "unexpected edits on paired pages")
    win.op("shortcut", id="t24", text="close-tab")
    closed = snapshot(win, "split-tab-closed", lambda w: pair.isdisjoint(pages(w)))
    require(set(pages(closed)) == set(pages(linked)) - pair, "split close affected unrelated pages")
    require(pair.isdisjoint(row["id"] for row in win.op("inventory")), "split close left an active renderer")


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
          owned_directory(prefix="odin-workflow-") as temp):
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
                            reopened = exercise(win, refuse, Path(temp) / "profile", disconnect=args.disconnect)
                        elif stage == "offline":
                            last_attempt = failed_restart(win, disconnect=args.disconnect)
                        else:
                            resumed(win, last_attempt, reopened)
                if not args.disconnect:
                    failure_root = Path(temp) / "checkpoint"
                    failure_root.mkdir()
                    with product(args.odin, args.revision, failure_root, origin, False, record) as driver:
                        checkpoint_fault(Window(driver, tasks, origin, record, args.out), failure_root / "profile")
                    duplicate = Path(temp) / "duplicate"
                    duplicate.mkdir()
                    with product(args.odin, args.revision, duplicate, origin, False, record) as driver:
                        win = Window(driver, tasks.copy(), origin, record, args.out)
                        retry_with_duplicate(win, refuse, duplicate / "profile")
                record("passed", True)
                print("PASS live split, shortcuts, protected draft, Visit Later retry, offline restart, overview and lazy activation")
            except Exception as error:
                record("failure", f"{type(error).__name__}: {error}")
                raise


if __name__ == "__main__":
    main()
