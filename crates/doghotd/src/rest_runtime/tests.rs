use super::*;
use crate::rest::CdpDiscard;
use doghot_cdp::Allowlist;
use doghot_rest::{RestEffect, RestState};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[test]
fn proposal_store_starts_empty() {
    assert!(pending().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn transitions_active_light_deep_without_nested_runtime() {
    let (client_read, server_write) = tokio::io::duplex(4096);
    let (server_read, client_write) = tokio::io::duplex(4096);
    let (_, mut server_write) = tokio::io::split(server_write);
    let cdp = CdpClient::from_pipe(client_read, client_write, Allowlist);
    let methods = Arc::new(Mutex::new(Vec::new()));
    let seen_methods = methods.clone();
    tokio::spawn(async move {
        let mut reader = BufReader::new(server_read);
        let mut line = Vec::new();
        loop {
            line.clear();
            if reader.read_until(0, &mut line).await.unwrap_or(0) == 0 {
                break;
            }
            let request: Value = serde_json::from_slice(&line[..line.len() - 1]).unwrap();
            let method = request["method"].as_str().unwrap();
            seen_methods
                .lock()
                .unwrap()
                .push((method.to_owned(), request["params"].clone()));
            let result = match method {
                "Target.getTargets" => json!({"targetInfos":[{"targetId":"tab","type":"page"}]}),
                "Target.attachToTarget" => json!({"sessionId":"session"}),
                _ => json!({}),
            };
            let response = json!({"id":request["id"],"result":result});
            server_write
                .write_all(&serde_json::to_vec(&response).unwrap())
                .await
                .unwrap();
            server_write.write_all(&[0]).await.unwrap();
        }
    });

    let config = RestConfig {
        light_after_ms: 2,
        deep_after_ms: 4,
        ..RestConfig::default()
    };
    let mut machine = RestMachine::new(config);
    let mut adapter = cdp::RestCdp { cdp: cdp.clone() };
    let input = RestInput {
        last_agent_ms: 10,
        last_human_ms: 10,
        tabs: vec![TabInfo {
            id: 0,
            ..Default::default()
        }],
    };

    assert_eq!(state(), "active");
    assert!(machine.tick(11, &input).is_empty());
    assert_eq!(machine.state(), RestState::Active);
    let effects = machine.tick(12, &input);
    assert!(effects.contains(&RestEffect::Freeze(0)));
    adapter.freeze(0).await.unwrap();
    publish_level(&cdp, 1).await;
    assert_eq!(state(), "light");

    let effects = machine.tick(14, &input);
    assert!(effects.contains(&RestEffect::PauseBrowser));
    publish_level(&cdp, 2).await;
    assert_eq!(state(), "deep");
    let methods = methods.lock().unwrap();
    assert!(methods
        .iter()
        .any(|(method, _)| method == "Target.getTargets"));
    assert!(methods
        .iter()
        .any(|(method, _)| method == "Target.attachToTarget"));
    assert!(methods
        .iter()
        .any(|(method, _)| method == "Page.setWebLifecycleState"));
    let pressure_levels: Vec<_> = methods
        .iter()
        .filter(|(method, _)| method == "Memory.simulatePressureNotification")
        .map(|(_, params)| params["level"].as_str().unwrap())
        .collect();
    assert_eq!(pressure_levels, ["moderate", "critical"]);
}
