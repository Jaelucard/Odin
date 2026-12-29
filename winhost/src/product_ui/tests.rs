use super::*;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use windows_sys::core::w;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    static EVENTS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == WM_COMMAND {
        EVENTS.with_borrow_mut(|v| v.push(wp));
    }
    message(hwnd, msg, wp, lp).unwrap_or_else(|| DefWindowProcW(hwnd, msg, wp, lp))
}
unsafe fn open() -> HWND {
    let cls = WNDCLASSW {
        lpszClassName: w!("OdinChromeHiddenFixture"),
        hInstance: GetModuleHandleW(null()),
        lpfnWndProc: Some(proc),
        ..Default::default()
    };
    assert!(RegisterClassW(&cls) > 0);
    let hwnd = CreateWindowExW(
        WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
        cls.lpszClassName,
        w!(""),
        WS_POPUP | WS_CLIPCHILDREN,
        -32000,
        -32000,
        1280,
        800,
        null_mut(),
        null_mut(),
        cls.hInstance,
        null(),
    );
    assert!(!hwnd.is_null());
    assert_eq!(IsWindowVisible(hwnd), 0);
    hwnd
}
unsafe fn visible(hwnd: HWND) -> bool {
    GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_VISIBLE != 0
}
fn item(id: usize, title: &str, active: bool) -> Item {
    Item {
        id: format!("tab-{id}"),
        title: title.into(),
        active,
        pinned: false,
    }
}
fn row(id: &str, label: &str) -> RowItem {
    RowItem {
        id: id.into(),
        label: label.into(),
    }
}
fn section(kind: Panel) -> Section {
    Section {
        kind,
        query: String::new(),
        items: vec![
            row("r0", "Design system"),
            row("r1", "Morning coffee & Atlas"),
            row("r2", "Field equipment | t04"),
            row("r3", "Design brief"),
            row("r4", "Kitchen"),
            row("r5", "Atlas notes | t01"),
        ],
        selected: 1,
        pinned: false,
    }
}
#[test]
fn hidden_native_controls_preserve_input_and_map_scaled_split_panes() {
    unsafe {
        let parent = open();
        let mut ui = Chrome::new(parent).unwrap();
        let mut model = Model {
            project: "Workspace · Test".into(),
            tabs: vec![
                item(0, "New tab", false),
                item(1, "Atlas notes | t01 + Field equipment | t04", true),
            ],
            url: "http://127.0.0.1:58789/page/t01".into(),
            panes: vec![
                item(1, "Field equipment | t04", false),
                item(2, "Atlas notes | t01", true),
            ],
            ratio: 0.5,
            ..Default::default()
        };
        let child = |id| GetDlgItem(parent, id);
        let regions = ui.update(&model, 1280, 800, 1.0);
        assert_eq!(regions.panes.len(), 2);
        assert_eq!(regions.panes[0].1.right, 635);
        assert_eq!(regions.panes[1].1.left, 645);
        assert_eq!(ui.strip_title(), model.tabs[1].title);
        assert_eq!(ui.address(), model.url);

        assert_eq!(ui.command(169), Some(Command::Pane));
        assert_eq!(ui.command(170), None);
        EVENTS.with_borrow_mut(|events| events.clear());
        SendMessageW(child(137), BM_CLICK, 0, 0);
        assert_eq!(
            EVENTS.with_borrow(|events| events.iter().filter(|v| **v == 137).count()),
            1
        );
        let regions = ui.update(&model, 1280, 800, 2.0);
        assert_eq!(regions.panes.len(), 1);
        assert_eq!(regions.panes[0].0, "tab-2");

        model.tabs = (0..38)
            .map(|i| item(i, &format!("Page number {}", i + 1), i == 37))
            .collect();
        model.panel = Some(section(Panel::Later));
        model.status = "This is an offline preview".into();
        ui.update(&model, 624, 381, 1.0);
        assert_eq!(ui.strip_title(), "Page number 38");
        assert_eq!(ui.command(136), Some(Command::Select("tab-0".into())));
        assert_eq!(ui.command(102), Some(Command::Select("tab-36".into())));

        let region = ui.update(&model, 1280, 800, 1.0);
        assert_eq!(region.panes[1].1.right, 960);

        ui.focus_panel();

        assert_eq!(GetFocus(), child(158));
        SendMessageW(child(158), WM_CHAR, 'a' as usize, 1);
        assert_eq!(
            ui.command(158 | ((EN_CHANGE as usize) << 16)),
            Some(Command::Filter("a".into()))
        );
        model.panel.as_mut().unwrap().query = "a".into();
        model.panel.as_mut().unwrap().items.truncate(3);
        ui.update(&model, 1280, 800, 1.0);
        assert_eq!(GetFocus(), child(158));
        assert_eq!(SendMessageW(child(158), EM_GETSEL, 0, 0), 0x10001);
        SendMessageW(child(158), WM_KEYDOWN, VK_DOWN as usize, 1);
        assert_eq!(
            ui.key(child(158), VK_RETURN, 0),
            Some(Command::Activate("r2".into()))
        );
        assert_eq!(
            ui.key(child(163), VK_DELETE, 0),
            Some(Command::Remove("r2".into()))
        );
        assert_eq!(
            ui.command(163 | ((LBN_DBLCLK as usize) << 16)),
            Some(Command::Activate("r2".into()))
        );
        assert_eq!(ui.command(166), Some(Command::Edit("r2".into())));
        assert_eq!(ui.key(child(158), VK_ESCAPE, 0), Some(Command::Dismiss));
        SendMessageW(child(158), WM_KEYDOWN, VK_TAB as usize, 1);
        assert_eq!(GetFocus(), child(163));
        ui.focus_panel();
        assert_eq!(GetFocus(), child(158));
        assert_eq!(ui.command(151), Some(Command::TogglePinned));
        model.panel.as_mut().unwrap().pinned = true;
        let reg = ui.update(&model, 1000, 578, 1.0);
        assert_eq!(reg.panes.len(), 2);
        assert_eq!(reg.panes[1].1.right, 1000);
        assert_eq!(GetFocus(), child(158));
        assert_eq!(ui.command(165), Some(Command::Activate("r2".into())));
        assert_eq!(ui.command(160), Some(Command::Save));
        assert_eq!(ui.command(161), Some(Command::Secondary));
        assert_eq!(ui.command(100), Some(Command::Cancel));
        assert_eq!(
            ui.key(child(153), VK_RIGHT, 0),
            Some(Command::Panel(Panel::Bookmarks))
        );
        assert_eq!(
            ui.key(child(153), VK_LEFT, 0),
            Some(Command::Panel(Panel::Cleanup))
        );
        assert_eq!(ui.key(child(169), VK_LEFT, 0), Some(Command::Pane));
        assert_eq!(ui.key(child(169), VK_RIGHT, 0), None);

        model.panel.as_mut().unwrap().kind = Panel::Bookmarks;
        ui.update(&model, 1000, 578, 1.0);
        assert_eq!(ui.command(160), Some(Command::Bookmark));
        for mode in [
            Panel::Overview,
            Panel::Resources,
            Panel::Palette,
            Panel::Settings,
            Panel::Cleanup,
            Panel::History,
            Panel::Edit,
        ] {
            model.panel = Some(section(mode));
            let section = model.panel.as_mut().unwrap();
            if mode == Panel::Edit {
                section.query = "Updated name".into();
                section.items = vec![row("edit:submit", "Choose a new name for this workspace.")];
            }
            ui.update(&model, 870, 560, 1.25);
            ui.focus_panel();
            assert_eq!(
                GetFocus(),
                child(if mode == Panel::Settings { 163 } else { 158 })
            );
        }
        assert_eq!(
            ui.command(165),
            Some(Command::Activate("edit:submit".into()))
        );
        model.panel = Some(section(Panel::Settings));
        ui.update(&model, 860, 530, 1.25);
        assert_eq!(SendMessageW(child(163), LB_SETCURSEL, 3, 0), 3);
        model.panel.as_mut().unwrap().items[3].label = "Changed".into();
        ui.update(&model, 860, 530, 1.25);
        assert_eq!(ui.command(165), Some(Command::Activate("r3".into())));
        assert_eq!(ui.command(166), None);
        model.panel = None;
        ui.focus_address(Some("https://example.invalid/"));
        assert_eq!(GetFocus(), child(143));
        ui.update(&model, 1280, 800, 1.0);
        assert_eq!(ui.address(), "https://example.invalid/");
        assert_eq!(
            ui.key(child(143), VK_RETURN, 0),
            Some(Command::Location("https://example.invalid/".into()))
        );
        SetFocus(parent);
        ui.update(&model, 1280, 800, 1.0);
        assert_eq!(ui.address(), model.url);
        model.panel = Some(section(Panel::Later));
        model.status = "Loaded".into();
        geometry(&mut ui, parent, model);
        DestroyWindow(parent);
    }
}

