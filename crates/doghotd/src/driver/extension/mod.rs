//! Chromium without the DevTools protocol, with our own extension to watch it.
//! In development: what is not written yet answers an error, and nothing can be
//! clicked or typed in a page.
use super::{Attached, Driver, DriverHandle, Hit, Node, Press, Tab, TabList};
use crate::{guard::net::NetPolicy, supervisor::ChromiumConfig};
use doghot_proto::View;
use doghot_x11::{input::Display, windows::forget_keys_window};
use link::Link;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

pub(crate) mod host;
mod hung;
mod link;
mod typing;

/// The socket, in the state directory, that the native host connects to.
const SOCKET: &str = "ext.sock";
const ASK: Duration = Duration::from_secs(10);

struct ExtensionDriver {
    link: Link,
    net: NetPolicy,
    display: Display,
    display_name: String,
    /// The tab the agent is on. A window that takes the focus does not change it.
    current: Mutex<String>,
    /// Who opened each tab. Kept here because the extension may forget.
    openers: Mutex<HashMap<String, String>>,
    /// The X window last seen for each browser window.
    windows: Mutex<HashMap<i64, u32>>,
    /// One address is typed at a time.
    typing: tokio::sync::Mutex<()>,
}

pub(crate) fn new(cfg: &ChromiumConfig, state_dir: &Path) -> Result<DriverHandle, String> {
    forget_keys_window();
    Ok(Arc::new(ExtensionDriver {
        link: Link::open(&state_dir.join(SOCKET))?,
        net: NetPolicy::from_env(),
        display: Display::connect(&cfg.display).map_err(|e| format!("X display: {e:?}"))?,
        display_name: cfg.display.clone(),
        current: Mutex::default(),
        openers: Mutex::default(),
        windows: Mutex::default(),
        typing: tokio::sync::Mutex::default(),
    }))
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|e| e.into_inner())
}

/// A tab and where it is.
struct Found {
    window: i64,
    popup: bool,
}

/// Those of the computer driver, without what only AT-SPI needs.
pub(crate) fn args(cfg: &ChromiumConfig) -> Vec<String> {
    let mut args = super::computer::args(cfg);
    args.retain(|arg| {
        !arg.starts_with("--force-renderer-accessibility")
            // It also stops Chromium from installing our extension.
            && arg != "--disable-default-apps"
    });
    args
}

fn missing<T>(what: &str) -> Result<T, String> {
    Err(format!(
        "{what} is not available yet with DOGHOT_DRIVER=extension"
    ))
}

/// The tabs of an answer. The one `current` names is marked as attached; when
/// there is none, the one in front is taken. A popup whose opener nobody saw is
/// given to the tab the agent was on, so that tab is not put away.
fn read_tabs(
    answer: &Value,
    current: &mut String,
    openers: &mut HashMap<String, String>,
) -> Result<Vec<Tab>, String> {
    let list = answer.as_array().ok_or("invalid tab list")?;
    let text = |tab: &Value, key: &str| tab[key].as_str().unwrap_or_default().to_owned();
    if !list.iter().any(|tab| tab["id"] == current.as_str()) {
        let front = |tab: &&Value| tab["active"] == true && tab["focused"] == true;
        let next = openers
            .get(current.as_str())
            .filter(|opener| list.iter().any(|tab| tab["id"] == opener.as_str()))
            .cloned()
            .or_else(|| list.iter().find(front).map(|tab| text(tab, "id")))
            .or_else(|| {
                let active = list.iter().find(|tab| tab["active"] == true);
                active.or(list.first()).map(|tab| text(tab, "id"))
            });
        *current = next.unwrap_or_default();
    }
    Ok(list
        .iter()
        .map(|tab| {
            let id = text(tab, "id");
            let said = text(tab, "opener");
            if !said.is_empty() {
                openers.insert(id.clone(), said);
            } else if tab["popup"] == true && id != *current {
                openers.entry(id.clone()).or_insert_with(|| current.clone());
            }
            Tab {
                url: text(tab, "url"),
                title: text(tab, "title"),
                opener: openers.get(&id).cloned(),
                attached: id == *current,
                page: true,
                id,
            }
        })
        .collect())
}

