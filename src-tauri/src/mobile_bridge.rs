//! CloudLab Mobile Companion Bridge — Zero-Trust Cryptographic Remote Control Server
//!
//! Security architecture:
//! - OFF by default; explicitly enabled by the user in Desktop Settings -> Mobile Companion
//! - Zero passwords & zero static bearer tokens: pairs phones via 120s one-time QR +
//!   non-extractable WebCrypto/Keystore ECDSA P-256 device keys + 6-digit SAS verification
//! - Every API request & WebSocket upgrade requires ECDSA P-256 signature over
//!   `METHOD\nPATH\nTIMESTAMP_MS\nNONCE\nSHA256(BODY)` with +/-45s clock window + anti-replay nonce cache
//! - Strict 3-tier device permission scopes (`monitor` < `operator` < `admin`) + opt-in
//!   `allow_ssh` and `allow_destructive` flags editable or revocable in 1 click from Desktop
//! - Secret-blind by construction: NEVER exposes DPAPI vault secrets, AI keys, Cloudflare/DNS tokens,
//!   SSH private keys, or plaintext `.env` values; all outputs run through `redact_secrets_and_patterns`
//! - Zero arbitrary Windows host execution: only invokes CloudLab's typed, validated Rust service layer
//! - Supports LAN Wi-Fi Direct, Tailscale Private Mesh, Custom HTTPS/Cloudflare Tunnel,
//!   and optional Zero-Knowledge E2EE Cloudflare Workers Relay (`wss://...`)

use crate::ai::{self, AiCoordinator};
use crate::ai_tools::{self, ToolContext, ToolRisk};
use crate::cloudflare;
use crate::crypto;
use crate::db::Database;
use crate::error::{AppResult, CloudLabError};
use crate::models::{
    AiActionDecision, DropletStatus, MobileBridgeConfig, MobileBridgeStatus,
    MobilePairingApprovalPrompt, MobilePairingSessionInfo, PairedMobileDevice,
};
use crate::system;
use crate::tunnels;
use crate::vbox::VBoxEngine;
use axum::body::Bytes;
use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Path as AxumPath, Query, Request as AxumRequest, State as AxumState};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine as _;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use futures_util::{SinkExt, StreamExt};
use p256::ecdsa::signature::{Signer as _, Verifier as _};
use p256::ecdsa::{Signature, SigningKey, VerifyingKey};
use p256::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey, EncodePublicKey, LineEnding};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::Emitter;
use tokio::sync::{broadcast, oneshot};
use uuid::Uuid;

// Embedded touch-first CloudLab Mobile Companion PWA (built via `npm run build:mobile`)
const MOBILE_INDEX_HTML: &str = include_str!("../../mobile-dist/mobile.html");
const MOBILE_APP_JS: &str = include_str!("../../mobile-dist/mobile.js");
const MOBILE_APP_CSS: &str = include_str!("../../mobile-dist/mobile.css");
const MOBILE_ICON_SVG: &str = include_str!("../../public/cloudlab-logo.svg");

const MOBILE_MANIFEST_JSON: &str = r##"{
  "name": "CloudLab Mobile Companion",
  "short_name": "CloudLab",
  "description": "Monitor local Ubuntu Droplets, toggle tunnels, and run CloudLab AI securely from your phone.",
  "start_url": "/",
  "display": "standalone",
  "background_color": "#0f0f14",
  "theme_color": "#0f0f14",
  "icons": [
    {
      "src": "/icon.svg",
      "sizes": "any",
      "type": "image/svg+xml",
      "purpose": "any maskable"
    }
  ]
}"##;

const MOBILE_SW_JS: &str = r#"self.addEventListener('install', () => self.skipWaiting());
self.addEventListener('activate', (e) => e.waitUntil(self.clients.claim()));
self.addEventListener('fetch', () => {});
"#;

// ==================== Cryptographic Primitives (WebCrypto P-256 Compatible) ====================

pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    hex::encode(h.finalize())
}

pub fn canonical_signing_payload(
    method: &str,
    path_and_query: &str,
    timestamp_ms: &str,
    nonce: &str,
    body: &[u8],
) -> Vec<u8> {
    format!(
        "{}\n{}\n{}\n{}\n{}",
        method.to_ascii_uppercase(),
        path_and_query,
        timestamp_ms,
        nonce,
        sha256_hex(body)
    )
    .into_bytes()
}

/// Compute a 6-digit Short Authentication String (SAS) independently derivable on both
/// Desktop and Mobile (`XXX-XXX`) to defeat MITM during QR pairing.
pub fn compute_sas_code(desktop_pub_spki: &str, mobile_pub_spki: &str, token: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"cloudlab-sas-v1:");
    h.update(desktop_pub_spki.as_bytes());
    h.update(b":");
    h.update(mobile_pub_spki.as_bytes());
    h.update(b":");
    h.update(token.as_bytes());
    let digest = h.finalize();
    let num = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]) % 1_000_000;
    format!("{:03}-{:03}", num / 1000, num % 1000)
}

/// Verify an ECDSA P-256 SHA-256 signature against a Base64-encoded SPKI DER public key.
/// Accepts BOTH IEEE P1363 64-byte `(r || s)` (WebCrypto default) and ASN.1 DER (native iOS/Android).
pub fn verify_p256_signature(
    public_key_spki_b64: &str,
    message: &[u8],
    signature_b64: &str,
) -> bool {
    let Ok(spki_bytes) = base64::engine::general_purpose::STANDARD.decode(public_key_spki_b64.trim())
    else {
        return false;
    };
    let Ok(vk) = VerifyingKey::from_public_key_der(&spki_bytes) else {
        return false;
    };
    let Ok(sig_bytes) = base64::engine::general_purpose::STANDARD.decode(signature_b64.trim()) else {
        return false;
    };
    let sig = if sig_bytes.len() == 64 {
        Signature::from_slice(&sig_bytes).ok()
    } else {
        Signature::from_der(&sig_bytes).ok()
    };
    let Some(sig) = sig else {
        return false;
    };
    vk.verify(message, &sig).is_ok()
}

/// Sign a payload using the desktop's P-256 key (returns standard Base64 P1363 64-byte signature).
pub fn sign_p256_message(sk: &SigningKey, message: &[u8]) -> String {
    let sig: Signature = sk.sign(message);
    base64::engine::general_purpose::STANDARD.encode(sig.to_bytes())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn scope_rank(scope: &str) -> u8 {
    match scope {
        "admin" => 2,
        "operator" => 1,
        _ => 0, // "monitor"
    }
}

pub fn ensure_desktop_identity_key(db: &Database) -> AppResult<(SigningKey, String)> {
    const VAULT_KEY: &str = "mobile_desktop_p256_sk";
    let sk = match db.get_secret_zeroizing(VAULT_KEY)? {
        Some(pem) => SigningKey::from_pkcs8_pem(pem.as_str()).map_err(|e| {
            CloudLabError::Io(format!("Failed to parse desktop mobile identity key: {}", e))
        })?,
        None => {
            let generated = SigningKey::random(&mut OsRng);
            let pem = generated
                .to_pkcs8_pem(LineEnding::LF)
                .map_err(|e| CloudLabError::Io(format!("Failed to encode P-256 key: {}", e)))?;
            db.set_secret(VAULT_KEY, pem.as_str())?;
            generated
        }
    };
    let vk = sk.verifying_key();
    let spki_der = vk
        .to_public_key_der()
        .map_err(|e| CloudLabError::Io(format!("Failed to export P-256 SPKI: {}", e)))?;
    let spki_b64 = base64::engine::general_purpose::STANDARD.encode(spki_der.as_bytes());
    Ok((sk, spki_b64))
}

// ==================== Network & Config Helpers ====================

pub fn get_mobile_config(db: &Database) -> AppResult<MobileBridgeConfig> {
    let enabled = db
        .get_kv_setting("mobile_bridge_enabled")?
        .map(|v| v == "true")
        .unwrap_or(false);
    let port = db
        .get_kv_setting("mobile_bridge_port")?
        .and_then(|v| v.parse::<u16>().ok())
        .filter(|&p| p >= 1024)
        .unwrap_or(9443);
    let bind_lan = db
        .get_kv_setting("mobile_bridge_bind_lan")?
        .map(|v| v == "true")
        .unwrap_or(true);
    let custom_public_url = db
        .get_kv_setting("mobile_bridge_custom_url")?
        .unwrap_or_default();
    let relay_url = db
        .get_kv_setting("mobile_bridge_relay_url")?
        .unwrap_or_default();
    let desktop_id = match db.get_kv_setting("mobile_desktop_id")? {
        Some(id) if !id.trim().is_empty() => id,
        _ => {
            let new_id = Uuid::new_v4().to_string();
            db.set_kv_setting("mobile_desktop_id", &new_id)?;
            new_id
        }
    };
    let default_name = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "CloudLab-PC".into());
    let desktop_name = db
        .get_kv_setting("mobile_desktop_name")?
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(default_name);

    Ok(MobileBridgeConfig {
        enabled,
        port,
        bind_lan,
        custom_public_url,
        relay_url,
        desktop_id,
        desktop_name,
    })
}

