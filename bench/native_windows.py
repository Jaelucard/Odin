from contextlib import contextmanager
import ctypes as c
from dataclasses import dataclass
import hashlib
import math
from pathlib import Path
import platform
import sys
import tempfile
import time
import uuid

from .protocol import (
    WINDOWS_MAX_CLOCK_RESOLUTION_S, WINDOWS_MAX_LOAD, WINDOWS_MIN_AVAILABLE,
    WINDOWS_RESAMPLE_MS, integer, require,
)
from .win32 import (
    BOOL, DWORD, PTR, QWORD, DETACHED_PROCESS, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES,
    PROCESS_QUERY_LIMITED_INFORMATION, MemoryCounters, MemoryStatus, PowerState, ProcessEntry,
    api, checked, exclusive, execution_guard, handle, job_pids, win32_spawn,
)


HEAVY = {
    "cargo", "rustc", "rust-lld", "sccache", "servoshell",
    "cl", "link", "lld-link", "clang", "clang++", "clang-cl",
    "cmake", "ninja", "msbuild", "dotnet-build", "chromedriver", "msedgedriver",
    "geckodriver", "stress", "stress-ng", "chrome", "odin",
}
PREFETCH_KEY = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters"


@dataclass(frozen=True)
class Process:
    pid: int
    ppid: int
    name: str


def quiet(table, included=(), extra=(), competing=None, job=None):
    for p in table.values():
        if p.pid in included:
            continue
        name = p.name.casefold()
        if name.removesuffix(".exe") in HEAVY or name in extra:
            if competing is not None and (name in extra or p.ppid in included):
                state = competing(p, job)
                if state in {"job", "vanished"}:
                    raise ProcessLookupError(f"transient helper {p.name} (PID {p.pid})")
            raise RuntimeError(f"defer trials, competing process {p.name} (PID {p.pid})")


def memory():
    status = MemoryStatus(length=c.sizeof(MemoryStatus))
    checked(api.GlobalMemoryStatusEx(c.byref(status)))
    return status


def boot_identity():
    import winreg

    info = c.create_string_buffer(32)
    size = DWORD()
    code = api.NtQuerySystemInformation(90, info, len(info), c.byref(size))
    require(code == 0 and size.value == len(info) and any(info[:16]), "missing Windows boot identity")
    with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, PREFETCH_KEY) as entry:
        boot_id, kind = winreg.QueryValueEx(entry, "BootId")
    require(kind == winreg.REG_DWORD and integer(boot_id, 1), "missing Windows boot counter")
    return hashlib.sha256(bytes(info[:16]) + boot_id.to_bytes(8, "little")).hexdigest()


def timed_clock():
    require(sys.version_info >= (3, 13), "Windows timed runs require Python 3.13 or newer")
    info = time.get_clock_info("monotonic")
    require(info.implementation == "QueryPerformanceCounter()"
            and info.monotonic is True and info.adjustable is False
            and isinstance(info.resolution, float) and math.isfinite(info.resolution)
            and 0 < info.resolution <= WINDOWS_MAX_CLOCK_RESOLUTION_S,
            f"Windows timed runs require QueryPerformanceCounter monotonic clock, "
            f"got {info.implementation} ({info.resolution}s)")
    return {
        "python": ".".join(str(part) for part in sys.version_info[:3]),
        "implementation": info.implementation,
        "monotonic": info.monotonic,
        "adjustable": info.adjustable,
        "resolution_s": info.resolution,
    }


