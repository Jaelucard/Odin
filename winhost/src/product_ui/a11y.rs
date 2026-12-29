use super::*;
use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows_sys::core::{w, GUID, HRESULT};
use windows_sys::Win32::Foundation::{S_FALSE, S_OK};
use windows_sys::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows_sys::Win32::UI::Accessibility::{
    CLSID_AccPropServices, LiveSetting_Property_GUID, NotifyWinEvent, Polite, PROPID_ACC_ROLE,
    PROPID_ACC_STATE, PROPID_ACC_VALUE, ROLE_SYSTEM_PAGETAB, ROLE_SYSTEM_STATUSBAR,
};

const IID_IACC_PROP_SERVICES: GUID = GUID::from_u128(0x6e26e776_04f0_495d_80e4_3330352e3169);
const STATE_SYSTEM_UNAVAILABLE: u32 = 0x0000_0001;
const STATE_SYSTEM_FOCUSABLE: u32 = 0x0010_0000;
const VT_I4: u16 = 3;

#[repr(C)]
#[derive(Clone, Copy)]
struct VariantI4 {
    vt: u16,
    r1: u16,
    r2: u16,
    r3: u16,
    value: i32,
    pad0: i32,
    pad1: usize,
}

impl VariantI4 {
    fn new(value: i32) -> Self {
        Self {
            vt: VT_I4,
            r1: 0,
            r2: 0,
            r3: 0,
            value,
            pad0: 0,
            pad1: 0,
        }
    }
}

#[repr(C)]
struct AccPropServices {
    vtbl: *const AccPropServicesVtbl,
}

#[repr(C)]
struct AccPropServicesVtbl {
    query_interface: *const c_void,
    add_ref: *const c_void,
    release: unsafe extern "system" fn(*mut AccPropServices) -> u32,
    set_prop_value: *const c_void,
    set_prop_server: *const c_void,
    clear_props: *const c_void,
    set_hwnd_prop:
        unsafe extern "system" fn(*mut AccPropServices, HWND, u32, u32, GUID, VariantI4) -> HRESULT,
    set_hwnd_prop_str: unsafe extern "system" fn(
        *mut AccPropServices,
        HWND,
        u32,
        u32,
        GUID,
        *const u16,
    ) -> HRESULT,
    set_hwnd_prop_server: *const c_void,
    clear_hwnd_props: unsafe extern "system" fn(
        *mut AccPropServices,
        HWND,
        u32,
        u32,
        *const GUID,
        i32,
    ) -> HRESULT,
}

struct AccState {
    refs: usize,
    com_owned: bool,
    svc: *mut AccPropServices,
}

impl AccState {
    const fn new() -> Self {
        Self {
            refs: 0,
            com_owned: false,
            svc: null_mut(),
        }
    }
}

