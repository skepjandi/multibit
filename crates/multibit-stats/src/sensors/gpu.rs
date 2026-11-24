//! GPU utilization, memory and temperature.
//!
//! * NVIDIA (Windows/Linux): NVML, loaded dynamically; no driver means no entries.
//! * Linux AMD/Intel: `/sys/class/drm/card*/device`.
//! * macOS: `ioreg -r -c IOAccelerator` PerformanceStatistics.

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct Gpu {
    pub name: String,
    /// Percent, 0-100.
    pub utilization: Option<f32>,
    /// Bytes.
    pub memory_used: Option<u64>,
    pub memory_total: Option<u64>,
    /// °C.
    pub temperature: Option<f32>,
}

pub fn read() -> Vec<Gpu> {
    #[allow(unused_mut)] // only the cfg-gated branches push
    let mut gpus = Vec::new();
    #[cfg(target_os = "macos")]
    if let Ok(out) = std::process::Command::new("ioreg")
        .args(["-r", "-c", "IOAccelerator", "-w0"])
        .output()
    {
        gpus.extend(parse_ioreg(&String::from_utf8_lossy(&out.stdout)));
    }
    #[cfg(any(windows, target_os = "linux"))]
    gpus.extend(nvidia());
    #[cfg(target_os = "linux")]
    gpus.extend(read_drm(std::path::Path::new("/sys/class/drm")));
    gpus
}

#[cfg(any(windows, target_os = "linux"))]
fn nvidia() -> Vec<Gpu> {
    use nvml_wrapper::enum_wrappers::device::TemperatureSensor;
    use nvml_wrapper::Nvml;
    use std::sync::OnceLock;

    // Initialised once: if the NVIDIA driver/library is missing, init fails and stays failed.
    static NVML: OnceLock<Option<Nvml>> = OnceLock::new();
    let Some(nvml) = NVML.get_or_init(|| Nvml::init().ok()) else {
        return Vec::new();
    };
    let count = nvml.device_count().unwrap_or(0);
    (0..count)
        .filter_map(|index| nvml.device_by_index(index).ok())
        .map(|device| {
            let memory = device.memory_info().ok();
            Gpu {
                name: device.name().unwrap_or_else(|_| "NVIDIA GPU".into()),
                utilization: device.utilization_rates().ok().map(|u| u.gpu as f32),
                memory_used: memory.as_ref().map(|m| m.used),
                memory_total: memory.as_ref().map(|m| m.total),
                temperature: device
                    .temperature(TemperatureSensor::Gpu)
                    .ok()
                    .map(|t| t as f32),
            }
        })
        .collect()
}

/// Parse `ioreg -r -c IOAccelerator -w0` output into one [`Gpu`] per accelerator.
///
/// Apple Silicon reports `Device Utilization %` and `In use system memory` (unified memory, so
/// no dedicated total). Discrete/Intel GPUs on Intel Macs report `vramUsedBytes`/`vramFreeBytes`.
#[cfg(any(target_os = "macos", test))]
fn parse_ioreg(text: &str) -> Vec<Gpu> {
    let mut blocks: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in text.lines() {
        if let Some((_, header)) = line.split_once("+-o ") {
            blocks.push((header.split_whitespace().next().unwrap_or(""), Vec::new()));
        } else if let Some((_, lines)) = blocks.last_mut() {
            lines.push(line);
        }
    }
    blocks
        .into_iter()
        .filter_map(|(class, lines)| {
            let stats = lines.iter().find_map(|l| {
                let (_, rest) = l.split_once("\"PerformanceStatistics\" = {")?;
                Some(parse_stats(rest.split('}').next()?))
            })?;
            let model = lines.iter().find_map(|l| {
                let (_, rest) = l.split_once("\"model\" = \"")?;
                Some(rest.split('"').next()?.to_owned())
            });
            let get = |key: &str| stats.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
            let used = get("vramUsedBytes").or_else(|| get("In use system memory"));
            let total = match (get("vramUsedBytes"), get("vramFreeBytes")) {
                (Some(used), Some(free)) => Some(used + free),
                _ => None,
            };
            Some(Gpu {
                name: model.unwrap_or_else(|| class.to_owned()),
                utilization: get("Device Utilization %").map(|v| v as f32),
                memory_used: used,
                memory_total: total,
                temperature: get("Temperature(C)").map(|v| v as f32),
            })
        })
        .collect()
}

#[cfg(any(target_os = "macos", test))]
fn parse_stats(body: &str) -> Vec<(&str, u64)> {
    body.split(',')
        .filter_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            Some((key.trim().trim_matches('"'), value.trim().parse().ok()?))
        })
        .collect()
}

