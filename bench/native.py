"""Darwin process accounting. No RSS fallback, name-only sums or arbitrary PID input."""

import ctypes as c
from dataclasses import dataclass
import errno
import hashlib
import os
from pathlib import Path
import platform
import re
import subprocess
import sys

from .protocol import require

# See Apple's XNU bsd/sys/{proc_info,resource}.h. The short BSD struct is 64 bytes.
U32, U64 = c.c_uint32, c.c_uint64


class ShortBSD(c.Structure):
    _fields_ = [("pid", U32), ("ppid", U32), ("pgid", U32), ("status", U32),
                ("comm", c.c_char * 16), ("flags_and_ids", U32 * 8)]


class UsageV0(c.Structure):
    _fields_ = [("uuid", c.c_uint8 * 16), ("cpu_wakeups_pageins", U64 * 5),
                ("wired", U64), ("resident", U64), ("phys_footprint", U64),
                ("start", U64), ("exit", U64)]


@dataclass(frozen=True)
class Process:
    pid: int
    ppid: int
    pgid: int
    name: str
    # Set only for an image in a test app bundle, including detached crash handlers.
    app: str = ""


HEAVY = {"cargo", "rustc", "xcodebuild", "swift-frontend", "clang", "clang++", "ninja",
         "chromedriver", "safaridriver", "geckodriver", "stress", "stress-ng", "WebDriverAgent"}


def quiet(table: dict[int, Process], included=()) -> None:
    for p in table.values():
        if p.pid in included:
            continue
        if p.app or p.name in HEAVY or p.name in {"Odin", "Google Chrome"}:
            raise RuntimeError(f"defer trials, competing process {p.name} (PID {p.pid})")


class Attribution:
    """Track root, its session group, descendants and helpers that outlive a parent."""

    def __init__(self, root: int, app: str):
        self.root, self.app = root, app
        self.seen = {}

    def snapshot(self, table: dict[int, Process], usage) -> dict:
        root = self.root
        require(root in table and table[root].pgid == root, "lost isolated browser root")
        # PID reuse must never transfer the old browser's claim to a new process.
        cached = {}
        for pid in self.seen.keys() & table.keys():
            cached[pid] = usage(pid)
        keep = {pid for pid, (_, birth) in cached.items() if self.seen[pid] == birth}
        require(not self.seen or root in keep, "browser root PID was reused")
        members = {root: "root"}
        for pid, proc in table.items():
            if pid == root:
                continue
            if proc.pgid == root:
                members[pid] = "group"
            elif pid in keep:
                members[pid] = "tracked"
            elif proc.app == self.app and proc.name != table[root].name:
                members[pid] = "bundle"
        while True:
            children = {p.pid: "child" for p in table.values()
                        if p.ppid in members and p.pid not in members}
            if not children:
                break
            members.update(children)
        quiet(table, members)
        rows = []
        for pid, source in sorted(members.items()):
            proc = table[pid]
            footprint, birth = cached[pid] if pid in cached else usage(pid)
            require(footprint > 0 and birth > 0, f"no footprint for PID {pid}")
            rows.append({"pid": pid, "ppid": proc.ppid, "pgid": proc.pgid, "start": birth,
                         "source": source, "name": proc.name, "bytes": footprint})
        self.seen = {row["pid"]: row["start"] for row in rows}
        require(all(birth >= self.seen[root] for birth in self.seen.values()),
                "attributed helper predates the browser")
        return {"bytes": sum(row["bytes"] for row in rows), "processes": rows}


def command(*args):
    return subprocess.check_output(args, text=True, timeout=5, env={**os.environ, "LC_ALL": "C"})


def host() -> dict:
    def sysctl(name):
        return command("/usr/sbin/sysctl", "-n", name).strip()

    # Match a single boot without recording host names, account names or a serial number.
    return {"system": "Darwin", "os": platform.mac_ver()[0], "arch": platform.machine(),
            "model": sysctl("hw.model"), "ram": int(sysctl("hw.memsize")),
            "boot": hashlib.sha256(sysctl("kern.boottime").encode()).hexdigest()}


def power() -> dict:
    source = command("/usr/bin/pmset", "-g", "batt").splitlines()[0]
    require("AC Power" in source or "Battery Power" in source, "unknown power source")
    modes = re.findall(r"(?m)^\s*(lowpowermode|highpowermode|powermode)\s+(\d+)",
                       command("/usr/bin/pmset", "-g"))
    return {"source": "AC" if "AC Power" in source else "battery", "modes": dict(modes)}


