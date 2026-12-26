use super::snapshot::StorageEntry;
use super::{join, rate, read};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Default)]
pub struct StorageConfig {
    pub include_tmpfs: bool,
    pub exclude_mounts: Vec<String>,
}

/// Pseudo / virtual filesystems never shown by default.
const EXCLUDED_FSTYPES: &[&str] = &[
    "proc",
    "sysfs",
    "devtmpfs",
    "devpts",
    "cgroup",
    "cgroup2",
    "securityfs",
    "tmpfs",
    "overlay",
    "squashfs",
    "debugfs",
    "tracefs",
    "pstore",
    "mqueue",
    "shm",
    "fusectl",
    "configfs",
    "autofs",
    "binfmt_misc",
    "hugetlbfs",
    "rpc_pipefs",
    "nsfs",
    "ramfs",
];

pub fn parse_mounts(text: &str, cfg: &StorageConfig) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(device), Some(mount), Some(fstype)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if !cfg.include_tmpfs && EXCLUDED_FSTYPES.contains(&fstype) {
            continue;
        }
        if cfg.exclude_mounts.iter().any(|m| m == mount) {
            continue;
        }
        // Container overlay mounts are covered by EXCLUDED_FSTYPES ("overlay").
        if !device.starts_with('/') {
            continue; // e.g. "rootfs", tmpfs labels
        }
        out.push((device.to_string(), mount.to_string(), fstype.to_string()));
    }
    out
}

fn statvfs(path: &str) -> Option<(u64, u64, u64)> {
    // Returns (total, available, block_size * fragments)
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    let c = std::ffi::CString::new(path).ok()?;
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let block = st.f_frsize as u64;
    let total = block * st.f_blocks as u64;
    let available = block * st.f_bavail as u64;
    Some((total, available, block))
}

/// Map a mount device to its block device name for /sys/block stats.
/// `/dev/nvme0n1p2` -> `nvme0n1`, `/dev/sda1` -> `sda`, `/dev/mapper/x` -> None.
pub fn block_name(device: &str) -> Option<String> {
    let dev = device.strip_prefix("/dev/")?;
    if dev.starts_with("mapper/") || dev.starts_with("dm-") {
        return None;
    }
    if let Some(nvme) = dev.strip_prefix("nvme") {
        // nvme{controller}n{namespace}[p{partition}] -> nvme{controller}n{namespace}
        let ctrl_end = nvme
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(nvme.len());
        let rest = &nvme[ctrl_end..];
        let ns = rest.strip_prefix('n')?;
        let ns_end = ns.find(|c: char| !c.is_ascii_digit()).unwrap_or(ns.len());
        if ns_end == 0 {
            return None;
        }
        return Some(format!("nvme{}n{}", &nvme[..ctrl_end], &ns[..ns_end]));
    }
    // sd/vd/hd + optional partition number
    let trimmed = dev.trim_end_matches(|c: char| c.is_ascii_digit());
    if trimmed != dev && !trimmed.is_empty() {
        return Some(trimmed.to_string());
    }
    if dev.starts_with("sd")
        || dev.starts_with("vd")
        || dev.starts_with("hd")
        || dev.starts_with("nvme")
    {
        return Some(dev.to_string());
    }
    None
}

pub fn parse_block_stat(text: &str) -> Option<(u64, u64)> {
    // fields: read ios, read merges, read sectors, read ticks, write ios,
    // write merges, write sectors, write ticks, ...
    let mut it = text.split_whitespace();
    let _read_ios: u64 = it.next()?.parse().ok()?;
    let _read_merges: u64 = it.next()?.parse().ok()?;
    let read_sectors: u64 = it.next()?.parse().ok()?;
    it.next()?; // read ticks
    let _write_ios: u64 = it.next()?.parse().ok()?;
    let _write_merges: u64 = it.next()?.parse().ok()?;
    let write_sectors: u64 = it.next()?.parse().ok()?;
    Some((read_sectors * 512, write_sectors * 512))
}

fn nvme_temp(sys_root: &std::path::Path, block: &str) -> Option<f64> {
    if !block.starts_with("nvme") {
        return None;
    }
    // Controller dir: nvme2n1 -> nvme2. hwmon is a direct child (hwmon0/),
    // and temp1 is the Composite sensor.
    let ctrl_end = block[4..].find(|c: char| !c.is_ascii_digit())? + 4;
    let controller = &block[..ctrl_end];
    let base = join(sys_root, &["class", "nvme", controller]);
    for entry in std::fs::read_dir(&base).ok()?.flatten() {
        if entry.file_name().to_string_lossy().starts_with("hwmon") {
            if let Ok(v) = std::fs::read_to_string(entry.path().join("temp1_input")) {
                if let Ok(milli) = v.trim().parse::<f64>() {
                    return Some(milli / 1000.0);
                }
            }
        }
    }
    None
}

