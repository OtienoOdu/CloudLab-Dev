//! Unified CloudLab AI Tool Registry & Policy Engine
//!
//! Exposes 100% of CloudLab's real infrastructure capabilities (Droplets, Projects,
//! Full-Stack Deployments, Domains, Cloudflare/Porkbun/DigitalOcean/GoDaddy DNS,
//! Cloudflare & Zero-Cloudflare Tunnels, Nginx + Certbot SSL, UFW Firewalls,
//! Snapshots, VDI Volumes, SSH Keys, Monitoring, Learning Lab, and In-VM Diagnostics)
//! behind strict 3-tier risk policies, name/UUID resolution, server-computed approval
//! previews, and mandatory secret redaction.

use crate::cloudflare;
use crate::crypto;
use crate::db::Database;
use crate::deployer;
use crate::dns_providers;
use crate::error::{AppResult, CloudLabError};
use crate::fullstack_deploy::{self, DeploymentCoordinator};
use crate::images;
use crate::keys;
use crate::learning;
use crate::models::{
    AiVaultCredentialRequest, CloudFirewallRule, CreateDeploymentRequest, CreateDropletRequest,
    DomainRecord, Droplet, DropletStatus, NginxConfigRequest, NginxRouteRule, PortForward,
    ProjectEnvVar, ProjectRecord, ProjectServiceConfig, VolumeRecord,
};
use crate::monitor::MonitorCollector;
use crate::projects;
use crate::provisioner::{self, ProvisionCoordinator};
use crate::ssh;
use crate::system;
use crate::tunnels;
use crate::updater::OtaUpdaterManager;
use crate::validation;
use crate::vbox::VBoxEngine;
use chrono::Utc;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Duration;
use tauri::AppHandle;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolRisk {
    /// Tier 0: Pure inspection / read-only diagnostics. Auto-runs in the agent loop.
    ReadOnly,
    /// Tier 1: Creates or configures resources. Pauses for approval unless user enabled auto-approve safe.
    Mutating,
    /// Tier 2: Destructive, deletes resources, reverts disk state, disables firewall, or runs arbitrary shell.
    /// NEVER auto-approved — always requires explicit user confirmation.
    Destructive,
}

impl ToolRisk {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::Mutating => "mutating",
            Self::Destructive => "destructive",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: &'static str,
    pub category: &'static str,
    pub description: &'static str,
    pub parameters: Value,
}

#[derive(Clone)]
pub struct ToolContext {
    pub app: Option<AppHandle>,
    pub db: Database,
    pub provisioner: ProvisionCoordinator,
    pub deployer: DeploymentCoordinator,
    pub monitor: MonitorCollector,
    pub updater: OtaUpdaterManager,
}

#[derive(Debug, Clone)]
pub struct ToolExecutionOutput {
    pub data: Value,
    pub summary: String,
    pub refresh_targets: Vec<String>,
    pub navigate_hint: Option<String>,
    pub vault_request: Option<AiVaultCredentialRequest>,
}

// ==================== Resource Resolvers (Name / Slug / UUID) ====================

pub fn resolve_droplet(db: &Database, query: &str) -> AppResult<Droplet> {
    let q = query.trim();
    if q.is_empty() {
        return Err(CloudLabError::Validation(
            "dropletId (name or UUID) is required.".into(),
        ));
    }
    db.list_droplets()?
        .into_iter()
        .find(|d| d.id == q || d.name.eq_ignore_ascii_case(q) || d.vbox_name.eq_ignore_ascii_case(q))
        .ok_or_else(|| CloudLabError::NotFound(format!("Droplet '{}' not found.", q)))
}

pub fn resolve_project(db: &Database, query: &str) -> AppResult<ProjectRecord> {
    let q = query.trim();
    if q.is_empty() {
        return Err(CloudLabError::Validation(
            "projectId (name, slug, or UUID) is required.".into(),
        ));
    }
    db.list_projects()?
        .into_iter()
        .find(|p| p.id == q || p.name.eq_ignore_ascii_case(q) || p.slug.eq_ignore_ascii_case(q))
        .ok_or_else(|| CloudLabError::NotFound(format!("Project '{}' not found.", q)))
}

fn resolve_domain(db: &Database, query: &str) -> AppResult<DomainRecord> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Err(CloudLabError::Validation(
            "domain (hostname or UUID) is required.".into(),
        ));
    }
    db.list_domains()?
        .into_iter()
        .find(|d| d.id == q || d.domain.eq_ignore_ascii_case(&q))
        .ok_or_else(|| CloudLabError::NotFound(format!("Domain '{}' not found.", query)))
}

// ==================== Dynamic 3-Tier Risk Policy ====================

pub fn classify_risk(tool: &str, args: &Value) -> ToolRisk {
    let action = args["action"].as_str().unwrap_or("").to_lowercase();
    match tool {
        // Pure Read-Only inspection tools
        "host_diagnostics"
        | "list_activities"
        | "list_droplets"
        | "validate_allocation"
        | "get_droplet_metrics"
        | "list_projects"
        | "preview_local_project"
        | "list_domains_and_tunnels"
        | "manual_dns_guide"
        | "request_provider_credential"
        | "vm_inspect" => ToolRisk::ReadOnly,

        // Dynamic action-based tools
        "manage_os_images" => match action.as_str() {
            "list" | "" => ToolRisk::ReadOnly,
            "delete" => ToolRisk::Destructive,
            _ => ToolRisk::Mutating,
        },
        "create_droplet" => ToolRisk::Mutating,
        "control_droplet" => match action.as_str() {
            "delete" => ToolRisk::Destructive,
            _ => ToolRisk::Mutating,
        },
        "harden_and_prep_vm" => match action.as_str() {
            "do_preflight" => ToolRisk::ReadOnly,
            _ => ToolRisk::Mutating,
        },
        "manage_port_forwards" => match action.as_str() {
            "list" | "" => ToolRisk::ReadOnly,
            "remove" => ToolRisk::Destructive,
            _ => ToolRisk::Mutating,
        },
        "manage_ufw_firewall" => match action.as_str() {
            "status" | "" => ToolRisk::ReadOnly,
            "delete" | "disable" => ToolRisk::Destructive,
            _ => ToolRisk::Mutating,
        },
        "manage_cloud_firewall" => match action.as_str() {
            "list" | "" => ToolRisk::ReadOnly,
            "delete" => ToolRisk::Destructive,
            _ => ToolRisk::Mutating,
        },
        "manage_snapshots" => match action.as_str() {
            "list" | "" => ToolRisk::ReadOnly,
            "restore" | "delete" => ToolRisk::Destructive,
            _ => ToolRisk::Mutating,
        },
        "manage_volumes" => match action.as_str() {
            "list" | "" => ToolRisk::ReadOnly,
            "delete" => ToolRisk::Destructive,
            _ => ToolRisk::Mutating,
        },
        "manage_ssh_keys" => match action.as_str() {
            "list" | "" => ToolRisk::ReadOnly,
            "delete" => ToolRisk::Destructive,
            _ => ToolRisk::Mutating,
        },
        "manage_project" => match action.as_str() {
            "prebuild_doctor" | "export_do_script" => ToolRisk::ReadOnly,
            "delete" => ToolRisk::Destructive,
            _ => ToolRisk::Mutating,
        },
        "manage_project_env" => match action.as_str() {
            "list_keys" | "" => ToolRisk::ReadOnly,
            _ => ToolRisk::Mutating,
        },
        "deploy_or_stage_project" => ToolRisk::Mutating,
        "control_project_service" => match action.as_str() {
            "status" | "logs" | "" => ToolRisk::ReadOnly,
            _ => ToolRisk::Mutating,
        },
        "configure_nginx" => match action.as_str() {
            "preview" | "" => ToolRisk::ReadOnly,
            _ => ToolRisk::Mutating,
        },
        "manage_domain" => match action.as_str() {
            "verify" => ToolRisk::ReadOnly,
            "delete" => ToolRisk::Destructive,
            _ => ToolRisk::Mutating,
        },
        "cloudflare_zones_and_dns" => match action.as_str() {
            "list_zones" | "list_dns" | "" => ToolRisk::ReadOnly,
            "delete_dns" => ToolRisk::Destructive,
            _ => ToolRisk::Mutating,
        },
        "cloudflare_tunnel" => match action.as_str() {
            "logs" => ToolRisk::ReadOnly,
            _ => ToolRisk::Mutating,
        },
        "dns_provider_records" => match action.as_str() {
            "list" | "" => ToolRisk::ReadOnly,
            "delete" => ToolRisk::Destructive,
            _ => ToolRisk::Mutating,
        },
        "provision_nginx_ssl" => ToolRisk::Mutating,
        "external_tunnel" => match action.as_str() {
            "logs" => ToolRisk::ReadOnly,
            "delete" => ToolRisk::Destructive,
            _ => ToolRisk::Mutating,
        },
        "learning_lab" => match action.as_str() {
            "progress" | "validate" | "" => ToolRisk::ReadOnly,
            _ => ToolRisk::Mutating,
        },
        "vm_exec" => ToolRisk::Destructive,
        _ => ToolRisk::Destructive,
    }
}

/// Server-computed action preview (anti-spoofing: NEVER relies on LLM-written summaries).
pub fn describe_action(tool: &str, args: &Value) -> (String, String, &'static str, Option<String>) {
    let act = args["action"].as_str().unwrap_or("");
    let d_ref = args["dropletId"].as_str().unwrap_or("");
    let p_ref = args["projectId"].as_str().unwrap_or("");
    match tool {
        "create_droplet" => {
            let name = args["name"].as_str().unwrap_or("new-droplet");
            let vcpus = args["vcpus"].as_u64().unwrap_or(2);
            let ram = args["ramMb"].as_u64().unwrap_or(2048);
            let disk = args["diskGb"].as_u64().unwrap_or(25);
            let os = args["osImageId"].as_str().unwrap_or("ubuntu-24.04");
            (
                format!("Create Droplet '{}'", name),
                format!("Provision {} ({} vCPU, {} MB RAM, {} GB disk) in VirtualBox", os, vcpus, ram, disk),
                "droplets",
                Some("/droplets".into()),
            )
        }
        "control_droplet" => (
            format!("{} Droplet '{}'", capitalize(act), d_ref),
            match act {
                "delete" => format!("Permanently destroy VirtualBox VM '{}', delete disk files, and clean up tunnels.", d_ref),
                "resize" => format!("Resize '{}' to {} vCPU / {} MB RAM (requires stopped VM).", d_ref, args["vcpus"].as_u64().unwrap_or(2), args["ramMb"].as_u64().unwrap_or(2048)),
                _ => format!("Perform power action '{}' on Droplet '{}'.", act, d_ref),
            },
            "droplets",
            Some("/droplets".into()),
        ),
        "harden_and_prep_vm" => (
            format!("{} on '{}'", act.replace('_', " "), d_ref),
            format!("Run '{}' inside Ubuntu Droplet '{}'.", act, d_ref),
            "droplets",
            Some("/droplets".into()),
        ),
        "manage_port_forwards" => (
            format!("{} Port Forward on '{}'", capitalize(act), d_ref),
            if act == "remove" {
                format!("Remove NAT rule '{}' from '{}'.", args["name"].as_str().unwrap_or(""), d_ref)
            } else {
                format!("Forward localhost:{} -> {}:{} ({})", args["hostPort"].as_u64().unwrap_or(8000), d_ref, args["guestPort"].as_u64().unwrap_or(8000), args["protocol"].as_str().unwrap_or("tcp"))
            },
            "networking",
            Some("/networking".into()),
        ),
        "manage_ufw_firewall" => (
            format!("UFW {} on '{}'", act.to_uppercase(), d_ref),
            format!("Execute UFW '{}' on target '{}' inside Ubuntu '{}'.", act, args["target"].as_str().unwrap_or("(firewall)"), d_ref),
            "firewalls",
            Some("/firewalls".into()),
        ),
        "manage_cloud_firewall" => (
            format!("Cloud Firewall: {}", act),
            format!("Modify simulated cloud firewall rule '{}' / sync to UFW.", args["name"].as_str().or(args["ruleId"].as_str()).unwrap_or("")),
            "firewalls",
            Some("/firewalls".into()),
        ),
        "manage_snapshots" => (
            format!("{} Snapshot on '{}'", capitalize(act), d_ref),
            format!("Run VirtualBox snapshot '{}' ({}) on '{}'.", act, args["name"].as_str().or(args["snapshotUuid"].as_str()).unwrap_or(""), d_ref),
            "snapshots",
            Some("/snapshots".into()),
        ),
        "manage_volumes" => (
            format!("{} VDI Volume", capitalize(act)),
            format!("{} VirtualBox VDI volume '{}'.", capitalize(act), args["name"].as_str().or(args["volumeId"].as_str()).unwrap_or("")),
            "volumes",
            Some("/volumes".into()),
        ),
        "manage_ssh_keys" => (
            format!("{} SSH Key", capitalize(act)),
            format!("{} SSH key '{}'.", capitalize(act), args["name"].as_str().or(args["keyId"].as_str()).unwrap_or("")),
            "ssh_keys",
            Some("/settings".into()),
        ),
        "manage_os_images" => (
            format!("{} Ubuntu OS Image", capitalize(act)),
            format!("{} OS image '{}'.", capitalize(act), args["imageId"].as_str().unwrap_or("ubuntu-24.04")),
            "system",
            Some("/settings".into()),
        ),
        "manage_project" => (
            format!("{} Project '{}'", capitalize(act), args["name"].as_str().unwrap_or(p_ref)),
            format!("Perform '{}' on project '{}'.", act, args["name"].as_str().unwrap_or(p_ref)),
            "projects",
            Some("/projects".into()),
        ),
        "manage_project_env" => (
            format!("Update Env Vault for '{}'", p_ref),
            format!("Action '{}' on environment '{}'.", act, args["environment"].as_str().unwrap_or("production")),
            "projects",
            Some("/projects".into()),
        ),
        "deploy_or_stage_project" => {
            if act == "stage_app" {
                let pname = args["projectName"].as_str().unwrap_or("app");
                let dname = args["dropletName"]
                    .as_str()
                    .or(args["dropletId"].as_str())
                    .unwrap_or("app-staging");
                let spath = args["projectPath"].as_str().unwrap_or("");
                (
                    format!("Create/Prepare Droplet '{}' & Deploy '{}'", dname, pname),
                    format!(
                        "Import '{}' ({}), ensure Droplet '{}' is running with swap & egress isolation, and deploy inside Ubuntu.",
                        pname, spath, dname
                    ),
                    "deployments",
                    Some("/projects".into()),
                )
            } else {
                (
                    "Deploy / Stage Application".into(),
                    format!(
                        "Mode '{}' targeting Droplet '{}'.",
                        act,
                        args["dropletId"]
                            .as_str()
                            .or(args["dropletName"].as_str())
                            .unwrap_or("")
                    ),
                    "deployments",
                    Some("/deployments".into()),
                )
            }
        }
        "control_project_service" => (
            format!("{} Service '{}'", capitalize(act), args["serviceName"].as_str().unwrap_or("")),
            format!("Run '{}' on service '{}' in project '{}' on '{}'.", act, args["serviceName"].as_str().unwrap_or(""), args["projectSlug"].as_str().unwrap_or(""), d_ref),
            "deployments",
            Some("/projects".into()),
        ),
        "configure_nginx" => (
            format!("Apply Nginx Config on '{}'", d_ref),
            format!("Validate with `nginx -t` and reload site '{}' on '{}'.", args["siteName"].as_str().unwrap_or("app"), d_ref),
            "domains",
            Some("/domains".into()),
        ),
        "manage_domain" => (
            format!("{} Domain '{}'", capitalize(act), args["domain"].as_str().unwrap_or("")),
            format!("{} domain '{}' (provider: {}, mode: {}, port: {}).", capitalize(act), args["domain"].as_str().unwrap_or(""), args["provider"].as_str().unwrap_or("cloudflare"), args["accessMode"].as_str().unwrap_or("cloudflare_tunnel"), args["targetPort"].as_u64().unwrap_or(80)),
            "domains",
            Some("/domains".into()),
        ),
        "cloudflare_zones_and_dns" => (
            format!("Cloudflare DNS: {}", act),
            format!("Modify Cloudflare DNS in zone '{}' ({} {}).", args["zoneId"].as_str().unwrap_or(""), args["recordType"].as_str().unwrap_or(""), args["name"].as_str().unwrap_or("")),
            "domains",
            Some("/domains".into()),
        ),
        "cloudflare_tunnel" => (
            format!("Cloudflare Tunnel: {}", act),
            format!("Configure Cloudflare Tunnel '{}' on Droplet '{}'.", args["tunnelName"].as_str().or(args["tunnelId"].as_str()).unwrap_or(""), d_ref),
            "tunnels",
            Some("/domains".into()),
        ),
        "dns_provider_records" => (
            format!("{} DNS: {}", capitalize(args["provider"].as_str().unwrap_or("registrar")), act),
            format!("{} {} record '{}' on '{}'.", capitalize(act), args["recordType"].as_str().unwrap_or(""), args["name"].as_str().unwrap_or(""), args["domain"].as_str().unwrap_or("")),
            "domains",
            Some("/domains".into()),
        ),
        "provision_nginx_ssl" => (
            format!("Provision Nginx & SSL for '{}'", args["rootDomain"].as_str().unwrap_or("")),
            format!("Configure Nginx virtual hosts on '{}' (Let's Encrypt: {}).", d_ref, args["enableLetsEncrypt"].as_bool().unwrap_or(false)),
            "domains",
            Some("/domains".into()),
        ),
        "external_tunnel" => (
            format!("External Tunnel ({}): {}", args["provider"].as_str().unwrap_or("tunnel"), act),
            format!("{} external tunnel '{}' on Droplet '{}' (port {}).", capitalize(act), args["name"].as_str().or(args["tunnelId"].as_str()).unwrap_or(""), d_ref, args["targetPort"].as_u64().unwrap_or(80)),
            "tunnels",
            Some("/domains".into()),
        ),
        "vm_exec" => (
            format!("Run Ubuntu Shell Command on '{}'", d_ref),
            format!("Execute inside Ubuntu VM '{}': {}", d_ref, args["command"].as_str().unwrap_or("")),
            "vm",
            Some("/terminal".into()),
        ),
        "learning_lab" => (
            format!("Learning Lab: {}", act),
            format!("Run Learning Lab action '{}' on '{}'.", act, d_ref),
            "learning",
            Some("/learning".into()),
        ),
        _ => (
            format!("Run {}", tool),
            "Execute CloudLab tool action.".into(),
            "system",
            None,
        ),
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        None => String::new(),
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
    }
}

