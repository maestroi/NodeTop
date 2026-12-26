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
            // Units vary: "2400000", "500Mhz", "2526 MHz".
            let digits: String = num
                .split_whitespace()
                .next()?
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            return digits.parse().ok();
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

/// Only real card devices (`card0`, `card1`, ...) — connectors
/// (`card1-DP-1`), `card0-Virtual-1` and `renderD128` all symlink to the
/// same PCI device and would otherwise report the GPU many times over.
fn is_card_entry(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("card") else {
        return false;
    };
    !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
}

/// Model for a PCI device ID when uevent has no DEVICE_LABEL (common on
/// passthrough GPUs). Navi 31 (0x744c) is XT or XTX by VRAM capacity.
fn pci_model(device_id: &str, vram_total_bytes: Option<u64>) -> String {
    match device_id.trim().to_ascii_lowercase().as_str() {
        "0x744c" => {
            if vram_total_bytes.is_some_and(|b| b >= 22 << 30) {
                "Radeon RX 7900 XTX".into()
            } else {
                "Radeon RX 7900 XT".into()
            }
        }
        "0x73ff" => "Radeon RX 7800 XT".into(),
        "0x73bf" => "Radeon RX 7700 XT".into(),
        _ => format!("AMD GPU ({device_id})"),
    }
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
            if !is_card_entry(&card.file_name().to_string_lossy()) {
                continue;
            }
            let device = card.path().join("device");
            if parse_vendor_id(&device).as_deref() != Some("0x1002") {
                continue;
            }
            let mut info = GpuInfo {
                vendor: "AMD".into(),
                ..Default::default()
            };
            info.utilization_pct = read(&device.join("gpu_busy_percent"))
                .and_then(|s| parse_u64(&s))
                .map(|v| v as f64);
            info.vram_used_bytes =
                read(&device.join("mem_info_vram_used")).and_then(|s| parse_u64(&s));
            info.vram_total_bytes =
                read(&device.join("mem_info_vram_total")).and_then(|s| parse_u64(&s));
            info.model = read(&device.join("uevent"))
                .and_then(|t| {
                    t.lines()
                        .find(|l| l.starts_with("DEVICE_LABEL="))
                        .map(|l| l.trim_start_matches("DEVICE_LABEL=").to_string())
                })
                .filter(|s| !s.is_empty())
                .map(|s| strip_vendor_prefix(s.trim(), "AMD").to_string())
                .or_else(|| {
                    read(&device.join("device")).map(|id| pci_model(&id, info.vram_total_bytes))
                });
            // temp1 = edge (core), temp2 = hotspot, temp3 = memory (amdgpu hwmon)
            info.temp_c = hwmon_temp(&device, 1);
            info.hotspot_c = hwmon_temp(&device, 2);
            info.memory_temp_c = hwmon_temp(&device, 3);
            info.fan_pct = read(&device.join("fan_speed_pct"))
                .and_then(|s| parse_u64(&s))
                .map(|v| v as f64);
            // power1_average (uW) and, when fan_speed_pct is absent,
            // fan duty cycle from pwm1/pwm1_max, both in hwmon.
            if let Ok(hw) = std::fs::read_dir(device.join("hwmon")) {
                for e in hw.flatten() {
                    if info.power_w.is_none() {
                        if let Ok(v) = std::fs::read_to_string(e.path().join("power1_average")) {
                            if let Ok(uw) = v.trim().parse::<f64>() {
                                info.power_w = Some(uw / 1_000_000.0);
                            }
                        }
                    }
                    if info.fan_pct.is_none() {
                        let pwm = std::fs::read_to_string(e.path().join("pwm1"))
                            .ok()
                            .and_then(|v| v.trim().parse::<f64>().ok());
                        let pwm_max = std::fs::read_to_string(e.path().join("pwm1_max"))
                            .ok()
                            .and_then(|v| v.trim().parse::<f64>().ok());
                        if let (Some(p), Some(m)) = (pwm, pwm_max) {
                            if m > 0.0 {
                                info.fan_pct = Some(p / m * 100.0);
                            }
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
        // Passthrough GPUs report units instead of raw kHz.
        assert_eq!(parse_dpm_current("0: 500Mhz\n1: 0Mhz *\n"), Some(0));
        assert_eq!(parse_dpm_current("1: 2526 MHz *\n"), Some(2526));
    }

    #[test]
    fn only_real_cards_count() {
        assert!(is_card_entry("card0"));
        assert!(is_card_entry("card12"));
        assert!(!is_card_entry("card1-DP-1"));
        assert!(!is_card_entry("card0-Virtual-1"));
        assert!(!is_card_entry("renderD128"));
        assert!(!is_card_entry("card"));
    }

    #[test]
    fn pci_model_fallback() {
        assert_eq!(pci_model("0x744C", Some(24 << 30)), "Radeon RX 7900 XTX");
        assert_eq!(pci_model("0x744c", Some(20 << 30)), "Radeon RX 7900 XT");
        assert_eq!(pci_model("0x9999", None), "AMD GPU (0x9999)");
    }

    #[test]
    fn missing_drm_is_empty() {
        let mut p = AmdProvider {
            drm_root: PathBuf::from("/nonexistent"),
        };
        assert_eq!(p.collect().0.len(), 0);
    }
}
