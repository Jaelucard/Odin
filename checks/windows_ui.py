import argparse
import ctypes as c
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import subprocess
import time

from bench.__main__ import exclusive
from bench.drivers import arguments, launch, launch_command
from bench.protocol import Workload, require
from bench.temporary import owned_directory
from checks.native_window import site, until
from workload.driver import expression


class Desktop:
    def __init__(self, process):
        self.process = process
        self.user = u = c.WinDLL("user32", use_last_error=True)
        u.FindWindowExW.argtypes = [w.HWND, w.HWND, w.LPCWSTR, w.LPCWSTR]
        u.FindWindowExW.restype = w.HWND
        u.GetWindowThreadProcessId.argtypes = [w.HWND, c.POINTER(w.DWORD)]
        u.GetDlgItem.argtypes, u.GetDlgItem.restype = [w.HWND, c.c_int], w.HWND
        u.SendMessageTimeoutW.argtypes = [
            w.HWND, w.UINT, w.WPARAM, w.LPARAM, w.UINT, w.UINT, c.POINTER(c.c_size_t),
        ]
        u.SendMessageTimeoutW.restype = w.LPARAM
        u.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
        u.SetWindowPos.argtypes = [w.HWND, w.HWND, c.c_int, c.c_int, c.c_int, c.c_int, w.UINT]
        u.SetWindowPos.restype = w.BOOL
        self.window = until(self.find, bool, "Odin window", seconds=30)

    def find(self):
        require(self.process.poll() is None, "browser exited before opening its window")
        handle = None
        while handle := self.user.FindWindowExW(None, handle, "OdinNativeWindow", None):
            if self.owns(handle):
                return handle

    def owns(self, handle):
        owner = w.DWORD()
        self.user.GetWindowThreadProcessId(handle, c.byref(owner))
        return self.process.poll() is None and owner.value == self.process.pid

    def handle(self, control):
        handle = self.user.GetDlgItem(self.window, control) if control else self.window
        require(handle and self.owns(handle), f"missing owned control {control}")
        return handle

    def send(self, control, message, wp=0, lp=0):
        result = c.c_size_t()
        if not self.user.SendMessageTimeoutW(self.handle(control), message, wp, lp, 2, 3000, c.byref(result)):
            raise c.WinError(c.get_last_error())
        return result.value

    def post(self, control, message, wp=0, lp=0):
        if not self.user.PostMessageW(self.handle(control), message, wp, lp):
            raise c.WinError(c.get_last_error())

    def text(self, control):
        buf = c.create_unicode_buffer(4096)
        self.send(control, 0x000D, len(buf), c.addressof(buf))
        return buf.value

    def wait_text(self, control, expected, seconds=6):
        until(lambda: self.text(control), lambda actual: actual == expected,
              f"control {control} to show {expected!r}", seconds=seconds)

    def address(self, value, key):
        buf = c.create_unicode_buffer(value)
        self.send(4, 0x000C, 0, c.addressof(buf))
        self.post(4, 0x0100, key, 1)
        self.post(4, 0x0101, key, 0xc0000001)

    def tabs(self, count):
        until(lambda: self.send(5, 0x0146), lambda actual: actual == count, "tab count")

    def resize_drag(self, width, height):
        require(self.user.SetWindowPos(self.window, None, 0, 0, width, height, 0x0016),
                "window resize failed")
        self.send(0, 0x0232)

    def drag_outside(self):
        inside = (120 << 16) | 120
        outside = ((-20 & 0xFFFF) << 16) | (-20 & 0xFFFF)
        self.post(0, 0x0201, 1, inside)
        self.post(0, 0x0200, 1, outside)
        self.post(0, 0x0202, 0, outside)


def cli_error(binary):
    result = subprocess.run([binary, "--unknown-option"], capture_output=True, text=True, timeout=10)
    require(result.returncode == 1 and "Odin:" in result.stderr,
            f"unexpected CLI error exit: {result.returncode} {result.stderr!r}")


