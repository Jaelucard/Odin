import hashlib
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import time
import unittest
import uuid

HELPER = Path(__file__).resolve().parents[1] / "scripts" / "windows-package.ps1"


def ps_quote(text):
    return "'" + str(text).replace("'", "''") + "'"


def ps_components(payloads):
    items = "; ".join(
        f"{ps_quote(name)} = {ps_quote(hashlib.sha256(data).hexdigest())}"
        for name, data in payloads.items()
    )
    return "[ordered]@{ " + items + " }"


def compact(text):
    return "".join(text.split())


@unittest.skipUnless(sys.platform == "win32", "Windows-only packaging helper")
class WindowsPackageMove(unittest.TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)

    def make_stage(self, dest_name="minimal-media", files=None):
        dest = self.root / dest_name
        stage = self.root / f"{dest_name}.staging-{uuid.uuid4().hex}"
        stage.mkdir()
        payloads = files or {"odin.exe": b"binary-payload", "build.json": b'{"ok":true}'}
        for name, data in payloads.items():
            (stage / name).write_bytes(data)
        return stage, dest, payloads

    def start_move(
        self,
        stage,
        dest,
        payloads,
        *,
        timeout=3.0,
        interval=50,
        cleanup=False,
        report_code=False,
        signal_retry=False,
    ):
        move = (
            f"Move-OdinPackage -Source {ps_quote(stage)} -Destination {ps_quote(dest)} "
            f"-Components ({ps_components(payloads)}) "
            f"-TimeoutSeconds {timeout} -IntervalMs {interval}"
        )
        body = f"try {{ {move} }} finally {{ Remove-OdinStage -Path {ps_quote(stage)} }}" if cleanup else move
        if report_code:
            body = (
                f"try {{ {body} }} catch {{ "
                "$b = $_.Exception.GetBaseException(); "
                "[Console]::Out.WriteLine('WIN32=' + ($b.HResult -band 0xFFFF)); "
                "[Console]::Out.Flush(); "
                "throw }"
            )
        sleep_hook = (
            "function Start-Sleep { "
            "[Console]::Out.WriteLine('RETRY'); [Console]::Out.Flush(); "
            "Microsoft.PowerShell.Utility\\Start-Sleep @args }; "
            if signal_retry
            else ""
        )
        script = (
            "$ErrorActionPreference = 'Stop'; "
            f". {ps_quote(HELPER)}; "
            + sleep_hook
            + "[Console]::Out.WriteLine('READY'); [Console]::Out.Flush(); "
            + body
        )
        proc = subprocess.Popen(
            ["powershell.exe", "-NoProfile", "-Command", script],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        self.addCleanup(lambda: proc.kill() if proc.poll() is None else None)
        line = proc.stdout.readline().strip()
        self.assertEqual(line, "READY")
        return proc

    def wait_retry(self, proc):
        line = proc.stdout.readline().strip()
        self.assertEqual(line, "RETRY")

    def finish(self, proc, timeout=15):
        stdout, stderr = proc.communicate(timeout=timeout)
        return proc.returncode, stdout, stderr

    def test_moves_cleanly_without_handle(self):
        stage, dest, payloads = self.make_stage()
        code, _, stderr = self.finish(self.start_move(stage, dest, payloads))
        self.assertEqual(code, 0, stderr)
        self.assertFalse(stage.exists())
        self.assertTrue(dest.is_dir())
        for name, data in payloads.items():
            self.assertEqual((dest / name).read_bytes(), data)

    def test_retries_while_child_file_is_held_and_succeeds_after_release(self):
        stage, dest, payloads = self.make_stage()
        with (stage / "odin.exe").open("rb"):
            proc = self.start_move(stage, dest, payloads, timeout=4.0, interval=50, signal_retry=True)
            self.wait_retry(proc)
            self.assertIsNone(proc.poll())
            self.assertFalse(dest.exists())
            self.assertTrue(stage.is_dir())
        code, _, stderr = self.finish(proc)
        self.assertEqual(code, 0, stderr)
        self.assertFalse(stage.exists())
        self.assertTrue(dest.is_dir())
        for name, data in payloads.items():
            self.assertEqual((dest / name).read_bytes(), data)

    def test_times_out_with_original_code_5_and_leaves_source_intact(self):
        stage, dest, payloads = self.make_stage()
        with (stage / "odin.exe").open("rb"):
            proc = self.start_move(stage, dest, payloads, timeout=0.35, interval=50, report_code=True)
            started = time.monotonic()
            code, stdout, stderr = self.finish(proc)
            elapsed = time.monotonic() - started
        self.assertNotEqual(code, 0)
        self.assertLess(elapsed, 4.0)
        self.assertIn("WIN32=5", stdout, stderr)
        self.assertTrue(stage.is_dir())
        self.assertFalse(dest.exists())
        for name, data in payloads.items():
            self.assertEqual((stage / name).read_bytes(), data)

    def test_cleanup_warning_does_not_mask_original_move_error_and_handles_race(self):
        stage, dest, payloads = self.make_stage()
        with (stage / "odin.exe").open("rb"):
            proc = self.start_move(stage, dest, payloads, timeout=0.35, interval=50, cleanup=True, report_code=True)
            code, stdout, stderr = self.finish(proc)
        self.assertNotEqual(code, 0)
        self.assertIn("WIN32=5", stdout, stderr)
        combined = compact(stdout + stderr)
        self.assertIn(compact("Could not remove staging directory"), combined)
        self.assertIn(compact(str(stage)), combined)
        self.assertFalse(dest.exists())

        race_stage = self.root / f"minimal-media.staging-{uuid.uuid4().hex}"
        script = (
            "$ErrorActionPreference = 'Stop'; "
            f". {ps_quote(HELPER)}; "
            "function Test-Path { $true }; "
            f"try {{ throw 'PRIMARY_FAILURE' }} finally {{ Remove-OdinStage -Path {ps_quote(race_stage)} }}"
        )
        race = subprocess.run(
            ["powershell.exe", "-NoProfile", "-Command", script],
            capture_output=True,
            text=True,
            timeout=15,
        )
        self.assertNotEqual(race.returncode, 0)
        self.assertIn("PRIMARY_FAILURE", race.stderr)
        self.assertIn(compact(str(race_stage)), compact(race.stdout + race.stderr))

        nested_stage, _, _ = self.make_stage(dest_name="nested")
        sub = nested_stage / "sub"
        sub.mkdir()
        kept = sub / "keep.txt"
        kept.write_text("safe", encoding="utf-8")
        nested_script = (
            "$ErrorActionPreference = 'Stop'; "
            f". {ps_quote(HELPER)}; "
            f"Remove-OdinStage -Path {ps_quote(nested_stage)}"
        )
        nested = subprocess.run(
            ["powershell.exe", "-NoProfile", "-Command", nested_script],
            capture_output=True,
            text=True,
            timeout=15,
        )
        self.assertEqual(nested.returncode, 0, nested.stderr)
        self.assertTrue(kept.is_file())
        self.assertIn(compact(str(nested_stage)), compact(nested.stdout + nested.stderr))

    def test_refuses_existing_destination_directory_and_file_immediately(self):
        stage, dest, payloads = self.make_stage()
        dest.mkdir()
        marker = dest / "marker.txt"
        marker.write_text("keep", encoding="utf-8")
        proc = self.start_move(stage, dest, payloads, timeout=5.0, interval=50)
        started = time.monotonic()
        code, _, stderr = self.finish(proc)
        elapsed = time.monotonic() - started
        self.assertNotEqual(code, 0)
        self.assertLess(elapsed, 2.5)
        self.assertIn("Refusing to replace an existing build", stderr)
        self.assertEqual(marker.read_text(encoding="utf-8"), "keep")
        self.assertEqual([p.name for p in dest.iterdir()], ["marker.txt"])
        self.assertTrue(stage.is_dir())

        file_stage, file_dest, file_payloads = self.make_stage(dest_name="minimal-file")
        file_dest.write_text("existing-file", encoding="utf-8")
        file_code, _, file_stderr = self.finish(
            self.start_move(file_stage, file_dest, file_payloads, timeout=5.0, interval=50)
        )
        self.assertNotEqual(file_code, 0)
        self.assertIn("Refusing to replace an existing build", file_stderr)
        self.assertEqual(file_dest.read_text(encoding="utf-8"), "existing-file")
        self.assertTrue(file_stage.is_dir())

    def test_refuses_if_destination_appears_during_wait(self):
        stage, dest, payloads = self.make_stage()
        marker = dest / "marker.txt"
        with (stage / "odin.exe").open("rb"):
            proc = self.start_move(stage, dest, payloads, timeout=4.0, interval=50, signal_retry=True)
            self.wait_retry(proc)
            self.assertIsNone(proc.poll())
            dest.mkdir()
            marker.write_text("appeared", encoding="utf-8")
        code, _, stderr = self.finish(proc)
        self.assertNotEqual(code, 0)
        self.assertIn("Refusing to replace an existing build", stderr)
        self.assertTrue(stage.is_dir())
        self.assertEqual(marker.read_text(encoding="utf-8"), "appeared")
        self.assertEqual([p.name for p in dest.iterdir()], ["marker.txt"])

    def test_refuses_missing_source_immediately(self):
        dest = self.root / "minimal-media"
        missing = self.root / f"minimal-media.staging-{uuid.uuid4().hex}"
        payloads = {"odin.exe": b"binary-payload"}
        proc = self.start_move(missing, dest, payloads, timeout=5.0, interval=50)
        started = time.monotonic()
        code, _, stderr = self.finish(proc)
        elapsed = time.monotonic() - started
        self.assertNotEqual(code, 0)
        self.assertLess(elapsed, 2.5)
        self.assertIn("Missing staging directory", stderr)
        self.assertFalse(dest.exists())

    def test_refuses_if_staged_component_changes_or_extra_entry_appears_during_retry(self):
        stage, dest, payloads = self.make_stage()
        with (stage / "odin.exe").open("rb"):
            proc = self.start_move(stage, dest, payloads, timeout=4.0, interval=50, signal_retry=True)
            self.wait_retry(proc)
            self.assertIsNone(proc.poll())
            (stage / "build.json").write_bytes(b'{"tampered":true}')
        code, _, stderr = self.finish(proc)
        self.assertNotEqual(code, 0)
        self.assertIn("Staged file changed before publish", stderr)
        self.assertTrue(stage.is_dir())
        self.assertFalse(dest.exists())

        extra_stage, extra_dest, extra_payloads = self.make_stage(dest_name="extra")
        with (extra_stage / "odin.exe").open("rb"):
            extra_proc = self.start_move(
                extra_stage, extra_dest, extra_payloads, timeout=4.0, interval=50, signal_retry=True
            )
            self.wait_retry(extra_proc)
            (extra_stage / "sub").mkdir()
        extra_code, _, extra_stderr = self.finish(extra_proc)
        self.assertNotEqual(extra_code, 0)
        self.assertIn("Staged files changed before publish", extra_stderr)
        self.assertTrue(extra_stage.is_dir())
        self.assertFalse(extra_dest.exists())

    def test_rejects_non_sibling_unverified_and_relative_paths(self):
        stage, dest, payloads = self.make_stage()
        other_parent = self.root / "other"
        other_parent.mkdir()
        arbitrary = self.root / "not-a-stage"
        arbitrary.mkdir()
        cases = [
            (stage, other_parent / "minimal-media"),
            (arbitrary, dest),
            (Path(os.path.relpath(stage, self.root)), dest),
        ]
        for src, dst in cases:
            with self.subTest(src=str(src), dst=str(dst)):
                code, _, _ = self.finish(self.start_move(src, dst, payloads, timeout=2.0, interval=50))
                self.assertNotEqual(code, 0)
                self.assertFalse(dst.exists())
        self.assertTrue(stage.is_dir())
        self.assertTrue(arbitrary.is_dir())
