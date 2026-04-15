//! Run with: cargo test --manifest-path src-tauri/Cargo.toml --test ntfy_integration -- --ignored
//! Requires: docker run -d -p 8080:80 binwiederhier/ntfy serve --base-url=http://localhost:8080

use clipshift_desktop_lib::{
    backend::{ntfy::NtfyBackend, SyncBackend},
    types::{InboundContent, OutboundMessage, OutboundPayload},
};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{sleep, Duration};

const HOST: &str = "http://127.0.0.1:8080";

fn unique_topic() -> String {
    format!(
        "clipshift-test-{}",
        &uuid::Uuid::new_v4().to_string().replace('-', "")[..8]
    )
}

fn test_payload(message: &str) -> OutboundMessage {
    OutboundMessage {
        device_name: "Test Device".into(),
        device_id: "test-uuid".into(),
        content_type: "text".into(),
        payload: OutboundPayload::Body(message.into()),
        encrypted: false,
        timestamp: 1711065600000,
        version: 1,
    }
}

#[tokio::test]
#[ignore]
async fn publish_returns_nonempty_message_id() {
    let topic = unique_topic();
    let backend = NtfyBackend::new(HOST.into(), topic.clone(), None);
    let id = backend
        .publish(&test_payload(r#"{"version":1}"#))
        .await
        .unwrap();
    assert!(!id.is_empty());
}

#[tokio::test]
#[ignore]
async fn subscribe_receives_published_message() {
    let topic = unique_topic(); // single topic for both publish and subscribe
    let subscriber = NtfyBackend::new(HOST.into(), topic.clone(), None);
    let publisher = NtfyBackend::new(HOST.into(), topic.clone(), None);

    let (msg_tx, mut msg_rx) = mpsc::channel(10);
    tokio::spawn(async move {
        let (connected_tx, _connected_rx) = oneshot::channel();
        let _ = subscriber.subscribe(msg_tx, connected_tx).await;
    });
    sleep(Duration::from_millis(500)).await; // wait for SSE connection

    publisher
        .publish(&test_payload("hello-from-test"))
        .await
        .unwrap();

    let event = tokio::time::timeout(Duration::from_secs(5), msg_rx.recv())
        .await
        .expect("timed out")
        .expect("channel closed");
    assert_eq!(event.device_name, "Test Device");
    assert!(
        matches!(&event.content, InboundContent::Body(s) if s == "hello-from-test"),
        "expected Body(\"hello-from-test\"), got {:?}",
        event.content
    );
    assert!(!event.encrypted);
}
