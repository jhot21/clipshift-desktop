use crate::types::Compression;

/// Module-internal parsed event — carries attachment URL separately so the
/// subscribe loop can download bytes before constructing InboundMessage.
#[derive(Debug)]
pub(crate) struct ParsedEvent {
    pub(crate) id: String,
    pub(crate) device_name: String,
    pub(crate) device_id: Option<String>,
    pub(crate) timestamp: Option<i64>,
    pub(crate) version: Option<u8>,
    pub(crate) content_type: Option<String>,
    /// Message body text. None when an attachment is present (body is ntfy placeholder text).
    pub(crate) body: Option<String>,
    /// ntfy attachment URL to download. None for body-only messages.
    pub(crate) attachment_url: Option<String>,
    pub(crate) compressed: Option<Compression>,
    pub(crate) encrypted: bool,
}

/// Parses a raw JSON stream into ParsedEvent values.
/// Handles line-buffering and produces parsed events with all metadata tags.
pub(crate) struct JsonStreamParser {
    buffer: String,
}

impl JsonStreamParser {
    pub(crate) fn new() -> Self {
        Self {
            buffer: String::new(),
        }
    }

    pub(crate) fn push(&mut self, chunk: &[u8]) -> Vec<ParsedEvent> {
        let text = match std::str::from_utf8(chunk) {
            Ok(t) => t,
            Err(_) => return vec![],
        };
        self.buffer.push_str(text);
        let mut events = Vec::new();
        while let Some(newline_pos) = self.buffer.find('\n') {
            let line = self.buffer[..newline_pos]
                .trim_end_matches('\r')
                .to_string();
            self.buffer.drain(..=newline_pos);
            if let Some(event) = parse_line(&line) {
                events.push(event);
            }
        }
        events
    }
}

impl Default for JsonStreamParser {
    fn default() -> Self {
        Self::new()
    }
}

