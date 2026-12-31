import io
import json
from pathlib import Path, PureWindowsPath
import tarfile
import tempfile
import unittest
from unittest.mock import Mock, patch

from . import servo_visibility as visibility


class OverrideTests(unittest.TestCase):
    def test_cargo_paths(self):
        for source, expected in [
            (r"C:\build space\script", "C:/build space/script"),
            (r"\\?\D:\build\script", "D:/build/script"),
            (r"\\?\UNC\server\share\script", "//server/share/script"),
            (r"\\server\share\script", "//server/share/script"),
        ]:
            with self.subTest(source=source):
                self.assertEqual(visibility.cargo_path(PureWindowsPath(source)), expected)

    def test_config_is_utf8_and_lf(self):
        with tempfile.TemporaryDirectory() as temp:
            path = PureWindowsPath("\\\\?\\D:\\outil \u00e9")
            with patch.object(visibility, "materialize", return_value=path):
                config = visibility.prepare(None, Path(temp))
                self.assertEqual(config, visibility.prepare(None, Path(temp)))
            expected = ["D:/outil \u00e9"] * len(visibility.PACKAGES)
            self.assertEqual(config.read_bytes(), ("paths = " + json.dumps(expected, ensure_ascii=False) + "\n").encode())

    def test_shared_paint_config_preserves_the_script_overrides(self):
        def packages(config):
            paths = json.loads(config.read_text("utf8").removeprefix("paths = "))
            return [Path(path).name for path in paths]

        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            with patch.object(visibility, "materialize", side_effect=lambda cache, dest, name, *args: dest / name):
                normal = visibility.prepare(None, root)
                shared = visibility.prepare(None, root, shared_paint=True)
                windows = visibility.prepare(None, root, shared_paint=True, media_source=True)
                self.assertEqual(normal, visibility.prepare(None, root))
                self.assertNotEqual(normal, shared)
            self.assertEqual(packages(normal), list(visibility.PACKAGES))
            self.assertEqual(packages(shared), [*packages(normal), "servo-0.9.0", "servo-paint-0.9.0"])
            self.assertEqual(packages(windows),
                             ["servo-media-player-0.9.0", "servo-media-gstreamer-0.9.0", *packages(shared)])

    def test_media_source_composes_with_document_all(self):
        from . import servo_mse
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            key = "servo-script-0.9.0"
            archive = root / "fixture" / (key + ".crate")
            archive.parent.mkdir()
            with tarfile.open(archive, "w:gz") as package:
                data = b"pub(crate) mod html;\npub(crate) mod media;\n"
                header = tarfile.TarInfo(key + "/dom/mod.rs")
                header.size = len(data)
                package.addfile(header, io.BytesIO(data))
            digest = visibility.sha256(archive.read_bytes()).hexdigest()
            base = visibility.prepare_script(root, root, key, digest, ())
            with patch.dict(servo_mse.INPUTS, {key: ("dom/mod.rs", *servo_mse.DOM)}):
                media = visibility.prepare_script(root, root, key, digest, (), servo_mse)
            self.assertNotEqual(base, media)
            self.assertEqual((base / visibility.servo_all.COLLECTION).read_bytes(),
                             (media / visibility.servo_all.COLLECTION).read_bytes())
            self.assertFalse((base / "dom/mediasource.rs").exists())
            modules = (media / "dom/mod.rs").read_text("utf8")
            self.assertIn("mod htmlallcollection;", modules)
            for name in servo_mse.DOM:
                self.assertTrue((media / name).is_file())
                self.assertEqual(modules.count(f"mod {Path(name).stem};"), 1)

    def test_accepts_legacy_crlf_config_and_rejects_modifications(self):
        with tempfile.TemporaryDirectory() as temp:
            path = PureWindowsPath("\\\\?\\D:\\outil \u00e9")
            expected = ["D:/outil \u00e9"] * len(visibility.PACKAGES)
            lf = ("paths = " + json.dumps(expected, ensure_ascii=False) + "\n").encode()
            crlf = lf[:-1] + b"\r\n"
            root = Path(temp).resolve() / "odin-overrides"
            root.mkdir(parents=True, exist_ok=True)
            digest = visibility.sha256(lf).hexdigest()[:20]
            existing = root / (digest + ".toml")
            existing.write_bytes(crlf)
            with patch.object(visibility, "materialize", return_value=path):
                self.assertEqual(visibility.prepare(None, Path(temp)), existing)
                existing.write_bytes(crlf + b"\n")
                with self.assertRaises(ValueError):
                    visibility.prepare(None, Path(temp))
                existing.write_bytes(b"paths = []\r\n")
                with self.assertRaises(ValueError):
                    visibility.prepare(None, Path(temp))

    def test_collection_sources_are_verified_and_part_of_the_build_key(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            archive = root / "registry" / "fixture.crate"
            archive.parent.mkdir()
            with tarfile.open(archive, "w:gz") as package:
                package.addfile(tarfile.TarInfo("fixture/Cargo.toml"))
            digest = visibility.sha256(archive.read_bytes()).hexdigest()
            name = visibility.servo_all.COLLECTION

            def materialize():
                return visibility.materialize(root, root, "fixture", digest, (name,))

            first = materialize()
            self.assertEqual(first, materialize())
            with patch.object(visibility.servo_all, "addition", return_value="changed"):
                other = materialize()
                self.assertNotEqual(first, other)
                self.assertEqual((other / name).read_bytes(), b"changed")
            (first / name).write_bytes(b"unexpected")
            with self.assertRaisesRegex(ValueError, "modified private build input"):
                materialize()

    @patch("tools.servo_visibility.time.sleep")
    def test_publish_retries_a_temporary_lock_only(self, sleep):
        staged = Mock()
        staged.rename.side_effect = [PermissionError(), None]
        visibility.publish(staged, "target")
        self.assertEqual(staged.rename.call_count, 2)
        sleep.assert_called_once()
        staged.rename.side_effect = PermissionError()
        with self.assertRaises(PermissionError):
            visibility.publish(staged, "target")
        self.assertEqual(staged.rename.call_count, 7)
        staged.rename.side_effect = FileNotFoundError()
        with self.assertRaises(FileNotFoundError):
            visibility.publish(staged, "target")
        self.assertEqual(staged.rename.call_count, 8)
