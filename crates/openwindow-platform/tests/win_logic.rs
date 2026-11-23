//! Runs the pure Windows-backend logic (and its unit tests) on every host OS.
//!
//! `src/win_logic.rs` is included by path because the crate only compiles the `windows`
//! module on Windows; it resolves `crate::Rect` through this re-export.
// Not every helper is exercised by the tests of a given host; the Windows backend uses them.
#![allow(dead_code)]

pub use openwindow_platform::Rect;

#[path = "../src/win_logic.rs"]
mod win_logic;
