"""One opt-in Odin JSONL process or one disposable Chrome CDP pipe per trial."""

from contextlib import contextmanager
import os
from pathlib import Path
from queue import Empty, Queue
import select
import subprocess
import sys
from threading import Thread
import time

from .protocol import HEIGHT, SAVER, WIDTH, canonical, require, strict_json
from .temporary import owned_directory


def remaining(deadline):
    seconds = deadline - time.monotonic()
    if seconds <= 0:
        raise TimeoutError("driver operation exceeded its deadline")
    return seconds


def pause(deadline):
    time.sleep(min(0.01, remaining(deadline)))


class FramedPipe:
    """Bounded, deadline-aware request/reply transport. No listening debugger socket."""

    def __init__(self, separator):
        self.buffer = bytearray()
        self.sep = separator
        self.seq = 0

    def exchange(self, request, deadline, key):
        self.seq += 1
        request[key] = self.seq
        data = canonical(request).encode() + self.sep
        self.write(data, deadline)
        while True:
            remaining(deadline)
            while self.sep not in self.buffer:
                chunk = self.read(deadline)
                if not chunk:
                    raise RuntimeError("browser closed its control pipe")
                self.buffer.extend(chunk)
                require(len(self.buffer) <= 4_194_304, "oversized driver response")
            line, _, self.buffer = self.buffer.partition(self.sep)
            reply = strict_json(line)
            require(isinstance(reply, dict), "invalid browser response")
            if key == "id" and "method" in reply and "id" not in reply:
                continue  # unsolicited CDP event
            require(type(reply.get(key)) is int and reply[key] == self.seq,
                    "out-of-order browser response")
            return reply


class PosixPipe(FramedPipe):
    def __init__(self, process, separator):
        super().__init__(separator)
        self.reader, self.writer = process.stdout.fileno(), process.stdin.fileno()
        os.set_blocking(self.reader, False)
        os.set_blocking(self.writer, False)

    def write(self, data, deadline):
        while data:
            if not select.select([], [self.writer], [], remaining(deadline))[1]:
                raise TimeoutError("driver write timed out")
            data = data[os.write(self.writer, data):]

    def read(self, deadline):
        if not select.select([self.reader], [], [], remaining(deadline))[0]:
            raise TimeoutError("driver response timed out")
        return os.read(self.reader, 65536)


Pipe = PosixPipe


class PipeWorker:
    def __init__(self, operation):
        self.pending, self.completed = Queue(), Queue()
        self.thread = Thread(target=self.run, args=(operation,), daemon=True)
        self.thread.start()
        self.stopped = False

    def run(self, operation):
        while (item := self.pending.get()) is not None:
            try:
                result, error = operation(item)
                if error:
                    raise OSError(f"Windows pipe error {error}")
            except Exception as exc:
                result = exc
            self.completed.put(result)

    def perform(self, item, deadline):
        require(not self.stopped, "driver pipe closed")
        remaining(deadline)
        self.pending.put(item)
        try:
            result = self.completed.get(timeout=remaining(deadline))
        except (Empty, TimeoutError) as exc:
            self.stopped = True
            raise TimeoutError("driver pipe timed out") from exc
        if isinstance(result, BrokenPipeError):
            raise RuntimeError("browser closed its control pipe") from result
        if isinstance(result, Exception):
            raise result
        return result

    def stop(self):
        self.stopped = True
        self.pending.put(None)
        self.thread.join(0.25)


class WindowsPipe(FramedPipe):
    def __init__(self, read_handle, write_handle, separator):
        import _winapi
        super().__init__(separator)
        self.reader = PipeWorker(lambda size: _winapi.ReadFile(read_handle, size))
        self.writer = PipeWorker(lambda data: _winapi.WriteFile(write_handle, data))

    def __enter__(self):
        return self

    def __exit__(self, *args):
        self.reader.stop()
        self.writer.stop()

    def write(self, data, deadline):
        while data:
            count = self.writer.perform(data, deadline)
            require(count, "browser closed its control pipe")
            data = data[count:]

    def read(self, deadline):
        return self.reader.perform(65536, deadline)


class Odin:
    def __init__(self, pipe, variant):
        self.pipe = pipe
        self.window, self.policy = variant.split("-")

    def request(self, op, deadline, **args):
        reply = self.pipe.exchange({"op": op, **args}, deadline, "seq")
        if reply.get("ok") is not True or reply.get("error"):
            raise RuntimeError(f"Odin {op} failed: {reply.get('error', 'unknown error')}")
        return reply.get("value")

    def info(self, deadline):
        info = self.request("info", deadline)
        require(info["window"] == self.window and info["policy"] == self.policy,
                "wrong Odin window or policy")
        return info

    def open(self, task, url, deadline):
        value = self.request("open", deadline, url=url, **{
            key: task[key] for key in ("id", "role", "protection", "reload_safe")
        })
        require(value is None, "unexpected Odin open result")

    def select(self, task, deadline):
        result = self.request("select", deadline, id=task["id"])
        require(type(result.get("deactivated")) is bool, "missing Odin deactivation evidence")
        return result["deactivated"]

    def evaluate(self, task, script, deadline):
        result = self.request("eval", deadline, id=task["id"], script=script)
        require(isinstance(result, str), "expected a JSON string from Odin")
        return strict_json(result), None

    def inventory(self, deadline):
        return self.request("inventory", deadline)

    def release(self, deadline):
        pass

    def quit(self, deadline):
        self.request("quit", deadline)


