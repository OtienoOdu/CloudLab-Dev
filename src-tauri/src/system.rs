use crate::models::{HostSystemInfo, PreflightDiagnostics, VirtualBoxStatus};
use crate::db::Database;
use std::collections::HashSet;
use std::net::TcpListener;
use std::path::Path;
use sysinfo::{CpuRefreshKind, Disks, MemoryRefreshKind, RefreshKind, System};

pub fn detect_host_system_info(storage_path: &str) -> HostSystemInfo {
    // Only refresh memory & CPU (avoids expensive full Windows process-table enumeration)
    let sys = System::new_with_specifics(
        RefreshKind::nothing()
            .with_memory(MemoryRefreshKind::everything())
            .with_cpu(CpuRefreshKind::everything()),
    );

    let total_ram_mb = sys.total_memory() / (1024 * 1024);
    let available_ram_mb = sys.available_memory() / (1024 * 1024);
    let used_ram_mb = total_ram_mb.saturating_sub(available_ram_mb);
    let logical_cpus = sys.cpus().len().max(1) as u32;
    let physical_cores = sys.physical_core_count().unwrap_or(logical_cpus as usize) as u32;
    let cpu_brand = sys
        .cpus()
        .first()
        .map(|c| c.brand().trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Unknown CPU".to_string());

    let disks = Disks::new_with_refreshed_list();
    let target = Path::new(storage_path);
    let best_disk = disks
        .iter()
        .filter(|d| target.starts_with(d.mount_point()))
        .max_by_key(|d| d.mount_point().as_os_str().len())
        .or_else(|| disks.iter().next());

    let (total_disk_gb, available_disk_gb) = best_disk
        .map(|d| {
            (
                d.total_space() / (1024 * 1024 * 1024),
                d.available_space() / (1024 * 1024 * 1024),
            )
        })
        .unwrap_or((0, 0));

    // Conservative recommendation: reserve 4 GB for host OS, 2 GB per typical lab VM.
    let ram_budget_vms = total_ram_mb.saturating_sub(4096) / 2048;
    let cpu_budget_vms = (logical_cpus.saturating_sub(2) / 2).max(1) as u64;
    let recommended_max_vms = ram_budget_vms.min(cpu_budget_vms).clamp(1, 8) as u32;

    HostSystemInfo {
        os_name: System::name().unwrap_or_else(|| std::env::consts::OS.to_string()),
        os_version: System::os_version().unwrap_or_else(|| "Unknown".to_string()),
        cpu_brand,
        physical_cores,
        logical_cpus,
        total_ram_mb,
        available_ram_mb,
        used_ram_mb,
        storage_path: storage_path.to_string(),
        total_disk_gb,
        available_disk_gb,
        recommended_max_vms,
    }
}

pub fn is_localhost_port_available(port: u16) -> bool {
    TcpListener::bind(("127.0.0.1", port)).is_ok()
}

pub fn allocate_free_port(preferred_start: u16, reserved: &HashSet<u16>) -> Option<u16> {
    for port in preferred_start..=65000 {
        if !reserved.contains(&port) && is_localhost_port_available(port) {
            return Some(port);
        }
    }
    None
}

pub fn build_preflight_diagnostics(
    db: &Database,
    host: HostSystemInfo,
    vbox: VirtualBoxStatus,
) -> PreflightDiagnostics {
    let cached_images = db.list_cached_images().unwrap_or_default();
    let mut warnings = Vec::new();
    let mut blockers = Vec::new();

    if !vbox.installed {
        blockers.push(
            "Oracle VirtualBox was not detected. Install VirtualBox or configure the VBoxManage path in Settings.".into(),
        );
    }

    if let Some(false) = vbox.hw_virtualization_supported {
        warnings.push(
            "Hardware virtualization (VT-x / AMD-V) appears disabled. Enable SVM/VT-x in BIOS/UEFI or check Windows Hyper-V compatibility settings.".into(),
        );
    }

    if host.total_ram_mb < 4096 {
        blockers.push(
            "Host has less than 4 GB RAM. Running Ubuntu Server VMs requires at least 4 GB host memory.".into(),
        );
    } else if host.available_ram_mb < 1536 {
        warnings.push(format!(
            "Only {} MB of free host RAM currently available. Close memory-heavy applications before starting a Droplet.",
            host.available_ram_mb
        ));
    }

    if host.available_disk_gb < 15 {
        warnings.push(format!(
            "Only {} GB free disk space at {}. Keep at least 20 GB free for Ubuntu images and VM disks.",
            host.available_disk_gb, host.storage_path
        ));
    }

    if cached_images.is_empty() {
        warnings.push(
            "No Ubuntu Server cloud image is cached yet. CloudLab will download and verify Ubuntu 24.04 LTS on first Droplet creation.".into(),
        );
    }

    let can_create_vm = blockers.is_empty();

    PreflightDiagnostics {
        host,
        vbox,
        cached_images,
        can_create_vm,
        warnings,
        blockers,
    }
}
