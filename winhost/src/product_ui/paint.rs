use super::*;
use std::cell::Cell;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, EM_GETCUEBANNER, EM_GETRECT, MEASUREITEMSTRUCT, ODS_FOCUS, ODS_SELECTED,
    ODT_LISTBOX,
};

#[derive(Clone, Copy)]
struct Colors {
    strip: u32,
    bar: u32,
    body: u32,
    panel: u32,
    tile: u32,
    edge: u32,
    text: u32,
    muted: u32,
    accent: u32,
    amber: u32,
    workspace_text: u32,
    workspace: u32,
    selected: u32,
    selected_text: u32,
    selected_accent: u32,
    button: u32,
    button_text: u32,
    disabled: u32,
}

const fn rgb(hex: u32) -> u32 {
    hex.swap_bytes() >> 8
}

impl Colors {
    fn load() -> Self {
        unsafe {
            let mut hc = HIGHCONTRASTW {
                cbSize: size_of::<HIGHCONTRASTW>() as u32,
                ..Default::default()
            };
            if SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, (&raw mut hc).cast(), 0) != 0
                && hc.dwFlags & HCF_HIGHCONTRASTON != 0
            {
                let bg = GetSysColor(COLOR_WINDOW);
                let fg = GetSysColor(COLOR_WINDOWTEXT);
                let highlight = GetSysColor(COLOR_HIGHLIGHT);
                let ink = GetSysColor(COLOR_HIGHLIGHTTEXT);
                return Self {
                    strip: bg,
                    bar: bg,
                    body: bg,
                    panel: bg,
                    tile: bg,
                    edge: fg,
                    text: fg,
                    muted: fg,
                    accent: fg,
                    amber: fg,
                    workspace_text: fg,
                    workspace: bg,
                    selected: highlight,
                    selected_text: ink,
                    selected_accent: ink,
                    button: highlight,
                    button_text: ink,
                    disabled: GetSysColor(COLOR_GRAYTEXT),
                };
            }
        }
        Self {
            strip: rgb(0x202938),
            bar: rgb(0x354256),
            body: rgb(0x283346),
            panel: rgb(0x323F53),
            tile: rgb(0x42526A),
            edge: rgb(0x53647B),
            text: rgb(0xECF2FA),
            muted: rgb(0xC0CDDF),
            accent: rgb(0x92D5F0),
            amber: rgb(0xF8C788),
            workspace_text: rgb(0xD4D6FF),
            workspace: rgb(0x373C55),
            selected: rgb(0x304F68),
            selected_text: rgb(0xECF2FA),
            selected_accent: rgb(0x92D5F0),
            button: rgb(0x92D5F0),
            button_text: rgb(0x132C3D),
            disabled: rgb(0x9AAEC6),
        }
    }
}

thread_local! { static INK: Cell<Colors> = Cell::new(Colors::load()); }

pub fn background() -> u32 {
    INK.get().body
}

pub fn divider_grip() -> u32 {
    INK.get().muted
}

// EDIT ignores WM_CTLCOLOREDIT's text colour for cue banners. Keep the native
// hint as the source of truth and let EDIT handle all nonempty text.
pub(super) unsafe fn field_hint(hwnd: HWND, supplied: HDC) -> bool {
    let mut hint = [0u16; 128];
    if SendMessageW(
        hwnd,
        EM_GETCUEBANNER,
        hint.as_mut_ptr() as usize,
        hint.len() as isize,
    ) == 0
        || hint[0] == 0
    {
        return false;
    }
    let mut ps = PAINTSTRUCT::default();
    let dc = if supplied.is_null() {
        BeginPaint(hwnd, &mut ps)
    } else {
        supplied
    };
    let saved = SaveDC(dc);
    let p = INK.get();
    let mut bounds = RECT::default();
    GetClientRect(hwnd, &mut bounds);
    SetDCBrushColor(dc, p.body);
    FillRect(dc, &bounds, GetStockObject(DC_BRUSH));
    SendMessageW(hwnd, EM_GETRECT, 0, (&raw mut bounds) as isize);
    SelectObject(dc, SendMessageW(hwnd, WM_GETFONT, 0, 0) as HFONT);
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, p.muted);
    DrawTextW(
        dc,
        hint.as_ptr(),
        -1,
        &mut bounds,
        DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
    );
    RestoreDC(dc, saved);
    if supplied.is_null() {
        EndPaint(hwnd, &ps);
    }
    true
}

