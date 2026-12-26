use super::gpu::{default_providers, GpuProvider};
use super::process::SortKey;
use super::snapshot::MetricsSnapshot;
use super::{cpu, memory, network, process, storage, system, temperature};
use crate::config::Config;
use std::time::Duration;

/// Stateful collector bundle. One instance per process; call `collect`
/// on each refresh tick. GPU providers initialise once and are reused.
pub struct Collector {
    system: system::SystemCollector,
    cpu: cpu::CpuCollector,
    memory: memory::MemoryCollector,
    thermal: temperature::ThermalCollector,
    storage: storage::StorageCollector,
    network: network::NetworkCollector,
    processes: process::ProcessCollector,
    gpu_providers: Vec<Box<dyn GpuProvider>>,
    no_gpu: bool,
    last_processes: Vec<super::snapshot::ProcessInfo>,
}

impl Collector {
    pub fn new(cfg: &Config, no_gpu: bool) -> Self {
        let mut storage = storage::StorageCollector::default();
        storage.cfg = storage::StorageConfig {
            include_tmpfs: cfg.storage.include_tmpfs,
            exclude_mounts: cfg.storage.exclude_mounts.clone(),
        };
        let mut network = network::NetworkCollector::default();
        network.cfg = network::NetworkConfig {
            include_loopback: cfg.network.include_loopback,
            include_virtual: cfg.network.include_virtual,
        };
        let mut cpu = cpu::CpuCollector::default();
        cpu.smooth_window = Duration::from_secs(cfg.cpu_smoothing_window_secs.max(1));
        let mut processes = process::ProcessCollector::default();
        processes.smooth_window = Duration::from_secs(cfg.cpu_smoothing_window_secs.max(1));
        Self {
            system: system::SystemCollector::default(),
            cpu,
            memory: memory::MemoryCollector::default(),
            thermal: temperature::ThermalCollector::default(),
            storage,
            network,
            processes,
            gpu_providers: default_providers(),
            no_gpu,
            last_processes: Vec::new(),
        }
    }

    /// Full (ungrouped) process list from the last process refresh,
    /// used by the TUI's grouped Programs list.
    pub fn last_processes(&self) -> Vec<super::snapshot::ProcessInfo> {
        self.last_processes.clone()
    }

    pub fn collect(
        &mut self,
        sort: SortKey,
        max_processes: usize,
        update_processes: bool,
    ) -> MetricsSnapshot {
        let mut snap = MetricsSnapshot {
            schema_version: super::snapshot::SCHEMA_VERSION,
            timestamp_unix: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            process_sort: sort.as_str().to_string(),
            ..Default::default()
        };
        snap.system = self.system.collect();
        let (model, physical, logical) = self.system.cpu_model_and_counts();
        let (thermals, fans) = self.thermal.collect();
        let pkg_temp = self.thermal.package_temp(&thermals);
        snap.thermals = thermals;
        snap.fans = fans;
        let mut cpu = self.cpu.collect(pkg_temp);
        cpu.model = model;
        cpu.physical_cores = physical;
        cpu.logical_cores = logical;
        snap.cpu = cpu;
        snap.memory = self.memory.collect();

        let mut gpu_vram_by_pid = std::collections::HashMap::new();
        if !self.no_gpu {
            for provider in &mut self.gpu_providers {
                let (mut devices, vram) = provider.collect();
                gpu_vram_by_pid.extend(vram);
                snap.gpus.append(&mut devices);
            }
        }
        snap.storage = self.storage.collect();
        snap.network = self.network.collect();
        if update_processes {
            // Fetch extra rows: grouping by name in the UI needs more
            // candidates than the five groups it displays.
            self.last_processes = self.processes.collect(
                snap.memory.total_bytes,
                &gpu_vram_by_pid,
                sort,
                max_processes.saturating_mul(4).max(1),
            );
        }
        // Snapshots (JSON) keep the classic top-N; the TUI groups from
        // `last_processes()` instead.
        snap.processes = self
            .last_processes
            .iter()
            .take(max_processes)
            .cloned()
            .collect();
        snap
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn collects_snapshot_on_host() {
        let mut c = Collector::new(&Config::default(), true);
        let snap = c.collect(SortKey::Cpu, 5, true);
        assert_eq!(snap.schema_version, 1);
        assert!(snap.memory.total_bytes.unwrap_or(0) > 0);
        assert!(snap.system.uptime_secs.is_some());
        // First CPU sample has no delta yet; utilization stays None rather than 0.
        assert_eq!(snap.cpu.utilization_pct, None);
    }
}
