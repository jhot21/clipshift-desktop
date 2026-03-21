use serde::{Deserialize, Serialize};
use crate::clipboard::content::ClipboardContent;

/// Internal: ClipboardTask → SyncEngine.
/// #[non_exhaustive] forces match arms to handle new variants at compile time.
#[non_exhaustive]
pub enum ClipEvent {
    Changed(ClipboardContent),
}

/// Wire format — the payload ClipSHIFT devices exchange.
/// Serialized to JSON and placed in the ntfy "message" field (optionally encrypted+base64).
#[derive(Serialize, Deserialize)]
pub struct MessageEnvelope {
    pub version: u8,
    pub device_id: String,
    pub device_name: String,
    pub content: ClipboardContent,
    pub timestamp: i64,
}

/// Internal: SseTask → SyncEngine.
/// SseTask passes raw_message through without deserializing.
/// Deserialization and decryption happen in SyncEngine::handle_msg.
pub struct MsgEvent {
    pub id: String,           // ntfy message ID (from SSE id: field)
    pub device_name: String,  // from ntfy title field — notifications only
    pub raw_message: String,  // raw ntfy "message" field — JSON or base64-encrypted blob
    pub encrypted: bool,      // true if "encrypted" tag present in SSE tags
}

/// Drives tray status line.
/// SseTask writes Connected/Disconnected via watch::Sender<SyncStatus> in AppState.
/// SyncEngine writes Error/Paused directly to TrayHandle (not via watch channel).
#[derive(Clone, PartialEq, Debug)]
pub enum SyncStatus {
    Connected,
    Disconnected,
    Error(String),
    Paused,
}

/// Passed to SyncBackend::publish — fully prepared, encryption already applied by caller.
#[derive(Serialize)]
pub struct NtfyPublishPayload {
    pub topic: String,
    pub title: String,
    pub message: String,
    pub tags: Vec<String>,
    pub priority: u8,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_serde_round_trip() {
        let env = MessageEnvelope {
            version: 1,
            device_id: "test-uuid".into(),
            device_name: "My Mac".into(),
            content: ClipboardContent::Text { data: "hello".into() },
            timestamp: 1234567890,
        };
        let json = serde_json::to_string(&env).unwrap();
        let decoded: MessageEnvelope = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.version, 1);
        assert_eq!(decoded.device_id, "test-uuid");
        assert!(matches!(decoded.content, ClipboardContent::Text { data } if data == "hello"));
    }
}
