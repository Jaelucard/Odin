from contextlib import contextmanager, redirect_stdout
import ctypes
from ctypes import wintypes
import errno
from io import StringIO
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from unittest.mock import patch

import bench.temporary as temporary
from bench.temporary import _cleanup, owned_directory
import checks.adapter as adapter

INVALID_HANDLE_VALUE = ctypes.c_void_p(-1).value
GENERIC_READ = 0x80000000
GENERIC_WRITE = 0x40000000
CREATE_ALWAYS = 2
FILE_ATTRIBUTE_NORMAL = 0x80


def _open_exclusive_handle(path):
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.CreateFileW.argtypes = [
        wintypes.LPCWSTR,
        wintypes.DWORD,
        wintypes.DWORD,
        wintypes.LPVOID,
        wintypes.DWORD,
        wintypes.DWORD,
        wintypes.HANDLE,
    ]
    kernel32.CreateFileW.restype = wintypes.HANDLE
    kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel32.CloseHandle.restype = wintypes.BOOL
    handle = kernel32.CreateFileW(
        str(path),
        GENERIC_READ | GENERIC_WRITE,
        0,
        None,
        CREATE_ALWAYS,
        FILE_ATTRIBUTE_NORMAL,
        None,
    )
    if not handle or handle == INVALID_HANDLE_VALUE:
        raise ctypes.WinError(ctypes.get_last_error())
    return kernel32, handle


