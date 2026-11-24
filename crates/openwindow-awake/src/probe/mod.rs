//! [`SystemProbe`]: the real [`Probe`] backed by the OS.
//!
//! Fast fields are recomputed on every call; slow ones (external commands) are cached for
//! [`SLOW_TTL`]. A field the OS cannot report lands in `Environment::unsupported`.

mod cmd;
// Parsers and sysfs readers are compiled on every OS so their tests run on any host, but
// each OS only calls a subset of them.
#[allow(dead_code)]
mod fsprobe;
#[allow(dead_code)]
mod parse;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as os;
#[cfg(target_os = "macos")]
use macos as os;
#[cfg(windows)]
use windows as os;

/// No backend for this OS: every OS-specific field reports unsupported.
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod os {
    use crate::env::{AudioOutput, BatteryState};

    const MSG: &str = "not supported on this operating system";
    pub fn battery() -> Result<Option<BatteryState>, String> {
        Err(MSG.into())
    }
    pub fn displays() -> Result<u32, String> {
        Err(MSG.into())
    }
    pub fn usb() -> Result<Vec<String>, String> {
        Err(MSG.into())
    }
    pub fn bluetooth() -> Result<Vec<String>, String> {
        Err(MSG.into())
    }
    pub fn wifi() -> Result<Option<String>, String> {
        Err(MSG.into())
    }
    pub fn vpn() -> Result<Vec<String>, String> {
        Err(MSG.into())
    }
    pub fn audio() -> Result<Vec<AudioOutput>, String> {
        Err(MSG.into())
    }
}

use crate::env::{AudioOutput, Environment, Needs, Probe, Volume};
use openwindow_platform::WindowBackend;
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use sysinfo::{
    Disks, Networks, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind,
    MINIMUM_CPU_UPDATE_INTERVAL,
};

const SLOW_TTL: Duration = Duration::from_secs(10);

/// Last result of a slow probe and when it was taken.
struct Slow<T>(Option<(Instant, Result<T, String>)>);

impl<T: Clone> Slow<T> {
    fn new() -> Self {
        Self(None)
    }

    fn get(&mut self, read: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        if let Some((at, value)) = &self.0 {
            if at.elapsed() < SLOW_TTL {
                return value.clone();
            }
        }
        let value = read();
        self.0 = Some((Instant::now(), value.clone()));
        value
    }
}

pub struct SystemProbe {
    sys: System,
    backend: Box<dyn WindowBackend>,
    cpu_last_refresh: Instant,
    cpu_percent: f32,
    cpu_measured: bool,
    displays: Slow<u32>,
    usb: Slow<Vec<String>>,
    bluetooth: Slow<Vec<String>>,
    wifi: Slow<Option<String>>,
    vpn: Slow<Vec<String>>,
    audio: Slow<Vec<AudioOutput>>,
}

impl SystemProbe {
    pub fn new() -> Self {
        let mut sys = System::new();
        // Baseline for the first CPU delta.
        sys.refresh_cpu_usage();
        Self {
            sys,
            backend: openwindow_platform::default_backend(),
            cpu_last_refresh: Instant::now(),
            cpu_percent: 0.0,
            cpu_measured: false,
            displays: Slow::new(),
            usb: Slow::new(),
            bluetooth: Slow::new(),
            wifi: Slow::new(),
            vpn: Slow::new(),
            audio: Slow::new(),
        }
    }

    fn read_apps(&mut self) -> Vec<String> {
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
        );
        let mut names = BTreeSet::new();
        for process in self.sys.processes().values() {
            names.extend(parse::app_names(
                &process.name().to_string_lossy(),
                process.exe(),
            ));
        }
        names.into_iter().collect()
    }

    fn read_cpu(&mut self) -> f32 {
        if !self.cpu_measured {
            // The first sample needs a full interval after the baseline taken in `new`.
            if let Some(wait) =
                MINIMUM_CPU_UPDATE_INTERVAL.checked_sub(self.cpu_last_refresh.elapsed())
            {
                std::thread::sleep(wait);
            }
        }
        if self.cpu_last_refresh.elapsed() >= MINIMUM_CPU_UPDATE_INTERVAL {
            self.sys.refresh_cpu_usage();
            self.cpu_last_refresh = Instant::now();
            self.cpu_percent = self.sys.global_cpu_usage();
            self.cpu_measured = true;
        }
        self.cpu_percent
    }

    fn read_frontmost(&self) -> Result<Option<String>, String> {
        #[cfg(target_os = "macos")]
        match os::frontmost() {
            // lsappinfo is the only source that ignores overlay windows; fall back if absent.
            Err(e) if e.ends_with("not found") => {}
            other => return other,
        }
        let windows = self.backend.list_windows().map_err(|e| e.to_string())?;
        Ok(windows.into_iter().find(|w| w.on_screen).map(|w| w.app))
    }
}

impl Default for SystemProbe {
    fn default() -> Self {
        Self::new()
    }
}

fn is_link_local_v6(ip: &std::net::Ipv6Addr) -> bool {
    ip.segments()[0] & 0xffc0 == 0xfe80
}

