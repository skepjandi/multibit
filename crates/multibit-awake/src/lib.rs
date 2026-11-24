//! Keep-awake sessions and triggers (the Amphetamine feature set). See `docs/wiki/awake.md`.

mod drive_alive;
mod engine;
pub mod env;
mod eval;
pub mod platform;
pub mod probe;
mod service;
pub mod spec;
mod store;

pub use service::{AwakeService, Clock};