def stage1b_bench(binary, origin, window):
    tasks = {t["id"]: t for t in Workload.load(24).tasks}
    with launch(binary, window + "-off", False) as (_, driver):
        driver.info(time.monotonic() + 30)
        driver.request("resize", time.monotonic() + 12, width=880, height=640)
        t03 = tasks["t03"]
        driver.open(t03, origin + t03["page"], time.monotonic() + 20)
        driver.select(t03, time.monotonic() + 15)
        view = driver.request("view", time.monotonic() + 12, id="t03")
        css = until(
            lambda: driver.evaluate(t03, "JSON.stringify([innerWidth,innerHeight])",
                                    time.monotonic() + 8)[0],
            lambda v: abs(v[0] - view["width"]) <= 2 and abs(v[1] - view["height"]) <= 2,
            "initial resized viewport",
        )
        require(css[0] < 900 and css[1] < 650, f"stale viewport on first page: {css}")
        frame_before = until(lambda: driver.request("frame", time.monotonic() + 12, id="t03"),
                             lambda v: v["ink"] > 20, "frame before refused back")
        try:
            driver.request("back", time.monotonic() + 12, id="t03")
        except RuntimeError as err:
            require("history" in str(err).lower(), f"unexpected back error: {err}")
        else:
            raise RuntimeError("refused back unexpectedly succeeded")
        frame_after = driver.request("frame", time.monotonic() + 12, id="t03")
        require(frame_after["ink"] > 20 and frame_after["ink"] == frame_before["ink"],
                f"refused back cleared surface: {frame_after['ink']}")
        for bad_x in (-5.0, 5000.0):
            try:
                driver.request("click", time.monotonic() + 12, id="t03", x=bad_x, y=20.0)
            except RuntimeError as err:
                require("outside" in str(err).lower(), f"unexpected click error: {err}")
            else:
                raise RuntimeError("out-of-bounds control click succeeded")

    with owned_directory(prefix="odin-stage1b-") as temp:
        profile = Path(temp) / "profile"
        profile.mkdir()
        args = arguments(binary.resolve(), profile, window + "-on", False)
        with launch_command(args, window + "-on", False, temp) as (_, driver):
            driver.info(time.monotonic() + 30)
            t01, t04, t19 = tasks["t01"], tasks["t04"], tasks["t19"]
            driver.open(t01, origin + t01["page"], time.monotonic() + 20)
            driver.select(t01, time.monotonic() + 15)
            rect = driver.evaluate(
                t01,
                "JSON.stringify((r=>[r.x+r.width/2,r.y+r.height/2])("
                "document.querySelector('#draft').getBoundingClientRect()))",
                time.monotonic() + 8,
            )[0]
            driver.request("click", time.monotonic() + 12, id="t01", x=rect[0], y=rect[1])
            until(lambda: driver.evaluate(t01, "JSON.stringify(document.activeElement.id)",
                                          time.monotonic() + 8)[0],
                  lambda v: v == "draft", "draft focus")
            driver.request("type", time.monotonic() + 12, id="t01", text="preserve")
            draft_doc = until(
                lambda: driver.evaluate(t01, expression(), time.monotonic() + 8)[0],
                lambda v: v.get("draft") == "preserve",
                "draft value",
            )["document"]
            driver.open(t19, origin + t19["page"], time.monotonic() + 20)
            driver.select(t19, time.monotonic() + 15)
            old_t19 = until(
                lambda: driver.evaluate(t19, expression(), time.monotonic() + 8)[0],
                lambda v: v and v.get("document", 0) > 0,
                "t19 ready",
            )["document"]
            driver.open(t04, origin + t04["page"], time.monotonic() + 20)
            driver.select(t01, time.monotonic() + 15)
            chosen = driver.request("pressure", time.monotonic() + 12, level="critical")
            require(chosen == "t19", f"expected t19 unload, got {chosen!r}")
            blocker = profile / "recovery" / "odin-74657374.next"
            blocker.mkdir()
            try:
                try:
                    driver.select(t19, time.monotonic() + 15)
                except RuntimeError:
                    pass
                else:
                    raise RuntimeError("expected start_restore failure")
                inv = {row["id"]: row for row in driver.inventory(time.monotonic() + 12)}
                require(inv["t19"]["load"] == "failed", f"expected failed t19: {inv}")
                require(driver.select(t01, time.monotonic() + 15) is False, "t01 changed")
                require(driver.evaluate(t01, expression(), time.monotonic() + 8)[0]["draft"] == "preserve",
                        "draft lost after restore start failure")
                require(driver.select(t19, time.monotonic() + 15) is False,
                        "failed unloaded t19 not reachable")
                require(driver.select(t04, time.monotonic() + 15) is False, "t04 select failed")
                driver.request("close", time.monotonic() + 12, id="t04")
                require(driver.select(t19, time.monotonic() + 15) is False,
                        "failed unloaded t19 unreachable after neighbor close")
            finally:
                blocker.rmdir()
            retry = driver.request("restore", time.monotonic() + 15, id="t19")
            require(retry["deactivated"] is True, f"expected retry restore: {retry}")
            new_t19 = until(
                lambda: driver.evaluate(t19, expression(), time.monotonic() + 8)[0],
                lambda v: v and v.get("document", 0) > 0 and v["document"] != old_t19,
                "t19 retried document",
            )["document"]
            require(new_t19 != old_t19, "t19 did not reload")
            require(driver.select(t01, time.monotonic() + 15) is False, "t01 reselect failed")
            state = driver.evaluate(t01, expression(), time.monotonic() + 8)[0]
            require(state["draft"] == "preserve" and state["document"] == draft_doc,
                    "draft lost after retry restore")
            blocker.mkdir()
            try:
                try:
                    driver.request("pressure", time.monotonic() + 12, level="critical")
                except RuntimeError:
                    pass
                else:
                    raise RuntimeError("expected pressure fault")
            finally:
                blocker.rmdir()
            latched = driver.request("pressure", time.monotonic() + 12, level="critical")
            require(latched == "", f"pressure latch failed: {latched!r}")
            inv = {row["id"]: row for row in driver.inventory(time.monotonic() + 12)}
            require(inv["t19"]["load"] == "ready" and inv["t01"]["load"] == "ready",
                    f"pages not preserved after pressure fault: {inv}")


