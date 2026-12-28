use super::*;
use std::sync::Mutex;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

type RecordedCalls = Arc<Mutex<Vec<(String, Value)>>>;

fn mock_cdp(fail_freeze: bool) -> (CdpDriver, RecordedCalls) {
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
    (CdpDriver(cdp), seen)
}

#[tokio::test(flavor = "multi_thread")]
async fn freeze_always_detaches_even_when_lifecycle_fails() {
    let (driver, seen) = mock_cdp(true);
    assert!(driver.freeze_tab("tab-xyz").await.is_err());
    let calls = seen.lock().unwrap().clone();
    assert_eq!(calls[0].0, "Target.attachToTarget");
    assert_eq!(calls[0].1["targetId"], "tab-xyz");
    assert_eq!(calls[1].0, "Page.setWebLifecycleState");
    assert_eq!(calls[2].0, "Target.detachFromTarget");
    assert_eq!(calls[2].1["sessionId"], "sess-1");
}

#[tokio::test(flavor = "multi_thread")]
async fn close_tab_targets_exact_target_id() {
    let (driver, seen) = mock_cdp(false);
    driver.close_tab("stable-id-42").await.unwrap();
    let calls = seen.lock().unwrap().clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "Target.closeTarget");
    assert_eq!(calls[0].1["targetId"], "stable-id-42");
}

#[tokio::test(flavor = "multi_thread")]
async fn names_that_cannot_be_read_are_an_error() {
    let (driver, _) = mock_cdp(false);
    assert!(driver.names_under("sess-1", 10, 10).await.is_err());
    assert!(driver.key_target("sess-1", Press::Enter).await.is_err());
}

#[test]
fn a_load_is_told_by_its_loader_and_full_address() {
    let tree = serde_json::json!({
        "frame": {"id": "top", "loaderId": "L1", "url": "https://a.test/x", "urlFragment": "#1"},
        "childFrames": [{"frame": {"id": "sub", "loaderId": "L2", "url": "https://a.test/y"}}],
    });
    let loads = super::dom::loads;
    assert_eq!(loads(&tree, "top").unwrap(), "L1 https://a.test/x#1");
    assert_eq!(loads(&tree, "").unwrap(), "L1 https://a.test/x#1");
    assert_eq!(
        loads(&tree, "sub").unwrap(),
        "L1 https://a.test/x#1\nL2 https://a.test/y"
    );
    assert!(loads(&tree, "gone").is_none());
    assert!(loads(&serde_json::json!({"frame": {"id": "top"}}), "top").is_none());
}

#[test]
fn only_googles_own_button_frame_may_be_clicked() {
    let targets = |kind: &str, url: &str| serde_json::json!({"targetInfos": [{"type": kind, "targetId": "F1", "url": url}]});
    let is = super::dom::google_button;
    let real = "https://accounts.google.com/gsi/button?client_id=x";
    assert!(is(&targets("iframe", real), "F1"));
    assert!(is(
        &targets("iframe", "https://accounts.google.com/gsi/button"),
        "F1"
    ));
    assert!(!is(&targets("iframe", real), "F2"));
    assert!(!is(&targets("iframe", real), ""));
    assert!(!is(&targets("page", real), "F1"));
    for other in [
        "http://accounts.google.com/gsi/button",
        "https://accounts.google.com.evil.test/gsi/button",
        "https://accounts.google.com/gsi/button2",
        "https://accounts.google.com/gsi/iframe/select",
        "https://js.stripe.com/v3/",
        "https://www.paypal.com/smart/buttons",
        "",
    ] {
        assert!(!is(&targets("iframe", other), "F1"), "{other}");
    }
    assert!(!is(&serde_json::json!({}), "F1"));
}
