//! Storage device classifier for topology-aware I/O concurrency throttling.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Classified physical backing device class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceClass {
    NvmeSsd,
    SataOrUsbSsd,
    RotationalHdd,
    NetworkShare,
}

/// Concurrency and buffer sizing profile derived from [`DeviceClass`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceProfile {
    pub class: DeviceClass,
    pub max_concurrent_tasks: usize,
    pub io_threads_per_task: usize,
    pub buffer_bytes: usize,
}

impl DeviceProfile {
    /// Returns the tuned scheduler profile for a given device class.
    pub fn for_class(class: DeviceClass, cpu_cores: usize) -> Self {
        let cores = cpu_cores.max(1);
        match class {
            DeviceClass::NvmeSsd => Self {
                class,
                max_concurrent_tasks: 4,
                io_threads_per_task: cores.min(8),
                buffer_bytes: 256 * 1024,
            },
            DeviceClass::SataOrUsbSsd => Self {
                class,
                max_concurrent_tasks: 2,
                io_threads_per_task: cores.min(4),
                buffer_bytes: 512 * 1024,
            },
            DeviceClass::RotationalHdd => Self {
                class,
                max_concurrent_tasks: 1,
                io_threads_per_task: 1,
                buffer_bytes: 2 * 1024 * 1024,
            },
            DeviceClass::NetworkShare => Self {
                class,
                max_concurrent_tasks: 2,
                io_threads_per_task: 2,
                buffer_bytes: 1024 * 1024,
            },
        }
    }
}

/// Classifies the storage device backing `path`.
pub fn classify_path(path: &Path) -> DeviceProfile {
    let cores = std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get);

    let s = path.to_string_lossy();
    if s.starts_with("http://")
        || s.starts_with("https://")
        || s.starts_with("s3://")
        || s.starts_with("\\\\")
    {
        return DeviceProfile::for_class(DeviceClass::NetworkShare, cores);
    }

    #[cfg(target_os = "linux")]
    {
        if let Ok(mounts) = std::fs::read_to_string("/proc/mounts") {
            let abs = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
            let abs_str = abs.to_string_lossy();
            let mut best_match: Option<(&str, &str, &str)> = None;
            for line in mounts.lines() {
                let mut cols = line.split_whitespace();
                let (Some(dev), Some(mnt), Some(fstype)) = (cols.next(), cols.next(), cols.next())
                else {
                    continue;
                };
                if abs_str.starts_with(mnt)
                    && best_match.is_none_or(|(_, prev_mnt, _)| mnt.len() > prev_mnt.len())
                {
                    best_match = Some((dev, mnt, fstype));
                }
            }
            if let Some((dev, _, fstype)) = best_match {
                if matches!(fstype, "cifs" | "nfs" | "nfs4" | "fuse.sshfs" | "smbfs") {
                    return DeviceProfile::for_class(DeviceClass::NetworkShare, cores);
                }
                if dev.contains("nvme") {
                    return DeviceProfile::for_class(DeviceClass::NvmeSsd, cores);
                }
                if let Some(base) = dev.rsplit('/').next() {
                    let disk = base.trim_end_matches(|c: char| c.is_ascii_digit());
                    let rot_path = format!("/sys/block/{disk}/queue/rotational");
                    if let Ok(rot) = std::fs::read_to_string(rot_path) {
                        return if rot.trim() == "1" {
                            DeviceProfile::for_class(DeviceClass::RotationalHdd, cores)
                        } else {
                            DeviceProfile::for_class(DeviceClass::SataOrUsbSsd, cores)
                        };
                    }
                }
            }
        }
        DeviceProfile::for_class(DeviceClass::SataOrUsbSsd, cores)
    }

    #[cfg(target_os = "macos")]
    {
        // Modern Apple Silicon / Intel Macs use NVMe SSDs for internal volumes; network mounts live under /Volumes.
        let class = if s.starts_with("/Volumes/") {
            DeviceClass::SataOrUsbSsd
        } else {
            DeviceClass::NvmeSsd
        };
        DeviceProfile::for_class(class, cores)
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        DeviceProfile::for_class(DeviceClass::SataOrUsbSsd, cores)
    }
}
