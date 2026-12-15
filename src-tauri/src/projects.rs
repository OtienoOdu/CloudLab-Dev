use crate::error::{AppResult, CloudLabError};
use crate::models::{DetectedService, ImportFileEntry, ImportPreviewResult};
use crate::platform;
use crate::validation::{validate_directory_path, validate_import_source_path};
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;
use zip::ZipArchive;

const MAX_ZIP_EXTRACTED_BYTES: u64 = 2 * 1024 * 1024 * 1024; // 2 GB decompression bomb cap
const MAX_ZIP_FILE_COUNT: usize = 50_000;

pub fn default_exclusions() -> Vec<String> {
    vec![
        "node_modules".into(),
        ".git".into(),
        "dist".into(),
        "dist-desktop".into(),
        "build".into(),
        ".next".into(),
        ".venv".into(),
        "venv".into(),
        "__pycache__".into(),
        ".cache".into(),
        "target".into(),
        "temp_builds".into(),
        "desktop-artifacts".into(),
        "desktop-package-*".into(),
        ".tmp-*".into(),
        "*.log".into(),
        "*.zip".into(),
    ]
}

pub fn load_ignore_patterns(root: &Path) -> Vec<String> {
    let mut patterns = Vec::new();
    for fname in [".dockerignore", ".gitignore"] {
        let p = root.join(fname);
        if let Ok(content) = std::fs::read_to_string(&p) {
            for line in content.lines() {
                let t = line.trim();
                if t.is_empty() || t.starts_with('#') || t.starts_with('!') {
                    continue;
                }
                let cleaned = t.trim_start_matches('/').trim_end_matches('/').to_string();
                if !cleaned.is_empty() && !patterns.contains(&cleaned) {
                    patterns.push(cleaned);
                }
            }
        }
    }
    patterns
}

fn simple_glob_match(pattern: &str, text: &str) -> bool {
    let p = pattern.to_lowercase();
    let t = text.to_lowercase();
    if p == t {
        return true;
    }
    if let Some(suffix) = p.strip_prefix('*') {
        return t.ends_with(suffix);
    }
    if let Some(prefix) = p.strip_suffix('*') {
        return t.starts_with(prefix);
    }
    false
}

pub fn matches_exclusion(rel_path: &str, exclusions: &[String]) -> bool {
    let norm = rel_path.replace('\\', "/");
    for ex in exclusions {
        let ex_clean = ex.trim().trim_matches('/');
        if ex_clean.is_empty() {
            continue;
        }
        if simple_glob_match(ex_clean, &norm) {
            return true;
        }
        for part in norm.split('/') {
            if simple_glob_match(ex_clean, part) {
                return true;
            }
        }
    }
    false
}

pub fn slugify_project_name(name: &str) -> String {
    let s: String = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let trimmed = s.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "project".into()
    } else {
        trimmed.chars().take(48).collect()
    }
}

fn is_excluded(rel_path: &str, exclusions: &[String]) -> bool {
    matches_exclusion(rel_path, exclusions)
}

fn validate_archive_entry_path(raw: &str) -> AppResult<PathBuf> {
    let p = Path::new(raw);
    if p.is_absolute() {
        return Err(CloudLabError::Validation(format!(
            "Unsafe absolute path in ZIP archive: {}",
            raw
        )));
    }
    for c in p.components() {
        match c {
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(CloudLabError::Validation(format!(
                    "Blocked ZIP path traversal entry: {}",
                    raw
                )));
            }
            _ => {}
        }
    }
    Ok(p.to_path_buf())
}

