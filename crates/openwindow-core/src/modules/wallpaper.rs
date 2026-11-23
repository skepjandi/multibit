//! `wallpaper.*` methods: thin glue over `openwindow-wallpaper`.

use super::Module;
use openwindow_wallpaper::WallpaperService;
use serde_json::Value;

pub struct Wallpaper {
    service: WallpaperService,
}

impl Wallpaper {
    pub fn new() -> Self {
        Self {
            service: WallpaperService::new(),
        }
    }
}

impl Default for Wallpaper {
    fn default() -> Self {
        Self::new()
    }
}

impl Module for Wallpaper {
    fn handle(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        self.service.handle(method, params)
    }

    /// Stops the rotation thread and every `openwindow-live` child.
    fn shutdown(&self) {
        self.service.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_wallpaper_namespace_is_handled() {
        let module = Wallpaper::new();
        assert!(module.handle("windows.list", &Value::Null).is_none());
        let scenes = module
            .handle("wallpaper.live.scenes", &Value::Null)
            .and_then(Result::ok)
            .unwrap_or_default();
        assert!(scenes.as_array().is_some_and(|s| s.len() >= 3));
        module.shutdown();
    }
}
