//! Pure text parsers for command and sysfs output. They are compiled on every OS so the
//! fixtures in the tests run on any host; each OS module only calls the ones it needs.

use crate::env::{AudioOutput, BatteryState};
use serde_json::Value;

fn parse_json(text: &str, what: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|e| format!("{what} returned invalid JSON: {e}"))
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| haystack.contains(n))
}

/// Undoes the `\:` and `\\` escapes of `nmcli -t` output.
fn nmcli_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some(next) => out.push(next),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

// ---- battery ----

/// `pmset -g batt`. `None` when there is no internal battery line.
pub fn parse_pmset_batt(text: &str) -> Option<BatteryState> {
    let ac = text
        .lines()
        .next()
        .is_some_and(|l| l.contains("'AC Power'"));
    let line = text.lines().find(|l| l.contains("InternalBattery"))?;
    let pct_end = line.find('%')?;
    let digits: String = line[..pct_end]
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let percent: f32 = digits.parse().ok()?;
    let state = line[pct_end + 1..]
        .trim_start_matches(';')
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    Some(BatteryState {
        percent,
        charging: state == "charging" || state == "finishing charge",
        ac,
    })
}

/// One `/sys/class/power_supply/*` entry.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PowerSupply {
    pub kind: String,
    pub status: String,
    pub capacity: Option<f32>,
    pub online: Option<bool>,
}

pub fn battery_from_supplies(supplies: &[PowerSupply]) -> Option<BatteryState> {
    let battery = supplies
        .iter()
        .find(|s| s.kind.eq_ignore_ascii_case("battery") && s.capacity.is_some())?;
    let percent = battery.capacity?;
    let mut mains = supplies
        .iter()
        .filter(|s| s.kind.eq_ignore_ascii_case("mains"))
        .peekable();
    let ac = if mains.peek().is_some() {
        mains.any(|s| s.online == Some(true))
    } else {
        !battery.status.eq_ignore_ascii_case("discharging")
    };
    Some(BatteryState {
        percent,
        charging: battery.status.eq_ignore_ascii_case("charging"),
        ac,
    })
}

/// `GetSystemPowerStatus` fields. Flag 128 = no battery, 8 = charging; 255 = unknown.
pub fn battery_from_windows_status(ac_line: u8, flag: u8, percent: u8) -> Option<BatteryState> {
    if flag & 128 != 0 || percent > 100 {
        return None;
    }
    Some(BatteryState {
        percent: f32::from(percent),
        charging: flag & 8 != 0,
        ac: ac_line == 1,
    })
}

// ---- displays ----

/// `system_profiler SPDisplaysDataType -json`: attached displays that are not built in.
pub fn parse_macos_displays(text: &str) -> Result<u32, String> {
    fn walk(v: &Value, count: &mut u32) {
        match v {
            Value::Object(map) => {
                if let Some(Value::Array(displays)) = map.get("spdisplays_ndrvs") {
                    for d in displays {
                        if is_external_display(d) {
                            *count += 1;
                        }
                    }
                }
                for (k, child) in map {
                    if k != "spdisplays_ndrvs" {
                        walk(child, count);
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|i| walk(i, count)),
            _ => {}
        }
    }
    fn is_external_display(d: &Value) -> bool {
        let get = |k: &str| d.get(k).and_then(Value::as_str).unwrap_or("");
        if get("spdisplays_online") == "spdisplays_no" {
            return false;
        }
        get("spdisplays_connection_type") != "spdisplays_internal"
            && !get("spdisplays_display_type").contains("built-in")
    }
    let root = parse_json(text, "system_profiler")?;
    let mut count = 0;
    walk(&root, &mut count);
    Ok(count)
}

/// Windows has no cheap "is built-in" flag. Heuristic: on a machine with a battery the
/// laptop panel is one of the monitors, so it is not counted; a desktop counts them all.
/// A laptop used with the lid closed therefore under-counts by one.
pub fn windows_external_displays(monitors: i32, has_battery: bool) -> u32 {
    let total = u32::try_from(monitors).unwrap_or(0);
    if has_battery {
        total.saturating_sub(1)
    } else {
        total
    }
}

/// A DRM connector directory name (`card0-eDP-1`) is external unless it is an internal panel.
pub fn drm_connector_is_external(dir_name: &str) -> bool {
    let Some((_, connector)) = dir_name.split_once('-') else {
        return false;
    };
    let lower = connector.to_ascii_lowercase();
    !(lower.starts_with("edp") || lower.starts_with("lvds") || lower.starts_with("dsi"))
}

// ---- usb ----

fn usb_name_is_infrastructure(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.is_empty()
        || contains_any(&l, &["hub", "root", "controller"])
        || (l.starts_with("usb") && l.ends_with("bus"))
}

/// `system_profiler SPUSBDataType -json`.
pub fn parse_macos_usb(text: &str) -> Result<Vec<String>, String> {
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Array(items) => items.iter().for_each(|i| walk(i, out)),
            Value::Object(map) => {
                let is_bus = map.contains_key("host_controller");
                if let Some(name) = map.get("_name").and_then(Value::as_str) {
                    if !is_bus && !usb_name_is_infrastructure(name) {
                        out.push(name.trim().to_string());
                    }
                }
                if let Some(children) = map.get("_items") {
                    walk(children, out);
                }
            }
            _ => {}
        }
    }
    let root = parse_json(text, "system_profiler")?;
    let mut out = Vec::new();
    if let Some(top) = root.get("SPUSBDataType") {
        walk(top, &mut out);
    }
    Ok(out)
}