/// AMD/Intel GPUs exposed through DRM sysfs. NVIDIA cards are skipped (NVML covers them).
#[cfg(any(target_os = "linux", test))]
fn read_drm(root: &std::path::Path) -> Vec<Gpu> {
    use std::fs::read_to_string;
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut cards: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_prefix("card"))
                .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
        })
        .collect();
    cards.sort();
    cards
        .into_iter()
        .filter_map(|card| {
            let device = card.join("device");
            let vendor = read_to_string(device.join("vendor")).ok()?;
            let vendor = vendor.trim().to_lowercase();
            let brand = match vendor.as_str() {
                "0x1002" => "AMD",
                "0x8086" => "Intel",
                _ => return None,
            };
            let num = |p: std::path::PathBuf| -> Option<u64> {
                read_to_string(p).ok()?.trim().parse().ok()
            };
            let driver = read_to_string(device.join("uevent")).ok().and_then(|u| {
                u.lines()
                    .find_map(|l| l.strip_prefix("DRIVER=").map(str::to_owned))
            });
            let name = read_to_string(device.join("product_name"))
                .ok()
                .map(|n| n.trim().to_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| match driver {
                    Some(d) => format!("{brand} GPU ({d})"),
                    None => format!("{brand} GPU"),
                });
            let temperature = std::fs::read_dir(device.join("hwmon"))
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .find_map(|h| num(h.path().join("temp1_input")))
                .map(|milli| milli as f32 / 1000.0);
            Some(Gpu {
                name,
                utilization: num(device.join("gpu_busy_percent")).map(|v| v as f32),
                memory_used: num(device.join("mem_info_vram_used")),
                memory_total: num(device.join("mem_info_vram_total")),
                temperature,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Captured on an Apple M2 Pro (macOS 26), trimmed to the relevant lines.
    const APPLE_SILICON: &str = r#"+-o AGXAcceleratorG14X  <class AGXAcceleratorG14X, id 0x100000529, registered, matched, active, busy 0 (15125 ms), retain 71>
  | {
  |   "IONameMatched" = "gpu,t6020"
  |   "PerformanceStatistics" = {"In use system memory (driver)"=0,"Alloc system memory"=3021160448,"Tiler Utilization %"=28,"recoveryCount"=0,"lastRecoveryTime"=0,"Renderer Utilization %"=27,"TiledSceneBytes"=2490368,"Device Utilization %"=28,"SplitSceneCount"=0,"Allocated PB Size"=69074944,"In use system memory"=717242368}
  |   "model" = "Apple M2 Pro"
  |   "gpu-core-count" = 16
  | }
  |
"#;

    const INTEL_MAC_DUAL: &str = r#"+-o IntelAccelerator  <class IOAccelerator, id 0x1, registered>
  | {
  |   "model" = "Intel UHD Graphics 630"
  |   "PerformanceStatistics" = {"Device Utilization %"=7,"vramFreeBytes"=100,"vramUsedBytes"=300}
  | }
  |
+-o AMDRadeonX5000_AMDEllesmereGraphicsAccelerator  <class IOAccelerator, id 0x2>
  | {
  |   "PerformanceStatistics" = {"Device Utilization %"=0,"Temperature(C)"=51}
  | }
"#;

    #[test]
    fn apple_silicon_fixture() {
        assert_eq!(
            parse_ioreg(APPLE_SILICON),
            vec![Gpu {
                name: "Apple M2 Pro".into(),
                utilization: Some(28.0),
                memory_used: Some(717_242_368),
                memory_total: None,
                temperature: None,
            }]
        );
    }

    #[test]
    fn intel_mac_with_two_accelerators() {
        let gpus = parse_ioreg(INTEL_MAC_DUAL);
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].name, "Intel UHD Graphics 630");
        assert_eq!(
            (
                gpus[0].utilization,
                gpus[0].memory_used,
                gpus[0].memory_total
            ),
            (Some(7.0), Some(300), Some(400))
        );
        assert_eq!(
            gpus[1].name,
            "AMDRadeonX5000_AMDEllesmereGraphicsAccelerator"
        );
        assert_eq!(gpus[1].temperature, Some(51.0));
    }

    #[test]
    fn ioreg_garbage_yields_nothing() {
        assert!(parse_ioreg("").is_empty());
        assert!(parse_ioreg("+-o Foo  <class X>\n  | {\n  | }\n").is_empty());
    }

    #[test]
    fn drm_amd_card_and_skips_others() {
        let root = tempfile::tempdir().unwrap();
        let make = |card: &str, vendor: &str| {
            let dev = root.path().join(card).join("device");
            std::fs::create_dir_all(&dev).unwrap();
            std::fs::write(dev.join("vendor"), format!("{vendor}\n")).unwrap();
            dev
        };
        let amd = make("card0", "0x1002");
        std::fs::write(amd.join("uevent"), "DRIVER=amdgpu\nPCI_ID=1002:73BF\n").unwrap();
        std::fs::write(amd.join("gpu_busy_percent"), "37\n").unwrap();
        std::fs::write(amd.join("mem_info_vram_used"), "1048576\n").unwrap();
        std::fs::write(amd.join("mem_info_vram_total"), "8589934592\n").unwrap();
        std::fs::create_dir_all(amd.join("hwmon/hwmon3")).unwrap();
        std::fs::write(amd.join("hwmon/hwmon3/temp1_input"), "64000\n").unwrap();
        make("card1", "0x10de");
        make("card1-HDMI-A-1", "0x1002");
        make("renderD128", "0x1002");

        assert_eq!(
            read_drm(root.path()),
            vec![Gpu {
                name: "AMD GPU (amdgpu)".into(),
                utilization: Some(37.0),
                memory_used: Some(1_048_576),
                memory_total: Some(8_589_934_592),
                temperature: Some(64.0),
            }]
        );
    }
}
