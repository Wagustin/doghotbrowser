//! Embedded pure-Rust Code Mode (`searchTools`, `query`, `execute`).
pub mod bridge;
pub mod catalog;
pub(crate) mod effect;
#[cfg(feature = "code-js")]
pub mod js;
#[cfg(feature = "code-js")]
mod js_helpers;
pub mod mode;
pub(crate) mod recipes;
pub(crate) mod select;
mod view_json;
pub(crate) mod wait;

pub use mode::ServerMode;
