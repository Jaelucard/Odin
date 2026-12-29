#![cfg_attr(not(test), windows_subsystem = "windows")]

mod bitmap;
mod cli;
mod control;
mod engine_ffi;
mod library;
pub mod managed;
mod pressure;
mod product;
mod product_ui;
mod recovery_ffi;
mod runtime;
mod toolbar;
mod window;

#[no_mangle]
pub static mut NvOptimusEnablement: i32 = 1;

#[no_mangle]
pub static mut AmdPowerXpressRequestHighPerformance: i32 = 1;

fn report_error(message: &str) {
    use windows_sys::Win32::Foundation::{GetHandleInformation, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Console::{
        AttachConsole, GetConsoleWindow, GetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE,
    };
    let bench = std::env::args_os().any(|arg| arg == "--bench" || arg == "--workflow-origin");
    let stderr = unsafe { GetStdHandle(STD_ERROR_HANDLE) };
    let mut flags = 0;
    let has_stderr = !stderr.is_null()
        && stderr != INVALID_HANDLE_VALUE
        && unsafe { GetHandleInformation(stderr, &mut flags) } != 0;
    let has_console = !unsafe { GetConsoleWindow() }.is_null()
        || (!has_stderr && !bench && unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } != 0);
    eprintln!("Odin: {message}");
    if !bench && !has_stderr && !has_console {
        window::alert_error(message);
    }
}

fn main() {
    if let Err(message) = runtime::run() {
        report_error(&message);
        std::process::exit(1);
    }
}

#[test]
fn surfman_can_update_both_gpu_exports_when_it_opens_a_device() {
    use windows_sys::Win32::System::Memory::{
        VirtualQuery, MEMORY_BASIC_INFORMATION, PAGE_READWRITE, PAGE_WRITECOPY,
    };
    for hint in [
        std::ptr::addr_of!(NvOptimusEnablement),
        std::ptr::addr_of!(AmdPowerXpressRequestHighPerformance),
    ] {
        let mut mapping = MEMORY_BASIC_INFORMATION::default();
        let size = std::mem::size_of_val(&mapping);
        assert_eq!(
            unsafe { VirtualQuery(hint.cast(), &mut mapping, size) },
            size
        );
        assert!(matches!(mapping.Protect, PAGE_READWRITE | PAGE_WRITECOPY));
    }
}
