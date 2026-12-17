use crate::error::{AppResult, CloudLabError};
use crate::models::{PortForward, SnapshotRecord, VirtualBoxStatus};
use crate::platform;
use crate::validation::{validate_vbox_binary_path, validate_vbox_identifier};
use chrono::Utc;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::process::Command;
use tokio::time::timeout;
use uuid::Uuid;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone)]
pub struct VBoxEngine {
    vbox_manage: PathBuf,
}

impl VBoxEngine {
    pub fn resolve(configured_path: &str) -> AppResult<Self> {
        if !configured_path.trim().is_empty() {
            let p = validate_vbox_binary_path(configured_path)?;
            if p.exists() {
                return Ok(Self { vbox_manage: p });
            }
        }

        for candidate in platform::candidate_vbox_manage_paths() {
            if candidate.exists() {
                return Ok(Self {
                    vbox_manage: candidate,
                });
            }
        }

        Err(CloudLabError::VirtualBoxNotFound(
            "Could not locate VBoxManage. Install Oracle VirtualBox or set its path in Settings."
                .into(),
        ))
    }

    pub fn path(&self) -> &Path {
        &self.vbox_manage
    }

    /// Execute a structured VBoxManage command directly (never via cmd/sh) with an explicit timeout.
    pub async fn run(&self, args: &[&str], timeout_secs: u64) -> AppResult<String> {
        tracing::info!(
            binary = %self.vbox_manage.display(),
            args = ?args,
            "Executing VBoxManage command"
        );

        let mut cmd = Command::new(&self.vbox_manage);
        cmd.args(args);
        #[cfg(target_os = "windows")]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let fut = cmd.output();
        let output = timeout(Duration::from_secs(timeout_secs), fut)
            .await
            .map_err(|_| {
                CloudLabError::VirtualBoxCommand(format!(
                    "VBoxManage timed out after {}s while running {:?}",
                    timeout_secs,
                    args.first().copied().unwrap_or_default()
                ))
            })??;

        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();

        if !output.status.success() {
            let detail = if !stderr.trim().is_empty() {
                stderr.trim().to_string()
            } else {
                stdout.trim().to_string()
            };
            tracing::warn!(args = ?args, stderr = %detail, "VBoxManage returned non-zero status");
            return Err(CloudLabError::VirtualBoxCommand(detail));
        }

        Ok(stdout)
    }

    pub async fn detect_status(configured_path: &str) -> VirtualBoxStatus {
        let engine = match Self::resolve(configured_path) {
            Ok(e) => e,
            Err(e) => {
                return VirtualBoxStatus {
                    installed: false,
                    vbox_manage_path: None,
                    version: None,
                    default_machine_folder: None,
                    hw_virtualization_supported: None,
                    nested_paging_supported: None,
                    host_only_adapters: Vec::new(),
                    error: Some(e.to_string()),
                };
            }
        };

        let (ver_res, host_res, props_res, ifs_res) = tokio::join!(
            engine.run(&["--version"], 8),
            engine.run(&["list", "hostinfo"], 8),
            engine.run(&["list", "systemproperties"], 8),
            engine.run(&["list", "hostonlyifs"], 8),
        );

        let version = ver_res.ok().map(|s| s.trim().to_string());

        let mut hw_virt = None;
        let mut nested_paging = None;
        if let Ok(hostinfo) = host_res {
            for line in hostinfo.lines() {
                if let Some(val) = line.strip_prefix("Processor supports HW virtualization:") {
                    hw_virt = Some(val.trim().eq_ignore_ascii_case("yes"));
                } else if let Some(val) = line.strip_prefix("Processor supports nested paging:") {
                    nested_paging = Some(val.trim().eq_ignore_ascii_case("yes"));
                }
            }
        }

        let mut default_folder = None;
        if let Ok(props) = props_res {
            for line in props.lines() {
                if let Some(val) = line.strip_prefix("Default machine folder:") {
                    default_folder = Some(val.trim().to_string());
                }
            }
        }

        let mut host_only_adapters = Vec::new();
        if let Ok(ifs) = ifs_res {
            for line in ifs.lines() {
                if let Some(val) = line.strip_prefix("Name:") {
                    host_only_adapters.push(val.trim().to_string());
                }
            }
        }

        VirtualBoxStatus {
            installed: version.is_some(),
            vbox_manage_path: Some(engine.path().to_string_lossy().to_string()),
            version,
            default_machine_folder: default_folder,
            hw_virtualization_supported: hw_virt,
            nested_paging_supported: nested_paging,
            host_only_adapters,
            error: None,
        }
    }

