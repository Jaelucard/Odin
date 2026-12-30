use crate::cli::Options;
use crate::managed::{Event, Managed, Pointer};
use crate::runtime::{close_tab, focus_tab, resize_active, type_text, REVISION};
use crate::window::{error, wake, Window};
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs::File;
use std::io::{BufRead, Read, Write};
use std::os::windows::io::FromRawHandle;
use std::path::Path;
use std::ptr::null_mut;
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use windows_sys::Win32::Foundation::{
    DuplicateHandle, DUPLICATE_SAME_ACCESS, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::System::Console::{
    GetStdHandle, SetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const MAX_LINE: usize = 1_048_576;

extern "C" {
    fn _dup2(from: i32, to: i32) -> i32;
}

fn output() -> Result<File, String> {
    unsafe {
        let stdout = GetStdHandle(STD_OUTPUT_HANDLE);
        let stderr = GetStdHandle(STD_ERROR_HANDLE);
        let process = GetCurrentProcess();
        let mut copy = null_mut();
        if stderr.is_null()
            || stderr == INVALID_HANDLE_VALUE
            || DuplicateHandle(
                process,
                stdout,
                process,
                &mut copy,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            ) == 0
        {
            return Err(error());
        }
        let file = File::from_raw_handle(copy);
        if _dup2(2, 1) != 0 || SetStdHandle(STD_OUTPUT_HANDLE, stderr) == 0 {
            return Err("Could not isolate the control channel".into());
        }
        Ok(file)
    }
}

#[derive(Deserialize)]
struct Request {
    seq: u64,
    op: String,
    id: Option<String>,
    url: Option<String>,
    role: Option<String>,
    protection: Option<Vec<String>>,
    reload_safe: Option<bool>,
    level: Option<String>,
    x: Option<f32>,
    y: Option<f32>,
    dy: Option<f64>,
    width: Option<u32>,
    height: Option<u32>,
    text: Option<String>,
    script: Option<String>,
}

fn decode(line: &[u8], last: u64) -> Result<Request, (u64, String)> {
    if line.len() > MAX_LINE + 1 || !line.ends_with(b"\n") {
        return Err((0, "Invalid or oversized request".into()));
    }
    let request: Request = serde_json::from_slice(line).map_err(|e| (0, e.to_string()))?;
    if request.seq <= last {
        Err((request.seq, "Out of order request".into()))
    } else {
        Ok(request)
    }
}

fn fixture<'a>(
    tasks: &'a [Value],
    request: &Request,
    origin: &mut Option<String>,
) -> Result<&'a Value, String> {
    let failure = "Unrecognized workload tab, origin or protection";
    let id = request.id.as_deref().ok_or(failure)?;
    let task = tasks.iter().find(|task| task["id"] == id).ok_or(failure)?;
    let url = request.url.as_deref().ok_or(failure)?;
    let port = url::Url::parse(url)
        .ok()
        .and_then(|u| u.port())
        .filter(|&p| p > 0)
        .ok_or(failure)?;
    let server = format!("http://127.0.0.1:{port}");
    if origin.as_ref().is_some_and(|old| *old != server)
        || url != format!("{}{}", server, task["page"].as_str().ok_or(failure)?)
        || task["role"] != json!(request.role)
        || task["protection"] != json!(request.protection)
        || task["reload_safe"] != json!(request.reload_safe)
    {
        return Err(failure.into());
    }
    *origin = Some(server);
    Ok(task)
}

struct Pending {
    seq: u64,
    id: String,
    op: String,
}

pub struct Control {
    input: Receiver<Vec<u8>>,
    output: File,
    tasks: Vec<Value>,
    origin: Option<String>,
    last: u64,
    pending: Option<Pending>,
}

impl Control {
    pub fn tasks(&self) -> &[Value] {
        &self.tasks
    }

    pub fn start(dir: &Path, origin: Option<String>) -> Result<Self, String> {
        let output = output()?;
        let manifest = std::fs::read(dir.join("manifest.json")).map_err(|e| e.to_string())?;
        if manifest != include_bytes!("../../workload/manifest.json") {
            return Err("The packaged workload differs from the compiled manifest".into());
        }
        let mut workload: Value = serde_json::from_slice(&manifest).map_err(|e| e.to_string())?;
        let tasks = serde_json::from_value(workload["tasks"].take()).map_err(|e| e.to_string())?;
        let (send, input) = sync_channel(1);
        std::thread::spawn(move || {
            let mut stdin = std::io::stdin().lock();
            loop {
                let mut line = Vec::new();
                let Ok(count) = (&mut stdin)
                    .take((MAX_LINE + 2) as u64)
                    .read_until(b'\n', &mut line)
                else {
                    break;
                };
                let complete = line.ends_with(b"\n");
                if count == 0 || send.send(line).is_err() {
                    break;
                }
                wake();
                if !complete {
                    break;
                }
            }
            drop(send);
            wake();
        });
        Ok(Self {
            input,
            output,
            tasks,
            origin,
            last: 0,
            pending: None,
        })
    }

