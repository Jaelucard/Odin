use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::thread;
use std::time::{Duration, Instant};

use tempfile::TempDir;
use url::Url;

const TRANSIENT_WINERRORS: [i32; 5] = [5, 32, 33, 145, 1224];
const CLEANUP_TIMEOUT: Duration = Duration::from_secs(10);
const CLEANUP_INTERVAL: Duration = Duration::from_millis(100);

pub struct Options {
    pub bench: bool,
    pub automatic: bool,
    pub width: u32,
    pub height: u32,
    pub urls: Vec<String>,
    profile: Option<PathBuf>,
}

pub enum Profile {
    Fresh(TempDir),
    Supplied(PathBuf),
}

impl Profile {
    pub fn path(&self) -> &Path {
        match self {
            Self::Fresh(temp) => temp.path(),
            Self::Supplied(dir) => dir,
        }
    }

    pub fn finish_scan(&self) -> Result<(), String> {
        if let Self::Fresh(temp) = self {
            return clear_scanner_cache(temp.path(), CLEANUP_TIMEOUT, CLEANUP_INTERVAL);
        }
        Ok(())
    }

    pub fn cleanup(self) -> Result<(), String> {
        match self {
            Self::Fresh(temp) => cleanup_tempdir(temp, CLEANUP_TIMEOUT, CLEANUP_INTERVAL),
            Self::Supplied(_) => Ok(()),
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
    let is_reparse = meta.file_type().is_symlink() || meta.file_attributes() & 0x400 != 0;
    if is_reparse {
        let result = if meta.is_dir() {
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

fn clear_scanner_cache(root: &Path, timeout: Duration, interval: Duration) -> Result<(), String> {
    let appdata = root.join("appdata");
    let local = appdata.join("local");
    let nvidia = local.join("NVIDIA");
    let deadline = Instant::now() + timeout;
    loop {
        let attempt = remove_owned_tree(&nvidia)
            .and_then(|()| match fs::symlink_metadata(&nvidia) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error),
                Ok(_) => Err(io::Error::new(
                    io::ErrorKind::DirectoryNotEmpty,
                    "scanner cache directory still exists after cleanup",
                )),
            })
            .and_then(|()| remove_empty_dir(&local))
            .and_then(|()| remove_empty_dir(&appdata));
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

fn safe_profile(path: &Path) -> Result<(), String> {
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
            Err(error) if entry == path && error.kind() == std::io::ErrorKind::NotFound => (),
            _ => return Err("Refusing a profile link, missing parent or non-directory".into()),
        }
    }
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

pub fn web_address(raw: &str) -> Result<String, String> {
    let url = Url::parse(raw).map_err(|e| e.to_string())?;
    if raw == "about:blank"
        || (matches!(url.scheme(), "http" | "https")
            && url.host_str().is_some()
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
                "--bench" | "--minimal" => String::new(),
                "--policy" | "--profile-dir" | "--window" | "--width" | "--height" | "--url" => {
                    args.next()
                        .filter(|s| !s.is_empty() && !s.starts_with("--"))
                        .ok_or_else(|| format!("Missing value for {name}"))?
                }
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
        if value("--window").unwrap_or("minimal") != "minimal" {
            return Err("This build supports --window minimal".into());
        }
        let automatic = match value("--policy").unwrap_or("off") {
            "on" => true,
            "off" => false,
            _ => return Err("Use --policy off or --policy on".into()),
        };
        let profile = value("--profile-dir").map(PathBuf::from);
        if bench && (profile.is_none() || !urls.is_empty()) {
            return Err("Benchmark requires a fresh profile and no startup URLs".into());
        }
        if !bench && profile.is_some() {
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
            automatic,
            width: dimension("--width", 1280, 640)?,
            height: dimension("--height", 800, 420)?,
            urls,
            profile,
        })
    }

    pub fn profile(&self) -> Result<Profile, String> {
        match self.profile.as_ref() {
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
}