pub struct StorageCollector {
    pub proc_root: PathBuf,
    pub sys_root: PathBuf,
    pub cfg: StorageConfig,
    prev: HashMap<String, (u64, u64, Instant)>,
}

impl Default for StorageCollector {
    fn default() -> Self {
        Self {
            proc_root: PathBuf::from("/proc"),
            sys_root: PathBuf::from("/sys"),
            cfg: StorageConfig::default(),
            prev: HashMap::new(),
        }
    }
}

impl StorageCollector {
    pub fn collect(&mut self) -> Vec<StorageEntry> {
        let text = match read(&join(&self.proc_root, &["mounts"])) {
            Some(t) => t,
            None => return Vec::new(),
        };
        let mut out = Vec::new();
        for (device, mount, fstype) in parse_mounts(&text, &self.cfg) {
            let (total, available) = match statvfs(&mount) {
                Some((t, a, _)) => (Some(t), Some(a)),
                None => (None, None),
            };
            let used = match (total, available) {
                (Some(t), Some(a)) => Some(t.saturating_sub(a)),
                _ => None,
            };
            let usage = match (used, total) {
                (Some(u), Some(t)) if t > 0 => Some(u as f64 / t as f64 * 100.0),
                _ => None,
            };
            let (read_bps, write_bps, temp_c) = match block_name(&device) {
                Some(block) => {
                    let temp = nvme_temp(&self.sys_root, &block);
                    let now = Instant::now();
                    let cur = read(&join(&self.sys_root, &["block", &block, "stat"]))
                        .and_then(|s| parse_block_stat(&s));
                    let (r, w) = match (&cur, self.prev.get(&block)) {
                        (Some((r, w)), Some((pr, pw, when))) => (
                            rate(*pr, *r, now.duration_since(*when)),
                            rate(*pw, *w, now.duration_since(*when)),
                        ),
                        _ => (None, None),
                    };
                    if let Some((r, w)) = cur {
                        self.prev.insert(block, (r, w, now));
                    }
                    (r, w, temp)
                }
                None => (None, None, None),
            };
            out.push(StorageEntry {
                device,
                mount_point: mount,
                fstype: Some(fstype),
                total_bytes: total,
                used_bytes: used,
                available_bytes: available,
                usage_pct: usage,
                read_bps,
                write_bps,
                temp_c,
            });
        }
        out.sort_by(|a, b| a.mount_point.cmp(&b.mount_point));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = "/dev/sda1 / ext4 rw,relatime 0 0\n\
        proc /proc proc rw,nosuid 0 0\n\
        overlay /var/lib/docker overlay rw 0 0\n\
        tmpfs /run tmpfs rw 0 0\n\
        /dev/nvme0n1p2 /home xfs rw 0 0\n\
        /dev/mapper/crypt /data ext4 rw 0 0\n";

    #[test]
    fn filters_pseudo_and_overlay() {
        let got = parse_mounts(FIXTURE, &StorageConfig::default());
        assert_eq!(got.len(), 3);
        assert!(got
            .iter()
            .all(|(_, m, _)| m != "/proc" && m != "/var/lib/docker" && m != "/run"));
    }

    #[test]
    fn block_name_mapping() {
        assert_eq!(block_name("/dev/nvme0n1p2").as_deref(), Some("nvme0n1"));
        assert_eq!(block_name("/dev/nvme0n1").as_deref(), Some("nvme0n1"));
        assert_eq!(block_name("/dev/sda1").as_deref(), Some("sda"));
        assert_eq!(block_name("/dev/sda").as_deref(), Some("sda"));
        assert_eq!(block_name("/dev/mapper/crypt"), None);
        assert_eq!(block_name("rootfs"), None);
    }

    #[test]
    fn block_stat_parse() {
        assert_eq!(
            parse_block_stat("10 0 2048 10 20 0 4096 20 0 0 0 0 0 0 0 0 0"),
            Some((2048 * 512, 4096 * 512))
        );
        assert_eq!(parse_block_stat("garbage"), None);
    }
}
