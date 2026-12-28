//! What the daemon asks of the browser. Everything that speaks the DevTools
//! protocol lives in `cdp`; the rest of the crate only knows this interface.
//! `computer` is the experimental driver that does without that protocol, and
//! `extension`, still in development, reads through an extension of its own.
use doghot_proto::View;
use serde_json::Value;
use std::{path::Path, sync::Arc, time::Duration};

pub(crate) mod cdp;
pub(crate) mod computer;
pub(crate) mod dialog;
pub(crate) mod extension;

pub(crate) type DriverHandle = Arc<dyn Driver>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Cdp,
    Computer,
    Extension,
}

impl Kind {
    /// The other drivers start Chromium without any debugging channel.
    pub(crate) fn uses_cdp(self) -> bool {
        self == Self::Cdp
    }

    pub(crate) fn from_env() -> Result<Self, String> {
        match std::env::var("DOGHOT_DRIVER").unwrap_or_default().trim() {
            "" | "cdp" => Ok(Self::Cdp),
            "computer" => Ok(Self::Computer),
            "extension" => Ok(Self::Extension),
            other => Err(format!(
                "DOGHOT_DRIVER must be cdp, computer or extension, not {other:?}"
            )),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Tab {
    pub id: String,
    pub url: String,
    pub title: String,
    pub opener: Option<String>,
    pub attached: bool,
    /// False for workers and other entries that are not a page.
    pub page: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct TabList {
    pub tabs: Vec<Tab>,
    /// The answer `tabs.list()` gives, part of the public API.
    pub listing: Value,
}

impl TabList {
    pub fn pages(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.iter().filter(|tab| tab.page)
    }

    pub fn get(&self, id: &str) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }
}

/// The first tab after connecting to a browser.
pub(crate) struct Attached {
    pub tab: String,
    pub session: String,
}

/// An element of the page, in the driver's own terms.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Node {
    key: &'static str,
    id: i64,
}

/// The element under a screen point.
pub(crate) struct Hit {
    pub node: Node,
    pub frame: String,
    /// Lower case.
    pub tag: String,
    /// The element embeds another document.
    pub embeds_frame: bool,
    attributes: Vec<String>,
}

impl Focus {
    /// The focused element, to ask later whether it still has the keyboard.
    pub(crate) fn element(&self) -> Node {
        Node {
            key: "backendNodeId",
            id: self.node,
        }
    }
}

impl Node {
    /// Tells one element of a document from another.
    pub fn id(self) -> i64 {
        self.id
    }
}

impl Hit {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .chunks(2)
            .find(|pair| pair[0].eq_ignore_ascii_case(name))
            .map(|pair| pair.get(1).map_or("", String::as_str))
    }
}

/// The keys that act on the focused element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Press {
    Enter,
    Space,
}

/// The page as a person will be shown it, and where on it a point is.
#[derive(Clone, serde::Serialize)]
pub(crate) struct Picture {
    /// A JPEG in base64.
    pub jpeg: String,
    /// Where each point is, from 0, left or top, to 1.
    pub marks: Vec<(f64, f64)>,
}

/// The element that has the keyboard.
pub(crate) struct Focus {
    pub node: i64,
    /// Its middle, on the screen.
    pub point: (i32, i32),
    pub label: String,
    /// What it holds. Never shown or logged.
    pub value: String,
}

/// `session` is the handle `connect` or `attach_tab` returned for a tab.
#[async_trait::async_trait]
pub(crate) trait Driver: Send + Sync {
    /// True when the driver may list covered elements or fail to read for a
    /// moment. Every click point is then checked to be inside the page.
    fn needs_point_check(&self) -> bool {
        false
    }
    /// Told the process id of the Chromium just started.
    fn started(&self, _pid: u32) {}
    /// Puts the tab above any other window and gives it the keyboard, before
    /// the mouse or the keys are used.
    async fn ready(&self, _session: &str) -> Result<(), String> {
        Ok(())
    }
    /// False when a click at that screen point would go to another window.
    fn takes_point(&self, _session: &str, _x: i32, _y: i32) -> bool {
        true
    }
    /// Waits for a fresh browser to answer, attaches to its first page and
    /// sends downloads to `downloads`.
    /// Whether background tabs stay open, with their pages and forms, or are
    /// closed and saved as an address.
    fn keeps_tabs(&self) -> bool {
        false
    }
    async fn connect(&self, downloads: &Path) -> Result<Attached, String>;
    /// Closes the browser the regular way, which writes cookies to disk.
    async fn close(&self);
    async fn relieve_memory(&self) -> Result<(), String>;

