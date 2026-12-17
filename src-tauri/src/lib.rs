pub mod ai;
pub mod ai_tools;
pub mod cloud_init;
pub mod cloudflare;
pub mod crypto;
pub mod db;
pub mod deployer;
pub mod dns_providers;
pub mod error;
pub mod fullstack_deploy;
pub mod images;
pub mod keys;
pub mod learning;
pub mod mobile_bridge;
pub mod models;
pub mod monitor;
pub mod notifier;
pub mod platform;
pub mod projects;
pub mod provisioner;
pub mod ssh;
pub mod system;
pub mod transfer;
pub mod tunnels;
pub mod updater;
pub mod validation;
pub mod vbox;

use ai::AiCoordinator;
use chrono::Utc;
use db::Database;
use error::{AppResult, CloudLabError};
use fullstack_deploy::DeploymentCoordinator;
use mobile_bridge::MobileBridgeManager;
use models::*;
use monitor::MonitorCollector;
use provisioner::ProvisionCoordinator;
use ssh::TerminalManager;
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, Manager, State};
use updater::OtaUpdaterManager;
use uuid::Uuid;
use vbox::VBoxEngine;

struct AppState {
    db: Database,
    provisioner: ProvisionCoordinator,
    deployer: DeploymentCoordinator,
    terminals: TerminalManager,
    monitor: MonitorCollector,
    updater: OtaUpdaterManager,
    ai: AiCoordinator,
    mobile: MobileBridgeManager,
}

impl AppState {
    fn tool_context(&self, app: Option<AppHandle>) -> ai_tools::ToolContext {
        ai_tools::ToolContext {
            app,
            db: self.db.clone(),
            provisioner: self.provisioner.clone(),
            deployer: self.deployer.clone(),
            monitor: self.monitor.clone(),
            updater: self.updater.clone(),
        }
    }
}

#[tauri::command]
async fn send_test_notification(state: State<'_, AppState>) -> AppResult<()> {
    let paired_count = state.db.list_paired_mobile_devices().map(|d| d.len()).unwrap_or(0);
    let body = if paired_count > 0 {
        format!(
            "Windows OS notification + sound active, and broadcast sent to {} paired mobile device(s).",
            paired_count
        )
    } else {
        "Windows OS notification + sound is working! Pair a phone to receive alerts on Android too."
            .to_string()
    };
    notifier::notify_direct(
        "test_notification",
        "system",
        "success",
        "CloudLab Notifications Active",
        &body,
        None,
        true,
    );
    Ok(())
}

#[tauri::command]
async fn get_settings(state: State<'_, AppState>) -> AppResult<AppSettings> {
    state.db.get_settings()
}

#[tauri::command]
async fn save_settings(state: State<'_, AppState>, settings: AppSettings) -> AppResult<AppSettings> {
    if !settings.vbox_manage_path.trim().is_empty() {
        validation::validate_vbox_binary_path(&settings.vbox_manage_path)?;
    }
    validation::validate_directory_path(&settings.vm_storage_dir)?;
    validation::validate_directory_path(&settings.image_cache_dir)?;
    state.db.save_settings(&settings)?;
    state.db.log_activity(
        None,
        None,
        "settings_updated",
        "info",
        "Updated application settings",
        None,
    )?;
    Ok(settings)
}

#[tauri::command]
async fn get_preflight_diagnostics(state: State<'_, AppState>) -> AppResult<PreflightDiagnostics> {
    let settings = state.db.get_settings()?;
    let host = system::detect_host_system_info(&settings.vm_storage_dir);
    let vbox = VBoxEngine::detect_status(&settings.vbox_manage_path).await;
    Ok(system::build_preflight_diagnostics(&state.db, host, vbox))
}

#[tauri::command]
async fn get_host_system_info(state: State<'_, AppState>) -> AppResult<HostSystemInfo> {
    let settings = state.db.get_settings()?;
    Ok(system::detect_host_system_info(&settings.vm_storage_dir))
}

#[tauri::command]
async fn validate_allocation(
    state: State<'_, AppState>,
    vcpus: u32,
    ram_mb: u64,
    disk_gb: u64,
) -> AppResult<ResourceValidationResult> {
    let settings = state.db.get_settings()?;
    let host = system::detect_host_system_info(&settings.vm_storage_dir);
    let droplets = state.db.list_droplets()?;
    let running_ram: u64 = droplets
        .iter()
        .filter(|d| matches!(d.status, DropletStatus::Running | DropletStatus::Booting | DropletStatus::Provisioning))
        .map(|d| d.ram_mb)
        .sum();
    let running_vcpus: u32 = droplets
        .iter()
        .filter(|d| matches!(d.status, DropletStatus::Running | DropletStatus::Booting | DropletStatus::Provisioning))
        .map(|d| d.vcpus)
        .sum();
    let active_vms = droplets
        .iter()
        .filter(|d| matches!(d.status, DropletStatus::Running | DropletStatus::Booting | DropletStatus::Provisioning))
        .count() as u32;

    Ok(validation::validate_resource_allocation(
        &host,
        &settings,
        running_ram,
        running_vcpus,
        active_vms,
        vcpus,
        ram_mb,
        disk_gb,
    ))
}

#[tauri::command]
async fn list_os_images() -> AppResult<Vec<OsImageDefinition>> {
    Ok(images::catalog())
}

#[tauri::command]
async fn list_cached_images(state: State<'_, AppState>) -> AppResult<Vec<CachedImageInfo>> {
    state.db.list_cached_images()
}

#[tauri::command]
async fn download_os_image(
    app: AppHandle,
    state: State<'_, AppState>,
    image_id: String,
) -> AppResult<CachedImageInfo> {
    let settings = state.db.get_settings()?;
    let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;
    let cache_dir = validation::validate_directory_path(&settings.image_cache_dir)?;
    let info = images::ensure_cached_base_vdi(Some(&app), &state.db, &vbox, &cache_dir, &image_id).await?;
    state.db.log_activity(
        None,
        None,
        "image_cached",
        "success",
        &format!("Downloaded and verified {}", info.name),
        Some(&format!("SHA-256: {}...", &info.sha256[..16])),
    )?;
    Ok(info)
}

#[tauri::command]
async fn delete_cached_image(state: State<'_, AppState>, image_id: String) -> AppResult<()> {
    if let Some(path) = state.db.delete_cached_image(&image_id)? {
        let p = PathBuf::from(path);
        if p.exists() {
            let _ = std::fs::remove_file(p);
        }
    }
    Ok(())
}

#[tauri::command]
async fn list_ssh_keys(state: State<'_, AppState>) -> AppResult<Vec<SshKeyRecord>> {
    state.db.list_ssh_keys()
}

#[tauri::command]
async fn generate_ssh_key(state: State<'_, AppState>, name: String) -> AppResult<SshKeyRecord> {
    keys::generate_managed_ssh_key(&state.db, &name)
}

#[tauri::command]
async fn import_ssh_key(
    state: State<'_, AppState>,
    name: String,
    public_key: String,
) -> AppResult<SshKeyRecord> {
    keys::import_public_ssh_key(&state.db, &name, &public_key)
}

#[tauri::command]
async fn delete_ssh_key(state: State<'_, AppState>, id: String) -> AppResult<()> {
    if let Some(priv_path) = state.db.delete_ssh_key(&id)? {
        let _ = std::fs::remove_file(priv_path);
    }
    Ok(())
}

#[tauri::command]
async fn list_droplets(state: State<'_, AppState>) -> AppResult<Vec<Droplet>> {
    state.db.list_droplets()
}

