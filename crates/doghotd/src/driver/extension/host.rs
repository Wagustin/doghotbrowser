//! The native messaging host Chromium starts for our extension. It only copies
//! bytes between the browser and the daemon's socket.
use std::{
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
};

/// Messages have no line breaks, so each piece is flushed.
fn copy(mut from: impl Read, mut to: impl Write) -> std::io::Result<()> {
    let mut buffer = [0_u8; 16 * 1024];
    loop {
        let read = from.read(&mut buffer)?;
        if read == 0 {
            return Ok(());
        }
        to.write_all(&buffer[..read])?;
        to.flush()?;
    }
}

pub(crate) fn run() -> Result<(), String> {
    let state = std::env::var_os("DOGHOT_STATE_DIR").map(PathBuf::from);
    let path = state
        .unwrap_or_else(|| "/data/state".into())
        .join(super::SOCKET);
    let daemon = UnixStream::connect(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let to_daemon = daemon.try_clone().map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let _ = copy(std::io::stdin().lock(), to_daemon);
        std::process::exit(0);
    });
    copy(daemon, std::io::stdout().lock()).map_err(|e| e.to_string())?;
    std::process::exit(0);
}
