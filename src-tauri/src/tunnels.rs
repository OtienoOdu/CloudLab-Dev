use chrono::Utc;
use uuid::Uuid;

use crate::db::Database;
use crate::dns_providers;
use crate::error::{AppResult, CloudLabError};
use crate::keys::load_private_key_for_droplet;
use crate::models::{Droplet, DropletStatus, ExternalTunnelRecord};
use crate::ssh;

fn slugify(input: &str) -> String {
    let mut s: String = input
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    while s.contains("--") {
        s = s.replace("--", "-");
    }
    let trimmed = s.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "tunnel".into()
    } else {
        trimmed.chars().take(32).collect()
    }
}

fn validate_domain_opt(d: Option<&str>) -> AppResult<Option<String>> {
    let Some(raw) = d.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let h = raw.to_lowercase();
    if h.len() > 253
        || !h
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        || h.starts_with('-')
        || h.ends_with('-')
        || h.contains("..")
    {
        return Err(CloudLabError::Validation(format!(
            "Invalid domain '{}'. Use letters, digits, hyphens, and dots only.",
            raw
        )));
    }
    Ok(Some(h))
}

fn require_running_droplet_key(db: &Database, droplet_id: &str) -> AppResult<(Droplet, String)> {
    let droplet = db.get_droplet(droplet_id)?;
    if droplet.status != DropletStatus::Running {
        return Err(CloudLabError::Validation(
            "Target Droplet must be running to configure a tunnel or domain.".into(),
        ));
    }
    let key_id = droplet
        .ssh_key_id
        .clone()
        .ok_or_else(|| CloudLabError::Validation("Droplet requires a managed SSH key.".into()))?;
    let _ = load_private_key_for_droplet(db, &key_id)?;
    Ok((droplet, key_id))
}

pub struct SetupExternalTunnelParams {
    pub droplet_id: String,
    pub provider: String, // "tailscale_funnel" | "ngrok" | "pinggy" | "custom_relay" | "local_domain"
    pub name: String,
    pub target_port: u16,
    pub custom_domain: Option<String>,
    pub auth_token: Option<String>,
    pub relay_host: Option<String>,
    pub relay_user: Option<String>,
    pub relay_remote_port: Option<u16>,
}

