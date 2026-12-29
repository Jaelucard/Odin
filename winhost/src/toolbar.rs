use crate::managed::Managed;
use crate::window::{error, wide, Action};
use std::ptr::null_mut;
use windows_sys::core::w;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{CreateFontW, DeleteObject, HFONT};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::EM_SETSEL;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const BACK: usize = 1;
const FORWARD: usize = 2;
const RELOAD: usize = 3;
const ADDRESS: usize = 4;
const PICKER: usize = 5;
const NEW: usize = 6;
const CLOSE: usize = 7;
const STATUS: usize = 8;

pub const TOP: i32 = 46;
pub const FOOT: i32 = 27;

pub struct Toolbar {
    controls: [HWND; 9],
    font: HFONT,
    labels: Vec<(String, String)>,
    address: String,
    status: String,
    selected: Option<String>,
}

impl Toolbar {
    pub fn new(parent: HWND) -> Result<Self, String> {
        let mut controls = [null_mut(); 9];
        for (id, kind, name, style, edge) in [
            (BACK, w!("BUTTON"), "Back", WS_TABSTOP, 0),
            (FORWARD, w!("BUTTON"), "Forward", WS_TABSTOP, 0),
            (RELOAD, w!("BUTTON"), "Reload", WS_TABSTOP, 0),
            (
                ADDRESS,
                w!("EDIT"),
                "",
                WS_TABSTOP | ES_AUTOHSCROLL as u32,
                WS_EX_CLIENTEDGE,
            ),
            (
                PICKER,
                w!("COMBOBOX"),
                "",
                WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
                0,
            ),
            (NEW, w!("BUTTON"), "New", WS_TABSTOP, 0),
            (CLOSE, w!("BUTTON"), "Close", WS_TABSTOP, 0),
            (STATUS, w!("STATIC"), "Waiting for a page", 0x4000 | 0x80, 0),
        ] {
            let hwnd = unsafe {
                CreateWindowExW(
                    edge,
                    kind,
                    wide(name).as_ptr(),
                    style | WS_CHILD | WS_VISIBLE,
                    0,
                    0,
                    1,
                    1,
                    parent,
                    id as HMENU,
                    GetModuleHandleW(std::ptr::null()),
                    std::ptr::null(),
                )
            };
            if hwnd.is_null() {
                return Err(error());
            }
            controls[id] = hwnd;
        }
        Ok(Self {
            controls,
            font: null_mut(),
            labels: Vec::new(),
            address: String::new(),
            status: String::new(),
            selected: None,
        })
    }

    pub fn layout(&mut self, width: i32, height: i32, scale: f32, change_font: bool) {
        let px = |v: i32| (v as f32 * scale).round() as i32;
        if change_font || self.font.is_null() {
            let font = unsafe {
                CreateFontW(
                    -px(14),
                    0,
                    0,
                    0,
                    400,
                    0,
                    0,
                    0,
                    1,
                    0,
                    0,
                    5,
                    0,
                    w!("Segoe UI"),
                )
            };
            if !font.is_null() {
                for &hwnd in &self.controls[1..] {
                    unsafe {
                        SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
                    }
                }
                if !self.font.is_null() {
                    unsafe {
                        DeleteObject(self.font);
                    }
                }
                self.font = font;
            }
        }
        let picker = (width / 5).clamp(104, 230);
        let address = (width - picker - 350).max(90);
        let mut x = 8;
        for (id, size) in [
            (BACK, 54),
            (FORWARD, 74),
            (RELOAD, 62),
            (ADDRESS, address),
            (PICKER, picker),
            (NEW, 50),
            (CLOSE, 58),
        ] {
            unsafe {
                MoveWindow(
                    self.controls[id],
                    px(x),
                    px(if id == PICKER { 10 } else { 8 }),
                    px(size),
                    px(if id == PICKER { 350 } else { 30 }),
                    1,
                );
            }
            x += size + 6;
        }
        unsafe {
            MoveWindow(
                self.controls[STATUS],
                px(10),
                px(height - FOOT + 4),
                px((width - 20).max(1)),
                px(21),
                1,
            );
        }
    }

