from contextlib import ExitStack, contextmanager
import ctypes as c
from dataclasses import dataclass
import os
import subprocess
import sys
import time

from .protocol import require


DWORD, BOOL, QWORD = c.c_uint32, c.c_int32, c.c_uint64
PTR, SIZE, STR = c.c_void_p, c.c_size_t, c.c_wchar_p
ERROR_ACCESS_DENIED = 5
ERROR_MORE_DATA = 234
ERROR_ALREADY_EXISTS = 183
ERROR_INVALID_PARAMETER = 87
ERROR_NO_MORE_FILES = 18
INVALID_HANDLE = PTR(-1).value
CREATE_SUSPENDED = 0x00000004
DETACHED_PROCESS = 0x00000008
ES_SYSTEM_REQUIRED = 0x00000001
ES_DISPLAY_REQUIRED = 0x00000002
ES_CONTINUOUS = 0x80000000
JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE = 0x00002000
JOB_BASIC_PROCESS_ID_LIST = 3
JOB_EXTENDED_LIMIT_INFORMATION = 9
PROCESS_QUERY_LIMITED_INFORMATION = 0x1000


class JobLimits(c.Structure):
    _fields_ = [
        ("times", QWORD * 2), ("flags", DWORD), ("working_set", SIZE * 2),
        ("active", DWORD), ("affinity", SIZE), ("priority", DWORD), ("scheduling", DWORD),
        ("io", QWORD * 6), ("memory", SIZE * 4),
    ]


class ProcessEntry(c.Structure):
    _fields_ = [
        ("size", DWORD), ("usage", DWORD), ("pid", DWORD), ("heap", SIZE),
        ("module", DWORD), ("threads", DWORD), ("ppid", DWORD), ("priority", BOOL),
        ("flags", DWORD), ("name", c.c_wchar * 260),
    ]


class MemoryCounters(c.Structure):
    _fields_ = [
        ("cb", DWORD), ("faults", DWORD), ("peak", SIZE), ("working_set", SIZE),
        ("quotas", SIZE * 4), ("pagefile", SIZE), ("peak_pagefile", SIZE),
        ("private_commit", SIZE), ("private_working_set", SIZE), ("shared_commit", QWORD),
    ]


class MemoryStatus(c.Structure):
    _fields_ = [("length", DWORD), ("load", DWORD), ("total", QWORD), ("available", QWORD),
                ("other", QWORD * 5)]


class PowerState(c.Structure):
    _fields_ = [("ac", c.c_ubyte), ("flags", c.c_ubyte), ("percent", c.c_ubyte),
                ("saver", c.c_ubyte), ("remaining", DWORD), ("full", DWORD)]


class API:
    def __init__(self):
        require(sys.platform == "win32" and c.sizeof(PTR) == 8, "64-bit Windows required")
        kernel = c.WinDLL("kernel32", use_last_error=True)
        user = c.WinDLL("user32", use_last_error=True)
        wts = c.WinDLL("wtsapi32", use_last_error=True)
        power = c.WinDLL("powrprof", use_last_error=True)
        ntdll = c.WinDLL("ntdll", use_last_error=True)

        def bind(fn, result, *args):
            fn.restype, fn.argtypes = result, args
            setattr(self, fn.__name__, fn)

        bind(kernel.CloseHandle, BOOL, PTR)
        bind(kernel.CreateMutexW, PTR, PTR, BOOL, STR)
        bind(kernel.CreateJobObjectW, PTR, PTR, STR)
        bind(kernel.SetInformationJobObject, BOOL, PTR, DWORD, PTR, DWORD)
        bind(kernel.AssignProcessToJobObject, BOOL, PTR, PTR)
        bind(kernel.TerminateJobObject, BOOL, PTR, DWORD)
        bind(kernel.QueryInformationJobObject, BOOL, PTR, DWORD, PTR, DWORD, PTR)
        bind(kernel.IsProcessInJob, BOOL, PTR, PTR, PTR)
        bind(kernel.ResumeThread, DWORD, PTR)
        bind(kernel.CreateToolhelp32Snapshot, PTR, DWORD, DWORD)
        bind(kernel.Process32FirstW, BOOL, PTR, PTR)
        bind(kernel.Process32NextW, BOOL, PTR, PTR)
        bind(kernel.OpenProcess, PTR, DWORD, BOOL, DWORD)
        bind(kernel.GetProcessTimes, BOOL, PTR, PTR, PTR, PTR, PTR)
        bind(kernel.K32GetProcessMemoryInfo, BOOL, PTR, PTR, DWORD)
        bind(kernel.CreateMemoryResourceNotification, PTR, DWORD)
        bind(kernel.QueryMemoryResourceNotification, BOOL, PTR, PTR)
        bind(kernel.GlobalMemoryStatusEx, BOOL, PTR)
        bind(kernel.GetSystemPowerStatus, BOOL, PTR)
        bind(kernel.SetThreadExecutionState, DWORD, DWORD)
        bind(kernel.LocalFree, PTR, PTR)
        bind(power.PowerGetActiveScheme, DWORD, PTR, PTR)
        bind(power.PowerGetEffectiveOverlayScheme, DWORD, PTR)
        bind(wts.WTSQuerySessionInformationW, BOOL, PTR, DWORD, DWORD, PTR, PTR)
        bind(wts.WTSFreeMemory, None, PTR)
        bind(user.OpenInputDesktop, PTR, DWORD, BOOL, DWORD)
        bind(user.GetUserObjectInformationW, BOOL, PTR, BOOL, PTR, DWORD, PTR)
        bind(user.CloseDesktop, BOOL, PTR)
        bind(user.SystemParametersInfoW, BOOL, DWORD, DWORD, PTR, DWORD)
        bind(ntdll.NtQuerySystemInformation, BOOL, DWORD, PTR, DWORD, PTR)


