//! What Enter or Space would press.
use super::dom::{accessible_name, ax_node, center, join_names, said, CONTROLS, FRAMES};
use crate::driver::{Focus, Node, Press};
use doghot_cdp::CdpClient;
use serde_json::{json, Value};

/// The buttons that submit the form around the focus, and those placed outside
/// of the form they submit.
const SUBMITS: &str =
    "form:focus-within :is(button:not([type=button i],[type=reset i]),input[type=submit i],input[type=image i]),\
     :is(button,input[type=submit i],input[type=image i])[form]";

/// Scripts often send from a plain button: these count in a form that has no
/// other way. A search box has one that clears it, which sends nothing.
const PLAIN: &str = "form:focus-within :is(button[type=button i],input[type=button i])";

/// Without a form, what sends is any button around.
const BUTTONS: &str = "button,[role=button],input[type=button i],input[type=submit i]";

async fn call(
    cdp: &CdpClient,
    session: &str,
    method: &str,
    params: Value,
) -> Result<Value, String> {
    let reply = cdp.call(Some(session), method, params).await;
    reply.map_err(|e| format!("what has the keyboard cannot be checked: {e}"))
}

async fn query(
    cdp: &CdpClient,
    session: &str,
    root: &Value,
    selector: &str,
) -> Result<Vec<i64>, String> {
    let params = json!({"nodeId": root, "selector": selector});
    let found = call(cdp, session, "DOM.querySelectorAll", params).await?;
    let ids = found["nodeIds"].as_array().ok_or("invalid element list")?;
    Ok(ids.iter().filter_map(Value::as_i64).collect())
}

/// The focused element and the document or shadow tree it is in.
async fn focused(cdp: &CdpClient, session: &str) -> Result<Option<(Value, i64)>, String> {
    let document = call(cdp, session, "DOM.getDocument", json!({"depth": 0})).await?;
    let mut roots = vec![document["root"]["nodeId"].clone()];
    let (mut found, mut hidden) = (None, false);
    while let Some(root) = roots.pop() {
        // The innermost comes last. It may be the host of a shadow tree.
        let focus = query(cdp, session, &root, ":focus-within").await?;
        let look_in = match focus.last() {
            Some(id) => vec![*id],
            None if found.is_some() => continue,
            None => query(cdp, session, &root, "iframe,frame").await?,
        };
        let mut inner = Vec::new();
        for id in look_in {
            let described = call(cdp, session, "DOM.describeNode", json!({"nodeId": id})).await?;
            let node = &described["node"];
            if focus.is_empty() {
                let content = &node["contentDocument"]["backendNodeId"];
                hidden |= content.is_null();
                inner.push(content.clone());
            } else {
                let shadows = node["shadowRoots"].as_array().into_iter().flatten();
                let shadows = shadows.filter(|shadow| shadow["shadowRootType"] != "user-agent");
                inner.extend(shadows.map(|shadow| shadow["backendNodeId"].clone()));
            }
        }
        if let Some(id) = focus.last() {
            found = Some((root, *id));
            roots.clear();
        }
        inner.retain(|id| !id.is_null());
        if !inner.is_empty() {
            let params = json!({"backendNodeIds": inner});
            let method = "DOM.pushNodesByBackendIdsToFrontend";
            let pushed = call(cdp, session, method, params).await?;
            roots.extend(pushed["nodeIds"].as_array().into_iter().flatten().cloned());
        }
    }
    if found.is_none() && hidden {
        return Err(
            "the keyboard may be in a frame that cannot be checked; click a field of the page first"
                .into(),
        );
    }
    Ok(found)
}

/// True when the keyboard is in a field of several lines, rich ones included.
pub(super) async fn multiline(cdp: &CdpClient, session: &str) -> bool {
    let Ok(Some((_, id))) = focused(cdp, session).await else {
        return false;
    };
    let ax = ax_node(cdp, session, Node { key: "nodeId", id }).await;
    let properties = ax.as_ref().and_then(|ax| ax["properties"].as_array());
    properties.into_iter().flatten().any(|p| {
        (p["name"] == "multiline" && p["value"]["value"] == true)
            || (p["name"] == "editable" && p["value"]["value"] == "richtext")
    })
}

