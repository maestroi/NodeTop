use super::snapshot::SystemInfo;
use super::{join, parse_f64, read};
use std::path::{Path, PathBuf};

pub struct SystemCollector {
    pub proc_root: PathBuf,
    pub etc_root: PathBuf,
}

impl Default for SystemCollector {
    fn default() -> Self {
        Self {
            proc_root: PathBuf::from("/proc"),
            etc_root: PathBuf::from("/etc"),
        }
    }
}

impl SystemCollector {
    pub fn collect(&self) -> SystemInfo {
        let mut info = SystemInfo {
            hostname: read(&join(&self.etc_root, &["hostname"]))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            ..Default::default()
        };
        if info.hostname.is_none() {
            info.hostname = read(&join(&self.proc_root, &["sys", "kernel", "hostname"]))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
        }
        info.os = parse_os_release(&join(&self.etc_root, &["os-release"]));
        info.kernel = read(&join(&self.proc_root, &["sys", "kernel", "osrelease"]))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        info.uptime_secs = read(&join(&self.proc_root, &["uptime"]))
            .and_then(|s| s.split_whitespace().next().and_then(parse_f64))
            .map(|v| v as u64);
        info.load_average = read(&join(&self.proc_root, &["loadavg"])).and_then(|s| {
            let mut it = s.split_whitespace();
            Some([
                it.next()?.parse().ok()?,
                it.next()?.parse().ok()?,
                it.next()?.parse().ok()?,
            ])
        });
        info
    }

    pub fn cpu_model_and_counts(&self) -> (Option<String>, Option<usize>, Option<usize>) {
        let (model, physical, logical) = parse_cpuinfo(
            &read(&join(&self.proc_root, &["cpuinfo"])).unwrap_or_default(),
            &read(&join(&self.proc_root, &["stat"])).unwrap_or_default(),
        );
        (model, physical, logical)
    }
}

pub fn parse_os_release(path: &Path) -> Option<String> {
    let text = read(path)?;
    let mut name = None;
    let mut version = None;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("NAME=") {
            name = Some(v.trim_matches('"').to_string());
        } else if let Some(v) = line.strip_prefix("VERSION_ID=") {
            version = Some(v.trim_matches('"').to_string());
        }
    }
    match (name, version) {
        (Some(n), Some(v)) => Some(format!("{n} {v}")),
        (Some(n), None) => Some(n),
        _ => None,
    }
}

/// Returns (model, physical cores, logical cores). Physical cores are
/// deduplicated (physical_id, core_id) pairs; falls back to the cpu count.
pub fn parse_cpuinfo(cpuinfo: &str, stat: &str) -> (Option<String>, Option<usize>, Option<usize>) {
    let mut model = None;
    let mut physical = std::collections::HashSet::new();
    let mut phys: Option<u32> = None;
    let mut core: Option<u32> = None;
    for line in cpuinfo.lines() {
        if let Some(v) = line.strip_prefix("model name") {
            if model.is_none() {
                model = Some(v.split(':').nth(1).unwrap_or("").trim().to_string());
            }
        } else if let Some(v) = line.strip_prefix("physical id") {
            phys = v.split(':').nth(1).and_then(|s| s.trim().parse().ok());
        } else if let Some(v) = line.strip_prefix("core id") {
            core = v.split(':').nth(1).and_then(|s| s.trim().parse().ok());
        } else if line.trim() == "" {
            if let (Some(p), Some(c)) = (phys, core) {
                physical.insert((p, c));
            }
            phys = None;
            core = None;
        }
    }
    if let (Some(p), Some(c)) = (phys, core) {
        physical.insert((p, c));
    }
    let logical = stat
        .lines()
        .filter(|l| l.starts_with("cpu") && l.len() > 3 && l.as_bytes()[3].is_ascii_digit())
        .count();
    (
        model.filter(|m| !m.is_empty()),
        if physical.is_empty() {
            None
        } else {
            Some(physical.len())
        },
        if logical == 0 { None } else { Some(logical) },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_os_release_and_cpuinfo() {
        let dir = std::env::temp_dir().join(format!("nodetop-sys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("os-release"),
            "NAME=\"Linux Mint\"\nVERSION_ID=\"22.3\"\n",
        )
        .unwrap();
        assert_eq!(
            parse_os_release(&dir.join("os-release")).as_deref(),
            Some("Linux Mint 22.3")
        );
        let (model, phys, log) = parse_cpuinfo(
            "processor\t: 0\nphysical id\t: 0\ncore id\t\t: 1\nmodel name\t: Test CPU X\n\nprocessor\t: 1\nphysical id\t: 0\ncore id\t\t: 1\nmodel name\t: Test CPU X\n",
            "cpu  1 2 3\ncpu0 1 2 3\ncpu1 1 2 3\n",
        );
        assert_eq!(model.as_deref(), Some("Test CPU X"));
        assert_eq!(phys, Some(1));
        assert_eq!(log, Some(2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_files_are_none() {
        assert_eq!(parse_os_release(Path::new("/nonexistent/os-release")), None);
        let (m, p, l) = parse_cpuinfo("", "");
        assert_eq!((m, p, l), (None, None, None));
    }

    #[test]
    fn loadavg_missing_is_none() {
        let c = SystemCollector {
            proc_root: PathBuf::from("/nonexistent"),
            etc_root: PathBuf::from("/nonexistent"),
        };
        let info = c.collect();
        assert_eq!(info.load_average, None);
        assert_eq!(info.uptime_secs, None);
    }
}
