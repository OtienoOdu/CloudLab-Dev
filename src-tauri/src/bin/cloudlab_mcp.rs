//! CloudLab Universal MCP Server (Model Context Protocol — JSON-RPC 2.0 over stdio)
//!
//! Works with ANY MCP-compatible AI agent: Antigravity, Claude Code, Claude Desktop,
//! Cursor, Windsurf, Cline, VS Code Copilot, or custom agents.
//! Shares CloudLab's DPAPI-encrypted SQLite database (`%LOCALAPPDATA%\CloudLab\cloudlab.db`)
//! and SSH key vault so all agent-created droplets & deployments appear live in the GUI.

use cloudlab_lib::cloudflare;
use cloudlab_lib::crypto;
use cloudlab_lib::db::Database;
use cloudlab_lib::dns_providers;
use cloudlab_lib::error::{AppResult, CloudLabError};
use cloudlab_lib::fullstack_deploy::{self, DeploymentCoordinator};
use cloudlab_lib::keys;
use cloudlab_lib::models::{
    CreateDropletRequest, DomainRecord, Droplet, DropletStatus, ProjectEnvVar, ProjectRecord,
    ProjectServiceConfig,
};
use cloudlab_lib::platform;
use cloudlab_lib::projects;
use cloudlab_lib::provisioner::{self, ProvisionCoordinator};
use cloudlab_lib::ssh;
use cloudlab_lib::system;
use cloudlab_lib::tunnels;
use cloudlab_lib::validation;
use cloudlab_lib::vbox::VBoxEngine;
use chrono::Utc;
use serde_json::{json, Value};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use uuid::Uuid;

/// Resolve a droplet by EITHER its UUID or its hostname (case-insensitive).
fn resolve_droplet(db: &Database, query: &str) -> AppResult<Droplet> {
    let q = query.trim();
    if q.is_empty() {
        return Err(CloudLabError::Validation("dropletId (name or UUID) is required.".into()));
    }
    db.list_droplets()?
        .into_iter()
        .find(|d| d.id == q || d.name.eq_ignore_ascii_case(q))
        .ok_or_else(|| CloudLabError::NotFound(format!("Droplet '{}' not found", q)))
}

/// Resolve a project by EITHER its UUID, name, or slug (case-insensitive).
fn resolve_project(db: &Database, query: &str) -> AppResult<ProjectRecord> {
    let q = query.trim();
    if q.is_empty() {
        return Err(CloudLabError::Validation("projectId (name, slug, or UUID) is required.".into()));
    }
    db.list_projects()?
        .into_iter()
        .find(|p| p.id == q || p.name.eq_ignore_ascii_case(q) || p.slug.eq_ignore_ascii_case(q))
        .ok_or_else(|| CloudLabError::NotFound(format!("Project '{}' not found", q)))
}

