use crate::guard::permit::Gesture;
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
            // Asked from afar, one question covers the click and the filling.
            let mut asked = None;
            if super::input::remote(ctx) {
                let gesture = Gesture {
                    action: "secrets.fill",
                    button: 1,
                    count: 1,
                    from: super::input::named(target, None, ctx.cache).await?.0,
                    to: None,
                    what: format!("{field} for '{id}'"),
                };
                let tab = ctx.browser.read().await.tab_mark;
                guard.approvals.keep_only(tab, &gesture);
                let (mut x, mut y, w, label) =
                    super::input::resolve_target(target, driver, ctx.session, ctx.cache).await?;
                if let Some((point, _)) = guard.approvals.asked_points(tab, &gesture) {
                    if super::input::named(target, Some(point), ctx.cache).await?.1 {
                        (x, y) = point;
                    }
                }
                if driver.document(ctx.session, x, y).await?.is_some() {
                    asked = Some(((x, y, w, label), gesture));
                }
            }
            let (found, later) = asked.unzip();
            let must_ask = meta.require_approval && later.is_some();
            if meta.require_approval && later.is_none() {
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
            let (x, y, w, label) = match found {
                Some(found) => found,
                // Read after any wait, when the page is what it will be.
                None => {
                    super::input::resolve_target(target, driver, ctx.session, ctx.cache).await?
                }
            };
            let raw = super::target::parse_xy(target)?.is_some();
            if (raw || driver.needs_point_check()) && driver.above_page(ctx.session, x, y).await {
                return Err(
                    "the target is above the page (browser toolbar); nothing was typed".into(),
                );
            }
            // This click is checked and approved like any other.
            let (_, approved) =
                super::input::aim(ctx, &label, (x, y), w, later, None, must_ask).await?;
            ctx.guard.approvals.void();
            let hold = std::time::Duration::from_millis(ctx.pace.click_hold_ms());
            display.button(1, true);
            tokio::time::sleep(hold).await;
            display.button(1, false);
            tokio::time::sleep(std::time::Duration::from_millis(80)).await;
            let node = check_target(ctx, x, y, field)
                .await
                .map_err(|e| guard.scrub.scrub(&e))?;
            // Approved from afar: the same field of the same load, or nothing.
            if let Some((Some(load), approved)) = &approved {
                if driver.document(ctx.session, x, y).await?.as_ref() != Some(load)
                    || *approved != Some(node)
                {
                    return Err("the page changed after the click; nothing was filled".into());
                }
            }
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
) -> Result<i64, String> {
    let (driver, session) = (ctx.driver, ctx.session);
    let hit = driver
        .hit(session, x, y)
        .await
        .ok_or("nothing can be read at that point; call view() again; nothing was typed")?;
    // The origin check covers the top page only, so never fill inside a frame.
    let tag = hit.tag.as_str();
    if hit.frame != ctx.browser.read().await.target_id || hit.embeds_frame {
        return Err(
            "the field is inside a frame; secrets are never typed there, use handoff; nothing was typed".into(),
        );
    }
    // The keys go to the focused element, so the checked node must be the one holding focus.
    if !driver.is_focused(session, hit.node).await {
        return Err(
            "the field did not take the keyboard; something may cover it; nothing was typed".into(),
        );
    }
    let locked = hit.attribute("disabled").is_some() || hit.attribute("readonly").is_some();
    let kind = hit.attribute("type").unwrap_or("text").to_ascii_lowercase();
    match field_problem(tag, &kind, locked, field) {
        Some(problem) => Err(format!("{problem}; nothing was typed")),
        None => Ok(hit.node.id()),
    }
}

/// Why this element cannot take the credential field, if it cannot.
fn field_problem(tag: &str, kind: &str, locked: bool, field: &str) -> Option<String> {
    if tag != "input" && tag != "textarea" {
        return Some(format!("the target is not an input but a <{tag}>"));
    }
    if locked {
        return Some("the field is disabled or read-only".into());
    }
    if field == "password" {
        (tag != "input" || kind != "password")
            .then(|| format!("a password goes only in a password field; this one is \"{kind}\""))
    } else if kind == "password" {
        Some(format!("{field} cannot go in a password field"))
    } else {
        (tag != "textarea" && !TEXT_KINDS.contains(&kind))
            .then(|| format!("{field} cannot go in a \"{kind}\" field"))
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
    use super::{field_problem, valid_field};

    #[test]
    fn accepts_only_credential_fields() {
        assert!(valid_field("password"));
        assert!(valid_field("username"));
        assert!(valid_field("totp"));
        assert!(!valid_field("text"));
    }

    #[test]
    fn each_refusal_says_why() {
        assert_eq!(field_problem("input", "password", false, "password"), None);
        assert_eq!(field_problem("input", "email", false, "username"), None);
        let why = |tag, kind, locked, field| field_problem(tag, kind, locked, field).unwrap();
        assert!(why("div", "text", false, "password").contains("not an input"));
        assert!(why("input", "text", false, "password").contains("password field"));
        assert!(why("input", "password", false, "username").contains("password field"));
        assert!(why("input", "password", true, "password").contains("read-only"));
    }
}
