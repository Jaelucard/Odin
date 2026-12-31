use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::sync::Arc;

use dom_struct::dom_struct;
use js::context::JSContext;
use js::rust::HandleObject;
use script_bindings::reflector::reflect_dom_object_with_proto;
use servo_media::player::mse;
use servo_media::{ServoMedia, SupportsMediaType};
use stylo_atoms::Atom;

use crate::dom::bindings::codegen::Bindings::MediaSourceBinding::{
    EndOfStreamError, MediaSourceMethods, MediaSourceReadyState as State,
};
use crate::dom::bindings::error::{Error, ErrorResult, Fallible};
use crate::dom::bindings::refcounted::Trusted;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::{Dom, DomRoot, MutNullableDom};
use crate::dom::bindings::str::DOMString;
use crate::dom::eventtarget::EventTarget;
use crate::dom::html::htmlmediaelement::HTMLMediaElement;
use crate::dom::sourcebuffer::SourceBuffer;
use crate::dom::sourcebufferlist::SourceBufferList;
use crate::dom::window::Window;

pub(crate) fn queue_event(target: &EventTarget, name: &'static str) {
    let object = Trusted::new(target);
    target
        .global()
        .task_manager()
        .media_element_task_source()
        .queue(task!(media_source_event: move |cx| {
            object.root().fire_event(cx, Atom::from(name));
        }));
}

pub(crate) fn failure(error: mse::Error) -> Error {
    match error {
        mse::Error::State => Error::InvalidState(None),
        mse::Error::Type => Error::Type(c"Invalid media parameter".into()),
        mse::Error::Unsupported => Error::NotSupported(None),
        mse::Error::NotFound => Error::NotFound(None),
        mse::Error::Quota => Error::QuotaExceeded {
            quota: None,
            requested: None,
        },
    }
}

fn supports(input: &str) -> bool {
    let Ok(mime) = input.parse::<mime::Mime>() else {
        return false;
    };
    let video = match mime.essence_str() {
        "audio/mp4" => false,
        "video/mp4" => true,
        _ => return false,
    };
    if let Some(codecs) = mime.get_param("codecs") {
        for codec in codecs.as_str().split(',').map(str::trim) {
            let avc = codec
                .strip_prefix("avc1.")
                .is_some_and(|v| v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit()));
            if !(video && avc || codec == "mp4a.40.2") {
                return false;
            }
        }
    }
    ServoMedia::get().can_play_type(input) != SupportsMediaType::No
}

#[dom_struct]
pub(crate) struct MediaSource {
    eventtarget: EventTarget,
    element: MutNullableDom<HTMLMediaElement>,
    buffers: Dom<SourceBufferList>,
    active: Dom<SourceBufferList>,
    state: Cell<State>,
    next_id: Cell<u32>,
    #[no_trace]
    #[ignore_malloc_size_of = "servo_media"]
    backend: RefCell<Option<Arc<dyn mse::Source>>>,
}

impl MediaSource {
    pub(crate) fn lookup(window: &Window, url: &str) -> Option<DomRoot<Self>> {
        window.as_global_scope().lookup_media_source(url)
    }

    pub(crate) fn can_attach(&self) -> bool {
        self.state.get() == State::Closed
    }

    pub(crate) fn is_open(&self) -> bool {
        self.state.get() == State::Open
    }

    pub(crate) fn attach(&self, element: &HTMLMediaElement, backend: Arc<dyn mse::Source>) {
        self.backend.replace(Some(backend));
        self.element.set(Some(element));
        self.state.set(State::Open);
        queue_event(&self.eventtarget, "sourceopen");
    }

    pub(crate) fn detach(&self) {
        if self.state.replace(State::Closed) == State::Closed {
            return;
        }
        self.element.set(None);
        for buffer in self.buffers.items() {
            self.forget(&buffer);
        }
        if let Some(backend) = self.backend.take() {
            backend.detach();
        }
        queue_event(&self.eventtarget, "sourceclose");
    }

    fn forget(&self, buffer: &SourceBuffer) {
        buffer.detach();
        self.active.remove(buffer);
        self.buffers.remove(buffer);
    }

    pub(crate) fn activate(&self, id: u32) {
        if let Some(buffer) = self.buffers.items().into_iter().find(|b| b.id() == id)
            && !self.active.contains(&buffer)
        {
            self.active.add(&buffer);
        }
    }

    pub(crate) fn ensure_writable(&self) -> ErrorResult {
        if self
            .element
            .get()
            .is_none_or(|element| element.mse_has_error())
        {
            return Err(Error::InvalidState(None));
        }
        match self.state.get() {
            State::Closed => Err(Error::InvalidState(None)),
            State::Open => Ok(()),
            State::Ended => Err(Error::NotSupported(None)),
        }
    }

    fn backend(&self) -> Fallible<Arc<dyn mse::Source>> {
        self.backend
            .borrow()
            .clone()
            .ok_or(Error::InvalidState(None))
    }

    fn idle(&self) -> Fallible<Arc<dyn mse::Source>> {
        if self.state.get() != State::Open || self.buffers.items().iter().any(|b| b.busy()) {
            return Err(Error::InvalidState(None));
        }
        self.backend()
    }