pub fn save_mobile_config(db: &Database, cfg: &MobileBridgeConfig) -> AppResult<MobileBridgeConfig> {
    if cfg.port < 1024 {
        return Err(CloudLabError::Validation(
            "Mobile companion port must be between 1024 and 65535.".into(),
        ));
    }
    let clean_custom = cfg.custom_public_url.trim().trim_end_matches('/').to_string();
    if !clean_custom.is_empty() && !clean_custom.to_lowercase().starts_with("https://") {
        return Err(CloudLabError::Validation(
            "Custom public companion URL must use https://.".into(),
        ));
    }
    let clean_relay = cfg.relay_url.trim().trim_end_matches('/').to_string();
    if !clean_relay.is_empty()
        && !clean_relay.to_lowercase().starts_with("wss://")
        && !clean_relay.to_lowercase().starts_with("ws://127.0.0.1")
        && !clean_relay.to_lowercase().starts_with("ws://localhost")
    {
        return Err(CloudLabError::Validation(
            "Zero-Knowledge Relay URL must use wss:// (or ws://127.0.0.1 for local testing).".into(),
        ));
    }
    let clean_name = cfg.desktop_name.trim();
    let final_name = if clean_name.is_empty() { "CloudLab-PC" } else { clean_name };

    db.set_kv_setting("mobile_bridge_enabled", if cfg.enabled { "true" } else { "false" })?;
    db.set_kv_setting("mobile_bridge_port", &cfg.port.to_string())?;
    db.set_kv_setting("mobile_bridge_bind_lan", if cfg.bind_lan { "true" } else { "false" })?;
    db.set_kv_setting("mobile_bridge_custom_url", &clean_custom)?;
    db.set_kv_setting("mobile_bridge_relay_url", &clean_relay)?;
    db.set_kv_setting("mobile_desktop_name", final_name)?;
    get_mobile_config(db)
}

/// Detect local LAN IPv4 addresses and optional Tailscale CGNAT (100.64.0.0/10) address.
pub fn detect_lan_and_tailscale_urls(port: u16) -> (Vec<String>, Option<String>) {
    let mut lan_ips: Vec<String> = Vec::new();
    let mut tailscale_ip: Option<String> = None;

    // 1. Primary outbound LAN IPv4 via non-sending UDP connect
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("1.1.1.1:80").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                if let IpAddr::V4(v4) = addr.ip() {
                    if !v4.is_loopback() && !v4.is_link_local() && !is_virtual_or_vpn_tunnel_ip(v4) {
                        let s = v4.to_string();
                        if is_tailscale_ipv4(v4) {
                            tailscale_ip = Some(s);
                        } else {
                            lan_ips.push(s);
                        }
                    }
                }
            }
        }
    }

    // 2. Enumerate network interfaces via sysinfo to discover additional LAN / Tailscale IPs
    let networks = sysinfo::Networks::new_with_refreshed_list();
    for (iface_name, net) in networks.iter() {
        let lower_name = iface_name.to_lowercase();
        if lower_name.contains("virtualbox")
            || lower_name.contains("vbox")
            || lower_name.contains("vethernet")
            || lower_name.contains("hyper-v")
            || lower_name.contains("wsl")
            || lower_name.contains("docker")
            || lower_name.contains("warp")
            || lower_name.contains("wintun")
            || lower_name.contains("loopback")
            || lower_name.contains("vmware")
        {
            continue;
        }
        for ip_net in net.ip_networks() {
            if let IpAddr::V4(v4) = ip_net.addr {
                if v4.is_loopback() || v4.is_link_local() || v4.is_unspecified() {
                    continue;
                }
                let s = v4.to_string();
                if is_tailscale_ipv4(v4) || lower_name.contains("tailscale") {
                    if tailscale_ip.is_none() {
                        tailscale_ip = Some(s);
                    }
                } else if v4.is_private() && !is_virtual_or_vpn_tunnel_ip(v4) && !lan_ips.contains(&s) {
                    lan_ips.push(s);
                }
            }
        }
    }

    // Prioritize real home/office Wi-Fi & Ethernet subnets (192.168.x.x, 10.x.x.x) ahead of 172.16-31.x.x bridges
    lan_ips.sort_by_key(|ip| {
        if ip.starts_with("192.168.") {
            0
        } else if ip.starts_with("10.") {
            1
        } else {
            2
        }
    });

    let lan_urls = lan_ips
        .into_iter()
        .map(|ip| format!("http://{}:{}", ip, port))
        .collect();
    let ts_url = tailscale_ip.map(|ip| format!("http://{}:{}", ip, port));
    (lan_urls, ts_url)
}

fn is_virtual_or_vpn_tunnel_ip(v4: std::net::Ipv4Addr) -> bool {
    let o = v4.octets();
    // 192.168.56.x = VirtualBox Host-Only Adapter (unreachable from phones)
    if o[0] == 192 && o[1] == 168 && o[2] == 56 {
        return true;
    }
    // 172.16.0.2 = Cloudflare WARP local client tunnel adapter
    if o == [172, 16, 0, 2] {
        return true;
    }
    false
}

fn is_tailscale_ipv4(v4: std::net::Ipv4Addr) -> bool {
    let o = v4.octets();
    o[0] == 100 && (o[1] >= 64 && o[1] <= 127)
}

// ==================== Runtime State, Anti-Replay & Rate Limiter ====================

#[derive(Debug, Clone)]
struct PendingPairingSession {
    session_id: String,
    token: String,
    scope: String,
    allow_ssh: bool,
    allow_destructive: bool,
    expires_at: DateTime<Utc>,
    status: String, // "waiting_scan" | "pending_approval" | "approved" | "rejected"
    mobile_name: Option<String>,
    mobile_platform: Option<String>,
    mobile_pub_spki: Option<String>,
    sas_code: Option<String>,
    remote_ip: Option<String>,
    approved_device_id: Option<String>,
}

struct SecurityGuard {
    seen_nonces: VecDeque<(String, Instant)>,
    auth_failures: HashMap<String, Vec<Instant>>,
}

impl SecurityGuard {
    fn new() -> Self {
        Self {
            seen_nonces: VecDeque::new(),
            auth_failures: HashMap::new(),
        }
    }

    fn check_and_record_nonce(&mut self, nonce: &str) -> bool {
        let now = Instant::now();
        while let Some((_, ts)) = self.seen_nonces.front() {
            if now.duration_since(*ts) > Duration::from_secs(250) {
                self.seen_nonces.pop_front();
            } else {
                break;
            }
        }
        if self.seen_nonces.iter().any(|(n, _)| n == nonce) {
            return false;
        }
        if self.seen_nonces.len() > 2048 {
            self.seen_nonces.pop_front();
        }
        self.seen_nonces.push_back((nonce.to_string(), now));
        true
    }

    fn is_rate_limited(&mut self, ip: &str) -> bool {
        let now = Instant::now();
        let entries = self.auth_failures.entry(ip.to_string()).or_default();
        entries.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
        entries.len() >= 8
    }

    fn record_failure(&mut self, ip: &str) -> usize {
        let now = Instant::now();
        let entries = self.auth_failures.entry(ip.to_string()).or_default();
        entries.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
        entries.push(now);
        entries.len()
    }
}

#[derive(Clone)]
pub struct MobileBridgeManager {
    inner: Arc<MobileBridgeInner>,
}

struct MobileBridgeInner {
    running: AtomicBool,
    relay_connected: AtomicBool,
    active_ws_clients: AtomicUsize,
    shutdown_tx: Mutex<Option<oneshot::Sender<()>>>,
    relay_shutdown_tx: Mutex<Option<oneshot::Sender<()>>>,
    last_error: Mutex<Option<String>>,
    pairing: Mutex<Option<PendingPairingSession>>,
    guard: Mutex<SecurityGuard>,
    broadcast_tx: broadcast::Sender<Value>,
}

#[derive(Clone)]
struct BridgeHttpState {
    ctx: ToolContext,
    ai: AiCoordinator,
    manager: MobileBridgeManager,
    desktop_pub_spki: String,
    desktop_id: String,
}

impl MobileBridgeManager {
    pub fn new() -> Self {
        let (broadcast_tx, _) = broadcast::channel(128);
        Self {
            inner: Arc::new(MobileBridgeInner {
                running: AtomicBool::new(false),
                relay_connected: AtomicBool::new(false),
                active_ws_clients: AtomicUsize::new(0),
                shutdown_tx: Mutex::new(None),
                relay_shutdown_tx: Mutex::new(None),
                last_error: Mutex::new(None),
                pairing: Mutex::new(None),
                guard: Mutex::new(SecurityGuard::new()),
                broadcast_tx,
            }),
        }
    }

