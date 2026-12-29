use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::MetadataExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::thread;
use std::time::{Duration, Instant};

use tempfile::TempDir;
use url::Url;

const TRANSIENT_WINERRORS: [i32; 5] = [5, 32, 33, 145, 1224];
const CLEANUP_TIMEOUT: Duration = Duration::from_secs(10);
const CLEANUP_INTERVAL: Duration = Duration::from_millis(100);
const SCAN_CLEANUP_TIMEOUT: Duration = Duration::from_millis(500);
const SCAN_CLEANUP_INTERVAL: Duration = Duration::from_millis(50);

pub struct Options {
    pub bench: bool,
    pub full: bool,
    pub workflow: Option<String>,
    pub unclassified: bool,
    resume: bool,
    pub automatic: bool,
    pub width: u32,
    pub height: u32,
    pub urls: Vec<String>,
    profile: Option<PathBuf>,
}

pub enum Profile {
    Fresh(TempDir),
    Supplied(PathBuf),
    Persistent { root: PathBuf, _lease: File },
}

impl Profile {
    pub fn path(&self) -> &Path {
        match self {
            Self::Fresh(temp) => temp.path(),
            Self::Supplied(dir) => dir,
            Self::Persistent { root, .. } => root,
        }
    }

    pub fn finish_scan(&self) -> Result<(), String> {
        if let Self::Fresh(temp) = self {
            return clear_scanner_cache(temp.path(), SCAN_CLEANUP_TIMEOUT, SCAN_CLEANUP_INTERVAL);
        }
        Ok(())
    }

    pub fn isolate_blocked_scan(&self) -> Result<Option<PathBuf>, String> {
        let Self::Fresh(temp) = self else {
            return Ok(None);
        };
        isolate_blocked_scan_dir(temp.path())
    }

    pub fn cleanup(self) -> Result<(), String> {
        match self {
            Self::Fresh(temp) => cleanup_tempdir(temp, CLEANUP_TIMEOUT, CLEANUP_INTERVAL),
            Self::Supplied(_) | Self::Persistent { .. } => Ok(()),
        }
    }
}

fn is_transient_cleanup_error(error: &io::Error) -> bool {
    error
        .raw_os_error()
        .is_some_and(|code| TRANSIENT_WINERRORS.contains(&code))
        || error.kind() == io::ErrorKind::DirectoryNotEmpty
}

fn record_cleanup_error(slot: &mut Option<io::Error>, error: io::Error) {
    match slot {
        None => *slot = Some(error),
        Some(existing)
            if is_transient_cleanup_error(existing) && !is_transient_cleanup_error(&error) =>
        {
            *slot = Some(error);
        }
        Some(_) => (),
    }
}

#[allow(clippy::permissions_set_readonly_false)]
fn clear_readonly(path: &Path) {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() || meta.file_attributes() & 0x400 != 0 {
            return;
        }
        let mut perms = meta.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
        }
    }
}

fn remove_owned_tree(path: &Path) -> io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let is_reparse = is_reparse(&meta);
    if is_reparse {
        let result = if meta.is_dir() || meta.file_attributes() & 0x10 != 0 {
            fs::remove_dir(path)
        } else {
            fs::remove_file(path)
        };
        return match result {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        };
    }
    if !meta.is_dir() {
        return match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                clear_readonly(path);
                match fs::remove_file(path) {
                    Ok(()) => Ok(()),
                    Err(retry) if retry.kind() == io::ErrorKind::NotFound => Ok(()),
                    Err(retry) => Err(retry),
                }
            }
            Err(error) => Err(error),
        };
    }
    let mut first_error = None;
    match fs::read_dir(path) {
        Ok(entries) => {
            for entry in entries {
                match entry {
                    Ok(item) => {
                        if let Err(error) = remove_owned_tree(&item.path()) {
                            record_cleanup_error(&mut first_error, error);
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                    Err(error) => record_cleanup_error(&mut first_error, error),
                }
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => record_cleanup_error(&mut first_error, error),
    }
    match fs::remove_dir(path) {
        Ok(()) => (),
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            clear_readonly(path);
            match fs::remove_dir(path) {
                Ok(()) => (),
                Err(retry) if retry.kind() == io::ErrorKind::NotFound => (),
                Err(retry) => record_cleanup_error(&mut first_error, retry),
            }
        }
        Err(error) => record_cleanup_error(&mut first_error, error),
    }
    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

fn remove_empty_dir(path: &Path) -> io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if meta.file_type().is_symlink() || meta.file_attributes() & 0x400 != 0 || !meta.is_dir() {
        return Ok(());
    }
    match fs::remove_dir(path) {
        Ok(()) => Ok(()),
        Err(error)
            if error.kind() == io::ErrorKind::NotFound
                || error.kind() == io::ErrorKind::DirectoryNotEmpty
                || error.raw_os_error() == Some(145) =>
        {
            Ok(())
        }
        Err(error) => Err(error),
    }
}

fn is_reparse(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink() || meta.file_attributes() & 0x400 != 0
}

fn check_owned_parent(path: &Path, allow_missing: bool) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && !is_reparse(&meta) => Ok(true),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("refusing reparse or non-directory path {}", path.display()),
        )),
        Err(error) if allow_missing && error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn scan_appdata_blocked(root: &Path) -> Result<bool, String> {
    check_owned_parent(root, false)
        .map_err(|error| format!("Isolating temporary profile {}: {error}", root.display()))?;
    let appdata = root.join("appdata");
    match fs::symlink_metadata(&appdata) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Ok(meta) if meta.is_dir() && !is_reparse(&meta) => (),
        Ok(_) | Err(_) => return Ok(true),
    }
    let local = appdata.join("local");
    match fs::symlink_metadata(&local) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Ok(_) | Err(_) => Ok(true),
    }
}

