//! Keyboard remapping (the Karabiner-Elements idea): the daemon intercepts key and pointer-button
//! events, runs them through user rules and posts the result.
//!
//! - [`keys`]: `karabiner.json` key / modifier names <-> HID-usage [`openwindow_platform::Key`].
//! - [`compile`]: rule JSON -> typed manipulators (anything unsupported becomes a warning).
//! - [`Engine`]: the pure state machine (simple -> complex -> Fn stages), driven by events and a
//!   millisecond clock; fully unit-testable.
//! - [`model`]: the on-disk `keyboard.json` (Karabiner-compatible profile layout).
//! - [`KeyboardService`]: the `keyboard.*` JSON methods, the OS backend thread and the helper
//!   threads (frontmost-application polling, host actions).

pub mod compile;
mod engine;
pub mod keys;
mod keys_table;
pub mod model;
mod service;

pub use engine::{Context, Engine, HostAction, Output, EMERGENCY_HOLD_MS};
pub use service::KeyboardService;
