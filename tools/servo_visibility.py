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

if __package__:
    from . import servo_all
else:
    import servo_all

DOCUMENT = "dom/document/document.rs"
ELEMENT = "dom/element/element.rs"
THREAD = "event_loop/script_thread.rs"
TIMING = "dom/performance/performanceresourcetiming.rs"
IDL = "webidls/PerformanceResourceTiming.webidl"
PACKAGES = {
    "servo-script-0.9.0": ("3fc8f877264cb7ff9371003223bbca36fee826d06a0c5937c930af57f3c95208",
                           (DOCUMENT, ELEMENT, THREAD, TIMING)),
    "servo-script-bindings-0.9.0": ("09ad82fec7474c9eb617084276fa3e85ea10bbe33cd50e76b7c57f11b37eb423", (IDL,)),
}


def change(source, old, new):
    if source.count(old) != 1:
        raise ValueError("unexpected Servo source at " + old[:56])
    return source.replace(old, new)


def patch(path, data):
    source = data.decode()
    if path == DOCUMENT:
        field = "    ready_state: Cell<DocumentReadyState>,"
        source = change(source, field, field + "\n    odin_active_content: Cell<bool>,")
        initial = "            ready_state: Cell::new(DocumentReadyState::Complete),"
        source = change(source, initial, initial + "\n            odin_active_content: Cell::new(false),")
        anchor = "    pub(crate) fn status_code(&self) -> Option<u16> {"
        source = change(source, anchor, """    pub(crate) fn odin_protect(&self) {
        self.odin_active_content.set(true);
    }

    pub(crate) fn odin_read_identity(&self) -> Option<String> {
        use std::hash::{Hash, Hasher};
        if self.odin_active_content.get() || !self.is_html_document() ||
            self.ready_state.get() != DocumentReadyState::Complete ||
            self.status_code() != Some(200) || self.will_declaratively_refresh() ||
            !self.active_media_elements.borrow().is_empty() ||
            self.has_active_request_animation_frame_callbacks() {
            return None;
        }
        let title = self.title()?;
        let body = self.GetBody()?.upcast::<Node>().descendant_text_content();
        if title.str().trim().is_empty() || body.str().trim().is_empty() {
            return None;
        }
        let mut digest = std::collections::hash_map::DefaultHasher::new();
        self.url().as_str().hash(&mut digest);
        title.str().hash(&mut digest);
        body.str().hash(&mut digest);
        Some(format!("{:016x}", digest.finish()))
    }

""" + anchor)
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
        source = servo_all.patch(path, source, change)
    elif path == ELEMENT:
        anchor = "        Element {\n            node: Node::new_inherited(document),"
        source = change(source, anchor, """        if namespace != ns!(html) || matches!(&*local_name,
            "script" | "iframe" | "frame" | "frameset" | "form" | "button" | "input" |
            "textarea" | "select" | "audio" | "video" | "object" | "embed" | "canvas" |
            "dialog" | "details" | "template" | "progress") {
            document.odin_protect();
        }
""" + anchor)
        anchor = "        if is_relevant_attribute(attr.namespace(), attr.local_name()) {"
        source = change(source, anchor, """        let name = &**attr.local_name();
        if name.starts_with("on") || matches!(name, "contenteditable" | "download" | "ping") ||
            (name == "href" && new_value.is_some_and(|href| {
                let value = href.trim();
                value.contains(':') && !value.starts_with("https:") && !value.starts_with("http:")
            })) {
            self.owner_document().odin_protect();
        }
""" + anchor)
    elif path == THREAD:
        anchor = "        if let Err(err) = global_scope.evaluate_js_on_global("
        source = change(source, anchor, """        let odin_check = script.starts_with("'odin:check';");
""" + anchor)
        anchor = "        let result = jsval_to_webdriver(cx, global_scope, return_value.handle());"
        source = change(source, anchor, anchor + """
        let result = if odin_check {
            result.map(|value| {
                let identity = window.Document().odin_read_identity().unwrap_or_default();
                embedder_traits::JSValue::Array(vec![value, embedder_traits::JSValue::String(identity)])
            })
        } else {
            result
        };""")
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
        source = servo_all.patch(path, source, change)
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


def materialize(cache, root, package, digest, changed, transform=patch, extensions=(servo_all,)):
    additions = {name: module for module in extensions for name in module.ADDITIONS if name in changed}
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
            if name in additions:
                raise ValueError("unexpected upstream implementation " + name)
            data = archive.extractfile(item).read()
            files[name] = transform(name, data) if name in changed else data
    for name, module in additions.items():
        files[name] = module.addition(name).encode()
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


def prepare_script(cache, root, name, digest, paths, media=None):
    base = paths + servo_all.INPUTS.get(name, ())
    extra = media.INPUTS.get(name, ()) if media else ()

    def transform(path, data):
        if path in base:
            data = patch(path, data)
        if path in extra:
            data = media.patch(path, data.decode(), change).encode()
        return data

    extensions = (servo_all, media) if media else (servo_all,)
    inputs = tuple(dict.fromkeys(base + extra))
    return materialize(cache, root, name, digest, inputs, transform, extensions)


def prepare(cache, target, shared_paint=False, media_source=False):
    root = target.resolve() / "odin-overrides"
    root.mkdir(parents=True, exist_ok=True)
    dirs = []
    media = None
    if media_source:
        if __package__:
            from . import servo_mse as media, servo_mse_backend as backend
        else:
            import servo_mse as media, servo_mse_backend as backend

        def patch_player(path, data):
            return backend.patch(path, data.decode(), change).encode()

        for name, digest in media.DIGESTS.items():
            dirs.append(cargo_path(materialize(cache, root, name, digest, backend.INPUTS[name],
                                               patch_player, (backend,))))
    for name, (digest, paths) in PACKAGES.items():
        dirs.append(cargo_path(prepare_script(cache, root, name, digest, paths, media)))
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
    cli.add_argument("--media-source", action="store_true")
    args = cli.parse_args()
    print(prepare(args.cache, args.target, args.shared_paint, args.media_source))