/// A sysfs `product` string; `None` for hubs and host controllers.
pub fn usb_product_name(product: &str) -> Option<String> {
    let name = product.trim();
    let l = name.to_ascii_lowercase();
    if name.is_empty() || contains_any(&l, &["hub", "host controller", "root"]) {
        None
    } else {
        Some(name.to_string())
    }
}

// ---- bluetooth ----

fn bt_is_yes(v: Option<&Value>) -> bool {
    v.and_then(Value::as_str)
        .is_some_and(|s| matches!(s, "attrib_Yes" | "Yes" | "yes" | "attrib_yes"))
}

/// `system_profiler SPBluetoothDataType -json`: connected devices only.
pub fn parse_macos_bluetooth(text: &str) -> Result<Vec<String>, String> {
    let root = parse_json(text, "system_profiler")?;
    let mut out = Vec::new();
    let Some(sections) = root.get("SPBluetoothDataType").and_then(Value::as_array) else {
        return Ok(out);
    };
    for section in sections {
        // Monterey and later: `device_connected` lists only connected devices.
        if let Some(list) = section.get("device_connected").and_then(Value::as_array) {
            for entry in list {
                if let Some(map) = entry.as_object() {
                    out.extend(map.keys().cloned());
                }
            }
        }
        // Older layout: every device under `device_title` with a per-device flag.
        if let Some(list) = section.get("device_title").and_then(Value::as_array) {
            for entry in list {
                let Some(map) = entry.as_object() else {
                    continue;
                };
                for (name, props) in map {
                    if bt_is_yes(props.get("device_isconnected"))
                        || bt_is_yes(props.get("device_connected"))
                    {
                        out.push(name.clone());
                    }
                }
            }
        }
    }
    Ok(out)
}

/// `bluetoothctl devices [Connected]`: lines `Device AA:BB:CC:DD:EE:FF Name`.
pub fn parse_bluetoothctl_devices(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let rest = l.trim().strip_prefix("Device ")?;
            let (mac, name) = rest.split_once(' ').unwrap_or((rest, ""));
            let name = if name.trim().is_empty() {
                mac
            } else {
                name.trim()
            };
            Some((mac.to_string(), name.to_string()))
        })
        .collect()
}

/// `bluetoothctl info <mac>`.
pub fn bluetoothctl_info_connected(text: &str) -> bool {
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("Connected:"))
        .any(|v| v.trim().eq_ignore_ascii_case("yes"))
}

// ---- wifi ----

