use libloading::os::windows::{
    Library, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
};
use std::cell::Cell;
use std::ffi::{c_char, c_void, CStr, CString};
use std::mem::MaybeUninit;
use std::path::Path;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Pointer {
    pub action: i32,
    pub x: f32,
    pub y: f32,
    pub button: u16,
    pub dx: f64,
    pub dy: f64,
    pub modifiers: u32,
}

pub struct Frame<'a> {
    raw: RawFrame,
    len: usize,
    api: &'a Api,
}

impl Frame<'_> {
    pub fn pixels(&self) -> (u32, u32, &[u8]) {
        let rgba = unsafe { std::slice::from_raw_parts(self.raw.bytes, self.len) };
        (self.raw.width, self.raw.height, rgba)
    }
}

impl Drop for Frame<'_> {
    fn drop(&mut self) {
        unsafe { (self.api.free_pixels)(self.raw.bytes, self.len) };
    }
}

pub enum Signal {
    Updated,
    Loaded,
    Failed(String),
    Script(u64, Result<String, String>),
}

pub struct Message {
    pub generation: u64,
    pub url: Option<String>,
    pub title: Option<String>,
    pub signal: Signal,
}

#[repr(C)]
struct RawEvent {
    generation: u64,
    request: u64,
    kind: i32,
    url: *const c_char,
    title: *const c_char,
    detail: *const c_char,
}

#[repr(C)]
struct RawFrame {
    bytes: *const u8,
    width: u32,
    height: u32,
}

pub fn load_dll(path: &Path) -> Result<Library, String> {
    if !path.is_absolute() {
        return Err("Library path must be absolute".into());
    }
    let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS;
    unsafe { Library::load_with_flags(path, flags) }
        .map_err(|error| format!("Could not load {}: {error}", path.display()))
}

macro_rules! engine_api {
    ($($name:ident($($arg:ty),*) $(-> $ret:ty)?;)+) => {
        struct Api {
            $($name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)+
        }
        impl Api {
            fn load(library: &Library) -> Result<Self, String> {
                Ok(Self {
                    $($name: *unsafe { library.get(concat!("odin_", stringify!($name)).as_bytes()) }
                        .map_err(|e| format!("Missing odin_{}: {e}", stringify!($name)))?,)+
                })
            }
        }
    };
}

type Handle = *mut c_void;
type Borrowed = *const c_void;
type Text = *const c_char;

engine_api! {
    last_error() -> Text;
    create(extern "C" fn()) -> Handle;
    pump(Borrowed) -> bool;
    destroy(Handle);
    open(Borrowed, u64, Text, bool, u32, u32, f32) -> Handle;
    close(Handle);
    navigate(Borrowed, u64, i32, Text) -> bool;
    display(Handle, bool, bool) -> bool;
    resize(Borrowed, u32, u32, f32) -> bool;
    animating(Borrowed) -> bool;
    ready(Borrowed) -> bool;
    interactive(Borrowed) -> bool;
    recheck_pending(Borrowed) -> bool;
    has_edits(Borrowed) -> bool;
    script_errors(Borrowed) -> u32;
    can_unload(Borrowed) -> bool;
    restartable(Borrowed, Text) -> bool;
    read_identity(Borrowed, Text) -> u64;
    poll(Handle, *mut RawEvent) -> bool;
    evaluate(Borrowed, u64, Text) -> bool;
    frame(Borrowed, *mut RawFrame) -> bool;
    free_pixels(*const u8, usize);
    pointer(Borrowed, i32, f32, f32, u16, f64, f64, u32) -> bool;
    key(Borrowed, bool, Text, Text, u32, bool) -> bool;
}

fn text(value: &str) -> Result<CString, String> {
    CString::new(value).map_err(|_| "Unexpected NUL in engine argument".into())
}

unsafe fn copy_text(raw: Text) -> Option<String> {
    (!raw.is_null()).then(|| {
        unsafe { CStr::from_ptr(raw) }
            .to_string_lossy()
            .into_owned()
    })
}

