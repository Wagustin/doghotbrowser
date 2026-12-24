//! What the daemon asks of the browser. Everything that speaks the DevTools
//! protocol lives in `cdp`; the rest of the crate only knows this interface.
use doghot_proto::View;
use serde_json::Value;
use std::{path::Path, sync::Arc, time::Duration};

pub(crate) mod cdp;
pub(crate) mod dialog;

pub(crate) type DriverHandle = Arc<dyn Driver>;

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

impl Hit {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .chunks(2)
            .find(|pair| pair[0].eq_ignore_ascii_case(name))
            .map(|pair| pair.get(1).map_or("", String::as_str))
    }
}

/// `session` is the handle `connect` or `attach_tab` returned for a tab.
#[async_trait::async_trait]
pub(crate) trait Driver: Send + Sync {
    /// Waits for a fresh browser to answer, attaches to its first page and
    /// sends downloads to `downloads`.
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

    /// True when a screen point falls on the browser's own toolbar.
    async fn above_page(&self, session: &str, x: i32, y: i32) -> bool;
    async fn hit(&self, session: &str, x: i32, y: i32) -> Option<Hit>;
    /// Empty when the element has no name or it cannot be read.
    async fn accessible_name(&self, session: &str, node: Node) -> String;
    async fn is_focused(&self, session: &str, node: Node) -> bool;
    async fn file_inputs(&self, session: &str) -> Result<Vec<Node>, String>;
    async fn set_file(&self, session: &str, node: Node, file: &Path) -> Result<(), String>;

    /// Records in `dialog` the dialogs the page opens, until the browser goes away.
    fn watch_dialogs(&self, session: &str);
    async fn answer_dialog(
        &self,
        session: &str,
        accept: bool,
        text: Option<&str>,
    ) -> Result<(), String>;
}
