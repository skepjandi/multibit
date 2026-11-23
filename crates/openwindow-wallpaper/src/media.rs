//! Media classification and the built-in live scene catalogue.

use serde::Serialize;
use std::path::Path;

/// Prefix of built-in scene ids (`scene:aurora`).
pub const SCENE_PREFIX: &str = "scene:";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    Image,
    Video,
    Gif,
    /// A built-in QML/ShaderEffect scene; never a file.
    Scene,
}

const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "bmp", "webp", "tif", "tiff", "heic"];
const VIDEO_EXTS: &[&str] = &["mp4", "mov", "webm", "mkv", "m4v", "avi"];

/// Classifies a file by extension. Scenes are not files, see [`classify_source`].
pub fn classify_path(path: &Path) -> Option<MediaKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if ext == "gif" {
        Some(MediaKind::Gif)
    } else if IMAGE_EXTS.contains(&ext.as_str()) {
        Some(MediaKind::Image)
    } else if VIDEO_EXTS.contains(&ext.as_str()) {
        Some(MediaKind::Video)
    } else {
        None
    }
}

/// Classifies a live-wallpaper source: a built-in scene id or a file path.
pub fn classify_source(source: &str) -> Option<MediaKind> {
    if source.starts_with(SCENE_PREFIX) {
        is_scene(source).then_some(MediaKind::Scene)
    } else {
        classify_path(Path::new(source))
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Scene {
    pub id: &'static str,
    pub name: &'static str,
}

/// Scenes implemented by `openwindow-live` (`live/qml/scenes`).
pub const SCENES: &[Scene] = &[
    Scene {
        id: "scene:aurora",
        name: "Aurora",
    },
    Scene {
        id: "scene:matrix",
        name: "Matrix rain",
    },
    Scene {
        id: "scene:waves",
        name: "Waves",
    },
];

pub fn is_scene(id: &str) -> bool {
    SCENES.iter().any(|s| s.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_by_extension_case_insensitively() {
        assert_eq!(classify_path(Path::new("/a/b.PNG")), Some(MediaKind::Image));
        assert_eq!(classify_path(Path::new("x.jpeg")), Some(MediaKind::Image));
        assert_eq!(classify_path(Path::new("x.mkv")), Some(MediaKind::Video));
        assert_eq!(classify_path(Path::new("x.Gif")), Some(MediaKind::Gif));
        assert_eq!(classify_path(Path::new("x.txt")), None);
        assert_eq!(classify_path(Path::new("noext")), None);
    }

    #[test]
    fn scenes_are_only_known_ids() {
        assert_eq!(classify_source("scene:aurora"), Some(MediaKind::Scene));
        assert_eq!(classify_source("scene:nope"), None);
        assert_eq!(classify_source("/x/y.mp4"), Some(MediaKind::Video));
    }
}