#[tauri::command]
async fn sync_droplets_state(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<Vec<Droplet>> {
    let settings = state.db.get_settings()?;
    let droplets = state.db.list_droplets()?;
    if let Ok(vbox) = VBoxEngine::resolve(&settings.vbox_manage_path) {
        let futs = droplets.iter().map(|d| {
            let app_ref = &app;
            let db_ref = &state.db;
            let prov_ref = &state.provisioner;
            let vbox_ref = &vbox;
            async move {
                let _ = provisioner::reconcile_droplet_status(
                    Some(app_ref),
                    db_ref,
                    prov_ref,
                    vbox_ref,
                    d,
                    false,
                )
                .await;
            }
        });
        futures_util::future::join_all(futs).await;
    }
    state.db.list_droplets()
}

#[tauri::command]
async fn create_droplet(
    app: AppHandle,
    state: State<'_, AppState>,
    request: CreateDropletRequest,
) -> AppResult<Droplet> {
    provisioner::start_create_droplet(
        Some(app),
        state.db.clone(),
        state.provisioner.clone(),
        request,
    )
    .await
}

#[tauri::command]
async fn cancel_droplet_provisioning(
    app: AppHandle,
    state: State<'_, AppState>,
    droplet_id: String,
) -> AppResult<bool> {
    // 1. Signal any active in-memory provisioning or boot task first
    if state.provisioner.cancel(&droplet_id).await {
        return Ok(true);
    }

    // 2. Orphaned transient state recovery (e.g., after app close, PC reboot, or failed VM start):
    //    Reconcile immediately against VirtualBox so the Droplet can never remain wedged.
    let droplet = state.db.get_droplet(&droplet_id)?;
    if !provisioner::is_transient_status(&droplet.status) {
        return Ok(false);
    }

    let settings = state.db.get_settings()?;
    let resolved_status = if let Ok(vbox) = VBoxEngine::resolve(&settings.vbox_manage_path) {
        // If a cancelled VM was stuck mid-boot in VirtualBox without SSH, power it off cleanly
        if matches!(
            droplet.status,
            DropletStatus::Booting | DropletStatus::WaitingForSsh
        ) {
            if let Ok(st) = vbox.get_vm_runtime_state(&droplet.vbox_name).await {
                if st == "running" {
                    let _ = vbox.poweroff_vm(&droplet.vbox_name).await;
                }
            }
        }
        provisioner::reconcile_droplet_status(
            Some(&app),
            &state.db,
            &state.provisioner,
            &vbox,
            &droplet,
            true,
        )
        .await
    } else {
        let _ = state.db.update_droplet_status(
            &droplet.id,
            &DropletStatus::Stopped,
            Some("Cancelled stale provisioning state."),
        );
        let _ = app.emit(
            "droplet-status",
            DropletStatusEvent {
                droplet_id: droplet.id.clone(),
                status: DropletStatus::Stopped,
                message: Some("Cancelled stale provisioning state.".into()),
            },
        );
        DropletStatus::Stopped
    };

    let _ = state.db.log_activity(
        Some(&droplet.id),
        Some(&droplet.name),
        "droplet_cancelled",
        "info",
        &format!(
            "Recovered Droplet '{}' from stuck '{}' state (now {})",
            droplet.name,
            droplet.status.as_str(),
            resolved_status.as_str()
        ),
        None,
    );
    Ok(true)
}

#[tauri::command]
async fn start_droplet(
    app: AppHandle,
    state: State<'_, AppState>,
    droplet_id: String,
) -> AppResult<Droplet> {
    let droplet = state.db.get_droplet(&droplet_id)?;
    let settings = state.db.get_settings()?;
    let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;

    // Register with ProvisionCoordinator so the boot sequence is tracked & cancellable
    let cancel_rx = state.provisioner.register(&droplet.id).await;
    state.db.update_droplet_status(
        &droplet.id,
        &DropletStatus::Booting,
        Some("Booting Ubuntu VM..."),
    )?;
    let _ = app.emit(
        "droplet-status",
        DropletStatusEvent {
            droplet_id: droplet.id.clone(),
            status: DropletStatus::Booting,
            message: Some("Booting Ubuntu VM...".into()),
        },
    );

    if let Err(err) = vbox.start_vm_headless(&droplet.vbox_name).await {
        // Never leave the Droplet wedged in `Booting` if VirtualBox refuses to start!
        state.provisioner.finish(&droplet.id).await;
        let fallback = match vbox.get_vm_runtime_state(&droplet.vbox_name).await {
            Ok(st) if st == "running" => DropletStatus::Running,
            _ => DropletStatus::Stopped,
        };
        let err_msg = format!("Failed to start VirtualBox VM: {}", err);
        let _ = state
            .db
            .update_droplet_status(&droplet.id, &fallback, Some(&err_msg));
        let _ = app.emit(
            "droplet-status",
            DropletStatusEvent {
                droplet_id: droplet.id.clone(),
                status: fallback,
                message: Some(err_msg.clone()),
            },
        );
        let _ = state.db.log_activity(
            Some(&droplet.id),
            Some(&droplet.name),
            "droplet_start_failed",
            "error",
            &format!("Failed to start Droplet '{}'", droplet.name),
            Some(&err_msg),
        );
        return Err(err);
    }

    let db = state.db.clone();
    let prov = state.provisioner.clone();
    let d_clone = droplet.clone();
    let vbox_clone = vbox.clone();
    tokio::spawn(async move {
        let _ = db.update_droplet_status(
            &d_clone.id,
            &DropletStatus::WaitingForSsh,
            Some("Waiting for SSH..."),
        );
        let _ = app.emit(
            "droplet-status",
            DropletStatusEvent {
                droplet_id: d_clone.id.clone(),
                status: DropletStatus::WaitingForSsh,
                message: Some("Waiting for SSH...".into()),
            },
        );

        let mut ready = false;
        let mut cancelled = false;
        let mut vm_died_reason: Option<String> = None;

        for attempt in 0..45 {
            if *cancel_rx.borrow() {
                cancelled = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            if *cancel_rx.borrow() {
                cancelled = true;
                break;
            }

            // Detect early VirtualBox crash / unexpected poweroff so we never hang 90s
            if attempt > 0 && attempt % 3 == 0 {
                if let Ok(vm_st) = vbox_clone.get_vm_runtime_state(&d_clone.vbox_name).await {
                    if matches!(vm_st.as_str(), "poweroff" | "aborted" | "saved") {
                        vm_died_reason = Some(format!(
                            "VirtualBox VM stopped unexpectedly during boot (state: {}).",
                            vm_st
                        ));
                        break;
                    }
                }
            }

            if let Some(ref kid) = d_clone.ssh_key_id {
                if let Ok(kp) = keys::load_private_key_for_droplet(&db, kid) {
                    if let Ok(out) = ssh::exec_remote(
                        &d_clone.ssh_host,
                        d_clone.ssh_port,
                        &d_clone.ssh_user,
                        kp,
                        "true",
                        6,
                    )
                    .await
                    {
                        if out.exit_code == 0 {
                            ready = true;
                            break;
                        }
                    }
                }
            } else if tokio::net::TcpStream::connect((d_clone.ssh_host.as_str(), d_clone.ssh_port))
                .await
                .is_ok()
            {
                ready = true;
                break;
            }
        }

        let (final_st, msg) = if cancelled {
            let _ = vbox_clone.poweroff_vm(&d_clone.vbox_name).await;
            (
                DropletStatus::Stopped,
                Some("Boot cancelled by user.".into()),
            )
        } else if let Some(reason) = vm_died_reason {
            (DropletStatus::Stopped, Some(reason))
        } else if ready {
            (DropletStatus::Running, Some("Ubuntu Server is online.".into()))
        } else {
            // Check if VM is actually still running vs stopped
            let st = match vbox_clone.get_vm_runtime_state(&d_clone.vbox_name).await {
                Ok(s) if s == "running" => DropletStatus::Error,
                _ => DropletStatus::Stopped,
            };
            (
                st,
                Some("Timed out waiting for SSH after boot. Click Start or open VirtualBox console to inspect.".into()),
            )
        };

        let _ = db.update_droplet_status(&d_clone.id, &final_st, msg.as_deref());
        let _ = app.emit(
            "droplet-status",
            DropletStatusEvent {
                droplet_id: d_clone.id.clone(),
                status: final_st.clone(),
                message: msg.clone(),
            },
        );
        if matches!(final_st, DropletStatus::Running) {
            let _ = db.log_activity(
                Some(&d_clone.id),
                Some(&d_clone.name),
                "droplet_ready",
                "success",
                &format!("Droplet '{}' is online and SSH-ready", d_clone.name),
                None,
            );
        } else if matches!(final_st, DropletStatus::Error) {
            let _ = db.log_activity(
                Some(&d_clone.id),
                Some(&d_clone.name),
                "droplet_error",
                "error",
                &format!("Droplet '{}' timed out waiting for SSH", d_clone.name),
                msg.as_deref(),
            );
        }
        prov.finish(&d_clone.id).await;
    });

    state.db.log_activity(
        Some(&droplet.id),
        Some(&droplet.name),
        "vm_started",
        "info",
        &format!("Started Droplet '{}'", droplet.name),
        None,
    )?;

    state.db.get_droplet(&droplet_id)
}

#[tauri::command]
async fn stop_droplet(
    state: State<'_, AppState>,
    droplet_id: String,
    force: bool,
) -> AppResult<Droplet> {
    let droplet = state.db.get_droplet(&droplet_id)?;
    let settings = state.db.get_settings()?;
    let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;

    if force {
        vbox.poweroff_vm(&droplet.vbox_name).await?;
    } else {
        let _ = vbox.stop_vm_acpi(&droplet.vbox_name).await;
        // Wait up to 20s for graceful ACPI shutdown before poweroff
        for _ in 0..10 {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            if let Ok(st) = vbox.get_vm_runtime_state(&droplet.vbox_name).await {
                if st == "poweroff" {
                    break;
                }
            }
        }
        if let Ok(st) = vbox.get_vm_runtime_state(&droplet.vbox_name).await {
            if st == "running" {
                let _ = vbox.poweroff_vm(&droplet.vbox_name).await;
            }
        }
    }

    state.db.update_droplet_status(&droplet.id, &DropletStatus::Stopped, Some("VM powered off."))?;
    state.db.log_activity(
        Some(&droplet.id),
        Some(&droplet.name),
        "vm_stopped",
        "info",
        &format!("{} Droplet '{}'", if force { "Powered off" } else { "Stopped" }, droplet.name),
        None,
    )?;
    state.db.get_droplet(&droplet_id)
}

#[tauri::command]
async fn reboot_droplet(
    state: State<'_, AppState>,
    droplet_id: String,
) -> AppResult<Droplet> {
    let droplet = state.db.get_droplet(&droplet_id)?;
    let settings = state.db.get_settings()?;
    let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;

    state.db.update_droplet_status(&droplet.id, &DropletStatus::Rebooting, Some("Rebooting Ubuntu..."))?;
    vbox.reboot_vm(&droplet.vbox_name).await?;
    state.db.log_activity(
        Some(&droplet.id),
        Some(&droplet.name),
        "vm_rebooted",
        "info",
        &format!("Rebooted Droplet '{}'", droplet.name),
        None,
    )?;
    state.db.get_droplet(&droplet_id)
}

#[tauri::command]
async fn resize_droplet(
    state: State<'_, AppState>,
    droplet_id: String,
    vcpus: u32,
    ram_mb: u64,
    plan_id: String,
) -> AppResult<Droplet> {
    let droplet = state.db.get_droplet(&droplet_id)?;
    if droplet.status != DropletStatus::Stopped {
        return Err(CloudLabError::Validation(
            "Stop the Droplet before resizing CPU and RAM in VirtualBox.".into(),
        ));
    }
    let settings = state.db.get_settings()?;
    let host = system::detect_host_system_info(&settings.vm_storage_dir);
    let check = validation::validate_resource_allocation(
        &host,
        &settings,
        0,
        0,
        0,
        vcpus,
        ram_mb,
        droplet.disk_gb,
    );
    if !check.allowed {
        return Err(CloudLabError::ResourceLimit(check.errors.join(" ")));
    }
    let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;
    vbox.update_vm_compute(&droplet.vbox_name, vcpus, ram_mb).await?;
    let cost = ((vcpus as f64 * 3.0) + ((ram_mb as f64 / 1024.0) * 3.0) + (droplet.disk_gb as f64 * 0.05)).max(4.0);
    state.db.update_droplet_resources(&droplet.id, vcpus, ram_mb, droplet.disk_gb, &plan_id, cost)?;
    state.db.log_activity(
        Some(&droplet.id),
        Some(&droplet.name),
        "vm_resized",
        "info",
        &format!("Resized '{}' to {} vCPU / {} MB RAM", droplet.name, vcpus, ram_mb),
        None,
    )?;
    state.db.get_droplet(&droplet_id)
}

#[tauri::command]
async fn delete_droplet(state: State<'_, AppState>, droplet_id: String) -> AppResult<()> {
    let droplet = state.db.get_droplet(&droplet_id)?;
    state.db.update_droplet_status(&droplet.id, &DropletStatus::Destroying, Some("Destroying VM..."))?;

    // Best-effort remote Cloudflare Tunnel cleanup so destroyed VMs do not leave orphaned tunnels
    if let Ok(tunnels) = state.db.list_cloudflare_tunnels() {
        for tun in tunnels.into_iter().filter(|t| t.droplet_id == droplet.id) {
            cloudflare::cleanup_remote_tunnel(&state.db, &tun).await;
        }
    }
    let _ = state.db.delete_tunnels_and_domains_for_droplet(&droplet.id);

    let settings = state.db.get_settings()?;
    if let Ok(vbox) = VBoxEngine::resolve(&settings.vbox_manage_path) {
        let _ = vbox.delete_vm_and_files(&droplet.vbox_name).await;
    }
    let vm_dir = PathBuf::from(&settings.vm_storage_dir).join(&droplet.vbox_name);
    if vm_dir.exists() {
        let _ = std::fs::remove_dir_all(&vm_dir);
    }
    state.db.delete_droplet(&droplet.id)?;
    state.db.log_activity(
        None,
        Some(&droplet.name),
        "vm_destroyed",
        "warning",
        &format!("Destroyed Droplet '{}', cleaned up tunnels, and deleted VirtualBox files", droplet.name),
        None,
    )?;
    Ok(())
}

#[tauri::command]
async fn add_port_forward(
    state: State<'_, AppState>,
    droplet_id: String,
    name: String,
    protocol: String,
    host_port: u16,
    guest_port: u16,
) -> AppResult<PortForward> {
    let clean_name = validation::validate_safe_label(&name, "Rule name")?
        .replace(' ', "-")
        .to_lowercase();
    validation::validate_port(host_port, false)?;
    validation::validate_port(guest_port, true)?;

    let used = state.db.list_used_host_ports()?;
    if used.contains(&host_port) || !system::is_localhost_port_available(host_port) {
        return Err(CloudLabError::PortConflict(format!(
            "Host port {} is already in use.",
            host_port
        )));
    }

    let droplet = state.db.get_droplet(&droplet_id)?;
    let settings = state.db.get_settings()?;
    let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;

    let pf = PortForward {
        id: Uuid::new_v4().to_string(),
        droplet_id: droplet.id.clone(),
        name: clean_name,
        protocol: if protocol.eq_ignore_ascii_case("udp") { "udp".into() } else { "tcp".into() },
        host_ip: "127.0.0.1".into(),
        host_port,
        guest_port,
    };

    vbox.add_port_forward(&droplet.vbox_name, droplet.status == DropletStatus::Running, &pf)
        .await?;
    state.db.add_port_forward(&pf)?;
    state.db.log_activity(
        Some(&droplet.id),
        Some(&droplet.name),
        "port_forwarded",
        "info",
        &format!("Forwarded localhost:{} -> {}:{}", host_port, droplet.name, guest_port),
        None,
    )?;
    Ok(pf)
}

#[tauri::command]
async fn remove_port_forward(
    state: State<'_, AppState>,
    droplet_id: String,
    rule_name: String,
) -> AppResult<()> {
    let droplet = state.db.get_droplet(&droplet_id)?;
    let settings = state.db.get_settings()?;
    let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;
    vbox.remove_port_forward(&droplet.vbox_name, droplet.status == DropletStatus::Running, &rule_name)
        .await?;
    state.db.remove_port_forward(&droplet.id, &rule_name)?;
    Ok(())
}

// --- Real SSH Terminal Commands ---

#[tauri::command]
async fn terminal_open(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    droplet_id: String,
    cols: u32,
    rows: u32,
) -> AppResult<()> {
    let droplet = state.db.get_droplet(&droplet_id)?;
    if droplet.status != DropletStatus::Running {
        return Err(CloudLabError::Ssh(format!(
            "Droplet '{}' is currently {}. Start it before opening a terminal.",
            droplet.name,
            droplet.status.as_str()
        )));
    }
    let key_id = droplet.ssh_key_id.as_deref().ok_or_else(|| {
        CloudLabError::Ssh("Droplet does not have a CloudLab-managed SSH key.".into())
    })?;
    let kp = keys::load_private_key_for_droplet(&state.db, key_id)?;

    state
        .terminals
        .open_session(
            app,
            session_id,
            droplet.ssh_host,
            droplet.ssh_port,
            droplet.ssh_user,
            kp,
            cols,
            rows,
        )
        .await
}

#[tauri::command]
async fn terminal_write(state: State<'_, AppState>, session_id: String, data: String) -> AppResult<()> {
    state.terminals.write(&session_id, &data).await
}

#[tauri::command]
async fn terminal_resize(
    state: State<'_, AppState>,
    session_id: String,
    cols: u32,
    rows: u32,
) -> AppResult<()> {
    state.terminals.resize(&session_id, cols, rows).await
}

#[tauri::command]
async fn terminal_close(state: State<'_, AppState>, session_id: String) -> AppResult<()> {
    state.terminals.close(&session_id).await;
    Ok(())
}

// --- Deployments ---

#[tauri::command]
async fn list_deployments(
    state: State<'_, AppState>,
    droplet_id: Option<String>,
) -> AppResult<Vec<DeploymentRecord>> {
    state.db.list_deployments(droplet_id.as_deref())
}

#[tauri::command]
async fn create_deployment(
    app: AppHandle,
    state: State<'_, AppState>,
    request: CreateDeploymentRequest,
) -> AppResult<DeploymentRecord> {
    deployer::start_deployment(app, state.db.clone(), request).await
}

#[tauri::command]
async fn delete_deployment(state: State<'_, AppState>, id: String) -> AppResult<()> {
    state.db.delete_deployment(&id)
}

// --- Real Monitoring ---

#[tauri::command]
async fn collect_droplet_metrics(
    state: State<'_, AppState>,
    droplet_id: String,
) -> AppResult<MetricsSample> {
    let droplet = state.db.get_droplet(&droplet_id)?;
    Ok(state.monitor.collect_droplet_sample(&state.db, &droplet).await)
}

#[tauri::command]
async fn get_metrics_history(
    state: State<'_, AppState>,
    droplet_id: String,
    limit: Option<u32>,
) -> AppResult<Vec<MetricsSample>> {
    state.db.get_metrics_history(&droplet_id, limit.unwrap_or(60))
}

// --- Real VirtualBox Snapshots ---

#[tauri::command]
async fn list_snapshots(
    state: State<'_, AppState>,
    droplet_id: Option<String>,
) -> AppResult<Vec<SnapshotRecord>> {
    if let Some(ref did) = droplet_id {
        if let Ok(droplet) = state.db.get_droplet(did) {
            let settings = state.db.get_settings()?;
            if let Ok(vbox) = VBoxEngine::resolve(&settings.vbox_manage_path) {
                if let Ok(live) = vbox.list_snapshots(did, &droplet.vbox_name).await {
                    let _ = state.db.replace_snapshots(did, &live);
                    return Ok(live);
                }
            }
        }
    }
    state.db.list_snapshots(droplet_id.as_deref())
}

#[tauri::command]
async fn create_snapshot(
    state: State<'_, AppState>,
    droplet_id: String,
    name: String,
    description: String,
) -> AppResult<Vec<SnapshotRecord>> {
    let clean_name = validation::validate_safe_label(&name, "Snapshot name")?;
    let droplet = state.db.get_droplet(&droplet_id)?;
    let settings = state.db.get_settings()?;
    let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;

    vbox.create_snapshot(&droplet.vbox_name, &clean_name, &description)
        .await?;
    let snaps = vbox.list_snapshots(&droplet.id, &droplet.vbox_name).await?;
    state.db.replace_snapshots(&droplet.id, &snaps)?;
    state.db.log_activity(
        Some(&droplet.id),
        Some(&droplet.name),
        "snapshot_created",
        "success",
        &format!("Created VirtualBox snapshot '{}' on {}", clean_name, droplet.name),
        Some(&description),
    )?;
    Ok(snaps)
}

#[tauri::command]
async fn restore_snapshot(
    state: State<'_, AppState>,
    droplet_id: String,
    snapshot_uuid: String,
) -> AppResult<()> {
    let droplet = state.db.get_droplet(&droplet_id)?;
    let settings = state.db.get_settings()?;
    let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;

    vbox.restore_snapshot(&droplet.vbox_name, &snapshot_uuid).await?;
    state.db.update_droplet_status(&droplet.id, &DropletStatus::Stopped, Some("Snapshot restored. Start Droplet to boot."))?;
    state.db.log_activity(
        Some(&droplet.id),
        Some(&droplet.name),
        "snapshot_restored",
        "warning",
        &format!("Restored snapshot on '{}'", droplet.name),
        None,
    )?;
    Ok(())
}

#[tauri::command]
async fn delete_snapshot(
    state: State<'_, AppState>,
    droplet_id: String,
    snapshot_uuid: String,
) -> AppResult<Vec<SnapshotRecord>> {
    let droplet = state.db.get_droplet(&droplet_id)?;
    let settings = state.db.get_settings()?;
    let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;

    vbox.delete_snapshot(&droplet.vbox_name, &snapshot_uuid).await?;
    let snaps = vbox.list_snapshots(&droplet.id, &droplet.vbox_name).await?;
    state.db.replace_snapshots(&droplet.id, &snaps)?;
    Ok(snaps)
}

// --- Dual-Layer Firewall (Real UFW + Simulated Cloud Firewall) ---

async fn get_ufw_status_inner(db: &Database, droplet_id: &str) -> AppResult<UfwStatus> {
    let droplet = db.get_droplet(droplet_id)?;
    if droplet.status != DropletStatus::Running {
        return Err(CloudLabError::Validation("Droplet must be running to inspect UFW.".into()));
    }
    let key_id = droplet.ssh_key_id.as_deref().ok_or_else(|| {
        CloudLabError::Validation("Droplet requires a managed SSH key.".into())
    })?;
    let kp = keys::load_private_key_for_droplet(db, key_id)?;
    let out = ssh::exec_remote(
        &droplet.ssh_host,
        droplet.ssh_port,
        &droplet.ssh_user,
        kp,
        "sudo ufw status numbered 2>&1 || true",
        15,
    )
    .await?;

    let raw = out.stdout;
    let active = raw.contains("Status: active");
    let mut rules = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            if let Some(end_bracket) = t.find(']') {
                if let Ok(num) = t[1..end_bracket].trim().parse::<u32>() {
                    let rest = t[end_bracket + 1..].trim();
                    let cols: Vec<&str> = rest.split("  ").map(str::trim).filter(|s| !s.is_empty()).collect();
                    rules.push(UfwRule {
                        number: num,
                        to: cols.first().copied().unwrap_or(rest).to_string(),
                        action: cols.get(1).copied().unwrap_or("ALLOW").to_string(),
                        from: cols.get(2).copied().unwrap_or("Anywhere").to_string(),
                    });
                }
            }
        }
    }

    Ok(UfwStatus { active, rules, raw })
}

