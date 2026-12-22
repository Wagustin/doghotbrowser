use super::RfbHub;
use futures_util::{SinkExt, StreamExt};
use std::{io, sync::Arc};
use tokio::sync::Mutex as AsyncMutex;
use tokio_tungstenite::{tungstenite::Message, WebSocketStream};

#[allow(dead_code)]
pub(super) async fn proxy<S>(
    websocket: WebSocketStream<S>,
    unix_read: tokio::net::unix::OwnedReadHalf,
    unix_write: tokio::net::unix::OwnedWriteHalf,
    hub: RfbHub,
    controller_id: Option<u64>,
) -> io::Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let _client_guard = hub.track_client();
    crate::rest_runtime::wake();
    let (ws_sink, ws_stream) = websocket.split();
    let sink = Arc::new(AsyncMutex::new(ws_sink));
    let client_to_server = pump_client(ws_stream, unix_write, sink.clone(), hub, controller_id);
    let server_to_client = pump_server(unix_read, sink);
    tokio::select! {
        result = client_to_server => result,
        result = server_to_client => result,
    }
}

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
        match message.map_err(io::Error::other)? {
            Message::Binary(bytes) => {
                let client_input = bytes.first().is_some_and(|kind| matches!(*kind, 4..=6));
                let physical_input = bytes.first().is_some_and(|kind| matches!(*kind, 4 | 5));
                let can_control = controller.is_some_and(|id| {
                    *hub.0
                        .controller
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        == Some(id)
                });
                if client_input && !can_control {
                    continue;
                }
                if physical_input {
                    hub.note_input(controller.expect("controller checked"));
                    crate::rest::record_human_activity();
                    crate::rest_runtime::wake();
                }
                tokio::io::AsyncWriteExt::write_all(&mut destination, &bytes).await?;
            }
            Message::Ping(bytes) => sink
                .lock()
                .await
                .send(Message::Pong(bytes))
                .await
                .map_err(io::Error::other)?,
            Message::Close(_) => return Ok(()),
            _ => {}
        }
    }
    Ok(())
}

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
