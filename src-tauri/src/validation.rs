use crate::error::{AppResult, CloudLabError};
use crate::models::{AppSettings, HostSystemInfo, ResourceValidationResult};
use regex::Regex;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

fn hostname_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$").unwrap())
}

fn username_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-z_][a-z0-9_-]{0,31}$").unwrap())
}

fn safe_name_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-zA-Z0-9][a-zA-Z0-9._ -]{0,63}$").unwrap())
}

fn git_url_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(https?://[a-zA-Z0-9._:/@-]+|git@[a-zA-Z0-9._-]+:[a-zA-Z0-9._/-]+)$").unwrap()
    })
}

fn branch_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-zA-Z0-9._/-]{1,120}$").unwrap())
}

pub fn validate_hostname(name: &str) -> AppResult<String> {
    let trimmed = name.trim().to_lowercase();
    if trimmed.len() < 2 || trimmed.len() > 63 {
        return Err(CloudLabError::Validation(
            "Hostname must be between 2 and 63 characters.".into(),
        ));
    }
    if !hostname_regex().is_match(&trimmed) {
        return Err(CloudLabError::Validation(
            "Hostname may only contain lowercase letters, numbers, and hyphens, and cannot start or end with a hyphen.".into(),
        ));
    }
    const RESERVED: &[&str] = &["localhost", "cloudlab", "host", "gateway", "broadcast"];
    if RESERVED.contains(&trimmed.as_str()) {
        return Err(CloudLabError::Validation(format!(
            "Hostname '{}' is reserved.",
            trimmed
        )));
    }
    Ok(trimmed)
}

pub fn validate_username(user: &str) -> AppResult<String> {
    let trimmed = user.trim();
    if !username_regex().is_match(trimmed) {
        return Err(CloudLabError::Validation(
            "Username must start with a lowercase letter or underscore and contain only a-z, 0-9, _, or -.".into(),
        ));
    }
    const BLOCKED: &[&str] = &["root", "daemon", "bin", "sys", "nobody", "sshd"];
    if BLOCKED.contains(&trimmed) {
        return Err(CloudLabError::Validation(format!(
            "Username '{}' cannot be used as the initial cloud-init user.",
            trimmed
        )));
    }
    Ok(trimmed.to_string())
}

pub fn validate_vbox_identifier(vbox_name: &str) -> AppResult<()> {
    if !vbox_name.starts_with("cloudlab-") || vbox_name.len() > 96 {
        return Err(CloudLabError::Validation(
            "Refusing operation on non-CloudLab virtual machine identifier.".into(),
        ));
    }
    if !vbox_name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(CloudLabError::Validation(
            "Invalid characters in VM identifier.".into(),
        ));
    }
    Ok(())
}

pub fn validate_safe_label(label: &str, field: &str) -> AppResult<String> {
    let trimmed = label.trim();
    if !safe_name_regex().is_match(trimmed) {
        return Err(CloudLabError::Validation(format!(
            "{} must be 1–64 safe characters (letters, numbers, spaces, ., _, -).",
            field
        )));
    }
    Ok(trimmed.to_string())
}

pub fn validate_port(port: u16, allow_privileged: bool) -> AppResult<u16> {
    if port == 0 {
        return Err(CloudLabError::Validation("Port cannot be 0.".into()));
    }
    if !allow_privileged && port < 1024 {
        return Err(CloudLabError::Validation(format!(
            "Host port {} is privileged (< 1024). Choose a port between 1024 and 65535.",
            port
        )));
    }
    Ok(port)
}

pub fn validate_directory_path(raw: &str) -> AppResult<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CloudLabError::Validation("Path cannot be empty.".into()));
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err(CloudLabError::Validation("Path must be absolute.".into()));
    }
    for comp in path.components() {
        if matches!(comp, Component::ParentDir) {
            return Err(CloudLabError::Validation(
                "Path traversal ('..') is not allowed.".into(),
            ));
        }
    }
    Ok(path)
}

pub fn validate_vbox_binary_path(raw: &str) -> AppResult<PathBuf> {
    let path = validate_directory_path(raw)?;
    let filename = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if filename != "vboxmanage.exe" && filename != "vboxmanage" {
        return Err(CloudLabError::Validation(
            "VirtualBox binary path must point directly to VBoxManage or VBoxManage.exe.".into(),
        ));
    }
    Ok(path)
}

