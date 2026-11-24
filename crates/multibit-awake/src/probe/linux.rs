use super::cmd::{run, SHORT};
use super::{fsprobe, parse};
use crate::env::{AudioOutput, BatteryState};
use std::path::Path;

pub fn battery() -> Result<Option<BatteryState>, String> {
    let supplies = fsprobe::read_power_supplies(Path::new("/sys/class/power_supply"))
        .map_err(|e| format!("/sys/class/power_supply unreadable: {e}"))?;
    Ok(parse::battery_from_supplies(&supplies))
}

pub fn displays() -> Result<u32, String> {
    fsprobe::count_drm_external(Path::new("/sys/class/drm"))
        .map_err(|e| format!("/sys/class/drm unreadable: {e}"))
}

pub fn usb() -> Result<Vec<String>, String> {
    fsprobe::read_usb_products(Path::new("/sys/bus/usb/devices"))
        .map_err(|e| format!("/sys/bus/usb/devices unreadable: {e}"))
}

pub fn bluetooth() -> Result<Vec<String>, String> {
    if let Ok(text) = run("bluetoothctl", &["devices", "Connected"], SHORT) {
        return Ok(parse::parse_bluetoothctl_devices(&text)
            .into_iter()
            .map(|(_, name)| name)
            .collect());
    }
    // Older bluetoothctl has no `devices Connected`: ask each known device.
    let all = run("bluetoothctl", &["devices"], SHORT)?;
    let mut connected = Vec::new();
    for (mac, name) in parse::parse_bluetoothctl_devices(&all).into_iter().take(32) {
        if parse::bluetoothctl_info_connected(&run("bluetoothctl", &["info", &mac], SHORT)?) {
            connected.push(name);
        }
    }
    Ok(connected)
}

pub fn wifi() -> Result<Option<String>, String> {
    match run("nmcli", &["-t", "-f", "active,ssid", "dev", "wifi"], SHORT) {
        Ok(text) => Ok(parse::parse_nmcli_wifi(&text)),
        Err(nmcli_err) => match run("iwgetid", &["-r"], SHORT) {
            Ok(text) => Ok(Some(text.trim().to_string()).filter(|s| !s.is_empty())),
            Err(iw_err) => Err(format!("{nmcli_err}; {iw_err}")),
        },
    }
}

pub fn vpn() -> Result<Vec<String>, String> {
    let nm = run(
        "nmcli",
        &["-t", "-f", "type,name", "connection", "show", "--active"],
        SHORT,
    );
    let tunnels = fsprobe::read_tunnel_interfaces(Path::new("/sys/class/net"));
    if let (Err(nm_err), Err(sys_err)) = (&nm, &tunnels) {
        return Err(format!("{nm_err}; /sys/class/net unreadable: {sys_err}"));
    }
    let mut names = nm.map(|t| parse::parse_nmcli_vpn(&t)).unwrap_or_default();
    for iface in tunnels.unwrap_or_default() {
        if !names.contains(&iface) {
            names.push(iface);
        }
    }
    Ok(names)
}

pub fn audio() -> Result<Vec<AudioOutput>, String> {
    let sinks = run("pactl", &["list", "sinks"], SHORT)?;
    let default = run("pactl", &["get-default-sink"], SHORT)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            run("pactl", &["info"], SHORT)
                .ok()
                .and_then(|t| parse::parse_pactl_default_sink(&t))
        });
    Ok(parse::parse_pactl_sinks(&sinks, default.as_deref()))
}
