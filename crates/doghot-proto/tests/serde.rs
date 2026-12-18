use doghot_proto::{Action, Config};

#[test]
fn action_round_trips_through_toml() {
    let action = Action::Navigate {
        url: "https://example.com".into(),
        fast: Some(false),
    };
    let encoded = toml::to_string(&action).unwrap();
    let decoded: Action = toml::from_str(&encoded).unwrap();
    assert_eq!(decoded, action);
}

#[test]
fn config_round_trips_and_defaults() {
    let config = Config::default();
    let encoded = toml::to_string(&config).unwrap();
    let decoded: Config = toml::from_str(&encoded).unwrap();
    assert_eq!(decoded, config);
    let defaults: Config = toml::from_str("").unwrap();
    assert_eq!(defaults, Config::default());
}
