use crate::crypto;
use crate::db::Database;
use crate::error::{AppResult, CloudLabError};
use crate::keys::load_private_key_for_droplet;
use crate::models::{
    DeploymentLogEvent, DoPreflightCheckItem, DoPreflightResult, Droplet, DropletStatus,
    NginxConfigRequest, NginxRouteRule, NginxValidationResult, ProjectDeploymentRecord,
    ProjectEnvVar, ProjectRecord, ProjectServiceConfig,
};
use crate::projects::{parse_compose_host_bind_dirs, parse_compose_required_env_keys};
use crate::ssh;
use crate::transfer::{transfer_project_to_droplet, validate_remote_project_dir};
use crate::validation::{
    validate_compose_filename, validate_domain_name, validate_env_filename,
    validate_nginx_location, validate_nginx_proxy_target, validate_relative_subdir,
    validate_service_slug,
};
use crate::vbox::VBoxEngine;
use chrono::Utc;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::sync::{watch, Mutex};
use uuid::Uuid;

#[derive(Clone, Default)]
pub struct DeploymentCoordinator {
    cancellations: Arc<Mutex<HashMap<String, watch::Sender<bool>>>>,
}

impl DeploymentCoordinator {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn register(&self, deployment_id: &str) -> watch::Receiver<bool> {
        let (tx, rx) = watch::channel(false);
        self.cancellations
            .lock()
            .await
            .insert(deployment_id.to_string(), tx);
        rx
    }

    pub async fn cancel(&self, deployment_id: &str) -> bool {
        if let Some(tx) = self.cancellations.lock().await.get(deployment_id) {
            let _ = tx.send(true);
            return true;
        }
        false
    }

    pub async fn finish(&self, deployment_id: &str) {
        self.cancellations.lock().await.remove(deployment_id);
    }
}

fn emit_log(app: Option<&AppHandle>, dep_id: &str, stage: &str, line: impl Into<String>, is_error: bool) {
    let msg = line.into();
    if let Some(a) = app {
        let _ = a.emit(
            "deployment-log",
            DeploymentLogEvent {
                deployment_id: dep_id.to_string(),
                stage: stage.to_string(),
                line: msg,
                is_error,
                timestamp: Utc::now().to_rfc3339(),
            },
        );
    } else if is_error {
        tracing::warn!(deployment_id = %dep_id, stage = %stage, "{}", msg);
    } else {
        tracing::info!(deployment_id = %dep_id, stage = %stage, "{}", msg);
    }
}

