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

pub fn default_providers() -> Vec<Box<dyn GpuProvider>> {
    #[allow(unused_mut)]
    let mut v: Vec<Box<dyn GpuProvider>> = vec![Box::new(amd::AmdProvider::new())];
    #[cfg(feature = "nvidia")]
    v.insert(0, Box::new(nvidia::NvidiaProvider::new()));
    v
}
