use super::snapshot::{FanInfo, ThermalSensor};
use super::{join, parse_f64, read};
use std::path::PathBuf;

pub struct ThermalCollector {
    pub sys_root: PathBuf,
}

impl Default for ThermalCollector {
    fn default() -> Self {
        Self {
            sys_root: PathBuf::from("/sys"),
        }
    }
}

impl ThermalCollector {
    pub fn collect(&self) -> (Vec<ThermalSensor>, Vec<FanInfo>) {
        let hwmon = join(&self.sys_root, &["class", "hwmon"]);
        let mut sensors = Vec::new();
        let mut fans = Vec::new();
        let Ok(entries) = std::fs::read_dir(&hwmon) else {
            return (sensors, fans);
        };
        for entry in entries.flatten() {
            let dir = entry.path();
            let name = read(&dir.join("name"))
                .unwrap_or_default()
                .trim()
                .to_string();
            // Only well-known sensor chips by default; unidentified hwmon
            // devices (e.g. wireless cards) are skipped unless labelled.
            let known = matches!(
                name.as_str(),
                "k10temp"
                    | "zenpower"
                    | "coretemp"
                    | "amd64"
                    | "amdgpu"
                    | "nvme"
                    | "it87"
                    | "nct6686"
                    | "nct6798"
                    | "nct6683"
                    | "asus"
                    | "w83627dhg"
                    | "f71882fg"
                    | "gigabyte"
                    | "acpi-cpuctl"
                    | "cpu_thermal"
            );
            for idx in 1..=16 {
                // NVMe hwmon reports Composite (temp1) plus redundant
                // Sensor 1/2 on the same drive; show only Composite.
                if name == "nvme" && idx > 1 {
                    continue;
                }
                if let Some(temp) =
                    read(&dir.join(format!("temp{idx}_input"))).and_then(|s| parse_f64(&s))
                {
                    let label = read(&dir.join(format!("temp{idx}_label")))
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| format!("{name} {idx}"));
                    if known || read(&dir.join(format!("temp{idx}_label"))).is_some() {
                        let kind = kind_for(&name, &label);
                        sensors.push(ThermalSensor {
                            label,
                            kind,
                            temp_c: temp / 1000.0,
                        });
                    }
                }
                if let Some(rpm) =
                    read(&dir.join(format!("fan{idx}_input"))).and_then(|s| s.trim().parse().ok())
                {
                    let label = read(&dir.join(format!("fan{idx}_label")))
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| format!("{name} fan{idx}"));
                    fans.push(FanInfo { label, rpm });
                }
            }
        }
        // Deterministic order: kind then label; drop exact duplicates.
        sensors.sort_by(|a, b| {
            (a.kind.as_str(), a.label.as_str()).cmp(&(b.kind.as_str(), b.label.as_str()))
        });
        sensors.dedup_by(|a, b| a.label == b.label && (a.temp_c - b.temp_c).abs() < 0.5);
        fans.sort_by(|a, b| a.label.cmp(&b.label));
        (sensors, fans)
    }

    /// First CPU-package-style sensor, if any, for the CPU section.
    pub fn package_temp(&self, sensors: &[ThermalSensor]) -> Option<f64> {
        sensors
            .iter()
            .find(|s| {
                let l = s.label.to_ascii_lowercase();
                l.contains("tctl")
                    || l.contains("package")
                    || l.contains("cpu temp")
                    || l == "temp1" && s.kind == "cpu"
            })
            .map(|s| s.temp_c)
    }
}

pub fn kind_for(name: &str, label: &str) -> String {
    let l = label.to_ascii_lowercase();
    if l.contains("gpu") || l.contains("hotspot") || name == "amdgpu" {
        "gpu".into()
    } else if l.contains("nvme") || name == "nvme" {
        "nvme".into()
    } else if l.contains("ccd")
        || l.contains("tctl")
        || l.contains("package")
        || l.contains("cpu")
        || matches!(name, "k10temp" | "coretemp" | "zenpower" | "amd64")
    {
        "cpu".into()
    } else {
        "other".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(kind_for("k10temp", "Tctl"), "cpu");
        assert_eq!(kind_for("amdgpu", "edge"), "gpu");
        assert_eq!(kind_for("nvme", "Composite"), "nvme");
        assert_eq!(kind_for("it87", "in0"), "other");
    }

    #[test]
    fn missing_hwmon_is_empty() {
        let c = ThermalCollector {
            sys_root: PathBuf::from("/nonexistent"),
        };
        assert_eq!(c.collect(), (Vec::new(), Vec::new()));
    }
}
