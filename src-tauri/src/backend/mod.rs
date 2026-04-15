use crate::error::AppError;
use crate::types::{InboundMessage, OutboundMessage};
use async_trait::async_trait;
use tokio::sync::{mpsc, oneshot};

/// `subscribe()` makes a SINGLE connection attempt and streams events until disconnected.
/// Returns the number of events successfully delivered.
/// Reconnection logic lives in SseTask, not here.
///
/// `connected_tx`: fire this as soon as the HTTP response headers confirm a live stream
/// (i.e. after a successful 200 response). Drop it without sending on early errors or
/// empty-topic short-circuits.
#[async_trait]
pub trait SyncBackend: Send + Sync {
    async fn publish(&self, msg: &OutboundMessage) -> Result<String, AppError>;
    async fn subscribe(
        &self,
        tx: mpsc::Sender<InboundMessage>,
        connected_tx: oneshot::Sender<()>,
    ) -> Result<usize, AppError>;
    fn name(&self) -> &'static str;
}

pub mod ntfy;