# CDP's POSIX --remote-debugging-pipe reads from fd 3 and writes to fd 4. Remap
# only in the child, then exec the real browser in place to preserve the root PID.
_CHROME_EXEC = """
import os, sys
os.dup2(0, 3)
os.dup2(1, 4)
with open(os.devnull, "rb+") as devnull:
    os.dup2(devnull.fileno(), 0)
    os.dup2(devnull.fileno(), 1)
os.execv(sys.argv[1], sys.argv[1:])
"""

_SETTINGS = "chrome://settings/performance"
# Read back effective preferences via the live settings page, including overrides.
_READ_SAVER = """
(async () => {
    const api = globalThis.chrome?.settingsPrivate;
    if (!api || !location.href.startsWith('chrome://settings/')) return null;
    const result = {};
    for (const key of ['state', 'aggressiveness']) {
        const pref = await new Promise(resolve => api.getPref(
            'performance_tuning.high_efficiency_mode.' + key, resolve));
        result[key] = pref?.value;
    }
    return result;
})()
"""


class Chrome:
    def __init__(self, pipe, timed):
        self.pipe, self.timed = pipe, timed
        self.urls, self.epochs = {}, {}
        self.session = self.initial = self.window = None

    def call(self, method, deadline, *, page=False, **params):
        args = {"method": method, "params": params}
        if page:
            args["sessionId"] = self.session
        reply = self.pipe.exchange(args, deadline, "id")
        if "error" in reply:
            raise RuntimeError(f"Chrome {method} failed: {reply['error']}")
        return reply["result"]

    def pages(self, deadline):
        return [t for t in self.call("Target.getTargets", deadline)["targetInfos"]
                if t["type"] == "page"]

    def inventory(self, deadline):
        # Preserve duplicates and unmatched targets so replay can reject them.
        by_url = {url: tab for tab, url in self.urls.items()}
        return [{"id": by_url.get(p["url"]), "url": p["url"], "target_id": p["targetId"]}
                for p in self.pages(deadline)]

    def lookup(self, task, deadline):
        # Chrome can replace a page target when a discarded tab reloads.
        pages = self.pages(deadline)
        ids = [t["targetId"] for t in pages if t["url"] == self.urls[task["id"]]]
        require(len(ids) == 1, f"lost or ambiguous Chrome page {task['id']}")
        return ids[0]

    def attach(self, target, deadline):
        require(self.session is None, "previous CDP session still attached")
        self.session = self.call("Target.attachToTarget", deadline, targetId=target,
                                 flatten=True)["sessionId"]

    def release(self, deadline):
        # A persistent DevTools attachment can keep an inactive tab from being discarded.
        if self.session:
            self.call("Target.detachFromTarget", deadline, sessionId=self.session)
            self.session = None

    def js(self, script, deadline, gesture=False):
        response = self.call("Runtime.evaluate", deadline, page=True, expression=script,
                             awaitPromise=True, returnByValue=True, userGesture=gesture)
        require("exceptionDetails" not in response, f"Chrome JS exception: {response.get('exceptionDetails')}")
        return response["result"].get("value")

    def check_saver(self, target, deadline):
        self.attach(target, deadline)
        try:
            while True:
                try:
                    value = self.js(_READ_SAVER, deadline)
                except RuntimeError as exc:
                    if "context" not in str(exc).lower():
                        raise
                    value = None
                if value is not None:
                    require(canonical(value) == canonical(SAVER),
                            f"Chrome Memory Saver Balanced unverified: {value!r}")
                    return value
                pause(deadline)
        finally:
            self.release(deadline)

    def info(self, deadline):
        first = self.window is None
        if first:
            while not (pages := self.pages(deadline)):
                pause(deadline)
            require(len(pages) == 1, "unexpected tabs in fresh Chrome profile")
            self.initial = pages[0]["targetId"]
            self.window = self.call("Browser.getWindowForTarget", deadline,
                                    targetId=self.initial)["windowId"]
            self.call("Browser.setWindowBounds", deadline, windowId=self.window,
                      bounds={"width": WIDTH, "height": HEIGHT})
        else:
            require(sorted(t["url"] for t in self.pages(deadline)) == sorted(self.urls.values()),
                    "Chrome tab set changed")
        saver = None
        if self.timed:
            # Chrome can ignore a chrome:// URL supplied on its command line.
            target = self.call("Target.createTarget", deadline, url=_SETTINGS)["targetId"]
            saver = self.check_saver(target, deadline)
            self.call("Target.closeTarget", deadline, targetId=target)
        bounds = self.call("Browser.getWindowBounds", deadline, windowId=self.window)["bounds"]
        build = self.call("Browser.getVersion", deadline)["product"]
        return {"build": build, "window": "chrome", "policy": "balanced" if self.timed else "unchecked",
                "width": bounds["width"], "height": bounds["height"], "memory_saver": saver}

    def open(self, task, url, deadline):
        target = self.call("Target.createTarget", deadline, url=url)["targetId"]
        self.call("Target.activateTarget", deadline, targetId=target)
        if self.initial:
            self.call("Target.closeTarget", deadline, targetId=self.initial)
            self.initial = None
        self.urls[task["id"]] = url
        self.attach(target, deadline)

    def select(self, task, deadline):
        target = self.lookup(task, deadline)
        self.call("Target.activateTarget", deadline, targetId=target)
        self.attach(target, deadline)
        return None  # actual discard observed on the first successful document read

    def evaluate(self, task, script, deadline):
        if self.session is None:  # background progress, with no activateTarget
            self.attach(self.lookup(task, deadline), deadline)
        # Both pieces must come from the same document, even across a reload.
        # Only the action itself gets a user gesture. A progress read must not
        # change background throttling or become the last interaction on a tab.
        action = "window.odin.step(" in script
        try:
            value = self.js("({state:(" + script + "), discarded:document.wasDiscarded,"
                            "epoch:performance.timeOrigin, hidden:document.hidden})", deadline, action)
        except RuntimeError as exc:
            if not action and "context" in str(exc).lower():
                return None, None  # execution context replaced while the GET committed
            raise
        state = strict_json(value["state"])
        if state is None:
            return None, None
        require(type(value["discarded"]) is bool and type(value["hidden"]) is bool
                and value["hidden"] is state.get("hidden")
                and type(value["epoch"]) in (float, int) and value["epoch"] > 0,
                "missing document visibility/discard evidence")
        tab = task["id"]
        previous = self.epochs.get(tab)
        discarded = value["discarded"] and value["epoch"] != previous
        self.epochs[tab] = value["epoch"]
        return state, discarded

    def quit(self, deadline):
        self.call("Browser.close", deadline)


