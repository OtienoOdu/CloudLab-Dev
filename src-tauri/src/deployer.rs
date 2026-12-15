use crate::db::Database;
use crate::error::{AppResult, CloudLabError};
use crate::keys::load_private_key_for_droplet;
use crate::models::{CreateDeploymentRequest, DeploymentLogEvent, DeploymentRecord, DropletStatus, PortForward};
use crate::ssh;
use crate::system::{allocate_free_port, is_localhost_port_available};
use crate::validation::{validate_git_branch, validate_git_url, validate_port, validate_safe_label};
use crate::vbox::VBoxEngine;
use chrono::Utc;
use std::collections::HashSet;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

fn emit_dep_log(app: &AppHandle, deployment_id: &str, stage: &str, line: impl Into<String>, is_error: bool) {
    let _ = app.emit(
        "deployment-log",
        DeploymentLogEvent {
            deployment_id: deployment_id.to_string(),
            stage: stage.to_string(),
            line: line.into(),
            is_error,
            timestamp: Utc::now().to_rfc3339(),
        },
    );
}

/// Deploy an application strictly INSIDE the target Ubuntu Droplet over SSH.
/// Never executes build or runtime commands on the Windows host.
/// Marks the deployment as `running` ONLY after a real HTTP/TCP health check passes.
pub async fn start_deployment(
    app: AppHandle,
    db: Database,
    req: CreateDeploymentRequest,
) -> AppResult<DeploymentRecord> {
    let app_name = validate_safe_label(&req.name, "Application name")?;
    let slug = app_name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>();

    let repo_url = validate_git_url(&req.repo_url)?;
    let branch = validate_git_branch(&req.branch)?;
    validate_port(req.app_port, true)?;

    let droplet = db.get_droplet(&req.droplet_id)?;
    if droplet.status != DropletStatus::Running {
        return Err(CloudLabError::Deployment(format!(
            "Droplet '{}' must be running before deploying (current status: {}).",
            droplet.name,
            droplet.status.as_str()
        )));
    }

    let key_id = droplet.ssh_key_id.clone().ok_or_else(|| {
        CloudLabError::Deployment("Droplet has no managed SSH key for automated deployment.".into())
    })?;
    // Verify private key can be loaded before starting
    let _ = load_private_key_for_droplet(&db, &key_id)?;

    // Ensure host port forwarding exists for this app_port
    let settings = db.get_settings()?;
    let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;

    let existing_pf = droplet
        .port_forwards
        .iter()
        .find(|p| p.guest_port == req.app_port);

    let host_port = if let Some(pf) = existing_pf {
        pf.host_port
    } else {
        let reserved: HashSet<u16> = db.list_used_host_ports()?.into_iter().collect();
        let chosen = if let Some(hp) = req.host_port {
            validate_port(hp, false)?;
            if reserved.contains(&hp) || !is_localhost_port_available(hp) {
                return Err(CloudLabError::PortConflict(format!(
                    "Host port {} is already in use.",
                    hp
                )));
            }
            hp
        } else {
            allocate_free_port(req.app_port.max(3000), &reserved).ok_or_else(|| {
                CloudLabError::PortConflict("Unable to allocate free host port for deployment.".into())
            })?
        };
        let pf = PortForward {
            id: Uuid::new_v4().to_string(),
            droplet_id: droplet.id.clone(),
            name: format!("app-{}", &slug.chars().take(16).collect::<String>()),
            protocol: "tcp".into(),
            host_ip: "127.0.0.1".into(),
            host_port: chosen,
            guest_port: req.app_port,
        };
        vbox.add_port_forward(&droplet.vbox_name, true, &pf).await?;
        db.add_port_forward(&pf)?;
        chosen
    };

    let dep_id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    let env_keys: Vec<String> = req.env_vars.iter().map(|(k, _)| k.clone()).collect();
    let health_url = format!("http://127.0.0.1:{}", host_port);

    let record = DeploymentRecord {
        id: dep_id.clone(),
        droplet_id: droplet.id.clone(),
        droplet_name: droplet.name.clone(),
        name: app_name.clone(),
        runtime: req.runtime.clone(),
        repo_url: repo_url.clone(),
        branch: branch.clone(),
        build_command: req.build_command.clone(),
        start_command: req.start_command.clone(),
        app_port: req.app_port,
        host_port,
        env_keys,
        status: "deploying".into(),
        health_url: health_url.clone(),
        last_error: None,
        created_at: now.clone(),
        updated_at: now,
    };

    db.upsert_deployment(&record)?;
    db.log_activity(
        Some(&droplet.id),
        Some(&droplet.name),
        "deployment_started",
        "info",
        &format!("Started deploying '{}' to {}", app_name, droplet.name),
        Some(&format!("Runtime: {} · Branch: {}", req.runtime, branch)),
    )?;

    let mut rec_bg = record.clone();
    let env_vars = req.env_vars.clone();
    let pkg_mgr = req.package_manager.clone().unwrap_or_else(|| "npm".into());

    tokio::spawn(async move {
        let res = execute_guest_deployment(
            &app,
            &db,
            &droplet,
            &key_id,
            &rec_bg,
            &slug,
            &pkg_mgr,
            &env_vars,
        )
        .await;

        match res {
            Ok(()) => {
                rec_bg.status = "running".into();
                rec_bg.last_error = None;
                rec_bg.updated_at = Utc::now().to_rfc3339();
                let _ = db.upsert_deployment(&rec_bg);
                emit_dep_log(
                    &app,
                    &rec_bg.id,
                    "ready",
                    format!("Deployment healthy and accessible at {}", rec_bg.health_url),
                    false,
                );
                let _ = db.log_activity(
                    Some(&droplet.id),
                    Some(&droplet.name),
                    "deployment_completed",
                    "success",
                    &format!("Deployed '{}' on {}", rec_bg.name, droplet.name),
                    Some(&format!("Accessible at {}", rec_bg.health_url)),
                );
            }
            Err(err) => {
                let err_msg = err.to_string();
                rec_bg.status = "failed".into();
                rec_bg.last_error = Some(err_msg.clone());
                rec_bg.updated_at = Utc::now().to_rfc3339();
                let _ = db.upsert_deployment(&rec_bg);
                emit_dep_log(&app, &rec_bg.id, "failed", &err_msg, true);
                let _ = db.log_activity(
                    Some(&droplet.id),
                    Some(&droplet.name),
                    "deployment_failed",
                    "error",
                    &format!("Deployment '{}' failed", rec_bg.name),
                    Some(&err_msg),
                );
            }
        }
    });

    Ok(record)
}

