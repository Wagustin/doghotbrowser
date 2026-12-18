mod browser;
mod handlers;
mod settings;
mod startup;

pub(crate) use handlers::CdpAdapter;
pub(crate) use startup::serve;
