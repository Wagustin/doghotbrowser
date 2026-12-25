pub mod capture;
pub mod input;
pub mod jpeg;
pub mod keys;
pub mod server;
pub mod windows;

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    #[test]
    fn reports_package_version() {
        assert_eq!(super::version(), env!("CARGO_PKG_VERSION"));
    }
}