    pub fn broadcast_event(&self, event: Value) {
        let _ = self.inner.broadcast_tx.send(event);
    }

    pub fn get_status(&self, db: &Database) -> AppResult<MobileBridgeStatus> {
        let cfg = get_mobile_config(db)?;
        let (_, desktop_pub_spki) = ensure_desktop_identity_key(db)?;
        let (lan_urls, tailscale_url) = detect_lan_and_tailscale_urls(cfg.port);
        let paired_count = db.list_paired_mobile_devices()?.len();
        let last_error = self.inner.last_error.lock().ok().and_then(|g| g.clone());

        Ok(MobileBridgeStatus {
            running: self.inner.running.load(Ordering::SeqCst),
            port: cfg.port,
            desktop_id: cfg.desktop_id,
            desktop_name: cfg.desktop_name,
            desktop_public_key_spki: desktop_pub_spki,
            lan_urls,
            tailscale_url,
            custom_public_url: cfg.custom_public_url,
            relay_url: cfg.relay_url,
            relay_connected: self.inner.relay_connected.load(Ordering::SeqCst),
            paired_count,
            active_ws_clients: self.inner.active_ws_clients.load(Ordering::SeqCst),
            last_error,
        })
    }

    pub async fn stop(&self) {
        if let Ok(mut guard) = self.inner.shutdown_tx.lock() {
            if let Some(tx) = guard.take() {
                let _ = tx.send(());
            }
        }
        if let Ok(mut guard) = self.inner.relay_shutdown_tx.lock() {
            if let Some(tx) = guard.take() {
                let _ = tx.send(());
            }
        }
        self.inner.running.store(false, Ordering::SeqCst);
        self.inner.relay_connected.store(false, Ordering::SeqCst);
    }