pub fn validate_git_url(url: &str) -> AppResult<String> {
    let trimmed = url.trim();
    if trimmed.contains("..") || trimmed.contains(';') || trimmed.contains('|') || trimmed.contains('$') || trimmed.contains('`') {
        return Err(CloudLabError::Validation(
            "Repository URL contains disallowed characters.".into(),
        ));
    }
    if !git_url_regex().is_match(trimmed) {
        return Err(CloudLabError::Validation(
            "Repository URL must be a valid https://, http://, or git@ URL.".into(),
        ));
    }
    Ok(trimmed.to_string())
}

pub fn validate_git_branch(branch: &str) -> AppResult<String> {
    let trimmed = branch.trim();
    if trimmed.is_empty() {
        return Ok("main".to_string());
    }
    if !branch_regex().is_match(trimmed) || trimmed.contains("..") {
        return Err(CloudLabError::Validation("Invalid Git branch name.".into()));
    }
    Ok(trimmed.to_string())
}

pub fn validate_ssh_public_key(key: &str) -> AppResult<String> {
    let trimmed = key.trim();
    let valid_prefix = trimmed.starts_with("ssh-ed25519 ")
        || trimmed.starts_with("ssh-rsa ")
        || trimmed.starts_with("ecdsa-sha2-nistp256 ");
    if !valid_prefix || trimmed.contains('\n') || trimmed.contains('\r') || trimmed.len() > 8192 {
        return Err(CloudLabError::Validation(
            "Invalid OpenSSH public key format. Expected a single-line ssh-ed25519, ssh-rsa, or ecdsa-sha2-nistp256 key.".into(),
        ));
    }
    Ok(trimmed.to_string())
}

pub fn validate_resource_allocation(
    host: &HostSystemInfo,
    settings: &AppSettings,
    existing_running_ram_mb: u64,
    existing_running_vcpus: u32,
    existing_active_vms: u32,
    req_vcpus: u32,
    req_ram_mb: u64,
    req_disk_gb: u64,
) -> ResourceValidationResult {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    if req_vcpus == 0 {
        errors.push("At least 1 vCPU is required.".into());
    }
    if req_ram_mb < 512 {
        errors.push("At least 512 MB of RAM is required for Ubuntu Server.".into());
    }
    if req_disk_gb < 10 {
        errors.push("At least 10 GB virtual disk is required for Ubuntu Server.".into());
    }

    if req_vcpus > settings.max_vm_cpus {
        errors.push(format!(
            "Requested {} vCPUs exceeds your configured per-VM limit of {} vCPUs.",
            req_vcpus, settings.max_vm_cpus
        ));
    }
    if req_ram_mb > settings.max_vm_ram_mb {
        errors.push(format!(
            "Requested {} MB RAM exceeds your configured per-VM limit of {} MB.",
            req_ram_mb, settings.max_vm_ram_mb
        ));
    }
    if req_disk_gb > settings.max_vm_disk_gb {
        errors.push(format!(
            "Requested {} GB disk exceeds your configured per-VM limit of {} GB.",
            req_disk_gb, settings.max_vm_disk_gb
        ));
    }
    if existing_active_vms >= settings.max_active_vms {
        warnings.push(format!(
            "You already have {} running VM(s), which reaches your recommended active VM limit ({}). Consider stopping an unused Droplet first.",
            existing_active_vms, settings.max_active_vms
        ));
    }

    let safe_host_ram_cap = (host.total_ram_mb as f64 * 0.75) as u64;
    if req_ram_mb >= host.total_ram_mb {
        errors.push(format!(
            "Cannot allocate {} MB RAM when host total RAM is {} MB.",
            req_ram_mb, host.total_ram_mb
        ));
    } else if req_ram_mb > safe_host_ram_cap {
        errors.push(format!(
            "Allocating {} MB exceeds 75% of host RAM ({} MB) and would make Windows unstable.",
            req_ram_mb, host.total_ram_mb
        ));
    }

    if req_vcpus >= host.logical_cpus && host.logical_cpus > 1 {
        errors.push(format!(
            "Allocating all {} host logical CPUs to a single VM can starve the host OS. Leave at least 1 CPU for the host.",
            host.logical_cpus
        ));
    }

    if req_disk_gb + 4 > host.available_disk_gb && host.available_disk_gb > 0 {
        warnings.push(format!(
            "Thin-provisioned virtual disk size ({} GB) exceeds currently free host disk space ({} GB). Disk grows dynamically but may run out of space under heavy writes.",
            req_disk_gb, host.available_disk_gb
        ));
    }

    let total_ram_after = existing_running_ram_mb + req_ram_mb;
    let total_vcpus_after = existing_running_vcpus + req_vcpus;
    let host_ram_percent_after = if host.total_ram_mb > 0 {
        (total_ram_after as f64 / host.total_ram_mb as f64) * 100.0
    } else {
        0.0
    };
    let host_cpu_percent_after = if host.logical_cpus > 0 {
        (total_vcpus_after as f64 / host.logical_cpus as f64) * 100.0
    } else {
        0.0
    };

    if host_ram_percent_after > 65.0 && errors.is_empty() {
        warnings.push(format!(
            "Total active VM RAM ({} MB) will use {:.0}% of host memory ({} MB). Running heavy host apps alongside VMs may cause swapping.",
            total_ram_after, host_ram_percent_after, host.total_ram_mb
        ));
    }
    if req_ram_mb > host.available_ram_mb && host.available_ram_mb > 0 && errors.is_empty() {
        warnings.push(format!(
            "Requested {} MB RAM exceeds currently free host memory ({} MB). Close heavy applications before booting.",
            req_ram_mb, host.available_ram_mb
        ));
    }
    if host_cpu_percent_after > 75.0 && errors.is_empty() {
        warnings.push(format!(
            "Total allocated vCPUs ({}) exceeds 75% of host logical CPUs ({}).",
            total_vcpus_after, host.logical_cpus
        ));
    }

    ResourceValidationResult {
        allowed: errors.is_empty(),
        errors,
        warnings,
        total_allocated_ram_mb: total_ram_after,
        total_allocated_vcpus: total_vcpus_after,
        host_ram_percent_after,
        host_cpu_percent_after,
    }
}

