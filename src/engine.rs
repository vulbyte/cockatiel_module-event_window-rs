use std::sync::Arc;

use cockatiel_client::proto::container_for_engine::Payload as EnginePayload;
use cockatiel_client::proto::*;
use futures_util::SinkExt;
use prost::Message as ProstMessage;
use tokio::sync::Mutex;
use tokio_tungstenite::tungstenite::protocol::Message as WsMessage;

type WsSink = futures_util::stream::SplitSink<
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    WsMessage,
>;

/// Handle to the connected engine: owns the write half so the read loop can
/// answer liveness probes and echo/ack any pipeline stages it receives.
pub struct EngineHandle {
    auth_token: Mutex<String>,
    pub module_name: String,
    pub instance_uuid7: String,
    write: Arc<Mutex<WsSink>>,
}

impl EngineHandle {
    pub fn new(
        auth_token: String,
        module_name: String,
        instance_uuid7: String,
        write: WsSink,
    ) -> Self {
        Self {
            auth_token: Mutex::new(auth_token),
            module_name,
            instance_uuid7,
            write: Arc::new(Mutex::new(write)),
        }
    }

    pub async fn auth_token(&self) -> String {
        self.auth_token.lock().await.clone()
    }

    pub async fn set_auth_token(&self, token: String) {
        *self.auth_token.lock().await = token;
    }

    pub async fn send_payload(&self, payload: EnginePayload) -> Result<(), String> {
        let container = ContainerForEngine {
            version: 3,
            auth_token: self.auth_token.lock().await.clone(),
            module_name: self.module_name.clone(),
            module_instance_uuid7: self.instance_uuid7.clone(),
            payload: Some(payload),
        };
        let mut buf = Vec::new();
        container
            .encode(&mut buf)
            .map_err(|e| format!("encode error: {}", e))?;
        let mut write = self.write.lock().await;
        write
            .send(WsMessage::Binary(buf))
            .await
            .map_err(|e| format!("send error: {}", e))
    }

    pub async fn ack_message(&self, message_uuid7: &str) -> Result<(), String> {
        if message_uuid7.is_empty() {
            return Ok(());
        }
        self.send_payload(EnginePayload::MessageAck(MessageAck {
            message_uuid7: message_uuid7.to_string(),
        }))
        .await
    }

    pub async fn answer_auth_verify(&self) -> Result<(), String> {
        let cur_auth = self.auth_token().await;
        self.send_payload(EnginePayload::AuthVerify(AuthVerify { cur_auth }))
            .await
    }
}

pub fn echo_pre_process(msg: &MessagePreProcess) -> Option<EnginePayload> {
    if msg.message_uuid7.is_empty() {
        return None;
    }
    Some(EnginePayload::MessagePreProcess(msg.clone()))
}

pub fn echo_in_process(msg: &MessageInProcess) -> Option<EnginePayload> {
    if msg.message_uuid7.is_empty() {
        return None;
    }
    Some(EnginePayload::MessageInProcess(msg.clone()))
}

pub fn echo_post_process(msg: &MessagePostProcess) -> Option<EnginePayload> {
    if msg.message_uuid7.is_empty() {
        return None;
    }
    Some(EnginePayload::MessagePostProcess(msg.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_echoes_preserve_fields_and_skip_empty_uuid() {
        let pre = MessagePreProcess {
            message_uuid7: "m-1".to_string(),
            raw_message: None,
            audio: vec![1, 2],
            audio_type: "audio/mpeg".to_string(),
        };
        match echo_pre_process(&pre) {
            Some(EnginePayload::MessagePreProcess(echo)) => {
                assert_eq!(echo.message_uuid7, "m-1");
                assert_eq!(echo.audio, vec![1, 2]);
            }
            other => panic!("expected pre echo, got {other:?}"),
        }
        let input = MessageInProcess {
            message_uuid7: "m-2".to_string(),
            processed_message: "ok".to_string(),
            abandon_message: true,
            ..Default::default()
        };
        match echo_in_process(&input) {
            Some(EnginePayload::MessageInProcess(echo)) => {
                assert_eq!(echo.processed_message, "ok");
                assert!(echo.abandon_message);
            }
            other => panic!("expected in echo, got {other:?}"),
        }
        let post = MessagePostProcess {
            message_uuid7: "m-3".to_string(),
            processed_message: "done".to_string(),
            ..Default::default()
        };
        assert!(matches!(
            echo_post_process(&post),
            Some(EnginePayload::MessagePostProcess(_))
        ));
        assert!(echo_pre_process(&MessagePreProcess::default()).is_none());
        assert!(echo_in_process(&MessageInProcess::default()).is_none());
        assert!(echo_post_process(&MessagePostProcess::default()).is_none());
    }
}
