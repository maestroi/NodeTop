pub mod collector;
pub mod cpu;
pub mod gpu;
pub mod memory;
pub mod network;
pub mod process;
pub mod snapshot;
pub mod storage;
pub mod system;
pub mod temperature;

use std::fs;
use std::path::{Path, PathBuf};

pub(crate) fn read(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()
}

pub(crate) fn parse_u64(s: &str) -> Option<u64> {
    s.trim().parse().ok()
}

pub(crate) fn parse_f64(s: &str) -> Option<f64> {
    s.trim().parse().ok()
}

/// Rate from monotonic counter samples. `None` on counter reset or zero elapsed
/// instead of a bogus spike.
pub(crate) fn rate(old: u64, new: u64, elapsed: std::time::Duration) -> Option<f64> {
    if new < old || elapsed.as_secs_f64() <= 0.0 {
        return None;
    }
    Some((new - old) as f64 / elapsed.as_secs_f64())
}

pub(crate) fn join(root: &Path, parts: &[&str]) -> PathBuf {
    let mut p = PathBuf::from(root);
    for part in parts {
        p.push(part);
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_basic_and_reset() {
        let d = std::time::Duration::from_secs(2);
        assert_eq!(rate(100, 300, d), Some(100.0));
        assert_eq!(rate(300, 100, d), None); // reset
        assert_eq!(rate(100, 100, std::time::Duration::ZERO), None);
    }
}
