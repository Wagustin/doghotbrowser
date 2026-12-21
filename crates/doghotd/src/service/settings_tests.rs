use super::super::startup::validate_tokens;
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
    assert_eq!(settings.rest.deep_mode, "hibernate");
    assert!(settings.browser.low_memory);
    assert!(!settings.browser.disable_gpu);
    assert!(!settings.browser.ultra_compact);
    assert!(!settings.browser.memory_merge);
    assert_eq!(settings.browser.max_old_space_mb, 256);
    assert_eq!(settings.browser.disk_cache_mb, 32);
    assert_eq!(settings.browser.renderer_process_limit, 2);
    assert_eq!(settings.human.pace, "fast");
}

#[test]
fn environment_overrides_rest_browser_and_human_settings() {
    let mut settings = Settings::default();
    apply_environment(&mut settings, |name| match name {
        "DOGHOT_HTTP_ADDR" => Some("127.0.0.1:7000".into()),
        "DOGHOT_LISTEN" => Some("127.0.0.1:8000".into()),
        "DOGHOT_TOKEN_AGENT" => Some("env-token".into()),
        "DOGHOT_REST_LIGHT_AFTER" => Some("1m".into()),
        "DOGHOT_REST_PROPOSAL_TTL" => Some("15m".into()),
        "DOGHOT_REST_DEEP_MODE" => Some("pause".into()),
        "DOGHOT_CHROMIUM_ARGS" => Some("--lang=es-ES --mute-audio".into()),
        "DOGHOT_LOW_MEMORY" => Some("no".into()),
        "DOGHOT_DISABLE_GPU" => Some("yes".into()),
        "DOGHOT_ULTRA_COMPACT" => Some("1".into()),
        "DOGHOT_MEMORY_MERGE" => Some("true".into()),
        "DOGHOT_RENDERER_LIMIT" => Some("1".into()),
        "DOGHOT_MAX_OLD_SPACE_MB" => Some("192".into()),
        "DOGHOT_DISK_CACHE_MB" => Some("16".into()),
        "DOGHOT_HUMAN_PACE" => Some("human".into()),
        _ => None,
    })
    .unwrap();
    assert_eq!(settings.http_addr, "127.0.0.1:7000");
    assert_eq!(settings.agent_token, "env-token");
    assert_eq!(settings.rest.light_after, "1m");
    assert_eq!(settings.rest.proposal_ttl, "15m");
    assert_eq!(settings.rest.deep_mode, "pause");
    assert_eq!(
        settings.browser.extra_args,
        vec!["--lang=es-ES", "--mute-audio"]
    );
    assert!(!settings.browser.low_memory);
    assert!(settings.browser.disable_gpu);
    assert!(settings.browser.ultra_compact);
    assert!(settings.browser.memory_merge);
    assert_eq!(settings.browser.renderer_process_limit, 1);
    assert_eq!(settings.browser.max_old_space_mb, 192);
    assert_eq!(settings.browser.disk_cache_mb, 16);
    assert_eq!(settings.human.pace, "human");
}

#[test]
fn rejects_invalid_boolean_env() {
    let mut settings = Settings::default();
    assert!(apply_environment(&mut settings, |name| match name {
        "DOGHOT_LOW_MEMORY" => Some("maybe".into()),
        _ => None,
    })
    .is_err());
}

#[test]
fn requires_distinct_long_tokens_except_for_loopback_dev() {
    let mut settings = Settings {
        agent_token: "a".repeat(32),
        human_token: "b".repeat(32),
        ..Settings::default()
    };
    assert!(validate_tokens(&settings, false).is_ok());
    settings.human_token = settings.agent_token.clone();
    assert!(validate_tokens(&settings, false).is_err());
    settings.human_token = "short".into();
    assert!(validate_tokens(&settings, false).is_err());
    settings.agent_token.clear();
    settings.human_token.clear();
    assert!(validate_tokens(&settings, false).is_err());
    settings.http_addr = "127.0.0.1:7300".into();
    settings.agent_token.clear();
    assert!(validate_tokens(&settings, true).is_ok());
    settings.http_addr = "[::1]:7300".into();
    assert!(validate_tokens(&settings, true).is_err());
    settings.http_addr = "0.0.0.0:7300".into();
    assert!(validate_tokens(&settings, true).is_err());
}
