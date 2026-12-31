use std::collections::BTreeMap;
use std::ffi::{CString, c_char};
use std::ops::Range;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::Duration;

use glib::ffi::{GArray, GError, GType};
use glib::prelude::*;
use glib::translate::{IntoGlibPtr, from_glib, from_glib_full};
use gst::prelude::*;
use gstreamer as gst;
use servo_media_player::PlayerError;
use servo_media_player::mse::{Buffer, Error, Event, Notify, Source};

type Object = *mut gst::ffi::GstObject;
type ErrPtr = *mut *mut GError;

#[link(name = "gstmse-1.0")]
unsafe extern "C" {
    fn gst_mse_src_get_type() -> GType;
    fn gst_media_source_new() -> Object;
    fn gst_media_source_attach(source: Object, element: *mut gst::ffi::GstElement);
    fn gst_media_source_detach(source: Object);
    fn gst_media_source_get_ready_state(source: Object) -> i32;
    fn gst_media_source_get_active_source_buffers(source: Object) -> Object;
    fn gst_media_source_get_duration(source: Object) -> u64;
    fn gst_media_source_set_duration(source: Object, time: u64, error: ErrPtr) -> i32;
    fn gst_media_source_add_source_buffer(
        source: Object,
        mime: *const c_char,
        error: ErrPtr,
    ) -> Object;
    fn gst_media_source_end_of_stream(source: Object, reason: u32, error: ErrPtr) -> i32;
    fn gst_source_buffer_append_buffer(
        buffer: Object,
        bytes: *mut gst::ffi::GstBuffer,
        error: ErrPtr,
    ) -> i32;
    fn gst_source_buffer_abort(buffer: Object, error: ErrPtr) -> i32;
    fn gst_source_buffer_get_buffered(buffer: Object, error: ErrPtr) -> *mut GArray;
    fn gst_source_buffer_set_append_mode(buffer: Object, mode: i32, error: ErrPtr) -> i32;
    fn gst_source_buffer_set_timestamp_offset(buffer: Object, time: u64, error: ErrPtr) -> i32;
    fn gst_source_buffer_get_updating(buffer: Object) -> i32;
    fn gst_source_buffer_set_append_window_end(buffer: Object, time: u64, error: ErrPtr) -> i32;
}

fn check(call: impl FnOnce(ErrPtr) -> i32) -> Result<(), Error> {
    let mut error = ptr::null_mut();
    let success = call(&mut error);
    if !error.is_null() {
        let error: glib::Error = unsafe { from_glib_full(error) };
        return Err(match error.code() {
            1 => Error::Type,
            2 => Error::Unsupported,
            3 => Error::NotFound,
            4 => Error::Quota,
            _ => Error::State,
        });
    }
    if success == 0 {
        Err(Error::State)
    } else {
        Ok(())
    }
}

fn nanos(seconds: f64) -> Result<u64, Error> {
    gst::ClockTime::try_from_seconds_f64(seconds)
        .map(|time| time.nseconds())
        .map_err(|_| Error::Type)
}

fn upper_bound(seconds: f64) -> Result<u64, Error> {
    if seconds == f64::INFINITY {
        Ok(u64::MAX)
    } else {
        nanos(seconds)
    }
}

mod imp {
    use super::*;
    use gst::subclass::prelude::*;
    use std::sync::LazyLock;

    #[derive(Default)]
    pub struct MediaBin;

    #[glib::object_subclass]
    impl ObjectSubclass for MediaBin {
        const NAME: &'static str = "OdinMediaSourceBin";
        type Type = super::MediaBin;
        type ParentType = gst::Bin;
        type Interfaces = (gst::URIHandler,);
    }

