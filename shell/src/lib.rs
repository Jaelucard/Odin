mod workspace;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub use workspace::{Action, Pin, Tab, Workspace};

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

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Workspace {
        state: Workspace,
        action: Action,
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
    Safety(Safety),
}

pub fn request(bytes: &[u8]) -> Result<Value, String> {
    let request = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    match request {
        Request::Workspace { mut state, action } => {
            state.apply(action)?;
            serde_json::to_value(state)
        }
        Request::Layout {
            width,
            split,
            ratio,
            show_library,
        } => serde_json::to_value(Layout::new(width, split, ratio, show_library)),
        Request::Title { active, peer } => Ok(json!({ "title": title(&active, peer.as_deref()) })),
        Request::Safety(input) => serde_json::to_value(input.decide()),
    }
    .map_err(|e| e.to_string())
}
