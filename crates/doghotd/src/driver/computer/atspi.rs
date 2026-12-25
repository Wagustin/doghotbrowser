//! The few AT-SPI calls the driver needs, over D-Bus.
use futures_util::{stream, StreamExt};
use serde::{de::DeserializeOwned, Serialize};
use std::{
    collections::HashMap,
    future::Future,
    sync::Mutex,
    time::{Duration, Instant},
};
use tokio::sync::RwLock;
use zbus::{
    connection::Builder,
    zvariant::{DynamicType, ObjectPath, OwnedObjectPath, OwnedValue, Type, Value},
    Connection,
};

/// Role numbers from atspi-constants.h.
pub(super) mod role {
    pub const ALERT: u32 = 2;
    pub const CHECK_BOX: u32 = 7;
    pub const COMBO_BOX: u32 = 11;
    pub const DIALOG: u32 = 16;
    pub const FILE_CHOOSER: u32 = 19;
    pub const MENU_ITEM: u32 = 35;
    pub const LABEL: u32 = 29;
    pub const PAGE_TAB: u32 = 37;
    pub const PASSWORD_TEXT: u32 = 40;
    pub const PUSH_BUTTON: u32 = 43;
    pub const RADIO_BUTTON: u32 = 44;
    pub const SLIDER: u32 = 51;
    pub const SPIN_BUTTON: u32 = 52;
    pub const TOGGLE_BUTTON: u32 = 62;
    pub const ENTRY: u32 = 79;
    pub const HEADING: u32 = 83;
    pub const LINK: u32 = 88;
    pub const DOCUMENT_WEB: u32 = 95;
    pub const STATIC: u32 = 116;
}
/// State numbers from the same place.
pub(super) mod state {
    pub const BUSY: u32 = 3;
    pub const CHECKED: u32 = 4;
    pub const EDITABLE: u32 = 7;
    pub const FOCUSED: u32 = 12;
    pub const MULTI_LINE: u32 = 17;
    pub const SELECTED: u32 = 23;
    pub const SENSITIVE: u32 = 24;
    pub const SHOWING: u32 = 25;
    pub const READ_ONLY: u32 = 43;
}

const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const CALL_LIMIT: Duration = Duration::from_secs(5);

/// Bus name and object path.
pub(super) type Ref = (String, OwnedObjectPath);
/// x, y, width and height on the screen.
pub(super) type Extents = (i32, i32, i32, i32);

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct States(u64);

impl States {
    pub fn has(self, state: u32) -> bool {
        self.0 & (1 << state) != 0
    }
}

pub(super) struct A11y {
    session_bus: String,
    /// The connection and how many came before it.
    link: RwLock<(u32, Connection)>,
    /// When the bus went away, until the browser is read again.
    lost: Mutex<Option<Instant>>,
}

/// What one window of Chromium shows, page contents aside.
pub(super) struct Window {
    pub frame: Ref,
    /// The visible page and its address.
    pub page: Option<(Ref, String)>,
    /// The tab strip, and which tab is selected.
    pub tabs: Vec<(Ref, bool)>,
    pub address_bar: Option<Ref>,
    /// Without a tab strip or an address bar to type in.
    pub popup: bool,
    /// A dialog of the browser itself, by title.
    pub dialog: Option<String>,
    /// The JavaScript dialog a page opened. Chromium leaves the page and the
    /// tabs out of the tree while it is open.
    pub script: Option<Dialog>,
}

/// An open alert, confirm, prompt or beforeunload.
pub(super) struct Dialog {
    pub node: Ref,
    title: String,
    pub message: String,
    /// Where a prompt is answered.
    pub field: Option<Ref>,
    buttons: Vec<(String, Ref)>,
}

/// Only Chromium writes these titles, and pages are never searched for them.
fn from_script(title: &str) -> bool {
    title.ends_with(" says") || leaves_page(title)
}

fn leaves_page(title: &str) -> bool {
    matches!(
        title,
        "Leave site?" | "Reload site?" | "Leave app?" | "Reload app?"
    )
}

