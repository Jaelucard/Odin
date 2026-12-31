use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::sync::{Arc, Mutex};

use dom_struct::dom_struct;
use js::context::JSContext;
use script_bindings::reflector::reflect_dom_object;
use servo_media::player::mse;
use stylo_atoms::Atom;

use crate::dom::bindings::buffer_source::get_buffer_source_copy;
use crate::dom::bindings::codegen::Bindings::SourceBufferBinding::{
    AppendMode, SourceBufferMethods,
};
use crate::dom::bindings::codegen::UnionTypes::ArrayBufferViewOrArrayBuffer;
use crate::dom::bindings::error::{Error, ErrorResult, Fallible};
use crate::dom::bindings::num::Finite;
use crate::dom::bindings::refcounted::Trusted;
use crate::dom::bindings::reflector::DomGlobal;
use crate::dom::bindings::root::{DomRoot, MutNullableDom};
use crate::dom::eventtarget::EventTarget;
use crate::dom::mediasource::{MediaSource, failure, queue_event};
use crate::dom::timeranges::{TimeRanges, TimeRangesContainer};
use crate::tasks::task_source::SendableTaskSource;

#[derive(MallocSizeOf)]
enum Operation {
    Append(Vec<u8>),
    Remove(f64, f64),
}

struct Pending {
    tasks: SendableTaskSource,
    target: Trusted<SourceBuffer>,
    generation: u64,
    result: mse::Event,
}

#[dom_struct]
pub(crate) struct SourceBuffer {
    eventtarget: EventTarget,
    owner: MutNullableDom<MediaSource>,
    id: u32,
    mode: Cell<AppendMode>,
    updating: Cell<bool>,
    removing: Cell<bool>,
    waiting: Cell<bool>,
    reset_window: Cell<bool>,
    #[no_trace]
    queued: RefCell<Option<Operation>>,
    generation: Cell<u64>,
    offset: Cell<Finite<f64>>,
    start: Cell<Finite<f64>>,
    end: Cell<f64>,
    #[no_trace]
    #[ignore_malloc_size_of = "servo_media"]
    backend: RefCell<Option<Arc<dyn mse::Buffer>>>,
    #[no_trace]
    #[ignore_malloc_size_of = "servo_media"]
    pending: Arc<Mutex<Option<Pending>>>,
}

impl SourceBuffer {
    pub(crate) fn new(
        cx: &mut JSContext,
        owner: &MediaSource,
        id: u32,
        source: &dyn mse::Source,
        mime: &str,
        activate: impl FnOnce() + Send + 'static,
    ) -> Fallible<DomRoot<Self>> {
        let pending: Arc<Mutex<Option<Pending>>> = Arc::default();
        let weak = Arc::downgrade(&pending);
        let global = owner.global();
        let registration = Mutex::new(Some(activate));
        let notify = Arc::new(move |event| {
            if event == mse::Event::Active {
                if let Ok(mut registration) = registration.lock()
                    && let Some(activate) = registration.take()
                {
                    activate();
                }
                return;
            }
            let Some(pending) = weak.upgrade() else {
                return;
            };
            let Ok(mut operation) = pending.lock() else {
                return;
            };
            if event != mse::Event::End {
                if let Some(op) = operation.as_mut() {
                    op.result = event;
                }
                return;
            }
            if let Some(op) = operation.take() {
                drop(operation);
                op.tasks.queue(task!(source_buffer_update: move |cx| {
                    let buffer = op.target.root();
                    buffer.finish(cx, op.generation, op.result);
                }));
            }
        });
        let backend = source.add(id, mime, notify).map_err(failure)?;
        let buffer = reflect_dom_object(
            cx,
            Box::new(Self {
                eventtarget: EventTarget::new_inherited(),
                owner: Default::default(),
                id,
                mode: Cell::new(AppendMode::Segments),
                updating: Cell::new(false),
                removing: Cell::new(false),
                waiting: Cell::new(false),
                reset_window: Cell::new(false),
                queued: RefCell::new(None),
                generation: Cell::new(0),
                offset: Default::default(),
                start: Default::default(),
                end: Cell::new(f64::INFINITY),
                backend: RefCell::new(Some(backend)),
                pending,
            }),
            global.as_window(),
        );
        buffer.owner.set(Some(owner));
        Ok(buffer)
    }