    impl ObjectImpl for MediaBin {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_element_flags(gst::ElementFlags::SOURCE);
        }
    }

    impl GstObjectImpl for MediaBin {}
    impl BinImpl for MediaBin {}
    impl ElementImpl for MediaBin {
        fn metadata() -> Option<&'static gst::subclass::ElementMetadata> {
            static META: LazyLock<gst::subclass::ElementMetadata> = LazyLock::new(|| {
                gst::subclass::ElementMetadata::new(
                    "Odin Media Source",
                    "Source/Audio/Video",
                    "Media Source track buffers",
                    "Odin",
                )
            });
            Some(&META)
        }
        fn pad_templates() -> &'static [gst::PadTemplate] {
            static PADS: LazyLock<Vec<gst::PadTemplate>> = LazyLock::new(|| {
                gst::PadTemplate::new(
                    "src_%u_%u",
                    gst::PadDirection::Src,
                    gst::PadPresence::Sometimes,
                    &gst::Caps::new_any(),
                )
                .into_iter()
                .collect()
            });
            &PADS
        }
    }
    impl URIHandlerImpl for MediaBin {
        const URI_TYPE: gst::URIType = gst::URIType::Src;
        fn protocols() -> &'static [&'static str] {
            &["odinmse"]
        }
        fn uri(&self) -> Option<String> {
            Some("odinmse://".to_owned())
        }
        fn set_uri(&self, uri: &str) -> Result<(), glib::Error> {
            if uri == "odinmse://" {
                Ok(())
            } else {
                Err(glib::Error::new(
                    gst::URIError::BadUri,
                    "Invalid media source URI",
                ))
            }
        }
    }
}

glib::wrapper! {
    pub struct MediaBin(ObjectSubclass<imp::MediaBin>)
        @extends gst::Bin, gst::Element, gst::Object, @implements gst::URIHandler;
}

#[derive(Default)]
struct Initialization {
    active: Mutex<bool>,
    ready: Condvar,
}

impl Initialization {
    fn activate(&self) {
        if let Ok(mut active) = self.active.lock() {
            *active = true;
            self.ready.notify_one();
        }
    }

    fn wait_for_activation(&self) {
        if let Ok(active) = self.active.lock()
            && !*active
        {
            let _result =
                self.ready
                    .wait_timeout_while(active, Duration::from_millis(50), |active| !*active);
        }
    }
}

struct Track {
    id: u32,
    buffer: gst::Object,
    source: gst::Object,
    element: gst::Element,
    pending: Mp4Segments,
}

impl Track {
    fn new(bin: &MediaBin, mime: &CString, id: u32, notify: &Notify) -> Result<Self, Error> {
        let element = gst::ElementFactory::make("msesrc")
            .build()
            .map_err(|_| Error::Unsupported)?;
        if !element
            .type_()
            .is_a(unsafe { from_glib(gst_mse_src_get_type()) })
        {
            return Err(Error::Unsupported);
        }
        let source: Option<gst::Object> = unsafe { from_glib_full(gst_media_source_new()) };
        let source = source.ok_or(Error::State)?;
        unsafe {
            gst_media_source_attach(source.as_ptr(), element.as_ptr());
            if gst_media_source_get_ready_state(source.as_ptr()) != 1 {
                return Err(Error::State);
            }
        }
        let mut ptr = ptr::null_mut();
        let added = check(|err| {
            ptr =
                unsafe { gst_media_source_add_source_buffer(source.as_ptr(), mime.as_ptr(), err) };
            i32::from(!ptr.is_null())
        });
        if let Err(e) = added {
            unsafe { gst_media_source_detach(source.as_ptr()) };
            return Err(e);
        }
        let buffer: gst::Object = unsafe { from_glib_full(ptr) };
        let owner = source.clone();
        buffer.add_weak_ref_notify(move || drop(owner));
        let active: gst::Object =
            unsafe { from_glib_full(gst_media_source_get_active_source_buffers(source.as_ptr())) };
        let initialized = Arc::new(Initialization::default());
        let ready = initialized.clone();
        let registered = Arc::downgrade(notify);
        active.connect("on-sourcebuffer-added", false, move |_| {
            if let Some(send) = registered.upgrade() {
                send(Event::Active);
            }
            ready.activate();
            None
        });
        for (name, event) in [
            ("on-update", Event::Update),
            ("on-update-end", Event::End),
            ("on-error", Event::Error),
            ("on-abort", Event::Abort),
        ] {
            let send = Arc::downgrade(notify);
            let initialized = initialized.clone();
            buffer.connect(name, false, move |_| {
                if event == Event::Update {
                    initialized.wait_for_activation();
                }
                if let Some(send) = send.upgrade() {
                    send(event);
                }
                None
            });
        }
        let next = AtomicU32::new(0);
        let weak = bin.downgrade();
        element.connect_pad_added(move |_, pad| {
            let Some(bin) = weak.upgrade() else {
                return;
            };
            let Ok(builder) = gst::GhostPad::builder_with_target(pad) else {
                return;
            };
            let index = next.fetch_add(1, Ordering::Relaxed);
            let ghost = builder.name(format!("src_{id}_{index}")).build();
            if ghost.set_active(true).is_ok() {
                let _ = bin.add_pad(&ghost);
            }
        });
        let weak = bin.downgrade();
        element.connect_no_more_pads(move |_| {
            if let Some(bin) = weak.upgrade()
                && bin.children().iter().all(|child| child.num_src_pads() > 0)
            {
                bin.no_more_pads();
            }
        });
        let track = Self {
            id,
            source,
            buffer,
            element,
            pending: Mp4Segments::default(),
        };
        track.element.set_locked_state(true);
        bin.add(&track.element).map_err(|_| Error::State)?;
        Ok(track)
    }

