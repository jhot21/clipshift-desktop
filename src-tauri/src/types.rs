use crate::clipboard::content::ClipboardContent;

/// Identifies the compression algorithm or image encoding applied to a message payload.
/// Travels with both outbound and inbound messages so each layer knows
/// exactly what was applied without re-parsing tags.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Compression {
    Gzip,
    /// Images are PNG-encoded; receiver writes bytes directly to clipboard.
    Png,
    /// Images are JPEG-encoded; receiver transcodes to PNG before clipboard write.
    Jpeg,
    /// Images are WebP-encoded; receiver transcodes to PNG before clipboard write.
    WebP,
    /// Images are HEIC/HEIF-encoded; receiver transcodes to PNG before clipboard write.
    Heic,
}

/// Typed payload for an outbound message.
/// Body: small text that fits in the ntfy message body (≤ COMPRESS_THRESHOLD bytes).
/// Attachment: large or binary content sent as a binary PUT to ntfy.
///
/// Extension point: when image/file clipboard types are added, new variants go here.
/// The filename is self-describing: "clipshift.txt" | "clipshift.png" | "clipshift.zip"
#[derive(Debug)]
pub enum OutboundPayload {
    /// Small text — sent in the ntfy JSON message body.
    Body(String),
    /// Large or binary content — sent as a binary PUT attachment to ntfy.
    Attachment {
        /// Raw bytes to PUT (already compressed and/or encrypted).
        bytes: Vec<u8>,
        /// "clipshift.txt" for text, "clipshift.png" for images, "clipshift.zip" for files.
        filename: String,
        /// Compression applied before encryption, if any.
        compression: Option<Compression>,
    },
}

/// Typed content of an inbound message.
///
/// Extension point: when image/file clipboard types are added, new variants may go here,
/// but the primary discriminator is `InboundMessage.content_type` (the ntfy `type:` tag).
#[derive(Debug, Clone)]
pub enum InboundContent {
    /// Content came from the ntfy message body (small text, no attachment).
    Body(String),
    /// Raw bytes downloaded from the ntfy attachment URL.
    Attachment(Vec<u8>),
}

/// Internal: ClipboardTask → SyncEngine.
/// #[non_exhaustive] forces match arms to handle new variants at compile time.
#[non_exhaustive]
pub enum ClipEvent {
    Changed(ClipboardContent),
    /// Bypasses the paused guard — used by "Send Clipboard" tray menu action.
    ForceSend(ClipboardContent),
}

/// Backend-agnostic inbound message — produced by a backend after parsing, consumed by SyncEngine.
#[derive(Debug, Clone)]
pub struct InboundMessage {
    pub id: String,
    pub device_name: String,
    pub device_id: Option<String>,
    pub timestamp: Option<i64>,
    pub version: Option<u8>,
    pub content_type: Option<String>,
    pub content: InboundContent,
    pub compressed: Option<Compression>,
    pub encrypted: bool,
}

/// Backend-agnostic outbound message — produced by SyncEngine, consumed by a backend's publish.
#[derive(Debug)]
pub struct OutboundMessage {
    pub device_name: String,
    pub device_id: String,
    pub content_type: String,
    pub payload: OutboundPayload,
    pub encrypted: bool,
    pub timestamp: i64,
    pub version: u8,
}

/// Drives tray status line.
/// SseTask writes Connected/Disconnected via watch::Sender<SyncStatus> in AppState.
/// SyncEngine writes Error/Paused directly to TrayHandle (not via watch channel).
#[derive(Clone, PartialEq, Debug)]
pub enum SyncStatus {
    Connecting,
    Connected,
    Disconnected,
    Error(String),
    Paused,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inbound_message_fields() {
        let msg = InboundMessage {
            id: "abc".into(),
            device_name: "MacBook".into(),
            device_id: Some("uuid-1".into()),
            timestamp: Some(1711065600000),
            version: Some(1),
            content_type: Some("text".into()),
            content: InboundContent::Body("hello".into()),
            compressed: None,
            encrypted: false,
        };
        assert_eq!(msg.id, "abc");
        assert_eq!(msg.device_name, "MacBook");
        assert_eq!(msg.device_id.as_deref(), Some("uuid-1"));
        assert_eq!(msg.timestamp, Some(1711065600000));
        assert_eq!(msg.version, Some(1));
        assert_eq!(msg.content_type.as_deref(), Some("text"));
        assert!(matches!(&msg.content, InboundContent::Body(s) if s == "hello"));
        assert!(msg.compressed.is_none());
        assert!(!msg.encrypted);
    }

    #[test]
    fn inbound_message_optional_fields_none() {
        let msg = InboundMessage {
            id: "x".into(),
            device_name: "PC".into(),
            device_id: None,
            timestamp: None,
            version: None,
            content_type: None,
            content: InboundContent::Body("hi".into()),
            compressed: None,
            encrypted: true,
        };
        assert!(msg.device_id.is_none());
        assert!(msg.timestamp.is_none());
        assert!(msg.version.is_none());
        assert!(msg.content_type.is_none());
        assert!(msg.encrypted);
        assert!(matches!(&msg.content, InboundContent::Body(s) if s == "hi"));
    }

    #[test]
    fn outbound_message_fields() {
        let msg = OutboundMessage {
            device_name: "MacBook".into(),
            device_id: "uuid-1".into(),
            content_type: "text".into(),
            payload: OutboundPayload::Body("hello".into()),
            encrypted: false,
            timestamp: 1711065600000,
            version: 1,
        };
        assert_eq!(msg.device_name, "MacBook");
        assert_eq!(msg.version, 1);
        assert_eq!(msg.content_type, "text");
        assert!(matches!(&msg.payload, OutboundPayload::Body(s) if s == "hello"));
    }

    #[test]
    fn compression_new_variants_exist_and_are_eq() {
        assert_eq!(Compression::Jpeg, Compression::Jpeg);
        assert_eq!(Compression::WebP, Compression::WebP);
        assert_eq!(Compression::Heic, Compression::Heic);
        assert_ne!(Compression::Jpeg, Compression::Png);
    }
}
