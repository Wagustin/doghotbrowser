use doghot_proto::{ChromiumConfig, Config, HumanConfig, VaultConfig};
use serde::Deserialize;
use std::{error::Error, path::PathBuf};

#[derive(Deserialize)]
#[serde(default)]
pub(super) struct Settings {
    #[serde(alias = "profile")]
    pub profile_dir: PathBuf,
    pub state_dir: PathBuf,
    pub chromium: PathBuf,
    pub display: String,
    pub socket: PathBuf,
    pub width: u32,
    pub height: u32,
    pub window_size: Option<String>,
    #[serde(alias = "listen")]
    pub http_addr: String,
    pub agent_token: String,
    pub human_token: String,
    pub rest: Config,
    pub browser: ChromiumConfig,
    pub human: HumanConfig,
    pub vault: VaultConfig,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            profile_dir: "/data/profile".into(),
            state_dir: "/data/state".into(),
            chromium: default_chromium_bin(),
            display: ":0".into(),
            socket: "/run/doghot/rfb.sock".into(),
            width: 1280,
            height: 800,
            window_size: None,
            http_addr: "0.0.0.0:7300".into(),
            agent_token: String::new(),
            human_token: String::new(),
            rest: Config::default(),
            browser: ChromiumConfig::default(),
            human: HumanConfig::default(),
            vault: VaultConfig::default(),
        }
    }
}

pub(super) fn load(path: &str) -> Result<Settings, Box<dyn Error>> {
    let mut settings = match std::fs::read_to_string(path) {
        Ok(raw) => toml::from_str::<Settings>(&raw)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Settings::default(),
        Err(error) => return Err(error.into()),
    };
    if let Some(size) = settings.window_size.take() {
        set_window_size(&mut settings, &size)?;
    }
    apply_environment(&mut settings, |name| std::env::var(name).ok())?;
    Ok(settings)
}

fn apply_environment(
    settings: &mut Settings,
    mut get: impl FnMut(&str) -> Option<String>,
) -> Result<(), Box<dyn Error>> {
    set_path(
        &mut settings.profile_dir,
        get("DOGHOT_PROFILE_DIR").or_else(|| get("DOGHOT_PROFILE")),
    );
    set_path(&mut settings.state_dir, get("DOGHOT_STATE_DIR"));
    set_string(
        &mut settings.http_addr,
        get("DOGHOT_HTTP_ADDR").or_else(|| get("DOGHOT_LISTEN")),
    );
    set_string(
        &mut settings.agent_token,
        get("DOGHOT_TOKEN_AGENT").or_else(|| get("DOGHOT_AGENT_TOKEN")),
    );
    set_string(
        &mut settings.human_token,
        get("DOGHOT_TOKEN_HUMAN").or_else(|| get("DOGHOT_HUMAN_TOKEN")),
    );
    set_string(
        &mut settings.rest.light_after,
        get("DOGHOT_REST_LIGHT_AFTER"),
    );
    set_string(&mut settings.rest.deep_after, get("DOGHOT_REST_DEEP_AFTER"));
    set_string(
        &mut settings.rest.proposal_ttl,
        get("DOGHOT_REST_PROPOSAL_TTL"),
    );
    set_string(&mut settings.rest.deep_mode, get("DOGHOT_REST_DEEP_MODE"));
    if let Some(raw) = get("DOGHOT_CHROMIUM_ARGS") {
        settings.browser.extra_args = raw.split_whitespace().map(str::to_owned).collect();
    }
    if let Some(raw) = get("DOGHOT_LOW_MEMORY") {
        settings.browser.low_memory = parse_bool(&raw, "DOGHOT_LOW_MEMORY")?;
    }
    if let Some(raw) = get("DOGHOT_DISABLE_GPU") {
        settings.browser.disable_gpu = parse_bool(&raw, "DOGHOT_DISABLE_GPU")?;
    }
    if let Some(raw) = get("DOGHOT_ULTRA_COMPACT") {
        settings.browser.ultra_compact = parse_bool(&raw, "DOGHOT_ULTRA_COMPACT")?;
    }
    if let Some(raw) = get("DOGHOT_MEMORY_MERGE") {
        settings.browser.memory_merge = parse_bool(&raw, "DOGHOT_MEMORY_MERGE")?;
    }
    if let Some(raw) = get("DOGHOT_RENDERER_LIMIT") {
        settings.browser.renderer_process_limit = raw.trim().parse()?;
    }
    if let Some(raw) = get("DOGHOT_MAX_OLD_SPACE_MB") {
        settings.browser.max_old_space_mb = raw.trim().parse()?;
    }
    if let Some(raw) = get("DOGHOT_DISK_CACHE_MB") {
        settings.browser.disk_cache_mb = raw.trim().parse()?;
    }
    set_string(&mut settings.human.pace, get("DOGHOT_HUMAN_PACE"));
    if let Some(size) = get("DOGHOT_WINDOW_SIZE") {
        set_window_size(settings, &size)?;
    }
    set_path(&mut settings.chromium, get("DOGHOT_CHROMIUM"));
    set_string(&mut settings.display, get("DOGHOT_DISPLAY"));
    set_path(&mut settings.socket, get("DOGHOT_RFB_SOCKET"));
    if let Some(v) = get("DOGHOT_VAULT_FILE") {
        settings.vault.file = Some(v);
    }
    if let Some(v) = get("DOGHOT_VAULT_AGE_KEY") {
        settings.vault.age_key = Some(v);
    }
    if let Some(v) = get("DOGHOT_VAULT_CMD") {
        settings.vault.command = Some(v);
    }
    if let Some(v) = get("DOGHOT_VAULT_HERMES_DIR") {
        settings.vault.hermes_dir = Some(v);
    }
    Ok(())
}

fn default_chromium_bin() -> PathBuf {
    #[cfg(target_os = "linux")]
    {
        let direct = PathBuf::from("/usr/lib/chromium/chromium");
        if direct.exists() {
            return direct;
        }
    }
    "chromium".into()
}

fn parse_bool(raw: &str, name: &str) -> Result<bool, Box<dyn Error>> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        _ => Err(format!("{name} must be a boolean (true/false/1/0/yes/no/on/off)").into()),
    }
}

fn set_window_size(settings: &mut Settings, size: &str) -> Result<(), Box<dyn Error>> {
    let (width, height) = size
        .split_once('x')
        .ok_or("window size must be WIDTHxHEIGHT")?;
    settings.width = width.parse()?;
    settings.height = height.parse()?;
    Ok(())
}

fn set_path(target: &mut PathBuf, value: Option<String>) {
    if let Some(value) = value {
        *target = value.into();
    }
}

fn set_string(target: &mut String, value: Option<String>) {
    if let Some(value) = value {
        *target = value;
    }
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
