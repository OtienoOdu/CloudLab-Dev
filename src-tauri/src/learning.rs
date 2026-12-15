use crate::db::Database;
use crate::error::{AppResult, CloudLabError};
use crate::keys::load_private_key_for_droplet;
use crate::models::{DropletStatus, LearningProgressRecord, LessonValidationResult, ValidationCheckItem};
use crate::ssh;
use chrono::Utc;
use std::time::Duration;

/// Validate actual state INSIDE the target Ubuntu VM for Learning Lab lessons and Challenges.
pub async fn validate_lesson_or_challenge(
    db: &Database,
    droplet_id: &str,
    item_id: &str,
    item_type: &str,
    elapsed_secs: u64,
) -> AppResult<LessonValidationResult> {
    let droplet = db.get_droplet(droplet_id)?;
    if droplet.status != DropletStatus::Running {
        return Err(CloudLabError::Validation(format!(
            "Droplet '{}' must be running to validate Ubuntu state.",
            droplet.name
        )));
    }
    let key_id = droplet.ssh_key_id.as_deref().ok_or_else(|| {
        CloudLabError::Validation("Droplet requires a managed SSH key for live validation.".into())
    })?;

    let mut checks = Vec::new();

    match item_id {
        "linux-files" => {
            let out = run_probe(db, &droplet, key_id, "[ -d ~/cloudlab-practice ] && echo OK || echo MISS").await?;
            checks.push(ValidationCheckItem {
                label: "Directory ~/cloudlab-practice exists".into(),
                passed: out.trim() == "OK",
                detail: if out.trim() == "OK" { "Found ~/cloudlab-practice".into() } else { "Run: mkdir -p ~/cloudlab-practice".into() },
            });
            let out2 = run_probe(db, &droplet, key_id, "[ -f ~/cloudlab-practice/hello.txt ] && [ -s ~/cloudlab-practice/hello.txt ] && echo OK || echo MISS").await?;
            checks.push(ValidationCheckItem {
                label: "Non-empty file ~/cloudlab-practice/hello.txt exists".into(),
                passed: out2.trim() == "OK",
                detail: if out2.trim() == "OK" { "Verified file content".into() } else { "Create ~/cloudlab-practice/hello.txt with text inside".into() },
            });
        }
        "linux-permissions" => {
            let out = run_probe(db, &droplet, key_id, "stat -c '%a' ~/cloudlab-practice/deploy.sh 2>/dev/null || echo MISS").await?;
            let perms = out.trim();
            let ok = perms == "755" || perms == "700" || perms == "750";
            checks.push(ValidationCheckItem {
                label: "Executable script ~/cloudlab-practice/deploy.sh (chmod +x)".into(),
                passed: ok,
                detail: if ok { format!("Mode {} verified", perms) } else { format!("Current mode: {} (expected 755 or 700)", perms) },
            });
        }
        "admin-packages" => {
            let out = run_probe(db, &droplet, key_id, "command -v htop >/dev/null && command -v jq >/dev/null && echo OK || echo MISS").await?;
            checks.push(ValidationCheckItem {
                label: "Packages htop and jq installed via apt".into(),
                passed: out.trim() == "OK",
                detail: if out.trim() == "OK" { "Both htop and jq are installed".into() } else { "Run: sudo apt update && sudo apt install -y htop jq".into() },
            });
        }
        "web-nginx" | "challenge-first-website" => {
            let svc = run_probe(db, &droplet, key_id, "systemctl is-active nginx 2>/dev/null || echo inactive").await?;
            checks.push(ValidationCheckItem {
                label: "Nginx service is active".into(),
                passed: svc.trim() == "active",
                detail: format!("systemctl is-active nginx => {}", svc.trim()),
            });

            let html = run_probe(db, &droplet, key_id, "cat /var/www/html/index.html 2>/dev/null | head -c 500").await?;
            let customized = !html.trim().is_empty() && !html.contains("Welcome to nginx!");
            checks.push(ValidationCheckItem {
                label: "Custom HTML served from /var/www/html/index.html".into(),
                passed: customized,
                detail: if customized { "Custom index.html detected".into() } else { "Replace the default Nginx page in /var/www/html/index.html".into() },
            });

            let http_url = format!("http://127.0.0.1:{}", droplet.http_port);
            let http_ok = check_http_200(&http_url).await;
            checks.push(ValidationCheckItem {
                label: format!("Reachable from Windows browser at {}", http_url),
                passed: http_ok,
                detail: if http_ok { "HTTP 200 OK received on forwarded port".into() } else { format!("No HTTP 200 response at {}", http_url) },
            });
        }
        "docker-basics" | "challenge-docker-deploy" => {
            let dok = run_probe(db, &droplet, key_id, "command -v docker >/dev/null && sudo docker info >/dev/null 2>&1 && echo OK || echo MISS").await?;
            checks.push(ValidationCheckItem {
                label: "Docker Engine installed and daemon running".into(),
                passed: dok.trim() == "OK",
                detail: if dok.trim() == "OK" { "Docker daemon active".into() } else { "Install Docker and ensure docker.service is running".into() },
            });
            let running = run_probe(db, &droplet, key_id, "sudo docker ps -q | wc -l").await?;
            let count: u32 = running.trim().parse().unwrap_or(0);
            checks.push(ValidationCheckItem {
                label: "At least one container running".into(),
                passed: count >= 1,
                detail: format!("{} running container(s) detected", count),
            });
        }
        "db-postgres" => {
            let pg = run_probe(db, &droplet, key_id, "systemctl is-active postgresql 2>/dev/null || echo inactive").await?;
            checks.push(ValidationCheckItem {
                label: "PostgreSQL service is active".into(),
                passed: pg.trim() == "active",
                detail: format!("postgresql status: {}", pg.trim()),
            });
            let db_exists = run_probe(db, &droplet, key_id, "sudo -u postgres psql -tAc \"SELECT 1 FROM pg_database WHERE datname='cloudlab_db'\" 2>/dev/null || true").await?;
            checks.push(ValidationCheckItem {
                label: "Database 'cloudlab_db' created".into(),
                passed: db_exists.trim() == "1",
                detail: if db_exists.trim() == "1" { "Verified database cloudlab_db".into() } else { "Create database: sudo -u postgres createdb cloudlab_db".into() },
            });
        }
        "security-ufw" => {
            let ufw = run_probe(db, &droplet, key_id, "sudo ufw status 2>/dev/null || true").await?;
            let active = ufw.contains("Status: active");
            let ssh_allowed = ufw.contains("22/tcp") || ufw.contains("OpenSSH");
            checks.push(ValidationCheckItem {
                label: "UFW firewall enabled".into(),
                passed: active,
                detail: if active { "UFW Status: active".into() } else { "Enable with: sudo ufw allow 22/tcp && sudo ufw --force enable".into() },
            });
            checks.push(ValidationCheckItem {
                label: "SSH (22/tcp) allowed in UFW".into(),
                passed: ssh_allowed,
                detail: if ssh_allowed { "SSH rule verified".into() } else { "Add rule: sudo ufw allow 22/tcp".into() },
            });
        }
        "challenge-broken-server" => {
            let nginx_ok = run_probe(db, &droplet, key_id, "sudo nginx -t >/dev/null 2>&1 && systemctl is-active nginx 2>/dev/null || echo broken").await?;
            checks.push(ValidationCheckItem {
                label: "Nginx configuration valid & service active".into(),
                passed: nginx_ok.trim() == "active",
                detail: format!("Nginx status: {}", nginx_ok.trim()),
            });
            let perms_ok = run_probe(db, &droplet, key_id, "test -r /var/www/html/index.html && echo OK || echo DENIED").await?;
            checks.push(ValidationCheckItem {
                label: "Webroot /var/www/html/index.html is readable".into(),
                passed: perms_ok.trim() == "OK",
                detail: format!("Read permission check: {}", perms_ok.trim()),
            });
            let http_url = format!("http://127.0.0.1:{}", droplet.http_port);
            let http_ok = check_http_200(&http_url).await;
            checks.push(ValidationCheckItem {
                label: format!("Website responds HTTP 200 on {}", http_url),
                passed: http_ok,
                detail: if http_ok { "Site recovered and serving traffic!".into() } else { "Still unreachable — check UFW port 80 and Nginx logs".into() },
            });
        }
        _ => {
            // Generic connectivity check for informational or custom lessons
            let out = run_probe(db, &droplet, key_id, "hostname").await?;
            checks.push(ValidationCheckItem {
                label: "Connected to active Ubuntu Droplet".into(),
                passed: !out.trim().is_empty(),
                detail: format!("Verified host '{}'", out.trim()),
            });
        }
    }

    let passed = !checks.is_empty() && checks.iter().all(|c| c.passed);
    if passed {
        let _ = db.upsert_learning_progress(&LearningProgressRecord {
            item_id: item_id.to_string(),
            item_type: item_type.to_string(),
            completed: true,
            score: 100,
            elapsed_secs,
            completed_at: Some(Utc::now().to_rfc3339()),
        });
        let _ = db.log_activity(
            Some(&droplet.id),
            Some(&droplet.name),
            "learning_completed",
            "success",
            &format!("Passed live Ubuntu validation for '{}'", item_id),
            None,
        );
    }

    Ok(LessonValidationResult {
        lesson_id: item_id.to_string(),
        passed,
        checks,
    })
}