    fn reply(&mut self, seq: u64, value: Result<Value, String>) -> Result<(), String> {
        let reply = match value {
            Ok(value) => json!({"seq":seq, "ok":true, "value":value}),
            Err(error) => json!({"seq":seq, "ok":false, "error":error}),
        };
        let mut bytes = serde_json::to_vec(&reply).map_err(|e| e.to_string())?;
        bytes.push(b'\n');
        self.output.write_all(&bytes).map_err(|e| e.to_string())
    }

    pub fn observe(&mut self, event: Event) -> Result<(), String> {
        let Some(pending) = &self.pending else {
            return Ok(());
        };
        let value = match event {
            Event::Completed { id, op, result } if id == pending.id && op == pending.op => result
                .map(|_| {
                    if op == "restore" {
                        json!({"deactivated":true})
                    } else {
                        Value::Null
                    }
                }),
            Event::Evaluated {
                id,
                request,
                result,
            } if pending.op == "eval" && id == pending.id && request == pending.seq => {
                result.map(Value::String)
            }
            _ => return Ok(()),
        };
        let seq = pending.seq;
        self.pending = None;
        self.reply(seq, value)
    }

    pub fn poll(
        &mut self,
        options: &Options,
        window: &mut Window,
        engine: &mut Managed,
        product: Option<&mut crate::product::Product>,
    ) -> Result<bool, String> {
        if self.pending.is_some() {
            return Ok(true);
        }
        let line = match self.input.try_recv() {
            Ok(line) => line,
            Err(TryRecvError::Disconnected) => return Ok(false),
            Err(TryRecvError::Empty) => return Ok(true),
        };
        let request = match decode(&line, self.last) {
            Ok(request) => request,
            Err((seq, message)) => {
                self.reply(seq, Err(message))?;
                return Ok(true);
            }
        };
        let seq = request.seq;
        self.last = seq;
        if request.op == "quit" {
            self.reply(seq, Ok(Value::Null))?;
            return Ok(false);
        }
        match self.dispatch(&request, options, window, engine, product) {
            Ok(Some(value)) => self.reply(seq, Ok(value))?,
            Err(message) => self.reply(seq, Err(message))?,
            Ok(None) => (),
        }
        Ok(true)
    }

    fn dispatch(
        &mut self,
        r: &Request,
        options: &Options,
        window: &mut Window,
        engine: &mut Managed,
        mut product: Option<&mut crate::product::Product>,
    ) -> Result<Option<Value>, String> {
        if let Some(app) = product.as_deref_mut().filter(|app| app.workflow()) {
            if let Some(value) = app.workflow_action(
                &r.op,
                r.id.as_deref(),
                r.text.as_deref(),
                &self.tasks,
                window,
                engine,
            )? {
                return Ok(Some(value));
            }
        }
        match r.op.as_str() {
            "info" => {
                let (width, height) = window.outer()?;
                return Ok(Some(
                    json!({"window":if options.full {"full"}else{"minimal"},"width":width,"height":height,
                    "policy":if options.automatic {"on"} else {"off"}, "build":REVISION}),
                ));
            }
            "inventory" => return Ok(Some(engine.inventory())),
            "pressure" => {
                let level = r.level.as_deref().ok_or("Missing pressure level")?;
                let selected = if let Some(app) = product.as_deref_mut() {
                    app.pressure(engine, level)?
                } else {
                    engine.pressure(level)?
                };
                if let Some(app) = product {
                    app.update(window, engine, true)?;
                } else {
                    window.minimal().refresh(engine);
                }
                return Ok(Some(json!(selected.unwrap_or_default())));
            }
            "resize" => {
                let width = r
                    .width
                    .filter(|v| (640..=4096).contains(v))
                    .ok_or("Bad dimensions")?;
                let height = r
                    .height
                    .filter(|v| (420..=4096).contains(v))
                    .ok_or("Bad dimensions")?;
                window.resize(width, height)?;
                if let Some(app) = product {
                    app.update(window, engine, true)?;
                } else {
                    resize_active(window, engine)?;
                }
                return Ok(Some(Value::Null));
            }
            _ => (),
        }
        let id = r.id.as_deref().ok_or("Missing tab id")?;
        let pending = match r.op.as_str() {
            "open" => {
                let task = fixture(&self.tasks, r, &mut self.origin)?;
                let url = r.url.as_deref().ok_or("Missing address")?;
                if let Some(app) = product {
                    app.open(engine, id, url, Some(task))?;
                    app.update(window, engine, true)?;
                } else {
                    if window.sync_layout()? {
                        resize_active(window, engine)?;
                    } else {
                        engine.set_viewport(window.viewport);
                    }
                    engine.open(id, url, Some(task))?;
                    window.focus();
                }
                "open"
            }
            "select" => {
                let restored = if let Some(app) = product {
                    let restore = app.select(engine, id)?;
                    app.update(window, engine, true)?;
                    restore
                } else {
                    focus_tab(window, engine, id)?
                };
                if !restored {
                    return Ok(Some(json!({"deactivated":false})));
                }
                "restore"
            }
            "back" | "forward" | "reload" | "close" | "restore" => {
                let expected = if r.op == "restore" { "failed" } else { "ready" };
                if engine.selected() != Some(id) || engine.load(id) != Some(expected) {
                    return Err("Select the requested page first".into());
                }
                match r.op.as_str() {
                    "close" => {
                        if let Some(app) = product {
                            app.close(engine, id)?;
                            app.update(window, engine, true)?;
                        } else {
                            close_tab(window, engine)?;
                        }
                        return Ok(Some(Value::Null));
                    }
                    "restore" => engine.restore(id)?,
                    op => engine.navigate(id, op, None)?,
                }
                &r.op
            }
            _ => {
                if engine.load(id) != Some("ready")
                    || !engine
                        .url(id)
                        .zip(self.origin.as_ref())
                        .is_some_and(|(url, origin)| {
                            url.strip_prefix(origin).is_some_and(|s| s.starts_with('/'))
                        })
                {
                    return Err("No ready document on the current test origin".into());
                }
                if r.op == "get-intent" && options.workflow.is_some() {
                    return Ok(Some(json!(engine.restartable(id))));
                }
                if r.op == "eval" {
                    engine.evaluate(id, r.seq, r.script.as_deref().ok_or("Missing script")?)?;
                    "eval"
                } else {
                    if !engine.ready(id) {
                        return Err("No ready document for this request.".into());
                    }
                    return surface(window, engine, id, r).map(Some);
                }
            }
        };
        self.pending = Some(Pending {
            seq: r.seq,
            id: id.to_string(),
            op: pending.to_string(),
        });
        Ok(None)
    }
}

