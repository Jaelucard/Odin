from contextlib import nullcontext
import ctypes as c
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch
import uuid

from bench import native_windows as windows, protocol, win32
from bench.protocol import (
    WINDOWS_MAX_LOAD, WINDOWS_MIN_AVAILABLE, WINDOWS_RESAMPLE_MS, digest, odin_components,
)


def make_media_prefix(root):
    media = Path(root)
    (media / "bin").mkdir(parents=True, exist_ok=True)
    (media / "lib" / "gstreamer-1.0").mkdir(parents=True, exist_ok=True)
    (media / "libexec" / "gstreamer-1.0").mkdir(parents=True, exist_ok=True)
    (media / "bin" / "gstreamer-1.0-0.dll").write_bytes(b"gst-core")
    (media / "bin" / "glib-2.0-0.dll").write_bytes(b"glib")
    (media / "lib" / "gstreamer-1.0" / "gstcoreelements.dll").write_bytes(b"plugin-core")
    (media / "libexec" / "gstreamer-1.0" / "gst-plugin-scanner.exe").write_bytes(b"scanner")
    return media


class FakeClock:
    def __init__(self, start=0.0):
        self.now = start

    def monotonic(self):
        return self.now

    def sleep(self, seconds):
        self.now += seconds


class WindowsCollector(unittest.TestCase):
    def setUp(self):
        self.table = {10: windows.Process(10, 3, "Odin.exe"), 11: windows.Process(11, 10, "helper.exe"),
                      12: windows.Process(12, 3, "explorer.exe")}
        self.owner = windows.WindowsAttribution(10, "odin", 44)
        self.pids = self.enterContext(patch("bench.native_windows.job_pids", return_value={10, 11}))
        self.native = object.__new__(windows.Windows)
        self.native.images = set()
        self.native.screen = Mock()
        self.native.clock = FakeClock()

    def test_job_membership_bytes_birth_and_quiet(self):
        def usage(pid, job):
            self.assertEqual(job, 44)
            return pid * 1000, pid * 2000, pid * 500, pid * 10

        point = self.owner.snapshot(self.table, usage)
        self.assertEqual(point["bytes"], 21000)
        self.assertEqual([p["source"] for p in point["processes"]], ["root", "job"])
        self.assertEqual(sum(p["private_bytes"] for p in point["processes"]), 42000)
        self.assertEqual(sum(p["shared_commit"] for p in point["processes"]), 10500)
        zero_shared = self.owner.snapshot(self.table, lambda pid, job: (pid * 1000, pid * 2000, 0, pid * 10))
        self.assertEqual([p["shared_commit"] for p in zero_shared["processes"]], [0, 0])
        with self.assertRaisesRegex(ValueError, "reused"):
            self.owner.snapshot(self.table, lambda pid, job: (1, 2, 0, pid * 20))
        with self.assertRaisesRegex(ValueError, "predates"):
            self.owner.snapshot(self.table, lambda pid, job: (1, 2, 0, 110 - pid))
        with self.assertRaisesRegex(ValueError, "missing memory"):
            self.owner.snapshot(self.table, lambda pid, job: (1, 0, 0, 100))
        with self.assertRaisesRegex(ValueError, "missing memory"):
            self.owner.snapshot(self.table, lambda pid, job: (1, 2, -1, 100))
        self.pids.return_value = {11}
        with self.assertRaisesRegex(ValueError, "root"):
            self.owner.snapshot(self.table, usage)
        with self.assertRaisesRegex(ValueError, "Job Object"):
            windows.WindowsAttribution(10, "odin", None)

    def test_retry_bounded_resample_churn_and_competing_gate(self):
        self.native.pressure = Mock(return_value={"pressure": 1})
        self.native.processes = Mock(return_value=self.table)
        self.native.usage = Mock(side_effect=[
            (10, 20, 5, 1), ProcessLookupError("gone"),
            (10, 20, 5, 1), ProcessLookupError("gone-again"),
            (11, 22, 6, 1),
        ])
        self.pids.side_effect = [{10, 11}, {10, 11}, {10}, {10}]
        sample = self.native.sample(self.owner)
        self.assertEqual(sample["bytes"], 11)
        self.assertEqual(sample["retries"], 2)
        self.assertEqual(self.native.processes.call_count, 3)

        self.pids.side_effect = [{10}, {10}]
        self.native.usage.side_effect = PermissionError("inaccessible")
        with self.assertRaises(PermissionError):
            self.native.sample(self.owner)
        self.assertEqual(self.native.processes.call_count, 4)

        self.native.clock = FakeClock()
        alternating = iter([{10}, {10, 11}] * 100)
        self.pids.side_effect = lambda job: next(alternating)
        self.native.usage.side_effect = lambda pid, job: (12, 23, 4, 1)
        with self.assertRaisesRegex(ProcessLookupError, "changed"):
            self.native.sample(self.owner)
        self.assertGreaterEqual(self.native.clock.now, WINDOWS_RESAMPLE_MS / 1000)
        self.assertLessEqual(self.native.clock.now, WINDOWS_RESAMPLE_MS / 1000 + 0.005)

    def test_distinguish_transient_vanished_helper_from_real_competitor(self):
        self.native.pressure = Mock(return_value={"pressure": 1})
        self.native.images = {"chrome.exe"}
        transient = {
            10: windows.Process(10, 3, "chrome.exe"),
            50: windows.Process(50, 10, "chrome.exe"),
        }
        settled = {10: windows.Process(10, 3, "chrome.exe")}
        self.native.processes = Mock(side_effect=[transient, settled])
        self.native.usage = Mock(return_value=(100, 200, 30, 1))
        self.pids.side_effect = [{10}, {10}, {10}, {10}]
        self.native.competing = Mock(return_value="vanished")
        sample = self.native.sample(self.owner)
        self.assertEqual(sample["retries"], 1)
        self.assertEqual(sample["bytes"], 100)
        self.native.competing.assert_called_once_with(transient[50], 44)

        self.native.processes = Mock(return_value={
            10: windows.Process(10, 3, "chrome.exe"),
            99: windows.Process(99, 1, "chrome.exe"),
        })
        self.pids.side_effect = [{10}, {10}]
        self.native.competing = Mock(return_value="competing")
        with self.assertRaisesRegex(RuntimeError, "competing process chrome.exe"):
            self.native.sample(self.owner)
        self.assertEqual(self.native.processes.call_count, 1)

        self.native.processes = Mock(return_value={
            10: windows.Process(10, 3, "chrome.exe"),
            88: windows.Process(88, 1, "rust-lld.exe"),
        })
        self.pids.side_effect = [{10}, {10}]
        self.native.competing = Mock(return_value="vanished")
        with self.assertRaisesRegex(RuntimeError, "competing process rust-lld.exe"):
            self.native.sample(self.owner)
        self.native.competing.assert_not_called()

    def test_competing_probe_classifies_vanished_job_and_live(self):
        api = Mock()
        proc = windows.Process(50, 10, "chrome.exe")
        with patch.object(windows, "api", api), patch.object(win32, "api", api), \
                patch.object(c, "get_last_error", create=True, return_value=win32.ERROR_INVALID_PARAMETER):
            api.OpenProcess.return_value = 0
            self.assertEqual(self.native.competing(proc, 44), "vanished")
        with patch.object(windows, "api", api), patch.object(win32, "api", api), \
                patch.object(c, "get_last_error", create=True, return_value=win32.ERROR_ACCESS_DENIED):
            api.OpenProcess.return_value = 0
            self.assertEqual(self.native.competing(proc, 44), "competing")
        with patch.object(windows, "api", api), patch.object(win32, "api", api):
            api.OpenProcess.return_value = 77
            api.CloseHandle.return_value = 1

            def in_job(h, job, out):
                c.cast(out, c.POINTER(win32.BOOL))[0] = 1
                return 1

            api.IsProcessInJob.side_effect = in_job
            self.assertEqual(self.native.competing(proc, 44), "job")

            def not_in_job(h, job, out):
                c.cast(out, c.POINTER(win32.BOOL))[0] = 0
                return 1

            def exited(h, start, end, kernel, user):
                c.cast(end, c.POINTER(win32.QWORD))[0] = 12345
                return 1

            api.IsProcessInJob.side_effect = not_in_job
            api.GetProcessTimes.side_effect = exited
            self.assertEqual(self.native.competing(proc, 44), "vanished")

            def alive(h, start, end, kernel, user):
                c.cast(end, c.POINTER(win32.QWORD))[0] = 0
                return 1

            api.GetProcessTimes.side_effect = alive
            self.assertEqual(self.native.competing(proc, 44), "competing")

    def test_pressure_gates_low_signal_physical_headroom_and_load(self):
        self.assertEqual(WINDOWS_MAX_LOAD, 80)
        self.assertEqual(WINDOWS_MIN_AVAILABLE, 2 * 1024 * 1024 * 1024)
        api = Mock()
        api.CreateMemoryResourceNotification.return_value = 99
        status = SimpleNamespace(load=WINDOWS_MAX_LOAD, available=WINDOWS_MIN_AVAILABLE)
        with patch.object(windows, "api", api), patch.object(win32, "api", api), \
                patch.object(windows, "memory", return_value=status):
            point = self.native.pressure()
            self.assertEqual(point["pressure"], 1)
            status.load += 1
            with self.assertRaisesRegex(RuntimeError, "pressure"):
                self.native.pressure()
            status.load -= 1
            status.available -= 1
            with self.assertRaisesRegex(RuntimeError, "pressure"):
                self.native.pressure()
            status.available += 1

            def low(notification, output):
                c.cast(output, c.POINTER(win32.BOOL))[0] = 1
                return True

            api.QueryMemoryResourceNotification.side_effect = low
            with self.assertRaisesRegex(RuntimeError, "low=1"):
                self.native.pressure()
            self.assertEqual(api.CloseHandle.call_count, 4)

    def test_locked_disconnected_and_competing_sessions(self):
        screen = windows.Screen()
        screen.active, screen.desktop, screen.saver = Mock(), Mock(), Mock()
        for active, desktop, saver in ((False, "Default", False), (True, "Winlogon", False),
                                        (True, "Default", True)):
            screen.active.return_value = active
            screen.desktop.return_value = desktop
            screen.saver.return_value = saver
            with self.assertRaisesRegex(RuntimeError, "defer"):
                screen.check()
        screen.saver.return_value = False
        screen.check()
        self.native.pressure = Mock(return_value={"pressure": 1})
        self.native.processes = Mock(return_value={})
        self.native.screen.check.side_effect = RuntimeError("locked")
        with self.assertRaisesRegex(RuntimeError, "locked"):
            self.native.sample(self.owner)
        self.native.processes.assert_not_called()
        for name in ("CHROME.exe", "OdIn.Exe", "CL.exe", "rustc.EXE", "rust-lld.exe",
                     "sccache.EXE", "servoshell.exe", "MsBuild.exe", "custom.EXE"):
            with self.assertRaisesRegex(RuntimeError, "competing"):
                windows.quiet({1: windows.Process(1, 0, name)}, extra={"custom.exe"})
        windows.quiet(self.table, included={10})

    def test_timed_clock_requires_python_313_and_qpc(self):
        qpc = SimpleNamespace(implementation="QueryPerformanceCounter()", monotonic=True,
                              adjustable=False, resolution=1e-7)
        gtc = SimpleNamespace(implementation="GetTickCount64()", monotonic=True,
                              adjustable=False, resolution=0.015625)
        with patch.object(windows.sys, "version_info", (3, 13, 14, "final", 0)), \
                patch.object(windows.time, "get_clock_info", return_value=qpc):
            info = windows.timed_clock()
            self.assertEqual(info, {
                "python": "3.13.14", "implementation": "QueryPerformanceCounter()",
                "monotonic": True, "adjustable": False, "resolution_s": 1e-7,
            })
        with patch.object(windows.sys, "version_info", (3, 12, 13, "final", 0)), \
                patch.object(windows.time, "get_clock_info", return_value=qpc):
            with self.assertRaisesRegex(ValueError, "3.13"):
                windows.timed_clock()
        for bad in (
            gtc,
            SimpleNamespace(implementation="QueryPerformanceCounter()", monotonic=True,
                            adjustable=False, resolution=0.002),
            SimpleNamespace(implementation="QueryPerformanceCounter()", monotonic=True,
                            adjustable=False, resolution=0.0),
            SimpleNamespace(implementation="QueryPerformanceCounter()", monotonic=False,
                            adjustable=False, resolution=1e-7),
            SimpleNamespace(implementation="QueryPerformanceCounter()", monotonic=True,
                            adjustable=True, resolution=1e-7),
        ):
            with patch.object(windows.sys, "version_info", (3, 13, 14, "final", 0)), \
                    patch.object(windows.time, "get_clock_info", return_value=bad):
                with self.assertRaisesRegex(ValueError, "QueryPerformanceCounter"):
                    windows.timed_clock()

    def test_boot_identity_combines_class90_and_prefetch_boot_id(self):
        state = {"guid": bytes(range(1, 17)), "boot_id": (107, 4)}
        api = Mock()

        def query(cls, buf, length, size_ptr):
            self.assertEqual(cls, 90)
            c.memmove(buf, state["guid"], 16)
            c.cast(size_ptr, c.POINTER(win32.DWORD))[0] = length
            return 0

        api.NtQuerySystemInformation.side_effect = query
        fake_reg = SimpleNamespace(
            HKEY_LOCAL_MACHINE=1, REG_DWORD=4,
            OpenKey=lambda root, path: nullcontext(path),
            QueryValueEx=lambda key, name: state["boot_id"],
        )
        with patch.object(windows, "api", api), patch.dict(sys.modules, {"winreg": fake_reg}):
            first = windows.boot_identity()
            self.assertRegex(first, r"^[0-9a-f]{64}$")
            state["boot_id"] = (108, 4)
            second = windows.boot_identity()
            self.assertNotEqual(first, second)
            state["guid"] = bytes(range(2, 18))
            third = windows.boot_identity()
            self.assertNotEqual(second, third)
            state["boot_id"] = (0, 4)
            with self.assertRaisesRegex(ValueError, "boot counter"):
                windows.boot_identity()
            state["boot_id"] = ("108", 1)
            with self.assertRaisesRegex(ValueError, "boot counter"):
                windows.boot_identity()
            state["boot_id"] = (108, 4)
            state["guid"] = b"\x00" * 16
            with self.assertRaisesRegex(ValueError, "boot identity"):
                windows.boot_identity()

    def test_global_mutex_and_execution_guard_contracts(self):
        api = Mock()
        api.CreateMutexW.return_value = 55
        api.CloseHandle.return_value = 1
        with patch.object(win32, "api", api), patch.object(c, "set_last_error", create=True), \
                patch.object(c, "get_last_error", create=True, return_value=0):
            with win32.exclusive():
                pass
            self.assertEqual(api.CreateMutexW.call_args.args[2], r"Global\OdinBenchLock")
        with patch.object(win32, "api", api), patch.object(c, "set_last_error", create=True), \
                patch.object(c, "get_last_error", create=True, return_value=win32.ERROR_ACCESS_DENIED):
            api.CreateMutexW.return_value = 0
            with self.assertRaisesRegex(RuntimeError, "another Odin benchmark"):
                with win32.exclusive():
                    self.fail("accepted denied global mutex")
        api.SetThreadExecutionState.return_value = win32.ES_CONTINUOUS
        with patch.object(win32, "api", api):
            with win32.execution_guard():
                pass
            self.assertEqual(
                [call.args[0] for call in api.SetThreadExecutionState.call_args_list],
                [win32.ES_CONTINUOUS | win32.ES_SYSTEM_REQUIRED | win32.ES_DISPLAY_REQUIRED,
                 win32.ES_CONTINUOUS],
            )
            api.SetThreadExecutionState.reset_mock()
            with self.assertRaisesRegex(ValueError, "boom"):
                with win32.execution_guard():
                    raise ValueError("boom")
            self.assertEqual(api.SetThreadExecutionState.call_args_list[-1].args[0], win32.ES_CONTINUOUS)

    def test_power_reads_effective_overlay_scheme(self):
        api = Mock()
        active_guid = uuid.UUID("381b4222-f694-41f0-9685-ff5bb260df2e")
        overlay_guid = uuid.UUID("ded574b5-45a0-4f42-8737-46345c09c238")
        active_buf = c.create_string_buffer(active_guid.bytes_le, 16)

        def status(ptr):
            state = c.cast(ptr, c.POINTER(win32.PowerState))[0]
            state.ac = 1
            state.saver = 0
            return 1

        def scheme(root, out):
            c.cast(out, c.POINTER(win32.PTR))[0] = c.addressof(active_buf)
            return 0

        def overlay(out):
            c.memmove(out, overlay_guid.bytes_le, 16)
            return 0

        api.GetSystemPowerStatus.side_effect = status
        api.PowerGetActiveScheme.side_effect = scheme
        api.PowerGetEffectiveOverlayScheme.side_effect = overlay
        with patch.object(windows, "api", api), patch.object(win32, "api", api):
            result = windows.power()
            self.assertEqual(result, {
                "source": "AC",
                "modes": {"scheme": str(active_guid), "overlay": str(overlay_guid), "battery_saver": False},
            })
            api.LocalFree.assert_called_once()

    def test_job_list_resizes_and_rejects_duplicate_pid(self):
        api = Mock()

        def query(job, kind, block, length, out):
            if length < 8 + 21 * c.sizeof(win32.SIZE):
                return False
            numbers = (win32.DWORD * 2).from_buffer(block)
            numbers[:] = (21, 21)
            (win32.SIZE * 21).from_buffer(block, 8)[:] = range(1, 22)
            return True

        api.QueryInformationJobObject.side_effect = query
        with patch.object(win32, "api", api), patch.object(c, "get_last_error", create=True, return_value=234):
            self.assertEqual(win32.job_pids(5), set(range(1, 22)))
            self.assertEqual(api.QueryInformationJobObject.call_count, 2)

            def duplicates(job, kind, block, length, out):
                (win32.DWORD * 2).from_buffer(block)[:] = (2, 2)
                (win32.SIZE * 2).from_buffer(block, 8)[:] = (9, 9)
                return True

            api.QueryInformationJobObject.side_effect = duplicates
            with self.assertRaisesRegex(ValueError, "process list"):
                win32.job_pids(5)

    def test_windows_components_bind_adjacent_dlls_media_runtime_and_stat_cache(self):
        protocol._DIGEST_CACHE.clear()
        with tempfile.TemporaryDirectory() as temp:
            base = Path(temp)
            root = base / "dist"
            root.mkdir()
            media = make_media_prefix(base / "gst")
            names = ["manifest.json", "odin_engine.dll", "odin_recovery.dll", "another.dll"]
            for name in [*names, "odin.exe"]:
                (root / name).write_bytes(name.encode())

            env = {k: v for k, v in os.environ.items() if not k.startswith(("ODIN_MEDIA_", "GST_"))}
            with patch.dict(os.environ, env, clear=True):
                with self.assertRaisesRegex(ValueError, "ODIN_MEDIA_PREFIX"):
                    odin_components(root / "odin.exe")
                with patch.dict(os.environ, {"ODIN_MEDIA_PREFIX": "relative/gst"}):
                    with self.assertRaisesRegex(ValueError, "absolute"):
                        odin_components(root / "odin.exe")
                with patch.dict(os.environ, {"ODIN_MEDIA_PREFIX": str(media), "GST_PLUGIN_PATH_1_0": str(media)}):
                    with self.assertRaisesRegex(ValueError, "GST_PLUGIN_PATH_1_0"):
                        odin_components(root / "odin.exe")
                with patch.dict(os.environ, {
                    "ODIN_MEDIA_PREFIX": str(media),
                    "GST_PLUGIN_SYSTEM_PATH_1_0": str(root),
                }):
                    with self.assertRaisesRegex(ValueError, "mismatches"):
                        odin_components(root / "odin.exe")

            with patch.dict(os.environ, {
                **env,
                "ODIN_MEDIA_PREFIX": str(media),
                "GST_PLUGIN_SYSTEM_PATH_1_0": str(media / "lib" / "gstreamer-1.0"),
                "GST_PLUGIN_SCANNER_1_0": str(media / "libexec" / "gstreamer-1.0" / "gst-plugin-scanner.exe"),
            }, clear=True):
                first = odin_components(root / "odin.exe")
                for name in names:
                    self.assertEqual(first[name], digest(root / name))
                self.assertEqual(first["media:scanner"],
                                 digest(media / "libexec" / "gstreamer-1.0" / "gst-plugin-scanner.exe"))
                self.assertRegex(first["media:bin"], r"^[0-9a-f]{64}$")
                self.assertRegex(first["media:plugins"], r"^[0-9a-f]{64}$")

                with patch("bench.protocol.digest", wraps=digest) as spy:
                    second = odin_components(root / "odin.exe")
                    self.assertEqual(second, first)
                    spy.assert_not_called()

                (media / "bin" / "glib-2.0-0.dll").write_bytes(b"glib-updated-bytes")
                third = odin_components(root / "odin.exe")
                self.assertNotEqual(third["media:bin"], first["media:bin"])
                self.assertEqual(third["media:plugins"], first["media:plugins"])

                (media / "lib" / "gstreamer-1.0" / "extra.dll").write_bytes(b"extra-plugin")
                fourth = odin_components(root / "odin.exe")
                self.assertNotEqual(fourth["media:plugins"], third["media:plugins"])

                (media / "libexec" / "gstreamer-1.0" / "gst-plugin-scanner.exe").write_bytes(b"scanner-v2")
                fifth = odin_components(root / "odin.exe")
                self.assertNotEqual(fifth["media:scanner"], fourth["media:scanner"])

                (root / "another.dll").write_bytes(b"another-v2")
                sixth = odin_components(root / "odin.exe")
                self.assertNotEqual(sixth["another.dll"], fifth["another.dll"])

                (root / "manifest.json").unlink()
                with self.assertRaises(FileNotFoundError):
                    odin_components(root / "odin.exe")

            app = base / "Odin.app" / "Contents"
            (app / "MacOS").mkdir(parents=True)
            (app / "Resources").mkdir(parents=True)
            (app / "Frameworks").mkdir(parents=True)
            (app / "MacOS" / "Odin").write_bytes(b"bin")
            (app / "Resources" / "manifest.json").write_bytes(b"{}")
            (app / "Frameworks" / "libodin_engine.dylib").write_bytes(b"eng")
            with patch.dict(os.environ, env, clear=True):
                mac = odin_components(app / "MacOS" / "Odin")
                self.assertEqual(set(mac), {"manifest.json", "libodin_engine.dylib"})