def cold_start(binary, window):
    from bench.native_windows import Windows
    from bench.win32 import job_pids

    collector = Windows({"odin": binary})
    start = time.monotonic()
    with launch(binary, window + "-off", False) as (pid, driver):
        info = driver.info(start + 30)
        elapsed = time.monotonic() - start
        require(info["window"] == window and elapsed < 30, "cold start failed")
        members = job_pids(driver.job)
        table = collector.processes()
        missing = sorted(members - table.keys())
        require(pid in members and not missing, f"unaccounted cold-start process: {missing}")
        scanners = sorted(p for p in members if table[p].name.casefold() == "gst-plugin-scanner.exe")
        require(not scanners, f"plugin scanner still active when control became ready: {scanners}")
    return {"revision": info["build"], "seconds_to_info": round(elapsed, 3), "processes": len(members)}


def exercise(binary, origin, window):
    first, second = (origin + "/page/" + key for key in ("t01", "t04"))
    with owned_directory(prefix="odin-ui-temp-") as temp:
        env = dict(os.environ, TEMP=temp, TMP=temp, TMPDIR=temp)
        with subprocess.Popen([binary, "--window", window, "--url", first], env=env) as proc:
            try:
                screen = Desktop(proc)
                screen.wait_text(8, "ready", 30)
                screen.wait_text(4, first)
                screen.tabs(1)
                screen.drag_outside()
                screen.wait_text(8, "ready")
                screen.resize_drag(920, 680)
                screen.send(6, 0x00F5)
                screen.tabs(2)
                screen.wait_text(4, "")
                screen.wait_text(8, "ready")
                screen.address("discard this address", 27)
                screen.wait_text(4, "")
                screen.send(7, 0x00F5)
                screen.tabs(1)
                screen.wait_text(4, first)
                screen.send(6, 0x00F5)
                screen.tabs(2)
                screen.wait_text(8, "ready")
                screen.address(second, 13)
                screen.wait_text(4, second)
                screen.wait_text(8, "ready")
                until(lambda: screen.text(5), lambda title: "Field equipment" in title,
                      "second page title")
                screen.send(5, 0x014E, 0)
                screen.send(0, 0x0111, (1 << 16) | 5, screen.handle(5))
                screen.wait_text(4, first)
                screen.send(7, 0x00F5)
                screen.tabs(1)
                screen.wait_text(4, second)
                screen.post(0, 0x0010)
                require(proc.wait(20) == 0, "browser shutdown failed")
            finally:
                if proc.poll() is None:
                    proc.kill()
        leftovers = sorted(p.name for p in Path(temp).glob("odin-minimal-*"))
        require(not leftovers, f"minimal profile survived exit 0: {leftovers}")


def main():
    cli = argparse.ArgumentParser()
    cli.add_argument("--odin", type=Path, required=True)
    cli.add_argument("--window", choices=("minimal", "full"), default="minimal")
    args = cli.parse_args()
    with exclusive(), site() as (origin, _):
        start = time.monotonic()
        binary = args.odin.resolve(strict=True)
        cli_error(binary)
        cold = cold_start(binary, args.window)
        stage1b_bench(binary, origin, args.window)
        exercise(binary, origin, args.window)
    print(json.dumps({"kind": "untimed-win32-controls", "window": args.window, "passed": True,
                      "cold": cold, "elapsed": round(time.monotonic() - start, 2)}))


if __name__ == "__main__":
    main()
