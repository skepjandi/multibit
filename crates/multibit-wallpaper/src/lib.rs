//! Wallpaper manager: static wallpapers per OS, the media library, rotation, and
//! supervision of the `multibit-live` renderer. See `docs/wiki/wallpaper.md`.

pub mod backend;
mod error;
pub mod library;
pub mod live;
pub mod media;
mod mode;
pub mod online;
pub mod rotation;
mod service;

pub use backend::{DisplayWallpaper, StaticBackend};
pub use error::WallpaperError;
pub use library::{Item, Library};
pub use media::{MediaKind, Scene, SCENES};
pub use mode::Mode;
pub use service::WallpaperService;