    pub(crate) fn id(&self) -> u32 {
        self.id
    }

    pub(crate) fn busy(&self) -> bool {
        self.updating.get()
    }

    fn idle(&self) -> Fallible<Arc<dyn mse::Buffer>> {
        if self.busy() {
            return Err(Error::InvalidState(None));
        }
        self.backend
            .borrow()
            .clone()
            .ok_or(Error::InvalidState(None))
    }

    fn source(&self) -> Fallible<DomRoot<MediaSource>> {
        self.owner.get().ok_or(Error::InvalidState(None))
    }

    pub(crate) fn ranges(&self) -> Fallible<Vec<Range<f64>>> {
        let backend = self.backend.borrow();
        let buffer = backend.as_ref().ok_or(Error::InvalidState(None))?;
        Ok(buffer
            .buffered()
            .map_err(failure)?
            .into_iter()
            .filter(|r| {
                r.start.is_finite() && r.end.is_finite() && r.start >= 0. && r.start < r.end
            })
            .collect())
    }

    fn start_update(&self, operation: Operation) -> ErrorResult {
        self.source()?.ensure_writable()?;
        let generation = self.generation.get().wrapping_add(1);
        self.generation.set(generation);
        self.updating.set(true);
        self.removing
            .set(matches!(operation, Operation::Remove(..)));
        self.queued.replace(Some(operation));
        let target = Trusted::new(self);
        self.global()
            .task_manager()
            .media_element_task_source()
            .queue(task!(source_buffer_start: move |cx| {
                let buffer = target.root();
                buffer.eventtarget.fire_event(cx, Atom::from("updatestart"));
                if buffer.generation.get() == generation {
                    buffer.submit(cx);
                }
            }));
        Ok(())
    }

    fn submit(&self, cx: &mut JSContext) {
        let generation = self.generation.get();
        let Some(backend) = self.backend.borrow().clone() else {
            return;
        };
        let Ok(mut pending) = self.pending.lock() else {
            self.finish(cx, generation, mse::Event::Error);
            return;
        };
        if pending.is_some() {
            self.waiting.set(true);
            return;
        }
        let Some(op) = self.queued.take() else {
            return;
        };
        *pending = Some(Pending {
            tasks: self
                .global()
                .task_manager()
                .media_element_task_source()
                .to_sendable(),
            target: Trusted::new(self),
            generation,
            result: mse::Event::Error,
        });
        drop(pending);
        let result = self
            .reset_if_needed(backend.as_ref())
            .and_then(|()| match op {
                Operation::Append(bytes) => backend.append(bytes),
                Operation::Remove(start, end) => backend.remove(start, end),
            });
        if result.is_err() {
            if let Ok(mut pending) = self.pending.lock() {
                pending.take();
            }
            self.finish(cx, generation, mse::Event::Error);
        }
    }

    fn reset_if_needed(&self, backend: &dyn mse::Buffer) -> Result<(), mse::Error> {
        if self.reset_window.replace(false) {
            backend.abort()?;
        }
        Ok(())
    }

    fn finish(&self, cx: &mut JSContext, generation: u64, result: mse::Event) {
        if self.generation.get() != generation {
            if self.waiting.replace(false) {
                self.submit(cx);
            } else if self.reset_window.get()
                && let Some(backend) = self.backend.borrow().as_ref()
            {
                let _ = self.reset_if_needed(backend.as_ref());
            }
            return;
        }
        if !self.updating.replace(false) {
            return;
        }
        self.removing.set(false);
        let event = match result {
            mse::Event::Update => "update",
            mse::Event::Abort => "abort",
            _ => "error",
        };
        queue_event(&self.eventtarget, "updateend");
        self.eventtarget.fire_event(cx, Atom::from(event));
    }

    fn cancel(&self) {
        self.generation.set(self.generation.get().wrapping_add(1));
        self.queued.take();
        self.waiting.set(false);
        self.removing.set(false);
        if self.updating.replace(false) {
            queue_event(&self.eventtarget, "abort");
            queue_event(&self.eventtarget, "updateend");
        }
    }

