use std::{collections::VecDeque, path::PathBuf, process::{Child, Command, Stdio}, time::{Duration, Instant}};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("failed to start Chromium: {0}")]
    Spawn(#[from] std::io::Error),
    #[error("profile directory is not writable: {0}")]
    Profile(PathBuf),
}
pub type Result<T> = std::result::Result<T, Error>;

pub trait Notifier: Send + Sync {
    fn notify(&self, message: &str);
}

#[derive(Clone, Debug)]
pub struct ChromiumConfig {
    pub binary: PathBuf,
    pub profile: PathBuf,
    pub display: String,
    pub width: u32,
    pub height: u32,
    pub extra_args: Vec<String>,
}

pub struct BrowserSupervisor {
    cfg: ChromiumConfig,
    notifier: Option<Box<dyn Notifier>>,
    deaths: VecDeque<Instant>,
    child: Option<Child>,
    retry: u32,
}

impl BrowserSupervisor {
    pub fn new(cfg: ChromiumConfig, notifier: Option<Box<dyn Notifier>>) -> Self {
        Self { cfg, notifier, deaths: VecDeque::new(), child: None, retry: 0 }
    }

    pub fn launch(&mut self) -> Result<()> {
        std::fs::create_dir_all(&self.cfg.profile)?;
        if !profile_writable(&self.cfg.profile) { return Err(Error::Profile(self.cfg.profile.clone())); }
        let mut command = Command::new(&self.cfg.binary);
        command.args(chromium_args(&self.cfg))
            .env("DISPLAY", &self.cfg.display)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        self.child = Some(command.spawn()?);
        Ok(())
    }

    pub fn is_running(&mut self) -> bool {
        self.child.as_mut().is_some_and(|child| matches!(child.try_wait(), Ok(None)))
    }

    pub fn child_id(&self) -> Option<u32> { self.child.as_ref().map(Child::id) }

    pub fn record_exit(&mut self, now: Instant) -> Duration {
        self.child.take();
        self.deaths.push_back(now);
        while self.deaths.front().is_some_and(|time| now.duration_since(*time) > Duration::from_secs(600)) {
            self.deaths.pop_front();
        }
        if self.deaths.len() >= 5 {
            if let Some(notifier) = &self.notifier {
                notifier.notify("Chromium has exited five times within ten minutes");
            }
            self.deaths.clear();
        }
        let delay = Duration::from_secs(1u64 << self.retry.min(5));
        self.retry = self.retry.saturating_add(1);
        delay
    }

    pub fn restart_after_exit(&mut self, now: Instant) -> Result<()> {
        std::thread::sleep(self.record_exit(now));
        self.launch()
    }

    pub fn profile_writable(&self) -> bool { profile_writable(&self.cfg.profile) }
}

fn profile_writable(path: &std::path::Path) -> bool {
    let probe = path.join(".doghot-write-check");
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(file) => { drop(file); let _ = std::fs::remove_file(probe); true }
        Err(_) => false,
    }
}

fn chromium_args(cfg: &ChromiumConfig) -> Vec<String> {
    let mut args = vec![
        format!("--user-data-dir={}", cfg.profile.display()),
        "--remote-debugging-pipe".into(),
        format!("--window-position=0,0"),
        format!("--window-size={},{}", cfg.width, cfg.height),
        "--restore-last-session".into(),
        "--disable-background-timer-throttling".into(),
        "--disable-backgrounding-occluded-windows".into(),
        "--disable-renderer-backgrounding".into(),
    ];
    args.extend(cfg.extra_args.iter().filter(|arg| arg != "--no-sandbox" && !arg.starts_with("--enable-automation")).cloned());
    args
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chromium_flags_preserve_security_and_window_requirements() {
        let cfg = ChromiumConfig { binary: "chromium".into(), profile: "/tmp/profile".into(), display: ":0".into(), width: 1280, height: 800, extra_args: vec!["--no-sandbox".into(), "--enable-automation".into()] };
        let args = chromium_args(&cfg);
        assert!(args.contains(&"--remote-debugging-pipe".into()));
        assert!(args.contains(&"--window-position=0,0".into()));
        assert!(args.contains(&"--window-size=1280,800".into()));
        assert!(args.contains(&"--restore-last-session".into()));
        assert!(!args.iter().any(|a| a == "--no-sandbox" || a == "--enable-automation"));
    }
}
