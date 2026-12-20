use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Focused,
    Disabled,
    Checked,
    Pinned,
    Frozen,
    Active,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Element {
    pub id: u32,
    pub role: String,
    pub name: String,
    pub rect: Rect,
    #[serde(default)]
    pub states: Vec<State>,
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Tab {
    pub id: u32,
    pub title: String,
    pub origin: String,
    pub active: bool,
    #[serde(default)]
    pub states: Vec<State>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TextBlock {
    pub x: i32,
    pub y: i32,
    pub role: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct View {
    pub id: u64,
    pub timestamp: String,
    pub screen_width: u32,
    pub screen_height: u32,
    pub state: RestState,
    pub focus: Option<u32>,
    pub scroll_x: i32,
    pub scroll_y: i32,
    pub scroll_height: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default)]
    pub tabs: Vec<Tab>,
    #[serde(default)]
    pub elements: Vec<Element>,
    #[serde(default)]
    pub text: Vec<TextBlock>,
    pub dialog: Option<String>,
    pub pending: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Delta {
    #[serde(default)]
    pub added: Vec<Element>,
    #[serde(default)]
    pub removed: Vec<u32>,
    #[serde(default)]
    pub changed: Vec<Element>,
    pub state: RestState,
    pub pending: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    View {
        mode: Option<String>,
        budget: Option<usize>,
    },
    Move {
        target: String,
    },
    Click {
        target: String,
        button: Option<String>,
        count: Option<u8>,
    },
    Drag {
        from: String,
        to: String,
        hold_ms: Option<u64>,
    },
    Scroll {
        dy: i32,
        dx: Option<i32>,
        at: Option<String>,
    },
    Type {
        text: String,
        wpm: Option<u32>,
    },
    Key {
        combo: String,
    },
    Wait {
        ms: Option<u64>,
        until: Option<String>,
    },
    Navigate {
        url: String,
        fast: Option<bool>,
    },
    Tabs {
        operation: String,
        id: Option<u32>,
        url: Option<String>,
    },
    Rest {
        operation: String,
        id: Option<String>,
        answer: Option<String>,
    },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RestState {
    #[default]
    Active,
    Light,
    Deep,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Proposal {
    pub id: String,
    pub tabs: Vec<ProposedTab>,
    pub expires_at: String,
    pub default_action: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ProposedTab {
    pub tab: u32,
    pub url: String,
    pub title: String,
    pub reason: String,
    pub ram_mb: u64,
}

mod config;
mod render;

pub use config::{ChromiumConfig, Config, HumanConfig, VaultConfig};
