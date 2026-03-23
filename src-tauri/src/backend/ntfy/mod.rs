pub mod sse;

use self::sse::JsonStreamParser;
use crate::backend::SyncBackend;
use crate::error::AppError;
use crate::types::{InboundMessage, OutboundMessage};
use async_trait::async_trait;
use reqwest::Client;
use serde::Serialize;
use tokio::sync::mpsc;

/// Private wire payload — only used inside this module.
#[derive(Serialize)]
struct NtfyPublishPayload<'a> {
    topic: &'a str,
    title: &'a str,
    message: &'a str,
    tags: Vec<String>,
    priority: u8,
}

pub struct NtfyBackend {
    host: String,
    topic: String,
    auth_token: Option<String>,
    client: Client,
}

impl NtfyBackend {
    pub fn new(host: String, topic: String, auth_token: Option<String>) -> Self {
        let client = Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .build()
            .unwrap_or_default();
        Self {
            host,
            topic,
            auth_token,
            client,
        }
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
    async fn publish(&self, msg: &OutboundMessage) -> Result<String, AppError> {
        let url = format!("{}/", self.host.trim_end_matches('/'));
        log::debug!("Publish request: url={}", url);

        let mut tags = vec![
            format!("v:{}", msg.version),
            format!("did:{}", msg.device_id),
            format!("type:{}", msg.content_type),
            format!("ts:{}", msg.timestamp),
        ];
        if msg.encrypted {
            tags.push("encrypted".into());
        }

        let payload = NtfyPublishPayload {
            topic: &self.topic,
            title: &msg.device_name,
            message: &msg.content,
            tags,
            priority: 3,
        };

        let req = self.apply_auth(self.client.post(&url).json(&payload));
        let resp = req
            .send()
            .await
            .map_err(|e| AppError::Backend(e.to_string()))?;
        log::debug!("Publish response: status={}", resp.status());
        if !resp.status().is_success() {
            return Err(AppError::Backend(format!(
                "ntfy returned {}",
                resp.status()
            )));
        }
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| AppError::Backend(e.to_string()))?;
        body["id"]
            .as_str()
            .map(String::from)
            .ok_or_else(|| AppError::Backend("missing id in ntfy response".into()))
    }

    /// Makes one SSE connection and streams events to `tx`.
    /// Returns the number of events successfully sent.
    /// Does NOT reconnect — SseTask owns the retry loop.
    async fn subscribe(&self, tx: mpsc::Sender<InboundMessage>) -> Result<usize, AppError> {
        if self.topic.is_empty() {
            return Ok(0);
        }
        let url = format!("{}/{}/json", self.host.trim_end_matches('/'), self.topic);
        log::debug!("Subscribe request: url={}", url);
        let req = self.apply_auth(self.client.get(&url));
        let mut resp = req
            .send()
            .await
            .map_err(|e| AppError::Backend(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(AppError::Backend(format!(
                "ntfy subscribe returned {}",
                resp.status()
            )));
        }
        let mut parser = JsonStreamParser::new();
        let mut count = 0usize;
        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    for event in parser.push(&chunk) {
                        if tx.send(event).await.is_err() {
                            break;
                        }
                        count += 1;
                    }
                }
                Ok(None) => break,
                Err(e) => return Err(AppError::Backend(e.to_string())),
            }
        }
        Ok(count)
    }

    fn name(&self) -> &'static str {
        "ntfy"
    }
}