api = API() if sys.platform == "win32" else None


def checked(value):
    if not value or value == INVALID_HANDLE:
        raise c.WinError(c.get_last_error())
    return value


@contextmanager
def handle(value):
    checked(value)
    try:
        yield value
    finally:
        checked(api.CloseHandle(value))


@contextmanager
def exclusive():
    c.set_last_error(0)
    mutex = api.CreateMutexW(None, False, r"Global\OdinBenchLock")
    err = c.get_last_error()
    if not mutex:
        if err == ERROR_ACCESS_DENIED:
            raise RuntimeError("another Odin benchmark owns the Windows host")
        raise c.WinError(err)
    busy = err == ERROR_ALREADY_EXISTS
    with handle(mutex):
        if busy:
            raise RuntimeError("another Odin benchmark owns the Windows host")
        yield


@contextmanager
def execution_guard():
    checked(api.SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED))
    ok = False
    try:
        yield
        ok = True
    finally:
        result = api.SetThreadExecutionState(ES_CONTINUOUS)
        if ok:
            checked(result)


def job_pids(job):
    capacity = 16
    while capacity <= 65536:
        block = c.create_string_buffer(8 + c.sizeof(SIZE) * capacity)
        if not api.QueryInformationJobObject(job, JOB_BASIC_PROCESS_ID_LIST, block, len(block), None):
            if c.get_last_error() != ERROR_MORE_DATA:
                raise c.WinError(c.get_last_error())
        else:
            assigned, count = (DWORD * 2).from_buffer(block)
            if count == assigned and count <= capacity:
                pids = set((SIZE * count).from_buffer(block, 8))
                require(len(pids) == count and 0 not in pids, "invalid job process list")
                return pids
        capacity *= 2
    raise RuntimeError("Windows job process list too large")


@dataclass
class Process:
    pid: int
    handle: int
    job: int
    reader: int
    writer: int

    def wait(self, timeout):
        import _winapi
        if _winapi.WaitForSingleObject(self.handle, round(1000 * timeout)) == _winapi.WAIT_TIMEOUT:
            raise TimeoutError("browser exit timed out")
        return _winapi.GetExitCodeProcess(self.handle)


@contextmanager
def win32_spawn(args, temp, *, chrome=False):
    import _winapi
    import msvcrt

    with ExitStack() as owned, ExitStack() as child:
        job = owned.enter_context(handle(api.CreateJobObjectW(None, None)))
        limits = JobLimits(flags=JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)
        checked(api.SetInformationJobObject(job, JOB_EXTENDED_LIMIT_INFORMATION,
                                            c.byref(limits), c.sizeof(limits)))
        input_handle, writer = _winapi.CreatePipe(None, 0)
        child.callback(_winapi.CloseHandle, input_handle)
        owned.callback(_winapi.CloseHandle, writer)
        reader, output_handle = _winapi.CreatePipe(None, 0)
        owned.callback(_winapi.CloseHandle, reader)
        child.callback(_winapi.CloseHandle, output_handle)
        null = child.enter_context(open(os.devnull, "r+b", buffering=0))
        devnull = msvcrt.get_osfhandle(null.fileno())
        std_in, std_out = (devnull, devnull) if chrome else (input_handle, output_handle)
        inherited = [input_handle, output_handle, devnull]
        for item in inherited:
            os.set_handle_inheritable(item, True)
        startup = subprocess.STARTUPINFO(
            dwFlags=subprocess.STARTF_USESTDHANDLES, hStdInput=std_in, hStdOutput=std_out,
            hStdError=devnull, lpAttributeList={"handle_list": inherited})
        if chrome:
            args = [*args[:-1], f"--remote-debugging-io-pipes={input_handle},{output_handle}", args[-1]]
        env = dict(os.environ, TMP=str(temp), TEMP=str(temp), TMPDIR=str(temp))
        proc, thread, pid, _ = _winapi.CreateProcess(
            args[0], subprocess.list2cmdline(args), None, None, True,
            CREATE_SUSPENDED | DETACHED_PROCESS, env, None, startup)
        owned.callback(_winapi.CloseHandle, proc)
        process = Process(pid, proc, job, reader, writer)
        assigned = False
        try:
            with handle(thread):
                child.close()
                checked(api.AssignProcessToJobObject(job, proc))
                assigned = True
                require(api.ResumeThread(thread) == 1, "could not resume isolated browser")
            yield process
        finally:
            if assigned:
                if job_pids(job):
                    checked(api.TerminateJobObject(job, 1))
                end = time.monotonic() + 5
                while job_pids(job):
                    if time.monotonic() >= end:
                        raise TimeoutError("Windows job did not empty")
                    time.sleep(0.01)
            else:
                _winapi.TerminateProcess(proc, 1)
            process.wait(5)