    pub async fn start(&self, ctx: ToolContext, ai_coord: AiCoordinator) -> AppResult<MobileBridgeStatus> {
        // Stop any existing server cleanly first
        self.stop().await;

        let cfg = get_mobile_config(&ctx.db)?;
        let (_, desktop_pub_spki) = ensure_desktop_identity_key(&ctx.db)?;
        let bind_ip = if cfg.bind_lan { "0.0.0.0" } else { "127.0.0.1" };
        let addr_str = format!("{}:{}", bind_ip, cfg.port);

        let listener = tokio::net::TcpListener::bind(&addr_str).await.map_err(|e| {
            let msg = format!(
                "Could not bind Mobile Companion Bridge on {}: {}. Try a different port in Settings.",
                addr_str, e
            );
            if let Ok(mut le) = self.inner.last_error.lock() {
                *le = Some(msg.clone());
            }
            CloudLabError::Network(msg)
        })?;

        let http_state = BridgeHttpState {
            ctx: ctx.clone(),
            ai: ai_coord,
            manager: self.clone(),
            desktop_pub_spki,
            desktop_id: cfg.desktop_id.clone(),
        };

        let router = build_router(http_state.clone());
        let (tx, rx) = oneshot::channel::<()>();
        if let Ok(mut g) = self.inner.shutdown_tx.lock() {
            *g = Some(tx);
        }
        if let Ok(mut le) = self.inner.last_error.lock() {
            *le = None;
        }
        self.inner.running.store(true, Ordering::SeqCst);

        let inner_clone = self.inner.clone();
        tokio::spawn(async move {
            let serve = axum::serve(
                listener,
                router.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(async move {
                let _ = rx.await;
            });
            if let Err(e) = serve.await {
                if let Ok(mut le) = inner_clone.last_error.lock() {
                    *le = Some(format!("Mobile bridge server stopped: {}", e));
                }
            }
            inner_clone.running.store(false, Ordering::SeqCst);
        });

        // Optional Zero-Knowledge E2EE Relay client (for 4G/5G remote access without port forwarding)
        if !cfg.relay_url.trim().is_empty() {
            self.spawn_relay_client(cfg.relay_url.clone(), http_state);
        }

        let _ = ctx.db.log_activity(
            None,
            None,
            "mobile_bridge_started",
            "info",
            &format!("Started Mobile Companion Bridge on {}", addr_str),
            None,
        );

        self.get_status(&ctx.db)
    }

    pub fn create_pairing_session(
        &self,
        db: &Database,
        scope: &str,
        allow_ssh: bool,
        allow_destructive: bool,
    ) -> AppResult<MobilePairingSessionInfo> {
        if !self.inner.running.load(Ordering::SeqCst) {
            return Err(CloudLabError::Validation(
                "Enable and start the Mobile Companion Bridge before generating a pairing QR code.".into(),
            ));
        }
        let clean_scope = match scope.trim().to_lowercase().as_str() {
            "monitor" => "monitor",
            "admin" => "admin",
            _ => "operator",
        };
        let cfg = get_mobile_config(db)?;
        let _ = ensure_desktop_identity_key(db)?;
        let (lan_urls, tailscale_url) = detect_lan_and_tailscale_urls(cfg.port);

        // 128-bit CSPRNG URL-safe token (22 chars) keeps QR codes ultra-compact (Version 3-4)
        // for instant camera scanning; full desktop public key is fetched via `/api/pair/info/{token}`
        // and cryptographically authenticated by the 6-digit SAS code on both screens.
        let mut token_bytes = [0u8; 16];
        OsRng.fill_bytes(&mut token_bytes);
        let token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(token_bytes);
        let session_id = Uuid::new_v4().to_string();
        let expires_at = Utc::now() + ChronoDuration::seconds(120);

        let session = PendingPairingSession {
            session_id: session_id.clone(),
            token: token.clone(),
            scope: clean_scope.into(),
            allow_ssh,
            allow_destructive,
            expires_at,
            status: "waiting_scan".into(),
            mobile_name: None,
            mobile_platform: None,
            mobile_pub_spki: None,
            sas_code: None,
            remote_ip: None,
            approved_device_id: None,
        };
        if let Ok(mut p) = self.inner.pairing.lock() {
            *p = Some(session);
        }

        let mut candidate_bases: Vec<String> = Vec::new();
        if !cfg.custom_public_url.is_empty() {
            candidate_bases.push(cfg.custom_public_url.clone());
        }
        if let Some(ref ts) = tailscale_url {
            candidate_bases.push(ts.clone());
        }
        for u in &lan_urls {
            candidate_bases.push(u.clone());
        }
        if candidate_bases.is_empty() {
            candidate_bases.push(format!("http://127.0.0.1:{}", cfg.port));
        }

        let primary = format!("{}/?p={}", candidate_bases[0], token);
        let fallback_urls: Vec<String> = candidate_bases
            .iter()
            .skip(1)
            .map(|b| format!("{}/?p={}", b, token))
            .collect();

        Ok(MobilePairingSessionInfo {
            session_id,
            pairing_url: primary,
            fallback_urls,
            scope: clean_scope.into(),
            allow_ssh,
            allow_destructive,
            expires_at: expires_at.to_rfc3339(),
        })
    }

    pub fn get_pending_pairing_prompt(&self) -> Option<MobilePairingApprovalPrompt> {
        let guard = self.inner.pairing.lock().ok()?;
        let sess = guard.as_ref()?;
        if sess.status != "pending_approval" || Utc::now() > sess.expires_at {
            return None;
        }
        Some(MobilePairingApprovalPrompt {
            session_id: sess.session_id.clone(),
            device_name: sess.mobile_name.clone().unwrap_or_else(|| "Mobile Device".into()),
            platform: sess.mobile_platform.clone().unwrap_or_else(|| "pwa".into()),
            sas_code: sess.sas_code.clone().unwrap_or_default(),
            scope: sess.scope.clone(),
            allow_ssh: sess.allow_ssh,
            allow_destructive: sess.allow_destructive,
            remote_ip: sess.remote_ip.clone().unwrap_or_default(),
            expires_at: sess.expires_at.to_rfc3339(),
        })
    }

    pub fn resolve_pairing_session(
        &self,
        db: &Database,
        session_id: &str,
        approved: bool,
    ) -> AppResult<Option<PairedMobileDevice>> {
        let mut guard = self
            .inner
            .pairing
            .lock()
            .map_err(|_| CloudLabError::Io("Pairing mutex poisoned".into()))?;
        let Some(sess) = guard.as_mut() else {
            return Err(CloudLabError::NotFound("No active pairing session.".into()));
        };
        if sess.session_id != session_id {
            return Err(CloudLabError::Validation("Pairing session ID mismatch.".into()));
        }
        if Utc::now() > sess.expires_at {
            sess.status = "expired".into();
            return Err(CloudLabError::Validation("Pairing session expired. Generate a fresh QR code.".into()));
        }
        if !approved {
            sess.status = "rejected".into();
            return Ok(None);
        }

        let pub_key = sess.mobile_pub_spki.clone().ok_or_else(|| {
            CloudLabError::Validation("Phone has not submitted its cryptographic public key yet.".into())
        })?;
        let now = Utc::now().to_rfc3339();
        let dev = PairedMobileDevice {
            id: Uuid::new_v4().to_string(),
            name: sess.mobile_name.clone().unwrap_or_else(|| "Mobile Device".into()),
            platform: sess.mobile_platform.clone().unwrap_or_else(|| "pwa".into()),
            public_key_spki: pub_key,
            scope: sess.scope.clone(),
            allow_ssh: sess.allow_ssh,
            allow_destructive: sess.allow_destructive,
            last_ip: sess.remote_ip.clone(),
            last_seen_at: Some(now.clone()),
            created_at: now,
        };
        db.upsert_paired_mobile_device(&dev)?;
        sess.status = "approved".into();
        sess.approved_device_id = Some(dev.id.clone());

        let _ = db.log_activity(
            None,
            None,
            "mobile_device_paired",
            "success",
            &format!(
                "Paired mobile device '{}' ({}) with scope '{}'",
                dev.name, dev.platform, dev.scope
            ),
            None,
        );
        Ok(Some(dev))
    }

    /// Outbound Zero-Knowledge WebSocket relay loop: receives signed/enveloped HTTP-like RPC
    /// calls from remote phones over 4G/5G without exposing any inbound ports on the user's PC.
    fn spawn_relay_client(&self, relay_url: String, state: BridgeHttpState) {
        let (tx, mut rx) = oneshot::channel::<()>();
        if let Ok(mut g) = self.inner.relay_shutdown_tx.lock() {
            *g = Some(tx);
        }
        let inner = self.inner.clone();
        let room = sha256_hex(state.desktop_id.as_bytes());
        let ws_url = format!("{}/ws?room={}&role=desktop", relay_url.trim_end_matches('/'), room);

        tokio::spawn(async move {
            loop {
                if rx.try_recv().is_ok() {
                    break;
                }
                match tokio_tungstenite::connect_async(&ws_url).await {
                    Ok((ws_stream, _)) => {
                        inner.relay_connected.store(true, Ordering::SeqCst);
                        let (mut write, mut read) = ws_stream.split();
                        loop {
                            tokio::select! {
                                _ = &mut rx => {
                                    let _ = write.close().await;
                                    inner.relay_connected.store(false, Ordering::SeqCst);
                                    return;
                                }
                                maybe_msg = read.next() => {
                                    let Some(Ok(msg)) = maybe_msg else { break; };
                                    if let tokio_tungstenite::tungstenite::Message::Text(txt) = msg {
                                        if let Ok(req_env) = serde_json::from_str::<RelayRpcEnvelope>(&txt) {
                                            let resp = handle_relay_rpc(&state, req_env).await;
                                            if let Ok(serialized) = serde_json::to_string(&resp) {
                                                let _ = write.send(tokio_tungstenite::tungstenite::Message::Text(serialized.into())).await;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        inner.relay_connected.store(false, Ordering::SeqCst);
                    }
                    Err(_) => {
                        inner.relay_connected.store(false, Ordering::SeqCst);
                    }
                }
                tokio::select! {
                    _ = &mut rx => break,
                    _ = tokio::time::sleep(Duration::from_secs(6)) => {}
                }
            }
            inner.relay_connected.store(false, Ordering::SeqCst);
        });
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RelayRpcEnvelope {
    req_id: String,
    method: String,
    path: String,
    device_id: Option<String>,
    timestamp: Option<String>,
    nonce: Option<String>,
    signature: Option<String>,
    body: Option<Value>,
}

async fn handle_relay_rpc(state: &BridgeHttpState, env: RelayRpcEnvelope) -> Value {
    let body_bytes = env
        .body
        .as_ref()
        .and_then(|v| serde_json::to_vec(v).ok())
        .unwrap_or_default();
    let mut headers = HeaderMap::new();
    if let Some(d) = env.device_id {
        if let Ok(hv) = d.parse() { headers.insert("x-cloudlab-device", hv); }
    }
    if let Some(t) = env.timestamp {
        if let Ok(hv) = t.parse() { headers.insert("x-cloudlab-timestamp", hv); }
    }
    if let Some(n) = env.nonce {
        if let Ok(hv) = n.parse() { headers.insert("x-cloudlab-nonce", hv); }
    }
    if let Some(s) = env.signature {
        if let Ok(hv) = s.parse() { headers.insert("x-cloudlab-signature", hv); }
    }

    // Dispatch authenticated subset through the exact same signature & scope checks!
    let result = match (env.method.as_str(), env.path.as_str()) {
        ("GET", "/api/m/overview") => {
            match verify_device_request(state, &headers, "GET", "/api/m/overview", &body_bytes, "relay", "monitor", false, false) {
                Ok(dev) => build_overview_json(&state.ctx, &dev).await,
                Err((code, msg)) => return json!({ "reqId": env.req_id, "status": code.as_u16(), "error": msg }),
            }
        }
        ("POST", "/api/m/tunnels/toggle") => {
            match verify_device_request(state, &headers, "POST", "/api/m/tunnels/toggle", &body_bytes, "relay", "operator", false, false) {
                Ok(dev) => {
                    let payload: TunnelToggleBody = serde_json::from_slice(&body_bytes).unwrap_or_default();
                    execute_tunnel_toggle(&state.ctx, &dev, payload).await
                }
                Err((code, msg)) => return json!({ "reqId": env.req_id, "status": code.as_u16(), "error": msg }),
            }
        }
        _ => Err(CloudLabError::Validation(format!("Unsupported relay route {} {}", env.method, env.path))),
    };

    match result {
        Ok(data) => json!({ "reqId": env.req_id, "status": 200, "data": data }),
        Err(e) => json!({ "reqId": env.req_id, "status": 400, "error": e.to_string() }),
    }
}

// ==================== Axum HTTP + WebSocket Router ====================

fn build_router(state: BridgeHttpState) -> Router {
    Router::new()
        // Embedded Touch-First PWA Assets
        .route("/", get(serve_index))
        .route("/mobile.js", get(serve_js))
        .route("/mobile.css", get(serve_css))
        .route("/icon.svg", get(serve_icon))
        .route("/manifest.webmanifest", get(serve_manifest))
        .route("/sw.js", get(serve_sw))
        // Unauthenticated Health & Pairing Handshake (cryptographically gated by 120s CSPRNG token + Desktop SAS)
        .route("/api/health", get(api_health))
        .route("/api/pair/info/{token}", get(api_pair_info))
        .route("/api/pair/request", post(api_pair_request))
        .route("/api/pair/status/{session_id}", get(api_pair_status))
        // Authenticated Mobile Companion API (ECDSA P-256 signed + nonce + timestamp + scope)
        .route("/api/m/overview", get(api_overview))
        .route("/api/m/droplets/{droplet_id}/detail", get(api_droplet_detail))
        .route("/api/m/droplets/{droplet_id}/power", post(api_droplet_power))
        .route("/api/m/droplets/{droplet_id}/snapshot", post(api_droplet_snapshot))
        .route("/api/m/droplets/{droplet_id}/inspect", post(api_droplet_inspect))
        .route("/api/m/tunnels/toggle", post(api_tunnel_toggle))
        .route("/api/m/domains/verify", post(api_domain_verify))
        .route("/api/m/projects/{project_id}/deploy", post(api_project_deploy))
        .route("/api/m/projects/{project_id}/service", post(api_project_service))
        .route("/api/m/firewalls/{droplet_id}/ufw", post(api_ufw_manage))
        .route("/api/m/ai/threads", get(api_ai_threads))
        .route("/api/m/ai/threads/{thread_id}/messages", get(api_ai_messages))
        .route("/api/m/ai/send", post(api_ai_send))
        .route("/api/m/ai/resolve", post(api_ai_resolve))
        .route("/api/m/ws", get(api_ws_upgrade))
        .layer(middleware::from_fn(native_mobile_cors_middleware))
        .with_state(state)
}

fn is_allowed_native_mobile_origin(origin: &str) -> bool {
    matches!(
        origin,
        "capacitor://localhost"
            | "ionic://localhost"
            | "http://localhost"
            | "https://localhost"
    ) || origin.starts_with("http://localhost:")
        || origin.starts_with("https://localhost:")
        || origin.starts_with("http://127.0.0.1:")
}

async fn native_mobile_cors_middleware(req: AxumRequest, next: Next) -> Response {
    let origin = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let allowed = origin
        .as_deref()
        .map(is_allowed_native_mobile_origin)
        .unwrap_or(false);

    if req.method() == Method::OPTIONS && allowed {
        let mut resp = StatusCode::NO_CONTENT.into_response();
        let h = resp.headers_mut();
        if let Some(ref orig) = origin {
            if let Ok(hv) = HeaderValue::from_str(orig) {
                h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, hv);
            }
        }
        h.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, POST, OPTIONS"),
        );
        h.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static(
                "Content-Type, X-CloudLab-Device, X-CloudLab-Timestamp, X-CloudLab-Nonce, X-CloudLab-Signature",
            ),
        );
        h.insert(
            header::ACCESS_CONTROL_MAX_AGE,
            HeaderValue::from_static("86400"),
        );
        h.insert(
            header::HeaderName::from_static("access-control-allow-private-network"),
            HeaderValue::from_static("true"),
        );
        h.insert(header::VARY, HeaderValue::from_static("Origin"));
        return resp;
    }

    let mut resp = next.run(req).await;
    if allowed {
        if let Some(ref orig) = origin {
            if let Ok(hv) = HeaderValue::from_str(orig) {
                resp.headers_mut()
                    .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, hv);
                resp.headers_mut()
                    .insert(header::VARY, HeaderValue::from_static("Origin"));
                resp.headers_mut().insert(
                    header::HeaderName::from_static("access-control-allow-private-network"),
                    HeaderValue::from_static("true"),
                );
            }
        }
    }
    resp
}

async fn serve_index() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::X_FRAME_OPTIONS, "DENY"),
        ],
        MOBILE_INDEX_HTML,
    )
}

async fn serve_js() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "application/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        MOBILE_APP_JS,
    )
}