class Screen:
    """Read only session flags and the main display sleep flag. No window capture."""

    def __init__(self):
        base = "/System/Library/Frameworks/"
        cg = c.CDLL(base + "CoreGraphics.framework/CoreGraphics")
        cf = c.CDLL(base + "CoreFoundation.framework/CoreFoundation")
        ptr = c.c_void_p

        def bind(fn, result, *args):
            fn.restype, fn.argtypes = result, args
            return fn

        self.copy = bind(cg.CGSessionCopyCurrentDictionary, ptr)
        self.main_display = bind(cg.CGMainDisplayID, U32)
        self.asleep = bind(cg.CGDisplayIsAsleep, U32, U32)
        self.release = bind(cf.CFRelease, None, ptr)
        self.string = bind(cf.CFStringCreateWithCString, ptr, ptr, c.c_char_p, U32)
        self.lookup = bind(cf.CFDictionaryGetValue, ptr, ptr, ptr)
        self.type_id = bind(cf.CFGetTypeID, c.c_ulong, ptr)
        self.boolean_id = bind(cf.CFBooleanGetTypeID, c.c_ulong)()
        self.boolean = bind(cf.CFBooleanGetValue, c.c_ubyte, ptr)
        self.number_id = bind(cf.CFNumberGetTypeID, c.c_ulong)()
        self.number = bind(cf.CFNumberGetValue, c.c_ubyte, ptr, c.c_long, ptr)

    def flag(self, session, name):
        key = self.string(None, name, 0x08000100)  # kCFStringEncodingUTF8
        require(key, "cannot create session flag key")
        try:
            value = self.lookup(session, key)
        finally:
            self.release(key)
        if not value:
            return None
        kind = self.type_id(value)
        if kind == self.boolean_id:
            return bool(self.boolean(value))
        if kind == self.number_id:
            result = c.c_int32()
            if self.number(value, 3, c.byref(result)) and result.value in (0, 1):
                return bool(result.value)  # kCFNumberSInt32Type
        raise RuntimeError("defer trials, unknown session flag")

    def check(self):
        session = self.copy()
        if not session:
            raise RuntimeError("defer trials, no graphical session")
        try:
            if self.flag(session, b"CGSSessionScreenIsLocked"):
                raise RuntimeError("defer trials, macOS screen locked")
            if self.flag(session, b"kCGSessionLoginDoneKey") is not True:
                raise RuntimeError("defer trials, no logged-in graphical session")
            display = self.main_display()
            if not display or self.asleep(display):
                raise RuntimeError("defer trials, no awake main display")
        finally:
            self.release(session)


class Darwin:
    def __init__(self, executables: dict[str, Path]):
        if sys.platform != "darwin":
            raise RuntimeError("native measurements require macOS")
        self.screen = Screen()
        self.lib = c.CDLL("/usr/lib/libproc.dylib", use_errno=True)
        self.sysctl = c.CDLL(None, use_errno=True).sysctlbyname
        self.sysctl.argtypes = [c.c_char_p, c.c_void_p, c.POINTER(c.c_size_t), c.c_void_p, c.c_size_t]
        self.lib.proc_listpids.argtypes = [U32, U32, c.c_void_p, c.c_int]
        self.lib.proc_pidinfo.argtypes = [c.c_int, c.c_int, U64, c.c_void_p, c.c_int]
        self.lib.proc_pidpath.argtypes = [c.c_int, c.c_void_p, U32]
        self.lib.proc_pid_rusage.argtypes = [c.c_int, c.c_int, c.POINTER(UsageV0)]
        self.images = {str(path.resolve()): app for app, path in executables.items()}
        self.bundles = {str(p) + "/": app for path, app in self.images.items()
                        for p in Path(path).parents if p.suffix == ".app"}

    def pressure(self):
        value = U32()
        length = c.c_size_t(c.sizeof(value))
        if self.sysctl(b"kern.memorystatus_vm_pressure_level", c.byref(value),
                       c.byref(length), None, 0) or length.value != c.sizeof(value):
            raise OSError(c.get_errno(), "cannot check Darwin memory pressure")
        # This sysctl returns the *dispatch* bit mask, not XNU's internal enum.
        if value.value != 1:
            raise RuntimeError(f"defer trials, memory pressure flag {value.value}")
        return value.value

    def usage(self, pid):
        info = UsageV0()
        if self.lib.proc_pid_rusage(pid, 0, c.byref(info)):
            raise OSError(c.get_errno(), f"cannot read physical footprint of PID {pid}")
        return info.phys_footprint, info.start

    def processes(self):
        # PROC_UID_ONLY. No command lines, environment variables or unrelated profile paths.
        count = 1024
        while True:
            pids = (c.c_int * count)()
            size = self.lib.proc_listpids(4, os.getuid(), pids, c.sizeof(pids))
            require(size > 0 and size % 4 == 0, "cannot enumerate local processes")
            if size < c.sizeof(pids):
                break
            count *= 2
        table = {}
        buf = c.create_string_buffer(4096)
        for pid in pids[:size // 4]:
            if pid <= 0:
                continue
            item = ShortBSD()
            read = self.lib.proc_pidinfo(pid, 13, 0, c.byref(item), c.sizeof(item))
            if not read and c.get_errno() in {errno.ESRCH, errno.ENOENT}:
                continue
            require(read == c.sizeof(item) and item.pid == pid, f"missing process info for {pid}")
            if item.status == 5:  # SZOMB
                continue
            image = ""
            if self.lib.proc_pidpath(pid, buf, len(buf)) > 0:
                image = os.fsdecode(buf.value)
            app = self.images.get(image) or next((a for path, a in self.bundles.items()
                                                  if image.startswith(path)), "")
            name = item.comm.decode(errors="replace")
            table[pid] = Process(pid, item.ppid, item.pgid, name, app)
        return table

    def check(self):
        self.pressure()
        quiet(self.processes())
        self.screen.check()
        return power()

    def sample(self, owner: Attribution):
        pressure = self.pressure()
        self.screen.check()
        try:
            snapshot = owner.snapshot(self.processes(), self.usage)
        except OSError as exc:
            if exc.errno not in {errno.ESRCH, errno.ENOENT}:
                raise
            # A helper exited during enumeration. Retake the *whole* point once.
            snapshot = owner.snapshot(self.processes(), self.usage)
        return {"pressure": pressure, **snapshot}
