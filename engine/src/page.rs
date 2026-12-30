use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::{c_char, CString};
use std::ptr;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dpi::PhysicalSize;
use euclid::Scale;
use servo::{
    ConsoleLogLevel, DeviceIntPoint, DeviceIntRect, DeviceIntSize, EventLoopWaker, InputEvent,
    JSValue, LoadStatus, NavigationRequest, PermissionRequest, SoftwareRenderingContext,
    TraversalId, WebResourceLoad, WebView, WebViewBuilder, WebViewDelegate,
};
use url::Url;

use crate::navigation::{GetIntent, Navigation, Verdict};
use crate::{guard, string, text, OdinEngine, Wake};

const INPUT_DOCUMENT: &str = r#"document.body &&
    (document.readyState === 'interactive' || document.readyState === 'complete') &&
    location.protocol !== 'about:' && document.title !== 'Certificate error' &&
    document.title !== 'Error loading page' &&
    !(performance.getEntriesByType?.('navigation')?.[0]?.responseStatus >= 400)
    ? location.href : ''"#;

// A Servo-generated network or certificate error is itself a complete HTML
// document. Don't treat it, a crash page, or an incomplete document as success.
// Return a string rather than retaining DOM objects across navigations.
const VERIFY: &str = r#"'odin:check';((restoring) => {
  if (document.readyState !== 'complete') return 'Document is not complete';
  const first = document.querySelector('body > p:first-child')?.textContent;
  if (document.title === 'Error loading page' && first?.startsWith('Could not load the requested page:'))
    return first;
  if (document.title === 'Certificate error' && document.querySelector('#allow') &&
      document.querySelector('#bytes')) return 'Certificate error';
  if (first === 'Servo crashed!') return 'Servo crashed';
  if (restoring && document.querySelector('input[type="password"]'))
    return 'Sign-in may be required. Keep the recovery record.';
  const status = globalThis.performance?.getEntriesByType?.('navigation')?.[0]?.responseStatus;
  if (status >= 400) return 'HTTP ' + status;
  return location.href;
})"#;

fn allowed(url: &Url) -> bool {
    url.as_str() == "about:blank"
        || (matches!(url.scheme(), "http" | "https")
            && url.has_host()
            && url.username().is_empty()
            && url.password().is_none())
}

fn parse_url(value: &str) -> Result<Url, String> {
    let url = Url::parse(value).map_err(|error| format!("Invalid URL: {error}"))?;
    if !allowed(&url) {
        return Err("Use an HTTP(S) address without embedded credentials or about:blank".into());
    }
    Ok(url)
}

#[repr(C)]
struct OdinEvent {
    generation: u64,
    request: u64,
    kind: i32,
    url: *const c_char,
    title: *const c_char,
    detail: *const c_char,
}

const UPDATED: i32 = 1;
const SUCCEEDED: i32 = 2;
const FAILED: i32 = 3;
const JS_RESULT: i32 = 4;
const JS_ERROR: i32 = 5;

struct Message {
    generation: u64,
    request: u64,
    kind: i32,
    url: Option<CString>,
    title: Option<CString>,
    detail: Option<CString>,
}

impl Message {
    fn event(&self) -> OdinEvent {
        let borrow = |s: &Option<CString>| s.as_ref().map_or(ptr::null(), |s| s.as_ptr());
        OdinEvent {
            generation: self.generation,
            request: self.request,
            kind: self.kind,
            url: borrow(&self.url),
            title: borrow(&self.title),
            detail: borrow(&self.detail),
        }
    }
}

struct Delegate {
    navigation: RefCell<Navigation>,
    traversal: RefCell<Option<TraversalId>>,
    title: RefCell<Option<String>>,
    queue: RefCell<VecDeque<Message>>,
    dirty: Cell<bool>,
    unsafe_history: Cell<bool>,
    get_intent: RefCell<GetIntent>,
    script_errors: Cell<u32>,
    read_identity: Cell<u64>,
    possible_edits: Cell<bool>,
    next_probe: Cell<Option<Instant>>,
    broken: Cell<bool>,
    loading: Cell<bool>,
}

