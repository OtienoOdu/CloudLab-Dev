use crate::cloud_init::{create_nocloud_seed_iso, CloudInitConfig};
use crate::db::Database;
use crate::error::{AppResult, CloudLabError};
use crate::images::{ensure_cached_base_vdi, find_image_def};
use crate::keys::{
    ensure_unique_ssh_key_name, generate_managed_ssh_key, import_public_ssh_key,
    load_private_key_for_droplet,
};
use crate::models::{
    CreateDropletRequest, Droplet, DropletStatus, DropletStatusEvent, PortForward,
    ProvisionLogEvent,
};
use crate::ssh;
use crate::system::{allocate_free_port, detect_host_system_info, is_localhost_port_available};
use crate::validation::{
    validate_directory_path, validate_hostname, validate_port, validate_resource_allocation,
    validate_username,
};
use crate::vbox::VBoxEngine;
use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::sync::{watch, Mutex};
use uuid::Uuid;

#[derive(Clone, Default)]
pub struct ProvisionCoordinator {
    cancellations: Arc<Mutex<HashMap<String, watch::Sender<bool>>>>,
}

impl ProvisionCoordinator {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn register(&self, droplet_id: &str) -> watch::Receiver<bool> {
        let (tx, rx) = watch::channel(false);
        self.cancellations
            .lock()
            .await
            .insert(droplet_id.to_string(), tx);
        rx
    }

    pub async fn cancel(&self, droplet_id: &str) -> bool {
        if let Some(tx) = self.cancellations.lock().await.get(droplet_id) {
            let _ = tx.send(true);
            return true;
        }
        false
    }

    pub async fn is_active(&self, droplet_id: &str) -> bool {
        self.cancellations.lock().await.contains_key(droplet_id)
    }

    pub async fn finish(&self, droplet_id: &str) {
        self.cancellations.lock().await.remove(droplet_id);
    }
}

pub fn is_transient_status(status: &DropletStatus) -> bool {
    matches!(
        status,
        DropletStatus::Creating
            | DropletStatus::DownloadingImage
            | DropletStatus::Provisioning
            | DropletStatus::Booting
            | DropletStatus::WaitingForSsh
            | DropletStatus::InstallingDependencies
            | DropletStatus::Rebooting
            | DropletStatus::Destroying
    )
}

/// Reconcile a single Droplet's persisted SQLite status against VirtualBox's real runtime state.
/// Never clobbers Droplets owned by a live in-memory provisioning/boot task, but automatically
/// recovers orphaned transient states (`booting`, `waiting_for_ssh`, `provisioning`, etc.) left
/// behind by app crashes, PC restarts, or failed `VBoxManage startvm` calls.
pub async fn reconcile_droplet_status(
    app: Option<&AppHandle>,
    db: &Database,
    provisioner: &ProvisionCoordinator,
    vbox: &VBoxEngine,
    droplet: &Droplet,
    force_orphan_recovery: bool,
) -> DropletStatus {
    if !force_orphan_recovery && provisioner.is_active(&droplet.id).await {
        return droplet.status.clone();
    }

    let (new_status, new_msg): (DropletStatus, Option<String>) =
        match vbox.get_vm_runtime_state(&droplet.vbox_name).await {
            Ok(vm_state) => match vm_state.as_str() {
                "running" => (
                    DropletStatus::Running,
                    if is_transient_status(&droplet.status) {
                        Some("Recovered running Ubuntu VM from VirtualBox.".into())
                    } else {
                        None
                    },
                ),
                "poweroff" | "aborted" | "saved" | "paused" => (
                    DropletStatus::Stopped,
                    if is_transient_status(&droplet.status) {
                        Some(format!(
                            "Recovered VM state ({}) after interrupted {}.",
                            vm_state,
                            droplet.status.as_str()
                        ))
                    } else {
                        None
                    },
                ),
                _ => {
                    if is_transient_status(&droplet.status) {
                        (
                            DropletStatus::Stopped,
                            Some("Recovered VM from interrupted operation.".into()),
                        )
                    } else {
                        (droplet.status.clone(), None)
                    }
                }
            },
            Err(_) => {
                if is_transient_status(&droplet.status) {
                    (
                        DropletStatus::Error,
                        Some(
                            "VirtualBox VM was not found; previous provisioning did not complete."
                                .into(),
                        ),
                    )
                } else {
                    (droplet.status.clone(), None)
                }
            }
        };

    if new_status != droplet.status {
        let _ = db.update_droplet_status(&droplet.id, &new_status, new_msg.as_deref());
        if let Some(a) = app {
            let _ = a.emit(
                "droplet-status",
                DropletStatusEvent {
                    droplet_id: droplet.id.clone(),
                    status: new_status.clone(),
                    message: new_msg.clone(),
                },
            );
        }
    }
    new_status
}

