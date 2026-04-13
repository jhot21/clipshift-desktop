use crate::error::AppError;
use flate2::{read::GzDecoder, write::GzEncoder, Compression as GzCompression};
use std::io::{Read, Write};

/// Compress bytes using gzip (default speed/ratio balance).
pub fn compress(bytes: &[u8]) -> Result<Vec<u8>, AppError> {
    let mut encoder = GzEncoder::new(Vec::new(), GzCompression::default());
    encoder.write_all(bytes).map_err(AppError::Io)?;
    encoder.finish().map_err(AppError::Io)
}

/// Decompress gzip-compressed bytes.
pub fn decompress(bytes: &[u8]) -> Result<Vec<u8>, AppError> {
    let mut decoder = GzDecoder::new(bytes);
    let mut out = Vec::new();
    decoder.read_to_end(&mut out).map_err(AppError::Io)?;
    Ok(out)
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
        let result = decompress(b"not gzip data");
        assert!(result.is_err());
    }
}
