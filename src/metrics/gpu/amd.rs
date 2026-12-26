use super::super::snapshot::GpuInfo;
use super::super::{parse_u64, read};
use super::{strip_vendor_prefix, GpuProvider};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct AmdProvider {
    pub drm_root: PathBuf,
}

impl Default for AmdProvider {
    fn default() -> Self {
        Self {
            drm_root: PathBuf::from("/sys/class/drm"),
        }
    }
}

impl AmdProvider {
    pub fn new() -> Self {
        Self::default()
    }
}

/// Parse `pp_dpm_sclk` style file: current entry is marked `*`.
pub fn parse_dpm_current(text: &str) -> Option<u32> {
    for line in text.lines() {
        if line.contains('*') {
            let num = line.split(':').nth(1)?;
            return num.split_whitespace().next()?.parse().ok();
        }
    }
    None
}

fn hwmon_temp(device_dir: &Path, index: usize) -> Option<f64> {
    let hwmon = std::fs::read_dir(device_dir.join("hwmon")).ok()?;
    for entry in hwmon.flatten() {
        if let Ok(v) = std::fs::read_to_string(entry.path().join(format!("temp{index}_input"))) {
            if let Ok(milli) = v.trim().parse::<f64>() {
                return Some(milli / 1000.0);
            }
        }
    }
    None
}

fn parse_vendor_id(device_dir: &Path) -> Option<String> {
    read(&device_dir.join("vendor")).map(|s| s.trim().to_string())
}

impl GpuProvider for AmdProvider {
    fn collect(&mut self) -> (Vec<GpuInfo>, HashMap<u32, u64>) {
        let mut out = Vec::new();
        let Ok(cards) = std::fs::read_dir(&self.drm_root) else {
            return (out, HashMap::new());
        };
        for card in cards.flatten() {
            let device = card.path().join("device");
            if parse_vendor_id(&device).as_deref() != Some("0x1002") {
                continue;
            }
            let mut info = GpuInfo {
                vendor: "AMD".into(),
                ..Default::default()
            };
            info.model = read(&device.join("uevent"))
                .and_then(|t| {
                    t.lines()
                        .find(|l| l.starts_with("DEVICE_LABEL="))
                        .map(|l| l.trim_start_matches("DEVICE_LABEL=").to_string())
                })
                .filter(|s| !s.is_empty())
                .map(|s| strip_vendor_prefix(s.trim(), "AMD").to_string());
            info.utilization_pct = read(&device.join("gpu_busy_percent"))
                .and_then(|s| parse_u64(&s))
                .map(|v| v as f64);
            info.vram_used_bytes =
                read(&device.join("mem_info_vram_used")).and_then(|s| parse_u64(&s));
            info.vram_total_bytes =
                read(&device.join("mem_info_vram_total")).and_then(|s| parse_u64(&s));
            // temp1 = edge (core), temp2 = hotspot, temp3 = memory (amdgpu hwmon)
            info.temp_c = hwmon_temp(&device, 1);
            info.hotspot_c = hwmon_temp(&device, 2);
            info.memory_temp_c = hwmon_temp(&device, 3);
            info.fan_pct = read(&device.join("fan_speed_pct"))
                .and_then(|s| parse_u64(&s))
                .map(|v| v as f64);
            // power1_average (uW) in hwmon
            if let Ok(hw) = std::fs::read_dir(device.join("hwmon")) {
                for e in hw.flatten() {
                    if let Ok(v) = std::fs::read_to_string(e.path().join("power1_average")) {
                        if let Ok(uw) = v.trim().parse::<f64>() {
                            info.power_w = Some(uw / 1_000_000.0);
                            break;
                        }
                    }
                }
            }
            info.clock_core_mhz =
                read(&device.join("pp_dpm_sclk")).and_then(|t| parse_dpm_current(&t));
            info.clock_memory_mhz =
                read(&device.join("pp_dpm_mclk")).and_then(|t| parse_dpm_current(&t));
            out.push(info);
        }
        (out, HashMap::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dpm_current_entry() {
        let txt = "0: 300000\n1: 1000000\n2: 2400000 *\n3: 2900000\n";
        assert_eq!(parse_dpm_current(txt), Some(2400000));
        assert_eq!(parse_dpm_current("0: 300000\n"), None);
    }

    #[test]
    fn missing_drm_is_empty() {
        let mut p = AmdProvider {
            drm_root: PathBuf::from("/nonexistent"),
        };
        assert_eq!(p.collect().0.len(), 0);
    }
}
