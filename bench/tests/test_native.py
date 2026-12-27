import ctypes as c
import errno
import json
import struct
import sys
import unittest
from unittest.mock import Mock, patch

from bench.__main__ import probe_processes
from bench.native import Attribution, Darwin, Process, Screen, ShortBSD, UsageV0, quiet
from bench.trial import collect
from .controls import Clock


class Native(unittest.TestCase):
    @unittest.skipUnless(sys.platform == "darwin", "requires actual libproc and CoreGraphics")
    def test_live_ledger_for_two_owned_python_processes(self):
        # A one-point API test of two known PIDs. No browser, no trial eligibility
        # claim. The separate 'bench probe' still requires all quiet conditions.
        native = Darwin({})
        display = native.screen.main_display()
        self.assertGreater(display, 0)
        self.assertIn(native.screen.asleep(display), (0, 1))
        try:
            native.screen.check()
            screen = "awake"
        except RuntimeError as exc:
            self.assertIn(str(exc), {"defer trials, macOS screen locked",
                                      "defer trials, no awake main display"})
            screen = str(exc)
        with probe_processes() as (root, helper):
            table = native.processes()
            self.assertEqual(table[helper].ppid, root)
            pair = {pid: table[pid] for pid in (root, helper)}
            point = Attribution(root, "probe").snapshot(pair, native.usage)
            self.assertEqual({p["pid"] for p in point["processes"]}, {root, helper})
            self.assertEqual(point["bytes"], sum(p["bytes"] for p in point["processes"]))
            self.assertGreater(point["bytes"], 0)
            print(json.dumps({"kind": "api-test-python-only", "screen": screen, **point}))

    def test_block_locked_missing_and_sleeping_sessions(self):
        screen = object.__new__(Screen)
        screen.copy, screen.release = Mock(return_value=13), Mock()
        screen.main_display, screen.asleep = Mock(return_value=1), Mock(return_value=0)
        for locked in (False, None):
            screen.flag = Mock(side_effect=[locked, True])
            screen.check()
        for flags, message in [([True], "locked"), ([False, None], "logged-in"),
                               ([None, False], "logged-in"), ([False, True], "awake")]:
            screen.flag = Mock(side_effect=flags)
            screen.asleep.return_value = 1
            with self.assertRaisesRegex(RuntimeError, message):
                screen.check()
        screen.copy.return_value = None
        with self.assertRaisesRegex(RuntimeError, "no graphical"):
            screen.check()
        self.assertEqual(screen.release.call_count, 6)

    def test_session_flag_type_and_missing_key(self):
        screen = object.__new__(Screen)
        screen.string, screen.lookup, screen.release = Mock(return_value=5), Mock(return_value=6), Mock()
        screen.boolean_id, screen.number_id = 8, 9
        screen.type_id = Mock(return_value=8)
        screen.boolean = Mock(return_value=1)
        self.assertIs(screen.flag(2, b"lock"), True)
        screen.type_id.return_value = 9

        def read(value, kind, out):
            self.assertEqual((value, kind), (6, 3))
            c.cast(out, c.POINTER(c.c_int32))[0] = 0
            return 1

        screen.number = read
        self.assertIs(screen.flag(2, b"lock"), False)
        screen.type_id.return_value = 10
        with self.assertRaisesRegex(RuntimeError, "unknown"):
            screen.flag(2, b"lock")
        screen.lookup.return_value = None
        self.assertIsNone(screen.flag(2, b"lock"))
        self.assertEqual(screen.release.call_count, 4)

    def test_session_loss_during_sampling_invalidates_point(self):
        native = Mock(pressure=lambda: 1)
        native.screen.check.side_effect = RuntimeError("locked")
        with self.assertRaisesRegex(RuntimeError, "locked"):
            Darwin.sample(native, Attribution(1, "odin"))
        native.processes.assert_not_called()

    def test_read_current_user_process_table_and_bundle_helpers(self):
        native = object.__new__(Darwin)
        native.images = {"/Test/Odin": "odin"}
        native.bundles = {"/Test/Chrome.app/": "chrome"}

        def pids(kind, uid, dest, size):
            self.assertEqual((kind, uid), (4, 501))
            dest[:4] = [20, 21, 22, 23]
            return 16

        def info(pid, flavor, arg, dest, size):
            self.assertEqual((flavor, arg, size), (13, 0, 64))
            data = struct.pack("=4I16s8I", pid, 1, pid, 5 if pid == 23 else 2,
                               b"process", *([0] * 8))
            c.memmove(dest, data, len(data))
            return len(data)

        def path(pid, buf, size):
            buf.value = {20: b"/Test/Odin", 21: b"/Test/Chrome.app/Helpers/orphan",
                         22: b"/Unrelated/service"}[pid]
            return len(buf.value)

        native.lib = Mock(proc_listpids=pids, proc_pidinfo=info, proc_pidpath=path)
        with patch("bench.native.os.getuid", return_value=501, create=True):
            table = native.processes()
        self.assertEqual([p.app for p in table.values()], ["odin", "chrome", ""])
        self.assertEqual(set(table), {20, 21, 22})

    def test_apple_layout_footprint_bytes_distinct_from_resident(self):
        self.assertEqual((c.sizeof(ShortBSD), c.sizeof(UsageV0)), (64, 96))
        self.assertEqual(UsageV0.phys_footprint.offset, 72)

        def read(pid, flavor, dest):
            self.assertEqual((pid, flavor), (10, 0))
            data = struct.pack("=16s10Q", b"", 1, 2, 3, 4, 5, 6, 7777, 5368709123, 9, 0)
            c.memmove(dest, data, len(data))
            return 0

        native = object.__new__(Darwin)
        native.lib = Mock(proc_pid_rusage=read)
        self.assertEqual(native.usage(10), (5368709123, 9))
        native.lib.proc_pid_rusage = Mock(return_value=-1)
        with self.assertRaises(OSError):
            native.usage(10)

    def test_enumerate_nested_and_detached_then_reused_pids(self):
        table = {
            10: Process(10, 90, 10, "browser", "chrome"),
            11: Process(11, 10, 10, "renderer", "chrome"),
            12: Process(12, 11, 12, "gpu"),
            13: Process(13, 12, 13, "utility"),
            14: Process(14, 1, 14, "crashpad", "chrome"),
            99: Process(99, 1, 99, "renderer"),
        }
        owner = Attribution(10, "chrome")
        usage = lambda pid: (pid * 100, pid * 200)
        point = owner.snapshot(table, usage)
        self.assertEqual(point["bytes"], 6000)
        self.assertEqual([r["source"] for r in point["processes"]],
                         ["root", "group", "child", "child", "bundle"])
        table[12] = Process(12, 1, 12, "gpu")
        self.assertEqual(owner.snapshot(table, usage)["bytes"], 6000)
        # It now belongs to an unrelated process, as does that process's child.
        table.pop(13)
        self.assertEqual(owner.snapshot(table, lambda p: (1, 9000) if p == 12 else usage(p))
                         ["bytes"], 3500)
        with self.assertRaisesRegex(ValueError, "reused"):
            owner.snapshot(table, lambda p: (1, p * 999))

    def test_fail_on_wrong_group_missing_or_inaccessible_process(self):
        owner = Attribution(10, "odin")
        for table in ({}, {10: Process(10, 1, 777, "browser")}):
            with self.assertRaisesRegex(ValueError, "root"):
                owner.snapshot(table, lambda p: (100, p))
        tree = {10: Process(10, 1, 10, "browser"), 11: Process(11, 10, 10, "helper")}
        with self.assertRaisesRegex(ValueError, "footprint"):
            owner.snapshot(tree, lambda p: (0 if p == 11 else 100, p))
        stub = Mock(pressure=lambda: 1, processes=lambda: tree)
        stub.usage.side_effect = PermissionError(errno.EPERM, "denied")
        with self.assertRaises(PermissionError):
            Darwin.sample(stub, owner)

    def test_one_whole_snapshot_retry_on_verified_exit(self):
        native = Mock(pressure=lambda: 1)
        root = {1: Process(1, 0, 1, "browser")}
        native.processes.side_effect = [{**root, 2: Process(2, 1, 1, "helper")}, root]
        native.usage.side_effect = [(100, 1), OSError(errno.ESRCH, "gone"), (110, 1)]
        self.assertEqual(Darwin.sample(native, Attribution(1, "odin"))["bytes"], 110)

    def test_defer_without_stopping_competing_work(self):
        for name in ("rustc", "swift-frontend", "chromedriver", "stress-ng", "Google Chrome"):
            with self.assertRaisesRegex(RuntimeError, "defer"):
                quiet({7: Process(7, 1, 7, name)})
        quiet({7: Process(7, 1, 7, "Mail")})
        native = object.__new__(Darwin)
        for level in (0, 1, 2, 4):
            def sysctl(name, out, *args):
                c.cast(out, c.POINTER(c.c_uint32))[0] = level
                return 0
            native.sysctl = sysctl
            if level == 1:
                self.assertEqual(native.pressure(), 1)
            else:
                with self.assertRaisesRegex(RuntimeError, "pressure"):
                    native.pressure()

    def test_absolute_sampling_and_overrun(self):
        clock, samples = Clock(0), []

        def read():
            clock.sleep(0.012)
            return {"bytes": 4096}

        collect(1, 1000, read, samples, wait=clock.sleep, now=clock.monotonic)
        self.assertEqual([s["at_ms"] for s in samples], [0, 250, 500, 750])
        self.assertEqual([s["took_ms"] for s in samples], [12] * 4)
        with self.assertRaisesRegex(ValueError, "late"):
            collect(0, 1000, read, [], wait=clock.sleep, now=clock.monotonic)
        with self.assertRaisesRegex(ValueError, "enumeration"):
            collect(clock.now, 1000, lambda: clock.sleep(0.2) or {}, [], wait=clock.sleep,
                    now=clock.monotonic)
