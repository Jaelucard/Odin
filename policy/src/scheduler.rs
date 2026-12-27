use crate::{
    model::origin, Error, Kind, Navigation, Outcome, PageCommand, PageEvent, PageKey, Pressure,
};
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};

const CONCURRENT: usize = 4;
const AHEAD: usize = 8;
const RECHECK_MS: u64 = 5_000;
const UNSEEN_MS: u64 = 10 * 60 * 1_000;

#[derive(Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Batch {
    pub starts: Vec<PageCommand>,
    /// Absolute monotonic deadline. Also pump on input, completions and pressure changes.
    pub wake_at_ms: Option<u64>,
}

struct Unseen {
    command: PageCommand,
    expires: u64,
    in_flight: bool,
}

#[derive(Default)]
pub(crate) struct Scheduler {
    waiting: VecDeque<PageCommand>,
    unseen: BTreeMap<PageKey, Unseen>,
    recheck: Option<u64>,
    now: u64,
}

impl Scheduler {
    pub fn enqueue(&mut self, command: PageCommand, source: Navigation) -> Result<(), Error> {
        if command.kind != Kind::Open
            || source != Navigation::Get
            || command.url.as_deref().and_then(origin).is_none()
        {
            return Err(Error::UnsafeNavigation);
        }
        if !command.key.valid() || command.generation == 0 {
            return Err(Error::InvalidRecord);
        }
        if self.unseen.contains_key(&command.key)
            || self.waiting.iter().any(|c| c.key == command.key)
        {
            return Err(Error::Conflict);
        }
        self.waiting.push_back(command);
        Ok(())
    }

    pub fn pump(&mut self, now: u64, pressure: Pressure, enabled: bool) -> Batch {
        // A bad clock sample must never move a deadline backwards.
        self.now = self.now.max(now);
        let now = self.now;
        self.unseen.retain(|_, s| s.in_flight || s.expires > now);
        if !enabled {
            self.recheck = None;
            return Batch {
                starts: self.waiting.drain(..).collect(),
                wake_at_ms: None,
            };
        }
        if pressure == Pressure::Critical && !self.waiting.is_empty() {
            let deadline = self
                .recheck
                .filter(|&d| d > now)
                .unwrap_or_else(|| now.saturating_add(RECHECK_MS));
            self.recheck = Some(deadline);
            return Batch {
                starts: vec![],
                wake_at_ms: Some(deadline),
            };
        }
        self.recheck = None;
        let busy = self.unseen.values().filter(|s| s.in_flight).count();
        let ahead = self.unseen.values().filter(|s| s.expires > now).count();
        let free = CONCURRENT
            .saturating_sub(busy)
            .min(AHEAD.saturating_sub(ahead));
        let mut batch = Batch::default();
        for command in self.waiting.drain(..free.min(self.waiting.len())) {
            let slot = Unseen {
                command: command.clone(),
                expires: now.saturating_add(UNSEEN_MS),
                in_flight: true,
            };
            self.unseen.insert(command.key.clone(), slot);
            batch.starts.push(command);
        }
        if !self.waiting.is_empty() && ahead + batch.starts.len() >= AHEAD {
            batch.wake_at_ms = self
                .unseen
                .values()
                .map(|s| s.expires)
                .filter(|&d| d > now)
                .min();
        }
        batch
    }

    /// Taking a queued entry makes it foreground immediately. Taking a started
    /// entry only releases its background allowance. Never send a duplicate open.
    pub fn take(&mut self, key: &PageKey, generation: u64) -> Option<PageCommand> {
        if self
            .unseen
            .get(key)
            .is_some_and(|s| s.command.generation == generation)
        {
            self.unseen.remove(key);
        }
        let pos = self
            .waiting
            .iter()
            .position(|c| c.key == *key && c.generation == generation)?;
        self.waiting.remove(pos)
    }

    pub fn finish(&mut self, event: &PageEvent) {
        let key = &event.command.key;
        let Some(slot) = self.unseen.get_mut(key) else {
            return;
        };
        if slot.command != event.command || !slot.in_flight {
            return;
        }
        match event.outcome {
            Outcome::Succeeded => slot.in_flight = false,
            Outcome::Failed | Outcome::Unsupported => {
                self.unseen.remove(key);
            }
            Outcome::Started | Outcome::Updated => {}
        }
    }
}
