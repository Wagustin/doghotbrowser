use crate::vault::{canonical_origin, origin_allowed, valid_fill_origins, Vault};
use serde_json::{json, Value};
use std::sync::Arc;

pub(super) async fn handle_secrets(
    cdp: &doghot_cdp::CdpClient,
    _display: &Arc<doghot_x11::input::Display>,
    vault: &Arc<Vault>,
    guard: &Arc<crate::guard::Guard>,
    args: &Value,
) -> Result<String, String> {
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
            let current_url = active_tab_url(cdp).await?;
            let (meta, _secret) = vault.resolve(id, field)?;
            guard.scrub.register(&_secret);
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
            let after_approval = active_tab_url(cdp).await?;
            if !origin_allowed(&after_approval, &meta.origins) {
                return Err("origin changed while approval was pending".into());
            }
            // This handler lacks the view map needed to bind a target to a DOM node.
            let _ = target;
            Err(guard.scrub.scrub("credential target cannot be verified"))
        }
        _ => Err("secrets operation must be list or fill".into()),
    }
}

fn valid_field(field: &str) -> bool {
    matches!(field, "password" | "username" | "totp" | "email" | "phone")
}

async fn active_tab_url(cdp: &doghot_cdp::CdpClient) -> Result<String, String> {
    let result = cdp
        .call(None, "Target.getTargets", json!({}))
        .await
        .map_err(|e| e.to_string())?;
    let pages: Vec<&Value> = result["targetInfos"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["type"] == "page")
        .collect();
    let target = pages
        .iter()
        .copied()
        .find(|t| t["attached"].as_bool() == Some(true))
        .or_else(|| pages.first().copied())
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