    async fn tabs(&self) -> Result<TabList, String>;
    async fn tabs_within(&self, limit: Duration) -> Result<TabList, String>;
    async fn open_tab(&self, url: &str) -> Result<String, String>;
    async fn activate_tab(&self, id: &str) -> Result<(), String>;
    async fn close_tab(&self, id: &str) -> Result<(), String>;
    async fn freeze_tab(&self, id: &str) -> Result<(), String>;
    /// `None` when the browser accepted but gave no session.
    async fn attach_tab(&self, id: &str) -> Result<Option<String>, String>;
    async fn detach(&self, session: &str);
    /// Page events, dialogs included, only arrive after this. Twice is a no-op.
    async fn enable_events(&self, session: &str);

    /// Goes to `url`, waits as `wait_mode` says and returns the milliseconds spent.
    async fn navigate(
        &self,
        session: &str,
        url: &str,
        wait_mode: &str,
        timeout_ms: u64,
    ) -> Result<u64, String>;
    async fn show_blank(&self, session: &str) -> Result<(), String>;
    async fn bring_to_front(&self, session: &str);

    async fn capture(
        &self,
        session: &str,
        view_id: u64,
        ids: &mut doghot_view::IdMap,
        full_page: bool,
    ) -> Result<View, String>;
    /// A JPEG in base64.
    async fn screenshot(&self, session: &str) -> Result<String, String>;

    /// Fails when the keyboard would operate the browser instead of the page.
    async fn check_keys(&self) -> Result<(), String> {
        Ok(())
    }
    /// True when a screen point falls on the browser's own toolbar. A driver
    /// that needs the point check says so for any point outside the page.
    async fn above_page(&self, session: &str, x: i32, y: i32) -> bool;
    async fn hit(&self, session: &str, x: i32, y: i32) -> Option<Hit>;
    /// The element at a screen point, to tell what was clicked.
    async fn label_at(&self, _session: &str, _x: i32, _y: i32) -> Option<String> {
        None
    }
    /// The names of everything at a screen point right now, which approval
    /// rules match on. Fails when it cannot be known.
    async fn names_under(&self, session: &str, x: i32, y: i32) -> Result<String, String>;
    /// Tells one load of a document from another, with its full address, and
    /// that of the frame at the point. `None` when the driver cannot, or when
    /// what is at the point is in a frame it cannot see into.
    async fn document(&self, _session: &str, _x: i32, _y: i32) -> Result<Option<String>, String> {
        Ok(None)
    }
    async fn picture(&self, _session: &str, _points: &[(i32, i32)]) -> Option<Picture> {
        None
    }
    /// True when it can tell an element and a load from another well enough to
    /// ask a person about one and act later.
    fn can_defer(&self) -> bool {
        false
    }
    /// What has the keyboard. `None` when it cannot be told apart from another,
    /// and fails when there is nothing to show a person.
    async fn focused(&self, _session: &str) -> Result<Option<Focus>, String> {
        Ok(None)
    }
    /// True when the keyboard is in a field of several lines.
    async fn multiline(&self, _session: &str) -> bool {
        false
    }
    /// Breaks the line there without pressing any key.
    async fn insert_newline(&self, _session: &str) -> Result<(), String> {
        Err("this driver cannot break a line without Enter".into())
    }
    /// The names of the elements that have this access key.
    async fn access_keys(&self, _session: &str, _key: char) -> Result<String, String> {
        Ok(String::new())
    }
    /// The names of what the key would press right now: the focused element
    /// and, for Enter in a field, the buttons of its form. `None` when the key
    /// only types text. Fails when it cannot be known.
    async fn key_target(&self, session: &str, press: Press) -> Result<Option<String>, String>;
    async fn is_focused(&self, session: &str, node: Node) -> bool;
    async fn file_inputs(&self, session: &str) -> Result<Vec<Node>, String>;
    async fn set_file(&self, session: &str, node: Node, file: &Path) -> Result<(), String>;

    /// True when files are attached by clicking what asks for them and then
    /// calling `choose_file`, instead of with `set_file`.
    fn uses_file_chooser(&self) -> bool {
        false
    }
    async fn choose_file(&self, _session: &str, _file: &Path) -> Result<(), String> {
        Err("this driver has no file chooser".into())
    }
    async fn dismiss_file_chooser(&self, _session: &str) -> Result<(), String> {
        Ok(())
    }
    /// Closes every file chooser: called while a person has the control, since
    /// a chooser shows the files of the machine.
    fn deny_file_choosers(&self) {}
    /// The middle of an element on the screen.
    async fn point_of(&self, _session: &str, _node: Node) -> Result<(i32, i32), String> {
        Err("this driver does not place elements".into())
    }

    /// Records in `dialog` the dialogs the page opens, until the browser goes away.
    fn watch_dialogs(&self, session: &str);
    async fn answer_dialog(
        &self,
        session: &str,
        accept: bool,
        text: Option<&str>,
    ) -> Result<(), String>;
}