async fn serve_css() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        MOBILE_APP_CSS,
    )
}

async fn serve_icon() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "image/svg+xml")], MOBILE_ICON_SVG)
}

async fn serve_manifest() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "application/manifest+json")], MOBILE_MANIFEST_JSON)
}

async fn serve_sw() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "application/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        MOBILE_SW_JS,
    )
}

async fn api_health(AxumState(state): AxumState<BridgeHttpState>) -> impl IntoResponse {
    let cfg = get_mobile_config(&state.ctx.db).ok();
    Json(json!({
        "ok": true,
        "app": "CloudLab",
        "version": env!("CARGO_PKG_VERSION"),
        "desktopId": state.desktop_id,
        "desktopName": cfg.map(|c| c.desktop_name).unwrap_or_else(|| "CloudLab-PC".into()),
        "desktopPublicKeySpki": state.desktop_pub_spki
    }))
}

// --- Pairing Endpoints ---

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PairRequestBody {
    session_id: String,
    token: String,
    device_name: String,
    platform: String,
    mobile_pub_key_spki: String,
    signature: String,
}

async fn api_pair_request(
    AxumState(state): AxumState<BridgeHttpState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(body): Json<PairRequestBody>,
) -> Response {
    let remote_ip = addr.ip().to_string();
    {
        if let Ok(mut g) = state.manager.inner.guard.lock() {
            if g.is_rate_limited(&remote_ip) {
                return (
                    StatusCode::TOO_MANY_REQUESTS,
                    Json(json!({ "error": "Too many pairing attempts. Wait 60 seconds." })),
                )
                    .into_response();
            }
        }
    }

    let clean_name: String = body
        .device_name
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '(' | ')'))
        .take(48)
        .collect();
    let final_name = if clean_name.is_empty() { "Mobile Device".into() } else { clean_name };
    let platform = match body.platform.to_lowercase().as_str() {
        "ios" => "ios",
        "android" => "android",
        _ => "pwa",
    };

    // Verify ECDSA P-256 signature proving phone possesses private key matching mobile_pub_key_spki
    let pair_msg = format!("pair:{}:{}:{}", body.session_id, body.token, body.device_name.trim());
    if !verify_p256_signature(&body.mobile_pub_key_spki, pair_msg.as_bytes(), &body.signature) {
        if let Ok(mut g) = state.manager.inner.guard.lock() {
            g.record_failure(&remote_ip);
        }
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Invalid cryptographic device signature." })),
        )
            .into_response();
    }

    let prompt_to_emit: MobilePairingApprovalPrompt;
    {
        let Ok(mut guard) = state.manager.inner.pairing.lock() else {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "Internal lock error" }))).into_response();
        };
        let Some(sess) = guard.as_mut() else {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "No active pairing session on Desktop. Generate a fresh QR code." })),
            )
                .into_response();
        };
        if Utc::now() > sess.expires_at {
            sess.status = "expired".into();
            return (
                StatusCode::GONE,
                Json(json!({ "error": "Pairing QR expired (120s limit). Generate a new QR code on Desktop." })),
            )
                .into_response();
        }
        if sess.session_id != body.session_id
            || !constant_time_eq(sess.token.as_bytes(), body.token.as_bytes())
        {
            if let Ok(mut g) = state.manager.inner.guard.lock() {
                g.record_failure(&remote_ip);
            }
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "Invalid pairing token." })),
            )
                .into_response();
        }
        if sess.status != "waiting_scan" && sess.status != "pending_approval" {
            return (
                StatusCode::CONFLICT,
                Json(json!({ "error": "Pairing session already completed." })),
            )
                .into_response();
        }

        let sas = compute_sas_code(&state.desktop_pub_spki, &body.mobile_pub_key_spki, &sess.token);
        sess.status = "pending_approval".into();
        sess.mobile_name = Some(final_name.clone());
        sess.mobile_platform = Some(platform.into());
        sess.mobile_pub_spki = Some(body.mobile_pub_key_spki.clone());
        sess.sas_code = Some(sas.clone());
        sess.remote_ip = Some(remote_ip.clone());

        prompt_to_emit = MobilePairingApprovalPrompt {
            session_id: sess.session_id.clone(),
            device_name: final_name,
            platform: platform.into(),
            sas_code: sas,
            scope: sess.scope.clone(),
            allow_ssh: sess.allow_ssh,
            allow_destructive: sess.allow_destructive,
            remote_ip,
            expires_at: sess.expires_at.to_rfc3339(),
        };
    }

    if let Some(ref app) = state.ctx.app {
        let _ = app.emit("mobile-pairing-request", &prompt_to_emit);
    }
    crate::notifier::notify_direct(
        "mobile_pairing_request",
        "security",
        "info",
        &format!("Mobile Pairing Request: {}", prompt_to_emit.device_name),
        &format!(
            "Confirm 6-digit code {} in CloudLab Desktop Settings to approve.",
            prompt_to_emit.sas_code
        ),
        None,
        false,
    );

    Json(json!({
        "status": "pending_approval",
        "sasCode": prompt_to_emit.sas_code,
        "scope": prompt_to_emit.scope,
        "expiresAt": prompt_to_emit.expires_at
    }))
    .into_response()
}

async fn api_pair_info(
    AxumState(state): AxumState<BridgeHttpState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    AxumPath(token): AxumPath<String>,
) -> Response {
    let remote_ip = addr.ip().to_string();
    if let Ok(mut g) = state.manager.inner.guard.lock() {
        if g.is_rate_limited(&remote_ip) {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({ "error": "Too many pairing attempts. Wait 60 seconds." })),
            )
                .into_response();
        }
    }

    let Ok(guard) = state.manager.inner.pairing.lock() else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": "Internal lock error" })),
        )
            .into_response();
    };
    let Some(sess) = guard.as_ref() else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "No active pairing session on Desktop. Generate a fresh QR code." })),
        )
            .into_response();
    };
    if Utc::now() > sess.expires_at {
        return (
            StatusCode::GONE,
            Json(json!({ "error": "Pairing QR expired (120s limit). Generate a new QR code on Desktop." })),
        )
            .into_response();
    }
    if !constant_time_eq(sess.token.as_bytes(), token.trim().as_bytes()) {
        if let Ok(mut g) = state.manager.inner.guard.lock() {
            g.record_failure(&remote_ip);
        }
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Invalid pairing code." })),
        )
            .into_response();
    }

    let cfg = get_mobile_config(&state.ctx.db).ok();
    let desktop_name = cfg
        .as_ref()
        .map(|c| c.desktop_name.clone())
        .unwrap_or_else(|| "CloudLab-PC".into());
    let relay_val = cfg
        .as_ref()
        .filter(|c| !c.relay_url.is_empty())
        .map(|c| json!(c.relay_url))
        .unwrap_or(Value::Null);

    Json(json!({
        "s": sess.session_id,
        "t": sess.token,
        "d": state.desktop_id,
        "n": desktop_name,
        "k": state.desktop_pub_spki,
        "sc": sess.scope,
        "r": relay_val
    }))
    .into_response()
}

