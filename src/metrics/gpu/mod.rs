use super::snapshot::GpuInfo;
use std::collections::HashMap;

pub mod amd;
#[cfg(feature = "nvidia")]
pub mod nvidia;

/// A GPU provider is independent: failure to initialise or query returns
/// an empty list and never propagates into the dashboard.
pub trait GpuProvider {
    /// Returns (devices, vram bytes by PID).
    fn collect(&mut self) -> (Vec<GpuInfo>, HashMap<u32, u64>);
}

/// NVML reports `"NVIDIA GeForce RTX 4090"` and amdgpu `"AMD Radeon ..."`,
/// so strip the vendor prefix at the source instead of printing it twice.
pub fn strip_vendor_prefix<'a>(model: &'a str, vendor: &str) -> &'a str {
    model
        .strip_prefix(vendor)
        .map(str::trim)
        .filter(|rest| !rest.is_empty())
        .unwrap_or(model)
}

pub fn default_providers() -> Vec<Box<dyn GpuProvider>> {
    #[allow(unused_mut)]
    let mut v: Vec<Box<dyn GpuProvider>> = vec![Box::new(amd::AmdProvider::new())];
    #[cfg(feature = "nvidia")]
    v.insert(0, Box::new(nvidia::NvidiaProvider::new()));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_vendor_prefix_only_once() {
        assert_eq!(
            strip_vendor_prefix("NVIDIA GeForce RTX 4090", "NVIDIA"),
            "GeForce RTX 4090"
        );
        assert_eq!(
            strip_vendor_prefix("Radeon RX 7900 XTX", "AMD"),
            "Radeon RX 7900 XTX"
        );
        assert_eq!(strip_vendor_prefix("NVIDIA", "NVIDIA"), "NVIDIA");
    }
}
