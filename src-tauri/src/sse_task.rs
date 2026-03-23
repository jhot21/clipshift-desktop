use crate::{
    backend::SyncBackend,
    types::{InboundMessage, SyncStatus},
};
use std::sync::Arc;
use tokio::sync::{mpsc, watch};
use tokio::time::{sleep, Duration};
use tokio_util::sync::CancellationToken;

const MIN_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(60);

pub async fn run(
    backend: Arc<dyn SyncBackend>,
    msg_tx: mpsc::Sender<InboundMessage>,
    status_tx: watch::Sender<SyncStatus>,
    shutdown: CancellationToken,
) {
    let mut backoff = MIN_BACKOFF;
    loop {
        // Optimistically signal Connected before each subscribe attempt.
        // If subscribe() returns Err immediately, Disconnected is sent right after.
        let _ = status_tx.send(SyncStatus::Connected);
        tokio::select! {
            _ = shutdown.cancelled() => break,
            result = backend.subscribe(msg_tx.clone()) => {
                match result {
                    Ok(events_received) => {
                        log::info!("SSE stream ended ({} events), reconnecting in {:?}", events_received, backoff);
                        // If we received at least one event, the connection was healthy — reset backoff
                        if events_received > 0 {
                            log::debug!("SSE backoff reset (healthy stream)");
                            backoff = MIN_BACKOFF;
                        }
                    }
                    Err(e) => {
                        log::warn!("SSE error: {}, reconnecting in {:?}", e, backoff);
                    }
                }
                let _ = status_tx.send(SyncStatus::Disconnected);
                log::debug!("SSE reconnecting in {:?}", backoff);
                tokio::select! {
                    _ = shutdown.cancelled() => break,
                    _ = sleep(backoff) => {}
                }
                backoff = (backoff * 2).min(MAX_BACKOFF);
            }
        }
    }
}

/// Spawn SseTask and return its AbortHandle for forced reconnect.
pub fn spawn(
    backend: Arc<dyn SyncBackend>,
    msg_tx: mpsc::Sender<InboundMessage>,
    status_tx: watch::Sender<SyncStatus>,
    shutdown: CancellationToken,
) -> tokio::task::AbortHandle {
    tokio::spawn(run(backend, msg_tx, status_tx, shutdown)).abort_handle()
}
