//! Secret-safe append-only JSONL audit log with size rotation.
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::VecDeque,
    io::Write,
    path::PathBuf,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_IN_MEMORY: usize = 50;
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone, Debug, Serialize)]
pub struct AuditEntry {
    pub ts: u64,
    pub source: String,
    pub tool: String,
    pub target: String,
    pub ok: bool,
    pub ms: u64,
    pub note: String,
}

pub struct AuditLog {
    path: PathBuf,
    recent: Mutex<VecDeque<AuditEntry>>,
}

impl AuditLog {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            recent: Mutex::new(VecDeque::with_capacity(MAX_IN_MEMORY)),
        }
    }

    pub fn record(
        &self,
        source: &str,
        tool: &str,
        args: &Value,
        ok: bool,
        ms: u64,
        note: impl Into<String>,
    ) {
        let entry = AuditEntry {
            ts: now_secs(),
            source: source.to_owned(),
            tool: tool.to_owned(),
            target: redact_target(tool, args),
            ok,
            ms,
            note: note.into().chars().take(120).collect(),
        };
        let line = serde_json::to_string(&entry).unwrap_or_default();
        if let Ok(mut buf) = self.recent.lock() {
            if buf.len() >= MAX_IN_MEMORY {
                buf.pop_front();
            }
            buf.push_back(entry);
        }
        if !line.is_empty() {
            self.append_line(&line);
        }
    }

    pub fn recent(&self) -> Vec<AuditEntry> {
        self.recent
            .lock()
            .map(|b| b.iter().rev().cloned().collect())
            .unwrap_or_default()
    }

    fn append_line(&self, line: &str) {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::metadata(&self.path).is_ok_and(|m| m.len() >= MAX_FILE_BYTES) {
            let backup = self.path.with_extension("jsonl.1");
            let _ = std::fs::rename(&self.path, backup);
        }
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            let _ = writeln!(file, "{line}");
        }
    }
}

pub fn redact_target(tool: &str, args: &Value) -> String {
    match tool {
        "secrets" | "secrets_list" | "secrets_fill" => format!(
            "{}:{}:{}",
            args["operation"].as_str().unwrap_or(""),
            args["id"].as_str().unwrap_or(""),
            args["field"].as_str().unwrap_or("")
        ),
        "type" => format!(
            "{} chars",
            args["text"].as_str().unwrap_or("").chars().count()
        ),
        "query" | "execute" => format!("js ({}B)", args["code"].as_str().unwrap_or("").len()),
        "navigate" | "tabs" | "tabs_new" => args["url"]
            .as_str()
            .map(strip_query_fragment)
            .or_else(|| args["operation"].as_str().map(str::to_owned))
            .unwrap_or_default(),
        _ => args["target"]
            .as_str()
            .or_else(|| args["operation"].as_str())
            .or_else(|| args["mode"].as_str())
            .unwrap_or("")
            .chars()
            .take(80)
            .collect(),
    }
}

fn strip_query_fragment(url: &str) -> String {
    url.split(['?', '#'])
        .next()
        .unwrap_or("")
        .chars()
        .take(120)
        .collect()
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn redacts_typed_text_secrets_and_query_params() {
        assert_eq!(
            redact_target("type", &json!({"text": "mi-clave-secreta"})),
            "16 chars"
        );
        assert_eq!(
            redact_target(
                "navigate",
                &json!({"url": "https://quotes.example/auth?token=secret#frag"})
            ),
            "https://quotes.example/auth"
        );
        let sec = redact_target(
            "secrets",
            &json!({"operation": "fill", "id": "gcp", "field": "password"}),
        );
        assert_eq!(sec, "fill:gcp:password");
    }
}
