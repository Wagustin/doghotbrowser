//! Navigation that ends when the page reports it finished loading.
use doghot_cdp::CdpClient;
use serde_json::{json, Value};
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::{sleep, timeout, Instant};

pub(super) async fn navigate_and_wait(
    cdp: &CdpClient,
    session: &str,
    url: &str,
    wait_mode: &str,
    timeout_ms: u64,
) -> Result<u64, String> {
    let t0 = Instant::now();
    let mut events = cdp.events();
    let enable = cdp.call(Some(session), "Page.enable", json!({}));
    let _ = timeout(Duration::from_secs(2), enable).await;
    let limit = if timeout_ms == 0 { 15_000 } else { timeout_ms }.clamp(500, 30_000);
    let reply = timeout(
        Duration::from_millis(limit),
        cdp.call(Some(session), "Page.navigate", json!({"url": url})),
    )
    .await
    .map_err(|_| match crate::driver::dialog::open(session) {
        Some(dialog) => dialog.note(),
        None => format!(
            "navigate timed out after {limit} ms for {url}; if the page in this tab is stuck, \
             open it with doghot.tabs.new(url)"
        ),
    })?
    .map_err(|e| e.to_string())?;
    // Downloads report ERR_ABORTED and are not failures.
    if let Some(error) = reply.get("errorText").and_then(Value::as_str) {
        if !error.is_empty() && error != "net::ERR_ABORTED" {
            return Err(format!("navigate failed: {error} for {url}"));
        }
    }
    let main_frame = reply
        .get("frameId")
        .and_then(Value::as_str)
        .map(str::to_owned);
    if wait_mode != "none" {
        let ms = if timeout_ms == 0 { 15_000 } else { timeout_ms }.clamp(500, 30_000);
        let deadline = Instant::now() + Duration::from_millis(ms);
        loop {
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                break;
            }
            match timeout(rem, events.recv()).await {
                Ok(Ok(ev)) => {
                    if ev.session.as_deref() != Some(session) {
                        continue;
                    }
                    let main_stopped = ev.method == "Page.frameStoppedLoading"
                        && main_frame
                            .as_deref()
                            .is_none_or(|id| ev.params["frameId"].as_str() == Some(id));
                    if ev.method == "Page.loadEventFired" || main_stopped {
                        break;
                    }
                }
                Ok(Err(RecvError::Lagged(_))) => continue,
                Ok(Err(RecvError::Closed)) | Err(_) => break,
            }
        }
        sleep(Duration::from_millis(150)).await;
    }
    Ok(t0.elapsed().as_millis() as u64)
}
