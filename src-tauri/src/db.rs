use crate::error::{AppResult, CloudLabError};
use crate::models::{
    ActivityEvent, AiMessageRecord, AiPendingAction, AiThreadRecord, AiTokenUsage, AiToolTraceItem,
    AiVaultCredentialRequest, AppSettings, CachedImageInfo, CloudFirewallRule,
    CloudflareTunnelRecord, DeploymentRecord, DomainRecord, Droplet, DropletStatus,
    ExternalTunnelRecord, LearningProgressRecord, MetricsSample, PairedMobileDevice, PortForward,
    ProcessInfo, ProjectDeploymentRecord, ProjectEnvVar, ProjectRecord, ProjectServiceConfig,
    SimulatedResource, SnapshotRecord, SshKeyRecord, VolumeRecord,
};
use crate::platform;
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    pub fn open(path: &Path) -> AppResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
            let _ = platform::restrict_app_data_dir(parent);
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA journal_mode = WAL;
             PRAGMA busy_timeout = 5000;
             PRAGMA synchronous = NORMAL;
             PRAGMA temp_store = MEMORY;",
        )?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.migrate()?;
        db.migrate_plaintext_secrets();
        db.hydrate_ssh_tofu_pins();
        Ok(db)
    }

    fn conn(&self) -> AppResult<std::sync::MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| CloudLabError::Database("Database mutex poisoned".into()))
    }

    fn migrate(&self) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS ssh_keys (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL UNIQUE,
                fingerprint TEXT NOT NULL,
                public_key TEXT NOT NULL,
                private_key_path TEXT,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS cached_images (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                version TEXT NOT NULL,
                local_vdi_path TEXT NOT NULL,
                size_bytes INTEGER NOT NULL,
                sha256 TEXT NOT NULL,
                downloaded_at TEXT NOT NULL,
                verified INTEGER NOT NULL DEFAULT 1
            );

            CREATE TABLE IF NOT EXISTS droplets (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL UNIQUE,
                vbox_name TEXT NOT NULL UNIQUE,
                vbox_uuid TEXT,
                region TEXT NOT NULL,
                os_image_id TEXT NOT NULL,
                os_label TEXT NOT NULL,
                plan_id TEXT NOT NULL,
                vcpus INTEGER NOT NULL,
                ram_mb INTEGER NOT NULL,
                disk_gb INTEGER NOT NULL,
                status TEXT NOT NULL,
                status_message TEXT,
                simulated_public_ip TEXT NOT NULL,
                simulated_private_ip TEXT NOT NULL,
                ssh_user TEXT NOT NULL,
                ssh_host TEXT NOT NULL,
                ssh_port INTEGER NOT NULL,
                http_port INTEGER NOT NULL,
                https_port INTEGER NOT NULL,
                ssh_key_id TEXT,
                network_mode TEXT NOT NULL DEFAULT 'nat',
                host_only_enabled INTEGER NOT NULL DEFAULT 0,
                internal_network TEXT,
                monthly_simulated_cost REAL NOT NULL DEFAULT 6.0,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS port_forwards (
                id TEXT PRIMARY KEY,
                droplet_id TEXT NOT NULL REFERENCES droplets(id) ON DELETE CASCADE,
                name TEXT NOT NULL,
                protocol TEXT NOT NULL,
                host_ip TEXT NOT NULL DEFAULT '127.0.0.1',
                host_port INTEGER NOT NULL,
                guest_port INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS snapshots (
                id TEXT PRIMARY KEY,
                droplet_id TEXT NOT NULL REFERENCES droplets(id) ON DELETE CASCADE,
                vbox_snapshot_uuid TEXT NOT NULL,
                name TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                is_current INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS deployments (
                id TEXT PRIMARY KEY,
                droplet_id TEXT NOT NULL REFERENCES droplets(id) ON DELETE CASCADE,
                name TEXT NOT NULL,
                runtime TEXT NOT NULL,
                repo_url TEXT NOT NULL,
                branch TEXT NOT NULL,
                build_command TEXT NOT NULL,
                start_command TEXT NOT NULL,
                app_port INTEGER NOT NULL,
                host_port INTEGER NOT NULL,
                env_keys_json TEXT NOT NULL DEFAULT '[]',
                status TEXT NOT NULL,
                health_url TEXT NOT NULL,
                last_error TEXT,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS metrics_samples (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                droplet_id TEXT NOT NULL REFERENCES droplets(id) ON DELETE CASCADE,
                timestamp TEXT NOT NULL,
                available INTEGER NOT NULL,
                cpu_percent REAL,
                mem_used_mb INTEGER,
                mem_total_mb INTEGER,
                disk_used_gb REAL,
                disk_total_gb REAL,
                net_rx_kbps REAL,
                net_tx_kbps REAL,
                uptime_secs INTEGER,
                load_1m REAL,
                load_5m REAL,
                load_15m REAL,
                processes_json TEXT NOT NULL DEFAULT '[]',
                reason TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_metrics_droplet_time ON metrics_samples(droplet_id, id DESC);

            CREATE TABLE IF NOT EXISTS cloud_firewall_rules (
                id TEXT PRIMARY KEY,
                droplet_id TEXT,
                name TEXT NOT NULL,
                direction TEXT NOT NULL,
                protocol TEXT NOT NULL,
                port_range TEXT NOT NULL,
                source_cidr TEXT NOT NULL,
                action TEXT NOT NULL,
                applied_to_ufw INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS volumes (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL UNIQUE,
                droplet_id TEXT,
                size_gb INTEGER NOT NULL,
                file_path TEXT NOT NULL,
                filesystem TEXT NOT NULL DEFAULT 'ext4',
                mount_path TEXT,
                real_vdi INTEGER NOT NULL DEFAULT 1,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS activity_events (
                id TEXT PRIMARY KEY,
                droplet_id TEXT,
                droplet_name TEXT,
                event_type TEXT NOT NULL,
                severity TEXT NOT NULL DEFAULT 'info',
                title TEXT NOT NULL,
                details TEXT,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS learning_progress (
                item_id TEXT PRIMARY KEY,
                item_type TEXT NOT NULL,
                completed INTEGER NOT NULL DEFAULT 0,
                score INTEGER NOT NULL DEFAULT 0,
                elapsed_secs INTEGER NOT NULL DEFAULT 0,
                completed_at TEXT
            );

            CREATE TABLE IF NOT EXISTS simulated_resources (
                id TEXT PRIMARY KEY,
                kind TEXT NOT NULL,
                name TEXT NOT NULL,
                region TEXT NOT NULL,
                target_droplet_id TEXT,
                config_json TEXT NOT NULL DEFAULT '{}',
                monthly_cost REAL NOT NULL DEFAULT 0.0,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS secrets_vault (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS projects (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL UNIQUE,
                slug TEXT NOT NULL UNIQUE,
                description TEXT NOT NULL DEFAULT '',
                source_type TEXT NOT NULL,
                source_path TEXT NOT NULL,
                git_url TEXT,
                git_branch TEXT,
                git_commit TEXT,
                target_droplet_id TEXT,
                remote_base_dir TEXT NOT NULL,
                exclusions_json TEXT NOT NULL DEFAULT '[]',
                status TEXT NOT NULL DEFAULT 'imported',
                last_deployed_at TEXT,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS project_services (
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
                name TEXT NOT NULL,
                service_type TEXT NOT NULL,
                framework TEXT NOT NULL,
                runtime TEXT NOT NULL,
                root_dir TEXT NOT NULL DEFAULT '.',
                install_command TEXT NOT NULL DEFAULT '',
                build_command TEXT NOT NULL DEFAULT '',
                start_command TEXT NOT NULL DEFAULT '',
                output_dir TEXT NOT NULL DEFAULT 'dist',
                port INTEGER NOT NULL DEFAULT 3000,
                health_path TEXT NOT NULL DEFAULT '/',
                deploy_method TEXT NOT NULL DEFAULT 'native',
                route_path TEXT NOT NULL DEFAULT '/',
                status TEXT NOT NULL DEFAULT 'configured',
                sort_order INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS project_env_vars (
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
                service_name TEXT,
                environment TEXT NOT NULL DEFAULT 'production',
                key TEXT NOT NULL,
                value TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                required INTEGER NOT NULL DEFAULT 0,
                is_secret INTEGER NOT NULL DEFAULT 1
            );

            CREATE TABLE IF NOT EXISTS project_deployments (
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
                droplet_id TEXT NOT NULL,
                environment TEXT NOT NULL DEFAULT 'production',
                status TEXT NOT NULL,
                stage TEXT NOT NULL,
                commit_ref TEXT,
                diagnosis TEXT,
                error_message TEXT,
                started_at TEXT NOT NULL,
                finished_at TEXT
            );

            CREATE TABLE IF NOT EXISTS domains (
                id TEXT PRIMARY KEY,
                domain TEXT NOT NULL UNIQUE,
                provider TEXT NOT NULL,
                access_mode TEXT NOT NULL,
                project_id TEXT,
                droplet_id TEXT,
                zone_id TEXT,
                tunnel_id TEXT,
                target_port INTEGER NOT NULL DEFAULT 80,
                ssl_status TEXT NOT NULL DEFAULT 'pending',
                dns_status TEXT NOT NULL DEFAULT 'pending',
                routes_json TEXT NOT NULL DEFAULT '[]',
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS external_tunnels (
                id TEXT PRIMARY KEY,
                droplet_id TEXT NOT NULL,
                provider TEXT NOT NULL,
                name TEXT NOT NULL,
                custom_domain TEXT,
                public_url TEXT NOT NULL,
                cname_target TEXT,
                target_port INTEGER NOT NULL DEFAULT 80,
                status TEXT NOT NULL DEFAULT 'connected',
                service_name TEXT NOT NULL DEFAULT '',
                notes TEXT NOT NULL DEFAULT '',
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS cloudflare_tunnels (
                id TEXT PRIMARY KEY,
                droplet_id TEXT NOT NULL,
                account_id TEXT NOT NULL,
                tunnel_id TEXT NOT NULL,
                tunnel_name TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT 'configured',
                hostnames_json TEXT NOT NULL DEFAULT '[]',
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS ai_threads (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                provider TEXT NOT NULL,
                model TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS ai_messages (
                id TEXT PRIMARY KEY,
                thread_id TEXT NOT NULL REFERENCES ai_threads(id) ON DELETE CASCADE,
                role TEXT NOT NULL,
                content TEXT NOT NULL,
                tool_events_json TEXT NOT NULL DEFAULT '[]',
                pending_actions_json TEXT NOT NULL DEFAULT '[]',
                vault_request_json TEXT,
                usage_json TEXT,
                created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_ai_messages_thread ON ai_messages(thread_id, created_at ASC);

            CREATE TABLE IF NOT EXISTS paired_mobile_devices (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                platform TEXT NOT NULL,
                public_key_spki TEXT NOT NULL,
                scope TEXT NOT NULL DEFAULT 'operator',
                allow_ssh INTEGER NOT NULL DEFAULT 0,
                allow_destructive INTEGER NOT NULL DEFAULT 0,
                last_ip TEXT,
                last_seen_at TEXT,
                created_at TEXT NOT NULL
            );
            "#,
        )?;
        // Backwards-compatible v0.2.1 & v0.4.0 column additions on existing SQLite DBs
        let _ = conn.execute("ALTER TABLE projects ADD COLUMN compose_file TEXT NOT NULL DEFAULT 'docker-compose.yml'", []);
        let _ = conn.execute("ALTER TABLE projects ADD COLUMN env_file_name TEXT NOT NULL DEFAULT '.env'", []);
        let _ = conn.execute("ALTER TABLE projects ADD COLUMN proxy_mode TEXT NOT NULL DEFAULT 'cloudlab_nginx'", []);
        let _ = conn.execute("ALTER TABLE projects ADD COLUMN build_timeout_secs INTEGER NOT NULL DEFAULT 1200", []);
        let _ = conn.execute("ALTER TABLE droplets ADD COLUMN ssh_host_fingerprint TEXT", []);
        Ok(())
    }

    /// Upgrade any legacy plaintext rows in `secrets_vault` and `project_env_vars` to DPAPI at-rest encryption.
    fn migrate_plaintext_secrets(&self) {
        let Ok(conn) = self.conn() else { return };

        let secret_pairs: Vec<(String, String)> = {
            match conn.prepare("SELECT key, value FROM secrets_vault") {
                Ok(mut stmt) => stmt
                    .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                    .map(|rows| rows.filter_map(Result::ok).collect())
                    .unwrap_or_default(),
                Err(_) => Vec::new(),
            }
        };
        for (k, v) in secret_pairs {
            if !v.is_empty() && !crate::crypto::is_encrypted(&v) {
                if let Ok(enc) = crate::crypto::encrypt_secret(&v) {
                    let _ = conn.execute(
                        "UPDATE secrets_vault SET value = ?1 WHERE key = ?2",
                        params![enc, k],
                    );
                }
            }
        }

        let env_pairs: Vec<(String, String)> = {
            match conn.prepare("SELECT id, value FROM project_env_vars WHERE is_secret = 1") {
                Ok(mut stmt) => stmt
                    .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                    .map(|rows| rows.filter_map(Result::ok).collect())
                    .unwrap_or_default(),
                Err(_) => Vec::new(),
            }
        };
        for (id, v) in env_pairs {
            if !v.is_empty() && !crate::crypto::is_encrypted(&v) {
                if let Ok(enc) = crate::crypto::encrypt_secret(&v) {
                    let _ = conn.execute(
                        "UPDATE project_env_vars SET value = ?1 WHERE id = ?2",
                        params![enc, id],
                    );
                }
            }
        }
    }

    pub fn get_droplet_host_fingerprint(&self, droplet_id: &str) -> AppResult<Option<String>> {
        let conn = self.conn()?;
        Ok(conn
            .query_row(
                "SELECT ssh_host_fingerprint FROM droplets WHERE id = ?1",
                params![droplet_id],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten())
    }

    pub fn set_droplet_host_fingerprint(&self, droplet_id: &str, fingerprint: &str) -> AppResult<()> {
        let host_port: Option<(String, u16)> = {
            let conn = self.conn()?;
            conn.execute(
                "UPDATE droplets SET ssh_host_fingerprint = ?1 WHERE id = ?2",
                params![fingerprint, droplet_id],
            )?;
            conn.query_row(
                "SELECT ssh_host, ssh_port FROM droplets WHERE id = ?1",
                params![droplet_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)? as u16)),
            )
            .optional()?
        };
        if let Some((host, port)) = host_port {
            crate::ssh::pin_host_fingerprint(&host, port, fingerprint);
        }
        Ok(())
    }

    fn hydrate_ssh_tofu_pins(&self) {
        let Ok(conn) = self.conn() else { return };
        let entries: Vec<(String, u16, String)> = match conn.prepare(
            "SELECT ssh_host, ssh_port, ssh_host_fingerprint FROM droplets WHERE ssh_host_fingerprint IS NOT NULL AND ssh_host_fingerprint != ''",
        ) {
            Ok(mut stmt) => stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, u32>(1)? as u16,
                        r.get::<_, String>(2)?,
                    ))
                })
                .map(|rows| rows.filter_map(Result::ok).collect())
                .unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        crate::ssh::hydrate_pinned_host_keys(&entries);
    }

    pub fn get_settings(&self) -> AppResult<AppSettings> {
        let conn = self.conn()?;
        let get_val = |k: &str| -> Option<String> {
            conn.query_row("SELECT value FROM settings WHERE key = ?1", params![k], |r| {
                r.get::<_, String>(0)
            })
            .optional()
            .ok()
            .flatten()
        };

        let detected_vbox = platform::candidate_vbox_manage_paths()
            .into_iter()
            .find(|p| p.exists())
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();

        Ok(AppSettings {
            vbox_manage_path: get_val("vbox_manage_path").unwrap_or(detected_vbox),
            vm_storage_dir: get_val("vm_storage_dir")
                .unwrap_or_else(|| platform::default_vm_storage_dir().to_string_lossy().to_string()),
            image_cache_dir: get_val("image_cache_dir")
                .unwrap_or_else(|| platform::default_image_cache_dir().to_string_lossy().to_string()),
            max_vm_ram_mb: get_val("max_vm_ram_mb")
                .and_then(|v| v.parse().ok())
                .unwrap_or(8192),
            max_vm_cpus: get_val("max_vm_cpus")
                .and_then(|v| v.parse().ok())
                .unwrap_or(4),
            max_vm_disk_gb: get_val("max_vm_disk_gb")
                .and_then(|v| v.parse().ok())
                .unwrap_or(100),
            max_active_vms: get_val("max_active_vms")
                .and_then(|v| v.parse().ok())
                .unwrap_or(3),
            monitoring_interval_secs: get_val("monitoring_interval_secs")
                .and_then(|v| v.parse().ok())
                .unwrap_or(10),
            theme: get_val("theme").unwrap_or_else(|| "dark".to_string()),
            terminal_font_size: get_val("terminal_font_size")
                .and_then(|v| v.parse().ok())
                .unwrap_or(13),
            notifications_enabled: get_val("notifications_enabled")
                .map(|v| v == "true")
                .unwrap_or(true),
            notification_sound_enabled: get_val("notification_sound_enabled")
                .map(|v| v == "true")
                .unwrap_or(true),
            notify_only_when_unfocused: get_val("notify_only_when_unfocused")
                .map(|v| v == "true")
                .unwrap_or(false),
            auto_cleanup_failed: get_val("auto_cleanup_failed")
                .map(|v| v == "true")
                .unwrap_or(true),
            onboarding_completed: get_val("onboarding_completed")
                .map(|v| v == "true")
                .unwrap_or(false),
            auto_check_updates: get_val("auto_check_updates")
                .map(|v| v == "true")
                .unwrap_or(true),
            auto_download_updates: get_val("auto_download_updates")
                .map(|v| v == "true")
                .unwrap_or(true),
            skipped_update_version: get_val("skipped_update_version").unwrap_or_default(),
        })
    }

    pub fn save_settings(&self, s: &AppSettings) -> AppResult<()> {
        let conn = self.conn()?;
        let pairs: [(&str, String); 18] = [
            ("vbox_manage_path", s.vbox_manage_path.clone()),
            ("vm_storage_dir", s.vm_storage_dir.clone()),
            ("image_cache_dir", s.image_cache_dir.clone()),
            ("max_vm_ram_mb", s.max_vm_ram_mb.to_string()),
            ("max_vm_cpus", s.max_vm_cpus.to_string()),
            ("max_vm_disk_gb", s.max_vm_disk_gb.to_string()),
            ("max_active_vms", s.max_active_vms.to_string()),
            (
                "monitoring_interval_secs",
                s.monitoring_interval_secs.to_string(),
            ),
            ("theme", s.theme.clone()),
            ("terminal_font_size", s.terminal_font_size.to_string()),
            ("notifications_enabled", s.notifications_enabled.to_string()),
            (
                "notification_sound_enabled",
                s.notification_sound_enabled.to_string(),
            ),
            (
                "notify_only_when_unfocused",
                s.notify_only_when_unfocused.to_string(),
            ),
            ("auto_cleanup_failed", s.auto_cleanup_failed.to_string()),
            ("onboarding_completed", s.onboarding_completed.to_string()),
            ("auto_check_updates", s.auto_check_updates.to_string()),
            ("auto_download_updates", s.auto_download_updates.to_string()),
            ("skipped_update_version", s.skipped_update_version.clone()),
        ];
        for (k, v) in pairs {
            conn.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![k, v],
            )?;
        }
        Ok(())
    }

    pub fn log_activity(
        &self,
        droplet_id: Option<&str>,
        droplet_name: Option<&str>,
        event_type: &str,
        severity: &str,
        title: &str,
        details: Option<&str>,
    ) -> AppResult<ActivityEvent> {
        // Redact any vault/env secrets before persisting activity details
        let safe_details = details.map(|d| {
            let secrets = self.list_all_secret_values();
            crate::crypto::redact_secrets(d, &secrets)
        });
        let event = ActivityEvent {
            id: Uuid::new_v4().to_string(),
            droplet_id: droplet_id.map(str::to_string),
            droplet_name: droplet_name.map(str::to_string),
            event_type: event_type.to_string(),
            severity: severity.to_string(),
            title: title.to_string(),
            details: safe_details,
            created_at: Utc::now().to_rfc3339(),
        };
        {
            let conn = self.conn()?;
            conn.execute(
                "INSERT INTO activity_events (id, droplet_id, droplet_name, event_type, severity, title, details, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    event.id,
                    event.droplet_id,
                    event.droplet_name,
                    event.event_type,
                    event.severity,
                    event.title,
                    event.details,
                    event.created_at
                ],
            )?;
            // Cap activity history to latest 2,000 rows to bound SQLite disk footprint
            let _ = conn.execute(
                "DELETE FROM activity_events WHERE rowid NOT IN (
                    SELECT rowid FROM activity_events ORDER BY created_at DESC LIMIT 2000
                 )",
                [],
            );
        } // <-- Release Mutex<Connection> BEFORE dispatching notifications (prevents re-entrant deadlock!)
        crate::notifier::dispatch_activity_event(&event);
        Ok(event)
    }

    pub fn list_activities(&self, droplet_id: Option<&str>, limit: u32) -> AppResult<Vec<ActivityEvent>> {
        let conn = self.conn()?;
        let mut results = Vec::new();
        if let Some(did) = droplet_id {
            let mut stmt = conn.prepare(
                "SELECT id, droplet_id, droplet_name, event_type, severity, title, details, created_at
                 FROM activity_events WHERE droplet_id = ?1 ORDER BY created_at DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![did, limit], |r| {
                Ok(ActivityEvent {
                    id: r.get(0)?,
                    droplet_id: r.get(1)?,
                    droplet_name: r.get(2)?,
                    event_type: r.get(3)?,
                    severity: r.get(4)?,
                    title: r.get(5)?,
                    details: r.get(6)?,
                    created_at: r.get(7)?,
                })
            })?;
            for r in rows {
                results.push(r?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, droplet_id, droplet_name, event_type, severity, title, details, created_at
                 FROM activity_events ORDER BY created_at DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![limit], |r| {
                Ok(ActivityEvent {
                    id: r.get(0)?,
                    droplet_id: r.get(1)?,
                    droplet_name: r.get(2)?,
                    event_type: r.get(3)?,
                    severity: r.get(4)?,
                    title: r.get(5)?,
                    details: r.get(6)?,
                    created_at: r.get(7)?,
                })
            })?;
            for r in rows {
                results.push(r?);
            }
        }
        Ok(results)
    }

    pub fn insert_ssh_key(
        &self,
        id: &str,
        name: &str,
        fingerprint: &str,
        public_key: &str,
        private_key_path: Option<&str>,
    ) -> AppResult<SshKeyRecord> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO ssh_keys (id, name, fingerprint, public_key, private_key_path, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, name, fingerprint, public_key, private_key_path, now],
        )?;
        Ok(SshKeyRecord {
            id: id.to_string(),
            name: name.to_string(),
            fingerprint: fingerprint.to_string(),
            public_key: public_key.to_string(),
            managed_private_key: private_key_path.is_some(),
            created_at: now,
        })
    }

    pub fn list_ssh_keys(&self) -> AppResult<Vec<SshKeyRecord>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, name, fingerprint, public_key, private_key_path, created_at FROM ssh_keys ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            let priv_path: Option<String> = r.get(4)?;
            Ok(SshKeyRecord {
                id: r.get(0)?,
                name: r.get(1)?,
                fingerprint: r.get(2)?,
                public_key: r.get(3)?,
                managed_private_key: priv_path.is_some(),
                created_at: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn get_ssh_key_secrets(&self, id: &str) -> AppResult<(String, Option<String>)> {
        let conn = self.conn()?;
        conn.query_row(
            "SELECT public_key, private_key_path FROM ssh_keys WHERE id = ?1",
            params![id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)),
        )
        .optional()?
        .ok_or_else(|| CloudLabError::NotFound(format!("SSH key '{}' not found", id)))
    }

    pub fn delete_ssh_key(&self, id: &str) -> AppResult<Option<String>> {
        let conn = self.conn()?;
        let priv_path: Option<String> = conn
            .query_row(
                "SELECT private_key_path FROM ssh_keys WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        conn.execute("DELETE FROM ssh_keys WHERE id = ?1", params![id])?;
        Ok(priv_path)
    }

    pub fn upsert_cached_image(&self, img: &CachedImageInfo) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO cached_images (id, name, version, local_vdi_path, size_bytes, sha256, downloaded_at, verified)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
               local_vdi_path = excluded.local_vdi_path,
               size_bytes = excluded.size_bytes,
               sha256 = excluded.sha256,
               downloaded_at = excluded.downloaded_at,
               verified = excluded.verified",
            params![
                img.id,
                img.name,
                img.version,
                img.local_vdi_path,
                img.size_bytes as i64,
                img.sha256,
                img.downloaded_at,
                if img.verified { 1 } else { 0 }
            ],
        )?;
        Ok(())
    }

    pub fn list_cached_images(&self) -> AppResult<Vec<CachedImageInfo>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, name, version, local_vdi_path, size_bytes, sha256, downloaded_at, verified FROM cached_images",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(CachedImageInfo {
                id: r.get(0)?,
                name: r.get(1)?,
                version: r.get(2)?,
                local_vdi_path: r.get(3)?,
                size_bytes: r.get::<_, i64>(4)? as u64,
                sha256: r.get(5)?,
                downloaded_at: r.get(6)?,
                verified: r.get::<_, i32>(7)? != 0,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            let info = item?;
            if Path::new(&info.local_vdi_path).exists() {
                out.push(info);
            }
        }
        Ok(out)
    }

    pub fn get_cached_image(&self, id: &str) -> AppResult<Option<CachedImageInfo>> {
        let all = self.list_cached_images()?;
        Ok(all.into_iter().find(|i| i.id == id))
    }

    pub fn delete_cached_image(&self, id: &str) -> AppResult<Option<String>> {
        let conn = self.conn()?;
        let path: Option<String> = conn
            .query_row(
                "SELECT local_vdi_path FROM cached_images WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        conn.execute("DELETE FROM cached_images WHERE id = ?1", params![id])?;
        Ok(path)
    }

    pub fn insert_droplet(&self, d: &Droplet) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO droplets (
                id, name, vbox_name, vbox_uuid, region, os_image_id, os_label, plan_id,
                vcpus, ram_mb, disk_gb, status, status_message, simulated_public_ip,
                simulated_private_ip, ssh_user, ssh_host, ssh_port, http_port, https_port,
                ssh_key_id, network_mode, host_only_enabled, internal_network,
                monthly_simulated_cost, created_at, updated_at
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26,?27)",
            params![
                d.id,
                d.name,
                d.vbox_name,
                d.vbox_uuid,
                d.region,
                d.os_image_id,
                d.os_label,
                d.plan_id,
                d.vcpus,
                d.ram_mb as i64,
                d.disk_gb as i64,
                d.status.as_str(),
                d.status_message,
                d.simulated_public_ip,
                d.simulated_private_ip,
                d.ssh_user,
                d.ssh_host,
                d.ssh_port,
                d.http_port,
                d.https_port,
                d.ssh_key_id,
                d.network_mode,
                if d.host_only_enabled { 1 } else { 0 },
                d.internal_network,
                d.monthly_simulated_cost,
                d.created_at,
                d.updated_at
            ],
        )?;
        for pf in &d.port_forwards {
            conn.execute(
                "INSERT INTO port_forwards (id, droplet_id, name, protocol, host_ip, host_port, guest_port)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    pf.id,
                    pf.droplet_id,
                    pf.name,
                    pf.protocol,
                    pf.host_ip,
                    pf.host_port,
                    pf.guest_port
                ],
            )?;
        }
        Ok(())
    }

    pub fn update_droplet_status(
        &self,
        id: &str,
        status: &DropletStatus,
        message: Option<&str>,
    ) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE droplets SET status = ?1, status_message = ?2, updated_at = ?3 WHERE id = ?4",
            params![status.as_str(), message, Utc::now().to_rfc3339(), id],
        )?;
        Ok(())
    }

    pub fn update_droplet_vbox_uuid(&self, id: &str, vbox_uuid: &str) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE droplets SET vbox_uuid = ?1, updated_at = ?2 WHERE id = ?3",
            params![vbox_uuid, Utc::now().to_rfc3339(), id],
        )?;
        Ok(())
    }

    pub fn update_droplet_resources(
        &self,
        id: &str,
        vcpus: u32,
        ram_mb: u64,
        disk_gb: u64,
        plan_id: &str,
        cost: f64,
    ) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE droplets SET vcpus = ?1, ram_mb = ?2, disk_gb = ?3, plan_id = ?4, monthly_simulated_cost = ?5, updated_at = ?6 WHERE id = ?7",
            params![
                vcpus,
                ram_mb as i64,
                disk_gb as i64,
                plan_id,
                cost,
                Utc::now().to_rfc3339(),
                id
            ],
        )?;
        Ok(())
    }

    pub fn delete_droplet(&self, id: &str) -> AppResult<()> {
        let host_port: Option<(String, u16)> = {
            let conn = self.conn()?;
            let hp = conn
                .query_row(
                    "SELECT ssh_host, ssh_port FROM droplets WHERE id = ?1",
                    params![id],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)? as u16)),
                )
                .optional()?;
            conn.execute("DELETE FROM droplets WHERE id = ?1", params![id])?;
            hp
        };
        if let Some((host, port)) = host_port {
            crate::ssh::clear_host_fingerprint(&host, port);
        }
        Ok(())
    }

    fn load_port_forwards_conn(conn: &Connection, droplet_id: &str) -> AppResult<Vec<PortForward>> {
        let mut stmt = conn.prepare(
            "SELECT id, droplet_id, name, protocol, host_ip, host_port, guest_port
             FROM port_forwards WHERE droplet_id = ?1 ORDER BY host_port ASC",
        )?;
        let rows = stmt.query_map(params![droplet_id], |r| {
            Ok(PortForward {
                id: r.get(0)?,
                droplet_id: r.get(1)?,
                name: r.get(2)?,
                protocol: r.get(3)?,
                host_ip: r.get(4)?,
                host_port: r.get::<_, u32>(5)? as u16,
                guest_port: r.get::<_, u32>(6)? as u16,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn list_droplets(&self) -> AppResult<Vec<Droplet>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, name, vbox_name, vbox_uuid, region, os_image_id, os_label, plan_id,
                    vcpus, ram_mb, disk_gb, status, status_message, simulated_public_ip,
                    simulated_private_ip, ssh_user, ssh_host, ssh_port, http_port, https_port,
                    ssh_key_id, network_mode, host_only_enabled, internal_network,
                    monthly_simulated_cost, created_at, updated_at
             FROM droplets ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            let status_str: String = r.get(11)?;
            Ok(Droplet {
                id: r.get(0)?,
                name: r.get(1)?,
                vbox_name: r.get(2)?,
                vbox_uuid: r.get(3)?,
                region: r.get(4)?,
                os_image_id: r.get(5)?,
                os_label: r.get(6)?,
                plan_id: r.get(7)?,
                vcpus: r.get(8)?,
                ram_mb: r.get::<_, i64>(9)? as u64,
                disk_gb: r.get::<_, i64>(10)? as u64,
                status: DropletStatus::from_str(&status_str),
                status_message: r.get(12)?,
                simulated_public_ip: r.get(13)?,
                simulated_private_ip: r.get(14)?,
                ssh_user: r.get(15)?,
                ssh_host: r.get(16)?,
                ssh_port: r.get::<_, u32>(17)? as u16,
                http_port: r.get::<_, u32>(18)? as u16,
                https_port: r.get::<_, u32>(19)? as u16,
                ssh_key_id: r.get(20)?,
                network_mode: r.get(21)?,
                host_only_enabled: r.get::<_, i32>(22)? != 0,
                internal_network: r.get(23)?,
                monthly_simulated_cost: r.get(24)?,
                created_at: r.get(25)?,
                updated_at: r.get(26)?,
                port_forwards: Vec::new(),
            })
        })?;
        let mut droplets = rows.collect::<Result<Vec<_>, _>>()?;
        for d in &mut droplets {
            d.port_forwards = Self::load_port_forwards_conn(&conn, &d.id)?;
        }
        Ok(droplets)
    }

    pub fn get_droplet(&self, id: &str) -> AppResult<Droplet> {
        self.list_droplets()?
            .into_iter()
            .find(|d| d.id == id)
            .ok_or_else(|| CloudLabError::NotFound(format!("Droplet '{}' not found", id)))
    }

    pub fn is_hostname_taken(&self, name: &str) -> AppResult<bool> {
        let conn = self.conn()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM droplets WHERE lower(name) = lower(?1)",
            params![name],
            |r| r.get(0),
        )?;
        Ok(count > 0)
    }

    pub fn list_used_host_ports(&self) -> AppResult<Vec<u16>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare("SELECT host_port FROM port_forwards")?;
        let rows = stmt.query_map([], |r| Ok(r.get::<_, u32>(0)? as u16))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn add_port_forward(&self, pf: &PortForward) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO port_forwards (id, droplet_id, name, protocol, host_ip, host_port, guest_port)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                pf.id,
                pf.droplet_id,
                pf.name,
                pf.protocol,
                pf.host_ip,
                pf.host_port,
                pf.guest_port
            ],
        )?;
        Ok(())
    }

    pub fn remove_port_forward(&self, droplet_id: &str, rule_name: &str) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "DELETE FROM port_forwards WHERE droplet_id = ?1 AND name = ?2",
            params![droplet_id, rule_name],
        )?;
        Ok(())
    }

    pub fn insert_metrics_sample(&self, sample: &MetricsSample) -> AppResult<()> {
        let conn = self.conn()?;
        let procs = serde_json::to_string(&sample.processes).unwrap_or_else(|_| "[]".into());
        conn.execute(
            "INSERT INTO metrics_samples (
                droplet_id, timestamp, available, cpu_percent, mem_used_mb, mem_total_mb,
                disk_used_gb, disk_total_gb, net_rx_kbps, net_tx_kbps, uptime_secs,
                load_1m, load_5m, load_15m, processes_json, reason
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
            params![
                sample.droplet_id,
                sample.timestamp,
                if sample.available { 1 } else { 0 },
                sample.cpu_percent,
                sample.mem_used_mb.map(|v| v as i64),
                sample.mem_total_mb.map(|v| v as i64),
                sample.disk_used_gb,
                sample.disk_total_gb,
                sample.net_rx_kbps,
                sample.net_tx_kbps,
                sample.uptime_secs.map(|v| v as i64),
                sample.load_1m,
                sample.load_5m,
                sample.load_15m,
                procs,
                sample.reason
            ],
        )?;
        // Keep last 360 samples per droplet to bound local DB size.
        conn.execute(
            "DELETE FROM metrics_samples WHERE droplet_id = ?1 AND id NOT IN (
                SELECT id FROM metrics_samples WHERE droplet_id = ?1 ORDER BY id DESC LIMIT 360
             )",
            params![sample.droplet_id],
        )?;
        Ok(())
    }

    pub fn get_metrics_history(&self, droplet_id: &str, limit: u32) -> AppResult<Vec<MetricsSample>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, droplet_id, timestamp, available, cpu_percent, mem_used_mb, mem_total_mb,
                    disk_used_gb, disk_total_gb, net_rx_kbps, net_tx_kbps, uptime_secs,
                    load_1m, load_5m, load_15m, processes_json, reason
             FROM metrics_samples WHERE droplet_id = ?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![droplet_id, limit], |r| {
            let procs_str: String = r.get(15)?;
            let processes: Vec<ProcessInfo> =
                serde_json::from_str(&procs_str).unwrap_or_default();
            Ok(MetricsSample {
                id: Some(r.get(0)?),
                droplet_id: r.get(1)?,
                timestamp: r.get(2)?,
                available: r.get::<_, i32>(3)? != 0,
                cpu_percent: r.get(4)?,
                mem_used_mb: r.get::<_, Option<i64>>(5)?.map(|v| v as u64),
                mem_total_mb: r.get::<_, Option<i64>>(6)?.map(|v| v as u64),
                disk_used_gb: r.get(7)?,
                disk_total_gb: r.get(8)?,
                net_rx_kbps: r.get(9)?,
                net_tx_kbps: r.get(10)?,
                uptime_secs: r.get::<_, Option<i64>>(11)?.map(|v| v as u64),
                load_1m: r.get(12)?,
                load_5m: r.get(13)?,
                load_15m: r.get(14)?,
                processes,
                reason: r.get(16)?,
            })
        })?;
        let mut out = rows.collect::<Result<Vec<_>, _>>()?;
        out.reverse();
        Ok(out)
    }

    pub fn upsert_deployment(&self, dep: &DeploymentRecord) -> AppResult<()> {
        let conn = self.conn()?;
        let env_json = serde_json::to_string(&dep.env_keys).unwrap_or_else(|_| "[]".into());
        conn.execute(
            "INSERT INTO deployments (
                id, droplet_id, name, runtime, repo_url, branch, build_command, start_command,
                app_port, host_port, env_keys_json, status, health_url, last_error, created_at, updated_at
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)
             ON CONFLICT(id) DO UPDATE SET
               status = excluded.status,
               health_url = excluded.health_url,
               last_error = excluded.last_error,
               updated_at = excluded.updated_at",
            params![
                dep.id,
                dep.droplet_id,
                dep.name,
                dep.runtime,
                dep.repo_url,
                dep.branch,
                dep.build_command,
                dep.start_command,
                dep.app_port,
                dep.host_port,
                env_json,
                dep.status,
                dep.health_url,
                dep.last_error,
                dep.created_at,
                dep.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn list_deployments(&self, droplet_id: Option<&str>) -> AppResult<Vec<DeploymentRecord>> {
        let conn = self.conn()?;
        let sql = if droplet_id.is_some() {
            "SELECT d.id, d.droplet_id, dr.name, d.name, d.runtime, d.repo_url, d.branch,
                    d.build_command, d.start_command, d.app_port, d.host_port, d.env_keys_json,
                    d.status, d.health_url, d.last_error, d.created_at, d.updated_at
             FROM deployments d JOIN droplets dr ON dr.id = d.droplet_id
             WHERE d.droplet_id = ?1 ORDER BY d.created_at DESC"
        } else {
            "SELECT d.id, d.droplet_id, dr.name, d.name, d.runtime, d.repo_url, d.branch,
                    d.build_command, d.start_command, d.app_port, d.host_port, d.env_keys_json,
                    d.status, d.health_url, d.last_error, d.created_at, d.updated_at
             FROM deployments d JOIN droplets dr ON dr.id = d.droplet_id
             ORDER BY d.created_at DESC"
        };
        let mut stmt = conn.prepare(sql)?;
        let map_row = |r: &rusqlite::Row<'_>| {
            let env_str: String = r.get(11)?;
            let env_keys: Vec<String> = serde_json::from_str(&env_str).unwrap_or_default();
            Ok(DeploymentRecord {
                id: r.get(0)?,
                droplet_id: r.get(1)?,
                droplet_name: r.get(2)?,
                name: r.get(3)?,
                runtime: r.get(4)?,
                repo_url: r.get(5)?,
                branch: r.get(6)?,
                build_command: r.get(7)?,
                start_command: r.get(8)?,
                app_port: r.get::<_, u32>(9)? as u16,
                host_port: r.get::<_, u32>(10)? as u16,
                env_keys,
                status: r.get(12)?,
                health_url: r.get(13)?,
                last_error: r.get(14)?,
                created_at: r.get(15)?,
                updated_at: r.get(16)?,
            })
        };
        if let Some(did) = droplet_id {
            let rows = stmt.query_map(params![did], map_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        } else {
            let rows = stmt.query_map([], map_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        }
    }

    pub fn delete_deployment(&self, id: &str) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute("DELETE FROM deployments WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn replace_snapshots(&self, droplet_id: &str, snaps: &[SnapshotRecord]) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "DELETE FROM snapshots WHERE droplet_id = ?1",
            params![droplet_id],
        )?;
        for s in snaps {
            conn.execute(
                "INSERT INTO snapshots (id, droplet_id, vbox_snapshot_uuid, name, description, is_current, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    s.id,
                    s.droplet_id,
                    s.vbox_snapshot_uuid,
                    s.name,
                    s.description,
                    if s.is_current { 1 } else { 0 },
                    s.created_at
                ],
            )?;
        }
        Ok(())
    }

    pub fn list_snapshots(&self, droplet_id: Option<&str>) -> AppResult<Vec<SnapshotRecord>> {
        let conn = self.conn()?;
        if let Some(did) = droplet_id {
            let mut stmt = conn.prepare(
                "SELECT id, droplet_id, vbox_snapshot_uuid, name, description, is_current, created_at
                 FROM snapshots WHERE droplet_id = ?1 ORDER BY created_at DESC",
            )?;
            let rows = stmt.query_map(params![did], |r| {
                Ok(SnapshotRecord {
                    id: r.get(0)?,
                    droplet_id: r.get(1)?,
                    vbox_snapshot_uuid: r.get(2)?,
                    name: r.get(3)?,
                    description: r.get(4)?,
                    is_current: r.get::<_, i32>(5)? != 0,
                    created_at: r.get(6)?,
                })
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, droplet_id, vbox_snapshot_uuid, name, description, is_current, created_at
                 FROM snapshots ORDER BY created_at DESC",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok(SnapshotRecord {
                    id: r.get(0)?,
                    droplet_id: r.get(1)?,
                    vbox_snapshot_uuid: r.get(2)?,
                    name: r.get(3)?,
                    description: r.get(4)?,
                    is_current: r.get::<_, i32>(5)? != 0,
                    created_at: r.get(6)?,
                })
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        }
    }

    pub fn insert_cloud_firewall_rule(&self, r: &CloudFirewallRule) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO cloud_firewall_rules (id, droplet_id, name, direction, protocol, port_range, source_cidr, action, applied_to_ufw, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                r.id,
                r.droplet_id,
                r.name,
                r.direction,
                r.protocol,
                r.port_range,
                r.source_cidr,
                r.action,
                if r.applied_to_ufw { 1 } else { 0 },
                r.created_at
            ],
        )?;
        Ok(())
    }

    pub fn mark_firewall_rule_applied(&self, id: &str) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE cloud_firewall_rules SET applied_to_ufw = 1 WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    pub fn list_cloud_firewall_rules(&self) -> AppResult<Vec<CloudFirewallRule>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, droplet_id, name, direction, protocol, port_range, source_cidr, action, applied_to_ufw, created_at
             FROM cloud_firewall_rules ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(CloudFirewallRule {
                id: r.get(0)?,
                droplet_id: r.get(1)?,
                name: r.get(2)?,
                direction: r.get(3)?,
                protocol: r.get(4)?,
                port_range: r.get(5)?,
                source_cidr: r.get(6)?,
                action: r.get(7)?,
                applied_to_ufw: r.get::<_, i32>(8)? != 0,
                created_at: r.get(9)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn delete_cloud_firewall_rule(&self, id: &str) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute("DELETE FROM cloud_firewall_rules WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn insert_volume(&self, v: &VolumeRecord) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO volumes (id, name, droplet_id, size_gb, file_path, filesystem, mount_path, real_vdi, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                v.id,
                v.name,
                v.droplet_id,
                v.size_gb as i64,
                v.file_path,
                v.filesystem,
                v.mount_path,
                if v.real_vdi { 1 } else { 0 },
                v.created_at
            ],
        )?;
        Ok(())
    }

    pub fn list_volumes(&self) -> AppResult<Vec<VolumeRecord>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, name, droplet_id, size_gb, file_path, filesystem, mount_path, real_vdi, created_at
             FROM volumes ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(VolumeRecord {
                id: r.get(0)?,
                name: r.get(1)?,
                droplet_id: r.get(2)?,
                size_gb: r.get::<_, i64>(3)? as u64,
                file_path: r.get(4)?,
                filesystem: r.get(5)?,
                mount_path: r.get(6)?,
                real_vdi: r.get::<_, i32>(7)? != 0,
                created_at: r.get(8)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn delete_volume(&self, id: &str) -> AppResult<Option<String>> {
        let conn = self.conn()?;
        let path: Option<String> = conn
            .query_row("SELECT file_path FROM volumes WHERE id = ?1", params![id], |r| r.get(0))
            .optional()?;
        conn.execute("DELETE FROM volumes WHERE id = ?1", params![id])?;
        Ok(path)
    }

    pub fn upsert_learning_progress(&self, rec: &LearningProgressRecord) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO learning_progress (item_id, item_type, completed, score, elapsed_secs, completed_at)
             VALUES (?1,?2,?3,?4,?5,?6)
             ON CONFLICT(item_id) DO UPDATE SET
               completed = excluded.completed,
               score = excluded.score,
               elapsed_secs = excluded.elapsed_secs,
               completed_at = excluded.completed_at",
            params![
                rec.item_id,
                rec.item_type,
                if rec.completed { 1 } else { 0 },
                rec.score,
                rec.elapsed_secs as i64,
                rec.completed_at
            ],
        )?;
        Ok(())
    }

    pub fn list_learning_progress(&self) -> AppResult<Vec<LearningProgressRecord>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT item_id, item_type, completed, score, elapsed_secs, completed_at FROM learning_progress",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(LearningProgressRecord {
                item_id: r.get(0)?,
                item_type: r.get(1)?,
                completed: r.get::<_, i32>(2)? != 0,
                score: r.get(3)?,
                elapsed_secs: r.get::<_, i64>(4)? as u64,
                completed_at: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn insert_simulated_resource(&self, res: &SimulatedResource) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO simulated_resources (id, kind, name, region, target_droplet_id, config_json, monthly_cost, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                res.id,
                res.kind,
                res.name,
                res.region,
                res.target_droplet_id,
                res.config_json,
                res.monthly_cost,
                res.created_at
            ],
        )?;
        Ok(())
    }

    pub fn list_simulated_resources(&self, kind: Option<&str>) -> AppResult<Vec<SimulatedResource>> {
        let conn = self.conn()?;
        let map_row = |r: &rusqlite::Row<'_>| {
            Ok(SimulatedResource {
                id: r.get(0)?,
                kind: r.get(1)?,
                name: r.get(2)?,
                region: r.get(3)?,
                target_droplet_id: r.get(4)?,
                config_json: r.get(5)?,
                monthly_cost: r.get(6)?,
                created_at: r.get(7)?,
            })
        };
        if let Some(k) = kind {
            let mut stmt = conn.prepare(
                "SELECT id, kind, name, region, target_droplet_id, config_json, monthly_cost, created_at
                 FROM simulated_resources WHERE kind = ?1 ORDER BY created_at DESC",
            )?;
            let rows = stmt.query_map(params![k], map_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, kind, name, region, target_droplet_id, config_json, monthly_cost, created_at
                 FROM simulated_resources ORDER BY created_at DESC",
            )?;
            let rows = stmt.query_map([], map_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        }
    }

    pub fn delete_simulated_resource(&self, id: &str) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute("DELETE FROM simulated_resources WHERE id = ?1", params![id])?;
        Ok(())
    }

    // ==================== v0.2 KV Settings & Secrets Vault ====================

    pub fn get_kv_setting(&self, key: &str) -> AppResult<Option<String>> {
        let conn = self.conn()?;
        Ok(conn
            .query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_kv_setting(&self, key: &str, value: &str) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn set_secret(&self, key: &str, value: &str) -> AppResult<()> {
        let encrypted = crate::crypto::encrypt_secret(value)?;
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO secrets_vault (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, encrypted, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn get_secret(&self, key: &str) -> AppResult<Option<String>> {
        let conn = self.conn()?;
        let stored: Option<String> = conn
            .query_row("SELECT value FROM secrets_vault WHERE key = ?1", params![key], |r| r.get(0))
            .optional()?;
        match stored {
            Some(s) => Ok(Some(crate::crypto::decrypt_secret(&s)?)),
            None => Ok(None),
        }
    }

    pub fn get_secret_zeroizing(&self, key: &str) -> AppResult<Option<zeroize::Zeroizing<String>>> {
        let conn = self.conn()?;
        let stored: Option<String> = conn
            .query_row("SELECT value FROM secrets_vault WHERE key = ?1", params![key], |r| r.get(0))
            .optional()?;
        match stored {
            Some(s) => Ok(Some(crate::crypto::decrypt_secret_zeroizing(&s)?)),
            None => Ok(None),
        }
    }

    pub fn get_secret_preview(&self, key: &str) -> AppResult<Option<String>> {
        match self.get_secret_zeroizing(key)? {
            Some(sec) => Ok(Some(crate::crypto::mask_secret_preview(&sec))),
            None => Ok(None),
        }
    }

    pub fn delete_secret(&self, key: &str) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute("DELETE FROM secrets_vault WHERE key = ?1", params![key])?;
        Ok(())
    }

    /// Return all decrypted secret values strictly for internal redaction filters (never sent to frontend or LLM).
    pub fn list_all_secret_values(&self) -> Vec<String> {
        let Ok(conn) = self.conn() else { return Vec::new() };
        let mut out = Vec::new();
        if let Ok(mut stmt) = conn.prepare("SELECT value FROM secrets_vault") {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                for raw in rows.filter_map(Result::ok) {
                    if let Ok(dec) = crate::crypto::decrypt_secret(&raw) {
                        if dec.len() >= 8 {
                            out.push(dec);
                        }
                    }
                }
            }
        }
        if let Ok(mut stmt) = conn.prepare("SELECT value FROM project_env_vars WHERE is_secret = 1") {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                for raw in rows.filter_map(Result::ok) {
                    if let Ok(dec) = crate::crypto::decrypt_secret(&raw) {
                        if dec.len() >= 8 {
                            out.push(dec);
                        }
                    }
                }
            }
        }
        out
    }

    // ==================== v0.2 Projects & Services ====================

    pub fn upsert_project(&self, p: &ProjectRecord) -> AppResult<()> {
        let conn = self.conn()?;
        let ex_json = serde_json::to_string(&p.exclusions).unwrap_or_else(|_| "[]".into());
        conn.execute(
            "INSERT INTO projects (
                id, name, slug, description, source_type, source_path, git_url, git_branch, git_commit,
                target_droplet_id, remote_base_dir, exclusions_json, compose_file, env_file_name, proxy_mode, build_timeout_secs,
                status, last_deployed_at, created_at, updated_at
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               description = excluded.description,
               source_path = excluded.source_path,
               git_url = excluded.git_url,
               git_branch = excluded.git_branch,
               git_commit = excluded.git_commit,
               target_droplet_id = excluded.target_droplet_id,
               remote_base_dir = excluded.remote_base_dir,
               exclusions_json = excluded.exclusions_json,
               compose_file = excluded.compose_file,
               env_file_name = excluded.env_file_name,
               proxy_mode = excluded.proxy_mode,
               build_timeout_secs = excluded.build_timeout_secs,
               status = excluded.status,
               last_deployed_at = excluded.last_deployed_at,
               updated_at = excluded.updated_at",
            params![
                p.id, p.name, p.slug, p.description, p.source_type, p.source_path, p.git_url,
                p.git_branch, p.git_commit, p.target_droplet_id, p.remote_base_dir, ex_json,
                p.compose_file, p.env_file_name, p.proxy_mode, p.build_timeout_secs as i64,
                p.status, p.last_deployed_at, p.created_at, p.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn replace_project_services(&self, project_id: &str, services: &[ProjectServiceConfig]) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute("DELETE FROM project_services WHERE project_id = ?1", params![project_id])?;
        for (idx, s) in services.iter().enumerate() {
            conn.execute(
                "INSERT INTO project_services (
                    id, project_id, name, service_type, framework, runtime, root_dir,
                    install_command, build_command, start_command, output_dir, port,
                    health_path, deploy_method, route_path, status, sort_order
                 ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)",
                params![
                    s.id, project_id, s.name, s.service_type, s.framework, s.runtime, s.root_dir,
                    s.install_command, s.build_command, s.start_command, s.output_dir, s.port,
                    s.health_path, s.deploy_method, s.route_path, s.status, idx as i32
                ],
            )?;
        }
        Ok(())
    }

    pub fn update_project_status(&self, id: &str, status: &str, last_deployed: Option<&str>) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE projects SET status = ?1, last_deployed_at = COALESCE(?2, last_deployed_at), updated_at = ?3 WHERE id = ?4",
            params![status, last_deployed, Utc::now().to_rfc3339(), id],
        )?;
        Ok(())
    }

    fn load_project_services_conn(conn: &Connection, project_id: &str) -> AppResult<Vec<ProjectServiceConfig>> {
        let mut stmt = conn.prepare(
            "SELECT id, project_id, name, service_type, framework, runtime, root_dir,
                    install_command, build_command, start_command, output_dir, port,
                    health_path, deploy_method, route_path, status, sort_order
             FROM project_services WHERE project_id = ?1 ORDER BY sort_order ASC",
        )?;
        let rows = stmt.query_map(params![project_id], |r| {
            Ok(ProjectServiceConfig {
                id: r.get(0)?,
                project_id: r.get(1)?,
                name: r.get(2)?,
                service_type: r.get(3)?,
                framework: r.get(4)?,
                runtime: r.get(5)?,
                root_dir: r.get(6)?,
                install_command: r.get(7)?,
                build_command: r.get(8)?,
                start_command: r.get(9)?,
                output_dir: r.get(10)?,
                port: r.get::<_, u32>(11)? as u16,
                health_path: r.get(12)?,
                deploy_method: r.get(13)?,
                route_path: r.get(14)?,
                status: r.get(15)?,
                sort_order: r.get(16)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn list_projects(&self) -> AppResult<Vec<ProjectRecord>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, name, slug, description, source_type, source_path, git_url, git_branch, git_commit,
                    target_droplet_id, remote_base_dir, exclusions_json, compose_file, env_file_name, proxy_mode, build_timeout_secs,
                    status, last_deployed_at, created_at, updated_at
             FROM projects ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            let ex_str: String = r.get(11)?;
            let exclusions: Vec<String> = serde_json::from_str(&ex_str).unwrap_or_default();
            Ok(ProjectRecord {
                id: r.get(0)?,
                name: r.get(1)?,
                slug: r.get(2)?,
                description: r.get(3)?,
                source_type: r.get(4)?,
                source_path: r.get(5)?,
                git_url: r.get(6)?,
                git_branch: r.get(7)?,
                git_commit: r.get(8)?,
                target_droplet_id: r.get(9)?,
                remote_base_dir: r.get(10)?,
                exclusions,
                compose_file: r.get(12)?,
                env_file_name: r.get(13)?,
                proxy_mode: r.get(14)?,
                build_timeout_secs: r.get::<_, i64>(15)? as u64,
                status: r.get(16)?,
                last_deployed_at: r.get(17)?,
                created_at: r.get(18)?,
                updated_at: r.get(19)?,
                services: Vec::new(),
            })
        })?;
        let mut projects = rows.collect::<Result<Vec<_>, _>>()?;
        for p in &mut projects {
            p.services = Self::load_project_services_conn(&conn, &p.id)?;
        }
        Ok(projects)
    }

    pub fn get_project(&self, id: &str) -> AppResult<ProjectRecord> {
        self.list_projects()?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| CloudLabError::NotFound(format!("Project '{}' not found", id)))
    }

    pub fn delete_project(&self, id: &str) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute("DELETE FROM projects WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Internal decrypted list of project environment variables (used by Rust deploy engine).
    pub fn list_project_env_vars(&self, project_id: &str, environment: Option<&str>) -> AppResult<Vec<ProjectEnvVar>> {
        let conn = self.conn()?;
        let map_row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<ProjectEnvVar> {
            let raw_val: String = r.get(5)?;
            let is_secret = r.get::<_, i32>(8)? != 0;
            let value = if is_secret {
                crate::crypto::decrypt_secret(&raw_val).unwrap_or(raw_val)
            } else {
                raw_val
            };
            Ok(ProjectEnvVar {
                id: r.get(0)?,
                project_id: r.get(1)?,
                service_name: r.get(2)?,
                environment: r.get(3)?,
                key: r.get(4)?,
                value,
                description: r.get(6)?,
                required: r.get::<_, i32>(7)? != 0,
                is_secret,
            })
        };
        if let Some(env) = environment {
            let mut stmt = conn.prepare(
                "SELECT id, project_id, service_name, environment, key, value, description, required, is_secret
                 FROM project_env_vars WHERE project_id = ?1 AND environment = ?2 ORDER BY key ASC",
            )?;
            let rows = stmt.query_map(params![project_id, env], map_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, project_id, service_name, environment, key, value, description, required, is_secret
                 FROM project_env_vars WHERE project_id = ?1 ORDER BY environment ASC, key ASC",
            )?;
            let rows = stmt.query_map(params![project_id], map_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        }
    }

    /// Masked list of environment variables safe for sending to the WebView frontend
    /// (secret values are replaced with a masked sentinel `__CLOUDLAB_MASKED__:<preview>`).
    pub fn list_project_env_vars_masked(&self, project_id: &str, environment: Option<&str>) -> AppResult<Vec<ProjectEnvVar>> {
        let vars = self.list_project_env_vars(project_id, environment)?;
        Ok(vars
            .into_iter()
            .map(|mut v| {
                if v.is_secret && !v.value.is_empty() {
                    v.value = format!("__CLOUDLAB_MASKED__:{}", crate::crypto::mask_secret_preview(&v.value));
                }
                v
            })
            .collect())
    }

    /// Deliberate single-secret reveal for explicit user click in UI.
    pub fn reveal_project_env_var(&self, env_var_id: &str) -> AppResult<String> {
        let conn = self.conn()?;
        let (raw_val, is_secret): (String, i32) = conn
            .query_row(
                "SELECT value, is_secret FROM project_env_vars WHERE id = ?1",
                params![env_var_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| CloudLabError::NotFound("Environment variable not found".into()))?;
        if is_secret != 0 {
            crate::crypto::decrypt_secret(&raw_val)
        } else {
            Ok(raw_val)
        }
    }

    pub fn replace_project_env_vars(
        &self,
        project_id: &str,
        environment: &str,
        vars: &[ProjectEnvVar],
    ) -> AppResult<()> {
        // Preserve existing encrypted values when the UI saves unchanged masked sentinel entries
        let existing_plain: std::collections::HashMap<String, String> = self
            .list_project_env_vars(project_id, Some(environment))
            .unwrap_or_default()
            .into_iter()
            .map(|e| (e.key.clone(), e.value))
            .collect();

        let conn = self.conn()?;
        conn.execute(
            "DELETE FROM project_env_vars WHERE project_id = ?1 AND environment = ?2",
            params![project_id, environment],
        )?;
        for v in vars {
            let id = if v.id.is_empty() {
                Uuid::new_v4().to_string()
            } else {
                v.id.clone()
            };
            let plain_value = if v.value.starts_with("__CLOUDLAB_MASKED__:") {
                existing_plain.get(&v.key).cloned().unwrap_or_default()
            } else {
                v.value.clone()
            };
            let stored_value = if v.is_secret && !plain_value.is_empty() {
                crate::crypto::encrypt_secret(&plain_value)?
            } else {
                plain_value
            };
            conn.execute(
                "INSERT INTO project_env_vars (id, project_id, service_name, environment, key, value, description, required, is_secret)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![
                    id, project_id, v.service_name, environment, v.key, stored_value, v.description,
                    if v.required { 1 } else { 0 },
                    if v.is_secret { 1 } else { 0 }
                ],
            )?;
        }
        Ok(())
    }

    /// Upsert/override specific env keys for a project without wiping unrelated keys.
    pub fn upsert_project_env_var(
        &self,
        project_id: &str,
        environment: &str,
        key: &str,
        value: &str,
        is_secret: bool,
    ) -> AppResult<()> {
        let stored_value = if is_secret && !value.is_empty() {
            crate::crypto::encrypt_secret(value)?
        } else {
            value.to_string()
        };
        let conn = self.conn()?;
        let existing_id: Option<String> = conn
            .query_row(
                "SELECT id FROM project_env_vars WHERE project_id = ?1 AND environment = ?2 AND key = ?3",
                params![project_id, environment, key],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = existing_id {
            conn.execute(
                "UPDATE project_env_vars SET value = ?1, is_secret = ?2 WHERE id = ?3",
                params![stored_value, if is_secret { 1 } else { 0 }, id],
            )?;
        } else {
            conn.execute(
                "INSERT INTO project_env_vars (id, project_id, service_name, environment, key, value, description, required, is_secret)
                 VALUES (?1,?2,NULL,?3,?4,?5,'',1,?6)",
                params![
                    Uuid::new_v4().to_string(),
                    project_id,
                    environment,
                    key,
                    stored_value,
                    if is_secret { 1 } else { 0 }
                ],
            )?;
        }
        Ok(())
    }

    pub fn upsert_project_deployment(&self, dep: &ProjectDeploymentRecord) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO project_deployments (id, project_id, droplet_id, environment, status, stage, commit_ref, diagnosis, error_message, started_at, finished_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
             ON CONFLICT(id) DO UPDATE SET
               status = excluded.status,
               stage = excluded.stage,
               diagnosis = excluded.diagnosis,
               error_message = excluded.error_message,
               finished_at = excluded.finished_at",
            params![
                dep.id, dep.project_id, dep.droplet_id, dep.environment, dep.status, dep.stage,
                dep.commit_ref, dep.diagnosis, dep.error_message, dep.started_at, dep.finished_at
            ],
        )?;
        Ok(())
    }

    pub fn list_project_deployments(&self, project_id: Option<&str>) -> AppResult<Vec<ProjectDeploymentRecord>> {
        let conn = self.conn()?;
        let map_row = |r: &rusqlite::Row<'_>| {
            Ok(ProjectDeploymentRecord {
                id: r.get(0)?,
                project_id: r.get(1)?,
                droplet_id: r.get(2)?,
                environment: r.get(3)?,
                status: r.get(4)?,
                stage: r.get(5)?,
                commit_ref: r.get(6)?,
                diagnosis: r.get(7)?,
                error_message: r.get(8)?,
                started_at: r.get(9)?,
                finished_at: r.get(10)?,
            })
        };
        if let Some(pid) = project_id {
            let mut stmt = conn.prepare(
                "SELECT id, project_id, droplet_id, environment, status, stage, commit_ref, diagnosis, error_message, started_at, finished_at
                 FROM project_deployments WHERE project_id = ?1 ORDER BY started_at DESC LIMIT 50",
            )?;
            let rows = stmt.query_map(params![pid], map_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, project_id, droplet_id, environment, status, stage, commit_ref, diagnosis, error_message, started_at, finished_at
                 FROM project_deployments ORDER BY started_at DESC LIMIT 80",
            )?;
            let rows = stmt.query_map([], map_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        }
    }

    // ==================== v0.2 Domains & Cloudflare Tunnels ====================

    pub fn upsert_domain(&self, d: &DomainRecord) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO domains (id, domain, provider, access_mode, project_id, droplet_id, zone_id, tunnel_id, target_port, ssl_status, dns_status, routes_json, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
             ON CONFLICT(id) DO UPDATE SET
               provider = excluded.provider,
               access_mode = excluded.access_mode,
               project_id = excluded.project_id,
               droplet_id = excluded.droplet_id,
               zone_id = excluded.zone_id,
               tunnel_id = excluded.tunnel_id,
               target_port = excluded.target_port,
               ssl_status = excluded.ssl_status,
               dns_status = excluded.dns_status,
               routes_json = excluded.routes_json",
            params![
                d.id, d.domain, d.provider, d.access_mode, d.project_id, d.droplet_id,
                d.zone_id, d.tunnel_id, d.target_port, d.ssl_status, d.dns_status,
                d.routes_json, d.created_at
            ],
        )?;
        Ok(())
    }

    pub fn list_domains(&self) -> AppResult<Vec<DomainRecord>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, domain, provider, access_mode, project_id, droplet_id, zone_id, tunnel_id, target_port, ssl_status, dns_status, routes_json, created_at
             FROM domains ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(DomainRecord {
                id: r.get(0)?,
                domain: r.get(1)?,
                provider: r.get(2)?,
                access_mode: r.get(3)?,
                project_id: r.get(4)?,
                droplet_id: r.get(5)?,
                zone_id: r.get(6)?,
                tunnel_id: r.get(7)?,
                target_port: r.get::<_, u32>(8)? as u16,
                ssl_status: r.get(9)?,
                dns_status: r.get(10)?,
                routes_json: r.get(11)?,
                created_at: r.get(12)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn delete_domain(&self, id: &str) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute("DELETE FROM domains WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn upsert_cloudflare_tunnel(&self, t: &CloudflareTunnelRecord) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO cloudflare_tunnels (id, droplet_id, account_id, tunnel_id, tunnel_name, status, hostnames_json, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(id) DO UPDATE SET
               status = excluded.status,
               hostnames_json = excluded.hostnames_json",
            params![
                t.id, t.droplet_id, t.account_id, t.tunnel_id, t.tunnel_name,
                t.status, t.hostnames_json, t.created_at
            ],
        )?;
        Ok(())
    }

    pub fn list_cloudflare_tunnels(&self) -> AppResult<Vec<CloudflareTunnelRecord>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, droplet_id, account_id, tunnel_id, tunnel_name, status, hostnames_json, created_at
             FROM cloudflare_tunnels ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(CloudflareTunnelRecord {
                id: r.get(0)?,
                droplet_id: r.get(1)?,
                account_id: r.get(2)?,
                tunnel_id: r.get(3)?,
                tunnel_name: r.get(4)?,
                status: r.get(5)?,
                hostnames_json: r.get(6)?,
                created_at: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn delete_cloudflare_tunnel(&self, id: &str) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute("DELETE FROM cloudflare_tunnels WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn update_cloudflare_tunnel_status(&self, id: &str, status: &str) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE cloudflare_tunnels SET status = ?1 WHERE id = ?2",
            params![status, id],
        )?;
        Ok(())
    }

    pub fn upsert_external_tunnel(&self, t: &ExternalTunnelRecord) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO external_tunnels
             (id, droplet_id, provider, name, custom_domain, public_url, cname_target, target_port, status, service_name, notes, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
             ON CONFLICT(id) DO UPDATE SET
               custom_domain = excluded.custom_domain,
               public_url = excluded.public_url,
               cname_target = excluded.cname_target,
               target_port = excluded.target_port,
               status = excluded.status,
               service_name = excluded.service_name,
               notes = excluded.notes",
            params![
                t.id,
                t.droplet_id,
                t.provider,
                t.name,
                t.custom_domain,
                t.public_url,
                t.cname_target,
                t.target_port,
                t.status,
                t.service_name,
                t.notes,
                t.created_at
            ],
        )?;
        Ok(())
    }

    pub fn list_external_tunnels(&self) -> AppResult<Vec<ExternalTunnelRecord>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, droplet_id, provider, name, custom_domain, public_url, cname_target, target_port, status, service_name, notes, created_at
             FROM external_tunnels ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(ExternalTunnelRecord {
                id: r.get(0)?,
                droplet_id: r.get(1)?,
                provider: r.get(2)?,
                name: r.get(3)?,
                custom_domain: r.get(4)?,
                public_url: r.get(5)?,
                cname_target: r.get(6)?,
                target_port: r.get(7)?,
                status: r.get(8)?,
                service_name: r.get(9)?,
                notes: r.get(10)?,
                created_at: r.get(11)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn update_external_tunnel_status(&self, id: &str, status: &str) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE external_tunnels SET status = ?1 WHERE id = ?2",
            params![status, id],
        )?;
        Ok(())
    }

    pub fn delete_external_tunnel(&self, id: &str) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute("DELETE FROM external_tunnels WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn delete_tunnels_and_domains_for_droplet(&self, droplet_id: &str) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute("DELETE FROM cloudflare_tunnels WHERE droplet_id = ?1", params![droplet_id])?;
        conn.execute("DELETE FROM external_tunnels WHERE droplet_id = ?1", params![droplet_id])?;
        conn.execute("DELETE FROM domains WHERE droplet_id = ?1", params![droplet_id])?;
        Ok(())
    }

    // ==================== v1.3 Persistent AI Threads & Messages ====================

    pub fn list_ai_threads(&self) -> AppResult<Vec<AiThreadRecord>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT t.id, t.title, t.provider, t.model,
                    (SELECT COUNT(*) FROM ai_messages m WHERE m.thread_id = t.id) AS msg_count,
                    t.created_at, t.updated_at
             FROM ai_threads t
             ORDER BY t.updated_at DESC
             LIMIT 50",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(AiThreadRecord {
                id: r.get(0)?,
                title: r.get(1)?,
                provider: r.get(2)?,
                model: r.get(3)?,
                message_count: r.get::<_, i64>(4)? as u32,
                created_at: r.get(5)?,
                updated_at: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn create_ai_thread(
        &self,
        title: &str,
        provider: &str,
        model: &str,
    ) -> AppResult<AiThreadRecord> {
        let now = Utc::now().to_rfc3339();
        let rec = AiThreadRecord {
            id: Uuid::new_v4().to_string(),
            title: title.trim().chars().take(80).collect::<String>(),
            provider: provider.to_string(),
            model: model.to_string(),
            message_count: 0,
            created_at: now.clone(),
            updated_at: now,
        };
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO ai_threads (id, title, provider, model, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![rec.id, rec.title, rec.provider, rec.model, rec.created_at, rec.updated_at],
        )?;
        Ok(rec)
    }

    pub fn touch_ai_thread(
        &self,
        thread_id: &str,
        title_if_default: Option<&str>,
        provider: &str,
        model: &str,
    ) -> AppResult<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn()?;
        if let Some(new_title) = title_if_default {
            let clean: String = new_title.trim().chars().take(72).collect();
            if !clean.is_empty() {
                conn.execute(
                    "UPDATE ai_threads
                     SET title = CASE WHEN title IN ('New conversation', 'CloudLab AI') THEN ?1 ELSE title END,
                         provider = ?2,
                         model = ?3,
                         updated_at = ?4
                     WHERE id = ?5",
                    params![clean, provider, model, now, thread_id],
                )?;
                return Ok(());
            }
        }
        conn.execute(
            "UPDATE ai_threads SET provider = ?1, model = ?2, updated_at = ?3 WHERE id = ?4",
            params![provider, model, now, thread_id],
        )?;
        Ok(())
    }

    pub fn delete_ai_thread(&self, thread_id: &str) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute("DELETE FROM ai_threads WHERE id = ?1", params![thread_id])?;
        Ok(())
    }

    pub fn list_ai_messages(&self, thread_id: &str) -> AppResult<Vec<AiMessageRecord>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, thread_id, role, content, tool_events_json, pending_actions_json,
                    vault_request_json, usage_json, created_at
             FROM ai_messages
             WHERE thread_id = ?1
             ORDER BY created_at ASC, rowid ASC",
        )?;
        let rows = stmt.query_map(params![thread_id], |r| {
            let tool_events_str: String = r.get(4)?;
            let pending_str: String = r.get(5)?;
            let vault_str: Option<String> = r.get(6)?;
            let usage_str: Option<String> = r.get(7)?;
            Ok(AiMessageRecord {
                id: r.get(0)?,
                thread_id: r.get(1)?,
                role: r.get(2)?,
                content: r.get(3)?,
                tool_events: serde_json::from_str::<Vec<AiToolTraceItem>>(&tool_events_str)
                    .unwrap_or_default(),
                pending_actions: serde_json::from_str::<Vec<AiPendingAction>>(&pending_str)
                    .unwrap_or_default(),
                vault_request: vault_str
                    .and_then(|s| serde_json::from_str::<AiVaultCredentialRequest>(&s).ok()),
                usage: usage_str.and_then(|s| serde_json::from_str::<AiTokenUsage>(&s).ok()),
                created_at: r.get(8)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn get_ai_message(&self, message_id: &str) -> AppResult<AiMessageRecord> {
        let conn = self.conn()?;
        conn.query_row(
            "SELECT id, thread_id, role, content, tool_events_json, pending_actions_json,
                    vault_request_json, usage_json, created_at
             FROM ai_messages WHERE id = ?1",
            params![message_id],
            |r| {
                let tool_events_str: String = r.get(4)?;
                let pending_str: String = r.get(5)?;
                let vault_str: Option<String> = r.get(6)?;
                let usage_str: Option<String> = r.get(7)?;
                Ok(AiMessageRecord {
                    id: r.get(0)?,
                    thread_id: r.get(1)?,
                    role: r.get(2)?,
                    content: r.get(3)?,
                    tool_events: serde_json::from_str(&tool_events_str).unwrap_or_default(),
                    pending_actions: serde_json::from_str(&pending_str).unwrap_or_default(),
                    vault_request: vault_str.and_then(|s| serde_json::from_str(&s).ok()),
                    usage: usage_str.and_then(|s| serde_json::from_str(&s).ok()),
                    created_at: r.get(8)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| CloudLabError::NotFound(format!("AI message '{}' not found", message_id)))
    }

    pub fn upsert_ai_message(&self, msg: &AiMessageRecord) -> AppResult<()> {
        let secrets = self.list_all_secret_values();
        let safe_content = crate::crypto::redact_secrets_and_patterns(&msg.content, &secrets);
        let tool_json = serde_json::to_string(&msg.tool_events).unwrap_or_else(|_| "[]".into());
        let pending_json =
            serde_json::to_string(&msg.pending_actions).unwrap_or_else(|_| "[]".into());
        let vault_json = msg
            .vault_request
            .as_ref()
            .and_then(|v| serde_json::to_string(v).ok());
        let usage_json = msg
            .usage
            .as_ref()
            .and_then(|u| serde_json::to_string(u).ok());
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO ai_messages
             (id, thread_id, role, content, tool_events_json, pending_actions_json, vault_request_json, usage_json, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(id) DO UPDATE SET
               content = excluded.content,
               tool_events_json = excluded.tool_events_json,
               pending_actions_json = excluded.pending_actions_json,
               vault_request_json = excluded.vault_request_json,
               usage_json = excluded.usage_json",
            params![
                msg.id,
                msg.thread_id,
                msg.role,
                safe_content,
                tool_json,
                pending_json,
                vault_json,
                usage_json,
                msg.created_at
            ],
        )?;
        Ok(())
    }

    // ==================== v1.4 Paired Mobile Companion Devices ====================

    pub fn list_paired_mobile_devices(&self) -> AppResult<Vec<PairedMobileDevice>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, name, platform, public_key_spki, scope, allow_ssh, allow_destructive,
                    last_ip, last_seen_at, created_at
             FROM paired_mobile_devices
             ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(PairedMobileDevice {
                id: r.get(0)?,
                name: r.get(1)?,
                platform: r.get(2)?,
                public_key_spki: r.get(3)?,
                scope: r.get(4)?,
                allow_ssh: r.get::<_, i32>(5)? != 0,
                allow_destructive: r.get::<_, i32>(6)? != 0,
                last_ip: r.get(7)?,
                last_seen_at: r.get(8)?,
                created_at: r.get(9)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn get_paired_mobile_device(&self, id: &str) -> AppResult<Option<PairedMobileDevice>> {
        let conn = self.conn()?;
        Ok(conn
            .query_row(
                "SELECT id, name, platform, public_key_spki, scope, allow_ssh, allow_destructive,
                        last_ip, last_seen_at, created_at
                 FROM paired_mobile_devices WHERE id = ?1",
                params![id],
                |r| {
                    Ok(PairedMobileDevice {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        platform: r.get(2)?,
                        public_key_spki: r.get(3)?,
                        scope: r.get(4)?,
                        allow_ssh: r.get::<_, i32>(5)? != 0,
                        allow_destructive: r.get::<_, i32>(6)? != 0,
                        last_ip: r.get(7)?,
                        last_seen_at: r.get(8)?,
                        created_at: r.get(9)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn upsert_paired_mobile_device(&self, dev: &PairedMobileDevice) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO paired_mobile_devices
             (id, name, platform, public_key_spki, scope, allow_ssh, allow_destructive, last_ip, last_seen_at, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               scope = excluded.scope,
               allow_ssh = excluded.allow_ssh,
               allow_destructive = excluded.allow_destructive,
               last_ip = COALESCE(excluded.last_ip, paired_mobile_devices.last_ip),
               last_seen_at = COALESCE(excluded.last_seen_at, paired_mobile_devices.last_seen_at)",
            params![
                dev.id,
                dev.name,
                dev.platform,
                dev.public_key_spki,
                dev.scope,
                if dev.allow_ssh { 1 } else { 0 },
                if dev.allow_destructive { 1 } else { 0 },
                dev.last_ip,
                dev.last_seen_at,
                dev.created_at
            ],
        )?;
        Ok(())
    }

    pub fn update_mobile_device_permissions(
        &self,
        id: &str,
        scope: &str,
        allow_ssh: bool,
        allow_destructive: bool,
    ) -> AppResult<PairedMobileDevice> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE paired_mobile_devices SET scope = ?1, allow_ssh = ?2, allow_destructive = ?3 WHERE id = ?4",
            params![scope, if allow_ssh { 1 } else { 0 }, if allow_destructive { 1 } else { 0 }, id],
        )?;
        drop(conn);
        self.get_paired_mobile_device(id)?
            .ok_or_else(|| CloudLabError::NotFound("Paired mobile device not found.".into()))
    }

    pub fn touch_mobile_device_seen(&self, id: &str, remote_ip: &str) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE paired_mobile_devices SET last_ip = ?1, last_seen_at = ?2 WHERE id = ?3",
            params![remote_ip, Utc::now().to_rfc3339(), id],
        )?;
        Ok(())
    }

    pub fn delete_paired_mobile_device(&self, id: &str) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute("DELETE FROM paired_mobile_devices WHERE id = ?1", params![id])?;
        Ok(())
    }
}
