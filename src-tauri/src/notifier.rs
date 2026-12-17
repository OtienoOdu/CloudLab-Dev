//! Unified Cross-Device Notification Hub (Windows 10/11 OS Toasts + Sound & Mobile Companion Push)
//!
//! Routes real CloudLab infrastructure events (Droplet lifecycle, Deployments, Tunnels,
//! Snapshots, Firewalls, AI Approvals, Pairing Requests, and Errors) simultaneously to:
//! 1. Native Windows 10/11 Toast Notifications with real system sound (works even while
//!    using another desktop app or minimized).
//! 2. Tauri Desktop UI event (`"cloudlab-notification"`).
//! 3. All paired Mobile Companion devices over the authenticated ECDSA P-256 WebSocket
//!    (`/api/m/ws`), triggering native Android Notification Channels with sound & vibration.

use crate::db::Database;
use crate::mobile_bridge::MobileBridgeManager;
use crate::models::ActivityEvent;
use base64::Engine as _;
use chrono::Utc;
use serde::Serialize;
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudLabNotificationPayload {
    pub id: String,
    pub event_type: String,
    pub category: String, // "droplet" | "deployment" | "tunnel" | "security" | "ai" | "system"
    pub severity: String, // "info" | "success" | "warning" | "error"
    pub title: String,
    pub body: String,
    pub droplet_name: Option<String>,
    pub created_at: String,
    pub play_sound: bool,
}

struct NotificationHub {
    app: AppHandle,
    db: Database,
    mobile: MobileBridgeManager,
    dedup: Mutex<HashMap<String, Instant>>,
}

static GLOBAL_HUB: OnceLock<NotificationHub> = OnceLock::new();

pub fn init_global_notifier(app: AppHandle, db: Database, mobile: MobileBridgeManager) {
    let _ = GLOBAL_HUB.set(NotificationHub {
        app,
        db,
        mobile,
        dedup: Mutex::new(HashMap::new()),
    });
}

fn classify_event(event_type: &str, severity: &str) -> Option<&'static str> {
    let et = event_type.to_ascii_lowercase();
    let sev = severity.to_ascii_lowercase();

    // Always notify on errors & warnings regardless of event type
    if sev == "error" || sev == "warning" {
        if et.contains("droplet") || et.contains("provision") || et.contains("vm") {
            return Some("droplet");
        }
        if et.contains("deploy") || et.contains("build") || et.contains("nginx") || et.contains("project") {
            return Some("deployment");
        }
        if et.contains("tunnel") || et.contains("domain") || et.contains("ssl") || et.contains("dns") {
            return Some("tunnel");
        }
        if et.contains("ai") {
            return Some("ai");
        }
        return Some("system");
    }

    // Suppress noisy low-signal housekeeping events
    if matches!(
        et.as_str(),
        "settings_updated"
            | "mobile_bridge_started"
            | "mobile_bridge_stopped"
            | "ai_key_saved"
            | "ai_config_updated"
            | "env_updated"
    ) {
        return None;
    }

    if et == "test_notification" || et.starts_with("ota_") {
        return Some("system");
    }
    if et.starts_with("droplet_") || et.starts_with("provision") || et.starts_with("vm_") {
        return Some("droplet");
    }
    if et.starts_with("deploy") || et.starts_with("project_") || et.starts_with("service_") || et.starts_with("nginx_") {
        return Some("deployment");
    }
    if et.starts_with("tunnel_") || et.starts_with("domain_") || et.starts_with("ssl_") || et.starts_with("cloudflare_") {
        return Some("tunnel");
    }
    if et.starts_with("mobile_") || et.starts_with("ufw_") || et.starts_with("firewall_") || et.starts_with("snapshot_") || et.starts_with("ssh_") {
        return Some("security");
    }
    if et.starts_with("ai_") {
        return Some("ai");
    }

    None
}

fn category_heading(category: &str, severity: &str) -> &'static str {
    if severity.eq_ignore_ascii_case("error") {
        return "CloudLab Alert";
    }
    match category {
        "droplet" => "CloudLab Droplet",
        "deployment" => "CloudLab Deployment",
        "tunnel" => "CloudLab Domains & Tunnel",
        "security" => "CloudLab Security",
        "ai" => "CloudLab AI",
        _ => "CloudLab",
    }
}

