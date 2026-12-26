use serde::Serialize;

pub const SCHEMA_VERSION: u32 = 1;

/// Shared, normalized view of system state. `Option` fields are `null` in JSON
/// when a metric is unavailable — never a misleading `0`.
#[derive(Debug, Clone, Serialize, Default)]
pub struct MetricsSnapshot {
    pub schema_version: u32,
    pub timestamp_unix: u64,
    pub system: SystemInfo,
    pub cpu: CpuInfo,
    pub memory: MemoryInfo,
    pub gpus: Vec<GpuInfo>,
    pub thermals: Vec<ThermalSensor>,
    pub fans: Vec<FanInfo>,
    pub storage: Vec<StorageEntry>,
    pub network: Vec<NetworkInterface>,
    pub processes: Vec<ProcessInfo>,
    pub process_sort: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct SystemInfo {
    pub hostname: Option<String>,
    pub os: Option<String>,
    pub kernel: Option<String>,
    pub uptime_secs: Option<u64>,
    pub load_average: Option<[f64; 3]>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct CpuInfo {
    pub model: Option<String>,
    pub physical_cores: Option<usize>,
    pub logical_cores: Option<usize>,
    pub utilization_pct: Option<f64>,
    pub per_core_pct: Vec<Option<f64>>,
    pub frequency_mhz: Option<f64>,
    pub package_temp_c: Option<f64>,
    pub power_w: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct MemoryInfo {
    pub total_bytes: Option<u64>,
    pub used_bytes: Option<u64>,
    pub available_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    pub cached_bytes: Option<u64>,
    pub swap_total_bytes: Option<u64>,
    pub swap_used_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct GpuInfo {
    pub vendor: String,
    pub model: Option<String>,
    pub utilization_pct: Option<f64>,
    pub vram_used_bytes: Option<u64>,
    pub vram_total_bytes: Option<u64>,
    pub temp_c: Option<f64>,
    pub hotspot_c: Option<f64>,
    pub memory_temp_c: Option<f64>,
    pub power_w: Option<f64>,
    pub fan_pct: Option<f64>,
    pub clock_core_mhz: Option<u32>,
    pub clock_memory_mhz: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ThermalSensor {
    pub label: String,
    pub kind: String,
    pub temp_c: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FanInfo {
    pub label: String,
    pub rpm: u32,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct StorageEntry {
    pub device: String,
    pub mount_point: String,
    pub fstype: Option<String>,
    pub total_bytes: Option<u64>,
    pub used_bytes: Option<u64>,
    pub available_bytes: Option<u64>,
    pub usage_pct: Option<f64>,
    pub read_bps: Option<f64>,
    pub write_bps: Option<f64>,
    pub temp_c: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct NetworkInterface {
    pub name: String,
    pub state: Option<String>,
    pub rx_bytes: Option<u64>,
    pub tx_bytes: Option<u64>,
    pub rx_bps: Option<f64>,
    pub tx_bps: Option<f64>,
    pub speed_mbps: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub cpu_pct: f64,
    pub memory_bytes: u64,
    pub memory_pct: f64,
    pub gpu_pct: Option<f64>,
    pub vram_bytes: Option<u64>,
}
