use super::cmd::{run, SHORT};
use super::parse;
use crate::env::{AudioOutput, BatteryState};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CMONITORS};

fn power_status() -> Result<SYSTEM_POWER_STATUS, String> {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: `status` is a valid, writable SYSTEM_POWER_STATUS for the duration of the call.
    unsafe { GetSystemPowerStatus(&mut status) }
        .map_err(|e| format!("GetSystemPowerStatus failed: {e}"))?;
    Ok(status)
}

pub fn battery() -> Result<Option<BatteryState>, String> {
    let s = power_status()?;
    Ok(parse::battery_from_windows_status(
        s.ACLineStatus,
        s.BatteryFlag,
        s.BatteryLifePercent,
    ))
}

pub fn displays() -> Result<u32, String> {
    // SAFETY: GetSystemMetrics takes a plain index and has no pointer arguments.
    let monitors = unsafe { GetSystemMetrics(SM_CMONITORS) };
    let has_battery = battery()?.is_some();
    Ok(parse::windows_external_displays(monitors, has_battery))
}

pub fn usb() -> Result<Vec<String>, String> {
    Err("USB device enumeration is not implemented on Windows".to_string())
}

pub fn bluetooth() -> Result<Vec<String>, String> {
    Err("Bluetooth device enumeration is not implemented on Windows".to_string())
}

pub fn wifi() -> Result<Option<String>, String> {
    Ok(parse::parse_netsh_wlan(&run(
        "netsh",
        &["wlan", "show", "interfaces"],
        SHORT,
    )?))
}

pub fn vpn() -> Result<Vec<String>, String> {
    let mut names = parse::parse_rasdial(&run("rasdial", &[], SHORT)?);
    // Third-party clients (WireGuard, OpenVPN) are not RAS connections: look at adapters.
    if let Ok(text) = run("netsh", &["interface", "show", "interface"], SHORT) {
        for adapter in parse::parse_netsh_vpn_adapters(&text) {
            if !names.contains(&adapter) {
                names.push(adapter);
            }
        }
    }
    Ok(names)
}

pub fn audio() -> Result<Vec<AudioOutput>, String> {
    Err("audio output enumeration is not implemented on Windows".to_string())
}
