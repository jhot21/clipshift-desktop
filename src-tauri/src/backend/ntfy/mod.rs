pub mod sse;

use async_trait::async_trait;
use tokio::sync::mpsc;
use reqwest::Client;
use crate::backend::SyncBackend;
use crate::error::AppError;
use crate::types::{MsgEvent, NtfyPublishPayload};
use self::sse::JsonStreamParser;

pub struct NtfyBackend {
    host: String,
    topic: String,
    auth_token: Option<String>,
    client: Client,
}

impl NtfyBackend {
    pub fn new(host: String, topic: String, auth_token: Option<String>) -> Self {
        Self { host, topic, auth_token, client: Client::new() }
    }

    fn apply_auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.auth_token {
            Some(t) => req.header("Authorization", format!("Bearer {}", t)),
            None => req,
        }
    }
}

#[async_trait]
impl SyncBackend for NtfyBackend {
    async fn publish(&self, payload: &NtfyPublishPayload) -> Result<String, AppError> {
        let url = format!("{}/", self.host.trim_end_matches('/'));
        log::debug!("Publish request: url={}", url);
        let req = self.apply_auth(self.client.post(&url).json(payload));
        let resp = req.send().await.map_err(|e| AppError::Backend(e.to_string()))?;
        log::debug!("Publish response: status={}", resp.status());
        if !resp.status().is_success() {
            return Err(AppError::Backend(format!("ntfy returned {}", resp.status())));
        }
        let body: serde_json::Value = resp.json().await.map_err(|e| AppError::Backend(e.to_string()))?;
        body["id"].as_str().map(String::from)
            .ok_or_else(|| AppError::Backend("missing id in ntfy response".into()))
    }

    /// Makes one SSE connection and streams events to `tx`.
    /// Returns the number of events successfully sent.
    /// Does NOT reconnect — SseTask owns the retry loop.
    async fn subscribe(&self, tx: mpsc::Sender<MsgEvent>) -> Result<usize, AppError> {
        if self.topic.is_empty() {
            return Ok(0); // no topic configured — exit immediately
        }
        let url = format!("{}/{}/sse", self.host.trim_end_matches('/'), self.topic);
        log::debug!("Subscribe request: url={}", url);
        let req = self.apply_auth(self.client.get(&url));
        let mut resp = req.send().await.map_err(|e| AppError::Backend(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(AppError::Backend(format!("ntfy SSE returned {}", resp.status())));
        }
        let mut parser = JsonStreamParser::new();
        let mut count = 0usize;
        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    for inbound in parser.push(&chunk) {
                        let event = MsgEvent {
                            id: inbound.id,
                            device_name: inbound.device_name,
                            raw_message: inbound.content,
                            encrypted: inbound.encrypted,
                        };
                        if tx.send(event).await.is_err() { break; }
                        count += 1;
                    }
                }
                Ok(None) => break,
                Err(e) => return Err(AppError::Backend(e.to_string())),
            }
        }
        Ok(count)
    }

    fn name(&self) -> &'static str { "ntfy" }
}
