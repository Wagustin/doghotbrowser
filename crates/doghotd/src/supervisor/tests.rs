use super::*;

#[tokio::test]
async fn graceful_shutdown_does_not_record_crash() {
    let cfg = ChromiumConfig::with_defaults(
        std::path::PathBuf::from("chromium"),
        std::path::PathBuf::from("/tmp/doghot-unused-test"),
        ":0".into(),
    );
    let mut sup = BrowserSupervisor::new(cfg, None);
    sup.shutdown_graceful(Duration::from_millis(50)).await;
    assert_eq!(sup.death_count(), 0);
    assert!(sup.child_id().is_none());
}
