use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ServerMode {
    #[cfg_attr(feature = "code-js", default)]
    CodeJs,
    #[cfg_attr(not(feature = "code-js"), default)]
    Classic,
}

impl ServerMode {
    pub fn parse(raw: Option<&str>) -> Self {
        let s = raw.unwrap_or("").trim();
        if s.eq_ignore_ascii_case("classic") {
            return Self::Classic;
        }
        #[cfg(feature = "code-js")]
        if s.is_empty() || s.eq_ignore_ascii_case("code") || s.eq_ignore_ascii_case("code-js") {
            return Self::CodeJs;
        }
        Self::default()
    }

    pub fn from_env() -> Self {
        Self::parse(std::env::var("DOGHOT_MODE").ok().as_deref())
    }
}

#[derive(Clone, Copy)]
pub struct ScriptLimits {
    pub max_calls: usize,
    pub timeout: Duration,
    pub max_output_bytes: usize,
}

impl ScriptLimits {
    pub fn from_env() -> Self {
        let max_calls = env_usize("DOGHOT_MAX_SCRIPT_CALLS", 32, 1, 100);
        let secs = env_usize("DOGHOT_SCRIPT_TIMEOUT_SECS", 60, 1, 300) as u64;
        let max_output_bytes = env_usize("DOGHOT_MAX_OUTPUT_BYTES", 262_144, 4096, 1_048_576);
        Self {
            max_calls,
            timeout: Duration::from_secs(secs),
            max_output_bytes,
        }
    }
}

fn env_usize(name: &str, default: usize, min: usize, max: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|v| (min..=max).contains(v))
        .unwrap_or(default)
}