/// Automatically invoked by `Database::log_activity` for every logged CloudLab event.
pub fn dispatch_activity_event(event: &ActivityEvent) {
    let Some(category) = classify_event(&event.event_type, &event.severity) else {
        return;
    };

    let body = event
        .details
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(180).collect::<String>())
        .unwrap_or_else(|| {
            if let Some(ref d) = event.droplet_name {
                format!("Droplet: {}", d)
            } else {
                event.event_type.replace('_', " ")
            }
        });

    dispatch_payload(
        event.id.clone(),
        &event.event_type,
        category,
        &event.severity,
        &event.title,
        &body,
        event.droplet_name.clone(),
        event.created_at.clone(),
        false,
    );
}

/// Directly emit a cross-device notification (e.g., incoming pairing request, AI approval, test).
pub fn broadcast_mobile_refresh(targets: &[String]) {
    if let Some(hub) = GLOBAL_HUB.get() {
        hub.mobile.broadcast_event(json!({
            "type": "refresh",
            "targets": targets
        }));
    }
}

pub fn notify_direct(
    event_type: &str,
    category: &str,
    severity: &str,
    title: &str,
    body: &str,
    droplet_name: Option<String>,
    force_desktop_toast: bool,
) {
    dispatch_payload(
        Uuid::new_v4().to_string(),
        event_type,
        category,
        severity,
        title,
        body,
        droplet_name,
        Utc::now().to_rfc3339(),
        force_desktop_toast,
    );
}

#[allow(clippy::too_many_arguments)]
fn dispatch_payload(
    id: String,
    event_type: &str,
    category: &str,
    severity: &str,
    title: &str,
    body: &str,
    droplet_name: Option<String>,
    created_at: String,
    force_desktop_toast: bool,
) {
    if GLOBAL_HUB.get().is_none() {
        return;
    }

    // Dispatch asynchronously on a detached worker thread so callers (including DB writes)
    // return immediately in <1ms and can never deadlock or block UI commands.
    let event_type = event_type.to_string();
    let category = category.to_string();
    let severity = severity.to_string();
    let title = title.to_string();
    let body = body.to_string();

    std::thread::spawn(move || {
        let Some(hub) = GLOBAL_HUB.get() else {
            return;
        };

        // 3-second anti-spam deduplication (skipped for explicit test notifications)
        if !force_desktop_toast {
            let dedup_key = format!(
                "{}:{}:{}",
                event_type,
                droplet_name.as_deref().unwrap_or(""),
                title
            );
            if let Ok(mut map) = hub.dedup.lock() {
                let now = Instant::now();
                map.retain(|_, ts| now.duration_since(*ts) < Duration::from_secs(30));
                if let Some(prev) = map.get(&dedup_key) {
                    if now.duration_since(*prev) < Duration::from_secs(3) {
                        return;
                    }
                }
                map.insert(dedup_key, now);
            }
        }

        let settings = hub.db.get_settings().ok();
        let notifications_enabled = settings
            .as_ref()
            .map(|s| s.notifications_enabled)
            .unwrap_or(true);
        let sound_enabled = settings
            .as_ref()
            .map(|s| s.notification_sound_enabled)
            .unwrap_or(true);
        let only_unfocused = settings
            .as_ref()
            .map(|s| s.notify_only_when_unfocused)
            .unwrap_or(false);

        let payload = CloudLabNotificationPayload {
            id: id.clone(),
            event_type: event_type.clone(),
            category: category.clone(),
            severity: severity.clone(),
            title: title.clone(),
            body: body.clone(),
            droplet_name: droplet_name.clone(),
            created_at: created_at.clone(),
            play_sound: sound_enabled,
        };

        // 1. Broadcast to all connected Mobile Companion clients (Android / iOS / PWA)
        hub.mobile.broadcast_event(json!({
            "type": "notification",
            "id": payload.id,
            "eventType": payload.event_type,
            "category": payload.category,
            "severity": payload.severity,
            "title": payload.title,
            "body": payload.body,
            "dropletName": payload.droplet_name,
            "createdAt": payload.created_at,
            "playSound": payload.play_sound
        }));
        if event_type != "test_notification" {
            hub.mobile.broadcast_event(json!({ "type": "refresh" }));
        }

        // 2. Emit to Desktop frontend
        let _ = hub.app.emit("cloudlab-notification", &payload);

        // 3. Fire native OS Toast Notification with sound on Windows 10/11
        if !notifications_enabled && !force_desktop_toast {
            return;
        }

        if only_unfocused && !force_desktop_toast {
            let is_focused = hub
                .app
                .get_webview_window("main")
                .and_then(|w| w.is_focused().ok())
                .unwrap_or(false);
            if is_focused {
                return;
            }
        }

        let heading = category_heading(&category, &severity).to_string();
        let logo_path = resolve_cloudlab_logo_path(&hub.app);

        show_os_notification(
            &heading,
            &title,
            &body,
            &severity,
            &category,
            sound_enabled,
            logo_path.as_deref(),
        );
    });
}