// ==================== Canonical Tool Catalog (34 Tools = 100% App Parity) ====================

pub fn all_tool_specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "host_diagnostics",
            category: "system",
            description: "Inspect Windows host CPU, RAM, free disk space, VirtualBox installation/version, cached Ubuntu images, preflight warnings/blockers, and current CloudLab OTA update state.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "checkOtaUpdate": { "type": "boolean", "description": "Set true to also check GitHub for a newer CloudLab release." }
                }
            }),
        },
        ToolSpec {
            name: "manage_os_images",
            category: "system",
            description: "List available/cached Ubuntu Server LTS images, download and SHA-256 verify an image, or delete a cached image.",
            parameters: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["list", "download", "delete"] },
                    "imageId": { "type": "string", "enum": ["ubuntu-24.04", "ubuntu-22.04"] }
                }
            }),
        },
        ToolSpec {
            name: "list_activities",
            category: "system",
            description: "Read recent CloudLab audit and activity events (provisioning, deployments, errors, firewall/domain changes).",
            parameters: json!({
                "type": "object",
                "properties": {
                    "dropletId": { "type": "string", "description": "Optional Droplet name or UUID filter." },
                    "limit": { "type": "integer", "default": 25 }
                }
            }),
        },
        ToolSpec {
            name: "list_droplets",
            category: "droplets",
            description: "List all CloudLab Ubuntu Droplets with status, vCPU/RAM/disk specs, SSH/HTTP/HTTPS ports, simulated IPs, and NAT port forwards. Optionally reconcile with VirtualBox.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "syncVbox": { "type": "boolean", "default": false, "description": "Query live VirtualBox runtime state first." }
                }
            }),
        },
        ToolSpec {
            name: "validate_allocation",
            category: "droplets",
            description: "Check whether requested vCPUs, RAM (MB), and disk (GB) fit safely within host hardware and user limits before creating or resizing a Droplet.",
            parameters: json!({
                "type": "object",
                "required": ["vcpus", "ramMb", "diskGb"],
                "properties": {
                    "vcpus": { "type": "integer" },
                    "ramMb": { "type": "integer" },
                    "diskGb": { "type": "integer" }
                }
            }),
        },
        ToolSpec {
            name: "create_droplet",
            category: "droplets",
            description: "Create and provision a real Ubuntu Server LTS VirtualBox Droplet with cloud-init, Ed25519 SSH key, UFW, and host/LAN egress isolation.",
            parameters: json!({
                "type": "object",
                "required": ["name"],
                "properties": {
                    "name": { "type": "string", "description": "Unique lowercase hostname (e.g. web-staging)." },
                    "region": { "type": "string", "default": "nyc1", "enum": ["nyc1", "sfo3", "lon1", "ams3", "sgp1", "fra1", "nbo1"] },
                    "osImageId": { "type": "string", "default": "ubuntu-24.04", "enum": ["ubuntu-24.04", "ubuntu-22.04"] },
                    "planId": { "type": "string", "default": "starter", "enum": ["basic", "starter", "developer", "performance", "custom"] },
                    "vcpus": { "type": "integer", "default": 2 },
                    "ramMb": { "type": "integer", "default": 2048 },
                    "diskGb": { "type": "integer", "default": 25 },
                    "sshUser": { "type": "string", "default": "ubuntu" },
                    "preinstallDocker": { "type": "boolean", "default": false }
                }
            }),
        },
        ToolSpec {
            name: "control_droplet",
            category: "droplets",
            description: "Start, stop, reboot, resize (when stopped), or permanently delete an existing CloudLab Droplet (accepts name or UUID).",
            parameters: json!({
                "type": "object",
                "required": ["dropletId", "action"],
                "properties": {
                    "dropletId": { "type": "string", "description": "Droplet name or UUID." },
                    "action": { "type": "string", "enum": ["start", "stop", "reboot", "resize", "delete"] },
                    "force": { "type": "boolean", "default": false, "description": "For stop: immediate poweroff instead of ACPI." },
                    "vcpus": { "type": "integer", "description": "Required for resize." },
                    "ramMb": { "type": "integer", "description": "Required for resize." },
                    "planId": { "type": "string", "default": "custom" }
                }
            }),
        },
        ToolSpec {
            name: "get_droplet_metrics",
            category: "droplets",
            description: "Collect live CPU, RAM, disk, network RX/TX, uptime, load averages, and top running processes from inside a running Ubuntu Droplet.",
            parameters: json!({
                "type": "object",
                "required": ["dropletId"],
                "properties": {
                    "dropletId": { "type": "string", "description": "Droplet name or UUID." }
                }
            }),
        },
        ToolSpec {
            name: "harden_and_prep_vm",
            category: "droplets",
            description: "Run DigitalOcean Pre-Flight readiness audit, apply UFW + Host/LAN RFC1918 egress hardening, provision a Linux swapfile, or run a reboot-recovery verification test.",
            parameters: json!({
                "type": "object",
                "required": ["dropletId", "action"],
                "properties": {
                    "dropletId": { "type": "string", "description": "Droplet name or UUID." },
                    "action": { "type": "string", "enum": ["do_preflight", "harden_vm", "provision_swap", "test_reboot_recovery"] },
                    "projectId": { "type": "string", "description": "Optional project name/UUID for do_preflight." },
                    "swapGb": { "type": "integer", "default": 2, "description": "Swapfile size in GB for provision_swap (1..16)." }
                }
            }),
        },
        ToolSpec {
            name: "manage_port_forwards",
            category: "networking",
            description: "List, add, or remove VirtualBox NAT localhost port forwards (localhost:hostPort -> guestPort) on a Droplet.",
            parameters: json!({
                "type": "object",
                "required": ["dropletId", "action"],
                "properties": {
                    "dropletId": { "type": "string", "description": "Droplet name or UUID." },
                    "action": { "type": "string", "enum": ["list", "add", "remove"] },
                    "name": { "type": "string", "description": "Rule name (required for add/remove)." },
                    "protocol": { "type": "string", "enum": ["tcp", "udp"], "default": "tcp" },
                    "hostPort": { "type": "integer", "description": "Unprivileged Windows localhost port (1024..65535)." },
                    "guestPort": { "type": "integer", "description": "Ubuntu VM port (1..65535)." }
                }
            }),
        },
        ToolSpec {
            name: "manage_ufw_firewall",
            category: "firewalls",
            description: "Inspect or modify the real Ubuntu UFW firewall inside a running Droplet (status, allow, deny, delete rule #, enable, disable).",
            parameters: json!({
                "type": "object",
                "required": ["dropletId", "action"],
                "properties": {
                    "dropletId": { "type": "string", "description": "Droplet name or UUID." },
                    "action": { "type": "string", "enum": ["status", "allow", "deny", "delete", "enable", "disable"] },
                    "target": { "type": "string", "description": "Port/proto (e.g. '80/tcp', '443/tcp') or numbered rule ID for delete." }
                }
            }),
        },
        ToolSpec {
            name: "manage_cloud_firewall",
            category: "firewalls",
            description: "List, add, delete, or apply simulated Cloud Firewall rules to a real Droplet's Ubuntu UFW firewall.",
            parameters: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["list", "add", "delete", "apply_to_ufw"] },
                    "ruleId": { "type": "string" },
                    "dropletId": { "type": "string" },
                    "name": { "type": "string" },
                    "direction": { "type": "string", "enum": ["inbound", "outbound"], "default": "inbound" },
                    "protocol": { "type": "string", "enum": ["tcp", "udp", "icmp"], "default": "tcp" },
                    "portRange": { "type": "string" },
                    "sourceCidr": { "type": "string", "default": "0.0.0.0/0" },
                    "ruleAction": { "type": "string", "enum": ["allow", "deny"], "default": "allow" }
                }
            }),
        },
        ToolSpec {
            name: "manage_snapshots",
            category: "snapshots",
            description: "List, create, restore, or delete real VirtualBox VM snapshots for a Droplet.",
            parameters: json!({
                "type": "object",
                "required": ["dropletId", "action"],
                "properties": {
                    "dropletId": { "type": "string", "description": "Droplet name or UUID." },
                    "action": { "type": "string", "enum": ["list", "create", "restore", "delete"] },
                    "name": { "type": "string", "description": "Snapshot name (for create)." },
                    "description": { "type": "string", "default": "" },
                    "snapshotUuid": { "type": "string", "description": "VirtualBox snapshot UUID or name (for restore/delete)." }
                }
            }),
        },
        ToolSpec {
            name: "manage_volumes",
            category: "volumes",
            description: "List, create, or delete real VirtualBox VDI storage volumes.",
            parameters: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["list", "create", "delete"] },
                    "name": { "type": "string" },
                    "sizeGb": { "type": "integer", "default": 10 },
                    "dropletId": { "type": "string", "description": "Optional stopped Droplet to attach VDI to." },
                    "volumeId": { "type": "string", "description": "Volume name or UUID for delete." }
                }
            }),
        },
        ToolSpec {
            name: "manage_ssh_keys",
            category: "ssh_keys",
            description: "List SSH public keys (metadata & fingerprints only — never private keys), generate a new Ed25519 key pair, import a public key, or delete a key.",
            parameters: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["list", "generate", "import", "delete"] },
                    "name": { "type": "string" },
                    "publicKey": { "type": "string", "description": "Single-line OpenSSH public key (for import)." },
                    "keyId": { "type": "string", "description": "SSH key name or UUID (for delete)." }
                }
            }),
        },
        ToolSpec {
            name: "list_projects",
            category: "projects",
            description: "List all imported full-stack projects, detected services, compose/proxy settings, and recent project & Git deployment records (including error diagnoses).",
            parameters: json!({
                "type": "object",
                "properties": {
                    "includeDeployments": { "type": "boolean", "default": true }
                }
            }),
        },
        ToolSpec {
            name: "preview_local_project",
            category: "projects",
            description: "Safely scan a Windows folder or ZIP archive (read-only) to detect frameworks, services, Docker Compose files, and .env keys without executing any code.",
            parameters: json!({
                "type": "object",
                "required": ["sourceType", "sourcePath"],
                "properties": {
                    "sourceType": { "type": "string", "enum": ["folder", "zip"] },
                    "sourcePath": { "type": "string", "description": "Absolute Windows path to project folder or ZIP file." }
                }
            }),
        },
        ToolSpec {
            name: "manage_project",
            category: "projects",
            description: "Import a project (folder/ZIP/Git), update compose/proxy/env settings, run Pre-Build Doctor diagnostics, export a secret-free DigitalOcean deployment script, or delete a project.",
            parameters: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["import", "configure", "prebuild_doctor", "export_do_script", "delete"] },
                    "projectId": { "type": "string", "description": "Project name, slug, or UUID (for configure/prebuild_doctor/export_do_script/delete)." },
                    "name": { "type": "string", "description": "Project name (for import)." },
                    "sourceType": { "type": "string", "enum": ["folder", "zip", "git"] },
                    "sourcePath": { "type": "string", "description": "Folder path, ZIP path, or Git URL." },
                    "gitBranch": { "type": "string", "default": "main" },
                    "targetDropletId": { "type": "string" },
                    "composeFile": { "type": "string" },
                    "envFileName": { "type": "string" },
                    "proxyMode": { "type": "string", "enum": ["cloudlab_nginx", "app_managed"] },
                    "buildTimeoutSecs": { "type": "integer" }
                }
            }),
        },
        ToolSpec {
            name: "manage_project_env",
            category: "projects",
            description: "List environment variable KEY NAMES only (never reveals secret values), load a .env* file from inside a project folder directly into DPAPI vault, or set a single non-secret config variable (like SITE_URL or NODE_ENV).",
            parameters: json!({
                "type": "object",
                "required": ["projectId", "action"],
                "properties": {
                    "projectId": { "type": "string", "description": "Project name, slug, or UUID." },
                    "action": { "type": "string", "enum": ["list_keys", "load_env_file", "set_var"] },
                    "environment": { "type": "string", "enum": ["development", "staging", "production"], "default": "production" },
                    "filePath": { "type": "string", "description": "Absolute path to .env* file inside project directory (for load_env_file)." },
                    "key": { "type": "string", "description": "Variable name (for set_var)." },
                    "value": { "type": "string", "description": "Non-secret value (for set_var)." }
                }
            }),
        },
        ToolSpec {
            name: "deploy_or_stage_project",
            category: "deployments",
            description: "Deploy an imported project to a Droplet, run a one-shot full-stack staging pipeline (validate local folder or ZIP, create/boot/reuse Ubuntu Droplet, provision swap & egress hardening, import project, load optional .env into DPAPI vault, run Pre-Build Doctor, and deploy), or run a quick single-repo Git deployment.",
            parameters: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["deploy", "stage_app", "deploy_git_quick"] },
                    "projectId": { "type": "string", "description": "Project name/slug/UUID (for deploy)." },
                    "dropletId": { "type": "string", "description": "Existing Droplet name or UUID." },
                    "environment": { "type": "string", "default": "production" },
                    "dropletName": { "type": "string", "description": "Target Droplet hostname for stage_app (created automatically if it does not exist)." },
                    "projectName": { "type": "string", "description": "Project name for stage_app or deploy_git_quick." },
                    "projectPath": { "type": "string", "description": "Absolute Windows path to project folder or .zip archive for stage_app." },
                    "sourceType": { "type": "string", "enum": ["folder", "zip"], "description": "Optional source kind for stage_app (auto-detected from projectPath if omitted)." },
                    "envFilePath": { "type": "string", "description": "Optional .env* file path inside projectPath for stage_app (loaded directly into DPAPI vault)." },
                    "region": { "type": "string", "default": "nyc1", "enum": ["nyc1", "sfo3", "lon1", "ams3", "sgp1", "fra1", "nbo1"] },
                    "osImageId": { "type": "string", "default": "ubuntu-24.04", "enum": ["ubuntu-24.04", "ubuntu-22.04"] },
                    "vcpus": { "type": "integer", "default": 2, "description": "vCPUs if creating a new Droplet in stage_app." },
                    "ramMb": { "type": "integer", "default": 4096, "description": "RAM in MB if creating a new Droplet in stage_app." },
                    "diskGb": { "type": "integer", "default": 40, "description": "Disk in GB if creating a new Droplet in stage_app." },
                    "repoUrl": { "type": "string", "description": "Git repo URL for deploy_git_quick." },
                    "branch": { "type": "string", "default": "main" },
                    "runtime": { "type": "string", "enum": ["node", "python", "docker", "static"], "default": "node" },
                    "buildCommand": { "type": "string", "default": "" },
                    "startCommand": { "type": "string", "default": "" },
                    "appPort": { "type": "integer", "default": 3000 }
                }
            }),
        },
        ToolSpec {
            name: "control_project_service",
            category: "deployments",
            description: "Inspect status/logs or start/stop/restart a deployed systemd or Docker service inside a Droplet.",
            parameters: json!({
                "type": "object",
                "required": ["dropletId", "projectSlug", "serviceName", "action"],
                "properties": {
                    "dropletId": { "type": "string", "description": "Droplet name or UUID." },
                    "projectSlug": { "type": "string" },
                    "serviceName": { "type": "string" },
                    "action": { "type": "string", "enum": ["status", "logs", "start", "stop", "restart"] }
                }
            }),
        },
        ToolSpec {
            name: "configure_nginx",
            category: "domains",
            description: "Preview or apply a validated Nginx reverse proxy / static site configuration inside Ubuntu (runs `nginx -t` with automatic rollback on syntax errors).",
            parameters: json!({
                "type": "object",
                "required": ["dropletId", "action", "siteName", "serverNames", "routes"],
                "properties": {
                    "dropletId": { "type": "string", "description": "Droplet name or UUID." },
                    "action": { "type": "string", "enum": ["preview", "apply"] },
                    "siteName": { "type": "string" },
                    "serverNames": { "type": "array", "items": { "type": "string" } },
                    "listenPort": { "type": "integer", "default": 80 },
                    "maxBodyMb": { "type": "integer", "default": 50 },
                    "routes": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["path", "targetType", "targetValue"],
                            "properties": {
                                "path": { "type": "string" },
                                "targetType": { "type": "string", "enum": ["static", "proxy"] },
                                "targetValue": { "type": "string" },
                                "websocket": { "type": "boolean", "default": true }
                            }
                        }
                    }
                }
            }),
        },
        ToolSpec {
            name: "list_domains_and_tunnels",
            category: "domains",
            description: "Inspect all configured domains, Cloudflare Tunnels, external zero-Cloudflare tunnels (Tailscale, ngrok, Pinggy, SSH Relay, local domains), and which DNS provider API tokens are currently stored in the encrypted vault.",
            parameters: json!({ "type": "object", "properties": {} }),
        },
        ToolSpec {
            name: "manage_domain",
            category: "domains",
            description: "Add/save a domain linked to a Droplet or Project (any registrar), delete a saved domain, or run live end-to-end verification (1.1.1.1 DoH DNS, Origin HTTP with Host header, cloudflared, public HTTPS, CSP compatibility).",
            parameters: json!({
                "type": "object",
                "required": ["action", "domain"],
                "properties": {
                    "action": { "type": "string", "enum": ["add", "delete", "verify"] },
                    "domain": { "type": "string", "description": "Domain or subdomain (e.g. staging.example.com) or Domain UUID for delete." },
                    "provider": { "type": "string", "default": "cloudflare", "enum": ["cloudflare", "porkbun", "digitalocean", "godaddy", "namecheap", "hostinger", "route53", "squarespace", "other"] },
                    "accessMode": { "type": "string", "default": "cloudflare_tunnel", "enum": ["cloudflare_tunnel", "public_ip", "manual_dns", "ngrok", "tailscale_funnel", "pinggy", "custom_relay", "local_domain"] },
                    "dropletId": { "type": "string", "description": "Droplet name or UUID." },
                    "projectId": { "type": "string", "description": "Optional Project name/slug/UUID." },
                    "targetPort": { "type": "integer", "default": 80 },
                    "zoneId": { "type": "string" },
                    "tunnelId": { "type": "string" }
                }
            }),
        },
        ToolSpec {
            name: "cloudflare_zones_and_dns",
            category: "domains",
            description: "List Cloudflare DNS zones, list DNS records, upsert (create/update) DNS records, delete a DNS record, or optimize a zone for strict Content-Security-Policy compatibility (disables Rocket Loader & Email Obfuscation).",
            parameters: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["list_zones", "list_dns", "upsert_dns", "delete_dns", "optimize_csp"] },
                    "zoneId": { "type": "string" },
                    "recordId": { "type": "string" },
                    "recordType": { "type": "string", "enum": ["A", "AAAA", "CNAME", "TXT"] },
                    "name": { "type": "string" },
                    "content": { "type": "string" },
                    "proxied": { "type": "boolean", "default": true }
                }
            }),
        },
        ToolSpec {
            name: "cloudflare_tunnel",
            category: "tunnels",
            description: "Create & configure a Cloudflare Tunnel inside an Ubuntu Droplet (creates DNS CNAMEs, installs cloudflared with chmod 600 token file, auto-saves domain record), toggle public tunnel access on/off, or read live cloudflared logs.",
            parameters: json!({
                "type": "object",
                "required": ["action", "dropletId"],
                "properties": {
                    "action": { "type": "string", "enum": ["setup", "enable", "disable", "logs"] },
                    "dropletId": { "type": "string", "description": "Droplet name, UUID, or Tunnel ID." },
                    "accountId": { "type": "string", "description": "Cloudflare Account ID (from list_zones)." },
                    "zoneId": { "type": "string", "description": "Cloudflare Zone ID (from list_zones)." },
                    "tunnelName": { "type": "string", "default": "cloudlab-tunnel" },
                    "hostnames": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["hostname", "port"],
                            "properties": {
                                "hostname": { "type": "string" },
                                "port": { "type": "integer", "default": 80 }
                            }
                        }
                    }
                }
            }),
        },
        ToolSpec {
            name: "dns_provider_records",
            category: "domains",
            description: "List, create/update, or delete live DNS records via API on non-Cloudflare registrars (Porkbun, DigitalOcean DNS, GoDaddy) using encrypted DPAPI vault credentials.",
            parameters: json!({
                "type": "object",
                "required": ["provider", "domain", "action"],
                "properties": {
                    "provider": { "type": "string", "enum": ["porkbun", "digitalocean", "godaddy"] },
                    "domain": { "type": "string", "description": "Root domain (e.g. example.com)." },
                    "action": { "type": "string", "enum": ["list", "upsert", "delete"] },
                    "recordType": { "type": "string", "enum": ["A", "AAAA", "CNAME", "TXT"] },
                    "name": { "type": "string" },
                    "content": { "type": "string" },
                    "ttl": { "type": "integer", "default": 600 },
                    "recordId": { "type": "string" }
                }
            }),
        },
        ToolSpec {
            name: "manual_dns_guide",
            category: "domains",
            description: "Generate exact registrar-tailored DNS records and optional Cloudflare NS-switch instructions for Namecheap, GoDaddy, Porkbun, Hostinger, Route 53, Squarespace, DigitalOcean, or any generic registrar.",
            parameters: json!({
                "type": "object",
                "required": ["provider", "rootDomain", "accessMode"],
                "properties": {
                    "provider": { "type": "string" },
                    "rootDomain": { "type": "string" },
                    "accessMode": { "type": "string", "enum": ["cloudflare_tunnel", "ngrok", "pinggy", "public_ip", "local_domain"] },
                    "targetValue": { "type": "string", "default": "" },
                    "hostnames": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["hostname", "port"],
                            "properties": {
                                "hostname": { "type": "string" },
                                "port": { "type": "integer" }
                            }
                        }
                    }
                }
            }),
        },
        ToolSpec {
            name: "provision_nginx_ssl",
            category: "domains",
            description: "Configure validated Nginx virtual hosts for any domain inside an Ubuntu Droplet and optionally issue an auto-renewing Let's Encrypt HTTPS certificate via Certbot.",
            parameters: json!({
                "type": "object",
                "required": ["dropletId", "rootDomain", "hostnames"],
                "properties": {
                    "dropletId": { "type": "string", "description": "Droplet name or UUID." },
                    "rootDomain": { "type": "string" },
                    "enableLetsEncrypt": { "type": "boolean", "default": false },
                    "certbotEmail": { "type": "string" },
                    "hostnames": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["hostname", "port"],
                            "properties": {
                                "hostname": { "type": "string" },
                                "port": { "type": "integer", "default": 80 }
                            }
                        }
                    }
                }
            }),
        },
        ToolSpec {
            name: "external_tunnel",
            category: "tunnels",
            description: "Set up, enable/disable, inspect logs, or delete a zero-Cloudflare tunnel on a Droplet: Tailscale Funnel, ngrok, Pinggy, Self-Hosted SSH Relay, or Offline Local Custom Domain (.nip.io/Nginx).",
            parameters: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["setup", "enable", "disable", "logs", "delete"] },
                    "dropletId": { "type": "string", "description": "Droplet name or UUID (required for setup)." },
                    "tunnelId": { "type": "string", "description": "Tunnel ID or name (for enable/disable/logs/delete)." },
                    "provider": { "type": "string", "enum": ["local_domain", "tailscale_funnel", "ngrok", "pinggy", "custom_relay"] },
                    "name": { "type": "string", "default": "app-tunnel" },
                    "targetPort": { "type": "integer", "default": 80 },
                    "customDomain": { "type": "string" },
                    "relayHost": { "type": "string" },
                    "relayUser": { "type": "string", "default": "root" },
                    "relayRemotePort": { "type": "integer", "default": 8080 }
                }
            }),
        },
        ToolSpec {
            name: "request_provider_credential",
            category: "domains",
            description: "Display a secure, encrypted inline DPAPI Vault Card in the CloudLab UI so the user can enter an API token/secret for Cloudflare, Porkbun, DigitalOcean, GoDaddy, or ngrok WITHOUT ever pasting secrets into the AI chat.",
            parameters: json!({
                "type": "object",
                "required": ["provider", "reason"],
                "properties": {
                    "provider": { "type": "string", "enum": ["cloudflare", "porkbun", "digitalocean", "godaddy", "ngrok"] },
                    "reason": { "type": "string", "description": "Short explanation of why this provider credential is needed." }
                }
            }),
        },
        ToolSpec {
            name: "vm_inspect",
            category: "vm",
            description: "Run a safe, allowlisted READ-ONLY diagnostic check inside a running Ubuntu Droplet (never modifies state; never runs on Windows). Automatically redacts secrets.",
            parameters: json!({
                "type": "object",
                "required": ["dropletId", "check"],
                "properties": {
                    "dropletId": { "type": "string", "description": "Droplet name or UUID." },
                    "check": {
                        "type": "string",
                        "enum": ["docker_ps", "docker_logs", "systemd_status", "listening_ports", "nginx_test", "disk_memory", "journal_errors", "http_local_check"]
                    },
                    "target": { "type": "string", "description": "Optional container name (for docker_logs), service name (for systemd_status), or local port (for http_local_check)." }
                }
            }),
        },
        ToolSpec {
            name: "vm_exec",
            category: "vm",
            description: "Execute a custom Linux shell command strictly INSIDE a running Ubuntu Droplet over SSH (never on Windows host). Always requires explicit user confirmation. All vault secrets are automatically redacted from output.",
            parameters: json!({
                "type": "object",
                "required": ["dropletId", "command"],
                "properties": {
                    "dropletId": { "type": "string", "description": "Droplet name or UUID." },
                    "command": { "type": "string", "description": "Linux command to execute inside Ubuntu." },
                    "timeoutSecs": { "type": "integer", "default": 60 }
                }
            }),
        },
        ToolSpec {
            name: "learning_lab",
            category: "learning",
            description: "Check Learning Lab completion progress, validate a lesson or challenge against real state inside an Ubuntu Droplet, or inject a Broken Server troubleshooting challenge.",
            parameters: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["progress", "validate", "inject_broken_server"] },
                    "dropletId": { "type": "string" },
                    "itemId": { "type": "string" },
                    "itemType": { "type": "string", "enum": ["lesson", "challenge"], "default": "lesson" }
                }
            }),
        },
    ]
}

