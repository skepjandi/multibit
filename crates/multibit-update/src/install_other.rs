//! Self-install exists only for the macOS app bundle. Elsewhere the update check still works
//! and points at the release page.

use crate::UpdateError;
use std::path::{Path, PathBuf};

fn unsupported() -> UpdateError {
    UpdateError::Unsupported(
        "automatic install is only available for the macOS app; download the new version from the release page"
            .into(),
    )
}

pub fn target() -> Result<PathBuf, UpdateError> {
    Err(unsupported())
}

pub fn stage(
    _dmg: &Path,
    _target: &Path,
    _version: &str,
    _work: &Path,
) -> Result<PathBuf, UpdateError> {
    Err(unsupported())
}

pub fn apply(
    _target: &Path,
    _staged: &Path,
    _work: &Path,
    _ui_pid: u32,
) -> Result<(), UpdateError> {
    Err(unsupported())
}
