use crate::db::Database;
use crate::error::{AppResult, CloudLabError};
use crate::keys::load_private_key_for_droplet;
use crate::models::{
    CloudflareDnsRecord, CloudflareTunnelRecord, CloudflareZoneInfo, DomainCheckItem,
    DomainVerificationResult, DropletStatus,
};
use crate::ssh;
use crate::validation::validate_domain_name;
use base64::Engine as _;
use chrono::Utc;
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

const CF_API: &str = "https://api.cloudflare.com/client/v4";
/// Pinned official Cloudflare `cloudflared` release + verified SHA-256 digest (supply-chain integrity).
pub const CLOUDFLARED_VERSION: &str = "2026.12.0";
pub const CLOUDFLARED_LINUX_AMD64_URL: &str =
    "https://github.com/cloudflare/cloudflared/releases/download/2026.12.0/cloudflared-linux-amd64";
pub const CLOUDFLARED_LINUX_AMD64_SHA256: &str =
    "55a73f40dfac9bee4a3bde83d8e8ff9364ba35816c4921adca949dc4fb9ba3ef";

/// Ports that must NEVER be exposed publicly via Cloudflare Tunnel HTTP ingress.
const BLOCKED_TUNNEL_PORTS: &[u16] = &[
    22,    // SSH
    23,    // Telnet
    2019,  // Caddy Admin API
    2375,  // Unencrypted Docker Daemon
    2376,  // Docker Daemon TLS
    3306,  // MySQL / MariaDB
    5432,  // PostgreSQL
    6379,  // Redis
    9200,  // Elasticsearch
    9300,  // Elasticsearch transport
    11211, // Memcached
    20241, // cloudflared metrics
    27017, // MongoDB
];

pub fn save_cloudflare_token(db: &Database, token: &str) -> AppResult<()> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return Err(CloudLabError::Validation("Cloudflare API token cannot be empty.".into()));
    }
    db.set_secret("cloudflare_api_token", trimmed)?;
    Ok(())
}

pub fn has_cloudflare_token(db: &Database) -> AppResult<bool> {
    Ok(db.get_secret("cloudflare_api_token")?.is_some())
}

fn require_cf_token(db: &Database) -> AppResult<String> {
    db.get_secret("cloudflare_api_token")?.ok_or_else(|| {
        CloudLabError::Validation(
            "Cloudflare API token is not configured. Add a least-privilege scoped token (Zone:Read, DNS:Edit, Cloudflare Tunnel:Edit) in Domains / Cloudflare Settings.".into(),
        )
    })
}

fn cf_client() -> AppResult<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent("CloudLab/1.0.0")
        .timeout(Duration::from_secs(20))
        .build()?)
}

pub async fn verify_cloudflare_token(db: &Database) -> AppResult<String> {
    let token = require_cf_token(db)?;
    let resp = cf_client()?
        .get(format!("{}/user/tokens/verify", CF_API))
        .bearer_auth(&token)
        .send()
        .await?;
    let body: Value = resp.json().await?;
    if body["success"].as_bool() != Some(true) {
        let msg = body["errors"][0]["message"]
            .as_str()
            .unwrap_or("Invalid Cloudflare API token");
        return Err(CloudLabError::Network(format!("Cloudflare token check failed: {}", msg)));
    }
    Ok(body["result"]["status"]
        .as_str()
        .unwrap_or("active")
        .to_string())
}

pub async fn list_cloudflare_zones(db: &Database) -> AppResult<Vec<CloudflareZoneInfo>> {
    let token = require_cf_token(db)?;
    let resp = cf_client()?
        .get(format!("{}/zones?per_page=50", CF_API))
        .bearer_auth(&token)
        .send()
        .await?;
    let body: Value = resp.json().await?;
    if body["success"].as_bool() != Some(true) {
        let msg = body["errors"][0]["message"]
            .as_str()
            .unwrap_or("Failed to list Cloudflare zones");
        return Err(CloudLabError::Network(msg.into()));
    }
    let zones = body["result"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|z| CloudflareZoneInfo {
            id: z["id"].as_str().unwrap_or_default().to_string(),
            name: z["name"].as_str().unwrap_or_default().to_string(),
            status: z["status"].as_str().unwrap_or("unknown").to_string(),
            account_id: z["account"]["id"].as_str().unwrap_or_default().to_string(),
            account_name: z["account"]["name"].as_str().unwrap_or_default().to_string(),
        })
        .collect();
    Ok(zones)
}

