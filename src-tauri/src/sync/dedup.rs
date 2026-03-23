use crate::bounded_set::BoundedSet;

pub struct DedupGuard {
    sent_ids: BoundedSet<String>,
}

impl DedupGuard {
    pub fn new() -> Self {
        Self {
            sent_ids: BoundedSet::new(64),
        }
    }

    /// True if this message originated from our own device (skip it).
    /// Priority order:
    /// 1. device_id present and matches → most reliable (UUID match)
    /// 2. ntfy message ID in our sent cache → catches SSE echo race condition
    /// 3. device_name matches → fallback when sender omits device_id tag
    pub fn is_own_message(
        &self,
        msg_id: &str,
        device_id: Option<&str>,
        device_name: &str,
        our_device_id: &str,
        our_device_name: &str,
    ) -> bool {
        if let Some(did) = device_id {
            return did == our_device_id;
        }
        if self.sent_ids.contains(&msg_id.to_string()) {
            return true;
        }
        device_name == our_device_name
    }

    pub fn record_sent(&mut self, id: String) {
        self.sent_ids.insert(id);
    }
}

impl Default for DedupGuard {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard_with_sent(ids: &[&str]) -> DedupGuard {
        let mut g = DedupGuard::new();
        for id in ids {
            g.record_sent(id.to_string());
        }
        g
    }

    // Priority 1: device_id match → own
    #[test]
    fn device_id_match_is_own() {
        let g = DedupGuard::new();
        assert!(g.is_own_message("id-x", Some("my-uuid"), "Other", "my-uuid", "MacBook"));
    }

    // Priority 1: device_id present but different → not own (even if name matches)
    #[test]
    fn device_id_mismatch_not_own_even_if_name_matches() {
        let g = DedupGuard::new();
        assert!(!g.is_own_message("id-x", Some("their-uuid"), "MacBook", "my-uuid", "MacBook"));
    }

    // Priority 2: sent_ids cache hit → own (when device_id absent)
    #[test]
    fn sent_id_cache_hit_is_own() {
        let g = guard_with_sent(&["id-123"]);
        assert!(g.is_own_message("id-123", None, "Other", "my-uuid", "MacBook"));
    }

    // Priority 2: sent_ids cache hit also works when device_id is absent
    #[test]
    fn sent_id_cache_hit_with_no_device_id_tag() {
        let g = guard_with_sent(&["id-456"]);
        assert!(g.is_own_message("id-456", None, "SomeName", "my-uuid", "MacBook"));
    }

    // Priority 3: device_name fallback (only when device_id absent)
    #[test]
    fn device_name_fallback_when_no_device_id() {
        let g = DedupGuard::new();
        assert!(g.is_own_message("id-unknown", None, "MacBook", "my-uuid", "MacBook"));
    }

    // Priority 3: device_name fallback NOT triggered when device_id IS present and mismatches
    #[test]
    fn device_name_fallback_skipped_when_device_id_present() {
        let g = DedupGuard::new();
        // device_id present and different → not own, even though name matches
        assert!(!g.is_own_message("id-x", Some("their-uuid"), "MacBook", "my-uuid", "MacBook"));
    }

    // Nothing matches → not own
    #[test]
    fn no_match_is_not_own() {
        let g = guard_with_sent(&["id-mine"]);
        assert!(!g.is_own_message(
            "id-theirs",
            Some("their-uuid"),
            "TheirDevice",
            "my-uuid",
            "MacBook"
        ));
    }

    // Race condition: echo arrives before POST response (sent_ids empty, but device_id present)
    #[test]
    fn race_condition_caught_by_device_id() {
        let g = DedupGuard::new(); // sent_ids empty
        assert!(g.is_own_message("id-new", Some("my-uuid"), "MacBook", "my-uuid", "MacBook"));
    }
}
