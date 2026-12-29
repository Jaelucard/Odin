use crate::cli::{web_address, Options, Profile};
use crate::control::Control;
use crate::managed::{Event, Managed, Viewport};
use crate::pressure::Pressure;
use crate::window::{error, init_dpi, wake, Action, Window};
use std::env;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::LibraryLoader::{
    AddDllDirectory, SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
};

pub const REVISION: &str = match option_env!("ODIN_REVISION") {
    Some(revision) => revision,
    None => "development",
};

fn setup(profile: &Path) -> Result<(), String> {
    let media = env::var_os("ODIN_MEDIA_PREFIX")
        .or_else(|| option_env!("ODIN_MEDIA_PREFIX").map(Into::into))
        .or_else(|| env::var_os("GSTREAMER_1_0_ROOT_MSVC_X86_64"))
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute() && dir.join("bin/gstreamer-1.0-0.dll").is_file())
        .ok_or("Set ODIN_MEDIA_PREFIX to a GStreamer MSVC x64 SDK")?;
    let bin = media.join("bin");
    let wide: Vec<u16> = bin.as_os_str().encode_wide().chain([0]).collect();
    if unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) } == 0
        || unsafe { AddDllDirectory(wide.as_ptr()) }.is_null()
    {
        return Err(error());
    }
    let paths = env::var_os("PATH").unwrap_or_default();
    let paths = env::join_paths(std::iter::once(bin).chain(env::split_paths(&paths)))
        .map_err(|e| e.to_string())?;
    env::set_var("PATH", paths);
    for name in [
        "USERPROFILE",
        "HOME",
        "LOCALAPPDATA",
        "APPDATA",
        "TEMP",
        "TMP",
        "TMPDIR",
    ] {
        env::set_var(name, profile);
    }
    env::set_var("GST_REGISTRY_1_0", profile.join("gst-registry.bin"));
    env::set_var(
        "GST_PLUGIN_SYSTEM_PATH_1_0",
        media.join("lib/gstreamer-1.0"),
    );
    env::set_var(
        "GST_PLUGIN_SCANNER_1_0",
        media.join("libexec/gstreamer-1.0/gst-plugin-scanner.exe"),
    );
    env::remove_var("GST_PLUGIN_PATH");
    env::remove_var("GST_PLUGIN_PATH_1_0");
    Ok(())
}

pub fn run() -> Result<(), String> {
    let args: Vec<_> = env::args_os()
        .skip(1)
        .map(|s| s.into_string().map_err(|_| "Options must be Unicode"))
        .collect::<Result<_, _>>()?;
    if args == ["--version"] {
        println!("{REVISION}");
        return Ok(());
    }
    let options = Options::parse(args)?;
    let binary = env::current_exe().map_err(|e| e.to_string())?;
    let dir = binary.parent().ok_or("Missing executable directory")?;
    let profile = options.profile()?;
    let result = run_session(&options, dir, &profile);
    let cleanup = profile.cleanup();
    match (result, cleanup) {
        (Ok(()), Ok(())) => Ok(()),
        (Ok(()), Err(error)) => Err(error),
        (Err(error), Ok(())) => Err(error),
        (Err(error), Err(cleanup_error)) => Err(format!("{error}; {cleanup_error}")),
    }
}

