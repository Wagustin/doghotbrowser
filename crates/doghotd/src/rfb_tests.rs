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