impl ExtensionDriver {
    fn windows(&self) -> MutexGuard<'_, HashMap<i64, u32>> {
        lock(&self.windows)
    }

    async fn find(&self, id: &str) -> Result<Found, String> {
        let answer = self.link.ask("tabs", json!({}), ASK).await?;
        let list = answer.as_array().ok_or("invalid tab list")?;
        let tab = list.iter().find(|tab| tab["id"] == id);
        let tab = tab.ok_or("the tab is closed")?;
        Ok(Found {
            window: tab["window"].as_i64().ok_or("invalid window")?,
            popup: tab["popup"] == true,
        })
    }

    async fn blank(&self, tab: &str) -> Result<(), String> {
        let limit = Duration::from_secs(7);
        self.link
            .ask("blank", json!({ "tab": tab }), limit)
            .await
            .map(drop)
    }
}

#[async_trait::async_trait]
impl Driver for ExtensionDriver {
    fn needs_point_check(&self) -> bool {
        true
    }

    // Letters, arrows and the wheel reach the page without any other check.
    async fn ready(&self, _session: &str) -> Result<(), String> {
        missing("the mouse and the keyboard")
    }

    fn takes_point(&self, _session: &str, _x: i32, _y: i32) -> bool {
        false
    }

    fn started(&self, pid: u32) {
        self.link.expect(pid);
        self.link.watch(pid);
    }