    pub fn refresh(&mut self, engine: &Managed) {
        let selected = engine.selected();
        let mut labels = Vec::new();
        let mut active = None;
        for id in engine.ids() {
            let title = engine
                .title(&id)
                .filter(|s| !s.is_empty())
                .or_else(|| engine.url(&id))
                .unwrap_or(&id);
            if selected == Some(&id) {
                active = Some(labels.len());
            }
            labels.push((id.clone(), title.chars().take(160).collect::<String>()));
        }
        let picker = self.controls[PICKER];
        if self.labels != labels {
            unsafe {
                SendMessageW(picker, CB_RESETCONTENT, 0, 0);
                for (_, text) in &labels {
                    SendMessageW(picker, CB_ADDSTRING, 0, wide(text).as_ptr() as isize);
                }
            }
            self.labels = labels;
            self.selected = None;
        }
        let changed = selected != self.selected.as_deref();
        let expected = active.unwrap_or(usize::MAX);
        let current = unsafe { SendMessageW(picker, CB_GETCURSEL, 0, 0) } as usize;
        if changed || current != expected {
            unsafe {
                SendMessageW(picker, CB_SETCURSEL, expected, 0);
            }
            self.selected = selected.map(str::to_owned);
        }
        let address = Self::current_address(engine);
        if !self.editing() && (self.address != address || changed) {
            self.set_address(address);
        }
        let text = selected
            .map(|id| {
                engine
                    .failure(id)
                    .or_else(|| engine.load(id))
                    .unwrap_or("Loading")
            })
            .unwrap_or("Odin");
        self.status(text);
    }

    pub fn status(&mut self, text: &str) {
        if text != self.status {
            unsafe {
                SetWindowTextW(self.controls[STATUS], wide(text).as_ptr());
            }
            self.status = text.to_owned();
        }
    }

    fn current_address(engine: &Managed) -> &str {
        engine
            .selected()
            .and_then(|id| engine.url(id))
            .filter(|url| *url != "about:blank")
            .unwrap_or("")
    }

    pub fn reset_address(&mut self, engine: &Managed) {
        self.set_address(Self::current_address(engine));
    }

    fn set_address(&mut self, address: &str) {
        unsafe {
            SetWindowTextW(self.controls[ADDRESS], wide(address).as_ptr());
        }
        self.address = address.to_owned();
    }

    pub fn editing(&self) -> bool {
        unsafe { GetFocus() == self.controls[ADDRESS] }
    }

    pub fn focus_address(&self) {
        unsafe {
            SetFocus(self.controls[ADDRESS]);
            SendMessageW(self.controls[ADDRESS], EM_SETSEL, 0, -1);
        }
    }

    pub fn read_address(&mut self) -> String {
        let hwnd = self.controls[ADDRESS];
        let mut buf = vec![0; unsafe { GetWindowTextLengthW(hwnd) } as usize + 1];
        let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        self.address = String::from_utf16_lossy(&buf[..n as usize]);
        self.address.clone()
    }

    pub fn command(&self, value: usize) -> Option<Action> {
        match value & 0xffff {
            BACK => Some(Action::Navigate("back")),
            FORWARD => Some(Action::Navigate("forward")),
            RELOAD => Some(Action::Navigate("reload")),
            NEW => Some(Action::New),
            CLOSE => Some(Action::Close),
            PICKER if value >> 16 == CBN_SELCHANGE as usize => {
                let index =
                    unsafe { SendMessageW(self.controls[PICKER], CB_GETCURSEL, 0, 0) } as usize;
                self.labels
                    .get(index)
                    .map(|row| Action::Select(row.0.clone()))
            }
            _ => None,
        }
    }
}

impl Drop for Toolbar {
    fn drop(&mut self) {
        if !self.font.is_null() {
            unsafe {
                DeleteObject(self.font);
            }
        }
    }
}
