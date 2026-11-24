use super::cmd::{run, PROFILER, SHORT};
use super::parse::{self, AirportNetwork};
use crate::env::{AudioOutput, BatteryState};

pub fn battery() -> Result<Option<BatteryState>, String> {
    Ok(parse::parse_pmset_batt(&run(
        "pmset",
        &["-g", "batt"],
        SHORT,
    )?))
}

pub fn displays() -> Result<u32, String> {
    parse::parse_macos_displays(&run(
        "system_profiler",
        &["SPDisplaysDataType", "-json"],
        PROFILER,
    )?)
}

pub fn usb() -> Result<Vec<String>, String> {
    parse::parse_macos_usb(&run(
        "system_profiler",
        &["SPUSBDataType", "-json"],
        PROFILER,
    )?)
}

pub fn bluetooth() -> Result<Vec<String>, String> {
    parse::parse_macos_bluetooth(&run(
        "system_profiler",
        &["SPBluetoothDataType", "-json"],
        PROFILER,
    )?)
}

const HIDDEN: &str =
    "macOS hides the network name from this process (Location Services permission required)";

pub fn frontmost() -> Result<Option<String>, String> {
    let front = run("lsappinfo", &["front"], SHORT)?;
    let Some(asn) = parse::parse_lsappinfo_front(&front) else {
        return Ok(None);
    };
    let info = run("lsappinfo", &["info", "-only", "name", &asn], SHORT)?;
    Ok(parse::parse_lsappinfo_name(&info))
}

pub fn wifi() -> Result<Option<String>, String> {
    let ports = run("networksetup", &["-listallhardwareports"], SHORT)?;
    let Some(device) = parse::parse_wifi_device(&ports) else {
        return Ok(None);
    };
    match parse::parse_airport_network(&run(
        "networksetup",
        &["-getairportnetwork", &device],
        SHORT,
    )?)? {
        AirportNetwork::Ssid(name) => Ok(Some(name)),
        // Since macOS 14 this text is also printed while joined, so check for an address.
        AirportNetwork::NotAssociated => match run("ipconfig", &["getifaddr", &device], SHORT) {
            Ok(text) if parse::parse_ipconfig_addr(&text).is_some() => Err(HIDDEN.to_string()),
            _ => Ok(None),
        },
        AirportNetwork::Redacted => Err(HIDDEN.to_string()),
    }
}

pub fn vpn() -> Result<Vec<String>, String> {
    // utun interfaces exist on every Mac, so only configured network services count.
    Ok(parse::parse_scutil_nc(&run(
        "scutil",
        &["--nc", "list"],
        SHORT,
    )?))
}

pub fn audio() -> Result<Vec<AudioOutput>, String> {
    parse::parse_macos_audio(&run(
        "system_profiler",
        &["SPAudioDataType", "-json"],
        PROFILER,
    )?)
}
