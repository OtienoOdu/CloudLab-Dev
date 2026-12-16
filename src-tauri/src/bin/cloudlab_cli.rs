//! CloudLab Headless CLI (`cloudlab-cli`)
//!
//! Deterministic JSON CLI for any terminal-capable AI agent, shell script, or CI/CD pipeline.
//! Shares CloudLab's DPAPI-encrypted SQLite database and VirtualBox/SSH backend.

use cloudlab_lib::cloudflare;
use cloudlab_lib::crypto;
use cloudlab_lib::db::Database;
use cloudlab_lib::dns_providers;
use cloudlab_lib::fullstack_deploy::{self, DeploymentCoordinator};
use cloudlab_lib::keys;
use cloudlab_lib::models::{CreateDropletRequest, DropletStatus, ProjectEnvVar, ProjectRecord, ProjectServiceConfig};
use cloudlab_lib::platform;
use cloudlab_lib::projects;
use cloudlab_lib::provisioner::{self, ProvisionCoordinator};
use cloudlab_lib::ssh;
use cloudlab_lib::system;
use cloudlab_lib::tunnels;
use cloudlab_lib::validation;
use cloudlab_lib::vbox::VBoxEngine;
use chrono::Utc;
use serde_json::json;
use std::time::Duration;
use uuid::Uuid;

fn print_help() {
    println!(
        "CloudLab CLI v{} — Headless Automation for Local Ubuntu Droplets & Deployments\n\n\
USAGE:\n\
  cloudlab-cli diagnostics\n\
  cloudlab-cli droplet list\n\
  cloudlab-cli droplet create <name> [--vcpus 2] [--ram 4096] [--disk 40] [--docker] [--wait]\n\
  cloudlab-cli droplet exec <droplet> \"<linux-command>\" [--timeout 180]\n\
  cloudlab-cli harden <droplet>\n\
  cloudlab-cli project list\n\
  cloudlab-cli project import <name> <folder-path> [--droplet <name>]\n\
  cloudlab-cli project load-env <project> <env-file-path> [--env production]\n\
  cloudlab-cli project set-env <project> <KEY> <VALUE> [--env production] [--secret]\n\
  cloudlab-cli project doctor <project>\n\
  cloudlab-cli project deploy <project> <droplet> [--wait]\n\
  cloudlab-cli tunnel <pause|resume> <droplet>\n\
  cloudlab-cli tunnel external <droplet> <local_domain|tailscale_funnel|ngrok|pinggy|custom_relay> <name> [--port 80] [--domain example.com]\n\
  cloudlab-cli domain verify <domain> [--droplet <droplet>] [--mode cloudflare_tunnel|public_ip|local_domain]\n\
  cloudlab-cli domain dns-guide <provider> <domain> [--mode public_ip|ngrok|cloudflare_tunnel|local_domain] [--target <ip-or-cname>]\n\
  cloudlab-cli domain nginx-ssl <droplet> <domain> [--port 80] [--ssl] [--email admin@domain.com]\n\
  cloudlab-cli preflight <droplet>\n\
  cloudlab-cli swap <droplet> [size-gb]\n\
  cloudlab-cli reboot-test <droplet>",
        env!("CARGO_PKG_VERSION")
    );
}

fn find_droplet_id(db: &Database, query: &str) -> Result<String, String> {
    let list = db.list_droplets().map_err(|e| e.to_string())?;
    list.into_iter()
        .find(|d| d.id == query || d.name.eq_ignore_ascii_case(query))
        .map(|d| d.id)
        .ok_or_else(|| format!("Droplet '{}' not found", query))
}

fn find_project_id(db: &Database, query: &str) -> Result<String, String> {
    let list = db.list_projects().map_err(|e| e.to_string())?;
    list.into_iter()
        .find(|p| p.id == query || p.name.eq_ignore_ascii_case(query) || p.slug.eq_ignore_ascii_case(query))
        .map(|p| p.id)
        .ok_or_else(|| format!("Project '{}' not found", query))
}

