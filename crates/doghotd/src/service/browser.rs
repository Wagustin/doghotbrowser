use doghot_cdp::CdpClient;
use serde_json::{json, Value};

#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct ParkedTab {
    pub title: String,
    pub url: String,
}

pub(crate) struct Live {
    pub cdp: CdpClient,
    pub session: String,
    pub target_id: String,
    pub pid: u32,
    pub parked: Vec<ParkedTab>,
}

pub(crate) type BrowserHandle = std::sync::Arc<tokio::sync::RwLock<Live>>;

/// Directory downloads land in; the `downloads` tool lists it too.
pub(crate) fn download_dir() -> std::path::PathBuf {
    std::env::var("DOGHOT_DOWNLOAD_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::PathBuf::from("/data/downloads"))
}

pub(crate) async fn attach(cdp: CdpClient, pid: u32) -> Result<Live, String> {
    // Chromium can drop the first command if it arrives before it starts
    // reading the pipe, so retry the handshake with short timeouts.
    let mut last = "Chromium CDP Browser.getVersion timed out".to_owned();
    let mut ready = false;
    for delay_ms in [100_u64, 150, 250, 400, 600, 1000, 1500, 2000] {
        match tokio::time::timeout(
            std::time::Duration::from_secs(3),
            cdp.call(None, "Browser.getVersion", json!({})),
        )
        .await
        {
            Ok(Ok(_)) => {
                ready = true;
                break;
            }
            Ok(Err(error)) => {
                last = format!("Chromium CDP startup handshake failed: {error}");
                tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            }
            Err(_) => {
                tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            }
        }
    }
    if !ready {
        return Err(last);
    }
    let targets = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        cdp.call(None, "Target.getTargets", json!({})),
    )
    .await
    .map_err(|_| "Chromium CDP Target.getTargets timed out".to_owned())?
    .map_err(|error| error.to_string())?;
    let target = targets
        .pointer("/targetInfos")
        .and_then(Value::as_array)
        .and_then(|items| items.iter().find(|item| item["type"] == "page"))
        .and_then(|item| item["targetId"].as_str())
        .ok_or_else(|| "no browser page target".to_owned())?;
    let attached = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        cdp.call(
            None,
            "Target.attachToTarget",
            json!({"targetId":target,"flatten":true}),
        ),
    )
    .await
    .map_err(|_| "Chromium CDP Target.attachToTarget timed out".to_owned())?
    .map_err(|error| error.to_string())?;
    let session = attached["sessionId"]
        .as_str()
        .ok_or_else(|| "target attach returned no session".to_owned())?
        .to_owned();
    let _ = cdp
        .call(
            Some(&session),
            "Browser.setDownloadBehavior",
            json!({
                "behavior": "allow",
                "downloadPath": download_dir().display().to_string(),
            }),
        )
        .await;
    Ok(Live {
        cdp,
        session,
        target_id: target.to_owned(),
        pid,
        parked: Vec::new(),
    })
}

pub(crate) struct CdpAdapter(pub(crate) CdpClient, pub(crate) String);

#[async_trait::async_trait]
impl doghot_view::CdpCall for CdpAdapter {
    async fn call(
        &self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> doghot_view::Result<Value> {
        self.0
            .call(session.or(Some(&self.1)), method, params)
            .await
            .map_err(|e| doghot_view::Error::Cdp(e.to_string()))
    }
}
