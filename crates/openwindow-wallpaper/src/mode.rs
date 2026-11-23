//! Scaling modes shared by static and live wallpapers.

use crate::WallpaperError;
use serde::{Deserialize, Serialize};
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Cover the display, cropping the overflow (aspect ratio kept).
    #[default]
    Fill,
    /// Fit entirely inside the display, letterboxed (aspect ratio kept).
    Fit,
    /// Stretch to the display, ignoring aspect ratio.
    Stretch,
    /// Original size, centered.
    Center,
    /// Repeat at original size.
    Tile,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Fill => "fill",
            Mode::Fit => "fit",
            Mode::Stretch => "stretch",
            Mode::Center => "center",
            Mode::Tile => "tile",
        }
    }
}

impl FromStr for Mode {
    type Err = WallpaperError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "fill" => Ok(Mode::Fill),
            "fit" => Ok(Mode::Fit),
            "stretch" => Ok(Mode::Stretch),
            "center" => Ok(Mode::Center),
            "tile" => Ok(Mode::Tile),
            other => Err(WallpaperError::InvalidArgument(format!(
                "unknown mode `{other}` (expected fill, fit, stretch, center or tile)"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        for m in [
            Mode::Fill,
            Mode::Fit,
            Mode::Stretch,
            Mode::Center,
            Mode::Tile,
        ] {
            assert_eq!(m.as_str().parse::<Mode>().unwrap(), m);
        }
        assert!("zoom".parse::<Mode>().is_err());
    }
}
