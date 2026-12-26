use super::super::snapshot::GpuInfo;
use super::{strip_vendor_prefix, GpuProvider};
use nvml_wrapper::enum_wrappers::device::{Clock, ClockId, TemperatureSensor};
use nvml_wrapper::enums::device::UsedGpuMemory;
use nvml_wrapper::Nvml;
use std::collections::HashMap;

/// Lazily initialised once; a failed init (no driver) is remembered and
/// every subsequent collect returns no devices instead of retrying the
/// driver load.
#[derive(Default)]
pub struct NvidiaProvider {
    nvml: Option<Result<Nvml, String>>,
}

impl NvidiaProvider {
    pub fn new() -> Self {
        Self::default()
    }

    fn nvml(&mut self) -> Option<&Nvml> {
        if self.nvml.is_none() {
            self.nvml = Some(Nvml::init().map_err(|e| e.to_string()));
        }
        match self.nvml.as_ref() {
            Some(Ok(n)) => Some(n),
            _ => None,
        }
    }
}

impl GpuProvider for NvidiaProvider {
    fn collect(&mut self) -> (Vec<GpuInfo>, HashMap<u32, u64>) {
        let mut out = Vec::new();
        let mut vram_by_pid: HashMap<u32, u64> = HashMap::new();
        let Some(nvml) = self.nvml() else {
            return (out, vram_by_pid);
        };
        let Ok(count) = nvml.device_count() else {
            return (out, vram_by_pid);
        };
        for idx in 0..count {
            let Ok(device) = nvml.device_by_index(idx) else {
                continue;
            };
            let mut info = GpuInfo {
                vendor: "NVIDIA".into(),
                ..Default::default()
            };
            info.model = device.name().ok().and_then(|s| {
                let trimmed = strip_vendor_prefix(s.trim(), "NVIDIA");
                (!trimmed.is_empty()).then(|| trimmed.to_string())
            });
            info.utilization_pct = device.utilization_rates().ok().map(|u| u.gpu as f64);
            if let Ok(m) = device.memory_info() {
                info.vram_used_bytes = Some(m.used);
                info.vram_total_bytes = Some(m.total);
            }
            // This nvml-wrapper version exposes only the GPU temperature
            // sensor; hotspot/memory temps stay `None` (null in JSON).
            info.temp_c = device
                .temperature(TemperatureSensor::Gpu)
                .ok()
                .map(|v| v as f64);
            info.power_w = device.power_usage().ok().map(|mw| mw as f64 / 1000.0);
            info.fan_pct = device.fan_speed(0).ok().map(|v| v as f64);
            info.clock_core_mhz = device.clock(Clock::SM, ClockId::Current).ok();
            info.clock_memory_mhz = device.clock(Clock::Memory, ClockId::Current).ok();
            if let Ok(procs) = device.running_compute_processes() {
                for p in procs {
                    if let UsedGpuMemory::Used(bytes) = p.used_gpu_memory {
                        vram_by_pid.insert(p.pid, bytes);
                    }
                }
            }
            out.push(info);
        }
        (out, vram_by_pid)
    }
}