pub fn ensure_safe_child_path(base: &Path, child_name: &str) -> AppResult<PathBuf> {
    if child_name.contains('/') || child_name.contains('\\') || child_name.contains("..") {
        return Err(CloudLabError::Validation("Invalid child filename.".into()));
    }
    Ok(base.join(child_name))
}

pub fn validate_env_filename(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(".env".into());
    }
    if trimmed.len() > 64
        || trimmed.contains("..")
        || trimmed.starts_with('-')
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
    {
        return Err(CloudLabError::Validation(format!(
            "Invalid env file name '{}'. Only letters, digits, '.', '_' and '-' are allowed.",
            trimmed
        )));
    }
    Ok(trimmed.to_string())
}

pub fn validate_compose_filename(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim().replace('\\', "/");
    if trimmed.is_empty() {
        return Ok("docker-compose.yml".into());
    }
    if trimmed.len() > 128
        || trimmed.starts_with('/')
        || trimmed.starts_with('-')
        || trimmed.contains("..")
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
    {
        return Err(CloudLabError::Validation(format!(
            "Invalid Docker Compose file path '{}'.",
            trimmed
        )));
    }
    Ok(trimmed)
}

pub fn validate_relative_subdir(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim().replace('\\', "/");
    if trimmed.is_empty() || trimmed == "." {
        return Ok(".".into());
    }
    let clean = trimmed.trim_matches('/');
    if clean.is_empty() {
        return Ok(".".into());
    }
    if clean.len() > 160
        || clean.contains("..")
        || clean.starts_with('-')
        || !clean
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
    {
        return Err(CloudLabError::Validation(format!(
            "Invalid service root directory '{}'. Must be a safe relative subpath.",
            raw
        )));
    }
    Ok(clean.to_string())
}

