use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use semver::Version;
use tauri::{AppHandle, Emitter};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::db::Database;
use crate::error::{AppResult, CloudLabError};
use crate::models::{DropletStatus, OtaUpdateState};

const RELEASES_PAGE_URL: &str = "https://github.com/OtienoOdu/CloudLab/releases";
const GITHUB_LATEST_API: &str = "https://api.github.com/repos/OtienoOdu/CloudLab/releases/latest";

struct PendingOtaPackage {
    update: Update,
    downloaded_bytes: Option<Vec<u8>>,
}

#[derive(Clone)]
pub struct OtaUpdaterManager {
    state: Arc<Mutex<OtaUpdateState>>,
    pending: Arc<tokio::sync::Mutex<Option<PendingOtaPackage>>>,
    downloading: Arc<tokio::sync::Mutex<bool>>,
}

impl OtaUpdaterManager {
    pub fn new(auto_download: bool) -> Self {
        let current = env!("CARGO_PKG_VERSION").to_string();
        Self {
            state: Arc::new(Mutex::new(OtaUpdateState {
                status: "idle".into(),
                current_version: current,
                latest_version: None,
                pub_date: None,
                release_url: RELEASES_PAGE_URL.into(),
                changelog: String::new(),
                downloaded_bytes: 0,
                total_bytes: None,
                percent: 0.0,
                ota_signed: false,
                auto_download,
                last_checked_at: None,
                error: None,
                active_tasks_warning: None,
            })),
            pending: Arc::new(tokio::sync::Mutex::new(None)),
            downloading: Arc::new(tokio::sync::Mutex::new(false)),
        }
    }

    pub fn get_state(&self, db: &Database) -> OtaUpdateState {
        let mut st = self.state.lock().unwrap().clone();
        st.active_tasks_warning = detect_active_tasks_warning(db);
        if let Ok(settings) = db.get_settings() {
            st.auto_download = settings.auto_download_updates;
        }
        st
    }

    fn update_and_emit(&self, app: &AppHandle, db: &Database, mutate: impl FnOnce(&mut OtaUpdateState)) -> OtaUpdateState {
        let snapshot = {
            let mut guard = self.state.lock().unwrap();
            mutate(&mut guard);
            guard.active_tasks_warning = detect_active_tasks_warning(db);
            guard.clone()
        };
        let _ = app.emit("ota-update-state", &snapshot);
        snapshot
    }

