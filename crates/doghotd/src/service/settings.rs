use doghot_proto::Config;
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
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            profile_dir: "/data/profile".into(),
            state_dir: "/data/state".into(),
            chromium: "chromium".into(),
            display: ":0".into(),
            socket: "/run/doghot/rfb.sock".into(),
            width: 1280,
            height: 800,
            window_size: None,
            http_addr: "0.0.0.0:7300".into(),
            agent_token: String::new(),
            human_token: String::new(),
            rest: Config::default(),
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
    if let Some(size) = get("DOGHOT_WINDOW_SIZE") {
        set_window_size(settings, &size)?;
    }
    set_path(&mut settings.chromium, get("DOGHOT_CHROMIUM"));
    set_string(&mut settings.display, get("DOGHOT_DISPLAY"));
    set_path(&mut settings.socket, get("DOGHOT_RFB_SOCKET"));
    Ok(())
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
mod tests {
    use super::*;

    #[test]
    fn defaults_match_service_configuration() {
        let settings = Settings::default();
        assert_eq!(settings.profile_dir, PathBuf::from("/data/profile"));
        assert_eq!(settings.state_dir, PathBuf::from("/data/state"));
        assert_eq!(settings.http_addr, "0.0.0.0:7300");
        assert_eq!((settings.width, settings.height), (1280, 800));
        assert_eq!(settings.rest.light_after, "5m");
        assert_eq!(settings.rest.deep_after, "45m");
    }

    #[test]
    fn parses_toml_and_rest_config() {
        let settings: Settings = toml::from_str(
            r#"profile_dir = "/tmp/profile"
state_dir = "/tmp/state"
http_addr = "127.0.0.1:9000"
agent_token = "agent"
human_token = "human"
width = 1024
height = 768
[rest]
light_after = "2m"
deep_after = "20m"
"#,
        )
        .unwrap();
        assert_eq!(settings.profile_dir, PathBuf::from("/tmp/profile"));
        assert_eq!(settings.state_dir, PathBuf::from("/tmp/state"));
        assert_eq!(settings.agent_token, "agent");
        assert_eq!(settings.rest.light_after, "2m");
        assert_eq!(settings.rest.deep_after, "20m");
    }

    #[test]
    fn environment_overrides_toml_and_primary_names_win_aliases() {
        let mut settings: Settings = toml::from_str(
            r#"http_addr = "127.0.0.1:9000"
agent_token = "toml-token"
[rest]
light_after = "2m"
"#,
        )
        .unwrap();
        apply_environment(&mut settings, |name| match name {
            "DOGHOT_HTTP_ADDR" => Some("127.0.0.1:7000".into()),
            "DOGHOT_LISTEN" => Some("127.0.0.1:8000".into()),
            "DOGHOT_TOKEN_AGENT" => Some("env-token".into()),
            "DOGHOT_REST_LIGHT_AFTER" => Some("1m".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(settings.http_addr, "127.0.0.1:7000");
        assert_eq!(settings.agent_token, "env-token");
        assert_eq!(settings.rest.light_after, "1m");
    }
}
