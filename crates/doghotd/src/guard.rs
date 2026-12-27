//! NOCA-inspired runtime guards: Anti-SSRF network policy, audit log, and approvals.
use std::path::Path;

pub mod approval;
pub mod audit;
pub mod handoff;
pub mod net;
pub mod passkey;
pub(crate) mod permit;
pub mod scrub;

pub struct Guard {
    pub net: net::NetPolicy,
    pub audit: audit::AuditLog,
    pub approvals: approval::ApprovalGate,
    pub scrub: scrub::SecretScrubber,
    pub viewer: handoff::Gate,
}

impl Guard {
    pub fn from_env(state_dir: &Path) -> Self {
        Self {
            net: net::NetPolicy::from_env(),
            audit: audit::AuditLog::new(state_dir.join("audit.jsonl")),
            approvals: approval::ApprovalGate::from_env(),
            scrub: scrub::SecretScrubber::default(),
            viewer: handoff::Gate::from_env(state_dir),
        }
    }
}