impl Api {
    fn error(&self) -> String {
        unsafe { copy_text((self.last_error)()) }
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Servo operation failed".into())
    }

    fn check(&self, ok: bool) -> Result<(), String> {
        ok.then_some(()).ok_or_else(|| self.error())
    }
}

pub struct Engine {
    api: Api,
    raw: NonNull<c_void>,
    next_surface: Cell<u64>,
}

impl Engine {
    pub fn new(path: &Path, wake: extern "C" fn()) -> Result<Rc<Self>, String> {
        static SERVO: OnceLock<Library> = OnceLock::new();
        let library = load_dll(path)?;
        let api = Api::load(&library)?;
        SERVO
            .set(library)
            .map_err(|_| "Only one Servo instance per process is supported")?;
        let raw = NonNull::new(unsafe { (api.create)(wake) }).ok_or_else(|| api.error())?;
        Ok(Rc::new(Self {
            raw,
            api,
            next_surface: Cell::new(0),
        }))
    }

    pub fn pump(&self) -> Result<(), String> {
        self.api
            .check(unsafe { (self.api.pump)(self.raw.as_ptr()) })
    }

    pub fn open(
        self: &Rc<Self>,
        generation: u64,
        url: &str,
        restoring: bool,
        viewport: Viewport,
    ) -> Result<Page, String> {
        let surface = self
            .next_surface
            .get()
            .checked_add(1)
            .ok_or("Surface counter exhausted")?;
        let url = text(url)?;
        let raw = NonNull::new(unsafe {
            (self.api.open)(
                self.raw.as_ptr(),
                generation,
                url.as_ptr(),
                restoring,
                viewport.width,
                viewport.height,
                viewport.scale,
            )
        })
        .ok_or_else(|| self.api.error())?;
        self.next_surface.set(surface);
        Ok(Page {
            raw,
            engine: Rc::clone(self),
            viewport,
            surface,
        })
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        unsafe { (self.api.destroy)(self.raw.as_ptr()) }
    }
}

pub struct Page {
    raw: NonNull<c_void>,
    engine: Rc<Engine>,
    viewport: Viewport,
    surface: u64,
}

impl Drop for Page {
    fn drop(&mut self) {
        unsafe { (self.engine.api.close)(self.raw.as_ptr()) }
    }
}

impl Page {
    pub fn navigate(&mut self, generation: u64, action: i32, url: &str) -> Result<(), String> {
        let url = text(url)?;
        let api = &self.engine.api;
        api.check(unsafe { (api.navigate)(self.raw.as_ptr(), generation, action, url.as_ptr()) })
    }

    pub fn display(&mut self, visible: bool, focused: bool) -> Result<(), String> {
        let api = &self.engine.api;
        api.check(unsafe { (api.display)(self.raw.as_ptr(), visible, focused) })
    }

    pub fn resize(&mut self, viewport: Viewport) -> Result<(), String> {
        if self.viewport != viewport {
            let api = &self.engine.api;
            api.check(unsafe {
                (api.resize)(
                    self.raw.as_ptr(),
                    viewport.width,
                    viewport.height,
                    viewport.scale,
                )
            })?;
            self.viewport = viewport;
        }
        Ok(())
    }

    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    pub fn surface(&self) -> u64 {
        self.surface
    }

    pub fn active(&self) -> bool {
        unsafe {
            (self.engine.api.animating)(self.raw.as_ptr())
                || (self.engine.api.recheck_pending)(self.raw.as_ptr())
        }
    }

    pub fn ready(&self) -> bool {
        unsafe { (self.engine.api.ready)(self.raw.as_ptr()) }
    }

    pub fn interactive(&self) -> bool {
        unsafe { (self.engine.api.interactive)(self.raw.as_ptr()) }
    }

    pub fn edited(&self) -> bool {
        unsafe { (self.engine.api.has_edits)(self.raw.as_ptr()) }
    }

    pub fn script_errors(&self) -> u32 {
        unsafe { (self.engine.api.script_errors)(self.raw.as_ptr()) }
    }

    pub fn can_unload(&self) -> bool {
        unsafe { (self.engine.api.can_unload)(self.raw.as_ptr()) }
    }