impl Delegate {
    fn new(navigation: Navigation) -> Self {
        Self {
            navigation: RefCell::new(navigation),
            traversal: RefCell::default(),
            title: RefCell::default(),
            queue: RefCell::default(),
            dirty: Cell::new(true),
            unsafe_history: Cell::new(false),
            get_intent: RefCell::default(),
            script_errors: Cell::new(0),
            read_identity: Cell::new(0),
            possible_edits: Cell::new(false),
            next_probe: Cell::new(None),
            broken: Cell::new(false),
            loading: Cell::new(true),
        }
    }

    fn send(&self, kind: i32, detail: Option<&str>) {
        let nav = self.navigation.borrow();
        let mut queue = self.queue.borrow_mut();
        // URL and title can change together or arbitrarily often in scripts.
        if kind == UPDATED && queue.back().is_some_and(|last| last.kind == UPDATED) {
            queue.pop_back();
        }
        queue.push_back(Message {
            generation: nav.generation,
            request: 0,
            kind,
            url: nav.committed.as_deref().map(string),
            title: self.title.borrow().as_deref().map(string),
            detail: detail.map(string),
        });
    }

    fn finish(&self, verdict: Option<Verdict>) {
        match verdict {
            Some(Verdict::Success(_)) => self.send(SUCCEEDED, None),
            Some(Verdict::Updated) => self.send(UPDATED, None),
            Some(Verdict::Failed(reason)) => self.send(FAILED, Some(&reason)),
            None => (),
        }
    }

    fn fail(&self, reason: &str) {
        let verdict = self.navigation.borrow_mut().fail(reason);
        self.finish(verdict);
    }

    fn broken(&self, reason: &str) {
        if !self.broken.replace(true) {
            if self.navigation.borrow().pending() {
                self.fail(reason);
            } else {
                self.send(FAILED, Some(reason));
            }
        }
    }

    fn ready(&self) -> bool {
        !self.broken.get() && !self.loading.get() && self.navigation.borrow().ready()
    }

    fn interactive(&self) -> bool {
        self.ready() || (!self.broken.get() && self.navigation.borrow().early_input())
    }
}

impl WebViewDelegate for Delegate {
    fn show_console_message(&self, _: WebView, level: ConsoleLogLevel, message: String) {
        // Servo 0.9 reports script exceptions through GlobalScope::report_an_error.
        // Count only those diagnostics. Never persist console text or source URLs.
        if matches!(level, ConsoleLogLevel::Error) && message.starts_with("Error at ") {
            self.script_errors
                .set(self.script_errors.get().saturating_add(1));
        }
    }

    fn notify_new_frame_ready(&self, _: WebView) {
        self.dirty.set(true);
    }

    fn notify_url_changed(&self, _: WebView, url: Url) {
        self.read_identity.set(0);
        self.navigation.borrow_mut().commit(url.to_string());
        self.send(UPDATED, None);
    }

    fn notify_page_title_changed(&self, _: WebView, title: Option<String>) {
        self.title.replace(title);
        self.send(UPDATED, None);
    }

    fn notify_load_status_changed(&self, _: WebView, status: LoadStatus) {
        match status {
            LoadStatus::Started => {
                self.read_identity.set(0);
                self.next_probe.set(None);
                self.possible_edits.set(false);
                self.loading.set(true);
                self.navigation.borrow_mut().started();
            }
            LoadStatus::HeadParsed => self.navigation.borrow_mut().body_available(),
            LoadStatus::Complete => {
                self.next_probe.set(None);
                self.loading.set(false);
                self.navigation.borrow_mut().complete();
            }
            LoadStatus::Stopped => {
                self.loading.set(false);
                self.fail("Page stopped loading");
            }
        }
    }

    fn notify_traversal_complete(&self, view: WebView, id: TraversalId) {
        if self.traversal.borrow().as_ref() == Some(&id) {
            self.traversal.take();
            let complete = view.load_status() == LoadStatus::Complete;
            self.loading.set(!complete);
            self.navigation.borrow_mut().traversed(complete);
        }
    }

    fn notify_closed(&self, _: WebView) {
        self.broken("Page requested closure");
    }

    fn notify_crashed(&self, _: WebView, reason: String, _: Option<String>) {
        self.broken(&format!("Servo page crashed: {reason}"));
    }

