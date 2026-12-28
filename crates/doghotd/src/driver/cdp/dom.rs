//! Elements under a point, their accessibility data and file inputs.
use crate::driver::{Hit, Node};
use doghot_cdp::CdpClient;
use serde_json::{json, Value};
use std::path::Path;

pub(super) const FRAMES: [&str; 5] = ["iframe", "frame", "fencedframe", "object", "embed"];

/// The one foreign frame that may be clicked: Google's own sign-in button.
const GOOGLE_BUTTON: &str = "https://accounts.google.com/gsi/button";
const GOOGLE_BUTTON_NAME: &str = "Sign in with Google | Continuar con Google";

/// Whether the live frame `id` shows that button. The address is the one the
/// browser reports for the frame, never the `src` the page wrote.
pub(super) fn google_button(targets: &Value, id: &str) -> bool {
    !id.is_empty()
        && targets["targetInfos"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|target| target["type"] == "iframe" && target["targetId"] == id)
            .any(|target| {
                let url = target["url"].as_str().unwrap_or_default();
                url.strip_prefix(GOOGLE_BUTTON)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(['?', '#']))
            })
}

async fn holds_google_button(cdp: &CdpClient, session: &str, node: Node) -> bool {
    let mut params = json!({});
    params[node.key] = json!(node.id);
    let Ok(found) = cdp.call(Some(session), "DOM.describeNode", params).await else {
        return false;
    };
    let Some(frame) = found["node"]["frameId"].as_str() else {
        return false;
    };
    cdp.call(None, "Target.getTargets", json!({}))
        .await
        .is_ok_and(|targets| google_button(&targets, frame))
}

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

/// A screen point as fractions of the visible page.
pub(super) async fn place(cdp: &CdpClient, session: &str, x: i32, y: i32) -> Option<(f64, f64)> {
    let (window, metrics) = geometry(cdp, session).await?;
    let (cx, cy) = doghot_view::screen_to_css(&window, &metrics, x, y);
    let size = |side: &str| {
        metrics["cssVisualViewport"][side]
            .as_f64()
            .filter(|v| *v > 0.0)
    };
    Some((
        f64::from(cx) / size("clientWidth")?,
        f64::from(cy) / size("clientHeight")?,
    ))
}

/// The screen point in the middle of the part of an element that is in sight.
pub(super) async fn center(cdp: &CdpClient, session: &str, backend: i64) -> Option<(i32, i32)> {
    let params = json!({"backendNodeId": backend});
    let found = cdp
        .call(Some(session), "DOM.getBoxModel", params)
        .await
        .ok()?;
    // The outer box: the inner one of an empty button has no width.
    let quad = found["model"]["border"].as_array()?;
    let (window, metrics) = geometry(cdp, session).await?;
    // The quad is x and y in turn.
    let middle = |first: usize, side: &str| {
        let corners = quad.iter().skip(first).step_by(2);
        let (low, high) = corners
            .filter_map(Value::as_f64)
            .fold((f64::MAX, f64::MIN), |(low, high), at| {
                (low.min(at), high.max(at))
            });
        let size = metrics["cssVisualViewport"][side].as_f64()?;
        let (low, high) = (low.max(0.0), high.min(size));
        (high > low).then_some(((low + high) / 2.0) as i32)
    };
    let (cx, cy) = (middle(0, "clientWidth")?, middle(1, "clientHeight")?);
    Some(doghot_view::css_to_screen(&window, &metrics, cx, cy))
}