fn emit_status(app: Option<&AppHandle>, db: &Database, droplet_id: &str, status: DropletStatus, msg: Option<&str>) {
    let _ = db.update_droplet_status(droplet_id, &status, msg);
    if let Some(a) = app {
        let _ = a.emit(
            "droplet-status",
            DropletStatusEvent {
                droplet_id: droplet_id.to_string(),
                status,
                message: msg.map(str::to_string),
            },
        );
    }
}

fn emit_log(app: Option<&AppHandle>, droplet_id: &str, stage: &str, message: impl Into<String>) {
    let msg = message.into();
    tracing::info!(droplet_id = %droplet_id, stage = %stage, "{}", msg);
    if let Some(a) = app {
        let _ = a.emit(
            "provision-log",
            ProvisionLogEvent {
                droplet_id: droplet_id.to_string(),
                stage: stage.to_string(),
                message: msg,
                timestamp: Utc::now().to_rfc3339(),
            },
        );
    }
}

fn check_cancelled(rx: &watch::Receiver<bool>) -> AppResult<()> {
    if *rx.borrow() {
        Err(CloudLabError::Cancelled)
    } else {
        Ok(())
    }
}

fn simulated_monthly_cost(vcpus: u32, ram_mb: u64, disk_gb: u64) -> f64 {
    let ram_gb = (ram_mb as f64) / 1024.0;
    let base = (vcpus as f64 * 3.0) + (ram_gb * 3.0) + (disk_gb as f64 * 0.05);
    (base.max(4.0) * 100.0).round() / 100.0
}

fn generate_simulated_ips(region: &str, seed: u16) -> (String, String) {
    let octet2 = match region {
        "nyc1" => 104,
        "sfo3" => 137,
        "lon1" => 178,
        "ams3" => 188,
        "sgp1" => 128,
        "fra1" => 159,
        "nbo1" => 196,
        _ => 142,
    };
    let octet3 = ((seed / 200) % 240 + 10) as u8;
    let octet4 = ((seed % 200) + 12) as u8;
    (
        format!("198.51.{}.{}", octet2, octet4), // RFC 5737 TEST-NET-2 clearly simulated public range
        format!("10.124.{}.{}", octet3, octet4),
    )
}