async fn manage_ufw_rule_inner(
    db: &Database,
    droplet_id: &str,
    action: &str,
    target: &str,
) -> AppResult<UfwStatus> {
    let droplet = db.get_droplet(droplet_id)?;
    if droplet.status != DropletStatus::Running {
        return Err(CloudLabError::Validation("Droplet must be running to configure UFW.".into()));
    }
    let clean_target = validation::validate_ufw_target(action, target)?;
    let key_id = droplet.ssh_key_id.as_deref().ok_or_else(|| {
        CloudLabError::Validation("Droplet requires a managed SSH key.".into())
    })?;
    let kp = keys::load_private_key_for_droplet(db, key_id)?;

    let cmd = match action {
        "allow" => format!("sudo ufw allow {}", clean_target),
        "deny" => format!("sudo ufw deny {}", clean_target),
        "delete" => format!("sudo ufw --force delete {}", clean_target),
        "enable" => "sudo ufw allow 22/tcp && sudo ufw --force enable".to_string(),
        "disable" => "sudo ufw disable".to_string(),
        _ => return Err(CloudLabError::Validation("Unsupported UFW action.".into())),
    };

    ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, kp, &cmd, 15).await?;
    db.log_activity(
        Some(&droplet.id),
        Some(&droplet.name),
        "firewall_rule_added",
        "info",
        &format!("UFW {} {} on {}", action, target, droplet.name),
        None,
    )?;

    get_ufw_status_inner(db, droplet_id).await
}

