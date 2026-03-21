use rand::distributions::Alphanumeric;
use rand::Rng;

/// Validate ntfy topic: [a-zA-Z0-9_-], 1–64 chars.
/// Empty string returns Ok (callers that want to clear the topic bypass validation).
pub fn validate_topic(topic: &str) -> Result<(), String> {
    if topic.is_empty() { return Ok(()); } // empty = no topic configured (allowed)
    if topic.len() > 64 { return Err("Topic must be 64 characters or fewer".into()); }
    if !topic.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err("Topic may only contain letters, numbers, hyphens, and underscores".into());
    }
    Ok(())
}

/// Generate clipshift-<16 alphanumeric chars>
pub fn generate_topic() -> String {
    let suffix: String = rand::thread_rng().sample_iter(&Alphanumeric).take(16).map(char::from).collect();
    format!("clipshift-{}", suffix)
}

/// Temporary stub — full AppState defined in Task 16.
pub struct AppState {
    pub paused: tokio::sync::Mutex<bool>,
    pub tray: std::sync::Arc<crate::tray::TrayHandle>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_topics_pass() {
        assert!(validate_topic("clipshift-abc123").is_ok());
        assert!(validate_topic("my_topic").is_ok());
        assert!(validate_topic("a").is_ok());
        assert!(validate_topic(&"x".repeat(64)).is_ok());
    }

    #[test]
    fn empty_topic_passes() {
        // Empty = "no topic configured" — valid to save
        assert!(validate_topic("").is_ok());
    }

    #[test]
    fn too_long_topic_fails() {
        assert!(validate_topic(&"x".repeat(65)).is_err());
    }

    #[test]
    fn invalid_chars_fail() {
        assert!(validate_topic("my topic").is_err()); // space
        assert!(validate_topic("my/topic").is_err()); // slash
    }

    #[test]
    fn generated_topic_valid_and_prefixed() {
        for _ in 0..10 {
            let t = generate_topic();
            assert!(validate_topic(&t).is_ok());
            assert!(t.starts_with("clipshift-"));
            assert_eq!(t.len(), 26); // 10 + 16
        }
    }
}