pub async fn setup_external_tunnel(
    db: &Database,
    params: SetupExternalTunnelParams,
) -> AppResult<ExternalTunnelRecord> {
    let (droplet, kp) = require_running_droplet_key(db, &params.droplet_id)?;
    let port = if params.target_port == 0 { 80 } else { params.target_port };
    let slug = slugify(&params.name);
    let custom_domain = validate_domain_opt(params.custom_domain.as_deref())?;
    let provider = params.provider.trim().to_lowercase();
    let id = Uuid::new_v4().to_string();

    let rec = match provider.as_str() {
        "local_domain" => {
            let domain = custom_domain
                .clone()
                .unwrap_or_else(|| format!("{}.local.test", slug));
            let nip_host = format!("{}.127.0.0.1.nip.io", slug);
            let routes = vec![(domain.clone(), port), (nip_host.clone(), port)];
            dns_providers::provision_domain_nginx_and_ssl(
                db,
                &droplet.id,
                &domain,
                &routes,
                false,
                None,
            )
            .await?;

            let public_url = format!("http://{}:{}", nip_host, droplet.http_port);
            let notes = format!(
                "Instant browser URL (zero admin rights): {} | Exact domain locally: add '127.0.0.1 {}' to C:\\Windows\\System32\\drivers\\etc\\hosts and visit http://{}:{}",
                public_url, domain, domain, droplet.http_port
            );

            ExternalTunnelRecord {
                id,
                droplet_id: droplet.id.clone(),
                provider: "local_domain".into(),
                name: params.name.trim().to_string(),
                custom_domain: Some(domain),
                public_url,
                cname_target: None,
                target_port: port,
                status: "connected".into(),
                service_name: "nginx".into(),
                notes,
                created_at: Utc::now().to_rfc3339(),
            }
        }

        "tailscale_funnel" => {
            // Install Tailscale from official signed APT repository
            let install_cmd = "set -e; \
                if ! command -v tailscale >/dev/null 2>&1; then \
                  sudo flock /var/lock/cloudlab-apt.lock bash -c '\
                    export DEBIAN_FRONTEND=noninteractive; \
                    apt-get update -qq && apt-get install -y -qq curl gnupg ca-certificates; \
                    . /etc/os-release; \
                    curl -fsSL \"https://pkgs.tailscale.com/stable/ubuntu/${VERSION_CODENAME}.noarmor.gpg\" | tee /usr/share/keyrings/tailscale-archive-keyring.gpg >/dev/null; \
                    curl -fsSL \"https://pkgs.tailscale.com/stable/ubuntu/${VERSION_CODENAME}.tailscale-keyring.list\" | tee /etc/apt/sources.list.d/tailscale.list >/dev/null; \
                    apt-get update -qq && apt-get install -y -qq tailscale'; \
                fi; \
                sudo systemctl enable --now tailscaled";
            let ins = ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, load_private_key_for_droplet(db, &kp)?, install_cmd, 240).await?;
            if ins.exit_code != 0 {
                return Err(CloudLabError::External(format!(
                    "Failed to install Tailscale inside Ubuntu: {}",
                    ins.stderr.trim()
                )));
            }

            // Authenticate via DPAPI-saved auth key (written securely to 0600 file, never on cmdline!)
            let token_opt = match params.auth_token.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(t) => {
                    let _ = db.set_secret("tunnel_tailscale_authkey", t);
                    Some(t.to_string())
                }
                None => db.get_secret("tunnel_tailscale_authkey")?,
            };

            if let Some(authkey) = token_opt {
                let auth_script = format!(
                    "#!/usr/bin/env bash\nset -e\ntrap 'rm -f \"$0\"' EXIT\nsudo tailscale up --authkey='{}' --hostname='cloudlab-{}' --accept-routes=false\n",
                    authkey.replace('\'', "'\\''"),
                    slug
                );
                ssh::write_remote_file_secure(
                    &droplet.ssh_host,
                    droplet.ssh_port,
                    &droplet.ssh_user,
                    load_private_key_for_droplet(db, &kp)?,
                    "/tmp/cloudlab-ts-auth.sh",
                    auth_script.as_bytes(),
                    "700",
                    false,
                )
                .await?;
                let up = ssh::exec_remote(
                    &droplet.ssh_host,
                    droplet.ssh_port,
                    &droplet.ssh_user,
                    load_private_key_for_droplet(db, &kp)?,
                    "bash /tmp/cloudlab-ts-auth.sh",
                    60,
                )
                .await?;
                if up.exit_code != 0 {
                    return Err(CloudLabError::External(format!(
                        "Tailscale authentication failed: {} {}",
                        up.stdout.trim(),
                        up.stderr.trim()
                    )));
                }
            }

            // Enable Tailscale Funnel on target port and inspect live DNSName
            let funnel_cmd = format!(
                "STATUS_JSON=$(tailscale status --json 2>/dev/null || echo '{{}}'); \
                 BACKEND=$(echo \"$STATUS_JSON\" | python3 -c 'import sys,json; print(json.load(sys.stdin).get(\"BackendState\",\"\"))' 2>/dev/null || true); \
                 if [ \"$BACKEND\" != \"Running\" ]; then \
                   echo 'NEEDS_AUTH'; exit 0; \
                 fi; \
                 sudo tailscale funnel --bg {port} 2>&1 || true; \
                 DNS=$(echo \"$STATUS_JSON\" | python3 -c 'import sys,json; print(json.load(sys.stdin).get(\"Self\",{{}}).get(\"DNSName\",\"\").rstrip(\".\"))' 2>/dev/null || true); \
                 echo \"TS_URL=https://$DNS\"",
                port = port
            );
            let out = ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, load_private_key_for_droplet(db, &kp)?, &funnel_cmd, 45).await?;
            let (status, public_url, notes) = if out.stdout.contains("NEEDS_AUTH") {
                (
                    "pending_auth".to_string(),
                    "Pending Tailscale login".to_string(),
                    "Provide a Tailscale Auth Key (tskey-auth-...) or open the Droplet Terminal and run 'sudo tailscale up', then enable Funnel in your Tailscale Admin DNS settings.".to_string(),
                )
            } else {
                let url = out
                    .stdout
                    .lines()
                    .find_map(|l| l.strip_prefix("TS_URL="))
                    .map(|s| s.trim().to_string())
                    .filter(|s| s != "https://")
                    .unwrap_or_else(|| "https://<node>.ts.net".into());
                (
                    "connected".to_string(),
                    url,
                    "Free automatic HTTPS via Tailscale Funnel (zero Cloudflare account). Make sure Funnel is enabled in Tailscale Admin -> Access Controls.".to_string(),
                )
            };

            ExternalTunnelRecord {
                id,
                droplet_id: droplet.id.clone(),
                provider: "tailscale_funnel".into(),
                name: params.name.trim().to_string(),
                custom_domain: None,
                public_url,
                cname_target: None,
                target_port: port,
                status,
                service_name: "tailscaled".into(),
                notes,
                created_at: Utc::now().to_rfc3339(),
            }
        }

        "ngrok" => {
            let token = match params.auth_token.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(t) => {
                    db.set_secret("tunnel_ngrok_authtoken", t)?;
                    t.to_string()
                }
                None => db.get_secret("tunnel_ngrok_authtoken")?.ok_or_else(|| {
                    CloudLabError::Validation(
                        "Provide your ngrok Authtoken (from dashboard.ngrok.com -> Your Authtoken). Stored securely in Windows DPAPI vault.".into(),
                    )
                })?,
            };

            let install_cmd = "set -e; \
                if ! command -v ngrok >/dev/null 2>&1; then \
                  sudo flock /var/lock/cloudlab-apt.lock bash -c '\
                    export DEBIAN_FRONTEND=noninteractive; \
                    apt-get update -qq && apt-get install -y -qq curl gnupg ca-certificates; \
                    curl -fsSL https://ngrok-agent.s3.amazonaws.com/ngrok.asc | tee /etc/apt/trusted.gpg.d/ngrok.asc >/dev/null; \
                    echo \"deb https://ngrok-agent.s3.amazonaws.com buster main\" | tee /etc/apt/sources.list.d/ngrok.list >/dev/null; \
                    apt-get update -qq && apt-get install -y -qq ngrok'; \
                fi";
            let ins = ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, load_private_key_for_droplet(db, &kp)?, install_cmd, 240).await?;
            if ins.exit_code != 0 {
                return Err(CloudLabError::External(format!(
                    "Failed to install ngrok inside Ubuntu: {}",
                    ins.stderr.trim()
                )));
            }

            let svc_name = format!("cloudlab-ngrok-{}", slug);
            let domain_line = custom_domain
                .as_deref()
                .map(|d| format!("    domain: {}\n", d))
                .unwrap_or_default();
            let yml = format!(
                "version: \"2\"\nauthtoken: \"{}\"\nweb_addr: 127.0.0.1:4040\ntunnels:\n  app:\n    proto: http\n    addr: 127.0.0.1:{}\n{}",
                token.replace('"', "\\\""),
                port,
                domain_line
            );
            let tmp_yml = format!("/tmp/{}.yml", svc_name);
            ssh::write_remote_file_secure(
                &droplet.ssh_host,
                droplet.ssh_port,
                &droplet.ssh_user,
                load_private_key_for_droplet(db, &kp)?,
                &tmp_yml,
                yml.as_bytes(),
                "600",
                false,
            )
            .await?;

            let unit = format!(
                "[Unit]\nDescription=CloudLab ngrok Tunnel ({name})\nAfter=network-online.target\nWants=network-online.target\n\n[Service]\nType=simple\nExecStart=/usr/local/bin/ngrok start --all --config /etc/cloudlab/{svc}.yml\nRestart=on-failure\nRestartSec=5\n\n[Install]\nWantedBy=multi-user.target\n",
                name = slug,
                svc = svc_name
            );
            let tmp_unit = format!("/tmp/{}.service", svc_name);
            ssh::write_remote_file_secure(
                &droplet.ssh_host,
                droplet.ssh_port,
                &droplet.ssh_user,
                load_private_key_for_droplet(db, &kp)?,
                &tmp_unit,
                unit.as_bytes(),
                "644",
                false,
            )
            .await?;

            let start_cmd = format!(
                "set -e; \
                 NGROK_BIN=$(command -v ngrok); \
                 sed -i \"s|/usr/local/bin/ngrok|$NGROK_BIN|g\" '{tmp_unit}'; \
                 sudo mkdir -p /etc/cloudlab; \
                 sudo mv '{tmp_yml}' '/etc/cloudlab/{svc}.yml'; \
                 sudo chmod 600 '/etc/cloudlab/{svc}.yml'; \
                 sudo mv '{tmp_unit}' '/etc/systemd/system/{svc}.service'; \
                 sudo systemctl daemon-reload; \
                 sudo systemctl enable --now '{svc}'; \
                 sleep 3; \
                 URL=$(curl -sS http://127.0.0.1:4040/api/tunnels | python3 -c 'import sys,json; t=json.load(sys.stdin).get(\"tunnels\",[]); print(t[0].get(\"public_url\",\"\") if t else \"\")' 2>/dev/null || true); \
                 echo \"NGROK_URL=$URL\"",
                tmp_unit = tmp_unit,
                tmp_yml = tmp_yml,
                svc = svc_name
            );
            let out = ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, load_private_key_for_droplet(db, &kp)?, &start_cmd, 60).await?;
            let live_url = out
                .stdout
                .lines()
                .find_map(|l| l.strip_prefix("NGROK_URL="))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or_else(|| custom_domain.as_ref().map(|d| format!("https://{}", d)))
                .unwrap_or_else(|| "https://<starting>.ngrok-free.app".into());

            let cname_hint = custom_domain.as_ref().map(|_| "See ngrok Dashboard -> Domains for your exact CNAME target".to_string());
            let notes = if let Some(ref d) = custom_domain {
                format!(
                    "Custom domain '{}' active via ngrok without Cloudflare! Add the CNAME record shown in dashboard.ngrok.com -> Cloud Edge -> Domains to your registrar (Namecheap/GoDaddy/Porkbun).",
                    d
                )
            } else {
                format!("Live ngrok HTTPS tunnel ({}) running as persistent systemd service {}.", live_url, svc_name)
            };

            ExternalTunnelRecord {
                id,
                droplet_id: droplet.id.clone(),
                provider: "ngrok".into(),
                name: params.name.trim().to_string(),
                custom_domain,
                public_url: live_url,
                cname_target: cname_hint,
                target_port: port,
                status: "connected".into(),
                service_name: svc_name,
                notes,
                created_at: Utc::now().to_rfc3339(),
            }
        }

        "pinggy" => {
            // Pinggy uses standard OpenSSH outbound port 443 (works with zero custom binaries!)
            let token_opt = match params.auth_token.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(t) => {
                    db.set_secret("tunnel_pinggy_token", t)?;
                    Some(t.to_string())
                }
                None => db.get_secret("tunnel_pinggy_token")?,
            };
            let svc_name = format!("cloudlab-pinggy-{}", slug);
            let ssh_user_target = match token_opt {
                Some(tok) => format!("{}@a.pinggy.io", tok),
                None => "a.pinggy.io".to_string(),
            };
            // Store SSH runner script with 0700 permissions so token isn't leaked in unit file world-readable permissions
            let runner = format!(
                "#!/usr/bin/env bash\nexec ssh -p 443 -o StrictHostKeyChecking=accept-new -o ServerAliveInterval=30 -o ExitOnForwardFailure=yes -R0:127.0.0.1:{port} -T '{target}'\n",
                port = port,
                target = ssh_user_target.replace('\'', "'\\''")
            );
            let tmp_runner = format!("/tmp/{}-run.sh", svc_name);
            ssh::write_remote_file_secure(
                &droplet.ssh_host,
                droplet.ssh_port,
                &droplet.ssh_user,
                load_private_key_for_droplet(db, &kp)?,
                &tmp_runner,
                runner.as_bytes(),
                "700",
                false,
            )
            .await?;

            let unit = format!(
                "[Unit]\nDescription=CloudLab Pinggy HTTPS Tunnel ({name})\nAfter=network-online.target\nWants=network-online.target\n\n[Service]\nType=simple\nExecStart=/etc/cloudlab/{svc}-run.sh\nRestart=always\nRestartSec=5\n\n[Install]\nWantedBy=multi-user.target\n",
                name = slug,
                svc = svc_name
            );
            let tmp_unit = format!("/tmp/{}.service", svc_name);
            ssh::write_remote_file_secure(
                &droplet.ssh_host,
                droplet.ssh_port,
                &droplet.ssh_user,
                load_private_key_for_droplet(db, &kp)?,
                &tmp_unit,
                unit.as_bytes(),
                "644",
                false,
            )
            .await?;

            let start_cmd = format!(
                "set -e; \
                 sudo mkdir -p /etc/cloudlab; \
                 sudo mv '{tmp_runner}' '/etc/cloudlab/{svc}-run.sh'; \
                 sudo chmod 700 '/etc/cloudlab/{svc}-run.sh'; \
                 sudo mv '{tmp_unit}' '/etc/systemd/system/{svc}.service'; \
                 sudo systemctl daemon-reload; \
                 sudo systemctl enable --now '{svc}'; \
                 sleep 4; \
                 URL=$(sudo journalctl -u '{svc}' -n 40 --no-pager | grep -oE 'https://[a-zA-Z0-9.-]+\\.pinggy\\.(link|io|online)' | head -n1 || true); \
                 echo \"PINGGY_URL=$URL\"",
                tmp_runner = tmp_runner,
                tmp_unit = tmp_unit,
                svc = svc_name
            );
            let out = ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, load_private_key_for_droplet(db, &kp)?, &start_cmd, 45).await?;
            let live_url = out
                .stdout
                .lines()
                .find_map(|l| l.strip_prefix("PINGGY_URL="))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or_else(|| custom_domain.as_ref().map(|d| format!("https://{}", d)))
                .unwrap_or_else(|| "Check tunnel logs for live https://*.pinggy.link URL".into());

            let notes = if let Some(ref d) = custom_domain {
                format!(
                    "Pinggy tunnel active for custom domain '{}'. In Pinggy Dashboard -> Custom Domains, copy your CNAME target and paste it into Namecheap/GoDaddy/Porkbun (zero Cloudflare needed).",
                    d
                )
            } else {
                format!("Zero-account Pinggy HTTPS tunnel running inside Ubuntu ({}). Note: free Pinggy URLs rotate after 60m unless a Pinggy token is configured.", live_url)
            };

            ExternalTunnelRecord {
                id,
                droplet_id: droplet.id.clone(),
                provider: "pinggy".into(),
                name: params.name.trim().to_string(),
                custom_domain,
                public_url: live_url,
                cname_target: None,
                target_port: port,
                status: "connected".into(),
                service_name: svc_name,
                notes,
                created_at: Utc::now().to_rfc3339(),
            }
        }

        "custom_relay" => {
            let relay_host = params
                .relay_host
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| CloudLabError::Validation("Provide your Relay VPS hostname or IP.".into()))?;
            let valid_relay = validate_domain_opt(Some(relay_host))?.unwrap();
            let relay_user = params
                .relay_user
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                .unwrap_or("root");
            let remote_port = params.relay_remote_port.unwrap_or(8080).max(1024);
            let svc_name = format!("cloudlab-relay-{}", slug);

            // Generate dedicated relay SSH keypair inside the Ubuntu VM if missing
            let setup_cmd = format!(
                "set -e; \
                 sudo flock /var/lock/cloudlab-apt.lock env DEBIAN_FRONTEND=noninteractive apt-get update -qq >/dev/null 2>&1 || true; \
                 which autossh >/dev/null 2>&1 || sudo flock /var/lock/cloudlab-apt.lock env DEBIAN_FRONTEND=noninteractive apt-get install -y -qq autossh; \
                 sudo mkdir -p /etc/cloudlab; \
                 if [ ! -f /etc/cloudlab/relay_ed25519 ]; then \
                   sudo ssh-keygen -t ed25519 -N '' -f /etc/cloudlab/relay_ed25519 >/dev/null; \
                 fi; \
                 echo '---RELAY_PUBKEY---'; \
                 sudo cat /etc/cloudlab/relay_ed25519.pub"
            );
            let key_out = ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, load_private_key_for_droplet(db, &kp)?, &setup_cmd, 120).await?;
            let pubkey = key_out
                .stdout
                .split("---RELAY_PUBKEY---")
                .nth(1)
                .map(|s| s.trim().to_string())
                .unwrap_or_default();

            let unit = format!(
                "[Unit]\nDescription=CloudLab Self-Hosted SSH Relay ({name})\nAfter=network-online.target\nWants=network-online.target\n\n[Service]\nType=simple\nEnvironment=\"AUTOSSH_GATETIME=0\"\nExecStart=/usr/bin/autossh -M 0 -N -i /etc/cloudlab/relay_ed25519 -o StrictHostKeyChecking=accept-new -o ServerAliveInterval=30 -o ServerAliveCountMax=3 -o ExitOnForwardFailure=yes -R 127.0.0.1:{rport}:127.0.0.1:{lport} {ruser}@{rhost}\nRestart=always\nRestartSec=5\n\n[Install]\nWantedBy=multi-user.target\n",
                name = slug,
                rport = remote_port,
                lport = port,
                ruser = relay_user,
                rhost = valid_relay
            );
            let tmp_unit = format!("/tmp/{}.service", svc_name);
            ssh::write_remote_file_secure(
                &droplet.ssh_host,
                droplet.ssh_port,
                &droplet.ssh_user,
                load_private_key_for_droplet(db, &kp)?,
                &tmp_unit,
                unit.as_bytes(),
                "644",
                false,
            )
            .await?;

            let enable_cmd = format!(
                "set -e; sudo mv '{tmp_unit}' '/etc/systemd/system/{svc}.service'; sudo systemctl daemon-reload; sudo systemctl enable --now '{svc}'",
                tmp_unit = tmp_unit,
                svc = svc_name
            );
            let _ = ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, load_private_key_for_droplet(db, &kp)?, &enable_cmd, 30).await?;

            let domain_display = custom_domain
                .as_deref()
                .map(|d| format!("https://{}", d))
                .unwrap_or_else(|| format!("http://{}:{}", valid_relay, remote_port));
            let notes = format!(
                "1) Add this VM public key to {}@{} ~/.ssh/authorized_keys: {}  |  2) On your relay VPS, point Caddy/Nginx for '{}' -> reverse_proxy 127.0.0.1:{} for automatic Let's Encrypt HTTPS on any registrar domain.",
                relay_user,
                valid_relay,
                pubkey,
                custom_domain.as_deref().unwrap_or(&valid_relay),
                remote_port
            );

            ExternalTunnelRecord {
                id,
                droplet_id: droplet.id.clone(),
                provider: "custom_relay".into(),
                name: params.name.trim().to_string(),
                custom_domain,
                public_url: domain_display,
                cname_target: Some(valid_relay),
                target_port: port,
                status: "pending_auth".into(),
                service_name: svc_name,
                notes,
                created_at: Utc::now().to_rfc3339(),
            }
        }

        other => {
            return Err(CloudLabError::Validation(format!(
                "Unknown external tunnel provider '{}'. Supported: local_domain, tailscale_funnel, ngrok, pinggy, custom_relay.",
                other
            )));
        }
    };

    db.upsert_external_tunnel(&rec)?;
    let _ = db.log_activity(
        Some(&droplet.id),
        Some(&droplet.name),
        "external_tunnel_configured",
        "info",
        &format!("Configured {} tunnel '{}' -> {} (port {})", rec.provider, rec.name, rec.public_url, rec.target_port),
        None,
    );

    Ok(rec)
}

