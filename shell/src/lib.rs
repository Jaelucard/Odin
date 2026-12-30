mod workspace;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub use workspace::{Action, Desktop, Pin, Project, Tab, Workspace};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub overlay: bool,
    pub collapsed: bool,
    pub sidebar: f64,
    pub left: f64,
    pub right: f64,
}

impl Layout {
    pub const DIVIDER: f64 = 10.0;
    pub const MIN_PANE: f64 = 360.0;

    pub fn new(width: f64, split: bool, ratio: f64, show_library: bool) -> Self {
        let width = if width.is_finite() {
            width.max(0.0)
        } else {
            0.0
        };
        let minimum = if split {
            2.0 * Self::MIN_PANE + Self::DIVIDER
        } else {
            Self::MIN_PANE
        };
        let overlay = show_library && width < 320.0 + minimum;
        let sidebar = if show_library && !overlay { 320.0 } else { 0.0 };
        let available = width - sidebar;
        let collapsed = split && available < minimum;
        let (left, right) = if split && !collapsed {
            let usable = available - Self::DIVIDER;
            let ratio = if ratio.is_finite() {
                ratio.clamp(0.0, 1.0)
            } else {
                0.5
            };
            let left = (usable * ratio)
                .round()
                .clamp(Self::MIN_PANE, usable - Self::MIN_PANE);
            (left, usable - left)
        } else {
            (available, 0.0)
        };
        Self {
            overlay,
            collapsed,
            sidebar,
            left,
            right,
        }
    }
}

pub fn title(active: &str, peer: Option<&str>) -> String {
    match peer {
        Some(peer) => format!("{active} + {peer}"),
        None => active.to_owned(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Safety {
    pub ready: bool,
    pub protected: bool,
    #[serde(default)]
    pub automatic: bool,
    #[serde(default = "yes")]
    pub split: bool,
    #[serde(default = "yes")]
    pub link_only: bool,
    #[serde(default)]
    pub persisted: bool,
    #[serde(default)]
    pub confirmed: bool,
    #[serde(default)]
    pub unchanged: bool,
    #[serde(default)]
    pub pending_get: bool,
    #[serde(default)]
    pub confirmed_get: bool,
}

fn yes() -> bool {
    true
}

impl Default for Safety {
    fn default() -> Self {
        Self {
            ready: false,
            protected: true,
            automatic: false,
            split: true,
            link_only: true,
            persisted: false,
            confirmed: false,
            unchanged: false,
            pending_get: false,
            confirmed_get: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decisions {
    pub archive: bool,
    pub close: bool,
    pub replay_get: bool,
}

impl Safety {
    pub fn decide(&self) -> Decisions {
        let archive =
            !self.link_only && !self.split && self.ready && !self.protected && self.automatic;
        Decisions {
            archive,
            close: archive && self.persisted && self.confirmed && self.unchanged,
            replay_get: !self.protected && (self.pending_get || (self.ready && self.confirmed_get)),
        }
    }
}

pub const PROVIDERS: [&str; 3] = ["DuckDuckGo", "Google", "Brave Search"];

pub fn address(text: &str) -> Result<Option<String>, String> {
    let text = text.trim();
    let invalid = "Enter an HTTP or HTTPS address without credentials, or enter a search.";
    if text.is_empty()
        || text.contains('\\')
        || text.chars().any(char::is_control)
        || text.starts_with(['.', '~', '/'])
    {
        return Err(invalid.into());
    }
    let absolute = text.split_once("://").filter(|(scheme, _)| {
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
    });
    let remainder = absolute.map_or(text, |(_, rest)| rest);
    let authority = remainder.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.split(':').next().unwrap_or("");
    let local = host.eq_ignore_ascii_case("localhost")
        || host == "127.0.0.1"
        || authority.starts_with("[::1]");
    if absolute.is_none()
        && (authority.chars().any(char::is_whitespace)
            || !(local || host.contains('.') || authority.starts_with('[')))
    {
        return search(text, None);
    }
    if host.is_empty()
        || host.starts_with('.')
        || host.contains("..")
        || authority.contains('@')
        || authority.chars().any(char::is_whitespace)
    {
        return Err(invalid.into());
    }
    if absolute.is_some() {
        return Ok(Some(text.to_owned()));
    }
    let scheme = if local { "http" } else { "https" };
    Ok(Some(format!("{scheme}://{text}")))
}

pub fn search(text: &str, provider: Option<&str>) -> Result<Option<String>, String> {
    let text = text.trim();
    let word = text.split_whitespace().next().unwrap_or("");
    if text.is_empty()
        || text.chars().any(char::is_control)
        || text.contains(['@', '\\', ':'])
        || text.starts_with(['~', '/', '.'])
        || (!text.chars().any(char::is_whitespace) && word.contains(['/', '.']))
    {
        return Err("Use an HTTP or HTTPS address without credentials, or enter a search.".into());
    }
    let Some(provider) = provider else {
        return Ok(None);
    };
    let endpoint = match provider {
        "DuckDuckGo" => "https://duckduckgo.com/",
        "Google" => "https://www.google.com/search",
        "Brave Search" => "https://search.brave.com/search",
        _ => return Err("Unknown search provider".into()),
    };
    let query = percent_encoding::utf8_percent_encode(text, percent_encoding::NON_ALPHANUMERIC);
    Ok(Some(format!("{endpoint}?q={query}")))
}

pub fn link_script(x: f64, y: f64) -> Result<String, String> {
    if !x.is_finite() || !y.is_finite() || x < 0.0 || y < 0.0 {
        return Err("Invalid link position".into());
    }
    Ok(format!("({})({x},{y})", include_str!("link.js")))
}

pub fn find_script(text: &str, index: i32) -> Result<String, String> {
    if text.len() > 4096 {
        return Err("Use a shorter search term.".into());
    }
    Ok(format!(
        "({})({},{index})",
        include_str!("find.js"),
        json!(text)
    ))
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    FindScript {
        text: String,
        index: i32,
    },
    LinkScript {
        x: f64,
        y: f64,
    },
    Workspace {
        state: Workspace,
        action: Action,
    },
    Transfer {
        source: Workspace,
        destination: Workspace,
        id: String,
    },
    Layout {
        width: f64,
        split: bool,
        ratio: f64,
        show_library: bool,
    },
    Title {
        active: String,
        peer: Option<String>,
    },
    Address {
        text: String,
    },
    Search {
        text: String,
        provider: Option<String>,
    },
    Safety(Safety),
}

pub fn request(bytes: &[u8]) -> Result<Value, String> {
    let request = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    match request {
        Request::Workspace { mut state, action } => {
            state.apply(action)?;
            serde_json::to_value(state)
        }
        Request::Transfer {
            source,
            destination,
            id,
        } => {
            let (source, destination) = source.transfer(&destination, &id)?;
            Ok(json!({"source":source,"destination":destination}))
        }
        Request::Layout {
            width,
            split,
            ratio,
            show_library,
        } => serde_json::to_value(Layout::new(width, split, ratio, show_library)),
        Request::Title { active, peer } => Ok(json!({ "title": title(&active, peer.as_deref()) })),
        Request::Address { text } => Ok(json!({"url":address(&text)?})),
        Request::Search { text, provider } => Ok(json!({"url":search(&text,provider.as_deref())?})),
        Request::FindScript { text, index } => Ok(json!({"script":find_script(&text,index)?})),
        Request::LinkScript { x, y } => Ok(json!({"script":link_script(x,y)?})),
        Request::Safety(input) => serde_json::to_value(input.decide()),
    }
    .map_err(|e| e.to_string())
}
