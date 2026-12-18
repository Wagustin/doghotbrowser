use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
};

pub async fn proxy(websocket: WebSocket, path: &str) -> std::io::Result<()> {
    let socket = UnixStream::connect(path).await?;
    let (mut reader, mut writer) = socket.into_split();
    let (mut ws_sink, mut ws_stream) = websocket.split();
    let client_to_server = async {
        while let Some(message) = ws_stream.next().await {
            let message = message.map_err(std::io::Error::other)?;
            match message {
                Message::Binary(bytes) => writer.write_all(&bytes).await?,
                Message::Close(_) => return Ok::<_, std::io::Error>(()),
                _ => {}
            }
        }
        Ok(())
    };
    let server_to_client = async {
        let mut buffer = vec![0; 16 * 1024];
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
    tokio::select! { result = client_to_server => result, result = server_to_client => result }
}
