//! Answers the JavaScript dialog of the active session.
use super::ActionCtx;
use serde_json::Value;

pub(super) async fn handle(ctx: &ActionCtx<'_>, args: &Value) -> Result<String, String> {
    let accept = args["accept"].as_bool().ok_or("accept is required")?;
    if accept {
        check(ctx).await?;
    }
    ctx.driver
        .answer_dialog(ctx.session, accept, args["text"].as_str())
        .await?;
    Ok(if accept {
        "accepted dialog".into()
    } else {
        "dismissed dialog".into()
    })
}

/// Accepting can do what the guarded button would: the rules look at the
/// message and at the site.
async fn check(ctx: &ActionCtx<'_>) -> Result<(), String> {
    let gate = &ctx.guard.approvals;
    let Some(dialog) = crate::driver::dialog::open(ctx.session) else {
        return Ok(());
    };
    // An alert only has one answer.
    if !gate.is_configured() || dialog.kind == "alert" {
        return Ok(());
    }
    let target = ctx.browser.read().await.target_id.clone();
    let tabs = ctx.driver.tabs().await?;
    let url = tabs.get(&target).map(|tab| tab.url.as_str());
    let url = url.ok_or("the address of the page is unknown; the dialog was not accepted")?;
    let origin = crate::vault::canonical_origin(url).unwrap_or_else(|| "unknown".into());
    if !gate.needs_click_approval(&origin, &dialog.message) {
        return Ok(());
    }
    if super::input::remote(ctx) {
        return Err(
            "this dialog needs a person and was not accepted: call doghot.handoff and ask them to \
             answer it in the viewer, or dismiss it with doghot.dialog(false)"
                .into(),
        );
    }
    let shown = format!("accept {}: {}", dialog.kind, dialog.message);
    gate.request("dialog", &origin, &ctx.guard.scrub.scrub(&shown))
        .await?;
    if crate::driver::dialog::open(ctx.session).map(|now| now.message) != Some(dialog.message) {
        return Err("the dialog changed while approval was pending; nothing was done".into());
    }
    Ok(())
}
