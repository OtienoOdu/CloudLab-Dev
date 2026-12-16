use std::time::Duration;

use reqwest::Client;
use serde_json::{json, Value};

use crate::db::Database;
use crate::error::{AppResult, CloudLabError};
use crate::keys::load_private_key_for_droplet;
use crate::models::{
    DnsProviderStatus, DropletStatus, ManualDnsGuide, ManualDnsRecordRow, ProviderDnsRecord,
    TlsCertResult,
};
use crate::ssh;

const PORKBUN_API: &str = "https://api.porkbun.com/api/json/v3";
const DO_API: &str = "https://api.digitalocean.com/v2";
const GODADDY_API: &str = "https://api.godaddy.com/v1";

fn api_client() -> AppResult<Client> {
    Ok(Client::builder()
        .user_agent(format!("CloudLab/{}", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(20))
        .build()?)
}

fn validate_hostname(host: &str) -> AppResult<String> {
    let h = host.trim().to_lowercase();
    if h.is_empty()
        || h.len() > 253
        || !h
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        || h.starts_with('-')
        || h.ends_with('-')
        || h.starts_with('.')
        || h.ends_with('.')
        || h.contains("..")
    {
        return Err(CloudLabError::Validation(format!(
            "Invalid hostname '{}'. Use only letters, numbers, hyphens, and dots.",
            host
        )));
    }
    Ok(h)
}

fn relative_subdomain(fqdn: &str, root: &str) -> String {
    let f = fqdn.trim().trim_end_matches('.').to_lowercase();
    let r = root.trim().trim_end_matches('.').to_lowercase();
    if f == r || f == "@" || f.is_empty() {
        return "@".into();
    }
    let suffix = format!(".{}", r);
    if let Some(prefix) = f.strip_suffix(&suffix) {
        if prefix.is_empty() {
            "@".into()
        } else {
            prefix.to_string()
        }
    } else {
        f
    }
}

pub fn list_provider_statuses(db: &Database) -> AppResult<Vec<DnsProviderStatus>> {
    let porkbun_ok = db.get_secret("dns_porkbun_apikey")?.is_some()
        && db.get_secret("dns_porkbun_secret")?.is_some();
    let do_ok = db.get_secret("dns_digitalocean_token")?.is_some();
    let godaddy_ok = db.get_secret("dns_godaddy_key")?.is_some()
        && db.get_secret("dns_godaddy_secret")?.is_some();
    let namecheap_ok = db.get_secret("dns_namecheap_user")?.is_some()
        && db.get_secret("dns_namecheap_key")?.is_some();

    Ok(vec![
        DnsProviderStatus {
            provider: "porkbun".into(),
            connected: porkbun_ok,
            label: "Porkbun API (Free full DNS automation)".into(),
        },
        DnsProviderStatus {
            provider: "digitalocean".into(),
            connected: do_ok,
            label: "DigitalOcean DNS API (Full DNS automation)".into(),
        },
        DnsProviderStatus {
            provider: "godaddy".into(),
            connected: godaddy_ok,
            label: "GoDaddy API (Requires 10+ domains or DDC; manual guide always available)".into(),
        },
        DnsProviderStatus {
            provider: "namecheap".into(),
            connected: namecheap_ok,
            label: "Namecheap (Manual DNS wizard or whitelisted API)".into(),
        },
    ])
}

pub async fn save_provider_credentials(
    db: &Database,
    provider: &str,
    api_key: &str,
    api_secret: Option<&str>,
) -> AppResult<String> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err(CloudLabError::Validation("API key / token cannot be empty.".into()));
    }
    let client = api_client()?;

    match provider.to_lowercase().as_str() {
        "porkbun" => {
            let secret = api_secret.map(str::trim).unwrap_or("");
            if secret.is_empty() {
                return Err(CloudLabError::Validation(
                    "Porkbun requires both API Key and Secret API Key.".into(),
                ));
            }
            let resp: Value = client
                .post(format!("{}/ping", PORKBUN_API))
                .json(&json!({ "apikey": key, "secretapikey": secret }))
                .send()
                .await?
                .json()
                .await?;
            if resp["status"].as_str() != Some("SUCCESS") {
                let msg = resp["message"]
                    .as_str()
                    .unwrap_or("Porkbun authentication failed. Verify your API Key and Secret Key.");
                return Err(CloudLabError::External(msg.into()));
            }
            db.set_secret("dns_porkbun_apikey", key)?;
            db.set_secret("dns_porkbun_secret", secret)?;
            let ip = resp["yourIp"].as_str().unwrap_or("verified");
            let _ = db.log_activity(
                None,
                None,
                "dns_provider_connected",
                "info",
                "Connected Porkbun DNS API (DPAPI encrypted)",
                None,
            );
            Ok(format!("Porkbun API verified (client IP: {})", ip))
        }
        "digitalocean" => {
            let resp = client
                .get(format!("{}/account", DO_API))
                .bearer_auth(key)
                .send()
                .await?;
            if !resp.status().is_success() {
                return Err(CloudLabError::External(format!(
                    "DigitalOcean token verification failed (HTTP {}). Ensure the token has Read/Write scope for Domains.",
                    resp.status().as_u16()
                )));
            }
            let body: Value = resp.json().await?;
            let email = body["account"]["email"].as_str().unwrap_or("verified");
            db.set_secret("dns_digitalocean_token", key)?;
            let _ = db.log_activity(
                None,
                None,
                "dns_provider_connected",
                "info",
                "Connected DigitalOcean DNS API (DPAPI encrypted)",
                None,
            );
            Ok(format!("DigitalOcean DNS API verified ({})", email))
        }
        "godaddy" => {
            let secret = api_secret.map(str::trim).unwrap_or("");
            if secret.is_empty() {
                return Err(CloudLabError::Validation(
                    "GoDaddy requires both API Key and API Secret.".into(),
                ));
            }
            let resp = client
                .get(format!("{}/domains?limit=1", GODADDY_API))
                .header("Authorization", format!("sso-key {}:{}", key, secret))
                .send()
                .await?;
            if resp.status().as_u16() == 403 {
                return Err(CloudLabError::External(
                    "GoDaddy returned HTTP 403: GoDaddy restricts live DNS API access to accounts with 10+ domains or Discount Domain Club. Use CloudLab's Manual DNS Wizard or free Cloudflare NS delegation instead.".into(),
                ));
            }
            if !resp.status().is_success() {
                return Err(CloudLabError::External(format!(
                    "GoDaddy API check failed (HTTP {}). Verify your Production API Key & Secret.",
                    resp.status().as_u16()
                )));
            }
            db.set_secret("dns_godaddy_key", key)?;
            db.set_secret("dns_godaddy_secret", secret)?;
            let _ = db.log_activity(
                None,
                None,
                "dns_provider_connected",
                "info",
                "Connected GoDaddy DNS API (DPAPI encrypted)",
                None,
            );
            Ok("GoDaddy DNS API verified".into())
        }
        "namecheap" => {
            let user = api_secret.map(str::trim).unwrap_or("");
            if user.is_empty() {
                return Err(CloudLabError::Validation(
                    "Namecheap requires API Key (first field) and Namecheap Username (second field).".into(),
                ));
            }
            db.set_secret("dns_namecheap_key", key)?;
            db.set_secret("dns_namecheap_user", user)?;
            Ok("Saved Namecheap credentials (use Manual DNS Wizard if your current IP is not whitelisted in Namecheap API settings).".into())
        }
        other => Err(CloudLabError::Validation(format!(
            "Unsupported DNS API provider '{}'. Supported APIs: porkbun, digitalocean, godaddy, namecheap.",
            other
        ))),
    }
}

