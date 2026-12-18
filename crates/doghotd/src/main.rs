mod actions;
mod auth;
mod ctl;
mod http;
mod mcp;
mod rest;
mod rest_runtime;
mod rfb;
mod supervisor;
mod vnc;
mod web;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("ctl") {
        if let Err(error) = ctl::run(&args[1..]) {
            eprintln!("doghot ctl: {error}");
            std::process::exit(1);
        }
    } else if args.first().map(String::as_str) == Some("serve") {
        let config = args
            .windows(2)
            .find(|pair| pair[0] == "--config")
            .map(|pair| pair[1].as_str())
            .unwrap_or("doghot.toml");
        if let Err(error) = service::serve(config) {
            eprintln!("doghot serve: {error}");
            std::process::exit(1);
        }
    } else if args.first().map(String::as_str) == Some("--version") {
        println!("doghot {}", env!("CARGO_PKG_VERSION"));
    } else {
        eprintln!(
            "usage: doghot serve [--config doghot.toml] | doghot ctl <action> | doghot --version"
        );
        std::process::exit(2);
    }
}

mod service;

#[cfg(test)]
mod tests {
    #[test]
    fn reports_package_version() {
        assert_eq!(env!("CARGO_PKG_VERSION"), "0.0.1");
    }
}