fn shell_escape(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn check_cancelled(rx: &watch::Receiver<bool>) -> AppResult<()> {
    if *rx.borrow() {
        Err(CloudLabError::Cancelled)
    } else {
        Ok(())
    }
}

pub fn diagnose_failure(error_text: &str) -> String {
    let lower = error_text.to_lowercase();
    if lower.contains("cancelled") {
        "Deployment was cancelled by user.".into()
    } else if lower.contains("eaddrinuse") || lower.contains("address already in use") {
        "Port conflict detected inside Ubuntu. If your Docker Compose stack runs Caddy/Nginx on port 80, switch Proxy Mode to 'App-Managed (Caddy/Compose)' in Project Settings so CloudLab stops host Nginx first.".into()
    } else if lower.contains("nginx: [emerg]") || lower.contains("nginx -t") {
        "Nginx configuration syntax error. CloudLab automatically rolled back the previous Nginx config. Review your route directives in the Nginx tab.".into()
    } else if lower.contains("env file") || lower.contains(".env.production") {
        "Missing env_file referenced by Docker Compose. Set Env File Name to `.env.production` in Project Settings and save your environment variables before redeploying.".into()
    } else if lower.contains("module not found") || lower.contains("cannot find module") || lower.contains("modulenotfounderror") {
        "Missing dependency detected during build/start. Verify package.json or requirements.txt and check the Install Command for this service.".into()
    } else if lower.contains("killed") || lower.contains("out of memory") || lower.contains("oom") {
        "Out-of-memory kill during build! Run the DigitalOcean Pre-Flight Check and click 'Provision 2 GB Swapfile', or resize the Droplet to 6–8 GB RAM.".into()
    } else if lower.contains("timed out") {
        "Build timed out. Increase Build Timeout (e.g., 1800s for multi-container Docker builds) in Project Settings.".into()
    } else {
        "Inspect the raw error output above and check live systemd/Docker logs in the Logs tab.".into()
    }
}

pub fn generate_nginx_config(req: &NginxConfigRequest) -> String {
    if let Some(ref raw) = req.raw_override {
        if !raw.trim().is_empty() {
            return raw.clone();
        }
    }
    let clean_names: Vec<String> = req
        .server_names
        .iter()
        .filter_map(|n| validate_domain_name(n).ok())
        .collect();
    let server_names = if clean_names.is_empty() {
        "_".to_string()
    } else {
        clean_names.join(" ")
    };
    let safe_site = validate_service_slug(&req.site_name, "site name")
        .unwrap_or_else(|_| "site".into());

    let mut out = String::new();
    out.push_str("# Managed by CloudLab — validated via `nginx -t` before reload\n");
    out.push_str("server {\n");
    out.push_str(&format!("    listen {};\n", req.listen_port));
    out.push_str(&format!("    server_name {};\n\n", server_names));
    out.push_str(&format!("    client_max_body_size {}M;\n", req.max_body_mb.clamp(1, 500)));
    out.push_str("    gzip on;\n");
    out.push_str("    gzip_types text/plain text/css application/json application/javascript text/xml application/xml;\n\n");
    out.push_str(&format!(
        "    access_log /var/log/nginx/cloudlab-{}-access.log;\n",
        safe_site
    ));
    out.push_str(&format!(
        "    error_log /var/log/nginx/cloudlab-{}-error.log;\n\n",
        safe_site
    ));

    for route in &req.routes {
        let loc = validate_nginx_location(&route.path).unwrap_or_else(|_| "/".into());
        let target = match validate_nginx_proxy_target(&route.target_type, &route.target_value) {
            Ok(v) => v,
            Err(_) => continue,
        };
        out.push_str(&format!("    location {} {{\n", loc));
        if route.target_type == "static" {
            out.push_str(&format!("        root {};\n", target));
            out.push_str("        index index.html;\n");
            out.push_str("        try_files $uri $uri/ /index.html;\n");
        } else {
            out.push_str(&format!("        proxy_pass {};\n", target));
            out.push_str("        proxy_http_version 1.1;\n");
            out.push_str("        proxy_set_header Host $host;\n");
            out.push_str("        proxy_set_header X-Real-IP $remote_addr;\n");
            out.push_str("        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;\n");
            out.push_str("        proxy_set_header X-Forwarded-Proto $scheme;\n");
            out.push_str("        proxy_read_timeout 120s;\n");
            if route.websocket {
                out.push_str("        proxy_set_header Upgrade $http_upgrade;\n");
                out.push_str("        proxy_set_header Connection \"upgrade\";\n");
            }
        }
        out.push_str("    }\n\n");
    }

    out.push_str("}\n");
    out
}

pub async fn apply_nginx_config(
    db: &Database,
    req: &NginxConfigRequest,
) -> AppResult<NginxValidationResult> {
    let droplet = db.get_droplet(&req.droplet_id)?;
    if droplet.status != DropletStatus::Running {
        return Err(CloudLabError::Deployment(
            "Target Droplet must be running to configure Nginx.".into(),
        ));
    }
    let key_id = droplet.ssh_key_id.as_deref().ok_or_else(|| {
        CloudLabError::Deployment("Droplet requires a managed SSH key.".into())
    })?;

    let site_slug: String = req
        .site_name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' })
        .collect();
    let site_slug = validate_service_slug(&site_slug, "Nginx site slug")?;
    let config_text = generate_nginx_config(req);

    let kp = load_private_key_for_droplet(db, key_id)?;
    let _ = ssh::exec_remote(
        &droplet.ssh_host,
        droplet.ssh_port,
        &droplet.ssh_user,
        kp,
        "command -v nginx >/dev/null || sudo flock -w 300 /var/lock/cloudlab-apt.lock bash -c 'DEBIAN_FRONTEND=noninteractive apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq -o DPkg::Lock::Timeout=120 nginx'",
        180,
    )
    .await?;

    // Upload Nginx config securely via SSH stdin (never a shell heredoc!)
    let stage_path = format!("/tmp/cloudlab-nginx-{}.staged", site_slug);
    let kp = load_private_key_for_droplet(db, key_id)?;
    ssh::write_remote_file_secure(
        &droplet.ssh_host,
        droplet.ssh_port,
        &droplet.ssh_user,
        kp,
        &stage_path,
        config_text.as_bytes(),
        "644",
        false,
    )
    .await?;

    let apply_script = format!(
        r#"set -e
SITE="/etc/nginx/sites-available/cloudlab-{slug}"
LINK="/etc/nginx/sites-enabled/cloudlab-{slug}"
BAK="/tmp/cloudlab-nginx-{slug}.bak"
if [ -f "$SITE" ]; then sudo cp "$SITE" "$BAK"; else rm -f "$BAK"; fi
sudo rm -f /etc/nginx/sites-enabled/default
sudo install -m 644 "{stage}" "$SITE"
rm -f "{stage}"
sudo ln -sf "$SITE" "$LINK"
if sudo nginx -t 2>&1; then
  sudo systemctl enable --now nginx >/dev/null 2>&1 || true
  sudo systemctl reload nginx
  echo "CLOUDLAB_NGINX_APPLIED"
else
  if [ -f "$BAK" ]; then
    sudo cp "$BAK" "$SITE"
  else
    sudo rm -f "$LINK" "$SITE"
  fi
  echo "CLOUDLAB_NGINX_ROLLED_BACK"
  exit 1
fi"#,
        slug = site_slug,
        stage = stage_path
    );

    let kp = load_private_key_for_droplet(db, key_id)?;
    let out = ssh::exec_remote(
        &droplet.ssh_host,
        droplet.ssh_port,
        &droplet.ssh_user,
        kp,
        &apply_script,
        45,
    )
    .await?;

    let combined = format!("{}\n{}", out.stdout, out.stderr);
    let applied = combined.contains("CLOUDLAB_NGINX_APPLIED");
    let rolled_back = combined.contains("CLOUDLAB_NGINX_ROLLED_BACK");

    if applied {
        let _ = db.log_activity(
            Some(&droplet.id),
            Some(&droplet.name),
            "nginx_configured",
            "success",
            &format!("Validated and applied Nginx config for '{}'", site_slug),
            None,
        );
    }

    Ok(NginxValidationResult {
        valid: applied,
        applied,
        generated_config: config_text,
        test_output: combined.trim().to_string(),
        rolled_back,
    })
}

pub async fn start_project_deployment(
    app: Option<AppHandle>,
    db: Database,
    coordinator: DeploymentCoordinator,
    project_id: String,
    droplet_id: String,
    environment: String,
) -> AppResult<ProjectDeploymentRecord> {
    let project = db.get_project(&project_id)?;
    let droplet = db.get_droplet(&droplet_id)?;
    if droplet.status != DropletStatus::Running {
        return Err(CloudLabError::Deployment(format!(
            "Droplet '{}' is {}. Start it before deploying.",
            droplet.name,
            droplet.status.as_str()
        )));
    }
    let key_id = droplet.ssh_key_id.clone().ok_or_else(|| {
        CloudLabError::Deployment("Target Droplet has no managed SSH key.".into())
    })?;
    let _ = load_private_key_for_droplet(&db, &key_id)?;

    let dep_id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    let rec = ProjectDeploymentRecord {
        id: dep_id.clone(),
        project_id: project.id.clone(),
        droplet_id: droplet.id.clone(),
        environment: environment.clone(),
        status: "preparing".into(),
        stage: "prepare".into(),
        commit_ref: project.git_commit.clone(),
        diagnosis: None,
        error_message: None,
        started_at: now,
        finished_at: None,
    };

    db.upsert_project_deployment(&rec)?;
    db.update_project_status(&project.id, "deploying", None)?;
    db.log_activity(
        Some(&droplet.id),
        Some(&droplet.name),
        "project_deployment_started",
        "info",
        &format!("Started deploying project '{}' ({}) to {}", project.name, environment, droplet.name),
        None,
    )?;

    let cancel_rx = coordinator.register(&dep_id).await;
    let mut bg_rec = rec.clone();

    tokio::spawn(async move {
        let res = execute_fullstack_pipeline(
            app.as_ref(),
            &db,
            &project,
            &droplet,
            &key_id,
            &mut bg_rec,
            &cancel_rx,
        )
        .await;

        coordinator.finish(&bg_rec.id).await;

        match res {
            Ok(()) => {
                let done_at = Utc::now().to_rfc3339();
                bg_rec.status = "running".into();
                bg_rec.stage = "complete".into();
                bg_rec.finished_at = Some(done_at.clone());
                let _ = db.upsert_project_deployment(&bg_rec);
                let _ = db.update_project_status(&project.id, "running", Some(&done_at));
                emit_log(
                    app.as_ref(),
                    &bg_rec.id,
                    "complete",
                    format!(
                        "Project '{}' deployed and verified! Local access: http://localhost:{}",
                        project.name, droplet.http_port
                    ),
                    false,
                );
                let _ = db.log_activity(
                    Some(&droplet.id),
                    Some(&droplet.name),
                    "project_deployment_completed",
                    "success",
                    &format!("Project '{}' is live on {}", project.name, droplet.name),
                    Some(&format!("http://localhost:{}", droplet.http_port)),
                );
            }
            Err(err) => {
                let secrets = db.list_all_secret_values();
                let raw_err = crypto::redact_secrets(&err.to_string(), &secrets);
                let diag = diagnose_failure(&raw_err);
                bg_rec.status = if matches!(err, CloudLabError::Cancelled) {
                    "cancelled".into()
                } else {
                    "failed".into()
                };
                bg_rec.error_message = Some(raw_err.clone());
                bg_rec.diagnosis = Some(diag.clone());
                bg_rec.finished_at = Some(Utc::now().to_rfc3339());
                let _ = db.upsert_project_deployment(&bg_rec);
                let _ = db.update_project_status(&project.id, &bg_rec.status, None);
                emit_log(app.as_ref(), &bg_rec.id, "failed", &raw_err, true);
                emit_log(app.as_ref(), &bg_rec.id, "diagnosis", format!("Diagnosis: {}", diag), false);
                let _ = db.log_activity(
                    Some(&droplet.id),
                    Some(&droplet.name),
                    "project_deployment_failed",
                    "error",
                    &format!("Deployment {} for project '{}'", bg_rec.status, project.name),
                    Some(&raw_err),
                );
            }
        }
    });

    Ok(rec)
}

async fn run_ssh_streamed(
    app: Option<&AppHandle>,
    db: &Database,
    droplet: &Droplet,
    key_id: &str,
    dep_id: &str,
    stage: &str,
    cmd: &str,
    timeout_secs: u64,
    cancel_rx: &watch::Receiver<bool>,
) -> AppResult<String> {
    check_cancelled(cancel_rx)?;
    let kp = load_private_key_for_droplet(db, key_id)?;
    let secrets = db.list_all_secret_values();
    let app_c = app.cloned();
    let dep_c = dep_id.to_string();
    let stage_c = stage.to_string();
    let secrets_c = secrets.clone();

    let out = ssh::exec_remote_streaming(
        &droplet.ssh_host,
        droplet.ssh_port,
        &droplet.ssh_user,
        kp,
        cmd,
        timeout_secs,
        cancel_rx.clone(),
        move |line, is_err| {
            let safe_line = crypto::redact_secrets(line, &secrets_c);
            emit_log(app_c.as_ref(), &dep_c, &stage_c, safe_line, is_err);
        },
    )
    .await?;

    if out.exit_code != 0 {
        let last_err = crypto::redact_secrets(
            out.stderr.lines().last().unwrap_or("Command failed"),
            &secrets,
        );
        return Err(CloudLabError::Deployment(format!(
            "Stage '{}' exited with {}: {}",
            stage, out.exit_code, last_err
        )));
    }
    Ok(crypto::redact_secrets(&out.stdout, &secrets))
}

async fn execute_fullstack_pipeline(
    app: Option<&AppHandle>,
    db: &Database,
    project: &ProjectRecord,
    droplet: &Droplet,
    key_id: &str,
    rec: &mut ProjectDeploymentRecord,
    cancel_rx: &watch::Receiver<bool>,
) -> AppResult<()> {
    let remote_dir = validate_remote_project_dir(&project.remote_base_dir)?;
    let build_timeout = project.build_timeout_secs.clamp(120, 3600);

    // 0. If proxy_mode == "app_managed" (e.g., Caddy inside Docker Compose), free port 80/443 from host Nginx
    if project.proxy_mode == "app_managed" {
        emit_log(
            app,
            &rec.id,
            "prepare",
            "Proxy mode is App-Managed (Caddy/Compose) — stopping host Nginx to avoid port 80/443 collision...",
            false,
        );
        let _ = run_ssh_streamed(
            app,
            db,
            droplet,
            key_id,
            &rec.id,
            "prepare",
            "sudo systemctl stop nginx 2>/dev/null || true; sudo systemctl disable nginx 2>/dev/null || true",
            20,
            cancel_rx,
        )
        .await;
    }

    // 1. Transfer or Git clone/pull
    rec.status = "transferring".into();
    rec.stage = "transfer".into();
    let _ = db.upsert_project_deployment(rec);

    if project.source_type == "git" {
        let repo_url = project.git_url.as_deref().ok_or_else(|| {
            CloudLabError::Deployment("Project Git URL is missing.".into())
        })?;
        let branch = project.git_branch.as_deref().unwrap_or("main");
        emit_log(
            app,
            &rec.id,
            "transfer",
            format!("Cloning/updating Git repository ({}) inside Ubuntu...", branch),
            false,
        );
        let token_opt = db.get_secret(&format!("git_token_{}", project.id))?;
        let askpass_path = format!("/tmp/cloudlab-askpass-{}.sh", &rec.id[..8]);
        if let Some(tok) = token_opt {
            // Write GIT_ASKPASS helper over SSH stdin (never pass token in remote CLI args / /proc/cmdline!)
            let askpass_script = format!("#!/bin/sh\nprintf '%s\\n' {}\n", shell_escape(&tok));
            let kp = load_private_key_for_droplet(db, key_id)?;
            ssh::write_remote_file_secure(
                &droplet.ssh_host,
                droplet.ssh_port,
                &droplet.ssh_user,
                kp,
                &askpass_path,
                askpass_script.as_bytes(),
                "700",
                false,
            )
            .await?;
            let git_script = format!(
                "#!/usr/bin/env bash\nset -euo pipefail\ntrap 'rm -f {ask}' EXIT\n\
                 sudo flock -w 300 /var/lock/cloudlab-apt.lock bash -c 'command -v git >/dev/null || (DEBIAN_FRONTEND=noninteractive apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq -o DPkg::Lock::Timeout=120 git)'\n\
                 sudo mkdir -p {dir} && sudo chown -R {user}:{user} /opt/cloudlab\n\
                 export GIT_TERMINAL_PROMPT=0\nexport GIT_ASKPASS={ask}\n\
                 if [ -d {dir}/.git ]; then\n  cd {dir} && git fetch origin && git checkout {br} && git pull origin {br}\n\
                 else\n  rm -rf {dir}/* && git clone --branch {br} {url} {dir}\nfi\n",
                ask = shell_escape(&askpass_path),
                dir = shell_escape(&remote_dir),
                user = shell_escape(&droplet.ssh_user),
                br = shell_escape(branch),
                url = shell_escape(repo_url)
            );
            let run_path = format!("/tmp/cloudlab-git-{}.sh", &rec.id[..8]);
            let kp2 = load_private_key_for_droplet(db, key_id)?;
            ssh::write_remote_file_secure(
                &droplet.ssh_host,
                droplet.ssh_port,
                &droplet.ssh_user,
                kp2,
                &run_path,
                git_script.as_bytes(),
                "700",
                false,
            )
            .await?;
            let exec_git = format!("bash {p}; RC=$?; rm -f {p} {ask}; exit $RC", p = shell_escape(&run_path), ask = shell_escape(&askpass_path));
            run_ssh_streamed(app, db, droplet, key_id, &rec.id, "transfer", &exec_git, 300, cancel_rx).await?;
        } else {
            let git_cmd = format!(
                "sudo flock -w 300 /var/lock/cloudlab-apt.lock bash -c 'command -v git >/dev/null || (DEBIAN_FRONTEND=noninteractive apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq -o DPkg::Lock::Timeout=120 git)'; \
                 sudo mkdir -p {dir} && sudo chown -R {user}:{user} /opt/cloudlab; \
                 if [ -d {dir}/.git ]; then cd {dir} && git fetch origin && git checkout {br} && git pull origin {br}; else rm -rf {dir}/* && git clone --branch {br} {url} {dir}; fi",
                dir = shell_escape(&remote_dir),
                user = shell_escape(&droplet.ssh_user),
                br = shell_escape(branch),
                url = shell_escape(repo_url)
            );
            run_ssh_streamed(app, db, droplet, key_id, &rec.id, "transfer", &git_cmd, 300, cancel_rx).await?;
        }
    } else {
        emit_log(
            app,
            &rec.id,
            "transfer",
            format!("Streaming local project files to {} over SSH...", remote_dir),
            false,
        );
        let (count, bytes, sha) = transfer_project_to_droplet(
            app,
            db,
            droplet,
            &project.id,
            &project.slug,
            &project.source_type,
            &project.source_path,
            &remote_dir,
            &project.exclusions,
        )
        .await?;
        emit_log(
            app,
            &rec.id,
            "transfer",
            format!(
                "Transferred {} files ({:.2} MB) — SHA-256 verified ({}...).",
                count,
                bytes as f64 / (1024.0 * 1024.0),
                &sha[..12]
            ),
            false,
        );
    }

    check_cancelled(cancel_rx)?;

    // 2. Write protected .env AND custom env_file_name (e.g., .env.production) securely over SSH stdin (never heredoc!)
    let env_vars: Vec<ProjectEnvVar> =
        db.list_project_env_vars(&project.id, Some(&rec.environment))?;

    let mut env_body = String::new();
    for v in &env_vars {
        let key = v.key.trim();
        if !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            env_body.push_str(&format!("{}={}\n", key, v.value.replace('\n', "").replace('\r', "")));
        }
    }
    let env_fname = validate_env_filename(&project.env_file_name).unwrap_or_else(|_| ".env".into());

    if !env_body.is_empty() {
        emit_log(
            app,
            &rec.id,
            "configure",
            format!("Writing {} environment variable(s) to .env and {} (chmod 600, encrypted transfer)...", env_vars.len(), env_fname),
            false,
        );
        let kp = load_private_key_for_droplet(db, key_id)?;
        ssh::write_remote_file_secure(
            &droplet.ssh_host,
            droplet.ssh_port,
            &droplet.ssh_user,
            kp,
            &format!("{}/.env", remote_dir),
            env_body.as_bytes(),
            "600",
            false,
        )
        .await?;
        if env_fname != ".env" {
            let kp = load_private_key_for_droplet(db, key_id)?;
            ssh::write_remote_file_secure(
                &droplet.ssh_host,
                droplet.ssh_port,
                &droplet.ssh_user,
                kp,
                &format!("{}/{}", remote_dir, env_fname),
                env_body.as_bytes(),
                "600",
                false,
            )
            .await?;
        }
    }

    // 3. Provision services with detached systemd-run builds (immune to SSH drops) & real-time streamed output
    let mut nginx_routes: Vec<NginxRouteRule> = Vec::new();
    let mut health_targets: Vec<(String, u16, String)> = Vec::new();
    let compose_file = validate_compose_filename(&project.compose_file)
        .unwrap_or_else(|_| "docker-compose.yml".into());

    for svc in &project.services {
        check_cancelled(cancel_rx)?;
        let safe_sub = validate_relative_subdir(&svc.root_dir)?;
        let svc_dir = if safe_sub == "." {
            remote_dir.clone()
        } else {
            format!("{}/{}", remote_dir, safe_sub)
        };

        if svc_dir != remote_dir && !env_body.is_empty() {
            let kp = load_private_key_for_droplet(db, key_id)?;
            let _ = ssh::write_remote_file_secure(
                &droplet.ssh_host,
                droplet.ssh_port,
                &droplet.ssh_user,
                kp,
                &format!("{}/.env", svc_dir),
                env_body.as_bytes(),
                "600",
                false,
            )
            .await;
        }

        match svc.runtime.as_str() {
            "postgres" => {
                rec.status = "installing".into();
                rec.stage = "install".into();
                let _ = db.upsert_project_deployment(rec);
                emit_log(app, &rec.id, "install", "Ensuring PostgreSQL is installed (localhost-only)...", false);
                let db_name = validate_service_slug(&project.slug.replace('-', "_"), "database name")?;
                let pg_cmd = format!(
                    "sudo flock -w 300 /var/lock/cloudlab-apt.lock bash -c 'command -v psql >/dev/null || (DEBIAN_FRONTEND=noninteractive apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq -o DPkg::Lock::Timeout=120 postgresql)'; \
                     sudo systemctl enable --now postgresql; \
                     sudo -u postgres psql -tAc \"SELECT 1 FROM pg_database WHERE datname='{db}'\" | grep -q 1 || sudo -u postgres createdb '{db}'",
                    db = db_name
                );
                run_ssh_streamed(app, db, droplet, key_id, &rec.id, "install", &pg_cmd, 240, cancel_rx).await?;
            }
            "redis" => {
                emit_log(app, &rec.id, "install", "Ensuring Redis is installed (127.0.0.1 only)...", false);
                let redis_cmd = "sudo flock -w 300 /var/lock/cloudlab-apt.lock bash -c 'command -v redis-server >/dev/null || (DEBIAN_FRONTEND=noninteractive apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq -o DPkg::Lock::Timeout=120 redis-server)'; sudo systemctl enable --now redis-server";
                run_ssh_streamed(app, db, droplet, key_id, &rec.id, "install", redis_cmd, 240, cancel_rx).await?;
            }
            "docker" => {
                rec.status = "building".into();
                rec.stage = "build".into();
                let _ = db.upsert_project_deployment(rec);
                emit_log(
                    app,
                    &rec.id,
                    "build",
                    format!(
                        "Preparing Docker Engine & running detached Compose build ({}, COMPOSE_PARALLEL_LIMIT=2, timeout {}s)...",
                        compose_file, build_timeout
                    ),
                    false,
                );

                // Ensure signed Ubuntu docker.io + docker-compose-v2 packages (never curl | sudo sh!)
                let docker_prep = format!(
                    "sudo flock -w 300 /var/lock/cloudlab-apt.lock bash -c '\
                      command -v docker >/dev/null || (DEBIAN_FRONTEND=noninteractive apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq -o DPkg::Lock::Timeout=120 docker.io docker-compose-v2 && systemctl enable --now docker)\
                    ' && sudo usermod -aG docker {user} || true",
                    user = shell_escape(&droplet.ssh_user)
                );
                run_ssh_streamed(app, db, droplet, key_id, &rec.id, "install", &docker_prep, 300, cancel_rx).await?;

                // Auto-create safe /var/lib/... host bind directories declared in the Compose file
                let kp = load_private_key_for_droplet(db, key_id)?;
                if let Ok(cf_out) = ssh::exec_remote(
                    &droplet.ssh_host,
                    droplet.ssh_port,
                    &droplet.ssh_user,
                    kp,
                    &format!("cat {}/{}", shell_escape(&svc_dir), shell_escape(&compose_file)),
                    15,
                )
                .await
                {
                    let bind_dirs = parse_compose_host_bind_dirs(&cf_out.stdout);
                    if !bind_dirs.is_empty() {
                        let dirs_args: Vec<String> = bind_dirs.iter().map(|d| shell_escape(d)).collect();
                        emit_log(
                            app,
                            &rec.id,
                            "configure",
                            format!("Pre-creating Compose host data directories: {}", bind_dirs.join(", ")),
                            false,
                        );
                        let kp2 = load_private_key_for_droplet(db, key_id)?;
                        let _ = ssh::exec_remote(
                            &droplet.ssh_host,
                            droplet.ssh_port,
                            &droplet.ssh_user,
                            kp2,
                            &format!("sudo mkdir -p {}", dirs_args.join(" ")),
                            15,
                        )
                        .await;
                    }
                }

                // Launch build via a securely uploaded runner script (eliminates nested shell quoting!)
                let short_dep = &rec.id[..8];
                let unit_id = format!("cloudlab-dep-{}", short_dep);
                let log_file = format!("/var/log/cloudlab/{}.log", unit_id);
                let runner_script_path = format!("/var/log/cloudlab/{}-run.sh", unit_id);
                let runner_body = format!(
                    "#!/usr/bin/env bash\nset -euo pipefail\ncd {dir}\nCOMPOSE_PARALLEL_LIMIT=2 docker compose -f {cf} --env-file {ef} up -d --build > {log} 2>&1\n",
                    dir = shell_escape(&svc_dir),
                    cf = shell_escape(&compose_file),
                    ef = shell_escape(&env_fname),
                    log = shell_escape(&log_file),
                );
                let kp_prep = load_private_key_for_droplet(db, key_id)?;
                let _ = ssh::exec_remote(
                    &droplet.ssh_host,
                    droplet.ssh_port,
                    &droplet.ssh_user,
                    kp_prep,
                    "sudo mkdir -p /var/log/cloudlab",
                    15,
                )
                .await;
                let kp_script = load_private_key_for_droplet(db, key_id)?;
                ssh::write_remote_file_secure(
                    &droplet.ssh_host,
                    droplet.ssh_port,
                    &droplet.ssh_user,
                    kp_script,
                    &runner_script_path,
                    runner_body.as_bytes(),
                    "700",
                    true,
                )
                .await?;
                let launch_cmd = format!(
                    "sudo rm -f {log} && sudo systemctl reset-failed {u} 2>/dev/null || true; \
                     sudo systemd-run --unit={u} --remain-after-exit {runner}",
                    u = shell_escape(&unit_id),
                    log = shell_escape(&log_file),
                    runner = shell_escape(&runner_script_path),
                );
                let kp = load_private_key_for_droplet(db, key_id)?;
                let launched = ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, kp, &launch_cmd, 30).await?;
                if launched.exit_code != 0 {
                    return Err(CloudLabError::Deployment(format!(
                        "Failed to start detached build unit '{}': {}",
                        unit_id, launched.stderr
                    )));
                }

                // Poll detached unit & stream incremental log lines cleanly until completion or timeout
                let secrets = db.list_all_secret_values();
                let mut seen_lines: usize = 0;
                let deadline = tokio::time::Instant::now() + Duration::from_secs(build_timeout);
                loop {
                    if *cancel_rx.borrow() {
                        let kp_c = load_private_key_for_droplet(db, key_id)?;
                        let _ = ssh::exec_remote(
                            &droplet.ssh_host,
                            droplet.ssh_port,
                            &droplet.ssh_user,
                            kp_c,
                            &format!("sudo systemctl stop {}", shell_escape(&unit_id)),
                            15,
                        )
                        .await;
                        return Err(CloudLabError::Cancelled);
                    }
                    if tokio::time::Instant::now() > deadline {
                        return Err(CloudLabError::Deployment(format!(
                            "Detached Docker build '{}' exceeded timeout ({}s) — inspect {} inside Ubuntu.",
                            unit_id, build_timeout, log_file
                        )));
                    }
                    tokio::time::sleep(Duration::from_secs(4)).await;

                    let poll_cmd = format!(
                        "STATE=$(systemctl show {u} -p ActiveState -p SubState -p Result --value | tr '\\n' ' '); \
                         echo \"CLOUDLAB_UNIT_STATE:$STATE\"; \
                         if [ -f {log} ]; then tail -n +{next} {log} | head -n 120; fi",
                        u = shell_escape(&unit_id),
                        log = shell_escape(&log_file),
                        next = seen_lines + 1
                    );
                    if let Ok(kp_p) = load_private_key_for_droplet(db, key_id) {
                        if let Ok(poll_out) = ssh::exec_remote(
                            &droplet.ssh_host,
                            droplet.ssh_port,
                            &droplet.ssh_user,
                            kp_p,
                            &poll_cmd,
                            20,
                        )
                        .await
                        {
                            let mut unit_state_line = String::new();
                            for (idx, line) in poll_out.stdout.lines().enumerate() {
                                if idx == 0 && line.starts_with("CLOUDLAB_UNIT_STATE:") {
                                    unit_state_line = line.trim_start_matches("CLOUDLAB_UNIT_STATE:").trim().to_string();
                                    continue;
                                }
                                seen_lines += 1;
                                if !line.trim().is_empty() {
                                    let safe = crypto::redact_secrets(line, &secrets);
                                    emit_log(app, &rec.id, "build", safe, false);
                                }
                            }
                            let parts: Vec<&str> = unit_state_line.split_whitespace().collect();
                            let active = parts.first().copied().unwrap_or("");
                            let sub = parts.get(1).copied().unwrap_or("");
                            let result = parts.get(2).copied().unwrap_or("");
                            if sub == "exited" && result == "success" {
                                break;
                            }
                            if active == "failed" || (sub == "failed") || (active == "inactive" && !result.is_empty() && result != "success") {
                                return Err(CloudLabError::Deployment(format!(
                                    "Docker Compose build failed (unit {}, state: {}). Check logs above.",
                                    unit_id, unit_state_line
                                )));
                            }
                        }
                    }
                }

                if svc.port > 0 {
                    nginx_routes.push(NginxRouteRule {
                        path: svc.route_path.clone(),
                        target_type: "proxy".into(),
                        target_value: format!("http://127.0.0.1:{}", svc.port),
                        websocket: true,
                    });
                    health_targets.push((svc.name.clone(), svc.port, svc.health_path.clone()));
                }
            }
            _ => {
                deploy_native_or_static_service(
                    app,
                    db,
                    droplet,
                    key_id,
                    project,
                    svc,
                    &svc_dir,
                    build_timeout,
                    rec,
                    cancel_rx,
                    &mut nginx_routes,
                    &mut health_targets,
                )
                .await?;
            }
        }
    }

    // 4. Configure & Validate Nginx Reverse Proxy (ONLY when proxy_mode == "cloudlab_nginx")
    if project.proxy_mode != "app_managed" && !nginx_routes.is_empty() {
        rec.status = "configuring".into();
        rec.stage = "configure".into();
        let _ = db.upsert_project_deployment(rec);
        emit_log(app, &rec.id, "configure", "Generating and validating Nginx reverse proxy (`nginx -t`)...", false);

        nginx_routes.sort_by(|a, b| b.path.len().cmp(&a.path.len()));
        let domains = db.list_domains().unwrap_or_default();
        let server_names: Vec<String> = domains
            .into_iter()
            .filter(|d| d.project_id.as_deref() == Some(&project.id))
            .map(|d| d.domain)
            .collect();

        let nginx_res = apply_nginx_config(
            db,
            &NginxConfigRequest {
                droplet_id: droplet.id.clone(),
                site_name: project.slug.clone(),
                server_names,
                listen_port: 80,
                max_body_mb: 50,
                routes: nginx_routes,
                raw_override: None,
            },
        )
        .await?;

        if !nginx_res.applied {
            return Err(CloudLabError::Deployment(format!(
                "Nginx validation failed and was rolled back:\n{}",
                nginx_res.test_output
            )));
        }
        emit_log(app, &rec.id, "configure", "Nginx configuration validated and reloaded.", false);
    }

    // 5. Real Host-Header-Aware Health Checks
    rec.status = "health_check".into();
    rec.stage = "health_check".into();
    let _ = db.upsert_project_deployment(rec);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()?;

    let linked_domain = db
        .list_domains()
        .unwrap_or_default()
        .into_iter()
        .find(|d| d.project_id.as_deref() == Some(&project.id) || d.droplet_id.as_deref() == Some(&droplet.id))
        .map(|d| d.domain);

    let local_url = format!("http://127.0.0.1:{}", droplet.http_port);
    emit_log(
        app,
        &rec.id,
        "health_check",
        format!(
            "Checking live HTTP response at {}{}...",
            local_url,
            linked_domain
                .as_ref()
                .map(|h| format!(" (Host: {})", h))
                .unwrap_or_default()
        ),
        false,
    );

    let mut ok = false;
    for attempt in 1..=12 {
        check_cancelled(cancel_rx)?;
        tokio::time::sleep(Duration::from_secs(2)).await;
        let mut req_builder = client.get(&local_url);
        if let Some(ref host_hdr) = linked_domain {
            req_builder = req_builder.header("Host", host_hdr);
        }
        if let Ok(resp) = req_builder.send().await {
            if resp.status().as_u16() < 500 {
                emit_log(
                    app,
                    &rec.id,
                    "health_check",
                    format!("Health check passed (HTTP {}) on attempt {}.", resp.status().as_u16(), attempt),
                    false,
                );
                ok = true;
                break;
            }
        }
    }

    if !ok && !health_targets.is_empty() {
        return Err(CloudLabError::Deployment(format!(
            "Services started but {} did not return a healthy HTTP response within 20s.",
            local_url
        )));
    }

    Ok(())
}