pub async fn list_dns_records(db: &Database, zone_id: &str) -> AppResult<Vec<CloudflareDnsRecord>> {
    let token = require_cf_token(db)?;
    let resp = cf_client()?
        .get(format!("{}/zones/{}/dns_records?per_page=100", CF_API, zone_id))
        .bearer_auth(&token)
        .send()
        .await?;
    let body: Value = resp.json().await?;
    if body["success"].as_bool() != Some(true) {
        let msg = body["errors"][0]["message"]
            .as_str()
            .unwrap_or("Failed to fetch DNS records");
        return Err(CloudLabError::Network(msg.into()));
    }
    let records = body["result"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|r| CloudflareDnsRecord {
            id: r["id"].as_str().unwrap_or_default().to_string(),
            record_type: r["type"].as_str().unwrap_or("A").to_string(),
            name: r["name"].as_str().unwrap_or_default().to_string(),
            content: r["content"].as_str().unwrap_or_default().to_string(),
            proxied: r["proxied"].as_bool().unwrap_or(false),
            ttl: r["ttl"].as_u64().unwrap_or(1) as u32,
        })
        .collect();
    Ok(records)
}

pub async fn upsert_dns_record(
    db: &Database,
    zone_id: &str,
    record_type: &str,
    name: &str,
    content: &str,
    proxied: bool,
) -> AppResult<CloudflareDnsRecord> {
    let token = require_cf_token(db)?;
    let client = cf_client()?;

    // Check if matching record already exists
    let existing = list_dns_records(db, zone_id)
        .await?
        .into_iter()
        .find(|r| r.name.eq_ignore_ascii_case(name) && r.record_type.eq_ignore_ascii_case(record_type));

    let payload = json!({
        "type": record_type.to_uppercase(),
        "name": name,
        "content": content,
        "proxied": proxied,
        "ttl": 1
    });

    let resp = if let Some(ex) = existing {
        client
            .put(format!("{}/zones/{}/dns_records/{}", CF_API, zone_id, ex.id))
            .bearer_auth(&token)
            .json(&payload)
            .send()
            .await?
    } else {
        client
            .post(format!("{}/zones/{}/dns_records", CF_API, zone_id))
            .bearer_auth(&token)
            .json(&payload)
            .send()
            .await?
    };

    let body: Value = resp.json().await?;
    if body["success"].as_bool() != Some(true) {
        let msg = body["errors"][0]["message"]
            .as_str()
            .unwrap_or("Failed to upsert DNS record");
        return Err(CloudLabError::Network(msg.into()));
    }
    let r = &body["result"];
    Ok(CloudflareDnsRecord {
        id: r["id"].as_str().unwrap_or_default().to_string(),
        record_type: r["type"].as_str().unwrap_or(record_type).to_string(),
        name: r["name"].as_str().unwrap_or(name).to_string(),
        content: r["content"].as_str().unwrap_or(content).to_string(),
        proxied: r["proxied"].as_bool().unwrap_or(proxied),
        ttl: r["ttl"].as_u64().unwrap_or(1) as u32,
    })
}

pub async fn delete_dns_record(db: &Database, zone_id: &str, record_id: &str) -> AppResult<()> {
    let token = require_cf_token(db)?;
    let resp = cf_client()?
        .delete(format!("{}/zones/{}/dns_records/{}", CF_API, zone_id, record_id))
        .bearer_auth(&token)
        .send()
        .await?;
    let body: Value = resp.json().await?;
    if body["success"].as_bool() != Some(true) {
        return Err(CloudLabError::Network(
            body["errors"][0]["message"]
                .as_str()
                .unwrap_or("Failed to delete DNS record")
                .into(),
        ));
    }
    Ok(())
}

