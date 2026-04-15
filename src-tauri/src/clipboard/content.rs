use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClipboardContent {
    Text {
        data: String,
    },
    /// Raw RGBA pixel data read from the OS clipboard.
    /// `rgba` is row-major, top-to-bottom, 4 bytes per pixel (R G B A).
    Image {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
}

impl ClipboardContent {
    pub fn byte_len(&self) -> usize {
        match self {
            Self::Text { data } => data.len(),
            Self::Image { rgba, .. } => rgba.len(),
        }
    }

    pub fn ntfy_tag(&self) -> &'static str {
        match self {
            Self::Text { .. } => "text",
            Self::Image { .. } => "image",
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
        let c = ClipboardContent::Text { data: "é".into() };
        assert_eq!(c.byte_len(), 2);
    }

    #[test]
    fn text_ntfy_tag() {
        let c = ClipboardContent::Text { data: "x".into() };
        assert_eq!(c.ntfy_tag(), "text");
    }

    #[test]
    fn image_byte_len() {
        // 2x2 RGBA = 16 bytes
        let c = ClipboardContent::Image {
            width: 2,
            height: 2,
            rgba: vec![0u8; 16],
        };
        assert_eq!(c.byte_len(), 16);
    }

    #[test]
    fn image_ntfy_tag() {
        let c = ClipboardContent::Image {
            width: 1,
            height: 1,
            rgba: vec![0u8; 4],
        };
        assert_eq!(c.ntfy_tag(), "image");
    }

    #[test]
    fn text_serde_round_trip() {
        let original = ClipboardContent::Text {
            data: "test".into(),
        };
        let json = serde_json::to_string(&original).unwrap();
        let decoded: ClipboardContent = serde_json::from_str(&json).unwrap();
        assert!(matches!(decoded, ClipboardContent::Text { data } if data == "test"));
    }
}