pub async fn start_create_droplet(
    app: Option<AppHandle>,
    db: Database,
    coordinator: ProvisionCoordinator,
    req: CreateDropletRequest,
) -> AppResult<Droplet> {
    let hostname = validate_hostname(&req.name)?;
    if db.is_hostname_taken(&hostname)? {
        return Err(CloudLabError::Validation(format!(
            "A Droplet named '{}' already exists. Choose a unique hostname.",
            hostname
        )));
    }
    let ssh_user = validate_username(&req.ssh_user)?;
    let image_def = find_image_def(&req.os_image_id)?;

    let settings = db.get_settings()?;
    let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;
    let vm_storage_dir = validate_directory_path(&settings.vm_storage_dir)?;
    let image_cache_dir = validate_directory_path(&settings.image_cache_dir)?;

    let host = detect_host_system_info(&settings.vm_storage_dir);
    let existing_droplets = db.list_droplets()?;
    let running_ram: u64 = existing_droplets
        .iter()
        .filter(|d| matches!(d.status, DropletStatus::Running | DropletStatus::Booting | DropletStatus::Provisioning))
        .map(|d| d.ram_mb)
        .sum();
    let running_vcpus: u32 = existing_droplets
        .iter()
        .filter(|d| matches!(d.status, DropletStatus::Running | DropletStatus::Booting | DropletStatus::Provisioning))
        .map(|d| d.vcpus)
        .sum();
    let active_count = existing_droplets
        .iter()
        .filter(|d| matches!(d.status, DropletStatus::Running | DropletStatus::Booting | DropletStatus::Provisioning))
        .count() as u32;

    let res_check = validate_resource_allocation(
        &host,
        &settings,
        running_ram,
        running_vcpus,
        active_count,
        req.vcpus,
        req.ram_mb,
        req.disk_gb,
    );
    if !res_check.allowed {
        return Err(CloudLabError::ResourceLimit(res_check.errors.join(" ")));
    }

    // Resolve or create SSH keypair (auto-deduplicating key names if an older key with `<hostname>-key` exists)
    let ssh_key_id = if let Some(ref existing_id) = req.ssh_key_id {
        let _ = db.get_ssh_key_secrets(existing_id)?;
        existing_id.clone()
    } else if let Some(ref pub_key) = req.imported_public_key {
        let base_key_name = req
            .imported_key_name
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("{}-imported", hostname));
        let key_name = ensure_unique_ssh_key_name(&db, &base_key_name);
        let rec = import_public_ssh_key(&db, &key_name, pub_key)?;
        rec.id
    } else {
        let key_name = ensure_unique_ssh_key_name(&db, &format!("{}-key", hostname));
        let rec = generate_managed_ssh_key(&db, &key_name)?;
        rec.id
    };
    let (ssh_public_key, _) = db.get_ssh_key_secrets(&ssh_key_id)?;

    // Allocate conflict-free host ports
    let mut reserved: HashSet<u16> = db.list_used_host_ports()?.into_iter().collect();

    let pick_port = |requested: Option<u16>, default_start: u16, reserved: &mut HashSet<u16>| -> AppResult<u16> {
        if let Some(p) = requested {
            validate_port(p, false)?;
            if reserved.contains(&p) || !is_localhost_port_available(p) {
                return Err(CloudLabError::PortConflict(format!(
                    "Host port {} is already in use on localhost or assigned to another Droplet.",
                    p
                )));
            }
            reserved.insert(p);
            Ok(p)
        } else {
            let p = allocate_free_port(default_start, reserved).ok_or_else(|| {
                CloudLabError::PortConflict("No free localhost TCP port available.".into())
            })?;
            reserved.insert(p);
            Ok(p)
        }
    };

    let ssh_port = pick_port(req.ssh_port, 2222, &mut reserved)?;
    let http_port = pick_port(req.http_port, 8080, &mut reserved)?;
    let https_port = pick_port(req.https_port, 8443, &mut reserved)?;

    let droplet_id = Uuid::new_v4().to_string();
    let short_id = &droplet_id[..8];
    let vbox_name = format!("cloudlab-{}-{}", hostname, short_id);

    let mut port_forwards = vec![
        PortForward {
            id: Uuid::new_v4().to_string(),
            droplet_id: droplet_id.clone(),
            name: "ssh".into(),
            protocol: "tcp".into(),
            host_ip: "127.0.0.1".into(),
            host_port: ssh_port,
            guest_port: 22,
        },
        PortForward {
            id: Uuid::new_v4().to_string(),
            droplet_id: droplet_id.clone(),
            name: "http".into(),
            protocol: "tcp".into(),
            host_ip: "127.0.0.1".into(),
            host_port: http_port,
            guest_port: 80,
        },
        PortForward {
            id: Uuid::new_v4().to_string(),
            droplet_id: droplet_id.clone(),
            name: "https".into(),
            protocol: "tcp".into(),
            host_ip: "127.0.0.1".into(),
            host_port: https_port,
            guest_port: 443,
        },
    ];

    for custom in &req.custom_ports {
        validate_port(custom.host_port, false)?;
        validate_port(custom.guest_port, true)?;
        if reserved.contains(&custom.host_port) || !is_localhost_port_available(custom.host_port) {
            return Err(CloudLabError::PortConflict(format!(
                "Custom host port {} is already in use.",
                custom.host_port
            )));
        }
        reserved.insert(custom.host_port);
        port_forwards.push(PortForward {
            id: Uuid::new_v4().to_string(),
            droplet_id: droplet_id.clone(),
            name: custom.name.trim().replace(' ', "-").to_lowercase(),
            protocol: if custom.protocol.eq_ignore_ascii_case("udp") {
                "udp".into()
            } else {
                "tcp".into()
            },
            host_ip: "127.0.0.1".into(),
            host_port: custom.host_port,
            guest_port: custom.guest_port,
        });
    }

    let (sim_pub, sim_priv) = generate_simulated_ips(&req.region, ssh_port);
    let now = Utc::now().to_rfc3339();
    let droplet = Droplet {
        id: droplet_id.clone(),
        name: hostname.clone(),
        vbox_name: vbox_name.clone(),
        vbox_uuid: None,
        region: req.region.clone(),
        os_image_id: image_def.id.clone(),
        os_label: image_def.name.clone(),
        plan_id: req.plan_id.clone(),
        vcpus: req.vcpus,
        ram_mb: req.ram_mb,
        disk_gb: req.disk_gb,
        status: DropletStatus::Creating,
        status_message: Some("Initializing provisioning workflow...".into()),
        simulated_public_ip: sim_pub,
        simulated_private_ip: sim_priv,
        ssh_user: ssh_user.clone(),
        ssh_host: "127.0.0.1".into(),
        ssh_port,
        http_port,
        https_port,
        ssh_key_id: Some(ssh_key_id.clone()),
        network_mode: "nat".into(),
        host_only_enabled: req.host_only_enabled,
        internal_network: req.internal_network.clone(),
        monthly_simulated_cost: simulated_monthly_cost(req.vcpus, req.ram_mb, req.disk_gb),
        created_at: now.clone(),
        updated_at: now,
        port_forwards: port_forwards.clone(),
    };

    db.insert_droplet(&droplet)?;
    db.log_activity(
        Some(&droplet.id),
        Some(&droplet.name),
        "droplet_created",
        "info",
        &format!("Created Droplet '{}' ({})", droplet.name, droplet.os_label),
        Some(&format!(
            "{} vCPU, {} MB RAM, {} GB disk · SSH 127.0.0.1:{}",
            droplet.vcpus, droplet.ram_mb, droplet.disk_gb, droplet.ssh_port
        )),
    )?;

    let cancel_rx = coordinator.register(&droplet.id).await;
    let droplet_clone = droplet.clone();
    let password_opt = req.password.clone();
    let preinstall_docker = req.preinstall_docker;
    let auto_cleanup = settings.auto_cleanup_failed;

    tokio::spawn(async move {
        let result = run_provisioning_pipeline(
            app.as_ref(),
            &db,
            &vbox,
            &droplet_clone,
            &vm_storage_dir,
            &image_cache_dir,
            &ssh_public_key,
            password_opt.as_deref(),
            preinstall_docker,
            &cancel_rx,
        )
        .await;

        coordinator.finish(&droplet_clone.id).await;

        match result {
            Ok(()) => {
                let _ = db.log_activity(
                    Some(&droplet_clone.id),
                    Some(&droplet_clone.name),
                    "provisioning_completed",
                    "success",
                    &format!("Droplet '{}' is active and SSH-ready", droplet_clone.name),
                    Some(&format!(
                        "SSH 127.0.0.1:{} · HTTP http://localhost:{}",
                        droplet_clone.ssh_port, droplet_clone.http_port
                    )),
                );
            }
            Err(err) => {
                let msg = err.to_string();
                emit_log(app.as_ref(), &droplet_clone.id, "error", format!("Provisioning failed: {}", msg));
                emit_status(app.as_ref(), &db, &droplet_clone.id, DropletStatus::Error, Some(&msg));
                let _ = db.log_activity(
                    Some(&droplet_clone.id),
                    Some(&droplet_clone.name),
                    "provisioning_failed",
                    "error",
                    &format!("Provisioning failed for '{}'", droplet_clone.name),
                    Some(&msg),
                );
                if auto_cleanup || matches!(err, CloudLabError::Cancelled) {
                    emit_log(app.as_ref(), &droplet_clone.id, "cleanup", "Cleaning up partial VirtualBox VM and artifacts...");
                    let _ = vbox.delete_vm_and_files(&droplet_clone.vbox_name).await;
                    let vm_dir = vm_storage_dir.join(&droplet_clone.vbox_name);
                    let _ = std::fs::remove_dir_all(&vm_dir);
                    if matches!(err, CloudLabError::Cancelled) {
                        let _ = db.delete_droplet(&droplet_clone.id);
                    }
                }
            }
        }
    });

    Ok(droplet)
}