fn flag_val(args: &[String], flag: &str) -> Option<String> {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| w[1].clone())
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "--help" || args[0] == "-h" {
        print_help();
        return;
    }

    let db = match Database::open(&platform::default_db_path()) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{{\"error\":\"{}\"}}", e);
            std::process::exit(1);
        }
    };

    let res: Result<serde_json::Value, String> = match args[0].as_str() {
        "diagnostics" => {
            let s = db.get_settings().map_err(|e| e.to_string());
            match s {
                Ok(settings) => {
                    let host = system::detect_host_system_info(&settings.vm_storage_dir);
                    let vbox = VBoxEngine::detect_status(&settings.vbox_manage_path).await;
                    Ok(serde_json::to_value(system::build_preflight_diagnostics(&db, host, vbox)).unwrap())
                }
                Err(e) => Err(e),
            }
        }
        "droplet" => match args.get(1).map(String::as_str) {
            Some("list") => db
                .list_droplets()
                .map(|d| serde_json::to_value(d).unwrap())
                .map_err(|e| e.to_string()),
            Some("create") => {
                let name = args.get(2).cloned().unwrap_or_else(|| "cli-droplet".into());
                let vcpus = flag_val(&args, "--vcpus").and_then(|v| v.parse().ok()).unwrap_or(2);
                let ram_mb = flag_val(&args, "--ram").and_then(|v| v.parse().ok()).unwrap_or(4096);
                let disk_gb = flag_val(&args, "--disk").and_then(|v| v.parse().ok()).unwrap_or(40);
                let wait = args.iter().any(|a| a == "--wait");
                let req = CreateDropletRequest {
                    name,
                    region: "nyc1".into(),
                    os_image_id: "ubuntu-24.04".into(),
                    plan_id: "custom".into(),
                    vcpus,
                    ram_mb,
                    disk_gb,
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
                    preinstall_docker: args.iter().any(|a| a == "--docker"),
                };
                let prov = ProvisionCoordinator::new();
                match provisioner::start_create_droplet(None, db.clone(), prov, req).await {
                    Ok(created) => {
                        if wait {
                            for _ in 0..120 {
                                tokio::time::sleep(Duration::from_secs(3)).await;
                                if let Ok(d) = db.get_droplet(&created.id) {
                                    if d.status == DropletStatus::Running || d.status == DropletStatus::Error {
                                        break;
                                    }
                                }
                            }
                        }
                        db.get_droplet(&created.id)
                            .map(|d| serde_json::to_value(d).unwrap())
                            .map_err(|e| e.to_string())
                    }
                    Err(e) => Err(e.to_string()),
                }
            }
            Some("exec") => {
                let q = args.get(2).map(String::as_str).unwrap_or("");
                let cmd = args.get(3).map(String::as_str).unwrap_or("uname -a");
                let timeout_secs = flag_val(&args, "--timeout")
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(180)
                    .clamp(5, 1800);
                match find_droplet_id(&db, q) {
                    Ok(did) => {
                        let d = db.get_droplet(&did).map_err(|e| e.to_string());
                        match d {
                            Ok(droplet) => {
                                let kid = droplet.ssh_key_id.as_deref().unwrap_or_default();
                                let secrets = db.list_all_secret_values();
                                match keys::load_private_key_for_droplet(&db, kid) {
                                    Ok(kp) => ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, kp, cmd, timeout_secs)
                                        .await
                                        .map(|o| json!({
                                            "exitCode": o.exit_code,
                                            "stdout": crypto::redact_secrets(&o.stdout, &secrets),
                                            "stderr": crypto::redact_secrets(&o.stderr, &secrets)
                                        }))
                                        .map_err(|e| e.to_string()),
                                    Err(e) => Err(e.to_string()),
                                }
                            }
                            Err(e) => Err(e),
                        }
                    }
                    Err(e) => Err(e),
                }
            }
            _ => Err("Unknown droplet subcommand. Try: list, create, exec".into()),
        },
        "harden" => {
            let q = args.get(1).map(String::as_str).unwrap_or("");
            match find_droplet_id(&db, q) {
                Ok(did) => fullstack_deploy::apply_vm_security_hardening(&db, &did)
                    .await
                    .map(|m| json!({"message": m}))
                    .map_err(|e| e.to_string()),
                Err(e) => Err(e),
            }
        }
        "tunnel" => {
            let action = args.get(1).map(String::as_str).unwrap_or("");
            if action == "external" {
                let dq = args.get(2).map(String::as_str).unwrap_or("");
                let prov = args.get(3).map(String::as_str).unwrap_or("local_domain").to_string();
                let name = args.get(4).map(String::as_str).unwrap_or("tunnel").to_string();
                let port: u16 = flag_val(&args, "--port").and_then(|v| v.parse().ok()).unwrap_or(80);
                let dom = flag_val(&args, "--domain");
                let relay_host = flag_val(&args, "--relay-host");
                let relay_user = flag_val(&args, "--relay-user");
                let relay_port = flag_val(&args, "--relay-port").and_then(|v| v.parse().ok());
                match find_droplet_id(&db, dq) {
                    Ok(did) => tunnels::setup_external_tunnel(
                        &db,
                        tunnels::SetupExternalTunnelParams {
                            droplet_id: did,
                            provider: prov,
                            name,
                            target_port: port,
                            custom_domain: dom,
                            auth_token: None,
                            relay_host,
                            relay_user,
                            relay_remote_port: relay_port,
                        },
                    )
                    .await
                    .map(|r| serde_json::to_value(r).unwrap())
                    .map_err(|e| e.to_string()),
                    Err(e) => Err(e),
                }
            } else {
                let q = args.get(2).map(String::as_str).unwrap_or("");
                let enabled = match action {
                    "resume" | "start" | "enable" => Ok(true),
                    "pause" | "stop" | "disable" => Ok(false),
                    _ => Err("Usage: cloudlab-cli tunnel <pause|resume|external> ...".to_string()),
                };
                match enabled {
                    Ok(en) => {
                        let target = find_droplet_id(&db, q).unwrap_or_else(|_| q.to_string());
                        cloudflare::set_tunnel_enabled(&db, &target, en)
                            .await
                            .map(|t| serde_json::to_value(t).unwrap())
                            .map_err(|e| e.to_string())
                    }
                    Err(e) => Err(e),
                }
            }
        }
        "project" => match args.get(1).map(String::as_str) {
            Some("list") => db
                .list_projects()
                .map(|p| serde_json::to_value(p).unwrap())
                .map_err(|e| e.to_string()),
            Some("import") => {
                let name = args.get(2).map(String::as_str).unwrap_or("my-app");
                let folder = args.get(3).map(String::as_str).unwrap_or("");
                let target_did = flag_val(&args, "--droplet").and_then(|q| find_droplet_id(&db, &q).ok());
                let exclusions = projects::default_exclusions();
                match projects::preview_folder(folder, &exclusions) {
                    Ok(pv) => {
                        let slug = projects::slugify_project_name(name);
                        let lf: Vec<String> = pv.detected_files.iter().map(|f| f.to_lowercase()).collect();
                        let compose_file = if lf.iter().any(|f| f.ends_with("docker-compose.prod.yml")) {
                            "docker-compose.prod.yml"
                        } else {
                            "docker-compose.yml"
                        };
                        let env_file_name = if compose_file == "docker-compose.prod.yml" { ".env.production" } else { ".env" };
                        let proxy_mode = if lf.iter().any(|f| f.ends_with("caddyfile")) { "app_managed" } else { "cloudlab_nginx" };
                        let pid = Uuid::new_v4().to_string();
                        let now = Utc::now().to_rfc3339();
                        let services: Vec<ProjectServiceConfig> = pv
                            .detected_services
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
                            description: "Imported via CloudLab CLI".into(),
                            source_type: "folder".into(),
                            source_path: folder.to_string(),
                            git_url: None,
                            git_branch: None,
                            git_commit: None,
                            target_droplet_id: target_did,
                            remote_base_dir: format!("/opt/cloudlab/projects/{}", slug),
                            exclusions,
                            compose_file: compose_file.into(),
                            env_file_name: env_file_name.into(),
                            proxy_mode: proxy_mode.into(),
                            build_timeout_secs: 1800,
                            status: "imported".into(),
                            last_deployed_at: None,
                            created_at: now.clone(),
                            updated_at: now,
                            services: services.clone(),
                        };
                        db.upsert_project(&rec)
                            .and_then(|_| db.replace_project_services(&pid, &services))
                            .and_then(|_| db.get_project(&pid))
                            .map(|p| serde_json::to_value(p).unwrap())
                            .map_err(|e| e.to_string())
                    }
                    Err(e) => Err(e.to_string()),
                }
            }
            Some("load-env") => {
                let pq = args.get(2).map(String::as_str).unwrap_or("");
                let fp = args.get(3).map(String::as_str).unwrap_or("");
                let env = flag_val(&args, "--env").unwrap_or_else(|| "production".into());
                match find_project_id(&db, pq).and_then(|pid| db.get_project(&pid).map_err(|e| e.to_string())) {
                    Ok(proj) => match validation::validate_env_file_inside_project(&proj.source_path, fp) {
                        Ok(safe_p) => match std::fs::read_to_string(&safe_p) {
                            Ok(content) => {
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
                                                environment: env.clone(),
                                                key,
                                                value: v.trim().to_string(),
                                                description: String::new(),
                                                required: true,
                                                is_secret: true,
                                            });
                                        }
                                    }
                                }
                                db.replace_project_env_vars(&proj.id, &env, &vars)
                                    .map(|_| json!({ "loadedCount": keys_only.len(), "environment": env, "keys": keys_only }))
                                    .map_err(|e| e.to_string())
                            }
                            Err(e) => Err(e.to_string()),
                        },
                        Err(e) => Err(e.to_string()),
                    },
                    Err(e) => Err(e),
                }
            }
            Some("set-env") => {
                let pq = args.get(2).map(String::as_str).unwrap_or("");
                let key = args.get(3).map(String::as_str).unwrap_or("");
                let val = args.get(4).map(String::as_str).unwrap_or("");
                let env = flag_val(&args, "--env").unwrap_or_else(|| "production".into());
                let is_secret = args.iter().any(|a| a == "--secret");
                match find_project_id(&db, pq) {
                    Ok(pid) => db
                        .upsert_project_env_var(&pid, &env, key, val, is_secret)
                        .map(|_| json!({ "key": key, "environment": env, "saved": true }))
                        .map_err(|e| e.to_string()),
                    Err(e) => Err(e),
                }
            }
            Some("doctor") => {
                let pq = args.get(2).map(String::as_str).unwrap_or("");
                match find_project_id(&db, pq) {
                    Ok(pid) => fullstack_deploy::run_prebuild_doctor(&db, &pid).map_err(|e| e.to_string()),
                    Err(e) => Err(e),
                }
            }
            Some("deploy") => {
                let pq = args.get(2).map(String::as_str).unwrap_or("");
                let dq = args.get(3).map(String::as_str).unwrap_or("");
                let wait = args.iter().any(|a| a == "--wait");
                match (find_project_id(&db, pq), find_droplet_id(&db, dq)) {
                    (Ok(pid), Ok(did)) => {
                        let coord = DeploymentCoordinator::new();
                        match fullstack_deploy::start_project_deployment(None, db.clone(), coord, pid.clone(), did, "production".into()).await {
                            Ok(rec) => {
                                if wait {
                                    for _ in 0..360 {
                                        tokio::time::sleep(Duration::from_secs(5)).await;
                                        if let Ok(list) = db.list_project_deployments(Some(&pid)) {
                                            if let Some(cur) = list.into_iter().find(|x| x.id == rec.id) {
                                                if matches!(cur.status.as_str(), "running" | "failed" | "cancelled") {
                                                    break;
                                                }
                                            }
                                        }
                                    }
                                }
                                let list = db.list_project_deployments(Some(&pid)).unwrap_or_default();
                                let final_rec = list.into_iter().find(|x| x.id == rec.id).unwrap_or(rec);
                                Ok(serde_json::to_value(final_rec).unwrap())
                            }
                            Err(e) => Err(e.to_string()),
                        }
                    }
                    (Err(e), _) | (_, Err(e)) => Err(e),
                }
            }
            _ => Err("Unknown project subcommand. Try: list, import, load-env, set-env, doctor, deploy".into()),
        },
        "domain" => match args.get(1).map(String::as_str) {
            Some("verify") => {
                let dom = args.get(2).map(String::as_str).unwrap_or("");
                let did = flag_val(&args, "--droplet").and_then(|q| find_droplet_id(&db, &q).ok());
                let mode = flag_val(&args, "--mode").unwrap_or_else(|| "cloudflare_tunnel".into());
                cloudflare::verify_domain_end_to_end(&db, dom, did.as_deref(), &mode)
                    .await
                    .map(|r| serde_json::to_value(r).unwrap())
                    .map_err(|e| e.to_string())
            }
            Some("dns-guide") => {
                let prov = args.get(2).map(String::as_str).unwrap_or("namecheap");
                let dom = args.get(3).map(String::as_str).unwrap_or("example.com");
                let mode = flag_val(&args, "--mode").unwrap_or_else(|| "public_ip".into());
                let target = flag_val(&args, "--target").unwrap_or_default();
                dns_providers::build_manual_dns_guide(prov, dom, &mode, &[(dom.to_string(), 80)], &target)
                    .map(|g| serde_json::to_value(g).unwrap())
                    .map_err(|e| e.to_string())
            }
            Some("nginx-ssl") => {
                let dq = args.get(2).map(String::as_str).unwrap_or("");
                let dom = args.get(3).map(String::as_str).unwrap_or("");
                let port: u16 = flag_val(&args, "--port").and_then(|v| v.parse().ok()).unwrap_or(80);
                let enable_ssl = args.iter().any(|a| a == "--ssl");
                let email = flag_val(&args, "--email");
                match find_droplet_id(&db, dq) {
                    Ok(did) => dns_providers::provision_domain_nginx_and_ssl(
                        &db,
                        &did,
                        dom,
                        &[(dom.to_string(), port)],
                        enable_ssl,
                        email.as_deref(),
                    )
                    .await
                    .map(|r| serde_json::to_value(r).unwrap())
                    .map_err(|e| e.to_string()),
                    Err(e) => Err(e),
                }
            }
            _ => Err("Unknown domain subcommand. Try: verify, dns-guide, nginx-ssl".into()),
        },
        "preflight" => {
            let q = args.get(1).map(String::as_str).unwrap_or("");
            match find_droplet_id(&db, q) {
                Ok(did) => fullstack_deploy::run_do_preflight_check(&db, &did, None)
                    .await
                    .map(|r| serde_json::to_value(r).unwrap())
                    .map_err(|e| e.to_string()),
                Err(e) => Err(e),
            }
        }
        "swap" => {
            let q = args.get(1).map(String::as_str).unwrap_or("");
            let gb = args.get(2).and_then(|v| v.parse().ok()).unwrap_or(2);
            match find_droplet_id(&db, q) {
                Ok(did) => fullstack_deploy::provision_swapfile(&db, &did, gb)
                    .await
                    .map(|m| json!({"message": m}))
                    .map_err(|e| e.to_string()),
                Err(e) => Err(e),
            }
        }
        "reboot-test" => {
            let q = args.get(1).map(String::as_str).unwrap_or("");
            match find_droplet_id(&db, q) {
                Ok(did) => fullstack_deploy::test_reboot_recovery(&db, &did)
                    .await
                    .map(|r| serde_json::to_value(r).unwrap())
                    .map_err(|e| e.to_string()),
                Err(e) => Err(e),
            }
        }
        _ => Err(format!("Unknown command '{}'. Run `cloudlab-cli --help`.", args[0])),
    };

    match res {
        Ok(val) => println!("{}", serde_json::to_string_pretty(&val).unwrap()),
        Err(err) => {
            eprintln!("{}", json!({ "error": err }));
            std::process::exit(1);
        }
    }
}