    /// Check `OtienoOdu/CloudLab` for signed OTA updates (`latest.json` via `tauri-plugin-updater`),
    /// with automatic SemVer + Changelog fallback to GitHub Releases API when `latest.json` is not present.
    /// If `auto_download_if_enabled` is true and a newer Ed25519-signed release exists, begins streaming
    /// the verified installer automatically in the background.
    pub async fn check_for_updates(
        &self,
        app: &AppHandle,
        db: &Database,
        is_background: bool,
    ) -> AppResult<OtaUpdateState> {
        let settings = db.get_settings().ok();
        let auto_download = settings.as_ref().map(|s| s.auto_download_updates).unwrap_or(true);
        let skipped_ver = settings
            .as_ref()
            .map(|s| s.skipped_update_version.clone())
            .unwrap_or_default();

        // If already downloaded & ready, just refresh warning and return
        {
            let cur = self.state.lock().unwrap();
            if cur.status == "downloading" || cur.status == "ready" {
                let mut snap = cur.clone();
                snap.active_tasks_warning = detect_active_tasks_warning(db);
                return Ok(snap);
            }
        }

        self.update_and_emit(app, db, |s| {
            s.status = "checking".into();
            s.error = None;
            s.auto_download = auto_download;
        });

        let now_iso = Utc::now().to_rfc3339();
        let current_ver_str = env!("CARGO_PKG_VERSION").to_string();

        // 1. Primary path: official Tauri Ed25519-signed updater (`releases/latest/download/latest.json`)
        let tauri_check = match app.updater() {
            Ok(updater) => updater.check().await,
            Err(e) => Err(e),
        };

        match tauri_check {
            Ok(Some(update)) => {
                let latest_ver = update.version.clone();
                if is_background && !skipped_ver.is_empty() && skipped_ver == latest_ver {
                    return Ok(self.update_and_emit(app, db, |s| {
                        s.status = "up_to_date".into();
                        s.latest_version = Some(latest_ver);
                        s.last_checked_at = Some(now_iso);
                    }));
                }

                let pub_date = update.date.map(|d| d.to_string());
                let release_url = format!(
                    "https://github.com/OtienoOdu/CloudLab/releases/tag/v{}",
                    latest_ver.trim_start_matches('v')
                );
                let mut changelog = update.body.clone().unwrap_or_default();
                if changelog.trim().is_empty() {
                    if let Ok(gh) = fetch_github_release_metadata(&current_ver_str).await {
                        if !gh.changelog.trim().is_empty() {
                            changelog = gh.changelog;
                        }
                    }
                }

                {
                    let mut p = self.pending.lock().await;
                    *p = Some(PendingOtaPackage {
                        update,
                        downloaded_bytes: None,
                    });
                }

                let snap = self.update_and_emit(app, db, |s| {
                    s.status = "available".into();
                    s.latest_version = Some(latest_ver.clone());
                    s.pub_date = pub_date;
                    s.release_url = release_url;
                    s.changelog = changelog;
                    s.ota_signed = true;
                    s.auto_download = auto_download;
                    s.downloaded_bytes = 0;
                    s.total_bytes = None;
                    s.percent = 0.0;
                    s.last_checked_at = Some(now_iso);
                    s.error = None;
                });

                // Automatically download signed update in the background when enabled
                if auto_download {
                    let mgr = self.clone();
                    let app_c = app.clone();
                    let db_c = db.clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = mgr.download_pending_update(&app_c, &db_c).await;
                    });
                }

                return Ok(snap);
            }
            Ok(None) => {
                // Signed manifest exists and reports we are already on the latest version.
                // Also pull current release changelog so users can read release notes in Settings.
                let notes = fetch_github_release_metadata(&current_ver_str)
                    .await
                    .map(|m| m.changelog)
                    .unwrap_or_default();
                return Ok(self.update_and_emit(app, db, |s| {
                    s.status = "up_to_date".into();
                    s.latest_version = Some(current_ver_str);
                    s.changelog = notes;
                    s.ota_signed = true;
                    s.last_checked_at = Some(now_iso);
                    s.error = None;
                }));
            }
            Err(updater_err) => {
                // 2. Fallback: GitHub Releases API (handles manual releases without `latest.json` yet,
                //    or offline errors). NEVER auto-installs unsigned binaries!
                tracing::info!("Signed latest.json unavailable ({}), checking GitHub Releases metadata", updater_err);
                match fetch_github_release_metadata(&current_ver_str).await {
                    Ok(meta) => {
                        if meta.is_newer {
                            if is_background && !skipped_ver.is_empty() && skipped_ver == meta.latest_version {
                                return Ok(self.update_and_emit(app, db, |s| {
                                    s.status = "up_to_date".into();
                                    s.latest_version = Some(meta.latest_version);
                                    s.last_checked_at = Some(now_iso);
                                }));
                            }
                            return Ok(self.update_and_emit(app, db, |s| {
                                s.status = "available".into();
                                s.latest_version = Some(meta.latest_version);
                                s.pub_date = meta.pub_date;
                                s.release_url = meta.release_url;
                                s.changelog = meta.changelog;
                                s.ota_signed = false;
                                s.last_checked_at = Some(now_iso);
                                s.error = None;
                            }));
                        } else {
                            return Ok(self.update_and_emit(app, db, |s| {
                                s.status = "up_to_date".into();
                                s.latest_version = Some(meta.latest_version);
                                s.pub_date = meta.pub_date;
                                s.release_url = meta.release_url;
                                s.changelog = meta.changelog;
                                s.ota_signed = false;
                                s.last_checked_at = Some(now_iso);
                                s.error = None;
                            }));
                        }
                    }
                    Err(api_err) => {
                        let msg = if is_background {
                            // Keep quiet on background offline boot
                            return Ok(self.update_and_emit(app, db, |s| {
                                s.status = "idle".into();
                                s.last_checked_at = Some(now_iso);
                            }));
                        } else {
                            format!("Could not reach GitHub Releases: {}", api_err)
                        };
                        return Ok(self.update_and_emit(app, db, |s| {
                            s.status = "error".into();
                            s.error = Some(msg);
                            s.last_checked_at = Some(now_iso);
                        }));
                    }
                }
            }
        }
    }

    /// Stream and cryptographically verify (Ed25519) the pending signed OTA installer.
    pub async fn download_pending_update(
        &self,
        app: &AppHandle,
        db: &Database,
    ) -> AppResult<OtaUpdateState> {
        {
            let mut busy = self.downloading.lock().await;
            if *busy {
                return Ok(self.get_state(db));
            }
            *busy = true;
        }

        let result = self.download_pending_inner(app, db).await;

        {
            let mut busy = self.downloading.lock().await;
            *busy = false;
        }
        result
    }

    async fn download_pending_inner(
        &self,
        app: &AppHandle,
        db: &Database,
    ) -> AppResult<OtaUpdateState> {
        let update_obj = {
            let mut guard = self.pending.lock().await;
            match guard.as_ref() {
                Some(pkg) if pkg.downloaded_bytes.is_some() => {
                    return Ok(self.get_state(db));
                }
                Some(_) => guard.take().unwrap().update,
                None => {
                    return Err(CloudLabError::Validation(
                        "No signed OTA update is pending. Click Check for Updates first, or download directly from GitHub Releases if this release was uploaded without latest.json.".into(),
                    ));
                }
            }
        };

        self.update_and_emit(app, db, |s| {
            s.status = "downloading".into();
            s.downloaded_bytes = 0;
            s.percent = 0.0;
            s.error = None;
        });

        let downloaded_acc = Arc::new(Mutex::new(0u64));
        let last_emit = Arc::new(Mutex::new(Instant::now() - Duration::from_secs(1)));
        let mgr_for_cb = self.clone();
        let app_for_cb = app.clone();
        let db_for_cb = db.clone();
        let acc_cb = downloaded_acc.clone();
        let emit_cb = last_emit.clone();

        let ver = update_obj.version.clone();
        let bytes_res = update_obj
            .download(
                move |chunk_len, content_len| {
                    let mut total_dl = acc_cb.lock().unwrap();
                    *total_dl += chunk_len as u64;
                    let dl_now = *total_dl;
                    drop(total_dl);

                    let mut last = emit_cb.lock().unwrap();
                    if last.elapsed() >= Duration::from_millis(180)
                        || content_len.map(|t| dl_now >= t).unwrap_or(false)
                    {
                        *last = Instant::now();
                        drop(last);
                        let pct = content_len
                            .filter(|&t| t > 0)
                            .map(|t| ((dl_now as f64 / t as f64) * 100.0).min(100.0))
                            .unwrap_or(0.0);
                        mgr_for_cb.update_and_emit(&app_for_cb, &db_for_cb, |s| {
                            s.status = "downloading".into();
                            s.downloaded_bytes = dl_now;
                            s.total_bytes = content_len;
                            s.percent = pct;
                        });
                    }
                },
                || {},
            )
            .await;

        match bytes_res {
            Ok(bytes) => {
                let len = bytes.len() as u64;
                {
                    let mut guard = self.pending.lock().await;
                    *guard = Some(PendingOtaPackage {
                        update: update_obj,
                        downloaded_bytes: Some(bytes),
                    });
                }
                let _ = db.log_activity(
                    None,
                    None,
                    "ota_update_downloaded",
                    "info",
                    &format!("Downloaded & Ed25519-verified CloudLab v{} ({:.1} MB)", ver, len as f64 / 1_048_576.0),
                    None,
                );
                Ok(self.update_and_emit(app, db, |s| {
                    s.status = "ready".into();
                    s.downloaded_bytes = len;
                    s.total_bytes = Some(len);
                    s.percent = 100.0;
                    s.ota_signed = true;
                    s.error = None;
                }))
            }
            Err(e) => {
                {
                    let mut guard = self.pending.lock().await;
                    *guard = Some(PendingOtaPackage {
                        update: update_obj,
                        downloaded_bytes: None,
                    });
                }
                let err_msg = format!("OTA download or Ed25519 signature verification failed: {}", e);
                let snap = self.update_and_emit(app, db, |s| {
                    s.status = "error".into();
                    s.error = Some(err_msg.clone());
                });
                Err(CloudLabError::External(snap.error.unwrap_or(err_msg)))
            }
        }
    }

    /// Install the verified downloaded OTA package via passive NSIS (`/P /UPDATE /R`) and restart CloudLab.
    pub async fn install_and_restart(
        &self,
        app: &AppHandle,
        db: &Database,
        force: bool,
    ) -> AppResult<()> {
        if !force {
            if let Some(warn) = detect_active_tasks_warning(db) {
                return Err(CloudLabError::Validation(format!(
                    "{} Pass force=true or wait for active provisioning/builds to finish before restarting.",
                    warn
                )));
            }
        }

        // Download first if user clicked Install while still in `available` state
        let needs_download = {
            let guard = self.pending.lock().await;
            guard.as_ref().map(|p| p.downloaded_bytes.is_none()).unwrap_or(true)
        };
        if needs_download {
            self.download_pending_update(app, db).await?;
        }

        let (update, bytes) = {
            let mut guard = self.pending.lock().await;
            let pkg = guard.take().ok_or_else(|| {
                CloudLabError::Validation("No verified OTA package ready to install.".into())
            })?;
            let bytes = pkg.downloaded_bytes.ok_or_else(|| {
                CloudLabError::Validation("OTA package has not finished downloading.".into())
            })?;
            (pkg.update, bytes)
        };

        self.update_and_emit(app, db, |s| {
            s.status = "installing".into();
        });

        let _ = db.log_activity(
            None,
            None,
            "ota_update_installing",
            "info",
            &format!("Installing CloudLab v{} and restarting desktop app (running VMs & tunnels remain online)", update.version),
            None,
        );

        update
            .install(bytes)
            .map_err(|e| CloudLabError::External(format!("Failed to launch OTA installer: {}", e)))?;

        app.restart();
    }

    pub fn skip_version(&self, app: &AppHandle, db: &Database, version: &str) -> AppResult<OtaUpdateState> {
        let mut settings = db.get_settings()?;
        settings.skipped_update_version = version.trim().to_string();
        db.save_settings(&settings)?;
        Ok(self.update_and_emit(app, db, |s| {
            s.status = "up_to_date".into();
        }))
    }
}