fn shell_escape(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

async fn run_step(
    app: &AppHandle,
    db: &Database,
    droplet: &crate::models::Droplet,
    key_id: &str,
    dep_id: &str,
    stage: &str,
    cmd: &str,
    timeout_secs: u64,
) -> AppResult<()> {
    let kp = load_private_key_for_droplet(db, key_id)?;
    let out = ssh::exec_remote(
        &droplet.ssh_host,
        droplet.ssh_port,
        &droplet.ssh_user,
        kp,
        cmd,
        timeout_secs,
    )
    .await?;

    for line in out.stdout.lines().take(60) {
        if !line.trim().is_empty() {
            emit_dep_log(app, dep_id, stage, line, false);
        }
    }
    if out.exit_code != 0 {
        for line in out.stderr.lines().take(40) {
            if !line.trim().is_empty() {
                emit_dep_log(app, dep_id, stage, line, true);
            }
        }
        return Err(CloudLabError::Deployment(format!(
            "Stage '{}' failed with exit code {}: {}",
            stage,
            out.exit_code,
            out.stderr.lines().last().unwrap_or("See deployment logs")
        )));
    }
    Ok(())
}

async fn execute_guest_deployment(
    app: &AppHandle,
    db: &Database,
    droplet: &crate::models::Droplet,
    key_id: &str,
    dep: &DeploymentRecord,
    slug: &str,
    pkg_mgr: &str,
    env_vars: &[(String, String)],
) -> AppResult<()> {
    let app_dir = format!("/home/{}/cloudlab-apps/{}", droplet.ssh_user, slug);

    // 1. Ensure git and runtime exist inside Ubuntu
    emit_dep_log(app, &dep.id, "cloning", "Checking prerequisites and cloning repository inside Ubuntu...", false);
    let runtime_install = match dep.runtime.as_str() {
        "node" => {
            let pm_cmd = match pkg_mgr {
                "pnpm" => "command -v pnpm >/dev/null || sudo npm install -g pnpm",
                "yarn" => "command -v yarn >/dev/null || sudo npm install -g yarn",
                _ => "true",
            };
            format!(
                "sudo flock -w 300 /var/lock/cloudlab-apt.lock bash -c 'command -v git >/dev/null || (DEBIAN_FRONTEND=noninteractive apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq -o DPkg::Lock::Timeout=120 git curl ca-certificates gnupg); command -v node >/dev/null || (mkdir -p /etc/apt/keyrings && curl -fsSL https://deb.nodesource.com/gpgkey/nodesource-repo.gpg.key | gpg --dearmor --yes -o /etc/apt/keyrings/nodesource.gpg && echo \"deb [signed-by=/etc/apt/keyrings/nodesource.gpg] https://deb.nodesource.com/node_20.x nodistro main\" > /etc/apt/sources.list.d/nodesource.list && DEBIAN_FRONTEND=noninteractive apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq -o DPkg::Lock::Timeout=120 nodejs)'; {}",
                pm_cmd
            )
        }
        "python" => "command -v git >/dev/null || (sudo apt-get update -qq && sudo apt-get install -y -qq git); \
                     command -v python3 >/dev/null && dpkg -s python3-venv >/dev/null 2>&1 || (sudo apt-get update -qq && sudo apt-get install -y -qq python3 python3-pip python3-venv)".into(),
        "docker" => "sudo flock -w 300 /var/lock/cloudlab-apt.lock bash -c 'command -v git >/dev/null || (DEBIAN_FRONTEND=noninteractive apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq -o DPkg::Lock::Timeout=120 git curl); command -v docker >/dev/null || (DEBIAN_FRONTEND=noninteractive apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq -o DPkg::Lock::Timeout=120 docker.io docker-compose-v2 && systemctl enable --now docker)' && sudo usermod -aG docker $USER".into(),
        _ => "command -v git >/dev/null || (sudo apt-get update -qq && sudo apt-get install -y -qq git)".into(),
    };
    run_step(app, db, droplet, key_id, &dep.id, "installing", &runtime_install, 300).await?;

    // 2. Clone / pull repository
    let clone_cmd = format!(
        "mkdir -p $(dirname {dir}) && rm -rf {dir} && git clone --depth 1 --branch {branch} {repo} {dir}",
        dir = shell_escape(&app_dir),
        branch = shell_escape(&dep.branch),
        repo = shell_escape(&dep.repo_url),
    );
    run_step(app, db, droplet, key_id, &dep.id, "cloning", &clone_cmd, 180).await?;

    // 3. Write .env file securely over SSH stdin (never via shell heredoc; values never logged!)
    let mut env_lines = String::new();
    env_lines.push_str(&format!("PORT={}\n", dep.app_port));
    for (k, v) in env_vars {
        if k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !k.is_empty() {
            env_lines.push_str(&format!("{}={}\n", k, v.replace('\n', "").replace('\r', "")));
        }
    }
    let kp = load_private_key_for_droplet(db, key_id)?;
    ssh::write_remote_file_secure(
        &droplet.ssh_host,
        droplet.ssh_port,
        &droplet.ssh_user,
        kp,
        &format!("{}/.env", app_dir),
        env_lines.as_bytes(),
        "600",
        false,
    )
    .await?;

    // 4. Install dependencies & Build
    if dep.runtime == "python" {
        emit_dep_log(app, &dep.id, "installing", "Creating Python venv and installing requirements...", false);
        let py_install = format!(
            "cd {dir} && python3 -m venv .venv && . .venv/bin/activate && ([ -f requirements.txt ] && pip install -q -r requirements.txt || true)",
            dir = shell_escape(&app_dir)
        );
        run_step(app, db, droplet, key_id, &dep.id, "installing", &py_install, 300).await?;
    } else if dep.runtime == "node" && dep.build_command.trim().is_empty() {
        let install_cmd = format!("cd {} && {} install", shell_escape(&app_dir), pkg_mgr);
        run_step(app, db, droplet, key_id, &dep.id, "installing", &install_cmd, 300).await?;
    }

    if !dep.build_command.trim().is_empty() {
        emit_dep_log(app, &dep.id, "building", format!("Running build command: {}", dep.build_command), false);
        let build_cmd = format!("cd {} && {}", shell_escape(&app_dir), dep.build_command);
        run_step(app, db, droplet, key_id, &dep.id, "building", &build_cmd, 300).await?;
    }

    // 5. Start application inside Ubuntu (Docker Compose / systemd service)
    emit_dep_log(app, &dep.id, "starting", "Starting application inside Ubuntu...", false);
    if dep.runtime == "docker" {
        let docker_cmd = if !dep.start_command.trim().is_empty() {
            format!("cd {} && sudo {}", shell_escape(&app_dir), dep.start_command)
        } else {
            format!(
                "cd {dir} && if [ -f docker-compose.yml ] || [ -f compose.yml ]; then sudo docker compose up -d --build; else sudo docker build -t cloudlab-{slug} . && sudo docker rm -f cloudlab-{slug} 2>/dev/null || true && sudo docker run -d --name cloudlab-{slug} --env-file .env -p {port}:{port} cloudlab-{slug}; fi",
                dir = shell_escape(&app_dir),
                slug = slug,
                port = dep.app_port
            )
        };
        run_step(app, db, droplet, key_id, &dep.id, "starting", &docker_cmd, 300).await?;
    } else {
        let exec_start = if dep.runtime == "python" {
            format!(
                "/bin/bash -lc {}",
                shell_escape(&format!(
                    "cd {} && set -a && . .env && set +a && . .venv/bin/activate && exec {}",
                    shell_escape(&app_dir),
                    dep.start_command
                ))
            )
        } else {
            format!(
                "/bin/bash -lc {}",
                shell_escape(&format!(
                    "cd {} && set -a && . .env && set +a && exec {}",
                    shell_escape(&app_dir),
                    dep.start_command
                ))
            )
        };
        let service_name = format!("cloudlab-app-{}", slug);
        let unit_content = format!(
            "[Unit]\nDescription=CloudLab Deployed App {name}\nAfter=network.target\n\n[Service]\nType=simple\nUser={user}\nWorkingDirectory={dir}\nExecStart={exec}\nNoNewPrivileges=true\nPrivateTmp=true\nRestart=on-failure\nRestartSec=3\n\n[Install]\nWantedBy=multi-user.target\n",
            name = dep.name.replace('\n', " "),
            user = droplet.ssh_user,
            dir = app_dir,
            exec = exec_start
        );
        let kp = load_private_key_for_droplet(db, key_id)?;
        ssh::write_remote_file_secure(
            &droplet.ssh_host,
            droplet.ssh_port,
            &droplet.ssh_user,
            kp,
            &format!("/etc/systemd/system/{}.service", service_name),
            unit_content.as_bytes(),
            "644",
            true,
        )
        .await?;
        let setup_svc = format!(
            "sudo systemctl daemon-reload && sudo systemctl enable {svc} && sudo systemctl restart {svc}",
            svc = service_name
        );
        run_step(app, db, droplet, key_id, &dep.id, "starting", &setup_svc, 60).await?;
    }

    // 6. Real Health Check on forwarded localhost port!
    emit_dep_log(
        app,
        &dep.id,
        "health_check",
        format!("Verifying live service response at {}...", dep.health_url),
        false,
    );

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()?;

    let mut healthy = false;
    for attempt in 1..=10 {
        tokio::time::sleep(Duration::from_secs(2)).await;
        match client.get(&dep.health_url).send().await {
            Ok(resp) if resp.status().as_u16() < 500 => {
                emit_dep_log(
                    app,
                    &dep.id,
                    "health_check",
                    format!("Health check passed (HTTP {}) on attempt {}.", resp.status().as_u16(), attempt),
                    false,
                );
                healthy = true;
                break;
            }
            _ => {
                if tokio::net::TcpStream::connect(("127.0.0.1", dep.host_port))
                    .await
                    .is_ok()
                {
                    emit_dep_log(
                        app,
                        &dep.id,
                        "health_check",
                        format!("TCP listener active on 127.0.0.1:{} (attempt {}).", dep.host_port, attempt),
                        false,
                    );
                    healthy = true;
                    break;
                }
            }
        }
    }

    if !healthy {
        return Err(CloudLabError::Deployment(format!(
            "Application did not respond on {} (guest port {}) within 20s. Inspect journalctl logs inside the VM.",
            dep.health_url, dep.app_port
        )));
    }

    Ok(())
}