#[tauri::command]
async fn get_ufw_status(state: State<'_, AppState>, droplet_id: String) -> AppResult<UfwStatus> {
    get_ufw_status_inner(&state.db, &droplet_id).await
}

#[tauri::command]
async fn manage_ufw_rule(
    state: State<'_, AppState>,
    droplet_id: String,
    action: String,
    target: String,
) -> AppResult<UfwStatus> {
    manage_ufw_rule_inner(&state.db, &droplet_id, &action, &target).await
}

#[tauri::command]
async fn list_cloud_firewall_rules(state: State<'_, AppState>) -> AppResult<Vec<CloudFirewallRule>> {
    state.db.list_cloud_firewall_rules()
}

#[tauri::command]
async fn add_cloud_firewall_rule(
    state: State<'_, AppState>,
    droplet_id: Option<String>,
    name: String,
    direction: String,
    protocol: String,
    port_range: String,
    source_cidr: String,
    action: String,
) -> AppResult<CloudFirewallRule> {
    let clean_name = validation::validate_safe_label(&name, "Rule name")?;
    let rule = CloudFirewallRule {
        id: Uuid::new_v4().to_string(),
        droplet_id,
        name: clean_name,
        direction,
        protocol,
        port_range,
        source_cidr,
        action,
        applied_to_ufw: false,
        created_at: Utc::now().to_rfc3339(),
    };
    state.db.insert_cloud_firewall_rule(&rule)?;
    Ok(rule)
}

#[tauri::command]
async fn delete_cloud_firewall_rule(state: State<'_, AppState>, id: String) -> AppResult<()> {
    state.db.delete_cloud_firewall_rule(&id)
}

#[tauri::command]
async fn apply_cloud_rule_to_ufw(
    state: State<'_, AppState>,
    rule_id: String,
    droplet_id: String,
) -> AppResult<UfwStatus> {
    let rules = state.db.list_cloud_firewall_rules()?;
    let rule = rules
        .into_iter()
        .find(|r| r.id == rule_id)
        .ok_or_else(|| CloudLabError::NotFound("Cloud firewall rule not found".into()))?;
    let target = format!("{}/{}", rule.port_range, rule.protocol.to_lowercase());
    let status = manage_ufw_rule_inner(&state.db, &droplet_id, &rule.action.to_lowercase(), &target).await?;
    state.db.mark_firewall_rule_applied(&rule_id)?;
    Ok(status)
}

// --- Real VDI Volumes ---

#[tauri::command]
async fn list_volumes(state: State<'_, AppState>) -> AppResult<Vec<VolumeRecord>> {
    state.db.list_volumes()
}

#[tauri::command]
async fn create_volume(
    state: State<'_, AppState>,
    name: String,
    size_gb: u64,
    droplet_id: Option<String>,
) -> AppResult<VolumeRecord> {
    let clean_name = validation::validate_safe_label(&name, "Volume name")?;
    if size_gb < 1 || size_gb > 200 {
        return Err(CloudLabError::Validation("Volume size must be between 1 and 200 GB.".into()));
    }
    let settings = state.db.get_settings()?;
    let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;
    let vol_dir = validation::validate_directory_path(&settings.vm_storage_dir)?.join("volumes");
    std::fs::create_dir_all(&vol_dir)?;
    let file_path = vol_dir.join(format!("{}.vdi", clean_name.to_lowercase().replace(' ', "-")));
    vbox.create_extra_vdi(&file_path, size_gb).await?;

    if let Some(ref did) = droplet_id {
        let droplet = state.db.get_droplet(did)?;
        if droplet.status == DropletStatus::Stopped {
            let _ = vbox.attach_extra_vdi(&droplet.vbox_name, 2, &file_path).await;
        }
    }

    let vol = VolumeRecord {
        id: Uuid::new_v4().to_string(),
        name: clean_name,
        droplet_id,
        size_gb,
        file_path: file_path.to_string_lossy().to_string(),
        filesystem: "ext4".into(),
        mount_path: Some("/mnt/volume".into()),
        real_vdi: true,
        created_at: Utc::now().to_rfc3339(),
    };
    state.db.insert_volume(&vol)?;
    state.db.log_activity(
        vol.droplet_id.as_deref(),
        None,
        "volume_created",
        "info",
        &format!("Created {} GB VirtualBox VDI volume '{}'", size_gb, vol.name),
        None,
    )?;
    Ok(vol)
}

#[tauri::command]
async fn delete_volume(state: State<'_, AppState>, id: String) -> AppResult<()> {
    if let Some(path) = state.db.delete_volume(&id)? {
        let _ = std::fs::remove_file(path);
    }
    Ok(())
}

// --- Learning Lab & Broken Server Challenges ---

