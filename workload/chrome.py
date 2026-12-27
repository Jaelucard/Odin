"""Untimed development checks only. Drive our own Chrome over its loopback CDP socket."""

from contextlib import contextmanager, suppress
import json
import os
from pathlib import Path
import shutil
from subprocess import DEVNULL, Popen, TimeoutExpired
from tempfile import TemporaryDirectory
from time import monotonic, sleep


def executable() -> Path:
    for value in [os.environ.get("ODIN_TEST_CHROME"),
                  *(str(Path(os.environ[name]) / "Google/Chrome/Application/chrome.exe")
                    for name in ("PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA")
                    if name in os.environ),
                  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
                  shutil.which("google-chrome")]:
        if value and Path(value).is_file():
            return Path(value).resolve()
    raise FileNotFoundError("Set ODIN_TEST_CHROME to the Google Chrome executable")


class Chrome:
    def __init__(self, socket):
        self.socket = socket
        self.seq = 0
        self.loaded = set()
        self.exceptions = {}
        self.responses = {}
        self.product = self.call("Browser.getVersion")["product"]
        self.spare = next((p["targetId"] for p in self.pages() if p["url"] == "about:blank"), None)

    def receive(self, deadline):
        if monotonic() >= deadline:
            raise TimeoutError("Chrome did not respond")
        msg = json.loads(self.socket.recv(timeout=max(0, deadline - monotonic())))
        sid, event, params = msg.get("sessionId"), msg.get("method"), msg.get("params", {})
        if event == "Page.lifecycleEvent" and params["name"] == "load":
            self.loaded.add((sid, params["loaderId"]))
        elif event == "Runtime.exceptionThrown":
            # Retain counts only. Never record arbitrary page data or CDP traffic.
            self.exceptions[sid] = self.exceptions.get(sid, 0) + 1
        elif event == "Network.responseReceived" and params["type"] == "Document":
            self.responses[sid, params["loaderId"]] = params["response"]["status"]
        return msg

    def call(self, method, params=None, sid=None, timeout=10):
        self.seq += 1
        command = {"id": self.seq, "method": method, "params": params or {}}
        if sid:
            command["sessionId"] = sid
        self.socket.send(json.dumps(command))
        deadline = monotonic() + timeout
        while True:
            msg = self.receive(deadline)
            if msg.get("id") == self.seq:
                if "error" in msg:
                    raise RuntimeError(f"{method} failed (CDP {msg['error']['code']})")
                return msg["result"]

    def pages(self):
        return [p for p in self.call("Target.getTargets")["targetInfos"] if p["type"] == "page"]

    def tab(self, network=False):
        if self.spare:
            target, self.spare = self.spare, None
        else:
            target = self.call("Target.createTarget", {"url": "about:blank"})["targetId"]
        sid = self.call("Target.attachToTarget", {"targetId": target, "flatten": True})["sessionId"]
        tab = Tab(self, target, sid)
        tab.call("Page.enable")
        tab.call("Page.setLifecycleEventsEnabled", {"enabled": True})
        tab.call("Runtime.enable")
        if network:
            tab.call("Network.enable")
        return tab


class Tab:
    def __init__(self, browser, target, sid):
        self.browser, self.target, self.sid = browser, target, sid

    def call(self, method, params=None, timeout=10):
        return self.browser.call(method, params, self.sid, timeout)

    def select(self):
        self.browser.call("Target.activateTarget", {"targetId": self.target})

    def navigate(self, url, timeout=10):
        deadline = monotonic() + timeout
        result = self.call("Page.navigate", {"url": url}, timeout)
        if result.get("errorText"):
            raise RuntimeError(result["errorText"])
        if "loaderId" in result:
            key = (self.sid, result["loaderId"])
            while key not in self.browser.loaded:
                self.browser.receive(deadline)
            return self.browser.responses.get(key)

    def evaluate(self, js, *, gesture=False):
        result = self.call("Runtime.evaluate", {
            "expression": js, "returnByValue": True, "userGesture": gesture
        })
        if "exceptionDetails" in result:
            raise RuntimeError("JavaScript evaluation failed")
        return result["result"].get("value")


@contextmanager
def launch():
    # Only this optional smoke harness needs websockets. Neither driver nor server imports it.
    from websockets.sync.client import connect
    with TemporaryDirectory(prefix="odin-p2-") as profile:
        process = Popen([
            str(executable()), f"--user-data-dir={profile}", "--headless=new",
            "--remote-debugging-port=0", "--remote-debugging-address=127.0.0.1",
            "--no-first-run", "--no-default-browser-check", "--disable-sync",
            "--disable-background-networking", "--window-size=1280,900", "about:blank"
        ], stdin=DEVNULL, stdout=DEVNULL, stderr=DEVNULL)
        try:
            port_file = Path(profile) / "DevToolsActivePort"
            deadline = monotonic() + 15
            while monotonic() < deadline and process.poll() is None:
                if port_file.exists() and len(port_file.read_text().splitlines()) == 2:
                    break
                sleep(0.05)
            else:
                raise RuntimeError("disposable Chrome failed to start")
            port, endpoint = port_file.read_text().splitlines()
            with connect(f"ws://127.0.0.1:{int(port)}{endpoint}", proxy=None) as socket:
                browser = Chrome(socket)
                try:
                    yield browser
                finally:
                    with suppress(Exception):
                        browser.call("Browser.close", timeout=5)
        finally:
            try:
                process.wait(timeout=10)
            except TimeoutExpired:
                # The only process we may stop is the one we created above.
                process.terminate()
                process.wait(timeout=10)
