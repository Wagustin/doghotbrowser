//! Records the open dialog from page events.
use crate::driver::dialog::{record, OpenDialog};
use doghot_cdp::CdpClient;
use serde_json::json;
use tokio::sync::broadcast::error::RecvError;

/// Tracks dialog events of one CDP pipe. Call it again after Chromium
/// restarts; a watcher whose pipe died exits when the channel closes.
pub(super) fn watch(cdp: CdpClient, session: &str) {
    let session = session.to_owned();
    // A dialog recorded before a restart or wake died with the old browser.
    record(None);
    tokio::spawn(async move {
        let mut events = cdp.events();
        let _ = cdp.call(Some(&session), "Page.enable", json!({})).await;
        // Drop the client so a dead pipe can close the event channel.
        drop(cdp);
        loop {
            match events.recv().await {
                Ok(event) => match event.method.as_str() {
                    "Page.javascriptDialogOpening" => record(Some(OpenDialog {
                        session: event.session.unwrap_or_default(),
                        kind: event.params["type"].as_str().unwrap_or("alert").to_owned(),
                        message: event.params["message"]
                            .as_str()
                            .unwrap_or_default()
                            .to_owned(),
                    })),
                    "Page.javascriptDialogClosed" => record(None),
                    _ => {}
                },
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            }
        }
    });
}