#[tauri::command]
async fn list_learning_progress(state: State<'_, AppState>) -> AppResult<Vec<LearningProgressRecord>> {
    state.db.list_learning_progress()
}

#[tauri::command]
async fn validate_learning_item(
    state: State<'_, AppState>,
    droplet_id: String,
    item_id: String,
    item_type: String,
    elapsed_secs: u64,
) -> AppResult<LessonValidationResult> {
    learning::validate_lesson_or_challenge(&state.db, &droplet_id, &item_id, &item_type, elapsed_secs).await
}

#[tauri::command]
async fn inject_broken_server(state: State<'_, AppState>, droplet_id: String) -> AppResult<String> {
    learning::inject_broken_server_scenario(&state.db, &droplet_id).await
}

// --- Simulated Cloud Resources (Clearly Labeled Educational Simulations) ---

#[tauri::command]
async fn list_simulated_resources(
    state: State<'_, AppState>,
    kind: Option<String>,
) -> AppResult<Vec<SimulatedResource>> {
    state.db.list_simulated_resources(kind.as_deref())
}

#[tauri::command]
async fn create_simulated_resource(
    state: State<'_, AppState>,
    kind: String,
    name: String,
    region: String,
    target_droplet_id: Option<String>,
    config_json: String,
    monthly_cost: f64,
) -> AppResult<SimulatedResource> {
    let clean_name = validation::validate_safe_label(&name, "Resource name")?;
    let res = SimulatedResource {
        id: Uuid::new_v4().to_string(),
        kind,
        name: clean_name,
        region,
        target_droplet_id,
        config_json,
        monthly_cost,
        created_at: Utc::now().to_rfc3339(),
    };
    state.db.insert_simulated_resource(&res)?;
    Ok(res)
}

#[tauri::command]
async fn delete_simulated_resource(state: State<'_, AppState>, id: String) -> AppResult<()> {
    state.db.delete_simulated_resource(&id)
}

// --- Activity Feed ---

#[tauri::command]
async fn list_activities(
    state: State<'_, AppState>,
    droplet_id: Option<String>,
    limit: Option<u32>,
) -> AppResult<Vec<ActivityEvent>> {
    state.db.list_activities(droplet_id.as_deref(), limit.unwrap_or(100))
}

// ==================== v0.2 Projects, Full-Stack Deploy, Nginx, Domains, Cloudflare & Ask AI ====================

#[tauri::command]
async fn preview_zip_project(
    zip_path: String,
    exclusions: Option<Vec<String>>,
    max_archive_mb: Option<u64>,
) -> AppResult<ImportPreviewResult> {
    let ex = exclusions.unwrap_or_else(projects::default_exclusions);
    projects::preview_zip_archive(&zip_path, &ex, max_archive_mb.unwrap_or(500))
}

#[tauri::command]
async fn preview_folder_project(
    folder_path: String,
    exclusions: Option<Vec<String>>,
) -> AppResult<ImportPreviewResult> {
    let ex = exclusions.unwrap_or_else(projects::default_exclusions);
    projects::preview_folder(&folder_path, &ex)
}

#[tauri::command]
async fn list_projects(state: State<'_, AppState>) -> AppResult<Vec<ProjectRecord>> {
    state.db.list_projects()
}

#[tauri::command]
async fn create_project(
    state: State<'_, AppState>,
    request: CreateProjectRequest,
) -> AppResult<ProjectRecord> {
    let clean_name = validation::validate_safe_label(&request.name, "Project name")?;
    let slug = projects::slugify_project_name(&clean_name);
    let remote_base = request
        .remote_base_dir
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("/opt/cloudlab/projects/{}", slug));
    transfer::validate_remote_project_dir(&remote_base)?;

    if request.source_type == "git" {
        if let Some(ref url) = request.git_url {
            validation::validate_git_url(url)?;
        } else {
            return Err(CloudLabError::Validation("Git URL is required.".into()));
        }
    }

    let id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    let services: Vec<ProjectServiceConfig> = request
        .services
        .into_iter()
        .enumerate()
        .map(|(idx, s)| {
            let route_path = if s.service_type == "backend" {
                "/api".into()
            } else {
                "/".into()
            };
            ProjectServiceConfig {
                id: Uuid::new_v4().to_string(),
                project_id: id.clone(),
                name: projects::slugify_project_name(&s.name),
                service_type: s.service_type,
                framework: s.framework,
                runtime: s.runtime,
                root_dir: s.root_dir,
                install_command: s.install_command,
                build_command: s.build_command,
                start_command: s.start_command,
                output_dir: s.output_dir,
                port: s.port,
                health_path: s.health_path,
                deploy_method: s.deploy_method,
                route_path,
                status: "configured".into(),
                sort_order: idx as i32,
            }
        })
        .collect();

    let project = ProjectRecord {
        id: id.clone(),
        name: clean_name.clone(),
        slug: slug.clone(),
        description: request.description,
        source_type: request.source_type,
        source_path: request.source_path,
        git_url: request.git_url,
        git_branch: request.git_branch,
        git_commit: None,
        target_droplet_id: request.target_droplet_id,
        remote_base_dir: remote_base,
        exclusions: if request.exclusions.is_empty() {
            projects::default_exclusions()
        } else {
            request.exclusions
        },
        compose_file: validation::validate_compose_filename(
            request.compose_file.as_deref().unwrap_or("docker-compose.yml"),
        )?,
        env_file_name: validation::validate_env_filename(
            request.env_file_name.as_deref().unwrap_or(".env"),
        )?,
        proxy_mode: request
            .proxy_mode
            .filter(|s| s == "app_managed" || s == "cloudlab_nginx")
            .unwrap_or_else(|| "cloudlab_nginx".into()),
        build_timeout_secs: request.build_timeout_secs.unwrap_or(1200).clamp(120, 3600),
        status: "imported".into(),
        last_deployed_at: None,
        created_at: now.clone(),
        updated_at: now,
        services: services.clone(),
    };

    state.db.upsert_project(&project)?;
    state.db.replace_project_services(&id, &services)?;
    if let Some(ref tok) = request.git_token {
        if !tok.trim().is_empty() {
            state.db.set_secret(&format!("git_token_{}", id), tok.trim())?;
        }
    }
    state.db.log_activity(
        project.target_droplet_id.as_deref(),
        None,
        "project_imported",
        "info",
        &format!("Imported project '{}' ({} service(s))", clean_name, services.len()),
        None,
    )?;
    state.db.get_project(&id)
}

#[tauri::command]
async fn update_project_services(
    state: State<'_, AppState>,
    project_id: String,
    services: Vec<ProjectServiceConfig>,
) -> AppResult<ProjectRecord> {
    state.db.replace_project_services(&project_id, &services)?;
    state.db.get_project(&project_id)
}

#[tauri::command]
async fn delete_project(state: State<'_, AppState>, id: String) -> AppResult<()> {
    let _ = state.db.delete_secret(&format!("git_token_{}", id));
    state.db.delete_project(&id)
}

#[tauri::command]
async fn list_project_env_vars(
    state: State<'_, AppState>,
    project_id: String,
    environment: Option<String>,
) -> AppResult<Vec<ProjectEnvVar>> {
    // Return masked previews for secret rows so plaintext secrets never enter the WebView by default
    state
        .db
        .list_project_env_vars_masked(&project_id, environment.as_deref())
}

#[tauri::command]
async fn reveal_project_env_var(
    state: State<'_, AppState>,
    env_var_id: String,
) -> AppResult<String> {
    state.db.reveal_project_env_var(&env_var_id)
}

#[tauri::command]
async fn save_project_env_vars(
    state: State<'_, AppState>,
    project_id: String,
    environment: String,
    vars: Vec<ProjectEnvVar>,
) -> AppResult<Vec<ProjectEnvVar>> {
    state
        .db
        .replace_project_env_vars(&project_id, &environment, &vars)?;
    state
        .db
        .list_project_env_vars_masked(&project_id, Some(&environment))
}

#[tauri::command]
async fn update_project_settings(
    state: State<'_, AppState>,
    request: UpdateProjectSettingsRequest,
) -> AppResult<ProjectRecord> {
    let mut p = state.db.get_project(&request.project_id)?;
    p.compose_file = validation::validate_compose_filename(&request.compose_file)?;
    p.env_file_name = validation::validate_env_filename(&request.env_file_name)?;
    p.proxy_mode = if request.proxy_mode == "app_managed" {
        "app_managed".into()
    } else {
        "cloudlab_nginx".into()
    };
    p.build_timeout_secs = request.build_timeout_secs.clamp(120, 3600);
    p.exclusions = request.exclusions;
    p.updated_at = Utc::now().to_rfc3339();
    state.db.upsert_project(&p)?;
    state.db.get_project(&p.id)
}

#[tauri::command]
async fn deploy_project(
    app: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
    droplet_id: String,
    environment: String,
) -> AppResult<ProjectDeploymentRecord> {
    fullstack_deploy::start_project_deployment(
        Some(app),
        state.db.clone(),
        state.deployer.clone(),
        project_id,
        droplet_id,
        environment,
    )
    .await
}

#[tauri::command]
async fn cancel_project_deployment(
    state: State<'_, AppState>,
    deployment_id: String,
) -> AppResult<bool> {
    Ok(state.deployer.cancel(&deployment_id).await)
}

#[tauri::command]
async fn run_do_preflight_check(
    state: State<'_, AppState>,
    droplet_id: String,
    project_id: Option<String>,
) -> AppResult<DoPreflightResult> {
    fullstack_deploy::run_do_preflight_check(&state.db, &droplet_id, project_id.as_deref()).await
}

