use crate::types::InboundMessage;

/// Parses a raw JSON stream into InboundMessage values.
/// Handles line-buffering and produces parsed messages with all metadata tags.
pub struct JsonStreamParser {
    buffer: String,
}

impl JsonStreamParser {
    pub fn new() -> Self {
        Self {
            buffer: String::new(),
        }
    }

    pub fn push(&mut self, chunk: &[u8]) -> Vec<InboundMessage> {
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

fn parse_line(line: &str) -> Option<InboundMessage> {
    let json: serde_json::Value = serde_json::from_str(line).ok()?;
    let event_type = json["event"].as_str().unwrap_or("message");
    if event_type != "message" {
        log::debug!("Skipping {} event", event_type);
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
    let content = match json["message"].as_str().filter(|s| !s.is_empty()) {
        Some(m) => m.to_string(),
        None => {
            log::debug!("Skipping message id={} (empty message)", id);
            return None;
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
        }
    }

    log::debug!(
        "Parsed inbound: id={} encrypted={} device_id={:?} content_len={}",
        id,
        encrypted,
        device_id,
        content.len()
    );

    Some(InboundMessage {
        id,
        device_name,
        device_id,
        timestamp,
        version,
        content_type,
        content,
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
        assert_eq!(e.content, "hello world");
        assert!(!e.encrypted);
        assert_eq!(
            e.device_id.as_deref(),
            Some("550e8400-e29b-41d4-a716-446655440000")
        );
        assert_eq!(e.timestamp, Some(1711065600000));
        assert_eq!(e.version, Some(1));
        assert_eq!(e.content_type.as_deref(), Some("text"));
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
        assert_eq!(e.content, "dGVzdA==");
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
    fn empty_message_skipped() {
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
        assert_eq!(events[0].content, "hello");
    }
}