/// DOM.getNodeForLocation takes CSS pixels of the whole document, not of the
/// screen or of the part that is scrolled into view.
pub(super) async fn hit(cdp: &CdpClient, session: &str, x: i32, y: i32) -> Option<Hit> {
    let (window, metrics) = geometry(cdp, session).await?;
    let (cx, cy) = doghot_view::screen_to_css(&window, &metrics, x, y);
    let scrolled = |axis: &str| metrics["cssVisualViewport"][axis].as_f64().unwrap_or(0.0);
    let (dx, dy) = (cx + scrolled("pageX") as i32, cy + scrolled("pageY") as i32);
    let params = json!({"x":dx,"y":dy,"includeUserAgentShadowDOM":false});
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

/// The load and address of the page and, when the point is in one, of the frame.
pub(super) async fn document(
    cdp: &CdpClient,
    session: &str,
    x: i32,
    y: i32,
) -> Result<Option<String>, String> {
    let unknown = "the page cannot be told apart from another; nothing was clicked";
    let tree = cdp
        .call(Some(session), "Page.getFrameTree", json!({}))
        .await
        .map_err(|_| unknown)?;
    let hit = hit(cdp, session, x, y).await.ok_or(unknown)?;
    // The hit is the frame itself only when another process has its content,
    // which can then be replaced without the page noticing.
    if FRAMES.contains(&hit.tag.as_str()) {
        return Ok(None);
    }
    Ok(Some(loads(&tree["frameTree"], &hit.frame).ok_or(unknown)?))
}

/// What identifies the top document and, if different, the one of `frame`.
pub(super) fn loads(tree: &Value, frame: &str) -> Option<String> {
    fn one(frame: &Value) -> Option<String> {
        let text = |key: &str| frame[key].as_str().unwrap_or_default();
        let load = frame["loaderId"].as_str().filter(|id| !id.is_empty())?;
        Some(format!("{load} {}{}", text("url"), text("urlFragment")))
    }
    fn find<'a>(tree: &'a Value, id: &str) -> Option<&'a Value> {
        if tree["frame"]["id"] == id {
            return Some(&tree["frame"]);
        }
        let children = tree["childFrames"].as_array()?;
        children.iter().find_map(|child| find(child, id))
    }
    let top = one(&tree["frame"])?;
    if frame.is_empty() || tree["frame"]["id"] == frame {
        return Some(top);
    }
    Some(format!("{top}\n{}", one(find(tree, frame)?)?))
}

