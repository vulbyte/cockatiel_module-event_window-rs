mod config;
mod engine;
mod events;
mod hub;
mod model;
mod server;
mod themes;

use std::sync::Arc;
use std::time::Duration;

use cockatiel_client::proto::container_for_module::Payload as ModulePayload;
use cockatiel_client::proto::*;
use futures_util::StreamExt;
use prost::Message as ProstMessage;
use tokio_tungstenite::tungstenite::protocol::Message as WsMessage;
use tracing::{info, warn, Level};
use tracing_subscriber::FmtSubscriber;

use config::EventWindowConfig;
use engine::EngineHandle;
use hub::Hub;

async fn connect_engine() -> Result<cockatiel_client::CockatielClient, String> {
    cockatiel_client::CockatielClient::connect_once("config.json").await
}

fn log_subscriber() {
    let subscriber = FmtSubscriber::builder()
        .with_max_level(Level::WARN)
        .with_ansi(false)
        .with_writer(std::io::stderr)
        .finish();
    let _ = tracing::subscriber::set_global_default(subscriber);
}

async fn dispatch(payload: ModulePayload, handle: &EngineHandle, hub: &Arc<Hub>) {
    match payload {
        ModulePayload::AuthVerify(_) => {
            if let Err(e) = handle.answer_auth_verify().await {
                warn!("[event-window] failed to answer AuthVerify: {e}");
            }
        }
        ModulePayload::AuthNew(auth) => {
            handle.set_auth_token(auth.new_auth).await;
        }
        ModulePayload::Shutdown(shutdown) => {
            info!("[event-window] engine requested shutdown: {}", shutdown.reason);
            std::process::exit(0);
        }
        ModulePayload::EventUpdate(update) => {
            let now = hub::now_ms();
            hub.apply_update(update, now).await;
        }
        ModulePayload::MessagePreProcess(msg) => {
            let uuid = msg.message_uuid7.clone();
            if let Some(payload) = engine::echo_pre_process(&msg) {
                let _ = handle.send_payload(payload).await;
            }
            let _ = handle.ack_message(&uuid).await;
        }
        ModulePayload::MessageInProcess(msg) => {
            let uuid = msg.message_uuid7.clone();
            if let Some(payload) = engine::echo_in_process(&msg) {
                let _ = handle.send_payload(payload).await;
            }
            let _ = handle.ack_message(&uuid).await;
        }
        ModulePayload::MessagePostProcess(msg) => {
            let uuid = msg.message_uuid7.clone();
            if let Some(payload) = engine::echo_post_process(&msg) {
                let _ = handle.send_payload(payload).await;
            }
            let _ = handle.ack_message(&uuid).await;
        }
        _ => {}
    }
}

async fn run_engine_loop(config: EventWindowConfig, hub: Arc<Hub>) {
    let base = Duration::from_secs(config.reconnect_base_secs as u64);
    let max = Duration::from_secs(config.reconnect_max_secs.max(config.reconnect_base_secs) as u64);
    let mut backoff = base;

    loop {
        match connect_engine().await {
            Ok(client) => {
                backoff = base;
                let (write, mut read) = client.stream.split();
                let handle = EngineHandle::new(
                    client.auth_token,
                    client.config.module_name.clone(),
                    client.instance_uuid7,
                    write,
                );
                info!("[event-window] connected to engine");
                hub.broadcast_frame(model::status_frame(true, "connected"));

                loop {
                    match read.next().await {
                        Some(Ok(WsMessage::Binary(data))) => {
                            let Ok(container) = ContainerForModule::decode(data.as_ref()) else {
                                continue;
                            };
                            let Some(payload) = container.payload else {
                                continue;
                            };
                            dispatch(payload, &handle, &hub).await;
                        }
                        Some(Ok(WsMessage::Close(_))) | None => {
                            hub.broadcast_frame(model::status_frame(false, "disconnected"));
                            break;
                        }
                        Some(Err(e)) => {
                            warn!("[event-window] engine read error: {e}");
                            hub.broadcast_frame(model::status_frame(false, "disconnected"));
                            break;
                        }
                        Some(Ok(_)) => {}
                    }
                }
                warn!("[event-window] engine disconnected — reconnecting");
            }
            Err(e) => {
                let detail = format!("reconnecting in {}s", backoff.as_secs());
                warn!("[event-window] engine connect failed: {e} — {detail}");
                hub.broadcast_frame(model::status_frame(false, &detail));
            }
        }

        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(max);
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    log_subscriber();

    let mut config = EventWindowConfig::load_or_default();
    let _ = config.sync_from_web_chat();
    let hub = Hub::new(config.clone());

    {
        let hub = Arc::clone(&hub);
        let config = config.clone();
        tokio::spawn(async move {
            run_engine_loop(config, hub).await;
        });
    }

    // Link the event/poll overlay theme to web-chat's persisted selection.
    {
        let hub = Arc::clone(&hub);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(500));
            interval.tick().await;
            loop {
                interval.tick().await;
                // Poll rather than watch mtime: the config may be created after
                // startup, atomically replaced, or live in the dev-prefixed file.
                hub.sync_web_chat_theme();
            }
        });
    }

    let bind_addr = format!("{}:{}", config.listen_ip, config.listen_port);
    server::run(&bind_addr, hub).await?;
    Ok(())
}
