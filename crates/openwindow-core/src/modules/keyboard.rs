//! `keyboard.*` methods: glue over `openwindow-keyboard`, which owns the remapping engine.

use super::Module;
use openwindow_keyboard::KeyboardService;
use serde_json::Value;

pub struct Keyboard {
    service: KeyboardService,
}

impl Keyboard {
    pub fn new() -> Self {
        Self {
            service: KeyboardService::new(),
        }
    }
}

impl Default for Keyboard {
    fn default() -> Self {
        Self::new()
    }
}

impl Module for Keyboard {
    fn handle(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        self.service.handle(method, params)
    }

    fn shutdown(&self) {
        self.service.shutdown();
    }
}
