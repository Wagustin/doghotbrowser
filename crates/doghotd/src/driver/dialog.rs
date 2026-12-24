//! The JavaScript dialog (alert, confirm, prompt, beforeunload) that is open
//! now. It blocks the page renderer, so captures hang until it is answered.
use std::sync::Mutex;

#[derive(Clone, Debug)]
pub(crate) struct OpenDialog {
    pub(super) session: String,
    pub(super) kind: String,
    pub(super) message: String,
}

impl OpenDialog {
    pub(crate) fn note(&self) -> String {
        format!(
            "JavaScript dialog open: {} {:?}. Use dialog to accept or dismiss it.",
            self.kind, self.message
        )
    }
}

static OPEN: Mutex<Option<OpenDialog>> = Mutex::new(None);

pub(super) fn record(dialog: Option<OpenDialog>) {
    *OPEN.lock().unwrap_or_else(|e| e.into_inner()) = dialog;
}

/// The dialog open on this session, if one was recorded. An empty session
/// matches any session, for events that arrive without one.
pub(crate) fn open(session: &str) -> Option<OpenDialog> {
    OPEN.lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .filter(|open| open.session.is_empty() || open.session == session)
        .cloned()
}
