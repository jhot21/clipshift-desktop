use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("config error: {0}")]
    Config(String),
    #[error("crypto error: {0}")]
    Crypto(#[from] CryptoError),
    #[error("backend error: {0}")]
    Backend(String),
    #[error("keychain error: {0}")]
    Keychain(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("unknown version byte: {0}")]
    UnknownVersion(u8),
    #[error("decryption failed")]
    DecryptionFailed,
    #[error("encryption failed")]
    EncryptionFailed,
    #[error("invalid base64: {0}")]
    Base64(#[from] base64::DecodeError),
    #[error("key derivation failed")]
    KdfFailed,
    #[error("ciphertext too short")]
    TooShort,
}

impl From<AppError> for String {
    fn from(e: AppError) -> Self {
        e.to_string()
    }
}
