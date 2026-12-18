use serde_json::{json, Value};
use std::{
    collections::HashMap,
    pin::Pin,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};
use thiserror::Error;
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    sync::{broadcast, oneshot, Mutex},
};

#[derive(Debug, Error)]
pub enum Error {
    #[error("CDP method is not allowed: {0}")]
    Forbidden(String),
    #[error("CDP pipe failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid CDP JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("CDP response channel closed")]
    Closed,
    #[error("CDP command failed: {0}")]
    Command(String),
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, Default)]
pub struct Allowlist;

impl Allowlist {
    pub fn allows(&self, method: &str) -> bool {
        const METHODS: &[&str] = &[
            "Accessibility.getPartialAXTree",
            "Accessibility.queryAXTree",
            "Browser.getVersion",
            "Browser.getWindowForTarget",
            "Browser.setDownloadBehavior",
            "DOM.describeNode",
            "DOM.getDocument",
            "DOM.getNodeForLocation",
            "DOMSnapshot.captureSnapshot",
            "Page.enable",
            "Page.getLayoutMetrics",
            "Page.navigate",
            "Page.bringToFront",
            "Page.createIsolatedWorld",
            "Page.setWebLifecycleState",
            "Target.setDiscoverTargets",
            "Target.getTargets",
            "Target.activateTarget",
            "Target.closeTarget",
            "Target.attachToTarget",
            "Target.detachFromTarget",
            "Target.setAutoAttach",
            "Memory.simulatePressureNotification",
        ];
        METHODS.contains(&method)
    }
}

#[derive(Clone, Debug)]
pub struct CdpEvent {
    pub method: String,
    pub session: Option<String>,
    pub params: Value,
}

struct Inner {
    writer: Mutex<Pin<Box<dyn AsyncWrite + Send>>>,
    pending: Mutex<HashMap<u64, oneshot::Sender<Result<Value>>>>,
    next_id: AtomicU64,
    allow: Allowlist,
    events: broadcast::Sender<CdpEvent>,
}

#[derive(Clone)]
pub struct CdpClient(Arc<Inner>);

impl CdpClient {
    pub fn from_pipe(
        read: impl AsyncRead + Send + 'static,
        write: impl AsyncWrite + Send + 'static,
        allow: Allowlist,
    ) -> Self {
        let (events, _) = broadcast::channel(128);
        let inner = Arc::new(Inner {
            writer: Mutex::new(Box::pin(write)),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            allow,
            events,
        });
        tokio::spawn(read_loop(BufReader::new(Box::pin(read)), inner.clone()));
        Self(inner)
    }

    pub async fn call(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value> {
        if !self.0.allow.allows(method) {
            return Err(Error::Forbidden(method.to_owned()));
        }
        let id = self.0.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.0.pending.lock().await.insert(id, tx);
        let mut message = json!({"id": id, "method": method, "params": params});
        if let Some(session) = session {
            message["sessionId"] = Value::String(session.to_owned());
        }
        let write_result = async {
            let mut writer = self.0.writer.lock().await;
            writer.write_all(&serde_json::to_vec(&message)?).await?;
            writer.write_all(&[0]).await?;
            writer.flush().await?;
            Ok::<_, Error>(())
        }
        .await;
        if let Err(error) = write_result {
            self.0.pending.lock().await.remove(&id);
            return Err(error);
        }
        rx.await.map_err(|_| Error::Closed)?
    }

    pub fn events(&self) -> broadcast::Receiver<CdpEvent> {
        self.0.events.subscribe()
    }
}

async fn read_loop(mut reader: BufReader<Pin<Box<dyn AsyncRead + Send>>>, inner: Arc<Inner>) {
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        match reader.read_until(0, &mut bytes).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if bytes.last() == Some(&0) {
            bytes.pop();
        }
        let Ok(message) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        if let Some(id) = message.get("id").and_then(Value::as_u64) {
            if let Some(tx) = inner.pending.lock().await.remove(&id) {
                let result = if let Some(error) = message.get("error") {
                    Err(Error::Command(error.to_string()))
                } else {
                    Ok(message.get("result").cloned().unwrap_or(Value::Null))
                };
                let _ = tx.send(result);
            }
        } else if let Some(method) = message.get("method").and_then(Value::as_str) {
            let _ = inner.events.send(CdpEvent {
                method: method.to_owned(),
                session: message
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                params: message.get("params").cloned().unwrap_or(Value::Null),
            });
        }
    }
    for (_, tx) in inner.pending.lock().await.drain() {
        let _ = tx.send(Err(Error::Closed));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forbidden_methods_never_pass_allowlist() {
        let allow = Allowlist;
        for method in [
            "Runtime.enable",
            "Console.enable",
            "Page.addScriptToEvaluateOnNewDocument",
            "Emulation.setDeviceMetricsOverride",
            "MadeUp.enable",
        ] {
            assert!(!allow.allows(method), "{method} unexpectedly allowed");
        }
        assert!(allow.allows("Page.navigate"));
    }

    #[tokio::test]
    async fn forbidden_call_is_rejected_before_writing_to_pipe() {
        let (client_read, _server_write) = tokio::io::duplex(64);
        let (_server_read, client_write) = tokio::io::duplex(64);
        let client = CdpClient::from_pipe(client_read, client_write, Allowlist);
        assert!(matches!(
            client.call(None, "Runtime.enable", Value::Null).await,
            Err(Error::Forbidden(method)) if method == "Runtime.enable"
        ));
    }
}
