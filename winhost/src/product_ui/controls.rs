use super::*;
use crate::window::error;
use std::ptr::{null, null_mut};
use windows_sys::core::w;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::{SS_NOTIFY, SS_OWNERDRAW};
use windows_sys::Win32::UI::Controls::{EM_SETCUEBANNER, EM_SETSEL, WM_MOUSELEAVE};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};

pub(super) struct Control {
    pub(super) id: usize,
    pub(super) hwnd: HWND,
    pub(super) flags: isize,
    pub(super) tab: String,
    pub(super) placed: bool,
    bounds: Option<[i32; 4]>,
    label: String,
}

pub(super) fn controls(parent: HWND) -> Result<Vec<Control>, String> {
    a11y::attach();
    let mut children: Vec<Control> = Vec::with_capacity(STATUS - LIBRARY + 1);
    for id in LIBRARY..=STATUS {
        let (class, style) = match id {
            ADDRESS | QUERY => (w!("EDIT"), WS_TABSTOP | ES_AUTOHSCROLL as u32),
            RESULTS => (
                w!("LISTBOX"),
                WS_TABSTOP | WS_VSCROLL | (LBS_NOTIFY | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS) as u32,
            ),
            ADDRESS_BOX | QUERY_BOX | SEARCH | LOCATION | PANEL_BOX | BAR | STRIP | PANEL_TITLE
            | COUNT | EMPTY | HEADLINE | DETAIL | CARD | STATUS => {
                (w!("STATIC"), SS_OWNERDRAW | SS_NOTIFY)
            }
            _ => (w!("BUTTON"), WS_TABSTOP | BS_OWNERDRAW as u32),
        };
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                class,
                w!(""),
                WS_CHILD | WS_CLIPSIBLINGS | style,
                0,
                0,
                1,
                1,
                parent,
                id as HMENU,
                GetModuleHandleW(null()),
                null(),
            );
            if hwnd.is_null() {
                for child in &children {
                    a11y::clear_control(child.hwnd);
                }
                a11y::detach();
                return Err(error());
            }
            if style & WS_TABSTOP != 0 && SetWindowSubclass(hwnd, Some(subclass), id, 0) == 0 {
                for child in &children {
                    a11y::clear_control(child.hwnd);
                }
                a11y::detach();
                return Err(error());
            }
            if id == ADDRESS {
                SendMessageW(
                    hwnd,
                    EM_SETCUEBANNER,
                    1,
                    w!("Enter an address or search") as isize,
                );
            }
            a11y::init_control(hwnd, id);
            a11y::sync_state(hwnd, id, 0, false);
            children.push(Control {
                id,
                hwnd,
                flags: 0,
                tab: String::new(),
                placed: false,
                bounds: None,
                label: String::new(),
            });
        }
    }
    for (id, after) in [(SAVE, REMOVE), (ADD_LINK, SAVE)] {
        unsafe {
            SetWindowPos(
                children[id - LIBRARY].hwnd,
                children[after - LIBRARY].hwnd,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
    Ok(children)
}

impl Control {
    pub(super) fn interactive(&self) -> bool {
        self.placed && self.flags & DISABLED == 0
    }

    pub(super) fn place(&mut self, bounds: [i32; 4], label: &str, flags: isize) {
        let was_visible = self.bounds.is_some();
        self.placed = true;
        unsafe {
            if self.flags != flags {
                let hot = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) & HOT;
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, flags | hot);
                if (self.flags ^ flags) & DISABLED != 0 {
                    if flags & DISABLED != 0 {
                        crate::window::clear_retained_child(self.hwnd);
                    }
                    EnableWindow(self.hwnd, i32::from(flags & DISABLED == 0));
                }
                let state_changed = (self.flags ^ flags) & (ACTIVE | DISABLED) != 0;
                self.flags = flags;
                if state_changed {
                    a11y::sync_state(self.hwnd, self.id, flags, GetFocus() == self.hwnd);
                    if was_visible
                        && matches!(
                            a11y::kind(self.id),
                            a11y::ControlKind::RailTab
                                | a11y::ControlKind::PaneHeader
                                | a11y::ControlKind::Toggle
                        )
                    {
                        a11y::notify_state_change(self.hwnd);
                        if flags & ACTIVE != 0
                            && matches!(
                                a11y::kind(self.id),
                                a11y::ControlKind::RailTab | a11y::ControlKind::PaneHeader
                            )
                        {
                            a11y::notify_selection(self.hwnd);
                        }
                    }
                }
                InvalidateRect(self.hwnd, null(), 0);
            }
            if self.label != label {
                self.label = label.to_owned();
                SetWindowTextW(self.hwnd, wide(label).as_ptr());
                if was_visible && a11y::kind(self.id) == a11y::ControlKind::Tab {
                    a11y::notify_name_change(self.hwnd);
                }
            }
            if self.bounds != Some(bounds) {
                let [left, top, right, bottom] = bounds;
                SetWindowPos(
                    self.hwnd,
                    null_mut(),
                    left,
                    top,
                    right - left,
                    bottom - top,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                self.bounds = Some(bounds);
            }
        }
    }

    pub(super) fn set_disabled(&mut self, disabled: bool) {
        let next = if disabled {
            self.flags | DISABLED
        } else {
            self.flags & !DISABLED
        };
        if self.flags != next {
            unsafe {
                if disabled {
                    crate::window::clear_retained_child(self.hwnd);
                }
                let hot = GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) & HOT;
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, next | hot);
                EnableWindow(self.hwnd, i32::from(!disabled));
                a11y::sync_state(self.hwnd, self.id, next, GetFocus() == self.hwnd);
                InvalidateRect(self.hwnd, null(), 0);
            }
            self.flags = next;
        }
    }

    pub(super) fn clear_label(&mut self) {
        if !self.label.is_empty() {
            self.label.clear();
            unsafe {
                SetWindowTextW(self.hwnd, w!(""));
            }
        }
    }

    pub(super) fn hide_unused(&mut self) {
        if !self.placed && self.bounds.take().is_some() {
            crate::window::clear_retained_child(self.hwnd);
            unsafe {
                ShowWindow(self.hwnd, SW_HIDE);
            }
            self.tab.clear();
        }
    }
}

