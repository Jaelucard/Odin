import argparse
from contextlib import contextmanager
import ctypes as c
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import subprocess
import threading
import time

from bench.__main__ import exclusive
from bench.drivers import arguments, launch, launch_command
from bench.protocol import Workload, require
from bench.temporary import owned_directory
from checks.native_window import site, until
from workload.driver import expression


class Desktop:
    def __init__(self, process, ready_control=8):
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
        until(lambda: u.GetDlgItem(self.window, ready_control), lambda hwnd: bool(hwnd) and self.owns(hwnd),
              "native controls created", seconds=12)
        response = c.c_size_t()
        require(u.SendMessageTimeoutW(self.handle(0), 0, 0, 0, 0, 12000, c.byref(response)),
                "window did not enter its message loop")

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


def exercise_locked_cache(binary, origin):
    with owned_directory(prefix="odin-ui-cache-") as temp:
        root = Path(temp).resolve(strict=True)
        env = dict(os.environ, LOCALAPPDATA=temp, USERPROFILE=temp, TEMP=temp, TMP=temp, TMPDIR=temp)
        log = root / "scanner.log"
        command = [binary, "--window", "minimal", "--url", origin + "/page/t01"]
        with log.open("xb") as output, subprocess.Popen(command, env=env, stderr=output) as proc:
            try:
                profile = until(lambda: next(root.glob("odin-minimal-*"), None), bool,
                                "disposable minimal profile")
                require(profile.is_dir() and profile.resolve() == profile, "unexpected minimal profile")
                cache = profile / "appdata" / "local" / "NVIDIA"
                require(cache.resolve().is_relative_to(profile), "unexpected scanner cache location")
                cache.mkdir(parents=True, exist_ok=True)
                with (cache / "held-for-startup.bin").open("xb"):
                    screen = Desktop(proc)
                    screen.wait_text(8, "ready", 30)
                    screen.resize_drag(970, 745)
                    screen.send(6, 0x00F5)
                    screen.tabs(2)
                    screen.wait_text(8, "ready", 15)
                    screen.address(origin + "/page/t04", 13)
                    screen.wait_text(4, origin + "/page/t04", 15)
                    screen.wait_text(8, "ready", 15)
                screen.post(0, 0x0010)
                require(proc.wait(20) == 0, "cleanup failed after releasing the cache lock")
                require(not profile.exists(), "disposable profile survived cache cleanup")
            finally:
                if proc.poll() is None:
                    proc.kill()
        require("Startup scanner cache cleanup deferred" in log.read_text("utf-8", errors="replace"),
                "cache lock did not reach scanner cleanup")


class ThreadInfo(c.Structure):
    _fields_ = [("size", w.DWORD), ("flags", w.DWORD),
                ("active", w.HWND), ("focus", w.HWND), ("capture", w.HWND),
                ("menu", w.HWND), ("move", w.HWND), ("caret", w.HWND), ("bounds", w.RECT)]


