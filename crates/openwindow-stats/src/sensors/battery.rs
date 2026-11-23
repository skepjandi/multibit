//! Battery state: `pmset` on macOS, `/sys/class/power_supply` on Linux,
//! `GetSystemPowerStatus` on Windows.

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Battery {
    pub percent: f32,
    pub charging: bool,
    pub minutes_remaining: Option<u32>,
}

pub fn read() -> Option<Battery> {
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("pmset")
            .args(["-g", "batt"])
            .output()
            .ok()?;
        parse_pmset(&String::from_utf8_lossy(&out.stdout))
    }
    #[cfg(target_os = "linux")]
    {
        read_sysfs(std::path::Path::new("/sys/class/power_supply"))
    }
    #[cfg(windows)]
    {
        read_windows()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        None
    }
}

/// Parse `pmset -g batt`, e.g. ` -InternalBattery-0 (id=1)\t85%; discharging; 4:23 remaining present: true`.
#[cfg(any(target_os = "macos", test))]
fn parse_pmset(text: &str) -> Option<Battery> {
    let line = text.lines().find(|l| l.contains("InternalBattery"))?;
    let details = line.split_once('\t').map(|(_, d)| d).unwrap_or(line);
    let mut parts = details.split(';').map(str::trim);
    let percent: f32 = parts.next()?.split('%').next()?.trim().parse().ok()?;
    let state = parts.next()?.to_lowercase();
    let charging = state == "charging" || state == "finishing charge";
    let minutes_remaining = parts.next().and_then(|rest| {
        let time = rest.split_whitespace().next()?;
        let (h, m) = time.split_once(':')?;
        let minutes = h.parse::<u32>().ok()? * 60 + m.parse::<u32>().ok()?;
        // pmset prints 0:00 while it has no estimate (also when fully charged).
        (minutes > 0 && !rest.contains("no estimate")).then_some(minutes)
    });
    Some(Battery {
        percent,
        charging,
        minutes_remaining,
    })
}

#[cfg(any(target_os = "linux", test))]
fn read_sysfs(root: &std::path::Path) -> Option<Battery> {
    let read = |dir: &std::path::Path, name: &str| -> Option<String> {
        Some(
            std::fs::read_to_string(dir.join(name))
                .ok()?
                .trim()
                .to_owned(),
        )
    };
    let num = |dir: &std::path::Path, name: &str| -> Option<f64> { read(dir, name)?.parse().ok() };
    let mut dirs: Vec<_> = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .collect();
    dirs.sort();
    let dir = dirs
        .into_iter()
        .find(|d| read(d, "type").as_deref() == Some("Battery"))?;
    let percent = num(&dir, "capacity")? as f32;
    let status = read(&dir, "status").unwrap_or_default().to_lowercase();
    let charging = status == "charging";

    // Remaining time from energy (µWh / µW) or charge (µAh / µA); both are in hours.
    let (now, full, rate) = if let Some(rate) = num(&dir, "power_now") {
        (num(&dir, "energy_now"), num(&dir, "energy_full"), rate)
    } else {
        (
            num(&dir, "charge_now"),
            num(&dir, "charge_full"),
            num(&dir, "current_now").unwrap_or(0.0),
        )
    };
    let hours = match (now, full) {
        (Some(now), _) if status == "discharging" && rate > 0.0 => Some(now / rate),
        (Some(now), Some(full)) if charging && rate > 0.0 => Some((full - now).max(0.0) / rate),
        _ => None,
    };
    Some(Battery {
        percent,
        charging,
        minutes_remaining: hours.map(|h| (h * 60.0).round() as u32),
    })
}

#[cfg(windows)]
fn read_windows() -> Option<Battery> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: `status` is a valid, writable SYSTEM_POWER_STATUS for the duration of the call.
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    // BatteryFlag 128 = no system battery; 255 = unknown. BatteryLifePercent 255 = unknown.
    if status.BatteryFlag & 128 != 0 || status.BatteryLifePercent > 100 {
        return None;
    }
    Some(Battery {
        percent: f32::from(status.BatteryLifePercent),
        charging: status.BatteryFlag & 8 != 0,
        // BatteryLifeTime is seconds, u32::MAX when unknown.
        minutes_remaining: (status.BatteryLifeTime != u32::MAX)
            .then_some(status.BatteryLifeTime / 60),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pmset_discharging() {
        let text = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=21758051)\t85%; discharging; 4:23 remaining present: true\n";
        assert_eq!(
            parse_pmset(text),
            Some(Battery {
                percent: 85.0,
                charging: false,
                minutes_remaining: Some(263)
            })
        );
    }

    #[test]
    fn pmset_charging_and_charged_and_no_estimate() {
        let charging = " -InternalBattery-0 (id=1)\t42%; charging; 1:05 remaining present: true";
        let b = parse_pmset(charging).unwrap();
        assert!(b.charging);
        assert_eq!(b.minutes_remaining, Some(65));

        let charged = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=21758051)\t100%; charged; 0:00 remaining present: true";
        let b = parse_pmset(charged).unwrap();
        assert_eq!(
            (b.percent, b.charging, b.minutes_remaining),
            (100.0, false, None)
        );

        let estimating =
            " -InternalBattery-0 (id=1)\t60%; discharging; (no estimate) present: true";
        assert_eq!(parse_pmset(estimating).unwrap().minutes_remaining, None);
    }

    #[test]
    fn pmset_without_battery() {
        assert_eq!(parse_pmset("Now drawing from 'AC Power'\n"), None);
    }

    fn write(dir: &std::path::Path, name: &str, value: &str) {
        std::fs::write(dir.join(name), value).unwrap();
    }

    #[test]
    fn sysfs_discharging_uses_energy_and_power() {
        let root = tempfile::tempdir().unwrap();
        let ac = root.path().join("AC");
        let bat = root.path().join("BAT0");
        std::fs::create_dir(&ac).unwrap();
        std::fs::create_dir(&bat).unwrap();
        write(&ac, "type", "Mains\n");
        write(&bat, "type", "Battery\n");
        write(&bat, "capacity", "50\n");
        write(&bat, "status", "Discharging\n");
        write(&bat, "energy_now", "20000000\n");
        write(&bat, "energy_full", "40000000\n");
        write(&bat, "power_now", "10000000\n");
        let b = read_sysfs(root.path()).unwrap();
        assert_eq!(
            (b.percent, b.charging, b.minutes_remaining),
            (50.0, false, Some(120))
        );
    }

    #[test]
    fn sysfs_charging_uses_charge_and_current() {
        let root = tempfile::tempdir().unwrap();
        let bat = root.path().join("BAT1");
        std::fs::create_dir(&bat).unwrap();
        write(&bat, "type", "Battery");
        write(&bat, "capacity", "75");
        write(&bat, "status", "Charging");
        write(&bat, "charge_now", "3000000");
        write(&bat, "charge_full", "4000000");
        write(&bat, "current_now", "2000000");
        let b = read_sysfs(root.path()).unwrap();
        assert_eq!((b.charging, b.minutes_remaining), (true, Some(30)));
    }

    #[test]
    fn sysfs_without_battery_is_none() {
        let root = tempfile::tempdir().unwrap();
        let ac = root.path().join("AC");
        std::fs::create_dir(&ac).unwrap();
        write(&ac, "type", "Mains");
        assert_eq!(read_sysfs(root.path()), None);
    }
}
