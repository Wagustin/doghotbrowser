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

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub light_after: String,
    pub deep_after: String,
    pub propose_after_tab_idle: String,
    pub proposal_ttl: String,
    pub default_action: String,
    pub heavy_bg_mb: u64,
    pub heavy_bg_for: String,
    pub kill_tab_mb: u64,
    pub keep_origins: Vec<String>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            light_after: "5m".into(),
            deep_after: "45m".into(),
            propose_after_tab_idle: "30m".into(),
            proposal_ttl: "60m".into(),
            default_action: "discard".into(),
            heavy_bg_mb: 300,
            heavy_bg_for: "10m".into(),
            kill_tab_mb: 700,
            keep_origins: Vec::new(),
        }
    }
}

impl View {
    pub fn to_lines(&self) -> String {
        let focus = self
            .focus
            .map_or_else(|| "none".to_owned(), |id| format!("#{id}"));
        let mut out = format!(
            "@view {} t={} screen={}x{} state={} focus={} scroll={},{}{}{}\n",
            self.id,
            self.timestamp,
            self.screen_width,
            self.screen_height,
            self.state,
            focus,
            self.scroll_x,
            self.scroll_y,
            "/",
            self.scroll_height
        );
        for tab in &self.tabs {
            let star = if tab.active { "*" } else { "" };
            let states = states(&tab.states);
            out.push_str(&format!(
                "tab {}{} \"{}\" {}{}\n",
                tab.id,
                star,
                escape(&tab.title),
                tab.origin,
                states
            ));
        }
        for el in &self.elements {
            let states = states(&el.states);
            let value = el
                .value
                .as_ref()
                .map_or(String::new(), |v| format!(" = \"{}\"", escape(v)));
            out.push_str(&format!(
                "#{} {} \"{}\" {},{},{},{}{}{}\n",
                el.id,
                el.role,
                escape(&el.name),
                el.rect.x,
                el.rect.y,
                el.rect.width,
                el.rect.height,
                states,
                value
            ));
        }
        for block in &self.text {
            out.push_str(&format!(
                "txt {},{} {} \"{}\"\n",
                block.x,
                block.y,
                block.role,
                escape(&block.text)
            ));
        }
        out.push_str(&format!(
            "dlg {}\n",
            self.dialog.as_deref().unwrap_or("none")
        ));
        if let Some(pending) = &self.pending {
            out.push_str(pending);
            out.push('\n');
        }
        out
    }
    pub fn to_svg(&self) -> String {
        let mut out = format!(
            "<svg viewBox=\"0 0 {} {}\" data-view=\"{}\">",
            self.screen_width, self.screen_height, self.id
        );
        for e in &self.elements {
            let class = format!(
                "{}{}",
                e.role,
                if e.states.contains(&State::Focused) {
                    " focused"
                } else {
                    ""
                }
            );
            out.push_str(&format!("<rect id=\"e{}\" class=\"{}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/><text x=\"{}\" y=\"{}\">{} {}</text>", e.id, class, e.rect.x, e.rect.y, e.rect.width, e.rect.height, e.rect.x, e.rect.y + e.rect.height as i32 - 3, e.id, xml(&e.name)));
        }
        out.push_str("</svg>");
        out
    }
}
fn states(values: &[State]) -> String {
    if values.is_empty() {
        String::new()
    } else {
        format!(
            " [{}]",
            values
                .iter()
                .map(|s| format!("{s:?}").to_lowercase())
                .collect::<Vec<_>>()
                .join(",")
        )
    }
}
fn escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}
fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
impl std::fmt::Display for RestState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}",
            match self {
                Self::Active => "active",
                Self::Light => "light",
                Self::Deep => "deep",
            }
        )
    }
}