def host():
    import winreg

    def read(path, key):
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, path) as entry:
            return winreg.QueryValueEx(entry, key)[0].strip()

    bios = r"HARDWARE\DESCRIPTION\System\BIOS"
    model = (read(bios, "SystemManufacturer"), read(bios, "SystemProductName"),
             read(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString"))
    return {"system": "Windows", "os": platform.version(), "arch": platform.machine(),
            "model": " ".join(model), "ram": memory().total, "boot": boot_identity()}


def power():
    state = PowerState()
    checked(api.GetSystemPowerStatus(c.byref(state)))
    require(state.ac in (0, 1) and state.saver in (0, 1), "unknown Windows power status")
    scheme = PTR()
    code = api.PowerGetActiveScheme(None, c.byref(scheme))
    if code:
        raise c.WinError(code)
    try:
        active = str(uuid.UUID(bytes_le=c.string_at(scheme, 16)))
    finally:
        api.LocalFree(scheme)
    overlay_buf = c.create_string_buffer(16)
    code = api.PowerGetEffectiveOverlayScheme(overlay_buf)
    if code:
        raise c.WinError(code)
    overlay = str(uuid.UUID(bytes_le=overlay_buf.raw))
    return {"source": "AC" if state.ac else "battery",
            "modes": {"scheme": active, "overlay": overlay, "battery_saver": bool(state.saver)}}


class Screen:
    def active(self):
        data, size = PTR(), DWORD()
        checked(api.WTSQuerySessionInformationW(None, 0xffffffff, 8, c.byref(data), c.byref(size)))
        try:
            return size.value == c.sizeof(DWORD) and c.cast(data, c.POINTER(DWORD))[0] == 0
        finally:
            api.WTSFreeMemory(data)

    def desktop(self):
        desktop = api.OpenInputDesktop(0, False, 1)
        if not desktop:
            raise RuntimeError("defer trials, Windows session locked or inaccessible")
        try:
            name, length = c.create_unicode_buffer(256), DWORD()
            checked(api.GetUserObjectInformationW(desktop, 2, name, c.sizeof(name), c.byref(length)))
            return name.value
        finally:
            checked(api.CloseDesktop(desktop))

    def saver(self):
        running = BOOL()
        checked(api.SystemParametersInfoW(0x0072, 0, c.byref(running), 0))
        return bool(running.value)

    def check(self):
        if not self.active():
            raise RuntimeError("defer trials, no active Windows session")
        if self.desktop().casefold() != "default" or self.saver():
            raise RuntimeError("defer trials, Windows screen locked or screensaver active")


class WindowsAttribution:
    def __init__(self, root, app, job):
        require(job, "browser has no Windows Job Object")
        self.root, self.app, self.job = root, app, job
        self.start = None

    def snapshot(self, table, usage, extra=(), members=None, competing=None):
        if members is None:
            members = job_pids(self.job)
        require(self.root in members, "lost isolated browser root")
        if not members.issubset(table):
            raise ProcessLookupError("Windows job changed during enumeration")
        rows = []
        for pid in sorted(members):
            proc = table[pid]
            resident, committed, shared, start = usage(pid, self.job)
            require(resident > 0 and committed > 0 and integer(shared, 0) and start > 0,
                    f"missing memory data for PID {pid}")
            rows.append({"pid": pid, "ppid": proc.ppid, "start": start, "name": proc.name,
                         "source": "root" if pid == self.root else "job",
                         "bytes": resident, "private_bytes": committed, "shared_commit": shared})
        if members != job_pids(self.job):
            raise ProcessLookupError("Windows job changed during collection")
        start = next(row["start"] for row in rows if row["pid"] == self.root)
        require(self.start in (None, start), "browser root PID was reused")
        require(all(row["start"] >= start for row in rows), "attributed helper predates the browser")
        quiet(table, members, extra, competing=competing, job=self.job)
        self.start = start
        return {"bytes": sum(row["bytes"] for row in rows), "processes": rows}


class Windows:
    clock = time

    def __init__(self, executables):
        if sys.platform != "win32" or api is None:
            raise RuntimeError("Windows collector requires native 64-bit Windows")
        self.screen = Screen()
        self.images = {path.name.casefold() for path in executables.values()}

    def pressure(self):
        low = BOOL()
        with handle(api.CreateMemoryResourceNotification(0)) as notification:
            checked(api.QueryMemoryResourceNotification(notification, c.byref(low)))
        state = memory()
        if low.value or state.load > WINDOWS_MAX_LOAD or state.available < WINDOWS_MIN_AVAILABLE:
            raise RuntimeError(f"defer trials, memory pressure (low={low.value}, load={state.load}%, "
                               f"available={state.available} bytes)")
        return {"pressure": 1, "memory_load_pct": state.load, "available_phys_bytes": state.available}

    def processes(self):
        table = {}
        entry = ProcessEntry(size=c.sizeof(ProcessEntry))
        with handle(api.CreateToolhelp32Snapshot(2, 0)) as snapshot:
            checked(api.Process32FirstW(snapshot, c.byref(entry)))
            while True:
                if entry.pid:
                    table[entry.pid] = Process(entry.pid, entry.ppid, entry.name)
                if not api.Process32NextW(snapshot, c.byref(entry)):
                    if c.get_last_error() != ERROR_NO_MORE_FILES:
                        raise c.WinError(c.get_last_error())
                    break
        return table

    def usage(self, pid, job):
        proc = api.OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, False, pid)
        if not proc and c.get_last_error() == ERROR_INVALID_PARAMETER:
            raise ProcessLookupError(f"PID {pid} exited before collection")
        with handle(proc):
            member = BOOL()
            checked(api.IsProcessInJob(proc, job, c.byref(member)))
            if not member.value:
                raise ProcessLookupError(f"PID {pid} left its Windows job")
            start, end, kernel, user = (QWORD() for _ in range(4))
            checked(api.GetProcessTimes(proc, c.byref(start), c.byref(end), c.byref(kernel), c.byref(user)))
            if end.value:
                raise ProcessLookupError(f"PID {pid} exited during collection")
            data = MemoryCounters(cb=c.sizeof(MemoryCounters))
            checked(api.K32GetProcessMemoryInfo(proc, c.byref(data), c.sizeof(data)))
            return data.private_working_set, data.private_commit, data.shared_commit, start.value

    def competing(self, proc, job):
        handle_value = api.OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, False, proc.pid)
        if not handle_value:
            if c.get_last_error() == ERROR_INVALID_PARAMETER:
                return "vanished"
            return "competing"
        with handle(handle_value):
            member = BOOL()
            checked(api.IsProcessInJob(handle_value, job, c.byref(member)))
            if member.value:
                return "job"
            start, end, kernel, user = (QWORD() for _ in range(4))
            checked(api.GetProcessTimes(handle_value, c.byref(start), c.byref(end),
                                        c.byref(kernel), c.byref(user)))
            if end.value:
                return "vanished"
        return "competing"

    def check(self):
        self.pressure()
        quiet(self.processes(), extra=self.images)
        self.screen.check()
        return power()

    def sample(self, owner):
        status = self.pressure()
        self.screen.check()
        deadline = self.clock.monotonic() + WINDOWS_RESAMPLE_MS / 1000
        retries = 0
        while True:
            try:
                members = job_pids(owner.job)
                snapshot = owner.snapshot(self.processes(), self.usage, self.images, members,
                                          competing=self.competing)
                return {**status, **snapshot, "retries": retries}
            except ProcessLookupError:
                remaining = deadline - self.clock.monotonic()
                if remaining <= 0:
                    raise
                retries += 1
                self.clock.sleep(min(0.002, remaining))


def probe_python():
    base = getattr(sys, "_base_executable", None)
    if base and Path(base).is_file():
        return base
    return sys.executable


@contextmanager
def probe_session():
    from .drivers import WindowsPipe

    child = (
        "import json, subprocess, sys\n"
        "p = subprocess.Popen([sys.executable, '-I', '-c', 'import sys; sys.stdin.read(1)'],"
        f" stdin=subprocess.PIPE, creationflags={DETACHED_PROCESS})\n"
        "msg = json.loads(sys.stdin.readline())\n"
        "print(json.dumps(dict(seq=msg['seq'],pid=p.pid)), flush=True)\n"
        "sys.stdin.read(1)\n"
        "p.stdin.close()\n"
        "sys.exit(p.wait(timeout=5))\n"
    )
    with tempfile.TemporaryDirectory(prefix="odin-probe-") as temp:
        with win32_spawn([probe_python(), "-I", "-c", child], temp) as process:
            with WindowsPipe(process.reader, process.writer, b"\n") as pipe:
                response = pipe.exchange({}, time.monotonic() + 5, "seq")
                yield process.pid, response["pid"], process.job
                pipe.write(b"\n", time.monotonic() + 5)
                require(process.wait(10) == 0, "Windows probe helper failed")
