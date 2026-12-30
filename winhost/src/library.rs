use crate::cli::web_address;
use crate::recovery_ffi::Key;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::{ErrorKind, Write};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::core::GUID;
use windows_sys::Win32::System::Com::CoCreateGuid;

pub fn identifier() -> Result<String, String> {
    let mut id = GUID::from_u128(0);
    if unsafe { CoCreateGuid(&mut id) } < 0 {
        return Err("Windows could not assign a new page identifier".into());
    }
    let tail = u64::from_be_bytes(id.data4);
    Ok(format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        id.data1,
        id.data2,
        id.data3,
        tail >> 48,
        tail & 0xffff_ffff_ffff
    ))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Link {
    pub id: String,
    pub url: String,
    pub title: String,
    pub bookmark: bool,
    pub permanent: bool,
    pub folder: Vec<String>,
    pub tags: Vec<String>,
    profile: String,
    icon: String,
    last_visit: f64,
    visits: u32,
    history: Vec<String>,
    scroll_y: Option<f64>,
    source_key: Option<Key>,
    source_generation: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_identity: Option<String>,
}

impl Link {
    pub fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        query.is_empty()
            || self.title.to_lowercase().contains(&query)
            || self.url.to_lowercase().contains(&query)
            || self.folder.join("/").to_lowercase().contains(&query)
            || self
                .tags
                .iter()
                .any(|tag| tag.to_lowercase().contains(&query))
    }

    pub fn confirms(&self, tab: &str, generation: u64, url: &str) -> bool {
        !self.bookmark
            && self.source_key.as_ref() == Some(&Key::test(tab))
            && self.source_generation == Some(generation)
            && self.url == url
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Archive {
    version: u32,
    records: Vec<Link>,
}

pub struct Library {
    file: PathBuf,
    origin: Option<String>,
    records: Vec<Link>,
    blocked: bool,
}

impl Library {
    pub fn open(root: &Path, origin: Option<&str>) -> Result<Self, String> {
        let mut library = Self {
            file: root.join("library-v1.json"),
            origin: origin.map(Into::into),
            records: Vec::new(),
            blocked: false,
        };
        library.records = library.read()?;
        Ok(library)
    }

    pub fn records(&self) -> &[Link] {
        &self.records
    }

    pub fn get(&self, id: &str) -> Result<&Link, String> {
        self.records
            .iter()
            .find(|row| row.id == id)
            .ok_or("Unknown library item".into())
    }

    fn allowed(&self, url: &str) -> bool {
        url != "about:blank"
            && web_address(url).is_ok()
            && self
                .origin
                .as_ref()
                .is_none_or(|origin| url.starts_with(&format!("{origin}/page/")))
    }

    fn read(&self) -> Result<Vec<Link>, String> {
        let invalid = "Cannot verify the saved library. Its file has been left alone.";
        match fs::symlink_metadata(&self.file) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Ok(m) if m.is_file() && m.file_attributes() & 0x400 == 0 => (),
            _ => return Err(invalid.into()),
        }
        let data = fs::read(&self.file).map_err(|_| invalid)?;
        let archive: Archive = serde_json::from_slice(&data).map_err(|_| invalid)?;
        let mut ids = HashSet::new();
        if archive.version != 1
            || !archive.records.iter().all(|link| {
                !link.id.is_empty()
                    && ids.insert(&link.id)
                    && self.allowed(&link.url)
                    && link.profile == "test"
                    && !link.title.contains('\0')
                    && link
                        .source_key
                        .as_ref()
                        .is_none_or(|key| key.profile == link.profile)
                    && link.source_key.is_some() == link.source_generation.is_some()
                    && link.source_generation != Some(0)
            })
        {
            return Err(invalid.into());
        }
        Ok(archive.records)
    }

    fn persist(&mut self, records: Vec<Link>) -> Result<(), String> {
        let unconfirmed = "Library changes could not be confirmed. Open pages have been kept.";
        if self.blocked || self.read()? != self.records {
            return Err("The library changed on disk. Reopen this window before saving.".into());
        }
        let archive = Archive {
            version: 1,
            records,
        };
        let bytes = serde_json::to_vec(&archive).map_err(|e| e.to_string())?;
        let mut temp = tempfile::NamedTempFile::new_in(self.file.parent().ok_or(unconfirmed)?)
            .map_err(|e| e.to_string())?;
        temp.write_all(&bytes)
            .and_then(|_| temp.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        let file = temp.persist(&self.file).map_err(|e| e.to_string())?;
        self.blocked = true;
        file.sync_all().map_err(|_| unconfirmed)?;
        drop(file);
        if fs::read(&self.file).map_err(|_| unconfirmed)? != bytes
            || self.read()? != archive.records
        {
            return Err(unconfirmed.into());
        }
        self.records = archive.records;
        self.blocked = false;
        Ok(())
    }

    pub fn add(
        &mut self,
        url: &str,
        title: &str,
        bookmark: bool,
        source: Option<(&str, u64)>,
    ) -> Result<String, String> {
        self.save(url, title, bookmark, source, None)
    }

    pub fn save(
        &mut self,
        url: &str,
        title: &str,
        bookmark: bool,
        source: Option<(&str, u64)>,
        read_identity: Option<String>,
    ) -> Result<String, String> {
        if !self.allowed(url)
            || title.contains('\0')
            || (read_identity.is_some() && source.is_none())
            || source.is_some_and(|(id, n)| id.is_empty() || n == 0 || bookmark)
        {
            return Err("Only a valid web link can be saved.".into());
        }
        if self
            .records
            .iter()
            .any(|r| r.url == url && r.bookmark == bookmark)
        {
            return Err("That link is already saved. The original page is still open.".into());
        }
        let id = identifier()?;
        let mut records = self.records.clone();
        records.push(Link {
            id: id.clone(),
            profile: "test".into(),
            url: url.into(),
            title: if title.trim().is_empty() { url } else { title }.into(),
            bookmark,
            permanent: bookmark,
            icon: "globe".into(),
            last_visit: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as f64
                - 978307200.0,
            visits: 0,
            history: vec![],
            scroll_y: None,
            folder: vec![],
            tags: vec![],
            source_key: source.map(|(id, _)| Key::test(id)),
            source_generation: source.map(|(_, n)| n),
            read_identity,
        });
        self.persist(records)?;
        Ok(id)
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        self.get(id)?;
        self.persist(
            self.records
                .iter()
                .filter(|entry| entry.id != id)
                .cloned()
                .collect(),
        )
    }

    pub fn edit(&mut self, id: &str, action: impl FnOnce(&mut Link)) -> Result<(), String> {
        let mut records = self.records.clone();
        let entry = records
            .iter_mut()
            .find(|entry| entry.id == id)
            .ok_or("Unknown library item")?;
        action(entry);
        self.persist(records)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_checks_the_source_even_after_relaunch() {
        let folder = tempfile::tempdir().unwrap();
        let origin = "http://127.0.0.1:8080";
        let url = &format!("{origin}/page/t19");
        let mut lib = Library::open(folder.path(), Some(origin)).unwrap();
        assert!(lib
            .add("http://localhost:8080/page/t19", "", false, None)
            .is_err());
        let key = lib.add(url, "A page", false, Some(("tab", 3))).unwrap();
        assert!(lib.add(url, "Another label", false, None).is_err());
        let bookmark = lib.add(url, "Saved", true, None).unwrap();
        lib.edit(&key, |item| item.tags.push("Trip".into()))
            .unwrap();
        let mut restored = Library::open(folder.path(), Some(origin)).unwrap();
        let row = restored.get(&key).unwrap();
        assert!(row.matches("TRIP"));
        assert!(row.confirms("tab", 3, url));
        assert!(!row.confirms("tab", 4, url));
        restored.remove(&key).unwrap();
        assert!(!restored.get(&bookmark).unwrap().confirms("tab", 3, url));
        assert!(lib.remove(&bookmark).is_err());
        assert!(Library::open(folder.path(), Some("http://127.0.0.1:9999")).is_err());
    }

    #[test]
    fn failed_read_never_discards_an_existing_library() {
        let folder = tempfile::tempdir().unwrap();
        let mut lib = Library::open(folder.path(), None).unwrap();
        fs::write(&lib.file, b"not a library").unwrap();
        assert!(lib
            .add("https://example.org/", "test", false, None)
            .is_err());
        assert!(Library::open(folder.path(), None).is_err());
        assert_eq!(fs::read(&lib.file).unwrap(), b"not a library");
    }
}