thread_local! {
    static ACC: RefCell<AccState> = const { RefCell::new(AccState::new()) };
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ControlKind {
    Tab,
    RailTab,
    PaneHeader,
    Toggle,
    Status,
    Other,
}

pub(super) fn kind(id: usize) -> ControlKind {
    match id {
        FIRST_TAB..=LAST_TAB => ControlKind::Tab,
        LATER..=CLEANUP => ControlKind::RailTab,
        LEFT | RIGHT => ControlKind::PaneHeader,
        LIBRARY | OVERVIEW | BOOKMARK | SPLIT | PIN => ControlKind::Toggle,
        STATUS => ControlKind::Status,
        _ => ControlKind::Other,
    }
}

pub(super) fn attach() {
    ACC.with_borrow_mut(|state| {
        state.refs += 1;
        if state.refs > 1 {
            return;
        }
        unsafe {
            let init = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
            state.com_owned = init == S_OK || init == S_FALSE;
            let mut raw = null_mut();
            let hr = CoCreateInstance(
                &CLSID_AccPropServices,
                null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_IACC_PROP_SERVICES,
                &mut raw,
            );
            if hr >= 0 && !raw.is_null() {
                state.svc = raw.cast::<AccPropServices>();
            }
        }
    });
}

pub(super) fn detach() {
    ACC.with_borrow_mut(|state| {
        if state.refs == 0 {
            return;
        }
        state.refs -= 1;
        if state.refs > 0 {
            return;
        }
        unsafe {
            if !state.svc.is_null() {
                ((*(*state.svc).vtbl).release)(state.svc);
                state.svc = null_mut();
            }
            if state.com_owned {
                CoUninitialize();
                state.com_owned = false;
            }
        }
    });
}

fn with_service(f: impl FnOnce(*mut AccPropServices)) {
    ACC.with_borrow(|state| {
        if !state.svc.is_null() {
            f(state.svc);
        }
    });
}

fn set_i4(hwnd: HWND, prop: GUID, value: i32) {
    with_service(|svc| unsafe {
        let _ = ((*(*svc).vtbl).set_hwnd_prop)(
            svc,
            hwnd,
            OBJID_CLIENT as u32,
            CHILDID_SELF,
            prop,
            VariantI4::new(value),
        );
    });
}

fn set_str(hwnd: HWND, prop: GUID, value: *const u16) {
    with_service(|svc| unsafe {
        let _ = ((*(*svc).vtbl).set_hwnd_prop_str)(
            svc,
            hwnd,
            OBJID_CLIENT as u32,
            CHILDID_SELF,
            prop,
            value,
        );
    });
}

fn clear_props(hwnd: HWND, props: &[GUID]) {
    with_service(|svc| unsafe {
        let _ = ((*(*svc).vtbl).clear_hwnd_props)(
            svc,
            hwnd,
            OBJID_CLIENT as u32,
            CHILDID_SELF,
            props.as_ptr(),
            props.len() as i32,
        );
    });
}

pub(super) fn init_control(hwnd: HWND, id: usize) {
    match kind(id) {
        ControlKind::Tab | ControlKind::RailTab => {
            set_i4(hwnd, PROPID_ACC_ROLE, ROLE_SYSTEM_PAGETAB as i32);
        }
        ControlKind::Status => {
            set_i4(hwnd, PROPID_ACC_ROLE, ROLE_SYSTEM_STATUSBAR as i32);
            set_i4(hwnd, LiveSetting_Property_GUID, Polite);
        }
        _ => {}
    }
}

pub(super) fn sync_state(hwnd: HWND, id: usize, flags: isize, focused: bool) {
    let active = flags & ACTIVE != 0;
    let disabled = flags & DISABLED != 0;
    let base = if disabled {
        STATE_SYSTEM_UNAVAILABLE
    } else {
        STATE_SYSTEM_FOCUSABLE
    } | if focused { STATE_SYSTEM_FOCUSED } else { 0 };
    match kind(id) {
        ControlKind::Tab | ControlKind::RailTab | ControlKind::PaneHeader => {
            let state =
                base | STATE_SYSTEM_SELECTABLE | if active { STATE_SYSTEM_SELECTED } else { 0 };
            set_i4(hwnd, PROPID_ACC_STATE, state as i32);
            if active {
                set_str(hwnd, PROPID_ACC_VALUE, w!("Selected"));
            } else {
                clear_props(hwnd, &[PROPID_ACC_VALUE]);
            }
        }
        ControlKind::Toggle => {
            let state = base | if active { STATE_SYSTEM_CHECKED } else { 0 };
            set_i4(hwnd, PROPID_ACC_STATE, state as i32);
        }
        _ => {}
    }
}

pub(super) fn clear_control(hwnd: HWND) {
    clear_props(
        hwnd,
        &[
            PROPID_ACC_ROLE,
            PROPID_ACC_STATE,
            PROPID_ACC_VALUE,
            LiveSetting_Property_GUID,
        ],
    );
}

pub(super) fn notify_selection(hwnd: HWND) {
    unsafe {
        NotifyWinEvent(
            EVENT_OBJECT_SELECTION,
            hwnd,
            OBJID_CLIENT,
            CHILDID_SELF as i32,
        );
    }
}

pub(super) fn notify_state_change(hwnd: HWND) {
    unsafe {
        NotifyWinEvent(
            EVENT_OBJECT_STATECHANGE,
            hwnd,
            OBJID_CLIENT,
            CHILDID_SELF as i32,
        );
    }
}

pub(super) fn notify_name_change(hwnd: HWND) {
    unsafe {
        NotifyWinEvent(
            EVENT_OBJECT_NAMECHANGE,
            hwnd,
            OBJID_CLIENT,
            CHILDID_SELF as i32,
        );
    }
}

pub(super) fn notify_status(hwnd: HWND) {
    unsafe {
        NotifyWinEvent(
            EVENT_OBJECT_NAMECHANGE,
            hwnd,
            OBJID_CLIENT,
            CHILDID_SELF as i32,
        );
        NotifyWinEvent(
            EVENT_OBJECT_LIVEREGIONCHANGED,
            hwnd,
            OBJID_CLIENT,
            CHILDID_SELF as i32,
        );
    }
}