/// Create a real Cloudflare Tunnel, configure ingress hostname mappings, create proxied CNAME DNS records,
/// and install `cloudflared` as a persistent systemd service INSIDE the Ubuntu Droplet (never on Windows host).
pub async fn setup_tunnel_on_droplet(
    db: &Database,
    droplet_id: &str,
    account_id: &str,
    zone_id: &str,
    tunnel_name: &str,
    hostnames: Vec<(String, u16)>, // (hostname, local_port_in_ubuntu)
) -> AppResult<CloudflareTunnelRecord> {
    let droplet = db.get_droplet(droplet_id)?;
    if droplet.status != DropletStatus::Running {
        return Err(CloudLabError::Deployment(
            "Droplet must be running to install and start Cloudflare Tunnel.".into(),
        ));
    }
    let key_id = droplet.ssh_key_id.as_deref().ok_or_else(|| {
        CloudLabError::Deployment("Droplet requires a managed SSH key.".into())
    })?;

    // Security check: never allow exposing SSH, databases, Docker API, or internal admin ports publicly
    for (host, port) in &hostnames {
        let _ = validate_domain_name(host)?;
        if BLOCKED_TUNNEL_PORTS.contains(port) {
            return Err(CloudLabError::Validation(format!(
                "Refusing to expose sensitive internal port {} ({}) publicly through Cloudflare Tunnel for security.",
                port, host
            )));
        }
    }

    let token = require_cf_token(db)?;
    let client = cf_client()?;

    // 1. Create named Cloudflare Tunnel via API
    let secret_raw = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let tunnel_secret = base64::engine::general_purpose::STANDARD.encode(secret_raw.as_bytes());

    let create_resp = client
        .post(format!("{}/accounts/{}/cfd_tunnel", CF_API, account_id))
        .bearer_auth(&token)
        .json(&json!({
            "name": tunnel_name,
            "tunnel_secret": tunnel_secret,
            "config_src": "cloudflare"
        }))
        .send()
        .await?;
    let create_body: Value = create_resp.json().await?;
    if create_body["success"].as_bool() != Some(true) {
        let msg = create_body["errors"][0]["message"]
            .as_str()
            .unwrap_or("Failed to create Cloudflare Tunnel");
        return Err(CloudLabError::Network(msg.into()));
    }
    let cf_tunnel_id = create_body["result"]["id"]
        .as_str()
        .ok_or_else(|| CloudLabError::Network("Cloudflare returned empty tunnel ID".into()))?
        .to_string();

    // 2. Configure Tunnel ingress rules in Cloudflare
    let mut ingress: Vec<Value> = hostnames
        .iter()
        .map(|(h, port)| {
            json!({
                "hostname": h,
                "service": format!("http://127.0.0.1:{}", port)
            })
        })
        .collect();
    ingress.push(json!({"service": "http_status:404"}));

    let cfg_resp = client
        .put(format!(
            "{}/accounts/{}/cfd_tunnel/{}/configurations",
            CF_API, account_id, cf_tunnel_id
        ))
        .bearer_auth(&token)
        .json(&json!({"config": {"ingress": ingress}}))
        .send()
        .await?;
    let cfg_body: Value = cfg_resp.json().await?;
    if cfg_body["success"].as_bool() != Some(true) {
        let msg = cfg_body["errors"][0]["message"]
            .as_str()
            .unwrap_or("Failed to configure tunnel ingress rules");
        return Err(CloudLabError::Network(msg.into()));
    }

    // 3. Create proxied CNAME DNS records pointing to <tunnel_id>.cfargotunnel.com
    let cname_target = format!("{}.cfargotunnel.com", cf_tunnel_id);
    for (host, _) in &hostnames {
        let _ = upsert_dns_record(db, zone_id, "CNAME", host, &cname_target, true).await?;
    }

    // 4. Fetch Tunnel run token (stored securely, never logged!)
    let tok_resp = client
        .get(format!(
            "{}/accounts/{}/cfd_tunnel/{}/token",
            CF_API, account_id, cf_tunnel_id
        ))
        .bearer_auth(&token)
        .send()
        .await?;
    let tok_body: Value = tok_resp.json().await?;
    let run_token = tok_body["result"]
        .as_str()
        .ok_or_else(|| CloudLabError::Network("Failed to retrieve Cloudflare Tunnel token".into()))?
        .to_string();

    // 5. Install static cloudflared binary (never touches dpkg/apt locks!) and store tunnel token
    //    in /etc/cloudflared/token (chmod 600 root:root) via --token-file so it NEVER appears in ps/cmdline!
    let kp = load_private_key_for_droplet(db, key_id)?;
    let _ = ssh::exec_remote(
        &droplet.ssh_host,
        droplet.ssh_port,
        &droplet.ssh_user,
        kp,
        "sudo mkdir -p /etc/cloudflared && sudo chmod 700 /etc/cloudflared",
        15,
    )
    .await?;

    let kp = load_private_key_for_droplet(db, key_id)?;
    ssh::write_remote_file_secure(
        &droplet.ssh_host,
        droplet.ssh_port,
        &droplet.ssh_user,
        kp,
        "/etc/cloudflared/token",
        run_token.trim().as_bytes(),
        "600",
        true,
    )
    .await?;

    let cfd_unit = "[Unit]\nDescription=Cloudflare Tunnel client (CloudLab Managed)\nAfter=network-online.target\nWants=network-online.target\n\n[Service]\nTimeoutStartSec=15\nType=notify\nExecStart=/usr/local/bin/cloudflared --no-autoupdate tunnel run --token-file /etc/cloudflared/token\nRestart=on-failure\nRestartSec=5s\nNoNewPrivileges=true\n\n[Install]\nWantedBy=multi-user.target\n";
    let kp = load_private_key_for_droplet(db, key_id)?;
    ssh::write_remote_file_secure(
        &droplet.ssh_host,
        droplet.ssh_port,
        &droplet.ssh_user,
        kp,
        "/etc/systemd/system/cloudflared.service",
        cfd_unit.as_bytes(),
        "644",
        true,
    )
    .await?;

    let install_cmd = format!(
        r#"set -e
if [ ! -x /usr/local/bin/cloudflared ]; then
  curl -fsSL '{url}' -o /tmp/cloudflared-bin
  echo '{sha}  /tmp/cloudflared-bin' | sha256sum -c -
  sudo install -m 755 /tmp/cloudflared-bin /usr/local/bin/cloudflared
  rm -f /tmp/cloudflared-bin
fi
sudo systemctl daemon-reload
sudo systemctl enable cloudflared
sudo systemctl restart cloudflared
sleep 2
systemctl is-active cloudflared"#,
        url = CLOUDFLARED_LINUX_AMD64_URL,
        sha = CLOUDFLARED_LINUX_AMD64_SHA256
    );

    let kp = load_private_key_for_droplet(db, key_id)?;
    let out = ssh::exec_remote(
        &droplet.ssh_host,
        droplet.ssh_port,
        &droplet.ssh_user,
        kp,
        &install_cmd,
        240,
    )
    .await?;

    let active = out.stdout.trim().ends_with("active");
    let record = CloudflareTunnelRecord {
        id: Uuid::new_v4().to_string(),
        droplet_id: droplet.id.clone(),
        account_id: account_id.to_string(),
        tunnel_id: cf_tunnel_id.clone(),
        tunnel_name: tunnel_name.to_string(),
        status: if active { "connected".into() } else { "error".into() },
        hostnames_json: serde_json::to_string(&hostnames).unwrap_or_else(|_| "[]".into()),
        created_at: Utc::now().to_rfc3339(),
    };
    db.upsert_cloudflare_tunnel(&record)?;
    db.log_activity(
        Some(&droplet.id),
        Some(&droplet.name),
        "cloudflare_tunnel_created",
        if active { "success" } else { "warning" },
        &format!("Configured Cloudflare Tunnel '{}' inside {}", tunnel_name, droplet.name),
        Some(&format!("Tunnel ID: {} ({} hostname(s))", cf_tunnel_id, hostnames.len())),
    )?;

    Ok(record)
}