/// Preview a ZIP archive safely WITHOUT executing anything or extracting outside staging.
pub fn preview_zip_archive(
    zip_path_str: &str,
    exclusions: &[String],
    max_archive_mb: u64,
) -> AppResult<ImportPreviewResult> {
    let zip_path = validate_directory_path(zip_path_str)?;
    validate_import_source_path(&zip_path)?;
    if !zip_path.is_file() {
        return Err(CloudLabError::Validation("Selected ZIP file does not exist.".into()));
    }
    let meta = std::fs::metadata(&zip_path)?;
    if meta.len() > max_archive_mb * 1024 * 1024 {
        return Err(CloudLabError::Validation(format!(
            "Archive size ({:.1} MB) exceeds configured limit ({} MB).",
            meta.len() as f64 / (1024.0 * 1024.0),
            max_archive_mb
        )));
    }

    let file = File::open(&zip_path)?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| CloudLabError::Validation(format!("Invalid ZIP archive: {}", e)))?;

    let mut entries = Vec::new();
    let mut total_bytes: u64 = 0;
    let mut total_files: usize = 0;
    let mut file_contents_sample: Vec<(String, String)> = Vec::new();
    let mut all_paths: Vec<String> = Vec::new();

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| CloudLabError::Validation(format!("ZIP read error: {}", e)))?;
        let raw_name = entry.name().to_string();
        let _ = validate_archive_entry_path(&raw_name)?;

        // Reject symbolic links inside ZIP archives for host safety
        if let Some(mode) = entry.unix_mode() {
            if (mode & 0o170000) == 0o120000 {
                continue;
            }
        }

        if is_excluded(&raw_name, exclusions) {
            continue;
        }

        let is_dir = entry.is_dir();
        let size = entry.size();
        if !is_dir {
            total_files += 1;
            total_bytes += size;
            all_paths.push(raw_name.clone());

            let lower = raw_name.to_lowercase();
            if size < 256 * 1024
                && (lower.ends_with("package.json")
                    || lower.ends_with("requirements.txt")
                    || lower.ends_with("pyproject.toml")
                    || lower.ends_with("docker-compose.yml")
                    || lower.ends_with("docker-compose.prod.yml")
                    || lower.ends_with("compose.yaml")
                    || lower.ends_with(".env.example"))
            {
                let mut content = String::new();
                if entry.read_to_string(&mut content).is_ok() {
                    file_contents_sample.push((raw_name.clone(), content));
                }
            }
        }

        if entries.len() < 400 {
            entries.push(ImportFileEntry {
                path: raw_name,
                size_bytes: size,
                is_dir,
            });
        }
    }

    let suggested_name = zip_path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(slugify_project_name)
        .unwrap_or_else(|| "imported-project".into());

    let (detected_services, detected_env_keys, detected_files, has_compose) =
        detect_stack_from_manifest(&all_paths, &file_contents_sample);

    Ok(ImportPreviewResult {
        suggested_name,
        source_type: "zip".into(),
        source_path: zip_path.to_string_lossy().to_string(),
        total_files,
        total_bytes,
        files: entries,
        detected_services,
        detected_env_keys,
        detected_files,
        has_docker_compose: has_compose,
    })
}

/// Safely extract a ZIP archive into CloudLab's controlled staging directory.
pub fn extract_zip_safely(zip_path: &Path, project_slug: &str, exclusions: &[String]) -> AppResult<PathBuf> {
    let staging = platform::app_data_root()
        .join("staging")
        .join(project_slug);
    if staging.exists() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    std::fs::create_dir_all(&staging)?;

    let file = File::open(zip_path)?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| CloudLabError::Validation(format!("Invalid ZIP archive: {}", e)))?;

    let mut total_extracted_bytes: u64 = 0;
    let mut total_extracted_files: usize = 0;

    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| CloudLabError::Validation(format!("ZIP read error: {}", e)))?;
        let raw_name = entry.name().to_string();
        let rel = validate_archive_entry_path(&raw_name)?;
        if let Some(mode) = entry.unix_mode() {
            if (mode & 0o170000) == 0o120000 {
                continue;
            }
        }
        if is_excluded(&raw_name, exclusions) {
            continue;
        }
        let out_path = staging.join(&rel);
        if !out_path.starts_with(&staging) {
            return Err(CloudLabError::Validation("Blocked extraction outside staging directory.".into()));
        }
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path)?;
        } else {
            total_extracted_files += 1;
            if total_extracted_files > MAX_ZIP_FILE_COUNT {
                let _ = std::fs::remove_dir_all(&staging);
                return Err(CloudLabError::Validation(format!(
                    "ZIP archive exceeds maximum file count ({}) — blocked potential archive bomb.",
                    MAX_ZIP_FILE_COUNT
                )));
            }
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let remaining = MAX_ZIP_EXTRACTED_BYTES.saturating_sub(total_extracted_bytes);
            let mut limited = entry.take(remaining.saturating_add(1));
            let mut out_file = File::create(&out_path)?;
            let copied = std::io::copy(&mut limited, &mut out_file)?;
            total_extracted_bytes = total_extracted_bytes.saturating_add(copied);
            if total_extracted_bytes > MAX_ZIP_EXTRACTED_BYTES {
                let _ = std::fs::remove_dir_all(&staging);
                return Err(CloudLabError::Validation(
                    "ZIP archive uncompressed size exceeds 2 GB safety limit — blocked potential decompression bomb.".into(),
                ));
            }
        }
    }

    // If the ZIP contained a single top-level wrapper folder, unwrap it cleanly.
    let top_entries: Vec<PathBuf> = std::fs::read_dir(&staging)?
        .filter_map(|e| e.ok().map(|x| x.path()))
        .collect();
    if top_entries.len() == 1 && top_entries[0].is_dir() {
        return Ok(top_entries[0].clone());
    }
    Ok(staging)
}