async fn deploy_native_or_static_service(
    app: Option<&AppHandle>,
    db: &Database,
    droplet: &Droplet,
    key_id: &str,
    project: &ProjectRecord,
    svc: &ProjectServiceConfig,
    svc_dir: &str,
    build_timeout: u64,
    rec: &mut ProjectDeploymentRecord,
    cancel_rx: &watch::Receiver<bool>,
    nginx_routes: &mut Vec<NginxRouteRule>,
    health_targets: &mut Vec<(String, u16, String)>,
) -> AppResult<()> {
    rec.status = "installing".into();
    rec.stage = "install".into();
    let _ = db.upsert_project_deployment(rec);

    let runtime_prep = match svc.runtime.as_str() {
        "node" => "sudo flock -w 300 /var/lock/cloudlab-apt.lock bash -c 'command -v node >/dev/null || (DEBIAN_FRONTEND=noninteractive apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq -o DPkg::Lock::Timeout=120 ca-certificates curl gnupg && mkdir -p /etc/apt/keyrings && curl -fsSL https://deb.nodesource.com/gpgkey/nodesource-repo.gpg.key | gpg --dearmor --yes -o /etc/apt/keyrings/nodesource.gpg && echo \"deb [signed-by=/etc/apt/keyrings/nodesource.gpg] https://deb.nodesource.com/node_20.x nodistro main\" > /etc/apt/sources.list.d/nodesource.list && DEBIAN_FRONTEND=noninteractive apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq -o DPkg::Lock::Timeout=120 nodejs)'",
        "python" => "sudo flock -w 300 /var/lock/cloudlab-apt.lock bash -c 'command -v python3 >/dev/null && dpkg -s python3-venv >/dev/null 2>&1 || (DEBIAN_FRONTEND=noninteractive apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq -o DPkg::Lock::Timeout=120 python3 python3-pip python3-venv)'",
        "php" => "sudo flock -w 300 /var/lock/cloudlab-apt.lock bash -c 'command -v php >/dev/null || (DEBIAN_FRONTEND=noninteractive apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq -o DPkg::Lock::Timeout=120 php php-cli php-fpm composer)'",
        _ => "true",
    };
    run_ssh_streamed(app, db, droplet, key_id, &rec.id, "install", runtime_prep, 300, cancel_rx).await?;

    if svc.runtime == "python" {
        let venv_cmd = format!(
            "cd {dir} && python3 -m venv .venv && . .venv/bin/activate && {install}",
            dir = shell_escape(svc_dir),
            install = if svc.install_command.trim().is_empty() {
                "[ -f requirements.txt ] && pip install -q -r requirements.txt || true"
            } else {
                svc.install_command.trim()
            }
        );
        emit_log(app, &rec.id, "install", format!("Installing Python dependencies for '{}'...", svc.name), false);
        run_ssh_streamed(app, db, droplet, key_id, &rec.id, "install", &venv_cmd, build_timeout, cancel_rx).await?;
    } else if !svc.install_command.trim().is_empty() {
        emit_log(app, &rec.id, "install", format!("Running install for '{}': {}", svc.name, svc.install_command), false);
        let cmd = format!("cd {} && {}", shell_escape(svc_dir), svc.install_command);
        run_ssh_streamed(app, db, droplet, key_id, &rec.id, "install", &cmd, build_timeout, cancel_rx).await?;
    }

    if !svc.build_command.trim().is_empty() {
        rec.status = "building".into();
        rec.stage = "build".into();
        let _ = db.upsert_project_deployment(rec);
        emit_log(app, &rec.id, "build", format!("Building '{}': {}", svc.name, svc.build_command), false);
        let cmd = format!("cd {} && {}", shell_escape(svc_dir), svc.build_command);
        run_ssh_streamed(app, db, droplet, key_id, &rec.id, "build", &cmd, build_timeout, cancel_rx).await?;
    }

    if svc.deploy_method == "static" {
        let out_dir = if svc.output_dir.trim().is_empty() || svc.output_dir == "." {
            svc_dir.to_string()
        } else {
            format!("{}/{}", svc_dir, svc.output_dir.trim_matches('/'))
        };
        nginx_routes.push(NginxRouteRule {
            path: if svc.route_path.trim().is_empty() { "/".into() } else { svc.route_path.clone() },
            target_type: "static".into(),
            target_value: out_dir,
            websocket: false,
        });
        health_targets.push((svc.name.clone(), 80, "/".into()));
    } else if !svc.start_command.trim().is_empty() {
        rec.status = "starting".into();
        rec.stage = "start".into();
        let _ = db.upsert_project_deployment(rec);

        let safe_svc = validate_service_slug(&svc.name, "service name")?;
        let safe_proj = validate_service_slug(&project.slug, "project slug")?;
        let unit_name = format!("cloudlab-svc-{}-{}", safe_proj, safe_svc);

        // Prefer unprivileged cloudlab-app user (no sudo/docker access) when available in VM
        let kp_u = load_private_key_for_droplet(db, key_id)?;
        let has_app_user = ssh::exec_remote(
            &droplet.ssh_host,
            droplet.ssh_port,
            &droplet.ssh_user,
            kp_u,
            "id -u cloudlab-app >/dev/null 2>&1 && echo yes || echo no",
            10,
        )
        .await
        .map(|o| o.stdout.trim() == "yes")
        .unwrap_or(false);
        let run_user = if has_app_user { "cloudlab-app" } else { droplet.ssh_user.as_str() };
        if has_app_user {
            let kp_ch = load_private_key_for_droplet(db, key_id)?;
            let _ = ssh::exec_remote(
                &droplet.ssh_host,
                droplet.ssh_port,
                &droplet.ssh_user,
                kp_ch,
                &format!("sudo chown -R cloudlab-app:cloudlab-app {}", shell_escape(svc_dir)),
                15,
            )
            .await;
        }

        let inner_cmd = if svc.runtime == "python" {
            format!(
                "cd {} && ([ -f .env ] && set -a && . .env && set +a || true) && . .venv/bin/activate && exec {}",
                shell_escape(svc_dir),
                svc.start_command
            )
        } else {
            format!(
                "cd {} && ([ -f .env ] && set -a && . .env && set +a || true) && exec {}",
                shell_escape(svc_dir),
                svc.start_command
            )
        };
        let exec_start = format!("/bin/bash -lc {}", shell_escape(&inner_cmd));

        let unit = format!(
            "[Unit]\nDescription=CloudLab Service {proj}/{svc}\nAfter=network.target\n\n[Service]\nType=simple\nUser={user}\nWorkingDirectory={dir}\nExecStart={exec}\nNoNewPrivileges=true\nPrivateTmp=true\nProtectSystem=strict\nReadWritePaths={dir}\nRestart=on-failure\nRestartSec=3\n\n[Install]\nWantedBy=multi-user.target\n",
            proj = project.name.replace('\n', " "),
            svc = safe_svc,
            user = run_user,
            dir = svc_dir,
            exec = exec_start
        );

        let kp = load_private_key_for_droplet(db, key_id)?;
        ssh::write_remote_file_secure(
            &droplet.ssh_host,
            droplet.ssh_port,
            &droplet.ssh_user,
            kp,
            &format!("/etc/systemd/system/{}.service", unit_name),
            unit.as_bytes(),
            "644",
            true,
        )
        .await?;
        let setup_unit = format!(
            "sudo systemctl daemon-reload && sudo systemctl enable {u} && sudo systemctl restart {u}",
            u = unit_name
        );
        emit_log(app, &rec.id, "start", format!("Starting hardened systemd service '{}' (user: {})...", unit_name, run_user), false);
        run_ssh_streamed(app, db, droplet, key_id, &rec.id, "start", &setup_unit, 60, cancel_rx).await?;

        if svc.port > 0 {
            nginx_routes.push(NginxRouteRule {
                path: if svc.route_path.trim().is_empty() {
                    if svc.service_type == "backend" { "/api".into() } else { "/".into() }
                } else {
                    svc.route_path.clone()
                },
                target_type: "proxy".into(),
                target_value: format!("http://127.0.0.1:{}", svc.port),
                websocket: true,
            });
            health_targets.push((svc.name.clone(), svc.port, svc.health_path.clone()));
        }
    }

    Ok(())
}

