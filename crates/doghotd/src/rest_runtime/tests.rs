use super::*;

#[test]
fn request_during_hibernate_tick_prevents_sigterm() {
    let ctrl = HibernateCtrl::new("hibernate".into());
    let request = InFlight::begin();
    let tick_activity = crate::rest::unix_now_ms().saturating_sub(10_000);
    crate::rest::record_agent_activity();
    assert!(crate::rest::activity().0 > tick_activity);
    assert!(!hibernate::try_begin_hibernate(&ctrl));
    drop(request);
    assert!(hibernate::try_begin_hibernate(&ctrl));
}