/// `networksetup -listallhardwareports`: device of the Wi-Fi port.
pub fn parse_wifi_device(text: &str) -> Option<String> {
    let mut is_wifi = false;
    for line in text.lines() {
        let line = line.trim();
        if let Some(port) = line.strip_prefix("Hardware Port:") {
            let p = port.trim().to_ascii_lowercase();
            is_wifi = p == "wi-fi" || p == "airport";
        } else if is_wifi {
            if let Some(dev) = line.strip_prefix("Device:") {
                let dev = dev.trim();
                if !dev.is_empty() {
                    return Some(dev.to_string());
                }
            }
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AirportNetwork {
    Ssid(String),
    NotAssociated,
    /// macOS withheld the name (no Location Services permission).
    Redacted,
}

/// `networksetup -getairportnetwork <dev>`.
pub fn parse_airport_network(text: &str) -> Result<AirportNetwork, String> {
    let text = text.trim();
    if let Some(name) = text.strip_prefix("Current Wi-Fi Network:") {
        let name = name.trim();
        return Ok(
            if name.is_empty() || name.eq_ignore_ascii_case("<redacted>") {
                AirportNetwork::Redacted
            } else {
                AirportNetwork::Ssid(name.to_string())
            },
        );
    }
    if text.contains("not associated") {
        return Ok(AirportNetwork::NotAssociated);
    }
    Err("networksetup returned unrecognised output".to_string())
}

/// `ipconfig getifaddr <dev>`: the IPv4 address, if one is assigned.
pub fn parse_ipconfig_addr(text: &str) -> Option<String> {
    let t = text.trim();
    t.parse::<std::net::Ipv4Addr>().ok().map(|_| t.to_string())
}

/// `lsappinfo front`: the ASN of the frontmost application.
pub fn parse_lsappinfo_front(text: &str) -> Option<String> {
    let t = text.trim();
    t.starts_with("ASN:").then(|| t.to_string())
}

/// `lsappinfo info -only name <ASN>`: `"LSDisplayName"="Safari"`.
pub fn parse_lsappinfo_name(text: &str) -> Option<String> {
    let rest = text.split("\"LSDisplayName\"=").nth(1)?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let name = &rest[..rest.find('"')?];
    (!name.is_empty()).then(|| name.to_string())
}

/// `nmcli -t -f active,ssid dev wifi`.
pub fn parse_nmcli_wifi(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("yes:"))
        .map(nmcli_unescape)
        .filter(|s| !s.is_empty())
}

/// `netsh wlan show interfaces`. A missing `State` line (localised output) is accepted.
pub fn parse_netsh_wlan(text: &str) -> Option<String> {
    fn finish(ssid: &mut Option<String>, state: &mut Option<String>) -> Option<String> {
        let ssid = ssid.take();
        let state = state.take();
        let connected = state
            .as_deref()
            .map_or(true, |s| s.eq_ignore_ascii_case("connected"));
        ssid.filter(|s| !s.is_empty() && connected)
    }
    let mut ssid = None;
    let mut state = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        match key {
            "Name" => {
                if let Some(found) = finish(&mut ssid, &mut state) {
                    return Some(found);
                }
            }
            "SSID" => ssid = Some(value.to_string()),
            "State" => state = Some(value.to_string()),
            _ => {}
        }
    }
    finish(&mut ssid, &mut state)
}

// ---- vpn ----

/// `scutil --nc list`: names of `(Connected)` services.
pub fn parse_scutil_nc(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let after = &l[l.find("(Connected)")? + "(Connected)".len()..];
            let start = after.find('"')? + 1;
            let len = after[start..].find('"')?;
            Some(after[start..start + len].to_string())
        })
        .collect()
}

/// `nmcli -t -f type,name connection show --active`: vpn and wireguard connections.
pub fn parse_nmcli_vpn(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let (kind, name) = l.split_once(':')?;
            matches!(kind, "vpn" | "wireguard").then(|| nmcli_unescape(name))
        })
        .collect()
}

/// Tunnel interface names whose operstate counts as up (`tun` reports `unknown` when up).
pub fn is_tunnel_interface(name: &str) -> bool {
    ["tun", "wg", "ppp"].iter().any(|p| name.starts_with(p))
}

pub fn operstate_is_up(operstate: &str) -> bool {
    !matches!(operstate.trim(), "down" | "notpresent" | "lowerlayerdown")
}

/// `rasdial` without arguments: names listed after `Connected to`.
pub fn parse_rasdial(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut listing = false;
    for line in text.lines().map(str::trim) {
        if line.is_empty() {
            continue;
        }
        if line.to_ascii_lowercase().starts_with("connected to") {
            listing = true;
        } else if listing {
            if line.to_ascii_lowercase().starts_with("command completed") {
                break;
            }
            out.push(line.to_string());
        }
    }
    out
}

/// `netsh interface show interface`: connected adapters that look like a VPN.
pub fn parse_netsh_vpn_adapters(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let t: Vec<&str> = l.split_whitespace().collect();
            if t.len() < 4 || t[0] != "Enabled" || t[1] != "Connected" {
                return None;
            }
            let name = t[3..].join(" ");
            let lower = name.to_ascii_lowercase();
            let vpn_like = lower.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| {
                matches!(w, "tap" | "tun" | "wintun")
                    || w.contains("vpn")
                    || w.contains("wireguard")
            });
            vpn_like.then_some(name)
        })
        .collect()
}

// ---- audio ----

const HEADPHONE_WORDS: &[&str] = &["headphone", "headset", "airpods", "buds", "earphone"];

