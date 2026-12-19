use std::path::PathBuf;

const LOW_MEM_FEATURES: &str = concat!(
    "Translate,OptimizationHints,MediaRouter,DialMediaRouteProvider,",
    "SpareRendererForSitePerProcess,BackForwardCache,AudioServiceOutOfProcess,",
    "Prerender2,SpeculationRulesPrefetchProxy,HeavyAdIntervention,",
    "AutofillServerCommunication,InterestFeedV2,CertificateTransparencyComponentUpdater,",
    "PaintHolding"
);

#[derive(Clone, Debug)]
pub struct ChromiumConfig {
    pub binary: PathBuf,
    pub profile: PathBuf,
    pub display: String,
    pub width: u32,
    pub height: u32,
    pub opts: doghot_proto::ChromiumConfig,
}

impl ChromiumConfig {
    #[cfg(test)]
    pub fn with_defaults(binary: PathBuf, profile: PathBuf, display: String) -> Self {
        Self {
            binary,
            profile,
            display,
            width: 1280,
            height: 800,
            opts: doghot_proto::ChromiumConfig::default(),
        }
    }
}

pub fn chromium_args(cfg: &ChromiumConfig) -> Vec<String> {
    let mut args = vec![
        format!("--user-data-dir={}", cfg.profile.display()),
        "--remote-debugging-pipe".into(),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--window-position=0,0".into(),
        format!("--window-size={},{}", cfg.width, cfg.height),
        "--restore-last-session".into(),
    ];
    if cfg.opts.low_memory {
        args.extend([
            "--disable-component-update".into(),
            "--disable-sync".into(),
            "--disable-default-apps".into(),
            "--disable-domain-reliability".into(),
            "--disable-breakpad".into(),
            "--disable-background-networking".into(),
            "--metrics-recording-only".into(),
            "--media-cache-size=1048576".into(),
            "--no-pings".into(),
            "--disable-client-side-phishing-detection".into(),
            "--disable-speech-api".into(),
            "--disable-gpu-shader-disk-cache".into(),
            format!("--disable-features={LOW_MEM_FEATURES}"),
        ]);
        if cfg.opts.max_old_space_mb > 0 {
            args.push(format!(
                "--js-flags=--max-old-space-size={}",
                cfg.opts.max_old_space_mb
            ));
        }
        if cfg.opts.disk_cache_mb > 0 {
            args.push(format!(
                "--disk-cache-size={}",
                u64::from(cfg.opts.disk_cache_mb) * 1_048_576
            ));
        }
        if cfg.opts.renderer_process_limit > 0 {
            args.push(format!(
                "--renderer-process-limit={}",
                cfg.opts.renderer_process_limit
            ));
        }
    }
    if cfg.opts.disable_gpu {
        args.push("--disable-gpu".into());
        args.push("--disable-software-rasterizer".into());
    }
    args.extend(
        cfg.opts
            .extra_args
            .iter()
            .filter(|arg| is_allowed_extra_arg(arg))
            .cloned(),
    );
    args
}

fn is_allowed_extra_arg(arg: &str) -> bool {
    arg != "--no-sandbox"
        && !arg.starts_with("--enable-automation")
        && !arg.starts_with("--remote-debugging-port")
        && !arg.starts_with("--headless")
        && arg != "--disable-blink-features=AutomationControlled"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_low_memory_args_and_drops_anti_throttling() {
        let cfg = ChromiumConfig::with_defaults(
            PathBuf::from("chromium"),
            PathBuf::from("/tmp/p"),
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
        assert!(args.iter().any(|a| a == "--media-cache-size=1048576"));
        assert!(args.iter().any(|a| a == "--no-pings"));
        assert!(args
            .iter()
            .any(|a| a.contains("SpareRendererForSitePerProcess")));
        assert!(args
            .iter()
            .any(|a| a == "--js-flags=--max-old-space-size=256"));
        assert!(args.iter().any(|a| a == "--disk-cache-size=33554432"));
        assert!(args.iter().any(|a| a == "--renderer-process-limit=2"));
        assert!(!args.iter().any(|a| a == "--disable-gpu"));
    }

    #[test]
    fn filters_forbidden_extra_args_and_supports_disable_gpu() {
        let mut cfg = ChromiumConfig::with_defaults(
            PathBuf::from("chromium"),
            PathBuf::from("/tmp/p"),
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
}
