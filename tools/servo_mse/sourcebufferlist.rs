use dom_struct::dom_struct;
use js::context::JSContext;
use script_bindings::cell::DomRefCell;
use script_bindings::reflector::reflect_dom_object;

use crate::dom::bindings::codegen::Bindings::SourceBufferListBinding::SourceBufferListMethods;
use crate::dom::bindings::root::{Dom, DomRoot};
use crate::dom::eventtarget::EventTarget;
use crate::dom::mediasource::queue_event;
use crate::dom::sourcebuffer::SourceBuffer;
use crate::dom::window::Window;

#[dom_struct]
pub(crate) struct SourceBufferList {
    eventtarget: EventTarget,
    entries: DomRefCell<Vec<Dom<SourceBuffer>>>,
}

impl SourceBufferList {
    pub(crate) fn new(cx: &mut JSContext, window: &Window) -> DomRoot<Self> {
        reflect_dom_object(
            cx,
            Box::new(Self {
                eventtarget: EventTarget::new_inherited(),
                entries: Default::default(),
            }),
            window,
        )
    }

    pub(crate) fn items(&self) -> Vec<DomRoot<SourceBuffer>> {
        self.entries
            .borrow()
            .iter()
            .map(|entry| DomRoot::from_ref(&**entry))
            .collect()
    }

    pub(crate) fn contains(&self, buffer: &SourceBuffer) -> bool {
        self.entries.borrow().iter().any(|entry| &**entry == buffer)
    }

    pub(crate) fn add(&self, buffer: &SourceBuffer) {
        let mut entries = self.entries.borrow_mut();
        let index = entries.partition_point(|entry| entry.id() < buffer.id());
        entries.insert(index, Dom::from_ref(buffer));
        drop(entries);
        queue_event(&self.eventtarget, "addsourcebuffer");
    }

    pub(crate) fn remove(&self, buffer: &SourceBuffer) {
        let mut entries = self.entries.borrow_mut();
        if let Some(index) = entries.iter().position(|entry| &**entry == buffer) {
            entries.remove(index);
            drop(entries);
            queue_event(&self.eventtarget, "removesourcebuffer");
        }
    }
}

impl SourceBufferListMethods<crate::DomTypeHolder> for SourceBufferList {
    fn Length(&self) -> u32 {
        self.entries.borrow().len() as u32
    }

    fn IndexedGetter(&self, index: u32) -> Option<DomRoot<SourceBuffer>> {
        self.entries
            .borrow()
            .get(index as usize)
            .map(|entry| DomRoot::from_ref(&**entry))
    }

    event_handler!(addsourcebuffer, GetOnaddsourcebuffer, SetOnaddsourcebuffer);
    event_handler!(
        removesourcebuffer,
        GetOnremovesourcebuffer,
        SetOnremovesourcebuffer
    );
}
