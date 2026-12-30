//! Main-thread Servo handles for the AppKit adapter. See include/odin_engine.h
//! for the ownership contract. No borrowed callback state crosses threads.

mod input;
mod navigation;
mod page;

use std::cell::{Cell, RefCell};
use std::ffi::{c_char, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use servo::{EventLoopWaker, Opts, Servo, ServoBuilder, ServoDelegate, ServoError};

thread_local! {
    static ERROR: RefCell<CString> = RefCell::new(CString::default());
}

fn string(value: &str) -> CString {
    CString::new(value.replace('\0', "�")).expect("NUL replaced")
}

// Contain Rust unwinding at the C boundary. Raw pointers are borrowed live
// handles from the caller, never obtained from page content.
fn guard<T: Default>(call: impl FnOnce() -> Result<T, String>) -> T {
    match catch_unwind(AssertUnwindSafe(call)) {
        Ok(Ok(value)) => value,
        result => {
            let message = match result {
                Ok(Err(error)) => error,
                _ => "Servo panicked. Restart the test process.".to_owned(),
            };
            ERROR.with(|last| last.replace(string(&message)));
            T::default()
        }
    }
}

unsafe fn text<'a>(ptr: *const c_char) -> Result<&'a str, String> {
    if ptr.is_null() {
        return Err("Missing string".into());
    }
    CStr::from_ptr(ptr)
        .to_str()
        .map_err(|_| "Invalid UTF-8".into())
}

#[no_mangle]
extern "C" fn odin_last_error() -> *const c_char {
    ERROR.with(|last| last.borrow().as_ptr())
}

#[derive(Clone)]
struct Wake {
    queued: Arc<AtomicBool>,
    notify: extern "C" fn(),
}

impl EventLoopWaker for Wake {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        if !self.queued.swap(true, Ordering::AcqRel) {
            (self.notify)();
        }
    }
}

#[derive(Default)]
struct Backend {
    disconnected: Cell<bool>,
}

impl ServoDelegate for Backend {
    fn notify_error(&self, error: ServoError) {
        if matches!(error, ServoError::LostConnectionWithBackend) {
            self.disconnected.set(true);
        }
    }
}

struct OdinEngine {
    servo: Servo,
    wake: Wake,
    backend: Rc<Backend>,
    #[cfg(feature = "shared-paint")]
    context: RefCell<std::rc::Weak<servo::SoftwareRenderingContext>>,
}

#[no_mangle]
extern "C" fn odin_create(notify: extern "C" fn()) -> *mut OdinEngine {
    // Servo installs process-wide options and namespaces just once.
    static CREATED: AtomicBool = AtomicBool::new(false);
    guard(|| {
        if CREATED.swap(true, Ordering::AcqRel) {
            return Err("Only one Servo instance per process is supported".into());
        }
        rustls::crypto::aws_lc_rs::default_provider()
            .install_default()
            .map_err(|_| "TLS provider was already initialized")?;
        #[cfg(all(windows, feature = "media"))]
        gstreamer::init().map_err(|error| format!("GStreamer initialization failed: {error}"))?;
        let wake = Wake {
            queued: Arc::default(),
            notify,
        };
        let servo = ServoBuilder::default()
            .preferences(servo::Preferences {
                dom_intersection_observer_enabled: true,
                ..servo::Preferences::default()
            })
            .opts(Opts {
                // Report a failed content pipeline through notify_crashed so
                // that the test session can offer a retry.
                hard_fail: false,
                config_dir: None,
                temporary_storage: true,
                ..Opts::default()
            })
            .event_loop_waker(wake.clone_box())
            .build();
        let backend = Rc::new(Backend::default());
        servo.set_delegate(backend.clone());
        Ok(Box::into_raw(Box::new(OdinEngine {
            servo,
            wake,
            backend,
            #[cfg(feature = "shared-paint")]
            context: RefCell::default(),
        })))
    })
}

#[no_mangle]
unsafe extern "C" fn odin_pump(engine: *const OdinEngine) -> bool {
    guard(|| {
        let engine = &*engine;
        engine.wake.queued.store(false, Ordering::Release);
        engine.servo.spin_event_loop();
        if engine.backend.disconnected.get() {
            return Err("Servo lost its backend. Restart the test process.".into());
        }
        Ok(true)
    })
}

#[no_mangle]
unsafe extern "C" fn odin_destroy(engine: *mut OdinEngine) {
    guard(|| {
        drop(Box::from_raw(engine));
        Ok(())
    });
}
