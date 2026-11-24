//! Mouse customization (the Mac Mouse Fix idea): smooth scrolling, button remapping, gestures
//! from mouse buttons, per-app settings and pointer tuning.
//!
//! - [`model`]: settings, validation, per-app resolution (pure).
//! - [`scroll`]: smooth-scroll engine (pure, time passed in).
//! - [`buttons`]: button/gesture state machine (pure, time passed in).
//! - [`backend`]: the OS trait; `macos` is the `CGEventTap` implementation.
//! - [`service`]: `mouse.*` JSON methods, persistence.

pub mod backend;
pub mod buttons;
#[cfg(target_os = "macos")]
mod macos;
pub mod model;
pub mod scroll;
pub mod service;
mod store;

pub use backend::{
    system, BackendFactory, BackendStatus, CapturedButton, MouseBackend, RunningApp,
};
pub use model::*;
pub use service::MouseService;
