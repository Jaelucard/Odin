use crate::bitmap::Bitmap;
use crate::managed::{Frame, Managed, Pointer, Viewport};
use crate::toolbar::{Toolbar, FOOT, TOP};
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicPtr, Ordering};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

static TARGET: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(null_mut());

thread_local! {
    static VIEW: RefCell<Option<(RECT, Bitmap)>> = const { RefCell::new(None) };
    static COMMANDS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    static RELAYOUT: Cell<bool> = const { Cell::new(false) };
    static CAPTURE_LOST: Cell<bool> = const { Cell::new(false) };
}

pub enum Action {
    Quit,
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
}

pub extern "C" fn wake() {
    let hwnd = TARGET.load(Ordering::Acquire);
    if !hwnd.is_null() {
        unsafe {
            PostMessageW(hwnd, WM_APP + 1, 0, 0);
        }
    }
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
    match msg {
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
            if !dc.is_null() {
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
            if wp >> 16 <= 1 {
                COMMANDS.with_borrow_mut(|queue| queue.push(wp));
                PostMessageW(hwnd, WM_APP + 1, 0, 0);
            }
            0
        }
        WM_ERASEBKGND => 1,
        WM_SIZE | WM_EXITSIZEMOVE => {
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
        WM_CLOSE => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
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
    pub toolbar: Toolbar,
    pub viewport: Viewport,
    area: RECT,
    mounted: Option<(String, u64)>,
    high_surrogate: Option<u16>,
    pointer: PointerState,
}

impl Window {
    pub fn open(width: u32, height: u32) -> Result<Self, String> {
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
            let hwnd = CreateWindowExW(
                0,
                class.lpszClassName,
                w!("Odin · Minimal"),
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
                return Err(error());
            }
            let toolbar = match Toolbar::new(hwnd) {
                Ok(toolbar) => toolbar,
                Err(e) => {
                    DestroyWindow(hwnd);
                    return Err(e);
                }
            };
            let mut window = Window {
                hwnd,
                toolbar,
                mounted: None,
                area: RECT::default(),
                high_surrogate: None,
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
        self.toolbar.layout(
            px(rect.right, 1.0 / scale),
            px(rect.bottom, 1.0 / scale),
            scale,
            scale != self.viewport.scale,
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

    pub fn discard_edits(&self) -> bool {
        unsafe {
            MessageBoxW(
                self.hwnd,
                w!("Leaving this page could lose unsaved edits. Discard the edits?"),
                w!("Odin"),
                MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
            ) == IDYES
        }
    }

    pub fn focus(&self) {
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
            self.toolbar.refresh(engine);
        }
        let Some(id) = engine.selected().map(str::to_owned) else {
            if self.mounted.is_some() {
                self.clear();
            }
            return Ok(());
        };
        let Some(surface) = engine.surface(&id) else {
            if self.mounted.is_some() {
                self.clear();
            }
            return Ok(());
        };
        let key = (id, surface);
        if self.mounted.as_ref() != Some(&key) {
            self.clear();
            self.mounted = Some(key.clone());
        }
        if engine.visible(&key.0) {
            if let Some(frame) = engine.frame(&key.0)? {
                self.present(frame);
            }
        }
        Ok(())
    }

    fn present(&self, frame: Frame) {
        VIEW.with_borrow_mut(|view| *view = Some((self.area, Bitmap::new(frame))));
        unsafe {
            InvalidateRect(self.hwnd, &self.area, 0);
            UpdateWindow(self.hwnd);
        }
    }

    pub fn capture(&self, id: &str, surface: u64) -> Result<Value, String> {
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

    pub fn actions(&mut self) -> Result<Vec<Action>, String> {
        let mut actions = Vec::new();
        let mut msg = MSG::default();
        for _ in 0..128 {
            if unsafe { PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) } == 0 {
                break;
            }
            if msg.message == WM_QUIT {
                actions.push(Action::Quit);
                break;
            }
            if msg.hwnd == self.hwnd && msg.message == WM_APP + 2 {
                RELAYOUT.set(true);
                continue;
            }
            if matches!(
                msg.message,
                WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP
            ) && self.keyboard(&msg, &mut actions)
            {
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
            if RELAYOUT.replace(false) && self.layout()? {
                actions.push(Action::Layout);
            }
            if CAPTURE_LOST.replace(false) {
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
            for event in self
                .pointer
                .cancel_capture(self.area, self.viewport, modifiers())
            {
                actions.push(Action::Input(event));
            }
        }
        COMMANDS.with_borrow_mut(|queue| {
            for value in queue.drain(..) {
                if let Some(action) = self.toolbar.command(value) {
                    actions.push(action);
                }
            }
        });
        Ok(actions)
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
        let down = matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN);
        let key = msg.wParam as u16;
        let mods = modifiers();
        if down {
            match (mods, key) {
                (2, VK_L) => self.toolbar.focus_address(),
                (2, VK_T) => actions.push(Action::New),
                (2, VK_W) => actions.push(Action::Close),
                (2, VK_R) | (0, VK_F5) => actions.push(Action::Navigate("reload")),
                (4, VK_LEFT) => actions.push(Action::Navigate("back")),
                (4, VK_RIGHT) => actions.push(Action::Navigate("forward")),
                (2 | 3, VK_TAB) => actions.push(Action::Next(mods == 3)),
                (0, VK_RETURN) if self.toolbar.editing() => {
                    actions.push(Action::Address(self.toolbar.read_address()))
                }
                (0, VK_ESCAPE) if self.toolbar.editing() => {
                    actions.push(Action::CancelAddress);
                }
                _ => return self.named_key(msg, actions, down, mods),
            }
            return true;
        }
        self.named_key(msg, actions, down, mods)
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

fn modifiers() -> u32 {
    let held = |key: u16| u32::from(unsafe { GetKeyState(key.into()) } < 0);
    held(VK_SHIFT) | held(VK_CONTROL) << 1 | held(VK_MENU) << 2
}

impl Drop for Window {
    fn drop(&mut self) {
        TARGET.store(null_mut(), Ordering::Release);
        VIEW.with_borrow_mut(|view| *view = None);
        COMMANDS.with_borrow_mut(Vec::clear);
        RELAYOUT.set(false);
        CAPTURE_LOST.set(false);
        unsafe {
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
}