/// Preview a Windows folder recursively applying exclusion patterns.
pub fn preview_folder(folder_path_str: &str, exclusions: &[String]) -> AppResult<ImportPreviewResult> {
    let root = validate_directory_path(folder_path_str)?;
    validate_import_source_path(&root)?;
    if !root.is_dir() {
        return Err(CloudLabError::Validation("Selected folder does not exist.".into()));
    }

    let mut entries = Vec::new();
    let mut total_bytes: u64 = 0;
    let mut total_files: usize = 0;
    let mut all_paths = Vec::new();
    let mut file_contents_sample = Vec::new();

    let mut effective_exclusions = exclusions.to_vec();
    effective_exclusions.extend(load_ignore_patterns(&root));

    for entry in WalkDir::new(&root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            let rel = e
                .path()
                .strip_prefix(&root)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            !matches_exclusion(&rel, &effective_exclusions)
        })
    {
        let Ok(ent) = entry else { continue };
        if ent.depth() == 0 {
            continue;
        }
        let Ok(rel) = ent.path().strip_prefix(&root) else { continue };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if matches_exclusion(&rel_str, &effective_exclusions) {
            continue;
        }
        let is_dir = ent.file_type().is_dir();
        let size = ent.metadata().map(|m| m.len()).unwrap_or(0);

        if !is_dir {
            total_files += 1;
            total_bytes += size;
            all_paths.push(rel_str.clone());

            let lower = rel_str.to_lowercase();
            if size < 256 * 1024
                && (lower.ends_with("package.json")
                    || lower.ends_with("requirements.txt")
                    || lower.ends_with("pyproject.toml")
                    || lower.ends_with("docker-compose.yml")
                    || lower.ends_with("docker-compose.prod.yml")
                    || lower.ends_with("compose.yaml")
                    || lower.ends_with(".env.example"))
            {
                if let Ok(content) = std::fs::read_to_string(ent.path()) {
                    file_contents_sample.push((rel_str.clone(), content));
                }
            }
        }

        if entries.len() < 400 {
            entries.push(ImportFileEntry {
                path: rel_str,
                size_bytes: size,
                is_dir,
            });
        }
    }

    let suggested_name = root
        .file_name()
        .and_then(|s| s.to_str())
        .map(slugify_project_name)
        .unwrap_or_else(|| "imported-project".into());

    let (detected_services, detected_env_keys, detected_files, has_compose) =
        detect_stack_from_manifest(&all_paths, &file_contents_sample);

    Ok(ImportPreviewResult {
        suggested_name,
        source_type: "folder".into(),
        source_path: root.to_string_lossy().to_string(),
        total_files,
        total_bytes,
        files: entries,
        detected_services,
        detected_env_keys,
        detected_files,
        has_docker_compose: has_compose,
    })
}

