//! Chromium without the DevTools protocol, read through our own extension. In
//! development: what is not written yet answers an error, and nothing can be
//! clicked or typed.
use super::{Attached, Driver, DriverHandle, Hit, Node, Press, Tab, TabList};
use crate::{guard::net::NetPolicy, supervisor::ChromiumConfig};
use doghot_proto::View;
use link::Link;
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

pub(crate) mod host;
mod link;

/// The socket, in the state directory, that the native host connects to.
const SOCKET: &str = "ext.sock";
const ASK: Duration = Duration::from_secs(10);

struct ExtensionDriver {
    link: Link,
    net: NetPolicy,
}

pub(crate) fn new(state_dir: &Path) -> Result<DriverHandle, String> {
    Ok(Arc::new(ExtensionDriver {
        link: Link::open(&state_dir.join(SOCKET))?,
        net: NetPolicy::from_env(),
    }))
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

/// The tabs of an answer, the one in front marked as attached.
fn read_tabs(answer: &Value) -> Result<Vec<Tab>, String> {
    let list = answer.as_array().ok_or("invalid tab list")?;
    let front = |tab: &&Value| tab["active"] == true && tab["focused"] == true;
    let current = list
        .iter()
        .find(front)
        .or_else(|| list.iter().find(|tab| tab["active"] == true))
        .or_else(|| list.first())
        .map(|tab| tab["id"].clone());
    let text = |tab: &Value, key: &str| tab[key].as_str().unwrap_or_default().to_owned();
    Ok(list
        .iter()
        .map(|tab| Tab {
            id: text(tab, "id"),
            url: text(tab, "url"),
            title: text(tab, "title"),
            opener: tab["opener"].as_str().map(str::to_owned),
            attached: Some(&tab["id"]) == current.as_ref(),
            page: true,
        })
        .collect())
}

#[async_trait::async_trait]
impl Driver for ExtensionDriver {
    fn needs_point_check(&self) -> bool {
        true
    }

    fn takes_point(&self, _session: &str, _x: i32, _y: i32) -> bool {
        false
    }

    fn started(&self, pid: u32) {
        self.link.expect(pid);
    }

    async fn connect(&self, _downloads: &Path) -> Result<Attached, String> {
        let start = Instant::now();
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
        let mut tabs = read_tabs(&self.link.ask("tabs", json!({}), ASK).await?)?;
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

    async fn open_tab(&self, _url: &str) -> Result<String, String> {
        missing("opening a tab")
    }

    async fn activate_tab(&self, _id: &str) -> Result<(), String> {
        missing("changing tabs")
    }

    async fn close_tab(&self, _id: &str) -> Result<(), String> {
        missing("closing a tab")
    }

    async fn freeze_tab(&self, _id: &str) -> Result<(), String> {
        missing("freezing a tab")
    }

    async fn attach_tab(&self, id: &str) -> Result<Option<String>, String> {
        Ok(Some(id.to_owned()))
    }

    async fn detach(&self, _session: &str) {}

    async fn enable_events(&self, _session: &str) {}

    async fn navigate(&self, _: &str, _: &str, _: &str, _: u64) -> Result<u64, String> {
        missing("navigating")
    }

    async fn show_blank(&self, _session: &str) -> Result<(), String> {
        missing("showing a blank page")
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
    fn the_tab_in_front_is_the_current_one() {
        let answer = json!([
            {"id": "1", "url": "a", "active": true, "focused": false},
            {"id": "2", "url": "b", "active": false, "focused": true},
            {"id": "3", "url": "c", "active": true, "focused": true, "opener": "1"},
        ]);
        let tabs = read_tabs(&answer).unwrap();
        let attached: Vec<_> = tabs.iter().filter(|t| t.attached).map(|t| &t.id).collect();
        assert_eq!(attached, ["3"]);
        assert_eq!(tabs[2].opener.as_deref(), Some("1"));
    }
}
