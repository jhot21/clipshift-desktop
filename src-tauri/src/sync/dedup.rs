use crate::bounded_set::BoundedSet;

pub struct DedupGuard {
    sent_ids: BoundedSet<String>,
}

impl DedupGuard {
    pub fn new() -> Self {
        Self { sent_ids: BoundedSet::new(64) }
    }

    /// True if this message originated from our own device (skip it).
    /// Primary: ntfy message ID is in our sent set.
    /// Fallback: envelope device_id matches ours (handles SSE echo arriving before POST response).
    /// The fallback is load-bearing — do not remove it.
    pub fn is_own_message(&self, ntfy_id: &str, envelope_device_id: &str, our_device_id: &str) -> bool {
        self.sent_ids.contains(&ntfy_id.to_string())
            || envelope_device_id == our_device_id
    }

    pub fn record_sent(&mut self, id: String) {
        self.sent_ids.insert(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_message_is_not_own() {
        let guard = DedupGuard::new();
        assert!(!guard.is_own_message("id-123", "other-uuid", "my-uuid"));
    }

    #[test]
    fn primary_check_matches_sent_id() {
        let mut guard = DedupGuard::new();
        guard.record_sent("id-123".to_string());
        assert!(guard.is_own_message("id-123", "other-uuid", "my-uuid"));
    }

    #[test]
    fn fallback_check_matches_device_id() {
        let guard = DedupGuard::new();
        assert!(guard.is_own_message("id-unknown", "my-uuid", "my-uuid"));
    }

    #[test]
    fn different_device_different_id_not_own() {
        let mut guard = DedupGuard::new();
        guard.record_sent("id-mine".to_string());
        assert!(!guard.is_own_message("id-theirs", "their-uuid", "my-uuid"));
    }
}
