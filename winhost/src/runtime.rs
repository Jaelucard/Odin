use crate::cli::{web_address, Options, Profile};
#[cfg(test)]
mod memory_test;
use crate::control::Control;
use crate::managed::{Event, Managed, Viewport};
use crate::pressure::Pressure;
use crate::product::Product;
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
    let controlled = options.bench || options.workflow.is_some();
    let mut control = controlled
        .then(|| Control::start(dir, options.workflow.clone()))
        .transpose()?;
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
    if let Err(error) = profile.finish_scan() {
        eprintln!("Startup scanner cache cleanup deferred: {error}");
    }
    if let Some(home) = profile.isolate_blocked_scan()? {
        env::set_var("USERPROFILE", home);
    }
    let mut window = Window::open(options.width, options.height, options.full)?;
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
    let mut product = options
        .full
        .then(|| {
            let tasks = control.as_ref().map(Control::tasks).unwrap_or_default();
            Product::start(options, profile_path, tasks, &mut engine)
        })
        .transpose()?;
    let outcome = run_loop(
        options,
        controlled,
        &mut control,
        &mut engine,
        &mut window,
        &mut pressure,
        &mut next_pressure,
        &mut serial,
        &mut product,
    );
    finish_with_best_effort(outcome, || {
        if let Some(product) = product.as_mut() {
            product.checkpoint(&mut engine)?;
        }
        Ok(())
    })
}

#[allow(clippy::too_many_arguments)]
fn run_loop(
    options: &Options,
    controlled: bool,
    control: &mut Option<Control>,
    engine: &mut Managed,
    window: &mut Window,
    pressure: &mut Option<Pressure>,
    next_pressure: &mut Instant,
    serial: &mut u64,
    product: &mut Option<Product>,
) -> Result<(), String> {
    if let Some(product) = product.as_mut() {
        product.update(window, engine, true)?;
    } else if !options.bench {
        if options.urls.is_empty() {
            open_new(window, engine, serial, "about:blank")?;
        } else {
            for url in &options.urls {
                open_new(window, engine, serial, url)?;
            }
            focus_tab(window, engine, "page-1")?;
        }
    }
    loop {
        let mut changed = false;
        let mut notice = None;
        let has_edits = engine.any_edited();
        window.sync_end_session_guard(has_edits, controlled);
        let actions = window.actions_with_end_session(|| commit_end_session(product, engine))?;
        for action in actions {
            if matches!(action, Action::EndSession) {
                finish_end_session(window, product, engine);
                return Ok(());
            }
            if matches!(action, Action::Quit) {
                let edited = engine.any_edited();
                if !controlled && edited {
                    if let Some(product) = product.as_mut() {
                        product.flush_pending_checkpoint(engine);
                    }
                }
                if controlled || !edited || window.discard_edits() {
                    if window.session_ending() {
                        finish_end_session(window, product, engine);
                        return Ok(());
                    }
                    if let Some(product) = product.as_mut() {
                        match confirm_quit_checkpoint(
                            controlled,
                            || product.checkpoint(engine),
                            |error| {
                                if window.session_ending() {
                                    return QuitCheckpointChoice::Stay;
                                }
                                let choice = window.quit_checkpoint_choice(error);
                                if window.session_ending() {
                                    QuitCheckpointChoice::Stay
                                } else {
                                    choice
                                }
                            },
                        )? {
                            QuitOutcome::Exit => return Ok(()),
                            QuitOutcome::Stay(error) => {
                                if window.session_ending() {
                                    finish_end_session_product(window, product, engine);
                                    return Ok(());
                                }
                                product.inform_checkpoint_error(&error);
                                changed = true;
                                continue;
                            }
                        }
                    }
                    return Ok(());
                }
                if window.session_ending() {
                    finish_end_session(window, product, engine);
                    return Ok(());
                }
                continue;
            }
            if controlled && !matches!(action, Action::Layout) {
                continue;
            }
            changed |= !matches!(action, Action::Input(_) | Action::Text(_) | Action::Key(..));
            let result = if let Some(product) = product.as_mut() {
                handle_product(action, product, window, engine, serial)
            } else {
                handle(action, window, engine, serial)
            };
            if window.session_ending() {
                finish_end_session(window, product, engine);
                return Ok(());
            }
            if let Err(error) = result {
                if options.bench {
                    return Err(error);
                }
                changed = true;
                notice = Some(error);
            }
        }
        if let Some(watcher) = pressure.as_mut() {
            if Instant::now() >= *next_pressure {
                match watcher.changed() {
                    Ok(Some(level)) => match if let Some(app) = product.as_mut() {
                        app.pressure(engine, level)
                    } else {
                        engine.pressure(level)
                    } {
                        Ok(Some(_)) => changed = true,
                        Ok(None) => (),
                        Err(error) => {
                            if options.bench {
                                return Err(error);
                            }
                            eprintln!("Page retained: {error}");
                            notice = Some(format!("Page retained: {error}"));
                            *pressure = None;
                        }
                    },
                    Ok(None) => (),
                    Err(error) => {
                        if options.bench {
                            return Err(error);
                        }
                        eprintln!("Page retained: {error}");
                        notice = Some(format!("Page retained: {error}"));
                        *pressure = None;
                    }
                }
                *next_pressure = Instant::now() + Duration::from_millis(250);
            }
        }
        let events = engine.pump()?;
        changed |= events.iter().any(|e| !matches!(e, Event::Evaluated { .. }));
        if let Some(product) = product.as_mut() {
            for event in &events {
                product.observe(engine, event);
            }
            if let Some(text) = notice {
                product.inform(text);
            }
            product.update(window, engine, changed)?;
        } else {
            window.refresh(engine, changed)?;
            if let Some(text) = notice {
                window.minimal().status(&text);
            }
        }
        if let Some(channel) = control.as_mut() {
            for event in events {
                channel.observe(event)?;
            }
            if !channel.poll(options, window, engine, product.as_mut())? {
                break;
            }
        }
        let has_edits = engine.any_edited();
        window.sync_end_session_guard(has_edits, controlled);
        window.wait(if engine.animating() { 16 } else { 80 })?;
    }
    if let Some(product) = product.as_mut() {
        product.checkpoint(engine)?;
    }
    Ok(())
}