pub fn validate_service_slug(raw: &str, field: &str) -> AppResult<String> {
    let trimmed = raw.trim().to_lowercase();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || trimmed.starts_with('-')
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        return Err(CloudLabError::Validation(format!(
            "Invalid {} '{}'. Only lowercase letters, numbers, '-' and '_' are allowed.",
            field, raw
        )));
    }
    Ok(trimmed)
}

pub fn validate_domain_name(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim().to_lowercase();
    if trimmed == "_" {
        return Ok("_".into());
    }
    if trimmed.len() < 3
        || trimmed.len() > 253
        || trimmed.starts_with('-')
        || trimmed.ends_with('-')
        || trimmed.contains("..")
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '*'))
    {
        return Err(CloudLabError::Validation(format!(
            "Invalid domain name '{}'.",
            raw
        )));
    }
    Ok(trimmed)
}

pub fn validate_nginx_location(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    let loc = if trimmed.is_empty() { "/" } else { trimmed };
    if !loc.starts_with('/')
        || loc.len() > 128
        || loc.contains("..")
        || !loc
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.' | '~' | '*'))
    {
        return Err(CloudLabError::Validation(format!(
            "Invalid Nginx route path '{}'. Must start with '/' and contain no shell or Nginx control characters.",
            raw
        )));
    }
    Ok(loc.to_string())
}

pub fn validate_nginx_proxy_target(target_type: &str, value: &str) -> AppResult<String> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed.contains('\n')
        || trimmed.contains('\r')
        || trimmed.contains(';')
        || trimmed.contains('{')
        || trimmed.contains('}')
        || trimmed.contains(' ')
    {
        return Err(CloudLabError::Validation(format!(
            "Invalid Nginx target value '{}'.",
            value
        )));
    }
    if target_type == "static" {
        if !trimmed.starts_with("/opt/cloudlab/projects/") || trimmed.contains("..") {
            return Err(CloudLabError::Validation(
                "Static Nginx root must reside under /opt/cloudlab/projects/.".into(),
            ));
        }
    } else if !trimmed.starts_with("http://127.0.0.1:")
        && !trimmed.starts_with("http://localhost:")
        && !trimmed.starts_with("https://127.0.0.1:")
    {
        return Err(CloudLabError::Validation(
            "Nginx proxy_pass target must point to a local 127.0.0.1 or localhost service.".into(),
        ));
    }
    Ok(trimmed.to_string())
}

pub fn validate_ufw_target(action: &str, target: &str) -> AppResult<String> {
    let trimmed = target.trim();
    if matches!(action, "enable" | "disable") {
        return Ok(String::new());
    }
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.len() > 48 {
        return Err(CloudLabError::Validation(
            "Invalid UFW target (cannot be empty or start with '-').".into(),
        ));
    }
    if action == "delete" {
        if !trimmed.chars().all(|c| c.is_ascii_digit()) {
            return Err(CloudLabError::Validation(
                "UFW delete target must be a positive rule number.".into(),
            ));
        }
        return Ok(trimmed.to_string());
    }
    // allow/deny: e.g. "80", "80/tcp", "8000:8010/tcp", "OpenSSH"
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | ':' | '.'))
    {
        return Err(CloudLabError::Validation(format!(
            "Invalid UFW rule target '{}'. Expected port (e.g. 80/tcp) or port range (e.g. 8000:8010/tcp).",
            trimmed
        )));
    }
    Ok(trimmed.to_string())
}