fn isolate_blocked_scan_dir(root: &Path) -> Result<Option<PathBuf>, String> {
    if !scan_appdata_blocked(root)? {
        return Ok(None);
    }
    let home = root.join("session-home");
    fs::create_dir(&home)
        .map_err(|error| format!("Creating isolated session home {}: {error}", home.display()))?;
    Ok(Some(home))
}

fn clear_scanner_cache(root: &Path, timeout: Duration, interval: Duration) -> Result<(), String> {
    let appdata = root.join("appdata");
    let local = appdata.join("local");
    let nvidia = local.join("NVIDIA");
    let deadline = Instant::now() + timeout;
    loop {
        let attempt = check_owned_parent(root, false).and_then(|_| {
            if !check_owned_parent(&appdata, true)? {
                return Ok(());
            }
            if !check_owned_parent(&local, true)? {
                return remove_empty_dir(&appdata);
            }
            remove_owned_tree(&nvidia)
                .and_then(|()| match fs::symlink_metadata(&nvidia) {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                    Err(error) => Err(error),
                    Ok(_) => Err(io::Error::new(
                        io::ErrorKind::DirectoryNotEmpty,
                        "scanner cache directory still exists after cleanup",
                    )),
                })
                .and_then(|()| remove_empty_dir(&local))
                .and_then(|()| remove_empty_dir(&appdata))
        });
        match attempt {
            Ok(()) => return Ok(()),
            Err(error) => {
                if !is_transient_cleanup_error(&error) {
                    return Err(format!(
                        "Cleaning scanner cache {}: {error}",
                        nvidia.display()
                    ));
                }
                let now = Instant::now();
                if now >= deadline {
                    return Err(format!(
                        "Cleaning scanner cache {}: {error}",
                        nvidia.display()
                    ));
                }
                let remaining = deadline.saturating_duration_since(now);
                thread::sleep(interval.min(remaining));
            }
        }
    }
}

fn cleanup_tempdir(temp: TempDir, timeout: Duration, interval: Duration) -> Result<(), String> {
    let path = temp.path().to_path_buf();
    let deadline = Instant::now() + timeout;
    loop {
        let attempt = remove_owned_tree(&path).and_then(|()| match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
            Ok(_) => Err(io::Error::new(
                io::ErrorKind::DirectoryNotEmpty,
                "temporary profile directory still exists after cleanup",
            )),
        });
        match attempt {
            Ok(()) => {
                let _ = temp.keep();
                return Ok(());
            }
            Err(error) => {
                if !is_transient_cleanup_error(&error) {
                    let _ = temp.keep();
                    return Err(format!(
                        "Cleaning temporary profile {}: {error}",
                        path.display()
                    ));
                }
                let now = Instant::now();
                if now >= deadline {
                    let _ = temp.keep();
                    return Err(format!(
                        "Cleaning temporary profile {}: {error}",
                        path.display()
                    ));
                }
                let remaining = deadline.saturating_duration_since(now);
                thread::sleep(interval.min(remaining));
            }
        }
    }
}

