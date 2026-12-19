pub(crate) mod browser;
mod handlers;
mod monitor;
mod settings;
mod startup;

pub(crate) use handlers::CdpAdapter;
pub(crate) use startup::serve;
