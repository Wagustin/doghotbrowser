//! Applies rest-machine decisions to Chromium and its tabs.
use doghot_rest::{RestEffect, RestInput, RestMachine};
use std::sync::atomic::{AtomicU64, Ordering};

pub mod proposals;

static LAST_AGENT_MS: AtomicU64 = AtomicU64::new(0);
static LAST_HUMAN_MS: AtomicU64 = AtomicU64::new(0);

pub fn record_agent_activity() {
    LAST_AGENT_MS.store(unix_ms(), Ordering::Relaxed);
}

pub fn record_human_activity() {
    LAST_HUMAN_MS.store(unix_ms(), Ordering::Relaxed);
}

pub fn unix_now_ms() -> u64 {
    unix_ms()
}

pub fn activity() -> (u64, u64) {
    (
        LAST_AGENT_MS.load(Ordering::Relaxed),
        LAST_HUMAN_MS.load(Ordering::Relaxed),
    )
}

fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u64::MAX as u128) as u64
}

pub trait CdpDiscard {
    type Error;
    async fn freeze(&mut self, target_id: &str) -> Result<(), Self::Error>;
    async fn discard(&mut self, target_id: &str) -> Result<(), Self::Error>;
    async fn proposal(&mut self, proposal: doghot_rest::Proposal) -> Result<(), Self::Error>;
}

#[derive(Debug)]
pub enum ApplyError<E> {
    Cdp(E),
    Signal {
        pid: i32,
        signal: i32,
        source: std::io::Error,
    },
}

impl<E: std::fmt::Debug> std::fmt::Display for ApplyError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cdp(error) => write!(f, "CDP rest effect failed: {error:?}"),
            Self::Signal {
                pid,
                signal,
                source,
            } => write!(f, "signal {signal} failed for process {pid}: {source}"),
        }
    }
}

impl<E: std::fmt::Debug> std::error::Error for ApplyError<E> {}

pub struct RestController {
    machine: RestMachine,
    chromium_pid: i32,
}

impl RestController {
    pub fn new(machine: RestMachine, chromium_pid: i32) -> Self {
        Self {
            machine,
            chromium_pid,
        }
    }

    pub fn set_pid(&mut self, pid: i32) {
        self.chromium_pid = pid;
    }

    pub async fn tick_with_pause<C: CdpDiscard>(
        &mut self,
        now_ms: u64,
        input: &RestInput,
        cdp: &mut C,
        allow_sigstop: bool,
    ) -> Result<bool, ApplyError<C::Error>> {
        let effects = self.machine.tick(now_ms, input);
        let mut wants_pause = false;
        for effect in effects {
            match effect {
                RestEffect::Freeze(target) => cdp.freeze(&target).await.map_err(ApplyError::Cdp)?,
                RestEffect::Discard(target) => {
                    cdp.discard(&target).await.map_err(ApplyError::Cdp)?
                }
                RestEffect::Propose(proposal) => {
                    cdp.proposal(proposal).await.map_err(ApplyError::Cdp)?
                }
                RestEffect::PauseBrowser => {
                    wants_pause = true;
                    if allow_sigstop {
                        signal_tree(self.chromium_pid, libc::SIGSTOP).map_err(|source| {
                            ApplyError::Signal {
                                pid: self.chromium_pid,
                                signal: libc::SIGSTOP,
                                source,
                            }
                        })?;
                    }
                }
                RestEffect::ResumeBrowser => {
                    if allow_sigstop {
                        signal_tree(self.chromium_pid, libc::SIGCONT).map_err(|source| {
                            ApplyError::Signal {
                                pid: self.chromium_pid,
                                signal: libc::SIGCONT,
                                source,
                            }
                        })?;
                    }
                }
            }
        }
        Ok(wants_pause)
    }

    #[cfg(test)]
    pub async fn tick<C: CdpDiscard>(
        &mut self,
        now_ms: u64,
        input: &RestInput,
        cdp: &mut C,
    ) -> Result<(), ApplyError<C::Error>> {
        self.tick_with_pause(now_ms, input, cdp, true)
            .await
            .map(|_| ())
    }
}

fn signal_tree(root: i32, signal_number: i32) -> std::io::Result<()> {
    let mut pids = vec![root];
    let mut index = 0;
    while index < pids.len() {
        let children = std::fs::read_to_string(format!(
            "/proc/{}/task/{}/children",
            pids[index], pids[index]
        ))
        .unwrap_or_default();
        pids.extend(
            children
                .split_whitespace()
                .filter_map(|pid| pid.parse::<i32>().ok()),
        );
        index += 1;
    }
    for pid in pids.into_iter().rev() {
        // SAFETY: kill only receives a PID read from this process tree and a fixed signal.
        if unsafe { libc::kill(pid, signal_number) } != 0
            && std::path::Path::new(&format!("/proc/{pid}")).exists()
        {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

pub fn resume_tree(root: i32) -> std::io::Result<()> {
    signal_tree(root, libc::SIGCONT)
}

#[cfg(test)]
#[path = "rest/tests.rs"]
mod adapter_tests;