    fn load_web_resource(&self, _: WebView, load: WebResourceLoad) {
        let request = load.request();
        if request.is_for_main_frame {
            self.read_identity.set(0);
            self.get_intent
                .borrow_mut()
                .request(request.method.as_str(), request.url.as_str());
        }
        if request.is_for_main_frame && request.method.as_str() != "GET" {
            // Servo may have to fetch an evicted history entry. Avoid replaying
            // any ambiguous submission, including redirects after POST.
            self.unsafe_history.set(true);
        }
        // Dropping the load lets Servo perform the request normally.
    }

    fn request_navigation(&self, _: WebView, request: NavigationRequest) {
        if !allowed(&request.url) {
            request.deny();
        }
    }

    fn request_permission(&self, _: WebView, request: PermissionRequest) {
        request.deny();
    }
}

pub(crate) struct OdinPage {
    pub(crate) view: WebView,
    delegate: Rc<Delegate>,
    last: Option<Message>,
    visible: bool,
    wake: Wake,
}

impl OdinPage {
    pub(crate) fn note_possible_edit(&self) {
        self.delegate.possible_edits.set(true);
    }

    pub(crate) fn input(&self, event: InputEvent, needs_focus: bool) -> Result<bool, String> {
        if !self.visible || !self.delegate.interactive() || (needs_focus && !self.view.focused()) {
            return Err("Page is not the input target".into());
        }
        self.view.notify_input_event(event);
        self.wake.wake();
        Ok(true)
    }

    fn probe_input(&self) {
        let Some(ticket) = self.delegate.navigation.borrow_mut().input_probe() else {
            return;
        };
        let delegate = Rc::downgrade(&self.delegate);
        self.view
            .evaluate_javascript(INPUT_DOCUMENT, move |result| {
                let Some(delegate) = delegate.upgrade() else {
                    return;
                };
                let url = match result {
                    Ok(JSValue::String(url)) if parse_url(&url).is_ok() => url,
                    _ => String::new(),
                };
                if delegate.navigation.borrow_mut().confirm_input(ticket, &url) {
                    delegate
                        .next_probe
                        .set(Some(Instant::now() + Duration::from_millis(50)));
                }
            });
        self.wake.wake();
    }

    fn verify_document(&self) {
        if self
            .delegate
            .next_probe
            .get()
            .is_some_and(|when| Instant::now() < when)
        {
            return;
        }
        self.delegate.next_probe.set(None);
        self.probe_input();
        let Some(ticket) = self.delegate.navigation.borrow_mut().probe() else {
            return;
        };
        let delegate = Rc::downgrade(&self.delegate);
        let restoring = self.delegate.navigation.borrow().restoring();
        self.view
            .evaluate_javascript(format!("{VERIFY}({restoring})"), move |result| {
                let Some(delegate) = delegate.upgrade() else {
                    return;
                };
                let mut identity = 0;
                let result = match result {
                    Ok(JSValue::Array(mut reply)) if reply.len() == 2 => {
                        if let Some(JSValue::String(value)) = reply.pop() {
                            identity = u64::from_str_radix(&value, 16).unwrap_or(0);
                        }
                        Ok(reply.pop().unwrap_or(JSValue::Undefined))
                    }
                    other => other,
                };
                let result = match result {
                    Ok(JSValue::String(value))
                        if value == "Document is not complete"
                            && delegate.navigation.borrow_mut().wait_for_document(ticket) =>
                    {
                        delegate
                            .next_probe
                            .set(Some(Instant::now() + Duration::from_millis(50)));
                        return;
                    }
                    Ok(JSValue::String(value)) if parse_url(&value).is_ok() => Ok(value),
                    Ok(JSValue::String(reason)) => Err(reason),
                    Ok(_) => Err("Could not verify the active document".to_owned()),
                    Err(error) => Err(format!("Document verification failed: {error:?}")),
                };
                let verdict = delegate.navigation.borrow_mut().verify(ticket, result);
                if matches!(verdict, Some(Verdict::Success(_))) {
                    delegate.read_identity.set(identity);
                }
                delegate.finish(verdict);
            });
        self.wake.wake();
    }
}

fn size(width: u32, height: u32, scale: f32) -> Result<PhysicalSize<u32>, String> {
    if width == 0
        || height == 0
        || width > 16_384
        || height > 16_384
        || !scale.is_finite()
        || scale <= 0.0
    {
        return Err("Invalid viewport size or backing scale".into());
    }
    Ok(PhysicalSize::new(width, height))
}