fn resolve_cloudlab_logo_path(app: &AppHandle) -> Option<String> {
    if let Ok(res_dir) = app.path().resource_dir() {
        let candidate = res_dir.join("icons").join("icon.png");
        if candidate.exists() {
            return Some(candidate.to_string_lossy().to_string());
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join("icons").join("icon.png");
            if candidate.exists() {
                return Some(candidate.to_string_lossy().to_string());
            }
        }
    }
    None
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() && c != '\n' && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(target_os = "windows")]
fn show_os_notification(
    heading: &str,
    title: &str,
    body: &str,
    severity: &str,
    category: &str,
    sound_enabled: bool,
    logo_path: Option<&str>,
) {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let audio_xml = if !sound_enabled {
        r#"<audio silent="true"/>"#
    } else if severity.eq_ignore_ascii_case("error") {
        r#"<audio src="ms-winsoundevent:Notification.Reminder"/>"#
    } else if category == "ai" || category == "security" {
        r#"<audio src="ms-winsoundevent:Notification.IM"/>"#
    } else {
        r#"<audio src="ms-winsoundevent:Notification.Default"/>"#
    };

    let logo_xml = logo_path
        .map(|p| {
            let escaped = xml_escape(p);
            format!(r#"<image placement="appLogoOverride" hint-crop="circle" src="file:///{}"/>"#, escaped.replace('\\', "/"))
        })
        .unwrap_or_default();

    let safe_heading = xml_escape(heading);
    let safe_title = xml_escape(title);
    let safe_body = xml_escape(body);

    let toast_xml = format!(
        r#"<toast scenario="{}"><visual><binding template="ToastGeneric">{}<text>{}</text><text>{}</text><text placement="attribution">{}</text></binding></visual>{}</toast>"#,
        if severity.eq_ignore_ascii_case("error") { "reminder" } else { "default" },
        logo_xml,
        safe_title,
        safe_body,
        safe_heading,
        audio_xml
    );

    let xml_b64 = base64::engine::general_purpose::STANDARD.encode(toast_xml.as_bytes());
    let reg_icon = logo_path
        .map(|p| p.replace('\'', "''"))
        .unwrap_or_default();

    // Register per-user HKCU AppUserModelId for CloudLab (zero Admin required) so Windows 10/11
    // Action Center displays "CloudLab" instead of "Windows PowerShell", then fire WinRT Toast.
    let ps_script = format!(
        r#"$ErrorActionPreference='SilentlyContinue'
$appId='dev.cloudlab.desktop'
$reg='HKCU:\Software\Classes\AppUserModelId\dev.cloudlab.desktop'
if(-not (Test-Path $reg)){{ New-Item -Path $reg -Force | Out-Null }}
Set-ItemProperty -Path $reg -Name 'DisplayName' -Value 'CloudLab'
if('{reg_icon}' -ne ''){{ Set-ItemProperty -Path $reg -Name 'IconUri' -Value '{reg_icon}' }}
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null
$xmlStr=[System.Text.Encoding]::UTF8.GetString([System.Convert]::FromBase64String('{xml_b64}'))
$doc=New-Object Windows.Data.Xml.Dom.XmlDocument
$doc.LoadXml($xmlStr)
$toast=[Windows.UI.Notifications.ToastNotification]::new($doc)
$notifier=[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($appId)
$notifier.Show($toast)
"#
    );

    let utf16: Vec<u8> = ps_script
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let encoded_cmd = base64::engine::general_purpose::STANDARD.encode(&utf16);

    let _ = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-EncodedCommand",
            &encoded_cmd,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .and_then(|mut child| child.wait());
}

#[cfg(not(target_os = "windows"))]
fn show_os_notification(
    _heading: &str,
    _title: &str,
    _body: &str,
    _severity: &str,
    _category: &str,
    _sound_enabled: bool,
    _logo_path: Option<&str>,
) {
    // Future macOS/Linux OS notification hook
}