/// `system_profiler SPAudioDataType -json`: output devices.
pub fn parse_macos_audio(text: &str) -> Result<Vec<AudioOutput>, String> {
    let root = parse_json(text, "system_profiler")?;
    let mut out = Vec::new();
    let Some(groups) = root.get("SPAudioDataType").and_then(Value::as_array) else {
        return Ok(out);
    };
    for group in groups {
        let Some(items) = group.get("_items").and_then(Value::as_array) else {
            continue;
        };
        for item in items {
            if item.get("coreaudio_device_output").is_none() {
                continue;
            }
            let Some(name) = item.get("_name").and_then(Value::as_str) else {
                continue;
            };
            let transport = item
                .get("coreaudio_device_transport")
                .and_then(Value::as_str)
                .unwrap_or("");
            let headphones = contains_any(&name.to_ascii_lowercase(), HEADPHONE_WORDS)
                || transport == "coreaudio_device_type_bluetooth";
            out.push(AudioOutput {
                name: name.to_string(),
                headphones,
                builtin: transport == "coreaudio_device_type_builtin" && !headphones,
                active: item
                    .get("coreaudio_default_audio_output_device")
                    .and_then(Value::as_str)
                    == Some("spaudio_yes"),
            });
        }
    }
    Ok(out)
}

/// `pactl list sinks`; `default_sink` is the sink `Name` the system routes to.
pub fn parse_pactl_sinks(text: &str, default_sink: Option<&str>) -> Vec<AudioOutput> {
    #[derive(Default)]
    struct Sink {
        name: String,
        description: String,
        port: String,
    }
    fn build(s: Sink, default_sink: Option<&str>) -> AudioOutput {
        let name_l = s.name.to_ascii_lowercase();
        let desc_l = s.description.to_ascii_lowercase();
        let port_l = s.port.to_ascii_lowercase();
        let headphones = contains_any(&port_l, &["headphone", "headset"])
            || name_l.contains("bluez")
            || contains_any(&desc_l, HEADPHONE_WORDS);
        let other_transport = contains_any(&name_l, &["usb", "hdmi", "displayport"])
            || contains_any(&desc_l, &["hdmi", "displayport"])
            || contains_any(&port_l, &["hdmi", "displayport"]);
        AudioOutput {
            name: if s.description.is_empty() {
                s.name.clone()
            } else {
                s.description
            },
            headphones,
            builtin: !headphones && !other_transport && name_l.contains("pci-"),
            active: default_sink == Some(s.name.as_str()),
        }
    }
    let mut out = Vec::new();
    let mut cur: Option<Sink> = None;
    for line in text.lines() {
        if line.starts_with("Sink #") {
            if let Some(s) = cur.take() {
                out.push(build(s, default_sink));
            }
            cur = Some(Sink::default());
            continue;
        }
        let Some(sink) = cur.as_mut() else { continue };
        // Only top-level (single-tab) properties; the port list is indented deeper.
        let Some(rest) = line.strip_prefix('\t') else {
            continue;
        };
        if rest.starts_with('\t') {
            continue;
        }
        if let Some(v) = rest.strip_prefix("Name:") {
            sink.name = v.trim().to_string();
        } else if let Some(v) = rest.strip_prefix("Description:") {
            sink.description = v.trim().to_string();
        } else if let Some(v) = rest.strip_prefix("Active Port:") {
            sink.port = v.trim().to_string();
        }
    }
    if let Some(s) = cur {
        out.push(build(s, default_sink));
    }
    out
}