fn detect_active_tasks_warning(db: &Database) -> Option<String> {
    if let Ok(droplets) = db.list_droplets() {
        let busy_vms: Vec<String> = droplets
            .into_iter()
            .filter(|d| {
                matches!(
                    d.status,
                    DropletStatus::Creating
                        | DropletStatus::DownloadingImage
                        | DropletStatus::Provisioning
                        | DropletStatus::Booting
                        | DropletStatus::WaitingForSsh
                        | DropletStatus::InstallingDependencies
                        | DropletStatus::Destroying
                )
            })
            .map(|d| d.name)
            .collect();
        if !busy_vms.is_empty() {
            return Some(format!(
                "Droplet operation in progress ({}). Waiting until it completes is recommended.",
                busy_vms.join(", ")
            ));
        }
    }
    None
}

struct GithubReleaseMeta {
    latest_version: String,
    is_newer: bool,
    pub_date: Option<String>,
    release_url: String,
    changelog: String,
}

async fn fetch_github_release_metadata(current: &str) -> AppResult<GithubReleaseMeta> {
    let client = reqwest::Client::builder()
        .user_agent(format!("CloudLab/{}", current))
        .timeout(Duration::from_secs(12))
        .build()?;
    let resp = client.get(GITHUB_LATEST_API).send().await?;
    if !resp.status().is_success() {
        return Ok(GithubReleaseMeta {
            latest_version: current.to_string(),
            is_newer: false,
            pub_date: None,
            release_url: RELEASES_PAGE_URL.into(),
            changelog: String::new(),
        });
    }
    let body: serde_json::Value = resp.json().await?;
    let latest_version = body["tag_name"]
        .as_str()
        .unwrap_or(current)
        .trim_start_matches('v')
        .to_string();
    let release_url = body["html_url"]
        .as_str()
        .unwrap_or(RELEASES_PAGE_URL)
        .to_string();
    let pub_date = body["published_at"].as_str().map(str::to_string);
    let changelog = body["body"].as_str().unwrap_or("").to_string();

    let is_newer = match (
        Version::parse(current.trim_start_matches('v')),
        Version::parse(&latest_version),
    ) {
        (Ok(cur), Ok(lat)) => lat > cur,
        _ => !latest_version.is_empty() && latest_version != current,
    };

    Ok(GithubReleaseMeta {
        latest_version,
        is_newer,
        pub_date,
        release_url,
        changelog,
    })
}
