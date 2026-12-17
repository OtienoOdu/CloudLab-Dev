use crate::db::Database;
use crate::error::{AppResult, CloudLabError};
use crate::models::SshKeyRecord;
use crate::platform;
use crate::validation::{validate_safe_label, validate_ssh_public_key};
use russh_keys::key::KeyPair;
use russh_keys::PublicKeyBase64;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use uuid::Uuid;

/// Resolve a collision-free SSH key label against existing `ssh_keys.name` rows.
/// If `base_name` is already taken (e.g., from a previously deleted or failed Droplet),
/// appends a clean numeric suffix (`-2`, `-3`, ...) or short random hex tag.
pub fn ensure_unique_ssh_key_name(db: &Database, base_name: &str) -> String {
    let trimmed = base_name.trim();
    let existing: std::collections::HashSet<String> = db
        .list_ssh_keys()
        .unwrap_or_default()
        .into_iter()
        .map(|k| k.name.to_ascii_lowercase())
        .collect();

    if !existing.contains(&trimmed.to_ascii_lowercase()) {
        return trimmed.to_string();
    }
    for n in 2..=99 {
        let candidate = format!("{}-{}", trimmed, n);
        if !existing.contains(&candidate.to_ascii_lowercase()) {
            return candidate;
        }
    }
    format!("{}-{}", trimmed, &Uuid::new_v4().to_string()[..6])
}

/// Generate an Ed25519 SSH keypair purely in Rust.
/// Stores the private key securely on disk with restricted host permissions.
/// Never logs or returns the private key to the frontend.
pub fn generate_managed_ssh_key(db: &Database, name: &str) -> AppResult<SshKeyRecord> {
    let clean_name = validate_safe_label(name, "SSH key name")?;
    if db
        .list_ssh_keys()
        .unwrap_or_default()
        .iter()
        .any(|k| k.name.eq_ignore_ascii_case(&clean_name))
    {
        return Err(CloudLabError::Validation(format!(
            "An SSH key named '{}' already exists. Choose a different key name.",
            clean_name
        )));
    }
    let keypair = KeyPair::generate_ed25519()
        .ok_or_else(|| CloudLabError::Io("Failed to generate Ed25519 keypair".into()))?;

    let pub_key_obj = keypair.clone_public_key().map_err(|e| {
        CloudLabError::Io(format!("Failed to derive public key: {}", e))
    })?;
    let pub_b64 = pub_key_obj.public_key_base64();
    let public_key_line = format!("ssh-ed25519 {} cloudlab-{}", pub_b64, clean_name.replace(' ', "-"));
    let fingerprint = compute_fingerprint(&pub_b64);

    let key_id = Uuid::new_v4().to_string();
    let keys_dir = platform::default_keys_dir();
    std::fs::create_dir_all(&keys_dir)?;
    let priv_path = keys_dir.join(format!("{}.pem", key_id));

    let mut pem_bytes = Vec::new();
    russh_keys::encode_pkcs8_pem(&keypair, &mut pem_bytes)
        .map_err(|e| CloudLabError::Io(format!("Failed to encode private key: {}", e)))?;
    {
        let mut f = File::create(&priv_path)?;
        f.write_all(&pem_bytes)?;
        f.flush()?;
    }
    let _ = platform::restrict_private_key_permissions(&priv_path);

    let record = match db.insert_ssh_key(
        &key_id,
        &clean_name,
        &fingerprint,
        &public_key_line,
        Some(&priv_path.to_string_lossy()),
    ) {
        Ok(rec) => rec,
        Err(e) => {
            // Never leave orphaned private key files on disk if DB insert fails
            let _ = std::fs::remove_file(&priv_path);
            return Err(e);
        }
    };

    db.log_activity(
        None,
        None,
        "ssh_key_generated",
        "info",
        &format!("Generated Ed25519 SSH key '{}'", clean_name),
        Some(&format!("Fingerprint: {}", fingerprint)),
    )?;

    Ok(record)
}

pub fn import_public_ssh_key(db: &Database, name: &str, public_key: &str) -> AppResult<SshKeyRecord> {
    let clean_name = validate_safe_label(name, "SSH key name")?;
    if db
        .list_ssh_keys()
        .unwrap_or_default()
        .iter()
        .any(|k| k.name.eq_ignore_ascii_case(&clean_name))
    {
        return Err(CloudLabError::Validation(format!(
            "An SSH key named '{}' already exists. Choose a different key name.",
            clean_name
        )));
    }
    let valid_pub = validate_ssh_public_key(public_key)?;
    let key_id = Uuid::new_v4().to_string();
    let b64_part = valid_pub.split_whitespace().nth(1).unwrap_or("");
    let fingerprint = compute_fingerprint(b64_part);

    let record = db.insert_ssh_key(&key_id, &clean_name, &fingerprint, &valid_pub, None)?;
    db.log_activity(
        None,
        None,
        "ssh_key_imported",
        "info",
        &format!("Imported SSH public key '{}'", clean_name),
        Some(&format!("Fingerprint: {}", fingerprint)),
    )?;
    Ok(record)
}

pub fn load_private_key_for_droplet(db: &Database, key_id: &str) -> AppResult<KeyPair> {
    let (_, priv_path) = db.get_ssh_key_secrets(key_id)?;
    let path = priv_path.ok_or_else(|| {
        CloudLabError::Ssh(
            "This Droplet uses an imported public key without a CloudLab-managed private key."
                .into(),
        )
    })?;
    let pem = std::fs::read_to_string(PathBuf::from(&path))
        .map_err(|e| CloudLabError::Ssh(format!("Unable to read managed SSH private key: {}", e)))?;
    russh_keys::decode_secret_key(&pem, None)
        .map_err(|e| CloudLabError::Ssh(format!("Failed to decode managed SSH private key: {}", e)))
}

fn compute_fingerprint(b64_key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b64_key.as_bytes());
    let digest = hex::encode(hasher.finalize());
    format!("SHA256:{}", &digest[..32])
}
