//! Applies rest-machine decisions to Chromium and its tabs.
use doghot_rest::{RestEffect, RestInput, RestMachine};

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
        let status = std::process::Command::new("kill")
            .args([format!("-{signal}"), pid.to_string()])
            .status()?;
        if !status.success() && std::path::Path::new(&format!("/proc/{pid}")).exists() {
            return Err(std::io::Error::other(format!("kill returned {status}")));
        }
    }
    let _ = signal_number;
    Ok(())
}