pub(super) fn text(hwnd: HWND) -> String {
    unsafe {
        let mut value = vec![0; GetWindowTextLengthW(hwnd).max(0) as usize + 1];
        let n = GetWindowTextW(hwnd, value.as_mut_ptr(), value.len() as i32);
        String::from_utf16_lossy(&value[..n.max(0) as usize])
    }
}

pub(super) fn field(hwnd: HWND) {
    unsafe {
        SetFocus(hwnd);
        SendMessageW(hwnd, EM_SETSEL, 0, -1);
    }
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    msg: u32,
    wp: usize,
    lp: isize,
    id: usize,
    _: usize,
) -> isize {
    let parent = GetParent(hwnd);
    let vk = wp as u16;
    match msg {
        WM_PAINT | WM_PRINTCLIENT if matches!(id, ADDRESS | QUERY) => {
            if GetWindowTextLengthW(hwnd) == 0 && paint::field_hint(hwnd, wp as HDC) {
                return 0;
            }
        }
        WM_KEYDOWN if vk == VK_TAB && GetKeyState(VK_CONTROL.into()) >= 0 => {
            let target =
                GetNextDlgTabItem(parent, hwnd, i32::from(GetKeyState(VK_SHIFT.into()) < 0));
            if !target.is_null() {
                if matches!(GetDlgCtrlID(target) as usize, ADDRESS | QUERY) {
                    field(target);
                } else {
                    SetFocus(target);
                }
            }
            return 0;
        }
        WM_KEYDOWN
            if matches!(id, ADDRESS | QUERY)
                && select_all_key(
                    vk,
                    GetKeyState(VK_CONTROL.into()) < 0,
                    GetKeyState(VK_MENU.into()) < 0,
                ) =>
        {
            SendMessageW(hwnd, EM_SETSEL, 0, -1);
            return 0;
        }
        WM_KEYDOWN if id == QUERY && matches!(vk, VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT) => {
            let list = GetDlgItem(parent, RESULTS as i32);
            if GetWindowLongW(list, GWL_STYLE) as u32 & WS_VISIBLE != 0 {
                SendMessageW(list, msg, wp, lp);
            }
            return 0;
        }
        WM_CHAR if matches!(wp, 1 | 9 | 13 | 27) => return 0,
        WM_MOUSEMOVE | WM_MOUSELEAVE if !matches!(id, ADDRESS | QUERY | RESULTS) => {
            let old = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            let hot = msg == WM_MOUSEMOVE;
            if hot != (old & HOT != 0) {
                if hot {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut track);
                }
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, old ^ HOT);
                InvalidateRect(hwnd, null(), 0);
            }
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            if msg == WM_KILLFOCUS
                && wp == 0
                && (IsWindowEnabled(parent) == 0 || IsIconic(parent) != 0)
            {
                crate::window::note_disabled_focus(parent, hwnd);
            } else {
                crate::window::note_child_focus_change(
                    parent,
                    hwnd,
                    msg == WM_SETFOCUS,
                    wp as HWND,
                );
            }
            if matches!(id, ADDRESS | QUERY) {
                let frame = if id == ADDRESS {
                    ADDRESS_BOX
                } else {
                    QUERY_BOX
                };
                InvalidateRect(GetDlgItem(parent, frame as i32), null(), 0);
            } else {
                let flags = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
                a11y::sync_state(hwnd, id, flags, msg == WM_SETFOCUS);
            }
        }
        WM_NCDESTROY => {
            crate::window::clear_retained_child(hwnd);
            a11y::clear_control(hwnd);
            RemoveWindowSubclass(hwnd, Some(subclass), id);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

pub(super) fn select_all_key(vk: u16, ctrl: bool, alt: bool) -> bool {
    vk == VK_A && ctrl && !alt
}

#[derive(Default)]
pub(super) struct Fonts(Vec<HFONT>);

impl Fonts {
    pub(super) fn new(scale: f32, controls: &[Control]) -> Self {
        let mut fonts = Self::default();
        let px = |v: f32| (v * scale).round() as i32;
        unsafe {
            for (height, weight, face) in [
                (13.0, 600, w!("Segoe UI")),
                (15.0, 400, w!("Segoe UI")),
                (16.0, 400, w!("Segoe MDL2 Assets")),
                (19.0, 600, w!("Segoe UI")),
                (27.0, 600, w!("Segoe UI")),
                (13.0, 400, w!("Segoe UI")),
                (12.0, 600, w!("Segoe UI")),
            ] {
                fonts.0.push(CreateFontW(
                    -px(height),
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET.into(),
                    0,
                    0,
                    CLEARTYPE_QUALITY.into(),
                    0,
                    face,
                ));
            }
            for (i, item) in controls.iter().enumerate() {
                let id = i + LIBRARY;
                let index = match id {
                    ADDRESS | QUERY | DETAIL => 1,
                    PREVIOUS
                    | CLOSE..=RELOAD
                    | LOCATION
                    | BOOKMARK..=MORE
                    | PIN
                    | DISMISS
                    | SEARCH => 2,
                    PANEL_TITLE => 3,
                    HEADLINE => 4,
                    RESULTS | STATUS | EMPTY => 5,
                    LATER..=CLEANUP | COUNT => 6,
                    _ => 0,
                };
                SendMessageW(item.hwnd, WM_SETFONT, fonts.0[index] as usize, 1);
                if id == RESULTS {
                    SendMessageW(item.hwnd, LB_SETITEMHEIGHT, 0, px(35.0) as isize);
                }
            }
        }
        fonts
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        for &font in &self.0 {
            if !font.is_null() {
                unsafe {
                    DeleteObject(font);
                }
            }
        }
    }
}