// ==================== Tool Execution Engine ====================

pub async fn execute_tool(
    ctx: &ToolContext,
    tool: &str,
    args: &Value,
) -> AppResult<ToolExecutionOutput> {
    let db = &ctx.db;
    let out = match tool {
        "host_diagnostics" => {
            let settings = db.get_settings()?;
            let host = system::detect_host_system_info(&settings.vm_storage_dir);
            let vbox = VBoxEngine::detect_status(&settings.vbox_manage_path).await;
            let diag = system::build_preflight_diagnostics(db, host, vbox);
            let mut ota = ctx.updater.get_state(db);
            if args["checkOtaUpdate"].as_bool().unwrap_or(false) {
                if let Some(ref app) = ctx.app {
                    if let Ok(fresh) = ctx.updater.check_for_updates(app, db, false).await {
                        ota = fresh;
                    }
                }
            }
            ToolExecutionOutput {
                summary: format!(
                    "Host: {} cores, {} MB free RAM, {} GB free disk; VirtualBox: {}",
                    diag.host.logical_cpus,
                    diag.host.available_ram_mb,
                    diag.host.available_disk_gb,
                    diag.vbox.version.as_deref().unwrap_or("not detected")
                ),
                data: json!({ "diagnostics": diag, "otaUpdate": ota }),
                refresh_targets: vec![],
                navigate_hint: Some("/".into()),
                vault_request: None,
            }
        }
        "manage_os_images" => {
            let act = args["action"].as_str().unwrap_or("list");
            match act {
                "list" => {
                    let catalog = images::catalog();
                    let cached = db.list_cached_images()?;
                    ToolExecutionOutput {
                        summary: format!("{} OS images available, {} cached locally", catalog.len(), cached.len()),
                        data: json!({ "catalog": catalog, "cached": cached }),
                        refresh_targets: vec![],
                        navigate_hint: Some("/settings".into()),
                        vault_request: None,
                    }
                }
                "download" => {
                    let image_id = args["imageId"].as_str().unwrap_or("ubuntu-24.04");
                    let settings = db.get_settings()?;
                    let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;
                    let cache_dir = validation::validate_directory_path(&settings.image_cache_dir)?;
                    let info = images::ensure_cached_base_vdi(
                        ctx.app.as_ref(),
                        db,
                        &vbox,
                        &cache_dir,
                        image_id,
                    )
                    .await?;
                    ToolExecutionOutput {
                        summary: format!("Downloaded and verified {}", info.name),
                        data: serde_json::to_value(&info).unwrap(),
                        refresh_targets: vec!["diagnostics".into(), "activities".into()],
                        navigate_hint: Some("/settings".into()),
                        vault_request: None,
                    }
                }
                "delete" => {
                    let image_id = args["imageId"].as_str().unwrap_or_default();
                    if let Some(path) = db.delete_cached_image(image_id)? {
                        let p = PathBuf::from(path);
                        if p.exists() {
                            let _ = std::fs::remove_file(p);
                        }
                    }
                    ToolExecutionOutput {
                        summary: format!("Removed cached image '{}'", image_id),
                        data: json!({ "deleted": image_id }),
                        refresh_targets: vec!["diagnostics".into()],
                        navigate_hint: Some("/settings".into()),
                        vault_request: None,
                    }
                }
                other => return Err(CloudLabError::Validation(format!("Unknown image action '{}'", other))),
            }
        }
        "list_activities" => {
            let did = args["dropletId"]
                .as_str()
                .and_then(|q| resolve_droplet(db, q).ok())
                .map(|d| d.id);
            let limit = args["limit"].as_u64().unwrap_or(25).clamp(1, 100) as u32;
            let events = db.list_activities(did.as_deref(), limit)?;
            ToolExecutionOutput {
                summary: format!("Loaded {} recent activity event(s)", events.len()),
                data: serde_json::to_value(&events).unwrap(),
                refresh_targets: vec![],
                navigate_hint: Some("/activity".into()),
                vault_request: None,
            }
        }
        "list_droplets" => {
            let sync = args["syncVbox"].as_bool().unwrap_or(false);
            if sync {
                let settings = db.get_settings()?;
                if let Ok(vbox) = VBoxEngine::resolve(&settings.vbox_manage_path) {
                    for d in db.list_droplets()? {
                        if matches!(d.status, DropletStatus::Running | DropletStatus::Stopped | DropletStatus::Rebooting) {
                            if let Ok(st) = vbox.get_vm_runtime_state(&d.vbox_name).await {
                                let mapped = match st.as_str() {
                                    "running" => DropletStatus::Running,
                                    "poweroff" | "aborted" | "saved" => DropletStatus::Stopped,
                                    _ => d.status.clone(),
                                };
                                if mapped != d.status {
                                    let _ = db.update_droplet_status(&d.id, &mapped, None);
                                }
                            }
                        }
                    }
                }
            }
            let droplets = db.list_droplets()?;
            let running = droplets.iter().filter(|d| d.status == DropletStatus::Running).count();
            ToolExecutionOutput {
                summary: format!("Found {} Droplet(s) ({} running)", droplets.len(), running),
                data: serde_json::to_value(&droplets).unwrap(),
                refresh_targets: if sync { vec!["droplets".into()] } else { vec![] },
                navigate_hint: Some("/droplets".into()),
                vault_request: None,
            }
        }
        "validate_allocation" => {
            let settings = db.get_settings()?;
            let host = system::detect_host_system_info(&settings.vm_storage_dir);
            let droplets = db.list_droplets()?;
            let active_iter = droplets.iter().filter(|d| {
                matches!(
                    d.status,
                    DropletStatus::Running | DropletStatus::Booting | DropletStatus::Provisioning
                )
            });
            let running_ram: u64 = active_iter.clone().map(|d| d.ram_mb).sum();
            let running_vcpus: u32 = active_iter.clone().map(|d| d.vcpus).sum();
            let active_vms = active_iter.count() as u32;
            let res = validation::validate_resource_allocation(
                &host,
                &settings,
                running_ram,
                running_vcpus,
                active_vms,
                args["vcpus"].as_u64().unwrap_or(1) as u32,
                args["ramMb"].as_u64().unwrap_or(2048),
                args["diskGb"].as_u64().unwrap_or(25),
            );
            ToolExecutionOutput {
                summary: if res.allowed {
                    format!("Allocation allowed ({} warning(s))", res.warnings.len())
                } else {
                    format!("Allocation blocked: {}", res.errors.join("; "))
                },
                data: serde_json::to_value(&res).unwrap(),
                refresh_targets: vec![],
                navigate_hint: None,
                vault_request: None,
            }
        }
        "create_droplet" => {
            let req = CreateDropletRequest {
                name: args["name"].as_str().unwrap_or("cloudlab-vm").to_string(),
                region: args["region"].as_str().unwrap_or("nyc1").to_string(),
                os_image_id: args["osImageId"].as_str().unwrap_or("ubuntu-24.04").to_string(),
                plan_id: args["planId"].as_str().unwrap_or("starter").to_string(),
                vcpus: args["vcpus"].as_u64().unwrap_or(2) as u32,
                ram_mb: args["ramMb"].as_u64().unwrap_or(2048),
                disk_gb: args["diskGb"].as_u64().unwrap_or(25),
                ssh_user: args["sshUser"].as_str().unwrap_or("ubuntu").to_string(),
                ssh_key_id: None,
                generate_new_key: true,
                imported_public_key: None,
                imported_key_name: None,
                password: None,
                ssh_port: None,
                http_port: None,
                https_port: None,
                custom_ports: Vec::new(),
                host_only_enabled: false,
                internal_network: None,
                preinstall_docker: args["preinstallDocker"].as_bool().unwrap_or(false),
            };
            let d = provisioner::start_create_droplet(
                ctx.app.clone(),
                db.clone(),
                ctx.provisioner.clone(),
                req,
            )
            .await?;
            ToolExecutionOutput {
                summary: format!(
                    "Started provisioning '{}' (SSH :{}, HTTP :{}, HTTPS :{})",
                    d.name, d.ssh_port, d.http_port, d.https_port
                ),
                data: serde_json::to_value(&d).unwrap(),
                refresh_targets: vec!["droplets".into(), "activities".into()],
                navigate_hint: Some(format!("/droplets/{}", d.id)),
                vault_request: None,
            }
        }
        "control_droplet" => {
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
            let act = args["action"].as_str().unwrap_or("");
            let settings = db.get_settings()?;
            let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;
            match act {
                "start" => {
                    db.update_droplet_status(&droplet.id, &DropletStatus::Booting, Some("Booting Ubuntu VM..."))?;
                    if let Err(err) = vbox.start_vm_headless(&droplet.vbox_name).await {
                        let fallback = match vbox.get_vm_runtime_state(&droplet.vbox_name).await {
                            Ok(st) if st == "running" => DropletStatus::Running,
                            _ => DropletStatus::Stopped,
                        };
                        let _ = db.update_droplet_status(
                            &droplet.id,
                            &fallback,
                            Some(&format!("Failed to start VM: {}", err)),
                        );
                        return Err(err);
                    }
                    // Quick SSH readiness check (up to 45s)
                    let mut ready = false;
                    for _ in 0..20 {
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        if let Some(ref kid) = droplet.ssh_key_id {
                            if let Ok(kp) = keys::load_private_key_for_droplet(db, kid) {
                                if let Ok(r) = ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, kp, "true", 6).await {
                                    if r.exit_code == 0 {
                                        ready = true;
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    let final_st = if ready {
                        DropletStatus::Running
                    } else if matches!(vbox.get_vm_runtime_state(&droplet.vbox_name).await.as_deref(), Ok("running")) {
                        DropletStatus::Running
                    } else {
                        DropletStatus::Stopped
                    };
                    db.update_droplet_status(
                        &droplet.id,
                        &final_st,
                        Some(if ready {
                            "Ubuntu Server is online."
                        } else if final_st == DropletStatus::Running {
                            "VM booted (SSH still warming up)."
                        } else {
                            "VM did not stay running after boot."
                        }),
                    )?;
                    let updated = db.get_droplet(&droplet.id)?;
                    ToolExecutionOutput {
                        summary: format!("Started Droplet '{}' (status: {})", updated.name, updated.status.as_str()),
                        data: serde_json::to_value(&updated).unwrap(),
                        refresh_targets: vec!["droplets".into(), "activities".into()],
                        navigate_hint: Some(format!("/droplets/{}", droplet.id)),
                        vault_request: None,
                    }
                }
                "stop" => {
                    let force = args["force"].as_bool().unwrap_or(false);
                    if force {
                        vbox.poweroff_vm(&droplet.vbox_name).await?;
                    } else {
                        let _ = vbox.stop_vm_acpi(&droplet.vbox_name).await;
                        for _ in 0..8 {
                            tokio::time::sleep(Duration::from_secs(2)).await;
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
                    db.update_droplet_status(&droplet.id, &DropletStatus::Stopped, Some("VM powered off."))?;
                    ToolExecutionOutput {
                        summary: format!("Stopped Droplet '{}'", droplet.name),
                        data: serde_json::to_value(db.get_droplet(&droplet.id)?).unwrap(),
                        refresh_targets: vec!["droplets".into(), "activities".into()],
                        navigate_hint: Some("/droplets".into()),
                        vault_request: None,
                    }
                }
                "reboot" => {
                    db.update_droplet_status(&droplet.id, &DropletStatus::Rebooting, Some("Rebooting Ubuntu..."))?;
                    vbox.reboot_vm(&droplet.vbox_name).await?;
                    ToolExecutionOutput {
                        summary: format!("Sent reboot signal to '{}'", droplet.name),
                        data: serde_json::to_value(db.get_droplet(&droplet.id)?).unwrap(),
                        refresh_targets: vec!["droplets".into(), "activities".into()],
                        navigate_hint: Some(format!("/droplets/{}", droplet.id)),
                        vault_request: None,
                    }
                }
                "resize" => {
                    if droplet.status != DropletStatus::Stopped {
                        return Err(CloudLabError::Validation(
                            "Stop the Droplet before resizing CPU and RAM in VirtualBox.".into(),
                        ));
                    }
                    let vcpus = args["vcpus"].as_u64().unwrap_or(droplet.vcpus as u64) as u32;
                    let ram_mb = args["ramMb"].as_u64().unwrap_or(droplet.ram_mb);
                    let plan_id = args["planId"].as_str().unwrap_or("custom");
                    let host = system::detect_host_system_info(&settings.vm_storage_dir);
                    let check = validation::validate_resource_allocation(&host, &settings, 0, 0, 0, vcpus, ram_mb, droplet.disk_gb);
                    if !check.allowed {
                        return Err(CloudLabError::ResourceLimit(check.errors.join(" ")));
                    }
                    vbox.update_vm_compute(&droplet.vbox_name, vcpus, ram_mb).await?;
                    let cost = ((vcpus as f64 * 3.0) + ((ram_mb as f64 / 1024.0) * 3.0) + (droplet.disk_gb as f64 * 0.05)).max(4.0);
                    db.update_droplet_resources(&droplet.id, vcpus, ram_mb, droplet.disk_gb, plan_id, cost)?;
                    ToolExecutionOutput {
                        summary: format!("Resized '{}' to {} vCPU / {} MB RAM", droplet.name, vcpus, ram_mb),
                        data: serde_json::to_value(db.get_droplet(&droplet.id)?).unwrap(),
                        refresh_targets: vec!["droplets".into(), "activities".into()],
                        navigate_hint: Some(format!("/droplets/{}", droplet.id)),
                        vault_request: None,
                    }
                }
                "delete" => {
                    db.update_droplet_status(&droplet.id, &DropletStatus::Destroying, Some("Destroying VM..."))?;
                    if let Ok(tuns) = db.list_cloudflare_tunnels() {
                        for t in tuns.into_iter().filter(|t| t.droplet_id == droplet.id) {
                            cloudflare::cleanup_remote_tunnel(db, &t).await;
                        }
                    }
                    let _ = db.delete_tunnels_and_domains_for_droplet(&droplet.id);
                    let _ = vbox.delete_vm_and_files(&droplet.vbox_name).await;
                    let vm_dir = PathBuf::from(&settings.vm_storage_dir).join(&droplet.vbox_name);
                    if vm_dir.exists() {
                        let _ = std::fs::remove_dir_all(&vm_dir);
                    }
                    db.delete_droplet(&droplet.id)?;
                    ToolExecutionOutput {
                        summary: format!("Destroyed Droplet '{}' and cleaned up tunnels & disk files", droplet.name),
                        data: json!({ "deleted": droplet.name }),
                        refresh_targets: vec!["droplets".into(), "domains".into(), "activities".into()],
                        navigate_hint: Some("/droplets".into()),
                        vault_request: None,
                    }
                }
                other => return Err(CloudLabError::Validation(format!("Unknown droplet action '{}'", other))),
            }
        }
        "get_droplet_metrics" => {
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
            let sample = ctx.monitor.collect_droplet_sample(db, &droplet).await;
            ToolExecutionOutput {
                summary: if sample.available {
                    format!(
                        "{}: CPU {:.1}%, RAM {}/{} MB",
                        droplet.name,
                        sample.cpu_percent.unwrap_or(0.0),
                        sample.mem_used_mb.unwrap_or(0),
                        sample.mem_total_mb.unwrap_or(0)
                    )
                } else {
                    format!("{}: metrics unavailable ({})", droplet.name, sample.reason.as_deref().unwrap_or("VM offline"))
                },
                data: serde_json::to_value(&sample).unwrap(),
                refresh_targets: vec![],
                navigate_hint: Some(format!("/droplets/{}", droplet.id)),
                vault_request: None,
            }
        }
        "harden_and_prep_vm" => {
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
            let act = args["action"].as_str().unwrap_or("do_preflight");
            match act {
                "do_preflight" => {
                    let pid = args["projectId"]
                        .as_str()
                        .and_then(|q| resolve_project(db, q).ok())
                        .map(|p| p.id);
                    let res = fullstack_deploy::run_do_preflight_check(db, &droplet.id, pid.as_deref()).await?;
                    ToolExecutionOutput {
                        summary: format!(
                            "DigitalOcean Pre-Flight on '{}': {}",
                            droplet.name,
                            if res.ready_for_digitalocean { "READY" } else { "Needs attention" }
                        ),
                        data: serde_json::to_value(&res).unwrap(),
                        refresh_targets: vec![],
                        navigate_hint: Some(format!("/droplets/{}", droplet.id)),
                        vault_request: None,
                    }
                }
                "harden_vm" => {
                    let msg = fullstack_deploy::apply_vm_security_hardening(db, &droplet.id).await?;
                    ToolExecutionOutput {
                        summary: format!("Hardened '{}': {}", droplet.name, msg),
                        data: json!({ "droplet": droplet.name, "message": msg }),
                        refresh_targets: vec!["activities".into()],
                        navigate_hint: Some("/firewalls".into()),
                        vault_request: None,
                    }
                }
                "provision_swap" => {
                    let gb = args["swapGb"].as_u64().unwrap_or(2).clamp(1, 16) as u32;
                    let msg = fullstack_deploy::provision_swapfile(db, &droplet.id, gb).await?;
                    ToolExecutionOutput {
                        summary: format!("Provisioned {} GB swapfile on '{}'", gb, droplet.name),
                        data: json!({ "droplet": droplet.name, "message": msg }),
                        refresh_targets: vec!["activities".into()],
                        navigate_hint: Some(format!("/droplets/{}", droplet.id)),
                        vault_request: None,
                    }
                }
                "test_reboot_recovery" => {
                    let res = fullstack_deploy::test_reboot_recovery(db, &droplet.id).await?;
                    ToolExecutionOutput {
                        summary: format!("Reboot recovery check completed on '{}'", droplet.name),
                        data: serde_json::to_value(&res).unwrap(),
                        refresh_targets: vec!["droplets".into(), "activities".into()],
                        navigate_hint: Some(format!("/droplets/{}", droplet.id)),
                        vault_request: None,
                    }
                }
                other => return Err(CloudLabError::Validation(format!("Unknown prep action '{}'", other))),
            }
        }
        "manage_port_forwards" => {
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
            let act = args["action"].as_str().unwrap_or("list");
            match act {
                "list" => ToolExecutionOutput {
                    summary: format!("{} NAT port forward(s) on '{}'", droplet.port_forwards.len(), droplet.name),
                    data: serde_json::to_value(&droplet.port_forwards).unwrap(),
                    refresh_targets: vec![],
                    navigate_hint: Some("/networking".into()),
                    vault_request: None,
                },
                "add" => {
                    let clean_name = validation::validate_safe_label(
                        args["name"].as_str().unwrap_or("app-port"),
                        "Rule name",
                    )?
                    .replace(' ', "-")
                    .to_lowercase();
                    let hp = args["hostPort"].as_u64().unwrap_or(8000) as u16;
                    let gp = args["guestPort"].as_u64().unwrap_or(8000) as u16;
                    validation::validate_port(hp, false)?;
                    validation::validate_port(gp, true)?;
                    let used = db.list_used_host_ports()?;
                    if used.contains(&hp) || !system::is_localhost_port_available(hp) {
                        return Err(CloudLabError::PortConflict(format!("Host port {} is already in use.", hp)));
                    }
                    let settings = db.get_settings()?;
                    let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;
                    let pf = PortForward {
                        id: Uuid::new_v4().to_string(),
                        droplet_id: droplet.id.clone(),
                        name: clean_name,
                        protocol: if args["protocol"].as_str().unwrap_or("tcp").eq_ignore_ascii_case("udp") { "udp".into() } else { "tcp".into() },
                        host_ip: "127.0.0.1".into(),
                        host_port: hp,
                        guest_port: gp,
                    };
                    vbox.add_port_forward(&droplet.vbox_name, droplet.status == DropletStatus::Running, &pf).await?;
                    db.add_port_forward(&pf)?;
                    ToolExecutionOutput {
                        summary: format!("Forwarded localhost:{} -> {}:{}", hp, droplet.name, gp),
                        data: serde_json::to_value(&pf).unwrap(),
                        refresh_targets: vec!["droplets".into(), "activities".into()],
                        navigate_hint: Some("/networking".into()),
                        vault_request: None,
                    }
                }
                "remove" => {
                    let rule_name = args["name"].as_str().unwrap_or_default();
                    let settings = db.get_settings()?;
                    let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;
                    vbox.remove_port_forward(&droplet.vbox_name, droplet.status == DropletStatus::Running, rule_name).await?;
                    db.remove_port_forward(&droplet.id, rule_name)?;
                    ToolExecutionOutput {
                        summary: format!("Removed port forward '{}' from '{}'", rule_name, droplet.name),
                        data: json!({ "removed": rule_name }),
                        refresh_targets: vec!["droplets".into(), "activities".into()],
                        navigate_hint: Some("/networking".into()),
                        vault_request: None,
                    }
                }
                other => return Err(CloudLabError::Validation(format!("Unknown port forward action '{}'", other))),
            }
        }
        "manage_ufw_firewall" => {
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
            if droplet.status != DropletStatus::Running {
                return Err(CloudLabError::Validation("Droplet must be running to inspect or modify UFW.".into()));
            }
            let act = args["action"].as_str().unwrap_or("status");
            let key_id = droplet.ssh_key_id.as_deref().ok_or_else(|| {
                CloudLabError::Validation("Droplet requires a managed SSH key.".into())
            })?;
            let kp = keys::load_private_key_for_droplet(db, key_id)?;
            if act != "status" {
                let target = args["target"].as_str().unwrap_or("");
                let clean_target = validation::validate_ufw_target(act, target)?;
                let cmd = match act {
                    "allow" => format!("sudo ufw allow {}", clean_target),
                    "deny" => format!("sudo ufw deny {}", clean_target),
                    "delete" => format!("sudo ufw --force delete {}", clean_target),
                    "enable" => "sudo ufw allow 22/tcp && sudo ufw --force enable".to_string(),
                    "disable" => "sudo ufw disable".to_string(),
                    _ => return Err(CloudLabError::Validation("Unsupported UFW action.".into())),
                };
                ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, kp.clone(), &cmd, 15).await?;
            }
            let out = ssh::exec_remote(
                &droplet.ssh_host,
                droplet.ssh_port,
                &droplet.ssh_user,
                kp,
                "sudo ufw status numbered 2>&1 || true",
                15,
            )
            .await?;
            let active = out.stdout.contains("Status: active");
            ToolExecutionOutput {
                summary: format!("UFW on '{}': {}", droplet.name, if active { "active" } else { "inactive" }),
                data: json!({ "droplet": droplet.name, "active": active, "output": out.stdout }),
                refresh_targets: if act == "status" { vec![] } else { vec!["firewalls".into(), "activities".into()] },
                navigate_hint: Some("/firewalls".into()),
                vault_request: None,
            }
        }
        "manage_cloud_firewall" => {
            let act = args["action"].as_str().unwrap_or("list");
            match act {
                "list" => {
                    let rules = db.list_cloud_firewall_rules()?;
                    ToolExecutionOutput {
                        summary: format!("Found {} simulated cloud firewall rule(s)", rules.len()),
                        data: serde_json::to_value(&rules).unwrap(),
                        refresh_targets: vec![],
                        navigate_hint: Some("/firewalls".into()),
                        vault_request: None,
                    }
                }
                "add" => {
                    let clean_name = validation::validate_safe_label(
                        args["name"].as_str().unwrap_or("Cloud Rule"),
                        "Rule name",
                    )?;
                    let did = args["dropletId"].as_str().and_then(|q| resolve_droplet(db, q).ok()).map(|d| d.id);
                    let rule = CloudFirewallRule {
                        id: Uuid::new_v4().to_string(),
                        droplet_id: did,
                        name: clean_name,
                        direction: args["direction"].as_str().unwrap_or("inbound").into(),
                        protocol: args["protocol"].as_str().unwrap_or("tcp").into(),
                        port_range: args["portRange"].as_str().unwrap_or("80").into(),
                        source_cidr: args["sourceCidr"].as_str().unwrap_or("0.0.0.0/0").into(),
                        action: args["ruleAction"].as_str().unwrap_or("allow").into(),
                        applied_to_ufw: false,
                        created_at: Utc::now().to_rfc3339(),
                    };
                    db.insert_cloud_firewall_rule(&rule)?;
                    ToolExecutionOutput {
                        summary: format!("Added simulated cloud firewall rule '{}'", rule.name),
                        data: serde_json::to_value(&rule).unwrap(),
                        refresh_targets: vec!["firewalls".into()],
                        navigate_hint: Some("/firewalls".into()),
                        vault_request: None,
                    }
                }
                "delete" => {
                    let rid = args["ruleId"].as_str().unwrap_or_default();
                    db.delete_cloud_firewall_rule(rid)?;
                    ToolExecutionOutput {
                        summary: format!("Deleted cloud firewall rule '{}'", rid),
                        data: json!({ "deleted": rid }),
                        refresh_targets: vec!["firewalls".into()],
                        navigate_hint: Some("/firewalls".into()),
                        vault_request: None,
                    }
                }
                "apply_to_ufw" => {
                    let rid = args["ruleId"].as_str().unwrap_or_default();
                    let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
                    let rule = db
                        .list_cloud_firewall_rules()?
                        .into_iter()
                        .find(|r| r.id == rid || r.name.eq_ignore_ascii_case(rid))
                        .ok_or_else(|| CloudLabError::NotFound("Cloud firewall rule not found.".into()))?;
                    let target = format!("{}/{}", rule.port_range, rule.protocol.to_lowercase());
                    let clean_target = validation::validate_ufw_target(&rule.action.to_lowercase(), &target)?;
                    let kp = keys::load_private_key_for_droplet(db, droplet.ssh_key_id.as_deref().unwrap_or_default())?;
                    let cmd = if rule.action.eq_ignore_ascii_case("deny") {
                        format!("sudo ufw deny {}", clean_target)
                    } else {
                        format!("sudo ufw allow {}", clean_target)
                    };
                    ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, kp, &cmd, 15).await?;
                    db.mark_firewall_rule_applied(&rule.id)?;
                    ToolExecutionOutput {
                        summary: format!("Synced cloud rule '{}' ({}) to Ubuntu UFW on '{}'", rule.name, target, droplet.name),
                        data: json!({ "applied": true, "rule": rule.name, "droplet": droplet.name }),
                        refresh_targets: vec!["firewalls".into(), "activities".into()],
                        navigate_hint: Some("/firewalls".into()),
                        vault_request: None,
                    }
                }
                other => return Err(CloudLabError::Validation(format!("Unknown cloud firewall action '{}'", other))),
            }
        }
        "manage_snapshots" => {
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
            let act = args["action"].as_str().unwrap_or("list");
            let settings = db.get_settings()?;
            let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;
            match act {
                "list" => {
                    let snaps = vbox.list_snapshots(&droplet.id, &droplet.vbox_name).await.unwrap_or_else(|_| db.list_snapshots(Some(&droplet.id)).unwrap_or_default());
                    let _ = db.replace_snapshots(&droplet.id, &snaps);
                    ToolExecutionOutput {
                        summary: format!("Found {} snapshot(s) on '{}'", snaps.len(), droplet.name),
                        data: serde_json::to_value(&snaps).unwrap(),
                        refresh_targets: vec![],
                        navigate_hint: Some("/snapshots".into()),
                        vault_request: None,
                    }
                }
                "create" => {
                    let sname = validation::validate_safe_label(args["name"].as_str().unwrap_or("ai-snapshot"), "Snapshot name")?;
                    let desc = args["description"].as_str().unwrap_or("");
                    vbox.create_snapshot(&droplet.vbox_name, &sname, desc).await?;
                    let snaps = vbox.list_snapshots(&droplet.id, &droplet.vbox_name).await?;
                    db.replace_snapshots(&droplet.id, &snaps)?;
                    ToolExecutionOutput {
                        summary: format!("Created VirtualBox snapshot '{}' on '{}'", sname, droplet.name),
                        data: serde_json::to_value(&snaps).unwrap(),
                        refresh_targets: vec!["snapshots".into(), "activities".into()],
                        navigate_hint: Some("/snapshots".into()),
                        vault_request: None,
                    }
                }
                "restore" => {
                    let q = args["snapshotUuid"].as_str().or(args["name"].as_str()).unwrap_or_default();
                    let snaps = vbox.list_snapshots(&droplet.id, &droplet.vbox_name).await?;
                    let uuid = snaps
                        .iter()
                        .find(|s| s.vbox_snapshot_uuid == q || s.id == q || s.name.eq_ignore_ascii_case(q))
                        .map(|s| s.vbox_snapshot_uuid.clone())
                        .unwrap_or_else(|| q.to_string());
                    vbox.restore_snapshot(&droplet.vbox_name, &uuid).await?;
                    db.update_droplet_status(&droplet.id, &DropletStatus::Stopped, Some("Snapshot restored."))?;
                    ToolExecutionOutput {
                        summary: format!("Restored snapshot '{}' on '{}' (VM stopped)", q, droplet.name),
                        data: json!({ "restored": uuid, "droplet": droplet.name }),
                        refresh_targets: vec!["snapshots".into(), "droplets".into(), "activities".into()],
                        navigate_hint: Some("/snapshots".into()),
                        vault_request: None,
                    }
                }
                "delete" => {
                    let q = args["snapshotUuid"].as_str().or(args["name"].as_str()).unwrap_or_default();
                    let snaps = vbox.list_snapshots(&droplet.id, &droplet.vbox_name).await?;
                    let uuid = snaps
                        .iter()
                        .find(|s| s.vbox_snapshot_uuid == q || s.id == q || s.name.eq_ignore_ascii_case(q))
                        .map(|s| s.vbox_snapshot_uuid.clone())
                        .unwrap_or_else(|| q.to_string());
                    vbox.delete_snapshot(&droplet.vbox_name, &uuid).await?;
                    let updated = vbox.list_snapshots(&droplet.id, &droplet.vbox_name).await?;
                    db.replace_snapshots(&droplet.id, &updated)?;
                    ToolExecutionOutput {
                        summary: format!("Deleted snapshot '{}' from '{}'", q, droplet.name),
                        data: serde_json::to_value(&updated).unwrap(),
                        refresh_targets: vec!["snapshots".into(), "activities".into()],
                        navigate_hint: Some("/snapshots".into()),
                        vault_request: None,
                    }
                }
                other => return Err(CloudLabError::Validation(format!("Unknown snapshot action '{}'", other))),
            }
        }
        "manage_volumes" => {
            let act = args["action"].as_str().unwrap_or("list");
            match act {
                "list" => {
                    let vols = db.list_volumes()?;
                    ToolExecutionOutput {
                        summary: format!("Found {} VDI volume(s)", vols.len()),
                        data: serde_json::to_value(&vols).unwrap(),
                        refresh_targets: vec![],
                        navigate_hint: Some("/volumes".into()),
                        vault_request: None,
                    }
                }
                "create" => {
                    let clean_name = validation::validate_safe_label(args["name"].as_str().unwrap_or("data-vol"), "Volume name")?;
                    let size_gb = args["sizeGb"].as_u64().unwrap_or(10).clamp(1, 200);
                    let settings = db.get_settings()?;
                    let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;
                    let vol_dir = validation::validate_directory_path(&settings.vm_storage_dir)?.join("volumes");
                    std::fs::create_dir_all(&vol_dir)?;
                    let file_path = vol_dir.join(format!("{}.vdi", clean_name.to_lowercase().replace(' ', "-")));
                    vbox.create_extra_vdi(&file_path, size_gb).await?;
                    let did = args["dropletId"].as_str().and_then(|q| resolve_droplet(db, q).ok()).map(|d| d.id);
                    if let Some(ref d_id) = did {
                        let d = db.get_droplet(d_id)?;
                        if d.status == DropletStatus::Stopped {
                            let _ = vbox.attach_extra_vdi(&d.vbox_name, 2, &file_path).await;
                        }
                    }
                    let vol = VolumeRecord {
                        id: Uuid::new_v4().to_string(),
                        name: clean_name,
                        droplet_id: did,
                        size_gb,
                        file_path: file_path.to_string_lossy().to_string(),
                        filesystem: "ext4".into(),
                        mount_path: Some("/mnt/volume".into()),
                        real_vdi: true,
                        created_at: Utc::now().to_rfc3339(),
                    };
                    db.insert_volume(&vol)?;
                    ToolExecutionOutput {
                        summary: format!("Created {} GB VDI volume '{}'", size_gb, vol.name),
                        data: serde_json::to_value(&vol).unwrap(),
                        refresh_targets: vec!["volumes".into(), "activities".into()],
                        navigate_hint: Some("/volumes".into()),
                        vault_request: None,
                    }
                }
                "delete" => {
                    let q = args["volumeId"].as_str().or(args["name"].as_str()).unwrap_or_default();
                    let vol = db
                        .list_volumes()?
                        .into_iter()
                        .find(|v| v.id == q || v.name.eq_ignore_ascii_case(q))
                        .ok_or_else(|| CloudLabError::NotFound(format!("Volume '{}' not found.", q)))?;
                    if let Some(path) = db.delete_volume(&vol.id)? {
                        let _ = std::fs::remove_file(path);
                    }
                    ToolExecutionOutput {
                        summary: format!("Deleted VDI volume '{}'", vol.name),
                        data: json!({ "deleted": vol.name }),
                        refresh_targets: vec!["volumes".into(), "activities".into()],
                        navigate_hint: Some("/volumes".into()),
                        vault_request: None,
                    }
                }
                other => return Err(CloudLabError::Validation(format!("Unknown volume action '{}'", other))),
            }
        }
        "manage_ssh_keys" => {
            let act = args["action"].as_str().unwrap_or("list");
            match act {
                "list" => {
                    let ks = db.list_ssh_keys()?;
                    ToolExecutionOutput {
                        summary: format!("Found {} SSH public key(s)", ks.len()),
                        data: serde_json::to_value(&ks).unwrap(),
                        refresh_targets: vec![],
                        navigate_hint: Some("/settings".into()),
                        vault_request: None,
                    }
                }
                "generate" => {
                    let name = args["name"].as_str().unwrap_or("cloudlab-key");
                    let rec = keys::generate_managed_ssh_key(db, name)?;
                    ToolExecutionOutput {
                        summary: format!("Generated Ed25519 SSH key '{}' ({})", rec.name, rec.fingerprint),
                        data: serde_json::to_value(&rec).unwrap(),
                        refresh_targets: vec!["sshKeys".into(), "activities".into()],
                        navigate_hint: Some("/settings".into()),
                        vault_request: None,
                    }
                }
                "import" => {
                    let name = args["name"].as_str().unwrap_or("imported-key");
                    let pk = args["publicKey"].as_str().unwrap_or_default();
                    let rec = keys::import_public_ssh_key(db, name, pk)?;
                    ToolExecutionOutput {
                        summary: format!("Imported SSH public key '{}'", rec.name),
                        data: serde_json::to_value(&rec).unwrap(),
                        refresh_targets: vec!["sshKeys".into()],
                        navigate_hint: Some("/settings".into()),
                        vault_request: None,
                    }
                }
                "delete" => {
                    let q = args["keyId"].as_str().or(args["name"].as_str()).unwrap_or_default();
                    let key = db
                        .list_ssh_keys()?
                        .into_iter()
                        .find(|k| k.id == q || k.name.eq_ignore_ascii_case(q))
                        .ok_or_else(|| CloudLabError::NotFound(format!("SSH key '{}' not found.", q)))?;
                    if let Some(p) = db.delete_ssh_key(&key.id)? {
                        let _ = std::fs::remove_file(p);
                    }
                    ToolExecutionOutput {
                        summary: format!("Deleted SSH key '{}'", key.name),
                        data: json!({ "deleted": key.name }),
                        refresh_targets: vec!["sshKeys".into()],
                        navigate_hint: Some("/settings".into()),
                        vault_request: None,
                    }
                }
                other => return Err(CloudLabError::Validation(format!("Unknown SSH key action '{}'", other))),
            }
        }
        "list_projects" => {
            let projs = db.list_projects()?;
            let include_deps = args["includeDeployments"].as_bool().unwrap_or(true);
            let proj_deps = if include_deps { db.list_project_deployments(None)? } else { vec![] };
            let git_deps = if include_deps { db.list_deployments(None)? } else { vec![] };
            ToolExecutionOutput {
                summary: format!("{} project(s), {} project deployment(s)", projs.len(), proj_deps.len()),
                data: json!({
                    "projects": projs,
                    "projectDeployments": proj_deps,
                    "gitDeployments": git_deps
                }),
                refresh_targets: vec![],
                navigate_hint: Some("/projects".into()),
                vault_request: None,
            }
        }
        "preview_local_project" => {
            let stype = args["sourceType"].as_str().unwrap_or("folder");
            let spath = args["sourcePath"].as_str().unwrap_or_default();
            let ex = projects::default_exclusions();
            let pv = if stype == "zip" {
                projects::preview_zip_archive(spath, &ex, 500)?
            } else {
                projects::preview_folder(spath, &ex)?
            };
            ToolExecutionOutput {
                summary: format!(
                    "Detected {} service(s) across {} files (Compose: {})",
                    pv.detected_services.len(),
                    pv.total_files,
                    pv.has_docker_compose
                ),
                data: serde_json::to_value(&pv).unwrap(),
                refresh_targets: vec![],
                navigate_hint: Some("/projects".into()),
                vault_request: None,
            }
        }
        "manage_project" => {
            let act = args["action"].as_str().unwrap_or("");
            match act {
                "import" => {
                    let rec = import_project_record(db, args)?;
                    ToolExecutionOutput {
                        summary: format!("Imported project '{}' ({} service(s))", rec.name, rec.services.len()),
                        data: serde_json::to_value(&rec).unwrap(),
                        refresh_targets: vec!["projects".into(), "activities".into()],
                        navigate_hint: Some(format!("/projects/{}", rec.id)),
                        vault_request: None,
                    }
                }
                "configure" => {
                    let mut proj = resolve_project(db, args["projectId"].as_str().unwrap_or_default())?;
                    if let Some(cf) = args["composeFile"].as_str() {
                        proj.compose_file = validation::validate_compose_filename(cf)?;
                    }
                    if let Some(ef) = args["envFileName"].as_str() {
                        proj.env_file_name = validation::validate_env_filename(ef)?;
                    }
                    if let Some(pm) = args["proxyMode"].as_str() {
                        proj.proxy_mode = if pm == "app_managed" { "app_managed".into() } else { "cloudlab_nginx".into() };
                    }
                    if let Some(td) = args["targetDropletId"].as_str() {
                        proj.target_droplet_id = Some(resolve_droplet(db, td)?.id);
                    }
                    if let Some(bt) = args["buildTimeoutSecs"].as_u64() {
                        proj.build_timeout_secs = bt.clamp(120, 3600);
                    }
                    proj.updated_at = Utc::now().to_rfc3339();
                    db.upsert_project(&proj)?;
                    let updated = db.get_project(&proj.id)?;
                    ToolExecutionOutput {
                        summary: format!("Updated configuration for project '{}'", updated.name),
                        data: serde_json::to_value(&updated).unwrap(),
                        refresh_targets: vec!["projects".into()],
                        navigate_hint: Some(format!("/projects/{}", updated.id)),
                        vault_request: None,
                    }
                }
                "prebuild_doctor" => {
                    let proj = resolve_project(db, args["projectId"].as_str().unwrap_or_default())?;
                    let doc = fullstack_deploy::run_prebuild_doctor(db, &proj.id)?;
                    ToolExecutionOutput {
                        summary: format!("Completed Pre-Build Doctor on '{}'", proj.name),
                        data: doc,
                        refresh_targets: vec![],
                        navigate_hint: Some(format!("/projects/{}", proj.id)),
                        vault_request: None,
                    }
                }
                "export_do_script" => {
                    let proj = resolve_project(db, args["projectId"].as_str().unwrap_or_default())?;
                    let script = fullstack_deploy::generate_do_export_script(db, &proj.id)?;
                    ToolExecutionOutput {
                        summary: format!("Generated DigitalOcean bootstrap script for '{}'", proj.name),
                        data: json!({ "project": proj.name, "script": script }),
                        refresh_targets: vec![],
                        navigate_hint: Some(format!("/projects/{}", proj.id)),
                        vault_request: None,
                    }
                }
                "delete" => {
                    let proj = resolve_project(db, args["projectId"].as_str().unwrap_or_default())?;
                    let _ = db.delete_secret(&format!("git_token_{}", proj.id));
                    db.delete_project(&proj.id)?;
                    ToolExecutionOutput {
                        summary: format!("Deleted project '{}'", proj.name),
                        data: json!({ "deleted": proj.name }),
                        refresh_targets: vec!["projects".into(), "activities".into()],
                        navigate_hint: Some("/projects".into()),
                        vault_request: None,
                    }
                }
                other => return Err(CloudLabError::Validation(format!("Unknown project action '{}'", other))),
            }
        }
        "manage_project_env" => {
            let proj = resolve_project(db, args["projectId"].as_str().unwrap_or_default())?;
            let act = args["action"].as_str().unwrap_or("list_keys");
            let env = args["environment"].as_str().unwrap_or("production");
            match act {
                "list_keys" => {
                    // Return ONLY key metadata — NEVER reveal secret values to the LLM!
                    let vars = db.list_project_env_vars_masked(&proj.id, Some(env))?;
                    let summary_rows: Vec<Value> = vars
                        .iter()
                        .map(|v| {
                            json!({
                                "key": v.key,
                                "environment": v.environment,
                                "isSecret": v.is_secret,
                                "hasValue": !v.value.is_empty(),
                                "value": if v.is_secret { "[ENCRYPTED_IN_VAULT]" } else { v.value.as_str() }
                            })
                        })
                        .collect();
                    ToolExecutionOutput {
                        summary: format!("{} env var(s) configured for '{}' ({})", summary_rows.len(), proj.name, env),
                        data: json!({ "project": proj.name, "environment": env, "vars": summary_rows }),
                        refresh_targets: vec![],
                        navigate_hint: Some(format!("/projects/{}", proj.id)),
                        vault_request: None,
                    }
                }
                "load_env_file" => {
                    let fp = args["filePath"].as_str().unwrap_or_default();
                    let safe_path = validation::validate_env_file_inside_project(&proj.source_path, fp)?;
                    let content = std::fs::read_to_string(&safe_path)?;
                    let mut vars = Vec::new();
                    let mut keys_only = Vec::new();
                    for line in content.lines() {
                        let t = line.trim();
                        if t.is_empty() || t.starts_with('#') {
                            continue;
                        }
                        if let Some((k, v)) = t.split_once('=') {
                            let key = k.trim().to_string();
                            if !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                                keys_only.push(key.clone());
                                vars.push(ProjectEnvVar {
                                    id: Uuid::new_v4().to_string(),
                                    project_id: proj.id.clone(),
                                    service_name: None,
                                    environment: env.to_string(),
                                    key,
                                    value: v.trim().to_string(),
                                    description: String::new(),
                                    required: true,
                                    is_secret: true,
                                });
                            }
                        }
                    }
                    db.replace_project_env_vars(&proj.id, env, &vars)?;
                    ToolExecutionOutput {
                        summary: format!("Encrypted {} variable(s) from env file into DPAPI vault for '{}'", keys_only.len(), proj.name),
                        data: json!({ "loadedCount": keys_only.len(), "environment": env, "keys": keys_only }),
                        refresh_targets: vec!["projects".into()],
                        navigate_hint: Some(format!("/projects/{}", proj.id)),
                        vault_request: None,
                    }
                }
                "set_var" => {
                    let key = args["key"].as_str().unwrap_or_default().trim();
                    if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                        return Err(CloudLabError::Validation("Invalid env variable key name.".into()));
                    }
                    if crypto::looks_like_secret_key_name(key) {
                        return Err(CloudLabError::Validation(format!(
                            "Refusing to set secret key '{}' through LLM chat. Use `load_env_file` or open the project's Environment Vault in CloudLab UI so secrets never enter the AI conversation.",
                            key
                        )));
                    }
                    let val = args["value"].as_str().unwrap_or_default();
                    db.upsert_project_env_var(&proj.id, env, key, val, false)?;
                    ToolExecutionOutput {
                        summary: format!("Set non-secret config {} on '{}' ({})", key, proj.name, env),
                        data: json!({ "project": proj.name, "environment": env, "key": key, "saved": true }),
                        refresh_targets: vec!["projects".into()],
                        navigate_hint: Some(format!("/projects/{}", proj.id)),
                        vault_request: None,
                    }
                }
                other => return Err(CloudLabError::Validation(format!("Unknown env action '{}'", other))),
            }
        }
        "deploy_or_stage_project" => {
            let act = args["action"].as_str().unwrap_or("deploy");
            match act {
                "deploy" => {
                    let proj = resolve_project(db, args["projectId"].as_str().unwrap_or_default())?;
                    let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
                    let env = args["environment"].as_str().unwrap_or("production").to_string();
                    let dep = fullstack_deploy::start_project_deployment(
                        ctx.app.clone(),
                        db.clone(),
                        ctx.deployer.clone(),
                        proj.id.clone(),
                        droplet.id.clone(),
                        env,
                    )
                    .await?;
                    ToolExecutionOutput {
                        summary: format!("Started deploying '{}' to '{}' (stage: {})", proj.name, droplet.name, dep.stage),
                        data: serde_json::to_value(&dep).unwrap(),
                        refresh_targets: vec!["projects".into(), "deployments".into(), "activities".into()],
                        navigate_hint: Some(format!("/projects/{}", proj.id)),
                        vault_request: None,
                    }
                }
                "deploy_git_quick" => {
                    let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
                    let app = ctx.app.clone().ok_or_else(|| CloudLabError::Validation("Desktop runtime required for quick Git deploy.".into()))?;
                    let req = CreateDeploymentRequest {
                        droplet_id: droplet.id.clone(),
                        name: args["projectName"].as_str().unwrap_or("git-app").into(),
                        runtime: args["runtime"].as_str().unwrap_or("node").into(),
                        package_manager: None,
                        repo_url: args["repoUrl"].as_str().unwrap_or_default().into(),
                        branch: args["branch"].as_str().unwrap_or("main").into(),
                        env_vars: vec![],
                        build_command: args["buildCommand"].as_str().unwrap_or("").into(),
                        start_command: args["startCommand"].as_str().unwrap_or("").into(),
                        app_port: args["appPort"].as_u64().unwrap_or(3000) as u16,
                        host_port: None,
                    };
                    let rec = deployer::start_deployment(app, db.clone(), req).await?;
                    ToolExecutionOutput {
                        summary: format!("Started Git deployment '{}' on '{}'", rec.name, droplet.name),
                        data: serde_json::to_value(&rec).unwrap(),
                        refresh_targets: vec!["deployments".into(), "activities".into()],
                        navigate_hint: Some("/deployments".into()),
                        vault_request: None,
                    }
                }
                "stage_app" => {
                    let droplet_name = args["dropletName"]
                        .as_str()
                        .or(args["dropletId"].as_str())
                        .unwrap_or("app-staging");
                    let project_path = args["projectPath"].as_str().unwrap_or_default().trim();
                    if project_path.is_empty() {
                        return Err(CloudLabError::Validation(
                            "projectPath (absolute Windows path to project folder or .zip archive) is required for stage_app.".into(),
                        ));
                    }
                    let inferred_source_type = match args["sourceType"].as_str() {
                        Some("zip") => "zip",
                        Some("folder") => "folder",
                        _ => {
                            if project_path.to_ascii_lowercase().ends_with(".zip") {
                                "zip"
                            } else {
                                "folder"
                            }
                        }
                    };

                    // Fail fast: validate & preview local source BEFORE provisioning/booting any VM!
                    let exclusions = projects::default_exclusions();
                    let source_preview = if inferred_source_type == "zip" {
                        projects::preview_zip_archive(project_path, &exclusions, 500)?
                    } else {
                        projects::preview_folder(project_path, &exclusions)?
                    };
                    let project_name = args["projectName"]
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| source_preview.suggested_name.clone());

                    // Validate optional envFilePath up-front if provided for a folder project
                    if let Some(env_fp) = args["envFilePath"].as_str().filter(|s| !s.trim().is_empty()) {
                        let _ = validation::validate_env_file_inside_project(project_path, env_fp)?;
                    }

                    let droplet = match resolve_droplet(db, droplet_name) {
                        Ok(existing) => {
                            if existing.status == DropletStatus::Running {
                                existing
                            } else if matches!(existing.status, DropletStatus::Stopped | DropletStatus::Error) {
                                // Automatically boot stopped/errored target Droplet and wait for SSH
                                let settings = db.get_settings()?;
                                let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;
                                db.update_droplet_status(&existing.id, &DropletStatus::Booting, Some("Booting Ubuntu VM for deployment..."))?;
                                if let Err(err) = vbox.start_vm_headless(&existing.vbox_name).await {
                                    let fallback = match vbox.get_vm_runtime_state(&existing.vbox_name).await {
                                        Ok(st) if st == "running" => DropletStatus::Running,
                                        _ => DropletStatus::Stopped,
                                    };
                                    let _ = db.update_droplet_status(
                                        &existing.id,
                                        &fallback,
                                        Some(&format!("Failed to start VM: {}", err)),
                                    );
                                    return Err(err);
                                }
                                let mut ssh_ready = false;
                                for _ in 0..30 {
                                    tokio::time::sleep(Duration::from_secs(2)).await;
                                    if let Some(ref kid) = existing.ssh_key_id {
                                        if let Ok(kp) = keys::load_private_key_for_droplet(db, kid) {
                                            if let Ok(r) = ssh::exec_remote(&existing.ssh_host, existing.ssh_port, &existing.ssh_user, kp, "true", 6).await {
                                                if r.exit_code == 0 {
                                                    ssh_ready = true;
                                                    break;
                                                }
                                            }
                                        }
                                    }
                                }
                                if !ssh_ready {
                                    let fallback = if matches!(vbox.get_vm_runtime_state(&existing.vbox_name).await.as_deref(), Ok("running")) {
                                        DropletStatus::Running
                                    } else {
                                        DropletStatus::Stopped
                                    };
                                    let _ = db.update_droplet_status(&existing.id, &fallback, Some("VM booted but SSH was not reachable within 60s."));
                                    return Err(CloudLabError::Provisioning(format!(
                                        "Existing Droplet '{}' booted, but SSH did not become ready within 60s.",
                                        existing.name
                                    )));
                                }
                                db.update_droplet_status(&existing.id, &DropletStatus::Running, Some("Ubuntu Server is online."))?;
                                db.get_droplet(&existing.id)?
                            } else {
                                return Err(CloudLabError::Validation(format!(
                                    "Target Droplet '{}' is currently '{}'. Wait for it to finish or choose a different Droplet name.",
                                    existing.name,
                                    existing.status.as_str()
                                )));
                            }
                        }
                        Err(_) => {
                            let req = CreateDropletRequest {
                                name: droplet_name.to_string(),
                                region: args["region"].as_str().unwrap_or("nyc1").into(),
                                os_image_id: args["osImageId"].as_str().unwrap_or("ubuntu-24.04").into(),
                                plan_id: "developer".into(),
                                vcpus: args["vcpus"].as_u64().unwrap_or(2) as u32,
                                ram_mb: args["ramMb"].as_u64().unwrap_or(4096),
                                disk_gb: args["diskGb"].as_u64().unwrap_or(40),
                                ssh_user: "ubuntu".into(),
                                ssh_key_id: None,
                                generate_new_key: true,
                                imported_public_key: None,
                                imported_key_name: None,
                                password: None,
                                ssh_port: None,
                                http_port: None,
                                https_port: None,
                                custom_ports: vec![],
                                host_only_enabled: false,
                                internal_network: None,
                                preinstall_docker: true,
                            };
                            let created = provisioner::start_create_droplet(ctx.app.clone(), db.clone(), ctx.provisioner.clone(), req).await?;
                            let mut cur = created.clone();
                            for _ in 0..120 {
                                tokio::time::sleep(Duration::from_secs(3)).await;
                                cur = db.get_droplet(&created.id)?;
                                if cur.status == DropletStatus::Running || cur.status == DropletStatus::Error {
                                    break;
                                }
                            }
                            if cur.status != DropletStatus::Running {
                                return Err(CloudLabError::Provisioning(format!(
                                    "Droplet '{}' did not become ready: {:?}",
                                    droplet_name, cur.status_message
                                )));
                            }
                            cur
                        }
                    };
                    let _ = fullstack_deploy::provision_swapfile(db, &droplet.id, 2).await;
                    let _ = fullstack_deploy::apply_vm_security_hardening(db, &droplet.id).await;
                    let proj = match resolve_project(db, &project_name) {
                        Ok(mut existing_proj) => {
                            // Keep project target & source path synchronized with the user's request
                            existing_proj.source_type = inferred_source_type.to_string();
                            existing_proj.source_path = project_path.to_string();
                            existing_proj.target_droplet_id = Some(droplet.id.clone());
                            existing_proj.updated_at = Utc::now().to_rfc3339();
                            db.upsert_project(&existing_proj)?;
                            db.get_project(&existing_proj.id)?
                        }
                        Err(_) => import_project_record(
                            db,
                            &json!({
                                "name": project_name,
                                "sourceType": inferred_source_type,
                                "sourcePath": project_path,
                                "targetDropletId": droplet.id
                            }),
                        )?,
                    };
                    if let Some(env_fp) = args["envFilePath"].as_str() {
                        if !env_fp.trim().is_empty() {
                            let safe_path = validation::validate_env_file_inside_project(&proj.source_path, env_fp)?;
                            let content = std::fs::read_to_string(&safe_path)?;
                            let mut vars = Vec::new();
                            for line in content.lines() {
                                let t = line.trim();
                                if t.is_empty() || t.starts_with('#') { continue; }
                                if let Some((k, v)) = t.split_once('=') {
                                    let key = k.trim().to_string();
                                    if !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                                        vars.push(ProjectEnvVar {
                                            id: Uuid::new_v4().to_string(),
                                            project_id: proj.id.clone(),
                                            service_name: None,
                                            environment: "production".into(),
                                            key,
                                            value: v.trim().to_string(),
                                            description: String::new(),
                                            required: true,
                                            is_secret: true,
                                        });
                                    }
                                }
                            }
                            db.replace_project_env_vars(&proj.id, "production", &vars)?;
                        }
                    }
                    let doctor = fullstack_deploy::run_prebuild_doctor(db, &proj.id)?;
                    let dep = fullstack_deploy::start_project_deployment(
                        ctx.app.clone(),
                        db.clone(),
                        ctx.deployer.clone(),
                        proj.id.clone(),
                        droplet.id.clone(),
                        "production".into(),
                    )
                    .await?;
                    ToolExecutionOutput {
                        summary: format!("Staging pipeline launched for '{}' ({}) on '{}'", proj.name, inferred_source_type, droplet.name),
                        data: json!({
                            "droplet": {
                                "id": droplet.id,
                                "name": droplet.name,
                                "httpPort": droplet.http_port,
                                "httpsPort": droplet.https_port,
                                "sshPort": droplet.ssh_port,
                                "localUrl": format!("http://localhost:{}", droplet.http_port)
                            },
                            "project": {
                                "id": proj.id,
                                "name": proj.name,
                                "sourceType": proj.source_type,
                                "sourcePath": proj.source_path,
                                "composeFile": proj.compose_file,
                                "detectedServices": source_preview.detected_services
                            },
                            "prebuildDoctor": doctor,
                            "deployment": dep
                        }),
                        refresh_targets: vec!["droplets".into(), "projects".into(), "deployments".into(), "activities".into()],
                        navigate_hint: Some(format!("/projects/{}", proj.id)),
                        vault_request: None,
                    }
                }
                other => return Err(CloudLabError::Validation(format!("Unknown deployment action '{}'", other))),
            }
        }
        "control_project_service" => {
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
            let slug = args["projectSlug"].as_str().unwrap_or_default();
            let svc = args["serviceName"].as_str().unwrap_or_default();
            let act = args["action"].as_str().unwrap_or("status");
            let output = fullstack_deploy::control_service(db, &droplet.id, slug, svc, act).await?;
            ToolExecutionOutput {
                summary: format!("Service '{}' ({}) on '{}'", svc, act, droplet.name),
                data: json!({ "service": svc, "action": act, "output": output }),
                refresh_targets: if matches!(act, "status" | "logs") { vec![] } else { vec!["projects".into(), "activities".into()] },
                navigate_hint: Some("/projects".into()),
                vault_request: None,
            }
        }
        "configure_nginx" => {
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
            let act = args["action"].as_str().unwrap_or("preview");
            let server_names: Vec<String> = args["serverNames"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect();
            let routes: Vec<NginxRouteRule> = args["routes"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|v| {
                    Some(NginxRouteRule {
                        path: v.get("path")?.as_str()?.to_string(),
                        target_type: v.get("targetType")?.as_str()?.to_string(),
                        target_value: v.get("targetValue")?.as_str()?.to_string(),
                        websocket: v.get("websocket").and_then(|b| b.as_bool()).unwrap_or(true),
                    })
                })
                .collect();
            let req = NginxConfigRequest {
                droplet_id: droplet.id.clone(),
                site_name: args["siteName"].as_str().unwrap_or("cloudlab-app").into(),
                server_names,
                listen_port: args["listenPort"].as_u64().unwrap_or(80) as u16,
                max_body_mb: args["maxBodyMb"].as_u64().unwrap_or(50) as u32,
                routes,
                raw_override: None,
            };
            if act == "preview" {
                let cfg = fullstack_deploy::generate_nginx_config(&req);
                ToolExecutionOutput {
                    summary: format!("Generated Nginx preview for site '{}'", req.site_name),
                    data: json!({ "config": cfg }),
                    refresh_targets: vec![],
                    navigate_hint: Some("/domains".into()),
                    vault_request: None,
                }
            } else {
                let res = fullstack_deploy::apply_nginx_config(db, &req).await?;
                ToolExecutionOutput {
                    summary: if res.applied {
                        format!("Validated and reloaded Nginx site '{}' on '{}'", req.site_name, droplet.name)
                    } else {
                        format!("Nginx validation failed (rolled back: {})", res.rolled_back)
                    },
                    data: serde_json::to_value(&res).unwrap(),
                    refresh_targets: vec!["domains".into(), "activities".into()],
                    navigate_hint: Some("/domains".into()),
                    vault_request: None,
                }
            }
        }
        "list_domains_and_tunnels" => {
            let domains = db.list_domains()?;
            let cf_tunnels = db.list_cloudflare_tunnels()?;
            let ext_tunnels = db.list_external_tunnels()?;
            let cf_connected = cloudflare::has_cloudflare_token(db)?;
            let dns_providers_status = dns_providers::list_provider_statuses(db)?;
            let ngrok_connected = db.get_secret("tunnel_ngrok_authtoken")?.is_some();
            ToolExecutionOutput {
                summary: format!(
                    "{} domain(s), {} Cloudflare tunnel(s), {} external tunnel(s); Cloudflare token: {}",
                    domains.len(),
                    cf_tunnels.len(),
                    ext_tunnels.len(),
                    if cf_connected { "connected" } else { "not configured" }
                ),
                data: json!({
                    "domains": domains,
                    "cloudflareTunnels": cf_tunnels,
                    "externalTunnels": ext_tunnels,
                    "credentials": {
                        "cloudflare": cf_connected,
                        "ngrok": ngrok_connected,
                        "dnsProviders": dns_providers_status
                    }
                }),
                refresh_targets: vec![],
                navigate_hint: Some("/domains".into()),
                vault_request: None,
            }
        }
        "manage_domain" => {
            let act = args["action"].as_str().unwrap_or("verify");
            let raw_dom = args["domain"].as_str().unwrap_or_default();
            match act {
                "verify" => {
                    let clean_dom = validation::validate_domain_name(raw_dom)?;
                    let did = args["dropletId"]
                        .as_str()
                        .and_then(|q| resolve_droplet(db, q).ok())
                        .map(|d| d.id)
                        .or_else(|| resolve_domain(db, &clean_dom).ok().and_then(|d| d.droplet_id));
                    let mode = args["accessMode"]
                        .as_str()
                        .map(str::to_string)
                        .or_else(|| resolve_domain(db, &clean_dom).ok().map(|d| d.access_mode))
                        .unwrap_or_else(|| "cloudflare_tunnel".into());
                    let res = cloudflare::verify_domain_end_to_end(db, &clean_dom, did.as_deref(), &mode).await?;
                    let passed_n = res.checks.iter().filter(|c| c.passed).count();
                    ToolExecutionOutput {
                        summary: format!("Verified '{}': {}/{} checks passed", clean_dom, passed_n, res.checks.len()),
                        data: serde_json::to_value(&res).unwrap(),
                        refresh_targets: vec!["domains".into()],
                        navigate_hint: Some("/domains".into()),
                        vault_request: None,
                    }
                }
                "add" => {
                    let clean_dom = validation::validate_domain_name(raw_dom)?;
                    let did = args["dropletId"].as_str().and_then(|q| resolve_droplet(db, q).ok()).map(|d| d.id);
                    let pid = args["projectId"].as_str().and_then(|q| resolve_project(db, q).ok()).map(|p| p.id);
                    let provider = args["provider"].as_str().unwrap_or("cloudflare").to_string();
                    let access_mode = args["accessMode"].as_str().unwrap_or("cloudflare_tunnel").to_string();
                    let target_port = args["targetPort"].as_u64().unwrap_or(80) as u16;
                    let existing_id = resolve_domain(db, &clean_dom).ok().map(|d| d.id);
                    let rec = DomainRecord {
                        id: existing_id.unwrap_or_else(|| Uuid::new_v4().to_string()),
                        domain: clean_dom.clone(),
                        provider: provider.clone(),
                        access_mode: access_mode.clone(),
                        project_id: pid,
                        droplet_id: did.clone(),
                        zone_id: args["zoneId"].as_str().map(str::to_string),
                        tunnel_id: args["tunnelId"].as_str().map(str::to_string),
                        target_port,
                        ssl_status: if access_mode == "cloudflare_tunnel" { "cloudflare_edge".into() } else { "pending".into() },
                        dns_status: "pending".into(),
                        routes_json: json!([{ "hostname": clean_dom, "port": target_port }]).to_string(),
                        created_at: Utc::now().to_rfc3339(),
                    };
                    db.upsert_domain(&rec)?;
                    db.log_activity(
                        did.as_deref(),
                        None,
                        "domain_saved",
                        "success",
                        &format!("Added domain '{}' ({} via {})", rec.domain, provider, access_mode),
                        None,
                    )?;
                    ToolExecutionOutput {
                        summary: format!("Saved domain '{}' ({} / port {})", rec.domain, access_mode, target_port),
                        data: serde_json::to_value(&rec).unwrap(),
                        refresh_targets: vec!["domains".into(), "activities".into()],
                        navigate_hint: Some("/domains".into()),
                        vault_request: None,
                    }
                }
                "delete" => {
                    let dom = resolve_domain(db, raw_dom)?;
                    db.delete_domain(&dom.id)?;
                    db.log_activity(
                        dom.droplet_id.as_deref(),
                        None,
                        "domain_deleted",
                        "warning",
                        &format!("Removed domain '{}'", dom.domain),
                        None,
                    )?;
                    ToolExecutionOutput {
                        summary: format!("Removed domain '{}'", dom.domain),
                        data: json!({ "deleted": dom.domain }),
                        refresh_targets: vec!["domains".into(), "activities".into()],
                        navigate_hint: Some("/domains".into()),
                        vault_request: None,
                    }
                }
                other => return Err(CloudLabError::Validation(format!("Unknown domain action '{}'", other))),
            }
        }
        "cloudflare_zones_and_dns" => {
            let act = args["action"].as_str().unwrap_or("list_zones");
            match act {
                "list_zones" => {
                    let zones = cloudflare::list_cloudflare_zones(db).await?;
                    ToolExecutionOutput {
                        summary: format!("Found {} Cloudflare DNS zone(s)", zones.len()),
                        data: serde_json::to_value(&zones).unwrap(),
                        refresh_targets: vec![],
                        navigate_hint: Some("/domains".into()),
                        vault_request: None,
                    }
                }
                "list_dns" => {
                    let zid = args["zoneId"].as_str().unwrap_or_default();
                    let recs = cloudflare::list_dns_records(db, zid).await?;
                    ToolExecutionOutput {
                        summary: format!("Found {} DNS record(s) in zone", recs.len()),
                        data: serde_json::to_value(&recs).unwrap(),
                        refresh_targets: vec![],
                        navigate_hint: Some("/domains".into()),
                        vault_request: None,
                    }
                }
                "upsert_dns" => {
                    let zid = args["zoneId"].as_str().unwrap_or_default();
                    let rtype = args["recordType"].as_str().unwrap_or("CNAME");
                    let name = args["name"].as_str().unwrap_or_default();
                    let content = args["content"].as_str().unwrap_or_default();
                    let proxied = args["proxied"].as_bool().unwrap_or(true);
                    let rec = cloudflare::upsert_dns_record(db, zid, rtype, name, content, proxied).await?;
                    ToolExecutionOutput {
                        summary: format!("Upserted Cloudflare {} record '{}' -> '{}'", rec.record_type, rec.name, rec.content),
                        data: serde_json::to_value(&rec).unwrap(),
                        refresh_targets: vec!["domains".into(), "activities".into()],
                        navigate_hint: Some("/domains".into()),
                        vault_request: None,
                    }
                }
                "delete_dns" => {
                    let zid = args["zoneId"].as_str().unwrap_or_default();
                    let rid = args["recordId"].as_str().unwrap_or_default();
                    cloudflare::delete_dns_record(db, zid, rid).await?;
                    ToolExecutionOutput {
                        summary: format!("Deleted Cloudflare DNS record '{}'", rid),
                        data: json!({ "deleted": rid }),
                        refresh_targets: vec!["domains".into(), "activities".into()],
                        navigate_hint: Some("/domains".into()),
                        vault_request: None,
                    }
                }
                "optimize_csp" => {
                    let zid = args["zoneId"].as_str().unwrap_or_default();
                    let res = cloudflare::optimize_zone_for_strict_csp(db, zid).await?;
                    ToolExecutionOutput {
                        summary: "Optimized Cloudflare zone settings for strict CSP compatibility".into(),
                        data: res,
                        refresh_targets: vec!["activities".into()],
                        navigate_hint: Some("/domains".into()),
                        vault_request: None,
                    }
                }
                other => return Err(CloudLabError::Validation(format!("Unknown Cloudflare action '{}'", other))),
            }
        }
        "cloudflare_tunnel" => {
            let act = args["action"].as_str().unwrap_or("logs");
            let q = args["dropletId"].as_str().unwrap_or_default();
            match act {
                "setup" => {
                    let droplet = resolve_droplet(db, q)?;
                    let acc = args["accountId"].as_str().unwrap_or_default();
                    let zid = args["zoneId"].as_str().unwrap_or_default();
                    let tname = args["tunnelName"].as_str().unwrap_or("cloudlab-tunnel");
                    let hostnames: Vec<(String, u16)> = args["hostnames"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|v| {
                            Some((
                                v.get("hostname")?.as_str()?.to_string(),
                                v.get("port").and_then(|p| p.as_u64()).unwrap_or(80) as u16,
                            ))
                        })
                        .collect();
                    if hostnames.is_empty() {
                        return Err(CloudLabError::Validation(
                            "At least one {hostname, port} entry is required to set up a Cloudflare Tunnel.".into(),
                        ));
                    }
                    let tun = cloudflare::setup_tunnel_on_droplet(db, &droplet.id, acc, zid, tname, hostnames.clone()).await?;
                    for (host, port) in &hostnames {
                        let existing_id = resolve_domain(db, host).ok().map(|d| d.id);
                        let _ = db.upsert_domain(&DomainRecord {
                            id: existing_id.unwrap_or_else(|| Uuid::new_v4().to_string()),
                            domain: host.clone(),
                            provider: "cloudflare".into(),
                            access_mode: "cloudflare_tunnel".into(),
                            project_id: None,
                            droplet_id: Some(droplet.id.clone()),
                            zone_id: Some(zid.to_string()),
                            tunnel_id: Some(tun.tunnel_id.clone()),
                            target_port: *port,
                            ssl_status: "cloudflare_edge".into(),
                            dns_status: "verified".into(),
                            routes_json: tun.hostnames_json.clone(),
                            created_at: Utc::now().to_rfc3339(),
                        });
                    }
                    ToolExecutionOutput {
                        summary: format!("Cloudflare Tunnel '{}' connected on '{}' ({} hostname(s))", tun.tunnel_name, droplet.name, hostnames.len()),
                        data: serde_json::to_value(&tun).unwrap(),
                        refresh_targets: vec!["domains".into(), "activities".into()],
                        navigate_hint: Some("/domains".into()),
                        vault_request: None,
                    }
                }
                "enable" | "disable" => {
                    let target = resolve_droplet(db, q).map(|d| d.id).unwrap_or_else(|_| q.to_string());
                    let enabled = act == "enable";
                    let tun = cloudflare::set_tunnel_enabled(db, &target, enabled).await?;
                    ToolExecutionOutput {
                        summary: format!("Cloudflare Tunnel '{}' {}", tun.tunnel_name, if enabled { "resumed" } else { "paused" }),
                        data: serde_json::to_value(&tun).unwrap(),
                        refresh_targets: vec!["domains".into(), "activities".into()],
                        navigate_hint: Some("/domains".into()),
                        vault_request: None,
                    }
                }
                "logs" => {
                    let droplet = resolve_droplet(db, q)?;
                    let logs = cloudflare::get_tunnel_logs(db, &droplet.id).await?;
                    ToolExecutionOutput {
                        summary: format!("Fetched cloudflared logs from '{}'", droplet.name),
                        data: json!({ "droplet": droplet.name, "logs": logs }),
                        refresh_targets: vec![],
                        navigate_hint: Some("/domains".into()),
                        vault_request: None,
                    }
                }
                other => return Err(CloudLabError::Validation(format!("Unknown tunnel action '{}'", other))),
            }
        }
        "dns_provider_records" => {
            let provider = args["provider"].as_str().unwrap_or("porkbun");
            let domain = args["domain"].as_str().unwrap_or_default();
            let act = args["action"].as_str().unwrap_or("list");
            match act {
                "list" => {
                    let recs = dns_providers::list_dns_records(db, provider, domain).await?;
                    ToolExecutionOutput {
                        summary: format!("Found {} {} DNS record(s) for '{}'", recs.len(), provider, domain),
                        data: serde_json::to_value(&recs).unwrap(),
                        refresh_targets: vec![],
                        navigate_hint: Some("/domains".into()),
                        vault_request: None,
                    }
                }
                "upsert" => {
                    let rtype = args["recordType"].as_str().unwrap_or("CNAME");
                    let name = args["name"].as_str().unwrap_or("@");
                    let content = args["content"].as_str().unwrap_or_default();
                    let ttl = args["ttl"].as_u64().unwrap_or(600) as u32;
                    let id = dns_providers::upsert_dns_record(db, provider, domain, rtype, name, content, ttl).await?;
                    ToolExecutionOutput {
                        summary: format!("Upserted {} {} record '{}' -> '{}' on {}", provider, rtype, name, content, domain),
                        data: json!({ "saved": true, "id": id }),
                        refresh_targets: vec!["domains".into(), "activities".into()],
                        navigate_hint: Some("/domains".into()),
                        vault_request: None,
                    }
                }
                "delete" => {
                    let rid = args["recordId"].as_str().unwrap_or_default();
                    dns_providers::delete_dns_record(db, provider, domain, rid).await?;
                    ToolExecutionOutput {
                        summary: format!("Deleted {} DNS record '{}' from '{}'", provider, rid, domain),
                        data: json!({ "deleted": rid }),
                        refresh_targets: vec!["domains".into(), "activities".into()],
                        navigate_hint: Some("/domains".into()),
                        vault_request: None,
                    }
                }
                other => return Err(CloudLabError::Validation(format!("Unknown DNS provider action '{}'", other))),
            }
        }
        "manual_dns_guide" => {
            let provider = args["provider"].as_str().unwrap_or("namecheap");
            let root = args["rootDomain"].as_str().unwrap_or_default();
            let mode = args["accessMode"].as_str().unwrap_or("public_ip");
            let target = args["targetValue"].as_str().unwrap_or("");
            let hostnames: Vec<(String, u16)> = args["hostnames"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|v| {
                    Some((
                        v.get("hostname")?.as_str()?.to_string(),
                        v.get("port").and_then(|p| p.as_u64()).unwrap_or(80) as u16,
                    ))
                })
                .collect();
            let guide = dns_providers::build_manual_dns_guide(provider, root, mode, &hostnames, target)?;
            ToolExecutionOutput {
                summary: format!("Built {} DNS setup guide for '{}'", guide.provider_label, root),
                data: serde_json::to_value(&guide).unwrap(),
                refresh_targets: vec![],
                navigate_hint: Some("/domains".into()),
                vault_request: None,
            }
        }
        "provision_nginx_ssl" => {
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
            let root = args["rootDomain"].as_str().unwrap_or_default();
            let enable_le = args["enableLetsEncrypt"].as_bool().unwrap_or(false);
            let email = args["certbotEmail"].as_str();
            let hostnames: Vec<(String, u16)> = args["hostnames"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|v| {
                    Some((
                        v.get("hostname")?.as_str()?.to_string(),
                        v.get("port").and_then(|p| p.as_u64()).unwrap_or(80) as u16,
                    ))
                })
                .collect();
            let res = dns_providers::provision_domain_nginx_and_ssl(db, &droplet.id, root, &hostnames, enable_le, email).await?;
            ToolExecutionOutput {
                summary: format!("Provisioned Nginx vhost(s) for '{}' (TLS issued: {})", root, res.issued),
                data: serde_json::to_value(&res).unwrap(),
                refresh_targets: vec!["domains".into(), "activities".into()],
                navigate_hint: Some("/domains".into()),
                vault_request: None,
            }
        }
        "external_tunnel" => {
            let act = args["action"].as_str().unwrap_or("setup");
            match act {
                "setup" => {
                    let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
                    let provider = args["provider"].as_str().unwrap_or("local_domain").to_string();
                    let name = args["name"].as_str().unwrap_or("app-tunnel").to_string();
                    let target_port = args["targetPort"].as_u64().unwrap_or(80) as u16;
                    let rec = tunnels::setup_external_tunnel(
                        db,
                        tunnels::SetupExternalTunnelParams {
                            droplet_id: droplet.id.clone(),
                            provider: provider.clone(),
                            name,
                            target_port,
                            custom_domain: args["customDomain"].as_str().map(str::to_string),
                            auth_token: None,
                            relay_host: args["relayHost"].as_str().map(str::to_string),
                            relay_user: args["relayUser"].as_str().map(str::to_string),
                            relay_remote_port: args["relayRemotePort"].as_u64().map(|p| p as u16),
                        },
                    )
                    .await?;
                    ToolExecutionOutput {
                        summary: format!("Set up {} tunnel '{}' -> {}", provider, rec.name, rec.public_url),
                        data: serde_json::to_value(&rec).unwrap(),
                        refresh_targets: vec!["domains".into(), "activities".into()],
                        navigate_hint: Some("/domains".into()),
                        vault_request: None,
                    }
                }
                "enable" | "disable" => {
                    let tid = resolve_external_tunnel_id(db, args["tunnelId"].as_str().or(args["name"].as_str()).unwrap_or_default())?;
                    let rec = tunnels::set_external_tunnel_enabled(db, &tid, act == "enable").await?;
                    ToolExecutionOutput {
                        summary: format!("External tunnel '{}' {}", rec.name, if act == "enable" { "started" } else { "paused" }),
                        data: serde_json::to_value(&rec).unwrap(),
                        refresh_targets: vec!["domains".into()],
                        navigate_hint: Some("/domains".into()),
                        vault_request: None,
                    }
                }
                "logs" => {
                    let tid = resolve_external_tunnel_id(db, args["tunnelId"].as_str().or(args["name"].as_str()).unwrap_or_default())?;
                    let logs = tunnels::get_external_tunnel_logs(db, &tid).await?;
                    ToolExecutionOutput {
                        summary: "Fetched external tunnel logs".into(),
                        data: json!({ "tunnelId": tid, "logs": logs }),
                        refresh_targets: vec![],
                        navigate_hint: Some("/domains".into()),
                        vault_request: None,
                    }
                }
                "delete" => {
                    let tid = resolve_external_tunnel_id(db, args["tunnelId"].as_str().or(args["name"].as_str()).unwrap_or_default())?;
                    tunnels::delete_external_tunnel(db, &tid).await?;
                    ToolExecutionOutput {
                        summary: format!("Removed external tunnel '{}'", tid),
                        data: json!({ "deleted": tid }),
                        refresh_targets: vec!["domains".into(), "activities".into()],
                        navigate_hint: Some("/domains".into()),
                        vault_request: None,
                    }
                }
                other => return Err(CloudLabError::Validation(format!("Unknown external tunnel action '{}'", other))),
            }
        }
        "request_provider_credential" => {
            let prov = args["provider"].as_str().unwrap_or("cloudflare").to_lowercase();
            let reason = args["reason"]
                .as_str()
                .unwrap_or("Store API credentials securely in CloudLab's encrypted Windows DPAPI vault.")
                .to_string();
            let (label, needs_secret, docs_hint) = match prov.as_str() {
                "porkbun" => (
                    "Porkbun DNS API",
                    true,
                    "Requires Porkbun API Key (`pk1_...`) and Secret API Key (`sk1_...`) with API Access enabled on the domain.",
                ),
                "digitalocean" => (
                    "DigitalOcean DNS API",
                    false,
                    "Requires a scoped DigitalOcean Personal Access Token with Domain read/write scope.",
                ),
                "godaddy" => (
                    "GoDaddy DNS API",
                    true,
                    "Requires GoDaddy Production API Key and API Secret from developer.godaddy.com.",
                ),
                "ngrok" => (
                    "ngrok Auth Token",
                    false,
                    "Requires your ngrok authtoken from dashboard.ngrok.com/get-started/your-authtoken.",
                ),
                _ => (
                    "Cloudflare Scoped API Token",
                    false,
                    "Create a scoped token with Zone:Read, DNS:Edit, and Cloudflare Tunnel:Edit permissions (never Global API Key).",
                ),
            };
            let req = AiVaultCredentialRequest {
                provider: prov.clone(),
                label: label.into(),
                reason,
                needs_secret,
                docs_hint: docs_hint.into(),
                resolved: false,
            };
            ToolExecutionOutput {
                summary: format!("Opened secure DPAPI vault prompt for {}", label),
                data: json!({
                    "vaultPromptShown": true,
                    "provider": prov,
                    "note": "Wait for the user to save their credential directly into the DPAPI vault card — do not ask them to paste secrets into chat."
                }),
                refresh_targets: vec![],
                navigate_hint: Some("/domains".into()),
                vault_request: Some(req),
            }
        }
        "vm_inspect" => {
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
            if droplet.status != DropletStatus::Running {
                return Err(CloudLabError::Validation(format!(
                    "Droplet '{}' is {} — start it before running diagnostics.",
                    droplet.name,
                    droplet.status.as_str()
                )));
            }
            let check = args["check"].as_str().unwrap_or("disk_memory");
            let target = args["target"].as_str().unwrap_or("").trim();
            let cmd = match check {
                "docker_ps" => "docker ps -a --format 'table {{.Names}}\t{{.Image}}\t{{.Status}}\t{{.Ports}}' 2>&1 || echo 'Docker not installed'".to_string(),
                "docker_logs" => {
                    let clean = validation::validate_service_slug(target, "container name")?;
                    format!("docker logs --tail 60 {} 2>&1", clean)
                }
                "systemd_status" => {
                    if target.is_empty() {
                        "systemctl list-units --type=service --state=running,failed --no-pager | head -n 45".to_string()
                    } else {
                        let clean = validation::validate_service_slug(target, "service name")?;
                        format!("systemctl status {} --no-pager -n 25 2>&1 || true", clean)
                    }
                }
                "listening_ports" => "ss -tulpn 2>&1 || sudo netstat -tulpn 2>&1".to_string(),
                "nginx_test" => "sudo nginx -t 2>&1; echo '--- sites-enabled ---'; ls -la /etc/nginx/sites-enabled 2>&1 || true".to_string(),
                "disk_memory" => "free -h; echo '---'; df -h / /opt 2>/dev/null || df -h /; echo '---'; uptime".to_string(),
                "journal_errors" => "sudo journalctl -p err -n 40 --no-pager 2>&1 || true".to_string(),
                "http_local_check" => {
                    let port: u16 = target.parse().unwrap_or(80);
                    validation::validate_port(port, true)?;
                    format!("curl -sS -I --max-time 5 http://127.0.0.1:{} 2>&1 | head -n 20", port)
                }
                other => return Err(CloudLabError::Validation(format!("Unknown vm_inspect check '{}'", other))),
            };
            let kp = keys::load_private_key_for_droplet(db, droplet.ssh_key_id.as_deref().unwrap_or_default())?;
            let res = ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, kp, &cmd, 25).await?;
            let secrets = db.list_all_secret_values();
            let stdout = crypto::redact_secrets_and_patterns(&res.stdout, &secrets);
            let stderr = crypto::redact_secrets_and_patterns(&res.stderr, &secrets);
            ToolExecutionOutput {
                summary: format!("Inspected {} on '{}' (exit {})", check, droplet.name, res.exit_code),
                data: json!({
                    "droplet": droplet.name,
                    "check": check,
                    "exitCode": res.exit_code,
                    "stdout": stdout,
                    "stderr": stderr
                }),
                refresh_targets: vec![],
                navigate_hint: Some(format!("/droplets/{}", droplet.id)),
                vault_request: None,
            }
        }
        "vm_exec" => {
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
            if droplet.status != DropletStatus::Running {
                return Err(CloudLabError::Validation(format!(
                    "Droplet '{}' is {} — start it first.",
                    droplet.name,
                    droplet.status.as_str()
                )));
            }
            let cmd = args["command"].as_str().unwrap_or("uname -a");
            let timeout = args["timeoutSecs"].as_u64().unwrap_or(60).clamp(5, 600);
            let kp = keys::load_private_key_for_droplet(db, droplet.ssh_key_id.as_deref().unwrap_or_default())?;
            let res = ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, kp, cmd, timeout).await?;
            let secrets = db.list_all_secret_values();
            let stdout = crypto::redact_secrets_and_patterns(&res.stdout, &secrets);
            let stderr = crypto::redact_secrets_and_patterns(&res.stderr, &secrets);
            ToolExecutionOutput {
                summary: format!("Ran Ubuntu command on '{}' (exit {})", droplet.name, res.exit_code),
                data: json!({
                    "droplet": droplet.name,
                    "exitCode": res.exit_code,
                    "stdout": stdout,
                    "stderr": stderr
                }),
                refresh_targets: vec!["activities".into()],
                navigate_hint: Some("/terminal".into()),
                vault_request: None,
            }
        }
        "learning_lab" => {
            let act = args["action"].as_str().unwrap_or("progress");
            match act {
                "progress" => {
                    let progress = db.list_learning_progress()?;
                    ToolExecutionOutput {
                        summary: format!("{} completed Learning Lab record(s)", progress.iter().filter(|p| p.completed).count()),
                        data: serde_json::to_value(&progress).unwrap(),
                        refresh_targets: vec![],
                        navigate_hint: Some("/learning".into()),
                        vault_request: None,
                    }
                }
                "validate" => {
                    let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
                    let item_id = args["itemId"].as_str().unwrap_or_default();
                    let item_type = args["itemType"].as_str().unwrap_or("lesson");
                    let res = learning::validate_lesson_or_challenge(db, &droplet.id, item_id, item_type, 0).await?;
                    ToolExecutionOutput {
                        summary: format!("Validation for '{}': {}", item_id, if res.passed { "PASSED" } else { "Incomplete" }),
                        data: serde_json::to_value(&res).unwrap(),
                        refresh_targets: vec!["learning".into()],
                        navigate_hint: Some("/learning".into()),
                        vault_request: None,
                    }
                }
                "inject_broken_server" => {
                    let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
                    let msg = learning::inject_broken_server_scenario(db, &droplet.id).await?;
                    ToolExecutionOutput {
                        summary: format!("Injected Broken Server challenge into '{}'", droplet.name),
                        data: json!({ "droplet": droplet.name, "message": msg }),
                        refresh_targets: vec!["learning".into(), "activities".into()],
                        navigate_hint: Some("/learning".into()),
                        vault_request: None,
                    }
                }
                other => return Err(CloudLabError::Validation(format!("Unknown learning_lab action '{}'", other))),
            }
        }
        unknown => {
            return Err(CloudLabError::Validation(format!(
                "Unknown CloudLab AI tool '{}'.",
                unknown
            )));
        }
    };

    // Audit mutating/destructive AI actions in activity_events (never logging secrets)
    let risk = classify_risk(tool, args);
    if risk != ToolRisk::ReadOnly {
        let secrets = db.list_all_secret_values();
        let safe_summary = crypto::redact_secrets_and_patterns(&out.summary, &secrets);
        let _ = db.log_activity(
            None,
            None,
            &format!("ai_{}", tool),
            if risk == ToolRisk::Destructive { "warning" } else { "info" },
            &format!("CloudLab AI: {}", safe_summary),
            None,
        );
    }

    Ok(out)
}

