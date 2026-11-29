//! `update.*` methods: thin glue over `multibit-update`, which owns the release check and install.

use super::Module;
use multibit_update::UpdateService;
use serde_json::Value;

pub struct Update {
    service: UpdateService,
}

impl Update {
    pub fn new() -> Self {
        Self {
            service: UpdateService::new(),
        }
    }
}

impl Default for Update {
    fn default() -> Self {
        Self::new()
    }
}

impl Module for Update {
    fn handle(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        self.service.handle(method, params)
    }

    /// Stops the background check.
    fn shutdown(&self) {
        self.service.shutdown();
    }
}
