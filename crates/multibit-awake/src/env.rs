//! What the machine looks like right now: the input to trigger evaluation.
//!
//! [`Probe::read`] fills only the parts named in [`Needs`]; everything else stays at its
//! default. A part the OS cannot report is listed in [`Environment::unsupported`] with the
//! reason, never silently reported as "nothing found".

use serde::Serialize;
use std::collections::BTreeMap;

/// Which parts of [`Environment`] a caller wants. Probes are costly (`system_profiler`,
/// `nmcli`, ...), so only what an enabled trigger or an open picker needs is read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Needs {
    pub apps: bool,
    pub frontmost: bool,
    pub battery: bool,
    pub cpu: bool,
    pub ips: bool,
    pub volumes: bool,
    pub displays: bool,
    pub usb: bool,
    pub bluetooth: bool,
    pub wifi: bool,
    pub vpn: bool,
    pub audio: bool,
    /// Partial-download files in the directories given to [`Probe::read`].
    pub downloads: bool,
}

impl Needs {
    pub fn all() -> Self {
        Self {
            apps: true,
            frontmost: true,
            battery: true,
            cpu: true,
            ips: true,
            volumes: true,
            displays: true,
            usb: true,
            bluetooth: true,
            wifi: true,
            vpn: true,
            audio: true,
            downloads: true,
        }
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            apps: self.apps || other.apps,
            frontmost: self.frontmost || other.frontmost,
            battery: self.battery || other.battery,
            cpu: self.cpu || other.cpu,
            ips: self.ips || other.ips,
            volumes: self.volumes || other.volumes,
            displays: self.displays || other.displays,
            usb: self.usb || other.usb,
            bluetooth: self.bluetooth || other.bluetooth,
            wifi: self.wifi || other.wifi,
            vpn: self.vpn || other.vpn,
            audio: self.audio || other.audio,
            downloads: self.downloads || other.downloads,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct BatteryState {
    pub percent: f32,
    /// Battery is actively charging (false when full on AC).
    pub charging: bool,
    /// The AC adapter is connected (true when full on AC too).
    pub ac: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Volume {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct AudioOutput {
    pub name: String,
    /// Wired or Bluetooth headphones / headset (not the built-in speakers or a display).
    pub headphones: bool,
    /// Built-in speakers (`false` for HDMI, USB, Bluetooth, headphones).
    pub builtin: bool,
    /// The output currently selected by the system.
    pub active: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Environment {
    /// Names of running user-visible applications and processes (`Xcode`, `firefox`, ...).
    pub apps: Vec<String>,
    /// Application owning the frontmost window.
    pub frontmost: Option<String>,
    /// `None` on desktops without a battery or adapter information.
    pub battery: Option<BatteryState>,
    /// Global CPU utilization 0-100.
    pub cpu_percent: f32,
    /// IPv4 and IPv6 addresses of every interface that is up, loopback excluded.
    pub ips: Vec<String>,
    pub volumes: Vec<Volume>,
    /// Number of attached displays that are not the built-in one.
    pub external_displays: u32,
    /// Product names of attached USB devices (hubs and root controllers excluded).
    pub usb: Vec<String>,
    /// Names of currently connected Bluetooth devices.
    pub bluetooth: Vec<String>,
    /// SSID of the Wi-Fi network the machine is joined to.
    pub wifi: Option<String>,
    /// Names of connected VPN services / tunnels.
    pub vpn: Vec<String>,
    pub audio: Vec<AudioOutput>,
    /// Newest modification time (Unix ms) of any partial-download file per watched directory.
    pub download_activity_ms: BTreeMap<String, u64>,
    /// Field name (`wifi`, `usb`, ...) -> why this OS or session cannot report it.
    pub unsupported: BTreeMap<String, String>,
}

/// Reads the machine state. The daemon uses [`crate::probe::SystemProbe`]; tests use fakes.
pub trait Probe: Send {
    /// `download_dirs` are scanned only when `needs.downloads` is set.
    fn read(&mut self, needs: Needs, download_dirs: &[std::path::PathBuf]) -> Environment;
}
