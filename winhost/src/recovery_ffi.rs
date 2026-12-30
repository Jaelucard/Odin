use crate::engine_ffi::load_dll;
use libloading::os::windows::Library;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::ffi::{c_char, CStr, CString};
use std::marker::PhantomData;
use std::path::Path;
use std::rc::Rc;

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
pub struct Key {
    pub profile: String,
    pub tab: String,
}

impl Key {
    pub fn test(id: &str) -> Self {
        Self {
            profile: "test".into(),
            tab: id.to_owned(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
pub struct Command {
    pub kind: String,
    pub key: Key,
    pub generation: u64,
    pub url: Option<String>,
}

impl Command {
    pub fn restore(id: &str, generation: u64, url: &str) -> Self {
        Self {
            kind: "restore".into(),
            key: Key::test(id),
            generation,
            url: Some(url.to_owned()),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Keep {
    #[default]
    Automatic,
    #[serde(rename = "keepLoaded")]
    Loaded,
    #[serde(rename = "keepRunning")]
    Running,
}

impl Keep {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "automatic" => Ok(Self::Automatic),
            "keep_loaded" => Ok(Self::Loaded),
            "keep_running" => Ok(Self::Running),
            _ => Err("Invalid Keep option".into()),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::Loaded => "keep_loaded",
            Self::Running => "keep_running",
        }
    }
}

#[derive(Deserialize)]
pub struct Record {
    pub key: Key,
    pub generation: u64,
    pub url: String,
    pub title: String,
    #[serde(rename = "readIdentity")]
    pub read_identity: Option<String>,
}

#[derive(Deserialize)]
pub struct StoredPage {
    pub record: Record,
    pub navigation: String,
    pub keep: Option<Keep>,
    pub pinned: bool,
}

#[derive(Deserialize)]
pub struct Session {
    pub pages: Vec<StoredPage>,
    pub selected: Option<Key>,
}

#[derive(Deserialize)]
pub struct Restart {
    pub session: Session,
    pub starts: Vec<Command>,
    pub workspace: Option<odin_shell::Desktop>,
}

struct Api {
    call: unsafe extern "C" fn(*const c_char) -> *mut c_char,
    free: unsafe extern "C" fn(*mut c_char),
    _library: Library,
    _thread: PhantomData<Rc<()>>,
}

impl Api {
    fn request(&self, params: Value) -> Result<Value, String> {
        let input = CString::new(params.to_string()).map_err(|e| e.to_string())?;
        let raw = unsafe { (self.call)(input.as_ptr()) };
        if raw.is_null() {
            return Err("Recovery store unavailable".into());
        }
        let reply = serde_json::from_slice::<Value>(unsafe { CStr::from_ptr(raw) }.to_bytes());
        unsafe { (self.free)(raw) };
        let mut reply = reply.map_err(|e| format!("Invalid recovery reply: {e}"))?;
        if let Some(error) = reply.get("error").and_then(Value::as_str) {
            return Err(error.to_owned());
        }
        reply
            .get_mut("value")
            .map(Value::take)
            .ok_or_else(|| "Missing recovery value".into())
    }
}

pub struct Store(Api);

impl Store {
    pub fn new(path: &Path, root: &Path, automatic: bool) -> Result<Self, String> {
        let root = root.to_str().ok_or("Invalid recovery path")?;
        let library = load_dll(path)?;
        let api = Api {
            call: *unsafe { library.get(b"odin_recovery_call") }.map_err(|e| e.to_string())?,
            free: *unsafe { library.get(b"odin_recovery_free") }.map_err(|e| e.to_string())?,
            _library: library,
            _thread: PhantomData,
        };
        if api.request(json!({"op":"start","root":root,"enabled":automatic}))? != true {
            return Err("Could not start recovery".into());
        }
        Ok(Self(api))
    }

    pub fn pressure(&self, level: &str, tabs: &[Value]) -> Result<Option<Command>, String> {
        let value = self
            .0
            .request(json!({"op":"pressure","pressure":level,"tabs":tabs}))?;
        serde_json::from_value(value).map_err(|e| format!("Invalid pressure reply: {e}"))
    }

    pub fn authorize(&self, command: &Command) -> Result<(), String> {
        let saved = self.0.request(json!({"op":"restore","command":command}))?;
        let reserved: Command = serde_json::from_value(saved).map_err(|e| e.to_string())?;
        if &reserved != command {
            return Err("Restore mismatch".into());
        }
        Ok(())
    }

    pub fn checkpoint(
        &self,
        tabs: &[Value],
        selected: Option<Key>,
        workspace: &odin_shell::Desktop,
    ) -> Result<(), String> {
        if self.0.request(
            json!({"op":"checkpointTabs","tabs":tabs,"selected":selected,"workspace":workspace}),
        )? != true
        {
            return Err("Session save failed".into());
        }
        Ok(())
    }

    pub fn restart(&self) -> Result<Restart, String> {
        let value = self.0.request(json!({"op":"restart"}))?;
        serde_json::from_value(value).map_err(|e| format!("Invalid restart plan: {e}"))
    }

    pub fn releases(&self) -> Result<Vec<Record>, String> {
        let value = self.0.request(json!({"op":"releases"}))?;
        serde_json::from_value(value).map_err(|e| e.to_string())
    }

    pub fn activate(&self, expected: &Command, background: bool) -> Result<(), String> {
        let value = self.0.request(json!({
            "op":"activate","key":expected.key,"generation":expected.generation,"background":background
        }))?;
        let reserved: Command = serde_json::from_value(value).map_err(|e| e.to_string())?;
        if &reserved != expected {
            return Err("The saved session changed".into());
        }
        Ok(())
    }

    pub fn confirm(
        &self,
        command: &Command,
        url: &str,
        identity: Option<String>,
    ) -> Result<(), String> {
        let value = self.0.request(json!({
            "op":"confirm","confirmed":true,"readIdentity":identity,
            "event":{"command":command,"outcome":"succeeded","url":url}
        }))?;
        if value != "consumed" {
            return Err("Recovery entry retained".into());
        }
        Ok(())
    }

    pub fn cancel(&self, id: &str) -> Result<(), String> {
        self.0
            .request(json!({"op":"cancel","key":Key::test(id)}))
            .map(|_| ())
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = self.0.request(json!({"op":"stop"}));
    }
}