    fn ranges(&self) -> Result<Vec<Range<u64>>, Error> {
        let mut ranges = ptr::null_mut();
        check(|err| {
            ranges = unsafe { gst_source_buffer_get_buffered(self.buffer.as_ptr(), err) };
            i32::from(!ranges.is_null())
        })?;
        let mut result = Vec::new();
        unsafe {
            let data = (*ranges).data.cast::<[u64; 2]>();
            for i in 0..(*ranges).len as usize {
                let [start, end] = *data.add(i);
                if start < end && end != u64::MAX {
                    result.push(start..end);
                }
            }
            glib::ffi::g_array_unref(ranges);
        }
        Ok(result)
    }

    fn set_duration(&self, time: u64) -> Result<(), Error> {
        check(|err| unsafe { gst_media_source_set_duration(self.source.as_ptr(), time, err) })
    }
}

impl Drop for Track {
    fn drop(&mut self) {
        if !self.element.is_locked_state()
            && unsafe { gst_media_source_get_ready_state(self.source.as_ptr()) } == 1
        {
            unsafe {
                gst_source_buffer_abort(self.buffer.as_ptr(), ptr::null_mut());
            }
        }
        self.element.set_locked_state(true);
        let _ = self.element.set_state(gst::State::Null);
        unsafe {
            gst_media_source_detach(self.source.as_ptr());
        }
        if let Some(bin) = self
            .element
            .parent()
            .and_then(|obj| obj.downcast::<MediaBin>().ok())
        {
            let prefix = format!("src_{}_", self.id);
            for pad in bin
                .src_pads()
                .into_iter()
                .filter(|pad| pad.name().starts_with(&prefix))
            {
                let _ = pad.set_active(false);
                let _ = bin.remove_pad(&pad);
            }
            let _ = bin.remove(&self.element);
        }
    }
}

#[derive(Default)]
struct State {
    bin: Option<MediaBin>,
    tracks: BTreeMap<u32, Track>,
    duration: Option<u64>,
    ended: bool,
    retired_audio: bool,
    retired_video: bool,
}

impl State {
    fn refresh_end(&mut self) -> Result<(), Error> {
        if !self.ended {
            return Ok(());
        }
        let mut end = 0;
        for track in self.tracks.values() {
            let ranges = track.ranges()?;
            for range in ranges {
                end = end.max(range.end);
            }
        }
        for track in self.tracks.values() {
            if unsafe { gst_media_source_get_duration(track.source.as_ptr()) } != end {
                track.set_duration(end)?;
            }
        }
        self.duration = Some(end);
        Ok(())
    }
}

type Buffers = Mutex<State>;
pub(super) struct NativeSource {
    buffers: Arc<Buffers>,
}

impl NativeSource {
    pub(super) fn new() -> Result<Arc<Self>, PlayerError> {
        static REGISTERED: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
            gst::Element::register(None, "odinmsesrc", gst::Rank::NONE, MediaBin::static_type())
                .is_ok()
        });
        if !*REGISTERED || gst::ElementFactory::find("msesrc").is_none() {
            return Err(PlayerError::Backend(
                "GStreamer Media Source unavailable".into(),
            ));
        }
        Ok(Arc::new(Self {
            buffers: Arc::default(),
        }))
    }

    pub(super) fn attach(&self, element: &gst::Element) -> Result<(), PlayerError> {
        let bin = element
            .downcast_ref::<MediaBin>()
            .ok_or_else(|| PlayerError::Backend("Unexpected MediaSource element".into()))?;
        let mut state = self
            .buffers
            .lock()
            .map_err(|_| PlayerError::Backend("MediaSource unavailable".into()))?;
        state.bin = Some(bin.clone());
        Ok(())
    }
}

