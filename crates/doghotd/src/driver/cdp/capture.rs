//! Reads the page for a view, or as an image.
use doghot_cdp::CdpClient;
use doghot_proto::View;
use serde_json::json;

pub(super) async fn capture(
    cdp: &CdpClient,
    session: &str,
    view_id: u64,
    ids: &mut doghot_view::IdMap,
    full_page: bool,
) -> Result<View, String> {
    let session = Some(session);
    let failed = |error: doghot_cdp::Error| format!("CDP call failed: {error}");
    let (snapshot, window, metrics) = tokio::join!(
        cdp.call(
            session,
            "DOMSnapshot.captureSnapshot",
            json!({
                "computedStyles": ["position", "visibility", "opacity", "pointer-events", "overflow"],
                "includePaintOrder": true
            }),
        ),
        cdp.call(session, "Browser.getWindowForTarget", json!({})),
        cdp.call(session, "Page.getLayoutMetrics", json!({})),
    );
    let snapshot = snapshot.map_err(failed)?;
    let window = match window {
        Ok(window) => Some(window),
        Err(error) => {
            eprintln!("Could not get Chromium window bounds: {}", failed(error));
            None
        }
    };
    let metrics = metrics.map_err(failed)?;
    Ok(doghot_view::build_view(
        &snapshot,
        window.as_ref(),
        &metrics,
        view_id,
        ids,
        full_page,
    ))
}

pub(super) async fn screenshot(cdp: &CdpClient, session: &str) -> Result<String, String> {
    let reply = cdp
        .call(
            Some(session),
            "Page.captureScreenshot",
            json!({"format": "jpeg", "quality": 65}),
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(reply["data"]
        .as_str()
        .ok_or("captureScreenshot returned no data")?
        .to_owned())
}
