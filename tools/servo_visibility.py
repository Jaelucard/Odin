"""Build private Cargo path overrides for the locked Servo script packages.

The embedding API already sends SetThrottled on hide/show. In Servo 0.9.0
the script thread changes timer frequency but never updates Page Visibility.
Use Servo's native document transition for current, pending and revived pages.
Expose the main document's real HTTP status on its navigation timing entry.
Return zero when no status is available, including non-document resources.
Nothing in the shared registry, application source or lock file is rewritten.
"""
import argparse
from hashlib import sha256
import io
import json
from pathlib import Path, PurePosixPath
import tarfile
import tempfile
import time

DOCUMENT = "dom/document/document.rs"
THREAD = "event_loop/script_thread.rs"
TIMING = "dom/performance/performanceresourcetiming.rs"
IDL = "webidls/PerformanceResourceTiming.webidl"
PACKAGES = {
    "servo-script-0.9.0": ("3fc8f877264cb7ff9371003223bbca36fee826d06a0c5937c930af57f3c95208",
                           (DOCUMENT, THREAD, TIMING)),
    "servo-script-bindings-0.9.0": ("09ad82fec7474c9eb617084276fa3e85ea10bbe33cd50e76b7c57f11b37eb423", (IDL,)),
}


def change(source, old, new):
    if source.count(old) != 1:
        raise ValueError("unexpected Servo source at " + old[:56])
    return source.replace(old, new)


def patch(path, data):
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
    elif path == THREAD:
        source = change(source, "self.handle_set_throttled_msg(pipeline_id, throttled)",
                        "self.handle_set_throttled_msg(cx, pipeline_id, throttled)")
        source = change(source, "fn handle_set_throttled_msg(&self, pipeline_id:",
                        "fn handle_set_throttled_msg(&self, cx: &mut JSContext, pipeline_id:")
        source = change(source, "window.set_throttled(throttled);",
                        "window.set_throttled(throttled);\n                window.Document().sync_webview_visibility(cx);")
        source = change(source, "window.set_throttled(true);",
                        "window.set_throttled(true);\n            document.sync_webview_visibility(cx);")
    elif path == TIMING:
        anchor = "impl PerformanceResourceTimingMethods<crate::DomTypeHolder> for PerformanceResourceTiming {"
        source = change(source, anchor, anchor + """
    fn ResponseStatus(&self) -> u16 {
        match &self.timing {
            TimingSource::Document(document) => document.status_code().unwrap_or(0),
            TimingSource::Snapshot(_) => 0,
        }
    }
""")
    elif path == IDL:
        anchor = "    readonly attribute DOMHighResTimeStamp responseEnd;"
        source = change(source, anchor, anchor + "\n    readonly attribute unsigned short      responseStatus;")
    else:
        raise ValueError("unexpected override " + path)
    return source.encode()


def cargo_path(path):
    text = path.as_posix()
    if text.startswith("//?/UNC/"):
        return "//" + text[8:]
    if text.startswith("//?/") and len(text) >= 7 and text[5:7] == ":/":
        return text[4:]
    return text


def publish(staged, dest):
    for attempt in range(5):
        try:
            staged.rename(dest)
            return
        except PermissionError:
            if attempt == 4:
                raise
            time.sleep(0.05 * 2 ** attempt)


def materialize(cache, root, package, digest, changed, transform=patch):
    archives = sorted(cache.glob("*/" + package + ".crate"))
    if not archives:
        raise FileNotFoundError("run cargo fetch --locked for the build host first")
    contents = archives[0].read_bytes()
    if sha256(contents).hexdigest() != digest:
        raise ValueError(package + " checksum differs from the pinned Cargo.lock")
    files = {}
    with tarfile.open(fileobj=io.BytesIO(contents), mode="r:gz") as archive:
        for item in archive:
            if item.isdir():
                continue
            parts = PurePosixPath(item.name).parts
            if (len(parts) < 2 or parts[0] != package or ".." in parts or
                    "\\" in item.name or ":" in item.name or not item.isfile()):
                raise ValueError("unexpected member " + item.name)
            name = "/".join(parts[1:])
            if name in files:
                raise ValueError("duplicate package member")
            data = archive.extractfile(item).read()
            files[name] = transform(name, data) if name in changed else data
    key = sha256(contents + b"".join(files[name] for name in changed)).hexdigest()[:20]
    dest = root / (package + "-" + key)
    if not dest.exists():
        with tempfile.TemporaryDirectory(dir=root) as directory:
            staged = Path(directory) / package
            for name, data in files.items():
                path = staged / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)
            publish(staged, dest)
    if dest.is_symlink() or {p.relative_to(dest).as_posix() for p in dest.rglob("*")
                             if p.is_file() or p.is_symlink()} != set(files):
        raise ValueError("unexpected file in the private build tree")
    for name, data in files.items():
        path = dest / name
        if path.is_symlink() or path.read_bytes() != data:
            raise ValueError("modified private build input " + name)
    return dest


def prepare(cache, target, shared_paint=False):
    root = target.resolve() / "odin-overrides"
    root.mkdir(parents=True, exist_ok=True)
    dirs = [cargo_path(materialize(cache, root, name, *spec)) for name, spec in PACKAGES.items()]
    if shared_paint:
        if __package__:
            from . import servo_paint
        else:
            import servo_paint
        for name, spec in servo_paint.PACKAGES.items():
            dirs.append(cargo_path(materialize(cache, root, name, *spec, servo_paint.patch)))
    text = "paths = " + json.dumps(dirs, ensure_ascii=False) + "\n"
    data = text.encode()
    legacy = text[:-1].encode() + b"\r\n"
    config = root / (sha256(data).hexdigest()[:20] + ".toml")
    if config.is_symlink() or (config.exists() and config.read_bytes() not in (data, legacy)):
        raise ValueError("modified private Cargo config")
    if not config.exists():
        config.write_bytes(data)
    return config


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--cache", required=True, type=Path)
    cli.add_argument("--target", required=True, type=Path)
    cli.add_argument("--shared-paint", action="store_true")
    args = cli.parse_args()
    print(prepare(args.cache, args.target, args.shared_paint))