impl Drop for NativeSource {
    fn drop(&mut self) {
        self.detach();
    }
}

impl Source for NativeSource {
    fn detach(&self) {
        let mut state = self.buffers.lock().unwrap_or_else(|e| e.into_inner());
        let tracks = std::mem::take(&mut state.tracks);
        let bin = state.bin.take();
        *state = State::default();
        drop(state);
        drop(tracks);
        drop(bin);
    }

    fn duration(&self) -> f64 {
        let Ok(mut state) = self.buffers.lock() else {
            return f64::NAN;
        };
        let _ = state.refresh_end();
        match state.duration.or_else(|| {
            state
                .tracks
                .values()
                .map(|track| unsafe { gst_media_source_get_duration(track.source.as_ptr()) })
                .filter(|&v| v != u64::MAX)
                .max()
        }) {
            Some(u64::MAX) => f64::INFINITY,
            Some(t) => gst::ClockTime::from_nseconds(t).seconds_f64(),
            None => f64::NAN,
        }
    }

    fn set_duration(&self, seconds: f64) -> Result<(), Error> {
        let time = upper_bound(seconds)?;
        let mut state = self.buffers.lock().map_err(|_| Error::State)?;
        if state.bin.is_none() {
            return Err(Error::State);
        }
        for track in state.tracks.values() {
            track.set_duration(time)?;
        }
        state.ended = false;
        state.duration = Some(time);
        Ok(())
    }

    fn add(&self, id: u32, mime: &str, notify: Notify) -> Result<Arc<dyn Buffer>, Error> {
        let kind = mime.split('/').next().unwrap_or_default().trim();
        let mut state = self.buffers.lock().map_err(|_| Error::State)?;
        if state.tracks.contains_key(&id) {
            return Err(Error::State);
        }
        if state.ended
            || (state.retired_audio && kind.eq_ignore_ascii_case("audio"))
            || (state.retired_video && kind.eq_ignore_ascii_case("video"))
        {
            return Err(Error::Unsupported);
        }
        let mime = CString::new(mime).map_err(|_| Error::Type)?;
        let track = Track::new(state.bin.as_ref().ok_or(Error::State)?, &mime, id, &notify)?;
        if let Some(time) = state.duration {
            track.set_duration(time)?;
        }
        state.tracks.insert(id, track);
        Ok(Arc::new(NativeBuffer {
            buffers: Arc::downgrade(&self.buffers),
            id,
            notify,
        }))
    }

    fn remove(&self, id: u32) -> Result<(), Error> {
        let mut state = self.buffers.lock().map_err(|_| Error::State)?;
        let track = state.tracks.remove(&id).ok_or(Error::NotFound)?;
        state.retired_audio |= track.element.property::<u32>("n-audio") > 0;
        state.retired_video |= track.element.property::<u32>("n-video") > 0;
        drop(state);
        drop(track);
        Ok(())
    }

    fn end(&self, error: u32) -> Result<(), Error> {
        if error > 2 {
            return Err(Error::Type);
        }
        let mut state = self.buffers.lock().map_err(|_| Error::State)?;
        if state.bin.is_none() {
            return Err(Error::State);
        }
        for track in state.tracks.values() {
            check(|err| unsafe {
                gst_media_source_end_of_stream(track.source.as_ptr(), error, err)
            })?;
        }
        state.ended = error == 0;
        state.refresh_end()
    }
}

#[derive(Default)]
struct Mp4Segments {
    data: Vec<u8>,
    cursor: usize,
}

impl Mp4Segments {
    fn push(&mut self, bytes: Vec<u8>) -> Result<Option<Vec<u8>>, Error> {
        const LIMIT: usize = 1 << 24;
        if bytes.len() > LIMIT - self.data.len() {
            return Err(Error::Quota);
        }
        if self.data.is_empty() {
            self.data = bytes;
        } else {
            self.data.extend_from_slice(&bytes);
        }
        let mut end = 0;
        loop {
            let rest = &self.data[self.cursor..];
            let Some(header) = rest.first_chunk::<8>() else {
                break;
            };
            let (size, minimum) = match u32::from_be_bytes(header[..4].try_into().unwrap()) {
                0 => return Err(Error::Unsupported),
                1 => {
                    let Some(extended) = rest[8..].first_chunk::<8>() else {
                        break;
                    };
                    (u64::from_be_bytes(*extended), 16)
                }
                size => (u64::from(size), 8),
            };
            if size < minimum {
                return Err(Error::Type);
            }
            if size > LIMIT as u64 {
                return Err(Error::Quota);
            }
            if size > rest.len() as u64 {
                break;
            }
            self.cursor += size as usize;
            if matches!(&header[4..], b"moov" | b"mdat") {
                end = self.cursor;
            }
        }
        if end == 0 {
            return Ok(None);
        }
        let partial = self.data.split_off(end);
        self.cursor -= end;
        Ok(Some(std::mem::replace(&mut self.data, partial)))
    }
}

