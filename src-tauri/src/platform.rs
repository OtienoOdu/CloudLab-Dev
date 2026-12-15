use std::path::{Path, PathBuf};

/// Platform-specific candidate paths for Oracle VirtualBox's VBoxManage binary.
/// Structured cleanly so Windows, macOS, and Linux are all supported from one codebase.
pub fn candidate_vbox_manage_paths() -> Vec<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let mut candidates = vec![
            PathBuf::from(r"C:\Program Files\Oracle\VirtualBox\VBoxManage.exe"),
            PathBuf::from(r"C:\Program Files (x86)\Oracle\VirtualBox\VBoxManage.exe"),
        ];
        if let Ok(program_files) = std::env::var("VBOX_MSI_INSTALL_PATH") {
            candidates.insert(0, PathBuf::from(program_files).join("VBoxManage.exe"));
        }
        if let Ok(program_files) = std::env::var("VBOX_INSTALL_PATH") {
            candidates.insert(0, PathBuf::from(program_files).join("VBoxManage.exe"));
        }
        candidates
    }

    #[cfg(target_os = "macos")]
    {
        vec![
            PathBuf::from("/usr/local/bin/VBoxManage"),
            PathBuf::from("/Applications/VirtualBox.app/Contents/MacOS/VBoxManage"),
        ]
    }

    #[cfg(target_os = "linux")]
    {
        vec![
            PathBuf::from("/usr/bin/VBoxManage"),
            PathBuf::from("/usr/local/bin/VBoxManage"),
        ]
    }
}

pub fn app_data_root() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("CloudLab")
}

pub fn default_vm_storage_dir() -> PathBuf {
    app_data_root().join("vms")
}

pub fn default_image_cache_dir() -> PathBuf {
    app_data_root().join("images")
}

pub fn default_keys_dir() -> PathBuf {
    app_data_root().join("keys")
}

pub fn default_db_path() -> PathBuf {
    app_data_root().join("cloudlab.db")
}

/// Restrict private SSH key file permissions on host filesystem.
pub fn restrict_private_key_permissions(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }

    #[cfg(target_os = "windows")]
    {
        restrict_windows_acl(path, false)?;
    }

    Ok(())
}

/// Harden permissions on CloudLab's local application data directory without stripping
/// required user/AppContainer ACEs (`%LOCALAPPDATA%` is already user-private on Windows).
pub fn restrict_app_data_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }

    #[cfg(target_os = "windows")]
    {
        restrict_windows_acl(dir, true)?;
    }

    Ok(())
}

#[cfg(target_os = "windows")]
fn restrict_windows_acl(path: &Path, is_dir: bool) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    if is_dir {
        // Remove broad Everyone (*S-1-1-0, language-independent SID) access if inherited on custom paths,
        // without stripping inheritance that could lock out domain/AppContainer tokens.
        let _ = std::process::Command::new("icacls")
            .args([
                path.to_string_lossy().as_ref(),
                "/remove:g",
                "*S-1-1-0",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        return Ok(());
    }

    if let Ok(username) = std::env::var("USERNAME") {
        let account = match std::env::var("USERDOMAIN") {
            Ok(dom) if !dom.trim().is_empty() => format!("{}\\{}", dom, username),
            _ => username,
        };
        let grant = format!("{}:(R,W)", account);
        let output = std::process::Command::new("icacls")
            .args([
                path.to_string_lossy().as_ref(),
                "/inheritance:r",
                "/grant:r",
                &grant,
                "/grant:r",
                "*S-1-5-18:(F)", // NT AUTHORITY\SYSTEM language-independent well-known SID
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()?;
        if !output.status.success() {
            tracing::warn!(
                path = %path.display(),
                stderr = %String::from_utf8_lossy(&output.stderr),
                "icacls returned non-zero status while restricting private key permissions"
            );
        }
    }
    Ok(())
}
