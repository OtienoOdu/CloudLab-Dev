use crate::db::Database;
use crate::error::{AppResult, CloudLabError};
use crate::models::{CachedImageInfo, ImageDownloadProgress, OsImageDefinition};
use crate::vbox::VBoxEngine;
use chrono::Utc;
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use tauri::{AppHandle, Emitter};
use tokio::io::AsyncWriteExt;

/// Official Ubuntu Server LTS Cloud Images (architected to easily add Debian/Fedora/AlmaLinux later).
pub fn catalog() -> Vec<OsImageDefinition> {
    vec![
        OsImageDefinition {
            id: "ubuntu-24.04".into(),
            name: "Ubuntu Server 24.04 LTS (Noble Numbat)".into(),
            family: "ubuntu".into(),
            version: "24.04 LTS".into(),
            arch: "amd64".into(),
            download_url: "https://cloud-images.ubuntu.com/noble/current/noble-server-cloudimg-amd64.vmdk".into(),
            sha256sums_url: "https://cloud-images.ubuntu.com/noble/current/SHA256SUMS".into(),
            filename: "noble-server-cloudimg-amd64.vmdk".into(),
            approx_size_mb: 620,
            default_user: "ubuntu".into(),
            supported: true,
        },
        OsImageDefinition {
            id: "ubuntu-22.04".into(),
            name: "Ubuntu Server 22.04 LTS (Jammy Jellyfish)".into(),
            family: "ubuntu".into(),
            version: "22.04 LTS".into(),
            arch: "amd64".into(),
            download_url: "https://cloud-images.ubuntu.com/jammy/current/jammy-server-cloudimg-amd64.vmdk".into(),
            sha256sums_url: "https://cloud-images.ubuntu.com/jammy/current/SHA256SUMS".into(),
            filename: "jammy-server-cloudimg-amd64.vmdk".into(),
            approx_size_mb: 660,
            default_user: "ubuntu".into(),
            supported: true,
        },
    ]
}

pub fn find_image_def(id: &str) -> AppResult<OsImageDefinition> {
    catalog()
        .into_iter()
        .find(|d| d.id == id)
        .ok_or_else(|| CloudLabError::Validation(format!("Unsupported OS image '{}'", id)))
}

fn emit_progress(app: Option<&AppHandle>, progress: ImageDownloadProgress) {
    if let Some(a) = app {
        let _ = a.emit("image-download-progress", progress);
    } else {
        tracing::info!(image = %progress.image_id, pct = progress.percent, "{}", progress.message);
    }
}

