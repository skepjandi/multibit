//! `eq.*` methods: glue over `multibit-eq`, which owns the audio relay and all state.

use super::Module;
use multibit_eq::EqService;
use serde_json::Value;

pub struct Eq {
    service: EqService,
}

impl Eq {
    pub fn new() -> Self {
        Self {
            service: EqService::new(),
        }
    }
}

impl Default for Eq {
    fn default() -> Self {
        Self::new()
    }
}

impl Module for Eq {
    fn handle(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        self.service.handle(method, params)
    }

    /// Closes the audio streams.
    fn shutdown(&self) {
        self.service.shutdown();
    }
}