class TemporaryDirectoryCleanupTests(unittest.TestCase):
    def test_rejects_arbitrary_paths_and_invalid_options(self):
        for bad in ("C:\\temp", Path("."), None, object()):
            with self.assertRaises(TypeError):
                _cleanup(bad)
        ignored = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        try:
            with self.assertRaises(ValueError):
                _cleanup(ignored)
        finally:
            ignored.cleanup()
        for kwargs in (
            {"timeout": -0.1},
            {"timeout": 10.1},
            {"timeout": True},
            {"interval": 0},
            {"interval": -0.1},
            {"interval": False},
        ):
            with self.assertRaises(ValueError):
                with owned_directory(**kwargs):
                    pass
        with self.assertRaises(TypeError):
            with owned_directory(prefix=b"odin-"):
                pass

    def test_yields_string_verifies_removal_and_leaves_sibling_untouched(self):
        with tempfile.TemporaryDirectory() as outer:
            sibling = Path(outer) / "sibling-dir"
            sibling.mkdir()
            marker = sibling / "keep.txt"
            marker.write_text("keep", encoding="utf-8")
            with owned_directory(prefix="odin-unit-", dir=outer) as temp:
                self.assertIs(type(temp), str)
                self.assertTrue(Path(temp).name.startswith("odin-unit-"))
                nested = Path(temp) / "a" / "b"
                nested.mkdir(parents=True)
                (nested / "item.bin").write_bytes(b"payload")
            with self.assertRaises(FileNotFoundError):
                os.lstat(temp)
            self.assertEqual(marker.read_text(encoding="utf-8"), "keep")

    @unittest.skipUnless(sys.platform == "win32", "requires Windows file locking")
    def test_windows_locked_nested_file_retries_until_release(self):
        with tempfile.TemporaryDirectory() as outer:
            sibling = Path(outer) / "sibling-keep"
            sibling.mkdir()
            (sibling / "stay.txt").write_text("intact", encoding="utf-8")
            kernel32 = None
            handle = None
            timer = None
            try:
                with owned_directory(prefix="odin-lock-", dir=outer, timeout=3.0, interval=0.05) as temp:
                    target = Path(temp) / "profile" / "NVIDIA" / "DXCache" / "shader.nvph"
                    target.parent.mkdir(parents=True)
                    kernel32, handle = _open_exclusive_handle(target)
                    closed = threading.Event()

                    def release():
                        nonlocal handle
                        if handle is not None:
                            kernel32.CloseHandle(handle)
                            handle = None
                            closed.set()

                    timer = threading.Timer(0.25, release)
                    timer.start()
                self.assertTrue(closed.is_set())
                with self.assertRaises(FileNotFoundError):
                    os.lstat(temp)
                self.assertEqual((sibling / "stay.txt").read_text(encoding="utf-8"), "intact")
            finally:
                if timer is not None:
                    timer.cancel()
                if handle is not None and kernel32 is not None:
                    kernel32.CloseHandle(handle)

    @unittest.skipUnless(sys.platform == "win32", "requires Windows file locking")
    def test_windows_open_file_retries_until_release(self):
        with tempfile.TemporaryDirectory() as outer:
            stream = None
            timer = None
            try:
                with owned_directory(prefix="odin-open-", dir=outer, timeout=3.0, interval=0.05) as temp:
                    target = Path(temp) / "nested" / "cache.dat"
                    target.parent.mkdir(parents=True)
                    stream = open(target, "wb")
                    stream.write(b"busy")
                    stream.flush()

                    def release():
                        nonlocal stream
                        if stream is not None:
                            stream.close()
                            stream = None

                    timer = threading.Timer(0.2, release)
                    timer.start()
                with self.assertRaises(FileNotFoundError):
                    os.lstat(temp)
            finally:
                if timer is not None:
                    timer.cancel()
                if stream is not None:
                    stream.close()

    @unittest.skipUnless(sys.platform == "win32", "requires Windows file locking")
    def test_windows_bounded_deadline_failure_then_clean(self):
        with tempfile.TemporaryDirectory() as outer:
            sibling = Path(outer) / "sibling-stay"
            sibling.mkdir()
            (sibling / "ok.txt").write_text("yes", encoding="utf-8")
            kernel32 = None
            handle = None
            leaked = None
            try:
                start = time.monotonic()
                with self.assertRaises(PermissionError) as ctx:
                    with owned_directory(prefix="odin-expire-", dir=outer, timeout=0.25, interval=0.05) as temp:
                        leaked = temp
                        target = Path(temp) / "deep" / "locked.nvph"
                        target.parent.mkdir(parents=True)
                        kernel32, handle = _open_exclusive_handle(target)
                elapsed = time.monotonic() - start
                self.assertIn(ctx.exception.winerror, (5, 32, 33, 145, 1224))
                self.assertGreaterEqual(elapsed, 0.2)
                self.assertLess(elapsed, 2.0)
                self.assertTrue(os.path.exists(leaked))
                self.assertEqual((sibling / "ok.txt").read_text(encoding="utf-8"), "yes")
            finally:
                if handle is not None and kernel32 is not None:
                    kernel32.CloseHandle(handle)
                if leaked is not None and os.path.exists(leaked):
                    shutil.rmtree(leaked)
            with self.assertRaises(FileNotFoundError):
                os.lstat(leaked)

    def _detach_after(self, action):
        def fake_cleanup(directory):
            directory._finalizer.detach()
            return action(directory)
        return fake_cleanup

    def test_unrelated_errors_propagate_immediately(self):
        errors = [
            OSError(errno.EINVAL, "invalid argument"),
            ValueError("unexpected cleanup bug"),
        ]
        if sys.platform == "win32":
            errors.append(PermissionError(errno.EACCES, "non-winerror denied"))
            errors.append(OSError(errno.EINVAL, "invalid parameter", None, 87))
        for err in errors:
            created = None
            calls = 0

            def fail(directory, error=err):
                nonlocal calls
                calls += 1
                raise error

            with patch.object(tempfile.TemporaryDirectory, "cleanup", autospec=True, side_effect=self._detach_after(fail)):
                with patch.object(temporary.time, "sleep") as sleep_mock:
                    with self.assertRaises(type(err)):
                        with owned_directory(prefix="odin-err-", timeout=1.0, interval=0.05) as temp:
                            created = temp
                    self.assertEqual(calls, 1)
                    sleep_mock.assert_not_called()
            if created is not None and os.path.exists(created):
                shutil.rmtree(created)

    @unittest.skipUnless(sys.platform == "win32", "requires Windows transient error codes")
    def test_windows_transient_codes_retry_and_succeed(self):
        real_cleanup = tempfile.TemporaryDirectory.cleanup
        transient_errors = [
            PermissionError(errno.EACCES, "access denied", "x", 5),
            PermissionError(errno.EACCES, "sharing violation", "x", 32),
            PermissionError(errno.EACCES, "lock violation", "x", 33),
            OSError(errno.ENOTEMPTY, "dir not empty", "x", 145),
            OSError(errno.EACCES, "user mapped", "x", 1224),
            OSError(errno.ENOTEMPTY, "not empty"),
        ]
        for err in transient_errors:
            attempts = 0

            def flaky(directory, error=err):
                nonlocal attempts
                attempts += 1
                if attempts == 1:
                    raise error
                real_cleanup(directory)

            with patch.object(tempfile.TemporaryDirectory, "cleanup", autospec=True, side_effect=flaky):
                with owned_directory(prefix="odin-trans-", timeout=1.0, interval=0.01) as temp:
                    pass
            self.assertEqual(attempts, 2)
            with self.assertRaises(FileNotFoundError):
                os.lstat(temp)

    def test_non_windows_does_not_retry_enotempty(self):
        created = None
        err = OSError(errno.ENOTEMPTY, "directory not empty")
        calls = 0

        def fail(directory):
            nonlocal calls
            calls += 1
            raise err

        with patch.object(temporary.sys, "platform", "linux"):
            with patch.object(tempfile.TemporaryDirectory, "cleanup", autospec=True, side_effect=self._detach_after(fail)):
                with patch.object(temporary.time, "sleep") as sleep_mock:
                    with self.assertRaises(OSError):
                        with owned_directory(prefix="odin-posix-", timeout=1.0, interval=0.05) as temp:
                            created = temp
                    self.assertEqual(calls, 1)
                    sleep_mock.assert_not_called()
        if created is not None and os.path.exists(created):
            shutil.rmtree(created)

    def test_lstat_verification_fails_when_directory_remains(self):
        created = None
        with patch.object(
            tempfile.TemporaryDirectory,
            "cleanup",
            autospec=True,
            side_effect=self._detach_after(lambda directory: None),
        ):
            with self.assertRaises(OSError) as ctx:
                with owned_directory(prefix="odin-lstat-", timeout=0.12, interval=0.04) as temp:
                    created = temp
        self.assertEqual(ctx.exception.errno, errno.ENOTEMPTY)
        if created is not None and os.path.exists(created):
            shutil.rmtree(created)

    def test_primary_exception_preserved_with_cleanup_note(self):
        created = None
        cleanup_err = OSError(errno.EINVAL, "cleanup broke")

        def fail(directory):
            raise cleanup_err

        with patch.object(tempfile.TemporaryDirectory, "cleanup", autospec=True, side_effect=self._detach_after(fail)):
            with self.assertRaises(RuntimeError) as ctx:
                with owned_directory(prefix="odin-note-", timeout=0.2, interval=0.05) as temp:
                    created = temp
                    raise RuntimeError("primary failure")
        self.assertEqual(str(ctx.exception), "primary failure")
        notes = getattr(ctx.exception, "__notes__", [])
        self.assertTrue(any("temporary directory cleanup failed" in note and "cleanup broke" in note for note in notes))
        if created is not None and os.path.exists(created):
            shutil.rmtree(created)

    @unittest.skipUnless(sys.platform == "win32", "requires Windows file locking")
    def test_windows_primary_exception_preserved_when_locked_cleanup_fails(self):
        with tempfile.TemporaryDirectory() as outer:
            kernel32 = None
            handle = None
            leaked = None
            try:
                with self.assertRaises(RuntimeError) as ctx:
                    with owned_directory(prefix="odin-both-", dir=outer, timeout=0.15, interval=0.05) as temp:
                        leaked = temp
                        target = Path(temp) / "sub" / "busy.nvph"
                        target.parent.mkdir(parents=True)
                        kernel32, handle = _open_exclusive_handle(target)
                        raise RuntimeError("workflow failed first")
                self.assertEqual(str(ctx.exception), "workflow failed first")
                notes = getattr(ctx.exception, "__notes__", [])
                self.assertTrue(
                    any("temporary directory cleanup failed" in note and "PermissionError" in note for note in notes)
                )
            finally:
                if handle is not None and kernel32 is not None:
                    kernel32.CloseHandle(handle)
                if leaked is not None and os.path.exists(leaked):
                    shutil.rmtree(leaked)

    def test_adapter_records_failed_row_on_cleanup_failure(self):
        with tempfile.TemporaryDirectory() as outer:
            lib = Path(outer) / "fake_engine.dll"
            lib.write_bytes(b"fake-engine")
            out_dir = Path(outer) / "report"

            @contextmanager
            def failing_owned_directory(prefix=None):
                with tempfile.TemporaryDirectory(prefix=prefix, dir=outer) as root:
                    yield root
                raise PermissionError(errno.EACCES, "busy file", "locked.nvph")

            completed = subprocess.CompletedProcess(
                args=["python"],
                returncode=0,
                stdout=b'ODIN-CHECK {"step":"exit","value":true}\n',
                stderr=b"",
            )
            argv = [
                "checks.adapter",
                "--library",
                str(lib),
                "--revision",
                "a" * 40,
                "--out",
                str(out_dir),
                "--case",
                "input",
                "history",
            ]
            with (
                patch.object(sys, "argv", argv),
                patch.object(adapter, "owned_directory", side_effect=failing_owned_directory),
                patch.object(adapter.subprocess, "run", return_value=completed),
                redirect_stdout(StringIO()),
            ):
                code = adapter.main()
            self.assertEqual(code, 1)
            rows = [
                json.loads(line)
                for line in (out_dir / "adapter.jsonl").read_text(encoding="utf-8").splitlines()
            ]
            self.assertEqual([row["case"] for row in rows], ["input", "history"])
            for row in rows:
                self.assertEqual(row["outcome"], "failed")
                self.assertEqual(row["exit"], 0)
                self.assertIn("cleanup failed:", row["error"])

    def test_adapter_records_timeout_and_cleanup_failure_together(self):
        with tempfile.TemporaryDirectory() as outer:
            lib = Path(outer) / "fake_engine.dll"
            lib.write_bytes(b"fake-engine")
            out_dir = Path(outer) / "report-timeout"

            @contextmanager
            def failing_owned_directory(prefix=None):
                with tempfile.TemporaryDirectory(prefix=prefix, dir=outer) as root:
                    yield root
                raise PermissionError(errno.EACCES, "busy file", "locked.nvph")

            argv = [
                "checks.adapter",
                "--library",
                str(lib),
                "--revision",
                "b" * 40,
                "--out",
                str(out_dir),
                "--case",
                "input",
            ]
            with (
                patch.object(sys, "argv", argv),
                patch.object(adapter, "owned_directory", side_effect=failing_owned_directory),
                patch.object(
                    adapter.subprocess,
                    "run",
                    side_effect=subprocess.TimeoutExpired(cmd=["python"], timeout=70),
                ),
                redirect_stdout(StringIO()),
            ):
                code = adapter.main()
            self.assertEqual(code, 1)
            rows = [
                json.loads(line)
                for line in (out_dir / "adapter.jsonl").read_text(encoding="utf-8").splitlines()
            ]
            self.assertEqual(len(rows), 1)
            self.assertEqual(rows[0]["outcome"], "failed")
            self.assertIn("process timeout", rows[0]["error"])
            self.assertIn("cleanup failed:", rows[0]["error"])