    pub(crate) fn duration_seconds(&self) -> f64 {
        self.backend
            .borrow()
            .as_ref()
            .map_or(f64::NAN, |source| source.duration())
    }

    pub(crate) fn ranges(&self) -> Vec<Range<f64>> {
        let tracks: Vec<_> = self
            .active
            .items()
            .iter()
            .map(|b| b.ranges().unwrap_or_default())
            .collect();
        let end = tracks
            .iter()
            .filter_map(|t| t.last())
            .map(|r| r.end)
            .fold(0., f64::max);
        if end <= 0. {
            return Vec::new();
        }
        let mut intersection = Vec::from([0.0..end]);
        for mut track in tracks {
            if self.state.get() == State::Ended
                && let Some(last) = track.last_mut()
            {
                last.end = end;
            }
            let mut overlap = Vec::new();
            let mut i = 0;
            for a in &intersection {
                while i < track.len() && track[i].end <= a.start {
                    i += 1;
                }
                for b in track[i..].iter().take_while(|b| b.start < a.end) {
                    overlap.push(a.start.max(b.start)..a.end.min(b.end));
                }
            }
            intersection = overlap;
        }
        intersection
    }
}

impl MediaSourceMethods<crate::DomTypeHolder> for MediaSource {
    fn Constructor(
        cx: &mut JSContext,
        window: &Window,
        proto: Option<HandleObject>,
    ) -> DomRoot<Self> {
        let buffers = SourceBufferList::new(cx, window);
        let active = SourceBufferList::new(cx, window);
        reflect_dom_object_with_proto(
            cx,
            Box::new(Self {
                eventtarget: EventTarget::new_inherited(),
                element: Default::default(),
                buffers: Dom::from_ref(&buffers),
                active: Dom::from_ref(&active),
                state: Cell::new(State::Closed),
                next_id: Cell::new(0),
                backend: RefCell::new(None),
            }),
            window,
            proto,
        )
    }

    fn SourceBuffers(&self) -> DomRoot<SourceBufferList> {
        DomRoot::from_ref(&self.buffers)
    }

    fn ActiveSourceBuffers(&self) -> DomRoot<SourceBufferList> {
        DomRoot::from_ref(&self.active)
    }

    fn ReadyState(&self) -> State {
        self.state.get()
    }

    fn Duration(&self) -> f64 {
        self.duration_seconds()
    }

    fn SetDuration(&self, seconds: f64) -> ErrorResult {
        if seconds.is_nan() || seconds < 0. {
            return Err(Error::Type(c"Invalid media duration".into()));
        }
        let backend = self.idle()?;
        backend.set_duration(seconds).map_err(failure)?;
        if let Some(element) = self.element.get() {
            element.mse_duration_changed(seconds);
        }
        Ok(())
    }

    fn AddSourceBuffer(
        &self,
        cx: &mut JSContext,
        mime: DOMString,
    ) -> Fallible<DomRoot<SourceBuffer>> {
        if mime.is_empty() {
            return Err(Error::Type(c"Missing media type".into()));
        }
        if !supports(&mime.str()) {
            return Err(Error::NotSupported(None));
        }
        if self.state.get() != State::Open {
            return Err(Error::InvalidState(None));
        }
        let id = self
            .next_id
            .get()
            .checked_add(1)
            .ok_or_else(|| failure(mse::Error::Quota))?;
        let backend = self.backend()?;
        let activate = self
            .element
            .get()
            .and_then(|element| element.media_source_activation(id))
            .ok_or(Error::InvalidState(None))?;
        let buffer = SourceBuffer::new(cx, self, id, backend.as_ref(), &mime.str(), activate)?;
        self.next_id.set(id);
        self.buffers.add(&buffer);
        Ok(buffer)
    }

    fn RemoveSourceBuffer(&self, buffer: &SourceBuffer) -> ErrorResult {
        if !self.buffers.contains(buffer) {
            return Err(Error::NotFound(None));
        }
        self.backend()?.remove(buffer.id()).map_err(failure)?;
        self.forget(buffer);
        Ok(())
    }

    fn EndOfStream(&self, reason: Option<EndOfStreamError>) -> ErrorResult {
        let backend = self.idle()?;
        let error = match reason {
            None => 0,
            Some(EndOfStreamError::Network) => 1,
            Some(EndOfStreamError::Decode) => 2,
        };
        backend.end(error).map_err(failure)?;
        self.state.set(State::Ended);
        queue_event(&self.eventtarget, "sourceended");
        if let Some(element) = self.element.get() {
            if error == 0 {
                element.mse_duration_changed(backend.duration());
            }
            element.mse_ended(error);
        }
        Ok(())
    }

    fn IsTypeSupported(_: &Window, mime: DOMString) -> bool {
        supports(&mime.str())
    }

    event_handler!(sourceopen, GetOnsourceopen, SetOnsourceopen);
    event_handler!(sourceended, GetOnsourceended, SetOnsourceended);
    event_handler!(sourceclose, GetOnsourceclose, SetOnsourceclose);
}