pub async fn control_service(
    db: &Database,
    droplet_id: &str,
    project_slug: &str,
    service_name: &str,
    action: &str,
) -> AppResult<String> {
    let droplet = db.get_droplet(droplet_id)?;
    if droplet.status != DropletStatus::Running {
        return Err(CloudLabError::Deployment("Droplet is not running.".into()));
    }
    let key_id = droplet.ssh_key_id.as_deref().ok_or_else(|| {
        CloudLabError::Deployment("Droplet requires a managed SSH key.".into())
    })?;
    let safe_proj = validate_service_slug(project_slug, "project slug")?;
    let safe_svc = validate_service_slug(service_name, "service name")?;
    let unit = format!("cloudlab-svc-{}-{}", safe_proj, safe_svc);
    let cmd = match action {
        "start" => format!("sudo systemctl start {} && systemctl is-active {}", unit, unit),
        "stop" => format!("sudo systemctl stop {} && echo stopped", unit),
        "restart" => format!("sudo systemctl restart {} && systemctl is-active {}", unit, unit),
        "status" => format!("systemctl status {} --no-pager -n 15 || true", unit),
        "logs" => format!("sudo journalctl -u {} -n 120 --no-pager || true", unit),
        _ => return Err(CloudLabError::Validation("Unsupported service action.".into())),
    };
    let kp = load_private_key_for_droplet(db, key_id)?;
    let out = ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, kp, &cmd, 25).await?;
    Ok(if out.stdout.trim().is_empty() { out.stderr } else { out.stdout })
}

