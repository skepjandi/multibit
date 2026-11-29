//! Feature modules plugged into [`crate::Service`]. Each module owns a method namespace.

use serde_json::Value;

pub mod awake;
pub mod cleaner;
pub mod clipboard;
pub mod downloads;
pub mod eq;
pub mod keyboard;
pub mod menubar;
pub mod mouse;
pub mod setup;
pub mod system;
pub mod update;
pub mod wallpaper;

pub trait Module: Send + Sync {
    /// `None` when `method` is not in this module's namespace; otherwise the call's result.
    fn handle(&self, method: &str, params: &Value) -> Option<Result<Value, String>>;

    /// Called once on daemon shutdown (stop children, flush state).
    fn shutdown(&self) {}
}

pub fn all() -> Vec<Box<dyn Module>> {
    vec![
        Box::new(awake::Awake::new()),
        Box::new(clipboard::Clipboard::new()),
        Box::new(downloads::Downloads::new()),
        Box::new(eq::Eq::new()),
        Box::new(keyboard::Keyboard::new()),
        Box::new(wallpaper::Wallpaper::new()),
        Box::new(system::System::new()),
        Box::new(menubar::Menubar::new()),
        Box::new(cleaner::Cleaner::new()),
        Box::new(mouse::Mouse::new()),
        Box::new(setup::Setup::new()),
        Box::new(update::Update::new()),
    ]
}
