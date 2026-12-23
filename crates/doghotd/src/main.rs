mod actions;
mod auth;
mod code;
mod ctl;
mod guard;
mod http;
mod mcp;
mod meminfo;
mod rest;
mod rest_runtime;
mod rfb;
mod service;
mod supervisor;
mod vault;
mod vnc;
mod web;

use std::{
    io::{Read, Write},
    net::TcpStream,
    time::Duration,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("ctl") => {
            if let Err(error) = ctl::run(&args[1..]) {
                eprintln!("doghot ctl: {error}");
                std::process::exit(1);
            }
        }
        Some("serve") => {
            let config = args
                .windows(2)
                .find(|pair| pair[0] == "--config")
                .map(|pair| pair[1].as_str())
                .unwrap_or("doghot.toml");
            if let Err(error) = service::serve(config) {
                eprintln!("doghot serve: {error}");
                std::process::exit(1);
            }
        }
        Some("healthz") => {
            if let Err(error) = run_healthz() {
                eprintln!("doghot healthz: {error}");
                std::process::exit(1);
            }
        }
        #[cfg(feature = "code-js")]
        Some("js-worker") => {
            if let Err(error) = code::bridge::run_worker() {
                eprintln!("doghot js-worker: {error}");
                std::process::exit(1);
            }
        }
        Some("hash-password") => {
            if let Err(error) = run_hash_password() {
                eprintln!("doghot hash-password: {error}");
                std::process::exit(1);
            }
        }
        Some("--version") => println!("doghot {}", env!("CARGO_PKG_VERSION")),
        _ => {
            eprintln!("usage: doghot serve [--config doghot.toml] | doghot ctl <action> | doghot healthz | doghot hash-password | doghot --version");
            std::process::exit(2);
        }
    }
}

/// Reads one password from stdin and prints the value for
/// `DOGHOT_VIEWER_PASSWORD_HASH`.
fn run_hash_password() -> Result<(), String> {
    eprintln!("Type the password and press Enter:");
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    println!(
        "{}",
        guard::handoff::hash_password(line.trim_end_matches(['\r', '\n']))?
    );
    Ok(())
}

fn run_healthz() -> Result<(), String> {
    let addr = std::env::var("DOGHOT_HTTP_ADDR")
        .or_else(|_| std::env::var("DOGHOT_LISTEN"))
        .unwrap_or_else(|_| "127.0.0.1:7300".into());
    let port = addr.rsplit(':').next().unwrap_or("7300");
    let target = format!("127.0.0.1:{port}");
    let mut stream = TcpStream::connect_timeout(
        &target.parse().map_err(|e| format!("{e}"))?,
        Duration::from_secs(2),
    )
    .map_err(|e| format!("connect {target}: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    stream
        .write_all(
            format!("GET /healthz HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .map_err(|e| format!("write: {e}"))?;
    let mut buf = [0_u8; 64];
    let n = stream.read(&mut buf).map_err(|e| format!("read: {e}"))?;
    let head = String::from_utf8_lossy(&buf[..n]);
    if head.starts_with("HTTP/1.1 200") || head.starts_with("HTTP/1.0 200") {
        Ok(())
    } else {
        Err(format!(
            "unexpected response: {}",
            head.lines().next().unwrap_or("")
        ))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reports_package_version() {
        assert_eq!(env!("CARGO_PKG_VERSION"), "1.0.0");
    }
}