// ==================== DigitalOcean Pre-Flight Readiness Suite ====================

pub async fn run_do_preflight_check(
    db: &Database,
    droplet_id: &str,
    _project_id: Option<&str>,
) -> AppResult<DoPreflightResult> {
    let droplet = db.get_droplet(droplet_id)?;
    if droplet.status != DropletStatus::Running {
        return Err(CloudLabError::Validation("Start the Droplet before running DigitalOcean Pre-Flight checks.".into()));
    }
    let key_id = droplet.ssh_key_id.as_deref().ok_or_else(|| {
        CloudLabError::Validation("Droplet requires a managed SSH key.".into())
    })?;

    let probe = concat!(
        "echo '===SWAP==='; free -m | awk '/Swap:/ {print $2}'; ",
        "echo '===MEM==='; free -m | awk '/Mem:/ {print $2, $3, $7}'; ",
        "echo '===DISK==='; df -BG / | tail -n 1 | awk '{print $2, $4, $5}'; ",
        "echo '===DOCKER==='; systemctl is-enabled docker 2>/dev/null || echo disabled; ",
        "echo '===CFD==='; systemctl is-active cloudflared 2>/dev/null || echo inactive; ",
        "echo '===UFW==='; sudo ufw status 2>/dev/null | head -n 1 || echo 'Status: inactive'; ",
        "echo '===EGRESS==='; sudo iptables -L CLOUDLAB_EGRESS -n >/dev/null 2>&1 && echo active || echo inactive; ",
        "echo '===SOCK==='; sudo docker ps -q 2>/dev/null | xargs -r sudo docker inspect --format '{{.Name}}:{{range .Mounts}}{{.Source}} {{end}}' 2>/dev/null | grep '/var/run/docker.sock' || true; ",
        "echo '===EXPOSED==='; ss -tlnH | awk '{print $4}' | grep -E ':(5432|6379|3306|27017)$' || true"
    );

    let kp = load_private_key_for_droplet(db, key_id)?;
    let out = ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, kp, probe, 20).await?;

    let mut section = "";
    let mut swap_mb: u64 = 0;
    let mut mem_total: u64 = 0;
    let mut mem_avail: u64 = 0;
    let mut disk_avail = String::new();
    let mut disk_pct = String::new();
    let mut docker_enabled = String::new();
    let mut cfd_active = String::new();
    let mut ufw_line = String::new();
    let mut egress_active = String::new();
    let mut docker_sock_containers = Vec::new();
    let mut exposed_dbs = Vec::new();

    for line in out.stdout.lines() {
        let t = line.trim();
        if t.starts_with("===") && t.ends_with("===") {
            section = t;
            continue;
        }
        if t.is_empty() {
            continue;
        }
        match section {
            "===SWAP===" => swap_mb = t.parse().unwrap_or(0),
            "===MEM===" => {
                let p: Vec<&str> = t.split_whitespace().collect();
                if p.len() >= 3 {
                    mem_total = p[0].parse().unwrap_or(0);
                    mem_avail = p[2].parse().unwrap_or(0);
                }
            }
            "===DISK===" => {
                let p: Vec<&str> = t.split_whitespace().collect();
                if p.len() >= 3 {
                    disk_avail = p[1].to_string();
                    disk_pct = p[2].to_string();
                }
            }
            "===DOCKER===" => docker_enabled = t.to_string(),
            "===CFD===" => cfd_active = t.to_string(),
            "===UFW===" => ufw_line = t.to_string(),
            "===EGRESS===" => egress_active = t.to_string(),
            "===SOCK===" => {
                if let Some((cname, _)) = t.split_once(':') {
                    docker_sock_containers.push(cname.trim_start_matches('/').to_string());
                }
            }
            "===EXPOSED===" => {
                if !t.starts_with("127.0.0.1:") && !t.starts_with("[::1]:") {
                    exposed_dbs.push(t.to_string());
                }
            }
            _ => {}
        }
    }

    let mut checks = Vec::new();
    checks.push(DoPreflightCheckItem {
        id: "swap".into(),
        label: "Swapfile Configured (Prevents OOM during builds)".into(),
        status: if swap_mb >= 1024 { "pass".into() } else { "warn".into() },
        detail: if swap_mb >= 1024 {
            format!("{} MB swap active", swap_mb)
        } else {
            "No swapfile active — click 'Provision 2 GB Swapfile' to prevent OOM kills on 4–8 GB Droplets.".into()
        },
    });

    let mem_ok = mem_total > 0 && (mem_avail as f64 / mem_total as f64) > 0.15;
    checks.push(DoPreflightCheckItem {
        id: "memory".into(),
        label: "Memory Headroom".into(),
        status: if mem_ok { "pass".into() } else { "warn".into() },
        detail: format!("{} MB available of {} MB total", mem_avail, mem_total),
    });

    checks.push(DoPreflightCheckItem {
        id: "disk".into(),
        label: "Root Disk Free Space".into(),
        status: if disk_pct.trim_end_matches('%').parse::<u32>().unwrap_or(0) < 85 {
            "pass".into()
        } else {
            "fail".into()
        },
        detail: format!("{} free ({} used)", disk_avail, disk_pct),
    });

    checks.push(DoPreflightCheckItem {
        id: "docker_boot".into(),
        label: "Docker Boot Persistence".into(),
        status: if docker_enabled == "enabled" { "pass".into() } else { "warn".into() },
        detail: format!("docker.service: {}", docker_enabled),
    });

    // Fixed bug: previously `"Status: inactive".contains("active")` falsely passed!
    let ufw_active = ufw_line.contains("Status: active");
    checks.push(DoPreflightCheckItem {
        id: "ufw".into(),
        label: "Ubuntu Firewall (UFW)".into(),
        status: if ufw_active { "pass".into() } else { "warn".into() },
        detail: if ufw_active {
            "Status: active (inbound default deny)".into()
        } else {
            "Status: inactive — enable UFW or apply Host/LAN Hardening before exposing publicly.".into()
        },
    });

    checks.push(DoPreflightCheckItem {
        id: "egress_isolation".into(),
        label: "Host & Private LAN Egress Isolation".into(),
        status: if egress_active == "active" { "pass".into() } else { "warn".into() },
        detail: if egress_active == "active" {
            "Active (blocks VM & container egress to host 10.0.2.2 and RFC1918 LANs)".into()
        } else {
            "Inactive — apply Host/LAN Isolation so a compromised public app cannot pivot to Windows or LAN devices.".into()
        },
    });

    if !docker_sock_containers.is_empty() {
        checks.push(DoPreflightCheckItem {
            id: "docker_sock".into(),
            label: "Privileged Docker Socket Mount Advisory".into(),
            status: "warn".into(),
            detail: format!(
                "Container(s) mounting /var/run/docker.sock ({}) have root-equivalent VM privileges — keep Egress Isolation enabled.",
                docker_sock_containers.join(", ")
            ),
        });
    }

    checks.push(DoPreflightCheckItem {
        id: "db_exposure".into(),
        label: "Database & Redis Network Isolation".into(),
        status: if exposed_dbs.is_empty() { "pass".into() } else { "fail".into() },
        detail: if exposed_dbs.is_empty() {
            "No Postgres (5432), Redis (6379), MySQL (3306), or MongoDB (27017) listeners exposed on 0.0.0.0".into()
        } else {
            format!("Publicly bound DB ports found: {}", exposed_dbs.join(", "))
        },
    });

    checks.push(DoPreflightCheckItem {
        id: "tunnel".into(),
        label: "Cloudflare Tunnel Daemon".into(),
        status: if cfd_active == "active" { "pass".into() } else { "warn".into() },
        detail: format!("cloudflared: {}", cfd_active),
    });

    let ready = !checks.iter().any(|c| c.status == "fail");
    Ok(DoPreflightResult {
        ready_for_digitalocean: ready,
        checks,
        swap_mb,
    })
}

