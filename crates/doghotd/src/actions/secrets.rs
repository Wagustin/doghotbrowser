use crate::vault::{canonical_origin, origin_allowed, Vault};
use doghot_human::Pace;
use serde_json::{json, Value};
use std::sync::Arc;

pub(super) async fn handle_secrets(
    cdp: &doghot_cdp::CdpClient,
    display: &Arc<doghot_x11::input::Display>,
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
            let current_url = active_tab_url(cdp).await?;
            let (meta, secret) = vault.resolve(id, field)?;
            let allowed = if meta.origins.is_empty() {
                meta.require_approval && canonical_origin(&current_url).is_some()
            } else {
                origin_allowed(&current_url, &meta.origins)
            };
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
            super::input::type_text(display, &secret, Pace::Fast, None).await?;
            let origin = canonical_origin(&current_url).unwrap_or_else(|| "unknown".into());
            // Never return the secret value or its length.
            Ok(format!("filled {field} for '{id}' on {origin}"))
        }
        _ => Err("secrets operation must be list or fill".into()),
    }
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
