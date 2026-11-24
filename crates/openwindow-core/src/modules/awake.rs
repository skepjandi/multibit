//! `awake.*` methods: glue over `openwindow-awake`, which owns the worker and all state.

use super::Module;
use openwindow_awake::AwakeService;
use serde_json::Value;

pub struct Awake {
    service: AwakeService,
}

impl Awake {
    pub fn new() -> Self {
        Self {
            service: AwakeService::new(),
        }
    }
}

impl Default for Awake {
    fn default() -> Self {
        Self::new()
    }
}

impl Module for Awake {
    fn handle(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        self.service.handle(method, params)
    }

    /// Releases every power request so the machine may sleep again.
    fn shutdown(&self) {
        self.service.shutdown();
    }
}