pub async fn provision_swapfile(db: &Database, droplet_id: &str, size_gb: u32) -> AppResult<String> {
    let droplet = db.get_droplet(droplet_id)?;
    let key_id = droplet.ssh_key_id.as_deref().ok_or_else(|| {
        CloudLabError::Validation("Droplet requires a managed SSH key.".into())
    })?;
    let gb = size_gb.clamp(1, 8);
    let cmd = format!(
        "if swapon --show | grep -q '/swapfile'; then echo 'Swapfile already active'; else \
         sudo fallocate -l {gb}G /swapfile && sudo chmod 600 /swapfile && sudo mkswap /swapfile && sudo swapon /swapfile && \
         (grep -q '/swapfile' /etc/fstab || echo '/swapfile none swap sw 0 0' | sudo tee -a /etc/fstab >/dev/null) && \
         echo 'Provisioned {gb} GB persistent swapfile'; fi",
        gb = gb
    );
    let kp = load_private_key_for_droplet(db, key_id)?;
    let out = ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, kp, &cmd, 60).await?;
    if out.exit_code != 0 {
        return Err(CloudLabError::Deployment(out.stderr));
    }
    Ok(out.stdout.trim().to_string())
}

pub async fn test_reboot_recovery(db: &Database, droplet_id: &str) -> AppResult<DoPreflightResult> {
    let droplet = db.get_droplet(droplet_id)?;
    let settings = db.get_settings()?;
    let vbox = VBoxEngine::resolve(&settings.vbox_manage_path)?;
    let key_id = droplet.ssh_key_id.as_deref().ok_or_else(|| {
        CloudLabError::Validation("Droplet requires a managed SSH key.".into())
    })?;

    vbox.reboot_vm(&droplet.vbox_name).await?;
    tokio::time::sleep(Duration::from_secs(10)).await;

    // Wait up to 90s for SSH to come back after reboot
    let mut recovered_ssh = false;
    for _ in 0..30 {
        tokio::time::sleep(Duration::from_secs(3)).await;
        if let Ok(kp) = load_private_key_for_droplet(db, key_id) {
            if let Ok(out) = ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, kp, "uptime -p", 6).await {
                if out.exit_code == 0 {
                    recovered_ssh = true;
                    break;
                }
            }
        }
    }

    if !recovered_ssh {
        return Err(CloudLabError::Deployment("VM did not recover SSH within 90s after reboot.".into()));
    }

    // Give Docker & systemd services 10s to finish boot recovery, then verify HTTP + preflight
    tokio::time::sleep(Duration::from_secs(10)).await;
    let mut res = run_do_preflight_check(db, droplet_id, None).await?;

    let linked_domain = db
        .list_domains()
        .unwrap_or_default()
        .into_iter()
        .find(|d| d.droplet_id.as_deref() == Some(droplet_id))
        .map(|d| d.domain);
    let client = reqwest::Client::builder().timeout(Duration::from_secs(5)).build()?;
    let url = format!("http://127.0.0.1:{}", droplet.http_port);
    let mut req_b = client.get(&url);
    if let Some(ref h) = linked_domain {
        req_b = req_b.header("Host", h);
    }
    let http_ok = matches!(req_b.send().await, Ok(r) if r.status().as_u16() < 500);
    res.checks.insert(
        0,
        DoPreflightCheckItem {
            id: "reboot_http".into(),
            label: "Post-Reboot Automatic App Recovery".into(),
            status: if http_ok { "pass".into() } else { "fail".into() },
            detail: if http_ok {
                format!("App automatically recovered at {} after full VM reboot!", url)
            } else {
                format!("App did not respond at {} after reboot (check restart: unless-stopped / systemd enable).", url)
            },
        },
    );
    res.ready_for_digitalocean = !res.checks.iter().any(|c| c.status == "fail");
    Ok(res)
}