impl OdinEngine {
    fn rendering_context(
        &self,
        size: PhysicalSize<u32>,
    ) -> Result<Rc<SoftwareRenderingContext>, String> {
        #[cfg(feature = "shared-paint")]
        if let Some(context) = self.context.borrow().upgrade() {
            return Ok(context);
        }
        let context = Rc::new(
            SoftwareRenderingContext::new(size)
                .map_err(|error| format!("Servo rendering context: {error:?}"))?,
        );
        #[cfg(feature = "shared-paint")]
        self.context.replace(Rc::downgrade(&context));
        Ok(context)
    }
}

#[no_mangle]
unsafe extern "C" fn odin_open(
    engine: *const OdinEngine,
    generation: u64,
    url: *const c_char,
    restore: bool,
    width: u32,
    height: u32,
    scale: f32,
) -> *mut OdinPage {
    guard(|| {
        let engine = &*engine;
        let url = parse_url(text(url)?)?;
        let viewport = size(width, height, scale)?;
        let context = engine.rendering_context(viewport)?;
        let delegate = Rc::new(Delegate::new(Navigation::new(
            generation,
            restore.then(|| url.to_string()),
        )));
        delegate.get_intent.borrow_mut().address(url.as_str());
        let builder = WebViewBuilder::new(&engine.servo, context);
        #[cfg(feature = "shared-paint")]
        let builder = builder.viewport_size(viewport);
        let view = builder
            .url(url)
            .hidpi_scale_factor(Scale::new(scale))
            .delegate(delegate.clone())
            .build();
        view.set_focused(false);
        view.hide();
        engine.wake.wake();
        Ok(Box::into_raw(Box::new(OdinPage {
            view,
            delegate,
            last: None,
            visible: false,
            wake: engine.wake.clone(),
        })))
    })
}

#[no_mangle]
unsafe extern "C" fn odin_close(page: *mut OdinPage) {
    guard(|| {
        let page = Box::from_raw(page);
        let wake = page.wake.clone();
        drop(page);
        wake.wake();
        Ok(())
    });
}

#[no_mangle]
unsafe extern "C" fn odin_navigate(
    page: *const OdinPage,
    generation: u64,
    action: i32,
    target: *const c_char,
) -> bool {
    guard(|| {
        let page = &*page;
        let view = &page.view;
        let delegate = &page.delegate;
        if delegate.loading.get() || delegate.broken.get() {
            return Err("Navigation is still active or requires a fresh page".into());
        }
        if !delegate.navigation.borrow_mut().advance(generation) {
            return Err("Stale or overlapping navigation".into());
        }
        if action != 1 && delegate.unsafe_history.get() {
            return Err("Cannot safely replay this tab's history after a submission".into());
        }
        let mut nav = Navigation::new(generation, None);
        match action {
            1 => {
                let url = parse_url(text(target)?)?;
                delegate.get_intent.borrow_mut().address(url.as_str());
                // A fragment-only navigation may have no new load status.
                if let Some(mut old) = view.url() {
                    if old.fragment() != url.fragment() {
                        old.set_fragment(url.fragment());
                        if old == url {
                            nav.complete();
                        }
                    }
                }
                view.load(url);
            }
            2 | 3 => {
                let id = if action == 2 && view.can_go_back() {
                    view.go_back(1)
                } else if action == 3 && view.can_go_forward() {
                    view.go_forward(1)
                } else {
                    return Err("No history entry in that direction".into());
                };
                delegate.get_intent.take();
                delegate.traversal.replace(Some(id));
                nav.wait_for_traversal();
            }
            4 => {
                let url = view.url().ok_or("No page to reload")?;
                // Only revalidate a previously observed, host-initiated GET.
                // A form or page-driven navigation cannot acquire that status.
                let previous = delegate.get_intent.take();
                if previous.matches(url.as_str()) {
                    delegate.get_intent.borrow_mut().address(url.as_str());
                }
                nav.commit(url.to_string());
                view.reload();
            }
            _ => return Err("Unknown navigation command".into()),
        }
        delegate.navigation.replace(nav);
        delegate.title.take();
        page.wake.wake();
        Ok(true)
    })
}

#[no_mangle]
unsafe extern "C" fn odin_display(page: *mut OdinPage, visible: bool, focused: bool) -> bool {
    guard(|| {
        let page = &mut *page;
        if visible != page.visible {
            if visible {
                page.view.show();
                page.delegate.dirty.set(true);
            } else {
                page.view.hide();
            }
            page.visible = visible;
        }
        page.view.set_focused(visible && focused);
        page.wake.wake();
        Ok(true)
    })
}

