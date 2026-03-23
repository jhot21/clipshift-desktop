use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClipboardContent {
    Text { data: String },
    // Future: Image, Html, Files
}

impl ClipboardContent {
    pub fn byte_len(&self) -> usize {
        match self {
            Self::Text { data } => data.len(),
        }
    }

    pub fn ntfy_tag(&self) -> &'static str {
        match self {
            Self::Text { .. } => "text",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_byte_len_ascii() {
        let c = ClipboardContent::Text {
            data: "hello".into(),
        };
        assert_eq!(c.byte_len(), 5);
    }

    #[test]
    fn text_byte_len_multibyte_unicode() {
        // "é" is 2 bytes in UTF-8 — byte_len counts bytes, not chars
        let c = ClipboardContent::Text { data: "é".into() };
        assert_eq!(c.byte_len(), 2);
    }

    #[test]
    fn text_ntfy_tag() {
        let c = ClipboardContent::Text { data: "x".into() };
        assert_eq!(c.ntfy_tag(), "text");
    }

    #[test]
    fn serde_round_trip() {
        let original = ClipboardContent::Text {
            data: "test".into(),
        };
        let json = serde_json::to_string(&original).unwrap();
        let decoded: ClipboardContent = serde_json::from_str(&json).unwrap();
        assert!(matches!(decoded, ClipboardContent::Text { data } if data == "test"));
    }
}