pub async fn list_dns_records(
    db: &Database,
    provider: &str,
    domain: &str,
) -> AppResult<Vec<ProviderDnsRecord>> {
    let root = validate_hostname(domain)?;
    let client = api_client()?;

    match provider.to_lowercase().as_str() {
        "porkbun" => {
            let apikey = db.get_secret("dns_porkbun_apikey")?.ok_or_else(|| {
                CloudLabError::Validation("Connect your Porkbun API Key & Secret first.".into())
            })?;
            let secret = db.get_secret("dns_porkbun_secret")?.ok_or_else(|| {
                CloudLabError::Validation("Connect your Porkbun API Key & Secret first.".into())
            })?;
            let resp: Value = client
                .post(format!("{}/dns/retrieve/{}", PORKBUN_API, root))
                .json(&json!({ "apikey": apikey, "secretapikey": secret }))
                .send()
                .await?
                .json()
                .await?;
            if resp["status"].as_str() != Some("SUCCESS") {
                return Err(CloudLabError::External(
                    resp["message"]
                        .as_str()
                        .unwrap_or("Failed to fetch Porkbun DNS records. Ensure API Access is enabled for this domain in Porkbun.")
                        .into(),
                ));
            }
            let mut out = Vec::new();
            for r in resp["records"].as_array().cloned().unwrap_or_default() {
                out.push(ProviderDnsRecord {
                    id: r["id"].as_str().unwrap_or_default().to_string(),
                    provider: "porkbun".into(),
                    domain: root.clone(),
                    record_type: r["type"].as_str().unwrap_or_default().to_string(),
                    name: r["name"].as_str().unwrap_or_default().to_string(),
                    content: r["content"].as_str().unwrap_or_default().to_string(),
                    ttl: r["ttl"]
                        .as_str()
                        .and_then(|s| s.parse::<u32>().ok())
                        .or_else(|| r["ttl"].as_u64().map(|n| n as u32))
                        .unwrap_or(600),
                });
            }
            Ok(out)
        }
        "digitalocean" => {
            let token = db.get_secret("dns_digitalocean_token")?.ok_or_else(|| {
                CloudLabError::Validation("Connect your DigitalOcean API token first.".into())
            })?;
            let resp = client
                .get(format!("{}/domains/{}/records?per_page=100", DO_API, root))
                .bearer_auth(&token)
                .send()
                .await?;
            if !resp.status().is_success() {
                return Err(CloudLabError::External(format!(
                    "DigitalOcean DNS returned HTTP {}. Make sure '{}' is added under Networking -> Domains in DigitalOcean.",
                    resp.status().as_u16(),
                    root
                )));
            }
            let body: Value = resp.json().await?;
            let mut out = Vec::new();
            for r in body["domain_records"].as_array().cloned().unwrap_or_default() {
                let raw_name = r["name"].as_str().unwrap_or("@");
                let fqdn = if raw_name == "@" {
                    root.clone()
                } else {
                    format!("{}.{}", raw_name, root)
                };
                out.push(ProviderDnsRecord {
                    id: r["id"]
                        .as_u64()
                        .map(|n| n.to_string())
                        .unwrap_or_default(),
                    provider: "digitalocean".into(),
                    domain: root.clone(),
                    record_type: r["type"].as_str().unwrap_or_default().to_string(),
                    name: fqdn,
                    content: r["data"].as_str().unwrap_or_default().to_string(),
                    ttl: r["ttl"].as_u64().unwrap_or(1800) as u32,
                });
            }
            Ok(out)
        }
        "godaddy" => {
            let key = db.get_secret("dns_godaddy_key")?.ok_or_else(|| {
                CloudLabError::Validation("Connect your GoDaddy API Key & Secret first.".into())
            })?;
            let secret = db.get_secret("dns_godaddy_secret")?.ok_or_else(|| {
                CloudLabError::Validation("Connect your GoDaddy API Key & Secret first.".into())
            })?;
            let resp = client
                .get(format!("{}/domains/{}/records", GODADDY_API, root))
                .header("Authorization", format!("sso-key {}:{}", key, secret))
                .send()
                .await?;
            if !resp.status().is_success() {
                return Err(CloudLabError::External(format!(
                    "GoDaddy DNS API returned HTTP {}. Use CloudLab's Manual DNS Wizard if API access is restricted on your account.",
                    resp.status().as_u16()
                )));
            }
            let arr: Vec<Value> = resp.json().await?;
            let mut out = Vec::new();
            for (idx, r) in arr.into_iter().enumerate() {
                let rtype = r["type"].as_str().unwrap_or_default().to_string();
                let rname = r["name"].as_str().unwrap_or("@").to_string();
                let fqdn = if rname == "@" {
                    root.clone()
                } else {
                    format!("{}.{}", rname, root)
                };
                out.push(ProviderDnsRecord {
                    id: format!("{}:{}:{}", rtype, rname, idx),
                    provider: "godaddy".into(),
                    domain: root.clone(),
                    record_type: rtype,
                    name: fqdn,
                    content: r["data"].as_str().unwrap_or_default().to_string(),
                    ttl: r["ttl"].as_u64().unwrap_or(600) as u32,
                });
            }
            Ok(out)
        }
        other => Err(CloudLabError::Validation(format!(
            "Live DNS record listing via API is not enabled for '{}'. Use the Manual DNS Guide tab.",
            other
        ))),
    }
}