fn directory(path: &Path, allow_missing: bool) -> Result<(), String> {
    let mut parts = path.components();
    if !matches!(parts.next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
        || parts.next() != Some(Component::RootDir)
        || !matches!(parts.next(), Some(Component::Normal(_)))
        || !parts.all(|part| matches!(part, Component::Normal(_)))
    {
        return Err("Use a fresh absolute directory on a local drive".into());
    }
    for entry in path.ancestors() {
        match fs::symlink_metadata(entry) {
            Ok(metadata) if metadata.is_dir() && metadata.file_attributes() & 0x400 == 0 => (),
            Err(error)
                if allow_missing
                    && entry == path
                    && error.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err("Refusing a profile link, missing parent or non-directory".into()),
        }
    }
    Ok(())
}

fn safe_profile(path: &Path) -> Result<(), String> {
    directory(path, true)?;
    if !path.exists() {
        fs::create_dir(path).map_err(|e| format!("Creating test profile: {e}"))?;
    }
    if fs::read_dir(path)
        .map_err(|e| e.to_string())?
        .next()
        .is_some()
    {
        return Err("Refusing a reused profile directory".into());
    }
    Ok(())
}

fn persistent(root: PathBuf) -> Result<Profile, String> {
    directory(&root, false)?;
    let lease = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .custom_flags(0x00200000)
        .open(root.join(".odin-lease"))
        .map_err(|_| "The Odin test profile is already open or unavailable.")?;
    if !lease
        .metadata()
        .is_ok_and(|m| m.is_file() && m.file_attributes() & 0x400 == 0)
    {
        return Err("Refusing a profile lock link".into());
    }
    for name in ["library-v1.json", "recovery", "gst-registry.bin"] {
        match fs::symlink_metadata(root.join(name)) {
            Ok(m) if m.file_attributes() & 0x400 == 0 && (name == "recovery") == m.is_dir() => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            _ => return Err("Refusing an unexpected file in the test profile".into()),
        }
    }
    Ok(Profile::Persistent {
        root,
        _lease: lease,
    })
}

fn ordinary() -> Result<Profile, String> {
    let mut path =
        PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("Missing Local AppData folder")?);
    directory(&path, false)?;
    for component in ["Odin", "TestShell", "test"] {
        path.push(component);
        match fs::create_dir(&path) {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e.to_string()),
        }
        directory(&path, false)?;
    }
    persistent(path)
}

fn workflow_folder(
    path: &Path,
    origin: &str,
    unclassified: bool,
    resume: bool,
) -> Result<Profile, String> {
    let marker = path.join("odin-fixture-v1");
    let scope = if unclassified { "ordinary pages\n" } else { "" };
    let token = format!("Odin synthetic session\n{origin}\n{scope}");
    if resume {
        directory(path, false)?;
        if !fs::symlink_metadata(&marker).is_ok_and(|m| {
            m.is_file() && m.file_attributes() & 0x400 == 0 && m.len() == token.len() as u64
        }) || fs::read(&marker).as_deref().ok() != Some(token.as_bytes())
        {
            return Err("Wrong fixture profile".into());
        }
    } else {
        safe_profile(path)?;
        let mut file = File::create_new(marker).map_err(|e| e.to_string())?;
        file.write_all(token.as_bytes())
            .and_then(|_| file.sync_all())
            .map_err(|e| e.to_string())?;
    }
    persistent(path.to_owned())
}

pub fn web_address(raw: &str) -> Result<String, String> {
    if raw.chars().any(char::is_control) || raw.contains('\\') || raw.trim() != raw {
        return Err("Use a web address without control characters or backslashes".into());
    }
    let url = Url::parse(raw).map_err(|e| e.to_string())?;
    if raw == "about:blank"
        || (matches!(url.scheme(), "http" | "https")
            && url.host_str().is_some()
            && url.port() != Some(0)
            && raw.split_once("://").is_some_and(|(_, path)| {
                !path.starts_with('/')
                    && !path
                        .split(['/', '?', '#'])
                        .next()
                        .unwrap_or("")
                        .contains('@')
            })
            && url.username().is_empty()
            && url.password().is_none())
    {
        Ok(url.to_string())
    } else {
        Err("Use an HTTP(S) address without credentials or about:blank".into())
    }
}

