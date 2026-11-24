//! `clipboard.*` methods: glue over `openwindow-clipboard`, which owns the watcher and history.

use super::Module;
use openwindow_clipboard::ClipboardService;
use serde_json::Value;

pub struct Clipboard {
    service: ClipboardService,
}

impl Clipboard {
    pub fn new() -> Self {
        Self {
            service: ClipboardService::new(),
        }
    }
}

impl Default for Clipboard {
    fn default() -> Self {
        Self::new()
    }
}

impl Module for Clipboard {
    fn handle(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        self.service.handle(method, params)
    }

    fn shutdown(&self) {
        self.service.shutdown();
    }
}