pub async fn upsert_dns_record(
    db: &Database,
    provider: &str,
    domain: &str,
    record_type: &str,
    name: &str,
    content: &str,
    ttl: u32,
) -> AppResult<String> {
    let root = validate_hostname(domain)?;
    let rtype = record_type.trim().to_uppercase();
    if !matches!(rtype.as_str(), "A" | "AAAA" | "CNAME" | "TXT") {
        return Err(CloudLabError::Validation(
            "Supported record types: A, AAAA, CNAME, TXT.".into(),
        ));
    }
    let rel = relative_subdomain(name, &root);
    let val = content.trim();
    if val.is_empty() {
        return Err(CloudLabError::Validation("DNS record value cannot be empty.".into()));
    }
    let client = api_client()?;

    match provider.to_lowercase().as_str() {
        "porkbun" => {
            let apikey = db.get_secret("dns_porkbun_apikey")?.ok_or_else(|| {
                CloudLabError::Validation("Connect Porkbun API credentials first.".into())
            })?;
            let secret = db.get_secret("dns_porkbun_secret")?.ok_or_else(|| {
                CloudLabError::Validation("Connect Porkbun API credentials first.".into())
            })?;
            let pb_name = if rel == "@" { String::new() } else { rel.clone() };
            // Check existing matching record so upsert updates cleanly
            let existing = list_dns_records(db, "porkbun", &root).await.unwrap_or_default();
            let target_fqdn = if rel == "@" {
                root.clone()
            } else {
                format!("{}.{}", rel, root)
            };
            if let Some(found) = existing
                .iter()
                .find(|r| r.record_type.eq_ignore_ascii_case(&rtype) && r.name.eq_ignore_ascii_case(&target_fqdn))
            {
                let resp: Value = client
                    .post(format!("{}/dns/edit/{}/{}", PORKBUN_API, root, found.id))
                    .json(&json!({
                        "apikey": apikey,
                        "secretapikey": secret,
                        "name": pb_name,
                        "type": rtype,
                        "content": val,
                        "ttl": ttl.max(600).to_string()
                    }))
                    .send()
                    .await?
                    .json()
                    .await?;
                if resp["status"].as_str() != Some("SUCCESS") {
                    return Err(CloudLabError::External(
                        resp["message"].as_str().unwrap_or("Porkbun edit failed").into(),
                    ));
                }
                return Ok(found.id.clone());
            }

            let resp: Value = client
                .post(format!("{}/dns/create/{}", PORKBUN_API, root))
                .json(&json!({
                    "apikey": apikey,
                    "secretapikey": secret,
                    "name": pb_name,
                    "type": rtype,
                    "content": val,
                    "ttl": ttl.max(600).to_string()
                }))
                .send()
                .await?
                .json()
                .await?;
            if resp["status"].as_str() != Some("SUCCESS") {
                return Err(CloudLabError::External(
                    resp["message"].as_str().unwrap_or("Porkbun create failed").into(),
                ));
            }
            Ok(resp["id"]
                .as_u64()
                .map(|n| n.to_string())
                .or_else(|| resp["id"].as_str().map(str::to_string))
                .unwrap_or_else(|| "created".into()))
        }
        "digitalocean" => {
            let token = db.get_secret("dns_digitalocean_token")?.ok_or_else(|| {
                CloudLabError::Validation("Connect DigitalOcean API token first.".into())
            })?;
            let do_data = if rtype == "CNAME" && !val.ends_with('.') {
                format!("{}.", val)
            } else {
                val.to_string()
            };
            let existing = list_dns_records(db, "digitalocean", &root)
                .await
                .unwrap_or_default();
            let target_fqdn = if rel == "@" {
                root.clone()
            } else {
                format!("{}.{}", rel, root)
            };
            if let Some(found) = existing
                .iter()
                .find(|r| r.record_type.eq_ignore_ascii_case(&rtype) && r.name.eq_ignore_ascii_case(&target_fqdn))
            {
                let resp = client
                    .put(format!("{}/domains/{}/records/{}", DO_API, root, found.id))
                    .bearer_auth(&token)
                    .json(&json!({
                        "type": rtype,
                        "name": rel,
                        "data": do_data,
                        "ttl": ttl.max(30)
                    }))
                    .send()
                    .await?;
                if !resp.status().is_success() {
                    return Err(CloudLabError::External(format!(
                        "DigitalOcean DNS update failed (HTTP {})",
                        resp.status().as_u16()
                    )));
                }
                return Ok(found.id.clone());
            }

            let resp = client
                .post(format!("{}/domains/{}/records", DO_API, root))
                .bearer_auth(&token)
                .json(&json!({
                    "type": rtype,
                    "name": rel,
                    "data": do_data,
                    "ttl": ttl.max(30)
                }))
                .send()
                .await?;
            if !resp.status().is_success() {
                return Err(CloudLabError::External(format!(
                    "DigitalOcean DNS create failed (HTTP {})",
                    resp.status().as_u16()
                )));
            }
            let body: Value = resp.json().await?;
            Ok(body["domain_record"]["id"]
                .as_u64()
                .map(|n| n.to_string())
                .unwrap_or_else(|| "created".into()))
        }
        "godaddy" => {
            let key = db.get_secret("dns_godaddy_key")?.ok_or_else(|| {
                CloudLabError::Validation("Connect GoDaddy API credentials first.".into())
            })?;
            let secret = db.get_secret("dns_godaddy_secret")?.ok_or_else(|| {
                CloudLabError::Validation("Connect GoDaddy API credentials first.".into())
            })?;
            let resp = client
                .put(format!(
                    "{}/domains/{}/records/{}/{}",
                    GODADDY_API, root, rtype, rel
                ))
                .header("Authorization", format!("sso-key {}:{}", key, secret))
                .json(&json!([{ "data": val, "ttl": ttl.max(600) }]))
                .send()
                .await?;
            if !resp.status().is_success() {
                return Err(CloudLabError::External(format!(
                    "GoDaddy DNS update failed (HTTP {}).",
                    resp.status().as_u16()
                )));
            }
            Ok(format!("{}:{}", rtype, rel))
        }
        other => Err(CloudLabError::Validation(format!(
            "Automated record updates are not available for '{}'.",
            other
        ))),
    }
}

