use async_trait::async_trait;
use tokio::sync::mpsc;
use crate::error::AppError;
use crate::types::{InboundMessage, OutboundMessage};

/// `subscribe()` makes a SINGLE connection attempt and streams events until disconnected.
/// Returns the number of events successfully delivered.
/// Reconnection logic lives in SseTask, not here.
#[async_trait]
pub trait SyncBackend: Send + Sync {
    async fn publish(&self, msg: &OutboundMessage) -> Result<String, AppError>;
    async fn subscribe(&self, tx: mpsc::Sender<InboundMessage>) -> Result<usize, AppError>;
    fn name(&self) -> &'static str;
}

pub mod ntfy;
