//! macOS: `NSWorkspace setDesktopImageURL:forScreen:options:error:` through objc2.
//!
//! Chosen over `osascript`/System Events because it needs no Automation (TCC) prompt, has no
//! string escaping surface, supports per-screen targeting and real scaling options, and
//! reports errors as `NSError`. `NSScreen`/`NSWorkspace` are read/set from the calling thread;
//! both calls are thread-safe in practice (the same pattern is used by command line tools).

use super::{DisplayWallpaper, StaticBackend};
use crate::{Mode, WallpaperError};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSScreen, NSWorkspace, NSWorkspaceDesktopImageAllowClippingKey,
    NSWorkspaceDesktopImageScalingKey,
};
use objc2_foundation::{MainThreadMarker, NSDictionary, NSNumber, NSString, NSURL};
use std::path::{Path, PathBuf};

pub struct MacBackend;

// NSImageScaling raw values.
const SCALE_PROPORTIONALLY_UP_OR_DOWN: usize = 3;
const SCALE_AXES_INDEPENDENTLY: usize = 1;
const SCALE_NONE: usize = 2;

fn screens() -> Vec<Retained<NSScreen>> {
    // SAFETY: NSScreen.screens is a read-only query that AppKit allows off the main thread
    // in practice; the marker only satisfies the binding's signature.
    let mtm = unsafe { MainThreadMarker::new_unchecked() };
    let array = NSScreen::screens(mtm);
    (0..array.count()).map(|i| array.objectAtIndex(i)).collect()
}

/// (NSImageScaling, allow clipping). macOS has no tiling option.
fn scaling(mode: Mode) -> Result<(usize, bool), WallpaperError> {
    match mode {
        Mode::Fill => Ok((SCALE_PROPORTIONALLY_UP_OR_DOWN, true)),
        Mode::Fit => Ok((SCALE_PROPORTIONALLY_UP_OR_DOWN, false)),
        Mode::Stretch => Ok((SCALE_AXES_INDEPENDENTLY, true)),
        Mode::Center => Ok((SCALE_NONE, true)),
        Mode::Tile => Err(WallpaperError::Unsupported(
            "macOS cannot tile desktop pictures; use fill, fit, stretch or center".into(),
        )),
    }
}

impl StaticBackend for MacBackend {
    fn set(&self, path: &Path, display: Option<u64>, mode: Mode) -> Result<(), WallpaperError> {
        let (scale, clip) = scaling(mode)?;
        let all = screens();
        let targets: Vec<Retained<NSScreen>> = match display {
            None => all.clone(),
            Some(i) => vec![usize::try_from(i)
                .ok()
                .and_then(|i| all.get(i).cloned())
                .ok_or_else(|| WallpaperError::NotFound(format!("display {i}")))?],
        };
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        let scaling_obj: Retained<AnyObject> = NSNumber::new_usize(scale)
            .into_super()
            .into_super()
            .into_super();
        let clip_obj: Retained<AnyObject> = NSNumber::new_bool(clip)
            .into_super()
            .into_super()
            .into_super();
        // SAFETY: the statics are valid NSString constants exported by AppKit.
        let keys = unsafe {
            [
                NSWorkspaceDesktopImageScalingKey,
                NSWorkspaceDesktopImageAllowClippingKey,
            ]
        };
        let options = NSDictionary::from_retained_objects(&keys, &[scaling_obj, clip_obj]);
        let workspace = NSWorkspace::sharedWorkspace();
        for screen in targets {
            // SAFETY: valid url, screen and options dictionary.
            unsafe {
                workspace.setDesktopImageURL_forScreen_options_error(&url, &screen, &options)
            }
            .map_err(|e| {
                WallpaperError::Backend(format!(
                    "setting the desktop picture failed: {}",
                    e.localizedDescription()
                ))
            })?;
        }
        Ok(())
    }

    fn get(&self) -> Result<Vec<DisplayWallpaper>, WallpaperError> {
        let workspace = NSWorkspace::sharedWorkspace();
        Ok(screens()
            .into_iter()
            .enumerate()
            .map(|(i, screen)| DisplayWallpaper {
                id: i as u64,
                path: workspace
                    .desktopImageURLForScreen(&screen)
                    .and_then(|url| url.path())
                    .map(|p| PathBuf::from(p.to_string())),
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_is_an_error_and_others_map() {
        assert!(scaling(Mode::Tile).is_err());
        assert_eq!(scaling(Mode::Fill).unwrap(), (3, true));
        assert_eq!(scaling(Mode::Fit).unwrap(), (3, false));
        assert_eq!(scaling(Mode::Stretch).unwrap().0, 1);
        assert_eq!(scaling(Mode::Center).unwrap().0, 2);
    }
}