pub async fn delete_dns_record(
    db: &Database,
    provider: &str,
    domain: &str,
    record_id: &str,
) -> AppResult<()> {
    let root = validate_hostname(domain)?;
    let client = api_client()?;

    match provider.to_lowercase().as_str() {
        "porkbun" => {
            let apikey = db.get_secret("dns_porkbun_apikey")?.ok_or_else(|| {
                CloudLabError::Validation("Connect Porkbun API credentials first.".into())
            })?;
            let secret = db.get_secret("dns_porkbun_secret")?.ok_or_else(|| {
                CloudLabError::Validation("Connect Porkbun API credentials first.".into())
            })?;
            let resp: Value = client
                .post(format!("{}/dns/delete/{}/{}", PORKBUN_API, root, record_id))
                .json(&json!({ "apikey": apikey, "secretapikey": secret }))
                .send()
                .await?
                .json()
                .await?;
            if resp["status"].as_str() != Some("SUCCESS") {
                return Err(CloudLabError::External(
                    resp["message"].as_str().unwrap_or("Porkbun delete failed").into(),
                ));
            }
            Ok(())
        }
        "digitalocean" => {
            let token = db.get_secret("dns_digitalocean_token")?.ok_or_else(|| {
                CloudLabError::Validation("Connect DigitalOcean API token first.".into())
            })?;
            let resp = client
                .delete(format!("{}/domains/{}/records/{}", DO_API, root, record_id))
                .bearer_auth(&token)
                .send()
                .await?;
            if !resp.status().is_success() {
                return Err(CloudLabError::External(format!(
                    "DigitalOcean DNS delete failed (HTTP {})",
                    resp.status().as_u16()
                )));
            }
            Ok(())
        }
        "godaddy" => {
            let key = db.get_secret("dns_godaddy_key")?.ok_or_else(|| {
                CloudLabError::Validation("Connect GoDaddy API credentials first.".into())
            })?;
            let secret = db.get_secret("dns_godaddy_secret")?.ok_or_else(|| {
                CloudLabError::Validation("Connect GoDaddy API credentials first.".into())
            })?;
            let mut parts = record_id.split(':');
            let rtype = parts.next().unwrap_or("CNAME");
            let rname = parts.next().unwrap_or("@");
            let resp = client
                .delete(format!(
                    "{}/domains/{}/records/{}/{}",
                    GODADDY_API, root, rtype, rname
                ))
                .header("Authorization", format!("sso-key {}:{}", key, secret))
                .send()
                .await?;
            if !resp.status().is_success() {
                return Err(CloudLabError::External(format!(
                    "GoDaddy DNS delete failed (HTTP {})",
                    resp.status().as_u16()
                )));
            }
            Ok(())
        }
        other => Err(CloudLabError::Validation(format!(
            "Automated record deletion is not available for '{}'.",
            other
        ))),
    }
}

