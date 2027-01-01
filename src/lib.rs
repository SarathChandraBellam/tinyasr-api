pub mod dictation;
mod model;

#[cfg(feature = "api")]
mod server;
#[cfg(feature = "api")]
pub use server::handle;
