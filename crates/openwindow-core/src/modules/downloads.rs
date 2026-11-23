//! `downloads.*` methods: glue over `openwindow-downloads`, which owns the runtime and state.

use super::Module;
use openwindow_downloads::DownloadsService;
use serde_json::Value;

pub struct Downloads {
    service: DownloadsService,
}

impl Downloads {
    pub fn new() -> Self {
        Self {
            service: DownloadsService::new(),
        }
    }
}

impl Default for Downloads {
    fn default() -> Self {
        Self::new()
    }
}

impl Module for Downloads {
    fn handle(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        self.service.handle(method, params)
    }

    /// Stops every transfer and saves resume state.
    fn shutdown(&self) {
        self.service.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openwindow_downloads::{Config, DownloadsService};
    use serde_json::json;

    fn module() -> (Downloads, std::path::PathBuf) {
        static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ow-downloads-core-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let cfg = Config::new(dir.join("state"), dir.join("dl"));
        (
            Downloads {
                service: DownloadsService::with_config(cfg),
            },
            dir,
        )
    }

    #[test]
    fn only_the_downloads_namespace_is_handled() {
        let (module, _dir) = module();
        assert!(module.handle("windows.list", &Value::Null).is_none());
        let list = module
            .handle("downloads.list", &Value::Null)
            .and_then(Result::ok);
        assert_eq!(list, Some(json!([])));
        module.shutdown();
        let _ = std::fs::remove_dir_all(&_dir);
    }

    #[test]
    fn bad_requests_are_typed_errors() {
        let (module, _dir) = module();
        let err = module
            .handle("downloads.add", &json!({ "url": "file:///etc/passwd" }))
            .and_then(Result::err)
            .unwrap_or_default();
        assert!(err.contains("unsupported URL scheme"), "{err}");
        let err = module
            .handle("downloads.get", &json!({ "id": "nope" }))
            .and_then(Result::err)
            .unwrap_or_default();
        assert!(err.contains("no such download"), "{err}");
        assert!(module
            .handle("downloads.add", &json!({}))
            .is_some_and(|r| r.is_err()));
        module.shutdown();
        let _ = std::fs::remove_dir_all(&_dir);
    }
}
