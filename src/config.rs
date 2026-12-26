use serde::Deserialize;
use std::path::PathBuf;

#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    #[serde(default = "default_hardware_interval")]
    pub hardware_interval_ms: u64,
    #[serde(default = "default_process_interval")]
    pub process_interval_ms: u64,
    #[serde(default = "default_smooth_window")]
    pub cpu_smoothing_window_secs: u64,
    #[serde(default = "default_max_processes")]
    pub max_processes: usize,
    #[serde(default = "default_per_core")]
    pub per_core_cpu: bool,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_units")]
    pub units: String,
    #[serde(default)]
    pub sections: Sections,
    #[serde(default)]
    pub thresholds: Thresholds,
    #[serde(default)]
    pub network: NetworkCfg,
    #[serde(default)]
    pub storage: StorageCfg,
}

fn default_hardware_interval() -> u64 {
    2000
}
fn default_process_interval() -> u64 {
    5000
}
fn default_smooth_window() -> u64 {
    10
}
fn default_max_processes() -> usize {
    5
}
fn default_per_core() -> bool {
    false
}
fn default_theme() -> String {
    "default".into()
}
fn default_units() -> String {
    "metric".into()
}

#[derive(Debug, Clone, Deserialize)]
pub struct Sections {
    #[serde(default = "on")]
    pub cpu: bool,
    #[serde(default = "on")]
    pub memory: bool,
    #[serde(default = "on")]
    pub gpu: bool,
    #[serde(default = "on")]
    pub thermals: bool,
    #[serde(default = "on")]
    pub storage: bool,
    #[serde(default = "on")]
    pub network: bool,
    #[serde(default = "on")]
    pub processes: bool,
}
fn on() -> bool {
    true
}
impl Default for Sections {
    fn default() -> Self {
        Self {
            cpu: true,
            memory: true,
            gpu: true,
            thermals: true,
            storage: true,
            network: true,
            processes: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Thresholds {
    #[serde(default = "default_warn")]
    pub warning_c: f64,
    #[serde(default = "default_crit")]
    pub critical_c: f64,
}
fn default_warn() -> f64 {
    80.0
}
fn default_crit() -> f64 {
    90.0
}
impl Default for Thresholds {
    fn default() -> Self {
        Self {
            warning_c: 80.0,
            critical_c: 90.0,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct NetworkCfg {
    #[serde(default)]
    pub include_loopback: bool,
    #[serde(default)]
    pub include_virtual: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct StorageCfg {
    #[serde(default)]
    pub include_tmpfs: bool,
    #[serde(default)]
    pub exclude_mounts: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hardware_interval_ms: 2000,
            process_interval_ms: 5000,
            cpu_smoothing_window_secs: 10,
            max_processes: 5,
            per_core_cpu: false,
            theme: "default".into(),
            units: "metric".into(),
            sections: Sections::default(),
            thresholds: Thresholds::default(),
            network: NetworkCfg::default(),
            storage: StorageCfg::default(),
        }
    }
}

impl Config {
    pub fn default_path() -> Option<PathBuf> {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config/nodetop/config.toml"))
    }

    pub fn load(path: Option<&std::path::Path>) -> (Self, Option<String>) {
        let Some(path_buf) = path.map(|p| p.to_path_buf()).or_else(Self::default_path) else {
            return (Self::default(), None);
        };
        let path = path_buf.as_path();
        let Ok(text) = std::fs::read_to_string(path) else {
            return (Self::default(), None); // missing file is not an error
        };
        match toml::from_str::<Config>(&text) {
            Ok(cfg) => match cfg.validate() {
                Ok(()) => (cfg, None),
                Err(e) => (
                    Self::default(),
                    Some(format!("invalid config {}: {e}", path.display())),
                ),
            },
            Err(e) => (
                Self::default(),
                Some(format!("invalid config {}: {e}", path.display())),
            ),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.hardware_interval_ms == 0 || self.hardware_interval_ms > 60_000 {
            return Err("hardware_interval_ms must be 1..=60000".into());
        }
        if self.process_interval_ms == 0 || self.process_interval_ms > 60_000 {
            return Err("process_interval_ms must be 1..=60000".into());
        }
        if self.cpu_smoothing_window_secs == 0 {
            return Err("cpu_smoothing_window_secs must be >= 1".into());
        }
        if self.max_processes == 0 || self.max_processes > 50 {
            return Err("max_processes must be 1..=50".into());
        }
        if !(0.0..=200.0).contains(&self.thresholds.warning_c)
            || !(0.0..=200.0).contains(&self.thresholds.critical_c)
            || self.thresholds.critical_c <= self.thresholds.warning_c
        {
            return Err("thresholds require 0 <= warning_c < critical_c <= 200".into());
        }
        if !matches!(self.units.as_str(), "metric" | "si") {
            return Err(format!(
                "units must be 'metric' or 'si', got '{}'",
                self.units
            ));
        }
        if self.theme.is_empty() {
            return Err("theme must not be empty".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_spec() {
        let c = Config::default();
        assert_eq!(c.hardware_interval_ms, 2000);
        assert_eq!(c.process_interval_ms, 5000);
        assert_eq!(c.cpu_smoothing_window_secs, 10);
        assert_eq!(c.max_processes, 5);
        assert!(!c.per_core_cpu);
    }

    #[test]
    fn parses_partial_toml() {
        let c: Config =
            toml::from_str("max_processes = 3\n[thresholds]\nwarning_c = 70.0\n").unwrap();
        assert_eq!(c.max_processes, 3);
        assert_eq!(c.thresholds.warning_c, 70.0);
        assert_eq!(c.hardware_interval_ms, 2000);
        assert!(c.sections.cpu);
    }

    #[test]
    fn rejects_bad_values() {
        let c: Config = toml::from_str("hardware_interval_ms = 0\n").unwrap();
        assert!(c.validate().is_err());
        let c: Config =
            toml::from_str("[thresholds]\nwarning_c = 95.0\ncritical_c = 90.0\n").unwrap();
        assert!(c.validate().is_err());
        let c: Config = toml::from_str("units = \"imperial\"\n").unwrap();
        assert!(c.validate().is_err());
    }

    #[test]
    fn missing_file_yields_defaults_without_warning() {
        let (c, warn) = Config::load(Some(std::path::Path::new("/nonexistent/config.toml")));
        assert_eq!(c.max_processes, 5);
        assert_eq!(warn, None);
    }
}