unsafe fn geometry(ui: &mut Chrome, parent: HWND, mut model: Model) {
    let child = |id| GetDlgItem(parent, id);
    let mut count = 0;
    for scale in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
        for logical in [624, 640, 679, 680, 729, 730, 850, 1049, 1050, 1280, 4096] {
            let width = (logical as f32 * scale).ceil() as i32;
            let height = (381.0 * scale).ceil() as i32;
            for rail in [false, true] {
                for ratio in [0.1, 0.41, 0.5, 0.88] {
                    model.ratio = ratio;
                    model.minimum_tab_width = [120, 140, 160][(count / 3) % 3];
                    model.panel = rail.then(|| section(Panel::Later));
                    model.tabs.iter_mut().for_each(|tab| tab.active = false);
                    let active = [0, 18, 37][count % 3];
                    model.tabs[active].active = true;
                    let regions = ui.update(&model, width, height, scale);
                    assert_eq!(ui.strip_title(), format!("Page number {}", active + 1));
                    assert_eq!(regions.panes.len(), if logical < 730 { 1 } else { 2 });
                    let end = if rail && logical >= 1050 {
                        width - (320.0 * scale) as i32
                    } else {
                        width
                    };
                    assert_eq!(regions.panes.last().unwrap().1.right, end);
                    if logical >= 730 {
                        let left = regions.panes[0].1;
                        let right = regions.panes[1].1;
                        let line = regions.divider.unwrap();
                        assert_eq!(left.right, line.left);
                        assert_eq!(right.left, line.right);
                        assert!((line.right - line.left - (10.0 * scale) as i32).abs() <= 1);
                        assert!(left.right >= (360.0 * scale) as i32);
                        assert!(right.right - right.left >= (360.0 * scale) as i32);
                    } else {
                        assert_eq!(regions.panes[0].0, "tab-2");
                        assert!(regions.divider.is_none());
                    }
                    for id in 100..=176 {
                        if !visible(child(id)) {
                            continue;
                        }
                        let mut r = RECT::default();
                        GetWindowRect(child(id), &mut r);
                        MapWindowPoints(null_mut(), parent, (&raw mut r).cast(), 2);
                        assert!(r.left>=0 && r.top>=0 && r.right<=width && r.bottom<=height && r.right>r.left && r.bottom>r.top, "control {id} out of bounds at {width} {height} scale {scale}: {} {} {} {}",r.left,r.top,r.right,r.bottom);
                        if id == 163 {
                            let h = SendMessageW(child(id), LB_GETITEMHEIGHT, 0, 0) as i32;
                            assert_eq!((r.bottom - r.top) % h, 0);
                        }
                    }
                    count += 1;
                }
            }
        }
    }

    model.panes.remove(0);
    model.panel = Some(section(Panel::Bookmarks));
    for scale in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
        for logical in [624, 640, 679, 680, 730, 850, 1050, 1280, 4096] {
            let w = (logical as f32 * scale).ceil() as i32;
            let h = (381.0 * scale).ceil() as i32;
            let regions = ui.update(&model, w, h, scale);
            assert_eq!(regions.panes.len(), 1);
            assert_eq!(
                regions.panes[0].1.right,
                w - if logical >= 680 {
                    (320.0 * scale) as i32
                } else {
                    0
                }
            );
            assert!(!visible(child(169)) && !visible(child(170)));
        }
    }
}

