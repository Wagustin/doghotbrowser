use std::collections::BTreeMap;

#[derive(Debug)]
pub struct Error;

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("rest machine error")
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestConfig {
    pub light_after_ms: u64,
    pub deep_after_ms: u64,
    pub proposal_ttl_ms: u64,
    pub heavy_bg_mb: u64,
    pub heavy_bg_for_ms: u64,
    pub kill_tab_mb: u64,
}

impl Default for RestConfig {
    fn default() -> Self {
        Self {
            light_after_ms: 5 * 60_000,
            deep_after_ms: 45 * 60_000,
            proposal_ttl_ms: 60 * 60_000,
            heavy_bg_mb: 300,
            heavy_bg_for_ms: 10 * 60_000,
            kill_tab_mb: 700,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabInfo {
    pub id: u32,
    pub target_id: String,
    pub active: bool,
    pub pinned: bool,
    pub has_session: bool,
    pub audible: bool,
    pub dirty_form: bool,
    pub downloading: bool,
    pub human_control: bool,
    pub used_by_agent_ms: Option<u64>,
    pub memory_mb: u64,
    pub background_since_ms: Option<u64>,
}

impl TabInfo {
    fn key(&self) -> String {
        if self.target_id.is_empty() {
            self.id.to_string()
        } else {
            self.target_id.clone()
        }
    }

    fn protected(&self, now_ms: u64) -> bool {
        self.active
            || self.pinned
            || self.has_session
            || self.audible
            || self.dirty_form
            || self.downloading
            || self.human_control
            || self
                .used_by_agent_ms
                .is_some_and(|at| now_ms.saturating_sub(at) < 30 * 60_000)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub id: String,
    pub tab: u32,
    pub target_id: String,
    pub expires_at_ms: u64,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestEffect {
    Freeze(String),
    Discard(String),
    Propose(Proposal),
    PauseBrowser,
    ResumeBrowser,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RestInput {
    pub last_agent_ms: u64,
    pub last_human_ms: u64,
    pub tabs: Vec<TabInfo>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RestState {
    #[default]
    Active,
    Light,
    Deep,
}

pub struct RestMachine {
    cfg: RestConfig,
    state: RestState,
    proposals: BTreeMap<String, Proposal>,
}

impl RestMachine {
    pub fn new(cfg: RestConfig) -> Self {
        Self {
            cfg,
            state: RestState::Active,
            proposals: BTreeMap::new(),
        }
    }

    pub fn state(&self) -> RestState {
        self.state
    }

    pub fn tick(&mut self, now_ms: u64, input: &RestInput) -> Vec<RestEffect> {
        let idle = now_ms.saturating_sub(input.last_agent_ms.max(input.last_human_ms));
        let next = if idle >= self.cfg.deep_after_ms {
            RestState::Deep
        } else if idle >= self.cfg.light_after_ms {
            RestState::Light
        } else {
            RestState::Active
        };
        let mut effects = Vec::new();
        let pause_after_tab_effects = self.state != RestState::Deep && next == RestState::Deep;
        if let (RestState::Deep, RestState::Active | RestState::Light) = (self.state, next) {
            effects.push(RestEffect::ResumeBrowser);
        }
        self.state = next;
        for tab in &input.tabs {
            let key = tab.key();
            let heavy = tab.memory_mb > self.cfg.heavy_bg_mb
                && !tab.protected(now_ms)
                && tab
                    .background_since_ms
                    .is_some_and(|at| now_ms.saturating_sub(at) >= self.cfg.heavy_bg_for_ms);
            if heavy && !tab.human_control {
                effects.push(RestEffect::Discard(key.clone()));
                self.proposals.remove(&key);
                continue;
            }
            if tab.memory_mb > self.cfg.kill_tab_mb {
                // The tab in use is never dropped, however heavy.
                if !tab.human_control && !tab.active && !tab.pinned {
                    effects.push(RestEffect::Discard(key.clone()));
                    self.proposals.remove(&key);
                }
                continue;
            }
            if self.state == RestState::Light && !tab.protected(now_ms) {
                effects.push(RestEffect::Freeze(key.clone()));
            }
            if self.state == RestState::Deep && !tab.protected(now_ms) {
                if !self.proposals.contains_key(&key) {
                    let proposal = Proposal {
                        id: format!("p{}-{}", tab.id, now_ms),
                        tab: tab.id,
                        target_id: key.clone(),
                        expires_at_ms: now_ms.saturating_add(self.cfg.proposal_ttl_ms),
                        reason: "deep_rest".into(),
                    };
                    self.proposals.insert(key.clone(), proposal.clone());
                    effects.push(RestEffect::Propose(proposal));
                } else if let Some(proposal) = self.proposals.get(&key) {
                    if now_ms >= proposal.expires_at_ms {
                        effects.push(RestEffect::Discard(key.clone()));
                        self.proposals.remove(&key);
                    }
                }
            }
        }
        self.proposals
            .retain(|key, _| input.tabs.iter().any(|item| item.key() == *key));
        if pause_after_tab_effects {
            effects.push(RestEffect::PauseBrowser);
        }
        effects
    }
}

#[cfg(test)]
mod tests;
