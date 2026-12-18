use futures_util::{SinkExt, StreamExt};
use std::{
    io,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tokio::{
    net::UnixStream,
    sync::{broadcast, Mutex as AsyncMutex},
};
use tokio_tungstenite::{tungstenite::Message, WebSocketStream};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HumanInput {
    pub connection_id: u64,
}

struct State {
    controller: Mutex<Option<u64>>,
    last_input: Mutex<Option<Instant>>,
    events: broadcast::Sender<HumanInput>,
    next_id: AtomicU64,
}

#[derive(Clone)]
pub struct RfbHub(Arc<State>);

impl Default for RfbHub {
    fn default() -> Self {
        let (events, _) = broadcast::channel(32);
        Self(Arc::new(State {
            controller: Mutex::new(None),
            last_input: Mutex::new(None),
            events,
            next_id: AtomicU64::new(1),
        }))
    }
}

impl RfbHub {
    #[allow(dead_code)]
    pub fn events(&self) -> broadcast::Receiver<HumanInput> {
        self.0.events.subscribe()
    }
    pub fn take_control(&self) -> Result<u64, ControlBusy> {
        let mut controller = self.0.controller.lock().expect("controller lock poisoned");
        if controller.is_some() {
            return Err(ControlBusy);
        }
        let id = self.0.next_id.fetch_add(1, Ordering::Relaxed);
        *controller = Some(id);
        Ok(id)
    }

    pub fn release_control(&self, id: u64) -> bool {
        let mut controller = self.0.controller.lock().expect("controller lock poisoned");
        if *controller == Some(id) {
            *controller = None;
            true
        } else {
            false
        }
    }
    pub fn human_in_control(&self) -> bool {
        self.0
            .last_input
            .lock()
            .expect("input lock poisoned")
            .is_some_and(|at| at.elapsed() < Duration::from_secs(10))
    }

    #[allow(dead_code)]
    pub async fn proxy<S>(
        &self,
        websocket: WebSocketStream<S>,
        socket_path: &str,
        controller_id: Option<u64>,
    ) -> io::Result<()>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        if controller_id.is_some_and(|id| {
            *self.0.controller.lock().expect("controller lock poisoned") != Some(id)
        }) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "not controller",
            ));
        }
        let unix = UnixStream::connect(socket_path).await?;
        let (ws_sink, ws_stream) = websocket.split();
        let (unix_read, unix_write) = unix.into_split();
        let sink = Arc::new(AsyncMutex::new(ws_sink));
        let client_to_server = pump_client(
            ws_stream,
            unix_write,
            sink.clone(),
            self.clone(),
            controller_id,
        );
        let server_to_client = pump_server(unix_read, sink);
        let result = tokio::select! {
            result = client_to_server => result,
            result = server_to_client => result,
        };
        if let Some(id) = controller_id {
            self.release_control(id);
        }
        result
    }

    fn note_input(&self, id: u64) {
        *self.0.last_input.lock().expect("input lock poisoned") = Some(Instant::now());
        let _ = self.0.events.send(HumanInput { connection_id: id });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlBusy;
#[allow(dead_code)]
async fn pump_client<S>(
    mut source: futures_util::stream::SplitStream<WebSocketStream<S>>,
    mut destination: tokio::net::unix::OwnedWriteHalf,
    sink: Arc<AsyncMutex<futures_util::stream::SplitSink<WebSocketStream<S>, Message>>>,
    hub: RfbHub,
    controller: Option<u64>,
) -> io::Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    while let Some(message) = source.next().await {
        let message = message.map_err(io::Error::other)?;
        match message {
            Message::Binary(bytes) => {
                let client_input = bytes.first().is_some_and(|kind| matches!(*kind, 4..=6));
                let physical_input = bytes.first().is_some_and(|kind| matches!(*kind, 4 | 5));
                let can_control = controller.is_some_and(|id| {
                    *hub.0.controller.lock().expect("controller lock poisoned") == Some(id)
                });
                if client_input && !can_control {
                    continue;
                }
                if physical_input {
                    hub.note_input(controller.expect("controller checked"));
                }
                tokio::io::AsyncWriteExt::write_all(&mut destination, &bytes).await?;
            }
            Message::Ping(bytes) => {
                sink.lock()
                    .await
                    .send(Message::Pong(bytes))
                    .await
                    .map_err(io::Error::other)?;
            }
            Message::Close(_) => return Ok(()),
            _ => {}
        }
    }
    Ok(())
}

#[allow(dead_code)]
async fn pump_server<S>(
    mut source: tokio::net::unix::OwnedReadHalf,
    sink: Arc<AsyncMutex<futures_util::stream::SplitSink<WebSocketStream<S>, Message>>>,
) -> io::Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    use tokio::io::AsyncReadExt;
    let mut buffer = vec![0; 16 * 1024];
    loop {
        let count = source.read(&mut buffer).await?;
        if count == 0 {
            return Ok(());
        }
        sink.lock()
            .await
            .send(Message::Binary(buffer[..count].to_vec().into()))
            .await
            .map_err(io::Error::other)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_one_controller_and_reports_recent_human_input() {
        let hub = RfbHub::default();
        let id = hub.take_control().unwrap();
        assert_eq!(hub.take_control(), Err(ControlBusy));
        assert!(!hub.human_in_control());
        hub.note_input(id);
        assert!(hub.human_in_control());
        assert!(hub.release_control(id));
        assert!(!hub.release_control(id));
    }
}