pub async fn get_tunnel_logs(db: &Database, droplet_id: &str) -> AppResult<String> {
    let droplet = db.get_droplet(droplet_id)?;
    if droplet.status != DropletStatus::Running {
        return Err(CloudLabError::Validation("Droplet is not running.".into()));
    }
    let key_id = droplet.ssh_key_id.as_deref().ok_or_else(|| {
        CloudLabError::Validation("Droplet requires a managed SSH key.".into())
    })?;
    let kp = load_private_key_for_droplet(db, key_id)?;
    let out = ssh::exec_remote(
        &droplet.ssh_host,
        droplet.ssh_port,
        &droplet.ssh_user,
        kp,
        "sudo journalctl -u cloudflared -n 80 --no-pager 2>&1 || true",
        20,
    )
    .await?;
    Ok(out.stdout)
}

/// Real end-to-end verification of DNS, Tunnel daemon, Nginx, local origin, and public HTTPS!
pub async fn verify_domain_end_to_end(
    db: &Database,
    domain: &str,
    droplet_id: Option<&str>,
    access_mode: &str,
) -> AppResult<DomainVerificationResult> {
    let mut checks = Vec::new();
    let client = cf_client()?;

    // 1. Public DNS Resolution (1.1.1.1 DoH — A/CNAME + root NS check; skipped for local_domain mode)
    let dns_ok = if access_mode == "local_domain" {
        checks.push(DomainCheckItem {
            label: "Local Custom Domain Mode".into(),
            passed: true,
            detail: format!("Local-only domain '{}' (public DNS not required; routed via local Nginx/hosts or .nip.io)", domain),
        });
        false
    } else {
        let doh_url = format!("https://cloudflare-dns.com/dns-query?name={}&type=A", domain);
        let resolved = match client
            .get(&doh_url)
            .header("Accept", "application/dns-json")
            .send()
            .await
        {
            Ok(r) => {
                if let Ok(v) = r.json::<Value>().await {
                    let answer_vals: Vec<String> = v["Answer"]
                        .as_array()
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|a| a["data"].as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default();
                    let ok = !answer_vals.is_empty();
                    checks.push(DomainCheckItem {
                        label: "Public DNS Resolution (A / CNAME)".into(),
                        passed: ok,
                        detail: if ok {
                            format!("Resolved via 1.1.1.1 DoH -> {}", answer_vals.join(", "))
                        } else {
                            "No A/CNAME answer found yet (check registrar DNS propagation)".into()
                        },
                    });
                    ok
                } else {
                    false
                }
            }
            Err(e) => {
                checks.push(DomainCheckItem {
                    label: "Public DNS Resolution (A / CNAME)".into(),
                    passed: false,
                    detail: format!("DNS query failed: {}", e),
                });
                false
            }
        };

        // Also inspect active Nameservers for root zone (verifies Namecheap/GoDaddy/Porkbun/Cloudflare NS)
        let parts: Vec<&str> = domain.split('.').collect();
        let apex = if parts.len() >= 2 {
            format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1])
        } else {
            domain.to_string()
        };
        if let Ok(ns_r) = client
            .get(format!("https://cloudflare-dns.com/dns-query?name={}&type=NS", apex))
            .header("Accept", "application/dns-json")
            .send()
            .await
        {
            if let Ok(v) = ns_r.json::<Value>().await {
                let ns_vals: Vec<String> = v["Answer"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|a| a["data"].as_str().map(|s| s.trim_end_matches('.').to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                if !ns_vals.is_empty() {
                    checks.push(DomainCheckItem {
                        label: format!("Authoritative Nameservers ({})", apex),
                        passed: true,
                        detail: ns_vals.join(", "),
                    });
                }
            }
        }

        resolved
    };

    // 2. Guest VM Checks (Proxy-Aware Nginx/App-Managed + cloudflared + Host-Header Local Origin)
    if let Some(did) = droplet_id {
        if let Ok(droplet) = db.get_droplet(did) {
            if droplet.status == DropletStatus::Running {
                let app_managed = db
                    .list_projects()
                    .unwrap_or_default()
                    .iter()
                    .any(|p| p.target_droplet_id.as_deref() == Some(did) && p.proxy_mode == "app_managed");

                if let Some(ref kid) = droplet.ssh_key_id {
                    if let Ok(kp) = load_private_key_for_droplet(db, kid) {
                        if app_managed {
                            if let Ok(px) = ssh::exec_remote(
                                &droplet.ssh_host,
                                droplet.ssh_port,
                                &droplet.ssh_user,
                                kp,
                                "ss -tlnH | grep -qE ':(80|443)\\b' && echo listening || echo stopped",
                                15,
                            )
                            .await
                            {
                                let ok = px.stdout.trim() == "listening";
                                checks.push(DomainCheckItem {
                                    label: "App-Managed Reverse Proxy (Port 80/443)".into(),
                                    passed: ok,
                                    detail: if ok {
                                        "App-managed proxy (e.g. Caddy/Compose) listening on port 80/443".into()
                                    } else {
                                        "No reverse proxy listening on port 80/443 inside Ubuntu".into()
                                    },
                                });
                            }
                        } else if let Ok(nx) = ssh::exec_remote(
                            &droplet.ssh_host,
                            droplet.ssh_port,
                            &droplet.ssh_user,
                            kp,
                            "sudo nginx -t >/dev/null 2>&1 && systemctl is-active nginx || echo inactive",
                            15,
                        )
                        .await
                        {
                            let ok = nx.stdout.trim() == "active";
                            checks.push(DomainCheckItem {
                                label: "Nginx Reverse Proxy Health".into(),
                                passed: ok,
                                detail: format!("Nginx status: {}", nx.stdout.trim()),
                            });
                        }
                    }

                    if access_mode == "cloudflare_tunnel" {
                        if let Ok(kp) = load_private_key_for_droplet(db, kid) {
                            if let Ok(cf) = ssh::exec_remote(
                                &droplet.ssh_host,
                                droplet.ssh_port,
                                &droplet.ssh_user,
                                kp,
                                "systemctl is-active cloudflared || echo inactive",
                                15,
                            )
                            .await
                            {
                                let ok = cf.stdout.trim() == "active";
                                checks.push(DomainCheckItem {
                                    label: "In-VM Cloudflare Tunnel (cloudflared)".into(),
                                    passed: ok,
                                    detail: format!("cloudflared daemon: {}", cf.stdout.trim()),
                                });
                            }
                        }
                    }
                }

                // Local origin check — sends `Host: <domain>` so host-routed Caddy/Nginx site blocks match!
                let origin_url = format!("http://127.0.0.1:{}", droplet.http_port);
                let origin_resp = client
                    .get(&origin_url)
                    .header("Host", domain)
                    .send()
                    .await;
                let origin_ok = matches!(origin_resp, Ok(ref r) if r.status().as_u16() < 500);
                checks.push(DomainCheckItem {
                    label: "Local Origin Health".into(),
                    passed: origin_ok,
                    detail: match origin_resp {
                        Ok(r) if r.status().as_u16() < 500 => {
                            format!("Origin responding (HTTP {}) at {} (Host: {})", r.status().as_u16(), origin_url, domain)
                        }
                        Ok(r) => format!("Origin returned HTTP {} at {} (Host: {})", r.status().as_u16(), origin_url, domain),
                        Err(_) => format!("Origin unreachable at {} (Host: {})", origin_url, domain),
                    },
                });
            }
        }
    }

    // 3. Public HTTPS Check + Browser-UA Cloudflare Edge Script / CSP Compatibility Audit
    if access_mode != "local_domain" {
    let https_url = format!("https://{}", domain);
    let browser_client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36")
        .timeout(Duration::from_secs(15))
        .build()?;

    match browser_client
        .get(&https_url)
        .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
        .send()
        .await
    {
        Ok(resp) => {
            let status = resp.status().as_u16();
            let ok = status < 500;
            let csp_header = resp
                .headers()
                .get("content-security-policy")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            let body = resp.text().await.unwrap_or_default();

            checks.push(DomainCheckItem {
                label: "Public HTTPS Reachability".into(),
                passed: ok,
                detail: format!("HTTPS {} returned HTTP {}", https_url, status),
            });

            // Detect Cloudflare proxy edge injections (Web Analytics beacon, Rocket Loader, Email Obfuscation)
            // colliding with strict app Content-Security-Policy headers!
            if !csp_header.is_empty() {
                let mut conflicts = Vec::new();
                if body.contains("static.cloudflareinsights.com/beacon.min.js")
                    && !csp_header.contains("static.cloudflareinsights.com")
                {
                    conflicts.push(
                        "Cloudflare Web Analytics (beacon.min.js) is injected by Cloudflare Edge but blocked by your app's CSP script-src. Fix: exclude this hostname in Cloudflare Web Analytics Rules OR allow https://static.cloudflareinsights.com (script-src) & https://cloudflareinsights.com (connect-src).",
                    );
                }
                if body.contains("rocket-loader.min.js") && !csp_header.contains("ajax.cloudflare.com") {
                    conflicts.push(
                        "Cloudflare Rocket Loader is rewriting scripts and conflicts with strict CSP. Fix: click 'Optimize Zone for Strict CSP' to disable Rocket Loader.",
                    );
                }
                if body.contains("/cdn-cgi/scripts/") && !csp_header.contains("'self'") {
                    conflicts.push(
                        "Cloudflare Email Obfuscation (/cdn-cgi/scripts/) injected a script conflicting with strict CSP. Fix: click 'Optimize Zone for Strict CSP'.",
                    );
                }

                if conflicts.is_empty() {
                    checks.push(DomainCheckItem {
                        label: "Cloudflare Edge / CSP Compatibility".into(),
                        passed: true,
                        detail: "Strict Content-Security-Policy detected with zero conflicting Cloudflare edge script injections.".into(),
                    });
                } else {
                    checks.push(DomainCheckItem {
                        label: "Cloudflare Edge / CSP Compatibility".into(),
                        passed: false,
                        detail: conflicts.join(" | "),
                    });
                }
            }
        }
        Err(e) => {
            checks.push(DomainCheckItem {
                label: "Public HTTPS Reachability".into(),
                passed: false,
                detail: if dns_ok {
                    format!("HTTPS request failed: {}", e)
                } else {
                    "Skipped/unreachable until DNS resolves".into()
                },
            });
        }
    }
    }

    let all_passed = !checks.is_empty() && checks.iter().all(|c| c.passed);
    Ok(DomainVerificationResult {
        domain: domain.to_string(),
        all_passed,
        checks,
    })
}