async fn run_provisioning_pipeline(
    app: Option<&AppHandle>,
    db: &Database,
    vbox: &VBoxEngine,
    droplet: &Droplet,
    vm_storage_dir: &PathBuf,
    image_cache_dir: &PathBuf,
    ssh_public_key: &str,
    password: Option<&str>,
    preinstall_docker: bool,
    cancel_rx: &watch::Receiver<bool>,
) -> AppResult<()> {
    check_cancelled(cancel_rx)?;

    // 1. Ensure Ubuntu base image is downloaded and SHA-256 verified
    emit_status(
        app,
        db,
        &droplet.id,
        DropletStatus::DownloadingImage,
        Some("Checking local Ubuntu Server image cache..."),
    );
    emit_log(app, &droplet.id, "image", format!("Preparing base image {}...", droplet.os_image_id));

    let cached = ensure_cached_base_vdi(app, db, vbox, image_cache_dir, &droplet.os_image_id).await?;
    check_cancelled(cancel_rx)?;

    // 2. Clone base VDI, resize disk, generate pure-Rust cloud-init NoCloud ISO
    emit_status(
        app,
        db,
        &droplet.id,
        DropletStatus::Provisioning,
        Some("Cloning Ubuntu disk and generating cloud-init configuration..."),
    );
    let vm_dir = vm_storage_dir.join(&droplet.vbox_name);
    std::fs::create_dir_all(&vm_dir)?;
    let disk_vdi = vm_dir.join("disk.vdi");
    let cidata_iso = vm_dir.join("cidata.iso");

    emit_log(app, &droplet.id, "disk", "Cloning reusable Ubuntu base VDI...");
    vbox.convert_or_clone_to_vdi(&PathBuf::from(&cached.local_vdi_path), &disk_vdi)
        .await?;
    check_cancelled(cancel_rx)?;

    emit_log(app, &droplet.id, "disk", format!("Resizing virtual disk to {} GB...", droplet.disk_gb));
    vbox.resize_vdi(&disk_vdi, droplet.disk_gb).await?;
    check_cancelled(cancel_rx)?;

    emit_log(app, &droplet.id, "cloud-init", "Generating NoCloud cloud-init seed ISO (user-data, meta-data, network-config)...");
    create_nocloud_seed_iso(
        &cidata_iso,
        &CloudInitConfig {
            instance_id: &droplet.id,
            hostname: &droplet.name,
            username: &droplet.ssh_user,
            ssh_public_key,
            password,
            preinstall_docker,
        },
    )?;

    let host_only_adapter = if droplet.host_only_enabled {
        let st = VBoxEngine::detect_status(vbox.path().to_string_lossy().as_ref()).await;
        st.host_only_adapters.into_iter().next()
    } else {
        None
    };

    emit_log(app, &droplet.id, "vbox", format!("Registering VirtualBox VM '{}'...", droplet.vbox_name));
    let vbox_uuid = vbox
        .create_and_configure_vm(
            &droplet.vbox_name,
            vm_storage_dir,
            droplet.vcpus,
            droplet.ram_mb,
            &disk_vdi,
            &cidata_iso,
            &droplet.port_forwards,
            host_only_adapter.as_deref(),
            droplet.internal_network.as_deref(),
        )
        .await?;
    if !vbox_uuid.is_empty() {
        let _ = db.update_droplet_vbox_uuid(&droplet.id, &vbox_uuid);
    }
    check_cancelled(cancel_rx)?;

    // 3. Boot VM headless
    emit_status(
        app,
        db,
        &droplet.id,
        DropletStatus::Booting,
        Some("Booting Ubuntu Server inside VirtualBox..."),
    );
    emit_log(app, &droplet.id, "boot", "Starting VirtualBox VM in headless mode...");
    vbox.start_vm_headless(&droplet.vbox_name).await?;

    // 4. Wait for real SSH availability (never mark running just because VirtualBox started!)
    emit_status(
        app,
        db,
        &droplet.id,
        DropletStatus::WaitingForSsh,
        Some("Waiting for Ubuntu boot and SSH daemon on forwarded port..."),
    );
    emit_log(
        app,
        &droplet.id,
        "ssh",
        format!(
            "Polling SSH availability on 127.0.0.1:{} (this typically takes 40–90 seconds on first boot)...",
            droplet.ssh_port
        ),
    );

    let key_id = droplet.ssh_key_id.as_deref().unwrap_or_default();
    let max_attempts = 75; // ~5 minutes max
    let mut ssh_ready = false;

    for attempt in 1..=max_attempts {
        check_cancelled(cancel_rx)?;
        tokio::time::sleep(Duration::from_secs(4)).await;

        // Verify VM hasn't crashed in VirtualBox
        if attempt % 5 == 0 {
            if let Ok(state) = vbox.get_vm_runtime_state(&droplet.vbox_name).await {
                if state == "aborted" || state == "poweroff" {
                    return Err(CloudLabError::Provisioning(format!(
                        "VirtualBox VM stopped unexpectedly (state: {}). Verify VT-x/AMD-V and Windows Hyper-V settings.",
                        state
                    )));
                }
            }
        }

        if let Ok(kp) = load_private_key_for_droplet(db, key_id) {
            if let Ok((out, observed_fp)) = ssh::probe_and_pin_host_key(
                &droplet.ssh_host,
                droplet.ssh_port,
                &droplet.ssh_user,
                kp,
                None,
                "uname -sr",
                8,
            )
            .await
            {
                if out.exit_code == 0 {
                    if let Some(fp) = observed_fp {
                        let _ = db.set_droplet_host_fingerprint(&droplet.id, &fp);
                    }
                    emit_log(
                        app,
                        &droplet.id,
                        "ssh",
                        format!("SSH authenticated & host key pinned! Guest kernel: {}", out.stdout.trim()),
                    );
                    ssh_ready = true;
                    break;
                }
            }
        } else {
            // Imported key without managed private key: fall back to TCP banner check
            if tokio::net::TcpStream::connect((droplet.ssh_host.as_str(), droplet.ssh_port))
                .await
                .is_ok()
            {
                emit_log(app, &droplet.id, "ssh", "SSH TCP port reachable (external SSH key mode).");
                ssh_ready = true;
                break;
            }
        }
    }

    if !ssh_ready {
        return Err(CloudLabError::Provisioning(
            "Timed out waiting for Ubuntu SSH readiness after 5 minutes.".into(),
        ));
    }

    // 5. Wait for cloud-init completion, then eject and remove cidata.iso for security
    emit_status(
        app,
        db,
        &droplet.id,
        DropletStatus::InstallingDependencies,
        Some("Finalizing cloud-init hardening (UFW, egress isolation, DNS)..."),
    );
    if let Ok(kp) = load_private_key_for_droplet(db, key_id) {
        emit_log(app, &droplet.id, "cloud-init", "Waiting for cloud-init to complete...");
        let _ = ssh::exec_remote(
            &droplet.ssh_host,
            droplet.ssh_port,
            &droplet.ssh_user,
            kp,
            "cloud-init status --wait || true",
            120,
        )
        .await;
    }

    // Eject and delete seed ISO so initial cloud-init payload never lingers on disk
    let _ = vbox.eject_cidata_iso(&droplet.vbox_name).await;
    if cidata_iso.exists() {
        let _ = std::fs::remove_file(&cidata_iso);
    }

    emit_status(
        app,
        db,
        &droplet.id,
        DropletStatus::Running,
        Some("Ubuntu Server is online and ready."),
    );
    emit_log(app, &droplet.id, "ready", "Droplet provisioning completed successfully.");
    Ok(())
}