#[tokio::main]
async fn main() {
    // Log diagnostics strictly to stderr so stdout stays pure JSON-RPC 2.0!
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter("cloudlab_lib=warn,cloudlab_mcp=info")
        .init();

    let db = Database::open(&platform::default_db_path())
        .expect("Failed to open CloudLab SQLite database");
    let prov = ProvisionCoordinator::new();
    let dep = DeploymentCoordinator::new();

    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut lines = BufReader::new(stdin).lines();

    while let Ok(Some(line)) = lines.next_line().await {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let id = req.get("id").cloned();
        let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

        let Some(id_val) = id else {
            continue;
        };

        let response = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": id_val,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "cloudlab-mcp",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            }),
            "ping" => json!({ "jsonrpc": "2.0", "id": id_val, "result": {} }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": id_val,
                "result": { "tools": tool_definitions() }
            }),
            "tools/call" => {
                let name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                let _ = db.log_activity(
                    None,
                    None,
                    &format!("mcp_{}", name),
                    "info",
                    &format!("MCP agent called {}", name),
                    None,
                );
                match dispatch_tool(&db, &prov, &dep, name, args).await {
                    Ok(val) => json!({
                        "jsonrpc": "2.0",
                        "id": id_val,
                        "result": {
                            "content": [{
                                "type": "text",
                                "text": serde_json::to_string_pretty(&val).unwrap_or_else(|_| val.to_string())
                            }],
                            "isError": false
                        }
                    }),
                    Err(e) => {
                        let secrets = db.list_all_secret_values();
                        let safe_err = crypto::redact_secrets(&e.to_string(), &secrets);
                        json!({
                            "jsonrpc": "2.0",
                            "id": id_val,
                            "result": {
                                "content": [{ "type": "text", "text": safe_err }],
                                "isError": true
                            }
                        })
                    }
                }
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": id_val,
                "error": { "code": -32601, "message": format!("Method not found: {}", method) }
            }),
        };

        let serialized = format!("{}\n", response);
        if stdout.write_all(serialized.as_bytes()).await.is_err() {
            break;
        }
        let _ = stdout.flush().await;
    }
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "cloudlab_host_diagnostics",
            "description": "Inspect local Windows host CPU, RAM, free disk space, VirtualBox status, and cached Ubuntu images.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "cloudlab_droplet_list",
            "description": "List all CloudLab Ubuntu Droplets with their status, specs, SSH/HTTP localhost ports, and VirtualBox names.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "cloudlab_droplet_create",
            "description": "Create and provision a hardened Ubuntu Server LTS VirtualBox Droplet (UFW + host/LAN egress isolation pre-installed). Set wait=true to block until SSH is ready.",
            "inputSchema": {
                "type": "object",
                "required": ["name"],
                "properties": {
                    "name": { "type": "string", "description": "Unique lowercase hostname (e.g. my-app-staging)" },
                    "region": { "type": "string", "default": "nyc1" },
                    "osImageId": { "type": "string", "enum": ["ubuntu-24.04", "ubuntu-22.04"], "default": "ubuntu-24.04" },
                    "vcpus": { "type": "integer", "default": 2 },
                    "ramMb": { "type": "integer", "default": 4096 },
                    "diskGb": { "type": "integer", "default": 40 },
                    "wait": { "type": "boolean", "default": true, "description": "Wait until Ubuntu boots and SSH is ready" }
                }
            }
        },
        {
            "name": "cloudlab_droplet_power",
            "description": "Start, stop, or reboot an existing CloudLab Ubuntu Droplet (accepts droplet name or UUID).",
            "inputSchema": {
                "type": "object",
                "required": ["dropletId", "action"],
                "properties": {
                    "dropletId": { "type": "string", "description": "Droplet name or UUID" },
                    "action": { "type": "string", "enum": ["start", "stop", "reboot"] }
                }
            }
        },
        {
            "name": "cloudlab_droplet_snapshot",
            "description": "Take a real VirtualBox snapshot of a Droplet before risky deployments or upgrades.",
            "inputSchema": {
                "type": "object",
                "required": ["dropletId", "name"],
                "properties": {
                    "dropletId": { "type": "string", "description": "Droplet name or UUID" },
                    "name": { "type": "string" },
                    "description": { "type": "string", "default": "" }
                }
            }
        },
        {
            "name": "cloudlab_vm_exec",
            "description": "Execute a Linux shell command strictly INSIDE a running CloudLab Ubuntu VM over SSH (never on Windows host). All stored vault secrets are automatically redacted from stdout/stderr.",
            "inputSchema": {
                "type": "object",
                "required": ["dropletId", "command"],
                "properties": {
                    "dropletId": { "type": "string", "description": "Droplet name or UUID" },
                    "command": { "type": "string" },
                    "timeoutSecs": { "type": "integer", "default": 120, "description": "Timeout in seconds (5..1800)" }
                }
            }
        },
        {
            "name": "cloudlab_harden_vm",
            "description": "Apply UFW inbound firewall, Host/Private-LAN iptables egress isolation (blocks 10.0.2.2 & RFC1918), public DNS, and Docker log limits inside a running Droplet.",
            "inputSchema": {
                "type": "object",
                "required": ["dropletId"],
                "properties": {
                    "dropletId": { "type": "string", "description": "Droplet name or UUID" }
                }
            }
        },
        {
            "name": "cloudlab_project_list",
            "description": "List all imported full-stack projects and their detected services.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "cloudlab_project_import",
            "description": "Import a Windows folder, ZIP archive, or Git repository with Compose-first detection (automatically prefers docker-compose.prod.yml and Caddy app-managed proxy mode).",
            "inputSchema": {
                "type": "object",
                "required": ["name", "sourceType", "sourcePath"],
                "properties": {
                    "name": { "type": "string" },
                    "sourceType": { "type": "string", "enum": ["folder", "zip", "git"] },
                    "sourcePath": { "type": "string", "description": "Windows folder path, ZIP path, or Git URL" },
                    "targetDropletId": { "type": "string", "description": "Optional Droplet name or UUID" },
                    "composeFile": { "type": "string", "description": "Optional override e.g. docker-compose.prod.yml" },
                    "envFileName": { "type": "string", "description": "Optional override e.g. .env.production" },
                    "proxyMode": { "type": "string", "enum": ["cloudlab_nginx", "app_managed"] }
                }
            }
        },
        {
            "name": "cloudlab_project_configure",
            "description": "Update an imported project's composeFile, envFileName, proxyMode, targetDropletId, exclusions, or buildTimeoutSecs without touching SQLite.",
            "inputSchema": {
                "type": "object",
                "required": ["projectId"],
                "properties": {
                    "projectId": { "type": "string", "description": "Project name, slug, or UUID" },
                    "targetDropletId": { "type": "string" },
                    "composeFile": { "type": "string" },
                    "envFileName": { "type": "string" },
                    "proxyMode": { "type": "string", "enum": ["cloudlab_nginx", "app_managed"] },
                    "buildTimeoutSecs": { "type": "integer" },
                    "exclusions": { "type": "array", "items": { "type": "string" } }
                }
            }
        },
        {
            "name": "cloudlab_project_load_env_file",
            "description": "Load environment variables from a .env* file inside the project's local source folder into CloudLab's DPAPI-encrypted vault without exposing secret values to the LLM.",
            "inputSchema": {
                "type": "object",
                "required": ["projectId", "filePath"],
                "properties": {
                    "projectId": { "type": "string", "description": "Project name, slug, or UUID" },
                    "filePath": { "type": "string", "description": "Absolute path to .env* file inside the project directory" },
                    "environment": { "type": "string", "enum": ["development", "staging", "production"], "default": "production" }
                }
            }
        },
        {
            "name": "cloudlab_project_set_env_var",
            "description": "Set or override a single environment variable for a project (e.g., staging SITE_URL or VITE_APP_URL) without wiping other keys.",
            "inputSchema": {
                "type": "object",
                "required": ["projectId", "key", "value"],
                "properties": {
                    "projectId": { "type": "string", "description": "Project name, slug, or UUID" },
                    "key": { "type": "string" },
                    "value": { "type": "string" },
                    "environment": { "type": "string", "default": "production" },
                    "isSecret": { "type": "boolean", "default": false }
                }
            }
        },
        {
            "name": "cloudlab_prebuild_doctor",
            "description": "Run instant local pre-build diagnostics (checks missing Compose env placeholders, host bind-mounts, React 19 npm ci peer conflicts) before starting a Docker build.",
            "inputSchema": {
                "type": "object",
                "required": ["projectId"],
                "properties": { "projectId": { "type": "string", "description": "Project name, slug, or UUID" } }
            }
        },
        {
            "name": "cloudlab_project_deploy",
            "description": "Incrementally sync changed files over SSH, write protected .env, run a detached systemd-run Docker/native build (immune to SSH drops), and verify live HTTP health.",
            "inputSchema": {
                "type": "object",
                "required": ["projectId", "dropletId"],
                "properties": {
                    "projectId": { "type": "string", "description": "Project name, slug, or UUID" },
                    "dropletId": { "type": "string", "description": "Droplet name or UUID" },
                    "environment": { "type": "string", "default": "production" },
                    "wait": { "type": "boolean", "default": true }
                }
            }
        },
        {
            "name": "cloudlab_stage_app",
            "description": "One-shot full-stack staging pipeline: creates or reuses a Droplet, provisions swapfile, applies host/LAN security hardening, imports the project (Compose-first), loads .env, runs Pre-Build Doctor, deploys via detached build, and runs DigitalOcean Pre-Flight.",
            "inputSchema": {
                "type": "object",
                "required": ["dropletName", "projectName", "projectPath"],
                "properties": {
                    "dropletName": { "type": "string", "description": "Droplet hostname (created if missing, reused if running)" },
                    "projectName": { "type": "string", "description": "Project slug/name" },
                    "projectPath": { "type": "string", "description": "Absolute Windows path to project folder" },
                    "envFilePath": { "type": "string", "description": "Optional path to .env file inside projectPath" },
                    "vcpus": { "type": "integer", "default": 4 },
                    "ramMb": { "type": "integer", "default": 6144 },
                    "diskGb": { "type": "integer", "default": 50 },
                    "swapGb": { "type": "integer", "default": 2 }
                }
            }
        },
        {
            "name": "cloudlab_cloudflare_zones",
            "description": "List Cloudflare DNS zones accessible with the configured scoped Cloudflare API token.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "cloudlab_cloudflare_setup_tunnel",
            "description": "Create a Cloudflare Tunnel, configure DNS CNAME records, and install static cloudflared with chmod 600 --token-file inside Ubuntu.",
            "inputSchema": {
                "type": "object",
                "required": ["dropletId", "accountId", "zoneId", "tunnelName", "hostnames"],
                "properties": {
                    "dropletId": { "type": "string", "description": "Droplet name or UUID" },
                    "accountId": { "type": "string" },
                    "zoneId": { "type": "string" },
                    "tunnelName": { "type": "string" },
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
            }
        },
        {
            "name": "cloudlab_tunnel_toggle",
            "description": "Pause or resume public Cloudflare Tunnel exposure on a Droplet (1-click Public Access Kill Switch without stopping your app).",
            "inputSchema": {
                "type": "object",
                "required": ["dropletId", "enabled"],
                "properties": {
                    "dropletId": { "type": "string", "description": "Droplet name, Droplet UUID, or Tunnel ID" },
                    "enabled": { "type": "boolean" }
                }
            }
        },
        {
            "name": "cloudlab_cloudflare_optimize_csp",
            "description": "Disable Cloudflare Rocket Loader and Email Obfuscation on a zone to prevent edge script injections from colliding with strict Content-Security-Policy headers.",
            "inputSchema": {
                "type": "object",
                "required": ["zoneId"],
                "properties": { "zoneId": { "type": "string" } }
            }
        },
        {
            "name": "cloudlab_domain_verify",
            "description": "Run live DNS (1.1.1.1 DoH), proxy-aware origin (with Host header), cloudflared, public HTTPS, and Cloudflare Edge/CSP compatibility checks.",
            "inputSchema": {
                "type": "object",
                "required": ["domain"],
                "properties": {
                    "domain": { "type": "string" },
                    "dropletId": { "type": "string", "description": "Optional Droplet name or UUID" },
                    "accessMode": { "type": "string", "default": "cloudflare_tunnel" }
                }
            }
        },
        {
            "name": "cloudlab_do_preflight",
            "description": "Run the DigitalOcean Droplet Readiness audit (swapfile, RAM, disk, Docker boot persistence, UFW, Host/LAN egress isolation, Docker socket advisory, DB isolation, Cloudflare Tunnel).",
            "inputSchema": {
                "type": "object",
                "required": ["dropletId"],
                "properties": { "dropletId": { "type": "string", "description": "Droplet name or UUID" } }
            }
        },
        {
            "name": "cloudlab_provision_swapfile",
            "description": "Provision a persistent Linux swapfile inside Ubuntu to prevent OOM kills during heavy builds.",
            "inputSchema": {
                "type": "object",
                "required": ["dropletId"],
                "properties": {
                    "dropletId": { "type": "string", "description": "Droplet name or UUID" },
                    "sizeGb": { "type": "integer", "default": 2 }
                }
            }
        },
        {
            "name": "cloudlab_test_reboot_recovery",
            "description": "Reboot the Ubuntu VirtualBox VM and verify SSH, Docker/systemd services, and Host-header HTTP origin recover automatically.",
            "inputSchema": {
                "type": "object",
                "required": ["dropletId"],
                "properties": { "dropletId": { "type": "string", "description": "Droplet name or UUID" } }
            }
        },
        {
            "name": "cloudlab_export_digitalocean_script",
            "description": "Generate a secret-free deploy-digitalocean.sh production bootstrap script for a verified project.",
            "inputSchema": {
                "type": "object",
                "required": ["projectId"],
                "properties": { "projectId": { "type": "string", "description": "Project name, slug, or UUID" } }
            }
        },
        {
            "name": "cloudlab_dns_provider_records",
            "description": "List, upsert, or delete live DNS records on non-Cloudflare registrars (porkbun, digitalocean, godaddy) using DPAPI-encrypted provider credentials.",
            "inputSchema": {
                "type": "object",
                "required": ["provider", "domain", "action"],
                "properties": {
                    "provider": { "type": "string", "enum": ["porkbun", "digitalocean", "godaddy"] },
                    "domain": { "type": "string" },
                    "action": { "type": "string", "enum": ["list", "upsert", "delete"] },
                    "recordType": { "type": "string", "enum": ["A", "AAAA", "CNAME", "TXT"] },
                    "name": { "type": "string" },
                    "content": { "type": "string" },
                    "ttl": { "type": "integer", "default": 600 },
                    "recordId": { "type": "string" }
                }
            }
        },
        {
            "name": "cloudlab_manual_dns_guide",
            "description": "Generate registrar-specific DNS records and NS-switch instructions for Namecheap, GoDaddy, Porkbun, Hostinger, Route 53, Squarespace, DigitalOcean, or Generic registrars.",
            "inputSchema": {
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
            }
        },
        {
            "name": "cloudlab_provision_nginx_ssl",
            "description": "Configure validated Nginx virtual hosts for any registrar domain inside an Ubuntu Droplet and optionally issue an auto-renewing Let's Encrypt HTTPS certificate via Certbot.",
            "inputSchema": {
                "type": "object",
                "required": ["dropletId", "rootDomain", "hostnames"],
                "properties": {
                    "dropletId": { "type": "string", "description": "Droplet name or UUID" },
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
                                "port": { "type": "integer" }
                            }
                        }
                    }
                }
            }
        },
        {
            "name": "cloudlab_setup_external_tunnel",
            "description": "Expose a local Ubuntu Droplet WITHOUT Cloudflare using local_domain (.nip.io/Nginx), tailscale_funnel, ngrok (custom CNAME or free URL), pinggy, or a self-hosted SSH relay VPS.",
            "inputSchema": {
                "type": "object",
                "required": ["dropletId", "provider", "name", "targetPort"],
                "properties": {
                    "dropletId": { "type": "string", "description": "Droplet name or UUID" },
                    "provider": { "type": "string", "enum": ["local_domain", "tailscale_funnel", "ngrok", "pinggy", "custom_relay"] },
                    "name": { "type": "string" },
                    "targetPort": { "type": "integer", "default": 80 },
                    "customDomain": { "type": "string" },
                    "relayHost": { "type": "string" },
                    "relayUser": { "type": "string", "default": "root" },
                    "relayRemotePort": { "type": "integer", "default": 8080 }
                }
            }
        }
    ])
}

