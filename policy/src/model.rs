use crate::Error;
use serde::{Deserialize, Serialize};
use std::net::{Ipv4Addr, Ipv6Addr};

pub const RECOVERY_VERSION: u32 = 1;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PageKey {
    pub profile: String,
    pub tab: String,
}

impl PageKey {
    pub fn new(profile: impl Into<String>, tab: impl Into<String>) -> Self {
        Self {
            profile: profile.into(),
            tab: tab.into(),
        }
    }

    pub(crate) fn valid(&self) -> bool {
        !self.profile.is_empty() && !self.tab.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Open,
    Navigate,
    Select,
    Close,
    Unload,
    Restore,
    Back,
    Forward,
    Reload,
    Resize,
    Hide,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct PageCommand {
    pub kind: Kind,
    pub key: PageKey,
    pub generation: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Started,
    Updated,
    Succeeded,
    Failed,
    Unsupported,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct PageEvent {
    pub command: PageCommand,
    pub outcome: Outcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Navigation {
    /// A known repeatable link or page. Never set this for a form, even a GET form.
    Get,
    Form,
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Activity {
    Active,
    Background,
    Standby,
    Dormant,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Protection {
    Unsaved,
    Draft,
    Form,
    Call,
    Media,
    Transfer,
    #[serde(other)]
    Uncertain,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Load {
    Queued,
    Loading,
    Ready,
    Unloaded,
    Failed,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Keep {
    #[default]
    Automatic,
    KeepLoaded,
    KeepRunning,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Pressure {
    Normal,
    Warning,
    Critical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Regular,
    Private,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RecordKind {
    Unload,
    Temporary,
    Permanent,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Ack {
    /// A temporary or unloaded page was successfully reopened and acknowledged.
    Consumed,
    /// The intended permanent item opened and stays in the library.
    Permanent,
    /// The current attempt failed or could not be confirmed. Retry with a new generation.
    Retained,
    /// Intermediate, unrelated, cancelled or superseded event.
    Ignored,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Tab {
    pub key: PageKey,
    pub generation: u64,
    pub url: String,
    pub title: String,
    pub visible: bool,
    pub activity: Activity,
    pub protection: Vec<Protection>,
    pub load: Load,
    #[serde(default)]
    pub navigation: Navigation,
    #[serde(default)]
    pub last_interaction_ms: Option<u64>,
    #[serde(default)]
    pub keep: Option<Keep>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub private: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_identity: Option<String>,
}

/// Only page metadata. History is display data, never an instruction to replay requests.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Recovery {
    pub version: u32,
    pub key: PageKey,
    pub generation: u64,
    pub url: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroll_y: Option<i64>,
    #[serde(default)]
    pub history: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_visit_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visit_count: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_identity: Option<String>,
}

impl Recovery {
    pub fn new(
        key: PageKey,
        generation: u64,
        url: impl Into<String>,
        title: impl Into<String>,
    ) -> Self {
        Self {
            version: RECOVERY_VERSION,
            key,
            generation,
            url: url.into(),
            title: title.into(),
            scroll_y: None,
            history: Vec::new(),
            icon: None,
            last_visit_ms: None,
            visit_count: None,
            read_identity: None,
        }
    }

    pub fn from_tab(tab: &Tab) -> Result<Self, Error> {
        if tab.private {
            return Err(Error::Private);
        }
        let mut record = Self::new(tab.key.clone(), tab.generation, &tab.url, &tab.title);
        record.read_identity.clone_from(&tab.read_identity);
        Ok(record)
    }

    pub(crate) fn validate(&self, profile: &str) -> Result<(), Error> {
        if self.version != RECOVERY_VERSION {
            return Err(Error::UnsupportedVersion);
        }
        if self.key.profile != profile {
            return Err(Error::WrongProfile);
        }
        if !self.key.valid()
            || self.generation == 0
            || self.read_identity.as_ref().is_some_and(|id| {
                id.len() != 16
                    || !id.bytes().all(|c| c.is_ascii_hexdigit())
                    || id == "0000000000000000"
            })
        {
            return Err(Error::InvalidRecord);
        }
        Ok(())
    }

    pub(crate) fn restore(&self, target: &PageKey, generation: u64) -> PageCommand {
        PageCommand {
            kind: Kind::Restore,
            key: target.clone(),
            generation,
            url: Some(self.url.clone()),
        }
    }
}

/// Pass true only for independently confirmed intended content. A URL alone
/// cannot distinguish a login interstitial, an offline error page or a soft 404.
pub fn matches_navigation(expected: &PageCommand, event: &PageEvent, confirmed: bool) -> bool {
    confirmed
        && matches!(expected.kind, Kind::Open | Kind::Navigate | Kind::Restore)
        && expected.key.valid()
        && expected.generation != 0
        && event.command == *expected
        && event.outcome == Outcome::Succeeded
        && event.url == expected.url
        && expected.url.as_deref().and_then(origin).is_some()
}

/// Accept a conservative subset of engine-serialized HTTP(S) addresses. Do not
/// reinterpret credentials, backslashes, whitespace or alternate numeric hosts.
/// Only site rules use the normalized origin. Navigation checks always compare
/// the full original URL, including query, fragment and percent encoding.
pub(crate) fn origin(url: &str) -> Option<String> {
    if !url.is_ascii() || url.bytes().any(|b| !b.is_ascii_graphic() || b == b'\\') {
        return None;
    }
    let (scheme @ ("https" | "http"), rest) = url.split_once("://")? else {
        return None;
    };
    let authority = rest.split(['/', '?', '#']).next()?;
    let (host, suffix) = if let Some(ip) = authority.strip_prefix('[') {
        let (ip, suffix) = ip.split_once(']')?;
        (format!("[{}]", ip.parse::<Ipv6Addr>().ok()?), suffix)
    } else {
        let (host, suffix) = authority.split_at(authority.find(':').unwrap_or(authority.len()));
        if host.len() > 253
            || host.split('.').any(|s| {
                s.is_empty()
                    || s.len() > 63
                    || s.starts_with('-')
                    || s.ends_with('-')
                    || s.bytes().any(|b| !b.is_ascii_alphanumeric() && b != b'-')
            })
        {
            return None;
        }
        let last = host.rsplit('.').next()?.to_ascii_lowercase();
        if (last.bytes().all(|b| b.is_ascii_digit()) || last.starts_with("0x"))
            && host.parse::<Ipv4Addr>().is_err()
        {
            return None;
        }
        (host.to_ascii_lowercase(), suffix)
    };
    if suffix.is_empty() {
        return Some(format!("{scheme}://{host}"));
    }
    let port = suffix.strip_prefix(':')?;
    if !port.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    match (scheme, port.parse::<u16>().ok()?) {
        (_, 0) => None,
        ("http", 80) | ("https", 443) => Some(format!("{scheme}://{host}")),
        (_, port) => Some(format!("{scheme}://{host}:{port}")),
    }
}
