use crate::rfb::{ControlBusy, RfbHub};

#[test]
fn allows_one_controller_and_reports_recent_human_input() {
    let hub = RfbHub::default();
    let id = hub.take_control().unwrap();
    assert_eq!(hub.take_control(), Err(ControlBusy));
    assert!(!hub.human_in_control());
    hub.note_remote_input(id);
    assert!(hub.human_in_control());
    assert!(hub.release_control(id));
    assert!(!hub.release_control(id));
}

#[test]
fn refresh_and_release_any_toggle_human_active_immediately() {
    let hub = RfbHub::default();
    assert!(!hub.is_human_active());
    let first = hub.take_or_refresh_control();
    let second = hub.take_or_refresh_control();
    assert_eq!(first, second);
    assert!(hub.is_human_active());
    assert!(hub.release_any());
    assert!(!hub.is_human_active());
    assert!(!hub.human_in_control());
    assert!(!hub.release_any());
}