fn resolve_external_tunnel_id(db: &Database, query: &str) -> AppResult<String> {
    let q = query.trim();
    if q.is_empty() {
        return Err(CloudLabError::Validation("tunnelId or tunnel name is required.".into()));
    }
    db.list_external_tunnels()?
        .into_iter()
        .find(|t| t.id == q || t.name.eq_ignore_ascii_case(q) || t.custom_domain.as_deref().map(|d| d.eq_ignore_ascii_case(q)).unwrap_or(false))
        .map(|t| t.id)
        .ok_or_else(|| CloudLabError::NotFound(format!("External tunnel '{}' not found.", q)))
}

fn import_project_record(db: &Database, args: &Value) -> AppResult<ProjectRecord> {
    let name = validation::validate_safe_label(args["name"].as_str().unwrap_or("project"), "Project name")?;
    let source_type = args["sourceType"].as_str().unwrap_or("folder");
    let source_path = args["sourcePath"].as_str().unwrap_or("");
    let slug = projects::slugify_project_name(&name);
    let exclusions = projects::default_exclusions();

    if source_type == "git" {
        validation::validate_git_url(source_path)?;
    }

    let preview = if source_type == "zip" {
        Some(projects::preview_zip_archive(source_path, &exclusions, 500)?)
    } else if source_type == "folder" {
        Some(projects::preview_folder(source_path, &exclusions)?)
    } else {
        None
    };

    let mut compose_file = validation::validate_compose_filename(
        args["composeFile"].as_str().unwrap_or("docker-compose.yml"),
    )?;
    let mut env_file_name = validation::validate_env_filename(
        args["envFileName"].as_str().unwrap_or(".env"),
    )?;
    let mut proxy_mode = args["proxyMode"]
        .as_str()
        .unwrap_or("cloudlab_nginx")
        .to_string();

    if let Some(ref pv) = preview {
        let lf: Vec<String> = pv.detected_files.iter().map(|f| f.to_lowercase()).collect();
        if args.get("composeFile").is_none() && lf.iter().any(|f| f.ends_with("docker-compose.prod.yml")) {
            compose_file = "docker-compose.prod.yml".into();
            if args.get("envFileName").is_none() {
                env_file_name = ".env.production".into();
            }
        }
        if args.get("proxyMode").is_none() && lf.iter().any(|f| f.ends_with("caddyfile")) {
            proxy_mode = "app_managed".into();
        }
    }

    let resolved_target = args["targetDropletId"]
        .as_str()
        .and_then(|q| resolve_droplet(db, q).ok())
        .map(|d| d.id);

    let pid = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    let services: Vec<ProjectServiceConfig> = preview
        .as_ref()
        .map(|pv| pv.detected_services.clone())
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(i, s)| ProjectServiceConfig {
            id: Uuid::new_v4().to_string(),
            project_id: pid.clone(),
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
            route_path: "/".into(),
            status: "configured".into(),
            sort_order: i as i32,
        })
        .collect();

    let rec = ProjectRecord {
        id: pid.clone(),
        name,
        slug: slug.clone(),
        description: "Imported via CloudLab AI".into(),
        source_type: source_type.to_string(),
        source_path: source_path.to_string(),
        git_url: if source_type == "git" { Some(source_path.to_string()) } else { None },
        git_branch: if source_type == "git" {
            Some(args["gitBranch"].as_str().unwrap_or("main").to_string())
        } else {
            None
        },
        git_commit: None,
        target_droplet_id: resolved_target,
        remote_base_dir: format!("/opt/cloudlab/projects/{}", slug),
        exclusions,
        compose_file,
        env_file_name,
        proxy_mode,
        build_timeout_secs: args["buildTimeoutSecs"].as_u64().unwrap_or(1800).clamp(120, 3600),
        status: "imported".into(),
        last_deployed_at: None,
        created_at: now.clone(),
        updated_at: now,
        services: services.clone(),
    };
    db.upsert_project(&rec)?;
    db.replace_project_services(&pid, &services)?;
    db.get_project(&pid)
}
