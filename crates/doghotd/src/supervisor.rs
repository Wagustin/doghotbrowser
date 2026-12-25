use crate::driver::{self, DriverHandle, Kind};
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader},
    os::fd::FromRawFd,
    os::unix::process::CommandExt,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use thiserror::Error;

mod args;
mod features;
mod util;
pub use args::{chromium_args, ChromiumConfig};
use util::{cdp_pipes, profile_writable};

#[derive(Debug, Error)]
pub enum Error {
    #[error("failed to start Chromium: {0}")]
    Spawn(#[from] std::io::Error),
    #[error("profile directory is not writable: {0}")]
    Profile(std::path::PathBuf),
    #[error("failed to create CDP pipe: {0}")]
    Pipe(std::io::Error),
}
pub type Result<T> = std::result::Result<T, Error>;

pub trait Notifier: Send + Sync {
    fn notify(&self, message: &str);
}

pub struct BrowserSupervisor {
    cfg: ChromiumConfig,
    notifier: Option<Box<dyn Notifier>>,
    deaths: VecDeque<Instant>,
    child: Option<Child>,
    driver: Option<DriverHandle>,
    /// Only for the computer driver; must outlive its Chromium.
    session_bus: Option<driver::computer::SessionBus>,
    retry: u32,
}

impl BrowserSupervisor {
    pub fn new(cfg: ChromiumConfig, notifier: Option<Box<dyn Notifier>>) -> Self {
        Self {
            cfg,
            notifier,
            deaths: VecDeque::new(),
            child: None,
            driver: None,
            session_bus: None,
            retry: 0,
        }
    }

    pub async fn launch(&mut self) -> Result<()> {
        std::fs::create_dir_all(&self.cfg.profile)?;
        if !profile_writable(&self.cfg.profile) {
            return Err(Error::Profile(self.cfg.profile.clone()));
        }
        match self.cfg.driver {
            Kind::Computer => return self.launch_computer(),
            Kind::Extension => return self.launch_extension(),
            Kind::Cdp => {}
        }
        let (to_chrome, from_chrome) = cdp_pipes().map_err(Error::Pipe)?;
        let mut command = Command::new(&self.cfg.binary);
        command
            .args(chromium_args(&self.cfg))
            .env("DISPLAY", &self.cfg.display)
            .envs(args::malloc_env())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let child_fds = [to_chrome.0, from_chrome.1];
        let all_fds = [to_chrome.0, to_chrome.1, from_chrome.0, from_chrome.1];
        let memory_merge = self.cfg.opts.memory_merge;
        // SAFETY: only async-signal-safe dup2/close/prctl calls run between fork and exec.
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
                #[cfg(target_os = "linux")]
                if memory_merge {
                    let _ = libc::prctl(67, 1, 0, 0, 0);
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
        self.log_stderr();
        // SAFETY: parent closes child ends and takes exclusive ownership of remaining fds.
        unsafe {
            libc::close(to_chrome.0);
            libc::close(from_chrome.1);
        }
        let read = unsafe { std::fs::File::from_raw_fd(from_chrome.0) };
        let write = unsafe { std::fs::File::from_raw_fd(to_chrome.1) };
        self.driver = Some(driver::cdp::from_pipe(
            tokio::fs::File::from_std(read),
            tokio::fs::File::from_std(write),
        ));
        Ok(())
    }

    /// Starts Chromium with its accessibility tree on and no debugging channel.
    fn launch_computer(&mut self) -> Result<()> {
        driver::computer::set_download_dir(
            &self.cfg.profile,
            &crate::service::browser::download_dir(),
        )?;
        // No page is left that could still read what was attached.
        let _ = std::fs::remove_dir_all(crate::service::browser::staging_dir());
        let bus = driver::computer::SessionBus::start()?;
        let driver =
            driver::computer::new(&self.cfg, &bus.address).map_err(std::io::Error::other)?;
        let child = Command::new(&self.cfg.binary)
            .args(driver::computer::args(&self.cfg))
            .env("DISPLAY", &self.cfg.display)
            .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
            .env("ACCESSIBILITY_ENABLED", "1")
            // Without it Chromium loses file names that are not plain ASCII.
            .env("LC_CTYPE", "C.UTF-8")
            .envs(args::malloc_env())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        self.child = Some(child);
        self.log_stderr();
        self.session_bus = Some(bus);
        self.driver = Some(driver);
        Ok(())
    }

    /// Starts Chromium with our extension and no debugging channel.
    fn launch_extension(&mut self) -> Result<()> {
        driver::computer::set_download_dir(
            &self.cfg.profile,
            &crate::service::browser::download_dir(),
        )?;
        let state = crate::service::browser::state_dir();
        let driver = driver::extension::new(&self.cfg, &state).map_err(std::io::Error::other)?;
        let child = Command::new(&self.cfg.binary)
            .args(driver::extension::args(&self.cfg))
            .env("DISPLAY", &self.cfg.display)
            // Chromium hands it to the native host, which finds the socket there.
            .env("DOGHOT_STATE_DIR", &state)
            .env("LC_CTYPE", "C.UTF-8")
            .envs(args::malloc_env())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        driver.started(child.id());
        self.child = Some(child);
        self.log_stderr();
        self.driver = Some(driver);
        Ok(())
    }

    fn log_stderr(&mut self) {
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
    }

    pub fn is_running(&mut self) -> bool {
        self.child
            .as_mut()
            .is_some_and(|child| matches!(child.try_wait(), Ok(None)))
    }

    pub fn child_id(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }

    pub fn driver(&self) -> Option<&DriverHandle> {
        self.driver.as_ref()
    }

    #[cfg(test)]
    pub fn death_count(&self) -> usize {
        self.deaths.len()
    }

    /// Stops Chromium cleanly for hibernation without recording a crash exit.
    pub async fn shutdown_graceful(&mut self, timeout: Duration) {
        // Held until Chromium is gone.
        let _session_bus = self.session_bus.take();
        let driver = self.driver.take();
        let Some(mut child) = self.child.take() else {
            return;
        };
        // A regular quit writes recent cookies to disk; a signal may not.
        if let (Some(driver), Ok(None)) = (driver, child.try_wait()) {
            let quit = driver.close();
            let _ = tokio::time::timeout(Duration::from_secs(2), quit).await;
            let deadline = Instant::now() + timeout;
            while Instant::now() < deadline && matches!(child.try_wait(), Ok(None)) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        if matches!(child.try_wait(), Ok(None)) {
            if !self.cfg.driver.uses_cdp() {
                eprintln!("doghot: Chromium did not quit when asked; sending SIGTERM");
            }
            let pid = child.id() as libc::pid_t;
            // SAFETY: pid belongs to our direct child process and SIGTERM is graceful.
            unsafe {
                libc::kill(pid, libc::SIGTERM);
            }
            let deadline = Instant::now() + timeout;
            while Instant::now() < deadline {
                if !matches!(child.try_wait(), Ok(None)) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            let _ = child.kill();
            let _ = child.wait();
        }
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

#[cfg(test)]
#[path = "supervisor/tests.rs"]
mod tests;