#[no_mangle]
unsafe extern "C" fn odin_resize(
    page: *const OdinPage,
    width: u32,
    height: u32,
    scale: f32,
) -> bool {
    guard(|| {
        let page = &*page;
        let size = size(width, height, scale)?;
        page.view.set_hidpi_scale_factor(Scale::new(scale));
        page.view.resize(size);
        page.delegate.dirty.set(true);
        page.wake.wake();
        Ok(true)
    })
}

#[no_mangle]
unsafe extern "C" fn odin_animating(page: *const OdinPage) -> bool {
    guard(|| Ok((*page).visible && (*page).view.animating()))
}

#[no_mangle]
unsafe extern "C" fn odin_ready(page: *const OdinPage) -> bool {
    guard(|| Ok((&*page).delegate.ready()))
}

#[no_mangle]
unsafe extern "C" fn odin_interactive(page: *const OdinPage) -> bool {
    guard(|| Ok((&*page).delegate.interactive()))
}

#[no_mangle]
unsafe extern "C" fn odin_recheck_pending(page: *const OdinPage) -> bool {
    guard(|| Ok((&*page).delegate.next_probe.get().is_some()))
}

#[no_mangle]
unsafe extern "C" fn odin_restartable(page: *const OdinPage, url: *const c_char) -> bool {
    guard(|| {
        let delegate = &(*page).delegate;
        let expected = text(url)?;
        Ok(delegate.ready()
            && !delegate.possible_edits.get()
            && !delegate.unsafe_history.get()
            && delegate.navigation.borrow().committed.as_deref() == Some(expected)
            && delegate.get_intent.borrow().matches(expected))
    })
}

#[no_mangle]
unsafe extern "C" fn odin_read_identity(page: *const OdinPage, url: *const c_char) -> u64 {
    guard(|| {
        let page = &*page;
        if page.delegate.script_errors.get() != 0 || !odin_restartable(page, url) {
            return Ok(0);
        }
        Ok(page.delegate.read_identity.get())
    })
}

#[no_mangle]
unsafe extern "C" fn odin_has_edits(page: *const OdinPage) -> bool {
    guard(|| Ok((&*page).delegate.possible_edits.get()))
}

#[no_mangle]
unsafe extern "C" fn odin_script_errors(page: *const OdinPage) -> u32 {
    guard(|| Ok((&*page).delegate.script_errors.get()))
}

#[no_mangle]
unsafe extern "C" fn odin_can_unload(page: *const OdinPage) -> bool {
    guard(|| {
        let page = &*page;
        Ok(!page.visible
            && page.delegate.ready()
            && !page.delegate.unsafe_history.get()
            && !page.delegate.possible_edits.get())
    })
}

#[no_mangle]
unsafe extern "C" fn odin_poll(page: *mut OdinPage, out: *mut OdinEvent) -> bool {
    guard(|| {
        let page = &mut *page;
        page.verify_document();
        page.last = page.delegate.queue.borrow_mut().pop_front();
        if let Some(message) = &page.last {
            out.write(message.event());
            return Ok(true);
        }
        Ok(false)
    })
}

#[no_mangle]
unsafe extern "C" fn odin_evaluate(
    page: *const OdinPage,
    request: u64,
    script: *const c_char,
) -> bool {
    guard(|| {
        let page = &*page;
        if !page.delegate.ready() {
            return Err("Document is not ready for JavaScript".into());
        }
        page.evaluate(request, text(script)?, Delegate::ready);
        Ok(true)
    })
}

#[no_mangle]
unsafe extern "C" fn odin_inspect_target(
    page: *const OdinPage,
    request: u64,
    selector: *const c_char,
    index: u32,
) -> bool {
    guard(|| {
        let page = &*page;
        if !page.visible || !page.delegate.interactive() {
            return Err("Document is not ready for inspection".into());
        }
        let selector = text(selector)?;
        if selector.is_empty()
            || selector.len() > 512
            || !selector.bytes().all(|c| matches!(c, 32..=126))
        {
            return Err("Expected a short printable ASCII selector".into());
        }
        let inspect = include_str!("inspect_target.js");
        let script = format!("({inspect})({selector:?}, {index})");
        page.evaluate(request, &script, Delegate::interactive);
        Ok(true)
    })
}