fn detect_stack_from_manifest(
    all_paths: &[String],
    samples: &[(String, String)],
) -> (Vec<DetectedService>, Vec<String>, Vec<String>, bool) {
    let mut services = Vec::new();
    let mut env_keys = HashSet::new();
    let mut detected_files = Vec::new();
    let mut has_compose = false;
    let mut seen_roots = HashSet::new();

    // Strip common single top-level wrapper folder for ZIP previews
    let norm_paths: Vec<String> = all_paths
        .iter()
        .map(|p| p.replace('\\', "/"))
        .collect();

    let notable_markers = [
        "package.json",
        "pnpm-lock.yaml",
        "yarn.lock",
        "requirements.txt",
        "pyproject.toml",
        "dockerfile",
        "docker-compose.yml",
        "docker-compose.prod.yml",
        "compose.yaml",
        "caddyfile",
        "vite.config.ts",
        "vite.config.js",
        "next.config.js",
        "next.config.mjs",
        "next.config.ts",
        "nginx.conf",
        ".env.example",
        "composer.json",
    ];

    for p in &norm_paths {
        let lower = p.to_lowercase();
        let fname = lower.rsplit('/').next().unwrap_or(&lower);
        if notable_markers.contains(&fname) && detected_files.len() < 30 {
            detected_files.push(p.clone());
        }
        if fname == "docker-compose.yml" || fname == "docker-compose.prod.yml" || fname == "compose.yaml" {
            has_compose = true;
        }
    }

    // Parse .env.example keys
    for (path, content) in samples {
        if path.to_lowercase().ends_with(".env.example") {
            for line in content.lines() {
                let t = line.trim();
                if t.is_empty() || t.starts_with('#') {
                    continue;
                }
                if let Some((k, _)) = t.split_once('=') {
                    let key = k.trim();
                    if !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                        env_keys.insert(key.to_string());
                    }
                }
            }
        }
    }

    // Compose-First Detection: if a root-level docker-compose*.yml / compose.yaml exists,
    // treat the project as a unified Docker Compose stack instead of spawning dozens of spurious
    // native sub-services from templates/, examples/, or sandbox subdirs.
    let root_compose_sample = samples
        .iter()
        .find(|(path, _)| {
            let l = path.to_lowercase();
            let depth = l.matches('/').count();
            depth == 0
                && (l == "docker-compose.prod.yml"
                    || l == "docker-compose.yml"
                    || l == "compose.yaml"
                    || l == "compose.yml")
        })
        .or_else(|| {
            // Prefer docker-compose.prod.yml if present
            samples.iter().find(|(path, _)| {
                let l = path.to_lowercase();
                l.matches('/').count() <= 1 && l.ends_with("docker-compose.prod.yml")
            })
        });

    if let Some((compose_path, compose_content)) = root_compose_sample {
        let compose_names = parse_compose_service_names(compose_content);
        let label = if compose_names.is_empty() {
            format!("Docker Compose ({})", compose_path)
        } else {
            format!("Docker Compose ({})", compose_names.join(", "))
        };
        for key in parse_compose_required_env_keys(compose_content) {
            env_keys.insert(key);
        }
        services.push(DetectedService {
            name: "compose-stack".into(),
            service_type: "docker".into(),
            framework: label,
            runtime: "docker".into(),
            root_dir: ".".into(),
            install_command: "".into(),
            build_command: format!("docker compose -f {} build", compose_path),
            start_command: format!("docker compose -f {} up -d", compose_path),
            output_dir: "".into(),
            port: 80,
            health_path: "/".into(),
            deploy_method: "docker".into(),
        });

        let mut env_list: Vec<String> = env_keys.into_iter().collect();
        env_list.sort();
        return (services, env_list, detected_files, true);
    }

    // Ignore noisy template/example/fixture folders during native multi-service scanning
    let skip_sub_roots = [
        "templates",
        "template",
        "examples",
        "example",
        "sandbox-projects",
        "fixtures",
        "__tests__",
        "tests",
        "test",
        "docs",
    ];

    // Inspect package.json files (root or service subdirs up to depth 2)
    for (path, content) in samples {
        let lower = path.to_lowercase();
        let depth = path.matches('/').count();
        if depth > 2 {
            continue;
        }
        let first_seg = lower.split('/').next().unwrap_or("");
        if depth > 0 && skip_sub_roots.contains(&first_seg) {
            continue;
        }
        let root_dir = path
            .rsplit_once('/')
            .map(|(dir, _)| dir.to_string())
            .unwrap_or_else(|| ".".into());

        if lower.ends_with("package.json") && !seen_roots.contains(&root_dir) {
            seen_roots.insert(root_dir.clone());
            let dir_prefix = if root_dir == "." {
                String::new()
            } else {
                format!("{}/", root_dir)
            };
            let pkg_mgr = if norm_paths.iter().any(|p| p == &format!("{}pnpm-lock.yaml", dir_prefix)) {
                "pnpm"
            } else if norm_paths.iter().any(|p| p == &format!("{}yarn.lock", dir_prefix)) {
                "yarn"
            } else {
                "npm"
            };
            let install_cmd = format!("{} install", pkg_mgr);

            if content.contains("\"next\"") {
                services.push(DetectedService {
                    name: if root_dir == "." { "web".into() } else { slugify_project_name(&root_dir) },
                    service_type: "frontend".into(),
                    framework: "Next.js".into(),
                    runtime: "node".into(),
                    root_dir: root_dir.clone(),
                    install_command: install_cmd,
                    build_command: format!("{} run build", pkg_mgr),
                    start_command: format!("{} run start", pkg_mgr),
                    output_dir: ".next".into(),
                    port: 3000,
                    health_path: "/".into(),
                    deploy_method: "native".into(),
                });
            } else if content.contains("\"vite\"") || content.contains("\"react\"") || content.contains("\"vue\"") || content.contains("\"svelte\"") {
                let fw = if content.contains("\"vue\"") {
                    "Vue / Vite"
                } else if content.contains("\"svelte\"") {
                    "Svelte / Vite"
                } else {
                    "React / Vite"
                };
                services.push(DetectedService {
                    name: if root_dir == "." { "frontend".into() } else { slugify_project_name(&root_dir) },
                    service_type: "frontend".into(),
                    framework: fw.into(),
                    runtime: "node".into(),
                    root_dir: root_dir.clone(),
                    install_command: install_cmd,
                    build_command: format!("{} run build", pkg_mgr),
                    start_command: "".into(),
                    output_dir: "dist".into(),
                    port: 80,
                    health_path: "/".into(),
                    deploy_method: "static".into(),
                });
            } else if content.contains("\"@nestjs/core\"") || content.contains("\"express\"") || content.contains("\"fastify\"") {
                let fw = if content.contains("\"@nestjs/core\"") {
                    "NestJS"
                } else {
                    "Express / Node.js"
                };
                services.push(DetectedService {
                    name: if root_dir == "." { "backend".into() } else { slugify_project_name(&root_dir) },
                    service_type: "backend".into(),
                    framework: fw.into(),
                    runtime: "node".into(),
                    root_dir: root_dir.clone(),
                    install_command: install_cmd,
                    build_command: if content.contains("\"build\"") { format!("{} run build", pkg_mgr) } else { "".into() },
                    start_command: format!("{} run start", pkg_mgr),
                    output_dir: "".into(),
                    port: 4000,
                    health_path: "/health".into(),
                    deploy_method: "native".into(),
                });
            }
        } else if (lower.ends_with("requirements.txt") || lower.ends_with("pyproject.toml"))
            && !seen_roots.contains(&root_dir)
        {
            seen_roots.insert(root_dir.clone());
            let cl = content.to_lowercase();
            let (fw, start_cmd, port) = if cl.contains("fastapi") {
                ("Python / FastAPI", "uvicorn main:app --host 0.0.0.0 --port 8000", 8000)
            } else if cl.contains("django") {
                ("Python / Django", "gunicorn config.wsgi:application --bind 0.0.0.0:8000", 8000)
            } else if cl.contains("flask") {
                ("Python / Flask", "gunicorn app:app --bind 0.0.0.0:5000", 5000)
            } else {
                ("Python", "python main.py", 8000)
            };
            services.push(DetectedService {
                name: if root_dir == "." { "backend".into() } else { slugify_project_name(&root_dir) },
                service_type: "backend".into(),
                framework: fw.into(),
                runtime: "python".into(),
                root_dir: root_dir.clone(),
                install_command: "pip install -r requirements.txt".into(),
                build_command: "".into(),
                start_command: start_cmd.into(),
                output_dir: "".into(),
                port,
                health_path: "/health".into(),
                deploy_method: "native".into(),
            });
            if cl.contains("psycopg") || cl.contains("asyncpg") || cl.contains("sqlalchemy") {
                env_keys.insert("DATABASE_URL".into());
            }
        } else if lower.ends_with("docker-compose.yml") || lower.ends_with("compose.yaml") {
            let cl = content.to_lowercase();
            if cl.contains("postgres") {
                services.push(DetectedService {
                    name: "postgres".into(),
                    service_type: "database".into(),
                    framework: "PostgreSQL".into(),
                    runtime: "postgres".into(),
                    root_dir: ".".into(),
                    install_command: "".into(),
                    build_command: "".into(),
                    start_command: "".into(),
                    output_dir: "".into(),
                    port: 5432,
                    health_path: "".into(),
                    deploy_method: "service".into(),
                });
            }
            if cl.contains("redis") {
                services.push(DetectedService {
                    name: "redis".into(),
                    service_type: "cache".into(),
                    framework: "Redis".into(),
                    runtime: "redis".into(),
                    root_dir: ".".into(),
                    install_command: "".into(),
                    build_command: "".into(),
                    start_command: "".into(),
                    output_dir: "".into(),
                    port: 6379,
                    health_path: "".into(),
                    deploy_method: "service".into(),
                });
            }
        }
    }

    if services.is_empty() && has_compose {
        services.push(DetectedService {
            name: "stack".into(),
            service_type: "docker".into(),
            framework: "Docker Compose".into(),
            runtime: "docker".into(),
            root_dir: ".".into(),
            install_command: "".into(),
            build_command: "docker compose build".into(),
            start_command: "docker compose up -d".into(),
            output_dir: "".into(),
            port: 8080,
            health_path: "/".into(),
            deploy_method: "docker".into(),
        });
    } else if services.is_empty() && norm_paths.iter().any(|p| p.to_lowercase().ends_with("index.html")) {
        services.push(DetectedService {
            name: "frontend".into(),
            service_type: "frontend".into(),
            framework: "Static HTML".into(),
            runtime: "static".into(),
            root_dir: ".".into(),
            install_command: "".into(),
            build_command: "".into(),
            start_command: "".into(),
            output_dir: ".".into(),
            port: 80,
            health_path: "/".into(),
            deploy_method: "static".into(),
        });
    }

    let mut env_list: Vec<String> = env_keys.into_iter().collect();
    env_list.sort();

    (services, env_list, detected_files, has_compose)
}

