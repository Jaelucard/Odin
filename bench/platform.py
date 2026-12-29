from contextlib import contextmanager
from pathlib import Path
import select
import subprocess
import sys
import tempfile

from . import native
from .protocol import require


def chrome():
    if sys.platform == "win32":
        from workload.chrome import executable
        try:
            return executable()
        except FileNotFoundError:
            return None
    return Path("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")


CHROME = chrome()


def system():
    if sys.platform == "darwin":
        return "Darwin"
    if sys.platform == "win32":
        return "Windows"
    raise RuntimeError("native trials, probe and functional smoke require macOS or Windows")


def collector(executables):
    if system() == "Darwin":
        return native.Darwin(executables)
    from .native_windows import Windows
    return Windows(executables)


def attribution(pid, app, job=None):
    if system() == "Darwin":
        return native.Attribution(pid, app)
    from .native_windows import WindowsAttribution
    return WindowsAttribution(pid, app, job)


def host():
    if system() == "Darwin":
        return native.host()
    from .native_windows import host as windows_host
    return windows_host()


def timed_clock():
    if system() == "Windows":
        from .native_windows import timed_clock as windows_clock
        return windows_clock()
    return None


@contextmanager
def execution_guard():
    if system() == "Windows":
        from .win32 import execution_guard as windows_guard
        with windows_guard():
            yield
        return
    yield


@contextmanager
def probe_session():
    if system() == "Windows":
        from .native_windows import probe_session as windows_probe
        with windows_probe() as pair:
            yield pair
    else:
        with probe_processes() as (root, helper):
            yield root, helper, None


@contextmanager
def exclusive():
    if system() == "Windows":
        from .native_windows import exclusive as windows_lock
        with windows_lock():
            yield
        return
    import fcntl

    with (Path(tempfile.gettempdir()) / "odin-bench.lock").open("a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError as exc:
            raise RuntimeError("another Odin benchmark owns the Mac") from exc
        yield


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
