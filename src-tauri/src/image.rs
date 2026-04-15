/// Encode raw RGBA bytes to a PNG-formatted byte buffer.
/// `rgba` must be exactly `width * height * 4` bytes (row-major, top-to-bottom).
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, crate::error::AppError> {
    let mut buf = Vec::new();
    let mut encoder = png::Encoder::new(&mut buf, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|e| crate::error::AppError::Backend(format!("PNG encode header: {}", e)))?;
    writer
        .write_image_data(rgba)
        .map_err(|e| crate::error::AppError::Backend(format!("PNG encode data: {}", e)))?;
    drop(writer);
    Ok(buf)
}

/// Decode a PNG byte buffer back to raw RGBA bytes.
/// Returns `(width, height, rgba_bytes)`.
pub fn decode_png(png_bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), crate::error::AppError> {
    let decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    let mut reader = decoder
        .read_info()
        .map_err(|e| crate::error::AppError::Backend(format!("PNG decode info: {}", e)))?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let frame_info = reader
        .next_frame(&mut buf)
        .map_err(|e| crate::error::AppError::Backend(format!("PNG decode frame: {}", e)))?;
    buf.truncate(frame_info.buffer_size());
    Ok((frame_info.width, frame_info.height, buf))
}

pub fn hash_rgba(rgba: &[u8]) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    rgba.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_decode_round_trip() {
        // 2x2 RGBA: red, green, blue, yellow
        let rgba = vec![
            255, 0, 0, 255,   // red
            0, 255, 0, 255,   // green
            0, 0, 255, 255,   // blue
            255, 255, 0, 255, // yellow
        ];
        let png = encode_png(2, 2, &rgba).unwrap();
        // PNG magic bytes
        assert_eq!(&png[0..8], &[137u8, 80, 78, 71, 13, 10, 26, 10]);
        let (w, h, decoded) = decode_png(&png).unwrap();
        assert_eq!(w, 2);
        assert_eq!(h, 2);
        assert_eq!(decoded, rgba);
    }

    #[test]
    fn encode_png_produces_nonempty_bytes() {
        let rgba = vec![0u8; 4]; // 1x1 transparent black
        let png = encode_png(1, 1, &rgba).unwrap();
        assert!(!png.is_empty());
    }

    #[test]
    fn decode_png_rejects_garbage() {
        let result = decode_png(b"not a png");
        assert!(result.is_err());
    }

    #[test]
    fn hash_rgba_is_deterministic() {
        let rgba = vec![1u8, 2, 3, 4, 5, 6, 7, 8];
        assert_eq!(hash_rgba(&rgba), hash_rgba(&rgba));
    }

    #[test]
    fn hash_rgba_differs_for_different_input() {
        let a = vec![1u8, 2, 3, 4];
        let b = vec![5u8, 6, 7, 8];
        assert_ne!(hash_rgba(&a), hash_rgba(&b));
    }
}
