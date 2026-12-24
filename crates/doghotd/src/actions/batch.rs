use super::{ActionCtx, ActionOutput};
use serde_json::{json, Value};

const MAX_STEPS: usize = 20;

pub(super) async fn handle_run(ctx: &ActionCtx<'_>, args: &Value) -> Result<ActionOutput, String> {
    let steps = validate_steps(args)?;
    let stop_on_error = args["stop_on_error"].as_bool().unwrap_or(true);
    let stop_on_dialog = args["stop_on_dialog"].as_bool().unwrap_or(true);
    let return_all = args["return_mode"].as_str().unwrap_or("last") == "all";
    let empty_args = json!({});
    let mut trace: Vec<String> = Vec::with_capacity(steps.len());
    let mut all_out: Vec<String> = Vec::new();
    let mut stopped_note: Option<String> = None;
    let mut last_output = ActionOutput::Text("ok (0 steps)".into());
    for (idx, (tool, step_args_opt)) in steps.iter().enumerate() {
        let step_args = step_args_opt.unwrap_or(&empty_args);
        let (driver, session) = {
            let live = ctx.browser.read().await;
            (live.driver.clone(), live.session.clone())
        };
        let step_ctx = ActionCtx {
            driver: &driver,
            session: &session,
            browser: ctx.browser,
            display: ctx.display,
            cache: ctx.cache,
            pace: ctx.pace,
            vault: ctx.vault,
            guard: ctx.guard,
        };
        match super::run_single(&step_ctx, tool, step_args).await {
            Ok(output) => {
                let first = first_line(&output);
                trace.push(format!("[{}:{tool}] {first}", idx + 1));
                if return_all {
                    all_out.push(format!("### {}:{tool}\n{}", idx + 1, as_text(&output)));
                }
                last_output = output;
                if stop_on_dialog && *tool == "view" {
                    if let Some(dlg) = ctx.cache.get().await.and_then(|v| v.dialog) {
                        let note = format!("[stopped: dialog detected: {dlg}]");
                        trace.push(note.clone());
                        stopped_note = Some(note);
                        break;
                    }
                }
            }
            Err(err) => {
                trace.push(format!("[{}:{tool}] ERROR: {err}", idx + 1));
                if stop_on_error {
                    return Err(trace.join("\n"));
                }
                if return_all {
                    all_out.push(format!("### {}:{tool}\nERROR: {err}", idx + 1));
                }
                last_output = ActionOutput::Text(format!("ERROR: {err}"));
            }
        }
    }
    if return_all {
        return Ok(ActionOutput::Text(all_out.join("\n---\n")));
    }
    Ok(merge_trace_with_last(trace, stopped_note, last_output))
}

fn validate_steps(args: &Value) -> Result<Vec<(&str, Option<&Value>)>, String> {
    let arr = args["steps"]
        .as_array()
        .ok_or("steps must be a non-empty array")?;
    if arr.is_empty() {
        return Err("steps must not be empty".into());
    }
    if arr.len() > MAX_STEPS {
        return Err(format!("steps exceeds maximum of {MAX_STEPS}"));
    }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let tool = item["tool"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("each step requires a non-empty tool name")?;
        if tool == "run" {
            return Err("nested run is not allowed".into());
        }
        out.push((tool, item.get("args")));
    }
    Ok(out)
}

fn first_line(output: &ActionOutput) -> String {
    match output {
        ActionOutput::Text(text) => text.lines().next().unwrap_or("").chars().take(90).collect(),
        ActionOutput::Image { summary, .. } => summary.clone(),
    }
}

fn as_text(output: &ActionOutput) -> String {
    match output {
        ActionOutput::Text(text) => text.clone(),
        ActionOutput::Image { summary, .. } => summary.clone(),
    }
}

fn merge_trace_with_last(
    trace: Vec<String>,
    stopped_note: Option<String>,
    last: ActionOutput,
) -> ActionOutput {
    let mut header_lines: Vec<String> = if stopped_note.is_some() {
        trace[..trace.len().saturating_sub(2)].to_vec()
    } else if trace.len() > 1 {
        trace[..trace.len() - 1].to_vec()
    } else {
        Vec::new()
    };
    if let Some(note) = stopped_note {
        header_lines.push(note);
    }
    if header_lines.is_empty() {
        return last;
    }
    let header = header_lines.join("\n");
    match last {
        ActionOutput::Text(text) => ActionOutput::Text(format!("{header}\n{text}")),
        ActionOutput::Image {
            data_b64,
            mime_type,
            summary,
        } => ActionOutput::Image {
            data_b64,
            mime_type,
            summary: format!("{header}\n{summary}"),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_run_steps() {
        assert!(validate_steps(&json!({})).is_err());
        assert!(validate_steps(&json!({"steps": []})).is_err());
        assert!(validate_steps(&json!({"steps": [{"tool": "run"}]})).is_err());
        let too_many: Vec<Value> = (0..21).map(|_| json!({"tool": "wait"})).collect();
        assert!(validate_steps(&json!({"steps": too_many})).is_err());
        let payload = json!({
            "steps": [
                {"tool": "click", "args": {"target": "#1"}},
                {"tool": "view", "args": {"mode": "compact"}}
            ]
        });
        let ok = validate_steps(&payload).unwrap();
        assert_eq!(ok.len(), 2);
        assert_eq!(ok[0].0, "click");
        assert_eq!(ok[1].0, "view");
    }
}
