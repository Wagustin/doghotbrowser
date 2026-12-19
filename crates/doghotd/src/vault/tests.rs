use super::*;

#[test]
fn canonical_origin_normalizes_and_rejects_non_web_schemes() {
    assert_eq!(
        canonical_origin("HTTPS://GitHub.COM:443/login?x=1").as_deref(),
        Some("https://github.com")
    );
    assert_eq!(
        canonical_origin("http://Example.com:80/a").as_deref(),
        Some("http://example.com")
    );
    assert_eq!(
        canonical_origin("http://localhost:8080/app").as_deref(),
        Some("http://localhost:8080")
    );
    for bad in [
        "about:blank",
        "data:text/html,hi",
        "file:///etc/passwd",
        "javascript:alert(1)",
    ] {
        assert_eq!(canonical_origin(bad), None, "accepted {bad}");
    }
}

#[test]
fn origin_allowed_is_exact_and_blocks_phishing() {
    let allowed = vec!["https://github.com".to_owned()];
    assert!(origin_allowed("https://github.com/login", &allowed));
    assert!(origin_allowed("https://GITHUB.COM:443/session", &allowed));
    assert!(!origin_allowed(
        "https://github.com.evil.com/login",
        &allowed
    ));
    assert!(!origin_allowed("https://evilgithub.com/login", &allowed));
    assert!(!origin_allowed("http://github.com/login", &allowed));
    assert!(!origin_allowed("about:blank", &allowed));
}

#[test]
fn totp_matches_rfc6238_vector() {
    // Official RFC 6238 test vector for SHA-1 secret "12345678901234567890" at t=59
    let vector = ["GEZDGNBV", "GY3TQOJQ", "GEZDGNBV", "GY3TQOJQ"].concat();
    assert_eq!(totp::generate(&vector, 59).unwrap(), "287082");
}

#[test]
fn file_vault_lists_metadata_only_and_resolves_secret() {
    let path = std::env::temp_dir().join(format!("doghot-vault-test-{}.json", std::process::id()));
    std::fs::write(
        &path,
        r#"{"credentials":[
            {"id":"gh","origins":["https://github.com"],"username":"u","password":"super-secret-value","require_approval":false},
            {"id":"bank","origins":["https://bank.example"],"password":"locked","require_approval":true}
        ]}"#,
    )
    .unwrap();
    let provider = FileVaultProvider {
        file: path.clone(),
        age_key: None,
    };
    let listed = provider.list().unwrap();
    assert_eq!(listed.len(), 2);
    let dumped = serde_json::to_string(&listed).unwrap();
    assert!(!dumped.contains("super-secret-value"));
    assert!(!dumped.contains("locked"));
    let (meta, pw) = provider.resolve("gh", "password").unwrap().unwrap();
    assert_eq!(meta.id, "gh");
    assert_eq!(pw, "super-secret-value");
    let (bank_meta, _) = provider.resolve("bank", "password").unwrap().unwrap();
    assert!(bank_meta.require_approval);
    let _ = std::fs::remove_file(path);
}