/// Pause or resume the in-VM `cloudflared` daemon (1-click Public Access Kill Switch).
pub async fn set_tunnel_enabled(
    db: &Database,
    tunnel_record_id: &str,
    enabled: bool,
) -> AppResult<CloudflareTunnelRecord> {
    let tunnels = db.list_cloudflare_tunnels()?;
    let mut tun = tunnels
        .into_iter()
        .find(|t| t.id == tunnel_record_id || t.tunnel_id == tunnel_record_id || t.droplet_id == tunnel_record_id)
        .ok_or_else(|| CloudLabError::NotFound("Cloudflare Tunnel record not found.".into()))?;

    let droplet = db.get_droplet(&tun.droplet_id)?;
    if droplet.status != DropletStatus::Running {
        return Err(CloudLabError::Validation("Droplet must be running to toggle its Cloudflare Tunnel.".into()));
    }
    let key_id = droplet.ssh_key_id.as_deref().ok_or_else(|| {
        CloudLabError::Validation("Droplet requires a managed SSH key.".into())
    })?;
    let cmd = if enabled {
        "sudo systemctl start cloudflared && systemctl is-active cloudflared"
    } else {
        "sudo systemctl stop cloudflared && echo paused"
    };
    let kp = load_private_key_for_droplet(db, key_id)?;
    let out = ssh::exec_remote(&droplet.ssh_host, droplet.ssh_port, &droplet.ssh_user, kp, cmd, 20).await?;
    tun.status = if enabled && out.stdout.trim().ends_with("active") {
        "connected".into()
    } else if !enabled {
        "paused".into()
    } else {
        "error".into()
    };
    db.update_cloudflare_tunnel_status(&tun.id, &tun.status)?;
    let _ = db.log_activity(
        Some(&droplet.id),
        Some(&droplet.name),
        if enabled { "cloudflare_tunnel_resumed" } else { "cloudflare_tunnel_paused" },
        "info",
        &format!(
            "{} public Cloudflare Tunnel '{}' on {}",
            if enabled { "Resumed" } else { "Paused" },
            tun.tunnel_name,
            droplet.name
        ),
        None,
    );
    Ok(tun)
}