    pub fn restartable(&self, url: &str) -> bool {
        text(url)
            .is_ok_and(|s| unsafe { (self.engine.api.restartable)(self.raw.as_ptr(), s.as_ptr()) })
    }

    pub fn read_identity(&self, url: &str) -> Option<String> {
        let url = CString::new(url).ok()?;
        let value = unsafe { (self.engine.api.read_identity)(self.raw.as_ptr(), url.as_ptr()) };
        (value != 0).then(|| format!("{value:016x}"))
    }

    pub fn poll(&mut self) -> Result<Option<Message>, String> {
        let mut raw = MaybeUninit::<RawEvent>::uninit();
        if !unsafe { (self.engine.api.poll)(self.raw.as_ptr(), raw.as_mut_ptr()) } {
            return Ok(None);
        }
        let raw = unsafe { raw.assume_init() };
        let detail = unsafe { copy_text(raw.detail) };
        let signal = match raw.kind {
            1 => Signal::Updated,
            2 => Signal::Loaded,
            3 => Signal::Failed(detail.unwrap_or_else(|| "Navigation failed".into())),
            4 => Signal::Script(
                raw.request,
                detail.ok_or_else(|| "Missing JavaScript result".into()),
            ),
            5 => Signal::Script(
                raw.request,
                Err(detail.unwrap_or_else(|| "JavaScript failed".into())),
            ),
            _ => return Err("Unknown engine event".into()),
        };
        Ok(Some(Message {
            generation: raw.generation,
            url: unsafe { copy_text(raw.url) },
            title: unsafe { copy_text(raw.title) },
            signal,
        }))
    }

    pub fn evaluate(&mut self, request: u64, script: &str) -> Result<(), String> {
        let script = text(script)?;
        let api = &self.engine.api;
        api.check(unsafe { (api.evaluate)(self.raw.as_ptr(), request, script.as_ptr()) })
    }

    pub fn frame(&mut self) -> Result<Option<Frame<'_>>, String> {
        let api = &self.engine.api;
        let mut raw = MaybeUninit::<RawFrame>::uninit();
        if !unsafe { (api.frame)(self.raw.as_ptr(), raw.as_mut_ptr()) } {
            return Ok(None);
        }
        let raw = unsafe { raw.assume_init() };
        let len = (raw.width as usize)
            .checked_mul(raw.height as usize)
            .and_then(|n| n.checked_mul(4))
            .filter(|n| *n > 0 && *n <= isize::MAX as usize && !raw.bytes.is_null())
            .ok_or("Invalid engine frame")?;
        Ok(Some(Frame { raw, len, api }))
    }

    pub fn pointer(&mut self, pointer: Pointer) -> Result<(), String> {
        let api = &self.engine.api;
        api.check(unsafe {
            (api.pointer)(
                self.raw.as_ptr(),
                pointer.action,
                pointer.x,
                pointer.y,
                pointer.button,
                pointer.dx,
                pointer.dy,
                pointer.modifiers,
            )
        })
    }

    pub fn key(
        &mut self,
        down: bool,
        key: &str,
        code: &str,
        modifiers: u32,
        repeat: bool,
    ) -> Result<(), String> {
        let key = text(key)?;
        let code = text(code)?;
        let api = &self.engine.api;
        api.check(unsafe {
            (api.key)(
                self.raw.as_ptr(),
                down,
                key.as_ptr(),
                code.as_ptr(),
                modifiers,
                repeat,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_abi_layout() {
        assert_eq!(std::mem::size_of::<RawEvent>(), 48);
        assert_eq!(std::mem::offset_of!(RawEvent, url), 24);
        assert_eq!(std::mem::size_of::<RawFrame>(), 16);
        assert_eq!(std::mem::offset_of!(RawFrame, width), 8);
    }

    #[test]
    fn refuse_embedded_nul_and_relative_libraries() {
        assert!(text("url\0suffix").is_err());
        assert!(load_dll(Path::new("odin_engine.dll")).is_err());
    }
}