/// Prevent importing sensitive host OS, user credential, or CloudLab's own internal directories.
pub fn validate_import_source_path(path: &Path) -> AppResult<PathBuf> {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let norm = canonical
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/")
        .to_lowercase();

    // Block filesystem root (e.g. "c:/", "d:/", "/")
    let trimmed_root = norm.trim_end_matches('/');
    if trimmed_root.is_empty() || (trimmed_root.len() == 2 && trimmed_root.ends_with(':')) {
        return Err(CloudLabError::Validation(
            "Refusing to import an entire drive or filesystem root.".into(),
        ));
    }

    // Block CloudLab's own data directory (contains SQLite vault & SSH private keys!)
    let cloudlab_root = crate::platform::app_data_root();
    let cloudlab_norm = std::fs::canonicalize(&cloudlab_root)
        .unwrap_or(cloudlab_root)
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/")
        .to_lowercase();
    if norm == cloudlab_norm || norm.starts_with(&format!("{}/", cloudlab_norm)) {
        return Err(CloudLabError::Validation(
            "Refusing to import CloudLab's own application data directory (contains private keys and vault).".into(),
        ));
    }

    // Block sensitive OS and credential directories
    let blocked_segments = ["/.ssh", "/.aws", "/.gnupg", "/.kube", "/.azure", "/appdata/roaming/microsoft/protect"];
    for seg in blocked_segments {
        if norm.ends_with(seg) || norm.contains(&format!("{}/", seg)) {
            return Err(CloudLabError::Validation(format!(
                "Refusing to import sensitive credential directory matching '{}'.",
                seg
            )));
        }
    }
    let blocked_prefixes = ["c:/windows", "c:/program files", "c:/program files (x86)", "c:/programdata"];
    for pref in blocked_prefixes {
        if norm == pref || norm.starts_with(&format!("{}/", pref)) {
            return Err(CloudLabError::Validation(
                "Refusing to import a protected Windows system directory.".into(),
            ));
        }
    }

    Ok(path.to_path_buf())
}

/// Ensure an env file path requested by MCP/UI is a `.env*` file residing inside the project's source folder.
pub fn validate_env_file_inside_project(project_source_path: &str, env_file_path: &str) -> AppResult<PathBuf> {
    let env_p = validate_directory_path(env_file_path)?;
    if !env_p.is_file() {
        return Err(CloudLabError::Validation(format!(
            "Environment file '{}' does not exist.",
            env_file_path
        )));
    }
    let fname = env_p
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_lowercase();
    if !fname.starts_with(".env") {
        return Err(CloudLabError::Validation(format!(
            "Refusing to load '{}': only .env* files are permitted.",
            fname
        )));
    }

    let proj_root = Path::new(project_source_path);
    if proj_root.is_dir() {
        let canon_root = std::fs::canonicalize(proj_root)?;
        let canon_env = std::fs::canonicalize(&env_p)?;
        if !canon_env.starts_with(&canon_root) {
            return Err(CloudLabError::Validation(
                "Refusing to read env file outside the project's local source directory.".into(),
            ));
        }
    }
    Ok(env_p)
}

fn ai_model_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-zA-Z0-9][a-zA-Z0-9._:/@-]{0,127}$").unwrap())
}

pub fn validate_ai_provider(provider: &str) -> AppResult<String> {
    let trimmed = provider.trim().to_lowercase();
    match trimmed.as_str() {
        "gemini"
        | "openai"
        | "anthropic"
        | "openrouter"
        | "groq"
        | "subq"
        | "ollama"
        | "openai_compatible" => Ok(trimmed),
        _ => Err(CloudLabError::Validation(format!(
            "Unsupported AI provider '{}'. Choose Gemini, OpenAI, Anthropic, SubQ AI, OpenRouter, Groq, Ollama, or OpenAI-Compatible.",
            provider
        ))),
    }
}

pub fn validate_ai_model(model: &str) -> AppResult<String> {
    let trimmed = model.trim();
    if trimmed.is_empty()
        || trimmed.contains("..")
        || trimmed.contains('?')
        || trimmed.contains('#')
        || trimmed.contains('%')
        || !ai_model_regex().is_match(trimmed)
    {
        return Err(CloudLabError::Validation(format!(
            "Invalid AI model identifier '{}'. Only letters, digits, '.', '_', ':', '/', '@', and '-' are allowed.",
            model
        )));
    }
    Ok(trimmed.to_string())
}

/// Official providers use hardcoded canonical HTTPS endpoints so BYOK API keys can NEVER be
/// redirected or exfiltrated to an arbitrary host. Only `ollama` and the explicitly isolated
/// `openai_compatible` provider accept user-supplied base URLs.
pub fn canonical_ai_endpoint(provider: &str) -> Option<&'static str> {
    match provider {
        "gemini" => Some("https://generativelanguage.googleapis.com/v1beta"),
        "openai" => Some("https://api.openai.com/v1"),
        "anthropic" => Some("https://api.anthropic.com/v1"),
        "openrouter" => Some("https://openrouter.ai/api/v1"),
        "groq" => Some("https://api.groq.com/openai/v1"),
        "subq" => Some("https://api.subq.ai/v1"),
        _ => None,
    }
}

