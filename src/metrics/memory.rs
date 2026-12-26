use super::snapshot::MemoryInfo;
use super::{join, read};
use std::path::PathBuf;

pub struct MemoryCollector {
    pub proc_root: PathBuf,
}

impl Default for MemoryCollector {
    fn default() -> Self {
        Self {
            proc_root: PathBuf::from("/proc"),
        }
    }
}

impl MemoryCollector {
    pub fn collect(&self) -> MemoryInfo {
        let text = read(&join(&self.proc_root, &["meminfo"])).unwrap_or_default();
        parse_meminfo(&text)
    }
}

fn kib(value: &str) -> Option<u64> {
    value
        .split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()
        .map(|v| v * 1024)
}

/// "Used" is total − available, so page cache / buffers are not presented
/// as consumed memory.
pub fn parse_meminfo(text: &str) -> MemoryInfo {
    let get = |key: &str| -> Option<u64> {
        text.lines()
            .find(|l| l.starts_with(key))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(kib)
    };
    let total = get("MemTotal:");
    let available = get("MemAvailable:");

    MemoryInfo {
        total_bytes: total,
        used_bytes: match (total, available) {
            (Some(t), Some(a)) => Some(t.saturating_sub(a)),
            _ => None,
        },
        available_bytes: available,
        free_bytes: get("MemFree:"),
        cached_bytes: get("Cached:"),
        swap_total_bytes: get("SwapTotal:"),
        swap_used_bytes: match (get("SwapTotal:"), get("SwapFree:")) {
            (Some(t), Some(f)) => Some(t.saturating_sub(f)),
            _ => None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_used_excludes_cache() {
        let info = parse_meminfo(
            "MemTotal:       1000000 kB\nMemFree:         100000 kB\nMemAvailable:    600000 kB\nCached:          300000 kB\nSwapTotal:       500000 kB\nSwapFree:        450000 kB\n",
        );
        assert_eq!(info.total_bytes, Some(1000000 * 1024));
        assert_eq!(info.available_bytes, Some(600000 * 1024));
        assert_eq!(info.used_bytes, Some(400000 * 1024));
        assert_eq!(info.swap_used_bytes, Some(50000 * 1024));
    }

    #[test]
    fn empty_input_is_all_none() {
        let info = parse_meminfo("");
        assert_eq!(info.total_bytes, None);
        assert_eq!(info.used_bytes, None);
    }
}