fn handle_product(
    action: Action,
    product: &mut Product,
    window: &mut Window,
    engine: &mut Managed,
    serial: &mut u64,
) -> Result<(), String> {
    match action {
        Action::Product(command) => product.dispatch(command, window, engine)?,
        Action::Ratio(ratio) => product.move_divider(ratio)?,
        Action::Index(index) => product.select_index(index)?,
        Action::Next(reverse) => product.cycle(if reverse { -1 } else { 1 })?,
        Action::Layout => (),
        Action::Text(_) | Action::Input(_) | Action::Key(..) => {
            return handle(action, window, engine, serial)
        }
        _ => return Err("Unexpected full window event".into()),
    }
    if window.session_ending() {
        return Ok(());
    }
    product.update(window, engine, true)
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
    window.minimal().refresh(engine);
    if url == "about:blank" {
        window.minimal().focus_address();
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
        window.minimal().focus_address();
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
            window.minimal().reset_address(engine);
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
            if let Some(id) = current.filter(|id| engine.interactive(id)) {
                engine.pointer(&id, pointer)?;
            }
            Ok(())
        }
        Action::Text(text) => {
            if let Some(id) = current.filter(|id| engine.interactive(id)) {
                type_text(engine, &id, &text)?;
            }
            Ok(())
        }
        Action::Key(key, down, mods, repeat) => {
            if let Some(id) = current.filter(|id| engine.interactive(id)) {
                engine.key(&id, down, key, key, mods, repeat)?;
            }
            Ok(())
        }
        Action::Product(_) | Action::Ratio(_) | Action::Index(_) => {
            Err("Unexpected minimal window event".into())
        }
        Action::Quit | Action::EndSession => Ok(()),
    }
}

const END_SESSION_RETRY_BUDGET: Duration = Duration::from_secs(1);
const END_SESSION_RETRY_DELAYS: [Duration; 6] = [
    Duration::from_millis(50),
    Duration::from_millis(100),
    Duration::from_millis(150),
    Duration::from_millis(200),
    Duration::from_millis(250),
    Duration::from_millis(250),
];