fn run_session(options: &Options, dir: &Path, profile: &Profile) -> Result<(), String> {
    let profile_path = profile.path();
    setup(profile_path)?;
    init_dpi()?;
    let mut control = options.bench.then(|| Control::start(dir)).transpose()?;
    let mut engine = Managed::new(
        &dir.join("odin_engine.dll"),
        &dir.join("odin_recovery.dll"),
        profile_path,
        options.automatic,
        wake,
        Viewport {
            width: options.width,
            height: options.height,
            scale: 1.0,
        },
    )?;
    profile.finish_scan()?;
    let mut window = Window::open(options.width, options.height)?;
    engine.set_viewport(window.viewport);
    let mut pressure = match options.automatic.then(Pressure::new).transpose() {
        Ok(watcher) => watcher,
        Err(error) => {
            if options.bench {
                return Err(error);
            }
            eprintln!("Page retained: {error}");
            None
        }
    };
    let mut next_pressure = Instant::now();
    let mut serial = 0;
    if !options.bench {
        if options.urls.is_empty() {
            open_new(&mut window, &mut engine, &mut serial, "about:blank")?;
        } else {
            for url in &options.urls {
                open_new(&mut window, &mut engine, &mut serial, url)?;
            }
            focus_tab(&mut window, &mut engine, "page-1")?;
        }
    }
    loop {
        let mut changed = false;
        let mut notice = None;
        for action in window.actions()? {
            if matches!(action, Action::Quit) {
                if options.bench
                    || !engine.ids().iter().any(|id| engine.edited(id))
                    || window.discard_edits()
                {
                    return Ok(());
                }
                continue;
            }
            if options.bench && !matches!(action, Action::Layout) {
                continue;
            }
            changed |= !matches!(action, Action::Input(_) | Action::Text(_) | Action::Key(..));
            if let Err(error) = handle(action, &mut window, &mut engine, &mut serial) {
                if options.bench {
                    return Err(error);
                }
                changed = true;
                notice = Some(error);
            }
        }
        if let Some(watcher) = pressure.as_mut() {
            if Instant::now() >= next_pressure {
                match watcher.changed() {
                    Ok(Some(level)) => match engine.pressure(level) {
                        Ok(Some(_)) => changed = true,
                        Ok(None) => (),
                        Err(error) => {
                            if options.bench {
                                return Err(error);
                            }
                            eprintln!("Page retained: {error}");
                            notice = Some(format!("Page retained: {error}"));
                            pressure = None;
                        }
                    },
                    Ok(None) => (),
                    Err(error) => {
                        if options.bench {
                            return Err(error);
                        }
                        eprintln!("Page retained: {error}");
                        notice = Some(format!("Page retained: {error}"));
                        pressure = None;
                    }
                }
                next_pressure = Instant::now() + Duration::from_millis(250);
            }
        }
        let events = engine.pump()?;
        changed |= events.iter().any(|e| !matches!(e, Event::Evaluated { .. }));
        window.refresh(&mut engine, changed)?;
        if let Some(text) = notice {
            window.toolbar.status(&text);
        }
        if let Some(channel) = control.as_mut() {
            for event in events {
                channel.observe(event)?;
            }
            if !channel.poll(options, &mut window, &mut engine)? {
                break;
            }
        }
        window.wait(if engine.animating() { 16 } else { 80 })?;
    }
    Ok(())
}

fn open_new(
    window: &mut Window,
    engine: &mut Managed,
    serial: &mut u64,
    url: &str,
) -> Result<(), String> {
    if window.sync_layout()? {
        resize_active(window, engine)?;
    } else {
        engine.set_viewport(window.viewport);
    }
    *serial += 1;
    let id = format!("page-{serial}");
    engine.open(&id, url, None)?;
    window.focus();
    window.toolbar.refresh(engine);
    if url == "about:blank" {
        window.toolbar.focus_address();
    }
    Ok(())
}

pub fn resize_active(window: &Window, engine: &mut Managed) -> Result<(), String> {
    if let Some(id) = engine.selected().map(str::to_string) {
        engine.resize(&id, window.viewport)?;
    } else {
        engine.set_viewport(window.viewport);
    }
    Ok(())
}

pub fn focus_tab(window: &mut Window, engine: &mut Managed, id: &str) -> Result<bool, String> {
    if window.sync_layout()? {
        resize_active(window, engine)?;
    } else {
        engine.set_viewport(window.viewport);
    }
    let restored = match engine.select(id) {
        Ok(restored) => restored,
        Err(error) => {
            let _ = window.refresh(engine, true);
            return Err(error);
        }
    };
    window.focus();
    resize_active(window, engine)?;
    window.refresh(engine, true)?;
    Ok(restored)
}