pub unsafe fn message(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> Option<isize> {
    match msg {
        WM_SYSCOLORCHANGE | WM_SETTINGCHANGE | WM_THEMECHANGED => {
            INK.set(Colors::load());
            RedrawWindow(hwnd, null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
            None
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX
            if matches!(GetDlgCtrlID(lp as HWND) as usize, ADDRESS | QUERY | RESULTS) =>
        {
            let dc = wp as HDC;
            let colors = INK.get();
            let bg = if msg == WM_CTLCOLOREDIT {
                colors.body
            } else {
                colors.panel
            };
            SetBkColor(dc, bg);
            SetDCBrushColor(dc, bg);
            SetTextColor(dc, colors.text);
            Some(GetStockObject(DC_BRUSH) as isize)
        }
        WM_MEASUREITEM if wp == RESULTS && lp != 0 => {
            (*(lp as *mut MEASUREITEMSTRUCT)).itemHeight = 35;
            Some(1)
        }
        WM_DRAWITEM if (LIBRARY..=STATUS).contains(&wp) && lp != 0 => {
            let item = &*(lp as *const DRAWITEMSTRUCT);
            let saved = SaveDC(item.hDC);
            let r = item.rcItem;
            IntersectClipRect(item.hDC, r.left, r.top, r.right, r.bottom);
            SetBkMode(item.hDC, TRANSPARENT as i32);
            SelectObject(item.hDC, GetStockObject(NULL_PEN));
            SelectObject(item.hDC, GetStockObject(DC_BRUSH));
            SelectObject(
                item.hDC,
                SendMessageW(item.hwndItem, WM_GETFONT, 0, 0) as HFONT,
            );
            let canvas = Canvas {
                dc: item.hDC,
                bounds: r,
                colors: INK.get(),
                state: GetWindowLongPtrW(item.hwndItem, GWLP_USERDATA),
                parent: hwnd,
            };
            if item.CtlType == ODT_LISTBOX {
                canvas.row(item);
            } else {
                canvas.paint(wp, item);
            }
            RestoreDC(item.hDC, saved);
            Some(1)
        }
        _ => None,
    }
}

struct Canvas {
    dc: HDC,
    bounds: RECT,
    state: isize,
    colors: Colors,
    parent: HWND,
}

fn inset(r: RECT, n: i32) -> RECT {
    RECT {
        left: r.left + n,
        right: r.right - n,
        top: r.top + n,
        bottom: r.bottom - n,
    }
}

impl Canvas {
    fn px(&self, n: i32) -> i32 {
        ((self.state >> 8).max(96) as i32 * n + 48) / 96
    }

    fn fill(&self, r: RECT, color: u32, radius: i32) {
        unsafe {
            SetDCBrushColor(self.dc, color);
            if radius == 0 {
                FillRect(self.dc, &r, GetStockObject(DC_BRUSH));
            } else {
                let d = self.px(radius * 2);
                RoundRect(self.dc, r.left, r.top, r.right + 1, r.bottom + 1, d, d);
            }
        }
    }

    fn tile(&self, r: RECT, fill: u32, edge: u32, radius: i32, stroke: i32) {
        if stroke > 0 {
            self.fill(r, edge, radius);
        }
        self.fill(inset(r, self.px(stroke)), fill, (radius - stroke).max(0));
    }

    fn label(&self, mut r: RECT, value: &str, color: u32, align: u32) {
        if value.is_empty() || r.right <= r.left {
            return;
        }
        let value = wide(value);
        let style = align | DT_NOPREFIX | DT_END_ELLIPSIS;
        unsafe {
            SetTextColor(self.dc, color);
            let flags = if align & DT_WORDBREAK != 0 {
                let mut measure = r;
                DrawTextW(
                    self.dc,
                    value.as_ptr(),
                    -1,
                    &mut measure,
                    style | DT_CALCRECT,
                );
                r.top += ((r.bottom - r.top - (measure.bottom - measure.top)) / 2).max(0);
                style
            } else {
                style | DT_VCENTER | DT_SINGLELINE
            };
            DrawTextW(self.dc, value.as_ptr(), -1, &mut r, flags);
        }
    }

    unsafe fn icon(&self, r: RECT, glyph: &str, ink: u32) {
        if glyph == "split" {
            let x = (r.left + r.right) / 2;
            let y = (r.top + r.bottom) / 2;
            let rect = RECT {
                left: x - self.px(8),
                top: y - self.px(6),
                right: x + self.px(8),
                bottom: y + self.px(6),
            };
            SetDCBrushColor(self.dc, ink);
            let line = self.px(1);
            for n in 0..line {
                FrameRect(self.dc, &inset(rect, n), GetStockObject(DC_BRUSH));
            }
            self.fill(
                RECT {
                    left: x - line / 2,
                    right: x - line / 2 + line,
                    ..rect
                },
                ink,
                0,
            );
            return;
        }
        let font = SendMessageW(GetDlgItem(self.parent, NEW as i32), WM_GETFONT, 0, 0);
        let old = SelectObject(self.dc, font as HFONT);
        self.label(r, glyph, ink, DT_CENTER);
        SelectObject(self.dc, old);
    }

    unsafe fn row(&self, item: &DRAWITEMSTRUCT) {
        let p = self.colors;
        let r = self.bounds;
        self.fill(r, p.panel, 0);
        if item.itemID == u32::MAX {
            return;
        }
        let index = item.itemID as usize;
        let n = SendMessageW(item.hwndItem, LB_GETTEXTLEN, index, 0);
        if n < 0 {
            return;
        }
        let mut buf = vec![0u16; n as usize + 1];
        let n = SendMessageW(item.hwndItem, LB_GETTEXT, index, buf.as_mut_ptr() as isize);
        if n < 0 {
            return;
        }
        let data = String::from_utf16_lossy(&buf[..n as usize]);
        let selected = item.itemState & ODS_SELECTED != 0;
        let focused = item.itemState & ODS_FOCUS != 0;
        if selected || focused {
            self.tile(
                inset(r, self.px(1)),
                if selected { p.selected } else { p.panel },
                p.accent,
                5,
                i32::from(focused),
            );
        }
        self.label(
            RECT {
                left: r.left + self.px(10),
                right: r.right - self.px(8),
                ..r
            },
            &data,
            if selected { p.selected_text } else { p.text },
            DT_LEFT,
        );
    }

    unsafe fn paint(&self, id: usize, item: &DRAWITEMSTRUCT) {
        let p = self.colors;
        let r = self.bounds;
        let px = |v| self.px(v);
        let focused = item.itemState & ODS_FOCUS != 0 || GetFocus() == item.hwndItem;
        let pressed = item.itemState & ODS_SELECTED != 0;
        let hot = self.state & HOT != 0;
        let active = self.state & ACTIVE != 0;
        let disabled = self.state & DISABLED != 0;
        let bg = match id {
            LIBRARY..=OVERVIEW | STRIP => p.strip,
            LOCATION | BOOKMARK | SEARCH | QUERY => p.body,
            BACK..=BAR | STATUS => p.bar,
            CARD => p.body,
            _ => p.panel,
        };
        self.fill(r, bg, 0);
        let label = text(item.hwndItem);
        let frame = |fill: u32, border: u32, radius, stroke| {
            let color = if pressed {
                p.selected
            } else if hot && fill == bg {
                p.tile
            } else {
                fill
            };
            let edge = if focused {
                p.accent
            } else if hot {
                p.muted
            } else {
                border
            };
            self.tile(
                r,
                color,
                edge,
                radius,
                if focused {
                    2
                } else if hot {
                    1
                } else {
                    stroke
                },
            );
        };
        let ink = if disabled {
            p.disabled
        } else if pressed {
            p.selected_text
        } else {
            p.text
        };
        let leading = |glyph: &str, color| {
            self.icon(
                RECT {
                    right: r.left + px(32),
                    ..r
                },
                glyph,
                color,
            );
            RECT {
                left: r.left + px(32),
                right: r.right - px(6),
                ..r
            }
        };
        match id {
            BAR | STRIP => {}
            ADDRESS_BOX | QUERY_BOX => {
                let edit = if id == ADDRESS_BOX { ADDRESS } else { QUERY };
                let focus = GetFocus() == GetDlgItem(self.parent, edit as i32);
                self.tile(
                    r,
                    p.body,
                    if focus { p.accent } else { p.edge },
                    7,
                    if focus { 2 } else { 1 },
                );
            }
            PANEL_BOX => self.tile(r, p.panel, p.edge, 0, 1),
            CARD => {
                self.tile(r, p.panel, p.edge, 12, 1);
                let center = (r.left + r.right) / 2;
                self.fill(
                    RECT {
                        left: center - px(29),
                        right: center + px(29),
                        top: r.top + px(2),
                        bottom: r.top + px(5),
                    },
                    p.accent,
                    2,
                );
            }
            HEADLINE => {
                let mut size = windows_sys::Win32::Foundation::SIZE::default();
                let title = wide(&label);
                GetTextExtentPoint32W(self.dc, title.as_ptr(), (title.len() - 1) as i32, &mut size);
                if size.cx > r.right - r.left {
                    let font = SendMessageW(
                        GetDlgItem(self.parent, PANEL_TITLE as i32),
                        WM_GETFONT,
                        0,
                        0,
                    );
                    SelectObject(self.dc, font as HFONT);
                }
                self.label(r, &label, p.text, DT_CENTER);
            }
            DETAIL | EMPTY => self.label(r, &label, p.muted, DT_CENTER | DT_WORDBREAK),
            PANEL_TITLE => self.label(r, &label, p.text, DT_LEFT),
            COUNT | STATUS => self.label(
                RECT {
                    left: if id == STATUS { px(12) } else { 0 },
                    ..r
                },
                &label,
                if id == STATUS && active {
                    p.amber
                } else {
                    p.muted
                },
                DT_LEFT,
            ),
            LIBRARY => {
                frame(if active { p.selected } else { p.panel }, p.edge, 7, 1);
                let accent = if active || pressed {
                    p.selected_text
                } else {
                    p.accent
                };
                if r.right < px(70) {
                    self.icon(r, "\u{e8f1}", accent);
                } else {
                    self.label(leading("\u{e8f1}", accent), &label, accent, DT_LEFT);
                }
            }
            PROJECTS => {
                frame(p.workspace, p.edge, 7, 1);
                let accent = if pressed {
                    p.selected_text
                } else {
                    p.workspace_text
                };
                let mut bounds = if r.right < px(142) {
                    RECT {
                        left: r.left + px(9),
                        right: r.right - px(6),
                        ..r
                    }
                } else {
                    leading("\u{e8b7}", accent)
                };
                bounds.right -= px(17);
                self.label(bounds, &label, accent, DT_LEFT);
                self.label(
                    RECT {
                        left: r.right - px(23),
                        ..r
                    },
                    "⌄",
                    accent,
                    DT_CENTER,
                );
            }
            FIRST_TAB..=LAST_TAB | CLOSE => {
                let close = id == CLOSE;
                if active || close {
                    let tab = if close {
                        RECT {
                            left: r.left - px(10),
                            ..r
                        }
                    } else {
                        RECT {
                            right: r.right + px(10),
                            ..r
                        }
                    };
                    self.fill(tab, p.bar, 7);
                    self.fill(
                        RECT {
                            top: r.bottom - px(2),
                            left: tab.left + px(7),
                            right: tab.right - px(7),
                            ..tab
                        },
                        p.accent,
                        0,
                    );
                }
                if hot || focused || pressed {
                    self.tile(
                        inset(r, px(2)),
                        if pressed { p.selected } else { p.tile },
                        p.accent,
                        5,
                        if focused { 2 } else { 0 },
                    );
                }
                let fg = if pressed || active { ink } else { p.muted };
                if close {
                    self.icon(r, "\u{e711}", fg);
                } else {
                    let glyph = if self.state & PINNED != 0 {
                        "\u{e718}"
                    } else if self.state & LINKED != 0 {
                        "split"
                    } else {
                        "\u{e774}"
                    };
                    if !active && !hot && !focused {
                        self.fill(
                            RECT {
                                left: r.right - px(1),
                                top: r.top + px(8),
                                bottom: r.bottom - px(8),
                                ..r
                            },
                            p.edge,
                            0,
                        );
                    }
                    let bounds = if !active && r.right < px(132) && self.state & PINNED == 0 {
                        inset(r, px(7))
                    } else {
                        leading(glyph, fg)
                    };
                    self.label(bounds, &label, fg, DT_LEFT);
                }
            }
            LEFT | RIGHT => {
                frame(
                    if active { p.selected } else { p.panel },
                    p.accent,
                    0,
                    i32::from(active),
                );
                let fg = if active { p.selected_text } else { ink };
                let mut bounds = leading("\u{e774}", fg);
                if active && r.right > px(218) {
                    bounds.right -= px(75);
                    self.label(
                        RECT {
                            left: bounds.right,
                            right: r.right - px(14),
                            ..r
                        },
                        "Active",
                        p.selected_accent,
                        DT_RIGHT,
                    );
                }
                self.label(bounds, &label, fg, DT_LEFT);
            }
            LATER..=CLEANUP => {
                frame(
                    if active { p.selected } else { p.panel },
                    p.accent,
                    5,
                    i32::from(active),
                );
                self.label(
                    r,
                    &label,
                    if active { p.selected_text } else { ink },
                    DT_CENTER,
                );
            }
            PRIMARY | ACCEPT => {
                frame(p.button, p.button, 7, 0);
                if focused {
                    self.tile(inset(r, px(2)), p.button, p.button_text, 5, 1);
                }
                self.label(
                    r,
                    &label,
                    if pressed && !focused {
                        p.selected_text
                    } else {
                        p.button_text
                    },
                    DT_CENTER,
                );
            }
            SECONDARY | SAVE | ADD_LINK | ORGANIZE | REMOVE => {
                frame(p.tile, p.edge, 6, 1);
                self.label(inset(r, px(3)), &label, ink, DT_CENTER);
            }
            _ => {
                let glyph = match id {
                    PREVIOUS => "\u{e76b}",
                    NEXT => "\u{e76c}",
                    NEW => "\u{e710}",
                    OVERVIEW => "\u{e8a9}",
                    BACK => "\u{e72b}",
                    FORWARD => "\u{e72a}",
                    RELOAD => "\u{e72c}",
                    LOCATION | SEARCH if !active => "\u{e721}",
                    SEARCH => "\u{e70f}",
                    BOOKMARK if active => "\u{e735}",
                    BOOKMARK => "\u{e734}",
                    SPLIT => "split",
                    MORE => "\u{e712}",
                    PIN if active => "\u{e77a}",
                    PIN => "\u{e718}",
                    DISMISS => "\u{e711}",
                    _ => return,
                };
                if hot || focused || pressed {
                    frame(bg, p.edge, 5, 0);
                }
                let color = if disabled || pressed {
                    ink
                } else if id == BOOKMARK && active {
                    p.amber
                } else if active {
                    p.accent
                } else if matches!(id, LOCATION | BOOKMARK | SEARCH) {
                    p.muted
                } else {
                    ink
                };
                self.icon(r, glyph, color);
            }
        }
    }
}