fn commit_end_session_with_budget(
    budget: Duration,
    delays: &[Duration],
    mut checkpoint: impl FnMut() -> Result<(), String>,
    mut sleep: impl FnMut(Duration),
) -> Result<(), String> {
    let deadline = Instant::now() + budget;
    let mut attempt = 0;
    loop {
        match checkpoint() {
            Ok(()) => return Ok(()),
            Err(error) => {
                let Some(&delay) = delays.get(attempt) else {
                    return Err(error);
                };
                let now = Instant::now();
                if now >= deadline {
                    return Err(error);
                }
                sleep(delay.min(deadline.saturating_duration_since(now)));
                attempt += 1;
            }
        }
    }
}

fn commit_end_session_product(product: &mut Product, engine: &mut Managed) -> bool {
    match commit_end_session_with_budget(
        END_SESSION_RETRY_BUDGET,
        &END_SESSION_RETRY_DELAYS,
        || product.checkpoint(engine),
        std::thread::sleep,
    ) {
        Ok(()) => true,
        Err(error) => {
            eprintln!("End-session checkpoint failed: {error}");
            false
        }
    }
}

fn commit_end_session(product: &mut Option<Product>, engine: &mut Managed) -> bool {
    match product.as_mut() {
        Some(product) => commit_end_session_product(product, engine),
        None => true,
    }
}

fn finish_end_session_with(
    committed: bool,
    commit: impl FnOnce() -> bool,
    mark_committed: impl FnOnce(),
) -> bool {
    if committed {
        return true;
    }
    if commit() {
        mark_committed();
        true
    } else {
        false
    }
}

fn finish_end_session(window: &Window, product: &mut Option<Product>, engine: &mut Managed) {
    finish_end_session_with(
        window.end_session_committed(),
        || commit_end_session(product, engine),
        || window.mark_end_session_committed(),
    );
}

