use crate::{
    backend::SyncBackend,
    types::{InboundMessage, SyncStatus},
};
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{sleep, Duration};
use tokio_util::sync::CancellationToken;

/// Spawn SseTask and return its AbortHandle for forced reconnect.
///
/// Uses `tauri::async_runtime::spawn` instead of `tokio::spawn` so this is safe
/// to call from a synchronous context (e.g. the Tauri setup callback on the main
/// thread) where no Tokio executor context is active.
pub fn spawn(
    backend: Arc<dyn SyncBackend>,
    msg_tx: mpsc::Sender<InboundMessage>,
    status_tx: watch::Sender<SyncStatus>,
    shutdown: CancellationToken,
) -> tokio::task::AbortHandle {
    tauri::async_runtime::spawn(run(backend, msg_tx, status_tx, shutdown))
        .inner()
        .abort_handle()
}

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
        let (connected_tx, mut connected_rx) = oneshot::channel::<()>();
        let _ = status_tx.send(SyncStatus::Connecting);

        let subscribe_fut = backend.subscribe(msg_tx.clone(), connected_tx);
        tokio::pin!(subscribe_fut);

        // Drive subscribe and the connected signal concurrently.
        // Once connected_rx fires (backend got 200), emit Connected and disable the arm.
        // If connected_tx is dropped without sending (empty topic, connect error),
        // connected_rx resolves with Err — only send Connected on Ok.
        let mut signaled = false;
        let result = loop {
            tokio::select! {
                _ = shutdown.cancelled() => return,
                res = &mut connected_rx, if !signaled => {
                    signaled = true;
                    if res.is_ok() {
                        let _ = status_tx.send(SyncStatus::Connected);
                    }
                }
                result = &mut subscribe_fut => break result,
            }
        };

        match result {
            Ok(events_received) => {
                log::info!(
                    "SSE stream ended ({} events), reconnecting in {:?}",
                    events_received,
                    backoff
                );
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
            _ = shutdown.cancelled() => return,
            _ = sleep(backoff) => {}
        }
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
}

