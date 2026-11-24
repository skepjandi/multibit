//! `mouse.*` methods: glue over `openwindow-mouse`, which owns settings and the event tap.

use super::Module;
use openwindow_mouse::MouseService;
use serde_json::Value;

pub struct Mouse {
    service: MouseService,
}

impl Mouse {
    pub fn new() -> Self {
        Self {
            service: MouseService::new(),
        }
    }
}

impl Default for Mouse {
    fn default() -> Self {
        Self::new()
    }
}

impl Module for Mouse {
    fn handle(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        self.service.handle(method, params)
    }

    fn shutdown(&self) {
        self.service.shutdown();
    }
}