async fn import_project_helper(db: &Database, args: &Value) -> AppResult<ProjectRecord> {
    let name = args["name"].as_str().unwrap_or("project");
    let source_type = args["sourceType"].as_str().unwrap_or("folder");
    let source_path = args["sourcePath"].as_str().unwrap_or("");
    let slug = projects::slugify_project_name(name);
    let exclusions = projects::default_exclusions();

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
        if args.get("composeFile").is_none()
            && lf.iter().any(|f| f.ends_with("docker-compose.prod.yml"))
        {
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
        name: name.to_string(),
        slug: slug.clone(),
        description: "Imported via CloudLab MCP".into(),
        source_type: source_type.to_string(),
        source_path: source_path.to_string(),
        git_url: if source_type == "git" { Some(source_path.to_string()) } else { None },
        git_branch: if source_type == "git" { Some("main".into()) } else { None },
        git_commit: None,
        target_droplet_id: resolved_target,
        remote_base_dir: format!("/opt/cloudlab/projects/{}", slug),
        exclusions,
        compose_file,
        env_file_name,
        proxy_mode,
        build_timeout_secs: 1800,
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

async fn dispatch_tool(
    db: &Database,
    prov: &ProvisionCoordinator,
    dep_coord: &DeploymentCoordinator,
    name: &str,
    args: Value,
) -> AppResult<Value> {
    match name {
        "cloudlab_host_diagnostics" => {
            let settings = db.get_settings()?;
            let host = system::detect_host_system_info(&settings.vm_storage_dir);
            let vbox = VBoxEngine::detect_status(&settings.vbox_manage_path).await;
            let diag = system::build_preflight_diagnostics(db, host, vbox);
            Ok(serde_json::to_value(diag).unwrap())
        }
        "cloudlab_droplet_list" => {
            let droplets = db.list_droplets()?;
            Ok(serde_json::to_value(droplets).unwrap())
        }
        "cloudlab_droplet_create" => {
            let wait = args["wait"].as_bool().unwrap_or(true);
            let req = CreateDropletRequest {
                name: args["name"].as_str().unwrap_or("agent-vm").to_string(),
                region: args["region"].as_str().unwrap_or("nyc1").to_string(),
                os_image_id: args["osImageId"].as_str().unwrap_or("ubuntu-24.04").to_string(),
                plan_id: "custom".into(),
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
                custom_ports: Vec::new(),
                host_only_enabled: false,
                internal_network: None,
                preinstall_docker: args["preinstallDocker"].as_bool().unwrap_or(false),
            };
            let created = provisioner::start_create_droplet(None, db.clone(), prov.clone(), req).await?;
            if wait {
                for _ in 0..120 {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    let d = db.get_droplet(&created.id)?;
                    if d.status == DropletStatus::Running || d.status == DropletStatus::Error {
                        return Ok(serde_json::to_value(d).unwrap());
                    }
                }
            }
            Ok(serde_json::to_value(db.get_droplet(&created.id)?).unwrap())
        }
        "cloudlab_droplet_power" => {
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
            let action = args["action"].as_str().unwrap_or("start");
            let settings = db.get_settings()?;
            let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;
            match action {
                "start" => {
                    vbox.start_vm_headless(&droplet.vbox_name).await?;
                    db.update_droplet_status(&droplet.id, &DropletStatus::Running, Some("Started via MCP"))?;
                }
                "stop" => {
                    let _ = vbox.stop_vm_acpi(&droplet.vbox_name).await;
                    tokio::time::sleep(Duration::from_secs(4)).await;
                    let _ = vbox.poweroff_vm(&droplet.vbox_name).await;
                    db.update_droplet_status(&droplet.id, &DropletStatus::Stopped, Some("Stopped via MCP"))?;
                }
                "reboot" => {
                    vbox.reboot_vm(&droplet.vbox_name).await?;
                }
                _ => {}
            }
            Ok(serde_json::to_value(db.get_droplet(&droplet.id)?).unwrap())
        }
        "cloudlab_droplet_snapshot" => {
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
            let sname = validation::validate_safe_label(
                args["name"].as_str().unwrap_or("mcp-snapshot"),
                "Snapshot name",
            )?;
            let desc = args["description"].as_str().unwrap_or("");
            let settings = db.get_settings()?;
            let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;
            vbox.create_snapshot(&droplet.vbox_name, &sname, desc).await?;
            let snaps = vbox.list_snapshots(&droplet.id, &droplet.vbox_name).await?;
            db.replace_snapshots(&droplet.id, &snaps)?;
            Ok(serde_json::to_value(snaps).unwrap())
        }
        "cloudlab_vm_exec" => {
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
            let cmd = args["command"].as_str().unwrap_or("uname -a");
            let t = args["timeoutSecs"].as_u64().unwrap_or(120).clamp(5, 1800);
            let key_id = droplet.ssh_key_id.as_deref().unwrap_or_default();
            let kp = keys::load_private_key_for_droplet(db, key_id)?;
            let out = ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, kp, cmd, t).await?;
            let secrets = db.list_all_secret_values();
            Ok(json!({
                "exitCode": out.exit_code,
                "stdout": crypto::redact_secrets(&out.stdout, &secrets),
                "stderr": crypto::redact_secrets(&out.stderr, &secrets)
            }))
        }
        "cloudlab_harden_vm" => {
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
            let msg = fullstack_deploy::apply_vm_security_hardening(db, &droplet.id).await?;
            Ok(json!({ "droplet": droplet.name, "message": msg }))
        }
        "cloudlab_project_list" => Ok(serde_json::to_value(db.list_projects()?).unwrap()),
        "cloudlab_project_import" => {
            let proj = import_project_helper(db, &args).await?;
            Ok(serde_json::to_value(proj).unwrap())
        }
        "cloudlab_project_configure" => {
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
            if let Some(arr) = args["exclusions"].as_array() {
                proj.exclusions = arr.iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
            }
            proj.updated_at = Utc::now().to_rfc3339();
            db.upsert_project(&proj)?;
            Ok(serde_json::to_value(db.get_project(&proj.id)?).unwrap())
        }
        "cloudlab_project_load_env_file" => {
            let proj = resolve_project(db, args["projectId"].as_str().unwrap_or_default())?;
            let file_path = args["filePath"].as_str().unwrap_or_default();
            let env = args["environment"].as_str().unwrap_or("production");
            // Security guardrail: enforce .env* filename inside the project's local source folder!
            let safe_path = validation::validate_env_file_inside_project(&proj.source_path, file_path)?;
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
                    if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                        continue;
                    }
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
            db.replace_project_env_vars(&proj.id, env, &vars)?;
            // Return ONLY key names — NEVER secret values!
            Ok(json!({ "loadedCount": keys_only.len(), "environment": env, "keys": keys_only }))
        }
        "cloudlab_project_set_env_var" => {
            let proj = resolve_project(db, args["projectId"].as_str().unwrap_or_default())?;
            let key = args["key"].as_str().unwrap_or_default().trim();
            if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return Err(CloudLabError::Validation("Invalid environment variable key name.".into()));
            }
            let val = args["value"].as_str().unwrap_or_default();
            let env = args["environment"].as_str().unwrap_or("production");
            let is_secret = args["isSecret"].as_bool().unwrap_or(false);
            db.upsert_project_env_var(&proj.id, env, key, val, is_secret)?;
            Ok(json!({ "project": proj.name, "environment": env, "key": key, "saved": true }))
        }
        "cloudlab_prebuild_doctor" => {
            let proj = resolve_project(db, args["projectId"].as_str().unwrap_or_default())?;
            fullstack_deploy::run_prebuild_doctor(db, &proj.id)
        }
        "cloudlab_project_deploy" => {
            let proj = resolve_project(db, args["projectId"].as_str().unwrap_or_default())?;
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
            let env = args["environment"].as_str().unwrap_or("production").to_string();
            let wait = args["wait"].as_bool().unwrap_or(true);
            let rec = fullstack_deploy::start_project_deployment(
                None,
                db.clone(),
                dep_coord.clone(),
                proj.id.clone(),
                droplet.id.clone(),
                env,
            )
            .await?;
            if wait {
                for _ in 0..360 {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    let list = db.list_project_deployments(Some(&proj.id))?;
                    if let Some(cur) = list.into_iter().find(|d| d.id == rec.id) {
                        if matches!(cur.status.as_str(), "running" | "failed" | "cancelled") {
                            return Ok(serde_json::to_value(cur).unwrap());
                        }
                    }
                }
            }
            Ok(serde_json::to_value(rec).unwrap())
        }
        "cloudlab_stage_app" => {
            let droplet_name = args["dropletName"].as_str().unwrap_or("app-staging");
            let project_name = args["projectName"].as_str().unwrap_or("my-app");
            let project_path = args["projectPath"].as_str().unwrap_or_default();
            let swap_gb = args["swapGb"].as_u64().unwrap_or(2) as u32;

            // 1. Reuse existing running droplet or create & wait for new droplet
            let droplet = match resolve_droplet(db, droplet_name) {
                Ok(existing) => existing,
                Err(_) => {
                    let req = CreateDropletRequest {
                        name: droplet_name.to_string(),
                        region: "nyc1".into(),
                        os_image_id: "ubuntu-24.04".into(),
                        plan_id: "custom".into(),
                        vcpus: args["vcpus"].as_u64().unwrap_or(4) as u32,
                        ram_mb: args["ramMb"].as_u64().unwrap_or(6144),
                        disk_gb: args["diskGb"].as_u64().unwrap_or(50),
                        ssh_user: "ubuntu".into(),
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
                        preinstall_docker: args["preinstallDocker"].as_bool().unwrap_or(true),
                    };
                    let created = provisioner::start_create_droplet(None, db.clone(), prov.clone(), req).await?;
                    let mut final_d = created.clone();
                    for _ in 0..120 {
                        tokio::time::sleep(Duration::from_secs(3)).await;
                        final_d = db.get_droplet(&created.id)?;
                        if final_d.status == DropletStatus::Running || final_d.status == DropletStatus::Error {
                            break;
                        }
                    }
                    if final_d.status != DropletStatus::Running {
                        return Err(CloudLabError::Provisioning(format!(
                            "Droplet '{}' failed to reach running state: {:?}",
                            droplet_name, final_d.status_message
                        )));
                    }
                    final_d
                }
            };

            // 2. Provision swapfile & verify host/LAN egress hardening
            let swap_msg = fullstack_deploy::provision_swapfile(db, &droplet.id, swap_gb).await?;
            let harden_msg = fullstack_deploy::apply_vm_security_hardening(db, &droplet.id).await?;

            // 3. Reuse or import project (Compose-first)
            let proj = match resolve_project(db, project_name) {
                Ok(existing) => existing,
                Err(_) => {
                    import_project_helper(
                        db,
                        &json!({
                            "name": project_name,
                            "sourceType": "folder",
                            "sourcePath": project_path,
                            "targetDropletId": droplet.id
                        }),
                    )
                    .await?
                }
            };

            // 4. Optional .env file load (with strict project containment validation)
            let mut env_loaded = 0usize;
            if let Some(env_fp) = args["envFilePath"].as_str() {
                if !env_fp.trim().is_empty() {
                    let safe_path = validation::validate_env_file_inside_project(&proj.source_path, env_fp)?;
                    let content = std::fs::read_to_string(&safe_path)?;
                    let mut vars = Vec::new();
                    for line in content.lines() {
                        let t = line.trim();
                        if t.is_empty() || t.starts_with('#') {
                            continue;
                        }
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
                    env_loaded = vars.len();
                    db.replace_project_env_vars(&proj.id, "production", &vars)?;
                }
            }

            // 5. Run Pre-Build Doctor & trigger detached deployment
            let doctor = fullstack_deploy::run_prebuild_doctor(db, &proj.id)?;
            let dep_rec = fullstack_deploy::start_project_deployment(
                None,
                db.clone(),
                dep_coord.clone(),
                proj.id.clone(),
                droplet.id.clone(),
                "production".into(),
            )
            .await?;

            let mut final_dep = dep_rec.clone();
            for _ in 0..360 {
                tokio::time::sleep(Duration::from_secs(5)).await;
                let list = db.list_project_deployments(Some(&proj.id))?;
                if let Some(cur) = list.into_iter().find(|d| d.id == dep_rec.id) {
                    final_dep = cur;
                    if matches!(final_dep.status.as_str(), "running" | "failed" | "cancelled") {
                        break;
                    }
                }
            }

            let preflight = fullstack_deploy::run_do_preflight_check(db, &droplet.id, Some(&proj.id)).await?;
            Ok(json!({
                "droplet": { "id": droplet.id, "name": droplet.name, "httpPort": droplet.http_port, "sshPort": droplet.ssh_port },
                "project": { "id": proj.id, "name": proj.name, "composeFile": proj.compose_file, "proxyMode": proj.proxy_mode },
                "swap": swap_msg,
                "hardening": harden_msg,
                "envVarsLoaded": env_loaded,
                "prebuildDoctor": doctor,
                "deployment": final_dep,
                "preflight": preflight
            }))
        }
        "cloudlab_cloudflare_zones" => {
            Ok(serde_json::to_value(cloudflare::list_cloudflare_zones(db).await?).unwrap())
        }
        "cloudlab_cloudflare_setup_tunnel" => {
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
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
                        v.get("port")?.as_u64()? as u16,
                    ))
                })
                .collect();
            let tun = cloudflare::setup_tunnel_on_droplet(db, &droplet.id, acc, zid, tname, hostnames.clone()).await?;
            if let Some((first_host, first_port)) = hostnames.first() {
                let _ = db.upsert_domain(&DomainRecord {
                    id: Uuid::new_v4().to_string(),
                    domain: first_host.clone(),
                    provider: "cloudflare".into(),
                    access_mode: "cloudflare_tunnel".into(),
                    project_id: None,
                    droplet_id: Some(droplet.id.clone()),
                    zone_id: Some(zid.to_string()),
                    tunnel_id: Some(tun.tunnel_id.clone()),
                    target_port: *first_port,
                    ssl_status: "cloudflare_edge".into(),
                    dns_status: "verified".into(),
                    routes_json: tun.hostnames_json.clone(),
                    created_at: Utc::now().to_rfc3339(),
                });
            }
            Ok(serde_json::to_value(tun).unwrap())
        }
        "cloudlab_tunnel_toggle" => {
            let q = args["dropletId"].as_str().unwrap_or_default();
            let target = resolve_droplet(db, q).map(|d| d.id).unwrap_or_else(|_| q.to_string());
            let enabled = args["enabled"].as_bool().unwrap_or(false);
            let tun = cloudflare::set_tunnel_enabled(db, &target, enabled).await?;
            Ok(serde_json::to_value(tun).unwrap())
        }
        "cloudlab_cloudflare_optimize_csp" => {
            let zid = args["zoneId"].as_str().unwrap_or_default();
            cloudflare::optimize_zone_for_strict_csp(db, zid).await
        }
        "cloudlab_domain_verify" => {
            let domain = args["domain"].as_str().unwrap_or_default();
            let did = args["dropletId"].as_str().and_then(|q| resolve_droplet(db, q).ok()).map(|d| d.id);
            let mode = args["accessMode"].as_str().unwrap_or("cloudflare_tunnel");
            Ok(serde_json::to_value(cloudflare::verify_domain_end_to_end(db, domain, did.as_deref(), mode).await?).unwrap())
        }
        "cloudlab_do_preflight" => {
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
            Ok(serde_json::to_value(fullstack_deploy::run_do_preflight_check(db, &droplet.id, None).await?).unwrap())
        }
        "cloudlab_provision_swapfile" => {
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
            let gb = args["sizeGb"].as_u64().unwrap_or(2) as u32;
            let msg = fullstack_deploy::provision_swapfile(db, &droplet.id, gb).await?;
            Ok(json!({ "message": msg }))
        }
        "cloudlab_test_reboot_recovery" => {
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
            Ok(serde_json::to_value(fullstack_deploy::test_reboot_recovery(db, &droplet.id).await?).unwrap())
        }
        "cloudlab_export_digitalocean_script" => {
            let proj = resolve_project(db, args["projectId"].as_str().unwrap_or_default())?;
            let script = fullstack_deploy::generate_do_export_script(db, &proj.id)?;
            Ok(json!({ "script": script }))
        }
        "cloudlab_dns_provider_records" => {
            let provider = args["provider"].as_str().unwrap_or("porkbun");
            let domain = args["domain"].as_str().unwrap_or_default();
            let action = args["action"].as_str().unwrap_or("list");
            match action {
                "list" => {
                    let recs = dns_providers::list_dns_records(db, provider, domain).await?;
                    Ok(serde_json::to_value(recs).unwrap())
                }
                "upsert" => {
                    let rtype = args["recordType"].as_str().unwrap_or("CNAME");
                    let name = args["name"].as_str().unwrap_or("@");
                    let content = args["content"].as_str().unwrap_or_default();
                    let ttl = args["ttl"].as_u64().unwrap_or(600) as u32;
                    let id = dns_providers::upsert_dns_record(db, provider, domain, rtype, name, content, ttl).await?;
                    Ok(json!({ "saved": true, "id": id }))
                }
                "delete" => {
                    let rid = args["recordId"].as_str().unwrap_or_default();
                    dns_providers::delete_dns_record(db, provider, domain, rid).await?;
                    Ok(json!({ "deleted": true }))
                }
                other => Err(CloudLabError::Validation(format!("Unknown action '{}'", other))),
            }
        }
        "cloudlab_manual_dns_guide" => {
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
                        v.get("port")?.as_u64()? as u16,
                    ))
                })
                .collect();
            let guide = dns_providers::build_manual_dns_guide(provider, root, mode, &hostnames, target)?;
            Ok(serde_json::to_value(guide).unwrap())
        }
        "cloudlab_provision_nginx_ssl" => {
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
                        v.get("port")?.as_u64()? as u16,
                    ))
                })
                .collect();
            let res = dns_providers::provision_domain_nginx_and_ssl(db, &droplet.id, root, &hostnames, enable_le, email).await?;
            Ok(serde_json::to_value(res).unwrap())
        }
        "cloudlab_setup_external_tunnel" => {
            let droplet = resolve_droplet(db, args["dropletId"].as_str().unwrap_or_default())?;
            let provider = args["provider"].as_str().unwrap_or("local_domain").to_string();
            let tname = args["name"].as_str().unwrap_or("tunnel").to_string();
            let port = args["targetPort"].as_u64().unwrap_or(80) as u16;
            let rec = tunnels::setup_external_tunnel(
                db,
                tunnels::SetupExternalTunnelParams {
                    droplet_id: droplet.id,
                    provider,
                    name: tname,
                    target_port: port,
                    custom_domain: args["customDomain"].as_str().map(str::to_string),
                    auth_token: None,
                    relay_host: args["relayHost"].as_str().map(str::to_string),
                    relay_user: args["relayUser"].as_str().map(str::to_string),
                    relay_remote_port: args["relayRemotePort"].as_u64().map(|p| p as u16),
                },
            )
            .await?;
            Ok(serde_json::to_value(rec).unwrap())
        }
        _ => Err(CloudLabError::Validation(format!(
            "Unknown MCP tool '{}'",
            name
        ))),
    }
}
