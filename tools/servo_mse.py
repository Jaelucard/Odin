from pathlib import Path

SOURCES = Path(__file__).with_name("servo_mse")
CLASSES = ("MediaSource", "SourceBuffer", "SourceBufferList")
INTERFACES = tuple("webidls/" + name + ".webidl" for name in CLASSES)
DOM = tuple("dom/" + name.lower() + ".rs" for name in CLASSES)
ELEMENT = "dom/html/embedded_content/htmlmediaelement.rs"
DOCUMENT = "dom/document/document.rs"
GLOBAL = "dom/globalscope/globalscope.rs"
URL = "dom/url/url.rs"
INPUTS = {
    "servo-script-0.9.0": ("dom/mod.rs", GLOBAL, URL, DOCUMENT, ELEMENT, *DOM),
    "servo-script-bindings-0.9.0": ("webidls/URL.webidl", "codegen/Bindings.conf", *INTERFACES),
}
DIGESTS = {
    "servo-media-player-0.9.0": "7a645a44f425f52dd413b03bb051f373fe31da5b66f51af215a4bfa071ddfa2f",
    "servo-media-gstreamer-0.9.0": "582b954d15a032e9d06595c6d4d18de3a32e94cddb5abe52c316eae3c5fcf55f",
}
ADDITIONS = INTERFACES + DOM


def addition(path):
    if path not in ADDITIONS:
        raise ValueError("unexpected media source addition " + path)
    return (SOURCES / Path(path).name).read_text(encoding="utf-8")


def patch(path, source, change):
    if path == "webidls/URL.webidl":
        return change(source, "createObjectURL(Blob blob)", "createObjectURL((Blob or MediaSource) obj)")
    if path == "codegen/Bindings.conf":
        anchor = "'MediaSession': {"
        return change(source, anchor, """'MediaSource': {
    'cx': ['AddSourceBuffer'],
},

'SourceBuffer': {
    'cx': ['AppendBuffer', 'GetBuffered'],
},

""" + anchor)
    if path == "dom/mod.rs":
        anchor = "pub(crate) mod media;"
        return change(source, anchor, anchor + "\n" + "\n".join(
            "pub(crate) mod " + name.lower() + ";" for name in CLASSES))
    if path == DOCUMENT:
        anchor = "use crate::dom::html::htmlmediaelement::HTMLMediaElement;"
        source = change(source, anchor, anchor + """
use crate::dom::html::htmlaudioelement::HTMLAudioElement;
use crate::dom::html::htmlvideoelement::HTMLVideoElement;""")
        anchor = "    websockets: DOMTracker<WebSocket>,"
        source = change(source, anchor, anchor + """
    media_source_audio: DOMTracker<HTMLAudioElement>,
    media_source_video: DOMTracker<HTMLVideoElement>,""")
        anchor = "            active_media_elements: Default::default(),"
        source = change(source, anchor, anchor + """
            media_source_audio: DOMTracker::new(),
            media_source_video: DOMTracker::new(),""")
        anchor = "    fn clean_up_media_elements(&self, no_gc: &NoGC) {"
        source = change(source, anchor, """    pub(crate) fn track_media_source_element(&self, element: &HTMLMediaElement) {
        if let Some(audio) = element.downcast::<HTMLAudioElement>() {
            self.media_source_audio.track(audio);
        } else if let Some(video) = element.downcast::<HTMLVideoElement>() {
            self.media_source_video.track(video);
        }
    }

""" + anchor)
        anchor = "            element.clean_up_on_document_unload(self, no_gc);\n        }"
        return change(source, anchor, anchor + """
        let clean_up = |element: &HTMLMediaElement| {
            if element.has_media_source() {
                element.clean_up_on_document_unload(self, no_gc);
            }
        };
        self.media_source_audio.for_each(|audio| clean_up(audio.upcast()));
        self.media_source_video.for_each(|video| clean_up(video.upcast()));
        self.window().as_global_scope().clear_media_sources();""")
    if path == GLOBAL:
        anchor = "use crate::dom::blob::Blob;"
        source = change(source, anchor, anchor + "\nuse crate::dom::mediasource::MediaSource;")
        anchor = "impl GlobalScope {"
        source = change(source, anchor, anchor + """
    pub(crate) fn register_media_source(&self, url: String, source: &MediaSource) {
        self.media_sources.borrow_mut().insert(url, Dom::from_ref(source));
    }

    pub(crate) fn lookup_media_source(&self, url: &str) -> Option<DomRoot<MediaSource>> {
        self.media_sources.borrow().get(url).map(|source| DomRoot::from_ref(&**source))
    }

    pub(crate) fn revoke_media_source(&self, url: &str) -> bool {
        self.media_sources.borrow_mut().remove(url).is_some()
    }

    pub(crate) fn clear_media_sources(&self) {
        self.media_sources.take();
    }
""")
        anchor = "    blob_state: DomRefCell<HashMapTracedValues<BlobId, BlobInfo, FxBuildHasher>>,"
        source = change(source, anchor, anchor + """
    media_sources: DomRefCell<HashMapTracedValues<String, Dom<MediaSource>, FxBuildHasher>>,""")
        anchor = "            blob_state: Default::default(),"
        return change(source, anchor, anchor + "\n            media_sources: Default::default(),")
    if path == URL:
        anchor = "use crate::dom::bindings::codegen::Bindings::URLBinding::URLMethods;"
        source = change(source, anchor, anchor + """
use crate::dom::bindings::codegen::UnionTypes::BlobOrMediaSource;""")
        start = "    fn CreateObjectURL(global: &GlobalScope, blob: &Blob) -> DOMString {"
        body = source[source.index(start):]
        body = body[:body.index("\n    }") + 6]
        source = change(source, body, """    fn CreateObjectURL(global: &GlobalScope, obj: BlobOrMediaSource) -> DOMString {
        match obj {
            BlobOrMediaSource::Blob(blob) => URL::create_blob_url(global, &blob),
            BlobOrMediaSource::MediaSource(source) => {
                let url = URL::unicode_serialization_blob_url(global.origin().immutable(), &Uuid::new_v4());
                global.register_media_source(url.clone(), &source);
                DOMString::from(url)
            },
        }
    }""")
        source = change(source, "impl URL {", "impl URL {\n" +
                        body.replace("fn CreateObjectURL", "pub(crate) fn create_blob_url") + "\n")
        anchor = "    fn RevokeObjectURL(global: &GlobalScope, url: DOMString) {"
        return change(source, anchor, anchor + """
        if global.revoke_media_source(&url.str()) {
            return;
        }""")
    if path == ELEMENT:
        if __package__:
            from . import servo_mse_element
        else:
            import servo_mse_element
        return servo_mse_element.patch(path, source, change)
    raise ValueError("unexpected media source input " + path)
