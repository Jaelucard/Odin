"""Build a private Cargo path override for the locked Servo script package.

The embedding API already sends SetThrottled on hide/show. In Servo 0.9.0
the script thread changes timer frequency but never updates Page Visibility.
Use Servo's native document transition for current, pending and revived pages.
Nothing in the shared registry, application source or lock file is rewritten.
"""
import argparse
from hashlib import sha256
import io
import json
from pathlib import Path, PurePosixPath
import tarfile
import tempfile

PACKAGE = "servo-script-0.9.0"
DIGEST = "3fc8f877264cb7ff9371003223bbca36fee826d06a0c5937c930af57f3c95208"
DOCUMENT = "dom/document/document.rs"
THREAD = "event_loop/script_thread.rs"


def change(source, old, new):
    if source.count(old) != 1:
        raise ValueError("unexpected Servo source at " + old[:56])
    return source.replace(old, new)


def patch(path, data):
    if path not in (DOCUMENT, THREAD):
        return data
    source = data.decode()
    if path == DOCUMENT:
        anchor = "    /// <https://html.spec.whatwg.org/multipage/#visibility-state>\n    fn update_visibility_state("
        source = change(source, anchor, """    pub(crate) fn sync_webview_visibility(&self, cx: &mut JSContext) {
        let state = if self.window().throttled() {
            DocumentVisibilityState::Hidden
        } else {
            DocumentVisibilityState::Visible
        };
        self.update_visibility_state(cx, state);
    }

""" + anchor)
        source = change(source, "document.update_visibility_state(cx, DocumentVisibilityState::Visible);",
                        "document.sync_webview_visibility(cx);")
    else:
        source = change(source, "self.handle_set_throttled_msg(pipeline_id, throttled)",
                        "self.handle_set_throttled_msg(cx, pipeline_id, throttled)")
        source = change(source, "fn handle_set_throttled_msg(&self, pipeline_id:",
                        "fn handle_set_throttled_msg(&self, cx: &mut JSContext, pipeline_id:")
        source = change(source, "window.set_throttled(throttled);",
                        "window.set_throttled(throttled);\n                window.Document().sync_webview_visibility(cx);")
        source = change(source, "window.set_throttled(true);",
                        "window.set_throttled(true);\n            document.sync_webview_visibility(cx);")
    return source.encode()


def prepare(cache, target):
    archives = sorted(cache.glob("*/" + PACKAGE + ".crate"))
    if not archives:
        raise FileNotFoundError("run cargo fetch --locked for the build host first")
    contents = archives[0].read_bytes()
    if sha256(contents).hexdigest() != DIGEST:
        raise ValueError("servo-script checksum differs from the pinned Cargo.lock")
    files = {}
    with tarfile.open(fileobj=io.BytesIO(contents), mode="r:gz") as archive:
        for item in archive:
            if item.isdir():
                continue
            parts = PurePosixPath(item.name).parts
            if (len(parts) < 2 or parts[0] != PACKAGE or ".." in parts or
                    "\\" in item.name or ":" in item.name or not item.isfile()):
                raise ValueError("unexpected member " + item.name)
            name = "/".join(parts[1:])
            if name in files:
                raise ValueError("duplicate package member")
            files[name] = patch(name, archive.extractfile(item).read())
    key = sha256(contents + files[DOCUMENT] + files[THREAD]).hexdigest()[:20]
    root = target.resolve() / "odin-overrides"
    root.mkdir(parents=True, exist_ok=True)
    dest = root / (PACKAGE + "-" + key)
    if not dest.exists():
        with tempfile.TemporaryDirectory(dir=root) as directory:
            staged = Path(directory) / PACKAGE
            for name, data in files.items():
                path = staged / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)
            staged.rename(dest)
    if dest.is_symlink() or {p.relative_to(dest).as_posix() for p in dest.rglob("*")
                             if p.is_file() or p.is_symlink()} != set(files):
        raise ValueError("unexpected file in the private build tree")
    for name, data in files.items():
        path = dest / name
        if path.is_symlink() or path.read_bytes() != data:
            raise ValueError("modified private build input " + name)
    config = root / (dest.name + ".toml")
    text = "paths = [" + json.dumps(dest.as_posix(), ensure_ascii=False) + "]\n"
    if config.is_symlink() or (config.exists() and config.read_text(encoding="utf8") != text):
        raise ValueError("modified private Cargo config")
    if not config.exists():
        config.write_text(text, encoding="utf8")
    return config


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--cache", required=True, type=Path)
    cli.add_argument("--target", required=True, type=Path)
    args = cli.parse_args()
    print(prepare(args.cache, args.target))
