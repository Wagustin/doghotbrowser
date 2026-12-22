//! JavaScript dialogs (alert, confirm, prompt, beforeunload) block the page
//! renderer, so captures hang while one is open. A listener task records the
//! open dialog from CDP events; the dialog tool answers it through
//! Page.handleJavaScriptDialog.
use doghot_cdp::CdpClient;
use serde_json::{json, Value};
use std::sync::Mutex;
use tokio::sync::broadcast::error::RecvError;

#[derive(Clone, Debug)]
pub(crate) struct OpenDialog {
    session: String,
    kind: String,
    message: String,
}

impl OpenDialog {
    pub(crate) fn note(&self) -> String {
        format!(
            "JavaScript dialog open: {} {:?}. Use dialog to accept or dismiss it.",
            self.kind, self.message
        )
    }
}

static OPEN: Mutex<Option<OpenDialog>> = Mutex::new(None);

fn slot() -> std::sync::MutexGuard<'static, Option<OpenDialog>> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// The dialog open on this session, if the listener recorded one. An empty
/// session matches any session, for events that arrive without a sessionId.
pub(crate) fn open(session: &str) -> Option<OpenDialog> {
    slot()
        .as_ref()
        .filter(|open| open.session.is_empty() || open.session == session)
        .cloned()
}

/// Answers the dialog of the active session.
pub(crate) async fn handle(cdp: &CdpClient, session: &str, args: &Value) -> Result<String, String> {
    let accept = args["accept"].as_bool().ok_or("accept is required")?;
    let mut params = json!({"accept": accept});
    if let Some(text) = args["text"].as_str() {
        params["promptText"] = json!(text);
    }
    cdp.call(Some(session), "Page.handleJavaScriptDialog", params)
        .await
        .map_err(|e| e.to_string())?;
    Ok(if accept {
        "accepted dialog".into()
    } else {
        "dismissed dialog".into()
    })
}

/// Tracks dialog events of one CDP pipe. Spawn it again after Chromium
/// restarts; a watcher whose pipe died exits when the channel closes.
pub(crate) fn spawn(cdp: CdpClient, session: &str) {
    let session = session.to_owned();
    // A dialog recorded before a restart or wake died with the old browser.
    *slot() = None;
    tokio::spawn(async move {
        let mut events = cdp.events();
        let _ = cdp.call(Some(&session), "Page.enable", json!({})).await;
        // Drop the client so a dead pipe can close the event channel.
        drop(cdp);
        loop {
            match events.recv().await {
                Ok(event) => match event.method.as_str() {
                    "Page.javascriptDialogOpening" => {
                        *slot() = Some(OpenDialog {
                            session: event.session.unwrap_or_default(),
                            kind: event.params["type"].as_str().unwrap_or("alert").to_owned(),
                            message: event.params["message"]
                                .as_str()
                                .unwrap_or_default()
                                .to_owned(),
                        });
                    }
                    "Page.javascriptDialogClosed" => *slot() = None,
                    _ => {}
                },
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            }
        }
    });
}
