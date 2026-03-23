use std::sync::Arc;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use tokio::time::{sleep, Duration};

struct BatcherState {
    count: usize,
    last_sender: Option<String>,
    timer: Option<JoinHandle<()>>,
}

pub struct NotificationBatcher {
    state: Arc<Mutex<BatcherState>>,
    window: Duration,
    emit_fn: Arc<dyn Fn(String) + Send + Sync>,
}

impl NotificationBatcher {
    pub fn new(window: Duration, emit_fn: impl Fn(String) + Send + Sync + 'static) -> Self {
        Self {
            state: Arc::new(Mutex::new(BatcherState {
                count: 0,
                last_sender: None,
                timer: None,
            })),
            window,
            emit_fn: Arc::new(emit_fn),
        }
    }

    pub async fn feed(&self, sender_name: String) {
        let mut state = self.state.lock().await;
        state.count += 1;
        state.last_sender = Some(sender_name);
        if let Some(h) = state.timer.take() {
            h.abort();
        }

        let state_clone = Arc::clone(&self.state);
        let emit = Arc::clone(&self.emit_fn);
        let window = self.window;
        let handle = tokio::spawn(async move {
            sleep(window).await;
            let mut s = state_clone.lock().await;
            let msg = if s.count == 1 {
                format!(
                    "Clipboard received from {}",
                    s.last_sender.as_deref().unwrap_or("unknown")
                )
            } else {
                format!("{} clipboard items received", s.count)
            };
            s.count = 0;
            s.last_sender = None;
            s.timer = None;
            drop(s);
            emit(msg);
        });
        state.timer = Some(handle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    #[tokio::test]
    async fn single_arrival_emits_sender_name() {
        let msgs: Arc<StdMutex<Vec<String>>> = Arc::new(StdMutex::new(vec![]));
        let m = Arc::clone(&msgs);
        let b = NotificationBatcher::new(Duration::from_millis(50), move |msg| {
            m.lock().unwrap().push(msg)
        });
        b.feed("MacBook".into()).await;
        sleep(Duration::from_millis(100)).await;
        let msgs = msgs.lock().unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0], "Clipboard received from MacBook");
    }

    #[tokio::test]
    async fn multiple_arrivals_collapse() {
        let msgs: Arc<StdMutex<Vec<String>>> = Arc::new(StdMutex::new(vec![]));
        let m = Arc::clone(&msgs);
        let b = NotificationBatcher::new(Duration::from_millis(100), move |msg| {
            m.lock().unwrap().push(msg)
        });
        b.feed("Mac".into()).await;
        b.feed("Win".into()).await;
        b.feed("Lin".into()).await;
        sleep(Duration::from_millis(200)).await;
        let msgs = msgs.lock().unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0], "3 clipboard items received");
    }

    #[tokio::test]
    async fn debounce_resets_on_each_arrival() {
        let msgs: Arc<StdMutex<Vec<String>>> = Arc::new(StdMutex::new(vec![]));
        let m = Arc::clone(&msgs);
        let b = NotificationBatcher::new(Duration::from_millis(100), move |msg| {
            m.lock().unwrap().push(msg)
        });
        b.feed("A".into()).await;
        sleep(Duration::from_millis(80)).await;
        b.feed("B".into()).await; // resets timer
        sleep(Duration::from_millis(80)).await;
        assert_eq!(
            msgs.lock().unwrap().len(),
            0,
            "timer should not have fired yet"
        );
    }
}
