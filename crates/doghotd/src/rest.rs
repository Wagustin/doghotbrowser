//! Applies rest-machine decisions to Chromium and its tabs.
//!
//! Integration points for MCP and the RFB proxy: call [`record_agent_activity`]
//! after each accepted MCP action, and [`record_human_activity`] for each
//! human RFB input event. Both timestamps use milliseconds since the Unix epoch.
//! The rest runtime should sample [`activity`] when constructing `RestInput`.
use doghot_rest::{RestEffect, RestInput, RestMachine};

pub mod proposals;
use std::sync::atomic::{AtomicU64, Ordering};

static LAST_AGENT_MS: AtomicU64 = AtomicU64::new(0);
static LAST_HUMAN_MS: AtomicU64 = AtomicU64::new(0);

pub fn record_agent_activity() {
    LAST_AGENT_MS.store(unix_ms(), Ordering::Relaxed);
}

pub fn record_human_activity() {
    LAST_HUMAN_MS.store(unix_ms(), Ordering::Relaxed);
}

pub fn record_human_activity_at(now: u64) {
    LAST_HUMAN_MS.store(now, Ordering::Relaxed);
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

#[cfg(test)]
mod activity_tests {
    use super::*;

    #[test]
    fn activity_recorders_update_independent_timestamps() {
        let before = activity();
        record_agent_activity();
        let agent = activity();
        record_human_activity();
        let both = activity();
        assert!(agent.0 >= before.0);
        assert_eq!(agent.1, before.1);
        assert!(both.1 >= agent.1);
        assert!(both.0 >= agent.0);
    }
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
    fn freeze(&mut self, tab: u32) -> Result<(), Self::Error>;
    fn discard(&mut self, tab: u32) -> Result<(), Self::Error>;
    fn proposal(&mut self, proposal: doghot_rest::Proposal) -> Result<(), Self::Error>;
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
            } => {
                write!(f, "signal {signal} failed for process {pid}: {source}")
            }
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

    pub fn tick<C: CdpDiscard>(
        &mut self,
        now_ms: u64,
        input: &RestInput,
        cdp: &mut C,
    ) -> Result<(), ApplyError<C::Error>> {
        let effects = self.machine.tick(now_ms, input);
        apply_effects(effects, cdp, self.chromium_pid)
    }
}

fn apply_effects<C: CdpDiscard>(
    effects: Vec<RestEffect>,
    cdp: &mut C,
    pid: i32,
) -> Result<(), ApplyError<C::Error>> {
    for effect in effects {
        match effect {
            RestEffect::Freeze(tab) => cdp.freeze(tab).map_err(ApplyError::Cdp)?,
            RestEffect::Discard(tab) => cdp.discard(tab).map_err(ApplyError::Cdp)?,
            RestEffect::Propose(proposal) => cdp.proposal(proposal).map_err(ApplyError::Cdp)?,
            RestEffect::PauseBrowser => {
                signal_tree(pid, "STOP", 19).map_err(|source| ApplyError::Signal {
                    pid,
                    signal: 19,
                    source,
                })?
            }
            RestEffect::ResumeBrowser => {
                signal_tree(pid, "CONT", 18).map_err(|source| ApplyError::Signal {
                    pid,
                    signal: 18,
                    source,
                })?
            }
        }
    }
    Ok(())
}

fn signal_tree(root: i32, signal: &str, signal_number: i32) -> std::io::Result<()> {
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
    let _ = signal;
    Ok(())
}

pub fn resume_tree(root: i32) -> std::io::Result<()> {
    signal_tree(root, "CONT", libc::SIGCONT)
}

pub fn pause_tree(root: i32) -> std::io::Result<()> {
    signal_tree(root, "STOP", libc::SIGSTOP)
}

#[cfg(test)]
#[path = "rest/tests.rs"]
mod adapter_tests;
