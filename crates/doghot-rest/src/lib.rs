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
    fn protected(&self, now_ms: u64) -> bool {
        self.active || self.pinned || self.has_session || self.audible || self.dirty_form
            || self.downloading || self.human_control
            || self.used_by_agent_ms.is_some_and(|at| now_ms.saturating_sub(at) < 30 * 60_000)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub id: String,
    pub tab: u32,
    pub expires_at_ms: u64,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RestEffect {
    Freeze(u32),
    Discard(u32),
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
    proposals: BTreeMap<u32, Proposal>,
    heavy_since: BTreeMap<u32, u64>,
}

impl RestMachine {
    pub fn new(cfg: RestConfig) -> Self {
        Self { cfg, state: RestState::Active, proposals: BTreeMap::new(), heavy_since: BTreeMap::new() }
    }

    pub fn state(&self) -> RestState { self.state }

    pub fn tick(&mut self, now_ms: u64, input: &RestInput) -> Vec<RestEffect> {
        let idle_since = input.last_agent_ms.max(input.last_human_ms);
        let idle = now_ms.saturating_sub(idle_since);
        let next = if idle >= self.cfg.deep_after_ms { RestState::Deep }
            else if idle >= self.cfg.light_after_ms { RestState::Light } else { RestState::Active };
        let mut effects = Vec::new();
        if next != self.state {
            match (self.state, next) {
                (RestState::Deep, _) => effects.push(RestEffect::ResumeBrowser),
                (_, RestState::Deep) => effects.push(RestEffect::PauseBrowser),
                (_, RestState::Light) => {},
                _ => {},
            }
            self.state = next;
        }
        for tab in &input.tabs {
            let heavy = tab.memory_mb > self.cfg.heavy_bg_mb
                && tab.background_since_ms.is_some_and(|at| now_ms.saturating_sub(at) >= self.cfg.heavy_bg_for_ms);
            if heavy { self.heavy_since.entry(tab.id).or_insert(now_ms); } else { self.heavy_since.remove(&tab.id); }
            if tab.memory_mb > self.cfg.kill_tab_mb {
                if !tab.human_control {
                    if let Some(proposal) = self.proposals.get(&tab.id) {
                        if now_ms >= proposal.expires_at_ms {
                            effects.push(RestEffect::Discard(tab.id));
                            self.proposals.remove(&tab.id);
                        }
                    } else {
                        let proposal = Proposal { id: format!("p{}-{}", tab.id, now_ms), tab: tab.id,
                            expires_at_ms: now_ms.saturating_add(self.cfg.proposal_ttl_ms), reason: "memory_limit".into() };
                        self.proposals.insert(tab.id, proposal.clone());
                        effects.push(RestEffect::Propose(proposal));
                    }
                }
                continue;
            }
            if self.state == RestState::Light && !tab.protected(now_ms) {
                effects.push(RestEffect::Freeze(tab.id));
            }
            if self.state == RestState::Deep && !tab.protected(now_ms) {
                if heavy {
                    effects.push(RestEffect::Discard(tab.id));
                } else if !self.proposals.contains_key(&tab.id) {
                    let proposal = Proposal { id: format!("p{}-{}", tab.id, now_ms), tab: tab.id,
                        expires_at_ms: now_ms.saturating_add(self.cfg.proposal_ttl_ms), reason: "deep_rest".into() };
                    self.proposals.insert(tab.id, proposal.clone());
                    effects.push(RestEffect::Propose(proposal));
                } else if let Some(proposal) = self.proposals.get(&tab.id) {
                    if now_ms >= proposal.expires_at_ms {
                        effects.push(RestEffect::Discard(tab.id));
                        self.proposals.remove(&tab.id);
                    }
                }
            }
        }
        self.proposals.retain(|tab, _| input.tabs.iter().any(|item| item.id == *tab));
        effects
    }
}

#[cfg(test)]
mod tests;
