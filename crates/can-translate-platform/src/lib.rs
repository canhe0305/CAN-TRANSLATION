use serde::{Deserialize, Serialize};
use std::path::Path;

#[cfg(target_os = "windows")]
mod imp {
    pub use crate::windows::{query_available_disk_bytes, query_memory_bytes};
}

#[cfg(not(target_os = "windows"))]
mod imp {
    pub use crate::macos::{query_available_disk_bytes, query_memory_bytes};
}

#[cfg(target_os = "windows")]
mod windows;

#[cfg(not(target_os = "windows"))]
mod macos;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryTier {
    /// <= 10 GiB physical RAM (e.g. 8 GB MacBook Air M1): recommend Gemma 4 E2B only by default.
    Entry8Gb,
    /// > 10 GiB physical RAM (e.g. 16/24 GB Mac or 16+ GB PC): E2B default, E4B / 4B unlocked.
    High16GbPlus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceCapabilities {
    pub os: String,
    pub arch: String,
    pub total_ram_bytes: u64,
    pub available_ram_bytes: u64,
    pub available_disk_bytes: u64,
    pub memory_tier: MemoryTier,
    pub recommended_default_model: String,
}

pub fn detect_device_capabilities(models_dir: &Path) -> DeviceCapabilities {
    let (total_ram_bytes, available_ram_bytes) = imp::query_memory_bytes();
    let available_disk_bytes = imp::query_available_disk_bytes(models_dir);

    let ten_gib: u64 = 10 * 1024 * 1024 * 1024;
    let memory_tier = if total_ram_bytes > 0 && total_ram_bytes <= ten_gib {
        MemoryTier::Entry8Gb
    } else {
        MemoryTier::High16GbPlus
    };

    DeviceCapabilities {
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        total_ram_bytes,
        available_ram_bytes,
        available_disk_bytes,
        memory_tier,
        recommended_default_model: "gemma-4-E2B-it.litertlm".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_real_host_memory_and_disk() {
        let caps = detect_device_capabilities(Path::new("."));
        assert!(!caps.os.is_empty());
        assert!(!caps.arch.is_empty());
        assert!(caps.total_ram_bytes > 0, "expected non-zero host RAM");
        assert!(caps.available_disk_bytes > 0, "expected non-zero free disk");
        assert_eq!(caps.recommended_default_model, "gemma-4-E2B-it.litertlm");
    }
}
