pub(crate) mod browser;
mod guard_http;
mod handlers;
mod monitor;
mod settings;
mod startup;
mod viewer;

pub(crate) use handlers::CdpAdapter;
pub(crate) use startup::serve;