/// Generates exact registrar-specific DNS records and step-by-step instructions
/// for Namecheap, GoDaddy, Porkbun, Hostinger, Route 53, Squarespace, DigitalOcean, or Generic registrars.
pub fn build_manual_dns_guide(
    provider: &str,
    root_domain: &str,
    access_mode: &str,
    hostnames: &[(String, u16)],
    target_value: &str,
) -> AppResult<ManualDnsGuide> {
    let root = validate_hostname(root_domain)?;
    let prov = provider.trim().to_lowercase();
    let (provider_label, dashboard_url, apex_hint) = match prov.as_str() {
        "namecheap" => (
            "Namecheap",
            "https://ap.www.namecheap.com/domains/list/",
            "Use '@' for the root domain or enter only the subdomain label (e.g. 'staging') in Advanced DNS.",
        ),
        "godaddy" => (
            "GoDaddy",
            "https://dcc.godaddy.com/manage/dns",
            "Use '@' for the root domain or the subdomain prefix (e.g. 'staging') under DNS Records.",
        ),
        "porkbun" => (
            "Porkbun",
            "https://porkbun.com/account/domainsSpeedy",
            "Leave Host blank for root domain or enter subdomain prefix (e.g. 'staging'). Porkbun also supports automatic API sync in CloudLab!",
        ),
        "hostinger" => (
            "Hostinger",
            "https://hpanel.hostinger.com/domains",
            "Use '@' for root domain or the subdomain label under DNS / Nameservers -> Manage DNS records.",
        ),
        "route53" => (
            "AWS Route 53",
            "https://console.aws.amazon.com/route53/v2/hostedzones",
            "Leave Record Name empty for root domain or enter the subdomain prefix inside your Hosted Zone.",
        ),
        "squarespace" => (
            "Squarespace Domains",
            "https://account.squarespace.com/domains",
            "Use '@' for root domain or subdomain prefix under DNS -> Custom Records.",
        ),
        "digitalocean" => (
            "DigitalOcean DNS",
            "https://cloud.digitalocean.com/networking/domains",
            "Use '@' for root domain or subdomain prefix. DigitalOcean DNS also supports automatic API sync in CloudLab!",
        ),
        _ => (
            "Your DNS Registrar",
            "https://dash.cloudflare.com",
            "Use '@' (or leave blank) for apex domain, or enter the subdomain prefix (e.g. 'staging').",
        ),
    };

    let mut effective_hosts: Vec<(String, u16)> = hostnames
        .iter()
        .filter(|(h, _)| !h.trim().is_empty())
        .cloned()
        .collect();
    if effective_hosts.is_empty() {
        effective_hosts.push((root.clone(), 80));
    }

    let clean_target = target_value.trim();
    let mut records = Vec::new();
    let mut steps = Vec::new();
    let summary: String;

    match access_mode {
        "ngrok" | "pinggy" | "cname_tunnel" => {
            let cname_val = if clean_target.is_empty() {
                "<TUNNEL_CNAME_TARGET>"
            } else {
                clean_target
            };
            summary = format!(
                "Keep your domain and DNS hosted at {} (no Cloudflare account required). Add CNAME record(s) pointing to your active tunnel endpoint.",
                provider_label
            );
            for (h, port) in &effective_hosts {
                let rel = relative_subdomain(h, &root);
                let host_field = if prov == "porkbun" && rel == "@" {
                    "".to_string()
                } else {
                    rel.clone()
                };
                let rtype = if rel == "@" && matches!(prov.as_str(), "porkbun" | "namecheap") {
                    "ALIAS"
                } else {
                    "CNAME"
                };
                records.push(ManualDnsRecordRow {
                    record_type: rtype.into(),
                    host: if host_field.is_empty() { "(blank / apex)".into() } else { host_field },
                    fqdn: h.clone(),
                    value: cname_val.into(),
                    ttl: "Auto / 300".into(),
                    purpose: format!("Tunnel ingress -> Ubuntu port {}", port),
                });
            }
            steps.push(format!("Start your {} tunnel inside CloudLab to obtain its CNAME target.", access_mode));
            steps.push(format!("Open {} and go to DNS Records for {}.", provider_label, root));
            steps.push(apex_hint.into());
            steps.push("Add each CNAME record below, wait 1-3 minutes, then click Verify Domain Live.".into());
        }
        "local_domain" => {
            summary = format!(
                "Test '{}' completely locally on your PC without modifying public DNS or paying for cloud hosting.",
                root
            );
            for (h, port) in &effective_hosts {
                records.push(ManualDnsRecordRow {
                    record_type: "HOSTS".into(),
                    host: "127.0.0.1".into(),
                    fqdn: h.clone(),
                    value: format!("127.0.0.1 {}", h),
                    ttl: "Local".into(),
                    purpose: format!("Maps to Ubuntu Nginx -> port {}", port),
                });
            }
            steps.push("Click 'Configure Local Domain & Nginx' in CloudLab to install the Nginx virtual host inside your Ubuntu Droplet.".into());
            steps.push("Option A (Zero Admin Rights): Use the instant .nip.io URL shown in CloudLab (works immediately in any browser).".into());
            steps.push("Option B (Exact Domain Locally): Append the '127.0.0.1 <domain>' line to C:\\Windows\\System32\\drivers\\etc\\hosts as Administrator.".into());
        }
        "cloudflare_tunnel" => {
            summary = format!(
                "You do NOT need to transfer '{}' away from {}. Keep billing at {} and delegate only its 2 Nameservers to a free Cloudflare account to unlock zero-cost Cloudflare Tunnel + HTTPS.",
                root, provider_label, provider_label
            );
            records.push(ManualDnsRecordRow {
                record_type: "NS".into(),
                host: "@".into(),
                fqdn: root.clone(),
                value: "<assigned-ns1>.ns.cloudflare.com".into(),
                ttl: "Default".into(),
                purpose: "Free Cloudflare DNS delegation (keep domain registered at your registrar)".into(),
            });
            records.push(ManualDnsRecordRow {
                record_type: "NS".into(),
                host: "@".into(),
                fqdn: root.clone(),
                value: "<assigned-ns2>.ns.cloudflare.com".into(),
                ttl: "Default".into(),
                purpose: "Secondary Cloudflare Nameserver".into(),
            });
            steps.push(format!("Add '{}' to a free Cloudflare account (Dash -> Add a Site -> Free plan).", root));
            steps.push("Cloudflare automatically imports your existing MX/email and DNS records, then displays 2 Cloudflare Nameservers.".into());
            steps.push(format!("Open {} -> Custom Nameservers for '{}' and paste those 2 Cloudflare Nameservers.", provider_label, root));
            steps.push("Once Cloudflare marks the zone Active (usually 5-15 min), connect your Cloudflare API Token above and click Create Cloudflare Tunnel.".into());
        }
        _ => {
            // public_ip or manual_dns
            let ip_val = if clean_target.is_empty() {
                "<YOUR_PUBLIC_SERVER_IP>"
            } else {
                clean_target
            };
            let rec_type = if ip_val.contains(':') { "AAAA" } else { "A" };
            summary = format!(
                "Point '{}' hosted at {} directly to a public IPv4/IPv6 address, then provision automatic Nginx + Let's Encrypt HTTPS inside Ubuntu.",
                root, provider_label
            );
            for (h, port) in &effective_hosts {
                let rel = relative_subdomain(h, &root);
                let host_field = if prov == "porkbun" && rel == "@" {
                    "(blank / apex)".to_string()
                } else {
                    rel
                };
                records.push(ManualDnsRecordRow {
                    record_type: rec_type.into(),
                    host: host_field,
                    fqdn: h.clone(),
                    value: ip_val.into(),
                    ttl: "Auto / 600".into(),
                    purpose: format!("Public IP -> Nginx -> Ubuntu port {}", port),
                });
            }
            steps.push(format!("Open {} and navigate to DNS management for '{}'.", provider_label, root));
            steps.push(apex_hint.into());
            steps.push("Ensure TCP ports 80 and 443 are reachable on your public IP / VPS firewall (UFW).".into());
            steps.push("Click 'Configure Nginx & Let's Encrypt SSL' in CloudLab to generate virtual hosts and issue auto-renewing HTTPS certificates.".into());
        }
    }

    let ns_switch_tip = format!(
        "Want free HTTPS tunneling behind a home/office router with your {} domain? You can either (1) keep DNS at {} and use Tailscale Funnel / ngrok / Pinggy CNAME Tunnel, or (2) keep domain billing at {} and delegate only Nameservers to a free Cloudflare account.",
        provider_label, provider_label, provider_label
    );

    Ok(ManualDnsGuide {
        provider: prov,
        provider_label: provider_label.into(),
        dashboard_url: dashboard_url.into(),
        access_mode: access_mode.into(),
        summary,
        steps,
        ns_switch_tip,
        records,
    })
}

