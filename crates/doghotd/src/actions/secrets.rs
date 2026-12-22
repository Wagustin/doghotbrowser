use crate::vault::{canonical_origin, origin_allowed, valid_fill_origins};
use serde_json::{json, Value};

pub(super) async fn handle_secrets(
    ctx: &super::ActionCtx<'_>,
    args: &Value,
) -> Result<String, String> {
    let (cdp, display, vault, guard) = (ctx.cdp, ctx.display, ctx.vault, ctx.guard);
    match args["operation"].as_str().unwrap_or("") {
        "list" => {
            let meta = vault.list()?;
            serde_json::to_string(&meta).map_err(|e| e.to_string())
        }
        "fill" => {
            let id = args["id"].as_str().ok_or("credential id is required")?;
            let field = args["field"].as_str().unwrap_or("password");
            let target = args["target"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or("target element is required")?;
            if !valid_field(field) {
                return Err("unsupported credential field".into());
            }
            let current_url = active_tab_url(ctx).await?;
            let (meta, secret) = vault.resolve(id, field)?;
            // Usernames are shown by pages, so only real secrets are redacted.
            if matches!(field, "password" | "totp") {
                guard.scrub.register(&secret);
            }
            if !valid_fill_origins(&meta.origins) {
                return Err("credential has no allowed origin".into());
            }
            let allowed = origin_allowed(&current_url, &meta.origins);
            if !allowed {
                return Err(format!(
                    "origin mismatch for credential '{id}'; refusing to fill"
                ));
            }
            if meta.require_approval {
                let origin = canonical_origin(&current_url).unwrap_or_else(|| "unknown".into());
                guard
                    .approvals
                    .request("secrets.fill", &origin, &format!("Fill {field} for '{id}'"))
                    .await?;
            }
            let after_approval = active_tab_url(ctx).await?;
            if !origin_allowed(&after_approval, &meta.origins) {
                return Err("origin changed while approval was pending".into());
            }
            // Bind the secret to the element the agent named: click it, then check that what is
            // under the pointer is a fillable input of the right kind before any key is sent.
            let (x, y, w, _) =
                super::input::resolve_target(target, cdp, ctx.session, ctx.cache).await?;
            super::input::move_pointer(display, x, y, w, ctx.pace).await;
            display.focus_under_pointer();
            let hold = std::time::Duration::from_millis(ctx.pace.click_hold_ms());
            display.button(1, true);
            tokio::time::sleep(hold).await;
            display.button(1, false);
            tokio::time::sleep(std::time::Duration::from_millis(80)).await;
            check_target(ctx, x, y, field)
                .await
                .map_err(|e| guard.scrub.scrub(&e))?;
            if !origin_allowed(&active_tab_url(ctx).await?, &meta.origins) {
                return Err("origin changed while filling".into());
            }
            super::keyboard::clear_focused(display, ctx.pace).await?;
            super::input::type_text(display, &secret, ctx.pace, None).await?;
            let origin = canonical_origin(&current_url).unwrap_or_else(|| "unknown".into());
            // Never return the secret value or its length.
            Ok(format!("filled {field} for '{id}' on {origin}"))
        }
        _ => Err("secrets operation must be list or fill".into()),
    }
}

const TEXT_KINDS: [&str; 7] = ["text", "email", "tel", "search", "number", "url", ""];

/// The node under (x, y) must be an enabled, writable input whose type fits the credential field.
async fn check_target(
    ctx: &super::ActionCtx<'_>,
    x: i32,
    y: i32,
    field: &str,
) -> Result<(), String> {
    let err = || "credential target cannot be verified".to_owned();
    let (cdp, session) = (ctx.cdp, ctx.session);
    let (backend, frame, node) = super::input::hit_node(cdp, session, x, y)
        .await
        .ok_or_else(err)?;
    // The origin check covers the top page only, so never fill inside a frame.
    if frame != ctx.browser.read().await.target_id {
        return Err(err());
    }
    // The keys go to the focused element, so the checked node must be the one holding focus.
    let tree = cdp
        .call(
            Some(session),
            "Accessibility.getPartialAXTree",
            json!({"backendNodeId": backend, "fetchRelatives": false}),
        )
        .await
        .map_err(|_| err())?;
    let focused = tree["nodes"][0]["properties"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|p| p["name"] == "focused" && p["value"]["value"] == true);
    if !focused {
        return Err(err());
    }
    let tag = node["nodeName"].as_str().unwrap_or("").to_ascii_lowercase();
    let attrs: Vec<&str> = node["attributes"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let get = |name: &str| {
        attrs
            .chunks(2)
            .find(|p| p[0].eq_ignore_ascii_case(name))
            .map(|p| p.get(1).copied().unwrap_or(""))
    };
    if node["frameId"].is_string() || (tag != "input" && tag != "textarea") {
        return Err(err());
    }
    if get("disabled").is_some() || get("readonly").is_some() {
        return Err(err());
    }
    let kind = get("type").unwrap_or("text").to_ascii_lowercase();
    let fits = if field == "password" {
        tag == "input" && kind == "password"
    } else {
        kind != "password" && (tag == "textarea" || TEXT_KINDS.contains(&kind.as_str()))
    };
    if fits {
        Ok(())
    } else {
        Err(err())
    }
}

fn valid_field(field: &str) -> bool {
    matches!(field, "password" | "username" | "totp" | "email" | "phone")
}

async fn active_tab_url(ctx: &super::ActionCtx<'_>) -> Result<String, String> {
    let target_id = ctx.browser.read().await.target_id.clone();
    let result = ctx
        .cdp
        .call(None, "Target.getTargets", json!({}))
        .await
        .map_err(|e| e.to_string())?;
    let target = result["targetInfos"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|t| t["targetId"] == target_id)
        .ok_or("no active browser tab")?;
    Ok(target["url"].as_str().unwrap_or("").to_owned())
}

#[cfg(test)]
mod tests {
    use super::valid_field;

    #[test]
    fn accepts_only_credential_fields() {
        assert!(valid_field("password"));
        assert!(valid_field("username"));
        assert!(valid_field("totp"));
        assert!(!valid_field("text"));
    }
}
