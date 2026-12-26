use super::features::LOW_MEM_FEATURES;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct ChromiumConfig {
    pub binary: PathBuf,
    pub profile: PathBuf,
    pub display: String,
    pub width: u32,
    pub height: u32,
    pub opts: doghot_proto::ChromiumConfig,
    pub driver: crate::driver::Kind,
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
            driver: crate::driver::Kind::default(),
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
    let mut disable_features: Vec<String> = Vec::new();
    let mut enable_features: Vec<String> = Vec::new();
    if cfg.opts.low_memory {
        args.extend([
            "--disable-component-update".into(),
            "--disable-sync".into(),
            "--disable-default-apps".into(),
            "--disable-domain-reliability".into(),
            "--disable-breakpad".into(),
            "--disable-crash-reporter".into(),
            "--disable-background-networking".into(),
            "--metrics-recording-only".into(),
            "--media-cache-size=1048576".into(),
            "--no-pings".into(),
            "--disable-client-side-phishing-detection".into(),
            "--disable-gpu-shader-disk-cache".into(),
            "--enable-low-end-device-mode".into(),
            "--num-raster-threads=1".into(),
            "--autoplay-policy=document-user-activation-required".into(),
            "--mute-audio".into(),
        ]);
        for feat in LOW_MEM_FEATURES {
            push_unique(&mut disable_features, feat);
        }
        let mut js_flags = Vec::new();
        let old_space = if cfg.opts.ultra_compact && cfg.opts.max_old_space_mb > 0 {
            cfg.opts.max_old_space_mb.min(128)
        } else {
            cfg.opts.max_old_space_mb
        };
        if old_space > 0 {
            js_flags.push(format!("--max-old-space-size={old_space}"));
        }
        js_flags.extend([
            "--max-semi-space-size=2".into(),
            "--optimize-for-size".into(),
            "--flush-baseline-code".into(),
        ]);
        args.push(format!("--js-flags={}", js_flags.join(" ")));
        if cfg.opts.disk_cache_mb > 0 {
            args.push(format!(
                "--disk-cache-size={}",
                u64::from(cfg.opts.disk_cache_mb) * 1_048_576
            ));
        }
        let proc_limit = cfg.opts.renderer_process_limit;
        if proc_limit > 0 {
            args.push(format!("--renderer-process-limit={proc_limit}"));
        }
    }
    if cfg.opts.disable_gpu {
        args.push("--disable-gpu".into());
        args.push("--disable-software-rasterizer".into());
    }
    if cfg.opts.ultra_compact {
        // Fewer processes, site isolation kept: one shared renderer kept every
        // site's heap alive (309 vs 161 MiB after 15 real pages).
        push_unique(&mut enable_features, "NetworkServiceInProcess2");
        // With a real GPU every screenshot timed out.
        if cfg.opts.disable_gpu {
            args.push("--in-process-gpu".into());
        }
    }
    if let Some(rule) = viewer_rule(&std::env::var("DOGHOT_VIEWER_URL").unwrap_or_default()) {
        args.push(rule);
    }
    let mut passthrough = Vec::new();
    for arg in cfg
        .opts
        .extra_args
        .iter()
        .filter(|a| is_allowed_extra_arg(a))
    {
        if let Some(list) = arg.strip_prefix("--disable-features=") {
            extend_features(&mut disable_features, list);
        } else if let Some(list) = arg.strip_prefix("--enable-features=") {
            extend_features(&mut enable_features, list);
        } else {
            passthrough.push(arg.clone());
        }
    }
    if !disable_features.is_empty() {
        args.push(format!("--disable-features={}", disable_features.join(",")));
    }
    if !enable_features.is_empty() {
        args.push(format!("--enable-features={}", enable_features.join(",")));
    }
    args.extend(passthrough);
    if !cfg.profile.join("Default").join("Sessions").exists() {
        args.push("about:blank".into());
    }
    args
}

/// Makes the published viewer unreachable for every tab, not only for the one
/// whose address is checked.
fn viewer_rule(url: &str) -> Option<String> {
    let config = crate::guard::handoff::ViewerConfig::new(url)?;
    let host = config.host().split(':').next()?;
    // A local address is for tests; the viewer refuses it under another name.
    (!matches!(host, "127.0.0.1" | "localhost"))
        .then(|| format!("--host-resolver-rules=MAP {host} ~NOTFOUND"))
}

fn push_unique(target: &mut Vec<String>, feature: &str) {
    let trimmed = feature.trim();
    if !trimmed.is_empty() && !target.iter().any(|existing| existing == trimmed) {
        target.push(trimmed.to_owned());
    }
}

fn extend_features(target: &mut Vec<String>, csv: &str) {
    for item in csv.split(',') {
        push_unique(target, item);
    }
}

fn is_allowed_extra_arg(arg: &str) -> bool {
    arg != "--no-sandbox"
        && !arg.starts_with("--enable-automation")
        && !arg.starts_with("--remote-debugging-port")
        && !arg.starts_with("--headless")
        && arg != "--disable-blink-features=AutomationControlled"
}

#[cfg(test)]
#[path = "args_tests.rs"]
mod tests;

pub(super) fn malloc_env() -> Vec<(&'static str, String)> {
    [
        ("MALLOC_ARENA_MAX", "2"),
        ("MALLOC_TRIM_THRESHOLD_", "65536"),
        ("MALLOC_MMAP_THRESHOLD_", "65536"),
        ("MALLOC_TOP_PAD_", "65536"),
    ]
    .into_iter()
    .map(|(k, d)| (k, std::env::var(k).unwrap_or_else(|_| d.into())))
    .collect()
}
