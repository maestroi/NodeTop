use super::snapshot::ProcessInfo;
use super::{join, read};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const CLOCK_TICKS_PER_SEC: u64 = 100; // Linux x86_64 / aarch64 USER_HZ

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortKey {
    Cpu,
    Memory,
    GpuUtil,
    Vram,
}

impl SortKey {
    pub fn next(self) -> Self {
        match self {
            Self::Cpu => Self::Memory,
            Self::Memory => Self::GpuUtil,
            Self::GpuUtil => Self::Vram,
            Self::Vram => Self::Cpu,
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Memory => "memory",
            Self::GpuUtil => "gpu_util",
            Self::Vram => "vram",
        }
    }
}

#[derive(Clone)]
struct Sample {
    cpu_ticks: u64,
    when: Instant,
}

pub fn parse_stat(text: &str) -> Option<(String, u64, u64)> {
    // comm is parenthesised and may contain spaces/parens; fields after the
    // last ')' are state(3) then utime(14) stime(15) ... starttime(22).
    let close = text.rfind(')')?;
    let name = text.get(text.find('(')? + 1..close)?.to_string();
    let fields: Vec<&str> = text[close + 2..].split_whitespace().collect();
    // fields[0] = state, fields[11] = utime, fields[12] = stime, fields[19] = starttime
    if fields.len() < 20 {
        return None;
    }
    let utime: u64 = fields[11].parse().ok()?;
    let stime: u64 = fields[12].parse().ok()?;
    let start: u64 = fields[19].parse().ok()?;
    Some((name, utime + stime, start))
}

pub fn parse_status_rss(text: &str) -> Option<u64> {
    text.lines()
        .find(|l| l.starts_with("VmRSS:"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|v| v.parse::<u64>().ok())
        .map(|kb| kb * 1024)
}

pub struct ProcessCollector {
    pub proc_root: PathBuf,
    pub smooth_window: Duration,
    prev: HashMap<u32, Sample>,
    smooth: HashMap<u32, VecDeque<(Instant, f64)>>,
    btime: Option<u64>,
}

impl Default for ProcessCollector {
    fn default() -> Self {
        Self {
            proc_root: PathBuf::from("/proc"),
            smooth_window: Duration::from_secs(10),
            prev: HashMap::new(),
            smooth: HashMap::new(),
            btime: None,
        }
    }
}

impl ProcessCollector {
    fn boot_time(&mut self) -> Option<u64> {
        if self.btime.is_none() {
            let text = read(&join(&self.proc_root, &["stat"]))?;
            self.btime = text
                .lines()
                .find(|l| l.starts_with("btime "))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse().ok());
        }
        self.btime
    }

    pub fn collect(
        &mut self,
        total_mem: Option<u64>,
        gpu_vram_by_pid: &HashMap<u32, u64>,
        sort: SortKey,
        max: usize,
    ) -> Vec<ProcessInfo> {
        let now = Instant::now();
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let btime = self.boot_time();
        let mut out: Vec<ProcessInfo> = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.proc_root) else {
            return out;
        };
        for entry in entries.flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            let dir = entry.path();
            let Some((name, ticks, start_ticks)) =
                read(&dir.join("stat")).and_then(|s| parse_stat(&s))
            else {
                continue;
            };
            let memory_bytes = read(&dir.join("status"))
                .and_then(|s| parse_status_rss(&s))
                .unwrap_or(0);
            // CPU%: interval delta when we have a previous sample, else
            // average since process start.
            let raw_cpu = match self.prev.get(&pid) {
                Some(prev) if ticks >= prev.cpu_ticks => {
                    let dt = now.duration_since(prev.when).as_secs_f64();
                    if dt > 0.0 {
                        (ticks - prev.cpu_ticks) as f64 / CLOCK_TICKS_PER_SEC as f64 / dt * 100.0
                    } else {
                        0.0
                    }
                }
                _ => match btime {
                    Some(boot) if start_ticks > 0 => {
                        let age = now_secs.saturating_sub(boot + start_ticks / CLOCK_TICKS_PER_SEC);
                        if age > 0 {
                            ticks as f64 / CLOCK_TICKS_PER_SEC as f64 / age as f64 * 100.0
                        } else {
                            0.0
                        }
                    }
                    _ => 0.0,
                },
            };
            self.prev.insert(
                pid,
                Sample {
                    cpu_ticks: ticks,
                    when: now,
                },
            );
            // Rolling smoothing so the ranking does not jitter every refresh.
            let hist = self.smooth.entry(pid).or_default();
            hist.push_back((now, raw_cpu));
            while let Some(&(t, _)) = hist.front() {
                if t.elapsed() > self.smooth_window {
                    hist.pop_front();
                } else {
                    break;
                }
            }
            let cpu_pct = hist.iter().map(|(_, v)| v).sum::<f64>() / hist.len() as f64;
            out.push(ProcessInfo {
                pid,
                name,
                cpu_pct,
                memory_bytes,
                memory_pct: match total_mem {
                    Some(t) if t > 0 => memory_bytes as f64 / t as f64 * 100.0,
                    _ => 0.0,
                },
                gpu_pct: None,
                vram_bytes: gpu_vram_by_pid.get(&pid).copied(),
            });
        }
        // Prune state for exited processes.
        let live: std::collections::HashSet<u32> = out.iter().map(|p| p.pid).collect();
        self.prev.retain(|pid, _| live.contains(pid));
        self.smooth.retain(|pid, _| live.contains(pid));

        let mut sorted = out;
        sorted.sort_by(|a, b| {
            let key = |p: &ProcessInfo| -> f64 {
                match sort {
                    SortKey::Cpu => p.cpu_pct,
                    SortKey::Memory => p.memory_bytes as f64,
                    SortKey::GpuUtil => p.gpu_pct.unwrap_or(-1.0),
                    SortKey::Vram => p.vram_bytes.unwrap_or(0) as f64,
                }
            };
            key(b)
                .partial_cmp(&key(a))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.pid.cmp(&b.pid)) // deterministic tie-break
        });
        sorted.truncate(max);
        sorted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_stat_handles_spaces_in_comm() {
        let line = "123 (my weird (proc) name) S 1 123 123 0 -1 4194304 100 0 0 0 50 25 0 0 20 0 1 0 1700000000 1000 0";
        let (name, ticks, start) = parse_stat(line).unwrap();
        assert_eq!(name, "my weird (proc) name");
        assert_eq!(ticks, 75);
        assert_eq!(start, 1700000000);
    }

    #[test]
    fn parse_stat_short_is_none() {
        assert_eq!(parse_stat("1 (init) S 0"), None);
        assert_eq!(parse_stat("no parens"), None);
    }

    #[test]
    fn parse_rss() {
        assert_eq!(
            parse_status_rss("Name:\tfoo\nVmRSS:\t    2048 kB\n"),
            Some(2048 * 1024)
        );
        assert_eq!(parse_status_rss("Name:\tfoo\n"), None);
    }
}