    pub async fn convert_or_clone_to_vdi(&self, src: &Path, dst_vdi: &Path) -> AppResult<()> {
        let src_s = src.to_string_lossy().to_string();
        let dst_s = dst_vdi.to_string_lossy().to_string();
        self.run(
            &["clonemedium", "disk", &src_s, &dst_s, "--format", "VDI"],
            300,
        )
        .await?;
        Ok(())
    }

    pub async fn resize_vdi(&self, vdi_path: &Path, size_gb: u64) -> AppResult<()> {
        let size_mb = (size_gb * 1024).to_string();
        let path_s = vdi_path.to_string_lossy().to_string();
        self.run(
            &["modifymedium", "disk", &path_s, "--resize", &size_mb],
            120,
        )
        .await?;
        Ok(())
    }

    pub async fn create_extra_vdi(&self, vdi_path: &Path, size_gb: u64) -> AppResult<()> {
        let size_mb = (size_gb * 1024).to_string();
        let path_s = vdi_path.to_string_lossy().to_string();
        self.run(
            &[
                "createmedium",
                "disk",
                "--filename",
                &path_s,
                "--size",
                &size_mb,
                "--format",
                "VDI",
            ],
            120,
        )
        .await?;
        Ok(())
    }

    pub async fn create_and_configure_vm(
        &self,
        vbox_name: &str,
        base_folder: &Path,
        vcpus: u32,
        ram_mb: u64,
        disk_vdi: &Path,
        cidata_iso: &Path,
        port_forwards: &[PortForward],
        host_only_adapter: Option<&str>,
        internal_network: Option<&str>,
    ) -> AppResult<String> {
        validate_vbox_identifier(vbox_name)?;
        std::fs::create_dir_all(base_folder)?;

        let base_s = base_folder.to_string_lossy().to_string();
        let create_out = self
            .run(
                &[
                    "createvm",
                    "--name",
                    vbox_name,
                    "--ostype",
                    "Ubuntu_64",
                    "--register",
                    "--basefolder",
                    &base_s,
                ],
                30,
            )
            .await?;

        let uuid = parse_uuid_from_createvm(&create_out).unwrap_or_default();

        let cpus_s = vcpus.to_string();
        let ram_s = ram_mb.to_string();
        self.run(
            &[
                "modifyvm",
                vbox_name,
                "--cpus",
                &cpus_s,
                "--memory",
                &ram_s,
                "--vram",
                "16",
                "--graphicscontroller",
                "vmsvga",
                "--boot1",
                "disk",
                "--boot2",
                "dvd",
                "--boot3",
                "none",
                "--boot4",
                "none",
                "--acpi",
                "on",
                "--ioapic",
                "on",
                "--rtcuseutc",
                "on",
                "--audio-enabled",
                "off",
                "--nic1",
                "nat",
                "--nictype1",
                "virtio",
                "--natdnshostresolver1",
                "on",
                "--natsettings1",
                "16000,128,128,128,128",
                "--cpuexecutioncap",
                "85",
            ],
            30,
        )
        .await?;

        // VirtualBox 7.0+ hypervisor-level isolation: block guest access to Windows 127.0.0.1 via 10.0.2.2
        if let Err(e) = self
            .run(&["modifyvm", vbox_name, "--nat-localhostreachable1", "off"], 15)
            .await
        {
            tracing::warn!(
                vm = %vbox_name,
                error = %e,
                "VirtualBox version does not support --nat-localhostreachable1; relying on guest iptables egress isolation"
            );
        }

        // Configure NAT port forwards bound to 127.0.0.1 for local host security
        for pf in port_forwards {
            let rule = format!(
                "{},{},{},{},,{}",
                pf.name, pf.protocol, pf.host_ip, pf.host_port, pf.guest_port
            );
            self.run(&["modifyvm", vbox_name, "--natpf1", &rule], 15)
                .await?;
        }

        if let Some(adapter) = host_only_adapter {
            self.run(
                &[
                    "modifyvm",
                    vbox_name,
                    "--nic2",
                    "hostonly",
                    "--hostonlyadapter2",
                    adapter,
                    "--nictype2",
                    "virtio",
                ],
                15,
            )
            .await?;
        }

        if let Some(intnet) = internal_network {
            if !intnet.trim().is_empty() {
                let nic_slot = if host_only_adapter.is_some() { "3" } else { "2" };
                let nic_flag = format!("--nic{}", nic_slot);
                let intnet_flag = format!("--intnet{}", nic_slot);
                let nictype_flag = format!("--nictype{}", nic_slot);
                self.run(
                    &[
                        "modifyvm",
                        vbox_name,
                        &nic_flag,
                        "intnet",
                        &intnet_flag,
                        intnet.trim(),
                        &nictype_flag,
                        "virtio",
                    ],
                    15,
                )
                .await?;
            }
        }

        // Attach SATA storage controller + Ubuntu disk + cloud-init NoCloud ISO
        self.run(
            &[
                "storagectl",
                vbox_name,
                "--name",
                "SATA",
                "--add",
                "sata",
                "--controller",
                "IntelAhci",
                "--portcount",
                "4",
                "--bootable",
                "on",
            ],
            20,
        )
        .await?;

        let disk_s = disk_vdi.to_string_lossy().to_string();
        let iso_s = cidata_iso.to_string_lossy().to_string();

        self.run(
            &[
                "storageattach",
                vbox_name,
                "--storagectl",
                "SATA",
                "--port",
                "0",
                "--device",
                "0",
                "--type",
                "hdd",
                "--medium",
                &disk_s,
            ],
            20,
        )
        .await?;

        self.run(
            &[
                "storageattach",
                vbox_name,
                "--storagectl",
                "SATA",
                "--port",
                "1",
                "--device",
                "0",
                "--type",
                "dvddrive",
                "--medium",
                &iso_s,
            ],
            20,
        )
        .await?;

        Ok(uuid)
    }

