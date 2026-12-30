mod product;
use crate::bitmap::Bitmap;
use crate::managed::{Frame, Managed, Pointer, Viewport};
use crate::product_ui::Command;
use crate::toolbar::{Toolbar, FOOT, TOP};
use product::ProductView;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicPtr, Ordering};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::MK_CONTROL;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[link(name = "user32")]
extern "system" {
    fn ShutdownBlockReasonCreate(hwnd: HWND, reason: *const u16) -> i32;
    fn ShutdownBlockReasonDestroy(hwnd: HWND) -> i32;
}

static TARGET: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(null_mut());

thread_local! {
    static VIEW: RefCell<Option<(RECT, Bitmap)>> = const { RefCell::new(None) };
    static COMMANDS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    static RELAYOUT: Cell<bool> = const { Cell::new(false) };
    static CAPTURE_LOST: Cell<bool> = const { Cell::new(false) };
    static END_SESSION: RefCell<EndSessionState> = const { RefCell::new(EndSessionState::new()) };
    static END_SESSION_HOOK: Cell<Option<*mut dyn FnMut() -> bool>> = const { Cell::new(None) };
    static END_SESSION_RUNNING: Cell<bool> = const { Cell::new(false) };
}

pub enum Action {
    Quit,
    EndSession,
    New,
    Close,
    Next(bool),
    Select(String),
    Navigate(&'static str),
    Address(String),
    CancelAddress,
    Input(Pointer),
    Text(String),
    Key(&'static str, bool, u32, bool),
    Layout,
    Product(Command),
    Ratio(f64),
    Index(usize),
}

pub extern "C" fn wake() {
    let hwnd = TARGET.load(Ordering::Acquire);
    if !hwnd.is_null() {
        unsafe {
            PostMessageW(hwnd, WM_APP + 1, 0, 0);
        }
    }
}

pub(crate) fn is_retained_child(owner: HWND, child: HWND) -> bool {
    product::is_retained_child(owner, child)
}

pub(crate) fn clear_retained_child(child: HWND) {
    product::clear_retained_child(child);
}

pub(crate) fn clear_focus(owner: HWND) {
    product::clear_focus(owner);
}

pub(crate) fn note_focus(owner: HWND, child: HWND) {
    product::note_focus(owner, child);
}

pub(crate) fn note_disabled_focus(owner: HWND, child: HWND) {
    product::note_disabled_focus(owner, child);
}

pub(crate) fn note_child_focus_change(owner: HWND, child: HWND, gaining: bool, next_focus: HWND) {
    product::note_child_focus_change(owner, child, gaining, next_focus);
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn error() -> String {
    std::io::Error::last_os_error().to_string()
}

pub fn init_dpi() -> Result<(), String> {
    if unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) } == 0 {
        return Err(error());
    }
    Ok(())
}

pub fn alert_error(message: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(message).as_ptr(),
            w!("Odin"),
            MB_OK | MB_ICONERROR,
        );
    }
}

fn px(value: i32, scale: f32) -> i32 {
    (value as f32 * scale).round() as i32
}

