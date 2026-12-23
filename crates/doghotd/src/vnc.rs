use crate::rfb::RfbHub;
use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
};

/// `ended` cuts the connection, e.g. when the remote help door closes.
pub async fn proxy(
    websocket: WebSocket,
    path: &str,
    hub: RfbHub,
    ended: impl std::future::Future<Output = ()>,
) -> std::io::Result<()> {
    let _client_guard = hub.track_client();
    crate::rest_runtime::wake();
    let socket = UnixStream::connect(path).await?;
    let (mut reader, mut writer) = socket.into_split();
    let (mut ws_sink, mut ws_stream) = websocket.split();
    let mut owned_ctrl: Option<u64> = None;
    let client_to_server = async {
        while let Some(message) = ws_stream.next().await {
            let message = message.map_err(std::io::Error::other)?;
            match message {
                Message::Binary(bytes) => {
                    let input = bytes.first().is_some_and(|kind| matches!(*kind, 4..=6));
                    if input {
                        let Some(ctrl_id) = hub.active_controller() else {
                            continue;
                        };
                        owned_ctrl = Some(ctrl_id);
                        hub.note_remote_input(ctrl_id);
                        crate::rest::record_human_activity();
                        crate::rest_runtime::wake();
                    }
                    writer.write_all(&bytes).await?
                }
                Message::Close(_) => return Ok::<_, std::io::Error>(()),
                _ => {}
            }
        }
        Ok(())
    };
    let server_to_client = async {
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let count = reader.read(&mut buffer).await?;
            if count == 0 {
                return Ok::<_, std::io::Error>(());
            }
            ws_sink
                .send(Message::Binary(buffer[..count].to_vec().into()))
                .await
                .map_err(std::io::Error::other)?;
        }
    };
    let result = tokio::select! {
        result = client_to_server => result,
        result = server_to_client => result,
        () = ended => Ok(()),
    };
    if let Some(id) = owned_ctrl {
        hub.release_control(id);
    }
    result
}