unsafe fn open_fixture(name: &[u16]) -> HWND {
    let cls = WNDCLASSW {
        lpszClassName: name.as_ptr(),
        hInstance: GetModuleHandleW(null()),
        lpfnWndProc: Some(proc),
        ..Default::default()
    };
    let _ = RegisterClassW(&cls);
    let hwnd = CreateWindowExW(
        WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
        cls.lpszClassName,
        w!(""),
        WS_POPUP | WS_CLIPCHILDREN,
        -32000,
        -32000,
        1280,
        800,
        null_mut(),
        null_mut(),
        cls.hInstance,
        null(),
    );
    assert!(!hwnd.is_null());
    hwnd
}

#[test]
fn panel_selection_tracks_stable_identity_clears_vanished_and_preserves_search_enter() {
    unsafe {
        let parent = open_fixture(&wide("OdinChromeSelectionFixture"));
        let mut ui = Chrome::new(parent).unwrap();
        let child = |id| GetDlgItem(parent, id);
        let mut model = Model {
            tabs: vec![item(0, "Alpha", true)],
            url: "http://127.0.0.1:8080/page/t01".into(),
            panes: vec![item(0, "Alpha", true)],
            panel: Some(Section {
                kind: Panel::Later,
                query: String::new(),
                items: vec![
                    row("link:a", "Alpha"),
                    row("link:b", "Beta"),
                    row("link:c", "Gamma"),
                ],
                selected: 0,
                pinned: false,
            }),
            ..Default::default()
        };
        ui.update(&model, 1280, 800, 1.0);
        assert_eq!(SendMessageW(child(163), LB_SETCURSEL, 2, 0), 2);
        assert_eq!(ui.command(167), Some(Command::Remove("link:c".into())));

        model.panel.as_mut().unwrap().items = vec![
            row("link:c", "Gamma"),
            row("link:a", "Alpha"),
            row("link:b", "Beta"),
        ];
        ui.update(&model, 1280, 800, 1.0);
        assert_eq!(SendMessageW(child(163), LB_GETCURSEL, 0, 0), 0);
        assert_eq!(ui.command(167), Some(Command::Remove("link:c".into())));

        model.panel.as_mut().unwrap().items = vec![row("link:b", "Beta"), row("link:c", "Gamma")];
        ui.update(&model, 1280, 800, 1.0);
        assert_eq!(SendMessageW(child(163), LB_GETCURSEL, 0, 0), 1);
        assert_eq!(ui.command(167), Some(Command::Remove("link:c".into())));

        model.panel.as_mut().unwrap().items = vec![row("link:a", "Alpha"), row("link:b", "Beta")];
        ui.update(&model, 1280, 800, 1.0);
        assert_eq!(SendMessageW(child(163), LB_GETCURSEL, 0, 0), -1);
        assert_eq!(IsWindowEnabled(child(165)), 0);
        assert_eq!(IsWindowEnabled(child(166)), 0);
        assert_eq!(IsWindowEnabled(child(167)), 0);
        assert_eq!(ui.command(165), None);
        assert_eq!(ui.command(166), None);
        assert_eq!(ui.command(167), None);
        assert_eq!(ui.command(163 | ((LBN_DBLCLK as usize) << 16)), None);
        assert_eq!(ui.key(child(158), VK_RETURN, 0), None);
        assert_eq!(ui.key(child(163), VK_DELETE, 0), None);
        assert_eq!(ui.key(child(163), VK_F2, 0), None);

        model.panel.as_mut().unwrap().items = vec![
            row("link:d", "Delta"),
            row("link:a", "Alpha"),
            row("link:b", "Beta"),
        ];
        ui.update(&model, 1280, 800, 1.0);
        assert_eq!(SendMessageW(child(163), LB_GETCURSEL, 0, 0), -1);
        assert_eq!(IsWindowEnabled(child(167)), 0);
        assert_eq!(ui.command(167), None);

        assert_eq!(SendMessageW(child(163), LB_SETCURSEL, 1, 0), 1);
        assert_eq!(ui.command(163 | ((LBN_SELCHANGE as usize) << 16)), None);
        assert_ne!(IsWindowEnabled(child(165)), 0);
        assert_ne!(IsWindowEnabled(child(166)), 0);
        assert_ne!(IsWindowEnabled(child(167)), 0);
        assert_eq!(ui.command(167), Some(Command::Remove("link:a".into())));

        model.panel.as_mut().unwrap().items = vec![row("link:d", "Delta"), row("link:b", "Beta")];
        ui.update(&model, 1280, 800, 1.0);
        assert_eq!(SendMessageW(child(163), LB_GETCURSEL, 0, 0), -1);

        model.panel.as_mut().unwrap().query = "beta".into();
        model.panel.as_mut().unwrap().selected = 0;
        model.panel.as_mut().unwrap().items = vec![row("link:b", "Beta")];
        ui.update(&model, 1280, 800, 1.0);
        assert_eq!(SendMessageW(child(163), LB_GETCURSEL, 0, 0), 0);
        assert_ne!(IsWindowEnabled(child(165)), 0);
        assert_eq!(
            ui.key(child(158), VK_RETURN, 0),
            Some(Command::Activate("link:b".into()))
        );

        model.panel.as_mut().unwrap().query = String::new();
        model.panel.as_mut().unwrap().items.clear();
        ui.update(&model, 1280, 800, 1.0);
        model.panel.as_mut().unwrap().items = vec![row("link:fresh", "Fresh")];
        ui.update(&model, 1280, 800, 1.0);
        assert_eq!(SendMessageW(child(163), LB_GETCURSEL, 0, 0), 0);
        assert_eq!(ui.command(166), Some(Command::Edit("link:fresh".into())));

        DestroyWindow(parent);
    }
}

