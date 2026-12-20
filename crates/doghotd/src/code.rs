//! Embedded pure-Rust Code Mode (`searchTools`, `query`, `execute`).
pub mod bridge;
pub mod catalog;
#[cfg(feature = "code-js")]
pub mod js;
pub mod mode;
mod view_json;

pub use mode::ServerMode;
