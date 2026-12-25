use super::*;
use axum::http::HeaderValue;

fn gate() -> Gate {
    Gate::new(ViewerConfig::new("https://Help.example/"))
}

fn cookie(value: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    let value = format!("other=1; {value}");
    headers.insert(header::COOKIE, HeaderValue::from_str(&value).unwrap());
    headers
}

#[test]
fn a_code_opens_the_door_once() {
    let gate = gate();
    assert_eq!(gate.login("ABCD-EFGH", ""), Err(LoginError::Closed));
    let (url, code, _) = gate.open("captcha").unwrap();
    assert_eq!(url, "https://help.example");
    assert_eq!(code.len(), 9);
    // Phones add spaces and lower case.
    let typed = format!(" {} ", code.replace('-', " ").to_ascii_lowercase());
    let sid = gate.login(&typed, "").unwrap();
    assert_eq!(gate.login(&code, ""), Err(LoginError::Closed));
    let headers = cookie(&format!("doghot_viewer={sid}"));
    assert!(gate.session(&headers).is_some());
    assert!(gate.session(&cookie("doghot_viewer=nope")).is_none());
    assert!(gate.cookie(&sid).ends_with("; Secure"));
    gate.close();
    assert!(gate.session(&headers).is_none());
}

#[test]
fn a_new_request_replaces_the_old_code_and_session() {
    let gate = gate();
    let (_, first, _) = gate.open("one").unwrap();
    let sid = gate.login(&first, "").unwrap();
    let (_, second, _) = gate.open("two").unwrap();
    assert!(gate
        .session(&cookie(&format!("doghot_viewer={sid}")))
        .is_none());
    assert_eq!(gate.login(&first, ""), Err(LoginError::Bad));
    assert!(gate.login(&second, "").is_ok());
}

#[test]
fn five_wrong_codes_close_the_door() {
    let gate = gate();
    let (_, code, _) = gate.open("2fa").unwrap();
    for _ in 0..5 {
        assert_eq!(gate.login("0000-0000", ""), Err(LoginError::Bad));
    }
    assert_eq!(gate.login(&code, ""), Err(LoginError::Closed));
}

#[test]
fn an_unconfigured_viewer_cannot_be_opened() {
    assert!(Gate::new(None).open("x").is_err());
    assert!(ViewerConfig::new("help.example").is_none());
    assert!(ViewerConfig::new("https://help.example/path").is_none());
    assert!(ViewerConfig::new("http://help.example").is_none());
    let plain = ViewerConfig::new("https://help.example:443").unwrap();
    assert_eq!(plain.url, "https://help.example");
}

#[test]
fn a_pin_is_asked_and_wrong_ones_lock_the_door() {
    let gate = gate().with_pin("owner-pin-1");
    let (_, code, _) = gate.open("pay").unwrap();
    assert_eq!(gate.login(&code, ""), Err(LoginError::Bad));
    assert!(gate.login(&code, "owner-pin-1").is_ok());
    let (_, code, _) = gate.open("pay").unwrap();
    for _ in 0..MAX_ATTEMPTS {
        assert_eq!(gate.login(&code, "guess-guess"), Err(LoginError::Bad));
    }
    // Asking for help again does not forget it.
    let (_, code, _) = gate.open("pay").unwrap();
    assert_eq!(gate.login(&code, "owner-pin-1"), Err(LoginError::Locked));
    assert!(!super::Gate::new(None).with_pin("short").has_pin());
}
