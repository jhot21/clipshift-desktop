use crate::types::MsgEvent;

/// Parses a raw SSE byte stream into MsgEvent values.
/// Accumulates lines between blank-line event boundaries.
pub struct SseParser {
    pending_id: Option<String>,
    pending_data: Option<String>,
}

impl SseParser {
    pub fn new() -> Self { Self { pending_id: None, pending_data: None } }

    pub fn push(&mut self, chunk: &[u8]) -> Vec<MsgEvent> {
        let text = match std::str::from_utf8(chunk) {
            Ok(t) => t,
            Err(_) => return vec![],
        };
        let mut events = Vec::new();
        for line in text.lines() {
            if let Some(event) = self.process_line(line.trim_end_matches('\r')) {
                events.push(event);
            }
        }
        events
    }

    fn process_line(&mut self, line: &str) -> Option<MsgEvent> {
        if line.is_empty() { return self.flush(); }
        if let Some(id) = line.strip_prefix("id:") {
            self.pending_id = Some(id.trim().to_string());
        } else if let Some(data) = line.strip_prefix("data:") {
            self.pending_data = Some(data.trim().to_string());
        }
        None
    }

    fn flush(&mut self) -> Option<MsgEvent> {
        let data = self.pending_data.take()?;
        let json: serde_json::Value = serde_json::from_str(&data).ok()?;
        // Skip non-message events (e.g. "open" keepalives)
        if json["event"].as_str().unwrap_or("message") != "message" {
            self.pending_id = None;
            return None;
        }
        // Prefer SSE-level id: field; fall back to id inside the JSON payload
        let id = self.pending_id.take()
            .or_else(|| json["id"].as_str().map(String::from))?;
        let title = json["title"].as_str()?.to_string();
        let raw_message = json["message"].as_str()?.to_string();
        let tags: Vec<String> = json["tags"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let encrypted = tags.iter().any(|t| t == "encrypted");
        log::debug!("SSE event parsed: id={} encrypted={} data_len={}", id, encrypted, raw_message.len());
        Some(MsgEvent { id, device_name: title, raw_message, encrypted })
    }
}

impl Default for SseParser {
    fn default() -> Self { Self::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sse_chunk(id: &str, title: &str, message: &str, encrypted: bool) -> Vec<u8> {
        let tags = if encrypted { vec!["text", "encrypted"] } else { vec!["text"] };
        let data = serde_json::json!({"title": title, "message": message, "tags": tags});
        format!("event: message\nid: {}\ndata: {}\n\n", id, data).into_bytes()
    }

    #[test]
    fn parses_plain_message() {
        let mut p = SseParser::new();
        let mut events = p.push(&sse_chunk("abc", "MacBook", r#"{"version":1}"#, false));
        assert_eq!(events.len(), 1);
        let event = events.remove(0);
        assert_eq!(event.id, "abc");
        assert_eq!(event.device_name, "MacBook");
        assert_eq!(event.raw_message, r#"{"version":1}"#);
        assert!(!event.encrypted);
    }

    #[test]
    fn parses_encrypted_message() {
        let mut p = SseParser::new();
        let mut events = p.push(&sse_chunk("xyz", "PC", "base64==", true));
        assert_eq!(events.len(), 1);
        let event = events.remove(0);
        assert!(event.encrypted);
        assert_eq!(event.raw_message, "base64==");
    }

    #[test]
    fn keepalive_returns_none() {
        let mut p = SseParser::new();
        assert!(p.push(b": keepalive\n\n").is_empty());
    }

    #[test]
    fn incomplete_event_returns_none_until_blank_line() {
        let mut p = SseParser::new();
        assert!(p.push(b"id: 1\n").is_empty());
        assert!(p.push(b"data: {}\n").is_empty());
    }
}
