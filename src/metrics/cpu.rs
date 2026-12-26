use super::snapshot::CpuInfo;
use super::{join, parse_u64, rate, read};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// /proc/stat field order: user nice system idle iowait irq softirq steal
#[derive(Clone, Copy, Default)]
pub struct CpuTimes(pub [u64; 8]);

pub fn parse_cpu_times(line: &str) -> Option<(String, CpuTimes)> {
    let mut parts = line.split_whitespace();
    let label = parts.next()?;
    if !label.starts_with("cpu") {
        return None;
    }
    let mut fields = [0u64; 8];
    for field in &mut fields {
        *field = parts.next()?.parse().ok()?;
    }
    Some((label.to_string(), CpuTimes(fields)))
}

pub fn utilization(old: &CpuTimes, new: &CpuTimes) -> Option<f64> {
    let total: u64 = new.0.iter().sum::<u64>();
    let old_total: u64 = old.0.iter().sum::<u64>();
    let idle = new.0[3] + new.0[4];
    let old_idle = old.0[3] + old.0[4];
    if total <= old_total || idle < old_idle {
        return None; // counter reset / first sample
    }
    let busy = (total - old_total) as f64 - (idle - old_idle) as f64;
    Some((busy / (total - old_total) as f64 * 100.0).clamp(0.0, 100.0))
}

pub struct CpuCollector {
    pub sys_root: PathBuf,
    pub proc_root: PathBuf,
    pub smooth_window: Duration,
    prev: Option<CpuTimes>,
    prev_cores: Vec<(String, CpuTimes)>,
    last_core_utils: Vec<Option<f64>>,
    rapl: Option<(u64, Instant)>,
    smooth: VecDeque<(Instant, f64)>,
}

impl Default for CpuCollector {
    fn default() -> Self {
        Self {
            sys_root: PathBuf::from("/sys"),
            proc_root: PathBuf::from("/proc"),
            smooth_window: Duration::from_secs(10),
            prev: None,
            prev_cores: Vec::new(),
            last_core_utils: Vec::new(),
            rapl: None,
            smooth: VecDeque::new(),
        }
    }
}

impl CpuCollector {
    pub fn collect(&mut self, package_temp_c: Option<f64>) -> CpuInfo {
        let mut info = CpuInfo {
            package_temp_c,
            ..Default::default()
        };
        info.frequency_mhz = read(&join(
            &self.sys_root,
            &[
                "devices",
                "system",
                "cpu",
                "cpu0",
                "cpufreq",
                "scaling_cur_freq",
            ],
        ))
        .and_then(|s| parse_u64(&s))
        .map(|khz| khz as f64 / 1000.0);
        info.power_w = self.collect_rapl();

        if let Some(text) = read(&join(&self.proc_root, &["stat"])) {
            let mut overall = None;
            let mut new_cores: Vec<(String, CpuTimes)> = Vec::new();
            let mut core_utils: Vec<Option<f64>> = Vec::new();
            for line in text.lines() {
                if let Some((label, times)) = parse_cpu_times(line) {
                    if label == "cpu" {
                        if let Some(prev) = &self.prev {
                            overall = utilization(prev, &times);
                        }
                        self.prev = Some(times);
                    } else {
                        core_utils.push(
                            self.prev_cores
                                .iter()
                                .find(|(l, _)| *l == label)
                                .and_then(|(_, old)| utilization(old, &times)),
                        );
                        new_cores.push((label, times));
                    }
                }
            }
            if let Some(u) = overall {
                self.smooth.push_back((Instant::now(), u));
                while let Some(&(t, _)) = self.smooth.front() {
                    if t.elapsed() > self.smooth_window {
                        self.smooth.pop_front();
                    } else {
                        break;
                    }
                }
                let avg =
                    self.smooth.iter().map(|(_, v)| v).sum::<f64>() / self.smooth.len() as f64;
                info.utilization_pct = Some(avg);
            }
            self.prev_cores = new_cores;
            self.last_core_utils = core_utils.clone();
            info.per_core_pct = core_utils;
        }
        info
    }

    fn collect_rapl(&mut self) -> Option<f64> {
        // First RAPL zone with energy_uj; rate of change = package power.
        let cap = join(&self.sys_root, &["class", "powercap"]);
        let mut zone = None;
        if let Ok(entries) = std::fs::read_dir(&cap) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name == "intel-rapl:0" {
                    zone = Some(e.path());
                    break;
                }
                if zone.is_none() && name.starts_with("intel-rapl") {
                    zone = Some(e.path());
                }
            }
        }
        let zone = zone?;
        let energy_path = zone.join("energy_uj");
        let energy = read(&energy_path).and_then(|s| parse_u64(&s))?;
        let now = Instant::now();
        let prev = self.rapl.replace((energy, now))?;
        if energy < prev.0 {
            return None; // counter wrapped/reset
        }
        rate(prev.0, energy, now.duration_since(prev.1)).map(|uj_per_s| uj_per_s / 1_000_000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utilization_basic_and_first_sample() {
        let a = CpuTimes([100, 0, 100, 700, 0, 0, 0, 0]);
        let b = CpuTimes([200, 0, 200, 1300, 0, 0, 0, 0]);
        // total delta 800, idle delta 600 -> busy 200 -> 25%
        assert!((utilization(&a, &b).unwrap() - 25.0).abs() < 1e-9);
        assert_eq!(utilization(&a, &a), None);
        assert_eq!(utilization(&b, &a), None);
    }

    #[test]
    fn parses_cpu_lines() {
        assert!(parse_cpu_times("cpu  1 2 3 4 5 6 7 8 9").is_some());
        assert!(parse_cpu_times("intr 123").is_none());
        assert!(parse_cpu_times("cpu0 1 2").is_none());
    }
}
