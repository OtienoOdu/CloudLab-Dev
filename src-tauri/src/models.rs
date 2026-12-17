use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DropletStatus {
    Creating,
    DownloadingImage,
    Provisioning,
    Booting,
    WaitingForSsh,
    InstallingDependencies,
    Running,
    Stopped,
    Rebooting,
    Error,
    Destroying,
}

impl DropletStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Creating => "creating",
            Self::DownloadingImage => "downloading_image",
            Self::Provisioning => "provisioning",
            Self::Booting => "booting",
            Self::WaitingForSsh => "waiting_for_ssh",
            Self::InstallingDependencies => "installing_dependencies",
            Self::Running => "running",
            Self::Stopped => "stopped",
            Self::Rebooting => "rebooting",
            Self::Error => "error",
            Self::Destroying => "destroying",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "creating" => Self::Creating,
            "downloading_image" => Self::DownloadingImage,
            "provisioning" => Self::Provisioning,
            "booting" => Self::Booting,
            "waiting_for_ssh" => Self::WaitingForSsh,
            "installing_dependencies" => Self::InstallingDependencies,
            "running" => Self::Running,
            "stopped" => Self::Stopped,
            "rebooting" => Self::Rebooting,
            "destroying" => Self::Destroying,
            _ => Self::Error,
        }
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub vbox_manage_path: String,
    pub vm_storage_dir: String,
    pub image_cache_dir: String,
    pub max_vm_ram_mb: u64,
    pub max_vm_cpus: u32,
    pub max_vm_disk_gb: u64,
    pub max_active_vms: u32,
    pub monitoring_interval_secs: u64,
    pub theme: String,
    pub terminal_font_size: u32,
    pub notifications_enabled: bool,
    #[serde(default = "default_true")]
    pub notification_sound_enabled: bool,
    #[serde(default)]
    pub notify_only_when_unfocused: bool,
    pub auto_cleanup_failed: bool,
    pub onboarding_completed: bool,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default = "default_true")]
    pub auto_download_updates: bool,
    #[serde(default)]
    pub skipped_update_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostSystemInfo {
    pub os_name: String,
    pub os_version: String,
    pub cpu_brand: String,
    pub physical_cores: u32,
    pub logical_cpus: u32,
    pub total_ram_mb: u64,
    pub available_ram_mb: u64,
    pub used_ram_mb: u64,
    pub storage_path: String,
    pub total_disk_gb: u64,
    pub available_disk_gb: u64,
    pub recommended_max_vms: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VirtualBoxStatus {
    pub installed: bool,
    pub vbox_manage_path: Option<String>,
    pub version: Option<String>,
    pub default_machine_folder: Option<String>,
    pub hw_virtualization_supported: Option<bool>,
    pub nested_paging_supported: Option<bool>,
    pub host_only_adapters: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreflightDiagnostics {
    pub host: HostSystemInfo,
    pub vbox: VirtualBoxStatus,
    pub cached_images: Vec<CachedImageInfo>,
    pub can_create_vm: bool,
    pub warnings: Vec<String>,
    pub blockers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OsImageDefinition {
    pub id: String,
    pub name: String,
    pub family: String,
    pub version: String,
    pub arch: String,
    pub download_url: String,
    pub sha256sums_url: String,
    pub filename: String,
    pub approx_size_mb: u64,
    pub default_user: String,
    pub supported: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedImageInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub local_vdi_path: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub downloaded_at: String,
    pub verified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageDownloadProgress {
    pub image_id: String,
    pub stage: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: f64,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortForward {
    pub id: String,
    pub droplet_id: String,
    pub name: String,
    pub protocol: String,
    pub host_ip: String,
    pub host_port: u16,
    pub guest_port: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Droplet {
    pub id: String,
    pub name: String,
    pub vbox_name: String,
    pub vbox_uuid: Option<String>,
    pub region: String,
    pub os_image_id: String,
    pub os_label: String,
    pub plan_id: String,
    pub vcpus: u32,
    pub ram_mb: u64,
    pub disk_gb: u64,
    pub status: DropletStatus,
    pub status_message: Option<String>,
    pub simulated_public_ip: String,
    pub simulated_private_ip: String,
    pub ssh_user: String,
    pub ssh_host: String,
    pub ssh_port: u16,
    pub http_port: u16,
    pub https_port: u16,
    pub ssh_key_id: Option<String>,
    pub network_mode: String,
    pub host_only_enabled: bool,
    pub internal_network: Option<String>,
    pub monthly_simulated_cost: f64,
    pub created_at: String,
    pub updated_at: String,
    pub port_forwards: Vec<PortForward>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomPortSpec {
    pub name: String,
    pub protocol: String,
    pub host_port: u16,
    pub guest_port: u16,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateDropletRequest {
    pub name: String,
    pub region: String,
    pub os_image_id: String,
    pub plan_id: String,
    pub vcpus: u32,
    pub ram_mb: u64,
    pub disk_gb: u64,
    pub ssh_user: String,
    pub ssh_key_id: Option<String>,
    pub generate_new_key: bool,
    pub imported_public_key: Option<String>,
    pub imported_key_name: Option<String>,
    pub password: Option<String>,
    pub ssh_port: Option<u16>,
    pub http_port: Option<u16>,
    pub https_port: Option<u16>,
    pub custom_ports: Vec<CustomPortSpec>,
    pub host_only_enabled: bool,
    pub internal_network: Option<String>,
    #[serde(default)]
    pub preinstall_docker: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceValidationResult {
    pub allowed: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub total_allocated_ram_mb: u64,
    pub total_allocated_vcpus: u32,
    pub host_ram_percent_after: f64,
    pub host_cpu_percent_after: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshKeyRecord {
    pub id: String,
    pub name: String,
    pub fingerprint: String,
    pub public_key: String,
    pub managed_private_key: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotRecord {
    pub id: String,
    pub droplet_id: String,
    pub vbox_snapshot_uuid: String,
    pub name: String,
    pub description: String,
    pub is_current: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeploymentRecord {
    pub id: String,
    pub droplet_id: String,
    pub droplet_name: String,
    pub name: String,
    pub runtime: String,
    pub repo_url: String,
    pub branch: String,
    pub build_command: String,
    pub start_command: String,
    pub app_port: u16,
    pub host_port: u16,
    pub env_keys: Vec<String>,
    pub status: String,
    pub health_url: String,
    pub last_error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateDeploymentRequest {
    pub droplet_id: String,
    pub name: String,
    pub runtime: String, // "node" | "python" | "docker" | "static"
    pub package_manager: Option<String>, // "npm" | "pnpm" | "yarn" | "pip"
    pub repo_url: String,
    pub branch: String,
    pub env_vars: Vec<(String, String)>,
    pub build_command: String,
    pub start_command: String,
    pub app_port: u16,
    pub host_port: Option<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeploymentLogEvent {
    pub deployment_id: String,
    pub stage: String,
    pub line: String,
    pub is_error: bool,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessInfo {
    pub pid: u32,
    pub command: String,
    pub cpu_percent: f64,
    pub mem_percent: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricsSample {
    pub id: Option<i64>,
    pub droplet_id: String,
    pub timestamp: String,
    pub available: bool,
    pub cpu_percent: Option<f64>,
    pub mem_used_mb: Option<u64>,
    pub mem_total_mb: Option<u64>,
    pub disk_used_gb: Option<f64>,
    pub disk_total_gb: Option<f64>,
    pub net_rx_kbps: Option<f64>,
    pub net_tx_kbps: Option<f64>,
    pub uptime_secs: Option<u64>,
    pub load_1m: Option<f64>,
    pub load_5m: Option<f64>,
    pub load_15m: Option<f64>,
    pub processes: Vec<ProcessInfo>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UfwRule {
    pub number: u32,
    pub to: String,
    pub action: String,
    pub from: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UfwStatus {
    pub active: bool,
    pub rules: Vec<UfwRule>,
    pub raw: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudFirewallRule {
    pub id: String,
    pub droplet_id: Option<String>,
    pub name: String,
    pub direction: String, // "inbound" | "outbound"
    pub protocol: String,  // "tcp" | "udp" | "icmp"
    pub port_range: String,
    pub source_cidr: String,
    pub action: String, // "allow" | "deny"
    pub applied_to_ufw: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeRecord {
    pub id: String,
    pub name: String,
    pub droplet_id: Option<String>,
    pub size_gb: u64,
    pub file_path: String,
    pub filesystem: String,
    pub mount_path: Option<String>,
    pub real_vdi: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityEvent {
    pub id: String,
    pub droplet_id: Option<String>,
    pub droplet_name: Option<String>,
    pub event_type: String,
    pub severity: String, // "info" | "success" | "warning" | "error"
    pub title: String,
    pub details: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvisionLogEvent {
    pub droplet_id: String,
    pub stage: String,
    pub message: String,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DropletStatusEvent {
    pub droplet_id: String,
    pub status: DropletStatus,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalOutputEvent {
    pub session_id: String,
    pub data: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalStatusEvent {
    pub session_id: String,
    pub status: String, // "connecting" | "connected" | "disconnected" | "error"
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LessonValidationResult {
    pub lesson_id: String,
    pub passed: bool,
    pub checks: Vec<ValidationCheckItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidationCheckItem {
    pub label: String,
    pub passed: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningProgressRecord {
    pub item_id: String,
    pub item_type: String, // "lesson" | "challenge"
    pub completed: bool,
    pub score: u32,
    pub elapsed_secs: u64,
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimulatedResource {
    pub id: String,
    pub kind: String, // "dns_record" | "load_balancer" | "floating_ip" | "managed_db" | "object_storage" | "k8s_cluster"
    pub name: String,
    pub region: String,
    pub target_droplet_id: Option<String>,
    pub config_json: String,
    pub monthly_cost: f64,
    pub created_at: String,
}

// ==================== v0.2 Expansion Models ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportFileEntry {
    pub path: String,
    pub size_bytes: u64,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedService {
    pub name: String,
    pub service_type: String, // "frontend" | "backend" | "database" | "cache" | "worker" | "docker"
    pub framework: String,
    pub runtime: String, // "node" | "python" | "php" | "docker" | "static" | "postgres" | "redis"
    pub root_dir: String,
    pub install_command: String,
    pub build_command: String,
    pub start_command: String,
    pub output_dir: String,
    pub port: u16,
    pub health_path: String,
    pub deploy_method: String, // "static" | "native" | "docker" | "service"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreviewResult {
    pub suggested_name: String,
    pub source_type: String, // "zip" | "folder" | "git"
    pub source_path: String,
    pub total_files: usize,
    pub total_bytes: u64,
    pub files: Vec<ImportFileEntry>,
    pub detected_services: Vec<DetectedService>,
    pub detected_env_keys: Vec<String>,
    pub detected_files: Vec<String>,
    pub has_docker_compose: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectServiceConfig {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub service_type: String,
    pub framework: String,
    pub runtime: String,
    pub root_dir: String,
    pub install_command: String,
    pub build_command: String,
    pub start_command: String,
    pub output_dir: String,
    pub port: u16,
    pub health_path: String,
    pub deploy_method: String,
    pub route_path: String,
    pub status: String,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectEnvVar {
    pub id: String,
    pub project_id: String,
    pub service_name: Option<String>,
    pub environment: String, // "development" | "staging" | "production"
    pub key: String,
    pub value: String,
    pub description: String,
    pub required: bool,
    pub is_secret: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRecord {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub description: String,
    pub source_type: String, // "zip" | "folder" | "git"
    pub source_path: String,
    pub git_url: Option<String>,
    pub git_branch: Option<String>,
    pub git_commit: Option<String>,
    pub target_droplet_id: Option<String>,
    pub remote_base_dir: String,
    pub exclusions: Vec<String>,
    pub compose_file: String,
    pub env_file_name: String,
    pub proxy_mode: String, // "cloudlab_nginx" | "app_managed"
    pub build_timeout_secs: u64,
    pub status: String,
    pub last_deployed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub services: Vec<ProjectServiceConfig>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateProjectRequest {
    pub name: String,
    pub description: String,
    pub source_type: String,
    pub source_path: String,
    pub git_url: Option<String>,
    pub git_branch: Option<String>,
    pub git_token: Option<String>,
    pub target_droplet_id: Option<String>,
    pub remote_base_dir: Option<String>,
    pub exclusions: Vec<String>,
    pub compose_file: Option<String>,
    pub env_file_name: Option<String>,
    pub proxy_mode: Option<String>,
    pub build_timeout_secs: Option<u64>,
    pub services: Vec<DetectedService>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProjectSettingsRequest {
    pub project_id: String,
    pub compose_file: String,
    pub env_file_name: String,
    pub proxy_mode: String,
    pub build_timeout_secs: u64,
    pub exclusions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoPreflightCheckItem {
    pub id: String,
    pub label: String,
    pub status: String, // "pass" | "warn" | "fail"
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoPreflightResult {
    pub ready_for_digitalocean: bool,
    pub checks: Vec<DoPreflightCheckItem>,
    pub swap_mb: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferProgressEvent {
    pub project_id: String,
    pub total_files: usize,
    pub transferred_files: usize,
    pub total_bytes: u64,
    pub transferred_bytes: u64,
    pub current_file: String,
    pub percent: f64,
    pub stage: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDeploymentRecord {
    pub id: String,
    pub project_id: String,
    pub droplet_id: String,
    pub environment: String,
    pub status: String, // "preparing" | "transferring" | "installing" | "building" | "configuring" | "starting" | "health_check" | "running" | "failed"
    pub stage: String,
    pub commit_ref: Option<String>,
    pub diagnosis: Option<String>,
    pub error_message: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NginxRouteRule {
    pub path: String,
    pub target_type: String, // "static" | "proxy"
    pub target_value: String, // e.g. "/opt/cloudlab/projects/x/frontend/dist" or "http://127.0.0.1:8000"
    pub websocket: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NginxConfigRequest {
    pub droplet_id: String,
    pub site_name: String,
    pub server_names: Vec<String>,
    pub listen_port: u16,
    pub max_body_mb: u32,
    pub routes: Vec<NginxRouteRule>,
    pub raw_override: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NginxValidationResult {
    pub valid: bool,
    pub applied: bool,
    pub generated_config: String,
    pub test_output: String,
    pub rolled_back: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DomainRecord {
    pub id: String,
    pub domain: String,
    pub provider: String, // "cloudflare" | "namecheap" | "godaddy" | "porkbun" | "other"
    pub access_mode: String, // "cloudflare_tunnel" | "public_ip" | "manual_dns"
    pub project_id: Option<String>,
    pub droplet_id: Option<String>,
    pub zone_id: Option<String>,
    pub tunnel_id: Option<String>,
    pub target_port: u16,
    pub ssl_status: String, // "pending" | "active" | "cloudflare_edge" | "error"
    pub dns_status: String, // "pending" | "verified" | "error"
    pub routes_json: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudflareZoneInfo {
    pub id: String,
    pub name: String,
    pub status: String,
    pub account_id: String,
    pub account_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudflareDnsRecord {
    pub id: String,
    pub record_type: String,
    pub name: String,
    pub content: String,
    pub proxied: bool,
    pub ttl: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudflareTunnelRecord {
    pub id: String,
    pub droplet_id: String,
    pub account_id: String,
    pub tunnel_id: String,
    pub tunnel_name: String,
    pub status: String,
    pub hostnames_json: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DomainCheckItem {
    pub label: String,
    pub passed: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DomainVerificationResult {
    pub domain: String,
    pub all_passed: bool,
    pub checks: Vec<DomainCheckItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiConfig {
    pub provider: String, // "gemini" | "openai" | "anthropic" | "openrouter" | "groq" | "ollama" | "openai_compatible"
    pub model: String,
    pub endpoint: String,
    pub has_api_key: bool,
    #[serde(default)]
    pub key_preview: String,
    #[serde(default)]
    pub local_only: bool,
    #[serde(default)]
    pub auto_approve_safe: bool,
    #[serde(default = "default_ai_max_steps")]
    pub max_steps: u32,
    #[serde(default)]
    pub configured_providers: Vec<String>,
}

fn default_ai_max_steps() -> u32 {
    10
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiChatMessage {
    pub role: String, // "user" | "assistant"
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiProposedAction {
    pub id: String,
    pub tool: String,
    pub summary: String,
    pub destructive: bool,
    pub params: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiChatResponse {
    pub reply: String,
    pub proposed_actions: Vec<AiProposedAction>,
}

// --- v1.3 Hardened Native Tool-Calling AI Harness Models ---

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiThreadRecord {
    pub id: String,
    pub title: String,
    pub provider: String,
    pub model: String,
    pub message_count: u32,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiToolTraceItem {
    pub id: String,
    pub tool: String,
    pub label: String,
    pub category: String,
    pub risk: String, // "read_only" | "mutating" | "destructive"
    pub status: String, // "running" | "success" | "error" | "rejected"
    pub summary: String,
    pub duration_ms: u64,
    #[serde(default)]
    pub navigate_hint: Option<String>,
    #[serde(default)]
    pub refresh_targets: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiPendingAction {
    pub id: String,
    pub call_id: String,
    pub tool: String,
    pub category: String,
    pub risk: String, // "mutating" | "destructive"
    pub title: String,
    pub detail: String,
    pub params: serde_json::Value,
    pub status: String, // "pending" | "approved" | "rejected" | "executed" | "failed"
    pub result_summary: Option<String>,
    #[serde(default)]
    pub navigate_hint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiVaultCredentialRequest {
    pub provider: String, // "cloudflare" | "porkbun" | "digitalocean" | "godaddy" | "ngrok"
    pub label: String,
    pub reason: String,
    pub needs_secret: bool,
    pub docs_hint: String,
    pub resolved: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiTokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub steps: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiMessageRecord {
    pub id: String,
    pub thread_id: String,
    pub role: String, // "user" | "assistant"
    pub content: String,
    pub tool_events: Vec<AiToolTraceItem>,
    pub pending_actions: Vec<AiPendingAction>,
    pub vault_request: Option<AiVaultCredentialRequest>,
    pub usage: Option<AiTokenUsage>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiActionDecision {
    pub action_id: String,
    pub approved: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiRunResult {
    pub thread_id: String,
    pub message: AiMessageRecord,
    pub refresh_targets: Vec<String>,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiStreamEvent {
    pub run_id: String,
    pub thread_id: String,
    pub kind: String, // "delta" | "tool_start" | "tool_done" | "approval_needed" | "vault_needed" | "status" | "done"
    pub text: Option<String>,
    pub tool_event: Option<AiToolTraceItem>,
    pub pending_actions: Option<Vec<AiPendingAction>>,
    pub vault_request: Option<AiVaultCredentialRequest>,
    pub refresh_targets: Option<Vec<String>>,
    pub usage: Option<AiTokenUsage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiConnectionTestResult {
    pub ok: bool,
    pub provider: String,
    pub model: String,
    pub latency_ms: u64,
    pub message: String,
}

// --- OTA Automatic Updates ---

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OtaUpdateState {
    pub status: String, // "idle" | "checking" | "up_to_date" | "available" | "downloading" | "ready" | "installing" | "error"
    pub current_version: String,
    pub latest_version: Option<String>,
    pub pub_date: Option<String>,
    pub release_url: String,
    pub changelog: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: f64,
    pub ota_signed: bool,
    pub auto_download: bool,
    pub last_checked_at: Option<String>,
    pub error: Option<String>,
    pub active_tasks_warning: Option<String>,
}

// --- Multi-Registrar DNS & Zero-Cloudflare Tunnels ---

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DnsProviderStatus {
    pub provider: String, // "porkbun" | "digitalocean" | "namecheap" | "godaddy"
    pub connected: bool,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderDnsRecord {
    pub id: String,
    pub provider: String,
    pub domain: String,
    pub record_type: String,
    pub name: String,
    pub content: String,
    pub ttl: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualDnsRecordRow {
    pub record_type: String,
    pub host: String,
    pub fqdn: String,
    pub value: String,
    pub ttl: String,
    pub purpose: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualDnsGuide {
    pub provider: String,
    pub provider_label: String,
    pub dashboard_url: String,
    pub access_mode: String,
    pub summary: String,
    pub steps: Vec<String>,
    pub ns_switch_tip: String,
    pub records: Vec<ManualDnsRecordRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalTunnelRecord {
    pub id: String,
    pub droplet_id: String,
    pub provider: String, // "tailscale_funnel" | "ngrok" | "pinggy" | "custom_relay" | "local_domain"
    pub name: String,
    pub custom_domain: Option<String>,
    pub public_url: String,
    pub cname_target: Option<String>,
    pub target_port: u16,
    pub status: String, // "connected" | "paused" | "pending_auth" | "pending_dns" | "error"
    pub service_name: String,
    pub notes: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TlsCertResult {
    pub domain: String,
    pub issued: bool,
    pub issuer: String,
    pub valid_until: Option<String>,
    pub auto_renew_enabled: bool,
    pub detail: String,
}

// --- v1.4 Mobile Companion Bridge & Cryptographic Device Pairing ---

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileBridgeConfig {
    pub enabled: bool,
    pub port: u16,
    pub bind_lan: bool,
    pub custom_public_url: String,
    pub relay_url: String,
    pub desktop_id: String,
    pub desktop_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileBridgeStatus {
    pub running: bool,
    pub port: u16,
    pub desktop_id: String,
    pub desktop_name: String,
    pub desktop_public_key_spki: String,
    pub lan_urls: Vec<String>,
    pub tailscale_url: Option<String>,
    pub custom_public_url: String,
    pub relay_url: String,
    pub relay_connected: bool,
    pub paired_count: usize,
    pub active_ws_clients: usize,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedMobileDevice {
    pub id: String,
    pub name: String,
    pub platform: String, // "ios" | "android" | "pwa"
    pub public_key_spki: String,
    pub scope: String, // "monitor" | "operator" | "admin"
    pub allow_ssh: bool,
    pub allow_destructive: bool,
    pub last_ip: Option<String>,
    pub last_seen_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobilePairingSessionInfo {
    pub session_id: String,
    pub pairing_url: String,
    pub fallback_urls: Vec<String>,
    pub scope: String,
    pub allow_ssh: bool,
    pub allow_destructive: bool,
    pub expires_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobilePairingApprovalPrompt {
    pub session_id: String,
    pub device_name: String,
    pub platform: String,
    pub sas_code: String,
    pub scope: String,
    pub allow_ssh: bool,
    pub allow_destructive: bool,
    pub remote_ip: String,
    pub expires_at: String,
}