#[test]
fn escape_and_altgr_field_input_and_split_status_retry_behave_accurately() {
    unsafe {
        let parent = open_fixture(&wide("OdinChromeParityFixture"));
        let mut ui = Chrome::new(parent).unwrap();
        let child = |id| GetDlgItem(parent, id);
        let mut model = Model {
            tabs: vec![item(0, "Alpha + Beta", true)],
            url: "http://127.0.0.1:8080/page/t19".into(),
            panes: vec![item(0, "Alpha", true), item(1, "Beta", false)],
            ratio: 0.5,
            ..Default::default()
        };
        ui.update(&model, 1280, 800, 1.0);
        SetFocus(parent);
        assert_eq!(ui.key(parent, VK_ESCAPE, 0), None);

        model.has_notice = true;
        model.status = "Saved".into();
        ui.update(&model, 1280, 800, 1.0);
        assert_eq!(ui.key(parent, VK_ESCAPE, 0), Some(Command::Dismiss));

        model.has_notice = false;
        model.status.clear();
        model.panel = Some(Section {
            kind: Panel::Later,
            query: String::new(),
            items: vec![row("link:a", "Alpha")],
            selected: 0,
            pinned: true,
        });
        ui.update(&model, 1280, 800, 1.0);
        SetFocus(parent);
        assert_eq!(ui.key(parent, VK_ESCAPE, 0), None);
        assert_eq!(ui.key(child(158), VK_ESCAPE, 0), Some(Command::Dismiss));

        model.panel.as_mut().unwrap().pinned = false;
        ui.update(&model, 1280, 800, 1.0);
        assert_eq!(ui.key(parent, VK_ESCAPE, 0), Some(Command::Dismiss));

        model.panel = Some(Section {
            kind: Panel::Edit,
            query: "Name".into(),
            items: vec![row("edit:submit", "Prompt")],
            selected: 0,
            pinned: true,
        });
        ui.update(&model, 1280, 800, 1.0);
        assert_eq!(ui.key(parent, VK_ESCAPE, 0), Some(Command::Dismiss));

        model.panel = None;
        model.panes[0].title = "Failed to load".into();
        model.status = "Could not load pane (HTTP 503). Press F5 or click Reload to retry.".into();
        model.status_retry = true;
        let regions = ui.update(&model, 1280, 800, 1.0);
        assert_eq!(regions.panes.len(), 2);
        assert!(visible(child(176)));
        assert_eq!(
            text(child(176)),
            "Could not load pane (HTTP 503). Press F5 or click Reload to retry."
        );
        assert_eq!(text(child(170)), "Beta");
        assert_eq!(ui.command(176), Some(Command::Reload));

        model.panes[0].title = "Atlas notes | t19".into();
        model.status.clear();
        model.status_retry = false;
        ui.update(&model, 1280, 800, 1.0);
        assert!(!visible(child(176)));
        assert_eq!(text(child(176)), "");
        assert_eq!(ui.command(176), None);

        assert!(controls::select_all_key(VK_A, true, false));
        assert!(!controls::select_all_key(VK_A, true, true));
        assert!(!controls::select_all_key(VK_A, false, false));

        ui.focus_address(Some(""));
        SendMessageW(child(143), WM_CHAR, 'ś' as usize, 1);
        SendMessageW(child(143), WM_CHAR, '}' as usize, 1);
        assert_eq!(ui.address(), "ś}");
        assert_eq!(ui.key(child(143), VK_ESCAPE, 0), Some(Command::Dismiss));

        DestroyWindow(parent);
    }
}