    pub async fn start_vm_headless(&self, vbox_name: &str) -> AppResult<()> {
        validate_vbox_identifier(vbox_name)?;
        self.run(&["startvm", vbox_name, "--type", "headless"], 60)
            .await?;
        Ok(())
    }

    /// Eject the cloud-init seed ISO from SATA port 1 after first-boot provisioning completes.
    pub async fn eject_cidata_iso(&self, vbox_name: &str) -> AppResult<()> {
        validate_vbox_identifier(vbox_name)?;
        let _ = self
            .run(
                &[
                    "storageattach",
                    vbox_name,
                    "--storagectl",
                    "SATA",
                    "--port",
                    "1",
                    "--device",
                    "0",
                    "--type",
                    "dvddrive",
                    "--medium",
                    "emptydrive",
                ],
                20,
            )
            .await;
        Ok(())
    }

    pub async fn stop_vm_acpi(&self, vbox_name: &str) -> AppResult<()> {
        validate_vbox_identifier(vbox_name)?;
        self.run(&["controlvm", vbox_name, "acpipowerbutton"], 20)
            .await?;
        Ok(())
    }

    pub async fn poweroff_vm(&self, vbox_name: &str) -> AppResult<()> {
        validate_vbox_identifier(vbox_name)?;
        let _ = self.run(&["controlvm", vbox_name, "poweroff"], 30).await;
        Ok(())
    }

    pub async fn reboot_vm(&self, vbox_name: &str) -> AppResult<()> {
        validate_vbox_identifier(vbox_name)?;
        self.run(&["controlvm", vbox_name, "reset"], 30).await?;
        Ok(())
    }

    pub async fn update_vm_compute(&self, vbox_name: &str, vcpus: u32, ram_mb: u64) -> AppResult<()> {
        validate_vbox_identifier(vbox_name)?;
        let cpus_s = vcpus.to_string();
        let ram_s = ram_mb.to_string();
        self.run(
            &["modifyvm", vbox_name, "--cpus", &cpus_s, "--memory", &ram_s],
            20,
        )
        .await?;
        Ok(())
    }

    pub async fn add_port_forward(&self, vbox_name: &str, is_running: bool, pf: &PortForward) -> AppResult<()> {
        validate_vbox_identifier(vbox_name)?;
        let rule = format!(
            "{},{},{},{},,{}",
            pf.name, pf.protocol, pf.host_ip, pf.host_port, pf.guest_port
        );
        if is_running {
            self.run(&["controlvm", vbox_name, "natpf1", &rule], 15)
                .await?;
        } else {
            self.run(&["modifyvm", vbox_name, "--natpf1", &rule], 15)
                .await?;
        }
        Ok(())
    }

    pub async fn remove_port_forward(&self, vbox_name: &str, is_running: bool, rule_name: &str) -> AppResult<()> {
        validate_vbox_identifier(vbox_name)?;
        if is_running {
            self.run(&["controlvm", vbox_name, "natpf1", "delete", rule_name], 15)
                .await?;
        } else {
            let arg = format!("delete,{}", rule_name);
            self.run(&["modifyvm", vbox_name, "--natpf1", &arg], 15)
                .await?;
        }
        Ok(())
    }