#[tauri::command]
async fn provision_swapfile(
    state: State<'_, AppState>,
    droplet_id: String,
    size_gb: u32,
) -> AppResult<String> {
    fullstack_deploy::provision_swapfile(&state.db, &droplet_id, size_gb).await
}

#[tauri::command]
async fn test_reboot_recovery(
    state: State<'_, AppState>,
    droplet_id: String,
) -> AppResult<DoPreflightResult> {
    fullstack_deploy::test_reboot_recovery(&state.db, &droplet_id).await
}

#[tauri::command]
async fn generate_do_export_script(
    state: State<'_, AppState>,
    project_id: String,
) -> AppResult<String> {
    fullstack_deploy::generate_do_export_script(&state.db, &project_id)
}

#[tauri::command]
async fn apply_vm_security_hardening(
    state: State<'_, AppState>,
    droplet_id: String,
) -> AppResult<String> {
    fullstack_deploy::apply_vm_security_hardening(&state.db, &droplet_id).await
}

#[tauri::command]
async fn run_prebuild_doctor(
    state: State<'_, AppState>,
    project_id: String,
) -> AppResult<serde_json::Value> {
    fullstack_deploy::run_prebuild_doctor(&state.db, &project_id)
}

#[tauri::command]
async fn list_project_deployments(
    state: State<'_, AppState>,
    project_id: Option<String>,
) -> AppResult<Vec<ProjectDeploymentRecord>> {
    state.db.list_project_deployments(project_id.as_deref())
}

#[tauri::command]
async fn control_project_service(
    state: State<'_, AppState>,
    droplet_id: String,
    project_slug: String,
    service_name: String,
    action: String,
) -> AppResult<String> {
    fullstack_deploy::control_service(&state.db, &droplet_id, &project_slug, &service_name, &action)
        .await
}

#[tauri::command]
async fn preview_nginx_config(request: NginxConfigRequest) -> AppResult<String> {
    Ok(fullstack_deploy::generate_nginx_config(&request))
}

#[tauri::command]
async fn apply_nginx_config(
    state: State<'_, AppState>,
    request: NginxConfigRequest,
) -> AppResult<NginxValidationResult> {
    fullstack_deploy::apply_nginx_config(&state.db, &request).await
}

// --- Domains, Cloudflare DNS & In-VM Tunnel ---

#[tauri::command]
async fn save_cloudflare_token(state: State<'_, AppState>, token: String) -> AppResult<String> {
    cloudflare::save_cloudflare_token(&state.db, &token)?;
    cloudflare::verify_cloudflare_token(&state.db).await
}

#[tauri::command]
async fn has_cloudflare_token(state: State<'_, AppState>) -> AppResult<bool> {
    cloudflare::has_cloudflare_token(&state.db)
}

#[tauri::command]
async fn list_cloudflare_zones(state: State<'_, AppState>) -> AppResult<Vec<CloudflareZoneInfo>> {
    cloudflare::list_cloudflare_zones(&state.db).await
}

#[tauri::command]
async fn list_cloudflare_dns(
    state: State<'_, AppState>,
    zone_id: String,
) -> AppResult<Vec<CloudflareDnsRecord>> {
    cloudflare::list_dns_records(&state.db, &zone_id).await
}

#[tauri::command]
async fn upsert_cloudflare_dns(
    state: State<'_, AppState>,
    zone_id: String,
    record_type: String,
    name: String,
    content: String,
    proxied: bool,
) -> AppResult<CloudflareDnsRecord> {
    cloudflare::upsert_dns_record(&state.db, &zone_id, &record_type, &name, &content, proxied).await
}

#[tauri::command]
async fn delete_cloudflare_dns(
    state: State<'_, AppState>,
    zone_id: String,
    record_id: String,
) -> AppResult<()> {
    cloudflare::delete_dns_record(&state.db, &zone_id, &record_id).await
}

#[tauri::command]
async fn setup_cloudflare_tunnel(
    state: State<'_, AppState>,
    droplet_id: String,
    account_id: String,
    zone_id: String,
    tunnel_name: String,
    hostnames: Vec<(String, u16)>,
) -> AppResult<CloudflareTunnelRecord> {
    cloudflare::setup_tunnel_on_droplet(
        &state.db,
        &droplet_id,
        &account_id,
        &zone_id,
        &tunnel_name,
        hostnames,
    )
    .await
}

#[tauri::command]
async fn list_cloudflare_tunnels(
    state: State<'_, AppState>,
) -> AppResult<Vec<CloudflareTunnelRecord>> {
    state.db.list_cloudflare_tunnels()
}

#[tauri::command]
async fn get_tunnel_logs(state: State<'_, AppState>, droplet_id: String) -> AppResult<String> {
    cloudflare::get_tunnel_logs(&state.db, &droplet_id).await
}

#[tauri::command]
async fn set_cloudflare_tunnel_enabled(
    state: State<'_, AppState>,
    tunnel_id: String,
    enabled: bool,
) -> AppResult<CloudflareTunnelRecord> {
    cloudflare::set_tunnel_enabled(&state.db, &tunnel_id, enabled).await
}

#[tauri::command]
async fn optimize_cloudflare_zone_for_csp(
    state: State<'_, AppState>,
    zone_id: String,
) -> AppResult<serde_json::Value> {
    cloudflare::optimize_zone_for_strict_csp(&state.db, &zone_id).await
}

#[tauri::command]
async fn list_domains(state: State<'_, AppState>) -> AppResult<Vec<DomainRecord>> {
    state.db.list_domains()
}

#[tauri::command]
async fn save_domain(state: State<'_, AppState>, domain: DomainRecord) -> AppResult<DomainRecord> {
    let mut rec = domain;
    if rec.id.is_empty() {
        rec.id = Uuid::new_v4().to_string();
    }
    if rec.created_at.is_empty() {
        rec.created_at = Utc::now().to_rfc3339();
    }
    state.db.upsert_domain(&rec)?;
    Ok(rec)
}

#[tauri::command]
async fn delete_domain(state: State<'_, AppState>, id: String) -> AppResult<()> {
    state.db.delete_domain(&id)
}

#[tauri::command]
async fn verify_domain(
    state: State<'_, AppState>,
    domain: String,
    droplet_id: Option<String>,
    access_mode: String,
) -> AppResult<DomainVerificationResult> {
    cloudflare::verify_domain_end_to_end(&state.db, &domain, droplet_id.as_deref(), &access_mode)
        .await
}

// --- Multi-Registrar DNS, Automated Let's Encrypt SSL & Zero-Cloudflare Tunnels ---

#[tauri::command]
async fn list_dns_provider_statuses(
    state: State<'_, AppState>,
) -> AppResult<Vec<DnsProviderStatus>> {
    dns_providers::list_provider_statuses(&state.db)
}

#[tauri::command]
async fn save_dns_provider_credentials(
    state: State<'_, AppState>,
    provider: String,
    api_key: String,
    api_secret: Option<String>,
) -> AppResult<String> {
    dns_providers::save_provider_credentials(&state.db, &provider, &api_key, api_secret.as_deref())
        .await
}

#[tauri::command]
async fn list_provider_dns_records(
    state: State<'_, AppState>,
    provider: String,
    domain: String,
) -> AppResult<Vec<ProviderDnsRecord>> {
    dns_providers::list_dns_records(&state.db, &provider, &domain).await
}

#[tauri::command]
async fn upsert_provider_dns_record(
    state: State<'_, AppState>,
    provider: String,
    domain: String,
    record_type: String,
    name: String,
    content: String,
    ttl: Option<u32>,
) -> AppResult<String> {
    dns_providers::upsert_dns_record(
        &state.db,
        &provider,
        &domain,
        &record_type,
        &name,
        &content,
        ttl.unwrap_or(600),
    )
    .await
}

#[tauri::command]
async fn delete_provider_dns_record(
    state: State<'_, AppState>,
    provider: String,
    domain: String,
    record_id: String,
) -> AppResult<()> {
    dns_providers::delete_dns_record(&state.db, &provider, &domain, &record_id).await
}

#[tauri::command]
async fn build_manual_dns_guide(
    provider: String,
    root_domain: String,
    access_mode: String,
    hostnames: Vec<(String, u16)>,
    target_value: String,
) -> AppResult<ManualDnsGuide> {
    dns_providers::build_manual_dns_guide(
        &provider,
        &root_domain,
        &access_mode,
        &hostnames,
        &target_value,
    )
}

#[tauri::command]
async fn provision_domain_nginx_and_ssl(
    state: State<'_, AppState>,
    droplet_id: String,
    root_domain: String,
    hostnames: Vec<(String, u16)>,
    enable_lets_encrypt: bool,
    certbot_email: Option<String>,
) -> AppResult<TlsCertResult> {
    dns_providers::provision_domain_nginx_and_ssl(
        &state.db,
        &droplet_id,
        &root_domain,
        &hostnames,
        enable_lets_encrypt,
        certbot_email.as_deref(),
    )
    .await
}

#[tauri::command]
async fn list_external_tunnels(
    state: State<'_, AppState>,
) -> AppResult<Vec<ExternalTunnelRecord>> {
    state.db.list_external_tunnels()
}

