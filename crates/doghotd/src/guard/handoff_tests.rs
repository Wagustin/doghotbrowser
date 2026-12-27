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
    let code = code.unwrap();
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
    let first = first.unwrap();
    let sid = gate.login(&first, "").unwrap();
    let (_, second, _) = gate.open("two").unwrap();
    let second = second.unwrap();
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
    let code = code.unwrap();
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
    let code = code.unwrap();
    assert_eq!(gate.login(&code, ""), Err(LoginError::Bad));
    assert!(gate.login(&code, "owner-pin-1").is_ok());
    let (_, code, _) = gate.open("pay").unwrap();
    let code = code.unwrap();
    for _ in 0..MAX_ATTEMPTS {
        assert_eq!(gate.login(&code, "guess-guess"), Err(LoginError::Bad));
    }
    // Asking for help again does not forget it.
    let (_, code, _) = gate.open("pay").unwrap();
    let code = code.unwrap();
    assert_eq!(gate.login(&code, "owner-pin-1"), Err(LoginError::Locked));
    assert!(!super::Gate::new(None).with_pin("short").has_pin());
}

#[test]
fn a_key_takes_the_place_of_the_code() {
    use crate::guard::passkey::tests::{folder, Phone};
    let dir = folder("gate");
    let gate = gate().with_pin("correct horse").with_keys(&dir);
    let phone = Phone::new(3);
    // Without the PIN nobody gets far enough to make a key.
    let (_, code, _) = gate.open("first").unwrap();
    let code = code.unwrap();
    assert_eq!(gate.login(&code, ""), Err(LoginError::Bad));
    let mine = cookie(&format!(
        "doghot_viewer={}",
        gate.login(&code, "correct horse").unwrap()
    ));
    let challenge = gate.enrolment(&mine).unwrap();
    gate.register_key(&mine, &phone.create(&challenge)).unwrap();
    assert!(gate.session(&mine).is_some());
    assert!(gate.enrolment(&mine).is_none());
    assert!(gate
        .register_key(&mine, &Phone::new(4).create(&challenge))
        .is_err());

    let (_, code, _) = gate.open("second").unwrap();
    assert_eq!(code, None);
    assert_eq!(gate.login("", "correct horse"), Err(LoginError::Bad));
    let (challenge, _) = gate.key_question().unwrap();
    let stranger = Phone::new(4).get(&challenge);
    assert_eq!(gate.login_key(&stranger), Err(LoginError::Bad));
    let reply = phone.get(&challenge);
    assert!(gate.login_key(&reply).is_ok());
    // Spent: the same answer opens nothing, not even a new door.
    assert_eq!(gate.login_key(&reply), Err(LoginError::Closed));
    gate.open("third").unwrap();
    assert_eq!(gate.login_key(&reply), Err(LoginError::Bad));
    assert!(gate.can_approve());
}

#[test]
fn a_code_alone_cannot_make_a_key() {
    use crate::guard::passkey::tests::{folder, Phone};
    let dir = folder("nopin");
    let gate = gate().with_keys(&dir);
    let (_, code, _) = gate.open("captcha").unwrap();
    let sid = gate.login(&code.unwrap(), "").unwrap();
    let mine = cookie(&format!("doghot_viewer={sid}"));
    assert!(gate.enrolment(&mine).is_none());
    assert!(gate
        .register_key(&mine, &Phone::new(3).create("x"))
        .is_err());
    assert!(!gate.can_approve());
}