impl Dialog {
    fn button_named(&self, names: &[&str]) -> Option<&Ref> {
        self.buttons
            .iter()
            .find(|button| names.contains(&button.0.as_str()))
            .map(|button| &button.1)
    }

    /// The site that opened it, as Chromium wrote it; beforeunload names none.
    pub fn site(&self) -> Option<&str> {
        let site = self.title.strip_suffix(" says")?;
        Some(site.strip_prefix("An embedded page at ").unwrap_or(site))
    }

    pub fn kind(&self) -> &'static str {
        if leaves_page(&self.title) {
            "beforeunload"
        } else if self.field.is_some() {
            "prompt"
        } else if self.button_named(&["Cancel"]).is_some() {
            "confirm"
        } else {
            "alert"
        }
    }

    /// The button that gives this answer; an alert only has one.
    pub fn button(&self, accept: bool) -> Option<&Ref> {
        match (self.kind(), accept) {
            ("beforeunload", true) => self.button_named(&["Leave", "Reload"]),
            ("alert", _) | (_, true) => self.button_named(&["OK"]),
            (_, false) => self.button_named(&["Cancel"]),
        }
    }
}

fn text_error(error: impl std::fmt::Display) -> String {
    format!("accessibility bus: {error}")
}

fn object(name: &str, path: &'static str) -> Result<Ref, String> {
    let path = ObjectPath::try_from(path).map_err(text_error)?;
    Ok((name.to_owned(), path.into()))
}

/// Runs calls a few at a time, keeping their order; Chromium answers one by one.
pub(super) async fn all<F: Future>(calls: Vec<F>) -> Vec<F::Output> {
    stream::iter(calls).buffered(32).collect().await
}

async fn open_bus(session_bus: &str) -> zbus::Result<Connection> {
    let session = Builder::address(session_bus)?.build().await?;
    let (name, path) = ("org.a11y.Bus", "/org/a11y/bus");
    let reply = session
        .call_method(Some(name), path, Some(name), "GetAddress", &())
        .await?;
    let address: String = reply.body().deserialize()?;
    Builder::address(address.as_str())?.build().await
}

impl A11y {
    pub async fn connect(session_bus: &str) -> Result<Self, String> {
        let link = open_bus(session_bus).await.map_err(text_error)?;
        Ok(Self {
            session_bus: session_bus.to_owned(),
            link: RwLock::new((0, link)),
            lost: Mutex::new(None),
        })
    }

    /// How long the browser has not been readable since the bus went away.
    pub fn lost_for(&self) -> Option<Duration> {
        let lost = self.lost.lock().unwrap_or_else(|e| e.into_inner());
        lost.map(|since| since.elapsed())
    }

    fn set_lost(&self, now: bool) {
        let mut lost = self.lost.lock().unwrap_or_else(|e| e.into_inner());
        *lost = now.then(|| lost.unwrap_or_else(Instant::now));
    }

    /// Replaces connection number `broken`, unless another call already did.
    async fn reconnect(&self, broken: u32) -> Result<(), String> {
        let mut link = self.link.write().await;
        if link.0 == broken {
            eprintln!("doghot: the accessibility bus closed the connection; opening another");
            let next = tokio::time::timeout(CALL_LIMIT, open_bus(&self.session_bus))
                .await
                .map_err(|_| "accessibility bus: connecting timed out")?;
            *link = (broken + 1, next.map_err(text_error)?);
        }
        Ok(())
    }

    /// Every call only reads, so it can be repeated on a new connection.
    async fn call<B, R>(&self, node: &Ref, iface: &str, method: &str, body: &B) -> Result<R, String>
    where
        B: Serialize + DynamicType + Sync,
        R: DeserializeOwned + Type,
    {
        let mut repeated = false;
        loop {
            let (number, link) = self.link.read().await.clone();
            let call = link.call_method(
                Some(node.0.as_str()),
                node.1.as_str(),
                Some(iface),
                method,
                body,
            );
            let reply = tokio::time::timeout(CALL_LIMIT, call)
                .await
                .map_err(|_| format!("accessibility bus: {method} timed out"))?;
            if let (Err(zbus::Error::InputOutput(_)), false) = (&reply, repeated) {
                repeated = true;
                self.set_lost(true);
                self.reconnect(number).await?;
                continue;
            }
            let reply = reply.map_err(text_error)?;
            let body = reply.body();
            let value: Result<R, zbus::Error> = body.deserialize();
            return value.map_err(text_error);
        }
    }