#[tauri::command]
async fn setup_external_tunnel(
    state: State<'_, AppState>,
    droplet_id: String,
    provider: String,
    name: String,
    target_port: u16,
    custom_domain: Option<String>,
    auth_token: Option<String>,
    relay_host: Option<String>,
    relay_user: Option<String>,
    relay_remote_port: Option<u16>,
) -> AppResult<ExternalTunnelRecord> {
    tunnels::setup_external_tunnel(
        &state.db,
        tunnels::SetupExternalTunnelParams {
            droplet_id,
            provider,
            name,
            target_port,
            custom_domain,
            auth_token,
            relay_host,
            relay_user,
            relay_remote_port,
        },
    )
    .await
}

#[tauri::command]
async fn set_external_tunnel_enabled(
    state: State<'_, AppState>,
    tunnel_id: String,
    enabled: bool,
) -> AppResult<ExternalTunnelRecord> {
    tunnels::set_external_tunnel_enabled(&state.db, &tunnel_id, enabled).await
}

#[tauri::command]
async fn delete_external_tunnel(state: State<'_, AppState>, tunnel_id: String) -> AppResult<()> {
    tunnels::delete_external_tunnel(&state.db, &tunnel_id).await
}

#[tauri::command]
async fn get_external_tunnel_logs(state: State<'_, AppState>, tunnel_id: String) -> AppResult<String> {
    tunnels::get_external_tunnel_logs(&state.db, &tunnel_id).await
}

// --- Ask AI Assistant ---

#[tauri::command]
async fn get_ai_config(state: State<'_, AppState>) -> AppResult<AiConfig> {
    ai::get_ai_config(&state.db)
}

#[tauri::command]
async fn save_ai_config(
    state: State<'_, AppState>,
    provider: String,
    model: String,
    endpoint: String,
    api_key: Option<String>,
    local_only: Option<bool>,
    auto_approve_safe: Option<bool>,
    max_steps: Option<u32>,
) -> AppResult<AiConfig> {
    ai::save_ai_config(
        &state.db,
        &provider,
        &model,
        &endpoint,
        api_key.as_deref(),
        local_only,
        auto_approve_safe,
        max_steps,
    )
}

#[tauri::command]
async fn delete_ai_key(state: State<'_, AppState>, provider: String) -> AppResult<AiConfig> {
    ai::delete_ai_key(&state.db, &provider)
}

#[tauri::command]
async fn test_ai_connection(state: State<'_, AppState>) -> AppResult<AiConnectionTestResult> {
    ai::test_ai_connection(&state.db).await
}

#[tauri::command]
async fn list_ai_threads(state: State<'_, AppState>) -> AppResult<Vec<AiThreadRecord>> {
    state.db.list_ai_threads()
}

#[tauri::command]
async fn create_ai_thread(
    state: State<'_, AppState>,
    title: Option<String>,
) -> AppResult<AiThreadRecord> {
    let cfg = ai::get_ai_config(&state.db)?;
    state.db.create_ai_thread(
        title.as_deref().unwrap_or("New conversation"),
        &cfg.provider,
        &cfg.model,
    )
}

#[tauri::command]
async fn delete_ai_thread(state: State<'_, AppState>, thread_id: String) -> AppResult<()> {
    state.db.delete_ai_thread(&thread_id)
}

#[tauri::command]
async fn list_ai_messages(
    state: State<'_, AppState>,
    thread_id: String,
) -> AppResult<Vec<AiMessageRecord>> {
    state.db.list_ai_messages(&thread_id)
}

#[tauri::command]
async fn ai_send_message(
    app: AppHandle,
    state: State<'_, AppState>,
    thread_id: Option<String>,
    message: String,
    run_id: String,
) -> AppResult<AiRunResult> {
    let ctx = state.tool_context(Some(app));
    ai::send_message_and_run(&ctx, &state.ai, thread_id, message, run_id).await
}

#[tauri::command]
async fn ai_resolve_actions(
    app: AppHandle,
    state: State<'_, AppState>,
    thread_id: String,
    message_id: String,
    decisions: Vec<AiActionDecision>,
    run_id: String,
) -> AppResult<AiRunResult> {
    let ctx = state.tool_context(Some(app));
    ai::resolve_pending_actions(&ctx, &state.ai, thread_id, message_id, decisions, run_id).await
}

#[tauri::command]
async fn ai_cancel_run(state: State<'_, AppState>, run_id: String) -> AppResult<bool> {
    Ok(state.ai.cancel_run(&run_id))
}

#[tauri::command]
async fn ai_save_provider_credential(
    app: AppHandle,
    state: State<'_, AppState>,
    provider: String,
    token: String,
    secret: Option<String>,
    thread_id: String,
    message_id: String,
    run_id: String,
) -> AppResult<AiRunResult> {
    let prov = provider.trim().to_lowercase();
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return Err(CloudLabError::Validation("Credential token cannot be empty.".into()));
    }
    match prov.as_str() {
        "cloudflare" => {
            cloudflare::save_cloudflare_token(&state.db, trimmed)?;
            let _ = cloudflare::verify_cloudflare_token(&state.db).await?;
        }
        "porkbun" | "digitalocean" | "godaddy" => {
            dns_providers::save_provider_credentials(&state.db, &prov, trimmed, secret.as_deref()).await?;
        }
        "ngrok" => {
            state.db.set_secret("tunnel_ngrok_authtoken", trimmed)?;
            state.db.log_activity(
                None,
                None,
                "tunnel_credential_saved",
                "info",
                "Saved encrypted ngrok Authtoken in DPAPI vault",
                None,
            )?;
        }
        other => {
            return Err(CloudLabError::Validation(format!(
                "Unsupported vault provider '{}'.",
                other
            )));
        }
    }
    let ctx = state.tool_context(Some(app));
    ai::mark_vault_request_resolved_and_continue(
        &ctx,
        &state.ai,
        thread_id,
        message_id,
        prov,
        run_id,
    )
    .await
}

#[tauri::command]
async fn ai_chat(
    state: State<'_, AppState>,
    messages: Vec<AiChatMessage>,
) -> AppResult<AiChatResponse> {
    ai::chat(&state.db, messages).await
}

#[tauri::command]
async fn get_agent_binary_paths() -> AppResult<serde_json::Value> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    let mcp = exe_dir.join(if cfg!(windows) { "cloudlab-mcp.exe" } else { "cloudlab-mcp" });
    let cli = exe_dir.join(if cfg!(windows) { "cloudlab-cli.exe" } else { "cloudlab-cli" });
    Ok(serde_json::json!({
        "mcpPath": mcp.to_string_lossy(),
        "cliPath": cli.to_string_lossy(),
        "dbPath": platform::default_db_path().to_string_lossy(),
        "mcpExists": mcp.exists(),
        "cliExists": cli.exists()
    }))
}

#[tauri::command]
async fn get_ota_state(state: State<'_, AppState>) -> AppResult<OtaUpdateState> {
    Ok(state.updater.get_state(&state.db))
}

#[tauri::command]
async fn check_for_ota_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<OtaUpdateState> {
    state.updater.check_for_updates(&app, &state.db, false).await
}

#[tauri::command]
async fn download_ota_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<OtaUpdateState> {
    state.updater.download_pending_update(&app, &state.db).await
}

#[tauri::command]
async fn install_ota_update(
    app: AppHandle,
    state: State<'_, AppState>,
    force: Option<bool>,
) -> AppResult<()> {
    state
        .updater
        .install_and_restart(&app, &state.db, force.unwrap_or(false))
        .await
}

#[tauri::command]
async fn skip_ota_version(
    app: AppHandle,
    state: State<'_, AppState>,
    version: String,
) -> AppResult<OtaUpdateState> {
    state.updater.skip_version(&app, &state.db, &version)
}