impl OdinPage {
    fn evaluate(&self, request: u64, script: &str, valid: fn(&Delegate) -> bool) {
        let document = self.delegate.navigation.borrow().document_token();
        let generation = self.delegate.navigation.borrow().generation;
        let delegate = Rc::downgrade(&self.delegate);
        self.view.evaluate_javascript(script, move |result| {
            let Some(delegate) = delegate.upgrade() else {
                return;
            };
            let (kind, detail) =
                if !valid(&delegate) || document != delegate.navigation.borrow().document_token() {
                    (
                        JS_ERROR,
                        "Document changed during JavaScript evaluation".into(),
                    )
                } else {
                    match result {
                        Ok(JSValue::String(value)) if !value.contains('\0') => (JS_RESULT, value),
                        Ok(_) => (
                            JS_ERROR,
                            "Expected a string without NUL. Use JSON.stringify.".into(),
                        ),
                        Err(error) => (JS_ERROR, format!("Servo JavaScript error: {error:?}")),
                    }
                };
            delegate.queue.borrow_mut().push_back(Message {
                generation,
                request,
                kind,
                detail: Some(string(&detail)),
                url: None,
                title: None,
            });
        });
        self.wake.wake();
    }
}

#[repr(C)]
struct OdinFrame {
    bytes: *const u8,
    width: u32,
    height: u32,
}

#[no_mangle]
unsafe extern "C" fn odin_frame(page: *const OdinPage, out: *mut OdinFrame) -> bool {
    guard(|| {
        let page = &*page;
        if !page.visible || !page.delegate.dirty.replace(false) {
            return Ok(false);
        }
        let context = page.view.rendering_context();
        page.view.paint();
        let size = context.size();
        let bounds = DeviceIntRect::from_origin_and_size(
            DeviceIntPoint::zero(),
            DeviceIntSize::new(size.width as i32, size.height as i32),
        );
        #[cfg(feature = "shared-paint")]
        let Some(rect) = page.view.frame_rect() else {
            page.delegate.dirty.set(true);
            return Ok(false);
        };
        #[cfg(feature = "shared-paint")]
        let image = (!rect.is_empty() && bounds.contains_box(&rect))
            .then(|| context.read_to_image(rect))
            .flatten();
        #[cfg(not(feature = "shared-paint"))]
        let image = context.read_to_image(bounds);
        #[cfg(not(feature = "shared-paint"))]
        context.present();
        let Some(image) = image else {
            page.delegate.broken("Could not read the Servo frame");
            page.wake.wake();
            return Ok(false);
        };
        let (width, height) = image.dimensions();
        let pixels = image.into_raw().into_boxed_slice();
        out.write(OdinFrame {
            bytes: Box::into_raw(pixels) as *const u8,
            width,
            height,
        });
        Ok(true)
    })
}

#[no_mangle]
unsafe extern "C" fn odin_free_pixels(bytes: *const u8, length: usize) {
    drop(Box::from_raw(ptr::slice_from_raw_parts_mut(
        bytes.cast_mut(),
        length,
    )));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permitted_addresses_exclude_credentials_and_local_or_executable_schemes() {
        for value in [
            "about:blank",
            "http://127.0.0.1:8000/a?q=1#part",
            "https://example.org/path",
        ] {
            assert!(parse_url(value).is_ok(), "rejected {value}");
        }
        for value in [
            "https://user@example.org/",
            "https://:password@example.org/",
            "file:///tmp/local.html",
            "data:text/html,local",
            "javascript:void(0)",
            "about:config",
            "https://",
            "",
        ] {
            assert!(parse_url(value).is_err(), "accepted {value}");
        }
    }

    #[test]
    fn invalid_viewports_cannot_allocate_a_rendering_surface() {
        assert_eq!(size(1920, 1080, 2.).unwrap(), PhysicalSize::new(1920, 1080));
        for (w, h, scale) in [
            (0, 1, 1.),
            (1, 0, 1.),
            (16_385, 1, 1.),
            (1, 16_385, 1.),
            (1, 1, 0.),
            (1, 1, f32::NAN),
            (1, 1, f32::INFINITY),
        ] {
            assert!(size(w, h, scale).is_err());
        }
    }
}
