use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub struct SecretScrubber(Arc<Mutex<Vec<String>>>);

const HIDDEN: &str = "[stored secret hidden by doghot]";

impl SecretScrubber {
    pub fn register(&self, secret: &str) {
        // Very short values would redact ordinary words all over the page.
        if secret.chars().count() < 4 {
            return;
        }
        // Most outputs are JSON, where quotes and backslashes are escaped.
        let quoted = serde_json::to_string(secret).unwrap_or_default();
        let escaped = quoted.get(1..quoted.len().saturating_sub(1)).unwrap_or("");
        if let Ok(mut secrets) = self.0.lock() {
            for value in [secret, escaped] {
                if !value.is_empty() && !secrets.iter().any(|known| known == value) {
                    secrets.push(value.to_owned());
                }
            }
        }
    }

    pub fn scrub(&self, text: &str) -> String {
        let Ok(secrets) = self.0.lock() else {
            return HIDDEN.into();
        };
        secrets
            .iter()
            .fold(text.to_owned(), |out, secret| out.replace(secret, HIDDEN))
    }
}

#[cfg(test)]
mod tests {
    use super::SecretScrubber;

    #[test]
    fn covers_json_escaping_and_skips_tiny_values() {
        let scrubber = SecretScrubber::default();
        scrubber.register("pa\"ss\\word");
        scrubber.register("ab");
        assert_eq!(
            scrubber.scrub("x pa\\\"ss\\\\word ab"),
            "x [stored secret hidden by doghot] ab"
        );
    }

    #[test]
    fn removes_registered_secret_from_text() {
        let scrubber = SecretScrubber::default();
        scrubber.register("s3cr3t");
        assert!(!scrubber.scrub("page says s3cr3t").contains("s3cr3t"));
    }
}
