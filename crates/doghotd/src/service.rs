mod handlers;
mod settings;
mod startup;

pub(crate) use handlers::CdpAdapter;
pub use startup::serve;