pub fn close_tab(window: &mut Window, engine: &mut Managed) -> Result<(), String> {
    let id = engine.selected().ok_or("No selected page")?.to_owned();
    let ids = engine.ids();
    let index = ids
        .iter()
        .position(|candidate| *candidate == id)
        .ok_or("Unknown tab")?;
    engine.close(&id)?;
    if let Some(next) = ids
        .get(index + 1)
        .or_else(|| index.checked_sub(1).and_then(|i| ids.get(i)))
    {
        focus_tab(window, engine, next)?;
    } else {
        window.refresh(engine, true)?;
        window.toolbar.focus_address();
    }
    Ok(())
}

pub fn type_text(engine: &mut Managed, id: &str, text: &str) -> Result<(), String> {
    for ch in text.replace("\r\n", "\n").chars() {
        let mut buf = [0u8; 4];
        let (key, code) = match ch {
            '\r' | '\n' => ("Enter", "Enter"),
            '\t' => ("Tab", "Tab"),
            _ => (&*ch.encode_utf8(&mut buf), "Unidentified"),
        };
        for down in [true, false] {
            engine.key(id, down, key, code, 0, false)?;
        }
    }
    Ok(())
}

fn handle(
    action: Action,
    window: &mut Window,
    engine: &mut Managed,
    serial: &mut u64,
) -> Result<(), String> {
    let current = engine.selected().map(str::to_owned);
    if matches!(
        action,
        Action::Close | Action::Address(_) | Action::Navigate(_)
    ) && current.as_ref().is_some_and(|id| engine.edited(id))
        && !window.discard_edits()
    {
        return Ok(());
    }
    match action {
        Action::New => open_new(window, engine, serial, "about:blank"),
        Action::Close => close_tab(window, engine),
        Action::Select(id) => focus_tab(window, engine, &id).map(|_| ()),
        Action::Layout => resize_active(window, engine),
        Action::Next(reverse) => {
            let ids = engine.ids();
            let index = ids
                .iter()
                .position(|s| Some(s) == current.as_ref())
                .ok_or("No selected tab")?;
            let offset = if reverse { ids.len() - 1 } else { 1 };
            focus_tab(window, engine, &ids[(index + offset) % ids.len()]).map(|_| ())
        }
        Action::Navigate(op) => {
            let id = current.ok_or("No selected tab")?;
            window.focus();
            if op == "reload" && engine.failure(&id).is_some() {
                if window.sync_layout()? {
                    resize_active(window, engine)?;
                } else {
                    engine.set_viewport(window.viewport);
                }
                if engine.has_saved_restore(&id) {
                    return engine.restore(&id);
                }
                let url = engine.url(&id).ok_or("No address")?.to_owned();
                engine.navigate(&id, "navigate", Some(&url))
            } else {
                engine.navigate(&id, op, None)
            }
        }
        Action::CancelAddress => {
            window.focus();
            window.toolbar.reset_address(engine);
            Ok(())
        }
        Action::Address(value) => {
            let value = value.trim();
            if value.is_empty() {
                return Err("Enter an address".into());
            }
            let address = if value.contains("://") || value == "about:blank" {
                web_address(value)?
            } else {
                web_address(&format!("https://{value}"))?
            };
            window.focus();
            if let Some(id) = current {
                engine.navigate(&id, "navigate", Some(&address))
            } else {
                open_new(window, engine, serial, &address)
            }
        }
        Action::Input(pointer) => {
            if let Some(id) = current.filter(|id| engine.ready(id)) {
                engine.pointer(&id, pointer)?;
            }
            Ok(())
        }
        Action::Text(text) => {
            if let Some(id) = current.filter(|id| engine.ready(id)) {
                type_text(engine, &id, &text)?;
            }
            Ok(())
        }
        Action::Key(key, down, mods, repeat) => {
            if let Some(id) = current.filter(|id| engine.ready(id)) {
                engine.key(&id, down, key, key, mods, repeat)?;
            }
            Ok(())
        }
        Action::Quit => Ok(()),
    }
}
