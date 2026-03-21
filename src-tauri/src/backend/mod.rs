use async_trait::async_trait;
use tokio::sync::mpsc;
use crate::error::AppError;
use crate::types::{MsgEvent, NtfyPublishPayload};

/// `subscribe()` makes a SINGLE connection attempt and streams events until disconnected.
/// It returns the number of events successfully delivered.
/// Reconnection logic lives in SseTask, not here.
///
/// NOTE: The spec defines `subscribe` as returning `Result<()>`. This plan deliberately
/// changes the return type to `Result<usize, AppError>` (event count) to enable SseTask
/// to distinguish healthy disconnects (reset backoff) from immediate failures (keep backoff).
#[async_trait]
pub trait SyncBackend: Send + Sync {
    async fn publish(&self, payload: &NtfyPublishPayload) -> Result<String, AppError>;
    async fn subscribe(&self, tx: mpsc::Sender<MsgEvent>) -> Result<usize, AppError>;
    fn name(&self) -> &'static str;
}

pub mod ntfy;