    pub async fn children(&self, node: &Ref) -> Result<Vec<Ref>, String> {
        self.call(node, ACCESSIBLE, "GetChildren", &()).await
    }

    pub async fn role(&self, node: &Ref) -> Result<u32, String> {
        self.call(node, ACCESSIBLE, "GetRole", &()).await
    }

    pub async fn states(&self, node: &Ref) -> Result<States, String> {
        let words: Vec<u32> = self.call(node, ACCESSIBLE, "GetState", &()).await?;
        let word = |i: usize| u64::from(words.get(i).copied().unwrap_or(0));
        Ok(States(word(0) | (word(1) << 32)))
    }

    pub async fn attributes(&self, node: &Ref) -> Result<HashMap<String, String>, String> {
        self.call(node, ACCESSIBLE, "GetAttributes", &()).await
    }

    pub async fn parent(&self, node: &Ref) -> Result<Ref, String> {
        let property = (ACCESSIBLE, "Parent");
        let value: OwnedValue = self
            .call(node, "org.freedesktop.DBus.Properties", "Get", &property)
            .await?;
        let Value::Structure(parent) = &*value else {
            return Err("the parent of an element is unknown".into());
        };
        let [Value::Str(name), Value::ObjectPath(path)] = parent.fields() else {
            return Err("the parent of an element is unknown".into());
        };
        Ok((name.to_string(), path.to_owned().into()))
    }

    /// The document `node` is in: the page or one of its frames.
    pub async fn document_of(&self, node: &Ref) -> Result<Ref, String> {
        let mut node = node.clone();
        for _ in 0..500 {
            node = self.parent(&node).await?;
            if self.role(&node).await? == role::DOCUMENT_WEB {
                return Ok(node);
            }
        }
        Err("the element is too deep in the page".into())
    }

    pub async fn name(&self, node: &Ref) -> Result<String, String> {
        let property = (ACCESSIBLE, "Name");
        let value: OwnedValue = self
            .call(node, "org.freedesktop.DBus.Properties", "Get", &property)
            .await?;
        String::try_from(value).map_err(text_error)
    }

    pub async fn extents(&self, node: &Ref) -> Result<Extents, String> {
        // 0 asks for screen coordinates.
        self.call(node, "org.a11y.atspi.Component", "GetExtents", &(0_u32,))
            .await
    }

    pub async fn text(&self, node: &Ref) -> Result<String, String> {
        self.call(node, "org.a11y.atspi.Text", "GetText", &(0_i32, -1_i32))
            .await
    }

    /// The address of a document. Chromium gives none for `about:blank`; a
    /// document without address that has contents stays unknown, empty here.
    pub async fn address(&self, document: &Ref) -> Result<String, String> {
        let mut attributes: HashMap<String, String> = self
            .call(document, "org.a11y.atspi.Document", "GetAttributes", &())
            .await?;
        let address = attributes.remove("URI").unwrap_or_default();
        if address.is_empty() && self.children(document).await?.is_empty() {
            return Ok("about:blank".into());
        }
        Ok(address)
    }

    /// Descendants with any of `roles` in document order; `max` 0 means all.
    pub async fn descendants(
        &self,
        root: &Ref,
        roles: &[u32],
        max: i32,
    ) -> Result<Vec<Ref>, String> {
        self.matches(root, roles, 0, max).await
    }

    /// The descendants that have the keyboard focus.
    pub async fn focused(&self, root: &Ref) -> Result<Vec<Ref>, String> {
        self.matches(root, &[], 1 << state::FOCUSED, 0).await
    }