pub fn generate_do_export_script(db: &Database, project_id: &str) -> AppResult<String> {
    let project = db.get_project(project_id)?;
    let env_vars = db.list_project_env_vars(project_id, Some("production"))?;
    let env_keys: Vec<String> = env_vars.iter().map(|v| format!("# {}=", v.key)).collect();

    let script = format!(
        r#"#!/usr/bin/env bash
# CloudLab DigitalOcean Production Deployment Script
# Project: {name} ({slug})
# Generated after local Ubuntu VirtualBox verification — contains NO secret values.
set -euo pipefail

echo "==> 1. Provisioning 2 GB persistent swapfile..."
if ! swapon --show | grep -q '/swapfile'; then
  sudo fallocate -l 2G /swapfile
  sudo chmod 600 /swapfile
  sudo mkswap /swapfile
  sudo swapon /swapfile
  echo '/swapfile none swap sw 0 0' | sudo tee -a /etc/fstab >/dev/null
fi

echo "==> 2. Configuring UFW firewall (SSH 22, HTTP 80, HTTPS 443)..."
sudo ufw allow 22/tcp
sudo ufw allow 80/tcp
sudo ufw allow 443/tcp
sudo ufw --force enable

echo "==> 3. Installing Docker Engine & Compose (signed Ubuntu apt packages)..."
if ! command -v docker >/dev/null 2>&1; then
  sudo apt-get update -qq
  sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq docker.io docker-compose-v2
  sudo systemctl enable --now docker
fi

echo "==> 4. Preparing project directory {remote_dir}..."
sudo mkdir -p {remote_dir}
sudo chown -R "$USER:$USER" /opt/cloudlab
cd {remote_dir}

# Populate {env_file} with your production secrets before starting:
# Required keys detected in CloudLab:
{env_keys}

echo "==> 5. Starting stack with {compose_file}..."
sudo docker compose -f {compose_file} --env-file {env_file} up -d --build
sudo docker compose -f {compose_file} ps
"#,
        name = project.name,
        slug = project.slug,
        remote_dir = project.remote_base_dir,
        env_file = project.env_file_name,
        compose_file = project.compose_file,
        env_keys = if env_keys.is_empty() {
            "# (add your .env keys here)".into()
        } else {
            env_keys.join("\n")
        }
    );
    Ok(script)
}

