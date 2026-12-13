use anyhow::{Context, Result};
use futures::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

pub type WsSender = mpsc::UnboundedSender<String>;
pub type WsEventRx = mpsc::UnboundedReceiver<serde_json::Value>;

pub async fn connect(port: u16) -> Result<(WsSender, WsEventRx)> {
    let url = format!("ws://127.0.0.1:{port}");
    let (stream, _) = tokio_tungstenite::connect_async(&url)
        .await
        .with_context(|| format!("connecting to soloist ws at {url}"))?;

    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel::<String>();
    let (evt_tx, evt_rx) = mpsc::unbounded_channel::<serde_json::Value>();

    tokio::spawn(supervise(stream, cmd_rx, evt_tx, url));

    Ok((cmd_tx, evt_rx))
}

type WsStream =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn supervise(
    stream: WsStream,
    mut cmd_rx: mpsc::UnboundedReceiver<String>,
    evt_tx: mpsc::UnboundedSender<serde_json::Value>,
    url: String,
) {
    let mut stream_opt = Some(stream);
    loop {
        let Some(stream) = stream_opt.take() else {
            match tokio_tungstenite::connect_async(&url).await {
                Ok((s, _)) => {
                    tracing::info!("soloist ws: reconnected");
                    stream_opt = Some(s);
                    continue;
                }
                Err(e) => {
                    tracing::warn!("soloist ws: reconnect failed: {e}");
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    continue;
                }
            }
        };
        let dead = pump(stream, &mut cmd_rx, &evt_tx).await;
        tracing::warn!("soloist ws: connection lost ({dead}), reconnecting...");
        if evt_tx.is_closed() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
}

async fn pump(
    stream: WsStream,
    cmd_rx: &mut mpsc::UnboundedReceiver<String>,
    evt_tx: &mpsc::UnboundedSender<serde_json::Value>,
) -> String {
    let (mut write, mut read) = stream.split();
    let mut ping = tokio::time::interval(std::time::Duration::from_secs(10));
    ping.tick().await;
    let mut last_activity = std::time::Instant::now();
    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => {
                match cmd {
                    Some(text) => {
                        if let Err(e) = write.send(Message::Text(text.into())).await {
                            return format!("write error: {e}");
                        }
                    }
                    None => return "command channel closed".to_string(),
                }
            }
            msg = read.next() => {
                if matches!(msg, Some(Ok(_))) {
                    last_activity = std::time::Instant::now();
                }
                match msg {
                    Some(Ok(Message::Text(text))) => {
                        match serde_json::from_str::<serde_json::Value>(text.as_str()) {
                            Ok(v) => {
                                if evt_tx.send(v).is_err() {
                                    return "event receiver dropped".to_string();
                                }
                            }
                            Err(e) => {
                                tracing::warn!("soloist ws: non-json frame: {e}");
                            }
                        }
                    }
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                    Some(Ok(Message::Close(frame))) => {
                        return format!("server closed: {frame:?}");
                    }
                    None => return "read stream ended".to_string(),
                    Some(Err(e)) => return format!("read error: {e}"),
                    _ => {}
                }
            }
            _ = ping.tick() => {
                if last_activity.elapsed() > std::time::Duration::from_secs(35) {
                    return "no frames for 35s, assuming dead".to_string();
                }
                if let Err(e) = write.send(Message::Ping(Default::default())).await {
                    return format!("ping write error: {e}");
                }
            }
        }
    }
}

pub fn send(ws: &WsSender, command: &str, extra: serde_json::Map<String, serde_json::Value>) {
    let mut obj = serde_json::Map::new();
    obj.insert("type".into(), "command".into());
    obj.insert("command".into(), command.into());
    obj.extend(extra);
    let _ = ws.send(serde_json::Value::Object(obj).to_string());
}

pub fn simple(ws: &WsSender, command: &str) {
    send(ws, command, serde_json::Map::new());
}
