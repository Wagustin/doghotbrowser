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

/// Signs in with code and PIN and registers this phone's key.
fn add_key(gate: &Gate, phone: &crate::guard::passkey::tests::Phone) -> HeaderMap {
    let (_, code, _) = gate.open("add").unwrap();
    let sid = gate.login(&code.unwrap(), "correct horse").unwrap();
    let mine = cookie(&format!("doghot_viewer={sid}"));
    let challenge = gate.enrolment(&mine).unwrap();
    gate.register_key(&mine, &phone.create(&challenge)).unwrap();
    mine
}

fn unlock(gate: &Gate, phone: &crate::guard::passkey::tests::Phone) -> Result<String, LoginError> {
    let (challenge, _) = gate.key_question().ok_or(LoginError::Closed)?;
    gate.login_key(&phone.get(&challenge))
}

#[test]
fn each_device_gets_its_own_key() {
    use crate::guard::passkey::tests::{folder, Phone};
    let dir = folder("gate");
    let gate = gate().with_pin("correct horse").with_keys(&dir);
    let (phone, laptop) = (Phone::new(3), Phone::new(4));
    let mine = add_key(&gate, &phone);
    assert!(gate.session(&mine).is_some());
    // One sign in makes one key.
    assert!(gate.enrolment(&mine).is_none());
    assert!(gate.register_key(&mine, &laptop.create("x")).is_err());

    // The code is still sent, and alone it is worth nothing.
    let (_, code, _) = gate.open("second").unwrap();
    assert_eq!(gate.login(&code.unwrap(), ""), Err(LoginError::Bad));
    assert_eq!(unlock(&gate, &laptop), Err(LoginError::Bad));
    add_key(&gate, &laptop);
    for device in [&phone, &laptop] {
        gate.open("again").unwrap();
        let sid = unlock(&gate, device).unwrap();
        // A session opened with a key makes no more of them.
        let theirs = cookie(&format!("doghot_viewer={sid}"));
        assert!(gate.enrolment(&theirs).is_none());
    }
    assert_eq!(gate.key_ids().len(), 2);
}

#[test]
fn wrong_codes_and_pins_do_not_shut_out_a_key() {
    use crate::guard::passkey::tests::{folder, Phone};
    let dir = folder("locked");
    let gate = gate().with_pin("correct horse").with_keys(&dir);
    let phone = Phone::new(3);
    add_key(&gate, &phone);
    for _ in 0..5 {
        let (_, code, _) = gate.open("guess").unwrap();
        let _ = gate.login(&code.unwrap(), "a wrong guess");
    }
    let (_, code, _) = gate.open("locked").unwrap();
    assert_eq!(
        gate.login(&code.unwrap(), "correct horse"),
        Err(LoginError::Locked)
    );
    for _ in 0..5 {
        let _ = gate.login("0000-0000", "");
    }
    assert!(unlock(&gate, &phone).is_ok());
}

#[test]
fn without_the_pin_only_the_key_opens() {
    use crate::guard::passkey::tests::{folder, Phone};
    let dir = folder("removed");
    let phone = Phone::new(3);
    add_key(&gate().with_pin("correct horse").with_keys(&dir), &phone);
    let gate = gate().with_keys(&dir);
    let (_, code, _) = gate.open("later").unwrap();
    assert_eq!(code, None);
    assert_eq!(gate.login("ABCD-EFGH", ""), Err(LoginError::Bad));
    assert!(gate.can_approve());
    assert!(unlock(&gate, &phone).is_ok());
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
