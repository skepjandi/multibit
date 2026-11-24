//! Filesystem-backed probes: Linux sysfs readers (rooted at a parameter so tests can use a
//! tempdir) and the partial-download scanner.

use super::parse::{self, PowerSupply};
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

fn sorted_entries(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    paths.sort();
    Ok(paths)
}

fn read_trimmed(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
}

/// `/sys/class/power_supply`.
pub fn read_power_supplies(root: &Path) -> io::Result<Vec<PowerSupply>> {
    Ok(sorted_entries(root)?
        .iter()
        .map(|p| PowerSupply {
            kind: read_trimmed(&p.join("type")).unwrap_or_default(),
            status: read_trimmed(&p.join("status")).unwrap_or_default(),
            capacity: read_trimmed(&p.join("capacity")).and_then(|s| s.parse().ok()),
            online: read_trimmed(&p.join("online")).map(|s| s == "1"),
        })
        .collect())
}

/// `/sys/class/drm`: connected connectors that are not an internal panel.
pub fn count_drm_external(root: &Path) -> io::Result<u32> {
    let mut count = 0;
    for path in sorted_entries(root)? {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with("card") || !parse::drm_connector_is_external(name) {
            continue;
        }
        if read_trimmed(&path.join("status")).as_deref() == Some("connected") {
            count += 1;
        }
    }
    Ok(count)
}

/// `/sys/bus/usb/devices`: product names of attached non-hub devices.
pub fn read_usb_products(root: &Path) -> io::Result<Vec<String>> {
    Ok(sorted_entries(root)?
        .iter()
        .filter_map(|p| read_trimmed(&p.join("product")))
        .filter_map(|product| parse::usb_product_name(&product))
        .collect())
}

/// `/sys/class/net`: tunnel-like interfaces that are up.
pub fn read_tunnel_interfaces(root: &Path) -> io::Result<Vec<String>> {
    Ok(sorted_entries(root)?
        .iter()
        .filter_map(|p| {
            let name = p.file_name()?.to_str()?;
            if !parse::is_tunnel_interface(name) {
                return None;
            }
            let state = read_trimmed(&p.join("operstate"))?;
            parse::operstate_is_up(&state).then(|| name.to_string())
        })
        .collect())
}

/// Whether `/sys/class/net/<name>` reports the interface as not down. Unknown counts as up.
pub fn interface_is_up(root: &Path, name: &str) -> bool {
    read_trimmed(&root.join(name).join("operstate")).map_or(true, |s| parse::operstate_is_up(&s))
}

const PARTIAL_SUFFIXES: &[&str] = &[
    ".crdownload",
    ".part",
    ".download",
    ".partial",
    ".opdownload",
];

fn is_partial(name: &std::ffi::OsStr) -> bool {
    let lower = name.to_string_lossy().to_ascii_lowercase();
    PARTIAL_SUFFIXES.iter().any(|s| lower.ends_with(s))
}

fn mtime_ms(meta: &std::fs::Metadata) -> Option<u64> {
    let d = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(d.as_millis()).ok()
}

/// Newest mtime (Unix ms) of a partial-download entry directly in `dir` or one level inside
/// a subdirectory (Safari's `.download` is a bundle). Symlinks are never followed.
pub fn newest_partial_download(dir: &Path) -> Option<u64> {
    let mut newest: Option<u64> = None;
    let mut note = |ms: Option<u64>| {
        if let Some(ms) = ms {
            newest = Some(newest.map_or(ms, |n| n.max(ms)));
        }
    };
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            continue;
        }
        let partial = is_partial(&entry.file_name());
        if partial {
            note(entry.metadata().ok().and_then(|m| mtime_ms(&m)));
        }
        if !kind.is_dir() {
            continue;
        }
        let Ok(children) = std::fs::read_dir(entry.path()) else {
            continue;
        };
        for child in children.flatten() {
            let Ok(child_kind) = child.file_type() else {
                continue;
            };
            if child_kind.is_symlink() {
                continue;
            }
            // A partial bundle is active while anything inside it changes.
            if partial || is_partial(&child.file_name()) {
                note(child.metadata().ok().and_then(|m| mtime_ms(&m)));
            }
        }
    }
    newest
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(root: &Path, rel: &str, content: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }

    #[test]
    fn power_supply_sysfs() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "AC/type", "Mains\n");
        write(dir.path(), "AC/online", "1\n");
        write(dir.path(), "BAT0/type", "Battery\n");
        write(dir.path(), "BAT0/status", "Charging\n");
        write(dir.path(), "BAT0/capacity", "77\n");
        let supplies = read_power_supplies(dir.path()).unwrap();
        assert_eq!(
            parse::battery_from_supplies(&supplies),
            Some(crate::env::BatteryState {
                percent: 77.0,
                charging: true,
                ac: true
            })
        );
        assert!(read_power_supplies(&dir.path().join("missing")).is_err());
    }

    #[test]
    fn drm_sysfs() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "card0-eDP-1/status", "connected\n");
        write(dir.path(), "card0-HDMI-A-1/status", "connected\n");
        write(dir.path(), "card0-HDMI-A-2/status", "disconnected\n");
        write(dir.path(), "card0-DP-1/status", "connected\n");
        write(dir.path(), "version", "x");
        assert_eq!(count_drm_external(dir.path()).unwrap(), 2);
    }

    #[test]
    fn usb_sysfs() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "usb1/product", "xHCI Host Controller\n");
        write(dir.path(), "1-1/product", "USB2.0 Hub\n");
        write(dir.path(), "1-1.2/product", "YubiKey\n");
        write(dir.path(), "1-1.2:1.0/bInterfaceClass", "03\n");
        assert_eq!(read_usb_products(dir.path()).unwrap(), vec!["YubiKey"]);
    }

    #[test]
    fn tunnel_sysfs() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "wg0/operstate", "unknown\n");
        write(dir.path(), "tun0/operstate", "down\n");
        write(dir.path(), "eth0/operstate", "up\n");
        assert_eq!(read_tunnel_interfaces(dir.path()).unwrap(), vec!["wg0"]);
        assert!(interface_is_up(dir.path(), "eth0"));
        assert!(!interface_is_up(dir.path(), "tun0"));
        assert!(interface_is_up(dir.path(), "absent"));
    }

    #[test]
    fn downloads_flat_and_bundle() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(newest_partial_download(dir.path()), None);
        write(dir.path(), "done.zip", "x");
        assert_eq!(newest_partial_download(dir.path()), None);
        write(dir.path(), "movie.mp4.CRDOWNLOAD", "x");
        assert!(newest_partial_download(dir.path()).is_some());

        let safari = tempfile::tempdir().unwrap();
        write(safari.path(), "Big.dmg.download/Info.plist", "x");
        assert!(newest_partial_download(safari.path()).is_some());

        let nested = tempfile::tempdir().unwrap();
        write(nested.path(), "folder/file.part", "x");
        assert!(newest_partial_download(nested.path()).is_some());
        let too_deep = tempfile::tempdir().unwrap();
        write(too_deep.path(), "a/b/file.part", "x");
        assert_eq!(newest_partial_download(too_deep.path()), None);

        assert_eq!(newest_partial_download(&dir.path().join("missing")), None);
    }

    #[cfg(unix)]
    #[test]
    fn downloads_ignore_symlinks() {
        let outside = tempfile::tempdir().unwrap();
        write(outside.path(), "x.part", "x");
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("link")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("x.part"), dir.path().join("y.part"))
            .unwrap();
        assert_eq!(newest_partial_download(dir.path()), None);
    }
}
