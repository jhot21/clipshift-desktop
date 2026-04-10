use crate::error::AppError;

/// Compress bytes using zstd (level 0 = default speed/ratio balance).
pub fn compress(bytes: &[u8]) -> Result<Vec<u8>, AppError> {
    zstd::encode_all(bytes, 0).map_err(AppError::Io)
}

/// Decompress zstd-compressed bytes.
pub fn decompress(bytes: &[u8]) -> Result<Vec<u8>, AppError> {
    zstd::decode_all(bytes).map_err(AppError::Io)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_text() {
        let input = b"hello clipboard world";
        let compressed = compress(input).unwrap();
        let decompressed = decompress(&compressed).unwrap();
        assert_eq!(decompressed, input);
    }

    #[test]
    fn compression_reduces_size_on_compressible_input() {
        let input = "x".repeat(10_000);
        let compressed = compress(input.as_bytes()).unwrap();
        assert!(
            compressed.len() < input.len(),
            "expected compressed ({}) < original ({})",
            compressed.len(),
            input.len()
        );
    }

    #[test]
    fn decompress_corrupt_input_returns_err() {
        let result = decompress(b"not zstd data");
        assert!(result.is_err());
    }
}
