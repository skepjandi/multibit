//! Shared protocol and request dispatch for the openwindow daemon, CLI and UI.
//!
//! Wire format: newline-delimited JSON over a per-user local socket. One [`Request`] per
//! line in, one [`Response`] per line out.

pub mod engine;
pub mod hotkeys;
pub mod ipc;
pub mod modules;
pub mod protocol;
pub mod service;

pub use protocol::{Request, Response};
pub use service::Service;