    pub async fn get_vm_runtime_state(&self, vbox_name: &str) -> AppResult<String> {
        validate_vbox_identifier(vbox_name)?;
        let out = self
            .run(&["showvminfo", vbox_name, "--machinereadable"], 8)
            .await?;
        for line in out.lines() {
            if let Some(val) = line.strip_prefix("VMState=") {
                return Ok(val.trim_matches('"').to_string());
            }
        }
        Ok("unknown".into())
    }

    pub async fn delete_vm_and_files(&self, vbox_name: &str) -> AppResult<()> {
        validate_vbox_identifier(vbox_name)?;
        // Attempt graceful poweroff if running before unregistering.
        let state = self
            .get_vm_runtime_state(vbox_name)
            .await
            .unwrap_or_default();
        if state == "running" || state == "paused" || state == "starting" {
            let _ = self.poweroff_vm(vbox_name).await;
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        self.run(&["unregistervm", vbox_name, "--delete"], 60)
            .await?;
        Ok(())
    }

    pub async fn create_snapshot(
        &self,
        vbox_name: &str,
        name: &str,
        description: &str,
    ) -> AppResult<()> {
        validate_vbox_identifier(vbox_name)?;
        self.run(
            &[
                "snapshot",
                vbox_name,
                "take",
                name,
                "--description",
                description,
            ],
            120,
        )
        .await?;
        Ok(())
    }

    pub async fn restore_snapshot(&self, vbox_name: &str, snapshot_uuid: &str) -> AppResult<()> {
        validate_vbox_identifier(vbox_name)?;
        let state = self
            .get_vm_runtime_state(vbox_name)
            .await
            .unwrap_or_default();
        if state == "running" {
            let _ = self.poweroff_vm(vbox_name).await;
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        self.run(&["snapshot", vbox_name, "restore", snapshot_uuid], 120)
            .await?;
        Ok(())
    }

    pub async fn delete_snapshot(&self, vbox_name: &str, snapshot_uuid: &str) -> AppResult<()> {
        validate_vbox_identifier(vbox_name)?;
        self.run(&["snapshot", vbox_name, "delete", snapshot_uuid], 120)
            .await?;
        Ok(())
    }

    pub async fn list_snapshots(
        &self,
        droplet_id: &str,
        vbox_name: &str,
    ) -> AppResult<Vec<SnapshotRecord>> {
        validate_vbox_identifier(vbox_name)?;
        let out = match self
            .run(&["snapshot", vbox_name, "list", "--machinereadable"], 20)
            .await
        {
            Ok(o) => o,
            Err(CloudLabError::VirtualBoxCommand(msg)) if msg.contains("does not have any snapshots") => {
                return Ok(Vec::new());
            }
            Err(e) => return Err(e),
        };

        let mut kv: HashMap<String, String> = HashMap::new();
        for line in out.lines() {
            if let Some((k, v)) = line.split_once('=') {
                kv.insert(k.trim().to_string(), v.trim().trim_matches('"').to_string());
            }
        }

        let current_uuid = kv.get("CurrentSnapshotUUID").cloned().unwrap_or_default();
        let mut results = Vec::new();
        for (k, v) in &kv {
            if k.starts_with("SnapshotUUID") {
                let suffix = k.trim_start_matches("SnapshotUUID");
                let name_key = format!("SnapshotName{}", suffix);
                let desc_key = format!("SnapshotDescription{}", suffix);
                let name = kv.get(&name_key).cloned().unwrap_or_else(|| "Snapshot".into());
                let description = kv.get(&desc_key).cloned().unwrap_or_default();
                results.push(SnapshotRecord {
                    id: Uuid::new_v4().to_string(),
                    droplet_id: droplet_id.to_string(),
                    vbox_snapshot_uuid: v.clone(),
                    name,
                    description,
                    is_current: v == &current_uuid,
                    created_at: Utc::now().to_rfc3339(),
                });
            }
        }
        Ok(results)
    }

    pub async fn attach_extra_vdi(
        &self,
        vbox_name: &str,
        port: u32,
        vdi_path: &Path,
    ) -> AppResult<()> {
        validate_vbox_identifier(vbox_name)?;
        let port_s = port.to_string();
        let path_s = vdi_path.to_string_lossy().to_string();
        self.run(
            &[
                "storageattach",
                vbox_name,
                "--storagectl",
                "SATA",
                "--port",
                &port_s,
                "--device",
                "0",
                "--type",
                "hdd",
                "--medium",
                &path_s,
            ],
            20,
        )
        .await?;
        Ok(())
    }
}

fn parse_uuid_from_createvm(output: &str) -> Option<String> {
    for line in output.lines() {
        if let Some(rest) = line.strip_prefix("UUID:") {
            return Some(rest.trim().to_string());
        }
    }
    None
}
