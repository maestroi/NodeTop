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

/// One row of the calm Programs list: all processes sharing a name,
/// aggregated. Sorted by the active sort key.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupedProcess {
    pub name: String,
    pub count: usize,
    pub cpu_pct: f64,
    pub memory_bytes: u64,
    pub memory_pct: f64,
    pub vram_bytes: Option<u64>,
}

fn group_key(g: &GroupedProcess, sort: SortKey) -> f64 {
    match sort {
        SortKey::Cpu => g.cpu_pct,
        SortKey::Memory => g.memory_bytes as f64,
        SortKey::GpuUtil => 0.0,
        SortKey::Vram => g.vram_bytes.unwrap_or(0) as f64,
    }
}

pub fn group_processes(procs: &[ProcessInfo], sort: SortKey, max: usize) -> Vec<GroupedProcess> {
    let mut by_name: std::collections::HashMap<&str, GroupedProcess> =
        std::collections::HashMap::new();
    for p in procs {
        let entry = by_name
            .entry(p.name.as_str())
            .or_insert_with(|| GroupedProcess {
                name: p.name.clone(),
                count: 0,
                cpu_pct: 0.0,
                memory_bytes: 0,
                memory_pct: 0.0,
                vram_bytes: None,
            });
        entry.count += 1;
        entry.cpu_pct += p.cpu_pct;
        entry.memory_bytes += p.memory_bytes;
        entry.memory_pct += p.memory_pct;
        if let Some(v) = p.vram_bytes {
            *entry.vram_bytes.get_or_insert(0) += v;
        }
    }
    let mut groups: Vec<GroupedProcess> = by_name.into_values().collect();
    groups.sort_by(|a, b| {
        group_key(b, sort)
            .partial_cmp(&group_key(a, sort))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.name.cmp(&b.name))
    });
    groups.truncate(max);
    groups
}

/// Keep the previous order unless a group is *clearly* heavier: it must
/// beat the group above it by >15% and, for percentages, by >1 point.
/// Small jitters therefore never shuffle the list.
pub fn stabilize_groups(
    prev: &[GroupedProcess],
    desired: Vec<GroupedProcess>,
    sort: SortKey,
) -> Vec<GroupedProcess> {
    if prev.is_empty() {
        return desired;
    }
    let mut rows: Vec<GroupedProcess> = Vec::new();
    for old in prev {
        if let Some(g) = desired.iter().find(|d| d.name == old.name) {
            if !rows.iter().any(|r| r.name == g.name) {
                rows.push(g.clone());
            }
        }
    }
    for g in &desired {
        if !rows.iter().any(|r| r.name == g.name) {
            rows.push(g.clone());
        }
    }
    let mut i = 1;
    while i < rows.len() {
        if clearly_better(&rows[i], &rows[i - 1], sort) {
            rows.swap(i, i - 1);
            if i > 1 {
                i -= 1;
            }
        } else {
            i += 1;
        }
    }
    rows
}

fn clearly_better(a: &GroupedProcess, b: &GroupedProcess, sort: SortKey) -> bool {
    let (ka, kb) = (group_key(a, sort), group_key(b, sort));
    match sort {
        SortKey::Cpu | SortKey::GpuUtil => ka > kb * 1.15 + 1.0,
        SortKey::Memory | SortKey::Vram => ka > kb * 1.15 && ka - kb >= 8.0 * 1024.0 * 1024.0,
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

/// Resident bytes from the one-line `statm` (field 2 = resident pages).
/// Cheaper than parsing the whole `status` file for every PID.
pub fn parse_statm_rss(text: &str, page_size: u64) -> Option<u64> {
    text.split_whitespace()
        .nth(1)
        .and_then(|v| v.parse::<u64>().ok())
        .map(|pages| pages * page_size)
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
            let memory_bytes = read(&dir.join("statm"))
                .and_then(|s| parse_statm_rss(&s, 4096))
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

    fn grouped(name: &str, cpu: f64) -> GroupedProcess {
        GroupedProcess {
            name: name.into(),
            count: 1,
            cpu_pct: cpu,
            memory_bytes: 0,
            memory_pct: 0.0,
            vram_bytes: None,
        }
    }

    #[test]
    fn groups_by_name_and_sums() {
        let mk = |name: &str, pid: u32, cpu: f64, mem: u64| ProcessInfo {
            pid,
            name: name.into(),
            cpu_pct: cpu,
            memory_bytes: mem,
            memory_pct: 0.0,
            gpu_pct: None,
            vram_bytes: None,
        };
        let groups = group_processes(
            &[
                mk("firefox", 1, 10.0, 100),
                mk("firefox", 2, 5.0, 50),
                mk("sshd", 3, 1.0, 10),
            ],
            SortKey::Cpu,
            5,
        );
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].name, "firefox");
        assert_eq!(groups[0].count, 2);
        assert_eq!(groups[0].cpu_pct, 15.0);
        assert_eq!(groups[0].memory_bytes, 150);
    }

    #[test]
    fn order_stays_put_for_small_differences() {
        let prev = vec![grouped("a", 10.0), grouped("b", 9.0)];
        let desired = vec![grouped("b", 9.5), grouped("a", 10.0)];
        let rows = stabilize_groups(&prev, desired, SortKey::Cpu);
        assert_eq!(
            rows.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(),
            vec!["a", "b"]
        );
    }

    #[test]
    fn order_changes_only_when_clearly_heavier() {
        let prev = vec![grouped("a", 10.0), grouped("b", 9.0)];
        let desired = vec![grouped("b", 20.0), grouped("a", 10.0)];
        let rows = stabilize_groups(&prev, desired, SortKey::Cpu);
        assert_eq!(
            rows.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(),
            vec!["b", "a"]
        );
    }

    #[test]
    fn parse_rss() {
        assert_eq!(
            parse_statm_rss("100 2048 100 0 0 0 0", 4096),
            Some(2048 * 4096)
        );
        assert_eq!(parse_statm_rss("", 4096), None);
    }
}