#[link(name = "oleaut32")]
extern "system" {
    fn SysFreeString(bstr: *mut u16);
    fn SysStringLen(bstr: *const u16) -> u32;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct TestVariant {
    vt: u16,
    r1: u16,
    r2: u16,
    r3: u16,
    value: i32,
    pad0: i32,
    pad1: usize,
}

#[repr(C)]
struct TestAccessible {
    vtbl: *const TestAccessibleVtbl,
}

#[repr(C)]
struct TestAccessibleVtbl {
    query_interface: *const std::ffi::c_void,
    add_ref: *const std::ffi::c_void,
    release: unsafe extern "system" fn(*mut TestAccessible) -> u32,
    get_type_info_count: *const std::ffi::c_void,
    get_type_info: *const std::ffi::c_void,
    get_ids_of_names: *const std::ffi::c_void,
    invoke: *const std::ffi::c_void,
    get_acc_parent: *const std::ffi::c_void,
    get_acc_child_count: *const std::ffi::c_void,
    get_acc_child: *const std::ffi::c_void,
    get_acc_name: unsafe extern "system" fn(*mut TestAccessible, TestVariant, *mut *mut u16) -> i32,
    get_acc_value:
        unsafe extern "system" fn(*mut TestAccessible, TestVariant, *mut *mut u16) -> i32,
    get_acc_description: *const std::ffi::c_void,
    get_acc_role:
        unsafe extern "system" fn(*mut TestAccessible, TestVariant, *mut TestVariant) -> i32,
    get_acc_state:
        unsafe extern "system" fn(*mut TestAccessible, TestVariant, *mut TestVariant) -> i32,
}

thread_local! {
    static WIN_EVENTS: RefCell<Vec<(u32, isize)>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn record_win_event(
    _hook: windows_sys::Win32::UI::Accessibility::HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if id_object == OBJID_CLIENT && id_child == CHILDID_SELF as i32 {
        WIN_EVENTS.with_borrow_mut(|events| events.push((event, hwnd as isize)));
    }
}

unsafe fn query_acc(hwnd: HWND) -> (String, String, u32, u32) {
    use windows_sys::core::GUID;
    use windows_sys::Win32::UI::Accessibility::AccessibleObjectFromWindow;
    const IID_IACCESSIBLE: GUID = GUID::from_u128(0x618736e0_3c3d_11cf_810c_00aa00389b71);
    let mut raw: *mut std::ffi::c_void = null_mut();
    let hr = AccessibleObjectFromWindow(hwnd, OBJID_CLIENT as u32, &IID_IACCESSIBLE, &mut raw);
    assert!(
        hr >= 0 && !raw.is_null(),
        "AccessibleObjectFromWindow hr={hr:#x}"
    );
    let acc = raw.cast::<TestAccessible>();
    let self_var = TestVariant {
        vt: 3,
        value: CHILDID_SELF as i32,
        ..Default::default()
    };
    let read_bstr = |ptr: *mut u16| -> String {
        if ptr.is_null() {
            return String::new();
        }
        let len = SysStringLen(ptr) as usize;
        let out = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
        SysFreeString(ptr);
        out
    };
    let mut name_ptr = null_mut();
    let _ = ((*(*acc).vtbl).get_acc_name)(acc, self_var, &mut name_ptr);
    let name = read_bstr(name_ptr);
    let mut value_ptr = null_mut();
    let _ = ((*(*acc).vtbl).get_acc_value)(acc, self_var, &mut value_ptr);
    let value = read_bstr(value_ptr);
    let mut role_var = TestVariant::default();
    let _ = ((*(*acc).vtbl).get_acc_role)(acc, self_var, &mut role_var);
    let mut state_var = TestVariant::default();
    let _ = ((*(*acc).vtbl).get_acc_state)(acc, self_var, &mut state_var);
    ((*(*acc).vtbl).release)(acc);
    (name, value, role_var.value as u32, state_var.value as u32)
}

#[test]
fn owner_drawn_tabs_and_status_expose_msaa_state_transition_events_and_menu_anchors() {
    use windows_sys::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
    use windows_sys::Win32::UI::Accessibility::{
        SetWinEventHook, UnhookWinEvent, ROLE_SYSTEM_PAGETAB, ROLE_SYSTEM_STATUSBAR,
    };
    unsafe {
        let parent = open_fixture(&wide("OdinChromeA11yFixture"));
        let hook = SetWinEventHook(
            EVENT_OBJECT_SELECTION,
            EVENT_OBJECT_LIVEREGIONCHANGED,
            null_mut(),
            Some(record_win_event),
            GetCurrentProcessId(),
            GetCurrentThreadId(),
            WINEVENT_OUTOFCONTEXT,
        );
        assert!(!hook.is_null());
        let mut ui = Chrome::new(parent).unwrap();
        let child = |id| GetDlgItem(parent, id);
        let mut model = Model {
            project: "Workspace".into(),
            tabs: vec![
                item(0, "Atlas notes | t01", true),
                item(1, "Field equipment | t04", false),
            ],
            url: "http://127.0.0.1:8080/page/t01".into(),
            panes: vec![item(0, "Atlas notes | t01", true)],
            ..Default::default()
        };
        let (_, changed) = ui.sync(&model, 1280, 800, 1.0);
        assert!(changed);
        assert_eq!(text(child(103)), "Atlas notes | t01");
        assert_eq!(text(child(104)), "Field equipment | t04");

        let (name0, val0, role0, state0) = query_acc(child(103));
        assert_eq!(name0, "Atlas notes | t01");
        assert_eq!(val0, "Selected");
        assert_eq!(role0, ROLE_SYSTEM_PAGETAB);
        assert_ne!(state0 & STATE_SYSTEM_SELECTED, 0);
        assert_ne!(state0 & STATE_SYSTEM_SELECTABLE, 0);

        let (name1, val1, role1, state1) = query_acc(child(104));
        assert_eq!(name1, "Field equipment | t04");
        assert!(val1.is_empty());
        assert_eq!(role1, ROLE_SYSTEM_PAGETAB);
        assert_eq!(state1 & STATE_SYSTEM_SELECTED, 0);
        assert_ne!(state1 & STATE_SYSTEM_SELECTABLE, 0);

        let (_, _, status_role, _) = query_acc(child(176));
        assert_eq!(status_role, ROLE_SYSTEM_STATUSBAR);

        let drain = || {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        };
        drain();
        WIN_EVENTS.with_borrow_mut(Vec::clear);

        let (_, redundant) = ui.sync(&model, 1280, 800, 1.0);
        assert!(!redundant);
        drain();
        assert!(WIN_EVENTS.with_borrow(Vec::is_empty));

        model.tabs[0].active = false;
        model.tabs[1].active = true;
        ui.update(&model, 1280, 800, 1.0);
        drain();
        let tab103 = child(103) as isize;
        let tab104 = child(104) as isize;
        WIN_EVENTS.with_borrow(|events| {
            assert!(events.contains(&(EVENT_OBJECT_SELECTION, tab104)));
            assert!(events.contains(&(EVENT_OBJECT_STATECHANGE, tab103)));
            assert!(events.contains(&(EVENT_OBJECT_STATECHANGE, tab104)));
        });
        let (_, val0_after, _, state0_after) = query_acc(child(103));
        let (_, val1_after, _, state1_after) = query_acc(child(104));
        assert!(val0_after.is_empty());
        assert_eq!(state0_after & STATE_SYSTEM_SELECTED, 0);
        assert_eq!(val1_after, "Selected");
        assert_ne!(state1_after & STATE_SYSTEM_SELECTED, 0);

        WIN_EVENTS.with_borrow_mut(Vec::clear);
        model.status = "Bookmark added.".into();
        ui.update(&model, 1280, 800, 1.0);
        drain();
        assert_eq!(text(child(176)), "Bookmark added.");
        let (status_name, _, _, _) = query_acc(child(176));
        assert_eq!(status_name, "Bookmark added.");
        let status_hwnd = child(176) as isize;
        WIN_EVENTS.with_borrow(|events| {
            assert!(events.contains(&(EVENT_OBJECT_LIVEREGIONCHANGED, status_hwnd)));
            assert!(events.contains(&(EVENT_OBJECT_NAMECHANGE, status_hwnd)));
        });

        WIN_EVENTS.with_borrow_mut(Vec::clear);
        ui.update(&model, 1280, 800, 1.0);
        drain();
        assert!(WIN_EVENTS.with_borrow(Vec::is_empty));

        model.status.clear();
        ui.update(&model, 1280, 800, 1.0);
        drain();
        WIN_EVENTS.with_borrow(|events| {
            assert!(!events.contains(&(EVENT_OBJECT_LIVEREGIONCHANGED, status_hwnd)));
        });

        assert_eq!(
            ui.menu_anchor(&MenuAnchor::Projects),
            Some((child(101), false))
        );
        assert_eq!(ui.menu_anchor(&MenuAnchor::More), Some((child(146), true)));
        assert_eq!(ui.menu_anchor(&MenuAnchor::Split), Some((child(145), true)));
        assert_eq!(
            ui.menu_anchor(&MenuAnchor::Tab("tab-1".into())),
            Some((child(104), false))
        );
        SetFocus(child(104));
        assert_eq!(
            ui.menu_anchor(&MenuAnchor::Context),
            Some((child(104), false))
        );
        SetFocus(parent);
        assert_eq!(
            ui.menu_anchor(&MenuAnchor::Context),
            Some((child(146), true))
        );

        drop(ui);
        UnhookWinEvent(hook);
        DestroyWindow(parent);
    }
}