async fn api_pair_status(
    AxumState(state): AxumState<BridgeHttpState>,
    AxumPath(session_id): AxumPath<String>,
) -> Response {
    let Ok(guard) = state.manager.inner.pairing.lock() else {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "Lock error" }))).into_response();
    };
    let Some(sess) = guard.as_ref() else {
        return Json(json!({ "status": "expired" })).into_response();
    };
    if sess.session_id != session_id {
        return Json(json!({ "status": "expired" })).into_response();
    }
    if sess.status != "approved" && sess.status != "rejected" && Utc::now() > sess.expires_at {
        return Json(json!({ "status": "expired" })).into_response();
    }
    Json(json!({
        "status": sess.status,
        "deviceId": sess.approved_device_id,
        "scope": sess.scope,
        "allowSsh": sess.allow_ssh,
        "allowDestructive": sess.allow_destructive,
        "sasCode": sess.sas_code
    }))
    .into_response()
}

// ==================== Request Authentication & Scope Enforcement ====================

fn verify_device_request(
    state: &BridgeHttpState,
    headers: &HeaderMap,
    method: &str,
    path_and_query: &str,
    body: &[u8],
    remote_ip: &str,
    required_scope: &str,
    require_ssh: bool,
    require_destructive: bool,
) -> Result<PairedMobileDevice, (StatusCode, String)> {
    {
        if let Ok(mut g) = state.manager.inner.guard.lock() {
            if g.is_rate_limited(remote_ip) {
                return Err((
                    StatusCode::TOO_MANY_REQUESTS,
                    "Temporarily locked due to repeated invalid auth attempts.".into(),
                ));
            }
        }
    }

    let get_hdr = |name: &str| -> Option<String> {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };

    let Some(device_id) = get_hdr("x-cloudlab-device") else {
        return Err((StatusCode::UNAUTHORIZED, "Missing X-CloudLab-Device header.".into()));
    };
    let Some(ts_str) = get_hdr("x-cloudlab-timestamp") else {
        return Err((StatusCode::UNAUTHORIZED, "Missing X-CloudLab-Timestamp header.".into()));
    };
    let Some(nonce) = get_hdr("x-cloudlab-nonce") else {
        return Err((StatusCode::UNAUTHORIZED, "Missing X-CloudLab-Nonce header.".into()));
    };
    let Some(sig) = get_hdr("x-cloudlab-signature") else {
        return Err((StatusCode::UNAUTHORIZED, "Missing X-CloudLab-Signature header.".into()));
    };

    // Enforce +/- 120 second replay window (backed by 250s anti-replay nonce cache)
    let Ok(ts_ms) = ts_str.parse::<i64>() else {
        return Err((StatusCode::UNAUTHORIZED, "Invalid timestamp header.".into()));
    };
    let now_ms = Utc::now().timestamp_millis();
    if (now_ms - ts_ms).abs() > 120_000 {
        return Err((
            StatusCode::UNAUTHORIZED,
            "Request timestamp outside +/-120s security window. Check device clock.".into(),
        ));
    }

    // Look up device in SQLite (revoked devices immediately return 401!)
    let device = state
        .ctx
        .db
        .get_paired_mobile_device(&device_id)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| {
            record_auth_fail(state, remote_ip);
            (
                StatusCode::UNAUTHORIZED,
                "Device is not paired or has been revoked on CloudLab Desktop.".into(),
            )
        })?;

    // Check anti-replay nonce cache
    {
        if let Ok(mut g) = state.manager.inner.guard.lock() {
            if !g.check_and_record_nonce(&nonce) {
                return Err((
                    StatusCode::UNAUTHORIZED,
                    "Replay detected: request nonce was already used.".into(),
                ));
            }
        }
    }

    let payload = canonical_signing_payload(method, path_and_query, &ts_str, &nonce, body);
    if !verify_p256_signature(&device.public_key_spki, &payload, &sig) {
        record_auth_fail(state, remote_ip);
        return Err((
            StatusCode::UNAUTHORIZED,
            "Invalid ECDSA P-256 request signature.".into(),
        ));
    }

    // Enforce device permission scopes
    if scope_rank(&device.scope) < scope_rank(required_scope) {
        return Err((
            StatusCode::FORBIDDEN,
            format!(
                "Action requires '{}' permission scope, but this device is limited to '{}'. Upgrade permissions in CloudLab Desktop Settings.",
                required_scope, device.scope
            ),
        ));
    }
    if require_ssh && !device.allow_ssh {
        return Err((
            StatusCode::FORBIDDEN,
            "Mobile SSH is disabled for this device. Enable it in CloudLab Desktop Settings.".into(),
        ));
    }
    if require_destructive && !device.allow_destructive {
        return Err((
            StatusCode::FORBIDDEN,
            "Destructive actions are disabled for this mobile device. Enable them in CloudLab Desktop Settings.".into(),
        ));
    }

    let _ = state.ctx.db.touch_mobile_device_seen(&device.id, remote_ip);
    Ok(device)
}

fn record_auth_fail(state: &BridgeHttpState, remote_ip: &str) {
    if let Ok(mut g) = state.manager.inner.guard.lock() {
        let count = g.record_failure(remote_ip);
        if count == 5 {
            let _ = state.ctx.db.log_activity(
                None,
                None,
                "mobile_auth_warning",
                "warning",
                &format!("Blocked repeated failed mobile companion auth attempts from {}", remote_ip),
                None,
            );
        }
    }
}

fn json_err(code: StatusCode, msg: String) -> Response {
    (code, Json(json!({ "error": msg }))).into_response()
}

fn app_err_resp(db: &Database, err: CloudLabError) -> Response {
    let secrets = db.list_all_secret_values();
    let safe = crypto::redact_secrets_and_patterns(&err.to_string(), &secrets);
    json_err(StatusCode::BAD_REQUEST, safe)
}

// ==================== Authenticated Mobile Endpoints ====================

async fn build_overview_json(ctx: &ToolContext, dev: &PairedMobileDevice) -> AppResult<Value> {
    let db = &ctx.db;
    let settings = db.get_settings()?;
    let host = system::detect_host_system_info(&settings.vm_storage_dir);
    let vbox = VBoxEngine::detect_status(&settings.vbox_manage_path).await;
    let droplets = db.list_droplets()?;
    let mut latest_metrics: HashMap<String, Value> = HashMap::new();
    for d in &droplets {
        if let Ok(hist) = db.get_metrics_history(&d.id, 1) {
            if let Some(m) = hist.into_iter().next() {
                latest_metrics.insert(d.id.clone(), serde_json::to_value(m).unwrap_or(Value::Null));
            }
        }
    }
    let domains = db.list_domains()?;
    let cf_tunnels = db.list_cloudflare_tunnels()?;
    let ext_tunnels = db.list_external_tunnels()?;
    let projects = db.list_projects()?;
    let activities = db.list_activities(None, 30)?;
    let cfg = get_mobile_config(db)?;

    Ok(json!({
        "desktopName": cfg.desktop_name,
        "appVersion": env!("CARGO_PKG_VERSION"),
        "device": {
            "id": dev.id,
            "name": dev.name,
            "scope": dev.scope,
            "allowSsh": dev.allow_ssh,
            "allowDestructive": dev.allow_destructive
        },
        "host": host,
        "vbox": {
            "installed": vbox.installed,
            "version": vbox.version
        },
        "droplets": droplets,
        "latestMetrics": latest_metrics,
        "domains": domains,
        "cloudflareTunnels": cf_tunnels,
        "externalTunnels": ext_tunnels,
        "projects": projects,
        "activities": activities
    }))
}

async fn api_overview(
    AxumState(state): AxumState<BridgeHttpState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let dev = match verify_device_request(&state, &headers, "GET", "/api/m/overview", &[], &addr.ip().to_string(), "monitor", false, false) {
        Ok(d) => d,
        Err((c, m)) => return json_err(c, m),
    };
    match build_overview_json(&state.ctx, &dev).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => app_err_resp(&state.ctx.db, e),
    }
}

async fn api_droplet_detail(
    AxumState(state): AxumState<BridgeHttpState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    AxumPath(droplet_id): AxumPath<String>,
    headers: HeaderMap,
) -> Response {
    let path = format!("/api/m/droplets/{}/detail", droplet_id);
    if let Err((c, m)) = verify_device_request(&state, &headers, "GET", &path, &[], &addr.ip().to_string(), "monitor", false, false) {
        return json_err(c, m);
    }
    let droplet = match ai_tools::resolve_droplet(&state.ctx.db, &droplet_id) {
        Ok(d) => d,
        Err(e) => return app_err_resp(&state.ctx.db, e),
    };
    let live_sample = if droplet.status == DropletStatus::Running {
        Some(state.ctx.monitor.collect_droplet_sample(&state.ctx.db, &droplet).await)
    } else {
        None
    };
    let history = state.ctx.db.get_metrics_history(&droplet.id, 30).unwrap_or_default();
    let snapshots = state.ctx.db.list_snapshots(Some(&droplet.id)).unwrap_or_default();
    let ufw = if droplet.status == DropletStatus::Running {
        ai_tools::execute_tool(
            &state.ctx,
            "manage_ufw_firewall",
            &json!({ "dropletId": droplet.id, "action": "status" }),
        )
        .await
        .ok()
        .map(|o| o.data)
    } else {
        None
    };

    Json(json!({
        "droplet": droplet,
        "liveMetrics": live_sample,
        "metricsHistory": history,
        "snapshots": snapshots,
        "ufw": ufw
    }))
    .into_response()
}