fn parse_line(line: &str) -> Option<ParsedEvent> {
    let json: serde_json::Value = serde_json::from_str(line).ok()?;
    let event_type = json["event"].as_str().unwrap_or("");
    if event_type != "message" {
        log::debug!("Skipping non-message event type: {:?}", event_type);
        return None;
    }
    let id = json["id"].as_str().map(String::from)?;
    let device_name = match json["title"].as_str() {
        Some(t) => t.to_string(),
        None => {
            log::debug!("Skipping message id={} (no title)", id);
            return None;
        }
    };

    // Attachment detection: if present, attachment is the authoritative content source.
    // The message body is ntfy placeholder text and should be ignored.
    let attachment_url = json["attachment"]["url"].as_str().map(String::from);
    let has_attachment = attachment_url.is_some();

    // For body-only messages, skip if the message field is empty.
    let body = if has_attachment {
        None // body is ntfy placeholder — ignored
    } else {
        match json["message"].as_str().filter(|s| !s.is_empty()) {
            Some(m) => Some(m.to_string()),
            None => {
                log::debug!("Skipping message id={} (empty message, no attachment)", id);
                return None;
            }
        }
    };

    let tags: Vec<String> = json["tags"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();

    let mut device_id: Option<String> = None;
    let mut timestamp: Option<i64> = None;
    let mut version: Option<u8> = None;
    let mut content_type: Option<String> = None;
    let mut encrypted = false;
    let mut compressed: Option<Compression> = None;

    for tag in &tags {
        if tag == "encrypted" {
            encrypted = true;
        } else if let Some(v) = tag.strip_prefix("did:") {
            device_id = Some(v.to_string());
        } else if let Some(v) = tag.strip_prefix("ts:") {
            timestamp = v.parse::<i64>().ok();
        } else if let Some(v) = tag.strip_prefix("v:") {
            version = v.parse::<u8>().ok();
        } else if let Some(v) = tag.strip_prefix("type:") {
            content_type = Some(v.to_string());
        } else if let Some(v) = tag.strip_prefix("compression:") {
            compressed = match v {
                "gzip" => Some(Compression::Gzip),
                "png" => Some(Compression::Png),
                "jpeg" => Some(Compression::Jpeg),
                "webp" => Some(Compression::WebP),
                "heic" => Some(Compression::Heic),
                other => {
                    log::debug!("Unknown compression algorithm: {}", other);
                    None
                }
            };
        }
    }

    log::debug!(
        "Parsed inbound: id={} encrypted={} device_id={:?} has_attachment={} compressed={:?}",
        id,
        encrypted,
        device_id,
        has_attachment,
        compressed
    );

    Some(ParsedEvent {
        id,
        device_name,
        device_id,
        timestamp,
        version,
        content_type,
        body,
        attachment_url,
        compressed,
        encrypted,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a complete ntfy JSON line with all tags.
    fn full_json_line(
        id: &str,
        title: &str,
        message: &str,
        device_id: &str,
        timestamp: i64,
        version: u8,
        content_type: &str,
        encrypted: bool,
    ) -> Vec<u8> {
        let mut tags = vec![
            format!("v:{}", version),
            format!("did:{}", device_id),
            format!("type:{}", content_type),
            format!("ts:{}", timestamp),
        ];
        if encrypted {
            tags.push("encrypted".into());
        }
        let line = serde_json::json!({
            "id": id, "event": "message", "topic": "test",
            "title": title, "message": message, "tags": tags
        });
        format!("{}\n", line).into_bytes()
    }

    /// Minimal line with no tags.
    fn minimal_json_line(id: &str, title: &str, message: &str) -> Vec<u8> {
        let line = serde_json::json!({
            "id": id, "event": "message", "topic": "test",
            "title": title, "message": message, "tags": []
        });
        format!("{}\n", line).into_bytes()
    }

    fn attachment_json_line(
        id: &str,
        title: &str,
        attachment_url: &str,
        compressed: bool,
    ) -> Vec<u8> {
        let mut tags = vec![
            "v:1".to_string(),
            "did:uuid".to_string(),
            "type:text".to_string(),
            "ts:0".to_string(),
        ];
        if compressed {
            tags.push("compression:gzip".into());
        }
        let line = serde_json::json!({
            "id": id, "event": "message", "topic": "test",
            "title": title,
            "message": "clipshift",
            "tags": tags,
            "attachment": {
                "name": "clipshift.txt",
                "url": attachment_url,
                "size": 100,
                "expires": 9_999_999
            }
        });
        format!("{}\n", line).into_bytes()
    }

    #[test]
    fn parses_plain_message_with_all_tags() {
        let mut p = JsonStreamParser::new();
        let bytes = full_json_line(
            "abc",
            "MacBook",
            "hello world",
            "550e8400-e29b-41d4-a716-446655440000",
            1711065600000,
            1,
            "text",
            false,
        );
        let mut events = p.push(&bytes);
        assert_eq!(events.len(), 1);
        let e = events.remove(0);
        assert_eq!(e.id, "abc");
        assert_eq!(e.device_name, "MacBook");
        assert_eq!(e.body.as_deref(), Some("hello world"));
        assert!(e.attachment_url.is_none());
        assert!(!e.encrypted);
        assert_eq!(
            e.device_id.as_deref(),
            Some("550e8400-e29b-41d4-a716-446655440000")
        );
        assert_eq!(e.timestamp, Some(1711065600000));
        assert_eq!(e.version, Some(1));
        assert_eq!(e.content_type.as_deref(), Some("text"));
        assert!(e.compressed.is_none());
    }

    #[test]
    fn parses_encrypted_message() {
        let mut p = JsonStreamParser::new();
        let bytes = full_json_line(
            "xyz",
            "PC",
            "dGVzdA==",
            "uuid-2",
            1711065600001,
            1,
            "text",
            true,
        );
        let mut events = p.push(&bytes);
        assert_eq!(events.len(), 1);
        let e = events.remove(0);
        assert_eq!(e.body.as_deref(), Some("dGVzdA=="));
        assert!(e.encrypted);
        assert_eq!(e.device_id.as_deref(), Some("uuid-2"));
    }

    #[test]
    fn did_tag_extracts_device_id() {
        let mut p = JsonStreamParser::new();
        let bytes = full_json_line("id1", "Dev", "hi", "my-device-uuid", 0, 1, "text", false);
        let e = p.push(&bytes).remove(0);
        assert_eq!(e.device_id.as_deref(), Some("my-device-uuid"));
    }

    #[test]
    fn ts_tag_extracts_timestamp() {
        let mut p = JsonStreamParser::new();
        let bytes = full_json_line("id1", "Dev", "hi", "uuid", 9876543210, 1, "text", false);
        let e = p.push(&bytes).remove(0);
        assert_eq!(e.timestamp, Some(9876543210));
    }

    #[test]
    fn v_tag_extracts_version() {
        let mut p = JsonStreamParser::new();
        let bytes = full_json_line("id1", "Dev", "hi", "uuid", 0, 1, "text", false);
        let e = p.push(&bytes).remove(0);
        assert_eq!(e.version, Some(1));
    }

    #[test]
    fn type_tag_extracts_content_type() {
        let mut p = JsonStreamParser::new();
        let bytes = full_json_line("id1", "Dev", "hi", "uuid", 0, 1, "text", false);
        let e = p.push(&bytes).remove(0);
        assert_eq!(e.content_type.as_deref(), Some("text"));
    }

    #[test]
    fn encrypted_tag_sets_encrypted_flag() {
        let mut p = JsonStreamParser::new();
        let bytes = full_json_line("id1", "Dev", "blob", "uuid", 0, 1, "text", true);
        let e = p.push(&bytes).remove(0);
        assert!(e.encrypted);
    }

    #[test]
    fn missing_tags_produces_none_fields() {
        let mut p = JsonStreamParser::new();
        let bytes = minimal_json_line("id1", "Dev", "hello");
        let e = p.push(&bytes).remove(0);
        assert!(e.device_id.is_none());
        assert!(e.timestamp.is_none());
        assert!(e.version.is_none());
        assert!(e.content_type.is_none());
        assert!(!e.encrypted);
        assert!(e.compressed.is_none());
    }

    #[test]
    fn missing_id_skipped() {
        let mut p = JsonStreamParser::new();
        let line = serde_json::json!({
            "event": "message", "topic": "test",
            "title": "Dev", "message": "hi", "tags": []
        });
        let bytes = format!("{}\n", line).into_bytes();
        assert!(p.push(&bytes).is_empty());
    }

    #[test]
    fn missing_title_skipped() {
        let mut p = JsonStreamParser::new();
        let line = serde_json::json!({
            "id": "id1", "event": "message", "topic": "test",
            "message": "hi", "tags": []
        });
        let bytes = format!("{}\n", line).into_bytes();
        assert!(p.push(&bytes).is_empty());
    }

    #[test]
    fn empty_message_without_attachment_skipped() {
        let mut p = JsonStreamParser::new();
        let bytes = minimal_json_line("id1", "Dev", "");
        assert!(p.push(&bytes).is_empty());
    }

    #[test]
    fn keepalive_skipped() {
        let mut p = JsonStreamParser::new();
        let line = br#"{"id":"k1","event":"keepalive","topic":"test"}"#;
        let bytes = format!("{}\n", std::str::from_utf8(line).unwrap()).into_bytes();
        assert!(p.push(&bytes).is_empty());
    }

    #[test]
    fn incomplete_line_buffered_until_newline() {
        let mut p = JsonStreamParser::new();
        let full = full_json_line("abc", "MacBook", "hello", "uuid", 0, 1, "text", false);
        let (a, b) = full.split_at(full.len() / 2);
        assert!(p.push(a).is_empty());
        let events = p.push(b);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].body.as_deref(), Some("hello"));
    }

    fn png_attachment_json_line(id: &str, title: &str, attachment_url: &str) -> Vec<u8> {
        let tags = vec![
            "v:1".to_string(),
            "did:uuid".to_string(),
            "type:image".to_string(),
            "ts:0".to_string(),
            "compression:png".to_string(),
        ];
        let line = serde_json::json!({
            "id": id, "event": "message", "topic": "test",
            "title": title,
            "message": "clipshift",
            "tags": tags,
            "attachment": {
                "name": "clipshift.png",
                "url": attachment_url,
                "size": 12345,
                "expires": 9_999_999
            }
        });
        format!("{}\n", line).into_bytes()
    }

    #[test]
    fn attachment_message_extracts_url_and_compression() {
        let mut p = JsonStreamParser::new();
        let bytes = attachment_json_line("id1", "MacBook", "https://ntfy.sh/file/abc.txt", true);
        let events = p.push(&bytes);
        assert_eq!(events.len(), 1);
        let e = &events[0];
        assert_eq!(e.id, "id1");
        assert_eq!(e.device_name, "MacBook");
        assert_eq!(
            e.attachment_url.as_deref(),
            Some("https://ntfy.sh/file/abc.txt")
        );
        assert!(e.body.is_none());
        assert!(matches!(e.compressed, Some(Compression::Gzip)));
        assert!(!e.encrypted);
    }

    #[test]
    fn attachment_message_extracts_png_compression() {
        let mut p = JsonStreamParser::new();
        let bytes =
            png_attachment_json_line("id2", "MacBook", "https://ntfy.sh/file/clipshift.png");
        let events = p.push(&bytes);
        assert_eq!(events.len(), 1);
        let e = &events[0];
        assert_eq!(e.id, "id2");
        assert_eq!(e.device_name, "MacBook");
        assert_eq!(
            e.attachment_url.as_deref(),
            Some("https://ntfy.sh/file/clipshift.png")
        );
        assert!(e.body.is_none());
        assert!(matches!(e.compressed, Some(Compression::Png)));
        assert_eq!(e.content_type.as_deref(), Some("image"));
        assert!(!e.encrypted);
    }

    #[test]
    fn attachment_with_empty_message_body_not_skipped() {
        let mut p = JsonStreamParser::new();
        let line = serde_json::json!({
            "id": "id1", "event": "message", "topic": "test",
            "title": "Dev", "message": "",
            "tags": [],
            "attachment": {
                "name": "clipshift.txt",
                "url": "https://ntfy.sh/file/empty.txt",
                "size": 10,
                "expires": 9_999_999
            }
        });
        let bytes = format!("{}\n", line).into_bytes();
        let events = p.push(&bytes);
        assert_eq!(
            events.len(),
            1,
            "attachment message must not be skipped even with empty body"
        );
        assert!(events[0].attachment_url.is_some());
    }

    #[test]
    fn unknown_compression_tag_is_ignored() {
        let mut p = JsonStreamParser::new();
        // Build a message with an unknown compression tag
        let line = serde_json::json!({
            "id": "id1", "event": "message", "topic": "test",
            "title": "Dev",
            "message": "clipshift",
            "tags": ["v:1", "did:uuid", "type:text", "ts:0", "compression:lz4"],
            "attachment": {
                "name": "clipshift.txt",
                "url": "https://example.com/f",
                "size": 10,
                "expires": 9_999_999
            }
        });
        let bytes = format!("{}\n", line).into_bytes();
        let events = p.push(&bytes);
        assert_eq!(
            events.len(),
            1,
            "message with unknown compression tag must not be skipped"
        );
        assert!(
            events[0].compressed.is_none(),
            "unknown compression tag must produce None"
        );
    }

    #[test]
    fn no_compression_tag_means_none() {
        let mut p = JsonStreamParser::new();
        let bytes = attachment_json_line("id1", "Dev", "https://example.com/f", false);
        let events = p.push(&bytes);
        assert_eq!(events.len(), 1);
        assert!(events[0].compressed.is_none());
    }

    fn image_attachment_json_line(
        id: &str,
        title: &str,
        url: &str,
        compression_tag: &str,
    ) -> Vec<u8> {
        let tags = vec![
            "v:1".to_string(),
            "did:uuid".to_string(),
            "type:image".to_string(),
            "ts:0".to_string(),
            format!("compression:{}", compression_tag),
        ];
        let line = serde_json::json!({
            "id": id, "event": "message", "topic": "test",
            "title": title,
            "message": "clipshift",
            "tags": tags,
            "attachment": {
                "name": "clipshift.jpg",
                "url": url,
                "size": 12345,
                "expires": 9_999_999
            }
        });
        format!("{}\n", line).into_bytes()
    }

    #[test]
    fn parses_compression_jpeg_tag() {
        let mut p = JsonStreamParser::new();
        let bytes = image_attachment_json_line("id1", "Pixel", "https://ntfy.sh/f/img.jpg", "jpeg");
        let events = p.push(&bytes);
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0].compressed, Some(Compression::Jpeg)));
    }

    #[test]
    fn parses_compression_webp_tag() {
        let mut p = JsonStreamParser::new();
        let bytes =
            image_attachment_json_line("id2", "Pixel", "https://ntfy.sh/f/img.webp", "webp");
        let events = p.push(&bytes);
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0].compressed, Some(Compression::WebP)));
    }

    #[test]
    fn parses_compression_heic_tag() {
        let mut p = JsonStreamParser::new();
        let bytes =
            image_attachment_json_line("id3", "Pixel", "https://ntfy.sh/f/img.heic", "heic");
        let events = p.push(&bytes);
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0].compressed, Some(Compression::Heic)));
    }
}