/// Deliberately inject realistic server faults inside the selected Ubuntu VM for the "Broken Server" challenge.
pub async fn inject_broken_server_scenario(db: &Database, droplet_id: &str) -> AppResult<String> {
    let droplet = db.get_droplet(droplet_id)?;
    if droplet.status != DropletStatus::Running {
        return Err(CloudLabError::Validation(
            "Start the target Droplet before launching the Broken Server scenario.".into(),
        ));
    }
    let key_id = droplet.ssh_key_id.as_deref().ok_or_else(|| {
        CloudLabError::Validation("Droplet requires a managed SSH key.".into())
    })?;

    let fault_script = r#"
sudo apt-get update -qq && sudo apt-get install -y -qq nginx ufw >/dev/null
echo '<h1>CloudLab Recovery Target — Fixed!</h1>' | sudo tee /var/www/html/index.html >/dev/null
# Fault 1: Break permissions on webroot index
sudo chmod 000 /var/www/html/index.html
# Fault 2: Introduce a deliberate missing semicolon syntax error in a drop-in site config
echo 'server { listen 8089; server_name broken.local; root /var/www/html }' | sudo tee /etc/nginx/conf.d/cloudlab-broken.conf >/dev/null
# Fault 3: Stop nginx
sudo systemctl stop nginx || true
# Fault 4: Ensure SSH stays allowed while denying port 80 in UFW
sudo ufw allow 22/tcp >/dev/null
sudo ufw deny 80/tcp >/dev/null
sudo ufw --force enable >/dev/null
echo "INJECTED"
"#;

    let kp = load_private_key_for_droplet(db, key_id)?;
    let out = ssh::exec_remote(
        &droplet.ssh_host,
        droplet.ssh_port,
        &droplet.ssh_user,
        kp,
        fault_script,
        180,
    )
    .await?;

    if !out.stdout.contains("INJECTED") {
        return Err(CloudLabError::Ssh(format!(
            "Failed to inject broken server scenario: {}",
            out.stderr
        )));
    }

    db.log_activity(
        Some(&droplet.id),
        Some(&droplet.name),
        "challenge_injected",
        "warning",
        &format!("Injected 'Broken Server' faults into {}", droplet.name),
        Some("Introduced Nginx config syntax error, stopped Nginx, blocked port 80 in UFW, and broke /var/www/html/index.html permissions."),
    )?;

    Ok("Faults injected! Connect via Terminal to diagnose Nginx, file permissions, and UFW.".into())
}

async fn run_probe(
    db: &Database,
    droplet: &crate::models::Droplet,
    key_id: &str,
    cmd: &str,
) -> AppResult<String> {
    let kp = load_private_key_for_droplet(db, key_id)?;
    let out = ssh::exec_remote(
        &droplet.ssh_host,
        droplet.ssh_port,
        &droplet.ssh_user,
        kp,
        cmd,
        20,
    )
    .await?;
    Ok(out.stdout)
}

async fn check_http_200(url: &str) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(4))
        .build()
    else {
        return false;
    };
    matches!(client.get(url).send().await, Ok(r) if r.status().is_success())
}
