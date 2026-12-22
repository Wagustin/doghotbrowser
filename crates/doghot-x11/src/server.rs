use std::{
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Child, Command, Stdio},
};

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    InvalidConfig(String),
}
impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug)]
pub struct XvncConfig {
    pub display: String,
    pub socket: PathBuf,
    pub width: u32,
    pub height: u32,
    pub depth: u8,
}

pub struct XvncServer {
    child: Child,
    display: String,
    socket: PathBuf,
}

impl XvncServer {
    pub fn spawn(cfg: &XvncConfig) -> Result<Self> {
        if cfg.display.is_empty()
            || !cfg.display.starts_with(':')
            || cfg.display[1..].contains(|c: char| !c.is_ascii_digit())
        {
            return Err(Error::InvalidConfig("display must look like :N".into()));
        }
        if let Some(parent) = cfg.socket.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let child = Command::new("Xvnc")
            .arg(&cfg.display)
            .arg("-rfbunixpath")
            .arg(&cfg.socket)
            .arg("-localhost")
            // Unix socket only: no TCP RFB port, not even on loopback.
            .arg("-rfbport")
            .arg("-1")
            .arg("-geometry")
            .arg(format!("{}x{}", cfg.width, cfg.height))
            .arg("-depth")
            .arg(cfg.depth.to_string())
            .arg("-ac")
            .arg("-extension")
            .arg("GLX")
            .arg("-extension")
            .arg("COMPOSITE")
            .arg("-SecurityTypes")
            .arg("None")
            .arg("-FrameRate")
            .arg("30")
            .env(
                "MALLOC_ARENA_MAX",
                std::env::var("MALLOC_ARENA_MAX").unwrap_or_else(|_| "2".into()),
            )
            .env(
                "MALLOC_TRIM_THRESHOLD_",
                std::env::var("MALLOC_TRIM_THRESHOLD_").unwrap_or_else(|_| "65536".into()),
            )
            .env(
                "MALLOC_MMAP_THRESHOLD_",
                std::env::var("MALLOC_MMAP_THRESHOLD_").unwrap_or_else(|_| "65536".into()),
            )
            .env(
                "MALLOC_TOP_PAD_",
                std::env::var("MALLOC_TOP_PAD_").unwrap_or_else(|_| "65536".into()),
            )
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut child = child;
        if let Some(stderr) = child.stderr.take() {
            std::thread::spawn(move || {
                for line in BufReader::new(stderr)
                    .lines()
                    .map_while(std::result::Result::ok)
                {
                    eprintln!("xvnc: {line}");
                }
            });
        }
        Ok(Self {
            child,
            display: cfg.display.clone(),
            socket: cfg.socket.clone(),
        })
    }

    pub fn display_name(&self) -> &str {
        &self.display
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn socket_path(&self) -> &std::path::Path {
        &self.socket
    }

    /// Stops Xvnc and cleans stale X11 lock files and the RFB Unix socket.
    pub fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        clean_x11_locks(&self.display, &self.socket);
    }
}

pub fn clean_x11_locks(display: &str, socket: &std::path::Path) {
    if let Some(num) = display.strip_prefix(':').filter(|n| !n.is_empty()) {
        let _ = std::fs::remove_file(format!("/tmp/.X{num}-lock"));
        let _ = std::fs::remove_file(format!("/tmp/.X11-unix/X{num}"));
    }
    let _ = std::fs::remove_file(socket);
}

impl Drop for XvncServer {
    fn drop(&mut self) {
        self.stop();
    }
}