impl Options {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut values = BTreeMap::new();
        let mut urls = Vec::new();
        let mut args = args.into_iter();
        while let Some(name) = args.next() {
            let value = match name.as_str() {
                "--bench" | "--minimal" | "--resume-workflow" | "--unclassified-pages" => {
                    String::new()
                }
                "--policy" | "--profile-dir" | "--window" | "--width" | "--height" | "--url"
                | "--workflow-origin" => args
                    .next()
                    .filter(|s| !s.is_empty() && !s.starts_with("--"))
                    .ok_or_else(|| format!("Missing value for {name}"))?,
                _ => return Err(format!("Unknown launch option {name}")),
            };
            if name == "--url" {
                urls.push(web_address(&value)?);
            } else if values.insert(name.clone(), value).is_some() {
                return Err(format!("Repeated option {name}"));
            }
        }
        let value = |key: &str| values.get(key).map(String::as_str);
        let bench = values.contains_key("--bench");
        let workflow = value("--workflow-origin").map(str::to_owned);
        let resume = values.contains_key("--resume-workflow");
        let unclassified = values.contains_key("--unclassified-pages");
        let full = match value("--window").unwrap_or("minimal") {
            "minimal" => false,
            "full" if !values.contains_key("--minimal") && urls.is_empty() => true,
            _ => {
                return Err(
                    "Use --window minimal or --window full. Startup URLs require minimal mode."
                        .into(),
                )
            }
        };
        if let Some(origin) = workflow.as_deref() {
            let port = origin
                .strip_prefix("http://127.0.0.1:")
                .and_then(|s| s.parse::<u16>().ok())
                .unwrap_or(0);
            if bench || !full || port == 0 || origin != format!("http://127.0.0.1:{port}") {
                return Err(
                    "Workflow checks require a dedicated loopback origin and full window".into(),
                );
            }
        } else if resume || unclassified {
            return Err("An isolated workflow is required".into());
        }
        let automatic = match value("--policy").unwrap_or("off") {
            "on" => true,
            "off" => false,
            _ => return Err("Use --policy off or --policy on".into()),
        };
        let profile = value("--profile-dir").map(PathBuf::from);
        if workflow.is_some() && (profile.is_none() || automatic) {
            return Err("Workflow checks require a profile and policy off".into());
        }
        if bench && (profile.is_none() || !urls.is_empty()) {
            return Err("Benchmark requires a fresh profile and no startup URLs".into());
        }
        if !bench && workflow.is_none() && profile.is_some() {
            return Err("Profile path is test-only".into());
        }
        let dimension = |key: &str, default, min| {
            value(key)
                .map_or(Ok(default), str::parse::<u32>)
                .ok()
                .filter(|n| (min..=4096).contains(n))
                .ok_or_else(|| format!("Invalid dimension {key}"))
        };
        Ok(Self {
            bench,
            full,
            workflow,
            unclassified,
            resume,
            automatic,
            width: dimension("--width", 1280, 640)?,
            height: dimension("--height", 800, 420)?,
            urls,
            profile,
        })
    }

    pub fn profile(&self) -> Result<Profile, String> {
        match self.profile.as_ref() {
            Some(path) if self.workflow.is_some() => workflow_folder(
                path,
                self.workflow.as_deref().unwrap(),
                self.unclassified,
                self.resume,
            ),
            None if self.full => ordinary(),
            Some(path) => {
                safe_profile(path)?;
                Ok(Profile::Supplied(path.to_owned()))
            }
            None => tempfile::Builder::new()
                .prefix("odin-minimal-")
                .tempdir()
                .map(Profile::Fresh)
                .map_err(|e| e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &str) -> Result<Options, String> {
        Options::parse(args.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn launch_contract() {
        let args = parse("--minimal --url https://example.org --url about:blank").unwrap();
        assert_eq!(args.urls, ["https://example.org/", "about:blank"]);
        assert!(!args.automatic && !args.bench);
        for input in [
            "--bench",
            "--bench --bench --profile-dir x",
            "--profile-dir C:\\tmp",
            "--bench --profile-dir x --url https://example.org",
            "--window unavailable",
            "--width 639",
            "--height 4097",
            "--policy auto",
            "--policy on --policy off",
            "--url file:///a",
            "--url https://a:b@example.org",
            "--version --bench",
        ] {
            assert!(parse(input).is_err(), "{input}");
        }
    }

    #[test]
    fn workflow_scope_survives_processes_but_never_crosses_origins() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("fixture");
        let origin = "http://127.0.0.1:8190";
        let live = workflow_folder(&path, origin, true, false).unwrap();
        assert!(workflow_folder(&path, origin, true, true).is_err());
        drop(live);
        assert!(workflow_folder(&path, origin, false, true).is_err());
        assert!(workflow_folder(&path, "http://127.0.0.1:8191", true, true).is_err());
        assert!(workflow_folder(&path, origin, true, true).is_ok());
        assert!(workflow_folder(&path, origin, true, false).is_err());
        assert!(
            parse("--window full --workflow-origin http://127.0.0.1:8190 --profile-dir x").is_ok()
        );
        for input in [
            "--window full --minimal",
            "--window full --url https://example.org",
            "--window full --resume-workflow",
            "--window full --unclassified-pages",
            "--window full --workflow-origin http://example.org:7890 --profile-dir x",
            "--window full --workflow-origin http://127.0.0.1:1/path --profile-dir x",
            "--window full --workflow-origin http://127.0.0.1:7890 --profile-dir x --bench",
            "--window full --workflow-origin http://127.0.0.1:7890 --profile-dir x --policy on",
        ] {
            assert!(parse(input).is_err(), "{input}");
        }
    }

    #[test]
    fn profiles_are_local_new_and_empty() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("test profile");
        safe_profile(&dir).unwrap();
        fs::write(dir.join("existing"), b"keep").unwrap();
        assert!(safe_profile(&dir).is_err());
        assert_eq!(fs::read(dir.join("existing")).unwrap(), b"keep");
        for path in [
            r"C:\",
            r"\tmp",
            r"c:temp",
            r"\\server\share\a",
            r"\\?\C:\a",
            r"C:\a\..\b",
        ] {
            assert!(safe_profile(Path::new(path)).is_err(), "{path}");
        }
    }

    #[test]
    fn supplied_profile_is_never_deleted_on_cleanup() {
        let root = tempfile::tempdir().unwrap();
        let supplied = root.path().join("caller-profile");
        fs::create_dir(&supplied).unwrap();
        let marker = supplied.join("keep.txt");
        fs::write(&marker, b"caller-owned").unwrap();
        Profile::Supplied(supplied.clone()).cleanup().unwrap();
        assert_eq!(fs::read(&marker).unwrap(), b"caller-owned");
    }

    #[test]
    fn fresh_profile_retries_locked_file_and_leaves_sibling_untouched() {
        use std::os::windows::fs::OpenOptionsExt;

        let outer = tempfile::tempdir().unwrap();
        let sibling = outer.path().join("odin-minimal-existing");
        fs::create_dir(&sibling).unwrap();
        fs::write(sibling.join("stay.txt"), b"intact").unwrap();

        let temp = tempfile::Builder::new()
            .prefix("odin-minimal-")
            .tempdir_in(outer.path())
            .unwrap();
        let path = temp.path().to_path_buf();
        let nested = path
            .join("appdata")
            .join("local")
            .join("NVIDIA")
            .join("DXCache");
        fs::create_dir_all(&nested).unwrap();
        let locked = nested.join("shader.nvph");
        let handle = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .share_mode(0)
            .open(&locked)
            .unwrap();
        let releaser = thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            drop(handle);
        });
        cleanup_tempdir(temp, Duration::from_secs(3), Duration::from_millis(40)).unwrap();
        releaser.join().unwrap();
        assert_eq!(
            fs::symlink_metadata(&path).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(fs::read(sibling.join("stay.txt")).unwrap(), b"intact");
    }

    #[test]
    fn fresh_profile_bounded_failure_still_wipes_unlocked_browsing_data() {
        use std::os::windows::fs::OpenOptionsExt;

        let outer = tempfile::tempdir().unwrap();
        let sibling = outer.path().join("preexisting");
        fs::create_dir(&sibling).unwrap();
        fs::write(sibling.join("keep.txt"), b"stay").unwrap();

        let temp = tempfile::Builder::new()
            .prefix("odin-minimal-")
            .tempdir_in(outer.path())
            .unwrap();
        let path = temp.path().to_path_buf();
        let browsing = path.join("clientstorage").join("reg.sqlite");
        fs::create_dir_all(browsing.parent().unwrap()).unwrap();
        fs::write(&browsing, b"browsing-data").unwrap();
        let locked = path.join("NVIDIA").join("DXCache").join("busy.nvph");
        fs::create_dir_all(locked.parent().unwrap()).unwrap();
        let handle = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .share_mode(0)
            .open(&locked)
            .unwrap();
        let start = Instant::now();
        let result = cleanup_tempdir(temp, Duration::from_millis(200), Duration::from_millis(40));
        let elapsed = start.elapsed();
        assert!(result.is_err());
        assert!(elapsed >= Duration::from_millis(160) && elapsed < Duration::from_secs(2));
        assert_eq!(
            fs::symlink_metadata(&browsing).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(fs::read(sibling.join("keep.txt")).unwrap(), b"stay");
        drop(handle);
        fs::remove_dir_all(&path).unwrap();
        assert_eq!(
            fs::symlink_metadata(&path).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn persistent_profile_retains_its_scanner_cache() {
        let root = tempfile::tempdir().unwrap();
        let cache = root.path().join("appdata/local/NVIDIA/DXCache");
        fs::create_dir_all(&cache).unwrap();
        let marker = cache.join("keep");
        fs::write(&marker, b"owned").unwrap();
        let profile = persistent(root.path().to_owned()).unwrap();
        profile.finish_scan().unwrap();
        profile.cleanup().unwrap();
        assert_eq!(fs::read(marker).unwrap(), b"owned");
    }

    #[test]
    fn supplied_profile_finish_scan_leaves_appdata_and_markers_untouched() {
        let root = tempfile::tempdir().unwrap();
        let supplied = root.path().join("caller-profile");
        let nvidia = supplied
            .join("appdata")
            .join("local")
            .join("NVIDIA")
            .join("DXCache");
        let other = supplied.join("appdata").join("local").join("other");
        fs::create_dir_all(&nvidia).unwrap();
        fs::create_dir_all(&other).unwrap();
        let nv_marker = nvidia.join("shader.nvph");
        let other_marker = other.join("keep.txt");
        fs::write(&nv_marker, b"nv-cache").unwrap();
        fs::write(&other_marker, b"caller-owned").unwrap();
        let profile = Profile::Supplied(supplied);
        profile.finish_scan().unwrap();
        assert_eq!(fs::read(&nv_marker).unwrap(), b"nv-cache");
        assert_eq!(fs::read(&other_marker).unwrap(), b"caller-owned");
    }

    #[test]
    fn fresh_profile_finish_scan_clears_nvidia_cache_and_empty_parents_only() {
        use std::os::windows::fs::OpenOptionsExt;

        let temp = tempfile::Builder::new()
            .prefix("odin-minimal-")
            .tempdir()
            .unwrap();
        let path = temp.path().to_path_buf();
        let dxcache = path
            .join("appdata")
            .join("local")
            .join("NVIDIA")
            .join("DXCache");
        fs::create_dir_all(&dxcache).unwrap();
        let locked = dxcache.join("scan.nvph");
        let handle = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .share_mode(0)
            .open(&locked)
            .unwrap();
        let releaser = thread::spawn(move || {
            thread::sleep(Duration::from_millis(160));
            drop(handle);
        });
        clear_scanner_cache(&path, Duration::from_secs(3), Duration::from_millis(40)).unwrap();
        releaser.join().unwrap();
        assert_eq!(
            fs::symlink_metadata(path.join("appdata"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );

        let keep_dir = path.join("appdata").join("local").join("other");
        fs::create_dir_all(&dxcache).unwrap();
        fs::create_dir_all(&keep_dir).unwrap();
        fs::write(dxcache.join("scan2.nvph"), b"nv").unwrap();
        fs::write(keep_dir.join("stay.txt"), b"keep").unwrap();
        let profile = Profile::Fresh(temp);
        profile.finish_scan().unwrap();
        assert_eq!(
            fs::symlink_metadata(path.join("appdata").join("local").join("NVIDIA"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(fs::read(keep_dir.join("stay.txt")).unwrap(), b"keep");
        profile.cleanup().unwrap();
    }

    #[test]
    fn fresh_profile_finish_scan_reports_persistent_lock_failure() {
        use std::os::windows::fs::OpenOptionsExt;

        let temp = tempfile::Builder::new()
            .prefix("odin-minimal-")
            .tempdir()
            .unwrap();
        let path = temp.path().to_path_buf();
        let dxcache = path
            .join("appdata")
            .join("local")
            .join("NVIDIA")
            .join("DXCache");
        fs::create_dir_all(&dxcache).unwrap();
        let locked = dxcache.join("busy.nvph");
        let handle = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .share_mode(0)
            .open(&locked)
            .unwrap();
        let start = Instant::now();
        let result =
            clear_scanner_cache(&path, Duration::from_millis(200), Duration::from_millis(40));
        let elapsed = start.elapsed();
        assert!(result.is_err());
        assert!(elapsed >= Duration::from_millis(160) && elapsed < Duration::from_secs(2));
        drop(handle);
        Profile::Fresh(temp).cleanup().unwrap();
    }

    #[test]
    fn fresh_profile_finish_scan_uses_short_wait_and_final_cleanup_recovers_after_unlock() {
        use std::os::windows::fs::OpenOptionsExt;

        let temp = tempfile::Builder::new()
            .prefix("odin-minimal-")
            .tempdir()
            .unwrap();
        let path = temp.path().to_path_buf();
        let dxcache = path
            .join("appdata")
            .join("local")
            .join("NVIDIA")
            .join("DXCache");
        fs::create_dir_all(&dxcache).unwrap();
        let locked = dxcache.join("busy.nvph");
        let handle = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .share_mode(0)
            .open(&locked)
            .unwrap();
        let profile = Profile::Fresh(temp);
        let start = Instant::now();
        let result = profile.finish_scan();
        let elapsed = start.elapsed();
        assert!(result.is_err());
        assert!(elapsed >= Duration::from_millis(400) && elapsed < Duration::from_secs(2));
        drop(handle);
        profile.cleanup().unwrap();
        assert_eq!(
            fs::symlink_metadata(&path).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn scanner_cache_cleanup_refuses_reparse_parent_directories() {
        use std::process::Command;

        let outer = tempfile::tempdir().unwrap();
        let external = outer.path().join("external");
        let external_nvidia = external.join("NVIDIA").join("DXCache");
        fs::create_dir_all(&external_nvidia).unwrap();
        let keep = external_nvidia.join("keep.nvph");
        fs::write(&keep, b"do-not-delete").unwrap();

        let temp = tempfile::Builder::new()
            .prefix("odin-minimal-")
            .tempdir_in(outer.path())
            .unwrap();
        let appdata = temp.path().join("appdata");
        fs::create_dir_all(&appdata).unwrap();
        let local = appdata.join("local");
        let output = Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                local.to_str().unwrap(),
                external.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(output.status.success());

        let start = Instant::now();
        let result = clear_scanner_cache(
            temp.path(),
            Duration::from_secs(2),
            Duration::from_millis(50),
        );
        assert!(result.is_err());
        assert!(start.elapsed() < Duration::from_millis(500));
        assert_eq!(fs::read(&keep).unwrap(), b"do-not-delete");

        fs::remove_dir(&local).unwrap();
        let external_appdata = outer.path().join("external-appdata");
        let external_appdata_nvidia = external_appdata
            .join("local")
            .join("NVIDIA")
            .join("DXCache");
        fs::create_dir_all(&external_appdata_nvidia).unwrap();
        let keep2 = external_appdata_nvidia.join("keep2.nvph");
        fs::write(&keep2, b"stay").unwrap();
        fs::remove_dir(&appdata).unwrap();
        let output2 = Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                appdata.to_str().unwrap(),
                external_appdata.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(output2.status.success());

        let start2 = Instant::now();
        let result2 = clear_scanner_cache(
            temp.path(),
            Duration::from_secs(2),
            Duration::from_millis(50),
        );
        assert!(result2.is_err());
        assert!(start2.elapsed() < Duration::from_millis(500));
        assert_eq!(fs::read(&keep2).unwrap(), b"stay");

        Profile::Fresh(temp).cleanup().unwrap();
        assert_eq!(fs::read(&keep2).unwrap(), b"stay");
    }

    fn fresh_in(dir: Option<&Path>) -> Profile {
        let mut builder = tempfile::Builder::new();
        builder.prefix("odin-minimal-");
        Profile::Fresh(match dir {
            Some(parent) => builder.tempdir_in(parent).unwrap(),
            None => builder.tempdir().unwrap(),
        })
    }

    fn make_junction(link: &Path, target: &Path) {
        let output = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                link.to_str().unwrap(),
                target.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(output.status.success());
    }

    fn assert_isolated_empty_home(profile: &Profile) {
        let home = profile.isolate_blocked_scan().unwrap().unwrap();
        assert_eq!(home, profile.path().join("session-home"));
        let meta = fs::symlink_metadata(&home).unwrap();
        assert!(meta.is_dir() && !is_reparse(&meta));
        assert!(fs::read_dir(&home).unwrap().next().is_none());
    }

    fn assert_no_session_home(profile: &Profile) {
        assert_eq!(profile.isolate_blocked_scan().unwrap(), None);
        assert_eq!(
            fs::symlink_metadata(profile.path().join("session-home"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn isolate_blocked_scan_handles_missing_cleared_sibling_and_locked_fresh_profiles() {
        let clean = fresh_in(None);
        assert_no_session_home(&clean);
        fs::create_dir_all(clean.path().join("appdata/other")).unwrap();
        assert_no_session_home(&clean);
        clean.cleanup().unwrap();

        let cleared = fresh_in(None);
        let cache = cleared.path().join("appdata/local/NVIDIA/DXCache");
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join("scan.nvph"), b"nv").unwrap();
        cleared.finish_scan().unwrap();
        assert_no_session_home(&cleared);
        cleared.cleanup().unwrap();

        let sibling = fresh_in(None);
        let sibling_root = sibling.path().to_path_buf();
        let cache = sibling_root.join("appdata/local/NVIDIA/DXCache");
        let other = sibling_root.join("appdata/local/other");
        fs::create_dir_all(&cache).unwrap();
        fs::create_dir_all(&other).unwrap();
        fs::write(cache.join("scan.nvph"), b"nv").unwrap();
        fs::write(other.join("stay.txt"), b"keep").unwrap();
        sibling.finish_scan().unwrap();
        assert_isolated_empty_home(&sibling);
        sibling.cleanup().unwrap();
        assert_eq!(
            fs::symlink_metadata(&sibling_root).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );

        let locked = fresh_in(None);
        let locked_root = locked.path().to_path_buf();
        let cache = locked_root.join("appdata/local/NVIDIA/DXCache");
        fs::create_dir_all(&cache).unwrap();
        let handle = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .share_mode(0)
            .open(cache.join("busy.nvph"))
            .unwrap();
        assert!(locked.finish_scan().is_err());
        assert_isolated_empty_home(&locked);
        assert!(locked.isolate_blocked_scan().is_err());
        drop(handle);
        locked.cleanup().unwrap();
        assert_eq!(
            fs::symlink_metadata(&locked_root).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn isolate_blocked_scan_rejects_preplanted_home_and_never_traverses_junctions() {
        let outer = tempfile::tempdir().unwrap();
        for is_dir in [true, false] {
            let profile = fresh_in(Some(outer.path()));
            fs::create_dir_all(profile.path().join("appdata/local")).unwrap();
            let home = profile.path().join("session-home");
            if is_dir {
                fs::create_dir(&home).unwrap();
                fs::write(home.join("sentinel.txt"), b"preplanted").unwrap();
            } else {
                fs::write(&home, b"file").unwrap();
            }
            assert!(profile.isolate_blocked_scan().is_err());
            if is_dir {
                assert_eq!(fs::read(home.join("sentinel.txt")).unwrap(), b"preplanted");
            }
            profile.cleanup().unwrap();
        }

        let external = outer.path().join("external-empty");
        fs::create_dir(&external).unwrap();
        let marker = external.join("stay.txt");
        fs::write(&marker, b"untouched").unwrap();
        for kind in ["appdata_junction", "appdata_file", "local_junction"] {
            let profile = fresh_in(Some(outer.path()));
            match kind {
                "appdata_junction" => make_junction(&profile.path().join("appdata"), &external),
                "appdata_file" => fs::write(profile.path().join("appdata"), b"not-a-dir").unwrap(),
                _ => {
                    fs::create_dir(profile.path().join("appdata")).unwrap();
                    make_junction(&profile.path().join(r"appdata\local"), &external);
                }
            }
            assert_isolated_empty_home(&profile);
            profile.cleanup().unwrap();
            assert_eq!(fs::read(&marker).unwrap(), b"untouched");
        }

        let root_junction = outer.path().join("root-junction");
        make_junction(&root_junction, &external);
        assert!(isolate_blocked_scan_dir(&root_junction).is_err());
        fs::remove_dir(&root_junction).unwrap();
        assert_eq!(fs::read(&marker).unwrap(), b"untouched");
    }

    #[test]
    fn isolate_blocked_scan_leaves_supplied_and_persistent_profiles_untouched() {
        let root = tempfile::tempdir().unwrap();
        for (name, file, persist) in [
            ("caller-profile", "shader.nvph", false),
            ("persistent-profile", "keep", true),
        ] {
            let dir = root.path().join(name);
            let cache = dir.join("appdata/local/NVIDIA/DXCache");
            fs::create_dir_all(&cache).unwrap();
            let marker = cache.join(file);
            fs::write(&marker, b"owned").unwrap();
            let profile = if persist {
                persistent(dir).unwrap()
            } else {
                Profile::Supplied(dir)
            };
            assert_no_session_home(&profile);
            assert_eq!(fs::read(&marker).unwrap(), b"owned");
            profile.cleanup().unwrap();
            assert_eq!(fs::read(&marker).unwrap(), b"owned");
        }
        assert_eq!(
            Profile::Supplied(root.path().join("nonexistent-supplied"))
                .isolate_blocked_scan()
                .unwrap(),
            None
        );
    }
}