/// `pactl info`: the `Default Sink:` line.
pub fn parse_pactl_default_sink(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("Default Sink:"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

// ---- volumes ----

/// Whether a mounted filesystem is a user-visible volume rather than OS plumbing.
pub fn is_user_volume(fs_type: &str, mount: &str) -> bool {
    const PSEUDO_FS: &[&str] = &[
        "devfs",
        "tmpfs",
        "overlay",
        "proc",
        "sysfs",
        "cgroup",
        "cgroup2",
        "squashfs",
        "devtmpfs",
        "autofs",
        "fusectl",
        "ramfs",
        "securityfs",
        "debugfs",
        "tracefs",
        "configfs",
        "pstore",
        "bpf",
        "mqueue",
        "hugetlbfs",
        "binfmt_misc",
        "efivarfs",
    ];
    let fs = fs_type.to_ascii_lowercase();
    if PSEUDO_FS.contains(&fs.as_str()) {
        return false;
    }
    if mount.starts_with("/System/Volumes/")
        || mount == "/private/var/vm"
        || mount.starts_with("/private/var/vm/")
        || mount == "/dev"
        || mount.starts_with("/dev/")
        || mount == "/proc"
        || mount == "/sys"
        || mount.starts_with("/sys/")
        || mount.starts_with("/snap/")
    {
        return false;
    }
    if mount == "/run" || mount.starts_with("/run/") {
        return mount.starts_with("/run/media/");
    }
    true
}

/// Display name for a volume: the device label unless it is a device node, else the
/// last path component, else the mount point itself.
pub fn volume_name(raw: &str, mount: &str) -> String {
    let raw = raw.trim();
    if !raw.is_empty() && !raw.starts_with("/dev/") {
        return raw.to_string();
    }
    let trimmed = mount.trim_end_matches(['/', '\\']);
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(mount)
        .to_string()
}

// ---- apps ----

/// Names a process contributes to `apps`: its name (without `.app`) and, when the
/// executable lives in an `X.app` bundle, the bundle name.
pub fn app_names(process_name: &str, exe: Option<&std::path::Path>) -> Vec<String> {
    let mut out = Vec::new();
    let name = process_name.trim().trim_end_matches(".app").trim();
    if !name.is_empty() {
        out.push(name.to_string());
    }
    if let Some(exe) = exe {
        // The outermost bundle is the app; nested ones are its helpers.
        if let Some(bundle) = exe
            .components()
            .filter_map(|c| c.as_os_str().to_str())
            .filter_map(|c| c.strip_suffix(".app"))
            .next()
        {
            if !bundle.is_empty() && !out.iter().any(|n| n == bundle) {
                out.push(bundle.to_string());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn pmset_battery_states() {
        let discharging = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1)\t57%; discharging; 3:10 remaining present: true\n";
        assert_eq!(
            parse_pmset_batt(discharging),
            Some(BatteryState {
                percent: 57.0,
                charging: false,
                ac: false
            })
        );
        let charging = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=1)\t80%; charging; 0:40 remaining present: true\n";
        assert_eq!(
            parse_pmset_batt(charging),
            Some(BatteryState {
                percent: 80.0,
                charging: true,
                ac: true
            })
        );
        let full = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=1)\t100%; charged; 0:00 remaining present: true\n";
        assert_eq!(
            parse_pmset_batt(full),
            Some(BatteryState {
                percent: 100.0,
                charging: false,
                ac: true
            })
        );
        let finishing = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=1)\t99%; finishing charge; present: true\n";
        assert!(parse_pmset_batt(finishing).is_some_and(|b| b.charging));
        assert_eq!(parse_pmset_batt("Now drawing from 'AC Power'\n"), None);
    }

    fn supply(kind: &str, status: &str, cap: Option<f32>, online: Option<bool>) -> PowerSupply {
        PowerSupply {
            kind: kind.into(),
            status: status.into(),
            capacity: cap,
            online,
        }
    }

    #[test]
    fn linux_battery_from_supplies() {
        let on_ac = [
            supply("Mains", "", None, Some(true)),
            supply("Battery", "Charging", Some(42.0), None),
        ];
        assert_eq!(
            battery_from_supplies(&on_ac),
            Some(BatteryState {
                percent: 42.0,
                charging: true,
                ac: true
            })
        );
        let off_ac = [
            supply("Mains", "", None, Some(false)),
            supply("Battery", "Discharging", Some(42.0), None),
        ];
        assert!(battery_from_supplies(&off_ac).is_some_and(|b| !b.ac && !b.charging));
        let no_mains_full = [supply("Battery", "Full", Some(100.0), None)];
        assert!(battery_from_supplies(&no_mains_full).is_some_and(|b| b.ac && !b.charging));
        let no_mains_dis = [supply("Battery", "Discharging", Some(10.0), None)];
        assert!(battery_from_supplies(&no_mains_dis).is_some_and(|b| !b.ac));
        assert_eq!(
            battery_from_supplies(&[supply("Mains", "", None, Some(true))]),
            None
        );
    }

    #[test]
    fn windows_power_status() {
        assert_eq!(
            battery_from_windows_status(1, 8, 55),
            Some(BatteryState {
                percent: 55.0,
                charging: true,
                ac: true
            })
        );
        assert_eq!(
            battery_from_windows_status(0, 1, 30),
            Some(BatteryState {
                percent: 30.0,
                charging: false,
                ac: false
            })
        );
        assert_eq!(battery_from_windows_status(1, 128, 255), None);
        assert_eq!(battery_from_windows_status(1, 0, 255), None);
    }

    #[test]
    fn macos_display_counting() {
        let json = r#"{"SPDisplaysDataType":[{"_name":"Apple M1","spdisplays_ndrvs":[
            {"_name":"Color LCD","spdisplays_connection_type":"spdisplays_internal","spdisplays_display_type":"spdisplays_built-in-retina"},
            {"_name":"DELL U2720Q","spdisplays_connection_type":"spdisplays_displayport_dp"},
            {"_name":"Studio Display"},
            {"_name":"Ghost","spdisplays_online":"spdisplays_no"}]}]}"#;
        assert_eq!(parse_macos_displays(json).unwrap(), 2);
        assert_eq!(
            parse_macos_displays(r#"{"SPDisplaysDataType":[{"_name":"GPU"}]}"#).unwrap(),
            0
        );
        assert!(parse_macos_displays("nope").is_err());
    }

    #[test]
    fn display_heuristics() {
        assert_eq!(windows_external_displays(2, true), 1);
        assert_eq!(windows_external_displays(1, true), 0);
        assert_eq!(windows_external_displays(2, false), 2);
        assert_eq!(windows_external_displays(-1, false), 0);
        assert!(!drm_connector_is_external("card0-eDP-1"));
        assert!(!drm_connector_is_external("card1-LVDS-1"));
        assert!(!drm_connector_is_external("card0-DSI-1"));
        assert!(drm_connector_is_external("card0-HDMI-A-1"));
        assert!(drm_connector_is_external("card0-DP-2"));
        assert!(!drm_connector_is_external("version"));
    }

    #[test]
    fn macos_usb_walk() {
        let json = r#"{"SPUSBDataType":[
          {"_name":"USB31Bus","host_controller":"AppleT8103USBXHCI","_items":[
            {"_name":"USB3.0 Hub","_items":[{"_name":"Logitech Receiver"}]},
            {"_name":"YubiKey OTP+FIDO"}]},
          {"_name":"USB30Bus","_items":[{"_name":"Apple Keyboard"}]}]}"#;
        assert_eq!(
            parse_macos_usb(json).unwrap(),
            vec!["Logitech Receiver", "YubiKey OTP+FIDO", "Apple Keyboard"]
        );
        assert_eq!(parse_macos_usb("{}").unwrap(), Vec::<String>::new());
        assert!(parse_macos_usb("<").is_err());
    }

    #[test]
    fn usb_product_filter() {
        assert_eq!(usb_product_name("xHCI Host Controller"), None);
        assert_eq!(usb_product_name("EHCI Root Hub"), None);
        assert_eq!(usb_product_name("  "), None);
        assert_eq!(usb_product_name("YubiKey\n"), Some("YubiKey".to_string()));
    }

    #[test]
    fn macos_bluetooth_layouts() {
        let new = r#"{"SPBluetoothDataType":[{"controller_properties":{"controller_state":"attrib_on"},
          "device_connected":[{"AirPods Pro":{"device_address":"AA"}},{"Magic Mouse":{}}],
          "device_not_connected":[{"Old Speaker":{}}]}]}"#;
        assert_eq!(
            parse_macos_bluetooth(new).unwrap(),
            vec!["AirPods Pro", "Magic Mouse"]
        );
        let old = r#"{"SPBluetoothDataType":[{"device_title":[
          {"Keyboard":{"device_isconnected":"attrib_Yes"}},
          {"Speaker":{"device_isconnected":"attrib_No"}}]}]}"#;
        assert_eq!(parse_macos_bluetooth(old).unwrap(), vec!["Keyboard"]);
        assert!(parse_macos_bluetooth("{}").unwrap().is_empty());
    }

    #[test]
    fn bluetoothctl_text() {
        let list = "Device AA:BB:CC:DD:EE:01 WH-1000XM4\nDevice AA:BB:CC:DD:EE:02 \nnoise\n";
        assert_eq!(
            parse_bluetoothctl_devices(list),
            vec![
                ("AA:BB:CC:DD:EE:01".to_string(), "WH-1000XM4".to_string()),
                (
                    "AA:BB:CC:DD:EE:02".to_string(),
                    "AA:BB:CC:DD:EE:02".to_string()
                ),
            ]
        );
        assert!(bluetoothctl_info_connected(
            "Device X\n\tName: a\n\tConnected: yes\n"
        ));
        assert!(!bluetoothctl_info_connected("Device X\n\tConnected: no\n"));
    }

    #[test]
    fn wifi_macos() {
        let ports = "Hardware Port: Ethernet\nDevice: en5\nEthernet Address: x\n\nHardware Port: Wi-Fi\nDevice: en0\nEthernet Address: y\n";
        assert_eq!(parse_wifi_device(ports), Some("en0".to_string()));
        assert_eq!(
            parse_wifi_device("Hardware Port: Ethernet\nDevice: en5\n"),
            None
        );
        assert_eq!(
            parse_airport_network("Current Wi-Fi Network: Home Net\n").unwrap(),
            AirportNetwork::Ssid("Home Net".into())
        );
        assert_eq!(
            parse_airport_network("You are not associated with an AirPort network.\n").unwrap(),
            AirportNetwork::NotAssociated
        );
        assert_eq!(
            parse_airport_network("Current Wi-Fi Network: <redacted>\n").unwrap(),
            AirportNetwork::Redacted
        );
        assert!(parse_airport_network("weird").is_err());
    }

    #[test]
    fn macos_frontmost_and_wifi_address() {
        assert_eq!(
            parse_lsappinfo_front("ASN:0x0-0x2b02b:\n"),
            Some("ASN:0x0-0x2b02b:".into())
        );
        assert_eq!(parse_lsappinfo_front("\n"), None);
        assert_eq!(
            parse_lsappinfo_name("\"LSDisplayName\"=\"Safari\"\n"),
            Some("Safari".into())
        );
        assert_eq!(parse_lsappinfo_name("\"LSDisplayName\"=NULL\n"), None);
        assert_eq!(parse_lsappinfo_name(""), None);
        assert_eq!(
            parse_ipconfig_addr("192.168.1.26\n"),
            Some("192.168.1.26".into())
        );
        assert_eq!(parse_ipconfig_addr(""), None);
        assert_eq!(parse_ipconfig_addr("garbage"), None);
    }

    #[test]
    fn wifi_linux_and_windows() {
        let nm = "no:Other\nyes:Cafe\\: Free\n";
        assert_eq!(parse_nmcli_wifi(nm), Some("Cafe: Free".to_string()));
        assert_eq!(parse_nmcli_wifi("no:Other\n"), None);
        let netsh = "\nThere is 1 interface on the system:\n\n    Name                   : Wi-Fi\n    State                  : connected\n    SSID                   : Office: 5G\n    BSSID                  : aa:bb:cc:dd:ee:ff\n";
        assert_eq!(parse_netsh_wlan(netsh), Some("Office: 5G".to_string()));
        let down =
            "    Name                   : Wi-Fi\n    State                  : disconnected\n";
        assert_eq!(parse_netsh_wlan(down), None);
        let two = "    Name : Wi-Fi\n    State : disconnected\n    SSID : Stale\n    Name : Wi-Fi 2\n    State : connected\n    SSID : Real\n";
        assert_eq!(parse_netsh_wlan(two), Some("Real".to_string()));
    }

    #[test]
    fn vpn_parsers() {
        let scutil = "Available network connection services in the current set (*=enabled):\n* (Disconnected)   AAA VPN (com.x) \"Off VPN\"   [VPN:com.x]\n* (Connected)      BBB VPN (com.y) \"Work VPN\"   [VPN:com.y]\n";
        assert_eq!(parse_scutil_nc(scutil), vec!["Work VPN"]);
        let nm = "802-3-ethernet:Wired\nvpn:Corp\\:East\nwireguard:wg0\n";
        assert_eq!(parse_nmcli_vpn(nm), vec!["Corp:East", "wg0"]);
        assert!(
            is_tunnel_interface("wg0")
                && is_tunnel_interface("tun1")
                && is_tunnel_interface("ppp0")
        );
        assert!(!is_tunnel_interface("eth0"));
        assert!(operstate_is_up("unknown\n") && operstate_is_up("up") && !operstate_is_up("down"));
        let ras = "Connected to\nWork VPN\nCommand completed successfully.\n";
        assert_eq!(parse_rasdial(ras), vec!["Work VPN"]);
        assert!(parse_rasdial("No connections\nCommand completed successfully.\n").is_empty());
        let netsh = "Admin State    State          Type             Interface Name\n-------\nEnabled        Connected      Dedicated        Ethernet\nEnabled        Connected      Dedicated        WireGuard Tunnel\nEnabled        Disconnected   Dedicated        TAP-Windows Adapter V9\nEnabled        Connected      Dedicated        Laptop Net\n";
        assert_eq!(parse_netsh_vpn_adapters(netsh), vec!["WireGuard Tunnel"]);
    }

    #[test]
    fn macos_audio_outputs() {
        let json = r#"{"SPAudioDataType":[{"_name":"coreaudio_device","_items":[
          {"_name":"MacBook Pro Speakers","coreaudio_default_audio_output_device":"spaudio_yes","coreaudio_device_output":2,"coreaudio_device_transport":"coreaudio_device_type_builtin"},
          {"_name":"MacBook Pro Microphone","coreaudio_device_input":1,"coreaudio_device_transport":"coreaudio_device_type_builtin"},
          {"_name":"External Headphones","coreaudio_device_output":2,"coreaudio_device_transport":"coreaudio_device_type_builtin"},
          {"_name":"Sony WH","coreaudio_device_output":2,"coreaudio_device_transport":"coreaudio_device_type_bluetooth"},
          {"_name":"DELL U2720Q","coreaudio_device_output":2,"coreaudio_device_transport":"coreaudio_device_type_displayport"}]}]}"#;
        let out = parse_macos_audio(json).unwrap();
        let by = |n: &str| {
            out.iter()
                .find(|o| o.name == n)
                .cloned()
                .unwrap_or_default()
        };
        assert_eq!(out.len(), 4);
        assert!(by("MacBook Pro Speakers").builtin && by("MacBook Pro Speakers").active);
        assert!(by("External Headphones").headphones && !by("External Headphones").builtin);
        assert!(by("Sony WH").headphones);
        let d = by("DELL U2720Q");
        assert!(!d.headphones && !d.builtin && !d.active);
    }

    #[test]
    fn pactl_sinks() {
        let text = "Sink #0\n\tState: RUNNING\n\tName: alsa_output.pci-0000_00_1f.3.analog-stereo\n\tDescription: Built-in Audio Analog Stereo\n\tPorts:\n\t\tanalog-output-speaker: Speakers (priority: 10000)\n\t\tanalog-output-headphones: Headphones (priority: 9000)\n\tActive Port: analog-output-speaker\n\nSink #1\n\tName: bluez_output.AA_BB.1\n\tDescription: WH-1000XM4\n\tActive Port: headset-output\n\nSink #2\n\tName: alsa_output.pci-0000_01_00.1.hdmi-stereo\n\tDescription: HDMI / DisplayPort\n\tActive Port: hdmi-output-0\n\nSink #3\n\tName: alsa_output.pci-0000_00_1f.3.analog-stereo.2\n\tDescription: Built-in Audio\n\tActive Port: analog-output-headphones\n";
        let out = parse_pactl_sinks(text, Some("bluez_output.AA_BB.1"));
        assert_eq!(out.len(), 4);
        assert!(out[0].builtin && !out[0].headphones && !out[0].active);
        assert!(out[1].headphones && out[1].active && !out[1].builtin);
        assert!(!out[2].builtin && !out[2].headphones);
        assert!(out[3].headphones && !out[3].builtin);
        assert_eq!(
            parse_pactl_default_sink("Server: x\nDefault Sink: foo\n"),
            Some("foo".into())
        );
        assert_eq!(parse_pactl_default_sink("Default Sink: \n"), None);
    }

    #[test]
    fn volume_filters_and_names() {
        assert!(is_user_volume("apfs", "/"));
        assert!(is_user_volume("apfs", "/Volumes/Backup"));
        assert!(is_user_volume("ext4", "/run/media/me/USB"));
        assert!(!is_user_volume("apfs", "/System/Volumes/Data"));
        assert!(!is_user_volume("apfs", "/private/var/vm"));
        assert!(!is_user_volume("devfs", "/dev"));
        assert!(!is_user_volume("tmpfs", "/tmp/x"));
        assert!(!is_user_volume("ext4", "/run/user/1000"));
        assert!(!is_user_volume("squashfs", "/snap/core/1"));
        assert_eq!(volume_name("Macintosh HD", "/"), "Macintosh HD");
        assert_eq!(volume_name("/dev/sda1", "/mnt/data/"), "data");
        assert_eq!(volume_name("", "/"), "/");
        assert_eq!(volume_name("", "D:\\"), "D:");
    }

    #[test]
    fn app_name_extraction() {
        assert_eq!(
            app_names(
                "Xcode",
                Some(Path::new("/Applications/Xcode.app/Contents/MacOS/Xcode"))
            ),
            vec!["Xcode"]
        );
        assert_eq!(
            app_names(
                "Code Helper",
                Some(Path::new(
                    "/Applications/Visual Studio Code.app/Contents/Frameworks/Code Helper"
                ))
            ),
            vec!["Code Helper", "Visual Studio Code"]
        );
        assert_eq!(app_names("Safari.app", None), vec!["Safari"]);
        assert!(app_names("  ", None).is_empty());
    }
}
