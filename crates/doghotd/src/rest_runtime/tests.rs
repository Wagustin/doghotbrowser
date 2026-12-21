use super::*;
use crate::rest::CdpDiscard;
use doghot_cdp::Allowlist;
use serde_json::{json, Value};
use std::sync::Mutex;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

type RecordedCalls = Arc<Mutex<Vec<(String, Value)>>>;

fn mock_cdp(fail_freeze: bool) -> (CdpClient, RecordedCalls) {
    let (client_read, server_write) = tokio::io::duplex(4096);
    let (server_read, client_write) = tokio::io::duplex(4096);
    let (_, mut server_write) = tokio::io::split(server_write);
    let cdp = CdpClient::from_pipe(client_read, client_write, Allowlist);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_bg = seen.clone();
    tokio::spawn(async move {
        let mut reader = BufReader::new(server_read);
        let mut line = Vec::new();
        loop {
            line.clear();
            if reader.read_until(0, &mut line).await.unwrap_or(0) == 0 {
                break;
            }
            let req: Value = serde_json::from_slice(&line[..line.len() - 1]).unwrap();
            let method = req["method"].as_str().unwrap().to_owned();
            seen_bg
                .lock()
                .unwrap()
                .push((method.clone(), req["params"].clone()));
            let resp = if fail_freeze && method == "Page.setWebLifecycleState" {
                json!({"id": req["id"], "error": {"code": -32000, "message": "boom"}})
            } else {
                let result = match method.as_str() {
                    "Target.attachToTarget" => json!({"sessionId": "sess-1"}),
                    _ => json!({}),
                };
                json!({"id": req["id"], "result": result})
            };
            server_write
                .write_all(&serde_json::to_vec(&resp).unwrap())
                .await
                .unwrap();
            server_write.write_all(&[0]).await.unwrap();
        }
    });
    (cdp, seen)
}

#[tokio::test(flavor = "multi_thread")]
async fn freeze_always_detaches_even_when_lifecycle_fails() {
    let (cdp, seen) = mock_cdp(true);
    let mut adapter = cdp::RestCdp { cdp };
    assert!(adapter.freeze("tab-xyz").await.is_err());
    let calls = seen.lock().unwrap().clone();
    assert_eq!(calls[0].0, "Target.attachToTarget");
    assert_eq!(calls[0].1["targetId"], "tab-xyz");
    assert_eq!(calls[1].0, "Page.setWebLifecycleState");
    assert_eq!(calls[2].0, "Target.detachFromTarget");
    assert_eq!(calls[2].1["sessionId"], "sess-1");
}

#[tokio::test(flavor = "multi_thread")]
async fn discard_targets_exact_target_id() {
    let (cdp, seen) = mock_cdp(false);
    let mut adapter = cdp::RestCdp { cdp };
    adapter.discard("stable-id-42").await.unwrap();
    let calls = seen.lock().unwrap().clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "Target.closeTarget");
    assert_eq!(calls[0].1["targetId"], "stable-id-42");
}

#[test]
fn request_during_hibernate_tick_prevents_sigterm() {
    let ctrl = HibernateCtrl::new("hibernate".into());
    let request = InFlight::begin();
    let tick_activity = crate::rest::unix_now_ms().saturating_sub(10_000);
    crate::rest::record_agent_activity();
    assert!(crate::rest::activity().0 > tick_activity);
    assert!(!hibernate::try_begin_hibernate(&ctrl));
    drop(request);
    assert!(hibernate::try_begin_hibernate(&ctrl));
}
