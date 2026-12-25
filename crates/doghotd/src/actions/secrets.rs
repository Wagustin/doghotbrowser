use crate::vault::{canonical_origin, origin_allowed, valid_fill_origins};
use serde_json::Value;

pub(super) async fn handle_secrets(
    ctx: &super::ActionCtx<'_>,
    args: &Value,
) -> Result<String, String> {
    let (driver, display, vault, guard) = (ctx.driver, ctx.display, ctx.vault, ctx.guard);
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
            let (x, y, w, label) =
                super::input::resolve_target(target, driver, ctx.session, ctx.cache).await?;
            let raw = super::target::parse_xy(target)?.is_some();
            if (raw || driver.needs_point_check()) && driver.above_page(ctx.session, x, y).await {
                return Err("credential target cannot be verified".into());
            }
            super::input::approve_fill_click(ctx, &label, (x, y)).await?;
            super::input::move_pointer(display, x, y, w, ctx.pace).await;
            if !driver.takes_point(ctx.session, x, y) {
                return Err("credential target cannot be verified".into());
            }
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
            if field == "password" && driver.needs_point_check() {
                type_watched(ctx, &secret, (x, y)).await?;
            } else {
                super::input::type_text(display, &secret, ctx.pace, None).await?;
            }
            let origin = canonical_origin(&current_url).unwrap_or_else(|| "unknown".into());
            // Never return the secret value or its length.
            Ok(format!("filled {field} for '{id}' on {origin}"))
        }
        _ => Err("secrets operation must be list or fill".into()),
    }
}

/// Types a password one key at a time and stops when its field loses the focus,
/// because a page or a dialog can take the keyboard half way.
async fn type_watched(
    ctx: &super::ActionCtx<'_>,
    secret: &str,
    (x, y): (i32, i32),
) -> Result<(), String> {
    let lost = "the field lost the keyboard; the password was typed only in part";
    let hit = ctx.driver.hit(ctx.session, x, y).await.ok_or(lost)?;
    for ch in secret.chars() {
        if !ctx.driver.is_focused(ctx.session, hit.node).await {
            return Err(lost.into());
        }
        let key = ch.to_string();
        super::input::type_text(ctx.display, &key, ctx.pace, None).await?;
    }
    Ok(())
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
    let (driver, session) = (ctx.driver, ctx.session);
    let hit = driver.hit(session, x, y).await.ok_or_else(err)?;
    // The origin check covers the top page only, so never fill inside a frame.
    if hit.frame != ctx.browser.read().await.target_id {
        return Err(err());
    }
    // The keys go to the focused element, so the checked node must be the one holding focus.
    if !driver.is_focused(session, hit.node).await {
        return Err(err());
    }
    let tag = hit.tag.as_str();
    if hit.embeds_frame || (tag != "input" && tag != "textarea") {
        return Err(err());
    }
    if hit.attribute("disabled").is_some() || hit.attribute("readonly").is_some() {
        return Err(err());
    }
    let kind = hit.attribute("type").unwrap_or("text").to_ascii_lowercase();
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
    let tabs = ctx.driver.tabs().await?;
    let tab = tabs.get(&target_id).ok_or("no active browser tab")?;
    Ok(tab.url.clone())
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