class Workspace(Desktop):
    def __init__(self, process):
        super().__init__(process, 176)
        self.user.GetGUIThreadInfo.argtypes = [w.DWORD, c.POINTER(ThreadInfo)]
        self.user.IsIconic.argtypes = [w.HWND]
        self.user.ShowWindow.argtypes = [w.HWND, c.c_int]
        self.user.IsWindowVisible.argtypes = [w.HWND]
        self.user.GetClientRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
        self.user.MapWindowPoints.argtypes = [w.HWND, w.HWND, c.POINTER(w.POINT), w.UINT]
        self.user.SetThreadDpiAwarenessContext.argtypes = [w.HANDLE]
        self.user.SetThreadDpiAwarenessContext.restype = w.HANDLE
        self.visible(143)

    def visible(self, control, visible=True):
        until(lambda: bool(self.user.IsWindowVisible(self.handle(control))), lambda value: value == visible,
              f"control {control} visible={visible}", seconds=12)

    def window_thread(self):
        info = ThreadInfo(size=c.sizeof(ThreadInfo))
        thread = self.user.GetWindowThreadProcessId(self.handle(0), None)
        require(thread and self.user.GetGUIThreadInfo(thread, c.byref(info)), "cannot read test window focus")
        return info

    def wait_focus(self, control):
        target = self.handle(control)
        until(lambda: self.window_thread().focus, lambda hwnd: hwnd == target,
              f"keyboard focus on control {control}")

    def minimize_restore(self, control, *, system_command):
        self.wait_focus(control)

        def value():
            return self.send(163, 0x0188) if control == 163 else self.text(control)

        initial = value()
        for minimized in (True, False):
            if system_command:
                self.post(0, 0x0112, 0xF020 if minimized else 0xF120)
            else:
                self.user.ShowWindow(self.handle(0), 6 if minimized else 9)
            until(lambda: bool(self.user.IsIconic(self.handle(0))), lambda state: state == minimized,
                  f"window minimized={minimized}")
            self.send(0, 0)
            require(value() == initial, f"control {control} changed while minimized={minimized}")
        activation = "native"
        try:
            until(lambda: self.window_thread().active, lambda hwnd: hwnd == self.window,
                  "active restored window", seconds=0.6)
        except TimeoutError:
            activation = "simulated"
            require(value() == initial, f"control {control} changed before activation")
            self.send(0, 0x0006, 1)
        self.wait_focus(control)
        target = self.handle(control)
        deadline = time.monotonic() + 0.3
        while True:
            require(self.window_thread().focus == target, f"control {control} lost focus after restore")
            require(value() == initial, f"control {control} changed after activation")
            if time.monotonic() >= deadline:
                break
            time.sleep(0.025)
        return activation

    def reactivate(self, control):
        self.wait_focus(control)
        self.send(0, 0x0006, 0)
        self.send(0, 0x0008)
        self.send(0, 0x0006, 1)
        self.wait_focus(control)

    def click(self, control):
        self.visible(control)
        self.send(control, 0x00F5)

    def enter(self, control, value, key=None):
        self.visible(control)
        buf = c.create_unicode_buffer(value)
        self.send(control, 0x000C, 0, c.addressof(buf))
        if key is not None:
            self.post(control, 0x0100, key, 1)
            self.post(control, 0x0101, key, 0xc0000001)

    def move_tab(self, source, target):
        previous = self.user.SetThreadDpiAwarenessContext(-4)
        require(previous, "Cannot map tab geometry")
        try:
            rect = w.RECT()
            require(self.user.GetClientRect(self.handle(target), c.byref(rect)), "Missing drop target")
            point = w.POINT(rect.right // 2, rect.bottom // 2)
            self.user.MapWindowPoints(self.handle(target), self.handle(source), c.byref(point), 1)
            finish = (point.y << 16) | (point.x & 0xFFFF)
            self.post(source, 0x0201, 1, (12 << 16) | 20)
            self.post(source, 0x0200, 1, finish)
            self.post(source, 0x0202, 0, finish)
        finally:
            self.user.SetThreadDpiAwarenessContext(previous)

    def items(self, count):
        until(lambda: self.send(163, 0x018B), lambda n: n == count, f"{count} matching items", seconds=8)

    def has_result(self, prefix):
        pattern = c.create_unicode_buffer(prefix)
        until(lambda: self.send(163, 0x018F, -1, c.addressof(pattern)), lambda n: n < 0x7fffffff,
              "matching result for " + prefix)

    def setting(self, row, title, change=False):
        buf = c.create_unicode_buffer(title)
        if change:
            require(self.send(163, 0x0186, row) == row, "Cannot select setting")
            self.click(165)
        until(lambda: self.send(163, 0x01A2, -1, c.addressof(buf)), lambda found: found == row,
              f"setting {title}", seconds=8)

    def panel(self, title):
        self.visible(150)
        self.wait_text(150, title)

    def drag_divider(self):
        previous = self.user.SetThreadDpiAwarenessContext(-4)
        require(previous, "Cannot map pane geometry")
        try:
            def edge():
                rect = w.RECT()
                require(self.user.GetClientRect(self.handle(169), c.byref(rect)), "Missing left heading")
                return rect.right

            before = edge()
            other = w.POINT(0, 100)
            self.user.MapWindowPoints(self.handle(170), self.window, c.byref(other), 1)
            require(other.x > before, "Missing divider gap")
            x = (other.x + before) // 2
            start = (other.y << 16) | x
            finish = (other.y << 16) | (x + 60)
            self.post(0, 0x0201, 1, start)
            self.post(0, 0x0200, 1, finish)
            self.post(0, 0x0202, 0, finish)
            until(edge, lambda width: width >= before + 40, "split divider moved")
        finally:
            self.user.SetThreadDpiAwarenessContext(previous)

    def menu_popup(self):
        handle = None
        while handle := self.user.FindWindowExW(None, handle, "#32768", None):
            if self.owns(handle) and self.user.IsWindowVisible(handle):
                return handle

    def menu_item(self, control, index=0):
        self.post(control, 0x00F5)
        until(self.menu_popup, bool, "Odin options menu")
        for key in [40] * (index + 1) + [13]:
            self.post(0, 0x0100, key, 1)
            self.post(0, 0x0101, key, 0xc0000001)
        until(self.menu_popup, lambda hwnd: not hwnd, "options menu closed")

    def linked_pair(self, first, second):
        self.menu_item(145)
        self.visible(169)
        self.visible(170)
        self.drag_divider()
        self.click(169)
        self.wait_text(143, first)
        self.click(170)
        self.wait_text(143, second)
        self.click(169)
        self.wait_text(143, first)
        self.click(145)
        self.visible(169, False)
        self.visible(170, False)
        self.wait_text(143, first)

    def prompt(self):
        require(self.process.poll() is None, "workspace closed before prompt")
        handle = None
        while handle := self.user.FindWindowExW(None, handle, "#32770", "Odin"):
            if self.owns(handle) and self.user.IsWindowVisible(handle):
                return handle

    def answer(self, button, label_text):
        dialog = until(self.prompt, bool, label_text)
        label = None
        messages = []
        while label := self.user.FindWindowExW(dialog, label, "Static", None):
            require(self.owns(label), "wrong dialog process")
            buf = c.create_unicode_buffer(4096)
            length = c.c_size_t()
            require(self.user.SendMessageTimeoutW(label, 0x000D, len(buf), c.addressof(buf), 2, 3000,
                                                  c.byref(length)), "cannot read deletion prompt")
            messages.append(buf.value)
        control = self.user.GetDlgItem(dialog, button)
        require(control and self.owns(control), "missing dialog button")
        require(self.user.PostMessageW(control, 0x00F5, 0, 0), "cannot answer " + label_text)
        if button != 6:
            until(self.prompt, lambda hwnd: not hwnd, "dismissed " + label_text)
        return messages

    def share_pin(self, url):
        self.menu_item(146, 14)
        self.panel("Edit")
        self.enter(158, "Reading", 13)
        self.visible(150, False)
        self.visible(104)
        until(lambda: self.text(104), lambda title: "Reading" in title, "grouped tab after the dashboard")
        self.menu_item(146, 12)
        self.menu_item(101, 1)
        self.panel("Edit")
        self.enter(158, "Studio", 13)
        self.visible(150, False)
        self.wait_text(101, "Studio")
        self.visible(104)
        self.click(103)
        self.wait_text(101, "Workspace")
        self.wait_text(143, url)

    def cancel_removal(self, title, url):
        point = (15 << 16) | 22
        self.post(163, 0x0201, 1, point)
        self.post(163, 0x0202, 0, point)
        self.reactivate(163)
        self.post(163, 0x0100, 0x2E, 1)
        self.post(163, 0x0101, 0x2E, 0xc0000001)
        messages = self.answer(7, "saved link prompt")
        self.wait_focus(163)
        require(any(title in m or url in m for m in messages), f"unnamed link removal: {messages!r}")
        self.post(167, 0x00F5)
        self.answer(7, "removal button prompt")
        self.wait_focus(167)

    def failed_quit(self, profile):
        blocker = profile / "recovery" / "odin-74657374.next"
        blocker.mkdir()
        try:
            self.post(0, 0x0010)
            messages = self.answer(2, "session save failure")
            require(any("session" in text.lower() for text in messages), "session warning missing")
            self.visible(143)
        finally:
            blocker.rmdir()

    def edit_guard(self, tab):
        require(self.send(0, 0x0011) == 1, "clean workspace refused a session query")
        self.send(0, 0x0016, 0)
        self.post(0, 0x0102, ord("x"), 1)
        self.wait_text(tab, "Edited draft")
        try:
            until(lambda: self.send(0, 0x0011), lambda result: result == 0, "guard unsaved edits at logoff")
        finally:
            self.send(0, 0x0016, 0)
        self.post(0, 0x0010)
        warning = self.answer(7, "edit warning")
        require(any("edits" in text.lower() for text in warning), "no edit warning")
        self.wait_text(tab, "Edited draft")
        self.post(0, 0x0010)
        self.answer(6, "discard disposable draft")
        require(self.process.wait(12) == 0, "workspace shutdown after discarding test draft failed")

    def page_keys(self, origin, tab):
        self.enter(143, origin + "/checks/keys", 13)
        self.wait_text(tab, "Key probe", 15)
        self.menu_item(146, 7)
        self.panel("History")
        self.enter(158, "/checks/keys")
        self.items(1)
        self.click(152)
        self.visible(150, False)
        self.click(tab)
        self.wait_text(tab, "Key probe")
        for key, name in [(40, "ArrowDown"), (27, "Escape")]:
            self.post(0, 0x0100, key, 1)
            self.post(0, 0x0101, key, 0xc0000001)
            self.wait_text(tab, "Key " + name)

    def session_during_modal(self, modal, label, *, confirm):
        original = until(modal, bool, label)
        require(self.send(0, 0x0011) == 1, f"clean session query refused during {label}")
        require(modal() == original, f"query dismissed the {label}")
        self.send(0, 0x0016, 0)
        require(modal() == original, f"cancelled shutdown dismissed the {label}")
        if confirm:
            require(self.send(0, 0x0011) == 1, f"second session query refused during {label}")
            self.send(0, 0x0016, 1)
            require(self.process.wait(12) == 0, f"shutdown with the {label} open failed")

    def close(self):
        self.post(0, 0x0010)
        require(self.process.wait(12) == 0, "workspace shutdown failed")


def exercise_workspace(binary, origin):
    with owned_directory(prefix="odin-product-") as temporary:
        base = Path(temporary).resolve()
        profile = base / "Odin" / "TestShell" / "test"
        env = dict(os.environ, LOCALAPPDATA=str(base), USERPROFILE=str(base), TEMP=temporary, TMP=temporary, TMPDIR=temporary)
        command = [binary, "--window", "full", "--policy", "off"]

        def saved():
            path = profile / "library-v1.json"
            return json.loads(path.read_text(encoding="utf-8"))["records"] if path.exists() else []

        first, second = (origin + "/page/" + key for key in ("t01", "t04"))
        for relaunch in (False, True):
            with subprocess.Popen(command, env=env) as proc:
                try:
                    ui = Workspace(proc)
                    ui.visible(143)
                    require((profile / "recovery").is_dir(), "test profile did not stay in the temporary root")
                    if relaunch:
                        ui.wait_text(143, first, 15)
                        ui.visible(103)
                        ui.visible(104, False)
                        ui.click(100)
                        ui.panel("Visit Later")
                        ui.enter(158, "workshop")
                        ui.items(1)
                        ui.click(154)
                        ui.panel("Bookmarks")
                        ui.items(1)
                        before = saved()
                        ui.cancel_removal(first_title, first)
                        ui.items(1)
                        require(saved() == before, "cancelled removal changed the library")
                        ui.click(152)
                        ui.visible(150, False)
                        ui.click(137)
                        ui.wait_text(143, "")
                        ui.page_keys(origin, 104)
                        ui.edit_guard(104)
                        continue
                    ui.visible(171)
                    ui.wait_text(171, "New tab")
                    ui.enter(143, "unfinished address")
                    ui.reactivate(143)
                    ui.wait_text(143, "unfinished address")
                    ui.post(143, 0x0100, 27, 1)
                    ui.post(143, 0x0101, 27, 0xc0000001)
                    ui.wait_text(143, "")
                    duplicate = subprocess.run(command, env=env, capture_output=True, text=True, timeout=12)
                    require(duplicate.returncode == 1 and "already open" in duplicate.stderr,
                            "a second window did not respect the profile lease")
                    ui.click(174)
                    ui.panel("Commands")
                    ui.enter(158, "Settings", 13)
                    ui.panel("Settings")
                    ui.items(7)
                    ui.setting(1, "Remember history this session    On")
                    ui.setting(1, "Remember history this session    Off", change=True)
                    ui.setting(1, "Remember history this session    On", change=True)
                    for width in (140, 160, 120):
                        ui.setting(5, f"Minimum tab width    {width} px", change=True)
                    ui.setting(6, "Show addresses in split headings    On", change=True)
                    ui.click(152)
                    ui.visible(150, False)
                    ui.enter(143, first, 13)
                    ui.visible(171, False)
                    ui.wait_text(143, first, 15)
                    until(lambda: ui.text(103), lambda title: title not in ("", "New tab", first),
                          "loaded page title", seconds=20)
                    ui.click(144)
                    until(saved, lambda rows: any(row["url"] == first and row["bookmark"] for row in rows),
                          "bookmark on disk")
                    ui.click(137)
                    ui.wait_text(143, "")
                    ui.enter(143, second, 13)
                    ui.wait_text(143, second, 15)
                    until(lambda: ui.text(104), lambda title: title not in ("", "New tab", second),
                          "second page title", seconds=20)
                    first_title, second_title = ui.text(103), ui.text(104)
                    require(first_title != second_title, "Need distinct tab labels")
                    ui.click(103)
                    ui.wait_text(143, first)
                    ui.linked_pair(first, second)
                    ui.click(104)
                    ui.wait_text(143, second)
                    ui.move_tab(104, 103)
                    ui.wait_text(103, second_title)
                    ui.wait_text(104, first_title)
                    ui.wait_text(143, second)
                    ui.click(104)
                    ui.wait_text(143, first)
                    ui.enter(143, second, 27)
                    ui.wait_text(143, first)
                    ui.click(100)
                    ui.panel("Visit Later")
                    ui.click(160)
                    ui.items(1)
                    ui.wait_text(143, first)
                    ui.click(166)
                    ui.panel("Edit")
                    ui.enter(158, "Reading/Workshop | rust, browser")
                    ui.reactivate(158)
                    ui.wait_text(158, "Reading/Workshop | rust, browser")
                    ui.post(158, 0x0100, 13, 1)
                    ui.post(158, 0x0101, 13, 0xc0000001)
                    ui.panel("Visit Later")
                    until(saved, lambda rows: any(row["folder"] == ["Reading", "Workshop"] and
                                                  row["tags"] == ["rust", "browser"] for row in rows),
                          "library edits on disk")
                    ui.enter(158, "unmatched-probe")
                    ui.items(0)
                    ui.enter(158, "rust")
                    ui.items(1)
                    ui.click(151)
                    ui.resize_drag(660, 520)
                    ui.visible(158)
                    ui.wait_text(158, "rust")
                    ui.resize_drag(1280, 800)
                    ui.click(152)
                    ui.visible(150, False)
                    ui.menu_item(146, 2)
                    ui.panel("Commands")
                    ui.enter(158, "/page/t01")
                    ui.has_result("Bookmark /")
                    ui.has_result("Visit Later /")
                    ui.has_result("History /")
                    ui.enter(158, "rust")
                    ui.has_result("Visit Later /")
                    ui.click(152)
                    ui.visible(150, False)
                    ui.click(138)
                    ui.panel("Tab overview")
                    ui.enter(158, "/page/t04", 13)
                    ui.wait_text(143, second)
                    ui.click(135)
                    ui.wait_text(143, first)
                    ui.click(137)
                    ui.click(174)
                    ui.panel("Commands")
                    ui.enter(158, "Resources", 13)
                    ui.panel("Resources")
                    ui.items(1)
                    ui.visible(166)
                    ui.click(165)
                    ui.wait_text(143, first)
                    ui.share_pin(first)
                    ui.failed_quit(profile)
                    ui.wait_text(143, first)
                    ui.close()
                    session_file = profile / "recovery" / "odin-74657374.json"
                    session = json.loads(session_file.read_text(encoding="utf-8"))["session"]
                    require(len(session["pages"]) == 1, "unexpected tabs in saved session")
                    pinned = session["pages"][0]
                    require(pinned["pinned"] and pinned["record"]["key"] == session["selected"]
                            and pinned["record"]["url"] == first, "selected pin was not saved")
                finally:
                    if proc.poll() is None:
                        proc.kill()


@contextmanager
def isolated_workspace(binary, name):
    with owned_directory(prefix=f"odin-ui-{name}-") as temp:
        env = dict(os.environ, LOCALAPPDATA=temp, USERPROFILE=temp, TEMP=temp, TMP=temp, TMPDIR=temp)
        profile = Path(temp).resolve() / "Odin" / "TestShell" / "test"
        with subprocess.Popen([binary, "--window", "full", "--policy", "off"], env=env) as proc:
            try:
                yield Workspace(proc), profile
            finally:
                if proc.poll() is None:
                    proc.kill()


def exercise_minimize(binary):
    with isolated_workspace(binary, "minimize") as (ui, _):
        results = {}

        def check(control):
            for mode in ("command", "show"):
                results[f"{control}-{mode}"] = ui.minimize_restore(control, system_command=mode == "command")

        ui.wait_text(171, "New tab")
        ui.enter(143, "unfinished address")
        check(143)
        ui.click(174)
        ui.panel("Commands")
        ui.enter(158, "Settings")
        ui.has_result("Settings")
        check(158)
        ui.post(158, 0x0100, 13, 1)
        ui.post(158, 0x0101, 13, 0xc0000001)
        ui.panel("Settings")
        ui.items(7)
        require(ui.send(163, 0x0186, 2) == 2, "cannot select setting")
        check(163)
        ui.close()
        return results


def exercise_saved_retry(binary, origin):
    with isolated_workspace(binary, "saved-retry") as (ui, profile):
        url = origin + "/checks/keys"
        ui.enter(143, url, 13)
        ui.wait_text(103, "Key probe", 15)
        ui.click(100)
        ui.panel("Visit Later")
        ui.click(160)
        ui.items(1)
        ui.click(152)
        ui.visible(150, False)
        ui.click(135)
        ui.wait_text(171, "New tab")
        ui.click(100)
        ui.panel("Visit Later")
        ui.items(1)
        ui.click(165)
        ui.visible(150, False)
        ui.wait_text(104, "Key probe", 15)
        library = profile / "library-v1.json"
        saved = library.read_bytes()
        for original, control in ((104, None), (105, 176), (106, 141)):
            ui.wait_focus(0)
            ui.post(0, 0x0102, ord("x"), 1)
            ui.wait_text(original, "Edited draft")
            if control is None:
                ui.post(0, 0x0100, 116, 1)
                ui.post(0, 0x0101, 116, 0xc0000001)
            elif control == 176:
                ui.visible(176)
                until(lambda: ui.text(176), lambda s: "retry" in s.lower(), "visible retry action")
                point = (10 << 16) | 24
                ui.post(176, 0x0201, 1, point)
                ui.post(176, 0x0202, 0, point)
            else:
                ui.click(control)
            until(lambda: ui.prompt() or ui.text(original + 1) == "Key probe", bool,
                  f"independent saved page retry via {control or 'F5'}", seconds=14)
            require(not ui.prompt(), "retry asked to discard a live draft")
            ui.wait_text(original, "Edited draft")
            ui.wait_text(original + 1, "Key probe")
            require(library.read_bytes() == saved, "unconfirmed reload consumed the saved link")
        for tab in (104, 105, 106):
            ui.click(tab)
            ui.wait_text(tab, "Edited draft")
            ui.wait_text(143, url)
        ui.visible(108, False)
        ui.post(0, 0x0010)
        ui.answer(6, "discard synthetic saved-page drafts")
        require(ui.process.wait(12) == 0, "saved retry workspace failed to shut down")


def exercise_retry(binary, origin, refuse):
    with isolated_workspace(binary, "retry") as (ui, _):
        try:
            refuse.set()
            ui.enter(143, origin + "/checks/denied", 13)
            ui.wait_text(171, "This site denied access", 14)
            ui.wait_text(172, "HTTP 403")
            ui.wait_text(173, "Retry")
            refuse.clear()
            ui.click(173)
            ui.visible(171, False)
            ui.wait_text(103, "Access restored", 14)
            url = origin + "/page/t19"
            refuse.set()
            ui.enter(143, url, 13)
            ui.wait_text(171, "Could not load this page", 14)
            ui.wait_text(173, "Retry")
            ui.wait_text(172, "HTTP 503")
            refuse.clear()
            ui.click(173)
            ui.visible(171, False)
            ui.wait_text(143, url, 14)
            until(lambda: ui.text(103), lambda s: "t19" in s, "retried page loaded", seconds=14)
            ui.visible(104, False)
            second = origin + "/page/t04"
            ui.click(137)
            ui.wait_text(143, "")
            ui.enter(143, second, 13)
            until(lambda: ui.text(104), lambda title: "t04" in title, "peer loaded", seconds=14)
            ui.click(103)
            ui.wait_text(143, url)
            ui.menu_item(145)
            ui.visible(169)
            ui.visible(170)
            refuse.set()
            ui.click(141)
            until(lambda: ui.text(176), lambda text: "503" in text and
                  ("retry" in text.lower() or "F5" in text), "split failure and retry command", seconds=14)
            ui.visible(176)
            require("t04" in ui.text(170), "split failure lost its working peer")
            refuse.clear()
            ui.post(0, 0x0100, 116, 1)
            ui.post(0, 0x0101, 116, 0xc0000001)
            until(lambda: ui.text(169), lambda text: "t19" in text, "retried linked page", seconds=12)
            ui.visible(104, False)
            require("503" not in ui.text(176), "split error remained after successful retry")
            ui.click(170)
            ui.wait_text(143, second)
            ui.close()
        finally:
            refuse.clear()


def exercise_end_session(binary, origin, *, end_with_menu=False):
    with isolated_workspace(binary, "session") as (ui, profile):
        recovery = profile / "recovery"
        checkpoint = recovery / "odin-74657374.json"
        blocker = recovery / "odin-74657374.next"

        def selection():
            if not checkpoint.is_file():
                return None
            state = json.loads(checkpoint.read_text(encoding="utf-8"))["session"]
            return next((row["record"]["url"] for row in state["pages"]
                         if row["record"]["key"] == state["selected"]), None)

        first, second = (origin + "/page/" + key for key in ("t01", "t04"))
        ui.enter(143, first, 13)
        until(lambda: ui.text(103), lambda label: "t01" in label, "first page", seconds=15)
        ui.click(137)
        ui.wait_text(143, "")
        ui.enter(143, second, 13)
        until(lambda: ui.text(104), lambda label: "t04" in label, "second page", seconds=15)
        until(selection, lambda url: url == second, "saved second tab")
        ui.click(103)
        ui.wait_text(143, first)
        ui.post(146, 0x00F5)
        until(ui.menu_popup, bool, "Odin tab menu")
        require(selection() == first, "pending tab selection was not saved before modal menu")
        ui.session_during_modal(ui.menu_popup, "tab menu", confirm=end_with_menu)
        if end_with_menu:
            require(selection() == first, "shutdown with the menu open lost the selected tab")
            return
        ui.post(0, 0x0100, 27, 1)
        ui.post(0, 0x0101, 27, 0xc0000001)
        until(ui.menu_popup, lambda handle: not handle, "tab menu cancelled")
        ui.click(104)
        ui.wait_text(143, second)
        until(selection, lambda url: url == second, "saved selection after menu")

        blocker.mkdir()
        ui.click(103)
        ui.wait_text(143, first)
        require(selection() == second, "fixture did not prevent a checkpoint")
        require(ui.send(0, 0x0011) == 1, "unchanged pages vetoed the session end")
        release = threading.Timer(0.24, blocker.rmdir)
        release.start()
        try:
            ui.send(0, 0x0016, 1)
        finally:
            release.join()
        require(ui.process.wait(10) == 0, "session end did not exit cleanly")
        require(selection() == first, "transient checkpoint failure lost final tab selection")


def exercise_prompt_end(binary, origin):
    with isolated_workspace(binary, "prompt") as (ui, profile):
        ui.enter(143, origin + "/page/t01", 13)
        until(lambda: ui.text(103), lambda label: "t01" in label, "saved page", seconds=15)
        ui.click(144)
        ui.click(100)
        ui.panel("Visit Later")
        ui.click(154)
        ui.panel("Bookmarks")
        ui.items(1)
        library = profile / "library-v1.json"
        before = library.read_bytes()
        ui.post(167, 0x00F5)
        ui.session_during_modal(ui.prompt, "remove link prompt", confirm=True)
        require(library.read_bytes() == before, "session end confirmed a link removal")


def exercise_groups(binary, origin):
    with isolated_workspace(binary, "groups") as (ui, _):
        for number, key in enumerate(("t01", "t04")):
            if number:
                ui.click(137)
                ui.wait_text(143, "")
            ui.enter(143, origin + "/page/" + key, 13)
            until(lambda: ui.text(103 + number), lambda t: key in t, "loaded " + key, seconds=15)
            ui.menu_item(146, 14)
            ui.panel("Edit")
            ui.enter(158, "Study", 13)
            ui.visible(150, False)
            until(lambda: ui.text(103 + number), lambda t: "Study" in t, "group label")
        ui.menu_item(146, 15)
        ui.visible(104, False)
        ui.click(137)
        ui.wait_text(143, "")
        ui.visible(104)
        ui.visible(105, False)
        until(lambda: ui.text(103), lambda t: "Study" in t and "2" in t, "folded pair")
        ui.click(103)
        ui.visible(105)
        for control in (103, 104):
            require("Study" in ui.text(control), "group members not expanded")
        ui.click(105)
        ui.wait_text(171, "New tab")
        ui.wait_text(143, "")
        ui.wait_focus(143)
        ui.enter(143, "discard this address", 27)
        ui.wait_focus(0)
        ui.wait_text(143, "")
        ui.close()


def exercise_palette(binary, origin):
    with isolated_workspace(binary, "palette") as (ui, _):
        first, second, third = (origin + "/page/" + key for key in ("t01", "t04", "t19"))
        ui.enter(143, first, 13)
        until(lambda: ui.text(103), lambda t: "t01" in t, "first visit", seconds=15)
        ui.click(137)
        ui.wait_text(143, "")
        ui.enter(143, second, 13)
        until(lambda: ui.text(104), lambda t: "t04" in t, "second visit", seconds=15)
        ui.menu_item(146, 7)
        ui.panel("History")
        ui.enter(158, "/page/t01")
        ui.items(1)
        ui.click(165)
        ui.visible(150, False)
        ui.wait_text(143, first)
        ui.visible(105, False)
        ui.menu_item(146, 2)
        ui.panel("Commands")
        ui.enter(158, "TCP/IP basics")
        ui.items(1)
        ui.has_result("Search the web")
        require(not ui.menu_popup(), "typing opened a search provider prompt")
        ui.wait_text(143, first)
        ui.post(165, 0x00F5)
        until(ui.menu_popup, bool, "choose search provider on explicit activation")
        ui.post(0, 0x0100, 27, 1)
        ui.post(0, 0x0101, 27, 0xc0000001)
        until(ui.menu_popup, lambda handle: not handle, "search provider menu cancelled")
        ui.panel("Commands")
        ui.wait_text(143, first)
        ui.visible(105, False)
        ui.enter(158, third)
        ui.items(1)
        ui.has_result("Open address")
        ui.wait_text(143, first)
        ui.click(165)
        ui.visible(150, False)
        ui.wait_text(143, third, 15)
        ui.close()


def main():
    cli = argparse.ArgumentParser()
    cli.add_argument("--odin", type=Path, required=True)
    cli.add_argument("--window", choices=("minimal", "full"), default="minimal")
    args = cli.parse_args()
    with exclusive(), site() as (origin, refuse):
        start = time.monotonic()
        binary = args.odin.resolve(strict=True)
        cli_error(binary)
        cold = cold_start(binary, args.window)
        stage1b_bench(binary, origin, args.window)
        restore_activation = {}
        if args.window == "full":
            exercise_workspace(binary, origin)
            restore_activation = exercise_minimize(binary)
            exercise_retry(binary, origin, refuse)
            exercise_saved_retry(binary, origin)
            exercise_end_session(binary, origin)
            exercise_end_session(binary, origin, end_with_menu=True)
            exercise_prompt_end(binary, origin)
            exercise_groups(binary, origin)
            exercise_palette(binary, origin)
        else:
            exercise(binary, origin, args.window)
            exercise_locked_cache(binary, origin)
    print(json.dumps({"kind": "untimed-win32-controls", "window": args.window, "passed": True,
                      "cold": cold, "restore_activation": restore_activation,
                      "elapsed": round(time.monotonic() - start, 2)}))


if __name__ == "__main__":
    main()
