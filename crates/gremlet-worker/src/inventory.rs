//! What the worker reports about the machine (WRK-5).

use std::path::Path;

use sysinfo::{Disks, MemoryRefreshKind, RefreshKind, System};

use gremlet_proto::v1::{Heartbeat, Inventory};

/// The operating system as the protocol names it.
pub fn os() -> &'static str {
    std::env::consts::OS
}

/// The CPU architecture as the protocol names it.
pub fn arch() -> &'static str {
    std::env::consts::ARCH
}

/// The machine's host name, or "unknown".
pub fn hostname() -> String {
    System::host_name().unwrap_or_else(|_| "unknown".to_owned())
}

fn memory() -> Option<System> {
    System::new_with_specifics(RefreshKind::nothing().with_memory(MemoryRefreshKind::everything()))
        .ok()
}

/// Free space on the disk that holds `path`.
pub(crate) fn disk_free(path: &Path) -> u64 {
    let Ok(disks) = Disks::new_with_refreshed_list() else {
        return 0;
    };
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    disks
        .iter()
        .filter(|disk| path.starts_with(disk.mount_point()))
        .max_by_key(|disk| disk.mount_point().as_os_str().len())
        .map_or(0, sysinfo::Disk::available_space)
}

/// The inventory sent in Hello. Harnesses and accounts arrive with the adapters.
pub fn collect(state_dir: &Path) -> Inventory {
    Inventory {
        hostname: hostname(),
        os: os().to_owned(),
        os_version: System::long_os_version().unwrap_or_default(),
        arch: arch().to_owned(),
        cpu_count: std::thread::available_parallelism()
            .map_or(0, |n| u32::try_from(n.get()).unwrap_or(u32::MAX)),
        memory_bytes: memory().map_or(0, |system| system.total_memory()),
        disk_free_bytes: disk_free(state_dir),
        ..Inventory::default()
    }
}

/// A heartbeat with the current load.
pub fn heartbeat(state_dir: &Path) -> Heartbeat {
    Heartbeat {
        sent_at: Some(std::time::SystemTime::now().into()),
        load_1m: System::load_average().map_or(0.0, |load| load.one),
        memory_free_bytes: memory().map_or(0, |system| system.available_memory()),
        disk_free_bytes: disk_free(state_dir),
        ..Heartbeat::default()
    }
}
