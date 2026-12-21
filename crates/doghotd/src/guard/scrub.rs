use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub struct SecretScrubber(Arc<Mutex<Vec<String>>>);

impl SecretScrubber {
    pub fn register(&self, secret: &str) {
        if secret.is_empty() {
            return;
        }
        if let Ok(mut secrets) = self.0.lock() {
            if !secrets.iter().any(|known| known == secret) {
                secrets.push(secret.to_owned());
            }
        }
    }

    pub fn scrub(&self, text: &str) -> String {
        let Ok(secrets) = self.0.lock() else {
            return "[redacted]".into();
        };
        secrets.iter().fold(text.to_owned(), |out, secret| {
            out.replace(secret, "[redacted]")
        })
    }
}

#[cfg(test)]
mod tests {
    use super::SecretScrubber;

    #[test]
    fn removes_registered_secret_from_text() {
        let scrubber = SecretScrubber::default();
        scrubber.register("s3cr3t");
        assert!(!scrubber.scrub("page says s3cr3t").contains("s3cr3t"));
    }
}