#[tauri::command]
async fn check_latest_release(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<serde_json::Value> {
    let st = state.updater.check_for_updates(&app, &state.db, false).await?;
    let latest = st.latest_version.clone().unwrap_or_else(|| st.current_version.clone());
    let update_available = matches!(st.status.as_str(), "available" | "downloading" | "ready");
    Ok(serde_json::json!({
        "currentVersion": st.current_version,
        "latestVersion": latest,
        "updateAvailable": update_available,
        "releaseUrl": st.release_url,
        "notes": st.changelog
    }))
}

#[tauri::command]
async fn execute_ai_action(
    app: AppHandle,
    state: State<'_, AppState>,
    tool: String,
    params: serde_json::Value,
) -> AppResult<String> {
    let ctx = state.tool_context(Some(app));
    let out = ai_tools::execute_tool(&ctx, &tool, &params).await?;
    Ok(out.summary)
}

// --- Mobile Companion Remote Bridge ---

#[tauri::command]
async fn get_mobile_bridge_config(state: State<'_, AppState>) -> AppResult<MobileBridgeConfig> {
    mobile_bridge::get_mobile_config(&state.db)
}

#[tauri::command]
async fn save_mobile_bridge_config(
    app: AppHandle,
    state: State<'_, AppState>,
    config: MobileBridgeConfig,
) -> AppResult<MobileBridgeStatus> {
    let saved = mobile_bridge::save_mobile_config(&state.db, &config)?;
    if saved.enabled {
        let ctx = state.tool_context(Some(app));
        state.mobile.start(ctx, state.ai.clone()).await
    } else {
        state.mobile.stop().await;
        state.mobile.get_status(&state.db)
    }
}

#[tauri::command]
async fn get_mobile_bridge_status(state: State<'_, AppState>) -> AppResult<MobileBridgeStatus> {
    state.mobile.get_status(&state.db)
}

#[tauri::command]
async fn create_mobile_pairing_session(
    state: State<'_, AppState>,
    scope: String,
    allow_ssh: bool,
    allow_destructive: bool,
) -> AppResult<MobilePairingSessionInfo> {
    state
        .mobile
        .create_pairing_session(&state.db, &scope, allow_ssh, allow_destructive)
}

#[tauri::command]
async fn get_pending_mobile_pairing(
    state: State<'_, AppState>,
) -> AppResult<Option<MobilePairingApprovalPrompt>> {
    Ok(state.mobile.get_pending_pairing_prompt())
}

#[tauri::command]
async fn resolve_mobile_pairing(
    state: State<'_, AppState>,
    session_id: String,
    approved: bool,
) -> AppResult<Option<PairedMobileDevice>> {
    state
        .mobile
        .resolve_pairing_session(&state.db, &session_id, approved)
}

#[tauri::command]
async fn list_paired_mobile_devices(
    state: State<'_, AppState>,
) -> AppResult<Vec<PairedMobileDevice>> {
    state.db.list_paired_mobile_devices()
}

#[tauri::command]
async fn update_mobile_device_permissions(
    state: State<'_, AppState>,
    device_id: String,
    scope: String,
    allow_ssh: bool,
    allow_destructive: bool,
) -> AppResult<PairedMobileDevice> {
    let clean_scope = match scope.trim().to_lowercase().as_str() {
        "monitor" => "monitor",
        "admin" => "admin",
        _ => "operator",
    };
    state
        .db
        .update_mobile_device_permissions(&device_id, clean_scope, allow_ssh, allow_destructive)
}

#[tauri::command]
async fn revoke_mobile_device(state: State<'_, AppState>, device_id: String) -> AppResult<()> {
    state.db.delete_paired_mobile_device(&device_id)?;
    state
        .mobile
        .broadcast_event(serde_json::json!({ "type": "refresh" }));
    state.db.log_activity(
        None,
        None,
        "mobile_device_revoked",
        "warning",
        "Revoked a paired mobile companion device",
        None,
    )?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter("cloudlab_lib=info,warn")
        .init();

    let db = Database::open(&platform::default_db_path())
        .expect("Failed to initialize CloudLab SQLite database");

    let auto_dl = db
        .get_settings()
        .map(|s| s.auto_download_updates)
        .unwrap_or(true);

    let state = AppState {
        db: db.clone(),
        provisioner: ProvisionCoordinator::new(),
        deployer: DeploymentCoordinator::new(),
        terminals: TerminalManager::new(),
        monitor: MonitorCollector::new(),
        updater: OtaUpdaterManager::new(auto_dl),
        ai: AiCoordinator::new(),
        mobile: MobileBridgeManager::new(),
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(state)
        .setup(|app| {
            // Explicitly apply the high-DPI CloudLab cloud icon to the main window (WM_SETICON)
            // so Windows taskbar & titlebar always display the current logo even across upgrades.
            if let Some(win) = app.get_webview_window("main") {
                if let Some(icon) = app.default_window_icon() {
                    let _ = win.set_icon(icon.clone());
                }
            }
            let handle = app.handle().clone();
            {
                let st = app.state::<AppState>();
                notifier::init_global_notifier(
                    app.handle().clone(),
                    st.db.clone(),
                    st.mobile.clone(),
                );
            }
            // Startup VM state reconciliation: automatically recover any Droplets left in
            // orphaned transient states (`booting`, `provisioning`, `waiting_for_ssh`, etc.)
            // from an earlier app close, crash, or PC reboot.
            let reconcile_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let st = reconcile_handle.state::<AppState>();
                if let (Ok(settings), Ok(droplets)) = (st.db.get_settings(), st.db.list_droplets()) {
                    if let Ok(vbox) = VBoxEngine::resolve(&settings.vbox_manage_path) {
                        for d in &droplets {
                            let _ = provisioner::reconcile_droplet_status(
                                Some(&reconcile_handle),
                                &st.db,
                                &st.provisioner,
                                &vbox,
                                d,
                                false,
                            )
                            .await;
                        }
                    }
                }
            });
            // Auto-start Mobile Companion Bridge ONLY if user previously enabled it
            let mob_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let st = mob_handle.state::<AppState>();
                if let Ok(cfg) = mobile_bridge::get_mobile_config(&st.db) {
                    if cfg.enabled {
                        let ctx = st.tool_context(Some(mob_handle.clone()));
                        let _ = st.mobile.start(ctx, st.ai.clone()).await;
                    }
                }
            });
            // Background OTA update checker (10s after boot, then every 6 hours)
            let ota_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(10)).await;
                loop {
                    let st = ota_handle.state::<AppState>();
                    let enabled = st
                        .db
                        .get_settings()
                        .map(|s| s.auto_check_updates)
                        .unwrap_or(true);
                    if enabled {
                        let _ = st.updater.check_for_updates(&ota_handle, &st.db, true).await;
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(6 * 3600)).await;
                }
            });
            // Background telemetry sampler for running Droplets (concurrent across VMs, emits live events)
            tauri::async_runtime::spawn(async move {
                loop {
                    let st = handle.state::<AppState>();
                    let interval_secs = st
                        .db
                        .get_settings()
                        .map(|s| s.monitoring_interval_secs.clamp(5, 120))
                        .unwrap_or(15);

                    if let Ok(droplets) = st.db.list_droplets() {
                        let running: Vec<Droplet> = droplets
                            .into_iter()
                            .filter(|d| d.status == DropletStatus::Running)
                            .collect();
                        let futs = running.into_iter().map(|d| {
                            let db_c = st.db.clone();
                            let mon_c = st.monitor.clone();
                            let h_c = handle.clone();
                            async move {
                                let sample = mon_c.collect_droplet_sample(&db_c, &d).await;
                                let _ = h_c.emit("metrics-updated", sample);
                            }
                        });
                        futures_util::future::join_all(futs).await;
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(interval_secs)).await;
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            send_test_notification,
            get_preflight_diagnostics,
            get_host_system_info,
            validate_allocation,
            list_os_images,
            list_cached_images,
            download_os_image,
            delete_cached_image,
            list_ssh_keys,
            generate_ssh_key,
            import_ssh_key,
            delete_ssh_key,
            list_droplets,
            sync_droplets_state,
            create_droplet,
            cancel_droplet_provisioning,
            start_droplet,
            stop_droplet,
            reboot_droplet,
            resize_droplet,
            delete_droplet,
            add_port_forward,
            remove_port_forward,
            terminal_open,
            terminal_write,
            terminal_resize,
            terminal_close,
            list_deployments,
            create_deployment,
            delete_deployment,
            collect_droplet_metrics,
            get_metrics_history,
            list_snapshots,
            create_snapshot,
            restore_snapshot,
            delete_snapshot,
            get_ufw_status,
            manage_ufw_rule,
            list_cloud_firewall_rules,
            add_cloud_firewall_rule,
            delete_cloud_firewall_rule,
            apply_cloud_rule_to_ufw,
            list_volumes,
            create_volume,
            delete_volume,
            list_learning_progress,
            validate_learning_item,
            inject_broken_server,
            list_simulated_resources,
            create_simulated_resource,
            delete_simulated_resource,
            list_activities,
            preview_zip_project,
            preview_folder_project,
            list_projects,
            create_project,
            update_project_services,
            update_project_settings,
            delete_project,
            list_project_env_vars,
            reveal_project_env_var,
            save_project_env_vars,
            deploy_project,
            cancel_project_deployment,
            run_do_preflight_check,
            provision_swapfile,
            test_reboot_recovery,
            generate_do_export_script,
            apply_vm_security_hardening,
            run_prebuild_doctor,
            list_project_deployments,
            control_project_service,
            preview_nginx_config,
            apply_nginx_config,
            save_cloudflare_token,
            has_cloudflare_token,
            list_cloudflare_zones,
            list_cloudflare_dns,
            upsert_cloudflare_dns,
            delete_cloudflare_dns,
            setup_cloudflare_tunnel,
            list_cloudflare_tunnels,
            get_tunnel_logs,
            set_cloudflare_tunnel_enabled,
            optimize_cloudflare_zone_for_csp,
            list_domains,
            save_domain,
            delete_domain,
            verify_domain,
            list_dns_provider_statuses,
            save_dns_provider_credentials,
            list_provider_dns_records,
            upsert_provider_dns_record,
            delete_provider_dns_record,
            build_manual_dns_guide,
            provision_domain_nginx_and_ssl,
            list_external_tunnels,
            setup_external_tunnel,
            set_external_tunnel_enabled,
            delete_external_tunnel,
            get_external_tunnel_logs,
            get_ai_config,
            save_ai_config,
            delete_ai_key,
            test_ai_connection,
            list_ai_threads,
            create_ai_thread,
            delete_ai_thread,
            list_ai_messages,
            ai_send_message,
            ai_resolve_actions,
            ai_cancel_run,
            ai_save_provider_credential,
            ai_chat,
            execute_ai_action,
            get_mobile_bridge_config,
            save_mobile_bridge_config,
            get_mobile_bridge_status,
            create_mobile_pairing_session,
            get_pending_mobile_pairing,
            resolve_mobile_pairing,
            list_paired_mobile_devices,
            update_mobile_device_permissions,
            revoke_mobile_device,
            get_agent_binary_paths,
            check_latest_release,
            get_ota_state,
            check_for_ota_update,
            download_ota_update,
            install_ota_update,
            skip_ota_version,
        ])
        .run(tauri::generate_context!())
        .expect("error while running CloudLab desktop application");
}
