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

static STATE_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Defaults live under the state dir: it exists and is writable in every
/// deployment, while `/data` itself is root-owned in the image.
fn file_dir(var: &str, leaf: &str) -> std::path::PathBuf {
    std::env::var(var)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            STATE_DIR
                .get()
                .cloned()
                .unwrap_or_else(|| std::path::PathBuf::from("/data/state"))
                .join(leaf)
        })
}

/// Directory downloads land in; the `downloads` tool lists it too.
pub(crate) fn download_dir() -> std::path::PathBuf {
    file_dir("DOGHOT_DOWNLOAD_DIR", "downloads")
}

/// Root for files the `upload` tool may attach.
pub(crate) fn upload_dir() -> std::path::PathBuf {
    file_dir("DOGHOT_UPLOAD_DIR", "uploads")
}

/// Records the state dir and creates the upload and download dirs.
pub(crate) fn init_file_dirs(state_dir: &std::path::Path) {
    let _ = STATE_DIR.set(state_dir.to_path_buf());
    for dir in [upload_dir(), download_dir()] {
        if let Err(error) = std::fs::create_dir_all(&dir) {
            eprintln!("doghot: cannot create {}: {error}", dir.display());
        }
    }
}

fn first_page(targets: &Value) -> Option<String> {
    targets["targetInfos"].as_array()?.iter().find(|item| {
        item["type"] == "page"
            && !item["url"]
                .as_str()
                .unwrap_or("")
                .starts_with("devtools://")
    })?["targetId"]
        .as_str()
        .map(str::to_owned)
}

async fn target_call(cdp: &CdpClient, method: &str, params: Value) -> Result<Value, String> {
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        cdp.call(None, method, params),
    )
    .await
    .map_err(|_| format!("Chromium CDP {method} timed out"))?
    .map_err(|error| error.to_string())
}

/// Restored tabs appear some time after Chromium answers its first command, so
/// wait for one and open a blank tab only if none shows up.
async fn page_target(cdp: &CdpClient) -> Result<String, String> {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let targets = target_call(cdp, "Target.getTargets", json!({})).await?;
        if let Some(target) = first_page(&targets) {
            return Ok(target);
        }
        if tokio::time::Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    target_call(cdp, "Target.createTarget", json!({"url": "about:blank"})).await?["targetId"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "no browser page target".to_owned())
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
    let target = page_target(&cdp).await?;
    let attached = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        cdp.call(
            None,
            "Target.attachToTarget",
            json!({"targetId":&target,"flatten":true}),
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
            None,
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
        target_id: target,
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

#[cfg(test)]
mod tests {
    use super::{first_page, page_target};
    use doghot_cdp::{Allowlist, CdpClient};
    use serde_json::{json, Value};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    /// Answers `empty` target lists without pages before one with a page.
    fn browser(empty: usize) -> CdpClient {
        let (client_read, server_write) = tokio::io::duplex(4096);
        let (server_read, client_write) = tokio::io::duplex(4096);
        let (_, mut server_write) = tokio::io::split(server_write);
        let cdp = CdpClient::from_pipe(client_read, client_write, Allowlist);
        tokio::spawn(async move {
            let mut reader = BufReader::new(server_read);
            let mut line = Vec::new();
            let mut lists = 0;
            loop {
                line.clear();
                if reader.read_until(0, &mut line).await.unwrap_or(0) == 0 {
                    break;
                }
                let req: Value = serde_json::from_slice(&line[..line.len() - 1]).unwrap();
                let result = match req["method"].as_str().unwrap() {
                    "Target.createTarget" => json!({"targetId": "created"}),
                    _ => {
                        lists += 1;
                        if lists > empty {
                            json!({"targetInfos": [{"type": "page", "targetId": "restored"}]})
                        } else {
                            json!({"targetInfos": []})
                        }
                    }
                };
                let reply = json!({"id": req["id"], "result": result});
                server_write
                    .write_all(&serde_json::to_vec(&reply).unwrap())
                    .await
                    .unwrap();
                server_write.write_all(&[0]).await.unwrap();
            }
        });
        cdp
    }

    #[test]
    fn devtools_and_workers_are_not_pages() {
        let targets = json!({"targetInfos": [
            {"type": "service_worker", "targetId": "w"},
            {"type": "page", "targetId": "d", "url": "devtools://devtools/x"},
            {"type": "page", "targetId": "p", "url": "about:blank"},
        ]});
        assert_eq!(first_page(&targets).as_deref(), Some("p"));
    }

    #[tokio::test]
    async fn waits_for_restored_tabs() {
        assert_eq!(page_target(&browser(2)).await.unwrap(), "restored");
    }

    #[tokio::test]
    async fn opens_a_tab_when_none_appears() {
        assert_eq!(page_target(&browser(usize::MAX)).await.unwrap(), "created");
    }
}