@unittest.skipUnless(sys.platform == "win32", "requires native Windows Job Objects")
class WindowsNative(unittest.TestCase):
    def test_two_owned_processes_and_private_memory(self):
        native = windows.Windows({})
        self.assertEqual(c.sizeof(win32.MemoryCounters), 96)
        self.assertEqual(win32.MemoryCounters.private_working_set.offset, 80)
        self.assertEqual(win32.MemoryCounters.shared_commit.offset, 88)
        self.assertTrue(hasattr(win32.api, "SetThreadExecutionState"))
        self.assertTrue(hasattr(win32.api, "PowerGetEffectiveOverlayScheme"))
        host_info = windows.host()
        self.assertEqual(host_info, windows.host())
        self.assertEqual(set(host_info), {"system", "os", "arch", "model", "ram", "boot"})
        self.assertEqual(host_info["system"], "Windows")
        self.assertRegex(host_info["boot"], r"^[0-9a-f]{64}$")
        pwr = windows.power()
        self.assertIn(pwr["source"], {"AC", "battery"})
        self.assertRegex(pwr["modes"]["overlay"],
                         r"^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$")
        if sys.version_info >= (3, 13):
            clk = windows.timed_clock()
            self.assertEqual(clk["implementation"], "QueryPerformanceCounter()")
            self.assertLessEqual(clk["resolution_s"], 0.001)
        else:
            with self.assertRaisesRegex(ValueError, "3.13"):
                windows.timed_clock()
        with windows.probe_session() as (root, helper, job):
            table = native.processes()
            self.assertEqual(win32.job_pids(job), {root, helper})
            self.assertEqual(table[helper].ppid, root)
            owner = windows.WindowsAttribution(root, "probe", job)
            pair = {pid: table[pid] for pid in (root, helper)}
            point = owner.snapshot(pair, native.usage)
            self.assertEqual({p["pid"] for p in point["processes"]}, {root, helper})
            self.assertEqual(point["bytes"], sum(p["bytes"] for p in point["processes"]))
            self.assertTrue(all(p["bytes"] > 0 and p["private_bytes"] > 0 and p["shared_commit"] >= 0
                                for p in point["processes"]))

    def test_job_shutdown_and_lock_release(self):
        with windows.exclusive():
            with self.assertRaisesRegex(RuntimeError, "another Odin benchmark"):
                with windows.exclusive():
                    self.fail("accepted duplicate benchmark")
        with windows.exclusive():
            with self.assertRaisesRegex(ValueError, "abort"):
                with windows.probe_session() as (root, helper, job):
                    raise ValueError("abort")
            table = windows.Windows({}).processes()
            self.assertTrue({root, helper}.isdisjoint(table))

    def test_probe_session_inside_venv_wrapper_has_exact_two_pids(self):
        repo = str(Path(__file__).resolve().parents[2])
        script = (
            "import json\n"
            "from bench import native_windows as w, win32\n"
            "with w.probe_session() as (root, helper, job):\n"
            "    pids = sorted(win32.job_pids(job))\n"
            "    print(json.dumps({'expected': sorted([root, helper]), 'actual': pids}))\n"
        )
        with tempfile.TemporaryDirectory(prefix="odin-venv-probe-") as temp:
            subprocess.check_call([sys.executable, "-m", "venv", "--without-pip", temp])
            vpy = Path(temp) / "Scripts" / "python.exe"
            out = subprocess.check_output(
                [str(vpy), "-c", script],
                env={**os.environ, "PYTHONPATH": repo},
                text=True,
                timeout=30,
            )
            payload = re.search(r"\{.*\}", out)
            self.assertIsNotNone(payload, out)
            data = protocol.strict_json(payload.group(0))
            self.assertEqual(data["actual"], data["expected"])
            self.assertEqual(len(data["actual"]), 2)

    def test_local_gst_media_prefix_digests_and_caches(self):
        media = Path(__file__).resolve().parents[2] / ".local" / "win" / "gst-1.28.10"
        if not media.is_dir():
            self.skipTest("local GStreamer prefix not present")
        protocol._DIGEST_CACHE.clear()
        first = protocol.windows_media_components(media)
        self.assertEqual(set(first), {"media:bin", "media:plugins", "media:scanner"})
        self.assertTrue(all(re.fullmatch(r"[0-9a-f]{64}", v) for v in first.values()))
        with patch("bench.protocol.digest", wraps=digest) as spy:
            second = protocol.windows_media_components(media)
            self.assertEqual(second, first)
            spy.assert_not_called()
