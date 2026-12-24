//! Elements under a point, their accessibility data and file inputs.
use crate::driver::{Hit, Node};
use doghot_cdp::CdpClient;
use serde_json::{json, Value};
use std::path::Path;

/// Window bounds and layout metrics, which place the page on the screen.
async fn geometry(cdp: &CdpClient, session: &str) -> Option<(Value, Value)> {
    let window = cdp
        .call(Some(session), "Browser.getWindowForTarget", json!({}))
        .await
        .ok()?;
    let metrics = cdp
        .call(Some(session), "Page.getLayoutMetrics", json!({}))
        .await
        .ok()?;
    Some((window, metrics))
}

pub(super) async fn above_page(cdp: &CdpClient, session: &str, x: i32, y: i32) -> bool {
    geometry(cdp, session)
        .await
        .is_some_and(|(window, metrics)| doghot_view::screen_to_css(&window, &metrics, x, y).1 < 0)
}

/// CDP takes viewport CSS pixels, not screen pixels.
pub(super) async fn hit(cdp: &CdpClient, session: &str, x: i32, y: i32) -> Option<Hit> {
    let (window, metrics) = geometry(cdp, session).await?;
    let (cx, cy) = doghot_view::screen_to_css(&window, &metrics, x, y);
    let params = json!({"x":cx,"y":cy,"includeUserAgentShadowDOM":false});
    let found = cdp
        .call(Some(session), "DOM.getNodeForLocation", params)
        .await
        .ok()?;
    let backend = found["backendNodeId"].as_i64()?;
    let described = cdp
        .call(
            Some(session),
            "DOM.describeNode",
            json!({"backendNodeId":backend}),
        )
        .await
        .ok()?;
    let node = &described["node"];
    Some(Hit {
        node: Node {
            key: "backendNodeId",
            id: backend,
        },
        frame: found["frameId"].as_str().unwrap_or("").to_owned(),
        tag: node["nodeName"].as_str()?.to_ascii_lowercase(),
        embeds_frame: node["frameId"].is_string(),
        // A flat name/value list.
        attributes: node["attributes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
    })
}

/// The accessibility entry of one element.
async fn ax_node(cdp: &CdpClient, session: &str, node: Node) -> Option<Value> {
    let mut params = json!({"fetchRelatives": false});
    params[node.key] = json!(node.id);
    let mut tree = cdp
        .call(Some(session), "Accessibility.getPartialAXTree", params)
        .await
        .ok()?;
    Some(tree.get_mut("nodes")?.get_mut(0)?.take())
}

pub(super) async fn accessible_name(cdp: &CdpClient, session: &str, node: Node) -> String {
    ax_node(cdp, session, node)
        .await
        .and_then(|ax| ax["name"]["value"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

pub(super) async fn is_focused(cdp: &CdpClient, session: &str, node: Node) -> bool {
    ax_node(cdp, session, node).await.is_some_and(|ax| {
        ax["properties"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|p| p["name"] == "focused" && p["value"]["value"] == true)
    })
}

pub(super) async fn file_inputs(cdp: &CdpClient, session: &str) -> Result<Vec<Node>, String> {
    let document = cdp
        .call(Some(session), "DOM.getDocument", json!({"depth": 0}))
        .await
        .map_err(|e| e.to_string())?;
    let found = cdp
        .call(
            Some(session),
            "DOM.querySelectorAll",
            json!({"nodeId": document["root"]["nodeId"], "selector": "input[type=file]"}),
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(found["nodeIds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_i64)
        .map(|id| Node { key: "nodeId", id })
        .collect())
}

pub(super) async fn set_file(
    cdp: &CdpClient,
    session: &str,
    node: Node,
    file: &Path,
) -> Result<(), String> {
    let mut params = json!({"files": [file.display().to_string()]});
    params[node.key] = json!(node.id);
    cdp.call(Some(session), "DOM.setFileInputFiles", params)
        .await
        .map(|_| ())
        .map_err(|e| format!("DOM.setFileInputFiles failed: {e}"))
}