/// The names of what has this access key, in shadow trees and frames too.
pub(super) async fn access_keys(
    cdp: &CdpClient,
    session: &str,
    key: char,
) -> Result<String, String> {
    let params = json!({"depth": -1, "pierce": true});
    let document = call(cdp, session, "DOM.getDocument", params).await?;
    let mut nodes = vec![&document["root"]];
    let mut names = Vec::new();
    while let Some(node) = nodes.pop() {
        for children in ["children", "shadowRoots"] {
            nodes.extend(node[children].as_array().into_iter().flatten());
        }
        if node["contentDocument"].is_object() {
            nodes.push(&node["contentDocument"]);
        }
        // A flat name/value list.
        let attributes = node["attributes"].as_array().map(Vec::as_slice);
        let has = attributes.unwrap_or_default().chunks(2).any(|pair| {
            pair[0] == "accesskey"
                && pair.get(1).and_then(Value::as_str).is_some_and(|keys| {
                    keys.split_whitespace()
                        .any(|k| k.to_lowercase() == key.to_lowercase().to_string())
                })
        });
        if let Some(id) = node["backendNodeId"].as_i64().filter(|_| has) {
            let element = Node {
                key: "backendNodeId",
                id,
            };
            names.push(accessible_name(cdp, session, element).await);
            names.push(said(cdp, session, element).await);
        }
    }
    Ok(join_names(names))
}

/// The element with the keyboard. `None` when it is a frame.
pub(super) async fn focus(cdp: &CdpClient, session: &str) -> Result<Option<Focus>, String> {
    let unseen = "what has the keyboard cannot be shown to a person; nothing was sent: \
                  click a field or scroll it into view and try again";
    let Some((_, id)) = focused(cdp, session).await? else {
        return Err(unseen.into());
    };
    let described = call(cdp, session, "DOM.describeNode", json!({"nodeId": id})).await?;
    let node = &described["node"];
    let tag = node["nodeName"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let backend = node["backendNodeId"].as_i64().ok_or(unseen)?;
    if FRAMES.contains(&tag.as_str()) {
        return Ok(None);
    }
    let point = center(cdp, session, backend).await.ok_or(unseen)?;
    let element = Node {
        key: "backendNodeId",
        id: backend,
    };
    let ax = ax_node(cdp, session, element).await.ok_or(unseen)?;
    let name = ax["name"]["value"].as_str().unwrap_or("");
    Ok(Some(Focus {
        node: backend,
        point,
        label: format!("{tag} {name:?}"),
        value: ax["value"]["value"].to_string(),
    }))
}

pub(super) async fn key_target(
    cdp: &CdpClient,
    session: &str,
    press: Press,
) -> Result<Option<String>, String> {
    let node = |id| Node { key: "nodeId", id };
    let Some((root, id)) = focused(cdp, session).await? else {
        return Ok(Some(String::new()));
    };
    let ax = ax_node(cdp, session, node(id))
        .await
        .ok_or("what has the keyboard cannot be checked; nothing was sent")?;
    let role = ax["role"]["value"].as_str().unwrap_or("");
    let field = matches!(role, "textbox" | "searchbox" | "combobox" | "spinbutton");
    if field && (press == Press::Space) {
        return Ok(None);
    }
    let mut names = vec![ax["name"]["value"].as_str().unwrap_or("").to_owned()];
    // What a control says may not be what it is called.
    if CONTROLS.contains(&role) {
        names.push(said(cdp, session, node(id)).await);
    }
    if press == Press::Enter && !matches!(role, "button" | "link") {
        let mut buttons = query(cdp, session, &root, SUBMITS).await?;
        let in_form = !query(cdp, session, &root, "form:focus-within")
            .await?
            .is_empty();
        if in_form && query(cdp, session, &root, SUBMITS).await?.is_empty() {
            buttons.extend(query(cdp, session, &root, PLAIN).await?);
        }
        // A search box without a form only searches.
        if !in_form && role != "searchbox" {
            buttons.extend(query(cdp, session, &root, BUTTONS).await?);
        }
        for id in buttons {
            let name = accessible_name(cdp, session, node(id)).await;
            // A button with no name is usually one that is not shown.
            if !name.is_empty() {
                names.push(said(cdp, session, node(id)).await);
            }
            names.push(name);
        }
    }
    Ok(Some(join_names(names)))
}