def arguments(executable: Path, profile: Path, variant: str, timed: bool):
    if variant != "chrome":
        window, policy = variant.split("-")
        return [str(executable), "--bench", "--profile-dir", str(profile), "--window", window,
                "--policy", policy, "--width", str(WIDTH), "--height", str(HEIGHT)]
    if timed:
        # Only the new, empty user-data-dir. Never open or edit Chrome's normal Local State.
        with (profile / "Local State").open("x", encoding="utf-8") as file:
            file.write(canonical({"performance_tuning": {"high_efficiency_mode": SAVER}}))
    prefix = [] if sys.platform == "win32" else [sys.executable, "-I", "-c", _CHROME_EXEC]
    return [*prefix, str(executable),
            f"--user-data-dir={profile}", "--remote-debugging-pipe", "--no-first-run",
            "--no-default-browser-check", "--disable-sync", "--disable-extensions",
            "--disable-background-networking", "--disable-component-update", "--use-mock-keychain",
            f"--window-size={WIDTH},{HEIGHT}", "about:blank"]


@contextmanager
def launch(executable: Path, variant: str, timed: bool):
    with owned_directory(prefix="odin-bench-") as temp:
        profile = Path(temp) / "profile"
        profile.mkdir()
        args = arguments(executable.resolve(), profile, variant, timed)
        with launch_command(args, variant, timed, temp) as result:
            yield result


@contextmanager
def launch_command(args, variant, timed, temp, *, quit_timeout=5, exit_timeout=5):
    chrome = variant == "chrome"
    separator = b"\0" if chrome else b"\n"
    if sys.platform == "win32":
        from .win32 import win32_spawn

        with win32_spawn(args, temp, chrome=chrome) as process:
            with WindowsPipe(process.reader, process.writer, separator) as pipe:
                driver = Chrome(pipe, timed) if chrome else Odin(pipe, variant)
                driver.job = process.job
                yield process.pid, driver
                driver.quit(time.monotonic() + quit_timeout)
                require(process.wait(exit_timeout) == 0, "browser exited with an error")
        return
    with subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0,
                          start_new_session=True, env={**os.environ, "TMPDIR": str(temp)}) as process:
        clean = False
        try:
            pipe = PosixPipe(process, separator)
            driver = Chrome(pipe, timed) if chrome else Odin(pipe, variant)
            yield process.pid, driver
            driver.quit(time.monotonic() + quit_timeout)
            require(process.wait(timeout=exit_timeout) == 0, "browser exited with an error")
            clean = True
        finally:
            # Only the disposable test process we started. No global name/group kill.
            if not clean and process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=5)
