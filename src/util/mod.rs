pub mod config;
pub mod disks;
pub mod logging;
pub mod perms;

pub use logging::init_logging;

/// Application version, sourced from Cargo.toml at compile time.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
