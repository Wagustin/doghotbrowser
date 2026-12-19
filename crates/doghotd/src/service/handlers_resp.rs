use serde_json::{json, Value};

pub(super) fn tool_text_result(id: Value, text: String) -> Value {
    json!({"jsonrpc":"2.0","id":id,
        "result":{"content":[{"type":"text","text":text}],
        "pending":crate::rest_runtime::pending_json()}})
}

pub(super) fn tool_error_result(id: Value, error: String) -> Value {
    json!({"jsonrpc":"2.0","id":id,
        "result":{"content":[{"type":"text","text":error}],"isError":true,
        "pending":crate::rest_runtime::pending_json()}})
}

#[cfg(test)]
mod tests {
    use super::tool_error_result;
    use serde_json::json;

    #[test]
    fn tool_errors_use_is_error_result() {
        let response = tool_error_result(json!(7), "failed".into());
        assert_eq!(response["id"], 7);
        assert_eq!(response["result"]["isError"], true);
        assert_eq!(response["result"]["content"][0]["text"], "failed");
    }
}