/// Extract top-level service names from a Docker Compose YAML file.
pub fn parse_compose_service_names(compose_yaml: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut in_services = false;
    for line in compose_yaml.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !line.starts_with(' ') && !line.starts_with('\t') {
            in_services = trimmed == "services:";
            continue;
        }
        if in_services {
            // Exactly 2-space indent indicates a service key under `services:`
            if line.starts_with("  ") && !line.starts_with("   ") && trimmed.ends_with(':') {
                let svc = trimmed.trim_end_matches(':').trim();
                if !svc.is_empty()
                    && svc.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                {
                    names.push(svc.to_string());
                }
            }
        }
    }
    names
}

/// Extract safe `/var/lib/...` or `/opt/cloudlab/...` host bind-mount directories declared in a Compose file
/// so CloudLab can pre-create them inside Ubuntu before `docker compose up`.
pub fn parse_compose_host_bind_dirs(compose_yaml: &str) -> Vec<String> {
    let mut dirs = Vec::new();
    for line in compose_yaml.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("- ") {
            let clean = rest.trim().trim_matches('"').trim_matches('\'');
            if let Some((host_path, _container_path)) = clean.split_once(':') {
                let hp = host_path.trim();
                // Only auto-create safe data directories under /var/lib/ or /opt/cloudlab/
                if (hp.starts_with("/var/lib/") || hp.starts_with("/opt/cloudlab/"))
                    && !hp.contains("..")
                    && hp
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'))
                    && !dirs.contains(&hp.to_string())
                {
                    dirs.push(hp.to_string());
                }
            }
        }
    }
    dirs
}

/// Extract `${VAR}` / `${VAR:?...}` env placeholders referenced inside a Compose YAML file.
pub fn parse_compose_required_env_keys(compose_yaml: &str) -> Vec<String> {
    let mut keys = HashSet::new();
    let bytes = compose_yaml.as_bytes();
    let mut i = 0;
    while i + 2 < bytes.len() {
        if bytes[i] == b'$' && bytes[i + 1] == b'{' {
            let start = i + 2;
            let mut end = start;
            while end < bytes.len() && bytes[end] != b'}' {
                end += 1;
            }
            if end < bytes.len() {
                let expr = &compose_yaml[start..end];
                let var = expr
                    .split(|c| matches!(c, ':' | '-' | '?' | '+'))
                    .next()
                    .unwrap_or("")
                    .trim();
                if !var.is_empty()
                    && var
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                {
                    keys.insert(var.to_string());
                }
                i = end + 1;
                continue;
            }
        }
        i += 1;
    }
    let mut list: Vec<String> = keys.into_iter().collect();
    list.sort();
    list
}