    pub(crate) fn detach(&self) {
        self.cancel();
        if let Ok(mut pending) = self.pending.lock() {
            pending.take();
        }
        self.owner.set(None);
        self.backend.take();
    }
}

impl SourceBufferMethods<crate::DomTypeHolder> for SourceBuffer {
    fn Mode(&self) -> AppendMode {
        self.mode.get()
    }

    fn SetMode(&self, mode: AppendMode) -> ErrorResult {
        let backend = self.idle()?;
        self.source()?.ensure_writable()?;
        backend
            .set_sequence(mode == AppendMode::Sequence)
            .map_err(failure)?;
        self.mode.set(mode);
        Ok(())
    }

    fn Updating(&self) -> bool {
        self.busy()
    }

    fn GetBuffered(&self, cx: &mut JSContext) -> Fallible<DomRoot<TimeRanges>> {
        let mut times = TimeRangesContainer::default();
        for range in self.ranges()? {
            let _ = times.add(range.start, range.end);
        }
        Ok(TimeRanges::new(cx, self.global().as_window(), times))
    }

    fn TimestampOffset(&self) -> Finite<f64> {
        self.offset.get()
    }

    fn SetTimestampOffset(&self, offset: Finite<f64>) -> ErrorResult {
        let backend = self.idle()?;
        self.source()?.ensure_writable()?;
        backend.set_offset(*offset).map_err(failure)?;
        self.offset.set(offset);
        Ok(())
    }

    fn AppendWindowStart(&self) -> Finite<f64> {
        self.start.get()
    }

    fn SetAppendWindowStart(&self, value: Finite<f64>) -> ErrorResult {
        let backend = self.idle()?;
        if *value < 0. || *value >= self.end.get() {
            return Err(Error::Type(c"Invalid append window start".into()));
        }
        backend.set_window_start(*value).map_err(failure)?;
        self.start.set(value);
        Ok(())
    }

    fn AppendWindowEnd(&self) -> f64 {
        self.end.get()
    }

    fn SetAppendWindowEnd(&self, value: f64) -> ErrorResult {
        let backend = self.idle()?;
        if value.is_nan() || value <= *self.start.get() {
            return Err(Error::Type(c"Invalid append window end".into()));
        }
        backend.set_window_end(value).map_err(failure)?;
        self.end.set(value);
        Ok(())
    }

    fn AppendBuffer(&self, _: &mut JSContext, data: ArrayBufferViewOrArrayBuffer) -> ErrorResult {
        self.idle()?;
        self.start_update(Operation::Append(get_buffer_source_copy((&data).into())))
    }

    fn Abort(&self) -> ErrorResult {
        let source = self.source()?;
        if !source.is_open() || self.removing.get() {
            return Err(Error::InvalidState(None));
        }
        let backend = self
            .backend
            .borrow()
            .clone()
            .ok_or(Error::InvalidState(None))?;
        let active = self
            .pending
            .lock()
            .map_err(|_| Error::InvalidState(None))?
            .is_some();
        self.reset_window.set(true);
        if !active {
            self.reset_if_needed(backend.as_ref()).map_err(failure)?;
        }
        self.cancel();
        self.start.set(Finite::default());
        self.end.set(f64::INFINITY);
        Ok(())
    }

    fn Remove(&self, start: Finite<f64>, end: f64) -> ErrorResult {
        self.idle()?;
        let duration = self.source()?.duration_seconds();
        if duration.is_nan() || *start < 0. || *start > duration || end.is_nan() || end <= *start {
            return Err(Error::Type(c"Invalid removal range".into()));
        }
        if self
            .ranges()?
            .iter()
            .any(|r| *start < r.end && end > r.start)
        {
            return Err(Error::NotSupported(None));
        }
        self.start_update(Operation::Remove(*start, end))
    }

    event_handler!(updatestart, GetOnupdatestart, SetOnupdatestart);
    event_handler!(update, GetOnupdate, SetOnupdate);
    event_handler!(updateend, GetOnupdateend, SetOnupdateend);
    event_handler!(error, GetOnerror, SetOnerror);
    event_handler!(abort, GetOnabort, SetOnabort);
}