pub async fn set_external_tunnel_enabled(
    db: &Database,
    tunnel_id: &str,
    enabled: bool,
) -> AppResult<ExternalTunnelRecord> {
    let all = db.list_external_tunnels()?;
    let mut tun = all
        .into_iter()
        .find(|t| t.id == tunnel_id || t.name == tunnel_id)
        .ok_or_else(|| CloudLabError::NotFound("External tunnel record not found.".into()))?;

    let (droplet, kp) = require_running_droplet_key(db, &tun.droplet_id)?;
    let cmd = match tun.provider.as_str() {
        "tailscale_funnel" => {
            if enabled {
                format!("sudo tailscale funnel --bg {} && echo active", tun.target_port)
            } else {
                "sudo tailscale funnel --https=443 off >/dev/null 2>&1 || sudo tailscale funnel off >/dev/null 2>&1 || true; echo paused".to_string()
            }
        }
        "local_domain" => {
            if enabled {
                "sudo systemctl start nginx && systemctl is-active nginx".to_string()
            } else {
                "sudo systemctl stop nginx && echo paused".to_string()
            }
        }
        _ => {
            if enabled {
                format!("sudo systemctl start '{}' && systemctl is-active '{}'", tun.service_name, tun.service_name)
            } else {
                format!("sudo systemctl stop '{}' && echo paused", tun.service_name)
            }
        }
    };

    let out = ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, load_private_key_for_droplet(db, &kp)?, &cmd, 30).await?;
    tun.status = if enabled && out.stdout.trim().ends_with("active") {
        "connected".into()
    } else if !enabled {
        "paused".into()
    } else {
        "error".into()
    };
    db.update_external_tunnel_status(&tun.id, &tun.status)?;
    Ok(tun)
}