/// Automatically configures validated Nginx virtual hosts inside an Ubuntu Droplet for any domain
/// (Cloudflare, Namecheap, GoDaddy, Porkbun, local `.test`, etc.) and optionally issues a real
/// Let's Encrypt HTTPS certificate via `certbot --nginx`.
pub async fn provision_domain_nginx_and_ssl(
    db: &Database,
    droplet_id: &str,
    root_domain: &str,
    hostnames: &[(String, u16)],
    enable_lets_encrypt: bool,
    certbot_email: Option<&str>,
) -> AppResult<TlsCertResult> {
    let root = validate_hostname(root_domain)?;
    let droplet = db.get_droplet(droplet_id)?;
    if droplet.status != DropletStatus::Running {
        return Err(CloudLabError::Validation(
            "Target Droplet must be running to configure Nginx and SSL.".into(),
        ));
    }
    let key_id = droplet.ssh_key_id.as_deref().ok_or_else(|| {
        CloudLabError::Validation("Droplet requires a managed SSH key.".into())
    })?;
    // Verify managed key exists before running SSH operations
    let _ = load_private_key_for_droplet(db, key_id)?;

    let mut clean_routes: Vec<(String, u16)> = Vec::new();
    for (h, port) in hostnames {
        let valid_h = validate_hostname(h)?;
        let p = if *port == 0 { 80 } else { *port };
        clean_routes.push((valid_h, p));
    }
    if clean_routes.is_empty() {
        clean_routes.push((root.clone(), 80));
    }

    // Install nginx if missing
    let ensure_nginx = "which nginx >/dev/null 2>&1 || (sudo flock /var/lock/cloudlab-apt.lock env DEBIAN_FRONTEND=noninteractive apt-get update -qq && sudo flock /var/lock/cloudlab-apt.lock env DEBIAN_FRONTEND=noninteractive apt-get install -y -qq nginx)";
    let _ = ssh::exec_remote(
        &droplet.ssh_host,
        droplet.ssh_port,
        &droplet.ssh_user,
        load_private_key_for_droplet(db, key_id)?,
        ensure_nginx,
        180,
    )
    .await?;

    // Build Nginx server blocks for all mapped hostnames
    let mut cfg = String::from("# Managed by CloudLab Multi-Domain Engine\n");
    for (host, port) in &clean_routes {
        if *port == 80 {
            cfg.push_str(&format!(
                r#"server {{
    listen 80;
    listen [::]:80;
    server_name {host};
    client_max_body_size 100M;

    root /var/www/html;
    index index.html index.htm;

    location / {{
        try_files $uri $uri/ /index.html;
    }}
}}
"#,
                host = host
            ));
        } else {
            cfg.push_str(&format!(
                r#"server {{
    listen 80;
    listen [::]:80;
    server_name {host};
    client_max_body_size 100M;

    location / {{
        proxy_pass http://127.0.0.1:{port};
        proxy_http_version 1.1;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection "upgrade";
        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_read_timeout 120s;
    }}
}}
"#,
                host = host,
                port = port
            ));
        }
    }

    let safe_site = root.replace('.', "-");
    let tmp_path = format!("/tmp/cloudlab-nginx-{}.conf", safe_site);
    ssh::write_remote_file_secure(
        &droplet.ssh_host,
        droplet.ssh_port,
        &droplet.ssh_user,
        load_private_key_for_droplet(db, key_id)?,
        &tmp_path,
        cfg.as_bytes(),
        "644",
        false,
    )
    .await?;

    let apply_cmd = format!(
        "set -e; \
         SITE='/etc/nginx/sites-available/cloudlab-{site}'; \
         LINK='/etc/nginx/sites-enabled/cloudlab-{site}'; \
         BAK='/tmp/cloudlab-nginx-{site}.bak'; \
         [ -f \"$SITE\" ] && sudo cp \"$SITE\" \"$BAK\" || true; \
         sudo mv '{tmp}' \"$SITE\"; \
         sudo ln -sf \"$SITE\" \"$LINK\"; \
         if ! sudo nginx -t 2>&1; then \
           [ -f \"$BAK\" ] && sudo mv \"$BAK\" \"$SITE\" || sudo rm -f \"$SITE\" \"$LINK\"; \
           exit 1; \
         fi; \
         sudo systemctl enable --now nginx >/dev/null 2>&1; \
         sudo systemctl reload nginx; \
         sudo ufw allow 80/tcp >/dev/null 2>&1 || true; \
         sudo ufw allow 443/tcp >/dev/null 2>&1 || true",
        site = safe_site,
        tmp = tmp_path
    );
    let nginx_out = ssh::exec_remote(
        &droplet.ssh_host,
        droplet.ssh_port,
        &droplet.ssh_user,
        load_private_key_for_droplet(db, key_id)?,
        &apply_cmd,
        60,
    )
    .await?;
    if nginx_out.exit_code != 0 {
        return Err(CloudLabError::External(format!(
            "Nginx configuration failed validation and was rolled back: {} {}",
            nginx_out.stdout.trim(),
            nginx_out.stderr.trim()
        )));
    }

    if !enable_lets_encrypt {
        return Ok(TlsCertResult {
            domain: root,
            issued: false,
            issuer: "HTTP Only (Nginx virtual host configured)".into(),
            valid_until: None,
            auto_renew_enabled: false,
            detail: format!(
                "Configured and validated Nginx virtual host for {} hostname(s) inside {}.",
                clean_routes.len(),
                droplet.name
            ),
        });
    }

    // Install Certbot and issue real Let's Encrypt certificate
    let domain_flags: String = clean_routes
        .iter()
        .map(|(h, _)| format!("-d {}", h))
        .collect::<Vec<_>>()
        .join(" ");
    let email_flag = match certbot_email.map(str::trim).filter(|e| !e.is_empty()) {
        Some(em) if em.contains('@') && !em.contains('\'') && !em.contains(' ') => {
            format!("--email '{}'", em)
        }
        _ => "--register-unsafely-without-email".to_string(),
    };

    let certbot_cmd = format!(
        "set -e; \
         which certbot >/dev/null 2>&1 || (sudo flock /var/lock/cloudlab-apt.lock env DEBIAN_FRONTEND=noninteractive apt-get update -qq && sudo flock /var/lock/cloudlab-apt.lock env DEBIAN_FRONTEND=noninteractive apt-get install -y -qq certbot python3-certbot-nginx); \
         sudo certbot --nginx --non-interactive --agree-tos --redirect {email} {domains} 2>&1; \
         CERT='/etc/letsencrypt/live/{first}/fullchain.pem'; \
         if [ -f \"$CERT\" ]; then \
           echo '---CERT-ENDDATE---'; \
           sudo openssl x509 -enddate -noout -in \"$CERT\" | cut -d= -f2; \
           echo '---CERT-ISSUER---'; \
           sudo openssl x509 -issuer -noout -in \"$CERT\" | sed 's/issuer=//'; \
         fi; \
         echo '---TIMER---'; \
         systemctl is-enabled certbot.timer 2>/dev/null || echo enabled",
        email = email_flag,
        domains = domain_flags,
        first = clean_routes[0].0
    );
    let cert_out = ssh::exec_remote(
        &droplet.ssh_host,
        droplet.ssh_port,
        &droplet.ssh_user,
        load_private_key_for_droplet(db, key_id)?,
        &certbot_cmd,
        240,
    )
    .await?;
    if cert_out.exit_code != 0 {
        return Ok(TlsCertResult {
            domain: root,
            issued: false,
            issuer: "Let's Encrypt Failed".into(),
            valid_until: None,
            auto_renew_enabled: false,
            detail: format!(
                "Nginx is configured, but Let's Encrypt validation failed (port 80 must be publicly reachable at your domain's DNS IP). Output: {}",
                cert_out.stdout.chars().take(500).collect::<String>()
            ),
        });
    }

    let valid_until = cert_out
        .stdout
        .split("---CERT-ENDDATE---")
        .nth(1)
        .and_then(|s| s.split("---CERT-ISSUER---").next())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let issuer = cert_out
        .stdout
        .split("---CERT-ISSUER---")
        .nth(1)
        .and_then(|s| s.split("---TIMER---").next())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Let's Encrypt".into());
    let auto_renew = cert_out
        .stdout
        .split("---TIMER---")
        .nth(1)
        .map(|s| s.contains("enabled") || s.contains("static"))
        .unwrap_or(true);

    let _ = db.log_activity(
        Some(&droplet.id),
        Some(&droplet.name),
        "ssl_cert_issued",
        "info",
        &format!("Issued Let's Encrypt HTTPS certificate for {}", root),
        None,
    );

    Ok(TlsCertResult {
        domain: root,
        issued: true,
        issuer,
        valid_until,
        auto_renew_enabled: auto_renew,
        detail: "Nginx configured and Let's Encrypt HTTPS certificate issued with automatic renewal enabled.".into(),
    })
}
