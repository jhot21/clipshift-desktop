use std::io::Cursor;

/// Encode raw RGBA bytes to a PNG-formatted byte buffer.
///
/// `rgba` must be exactly `width * height * 4` bytes (row-major, top-to-bottom).
///
/// # Errors
/// Returns `AppError::Backend` if the pixel buffer length does not match
/// `width * height * 4`, or if PNG encoding fails.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, crate::error::AppError> {
    let img = image::RgbaImage::from_raw(width, height, rgba.to_vec()).ok_or_else(|| {
        crate::error::AppError::Backend(format!(
            "PNG encode: buffer size does not match {}x{}",
            width, height
        ))
    })?;
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| crate::error::AppError::Backend(format!("PNG encode: {}", e)))?;
    Ok(out.into_inner())
}

/// Decode a PNG byte buffer back to raw RGBA bytes.
/// Returns `(width, height, rgba_bytes)`.
/// Non-RGBA colour types are converted to RGBA8 automatically.
pub fn decode_png(png_bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), crate::error::AppError> {
    let img = image::load_from_memory_with_format(png_bytes, image::ImageFormat::Png)
        .map_err(|e| crate::error::AppError::Backend(format!("PNG decode: {}", e)))?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok((w, h, rgba.into_raw()))
}

/// Decode JPEG or WebP bytes to PNG.
/// Format is detected automatically from magic bytes.
pub fn transcode_to_png(bytes: &[u8]) -> Result<Vec<u8>, crate::error::AppError> {
    let img = image::load_from_memory(bytes)
        .map_err(|e| crate::error::AppError::Backend(format!("image decode: {}", e)))?;
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| crate::error::AppError::Backend(format!("PNG re-encode: {}", e)))?;
    Ok(out.into_inner())
}

/// Decode HEIC/HEIF bytes to PNG.
/// Requires the `libheif` system library (see README system dependencies).
pub fn decode_heic_to_png(bytes: &[u8]) -> Result<Vec<u8>, crate::error::AppError> {
    use libheif_rs::{ColorSpace, HeifContext, LibHeif, RgbChroma};

    let lib_heif = LibHeif::new();
    let ctx = HeifContext::read_from_bytes(bytes)
        .map_err(|e| crate::error::AppError::Backend(format!("HEIC read: {}", e)))?;
    let handle = ctx
        .primary_image_handle()
        .map_err(|e| crate::error::AppError::Backend(format!("HEIC primary handle: {}", e)))?;
    let width = handle.width();
    let height = handle.height();

    let image = lib_heif
        .decode(&handle, ColorSpace::Rgb(RgbChroma::Rgba), None)
        .map_err(|e| crate::error::AppError::Backend(format!("HEIC decode: {}", e)))?;

    let planes = image.planes();
    let plane = planes.interleaved.ok_or_else(|| {
        crate::error::AppError::Backend("HEIC decode: no interleaved plane".into())
    })?;

    // Strip stride padding: copy only the actual pixel bytes per row (width * 4).
    let row_bytes = width as usize * 4;
    let mut rgba = Vec::with_capacity(row_bytes * height as usize);
    for row in 0..height as usize {
        let start = row * plane.stride;
        let end = start + row_bytes;
        rgba.extend_from_slice(&plane.data[start..end]);
    }

    encode_png(width, height, &rgba)
}

/// Fast non-cryptographic hash of arbitrary bytes for clipboard echo prevention.
/// Uses `DefaultHasher` — stable within a process session only (not across restarts).
pub(crate) fn hash_bytes(data: &[u8]) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    data.hash(&mut hasher);
    hasher.finish()
}

/// Compute a fast, non-cryptographic u64 hash of raw RGBA bytes.
///
/// Suitable for clipboard echo-prevention deduplication within a single
/// process session. **Not** stable across process restarts or Rust versions;
/// do not persist or serialize this value.
pub(crate) fn hash_rgba(rgba: &[u8]) -> u64 {
    hash_bytes(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_decode_round_trip() {
        // 2x2 RGBA: red, green, blue, yellow
        let rgba = vec![
            255, 0, 0, 255, // red
            0, 255, 0, 255, // green
            0, 0, 255, 255, // blue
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
    fn encode_png_rejects_mismatched_buffer() {
        // 2x2 image requires 16 bytes (4 channels × 4 pixels), provide only 3
        let result = encode_png(2, 2, &[0u8; 3]);
        assert!(result.is_err());
    }

    #[test]
    fn decode_png_rejects_garbage() {
        let result = decode_png(b"not a png");
        assert!(result.is_err());
    }

    #[test]
    fn decode_png_accepts_non_rgba_color_type() {
        let img =
            image::RgbImage::from_raw(2, 2, vec![255u8, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0])
                .unwrap();
        let mut buf = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut buf, image::ImageFormat::Png)
            .unwrap();
        let result = decode_png(&buf.into_inner());
        assert!(
            result.is_ok(),
            "expected Ok for non-RGBA PNG, got {:?}",
            result
        );
        let (w, h, rgba) = result.unwrap();
        assert_eq!(w, 2);
        assert_eq!(h, 2);
        assert_eq!(rgba.len(), 16);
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

    #[test]
    fn transcode_jpeg_to_png_produces_valid_png() {
        let img =
            image::RgbImage::from_raw(2, 2, vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0])
                .unwrap();
        let mut jpeg_bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut jpeg_bytes, image::ImageFormat::Jpeg)
            .unwrap();

        let png = transcode_to_png(&jpeg_bytes.into_inner()).unwrap();
        assert_eq!(&png[0..8], &[137u8, 80, 78, 71, 13, 10, 26, 10]);
    }

    #[test]
    fn transcode_webp_to_png_produces_valid_png() {
        let img = image::RgbaImage::from_raw(
            2,
            2,
            vec![
                0, 255, 0, 255, 255, 0, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
            ],
        )
        .unwrap();
        let mut webp_bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut webp_bytes, image::ImageFormat::WebP)
            .unwrap();

        let png = transcode_to_png(&webp_bytes.into_inner()).unwrap();
        assert_eq!(&png[0..8], &[137u8, 80, 78, 71, 13, 10, 26, 10]);
    }

    #[test]
    fn transcode_to_png_rejects_garbage() {
        let result = transcode_to_png(b"not an image");
        assert!(result.is_err());
    }

    #[test]
    #[ignore = "requires a real HEIC file and libheif installed; run manually"]
    fn decode_heic_to_png_produces_valid_png() {
        let heic_bytes = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/test.heic"),
        )
        .expect("test.heic fixture not found");
        let png = decode_heic_to_png(&heic_bytes).unwrap();
        assert_eq!(&png[0..8], &[137u8, 80, 78, 71, 13, 10, 26, 10]);
    }
}
