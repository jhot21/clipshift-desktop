use crate::error::CryptoError;
use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    Key, XChaCha20Poly1305, XNonce,
};
use rand::RngCore;
use unicode_normalization::UnicodeNormalization;

const VERSION: u8 = 1;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const HEADER_LEN: usize = 1 + SALT_LEN + NONCE_LEN; // 41

/// Encrypt plaintext bytes. Returns raw binary (version byte + salt + nonce + ciphertext).
pub fn encrypt_raw(plaintext: &[u8], passphrase: &str) -> Result<Vec<u8>, CryptoError> {
    log::debug!("encrypt_raw called: input_len={}", plaintext.len());
    let pass_bytes = nfkc_utf8(passphrase);
    let mut salt = [0u8; SALT_LEN];
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rand::thread_rng().fill_bytes(&mut salt);
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    let key = derive_key(&pass_bytes, &salt)?;
    let cipher = XChaCha20Poly1305::new(&key);
    let nonce = XNonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, plaintext)
        .map_err(|_| CryptoError::EncryptionFailed)?;
    let mut out = Vec::with_capacity(HEADER_LEN + ciphertext.len());
    out.push(VERSION);
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Encrypt plaintext bytes. Returns base64-encoded blob (wraps encrypt_raw).
pub fn encrypt(plaintext: &[u8], passphrase: &str) -> Result<String, CryptoError> {
    log::debug!("encrypt called: input_len={}", plaintext.len());
    Ok(BASE64.encode(encrypt_raw(plaintext, passphrase)?))
}

/// Decrypt raw binary blob (version byte + salt + nonce + ciphertext). Returns plaintext bytes.
pub fn decrypt_raw(raw: &[u8], passphrase: &str) -> Result<Vec<u8>, CryptoError> {
    log::debug!("decrypt_raw called: input_len={}", raw.len());
    if raw.len() < HEADER_LEN + 1 {
        return Err(CryptoError::TooShort);
    }
    let version = raw[0];
    if version != VERSION {
        return Err(CryptoError::UnknownVersion(version));
    }
    let salt = &raw[1..17];
    let nonce_bytes = &raw[17..41];
    let ciphertext = &raw[41..];
    let pass_bytes = nfkc_utf8(passphrase);
    let key = derive_key(&pass_bytes, salt)?;
    let cipher = XChaCha20Poly1305::new(&key);
    let nonce = XNonce::from_slice(nonce_bytes);
    cipher
        .decrypt(nonce, ciphertext)
        .map_err(|_| CryptoError::DecryptionFailed)
}

/// Decrypt base64-encoded blob. Returns plaintext bytes (wraps decrypt_raw).
pub fn decrypt(encoded: &str, passphrase: &str) -> Result<Vec<u8>, CryptoError> {
    log::debug!("decrypt called: input_len={}", encoded.len());
    let raw = BASE64.decode(encoded)?;
    decrypt_raw(&raw, passphrase)
}

fn nfkc_utf8(s: &str) -> Vec<u8> {
    s.nfkc().collect::<String>().into_bytes()
}

fn derive_key(pass_bytes: &[u8], salt: &[u8]) -> Result<Key, CryptoError> {
    let params = Params::new(65536, 3, 1, Some(32)).map_err(|_| CryptoError::KdfFailed)?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key_bytes = [0u8; 32];
    argon2
        .hash_password_into(pass_bytes, salt, &mut key_bytes)
        .map_err(|_| CryptoError::KdfFailed)?;
    Ok(Key::from(key_bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let plaintext = b"hello clipboard";
        let pass = "correct horse battery staple";
        let enc = encrypt(plaintext, pass).unwrap();
        let dec = decrypt(&enc, pass).unwrap();
        assert_eq!(dec, plaintext);
    }

    #[test]
    fn wrong_passphrase_fails() {
        let enc = encrypt(b"secret", "right").unwrap();
        assert!(matches!(
            decrypt(&enc, "wrong"),
            Err(CryptoError::DecryptionFailed)
        ));
    }

    #[test]
    fn unknown_version_returns_error() {
        let enc = encrypt(b"data", "pass").unwrap();
        let mut raw = BASE64.decode(&enc).unwrap();
        raw[0] = 99;
        let bad = BASE64.encode(&raw);
        assert!(matches!(
            decrypt(&bad, "pass"),
            Err(CryptoError::UnknownVersion(99))
        ));
    }

    #[test]
    fn nfkc_normalization_cross_platform() {
        let composed = "caf\u{00e9}"; // é as single codepoint
        let decomposed = "cafe\u{0301}"; // e + combining accent
        let enc = encrypt(b"test", composed).unwrap();
        let dec = decrypt(&enc, decomposed).unwrap();
        assert_eq!(dec, b"test");
    }

    #[test]
    fn each_encrypt_unique_ciphertext() {
        let e1 = encrypt(b"same", "pass").unwrap();
        let e2 = encrypt(b"same", "pass").unwrap();
        assert_ne!(e1, e2);
    }

    #[test]
    fn encrypt_raw_decrypt_raw_round_trip() {
        let plaintext = b"raw bytes round trip";
        let pass = "test passphrase";
        let raw = encrypt_raw(plaintext, pass).unwrap();
        let dec = decrypt_raw(&raw, pass).unwrap();
        assert_eq!(dec, plaintext);
    }

    #[test]
    fn encrypt_raw_produces_binary_not_base64() {
        let plaintext = b"test";
        let pass = "pass";
        let raw = encrypt_raw(plaintext, pass).unwrap();
        // raw bytes should NOT be valid UTF-8 base64 text
        // The header starts with VERSION byte (1), not an ASCII character range
        assert_eq!(raw[0], VERSION);
    }

    #[test]
    fn encrypt_wraps_encrypt_raw() {
        let plaintext = b"wrap test";
        let pass = "wrap pass";
        let b64 = encrypt(plaintext, pass).unwrap();
        let raw = encrypt_raw(plaintext, pass).unwrap();
        // b64 should be a base64 encoding of something the same length as raw
        let decoded = BASE64.decode(&b64).unwrap();
        assert_eq!(decoded.len(), raw.len());
    }

    #[test]
    fn decrypt_raw_wrong_passphrase_fails() {
        let raw = encrypt_raw(b"secret", "right").unwrap();
        assert!(matches!(
            decrypt_raw(&raw, "wrong"),
            Err(CryptoError::DecryptionFailed)
        ));
    }
}