fn finish_end_session_product(window: &Window, product: &mut Product, engine: &mut Managed) {
    finish_end_session_with(
        window.end_session_committed(),
        || commit_end_session_product(product, engine),
        || window.mark_end_session_committed(),
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuitCheckpointChoice {
    Retry,
    Stay,
    QuitAnyway,
}

#[derive(Debug, PartialEq, Eq)]
enum QuitOutcome {
    Exit,
    Stay(String),
}

fn confirm_quit_checkpoint(
    controlled: bool,
    mut checkpoint: impl FnMut() -> Result<(), String>,
    mut choose: impl FnMut(&str) -> QuitCheckpointChoice,
) -> Result<QuitOutcome, String> {
    if controlled {
        checkpoint()?;
        return Ok(QuitOutcome::Exit);
    }
    loop {
        match checkpoint() {
            Ok(()) => return Ok(QuitOutcome::Exit),
            Err(error) => match choose(&error) {
                QuitCheckpointChoice::Retry => continue,
                QuitCheckpointChoice::Stay => return Ok(QuitOutcome::Stay(error)),
                QuitCheckpointChoice::QuitAnyway => return Ok(QuitOutcome::Exit),
            },
        }
    }
}

fn finish_with_best_effort(
    outcome: Result<(), String>,
    best_effort: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    match outcome {
        Ok(()) => Ok(()),
        Err(primary) => {
            let _ = best_effort();
            Err(primary)
        }
    }
}

#[cfg(test)]
mod durability_tests {
    use super::*;

    #[test]
    fn interactive_quit_failure_allows_stay_and_retry() {
        let mut attempts = 0;
        let stay = confirm_quit_checkpoint(
            false,
            || {
                attempts += 1;
                Err("disk full".into())
            },
            |_| QuitCheckpointChoice::Stay,
        )
        .unwrap();
        assert_eq!(attempts, 1);
        assert_eq!(stay, QuitOutcome::Stay("disk full".into()));

        let mut retry_attempts = 0;
        let retried = confirm_quit_checkpoint(
            false,
            || {
                retry_attempts += 1;
                if retry_attempts == 1 {
                    Err("locked".into())
                } else {
                    Ok(())
                }
            },
            |_| QuitCheckpointChoice::Retry,
        )
        .unwrap();
        assert_eq!(retry_attempts, 2);
        assert_eq!(retried, QuitOutcome::Exit);

        let forced = confirm_quit_checkpoint(
            false,
            || Err("disk full".into()),
            |_| QuitCheckpointChoice::QuitAnyway,
        )
        .unwrap();
        assert_eq!(forced, QuitOutcome::Exit);
    }

    #[test]
    fn controlled_quit_propagates_checkpoint_error_without_prompt() {
        let mut prompted = false;
        let result = confirm_quit_checkpoint(
            true,
            || Err("blocked".into()),
            |_| {
                prompted = true;
                QuitCheckpointChoice::Stay
            },
        );
        assert!(!prompted);
        assert_eq!(result.unwrap_err(), "blocked");
    }

    #[test]
    fn fatal_error_attempts_best_effort_checkpoint_without_overwriting_primary() {
        let mut tried = false;
        let err = finish_with_best_effort(Err("primary failure".into()), || {
            tried = true;
            Err("secondary checkpoint failure".into())
        })
        .unwrap_err();
        assert!(tried);
        assert_eq!(err, "primary failure");
    }

    #[test]
    fn end_session_retry_recovers_after_transient_failure_and_stops_immediately() {
        let mut attempts = 0;
        let mut slept = Vec::new();
        let result = commit_end_session_with_budget(
            END_SESSION_RETRY_BUDGET,
            &END_SESSION_RETRY_DELAYS,
            || {
                attempts += 1;
                if attempts < 4 {
                    Err("blocked .next".into())
                } else {
                    Ok(())
                }
            },
            |delay| slept.push(delay),
        );
        assert!(result.is_ok());
        assert_eq!(attempts, 4);
        assert_eq!(
            slept,
            vec![
                Duration::from_millis(50),
                Duration::from_millis(100),
                Duration::from_millis(150),
            ]
        );
    }

    #[test]
    fn end_session_retry_survives_240ms_blocker_and_bounds_persistent_failure() {
        let start = Instant::now();
        let mut attempts = 0;
        let recovered = commit_end_session_with_budget(
            END_SESSION_RETRY_BUDGET,
            &END_SESSION_RETRY_DELAYS,
            || {
                attempts += 1;
                if start.elapsed() < Duration::from_millis(240) {
                    Err("blocked .next".into())
                } else {
                    Ok(())
                }
            },
            std::thread::sleep,
        );
        assert!(recovered.is_ok());
        assert!(attempts >= 2);
        assert!(start.elapsed() >= Duration::from_millis(240));
        assert!(start.elapsed() < Duration::from_secs(1));

        let mut fail_attempts = 0;
        let mut total_sleep = Duration::ZERO;
        let failed = commit_end_session_with_budget(
            END_SESSION_RETRY_BUDGET,
            &END_SESSION_RETRY_DELAYS,
            || {
                fail_attempts += 1;
                Err("persistent lock".into())
            },
            |delay| total_sleep += delay,
        );
        assert_eq!(failed.unwrap_err(), "persistent lock");
        assert_eq!(fail_attempts, END_SESSION_RETRY_DELAYS.len() + 1);
        assert!(total_sleep <= END_SESSION_RETRY_BUDGET);
    }

    #[test]
    fn fallback_end_session_marks_committed_only_on_success_and_never_double_commits() {
        let mut committed = false;
        let mut calls = 0;
        assert!(!finish_end_session_with(
            committed,
            || {
                calls += 1;
                false
            },
            || committed = true,
        ));
        assert!(!committed);
        assert_eq!(calls, 1);

        assert!(finish_end_session_with(
            committed,
            || {
                calls += 1;
                true
            },
            || committed = true,
        ));
        assert!(committed);
        assert_eq!(calls, 2);

        assert!(finish_end_session_with(
            committed,
            || {
                calls += 1;
                true
            },
            || committed = true,
        ));
        assert_eq!(calls, 2);
    }
}
