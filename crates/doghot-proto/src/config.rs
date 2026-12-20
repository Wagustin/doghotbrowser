use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub light_after: String,
    pub deep_after: String,
    pub deep_mode: String,
    pub propose_after_tab_idle: String,
    pub proposal_ttl: String,
    pub default_action: String,
    pub heavy_bg_mb: u64,
    pub heavy_bg_for: String,
    pub kill_tab_mb: u64,
    pub keep_origins: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            light_after: "5m".into(),
            deep_after: "45m".into(),
            deep_mode: "hibernate".into(),
            propose_after_tab_idle: "30m".into(),
            proposal_ttl: "60m".into(),
            default_action: "discard".into(),
            heavy_bg_mb: 300,
            heavy_bg_for: "10m".into(),
            kill_tab_mb: 700,
            keep_origins: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ChromiumConfig {
    pub low_memory: bool,
    pub disable_gpu: bool,
    pub ultra_compact: bool,
    pub memory_merge: bool,
    pub max_old_space_mb: u32,
    pub disk_cache_mb: u32,
    pub renderer_process_limit: u32,
    pub extra_args: Vec<String>,
}

impl Default for ChromiumConfig {
    fn default() -> Self {
        Self {
            low_memory: true,
            disable_gpu: false,
            ultra_compact: false,
            memory_merge: false,
            max_old_space_mb: 256,
            disk_cache_mb: 32,
            renderer_process_limit: 2,
            extra_args: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct HumanConfig {
    pub pace: String,
}

impl Default for HumanConfig {
    fn default() -> Self {
        Self {
            pace: "fast".into(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct VaultConfig {
    pub file: Option<String>,
    pub age_key: Option<String>,
    pub command: Option<String>,
    pub hermes_dir: Option<String>,
}