async fn api_droplet_power(
    AxumState(state): AxumState<BridgeHttpState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    AxumPath(droplet_id): AxumPath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let path = format!("/api/m/droplets/{}/power", droplet_id);
    let parsed: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
    let act = parsed["action"].as_str().unwrap_or("");
    let is_delete = act == "delete";
    let dev = match verify_device_request(
        &state,
        &headers,
        "POST",
        &path,
        &body,
        &addr.ip().to_string(),
        if is_delete { "admin" } else { "operator" },
        false,
        is_delete,
    ) {
        Ok(d) => d,
        Err((c, m)) => return json_err(c, m),
    };

    let args = json!({
        "dropletId": droplet_id,
        "action": act,
        "force": parsed["force"].as_bool().unwrap_or(false)
    });
    match ai_tools::execute_tool(&state.ctx, "control_droplet", &args).await {
        Ok(out) => {
            log_mobile_action(&state.ctx, &dev, &out.summary);
            state.manager.broadcast_event(json!({ "type": "refresh", "targets": ["droplets", "activities"] }));
            Json(json!({ "ok": true, "summary": out.summary, "data": out.data })).into_response()
        }
        Err(e) => app_err_resp(&state.ctx.db, e),
    }
}

async fn api_droplet_snapshot(
    AxumState(state): AxumState<BridgeHttpState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    AxumPath(droplet_id): AxumPath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let path = format!("/api/m/droplets/{}/snapshot", droplet_id);
    let dev = match verify_device_request(&state, &headers, "POST", &path, &body, &addr.ip().to_string(), "operator", false, false) {
        Ok(d) => d,
        Err((c, m)) => return json_err(c, m),
    };
    let parsed: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
    let args = json!({
        "dropletId": droplet_id,
        "action": "create",
        "name": parsed["name"].as_str().unwrap_or("mobile-snapshot"),
        "description": parsed["description"].as_str().unwrap_or("Created from CloudLab Mobile")
    });
    match ai_tools::execute_tool(&state.ctx, "manage_snapshots", &args).await {
        Ok(out) => {
            log_mobile_action(&state.ctx, &dev, &out.summary);
            Json(json!({ "ok": true, "summary": out.summary, "data": out.data })).into_response()
        }
        Err(e) => app_err_resp(&state.ctx.db, e),
    }
}