    async fn connect(&self, _downloads: &Path) -> Result<Attached, String> {
        let start = Instant::now();
        lock(&self.current).clear();
        self.link.ready(Duration::from_secs(30)).await?;
        loop {
            let tabs = self.tabs().await?;
            if let Some(tab) = tabs.tabs.iter().find(|tab| tab.attached) {
                return Ok(Attached {
                    tab: tab.id.clone(),
                    session: tab.id.clone(),
                });
            }
            if start.elapsed() > Duration::from_secs(30) {
                return Err("Chromium opened no tab".into());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    async fn close(&self) {
        // The last window takes the link with it, so no answer may come.
        let _ = self
            .link
            .ask("quit", json!({}), Duration::from_secs(2))
            .await;
    }

    async fn relieve_memory(&self) -> Result<(), String> {
        missing("relieving memory")
    }

    async fn tabs(&self) -> Result<TabList, String> {
        let answer = self.link.ask("tabs", json!({}), ASK).await?;
        let mut tabs = read_tabs(&answer, &mut lock(&self.current), &mut lock(&self.openers))?;
        for tab in &mut tabs {
            if self.net.check_page(&tab.url).await.is_err() {
                tab.title.clear();
            }
        }
        let infos: Vec<_> = tabs
            .iter()
            .map(|tab| {
                json!({
                    "targetId": tab.id, "type": "page", "url": tab.url, "title": tab.title,
                    "attached": tab.attached, "openerId": tab.opener,
                })
            })
            .collect();
        let listing = json!({ "targetInfos": infos });
        Ok(TabList { tabs, listing })
    }

    async fn tabs_within(&self, limit: Duration) -> Result<TabList, String> {
        tokio::time::timeout(limit, self.tabs())
            .await
            .map_err(|_| "reading the tabs timed out".to_owned())?
    }

    async fn open_tab(&self, url: &str) -> Result<String, String> {
        let answer = self.link.ask("create", json!({}), ASK).await?;
        let id = answer.as_str().ok_or("invalid tab id")?.to_owned();
        if url != "about:blank" {
            if let Err(error) = self.type_address(&id, url, "load", 15_000).await {
                let _ = self.close_tab(&id).await;
                return Err(error);
            }
        }
        Ok(id)
    }

    async fn activate_tab(&self, id: &str) -> Result<(), String> {
        let answer = self.link.ask("activate", json!({ "tab": id }), ASK).await?;
        self.raise(answer.as_i64().ok_or("invalid window")?)
            .await
            .map(drop)
    }

    async fn close_tab(&self, id: &str) -> Result<(), String> {
        self.link
            .ask("close", json!({ "tab": id }), ASK)
            .await
            .map(drop)
    }

    async fn freeze_tab(&self, _id: &str) -> Result<(), String> {
        missing("freezing a tab")
    }

    async fn attach_tab(&self, id: &str) -> Result<Option<String>, String> {
        self.find(id).await?;
        id.clone_into(&mut lock(&self.current));
        Ok(Some(id.to_owned()))
    }

    async fn detach(&self, _session: &str) {}

    async fn enable_events(&self, _session: &str) {}

    async fn navigate(
        &self,
        session: &str,
        url: &str,
        wait_mode: &str,
        timeout_ms: u64,
    ) -> Result<u64, String> {
        let start = Instant::now();
        if url == "about:blank" {
            self.blank(session).await?;
        } else {
            self.type_address(session, url, wait_mode, timeout_ms)
                .await?;
        }
        Ok(start.elapsed().as_millis() as u64)
    }

    async fn show_blank(&self, session: &str) -> Result<(), String> {
        self.blank(session).await
    }

    async fn bring_to_front(&self, _session: &str) {}

    async fn capture(
        &self,
        _session: &str,
        _view_id: u64,
        _ids: &mut doghot_view::IdMap,
        _full_page: bool,
    ) -> Result<View, String> {
        missing("reading the page")
    }

    async fn screenshot(&self, _session: &str) -> Result<String, String> {
        missing("a screenshot")
    }

    // No key and no click reaches a page until the guard is written.
    async fn check_keys(&self) -> Result<(), String> {
        missing("the keyboard")
    }

    async fn above_page(&self, _session: &str, _x: i32, _y: i32) -> bool {
        true
    }

    async fn hit(&self, _session: &str, _x: i32, _y: i32) -> Option<Hit> {
        None
    }

    async fn names_under(&self, _session: &str, _x: i32, _y: i32) -> Result<String, String> {
        missing("reading what is under the pointer")
    }

    async fn key_target(&self, _session: &str, _press: Press) -> Result<Option<String>, String> {
        missing("reading what a key would press")
    }

    async fn is_focused(&self, _session: &str, _node: Node) -> bool {
        false
    }

    async fn file_inputs(&self, _session: &str) -> Result<Vec<Node>, String> {
        missing("finding file fields")
    }

    async fn set_file(&self, _session: &str, _node: Node, _file: &Path) -> Result<(), String> {
        missing("attaching a file")
    }

    fn watch_dialogs(&self, _session: &str) {}

    async fn answer_dialog(&self, _: &str, _: bool, _: Option<&str>) -> Result<(), String> {
        missing("answering a dialog")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_debugging_no_accessibility_and_the_extension_can_install() {
        let mut cfg = ChromiumConfig::with_defaults("chromium".into(), "/p".into(), ":0".into());
        cfg.opts.low_memory = true;
        cfg.opts.extra_args = ["--remote-debugging-pipe", "--no-sandbox"]
            .map(str::to_owned)
            .to_vec();
        let args = args(&cfg);
        assert!(args.iter().any(|a| a == "--disable-gpu"));
        assert!(!args.iter().any(|a| a.contains("remote-debugging")
            || a.contains("sandbox")
            || a.contains("accessibility")
            || a == "--disable-default-apps"));
    }

    #[test]
    fn the_current_tab_does_not_follow_the_focus() {
        let answer = json!([
            {"id": "1", "url": "a", "active": true, "focused": false},
            {"id": "2", "url": "b", "active": true, "focused": true, "popup": true},
        ]);
        let (mut current, mut openers) = ("1".to_owned(), HashMap::new());
        let tabs = read_tabs(&answer, &mut current, &mut openers).unwrap();
        assert_eq!(current, "1");
        assert!(tabs[0].attached && !tabs[1].attached);
        // The popup nobody saw being opened belongs to the current tab.
        assert_eq!(tabs[1].opener.as_deref(), Some("1"));
    }

    #[test]
    fn a_closed_tab_gives_way_to_its_opener() {
        let answer = json!([
            {"id": "1", "active": false},
            {"id": "3", "active": true, "focused": true},
        ]);
        let mut current = "2".to_owned();
        let mut openers = HashMap::from([("2".to_owned(), "1".to_owned())]);
        read_tabs(&answer, &mut current, &mut openers).unwrap();
        assert_eq!(current, "1");
    }
}