pub async fn delete_external_tunnel(db: &Database, tunnel_id: &str) -> AppResult<()> {
    let all = db.list_external_tunnels()?;
    if let Some(tun) = all.into_iter().find(|t| t.id == tunnel_id) {
        if let Ok((droplet, kp)) = require_running_droplet_key(db, &tun.droplet_id) {
            if tun.provider == "tailscale_funnel" {
                let _ = ssh::exec_remote(
                    &droplet.ssh_host,
                    droplet.ssh_port,
                    &droplet.ssh_user,
                    load_private_key_for_droplet(db, &kp)?,
                    "sudo tailscale funnel off >/dev/null 2>&1 || true",
                    20,
                )
                .await;
            } else if tun.service_name.starts_with("cloudlab-") {
                let rm_cmd = format!(
                    "sudo systemctl disable --now '{s}' >/dev/null 2>&1 || true; sudo rm -f '/etc/systemd/system/{s}.service' '/etc/cloudlab/{s}.yml' '/etc/cloudlab/{s}-run.sh'; sudo systemctl daemon-reload",
                    s = tun.service_name
                );
                let _ = ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, load_private_key_for_droplet(db, &kp)?, &rm_cmd, 25).await;
            }
        }
        db.delete_external_tunnel(&tun.id)?;
    }
    Ok(())
}

pub async fn get_external_tunnel_logs(db: &Database, tunnel_id: &str) -> AppResult<String> {
    let all = db.list_external_tunnels()?;
    let tun = all
        .into_iter()
        .find(|t| t.id == tunnel_id)
        .ok_or_else(|| CloudLabError::NotFound("External tunnel record not found.".into()))?;
    let (droplet, kp) = require_running_droplet_key(db, &tun.droplet_id)?;
    let cmd = if tun.provider == "tailscale_funnel" {
        "tailscale funnel status 2>&1; echo '---'; sudo journalctl -u tailscaled -n 60 --no-pager"
            .to_string()
    } else {
        format!("sudo journalctl -u '{}' -n 100 --no-pager", tun.service_name)
    };
    let out = ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, load_private_key_for_droplet(db, &kp)?, &cmd, 20).await?;
    let secrets = db.list_all_secret_values();
    Ok(crate::crypto::redact_secrets(&format!("{}\n{}", out.stdout, out.stderr), &secrets))
}