fn read_ips() -> Vec<String> {
    let networks = Networks::new_with_refreshed_list();
    let mut ips = BTreeSet::new();
    for (name, data) in &networks {
        #[cfg(target_os = "linux")]
        if !fsprobe::interface_is_up(std::path::Path::new("/sys/class/net"), name) {
            continue;
        }
        #[cfg(not(target_os = "linux"))]
        let _ = name;
        for net in data.ip_networks() {
            let skip = match net.addr {
                IpAddr::V4(a) => a.is_loopback() || a.is_unspecified(),
                IpAddr::V6(a) => a.is_loopback() || a.is_unspecified() || is_link_local_v6(&a),
            };
            if !skip {
                ips.insert(net.addr.to_string());
            }
        }
    }
    ips.into_iter().collect()
}

fn read_volumes() -> Vec<Volume> {
    let disks = Disks::new_with_refreshed_list();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for disk in &disks {
        let mount = disk.mount_point().to_string_lossy().into_owned();
        if !parse::is_user_volume(&disk.file_system().to_string_lossy(), &mount)
            || !seen.insert(mount.clone())
        {
            continue;
        }
        out.push(Volume {
            name: parse::volume_name(&disk.name().to_string_lossy(), &mount),
            path: mount,
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Unwraps a probe result, recording the reason under `field` when it failed.
fn settle<T>(
    unsupported: &mut BTreeMap<String, String>,
    field: &str,
    result: Result<T, String>,
) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(reason) => {
            unsupported.insert(field.to_string(), reason);
            None
        }
    }
}

impl Probe for SystemProbe {
    fn read(&mut self, needs: Needs, download_dirs: &[PathBuf]) -> Environment {
        let mut env = Environment::default();
        let mut unsupported = BTreeMap::new();

        if needs.frontmost {
            let r = self.read_frontmost();
            env.frontmost = settle(&mut unsupported, "frontmost", r).flatten();
        }
        if needs.battery {
            env.battery = settle(&mut unsupported, "battery", os::battery()).flatten();
        }
        if needs.displays {
            let r = self.displays.get(os::displays);
            env.external_displays = settle(&mut unsupported, "displays", r).unwrap_or(0);
        }
        if needs.usb {
            let r = self.usb.get(os::usb);
            env.usb = settle(&mut unsupported, "usb", r).unwrap_or_default();
        }
        if needs.bluetooth {
            let r = self.bluetooth.get(os::bluetooth);
            env.bluetooth = settle(&mut unsupported, "bluetooth", r).unwrap_or_default();
        }
        if needs.wifi {
            let r = self.wifi.get(os::wifi);
            env.wifi = settle(&mut unsupported, "wifi", r).flatten();
        }
        if needs.vpn {
            let r = self.vpn.get(os::vpn);
            env.vpn = settle(&mut unsupported, "vpn", r).unwrap_or_default();
        }
        if needs.audio {
            let r = self.audio.get(os::audio);
            env.audio = settle(&mut unsupported, "audio", r).unwrap_or_default();
        }
        env.unsupported = unsupported;

        if needs.apps {
            env.apps = self.read_apps();
        }
        if needs.cpu {
            env.cpu_percent = self.read_cpu();
        }
        if needs.ips {
            env.ips = read_ips();
        }
        if needs.volumes {
            env.volumes = read_volumes();
        }
        if needs.downloads {
            for dir in download_dirs {
                if let Some(ms) = fsprobe::newest_partial_download(dir) {
                    env.download_activity_ms
                        .insert(dir.display().to_string(), ms);
                }
            }
        }
        env
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_cache_reuses_value_within_ttl() {
        let mut slot: Slow<u32> = Slow::new();
        assert_eq!(slot.get(|| Ok(1)), Ok(1));
        assert_eq!(slot.get(|| Ok(2)), Ok(1));
        let mut failing: Slow<u32> = Slow::new();
        assert_eq!(failing.get(|| Err("boom".into())), Err("boom".into()));
        assert_eq!(failing.get(|| Ok(5)), Err("boom".into()));
    }

    #[test]
    fn empty_needs_fills_nothing() {
        let mut probe = SystemProbe::new();
        let env = probe.read(Needs::default(), &[PathBuf::from("/nonexistent")]);
        assert_eq!(env, Environment::default());
    }

    #[test]
    fn downloads_use_given_dirs_only_when_needed() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("a.crdownload"), "x").expect("write");
        let mut probe = SystemProbe::new();
        let dirs = [dir.path().to_path_buf()];
        let off = probe.read(Needs::default(), &dirs);
        assert!(off.download_activity_ms.is_empty());
        let on = probe.read(
            Needs {
                downloads: true,
                ..Needs::default()
            },
            &dirs,
        );
        assert!(on
            .download_activity_ms
            .contains_key(&dir.path().display().to_string()));
    }

    #[test]
    #[ignore = "prints host state; run with --ignored --nocapture"]
    fn smoke_print_host_environment() {
        let mut probe = SystemProbe::new();
        std::thread::sleep(Duration::from_millis(300));
        let env = probe.read(Needs::all(), &[]);
        println!("{env:#?}");
    }
}
