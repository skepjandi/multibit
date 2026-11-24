//! Clipboard history (the Maccy / Ditto / CopyQ idea): the daemon watches the system clipboard,
//! keeps a searchable, pinnable, persisted list of copied text and can put any entry back.
//!
//! - [`History`]: pure list logic (dedupe, pin, limit, search).
//! - [`Store`]: atomic, owner-only JSON persistence.
//! - [`ClipboardBackend`]: the OS clipboard, owned by one worker thread inside
//!   [`ClipboardService`], which also serves the `clipboard.*` JSON methods.

mod backend;
mod history;
mod service;
mod store;

pub use backend::{system, BackendFactory, ClipboardBackend};
pub use history::{Entry, History, MAX_ENTRY_BYTES, MAX_ITEMS_LIMIT};
pub use service::{ClipboardService, Options};
pub use store::{Store, StoreError};
