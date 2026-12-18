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
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("ctl") {
        if let Err(error) = ctl::run(&args[1..]) {
            eprintln!("doghot ctl: {error}");
            std::process::exit(1);
        }
    } else if args.first().map(String::as_str) == Some("serve-mcp") {
        if let Err(error) = mcp::serve("127.0.0.1:7300") {
            eprintln!("doghot MCP: {error}");
            std::process::exit(1);
        }
    } else if args.first().map(String::as_str) == Some("--version") {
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
