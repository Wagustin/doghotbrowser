use std::{
    sync::atomic::{AtomicU8, Ordering},
    time::Duration,
};
use tokio::sync::Notify;

const AWAKE: u8 = 0;
const HIBERNATED: u8 = 1;
const WAKING: u8 = 2;

pub struct HibernateCtrl {
    state: AtomicU8,
    deep_mode: String,
    wake_notify: Notify,
    ready_notify: Notify,
}

impl HibernateCtrl {
    pub fn new(deep_mode: String) -> Self {
        let mode = if deep_mode.eq_ignore_ascii_case("pause") {
            "pause"
        } else {
            "hibernate"
        };
        Self {
            state: AtomicU8::new(AWAKE),
            deep_mode: mode.to_owned(),
            wake_notify: Notify::new(),
            ready_notify: Notify::new(),
        }
    }

    pub fn deep_mode(&self) -> &str {
        &self.deep_mode
    }

    pub fn is_hibernated(&self) -> bool {
        self.state.load(Ordering::Acquire) == HIBERNATED
    }

    pub fn is_sleeping(&self) -> bool {
        self.state.load(Ordering::Acquire) != AWAKE
    }

    pub fn begin_hibernate(&self) -> bool {
        self.state
            .compare_exchange(AWAKE, HIBERNATED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    pub fn request_wake(&self) -> bool {
        let transitioned = self
            .state
            .compare_exchange(HIBERNATED, WAKING, Ordering::AcqRel, Ordering::Acquire)
            .is_ok();
        if transitioned {
            self.wake_notify.notify_waiters();
        }
        transitioned
    }

    pub fn mark_awake(&self) {
        self.state.store(AWAKE, Ordering::Release);
        self.ready_notify.notify_waiters();
    }

    pub async fn wait_for_wake(&self) {
        loop {
            let notified = self.wake_notify.notified();
            if self.state.load(Ordering::Acquire) == WAKING {
                return;
            }
            notified.await;
        }
    }

    pub async fn wait_until_awake(&self, timeout: Duration) -> Result<(), String> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = self.ready_notify.notified();
            if self.state.load(Ordering::Acquire) == AWAKE {
                return Ok(());
            }
            self.request_wake();
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err("timed out waiting for Chromium to wake from hibernation".into());
            }
            tokio::time::timeout(remaining, notified)
                .await
                .map_err(|_| {
                    "timed out waiting for Chromium to wake from hibernation".to_owned()
                })?;
        }
    }
}