/// The accessibility entry of one element.
pub(super) async fn ax_node(cdp: &CdpClient, session: &str, node: Node) -> Option<Value> {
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

/// Roles of parts of a page, which are not what a click presses.
const AREAS: [&str; 11] = [
    "article",
    "banner",
    "complementary",
    "contentinfo",
    "form",
    "main",
    "navigation",
    "region",
    "search",
    "list",
    "table",
];

/// Roles whose text is their label, even when they are called something else.
pub(super) const CONTROLS: [&str; 10] = [
    "button",
    "link",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "tab",
    "checkbox",
    "radio",
    "switch",
    "option",
];

/// What an element itself says, which a person sees. Empty when it cannot be read.
pub(super) async fn said(cdp: &CdpClient, session: &str, node: Node) -> String {
    let mut params = json!({"depth": -1});
    params[node.key] = json!(node.id);
    let described = cdp.call(Some(session), "DOM.describeNode", params).await;
    described.map_or_else(|_| String::new(), |found| written(&found["node"]))
}

/// The names of the elements the page shows at the point and, read last, of the
/// one that gets the click and those around it.
pub(super) async fn names_under(
    cdp: &CdpClient,
    session: &str,
    x: i32,
    y: i32,
) -> Result<String, String> {
    let unknown = "what is under the pointer cannot be checked; nothing was clicked";
    let view = super::capture::capture(cdp, session, 0, &mut Default::default(), false).await?;
    let inside = |start: i32, size: u32, at: i32| at >= start && at - start <= size as i32;
    let mut names: Vec<String> = view
        .elements
        .into_iter()
        .filter(|e| inside(e.rect.x, e.rect.width, x) && inside(e.rect.y, e.rect.height, y))
        // A part of the page is named after all it holds: a search area with
        // "delete" somewhere in it would make every click in it ask.
        .filter(|e| !AREAS.contains(&e.role.as_str()))
        .map(|e| e.name)
        .collect();
    let hit = hit(cdp, session, x, y).await.ok_or(unknown)?;
    // Only a frame of another process hides what it has at the point.
    if FRAMES.contains(&hit.tag.as_str()) {
        if holds_google_button(cdp, session, hit.node).await {
            names.push(GOOGLE_BUTTON_NAME.to_owned());
            return Ok(names.join(" | "));
        }
        return Err(unknown.into());
    }
    let mut params = json!({"fetchRelatives": true});
    params[hit.node.key] = json!(hit.node.id);
    let tree = cdp
        .call(Some(session), "Accessibility.getPartialAXTree", params)
        .await
        .map_err(|_| unknown)?;
    let nodes = tree["nodes"].as_array().ok_or(unknown)?;
    let mut next = nodes.first();
    let mut control = None;
    for _ in 0..nodes.len() {
        // The name of a document is its title, which says nothing about a click.
        let Some(node) = next.filter(|node| node["role"]["value"] != "RootWebArea") else {
            break;
        };
        names.push(node["name"]["value"].as_str().unwrap_or("").to_owned());
        let role = node["role"]["value"].as_str().unwrap_or("");
        if control.is_none() && CONTROLS.contains(&role) {
            control = node["backendDOMNodeId"].as_i64();
        }
        next = nodes
            .iter()
            .find(|other| other["nodeId"].is_string() && other["nodeId"] == node["parentId"]);
    }
    if let Some(id) = control {
        let node = Node {
            key: "backendNodeId",
            id,
        };
        names.push(said(cdp, session, node).await);
    }
    // A label under the pointer presses its control, which is elsewhere.
    for id in labelled(cdp, session).await.ok_or(unknown)? {
        let node = Node { key: "nodeId", id };
        names.push(accessible_name(cdp, session, node).await);
        // The label gives it its name: what it says itself is read too.
        names.push(said(cdp, session, node).await);
    }
    Ok(join_names(names))
}

/// The text inside a control and what its attributes say.
fn written(node: &Value) -> String {
    let attributes = node["attributes"].as_array().map(Vec::as_slice);
    let mut parts: Vec<&str> = attributes
        .unwrap_or_default()
        .chunks(2)
        .filter(|pair| pair[0] == "value" || pair[0] == "title")
        .filter_map(|pair| pair.get(1)?.as_str())
        .collect();
    let mut nodes = vec![node];
    while let Some(node) = nodes.pop() {
        if node["nodeName"] == "#text" {
            parts.extend(node["nodeValue"].as_str());
        }
        // A style or a script inside an icon is not read by anyone.
        let name = node["nodeName"].as_str().unwrap_or("").to_ascii_lowercase();
        if name != "style" && name != "script" {
            nodes.extend(node["children"].as_array().into_iter().flatten().rev());
        }
    }
    parts.join(" ").trim().to_owned()
}

/// The controls of the labels under the pointer.
async fn labelled(cdp: &CdpClient, session: &str) -> Option<Vec<i64>> {
    let call = |method: &'static str, params: Value| async move {
        cdp.call(Some(session), method, params).await.ok()
    };
    let document = call("DOM.getDocument", json!({"depth": 0})).await?;
    let root = &document["root"]["nodeId"];
    let query = |selector: String| async move {
        let params = json!({"nodeId": root, "selector": selector});
        let found = call("DOM.querySelectorAll", params).await?;
        let ids = found["nodeIds"].as_array()?;
        Some(ids.iter().filter_map(Value::as_i64).collect::<Vec<_>>())
    };
    let mut controls = query("label:hover :is(button,input,select,textarea)".into()).await?;
    for label in query("label:hover[for]".into()).await? {
        let described = call("DOM.describeNode", json!({"nodeId": label})).await?;
        let attributes = described["node"]["attributes"].as_array()?;
        let target = attributes.chunks(2).find(|pair| pair[0] == "for");
        if let Some(id) = target.and_then(|pair| pair.get(1)?.as_str()) {
            let id = id.replace('\\', "\\\\").replace('"', "\\\"");
            controls.extend(query(format!("[id=\"{id}\"]")).await?);
        }
    }
    Some(controls)
}

/// Without blanks and repetitions.
pub(super) fn join_names(names: Vec<String>) -> String {
    let mut seen: Vec<String> = Vec::new();
    for name in names {
        if !name.trim().is_empty() && !seen.contains(&name) {
            seen.push(name);
        }
    }
    seen.join(" | ")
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
