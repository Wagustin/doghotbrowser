//! Chromium over the DevTools protocol on a pipe.
use super::{Attached, Driver, DriverHandle, Focus, Hit, Node, Picture, Press, Tab, TabList};
use doghot_cdp::{Allowlist, CdpClient};
use doghot_proto::View;
use serde_json::{json, Value};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::io::{AsyncRead, AsyncWrite};

mod capture;
mod connect;
mod dialog;
mod dom;
mod focus;
mod navigate;
#[cfg(test)]
mod tests;

struct CdpDriver(CdpClient);

/// Talks to a Chromium started with `--remote-debugging-pipe`.
pub(crate) fn from_pipe(
    read: impl AsyncRead + Send + 'static,
    write: impl AsyncWrite + Send + 'static,
) -> DriverHandle {
    Arc::new(CdpDriver(CdpClient::from_pipe(read, write, Allowlist)))
}

fn tab_list(listing: Value) -> Result<TabList, String> {
    let text = |info: &Value, key: &str| info[key].as_str().unwrap_or_default().to_owned();
    let tabs = listing["targetInfos"]
        .as_array()
        .ok_or("invalid target list")?
        .iter()
        .map(|info| Tab {
            id: text(info, "targetId"),
            url: text(info, "url"),
            title: text(info, "title"),
            opener: info["openerId"].as_str().map(str::to_owned),
            attached: info["attached"] == true,
            page: info["type"] == "page",
        })
        .collect();
    Ok(TabList { tabs, listing })
}

impl CdpDriver {
    /// Runs a command whose answer carries nothing of interest.
    async fn run(&self, session: Option<&str>, method: &str, params: Value) -> Result<(), String> {
        self.0
            .call(session, method, params)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

#[async_trait::async_trait]
impl Driver for CdpDriver {
    fn keeps_tabs(&self) -> bool {
        true
    }

    async fn connect(&self, downloads: &Path) -> Result<Attached, String> {
        connect::connect(&self.0, downloads).await
    }

    async fn close(&self) {
        let _ = self.run(None, "Browser.close", json!({})).await;
    }

    async fn relieve_memory(&self) -> Result<(), String> {
        self.run(
            None,
            "Memory.simulatePressureNotification",
            json!({"level": "critical"}),
        )
        .await
    }

    async fn tabs(&self) -> Result<TabList, String> {
        self.0
            .call(None, "Target.getTargets", json!({}))
            .await
            .map_err(|e| e.to_string())
            .and_then(tab_list)
    }

    async fn tabs_within(&self, limit: Duration) -> Result<TabList, String> {
        tokio::time::timeout(limit, self.tabs())
            .await
            .map_err(|_| "Target.getTargets timed out".to_owned())?
    }

    async fn open_tab(&self, url: &str) -> Result<String, String> {
        let created = self
            .0
            .call(None, "Target.createTarget", json!({"url": url}))
            .await
            .map_err(|e| e.to_string())?;
        Ok(created["targetId"]
            .as_str()
            .ok_or("createTarget returned no targetId")?
            .to_owned())
    }

    async fn activate_tab(&self, id: &str) -> Result<(), String> {
        self.run(None, "Target.activateTarget", json!({"targetId": id}))
            .await
    }

    async fn close_tab(&self, id: &str) -> Result<(), String> {
        self.run(None, "Target.closeTarget", json!({"targetId": id}))
            .await
    }

    async fn freeze_tab(&self, id: &str) -> Result<(), String> {
        let session = self.attach_tab(id).await?.ok_or("missing CDP session")?;
        let frozen = self
            .run(
                Some(&session),
                "Page.setWebLifecycleState",
                json!({"state": "frozen"}),
            )
            .await;
        // Always detach so we never leak CDP sessions or keep tabs flagged active.
        self.detach(&session).await;
        frozen
    }

    async fn attach_tab(&self, id: &str) -> Result<Option<String>, String> {
        let attached = self
            .0
            .call(
                None,
                "Target.attachToTarget",
                json!({"targetId": id, "flatten": true}),
            )
            .await
            .map_err(|e| e.to_string())?;
        Ok(attached["sessionId"].as_str().map(str::to_owned))
    }

    async fn detach(&self, session: &str) {
        let _ = self
            .run(
                None,
                "Target.detachFromTarget",
                json!({"sessionId": session}),
            )
            .await;
    }

    async fn enable_events(&self, session: &str) {
        // A page stuck in a loop never answers this.
        let enable = self.run(Some(session), "Page.enable", json!({}));
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), enable).await;
    }

