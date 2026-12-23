use super::*;
use axum::http::HeaderValue;

/// "secreto-largo" hashed with few iterations so the tests stay fast.
fn gate() -> Gate {
    let salt = b"salt";
    let hash = pbkdf2(b"secreto-largo", salt, 2).unwrap();
    let stored = format!(
        "pbkdf2-sha256:2:{}:{}",
        STANDARD.encode(salt),
        STANDARD.encode(hash)
    );
    Gate::new(ViewerConfig::new("https://Help.example/", "ana", &stored))
}

fn cookie(value: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    let value = format!("other=1; {value}");
    headers.insert(header::COOKIE, HeaderValue::from_str(&value).unwrap());
    headers
}

#[test]
fn pbkdf2_matches_published_vectors() {
    let hex = |b: [u8; 32]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    assert_eq!(
        hex(pbkdf2(b"password", b"salt", 1).unwrap()),
        "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
    );
    assert_eq!(
        hex(pbkdf2(b"password", b"salt", 2).unwrap()),
        "ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43"
    );
}

#[test]
fn closed_until_the_agent_asks() {
    let gate = gate();
    assert_eq!(gate.login("ana", "secreto-largo"), Err(LoginError::Closed));
    let (url, _) = gate.open("captcha").unwrap();
    assert_eq!(url, "https://help.example");
    let sid = gate.login("ana", "secreto-largo").unwrap();
    let headers = cookie(&format!("doghot_viewer={sid}"));
    assert!(gate.session(&headers).is_some());
    assert!(gate.session(&cookie("doghot_viewer=nope")).is_none());
    assert!(gate.cookie(&sid).ends_with("; Secure"));
    gate.close();
    assert!(gate.session(&headers).is_none());
    assert_eq!(gate.login("ana", "secreto-largo"), Err(LoginError::Closed));
}

#[test]
fn five_wrong_passwords_close_the_door() {
    let gate = gate();
    gate.open("2fa").unwrap();
    for _ in 0..5 {
        assert_eq!(gate.login("ana", "mala"), Err(LoginError::Bad));
    }
    assert_eq!(gate.login("ana", "secreto-largo"), Err(LoginError::Closed));
    assert!(!gate.is_open());
}

#[test]
fn an_unconfigured_viewer_cannot_be_opened() {
    assert!(Gate::new(None).open("x").is_err());
    assert!(ViewerConfig::new("help.example", "a", "b").is_none());
    assert!(ViewerConfig::new("https://help.example/path", "a", "b").is_none());
    assert!(hash_password("corta").is_err());
}