    async fn matches(
        &self,
        root: &Ref,
        roles: &[u32],
        states: i32,
        max: i32,
    ) -> Result<Vec<Ref>, String> {
        const ALL: i32 = 1;
        const ANY: i32 = 2;
        const DOCUMENT_ORDER: u32 = 1;
        let mut bits = vec![0_i32; 5];
        for role in roles {
            bits[(role / 32) as usize] |= (1_u32 << (role % 32)) as i32;
        }
        let rule = (
            vec![states, 0],
            ALL,
            HashMap::<&str, &str>::new(),
            ALL,
            bits,
            ANY,
            Vec::<&str>::new(),
            ALL,
            false,
        );
        let query = (rule, DOCUMENT_ORDER, max, true);
        self.call(root, "org.a11y.atspi.Collection", "GetMatches", &query)
            .await
    }

    async fn read_dialog(&self, node: Ref, title: String) -> Result<Dialog, String> {
        let mut level = self.children(&node).await?;
        let mut dialog = Dialog {
            node,
            title,
            message: String::new(),
            field: None,
            buttons: Vec::new(),
        };
        let mut lines = Vec::new();
        while !level.is_empty() {
            let mut next = Vec::new();
            for node in level {
                match self.role(&node).await? {
                    role::DOCUMENT_WEB => {}
                    role::PUSH_BUTTON => dialog.buttons.push((self.name(&node).await?, node)),
                    role::ENTRY => dialog.field = Some(node),
                    role::STATIC | role::LABEL => {
                        let line = self.name(&node).await?;
                        if !line.is_empty() && line != dialog.title {
                            lines.push(line);
                        }
                    }
                    _ => next.extend(self.children(&node).await?),
                }
            }
            level = next;
        }
        // The question of a prompt is the name of its field.
        if let (true, Some(field)) = (lines.is_empty(), &dialog.field) {
            lines.push(self.name(field).await?);
        }
        dialog.message = lines.join("\n");
        Ok(dialog)
    }

    /// Every browser window, in the order they were opened.
    pub async fn windows(&self) -> Result<Vec<Window>, String> {
        let registry = object("org.a11y.atspi.Registry", "/org/a11y/atspi/accessible/root")?;
        let mut windows = Vec::new();
        let mut loose: Vec<Window> = Vec::new();
        for application in self.children(&registry).await? {
            // What went away meanwhile has nothing to show.
            for top in self.children(&application).await.unwrap_or_default() {
                let Ok(role) = self.role(&top).await else {
                    continue;
                };
                let window = self.window(top).await?;
                let is_dialog = matches!(role, role::DIALOG | role::ALERT);
                if window.page.is_some()
                    || window.address_bar.is_some()
                    || !window.tabs.is_empty()
                    || (window.script.is_some() && !is_dialog)
                {
                    windows.push(window);
                } else if window.script.is_some() || window.dialog.is_some() {
                    loose.push(window);
                }
            }
        }
        // A dialog listed on its own belongs to a window that hides its page.
        for dialog in loose {
            let node = |w: &Window| w.script.as_ref().map(|script| script.node.clone());
            let known = node(&dialog).is_some() && windows.iter().any(|w| node(w) == node(&dialog));
            let covered = |w: &&mut Window| w.page.is_none() && w.script.is_none();
            if known {
                continue;
            }
            if let Some(window) = windows.iter_mut().find(covered) {
                window.script = dialog.script;
                window.dialog = window.dialog.take().or(dialog.dialog);
            }
        }
        if !windows.is_empty() {
            self.set_lost(false);
        }
        Ok(windows)
    }