/// Optimize a Cloudflare Zone for strict-CSP modern web apps by disabling Rocket Loader
/// and Email Obfuscation via Cloudflare's Zone Settings API.
pub async fn optimize_zone_for_strict_csp(db: &Database, zone_id: &str) -> AppResult<Value> {
    let token = require_cf_token(db)?;
    let client = cf_client()?;
    let mut applied = Vec::new();
    let mut warnings = Vec::new();

    for setting in ["rocket_loader", "email_obfuscation"] {
        let resp = client
            .patch(format!("{}/zones/{}/settings/{}", CF_API, zone_id, setting))
            .bearer_auth(&token)
            .json(&json!({ "value": "off" }))
            .send()
            .await;
        match resp {
            Ok(r) => {
                if let Ok(v) = r.json::<Value>().await {
                    if v["success"].as_bool() == Some(true) {
                        applied.push(format!("{}=off", setting));
                    } else {
                        let msg = v["errors"][0]["message"].as_str().unwrap_or("requires Zone Settings:Edit permission");
                        warnings.push(format!("{}: {}", setting, msg));
                    }
                }
            }
            Err(e) => warnings.push(format!("{}: {}", setting, e)),
        }
    }

    Ok(json!({
        "zoneId": zone_id,
        "applied": applied,
        "warnings": warnings,
        "rumNote": "For Cloudflare Web Analytics (beacon.min.js), either exclude your staging hostname in Cloudflare Dashboard -> Analytics & Logs -> Web Analytics -> Manage Site -> Rules, or add https://static.cloudflareinsights.com to script-src and https://cloudflareinsights.com to connect-src."
    }))
}

/// Best-effort remote Cloudflare Tunnel cleanup when a Droplet is destroyed.
pub async fn cleanup_remote_tunnel(db: &Database, tun: &CloudflareTunnelRecord) {
    let Ok(token) = require_cf_token(db) else { return };
    let Ok(client) = cf_client() else { return };
    let _ = client
        .delete(format!(
            "{}/accounts/{}/cfd_tunnel/{}/connections",
            CF_API, tun.account_id, tun.tunnel_id
        ))
        .bearer_auth(&token)
        .send()
        .await;
    let _ = client
        .delete(format!(
            "{}/accounts/{}/cfd_tunnel/{}",
            CF_API, tun.account_id, tun.tunnel_id
        ))
        .bearer_auth(&token)
        .send()
        .await;
}
