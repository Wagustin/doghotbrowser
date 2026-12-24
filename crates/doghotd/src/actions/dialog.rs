//! Answers the JavaScript dialog of the active session.
use crate::driver::DriverHandle;
use serde_json::Value;

pub(super) async fn handle(
    driver: &DriverHandle,
    session: &str,
    args: &Value,
) -> Result<String, String> {
    let accept = args["accept"].as_bool().ok_or("accept is required")?;
    driver
        .answer_dialog(session, accept, args["text"].as_str())
        .await?;
    Ok(if accept {
        "accepted dialog".into()
    } else {
        "dismissed dialog".into()
    })
}
