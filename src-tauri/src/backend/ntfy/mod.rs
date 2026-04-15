pub mod sse;

use self::sse::{JsonStreamParser, ParsedEvent};
use crate::backend::SyncBackend;
use crate::error::AppError;
use crate::types::{Compression, InboundContent, InboundMessage, OutboundMessage, OutboundPayload};
use async_trait::async_trait;
use reqwest::Client;
use serde::Serialize;
use tokio::sync::{mpsc, oneshot};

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

    /// Download attachment bytes from a ntfy attachment URL.
    /// Returns Err on network failure or non-2xx status; caller decides whether to skip or abort.
    async fn fetch_attachment_bytes(&self, url: &str) -> Result<Vec<u8>, AppError> {
        let req = self.apply_auth(self.client.get(url));
        let resp = req
            .send()
            .await
            .map_err(|e| AppError::Backend(format!("attachment download failed: {}", e)))?;
        if !resp.status().is_success() {
            return Err(AppError::Backend(format!(
                "attachment download returned {}",
                resp.status()
            )));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| AppError::Backend(e.to_string()))?;
        Ok(bytes.to_vec())
    }

    fn build_tags(msg: &OutboundMessage, extra: Option<&str>) -> Vec<String> {
        let mut tags = vec![
            format!("v:{}", msg.version),
            format!("did:{}", msg.device_id),
            format!("type:{}", msg.content_type),
            format!("ts:{}", msg.timestamp),
        ];
        if msg.encrypted {
            tags.push("encrypted".into());
        }
        if let Some(e) = extra {
            tags.push(e.to_string());
        }
        tags
    }
}

#[async_trait]
impl SyncBackend for NtfyBackend {
    async fn publish(&self, msg: &OutboundMessage) -> Result<String, AppError> {
        match &msg.payload {
            OutboundPayload::Body(content) => {
                // Small text: JSON POST
                let url = format!("{}/", self.host.trim_end_matches('/'));
                log::debug!("Publish body request: url={}", url);

                let tags = Self::build_tags(msg, None);
                let payload = NtfyPublishPayload {
                    topic: &self.topic,
                    title: &msg.device_name,
                    message: content,
                    tags,
                    priority: 3,
                };

                let req = self.apply_auth(self.client.post(&url).json(&payload));
                let resp = req
                    .send()
                    .await
                    .map_err(|e| AppError::Backend(e.to_string()))?;
                log::debug!("Publish body response: status={}", resp.status());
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

            OutboundPayload::Attachment {
                bytes,
                filename,
                compression,
            } => {
                // Large/binary content: binary PUT with metadata headers.
                // Message header is set to "clipshift" (ntfy placeholder; receiver ignores it).
                let url = format!("{}/{}", self.host.trim_end_matches('/'), self.topic);
                log::debug!(
                    "Publish attachment request: url={} filename={}",
                    url,
                    filename
                );

                let compression_tag = compression.as_ref().map(|c| match c {
                    Compression::Gzip => "compression:gzip",
                    Compression::Png => "compression:png",
                    Compression::Jpeg => "compression:jpeg",
                    Compression::WebP => "compression:webp",
                    Compression::Heic => "compression:heic",
                });
                let tags = Self::build_tags(msg, compression_tag);
                let tags_str = tags.join(",");

                let req = self
                    .client
                    .put(&url)
                    .header("Filename", filename.as_str())
                    .header("Message", "clipshift")
                    .header("Title", &msg.device_name)
                    .header("Tags", tags_str)
                    .header("Priority", "3")
                    .header("Content-Type", "application/octet-stream")
                    // reqwest::Body requires ownership; bytes are borrowed from the payload enum via pattern match.
                    .body(bytes.clone());
                let req = self.apply_auth(req);

                let resp = req
                    .send()
                    .await
                    .map_err(|e| AppError::Backend(e.to_string()))?;
                log::debug!("Publish attachment response: status={}", resp.status());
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
        }
    }

    /// Makes one SSE connection and streams events to `tx`.
    /// Returns the number of events successfully sent.
    /// Does NOT reconnect — SseTask owns the retry loop.
    async fn subscribe(
        &self,
        tx: mpsc::Sender<InboundMessage>,
        connected_tx: oneshot::Sender<()>,
    ) -> Result<usize, AppError> {
        if self.topic.is_empty() {
            // connected_tx dropped here without firing — caller treats as "never connected"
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
            // connected_tx dropped here without firing
            return Err(AppError::Backend(format!(
                "ntfy subscribe returned {}",
                resp.status()
            )));
        }
        // Stream is live — signal the caller that we are Connected.
        let _ = connected_tx.send(());
        let mut parser = JsonStreamParser::new();
        let mut count = 0usize;
        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    for mut event in parser.push(&chunk) {
                        let content = if let Some(ref url) = event.attachment_url {
                            match self.fetch_attachment_bytes(url).await {
                                Ok(bytes) => InboundContent::Attachment(bytes),
                                Err(e) => {
                                    // Skip this message — do NOT kill the SSE connection.
                                    // ntfy attachment URLs expire after 3 hours; stale
                                    // backlog messages hitting 404 should be silently dropped.
                                    log::warn!("Skipping message id={}: {}", event.id, e);
                                    continue;
                                }
                            }
                        } else {
                            let Some(body_text) = event.body.take() else {
                                log::warn!("Inbound message id={} has no body and no attachment — skipping", event.id);
                                continue;
                            };
                            InboundContent::Body(body_text)
                        };

                        let msg = inbound_message_from_event(event, content);
                        if tx.send(msg).await.is_err() {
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

fn inbound_message_from_event(event: ParsedEvent, content: InboundContent) -> InboundMessage {
    InboundMessage {
        id: event.id,
        device_name: event.device_name,
        device_id: event.device_id,
        timestamp: event.timestamp,
        version: event.version,
        content_type: event.content_type,
        content,
        compressed: event.compressed,
        encrypted: event.encrypted,
    }
}