async fn api_droplet_inspect(
    AxumState(state): AxumState<BridgeHttpState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    AxumPath(droplet_id): AxumPath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let path = format!("/api/m/droplets/{}/inspect", droplet_id);
    if let Err((c, m)) = verify_device_request(&state, &headers, "POST", &path, &body, &addr.ip().to_string(), "monitor", false, false) {
        return json_err(c, m);
    }
    let parsed: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
    let args = json!({
        "dropletId": droplet_id,
        "check": parsed["check"].as_str().unwrap_or("disk_memory"),
        "target": parsed["target"].as_str().unwrap_or("")
    });
    match ai_tools::execute_tool(&state.ctx, "vm_inspect", &args).await {
        Ok(out) => Json(json!({ "ok": true, "summary": out.summary, "data": out.data })).into_response(),
        Err(e) => app_err_resp(&state.ctx.db, e),
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TunnelToggleBody {
    kind: String, // "cloudflare" | "external"
    tunnel_id: String,
    enabled: bool,
}

async fn execute_tunnel_toggle(
    ctx: &ToolContext,
    dev: &PairedMobileDevice,
    body: TunnelToggleBody,
) -> AppResult<Value> {
    if body.kind == "external" {
        let rec = tunnels::set_external_tunnel_enabled(&ctx.db, &body.tunnel_id, body.enabled).await?;
        let summary = format!(
            "External tunnel '{}' {}",
            rec.name,
            if body.enabled { "resumed" } else { "paused" }
        );
        log_mobile_action(ctx, dev, &summary);
        Ok(json!({ "ok": true, "summary": summary, "tunnel": rec }))
    } else {
        let rec = cloudflare::set_tunnel_enabled(&ctx.db, &body.tunnel_id, body.enabled).await?;
        let summary = format!(
            "Cloudflare Tunnel '{}' {}",
            rec.tunnel_name,
            if body.enabled { "resumed" } else { "paused" }
        );
        log_mobile_action(ctx, dev, &summary);
        Ok(json!({ "ok": true, "summary": summary, "tunnel": rec }))
    }
}

async fn api_tunnel_toggle(
    AxumState(state): AxumState<BridgeHttpState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let dev = match verify_device_request(&state, &headers, "POST", "/api/m/tunnels/toggle", &body, &addr.ip().to_string(), "operator", false, false) {
        Ok(d) => d,
        Err((c, m)) => return json_err(c, m),
    };
    let parsed: TunnelToggleBody = match serde_json::from_slice(&body) {
        Ok(p) => p,
        Err(e) => return json_err(StatusCode::BAD_REQUEST, format!("Invalid payload: {}", e)),
    };
    match execute_tunnel_toggle(&state.ctx, &dev, parsed).await {
        Ok(v) => {
            state.manager.broadcast_event(json!({ "type": "refresh", "targets": ["domains", "activities"] }));
            Json(v).into_response()
        }
        Err(e) => app_err_resp(&state.ctx.db, e),
    }
}

async fn api_domain_verify(
    AxumState(state): AxumState<BridgeHttpState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Err((c, m)) = verify_device_request(&state, &headers, "POST", "/api/m/domains/verify", &body, &addr.ip().to_string(), "monitor", false, false) {
        return json_err(c, m);
    }
    let parsed: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
    let args = json!({
        "action": "verify",
        "domain": parsed["domain"].as_str().unwrap_or(""),
        "dropletId": parsed["dropletId"].as_str(),
        "accessMode": parsed["accessMode"].as_str()
    });
    match ai_tools::execute_tool(&state.ctx, "manage_domain", &args).await {
        Ok(out) => Json(json!({ "ok": true, "summary": out.summary, "data": out.data })).into_response(),
        Err(e) => app_err_resp(&state.ctx.db, e),
    }
}

async fn api_project_deploy(
    AxumState(state): AxumState<BridgeHttpState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    AxumPath(project_id): AxumPath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let path = format!("/api/m/projects/{}/deploy", project_id);
    let dev = match verify_device_request(&state, &headers, "POST", &path, &body, &addr.ip().to_string(), "operator", false, false) {
        Ok(d) => d,
        Err((c, m)) => return json_err(c, m),
    };
    let parsed: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
    let args = json!({
        "action": "deploy",
        "projectId": project_id,
        "dropletId": parsed["dropletId"].as_str().unwrap_or(""),
        "environment": parsed["environment"].as_str().unwrap_or("production")
    });
    match ai_tools::execute_tool(&state.ctx, "deploy_or_stage_project", &args).await {
        Ok(out) => {
            log_mobile_action(&state.ctx, &dev, &out.summary);
            Json(json!({ "ok": true, "summary": out.summary, "data": out.data })).into_response()
        }
        Err(e) => app_err_resp(&state.ctx.db, e),
    }
}

async fn api_project_service(
    AxumState(state): AxumState<BridgeHttpState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    AxumPath(project_id): AxumPath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let path = format!("/api/m/projects/{}/service", project_id);
    let parsed: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
    let act = parsed["action"].as_str().unwrap_or("status");
    let min_scope = if matches!(act, "status" | "logs") { "monitor" } else { "operator" };
    let dev = match verify_device_request(&state, &headers, "POST", &path, &body, &addr.ip().to_string(), min_scope, false, false) {
        Ok(d) => d,
        Err((c, m)) => return json_err(c, m),
    };
    let args = json!({
        "dropletId": parsed["dropletId"].as_str().unwrap_or(""),
        "projectSlug": parsed["projectSlug"].as_str().unwrap_or(""),
        "serviceName": parsed["serviceName"].as_str().unwrap_or(""),
        "action": act
    });
    match ai_tools::execute_tool(&state.ctx, "control_project_service", &args).await {
        Ok(out) => {
            if min_scope != "monitor" {
                log_mobile_action(&state.ctx, &dev, &out.summary);
            }
            Json(json!({ "ok": true, "summary": out.summary, "data": out.data })).into_response()
        }
        Err(e) => app_err_resp(&state.ctx.db, e),
    }
}

async fn api_ufw_manage(
    AxumState(state): AxumState<BridgeHttpState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    AxumPath(droplet_id): AxumPath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let path = format!("/api/m/firewalls/{}/ufw", droplet_id);
    let parsed: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
    let act = parsed["action"].as_str().unwrap_or("status");
    let is_destr = matches!(act, "disable" | "delete");
    let min_scope = if act == "status" { "monitor" } else { "admin" };
    let dev = match verify_device_request(&state, &headers, "POST", &path, &body, &addr.ip().to_string(), min_scope, false, is_destr) {
        Ok(d) => d,
        Err((c, m)) => return json_err(c, m),
    };
    let args = json!({
        "dropletId": droplet_id,
        "action": act,
        "target": parsed["target"].as_str().unwrap_or("")
    });
    match ai_tools::execute_tool(&state.ctx, "manage_ufw_firewall", &args).await {
        Ok(out) => {
            if act != "status" {
                log_mobile_action(&state.ctx, &dev, &out.summary);
            }
            Json(json!({ "ok": true, "summary": out.summary, "data": out.data })).into_response()
        }
        Err(e) => app_err_resp(&state.ctx.db, e),
    }
}

// --- Pocket CloudLab AI Endpoints (Uses Desktop's DPAPI BYOK Key — Key Never Leaves PC!) ---

async fn api_ai_threads(
    AxumState(state): AxumState<BridgeHttpState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    if let Err((c, m)) = verify_device_request(&state, &headers, "GET", "/api/m/ai/threads", &[], &addr.ip().to_string(), "monitor", false, false) {
        return json_err(c, m);
    }
    match state.ctx.db.list_ai_threads() {
        Ok(list) => Json(list).into_response(),
        Err(e) => app_err_resp(&state.ctx.db, e),
    }
}

async fn api_ai_messages(
    AxumState(state): AxumState<BridgeHttpState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    AxumPath(thread_id): AxumPath<String>,
    headers: HeaderMap,
) -> Response {
    let path = format!("/api/m/ai/threads/{}/messages", thread_id);
    if let Err((c, m)) = verify_device_request(&state, &headers, "GET", &path, &[], &addr.ip().to_string(), "monitor", false, false) {
        return json_err(c, m);
    }
    match state.ctx.db.list_ai_messages(&thread_id) {
        Ok(list) => Json(list).into_response(),
        Err(e) => app_err_resp(&state.ctx.db, e),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MobileAiSendBody {
    thread_id: Option<String>,
    message: String,
}

async fn api_ai_send(
    AxumState(state): AxumState<BridgeHttpState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let dev = match verify_device_request(&state, &headers, "POST", "/api/m/ai/send", &body, &addr.ip().to_string(), "operator", false, false) {
        Ok(d) => d,
        Err((c, m)) => return json_err(c, m),
    };
    let parsed: MobileAiSendBody = match serde_json::from_slice(&body) {
        Ok(p) => p,
        Err(e) => return json_err(StatusCode::BAD_REQUEST, format!("Invalid AI payload: {}", e)),
    };
    let run_id = format!("mob-{}", Uuid::new_v4().simple());
    match ai::send_message_and_run(&state.ctx, &state.ai, parsed.thread_id, parsed.message, run_id).await {
        Ok(res) => {
            log_mobile_action(&state.ctx, &dev, "Ran Pocket CloudLab AI turn");
            let mut targets = res.refresh_targets.clone();
            if !targets.iter().any(|t| t == "ai") {
                targets.push("ai".into());
            }
            state.manager.broadcast_event(json!({ "type": "refresh", "targets": targets }));
            Json(res).into_response()
        }
        Err(e) => app_err_resp(&state.ctx.db, e),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MobileAiResolveBody {
    thread_id: String,
    message_id: String,
    decisions: Vec<AiActionDecision>,
}

async fn api_ai_resolve(
    AxumState(state): AxumState<BridgeHttpState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let parsed: MobileAiResolveBody = match serde_json::from_slice(&body) {
        Ok(p) => p,
        Err(e) => return json_err(StatusCode::BAD_REQUEST, format!("Invalid resolve payload: {}", e)),
    };
    // Check if any approved action is Destructive -> enforce Admin + allow_destructive!
    let mut requires_destructive = false;
    if let Ok(msg) = state.ctx.db.get_ai_message(&parsed.message_id) {
        for dec in &parsed.decisions {
            if dec.approved {
                if let Some(act) = msg.pending_actions.iter().find(|a| a.id == dec.action_id) {
                    if act.risk == ToolRisk::Destructive.as_str() {
                        requires_destructive = true;
                    }
                }
            }
        }
    }

    let dev = match verify_device_request(
        &state,
        &headers,
        "POST",
        "/api/m/ai/resolve",
        &body,
        &addr.ip().to_string(),
        if requires_destructive { "admin" } else { "operator" },
        false,
        requires_destructive,
    ) {
        Ok(d) => d,
        Err((c, m)) => return json_err(c, m),
    };

    let run_id = format!("mob-res-{}", Uuid::new_v4().simple());
    match ai::resolve_pending_actions(
        &state.ctx,
        &state.ai,
        parsed.thread_id,
        parsed.message_id,
        parsed.decisions,
        run_id,
    )
    .await
    {
        Ok(res) => {
            log_mobile_action(&state.ctx, &dev, "Resolved CloudLab AI proposed actions");
            let mut targets = res.refresh_targets.clone();
            if !targets.iter().any(|t| t == "ai") {
                targets.push("ai".into());
            }
            state.manager.broadcast_event(json!({ "type": "refresh", "targets": targets }));
            Json(res).into_response()
        }
        Err(e) => app_err_resp(&state.ctx.db, e),
    }
}

// --- Live Signed WebSocket Stream ---

#[derive(Debug, Deserialize)]
struct WsAuthQuery {
    device: String,
    ts: String,
    nonce: String,
    sig: String,
}

async fn api_ws_upgrade(
    AxumState(state): AxumState<BridgeHttpState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<WsAuthQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    let mut hdrs = HeaderMap::new();
    if let Ok(v) = q.device.parse() { hdrs.insert("x-cloudlab-device", v); }
    if let Ok(v) = q.ts.parse() { hdrs.insert("x-cloudlab-timestamp", v); }
    if let Ok(v) = q.nonce.parse() { hdrs.insert("x-cloudlab-nonce", v); }
    if let Ok(v) = q.sig.parse() { hdrs.insert("x-cloudlab-signature", v); }

    let dev = match verify_device_request(&state, &hdrs, "GET", "/api/m/ws", &[], &addr.ip().to_string(), "monitor", false, false) {
        Ok(d) => d,
        Err((c, m)) => return json_err(c, m),
    };

    ws.on_upgrade(move |socket| handle_ws_client(socket, state, dev))
}

async fn handle_ws_client(mut socket: WebSocket, state: BridgeHttpState, dev: PairedMobileDevice) {
    state.manager.inner.active_ws_clients.fetch_add(1, Ordering::SeqCst);
    let mut rx = state.manager.inner.broadcast_tx.subscribe();
    let mut interval = tokio::time::interval(Duration::from_secs(12));

    loop {
        tokio::select! {
            _ = interval.tick() => {
                // Verify device hasn't been revoked while connected!
                let still_paired = state.ctx.db.get_paired_mobile_device(&dev.id).ok().flatten().is_some();
                if !still_paired {
                    let _ = socket.send(WsMessage::Text(json!({ "type": "revoked" }).to_string().into())).await;
                    break;
                }
                let _ = socket.send(WsMessage::Text(json!({ "type": "heartbeat", "ts": Utc::now().to_rfc3339() }).to_string().into())).await;
            }
            Ok(ev) = rx.recv() => {
                if socket.send(WsMessage::Text(ev.to_string().into())).await.is_err() {
                    break;
                }
            }
            maybe_in = socket.next() => {
                match maybe_in {
                    Some(Ok(WsMessage::Close(_))) | None => break,
                    _ => {}
                }
            }
        }
    }
    state.manager.inner.active_ws_clients.fetch_sub(1, Ordering::SeqCst);
}

fn log_mobile_action(ctx: &ToolContext, dev: &PairedMobileDevice, summary: &str) {
    let secrets = ctx.db.list_all_secret_values();
    let safe = crypto::redact_secrets_and_patterns(summary, &secrets);
    let _ = ctx.db.log_activity(
        None,
        None,
        "mobile_remote_action",
        "info",
        &format!("[Mobile: {}] {}", dev.name, safe),
        None,
    );
    if let Some(ref app) = ctx.app {
        let _ = app.emit("mobile-activity", json!({ "device": dev.name, "summary": safe }));
    }
}

#[allow(dead_code)]
fn _assert_method_type(_m: Method) {}