/// Apply persistent Host/LAN Egress Isolation + UFW + Docker log limits to any running Droplet.
pub async fn apply_vm_security_hardening(db: &Database, droplet_id: &str) -> AppResult<String> {
    let droplet = db.get_droplet(droplet_id)?;
    if droplet.status != DropletStatus::Running {
        return Err(CloudLabError::Validation("Droplet must be running to apply security hardening.".into()));
    }
    let key_id = droplet.ssh_key_id.as_deref().ok_or_else(|| {
        CloudLabError::Validation("Droplet requires a managed SSH key.".into())
    })?;

    let script = r#"#!/usr/bin/env bash
set -euo pipefail
WAN_IF=$(ip -o -4 route show to default | awk '{print $5; exit}')
[ -n "$WAN_IF" ] || WAN_IF="enp0s3"
sudo mkdir -p /etc/systemd/resolved.conf.d /etc/docker
printf "[Resolve]\nDNS=1.1.1.1 8.8.8.8\nFallbackDNS=9.9.9.9\n" | sudo tee /etc/systemd/resolved.conf.d/cloudlab-dns.conf >/dev/null
sudo systemctl restart systemd-resolved || true
printf '{\n  "log-driver": "json-file",\n  "log-opts": { "max-size": "10m", "max-file": "3" },\n  "max-concurrent-downloads": 3,\n  "max-concurrent-uploads": 2\n}\n' | sudo tee /etc/docker/daemon.json >/dev/null
cat <<'EGRESS_SCRIPT' | sudo tee /usr/local/sbin/cloudlab-egress-isolation.sh >/dev/null
#!/usr/bin/env bash
set -euo pipefail
WAN_IF=$(ip -o -4 route show to default | awk '{print $5; exit}')
[ -n "$WAN_IF" ] || WAN_IF="enp0s3"
iptables -N CLOUDLAB_EGRESS 2>/dev/null || iptables -F CLOUDLAB_EGRESS
iptables -D OUTPUT -o "$WAN_IF" -j CLOUDLAB_EGRESS 2>/dev/null || true
iptables -I OUTPUT 1 -o "$WAN_IF" -j CLOUDLAB_EGRESS
iptables -A CLOUDLAB_EGRESS -m conntrack --ctstate ESTABLISHED,RELATED -j RETURN
iptables -A CLOUDLAB_EGRESS -d 10.0.2.3/32 -p udp --dport 53 -j RETURN
iptables -A CLOUDLAB_EGRESS -d 10.0.2.3/32 -p tcp --dport 53 -j RETURN
iptables -A CLOUDLAB_EGRESS -p udp --dport 67:68 -j RETURN
iptables -A CLOUDLAB_EGRESS -d 10.0.2.2/32 -j DROP
iptables -A CLOUDLAB_EGRESS -d 10.0.0.0/8 -j DROP
iptables -A CLOUDLAB_EGRESS -d 172.16.0.0/12 -j DROP
iptables -A CLOUDLAB_EGRESS -d 192.168.0.0/16 -j DROP
iptables -A CLOUDLAB_EGRESS -d 169.254.0.0/16 -j DROP
iptables -A CLOUDLAB_EGRESS -j RETURN
if iptables -L DOCKER-USER >/dev/null 2>&1; then
  iptables -N CLOUDLAB_DOCKER_EGRESS 2>/dev/null || iptables -F CLOUDLAB_DOCKER_EGRESS
  iptables -D DOCKER-USER -o "$WAN_IF" -j CLOUDLAB_DOCKER_EGRESS 2>/dev/null || true
  iptables -I DOCKER-USER 1 -o "$WAN_IF" -j CLOUDLAB_DOCKER_EGRESS
  iptables -A CLOUDLAB_DOCKER_EGRESS -m conntrack --ctstate ESTABLISHED,RELATED -j RETURN
  iptables -A CLOUDLAB_DOCKER_EGRESS -d 10.0.2.3/32 -p udp --dport 53 -j RETURN
  iptables -A CLOUDLAB_DOCKER_EGRESS -d 10.0.2.3/32 -p tcp --dport 53 -j RETURN
  iptables -A CLOUDLAB_DOCKER_EGRESS -d 10.0.2.2/32 -j DROP
  iptables -A CLOUDLAB_DOCKER_EGRESS -d 10.0.0.0/8 -j DROP
  iptables -A CLOUDLAB_DOCKER_EGRESS -d 172.16.0.0/12 -j DROP
  iptables -A CLOUDLAB_DOCKER_EGRESS -d 192.168.0.0/16 -j DROP
  iptables -A CLOUDLAB_DOCKER_EGRESS -d 169.254.0.0/16 -j DROP
  iptables -A CLOUDLAB_DOCKER_EGRESS -j RETURN
fi
EGRESS_SCRIPT
sudo chmod 755 /usr/local/sbin/cloudlab-egress-isolation.sh
printf "[Unit]\nDescription=CloudLab Host & Private LAN Egress Isolation\nAfter=network-online.target docker.service\nWants=network-online.target\n[Service]\nType=oneshot\nRemainAfterExit=yes\nExecStart=/usr/local/sbin/cloudlab-egress-isolation.sh\n[Install]\nWantedBy=multi-user.target\n" | sudo tee /etc/systemd/system/cloudlab-egress-isolation.service >/dev/null
sudo systemctl daemon-reload
sudo systemctl enable --now cloudlab-egress-isolation.service
sudo ufw default deny incoming >/dev/null
sudo ufw default allow outgoing >/dev/null
sudo ufw allow 22/tcp >/dev/null
sudo ufw allow 80/tcp >/dev/null
sudo ufw allow 443/tcp >/dev/null
sudo ufw --force enable >/dev/null
echo "Applied UFW + Host/LAN Egress Isolation + Docker log limits"
"#;

    let kp = load_private_key_for_droplet(db, key_id)?;
    ssh::write_remote_file_secure(
        &droplet.ssh_host,
        droplet.ssh_port,
        &droplet.ssh_user,
        kp,
        "/tmp/cloudlab-harden.sh",
        script.as_bytes(),
        "700",
        false,
    )
    .await?;
    let kp = load_private_key_for_droplet(db, key_id)?;
    let out = ssh::exec_remote(
        &droplet.ssh_host,
        droplet.ssh_port,
        &droplet.ssh_user,
        kp,
        "bash /tmp/cloudlab-harden.sh && rm -f /tmp/cloudlab-harden.sh",
        45,
    )
    .await?;
    if out.exit_code != 0 {
        return Err(CloudLabError::Deployment(format!("Hardening failed: {}", out.stderr)));
    }
    let _ = db.log_activity(
        Some(&droplet.id),
        Some(&droplet.name),
        "vm_hardened",
        "success",
        &format!("Applied UFW & Host/LAN Egress Isolation on '{}'", droplet.name),
        None,
    );
    Ok(out.stdout.trim().to_string())
}

/// Fast local Pre-Build Doctor: catches missing required Compose env vars, React 19 `npm ci` peer
/// conflicts, and host bind-mounts BEFORE spending minutes building inside Docker.
pub fn run_prebuild_doctor(db: &Database, project_id: &str) -> AppResult<serde_json::Value> {
    let project = db.get_project(project_id)?;
    let env_vars = db.list_project_env_vars(project_id, Some("production"))?;
    let loaded_keys: std::collections::HashSet<String> = env_vars.iter().map(|v| v.key.clone()).collect();
    let mut warnings = Vec::new();
    let mut bind_dirs = Vec::new();
    let mut missing_env_keys = Vec::new();

    if project.source_type == "folder" {
        let root = std::path::Path::new(&project.source_path);
        let cf_path = root.join(&project.compose_file);
        if let Ok(cf_text) = std::fs::read_to_string(&cf_path) {
            for k in parse_compose_required_env_keys(&cf_text) {
                if !loaded_keys.contains(&k) {
                    missing_env_keys.push(k);
                }
            }
            bind_dirs = parse_compose_host_bind_dirs(&cf_text);
            if cf_text.contains("/var/run/docker.sock") {
                warnings.push("Compose mounts /var/run/docker.sock (root-equivalent inside VM). Ensure Host/LAN Egress Isolation is enabled.".to_string());
            }
        }
        // Check for React 19 + @testing-library/react@14 peer dependency trap with strict `npm ci`
        if let (Ok(pkg), Ok(df)) = (
            std::fs::read_to_string(root.join("package.json")),
            std::fs::read_to_string(root.join("Dockerfile")),
        ) {
            if pkg.contains("\"react\": \"^19")
                && pkg.contains("\"@testing-library/react\": \"^14")
                && df.contains("npm ci")
                && !df.contains("--legacy-peer-deps")
            {
                warnings.push("Detected React 19 + @testing-library/react 14 with `npm ci` in Dockerfile — add `--legacy-peer-deps` or upgrade @testing-library/react to v16+ to avoid ERESOLVE failures.".to_string());
            }
        }
    }

    Ok(serde_json::json!({
        "projectId": project.id,
        "composeFile": project.compose_file,
        "envFileName": project.env_file_name,
        "proxyMode": project.proxy_mode,
        "loadedEnvCount": loaded_keys.len(),
        "missingComposeEnvKeys": missing_env_keys,
        "autoCreatedBindDirs": bind_dirs,
        "warnings": warnings,
        "healthy": missing_env_keys.is_empty() && warnings.is_empty()
    }))
}