pub fn is_local_ai_endpoint(provider: &str, endpoint: &str) -> bool {
    let lower = endpoint.trim().to_lowercase();
    if provider == "ollama" {
        return lower.is_empty()
            || lower.starts_with("http://127.0.0.1")
            || lower.starts_with("http://localhost")
            || lower.starts_with("http://[::1]");
    }
    if provider == "openai_compatible" {
        return lower.starts_with("http://127.0.0.1")
            || lower.starts_with("http://localhost")
            || lower.starts_with("http://[::1]");
    }
    false
}

pub fn validate_ai_endpoint(provider: &str, endpoint: &str) -> AppResult<String> {
    let prov = validate_ai_provider(provider)?;
    if canonical_ai_endpoint(&prov).is_some() {
        // Ignore custom endpoint overrides on official cloud providers to prevent key exfiltration.
        return Ok(String::new());
    }
    let trimmed = endpoint.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return if prov == "ollama" {
            Ok("http://127.0.0.1:11434".into())
        } else {
            Err(CloudLabError::Validation(
                "Custom OpenAI-Compatible endpoint URL is required (e.g. https://api.deepseek.com/v1 or http://127.0.0.1:1234/v1).".into(),
            ))
        };
    }
    if trimmed.contains('@') || trimmed.contains(' ') || trimmed.contains('\n') || trimmed.contains('\r') {
        return Err(CloudLabError::Validation(
            "AI endpoint URL must not contain embedded credentials or whitespace.".into(),
        ));
    }
    let lower = trimmed.to_lowercase();
    let is_local = lower.starts_with("http://127.0.0.1")
        || lower.starts_with("http://localhost")
        || lower.starts_with("http://[::1]");
    if prov == "ollama" {
        if !is_local && !lower.starts_with("https://") {
            return Err(CloudLabError::Validation(
                "Ollama endpoint must use http://127.0.0.1, http://localhost, or https://.".into(),
            ));
        }
    } else if !is_local && !lower.starts_with("https://") {
        return Err(CloudLabError::Validation(
            "Remote AI API endpoints must use https:// (or localhost/127.0.0.1 for local servers) to protect your API key in transit.".into(),
        ));
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_env_and_compose_filenames() {
        assert!(validate_env_filename(".env.production").is_ok());
        assert!(validate_env_filename(".env; rm -rf /").is_err());
        assert!(validate_env_filename("../.env").is_err());
        assert!(validate_compose_filename("docker-compose.prod.yml").is_ok());
        assert!(validate_compose_filename("../evil.yml").is_err());
    }

    #[test]
    fn blocks_ufw_flag_injection() {
        assert!(validate_ufw_target("allow", "80/tcp").is_ok());
        assert!(validate_ufw_target("allow", "--force").is_err());
        assert!(validate_ufw_target("delete", "3").is_ok());
        assert!(validate_ufw_target("delete", "allow 22").is_err());
    }

    #[test]
    fn enforces_https_and_host_pinning_for_ai_endpoints() {
        // Official cloud providers ignore/strip custom overrides (pinned canonically)
        assert_eq!(
            validate_ai_endpoint("openai", "http://evil.example.com").unwrap(),
            ""
        );
        assert!(canonical_ai_endpoint("openai").is_some());
        // Isolated custom openai_compatible endpoint enforces HTTPS or localhost
        assert!(validate_ai_endpoint("openai_compatible", "http://evil.example.com/v1").is_err());
        assert!(validate_ai_endpoint("openai_compatible", "https://api.deepseek.com/v1").is_ok());
        assert!(validate_ai_endpoint("openai_compatible", "http://127.0.0.1:1234/v1").is_ok());
        assert!(validate_ai_endpoint("ollama", "http://127.0.0.1:11434").is_ok());
        // Model identifier blocks path/query injection
        assert!(validate_ai_model("gemini-2.5-flash").is_ok());
        assert!(validate_ai_model("anthropic/claude-sonnet-4").is_ok());
        assert!(validate_ai_model("../evil?key=leak").is_err());
    }
}