    async fn navigate(
        &self,
        session: &str,
        url: &str,
        wait_mode: &str,
        timeout_ms: u64,
    ) -> Result<u64, String> {
        navigate::navigate_and_wait(&self.0, session, url, wait_mode, timeout_ms).await
    }

    async fn show_blank(&self, session: &str) -> Result<(), String> {
        self.run(
            Some(session),
            "Page.navigate",
            json!({"url": "about:blank"}),
        )
        .await
    }

    async fn bring_to_front(&self, session: &str) {
        let _ = self
            .run(Some(session), "Page.bringToFront", json!({}))
            .await;
    }

    async fn capture(
        &self,
        session: &str,
        view_id: u64,
        ids: &mut doghot_view::IdMap,
        full_page: bool,
    ) -> Result<View, String> {
        capture::capture(&self.0, session, view_id, ids, full_page).await
    }

    async fn screenshot(&self, session: &str) -> Result<String, String> {
        capture::screenshot(&self.0, session).await
    }

    async fn above_page(&self, session: &str, x: i32, y: i32) -> bool {
        dom::above_page(&self.0, session, x, y).await
    }

    async fn hit(&self, session: &str, x: i32, y: i32) -> Option<Hit> {
        dom::hit(&self.0, session, x, y).await
    }

    async fn label_at(&self, session: &str, x: i32, y: i32) -> Option<String> {
        let hit = dom::hit(&self.0, session, x, y).await?;
        let name = dom::accessible_name(&self.0, session, hit.node).await;
        Some(format!("{} {name:?}", hit.tag))
    }

    async fn names_under(&self, session: &str, x: i32, y: i32) -> Result<String, String> {
        dom::names_under(&self.0, session, x, y).await
    }

    async fn document(&self, session: &str, x: i32, y: i32) -> Result<Option<String>, String> {
        dom::document(&self.0, session, x, y).await
    }

    async fn picture(&self, session: &str, points: &[(i32, i32)]) -> Option<Picture> {
        let mut marks = Vec::with_capacity(points.len());
        for &(x, y) in points {
            marks.push(dom::place(&self.0, session, x, y).await?);
        }
        let jpeg = capture::screenshot(&self.0, session).await.ok()?;
        Some(Picture { jpeg, marks })
    }

    fn can_defer(&self) -> bool {
        true
    }

    async fn focused(&self, session: &str) -> Result<Option<Focus>, String> {
        focus::focus(&self.0, session).await
    }

    async fn multiline(&self, session: &str) -> bool {
        focus::multiline(&self.0, session).await
    }
    async fn insert_newline(&self, session: &str) -> Result<(), String> {
        let params = json!({"text": "\n"});
        self.run(Some(session), "Input.insertText", params)
            .await
            .map(|_| ())
    }
    async fn access_keys(&self, session: &str, key: char) -> Result<String, String> {
        focus::access_keys(&self.0, session, key).await
    }
    async fn key_target(&self, session: &str, press: Press) -> Result<Option<String>, String> {
        focus::key_target(&self.0, session, press).await
    }

    async fn is_focused(&self, session: &str, node: Node) -> bool {
        dom::is_focused(&self.0, session, node).await
    }

    async fn file_inputs(&self, session: &str) -> Result<Vec<Node>, String> {
        dom::file_inputs(&self.0, session).await
    }

    async fn set_file(&self, session: &str, node: Node, file: &Path) -> Result<(), String> {
        dom::set_file(&self.0, session, node, file).await
    }

    fn watch_dialogs(&self, session: &str) {
        dialog::watch(self.0.clone(), session);
    }

    async fn answer_dialog(
        &self,
        session: &str,
        accept: bool,
        text: Option<&str>,
    ) -> Result<(), String> {
        let mut params = json!({"accept": accept});
        if let Some(text) = text {
            params["promptText"] = json!(text);
        }
        self.run(Some(session), "Page.handleJavaScriptDialog", params)
            .await
    }
}
