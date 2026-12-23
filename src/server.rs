//! Local plain-TCP WebSocket listener for OBS browser overlays.
//!
//! On connect a browser receives `hello`, then the current `events` snapshot,
//! then live `event` / `event_remove` / `status` frames. No inbound browser
//! commands are needed; inbound data is drained only to notice disconnects.

use std::sync::Arc;

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio::sync::{broadcast, Mutex};
use tokio_tungstenite::tungstenite::protocol::Message as WsMessage;
use tracing::{info, warn};

use crate::hub::Hub;

type BrowserSink = Arc<
    Mutex<
        futures_util::stream::SplitSink<
            tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
            WsMessage,
        >,
    >,
>;

pub async fn run(addr: &str, hub: Arc<Hub>) -> std::io::Result<()> {
    let listener = TcpListener::bind(addr).await?;
    info!("[event-window] browser listener on {addr}");

    loop {
        let (stream, peer) = match listener.accept().await {
            Ok(pair) => pair,
            Err(e) => {
                warn!("[event-window] accept error: {e}");
                continue;
            }
        };
        let hub = Arc::clone(&hub);
        tokio::spawn(async move {
            if let Err(e) = serve_client(stream, peer, hub).await {
                warn!("[event-window] browser disconnected: {e}");
            }
        });
    }
}

async fn serve_client(
    stream: tokio::net::TcpStream,
    peer: std::net::SocketAddr,
    hub: Arc<Hub>,
) -> Result<(), String> {
    let ws = tokio_tungstenite::accept_async(stream)
        .await
        .map_err(|e| format!("{peer}: ws handshake failed: {e}"))?;
    info!("[event-window] browser connected: {peer}");

    let (sink, mut read_half) = ws.split();
    let sink: BrowserSink = Arc::new(Mutex::new(sink));

    send_text(&sink, hub.hello_frame().to_string())
        .await
        .map_err(|e| format!("{peer}: {e}"))?;
    send_text(&sink, hub.snapshot_frame().await.to_string())
        .await
        .map_err(|e| format!("{peer}: {e}"))?;

    let mut rx = hub.subscribe();
    loop {
        tokio::select! {
            frame = rx.recv() => {
                match frame {
                    Ok(f) => send_text(&sink, f)
                        .await
                        .map_err(|e| format!("{peer}: {e}"))?,
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            inbound = read_half.next() => {
                match inbound {
                    Some(Ok(WsMessage::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
        }
    }

    Ok(())
}

async fn send_text(sink: &BrowserSink, text: String) -> Result<(), String> {
    let mut s = sink.lock().await;
    s.send(WsMessage::Text(text))
        .await
        .map_err(|e| format!("send: {e}"))
}
