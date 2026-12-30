use crate::{
    model::origin, scheduler::Scheduler, Activity, Batch, Error, Keep, Kind, Load, Navigation,
    PageCommand, PageEvent, PageKey, Pressure, RecordKind, Recovery, Store, Tab,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One profile's rules. A site is an exact scheme, host and port.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    pub global: Keep,
    sites: BTreeMap<String, Keep>,
}

impl Rules {
    pub fn set_site(&mut self, url: &str, setting: Option<Keep>) -> Result<(), Error> {
        let site = origin(url).ok_or(Error::UnsafeNavigation)?;
        if let Some(keep) = setting {
            self.sites.insert(site, keep);
        } else {
            self.sites.remove(&site);
        }
        Ok(())
    }

    pub fn resolve(&self, url: &str, tab: Option<Keep>) -> Keep {
        self.resolve_site(origin(url).as_deref(), tab)
    }

    fn resolve_site(&self, site: Option<&str>, tab: Option<Keep>) -> Keep {
        tab.or_else(|| self.sites.get(site?).copied())
            .unwrap_or(self.global)
    }

    pub(crate) fn validate(&self) -> Result<(), Error> {
        if self
            .sites
            .keys()
            .any(|site| origin(site).as_ref() != Some(site))
        {
            return Err(Error::InvalidRecord);
        }
        Ok(())
    }
}

/// Use one policy per regular profile. The switch defaults off for baseline runs.
#[derive(Default)]
pub struct Policy {
    enabled: bool,
    pub rules: Rules,
    scheduler: Scheduler,
}

impl Policy {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            ..Self::default()
        }
    }

    pub fn from_store(enabled: bool, store: &Store) -> Self {
        Self {
            enabled,
            rules: store.session().rules.clone(),
            ..Self::default()
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// Accept only ordinary new background opens, never restores or submissions.
    pub fn enqueue(&mut self, command: PageCommand, source: Navigation) -> Result<(), Error> {
        self.scheduler.enqueue(command, source)
    }

    /// Pass a monotonic millisecond sample. With policy off, pending opens pass through.
    pub fn pump(&mut self, now_ms: u64, pressure: Pressure) -> Batch {
        self.scheduler.pump(now_ms, pressure, self.enabled)
    }

    /// Dispatch the returned open now, even under critical pressure.
    pub fn select(&mut self, key: &PageKey, generation: u64) -> Option<PageCommand> {
        self.scheduler.take(key, generation)
    }

    /// Call on close or superseding navigation before processing new events.
    pub fn forget(&mut self, key: &PageKey, generation: u64) {
        self.scheduler.take(key, generation);
    }

    pub fn finish(&mut self, event: &PageEvent) {
        self.scheduler.finish(event);
    }

    fn eligible_setting(&self, tab: &Tab) -> Option<Keep> {
        if !self.enabled
            || !tab.key.valid()
            || tab.generation == 0
            || tab.private
            || tab.visible
            || tab.load != Load::Ready
            || !matches!(tab.activity, Activity::Standby | Activity::Dormant)
            || !tab.protection.is_empty()
            || tab.navigation != Navigation::Get
        {
            return None;
        }
        let site = origin(&tab.url)?;
        Some(self.rules.resolve_site(Some(&site), tab.keep))
    }

    /// Logical eligibility only. The engine must separately support suspension.
    pub fn can_suspend(&self, tab: &Tab) -> bool {
        matches!(
            self.eligible_setting(tab),
            Some(Keep::Automatic | Keep::KeepLoaded)
        )
    }

    fn eligible(&self, pressure: Pressure, tab: &Tab) -> bool {
        pressure != Pressure::Normal
            && self.eligible_setting(tab) == Some(Keep::Automatic)
            && (tab.activity == Activity::Dormant || tab.last_interaction_ms.is_some())
    }

    /// One suggestion per fresh signal. Resample after each completed release.
    pub fn candidate<'a>(&self, pressure: Pressure, tabs: &'a [Tab]) -> Option<&'a Tab> {
        tabs.iter()
            .filter(|t| self.eligible(pressure, t))
            .min_by_key(|t| {
                (
                    t.activity == Activity::Standby,
                    t.last_interaction_ms,
                    &t.key,
                )
            })
    }

    /// Recheck the current page and pressure on the owner thread. Dispatch the
    /// returned command before yielding control, never an earlier suggestion.
    pub fn prepare_unload(
        &self,
        store: &mut Store,
        pressure: Pressure,
        tab: &Tab,
        record: Recovery,
    ) -> Result<PageCommand, Error> {
        if !self.eligible(pressure, tab) || store.session().rules != self.rules {
            return Err(Error::Protected);
        }
        if let Some(saved) = store
            .session()
            .pages
            .iter()
            .find(|p| p.record.key == tab.key)
        {
            if saved.keep != tab.keep {
                return Err(Error::Protected);
            }
            if saved.record.generation == tab.generation
                && (saved.record.url != tab.url || saved.navigation != tab.navigation)
            {
                return Err(Error::Stale);
            }
        }
        if record.key != tab.key
            || record.generation != tab.generation
            || record.url != tab.url
            || record.title != tab.title
            || record.read_identity != tab.read_identity
        {
            return Err(Error::Stale);
        }
        store.save(record, RecordKind::Unload, tab.navigation)?;
        Ok(PageCommand {
            kind: Kind::Unload,
            key: tab.key.clone(),
            generation: tab.generation,
            url: None,
        })
    }
}