    /// Walks the controls of one window without entering any page.
    async fn window(&self, frame: Ref) -> Result<Window, String> {
        let mut found = Window {
            frame: frame.clone(),
            page: None,
            tabs: Vec::new(),
            address_bar: None,
            popup: false,
            dialog: None,
            script: None,
        };
        let mut fixed_bar = false;
        let mut script = None;
        let mut pages: Vec<(Ref, String)> = Vec::new();
        let mut level = vec![frame];
        let mut seen = 0;
        while !level.is_empty() {
            seen += level.len();
            if seen > 3_000 {
                return Err("the browser window has too many controls to read".into());
            }
            let roles = all(level.iter().map(|node| self.role(node)).collect()).await;
            let mut inner = Vec::new();
            for (node, role) in level.into_iter().zip(roles) {
                // A control that went away meanwhile has nothing to show.
                let Ok(role) = role else { continue };
                match role {
                    role::DOCUMENT_WEB => {
                        if self.states(&node).await?.has(state::SHOWING) {
                            let address = self.address(&node).await?;
                            let own_ui = address.starts_with("chrome")
                                && !address.starts_with("chrome://new")
                                && !address.starts_with("chrome-error:");
                            if !own_ui {
                                pages.push((node, address));
                            }
                        }
                        continue;
                    }
                    // It can list thousands of files.
                    role::FILE_CHOOSER => continue,
                    role::PAGE_TAB => {
                        let selected = self.states(&node).await?.has(state::SELECTED);
                        found.tabs.push((node, selected));
                        continue;
                    }
                    role::ENTRY if found.address_bar.is_none() => {
                        if self.name(&node).await?.starts_with("Address") {
                            fixed_bar = self.states(&node).await?.has(state::READ_ONLY);
                            found.address_bar = Some(node.clone());
                        }
                    }
                    role::DIALOG | role::ALERT => {
                        let name = self.name(&node).await?;
                        if from_script(&name) {
                            script = script.or(Some((node, name)));
                            continue;
                        }
                        if found.dialog.is_none() && !name.is_empty() {
                            found.dialog = Some(name);
                        }
                    }
                    _ => {}
                }
                inner.push(node);
            }
            level = all(inner.iter().map(|node| self.children(node)).collect())
                .await
                .into_iter()
                .flatten()
                .flatten()
                .collect();
        }
        found.popup = fixed_bar || found.tabs.is_empty();
        // With two pages side by side it is unknown which one is meant.
        if pages.len() == 1 {
            found.page = pages.pop();
        }
        if let Some((node, title)) = script {
            found.script = Some(self.read_dialog(node, title).await?);
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dialog(title: &str, field: bool, buttons: &[&str]) -> Dialog {
        let node = |name: &str| object(name, "/node").unwrap();
        Dialog {
            node: node("dialog"),
            title: title.into(),
            message: String::new(),
            field: field.then(|| node("field")),
            buttons: buttons.iter().map(|b| ((*b).to_owned(), node(b))).collect(),
        }
    }

    #[test]
    fn each_dialog_is_answered_with_its_own_button() {
        let both = &["OK", "Cancel"][..];
        for (dialog, kind, accept, dismiss) in [
            (dialog("a.test says", false, &["OK"]), "alert", "OK", "OK"),
            (
                dialog("a.test says", false, both),
                "confirm",
                "OK",
                "Cancel",
            ),
            (dialog("a.test says", true, both), "prompt", "OK", "Cancel"),
            (
                dialog("Leave site?", false, &["Leave", "Cancel"]),
                "beforeunload",
                "Leave",
                "Cancel",
            ),
        ] {
            assert_eq!(dialog.kind(), kind);
            assert_eq!(dialog.button(true).unwrap().0, accept);
            assert_eq!(dialog.button(false).unwrap().0, dismiss);
        }
        let embedded = dialog("An embedded page at a.test:80 says", false, both);
        assert_eq!(embedded.site(), Some("a.test:80"));
        let unknown = dialog("a.test says", false, &["Aceptar"]);
        assert!(unknown.button(true).is_none());
    }

    #[test]
    fn dialogs_of_the_browser_are_not_from_a_page() {
        assert!(from_script("An embedded page at a.test says"));
        for title in ["", "Sign in", "Open xdg-open?", "Download multiple files"] {
            assert!(!from_script(title));
        }
    }
}