struct NativeBuffer {
    buffers: Weak<Buffers>,
    id: u32,
    notify: Notify,
}

impl NativeBuffer {
    fn with<T>(&self, f: impl FnOnce(&mut Track) -> Result<T, Error>) -> Result<T, Error> {
        let buffers = self.buffers.upgrade().ok_or(Error::State)?;
        let mut buffers = buffers.lock().map_err(|_| Error::State)?;
        f(buffers.tracks.get_mut(&self.id).ok_or(Error::State)?)
    }

    fn change<T>(&self, f: impl FnOnce(&mut Track) -> Result<T, Error>) -> Result<T, Error> {
        self.with(|track| {
            if unsafe { gst_media_source_get_ready_state(track.source.as_ptr()) } != 1 {
                return Err(Error::Unsupported);
            }
            f(track)
        })
    }

    fn complete(&self) {
        (self.notify)(Event::Update);
        (self.notify)(Event::End);
    }
}

impl Buffer for NativeBuffer {
    fn append(&self, bytes: Vec<u8>) -> Result<(), Error> {
        let submitted = self.change(|track| {
            let Some(bytes) = track.pending.push(bytes)? else {
                return Ok(false);
            };
            let b = track.buffer.as_ptr();
            if track.element.is_locked_state() {
                track.element.set_locked_state(false);
                if track.element.sync_state_with_parent().is_err() {
                    track.element.set_locked_state(true);
                    return Err(Error::State);
                }
            }
            let bytes = gst::Buffer::from_mut_slice(bytes);
            check(|err| unsafe { gst_source_buffer_append_buffer(b, bytes.into_glib_ptr(), err) })?;
            Ok(true)
        })?;
        if !submitted {
            self.complete();
        }
        Ok(())
    }

    fn remove(&self, start: f64, end: f64) -> Result<(), Error> {
        if self
            .buffered()?
            .iter()
            .any(|r| start < r.end && end > r.start)
        {
            return Err(Error::Unsupported);
        }
        self.complete();
        Ok(())
    }

    fn abort(&self) -> Result<(), Error> {
        self.change(|track| {
            let b = track.buffer.as_ptr();
            if unsafe { gst_source_buffer_get_updating(b) } != 0 {
                return Err(Error::Unsupported);
            }
            track.pending = Mp4Segments::default();
            check(|err| unsafe { gst_source_buffer_set_append_window_end(b, u64::MAX, err) })
        })
    }

    fn buffered(&self) -> Result<Vec<Range<f64>>, Error> {
        self.with(|track| {
            Ok(track
                .ranges()?
                .into_iter()
                .map(|range| {
                    gst::ClockTime::from_nseconds(range.start).seconds_f64()
                        ..gst::ClockTime::from_nseconds(range.end).seconds_f64()
                })
                .collect())
        })
    }

    fn set_sequence(&self, sequence: bool) -> Result<(), Error> {
        self.change(|track| {
            let b = track.buffer.as_ptr();
            check(|err| unsafe { gst_source_buffer_set_append_mode(b, i32::from(sequence), err) })
        })
    }

    fn set_offset(&self, seconds: f64) -> Result<(), Error> {
        let value = nanos(seconds)?;
        self.change(|track| {
            let b = track.buffer.as_ptr();
            check(|err| unsafe { gst_source_buffer_set_timestamp_offset(b, value, err) })
        })
    }

    fn set_window_start(&self, seconds: f64) -> Result<(), Error> {
        self.change(|_| {
            if seconds == 0. {
                Ok(())
            } else {
                Err(Error::Unsupported)
            }
        })
    }

    fn set_window_end(&self, seconds: f64) -> Result<(), Error> {
        let value = upper_bound(seconds)?;
        self.change(|track| {
            let b = track.buffer.as_ptr();
            check(|err| unsafe { gst_source_buffer_set_append_window_end(b, value, err) })
        })
    }
}
