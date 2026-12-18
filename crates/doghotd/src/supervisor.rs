use doghot_cdp::{Allowlist, CdpClient};
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader},
    os::fd::{FromRawFd, RawFd},
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("failed to start Chromium: {0}")]
    Spawn(#[from] std::io::Error),
    #[error("profile directory is not writable: {0}")]
    Profile(PathBuf),
    #[error("failed to create CDP pipe: {0}")]
    Pipe(std::io::Error),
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
    cdp: Option<CdpClient>,
    retry: u32,
}

impl BrowserSupervisor {
    pub fn new(cfg: ChromiumConfig, notifier: Option<Box<dyn Notifier>>) -> Self {
        Self {
            cfg,
            notifier,
            deaths: VecDeque::new(),
            child: None,
            cdp: None,
            retry: 0,
        }
    }

    pub async fn launch(&mut self) -> Result<()> {
        std::fs::create_dir_all(&self.cfg.profile)?;
        if !profile_writable(&self.cfg.profile) {
            return Err(Error::Profile(self.cfg.profile.clone()));
        }
        let (to_chrome, from_chrome) = cdp_pipes().map_err(Error::Pipe)?;
        let mut command = Command::new(&self.cfg.binary);
        command
            .args(chromium_args(&self.cfg))
            .env("DISPLAY", &self.cfg.display)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        // Chromium reads commands from fd 3 and writes responses to fd 4.
        let child_fds = [to_chrome.0, from_chrome.1];
        let all_fds = [to_chrome.0, to_chrome.1, from_chrome.0, from_chrome.1];
        // Chromium requires its private debugging protocol on descriptors 3 and 4.
        // SAFETY: only async-signal-safe dup2/close calls run between fork and exec.
        unsafe {
            command.pre_exec(move || {
                if libc::dup2(child_fds[0], 3) == -1 || libc::dup2(child_fds[1], 4) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                for fd in all_fds {
                    if fd != 3 && fd != 4 {
                        libc::close(fd);
                    }
                }
                Ok(())
            });
        }
        self.child = Some(command.spawn()?);
        if let Some(child) = self.child.as_ref() {
            let fd3 = std::fs::read_link(format!("/proc/{}/fd/3", child.id()));
            let fd4 = std::fs::read_link(format!("/proc/{}/fd/4", child.id()));
            eprintln!(
                "chromium: spawned pid={} fd3={fd3:?} fd4={fd4:?}",
                child.id()
            );
        }
        if let Some(stderr) = self.child.as_mut().and_then(|child| child.stderr.take()) {
            std::thread::spawn(move || {
                for line in BufReader::new(stderr)
                    .lines()
                    .map_while(std::result::Result::ok)
                {
                    eprintln!("chromium: {line}");
                }
            });
        }
        // Parent owns only the command writer and response reader.
        unsafe {
            libc::close(to_chrome.0);
            libc::close(from_chrome.1);
        }
        let read = unsafe { std::fs::File::from_raw_fd(from_chrome.0) };
        let write = unsafe { std::fs::File::from_raw_fd(to_chrome.1) };
        self.cdp = Some(CdpClient::from_pipe(
            tokio::fs::File::from_std(read),
            tokio::fs::File::from_std(write),
            Allowlist,
        ));
        Ok(())
    }

    pub fn is_running(&mut self) -> bool {
        self.child
            .as_mut()
            .is_some_and(|child| matches!(child.try_wait(), Ok(None)))
    }

    pub fn child_id(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }
    pub fn cdp(&self) -> Option<&CdpClient> {
        self.cdp.as_ref()
    }

    pub fn record_exit(&mut self, now: Instant) -> Duration {
        self.child.take();
        self.deaths.push_back(now);
        while self
            .deaths
            .front()
            .is_some_and(|time| now.duration_since(*time) > Duration::from_secs(600))
        {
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

    pub async fn restart_after_exit(&mut self, now: Instant) -> Result<()> {
        tokio::time::sleep(self.record_exit(now)).await;
        self.launch().await
    }
}

fn cdp_pipes() -> std::io::Result<((RawFd, RawFd), (RawFd, RawFd))> {
    let mut incoming = [-1; 2];
    let mut outgoing = [-1; 2];
    // SAFETY: both arrays have room for the two descriptors returned by pipe(2).
    if unsafe { libc::pipe(incoming.as_mut_ptr()) } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: same as above; clean up the first pipe if creating the second fails.
    if unsafe { libc::pipe(outgoing.as_mut_ptr()) } == -1 {
        let error = std::io::Error::last_os_error();
        unsafe {
            libc::close(incoming[0]);
            libc::close(incoming[1]);
        }
        return Err(error);
    }
    Ok(((incoming[0], incoming[1]), (outgoing[0], outgoing[1])))
}

fn profile_writable(path: &std::path::Path) -> bool {
    let probe = path.join(".doghot-write-check");
    if std::fs::write(&probe, []).is_err() {
        return false;
    }
    std::fs::remove_file(probe).is_ok()
}

fn chromium_args(cfg: &ChromiumConfig) -> Vec<String> {
    let mut args = vec![
        format!("--user-data-dir={}", cfg.profile.display()),
        "--remote-debugging-pipe".into(),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--window-position=0,0".into(),
        format!("--window-size={},{}", cfg.width, cfg.height),
        "--restore-last-session".into(),
        "--disable-background-timer-throttling".into(),
        "--disable-backgrounding-occluded-windows".into(),
        "--disable-renderer-backgrounding".into(),
    ];
    args.extend(
        cfg.extra_args
            .iter()
            .filter(|arg| arg.as_str() != "--no-sandbox" && !arg.starts_with("--enable-automation"))
            .cloned(),
    );
    args
}
