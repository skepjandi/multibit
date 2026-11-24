//! The OS clipboard behind a small trait so the service is testable without a display.

/// Text access to the system clipboard. Implementations may be `!Send` (NSPasteboard), so the
/// service creates and uses one only on its worker thread.
pub trait ClipboardBackend {
    /// Current text, or `None` when the clipboard is empty, holds a non-text format, or is
    /// momentarily locked by another process.
    fn read_text(&mut self) -> Result<Option<String>, String>;
    fn write_text(&mut self, text: &str) -> Result<(), String>;
}

/// Builds a backend on the worker thread. Fails when there is no clipboard to talk to (for
/// example Linux without a display); the service retries.
pub type BackendFactory = Box<dyn Fn() -> Result<Box<dyn ClipboardBackend>, String> + Send>;

struct SystemClipboard(arboard::Clipboard);

impl ClipboardBackend for SystemClipboard {
    fn read_text(&mut self) -> Result<Option<String>, String> {
        match self.0.get_text() {
            Ok(text) => Ok(Some(text)),
            // Empty, an image/file list, or another process holds the Win32 clipboard open.
            Err(arboard::Error::ContentNotAvailable | arboard::Error::ClipboardOccupied) => {
                Ok(None)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    // On X11 and Wayland the owning process serves the selection; arboard keeps a handler
    // thread alive for as long as this `Clipboard` lives, which is the daemon's lifetime.
    fn write_text(&mut self, text: &str) -> Result<(), String> {
        self.0.set_text(text).map_err(|e| e.to_string())
    }
}

/// The real clipboard of the current session.
pub fn system() -> Result<Box<dyn ClipboardBackend>, String> {
    arboard::Clipboard::new()
        .map(|c| Box::new(SystemClipboard(c)) as Box<dyn ClipboardBackend>)
        .map_err(|e| format!("clipboard unavailable: {e}"))
}
