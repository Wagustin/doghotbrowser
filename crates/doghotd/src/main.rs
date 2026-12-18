mod auth;
mod ctl;
mod http;
mod mcp;
// The daemon loop is wired in wave 6; keep this wave's tested adapter available.
#[allow(dead_code)]
mod rest;
mod rfb;
mod supervisor;

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("doghot {}", env!("CARGO_PKG_VERSION"));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reports_package_version() {
        assert_eq!(env!("CARGO_PKG_VERSION"), "0.0.1");
    }
}
