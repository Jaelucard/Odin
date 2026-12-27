use crate::{
    matches_navigation, model::origin, Ack, Error, Keep, Navigation, Outcome, PageCommand,
    PageEvent, PageKey, RecordKind, Recovery, Rules, Scope, Tab, RECOVERY_VERSION,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

/// Persist metadata, never visibility, current activity, a request body or live form data.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SessionPage {
    pub record: Recovery,
    pub navigation: Navigation,
    pub keep: Option<Keep>,
    pub pinned: bool,
}

impl SessionPage {
    pub fn from_tab(tab: &Tab) -> Result<Self, Error> {
        Ok(Self {
            record: Recovery::from_tab(tab)?,
            navigation: tab.navigation,
            keep: tab.keep,
            pinned: tab.pinned,
        })
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Session {
    pub pages: Vec<SessionPage>,
    pub selected: Option<PageKey>,
    pub rules: Rules,
}

impl Session {
    fn validate(&self, profile: &str) -> Result<(), Error> {
        self.rules.validate()?;
        let mut keys = BTreeSet::new();
        for page in &self.pages {
            page.record.validate(profile)?;
            if !keys.insert(&page.record.key) {
                return Err(Error::Conflict);
            }
        }
        if self.selected.as_ref().is_some_and(|k| !keys.contains(k)) {
            return Err(Error::InvalidRecord);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    kind: RecordKind,
    record: Recovery,
    navigation: Navigation,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    profile: String,
    entries: BTreeMap<String, Entry>,
    session: Session,
    // Persist reservations before dispatch so a retry after a crash cannot
    // accept the previous process's completion for the same target.
    generations: BTreeMap<String, u64>,
}

impl Snapshot {
    fn validate(&self, profile: &str) -> Result<(), Error> {
        if self.version != RECOVERY_VERSION {
            return Err(Error::UnsupportedVersion);
        }
        if self.profile != profile {
            return Err(Error::WrongProfile);
        }
        self.session.validate(profile)?;
        for (tab, entry) in &self.entries {
            let record = &entry.record;
            record.validate(profile)?;
            if *tab != record.key.tab || self.generation(&record.key) < record.generation {
                return Err(Error::InvalidRecord);
            }
            if entry.navigation != Navigation::Get || origin(&record.url).is_none() {
                return Err(Error::UnsafeNavigation);
            }
        }
        if self
            .session
            .pages
            .iter()
            .any(|p| self.generation(&p.record.key) < p.record.generation)
        {
            return Err(Error::InvalidRecord);
        }
        Ok(())
    }

    fn generation(&self, key: &PageKey) -> u64 {
        self.generations.get(&key.tab).copied().unwrap_or_default()
    }
}

/// One exclusive writer per regular profile. On restart, only the committed
/// snapshot is authoritative. An in-flight attempt never survives process death.
pub struct Store {
    _lock: File,
    path: PathBuf,
    state: Snapshot,
    pending: BTreeMap<String, PageCommand>,
}

impl Store {
    pub fn open(root: impl AsRef<Path>, profile: &str, scope: Scope) -> Result<Self, Error> {
        if scope == Scope::Private {
            return Err(Error::Private);
        }
        if profile.is_empty() {
            return Err(Error::InvalidRecord);
        }
        // Encode every byte. Profile IDs cannot become paths or alias one
        // another through filesystem case folding or reserved device names.
        let slug: String = profile.bytes().map(|b| format!("{b:02x}")).collect();
        let root = root.as_ref();
        fs::create_dir_all(root)?;
        let path = fs::canonicalize(root)?.join(format!("odin-{slug}.json"));
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.try_lock().map_err(io::Error::from)?;
        let state: Snapshot = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Snapshot {
                version: RECOVERY_VERSION,
                profile: profile.to_owned(),
                entries: BTreeMap::new(),
                session: Session::default(),
                generations: BTreeMap::new(),
            },
            Err(e) => return Err(e.into()),
        };
        state.validate(profile)?;
        Ok(Self {
            _lock: lock,
            path,
            state,
            pending: BTreeMap::new(),
        })
    }

    fn check(&self, key: &PageKey) -> Result<(), Error> {
        if self.state.profile != key.profile {
            return Err(Error::WrongProfile);
        }
        if !key.valid() {
            return Err(Error::InvalidRecord);
        }
        Ok(())
    }

    fn commit(&mut self, next: Snapshot) -> Result<(), Error> {
        next.validate(&self.state.profile)?;
        let bytes = serde_json::to_vec(&next)?;
        // The profile lock serializes staging. An interrupted, partial .next
        // file is never read or promoted during open.
        let staged = self.path.with_extension("next");
        let mut file = match File::create_new(&staged) {
            Ok(file) => file,
            // Never truncate through a stale staging path. Only unlink an
            // abandoned regular file in this store's reserved location.
            Err(e)
                if e.kind() == io::ErrorKind::AlreadyExists
                    && staged.symlink_metadata()?.is_file() =>
            {
                fs::remove_file(&staged)?;
                File::create_new(&staged)?
            }
            Err(e) => return Err(e.into()),
        };
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(staged, &self.path)?;
        self.state = next;
        // A barrier failure still returns an error. Never release on error.
        #[cfg(unix)]
        File::open(self.path.parent().ok_or(Error::InvalidRecord)?)?.sync_all()?;
        #[cfg(not(unix))]
        file.sync_all()?;
        Ok(())
    }

    /// Persist a known GET before considering any release. This function alone
    /// does not authorize dropping a view. Use Policy::prepare_unload for pressure.
    pub fn save(
        &mut self,
        record: Recovery,
        kind: RecordKind,
        source: Navigation,
    ) -> Result<(), Error> {
        record.validate(&self.state.profile)?;
        if source != Navigation::Get || origin(&record.url).is_none() {
            return Err(Error::UnsafeNavigation);
        }
        let key = &record.key;
        if record.generation < self.state.generation(key) {
            return Err(Error::Stale);
        }
        if self.pending.contains_key(&key.tab) || self.pending.values().any(|p| p.key == *key) {
            return Err(Error::Conflict);
        }
        if let Some(old) = self.state.entries.get(&key.tab) {
            // The live page may now be an error or sign-in page from a failed
            // restore. A later generation must never replace the saved intent.
            if old.kind != kind
                || old.record.generation != record.generation
                || (kind != RecordKind::Unload && old.record != record)
            {
                return Err(Error::Conflict);
            }
            if old.record.url != record.url {
                return Err(Error::Stale);
            }
        }
        let mut next = self.state.clone();
        next.generations.insert(key.tab.clone(), record.generation);
        if kind == RecordKind::Unload {
            if let Some(page) = next.session.pages.iter_mut().find(|p| p.record.key == *key) {
                page.record = record.clone();
                page.navigation = source;
            }
        }
        next.entries.insert(
            key.tab.clone(),
            Entry {
                kind,
                record,
                navigation: source,
            },
        );
        self.commit(next)
    }

    pub fn read(&self, key: &PageKey) -> Result<Option<&Recovery>, Error> {
        self.check(key)?;
        Ok(self.state.entries.get(&key.tab).map(|entry| &entry.record))
    }

    pub fn entries(&self) -> impl Iterator<Item = (RecordKind, &Recovery)> {
        self.state.entries.values().map(|e| (e.kind, &e.record))
    }

    pub fn next_generation(&self, target: &PageKey) -> Result<u64, Error> {
        self.check(target)?;
        self.state
            .generation(target)
            .checked_add(1)
            .ok_or(Error::GenerationExhausted)
    }

    /// Bind the source entry to a specific live target. An unloaded page resumes
    /// in place. Visit Later can open in a fresh tab in the same profile.
    pub fn begin_restore(
        &mut self,
        saved: &PageKey,
        target: &PageKey,
        generation: u64,
    ) -> Result<PageCommand, Error> {
        self.check(saved)?;
        self.check(target)?;
        let entry = self.state.entries.get(&saved.tab).ok_or(Error::Missing)?;
        if saved != target
            && (entry.kind == RecordKind::Unload || self.state.entries.contains_key(&target.tab))
        {
            return Err(Error::Conflict);
        }
        if self
            .pending
            .iter()
            .any(|(id, c)| id != &saved.tab && c.key == *target)
        {
            return Err(Error::Conflict);
        }
        if generation < self.next_generation(target)? {
            return Err(Error::Stale);
        }
        let command = entry.record.restore(target, generation);
        let mut next = self.state.clone();
        next.generations.insert(target.tab.clone(), generation);
        self.commit(next)?;
        self.pending.insert(saved.tab.clone(), command.clone());
        Ok(command)
    }

    /// Call before closing the target, superseding it, or abandoning a restore.
    pub fn cancel(&mut self, target: &PageKey) {
        self.pending.retain(|_, command| command.key != *target);
    }

    /// Only a verified terminal event for the current attempt may consume data.
    pub fn ack(
        &mut self,
        saved: &PageKey,
        event: &PageEvent,
        confirmed: bool,
    ) -> Result<Ack, Error> {
        self.check(saved)?;
        let Some(expected) = self.pending.get(&saved.tab) else {
            return Ok(Ack::Ignored);
        };
        if event.command != *expected
            || matches!(event.outcome, Outcome::Started | Outcome::Updated)
        {
            return Ok(Ack::Ignored);
        }
        let outcome = if !matches_navigation(expected, event, confirmed) {
            Ack::Retained
        } else if self
            .state
            .entries
            .get(&saved.tab)
            .ok_or(Error::Missing)?
            .kind
            == RecordKind::Permanent
        {
            Ack::Permanent
        } else {
            let mut next = self.state.clone();
            next.entries.remove(&saved.tab);
            self.commit(next)?;
            Ack::Consumed
        };
        self.pending.remove(&saved.tab);
        Ok(outcome)
    }

    pub fn session(&self) -> &Session {
        &self.state.session
    }

    /// Checkpoint the ordered regular tab list, selection and per-profile rules.
    pub fn save_session(&mut self, session: Session) -> Result<(), Error> {
        session.validate(&self.state.profile)?;
        let mut next = self.state.clone();
        for page in &session.pages {
            let record = &page.record;
            if record.generation < self.state.generation(&record.key) {
                return Err(Error::Stale);
            }
            next.generations
                .insert(record.key.tab.clone(), record.generation);
        }
        // A full checkpoint is also evidence of closures and superseding
        // navigations. Invalidate those attempts even if the write later fails.
        self.pending.retain(|_, command| {
            session.pages.iter().any(|p| {
                p.record.key == command.key
                    && p.record.generation == command.generation
                    && command.url.as_ref() == Some(&p.record.url)
                    && p.navigation == Navigation::Get
            })
        });
        next.session = session;
        self.commit(next)
    }

    /// Recreate every shell from session().pages. Dispatch only the returned
    /// commands. Forms, unknown provenance and unsafe schemes remain placeholders.
    pub fn restart(&mut self) -> Result<Vec<PageCommand>, Error> {
        self.pending.clear();
        self.start_session_pages(None)
    }

    /// A user selected a deferred session shell. Start just that page and
    /// atomically checkpoint the selection and its new generation.
    pub fn activate(&mut self, key: &PageKey) -> Result<PageCommand, Error> {
        self.check(key)?;
        self.start_session_pages(Some(key))?
            .pop()
            .ok_or(Error::Missing)
    }

    fn start_session_pages(
        &mut self,
        activation: Option<&PageKey>,
    ) -> Result<Vec<PageCommand>, Error> {
        let mut next = self.state.clone();
        let mut starts = vec![];
        for page in &mut next.session.pages {
            let record = &mut page.record;
            let wanted = match activation {
                Some(key) => key == &record.key,
                None => {
                    self.state.session.selected.as_ref() == Some(&record.key)
                        || self.state.session.rules.resolve(&record.url, page.keep)
                            == Keep::KeepRunning
                }
            };
            if !wanted {
                continue;
            }
            if page.navigation != Navigation::Get || origin(&record.url).is_none() {
                if activation.is_some() {
                    return Err(Error::UnsafeNavigation);
                }
                continue;
            }
            record.generation = self.next_generation(&record.key)?;
            next.generations
                .insert(record.key.tab.clone(), record.generation);
            starts.push(record.restore(&record.key, record.generation));
        }
        if !starts.is_empty() {
            if let Some(key) = activation {
                next.session.selected = Some(key.clone());
                self.cancel(key);
            }
            self.commit(next)?;
        }
        for command in &starts {
            let tab = &command.key.tab;
            if self.state.entries.get(tab).is_some_and(|e| {
                e.kind == RecordKind::Unload && Some(&e.record.url) == command.url.as_ref()
            }) {
                self.pending.insert(tab.clone(), command.clone());
            }
        }
        Ok(starts)
    }
}