fn scale_for(hwnd: HWND) -> f32 {
    unsafe { GetDpiForWindow(hwnd).max(96) as f32 / 96.0 }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if product::active() {
        if let Some(result) = crate::product_ui::message(hwnd, msg, wp, lp) {
            return result;
        }
    }
    match msg {
        WM_PRINTCLIENT if product::active() => {
            let mut rect = RECT::default();
            GetClientRect(hwnd, &mut rect);
            product::paint(wp as HDC, &rect);
            0
        }
        WM_SETCURSOR if product::over_divider(hwnd) && (lp & 0xffff) as u32 == HTCLIENT => {
            SetCursor(LoadCursorW(null_mut(), IDC_SIZEWE));
            1
        }
        WM_GETMINMAXINFO => {
            let scale = scale_for(hwnd);
            (*(lp as *mut MINMAXINFO)).ptMinTrackSize = POINT {
                x: px(640, scale),
                y: px(420, scale),
            };
            0
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            if !dc.is_null() && product::active() {
                product::paint(dc, &ps.rcPaint);
            } else if !dc.is_null() {
                FillRect(dc, &ps.rcPaint, GetSysColorBrush(COLOR_BTNFACE));
                VIEW.with_borrow(|view| {
                    if let Some((rect, bitmap)) = view {
                        bitmap.paint(
                            dc,
                            rect.left,
                            rect.top,
                            rect.right - rect.left,
                            rect.bottom - rect.top,
                        );
                    }
                });
            }
            EndPaint(hwnd, &ps);
            0
        }
        WM_COMMAND => {
            if product::active() || wp >> 16 <= 1 {
                COMMANDS.with_borrow_mut(|queue| queue.push(wp));
                PostMessageW(hwnd, WM_APP + 1, 0, 0);
            }
            0
        }
        WM_ERASEBKGND => 1,
        WM_SIZE => {
            if product::active() && wp == SIZE_MINIMIZED as WPARAM {
                product::begin_minimize(hwnd);
            }
            RELAYOUT.set(true);
            PostMessageW(hwnd, WM_APP + 2, 0, 0);
            0
        }
        WM_EXITSIZEMOVE => {
            RELAYOUT.set(true);
            PostMessageW(hwnd, WM_APP + 2, 0, 0);
            0
        }
        WM_DPICHANGED => {
            let rect = &*(lp as *const RECT);
            SetWindowPos(
                hwnd,
                null_mut(),
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            RELAYOUT.set(true);
            PostMessageW(hwnd, WM_APP + 2, 0, 0);
            0
        }
        WM_CAPTURECHANGED => {
            if lp as HWND != hwnd {
                CAPTURE_LOST.set(true);
                PostMessageW(hwnd, WM_APP + 1, 0, 0);
            }
            0
        }
        WM_QUERYENDSESSION => {
            let decision = END_SESSION.with_borrow_mut(|state| state.query(lp));
            if decision.set_reason {
                ShutdownBlockReasonCreate(hwnd, w!("Odin has pages with unsaved edits."));
            } else if decision.clear_reason {
                ShutdownBlockReasonDestroy(hwnd);
            }
            if decision.allow {
                1
            } else {
                0
            }
        }
        WM_ENDSESSION => {
            let can_commit = END_SESSION_HOOK.get().is_some() && !END_SESSION_RUNNING.get();
            let decision = END_SESSION.with_borrow_mut(|state| state.end(wp, can_commit));
            if decision.clear_reason {
                ShutdownBlockReasonDestroy(hwnd);
            }
            if decision.commit {
                if let Some(hook) = END_SESSION_HOOK.get() {
                    END_SESSION_RUNNING.set(true);
                    let committed = (*hook)();
                    END_SESSION_RUNNING.set(false);
                    END_SESSION.with_borrow_mut(|state| state.finish_commit(committed));
                }
            }
            if decision.exit {
                EndMenu();
                PostQuitMessage(0);
            }
            0
        }
        WM_SYSCOMMAND if product::active() && (wp & 0xfff0) == SC_MINIMIZE as usize => {
            product::begin_minimize(hwnd);
            let result = DefWindowProcW(hwnd, msg, wp, lp);
            if IsIconic(hwnd) == 0 {
                product::finish_restore(hwnd);
            }
            result
        }
        WM_ACTIVATE if product::active() => {
            if product::handle_activate(hwnd, wp) {
                0
            } else {
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
        WM_ENABLE if product::active() => {
            product::handle_enable(hwnd, wp != 0);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        msg if msg == WM_APP + 2 && product::active() => {
            product::finish_restore(hwnd);
            0
        }
        WM_DESTROY | WM_NCDESTROY => {
            product::destroy_focus(hwnd);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_CLOSE => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[derive(Default)]
struct EndSessionState {
    has_edits: bool,
    controlled: bool,
    blocked: bool,
    ending: bool,
    committed: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct QueryDecision {
    allow: bool,
    set_reason: bool,
    clear_reason: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct EndDecision {
    clear_reason: bool,
    commit: bool,
    exit: bool,
}

impl EndSessionState {
    const fn new() -> Self {
        Self {
            has_edits: false,
            controlled: false,
            blocked: false,
            ending: false,
            committed: false,
        }
    }

    fn sync_guard(&mut self, has_edits: bool, controlled: bool) -> (bool, bool) {
        self.has_edits = has_edits;
        self.controlled = controlled;
        let should_block = has_edits && !controlled && !self.ending;
        if should_block && !self.blocked {
            self.blocked = true;
            (true, false)
        } else if !should_block && self.blocked {
            self.blocked = false;
            (false, true)
        } else {
            (false, false)
        }
    }

    fn query(&mut self, lparam: LPARAM) -> QueryDecision {
        let critical = (lparam as u32 & ENDSESSION_CRITICAL) != 0;
        if self.has_edits && !self.controlled && !critical {
            let set_reason = !self.blocked;
            self.blocked = true;
            QueryDecision {
                allow: false,
                set_reason,
                clear_reason: false,
            }
        } else {
            let clear_reason = self.blocked;
            self.blocked = false;
            QueryDecision {
                allow: true,
                set_reason: false,
                clear_reason,
            }
        }
    }

    fn end(&mut self, wparam: WPARAM, can_commit: bool) -> EndDecision {
        let clear_reason = self.blocked;
        self.blocked = false;
        if wparam == 0 {
            return EndDecision {
                clear_reason,
                commit: false,
                exit: false,
            };
        }
        self.ending = true;
        let commit = can_commit && !self.committed;
        EndDecision {
            clear_reason,
            commit,
            exit: true,
        }
    }

    fn finish_commit(&mut self, succeeded: bool) {
        if succeeded {
            self.committed = true;
        }
    }
}

struct EndSessionHookGuard;

impl EndSessionHookGuard {
    fn enter(callback: &mut dyn FnMut() -> bool) -> Self {
        let ptr: *mut dyn FnMut() -> bool = callback;
        let static_ptr: *mut (dyn FnMut() -> bool + 'static) = unsafe { std::mem::transmute(ptr) };
        END_SESSION_HOOK.set(Some(static_ptr));
        Self
    }
}

impl Drop for EndSessionHookGuard {
    fn drop(&mut self) {
        END_SESSION_HOOK.set(None);
    }
}

#[derive(Default)]
struct PointerState {
    captured: u8,
    hovered: bool,
    last_point: POINT,
}

#[derive(Default)]
struct PointerOutcome {
    handled: bool,
    focus: bool,
    capture: Option<bool>,
    track_leave: bool,
    events: Vec<Pointer>,
}

impl PointerState {
    fn inside(area: RECT, point: POINT) -> bool {
        point.x >= area.left && point.x < area.right && point.y >= area.top && point.y < area.bottom
    }

    fn clamp(area: RECT, viewport: Viewport, point: POINT) -> (f32, f32) {
        let max_x = (area.right - 1).max(area.left);
        let max_y = (area.bottom - 1).max(area.top);
        let x = (point.x.clamp(area.left, max_x) - area.left) as f32 / viewport.scale;
        let y = (point.y.clamp(area.top, max_y) - area.top) as f32 / viewport.scale;
        (x, y)
    }

    fn pointer(
        &mut self,
        area: RECT,
        viewport: Viewport,
        point: POINT,
        input: Pointer,
    ) -> PointerOutcome {
        let mut out = PointerOutcome::default();
        let inside = Self::inside(area, point);
        let modifiers = input.modifiers;
        match input.action {
            1 => {
                if self.captured != 0 {
                    self.last_point = point;
                    let (x, y) = Self::clamp(area, viewport, point);
                    out.events.push(Pointer {
                        action: 1,
                        x,
                        y,
                        modifiers,
                        ..Pointer::default()
                    });
                    out.handled = true;
                } else if inside {
                    self.last_point = point;
                    if !self.hovered {
                        self.hovered = true;
                        out.track_leave = true;
                    }
                    let (x, y) = Self::clamp(area, viewport, point);
                    out.events.push(Pointer {
                        action: 1,
                        x,
                        y,
                        modifiers,
                        ..Pointer::default()
                    });
                    out.handled = true;
                } else if self.hovered {
                    self.hovered = false;
                    out.events.push(Pointer {
                        action: 4,
                        modifiers,
                        ..Pointer::default()
                    });
                }
            }
            2 => {
                if !inside {
                    return out;
                }
                let mask = 1u8 << input.button;
                if self.captured == 0 {
                    out.capture = Some(true);
                }
                self.captured |= mask;
                self.last_point = point;
                let (x, y) = Self::clamp(area, viewport, point);
                out.focus = true;
                out.handled = true;
                out.events.push(Pointer {
                    action: 2,
                    x,
                    y,
                    button: input.button,
                    modifiers,
                    ..Pointer::default()
                });
            }
            3 => {
                let mask = 1u8 << input.button;
                if self.captured & mask != 0 {
                    self.captured &= !mask;
                    if self.captured == 0 {
                        out.capture = Some(false);
                    }
                    self.last_point = point;
                    let (x, y) = Self::clamp(area, viewport, point);
                    out.handled = true;
                    out.events.push(Pointer {
                        action: 3,
                        x,
                        y,
                        button: input.button,
                        modifiers,
                        ..Pointer::default()
                    });
                    if self.captured == 0 && !inside {
                        self.hovered = false;
                        out.events.push(Pointer {
                            action: 4,
                            modifiers,
                            ..Pointer::default()
                        });
                    }
                } else if inside {
                    self.last_point = point;
                    let (x, y) = Self::clamp(area, viewport, point);
                    out.handled = true;
                    out.events.push(Pointer {
                        action: 3,
                        x,
                        y,
                        button: input.button,
                        modifiers,
                        ..Pointer::default()
                    });
                }
            }
            5 => {
                if !inside {
                    return out;
                }
                let (x, y) = Self::clamp(area, viewport, point);
                out.handled = true;
                out.events.push(Pointer {
                    action: 5,
                    x,
                    y,
                    dx: input.dx,
                    dy: input.dy,
                    modifiers,
                    ..Pointer::default()
                });
            }
            _ => (),
        }
        out
    }

    fn leave(&mut self, modifiers: u32) -> Option<Pointer> {
        if self.hovered {
            self.hovered = false;
            if self.captured == 0 {
                return Some(Pointer {
                    action: 4,
                    modifiers,
                    ..Pointer::default()
                });
            }
        }
        None
    }

    fn cancel_capture(&mut self, area: RECT, viewport: Viewport, modifiers: u32) -> Vec<Pointer> {
        if self.captured == 0 {
            return Vec::new();
        }
        let (x, y) = Self::clamp(area, viewport, self.last_point);
        let mut events = Vec::new();
        for button in 0..3u16 {
            if self.captured & (1u8 << button) != 0 {
                events.push(Pointer {
                    action: 3,
                    x,
                    y,
                    button,
                    modifiers,
                    ..Pointer::default()
                });
            }
        }
        self.captured = 0;
        if self.hovered {
            self.hovered = false;
            events.push(Pointer {
                action: 4,
                modifiers,
                ..Pointer::default()
            });
        }
        events
    }
}

pub struct Window {
    hwnd: HWND,
    toolbar: Option<Toolbar>,
    product: Option<Box<ProductView>>,
    pub viewport: Viewport,
    area: RECT,
    mounted: Option<(String, u64)>,
    high_surrogate: Option<u16>,
    swallowed_escape: bool,
    pointer: PointerState,
}

impl Window {
    pub fn minimal(&mut self) -> &mut Toolbar {
        self.toolbar.as_mut().expect("minimal window")
    }

    pub fn open(width: u32, height: u32, full: bool) -> Result<Self, String> {
        unsafe {
            let class = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: GetModuleHandleW(null()),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hIcon: LoadIconW(GetModuleHandleW(null()), std::ptr::without_provenance(1)),
                lpszClassName: w!("OdinNativeWindow"),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(error());
            }
            if full {
                product::begin();
            }
            let hwnd = CreateWindowExW(
                0,
                class.lpszClassName,
                if full {
                    w!("Odin")
                } else {
                    w!("Odin · Minimal")
                },
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                width as i32,
                height as i32,
                null_mut(),
                null_mut(),
                class.hInstance,
                null(),
            );
            if hwnd.is_null() {
                if full {
                    product::end();
                }
                return Err(error());
            }
            let controls = if full {
                ProductView::new(hwnd).map(|view| (None, Some(Box::new(view))))
            } else {
                Toolbar::new(hwnd).map(|toolbar| (Some(toolbar), None))
            };
            let (toolbar, product) = match controls {
                Ok(controls) => controls,
                Err(e) => {
                    if full {
                        product::end();
                    }
                    DestroyWindow(hwnd);
                    return Err(e);
                }
            };
            let mut window = Window {
                hwnd,
                toolbar,
                product,
                mounted: None,
                area: RECT::default(),
                high_surrogate: None,
                swallowed_escape: false,
                pointer: PointerState::default(),
                viewport: Viewport {
                    width: 1,
                    height: 1,
                    scale: 1.0,
                },
            };
            TARGET.store(hwnd, Ordering::Release);
            window.resize(width, height)?;
            ShowWindow(hwnd, SW_SHOWNORMAL);
            UpdateWindow(hwnd);
            window.focus();
            Ok(window)
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), String> {
        let scale = scale_for(self.hwnd);
        if unsafe {
            SetWindowPos(
                self.hwnd,
                null_mut(),
                0,
                0,
                px(width as i32, scale),
                px(height as i32, scale),
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        } == 0
        {
            return Err(error());
        }
        self.layout()?;
        Ok(())
    }

    pub fn outer(&self) -> Result<(i32, i32), String> {
        let mut rect = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut rect) } == 0 {
            return Err(error());
        }
        Ok((
            px(rect.right - rect.left, 1.0 / self.viewport.scale),
            px(rect.bottom - rect.top, 1.0 / self.viewport.scale),
        ))
    }

    fn layout(&mut self) -> Result<bool, String> {
        let mut rect = RECT::default();
        if unsafe { IsIconic(self.hwnd) } != 0 {
            return Ok(false);
        }
        if unsafe { GetClientRect(self.hwnd, &mut rect) } == 0 {
            return Err(error());
        }
        let scale = scale_for(self.hwnd);
        if let Some(view) = &mut self.product {
            let size = (rect.right, rect.bottom);
            let changed = view.size != size || self.viewport.scale != scale;
            view.size = size;
            if changed {
                self.viewport = Viewport {
                    width: rect.right.max(1) as u32,
                    height: (rect.bottom - px(TOP, scale)).max(1) as u32,
                    scale,
                };
            }
            return Ok(changed);
        }
        let top = px(TOP, scale);
        let bottom = (rect.bottom - px(FOOT, scale)).max(top + 1);
        let viewport = Viewport {
            width: rect.right.max(1) as u32,
            height: (bottom - top) as u32,
            scale,
        };
        if viewport == self.viewport {
            return Ok(false);
        }
        let dpi_changed = scale != self.viewport.scale;
        self.minimal().layout(
            px(rect.right, 1.0 / scale),
            px(rect.bottom, 1.0 / scale),
            scale,
            dpi_changed,
        );
        self.viewport = viewport;
        self.area = RECT {
            left: 0,
            top,
            right: rect.right,
            bottom,
        };
        self.clear();
        unsafe {
            InvalidateRect(self.hwnd, null(), 0);
        }
        Ok(true)
    }

    pub fn sync_layout(&mut self) -> Result<bool, String> {
        RELAYOUT.set(false);
        self.layout()
    }

    fn message_box(&self, text: *const u16, caption: *const u16, flags: u32) -> i32 {
        if self.session_ending() {
            return 0;
        }
        let _focus = self
            .product
            .is_some()
            .then(|| product::ModalFocusGuard::enter(self.hwnd));
        let result = unsafe { MessageBoxW(self.hwnd, text, caption, flags) };
        modal_result(self.session_ending(), result)
    }

    pub fn discard_edits(&self) -> bool {
        self.message_box(
            w!("Leaving this page could lose unsaved edits. Discard the edits?"),
            w!("Odin"),
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
        ) == IDYES
    }

    pub fn quit_checkpoint_choice(&self, error: &str) -> crate::runtime::QuitCheckpointChoice {
        let text = format!(
            "Odin could not confirm saving your session:\n\n{error}\n\nChoose Try Again to retry saving, Cancel to stay open, or Continue to close without saving."
        );
        let choice = self.message_box(
            wide(&text).as_ptr(),
            w!("Odin"),
            MB_CANCELTRYCONTINUE | MB_DEFBUTTON1 | MB_ICONWARNING,
        );
        match choice {
            IDTRYAGAIN => crate::runtime::QuitCheckpointChoice::Retry,
            IDCONTINUE => crate::runtime::QuitCheckpointChoice::QuitAnyway,
            _ => crate::runtime::QuitCheckpointChoice::Stay,
        }
    }

    pub fn sync_end_session_guard(&self, has_edits: bool, controlled: bool) {
        let (set_reason, clear_reason) =
            END_SESSION.with_borrow_mut(|state| state.sync_guard(has_edits, controlled));
        unsafe {
            if set_reason {
                ShutdownBlockReasonCreate(self.hwnd, w!("Odin has pages with unsaved edits."));
            } else if clear_reason {
                ShutdownBlockReasonDestroy(self.hwnd);
            }
        }
    }

    pub fn session_ending(&self) -> bool {
        END_SESSION.with_borrow(|state| state.ending)
    }

    pub fn end_session_committed(&self) -> bool {
        END_SESSION.with_borrow(|state| state.committed)
    }

    pub fn mark_end_session_committed(&self) {
        END_SESSION.with_borrow_mut(|state| state.committed = true);
    }

    pub fn focus(&self) {
        if self.product.is_some() {
            product::clear_focus(self.hwnd);
        }
        unsafe {
            SetFocus(self.hwnd);
        }
    }

    pub fn focused(&self) -> bool {
        unsafe { GetFocus() == self.hwnd }
    }

    pub fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd) != 0 && IsIconic(self.hwnd) == 0 }
    }

    fn clear(&mut self) {
        self.mounted = None;
        VIEW.with_borrow_mut(|view| *view = None);
        unsafe {
            InvalidateRect(self.hwnd, &self.area, 0);
        }
    }

    pub fn refresh(&mut self, engine: &mut Managed, chrome: bool) -> Result<(), String> {
        if chrome {
            self.minimal().refresh(engine);
        }
        let visible = engine.selected().filter(|id| engine.visible(id));
        let Some(key) =
            visible.and_then(|id| engine.surface(id).map(|surface| (id.to_owned(), surface)))
        else {
            if self.mounted.is_some() {
                self.clear();
            }
            return Ok(());
        };
        if self.mounted.as_ref() != Some(&key) {
            self.clear();
            self.mounted = Some(key.clone());
        }
        if let Some(frame) = engine.frame(&key.0)? {
            self.present(frame);
        }
        Ok(())
    }

    fn present(&self, frame: Frame<'_>) {
        VIEW.with_borrow_mut(|view| {
            let previous = view.take().map(|(_, image)| image);
            *view = Some((self.area, Bitmap::update(previous, frame)));
        });
        unsafe {
            InvalidateRect(self.hwnd, &self.area, 0);
            UpdateWindow(self.hwnd);
        }
    }

    pub fn capture(&self, id: &str, surface: u64) -> Result<Value, String> {
        if self.product.is_some() {
            return product::capture(id, surface);
        }
        if !self
            .mounted
            .as_ref()
            .is_some_and(|key| key.0 == id && key.1 == surface)
        {
            return Err("No current fixture frame".into());
        }
        VIEW.with_borrow(|view| match view {
            Some((_, bitmap)) => bitmap.capture(),
            None => Ok(serde_json::json!({"ink":0})),
        })
    }

    pub fn wait(&self, timeout_ms: u32) -> Result<(), String> {
        let result = unsafe {
            MsgWaitForMultipleObjectsEx(0, null(), timeout_ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        if result == WAIT_FAILED {
            Err(error())
        } else {
            Ok(())
        }
    }

    pub fn actions_with_end_session(
        &mut self,
        mut on_end_session: impl FnMut() -> bool,
    ) -> Result<Vec<Action>, String> {
        let _guard = EndSessionHookGuard::enter(&mut on_end_session);
        self.actions_inner()
    }

    fn actions_inner(&mut self) -> Result<Vec<Action>, String> {
        let mut actions = Vec::new();
        if self.session_ending() {
            actions.push(Action::EndSession);
            return Ok(actions);
        }
        let mut msg = MSG::default();
        self.drain_commands(&mut actions);
        if !actions.is_empty() {
            return Ok(actions);
        }
        for _ in 0..128 {
            if unsafe { PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) } == 0 {
                if self.session_ending() {
                    actions.push(Action::EndSession);
                }
                break;
            }
            if msg.message == WM_QUIT {
                actions.push(if self.session_ending() {
                    Action::EndSession
                } else {
                    Action::Quit
                });
                break;
            }
            if msg.hwnd == self.hwnd && msg.message == WM_APP + 2 {
                RELAYOUT.set(true);
                if self.product.is_some() {
                    unsafe {
                        product::finish_restore(self.hwnd);
                    }
                }
                continue;
            }
            if self.product.is_some() && self.tab_actions(&msg, &mut actions) {
                break;
            }
            if matches!(
                msg.message,
                WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP
            ) && self.keyboard(&msg, &mut actions)
            {
                if self.product.is_some() && !actions.is_empty() {
                    break;
                }
                continue;
            }
            if msg.hwnd == self.hwnd {
                if msg.message == WM_CHAR {
                    self.character(msg.wParam as u16, &mut actions);
                    continue;
                }
                if msg.message == WM_MOUSELEAVE {
                    if let Some(event) = self.pointer.leave(modifiers()) {
                        actions.push(Action::Input(event));
                    }
                    continue;
                }
                if (WM_MOUSEFIRST..=WM_MOUSELAST).contains(&msg.message)
                    && self.pointer(&msg, &mut actions)
                {
                    continue;
                }
            }
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if self.session_ending() {
                actions.push(Action::EndSession);
                break;
            }
            if self.product.is_some() {
                self.drain_commands(&mut actions);
                if !actions.is_empty() {
                    break;
                }
            }
            if RELAYOUT.replace(false) && self.layout()? {
                actions.push(Action::Layout);
            }
            if CAPTURE_LOST.replace(false) {
                if let Some(view) = &mut self.product {
                    view.dragging = false;
                }
                for event in self
                    .pointer
                    .cancel_capture(self.area, self.viewport, modifiers())
                {
                    actions.push(Action::Input(event));
                }
            }
        }
        if RELAYOUT.replace(false) && self.layout()? {
            actions.push(Action::Layout);
        }
        if CAPTURE_LOST.replace(false) {
            if let Some(view) = &mut self.product {
                view.dragging = false;
            }
            for event in self
                .pointer
                .cancel_capture(self.area, self.viewport, modifiers())
            {
                actions.push(Action::Input(event));
            }
        }
        self.drain_commands(&mut actions);
        Ok(actions)
    }

    fn drain_commands(&mut self, actions: &mut Vec<Action>) {
        let commands = COMMANDS.with_borrow_mut(std::mem::take);
        for value in commands {
            let action = if let Some(view) = &mut self.product {
                view.controls.command(value).map(Action::Product)
            } else {
                self.minimal().command(value)
            };
            if let Some(action) = action {
                actions.push(action);
            }
        }
    }

    fn character(&mut self, unit: u16, actions: &mut Vec<Action>) {
        if (0xd800..=0xdbff).contains(&unit) {
            self.high_surrogate = Some(unit);
        } else if unit >= 32 && unit != 127 {
            let units = [self.high_surrogate.take().unwrap_or(0), unit];
            let slice = if units[0] != 0 {
                &units[..]
            } else {
                &units[1..]
            };
            if let Ok(text) = String::from_utf16(slice) {
                actions.push(Action::Text(text));
            }
        }
    }

    fn keyboard(&mut self, msg: &MSG, actions: &mut Vec<Action>) -> bool {
        self.keyboard_with_mods(msg, KeyModifiers::current(), actions)
    }

    fn keyboard_with_mods(
        &mut self,
        msg: &MSG,
        mods: KeyModifiers,
        actions: &mut Vec<Action>,
    ) -> bool {
        let down = matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN);
        let key = msg.wParam as u16;
        let Some(bits) = mods.shortcut_bits() else {
            return false;
        };
        if !down && key == VK_ESCAPE && self.swallowed_escape {
            self.swallowed_escape = false;
            return true;
        }
        if down && self.product.is_some() {
            if let Some(action) = self.product_key(msg, key, bits) {
                if key == VK_ESCAPE {
                    self.swallowed_escape = true;
                }
                actions.push(action);
                return true;
            }
            if key == VK_ESCAPE {
                self.swallowed_escape = false;
            }
            return self.named_key(msg, actions, down, bits);
        }
        if down {
            match (bits, key) {
                (2, VK_L) => self.minimal().focus_address(),
                (2, VK_T) => actions.push(Action::New),
                (2, VK_W) => actions.push(Action::Close),
                (2, VK_R) | (0, VK_F5) => actions.push(Action::Navigate("reload")),
                (4, VK_LEFT) => actions.push(Action::Navigate("back")),
                (4, VK_RIGHT) => actions.push(Action::Navigate("forward")),
                (2 | 3, VK_TAB) => actions.push(Action::Next(bits == 3)),
                (0, VK_RETURN) if self.minimal().editing() => {
                    actions.push(Action::Address(self.minimal().read_address()))
                }
                (0, VK_ESCAPE) if self.minimal().editing() => {
                    self.swallowed_escape = true;
                    actions.push(Action::CancelAddress);
                }
                _ => {
                    if key == VK_ESCAPE {
                        self.swallowed_escape = false;
                    }
                    return self.named_key(msg, actions, down, bits);
                }
            }
            return true;
        }
        self.named_key(msg, actions, down, bits)
    }

    fn named_key(&self, msg: &MSG, actions: &mut Vec<Action>, down: bool, mods: u32) -> bool {
        if msg.hwnd != self.hwnd || mods & 4 != 0 {
            return false;
        }
        let name = match msg.wParam as u16 {
            VK_RETURN => "Enter",
            VK_TAB => "Tab",
            VK_BACK => "Backspace",
            VK_ESCAPE => "Escape",
            VK_HOME => "Home",
            VK_END => "End",
            VK_DELETE => "Delete",
            VK_LEFT => "ArrowLeft",
            VK_RIGHT => "ArrowRight",
            VK_UP => "ArrowUp",
            VK_DOWN => "ArrowDown",
            VK_NEXT => "PageDown",
            VK_PRIOR => "PageUp",
            _ => return false,
        };
        actions.push(Action::Key(
            name,
            down,
            mods,
            msg.lParam & (1 << 30) != 0 && down,
        ));
        true
    }

    fn pointer(&mut self, msg: &MSG, actions: &mut Vec<Action>) -> bool {
        let mut point = POINT {
            x: msg.lParam as i16 as i32,
            y: (msg.lParam >> 16) as i16 as i32,
        };
        let mut input = Pointer {
            modifiers: modifiers(),
            ..Pointer::default()
        };
        input.action = match msg.message {
            WM_MOUSEMOVE => 1,
            WM_LBUTTONDOWN | WM_MBUTTONDOWN | WM_RBUTTONDOWN => 2,
            WM_LBUTTONUP | WM_MBUTTONUP | WM_RBUTTONUP => 3,
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                unsafe {
                    ScreenToClient(self.hwnd, &mut point);
                }
                let delta = (msg.wParam >> 16) as i16 as f64;
                if msg.message == WM_MOUSEWHEEL {
                    input.dy = -delta;
                } else {
                    input.dx = delta;
                }
                5
            }
            _ => return false,
        };
        input.button = match msg.message {
            WM_MBUTTONDOWN | WM_MBUTTONUP => 1,
            WM_RBUTTONDOWN | WM_RBUTTONUP => 2,
            _ => 0,
        };
        if msg.message == WM_LBUTTONDOWN && msg.wParam & MK_CONTROL as usize != 0 {
            input.modifiers |= 2;
        }
        if self.product.is_some() && self.product_pointer(point, input, actions) {
            return true;
        }
        let outcome = self.pointer.pointer(self.area, self.viewport, point, input);
        if outcome.focus {
            self.focus();
        }
        if let Some(capture) = outcome.capture {
            unsafe {
                if capture {
                    SetCapture(self.hwnd);
                } else {
                    ReleaseCapture();
                }
            }
        }
        if outcome.track_leave {
            let mut track = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                TrackMouseEvent(&mut track);
            }
        }
        for event in outcome.events {
            actions.push(Action::Input(event));
        }
        outcome.handled
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct KeyModifiers {
    shift: bool,
    left_ctrl: bool,
    right_ctrl: bool,
    left_alt: bool,
    right_alt: bool,
}

impl KeyModifiers {
    fn current() -> Self {
        let held = |key: u16| unsafe { GetKeyState(key.into()) } < 0;
        let left_ctrl = held(VK_LCONTROL);
        let right_ctrl = held(VK_RCONTROL);
        let left_alt = held(VK_LMENU);
        let right_alt = held(VK_RMENU);
        let ctrl = left_ctrl || right_ctrl || held(VK_CONTROL);
        let alt = left_alt || right_alt || held(VK_MENU);
        Self {
            shift: held(VK_SHIFT),
            left_ctrl: left_ctrl || (ctrl && !right_ctrl),
            right_ctrl,
            left_alt: left_alt || (alt && !right_alt),
            right_alt,
        }
    }

    fn is_altgr(self) -> bool {
        self.right_alt && self.left_ctrl && !self.left_alt && !self.right_ctrl
    }

    fn bits(self) -> u32 {
        u32::from(self.shift)
            | (u32::from(self.left_ctrl || self.right_ctrl) << 1)
            | (u32::from(self.left_alt || self.right_alt) << 2)
    }

    fn shortcut_bits(self) -> Option<u32> {
        if self.is_altgr() {
            None
        } else {
            Some(self.bits())
        }
    }
}

fn modal_result(ending: bool, value: i32) -> i32 {
    if ending {
        0
    } else {
        value
    }
}

fn modifiers() -> u32 {
    KeyModifiers::current().bits()
}

impl Drop for Window {
    fn drop(&mut self) {
        TARGET.store(null_mut(), Ordering::Release);
        if self.product.is_some() {
            product::end();
        } else {
            product::destroy_focus(self.hwnd);
        }
        VIEW.with_borrow_mut(|view| *view = None);
        COMMANDS.with_borrow_mut(Vec::clear);
        RELAYOUT.set(false);
        CAPTURE_LOST.set(false);
        END_SESSION_HOOK.set(None);
        END_SESSION_RUNNING.set(false);
        let clear_reason = END_SESSION.with_borrow_mut(|state| {
            let blocked = state.blocked;
            *state = EndSessionState::new();
            blocked
        });
        unsafe {
            if clear_reason {
                ShutdownBlockReasonDestroy(self.hwnd);
            }
            DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area() -> RECT {
        RECT {
            left: 0,
            top: 46,
            right: 800,
            bottom: 646,
        }
    }

    fn viewport() -> Viewport {
        Viewport {
            width: 800,
            height: 600,
            scale: 2.0,
        }
    }

    fn event(action: i32, button: u16) -> Pointer {
        Pointer {
            action,
            button,
            ..Pointer::default()
        }
    }

    #[test]
    fn captured_drag_and_release_outside_surface_clamp_inside_viewport() {
        let mut state = PointerState::default();
        let down = state.pointer(area(), viewport(), POINT { x: 100, y: 146 }, event(2, 0));
        assert!(down.handled);
        assert!(down.focus);
        assert_eq!(down.capture, Some(true));
        assert_eq!(down.events.len(), 1);
        assert_eq!(down.events[0].action, 2);

        let drag = state.pointer(area(), viewport(), POINT { x: -40, y: 900 }, event(1, 0));
        assert!(drag.handled);
        assert_eq!(drag.events.len(), 1);
        assert_eq!(drag.events[0].action, 1);
        assert_eq!(drag.events[0].x, 0.0);
        assert!(drag.events[0].y < 300.0 && drag.events[0].y >= 299.0);

        let up = state.pointer(area(), viewport(), POINT { x: 1200, y: 10 }, event(3, 0));
        assert!(up.handled);
        assert_eq!(up.capture, Some(false));
        assert_eq!(up.events.len(), 2);
        assert_eq!(up.events[0].action, 3);
        assert!(up.events[0].x < 400.0 && up.events[0].x >= 399.0);
        assert_eq!(up.events[0].y, 0.0);
        assert_eq!(up.events[1].action, 4);
    }

    #[test]
    fn capture_loss_releases_all_held_buttons_once() {
        let mut state = PointerState::default();
        let _ = state.pointer(area(), viewport(), POINT { x: 20, y: 66 }, event(1, 0));
        let first = state.pointer(area(), viewport(), POINT { x: 20, y: 66 }, event(2, 0));
        assert_eq!(first.capture, Some(true));
        let second = state.pointer(area(), viewport(), POINT { x: 20, y: 66 }, event(2, 2));
        assert_eq!(second.capture, None);

        let cancelled = state.cancel_capture(area(), viewport(), 0);
        assert_eq!(cancelled.len(), 3);
        assert_eq!((cancelled[0].action, cancelled[0].button), (3, 0));
        assert_eq!((cancelled[1].action, cancelled[1].button), (3, 2));
        assert_eq!(cancelled[2].action, 4);
        assert!(state.cancel_capture(area(), viewport(), 0).is_empty());
    }

    #[test]
    fn capture_persists_until_last_held_button_releases() {
        let mut state = PointerState::default();
        assert_eq!(
            state
                .pointer(area(), viewport(), POINT { x: 20, y: 66 }, event(2, 0))
                .capture,
            Some(true)
        );
        assert_eq!(
            state
                .pointer(area(), viewport(), POINT { x: 20, y: 66 }, event(2, 2))
                .capture,
            None
        );
        assert_eq!(
            state
                .pointer(area(), viewport(), POINT { x: -10, y: 66 }, event(3, 2))
                .capture,
            None
        );
        assert_eq!(
            state
                .pointer(area(), viewport(), POINT { x: -10, y: 66 }, event(3, 0))
                .capture,
            Some(false)
        );
    }

    #[test]
    fn hover_tracks_leaving_to_chrome_and_outside_window() {
        let mut state = PointerState::default();
        let enter = state.pointer(area(), viewport(), POINT { x: 10, y: 60 }, event(1, 0));
        assert!(enter.handled && enter.track_leave);
        let inside = state.pointer(area(), viewport(), POINT { x: 12, y: 60 }, event(1, 0));
        assert!(inside.handled && !inside.track_leave);
        let to_chrome = state.pointer(area(), viewport(), POINT { x: 12, y: 10 }, event(1, 0));
        assert!(!to_chrome.handled);
        assert_eq!(to_chrome.events.len(), 1);
        assert_eq!(to_chrome.events[0].action, 4);
        assert!(state.leave(0).is_none());

        let reenter = state.pointer(area(), viewport(), POINT { x: 12, y: 60 }, event(1, 0));
        assert!(reenter.track_leave);
        let left = state.leave(0).unwrap();
        assert_eq!(left.action, 4);
    }

    #[test]
    fn clicks_and_wheel_outside_surface_are_ignored() {
        let mut state = PointerState::default();
        let down = state.pointer(area(), viewport(), POINT { x: 10, y: 10 }, event(2, 0));
        assert!(!down.handled && down.events.is_empty());
        let wheel = state.pointer(
            area(),
            viewport(),
            POINT { x: 900, y: 100 },
            Pointer {
                action: 5,
                dy: 120.0,
                ..Pointer::default()
            },
        );
        assert!(!wheel.handled && wheel.events.is_empty());
    }

    #[test]
    fn query_end_session_guards_edited_work_and_cancelled_end_session_does_not_commit() {
        let mut state = EndSessionState {
            has_edits: true,
            controlled: false,
            ..Default::default()
        };
        let query = state.query(0);
        assert_eq!(
            query,
            QueryDecision {
                allow: false,
                set_reason: true,
                clear_reason: false,
            }
        );
        let cancelled = state.end(0, true);
        assert_eq!(
            cancelled,
            EndDecision {
                clear_reason: true,
                commit: false,
                exit: false,
            }
        );
        assert!(!state.ending && !state.committed);

        let deferred = state.end(1, false);
        assert_eq!(
            deferred,
            EndDecision {
                clear_reason: false,
                commit: false,
                exit: true,
            }
        );
        assert!(state.ending && !state.committed);

        let confirmed = state.end(1, true);
        assert_eq!(
            confirmed,
            EndDecision {
                clear_reason: false,
                commit: true,
                exit: true,
            }
        );
        assert!(!state.committed);
        state.finish_commit(false);
        assert!(!state.committed);

        let retried = state.end(1, true);
        assert_eq!(
            retried,
            EndDecision {
                clear_reason: false,
                commit: true,
                exit: true,
            }
        );
        state.finish_commit(true);
        assert!(state.committed);

        let duplicate = state.end(1, true);
        assert_eq!(
            duplicate,
            EndDecision {
                clear_reason: false,
                commit: false,
                exit: true,
            }
        );
    }

    #[test]
    fn query_end_session_allows_clean_controlled_or_critical_shutdown() {
        let mut clean = EndSessionState::default();
        assert!(clean.query(0).allow);

        let mut controlled = EndSessionState {
            has_edits: true,
            controlled: true,
            ..Default::default()
        };
        assert!(controlled.query(0).allow);

        let mut critical = EndSessionState {
            has_edits: true,
            controlled: false,
            ..Default::default()
        };
        assert!(critical.query(ENDSESSION_CRITICAL as LPARAM).allow);
    }

    fn hidden_window(full: bool) -> Window {
        unsafe {
            let name = if full {
                wide("OdinHiddenFullKeyTest")
            } else {
                wide("OdinHiddenMinimalKeyTest")
            };
            let class = WNDCLASSW {
                lpfnWndProc: Some(DefWindowProcW),
                hInstance: GetModuleHandleW(null()),
                lpszClassName: name.as_ptr(),
                ..Default::default()
            };
            let _ = RegisterClassW(&class);
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class.lpszClassName,
                w!(""),
                WS_POPUP | WS_CLIPCHILDREN,
                -32000,
                -32000,
                1280,
                800,
                null_mut(),
                null_mut(),
                class.hInstance,
                null(),
            );
            assert!(!hwnd.is_null());
            let (toolbar, product) = if full {
                (None, Some(Box::new(ProductView::new(hwnd).unwrap())))
            } else {
                (Some(Toolbar::new(hwnd).unwrap()), None)
            };
            Window {
                hwnd,
                toolbar,
                product,
                viewport: Viewport {
                    width: 1280,
                    height: 800,
                    scale: 1.0,
                },
                area: RECT {
                    left: 0,
                    top: 80,
                    right: 1280,
                    bottom: 800,
                },
                mounted: None,
                high_surrogate: None,
                swallowed_escape: false,
                pointer: PointerState::default(),
            }
        }
    }

    fn key_msg(hwnd: HWND, message: u32, vk: u16) -> MSG {
        MSG {
            hwnd,
            message,
            wParam: vk as WPARAM,
            lParam: 1,
            time: 0,
            pt: POINT::default(),
        }
    }

    #[test]
    fn altgr_filters_shortcuts_while_ctrl_left_alt_and_wm_char_work_in_both_windows() {
        let altgr = KeyModifiers {
            left_ctrl: true,
            right_alt: true,
            ..Default::default()
        };
        let shift_altgr = KeyModifiers {
            shift: true,
            left_ctrl: true,
            right_alt: true,
            ..Default::default()
        };
        let left_ctrl_left_alt = KeyModifiers {
            left_ctrl: true,
            left_alt: true,
            ..Default::default()
        };
        let right_ctrl_left_alt = KeyModifiers {
            right_ctrl: true,
            left_alt: true,
            ..Default::default()
        };
        assert!(altgr.is_altgr());
        assert!(shift_altgr.is_altgr());
        assert_eq!(altgr.shortcut_bits(), None);
        assert_eq!(shift_altgr.shortcut_bits(), None);
        assert_eq!(left_ctrl_left_alt.shortcut_bits(), Some(6));
        assert_eq!(right_ctrl_left_alt.shortcut_bits(), Some(6));

        let mut full = hidden_window(true);
        let model = crate::product_ui::Model {
            tabs: vec![crate::product_ui::Item {
                id: "t1".into(),
                title: "Page".into(),
                active: true,
                pinned: false,
            }],
            url: "http://127.0.0.1:8080/page/t01".into(),
            panes: vec![crate::product_ui::Item {
                id: "t1".into(),
                title: "Page".into(),
                active: true,
                pinned: false,
            }],
            ..Default::default()
        };
        full.product
            .as_mut()
            .unwrap()
            .controls
            .update(&model, 1280, 800, 1.0);
        let mut actions = Vec::new();
        for vk in [VK_S, VK_0, VK_1, VK_9, VK_P, VK_B, VK_I, VK_R, VK_LEFT] {
            assert!(!full.keyboard_with_mods(
                &key_msg(full.hwnd, WM_KEYDOWN, vk),
                altgr,
                &mut actions
            ));
        }
        assert!(actions.is_empty());
        assert!(full.keyboard_with_mods(
            &key_msg(full.hwnd, WM_KEYDOWN, VK_1),
            KeyModifiers {
                left_ctrl: true,
                ..Default::default()
            },
            &mut actions
        ));
        assert!(full.keyboard_with_mods(
            &key_msg(full.hwnd, WM_KEYDOWN, VK_9),
            KeyModifiers {
                left_ctrl: true,
                ..Default::default()
            },
            &mut actions
        ));
        assert!(matches!(
            actions.as_slice(),
            [Action::Index(0), Action::Index(8)]
        ));
        actions.clear();
        full.character('ś' as u16, &mut actions);
        full.character('}' as u16, &mut actions);
        assert!(
            matches!(actions.as_slice(), [Action::Text(a), Action::Text(b)] if a == "ś" && b == "}")
        );

        actions.clear();
        assert!(full.keyboard_with_mods(
            &key_msg(full.hwnd, WM_KEYDOWN, VK_S),
            left_ctrl_left_alt,
            &mut actions
        ));
        assert!(full.keyboard_with_mods(
            &key_msg(full.hwnd, WM_KEYDOWN, VK_0),
            left_ctrl_left_alt,
            &mut actions
        ));
        assert!(full.keyboard_with_mods(
            &key_msg(full.hwnd, WM_KEYDOWN, VK_P),
            right_ctrl_left_alt,
            &mut actions
        ));
        assert!(matches!(
            actions.as_slice(),
            [
                Action::Product(Command::Library),
                Action::Product(Command::Divider(0)),
                Action::Product(Command::Pane),
            ]
        ));

        let mut minimal = hidden_window(false);
        actions.clear();
        for vk in [VK_L, VK_S, VK_0, VK_R] {
            assert!(!minimal.keyboard_with_mods(
                &key_msg(minimal.hwnd, WM_KEYDOWN, vk),
                altgr,
                &mut actions
            ));
        }
        assert!(actions.is_empty());
        minimal.character('ś' as u16, &mut actions);
        assert!(matches!(actions.as_slice(), [Action::Text(t)] if t == "ś"));
        actions.clear();
        assert!(minimal.keyboard_with_mods(
            &key_msg(minimal.hwnd, WM_KEYDOWN, VK_T),
            KeyModifiers {
                left_ctrl: true,
                ..Default::default()
            },
            &mut actions
        ));
        assert!(matches!(actions.as_slice(), [Action::New]));
    }

    #[test]
    fn full_window_escape_passes_through_without_transient_ui_and_consumes_when_active() {
        let mut full = hidden_window(true);
        let mut model = crate::product_ui::Model {
            tabs: vec![crate::product_ui::Item {
                id: "t1".into(),
                title: "Key probe".into(),
                active: true,
                pinned: false,
            }],
            url: "http://127.0.0.1:8080/checks/keys".into(),
            panes: vec![crate::product_ui::Item {
                id: "t1".into(),
                title: "Key probe".into(),
                active: true,
                pinned: false,
            }],
            ..Default::default()
        };
        full.product
            .as_mut()
            .unwrap()
            .controls
            .update(&model, 1280, 800, 1.0);
        unsafe {
            SetFocus(full.hwnd);
        }
        let none = KeyModifiers::default();
        let mut actions = Vec::new();
        assert!(full.keyboard_with_mods(
            &key_msg(full.hwnd, WM_KEYDOWN, VK_ESCAPE),
            none,
            &mut actions
        ));
        assert!(full.keyboard_with_mods(
            &key_msg(full.hwnd, WM_KEYUP, VK_ESCAPE),
            none,
            &mut actions
        ));
        assert!(matches!(
            actions.as_slice(),
            [
                Action::Key("Escape", true, 0, false),
                Action::Key("Escape", false, 0, false),
            ]
        ));

        model.panel = Some(crate::product_ui::Section {
            kind: crate::product_ui::Panel::Later,
            query: String::new(),
            items: vec![],
            selected: 0,
            pinned: true,
        });
        full.product
            .as_mut()
            .unwrap()
            .controls
            .update(&model, 1280, 800, 1.0);
        unsafe {
            SetFocus(full.hwnd);
        }
        actions.clear();
        assert!(full.keyboard_with_mods(
            &key_msg(full.hwnd, WM_KEYDOWN, VK_ESCAPE),
            none,
            &mut actions
        ));
        assert!(full.keyboard_with_mods(
            &key_msg(full.hwnd, WM_KEYUP, VK_ESCAPE),
            none,
            &mut actions
        ));
        assert!(matches!(
            actions.as_slice(),
            [
                Action::Key("Escape", true, 0, false),
                Action::Key("Escape", false, 0, false),
            ]
        ));

        model.has_notice = true;
        model.status = "Saved".into();
        full.product
            .as_mut()
            .unwrap()
            .controls
            .update(&model, 1280, 800, 1.0);
        actions.clear();
        assert!(full.keyboard_with_mods(
            &key_msg(full.hwnd, WM_KEYDOWN, VK_ESCAPE),
            none,
            &mut actions
        ));
        assert!(full.keyboard_with_mods(
            &key_msg(full.hwnd, WM_KEYUP, VK_ESCAPE),
            none,
            &mut actions
        ));
        assert!(matches!(
            actions.as_slice(),
            [Action::Product(Command::Dismiss)]
        ));

        model.has_notice = false;
        model.status.clear();
        model.panel.as_mut().unwrap().pinned = false;
        full.product
            .as_mut()
            .unwrap()
            .controls
            .update(&model, 1280, 800, 1.0);
        actions.clear();
        assert!(full.keyboard_with_mods(
            &key_msg(full.hwnd, WM_KEYDOWN, VK_ESCAPE),
            none,
            &mut actions
        ));
        assert!(full.keyboard_with_mods(
            &key_msg(full.hwnd, WM_KEYUP, VK_ESCAPE),
            none,
            &mut actions
        ));
        assert!(matches!(
            actions.as_slice(),
            [Action::Product(Command::Dismiss)]
        ));
    }
}
