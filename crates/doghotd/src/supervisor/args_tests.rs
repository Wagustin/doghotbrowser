use super::*;

#[test]
fn builds_low_memory_args_and_drops_anti_throttling() {
    let cfg = ChromiumConfig::with_defaults(
        PathBuf::from("chromium"),
        PathBuf::from("/tmp/doghot-missing-profile"),
        ":0".into(),
    );
    let args = chromium_args(&cfg);
    assert!(!args
        .iter()
        .any(|a| a == "--disable-background-timer-throttling"));
    assert!(!args
        .iter()
        .any(|a| a == "--disable-backgrounding-occluded-windows"));
    assert!(!args.iter().any(|a| a == "--disable-renderer-backgrounding"));
    assert!(args.iter().any(|a| a == "--disable-crash-reporter"));
    assert!(args.iter().any(|a| a == "--enable-low-end-device-mode"));
    assert!(args.iter().any(|a| a == "--media-cache-size=1048576"));
    assert!(args.iter().any(|a| a == "--no-pings"));
    // Sites see the same APIs as in any browser; prompts are denied by policy.
    assert!(!args.iter().any(|a| a == "--disable-notifications"));
    assert!(!args.iter().any(|a| a == "--disable-speech-api"));
    assert!(args
        .iter()
        .any(|a| a.starts_with("--disable-features=") && a.contains("WebUIOmniboxPopup")));
    assert!(args.iter().any(|a| a == "--js-flags=--max-old-space-size=256 --max-semi-space-size=2 --optimize-for-size --flush-baseline-code"));
    assert!(args.iter().any(|a| a == "--disk-cache-size=33554432"));
    assert!(args.iter().any(|a| a == "--renderer-process-limit=2"));
    assert!(!args.iter().any(|a| a == "--disable-gpu"));
    assert!(!args.iter().any(|a| a == "--in-process-gpu"));
    assert_eq!(args.last().map(String::as_str), Some("about:blank"));
}

#[test]
fn ultra_compact_and_feature_merging_work_without_duplicates() {
    let mut cfg = ChromiumConfig::with_defaults(
        PathBuf::from("chromium"),
        PathBuf::from("/tmp/doghot-missing-profile"),
        ":0".into(),
    );
    cfg.opts.ultra_compact = true;
    cfg.opts.extra_args = vec![
        "--disable-features=CustomFeat,WebUIOmniboxPopup".into(),
        "--enable-features=ExtraEnable".into(),
    ];
    assert!(!chromium_args(&cfg).iter().any(|a| a == "--in-process-gpu"));
    cfg.opts.disable_gpu = true;
    let args = chromium_args(&cfg);
    assert!(args.iter().any(|a| a == "--in-process-gpu"));
    assert!(!args.iter().any(|a| a == "--disable-site-isolation-trials"));
    assert!(!args.iter().any(|a| a == "--process-per-site"));
    assert!(args.iter().any(|a| a == "--num-raster-threads=1"));
    assert!(!args.iter().any(|a| a == "--renderer-process-limit=1"));
    assert!(args
        .iter()
        .any(|a| a.starts_with("--js-flags=") && a.contains("--max-old-space-size=128")));
    let disabled: Vec<_> = args
        .iter()
        .filter(|a| a.starts_with("--disable-features="))
        .collect();
    assert_eq!(disabled.len(), 1);
    assert!(disabled[0].contains("CustomFeat"));
    assert!(disabled[0].contains("PreloadTopChromeWebUI"));
    // Exact name: "SpareRendererForSitePerProcess" is another, unrelated feature.
    assert!(!disabled[0].split(['=', ',']).any(|f| f == "SitePerProcess"));
    let csv = disabled[0].strip_prefix("--disable-features=").unwrap();
    assert_eq!(
        csv.split(',').filter(|&f| f == "WebUIOmniboxPopup").count(),
        1
    );
    let enabled: Vec<_> = args
        .iter()
        .filter(|a| a.starts_with("--enable-features="))
        .collect();
    assert_eq!(enabled.len(), 1);
    assert!(enabled[0].contains("NetworkServiceInProcess2"));
    assert!(enabled[0].contains("ExtraEnable"));
}

#[test]
fn omits_about_blank_when_existing_sessions_dir_exists() {
    let dir = std::env::temp_dir().join(format!("doghot-args-test-{}", std::process::id()));
    let sessions = dir.join("Default").join("Sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    let cfg = ChromiumConfig::with_defaults(PathBuf::from("chromium"), dir.clone(), ":0".into());
    let args = chromium_args(&cfg);
    assert!(!args.iter().any(|a| a == "about:blank"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn filters_forbidden_extra_args_and_supports_disable_gpu() {
    let mut cfg = ChromiumConfig::with_defaults(
        PathBuf::from("chromium"),
        PathBuf::from("/tmp/doghot-missing-profile"),
        ":0".into(),
    );
    cfg.opts.disable_gpu = true;
    cfg.opts.extra_args = vec![
        "--no-sandbox".into(),
        "--enable-automation".into(),
        "--remote-debugging-port=9222".into(),
        "--headless=new".into(),
        "--disable-blink-features=AutomationControlled".into(),
        "--lang=es-ES".into(),
    ];
    let args = chromium_args(&cfg);
    assert!(args.iter().any(|a| a == "--disable-gpu"));
    assert!(args.iter().any(|a| a == "--disable-software-rasterizer"));
    assert!(args.iter().any(|a| a == "--lang=es-ES"));
    for banned in [
        "--no-sandbox",
        "--enable-automation",
        "--remote-debugging-port=9222",
        "--headless=new",
        "--disable-blink-features=AutomationControlled",
    ] {
        assert!(!args.iter().any(|a| a == banned), "leaked {banned}");
    }
}

#[test]
fn the_published_viewer_is_out_of_reach() {
    assert_eq!(
        super::viewer_rule("https://help.example.com:8443").as_deref(),
        Some("--host-resolver-rules=MAP help.example.com ~NOTFOUND")
    );
    assert!(super::viewer_rule("http://127.0.0.1:7999").is_none());
    assert!(super::viewer_rule("").is_none());
}