fn surface(
    window: &mut Window,
    engine: &mut Managed,
    id: &str,
    r: &Request,
) -> Result<Value, String> {
    let viewport = window.page_viewport(id);
    let focused = engine.selected() == Some(id) && window.focused();
    if r.op == "view" {
        return Ok(
            json!({"attached":engine.visible(id) && window.visible(), "focused":focused,
            "width":viewport.width as f32/viewport.scale, "height":viewport.height as f32/viewport.scale}),
        );
    }
    if r.op == "frame" {
        if !engine.visible(id) || !engine.verified(id) || !window.visible() {
            return Err("No verified visible fixture".into());
        }
        return window.capture(id, engine.surface(id).ok_or("No loaded page")?);
    }
    if !focused {
        return Err("The selected page must be focused".into());
    }
    match r.op.as_str() {
        "click" | "scroll" => {
            let mut event = Pointer {
                x: r.x.ok_or("Missing position")?,
                y: r.y.ok_or("Missing position")?,
                ..Pointer::default()
            };
            if r.op == "click" {
                for action in [1, 2, 3] {
                    event.action = action;
                    engine.pointer(id, event)?;
                }
            } else {
                event.action = 5;
                event.dy = r.dy.ok_or("Missing scroll distance")?;
                engine.pointer(id, event)?;
            }
        }
        "type" => {
            let text = r
                .text
                .as_deref()
                .filter(|s| s.chars().count() <= 256)
                .ok_or("Missing or excessive input")?;
            type_text(engine, id, text)?;
        }
        _ => return Err("Unsupported operation".into()),
    }
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_must_be_bounded_ordered_and_complete() {
        let line = b"{\"op\":\"info\",\"seq\":2}\n";
        assert_eq!(decode(line, 1).unwrap().op, "info");
        assert!(decode(line, 2).is_err());
        assert!(decode(&line[..line.len() - 1], 0).is_err());
        assert!(decode(&vec![b'\n'; MAX_LINE + 2], 0).is_err());
        assert!(decode(b"[]\n", 0).is_err());
        assert!(decode(b"{\"seq\":1,\"seq\":2,\"op\":\"info\"}\n", 0).is_err());
    }

    #[test]
    fn a_fixture_is_bound_to_one_exact_origin_and_declared_protection() {
        let source: Value =
            serde_json::from_slice(include_bytes!("../../workload/manifest.json")).unwrap();
        let tasks = source["tasks"].as_array().unwrap();
        let mut row = tasks[0].clone();
        row["seq"] = json!(1);
        row["op"] = json!("open");
        row["url"] = json!(format!(
            "http://127.0.0.1:9000{}",
            row["page"].as_str().unwrap()
        ));
        let mut origin = None;
        let mut request: Request = serde_json::from_value(row).unwrap();
        fixture(tasks, &request, &mut origin).unwrap();
        request.reload_safe = Some(!request.reload_safe.unwrap());
        assert!(fixture(tasks, &request, &mut origin).is_err());
        request.reload_safe = Some(!request.reload_safe.unwrap());
        request.url = Some(request.url.unwrap().replace(":9000", ":9001"));
        assert!(fixture(tasks, &request, &mut origin).is_err());
    }
}