/// Ensure the requested Ubuntu Cloud Image is downloaded, verified against official Canonical SHA256SUMS,
/// converted into a reusable VirtualBox base VDI, and persisted in the local cache.
pub async fn ensure_cached_base_vdi(
    app: Option<&AppHandle>,
    db: &Database,
    vbox: &VBoxEngine,
    cache_dir: &PathBuf,
    image_id: &str,
) -> AppResult<CachedImageInfo> {
    if let Some(existing) = db.get_cached_image(image_id)? {
        if PathBuf::from(&existing.local_vdi_path).exists() {
            return Ok(existing);
        }
    }

    let def = find_image_def(image_id)?;
    std::fs::create_dir_all(cache_dir)?;

    let client = reqwest::Client::builder()
        .user_agent("CloudLab/0.1.0")
        .build()?;

    emit_progress(
        app,
        ImageDownloadProgress {
            image_id: def.id.clone(),
            stage: "fetching_checksum".into(),
            downloaded_bytes: 0,
            total_bytes: 0,
            percent: 0.0,
            message: format!("Fetching official SHA256SUMS for {}...", def.name),
        },
    );

    let sums_text = client
        .get(&def.sha256sums_url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;

    let expected_sha = sums_text
        .lines()
        .find_map(|line| {
            let mut parts = line.split_whitespace();
            let hash = parts.next()?;
            let fname = parts.next()?.trim_start_matches('*');
            if fname == def.filename {
                Some(hash.to_lowercase())
            } else {
                None
            }
        })
        .ok_or_else(|| {
            CloudLabError::Provisioning(format!(
                "Could not find checksum for {} in official Ubuntu SHA256SUMS.",
                def.filename
            ))
        })?;

    let temp_vmdk = cache_dir.join(format!("{}.part", def.filename));
    let final_vmdk = cache_dir.join(&def.filename);
    let base_vdi = cache_dir.join(format!("{}-base.vdi", def.id));

    // Download streaming while computing SHA-256 on the fly
    let resp = client
        .get(&def.download_url)
        .send()
        .await?
        .error_for_status()?;
    let total_bytes = resp
        .content_length()
        .unwrap_or(def.approx_size_mb * 1024 * 1024);

    let mut file = tokio::fs::File::create(&temp_vmdk).await?;
    let mut hasher = Sha256::new();
    let mut stream = resp.bytes_stream();
    let mut downloaded: u64 = 0;
    let mut last_emitted_pct: i32 = -1;

    while let Some(chunk) = stream.next().await {
        let bytes = chunk?;
        file.write_all(&bytes).await?;
        hasher.update(&bytes);
        downloaded += bytes.len() as u64;

        let pct = if total_bytes > 0 {
            ((downloaded as f64 / total_bytes as f64) * 100.0).min(100.0)
        } else {
            0.0
        };
        let rounded = pct as i32;
        if rounded != last_emitted_pct {
            last_emitted_pct = rounded;
            emit_progress(
                app,
                ImageDownloadProgress {
                    image_id: def.id.clone(),
                    stage: "downloading".into(),
                    downloaded_bytes: downloaded,
                    total_bytes,
                    percent: pct,
                    message: format!(
                        "Downloading {} ({:.1} / {:.1} MB)...",
                        def.version,
                        downloaded as f64 / (1024.0 * 1024.0),
                        total_bytes as f64 / (1024.0 * 1024.0)
                    ),
                },
            );
        }
    }
    file.flush().await?;
    drop(file);

    emit_progress(
        app,
        ImageDownloadProgress {
            image_id: def.id.clone(),
            stage: "verifying".into(),
            downloaded_bytes: downloaded,
            total_bytes,
            percent: 100.0,
            message: "Verifying official SHA-256 checksum...".into(),
        },
    );

    let actual_sha = hex::encode(hasher.finalize());
    if actual_sha != expected_sha {
        let _ = std::fs::remove_file(&temp_vmdk);
        return Err(CloudLabError::Provisioning(format!(
            "SHA-256 integrity mismatch for {}. Expected {}, got {}. Download discarded.",
            def.filename, expected_sha, actual_sha
        )));
    }

    if final_vmdk.exists() {
        let _ = std::fs::remove_file(&final_vmdk);
    }
    std::fs::rename(&temp_vmdk, &final_vmdk)?;

    emit_progress(
        app,
        ImageDownloadProgress {
            image_id: def.id.clone(),
            stage: "converting".into(),
            downloaded_bytes: downloaded,
            total_bytes,
            percent: 100.0,
            message: "Preparing reusable VirtualBox base disk (VDI)...".into(),
        },
    );

    if base_vdi.exists() {
        let _ = std::fs::remove_file(&base_vdi);
    }
    vbox.convert_or_clone_to_vdi(&final_vmdk, &base_vdi).await?;
    // Remove intermediate vmdk to save disk space once base VDI is created.
    let _ = std::fs::remove_file(&final_vmdk);

    let size_bytes = std::fs::metadata(&base_vdi)?.len();
    let info = CachedImageInfo {
        id: def.id.clone(),
        name: def.name.clone(),
        version: def.version.clone(),
        local_vdi_path: base_vdi.to_string_lossy().to_string(),
        size_bytes,
        sha256: actual_sha,
        downloaded_at: Utc::now().to_rfc3339(),
        verified: true,
    };

    db.upsert_cached_image(&info)?;

    emit_progress(
        app,
        ImageDownloadProgress {
            image_id: def.id.clone(),
            stage: "ready".into(),
            downloaded_bytes: size_bytes,
            total_bytes: size_bytes,
            percent: 100.0,
            message: format!("{} verified and cached locally.", def.name),
        },
    );

    Ok(info)
}
