//! The JavaScript dialog (alert, confirm, prompt, beforeunload) that is open
//! now. It blocks the page renderer, so captures hang until it is answered.
use std::sync::Mutex;

#[derive(Clone, Debug)]
pub(crate) struct OpenDialog {
    pub(super) session: String,
    pub(crate) kind: String,
    pub(crate) message: String,
}

impl OpenDialog {
    /// The kind of a native file chooser, which is no JavaScript dialog but
    /// blocks the page like one.
    pub(super) const CHOOSER: &'static str = "file chooser";

    pub(crate) fn is_chooser(&self) -> bool {
        self.kind == Self::CHOOSER
    }

    pub(crate) fn note(&self) -> String {
        if self.is_chooser() {
            return "a file chooser is open: use doghot.upload(target, path) on what opened it to \
                    attach a file, or doghot.dialog(false) to dismiss it"
                .into();
        }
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
