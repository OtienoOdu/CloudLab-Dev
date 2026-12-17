import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
import type {
  ActivityEvent,
  AiActionDecision,
  AiChatMessage,
  AiChatResponse,
  AiConfig,
  AiConnectionTestResult,
  AiMessageRecord,
  AiRunResult,
  AiStreamEvent,
  AiThreadRecord,
  AppSettings,
  CachedImageInfo,
  CloudFirewallRule,
  CloudflareDnsRecord,
  CloudflareTunnelRecord,
  CloudflareZoneInfo,
  CreateDeploymentRequest,
  CreateDropletRequest,
  CreateProjectRequest,
  DeploymentLogEvent,
  DeploymentRecord,
  DnsProviderStatus,
  DomainRecord,
  DomainVerificationResult,
  DoPreflightResult,
  Droplet,
  DropletStatusEvent,
  ExternalTunnelRecord,
  HostSystemInfo,
  ImageDownloadProgress,
  ImportPreviewResult,
  LearningProgressRecord,
  LessonValidationResult,
  ManualDnsGuide,
  MetricsSample,
  MobileBridgeConfig,
  MobileBridgeStatus,
  MobilePairingApprovalPrompt,
  MobilePairingSessionInfo,
  NginxConfigRequest,
  NginxValidationResult,
  OsImageDefinition,
  OtaUpdateState,
  PairedMobileDevice,
  PortForward,
  PreflightDiagnostics,
  ProjectDeploymentRecord,
  ProjectEnvVar,
  ProjectRecord,
  ProjectServiceConfig,
  ProviderDnsRecord,
  ProvisionLogEvent,
  ResourceValidationResult,
  SimulatedResource,
  SnapshotRecord,
  SshKeyRecord,
  TerminalOutputEvent,
  TerminalStatusEvent,
  TlsCertResult,
  TransferProgressEvent,
  UfwStatus,
  UpdateProjectSettingsRequest,
  VolumeRecord,
} from "@/types/cloudlab";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function formatApiError(err: unknown): string {
  if (typeof err === "string") return err;
  if (err && typeof err === "object" && "message" in err) {
    return String((err as { message: unknown }).message);
  }
  return "Unexpected desktop backend error";
}

function assertDesktop<T>(fn: () => Promise<T>): Promise<T> {
  if (!isTauriRuntime()) {
    return Promise.reject(
      new Error(
        "CloudLab Desktop runtime is required to communicate with VirtualBox and local Ubuntu VMs. Launch with `npm run tauri dev` or the Windows installer."
      )
    );
  }
  return fn();
}

export const api = {
  // Settings & Diagnostics
  getSettings: () => assertDesktop(() => invoke<AppSettings>("get_settings")),
  saveSettings: (settings: AppSettings) =>
    assertDesktop(() => invoke<AppSettings>("save_settings", { settings })),
  sendTestNotification: () =>
    assertDesktop(() => invoke<void>("send_test_notification")),
  getPreflightDiagnostics: () =>
    assertDesktop(() => invoke<PreflightDiagnostics>("get_preflight_diagnostics")),
  getHostSystemInfo: () =>
    assertDesktop(() => invoke<HostSystemInfo>("get_host_system_info")),
  validateAllocation: (vcpus: number, ramMb: number, diskGb: number) =>
    assertDesktop(() =>
      invoke<ResourceValidationResult>("validate_allocation", {
        vcpus,
        ramMb,
        diskGb,
      })
    ),

  // OS Images
  listOsImages: () => assertDesktop(() => invoke<OsImageDefinition[]>("list_os_images")),
  listCachedImages: () =>
    assertDesktop(() => invoke<CachedImageInfo[]>("list_cached_images")),
  downloadOsImage: (imageId: string) =>
    assertDesktop(() => invoke<CachedImageInfo>("download_os_image", { imageId })),
  deleteCachedImage: (imageId: string) =>
    assertDesktop(() => invoke<void>("delete_cached_image", { imageId })),

  // SSH Keys
  listSshKeys: () => assertDesktop(() => invoke<SshKeyRecord[]>("list_ssh_keys")),
  generateSshKey: (name: string) =>
    assertDesktop(() => invoke<SshKeyRecord>("generate_ssh_key", { name })),
  importSshKey: (name: string, publicKey: string) =>
    assertDesktop(() => invoke<SshKeyRecord>("import_ssh_key", { name, publicKey })),
  deleteSshKey: (id: string) =>
    assertDesktop(() => invoke<void>("delete_ssh_key", { id })),

  // Droplets
  listDroplets: () => assertDesktop(() => invoke<Droplet[]>("list_droplets")),
  syncDropletsState: () =>
    assertDesktop(() => invoke<Droplet[]>("sync_droplets_state")),
  createDroplet: (request: CreateDropletRequest) =>
    assertDesktop(() => invoke<Droplet>("create_droplet", { request })),
  cancelDropletProvisioning: (dropletId: string) =>
    assertDesktop(() => invoke<boolean>("cancel_droplet_provisioning", { dropletId })),
  startDroplet: (dropletId: string) =>
    assertDesktop(() => invoke<Droplet>("start_droplet", { dropletId })),
  stopDroplet: (dropletId: string, force = false) =>
    assertDesktop(() => invoke<Droplet>("stop_droplet", { dropletId, force })),
  rebootDroplet: (dropletId: string) =>
    assertDesktop(() => invoke<Droplet>("reboot_droplet", { dropletId })),
  resizeDroplet: (dropletId: string, vcpus: number, ramMb: number, planId: string) =>
    assertDesktop(() =>
      invoke<Droplet>("resize_droplet", { dropletId, vcpus, ramMb, planId })
    ),
  deleteDroplet: (dropletId: string) =>
    assertDesktop(() => invoke<void>("delete_droplet", { dropletId })),

  // Port Forwarding
  addPortForward: (
    dropletId: string,
    name: string,
    protocol: string,
    hostPort: number,
    guestPort: number
  ) =>
    assertDesktop(() =>
      invoke<PortForward>("add_port_forward", {
        dropletId,
        name,
        protocol,
        hostPort,
        guestPort,
      })
    ),
  removePortForward: (dropletId: string, ruleName: string) =>
    assertDesktop(() =>
      invoke<void>("remove_port_forward", { dropletId, ruleName })
    ),

  // Terminal PTY over SSH
  terminalOpen: (sessionId: string, dropletId: string, cols: number, rows: number) =>
    assertDesktop(() =>
      invoke<void>("terminal_open", { sessionId, dropletId, cols, rows })
    ),
  terminalWrite: (sessionId: string, data: string) =>
    assertDesktop(() => invoke<void>("terminal_write", { sessionId, data })),
  terminalResize: (sessionId: string, cols: number, rows: number) =>
    assertDesktop(() => invoke<void>("terminal_resize", { sessionId, cols, rows })),
  terminalClose: (sessionId: string) =>
    assertDesktop(() => invoke<void>("terminal_close", { sessionId })),

  // Deployments
  listDeployments: (dropletId?: string) =>
    assertDesktop(() =>
      invoke<DeploymentRecord[]>("list_deployments", {
        dropletId: dropletId ?? null,
      })
    ),
  createDeployment: (request: CreateDeploymentRequest) =>
    assertDesktop(() => invoke<DeploymentRecord>("create_deployment", { request })),
  deleteDeployment: (id: string) =>
    assertDesktop(() => invoke<void>("delete_deployment", { id })),

  // Monitoring
  collectDropletMetrics: (dropletId: string) =>
    assertDesktop(() => invoke<MetricsSample>("collect_droplet_metrics", { dropletId })),
  getMetricsHistory: (dropletId: string, limit = 60) =>
    assertDesktop(() =>
      invoke<MetricsSample[]>("get_metrics_history", { dropletId, limit })
    ),

  // Snapshots
  listSnapshots: (dropletId?: string) =>
    assertDesktop(() =>
      invoke<SnapshotRecord[]>("list_snapshots", { dropletId: dropletId ?? null })
    ),
  createSnapshot: (dropletId: string, name: string, description: string) =>
    assertDesktop(() =>
      invoke<SnapshotRecord[]>("create_snapshot", { dropletId, name, description })
    ),
  restoreSnapshot: (dropletId: string, snapshotUuid: string) =>
    assertDesktop(() =>
      invoke<void>("restore_snapshot", { dropletId, snapshotUuid })
    ),
  deleteSnapshot: (dropletId: string, snapshotUuid: string) =>
    assertDesktop(() =>
      invoke<SnapshotRecord[]>("delete_snapshot", { dropletId, snapshotUuid })
    ),

  // Firewalls (Real UFW + Simulated Cloud)
  getUfwStatus: (dropletId: string) =>
    assertDesktop(() => invoke<UfwStatus>("get_ufw_status", { dropletId })),
  manageUfwRule: (dropletId: string, action: string, target: string) =>
    assertDesktop(() =>
      invoke<UfwStatus>("manage_ufw_rule", { dropletId, action, target })
    ),
  listCloudFirewallRules: () =>
    assertDesktop(() => invoke<CloudFirewallRule[]>("list_cloud_firewall_rules")),
  addCloudFirewallRule: (payload: {
    dropletId: string | null;
    name: string;
    direction: string;
    protocol: string;
    portRange: string;
    sourceCidr: string;
    action: string;
  }) => assertDesktop(() => invoke<CloudFirewallRule>("add_cloud_firewall_rule", payload)),
  deleteCloudFirewallRule: (id: string) =>
    assertDesktop(() => invoke<void>("delete_cloud_firewall_rule", { id })),
  applyCloudRuleToUfw: (ruleId: string, dropletId: string) =>
    assertDesktop(() =>
      invoke<UfwStatus>("apply_cloud_rule_to_ufw", { ruleId, dropletId })
    ),

  // Volumes
  listVolumes: () => assertDesktop(() => invoke<VolumeRecord[]>("list_volumes")),
  createVolume: (name: string, sizeGb: number, dropletId: string | null) =>
    assertDesktop(() =>
      invoke<VolumeRecord>("create_volume", { name, sizeGb, dropletId })
    ),
  deleteVolume: (id: string) =>
    assertDesktop(() => invoke<void>("delete_volume", { id })),

  // Learning Lab & Challenges
  listLearningProgress: () =>
    assertDesktop(() => invoke<LearningProgressRecord[]>("list_learning_progress")),
  validateLearningItem: (
    dropletId: string,
    itemId: string,
    itemType: "lesson" | "challenge",
    elapsedSecs: number
  ) =>
    assertDesktop(() =>
      invoke<LessonValidationResult>("validate_learning_item", {
        dropletId,
        itemId,
        itemType,
        elapsedSecs,
      })
    ),
  injectBrokenServer: (dropletId: string) =>
    assertDesktop(() => invoke<string>("inject_broken_server", { dropletId })),

  // Simulated Cloud Infrastructure
  listSimulatedResources: (kind?: string) =>
    assertDesktop(() =>
      invoke<SimulatedResource[]>("list_simulated_resources", {
        kind: kind ?? null,
      })
    ),
  createSimulatedResource: (payload: {
    kind: string;
    name: string;
    region: string;
    targetDropletId: string | null;
    configJson: string;
    monthlyCost: number;
  }) =>
    assertDesktop(() => invoke<SimulatedResource>("create_simulated_resource", payload)),
  deleteSimulatedResource: (id: string) =>
    assertDesktop(() => invoke<void>("delete_simulated_resource", { id })),

  // Activity
  listActivities: (dropletId?: string, limit = 100) =>
    assertDesktop(() =>
      invoke<ActivityEvent[]>("list_activities", {
        dropletId: dropletId ?? null,
        limit,
      })
    ),

  // External browser opener — strictly restricts schemes to https:// or local http://127.0.0.1 / localhost
  openExternalUrl: async (url: string) => {
    const trimmed = url.trim();
    const allowed =
      trimmed.startsWith("https://") ||
      trimmed.startsWith("http://localhost") ||
      trimmed.startsWith("http://127.0.0.1");
    if (!allowed) {
      throw new Error("Blocked opening non-HTTPS / non-localhost external URL.");
    }
    if (isTauriRuntime()) {
      await openUrl(trimmed);
    } else {
      window.open(trimmed, "_blank", "noopener,noreferrer");
    }
  },

  // Native File & Folder Pickers
  pickZipFile: async (): Promise<string | null> => {
    if (!isTauriRuntime()) return null;
    const res = await openFileDialog({
      multiple: false,
      directory: false,
      filters: [{ name: "Project ZIP Archive", extensions: ["zip"] }],
    });
    return typeof res === "string" ? res : null;
  },
  pickProjectFolder: async (): Promise<string | null> => {
    if (!isTauriRuntime()) return null;
    const res = await openFileDialog({
      multiple: false,
      directory: true,
    });
    return typeof res === "string" ? res : null;
  },
  pickEnvFile: async (): Promise<string | null> => {
    if (!isTauriRuntime()) return null;
    const res = await openFileDialog({
      multiple: false,
      directory: false,
      title: "Select .env file (loaded directly into DPAPI vault)",
    });
    return typeof res === "string" ? res : null;
  },

  // v0.2 Projects, Stack Detection & Full-Stack Deployment
  previewZipProject: (zipPath: string, exclusions?: string[], maxArchiveMb?: number) =>
    assertDesktop(() =>
      invoke<ImportPreviewResult>("preview_zip_project", {
        zipPath,
        exclusions: exclusions ?? null,
        maxArchiveMb: maxArchiveMb ?? 500,
      })
    ),
  previewFolderProject: (folderPath: string, exclusions?: string[]) =>
    assertDesktop(() =>
      invoke<ImportPreviewResult>("preview_folder_project", {
        folderPath,
        exclusions: exclusions ?? null,
      })
    ),
  listProjects: () => assertDesktop(() => invoke<ProjectRecord[]>("list_projects")),
  createProject: (request: CreateProjectRequest) =>
    assertDesktop(() => invoke<ProjectRecord>("create_project", { request })),
  updateProjectServices: (projectId: string, services: ProjectServiceConfig[]) =>
    assertDesktop(() =>
      invoke<ProjectRecord>("update_project_services", { projectId, services })
    ),
  updateProjectSettings: (request: UpdateProjectSettingsRequest) =>
    assertDesktop(() => invoke<ProjectRecord>("update_project_settings", { request })),
  deleteProject: (id: string) => assertDesktop(() => invoke<void>("delete_project", { id })),
  listProjectEnvVars: (projectId: string, environment?: string) =>
    assertDesktop(() =>
      invoke<ProjectEnvVar[]>("list_project_env_vars", {
        projectId,
        environment: environment ?? null,
      })
    ),
  revealProjectEnvVar: (envVarId: string) =>
    assertDesktop(() => invoke<string>("reveal_project_env_var", { envVarId })),
  saveProjectEnvVars: (projectId: string, environment: string, vars: ProjectEnvVar[]) =>
    assertDesktop(() =>
      invoke<ProjectEnvVar[]>("save_project_env_vars", { projectId, environment, vars })
    ),
  deployProject: (projectId: string, dropletId: string, environment: string) =>
    assertDesktop(() =>
      invoke<ProjectDeploymentRecord>("deploy_project", {
        projectId,
        dropletId,
        environment,
      })
    ),
  cancelProjectDeployment: (deploymentId: string) =>
    assertDesktop(() => invoke<boolean>("cancel_project_deployment", { deploymentId })),
  runDoPreflightCheck: (dropletId: string, projectId?: string) =>
    assertDesktop(() =>
      invoke<DoPreflightResult>("run_do_preflight_check", {
        dropletId,
        projectId: projectId ?? null,
      })
    ),
  provisionSwapfile: (dropletId: string, sizeGb = 2) =>
    assertDesktop(() => invoke<string>("provision_swapfile", { dropletId, sizeGb })),
  testRebootRecovery: (dropletId: string) =>
    assertDesktop(() => invoke<DoPreflightResult>("test_reboot_recovery", { dropletId })),
  generateDoExportScript: (projectId: string) =>
    assertDesktop(() => invoke<string>("generate_do_export_script", { projectId })),
  applyVmSecurityHardening: (dropletId: string) =>
    assertDesktop(() => invoke<string>("apply_vm_security_hardening", { dropletId })),
  runPrebuildDoctor: (projectId: string) =>
    assertDesktop(() => invoke<Record<string, unknown>>("run_prebuild_doctor", { projectId })),
  listProjectDeployments: (projectId?: string) =>
    assertDesktop(() =>
      invoke<ProjectDeploymentRecord[]>("list_project_deployments", {
        projectId: projectId ?? null,
      })
    ),
  controlProjectService: (
    dropletId: string,
    projectSlug: string,
    serviceName: string,
    action: "start" | "stop" | "restart" | "logs" | "status"
  ) =>
    assertDesktop(() =>
      invoke<string>("control_project_service", {
        dropletId,
        projectSlug,
        serviceName,
        action,
      })
    ),
  previewNginxConfig: (request: NginxConfigRequest) =>
    assertDesktop(() => invoke<string>("preview_nginx_config", { request })),
  applyNginxConfig: (request: NginxConfigRequest) =>
    assertDesktop(() => invoke<NginxValidationResult>("apply_nginx_config", { request })),

  // v0.2 Domains, Cloudflare DNS & In-VM Tunnel
  saveCloudflareToken: (token: string) =>
    assertDesktop(() => invoke<string>("save_cloudflare_token", { token })),
  hasCloudflareToken: () =>
    assertDesktop(() => invoke<boolean>("has_cloudflare_token")),
  listCloudflareZones: () =>
    assertDesktop(() => invoke<CloudflareZoneInfo[]>("list_cloudflare_zones")),
  listCloudflareDns: (zoneId: string) =>
    assertDesktop(() => invoke<CloudflareDnsRecord[]>("list_cloudflare_dns", { zoneId })),
  upsertCloudflareDns: (
    zoneId: string,
    recordType: string,
    name: string,
    content: string,
    proxied: boolean
  ) =>
    assertDesktop(() =>
      invoke<CloudflareDnsRecord>("upsert_cloudflare_dns", {
        zoneId,
        recordType,
        name,
        content,
        proxied,
      })
    ),
  deleteCloudflareDns: (zoneId: string, recordId: string) =>
    assertDesktop(() =>
      invoke<void>("delete_cloudflare_dns", { zoneId, recordId })
    ),
  setupCloudflareTunnel: (
    dropletId: string,
    accountId: string,
    zoneId: string,
    tunnelName: string,
    hostnames: [string, number][]
  ) =>
    assertDesktop(() =>
      invoke<CloudflareTunnelRecord>("setup_cloudflare_tunnel", {
        dropletId,
        accountId,
        zoneId,
        tunnelName,
        hostnames,
      })
    ),
  listCloudflareTunnels: () =>
    assertDesktop(() => invoke<CloudflareTunnelRecord[]>("list_cloudflare_tunnels")),
  getTunnelLogs: (dropletId: string) =>
    assertDesktop(() => invoke<string>("get_tunnel_logs", { dropletId })),
  setCloudflareTunnelEnabled: (tunnelId: string, enabled: boolean) =>
    assertDesktop(() =>
      invoke<CloudflareTunnelRecord>("set_cloudflare_tunnel_enabled", { tunnelId, enabled })
    ),
  optimizeCloudflareZoneForCsp: (zoneId: string) =>
    assertDesktop(() =>
      invoke<{ zoneId: string; applied: string[]; warnings: string[]; rumNote: string }>(
        "optimize_cloudflare_zone_for_csp",
        { zoneId }
      )
    ),
  listDomains: () => assertDesktop(() => invoke<DomainRecord[]>("list_domains")),
  saveDomain: (domain: DomainRecord) =>
    assertDesktop(() => invoke<DomainRecord>("save_domain", { domain })),
  deleteDomain: (id: string) => assertDesktop(() => invoke<void>("delete_domain", { id })),
  verifyDomain: (domain: string, dropletId: string | null, accessMode: string) =>
    assertDesktop(() =>
      invoke<DomainVerificationResult>("verify_domain", {
        domain,
        dropletId,
        accessMode,
      })
    ),

  // v1.3 Hardened Native Tool-Calling AI Assistant
  getAiConfig: () => assertDesktop(() => invoke<AiConfig>("get_ai_config")),
  saveAiConfig: (
    provider: string,
    model: string,
    endpoint: string,
    apiKey: string | null,
    opts?: { localOnly?: boolean; autoApproveSafe?: boolean; maxSteps?: number }
  ) =>
    assertDesktop(() =>
      invoke<AiConfig>("save_ai_config", {
        provider,
        model,
        endpoint,
        apiKey,
        localOnly: opts?.localOnly ?? null,
        autoApproveSafe: opts?.autoApproveSafe ?? null,
        maxSteps: opts?.maxSteps ?? null,
      })
    ),
  deleteAiKey: (provider: string) =>
    assertDesktop(() => invoke<AiConfig>("delete_ai_key", { provider })),
  testAiConnection: () =>
    assertDesktop(() => invoke<AiConnectionTestResult>("test_ai_connection")),
  listAiThreads: () =>
    assertDesktop(() => invoke<AiThreadRecord[]>("list_ai_threads")),
  createAiThread: (title?: string) =>
    assertDesktop(() =>
      invoke<AiThreadRecord>("create_ai_thread", { title: title ?? null })
    ),
  deleteAiThread: (threadId: string) =>
    assertDesktop(() => invoke<void>("delete_ai_thread", { threadId })),
  listAiMessages: (threadId: string) =>
    assertDesktop(() =>
      invoke<AiMessageRecord[]>("list_ai_messages", { threadId })
    ),
  aiSendMessage: (threadId: string | null, message: string, runId: string) =>
    assertDesktop(() =>
      invoke<AiRunResult>("ai_send_message", { threadId, message, runId })
    ),
  aiResolveActions: (
    threadId: string,
    messageId: string,
    decisions: AiActionDecision[],
    runId: string
  ) =>
    assertDesktop(() =>
      invoke<AiRunResult>("ai_resolve_actions", {
        threadId,
        messageId,
        decisions,
        runId,
      })
    ),
  aiCancelRun: (runId: string) =>
    assertDesktop(() => invoke<boolean>("ai_cancel_run", { runId })),
  aiSaveProviderCredential: (params: {
    provider: string;
    token: string;
    secret?: string | null;
    threadId: string;
    messageId: string;
    runId: string;
  }) =>
    assertDesktop(() =>
      invoke<AiRunResult>("ai_save_provider_credential", {
        provider: params.provider,
        token: params.token,
        secret: params.secret ?? null,
        threadId: params.threadId,
        messageId: params.messageId,
        runId: params.runId,
      })
    ),
  aiChat: (messages: AiChatMessage[]) =>
    assertDesktop(() => invoke<AiChatResponse>("ai_chat", { messages })),
  executeAiAction: (tool: string, params: Record<string, unknown>) =>
    assertDesktop(() => invoke<string>("execute_ai_action", { tool, params })),
  getAgentBinaryPaths: () =>
    assertDesktop(() =>
      invoke<{
        mcpPath: string;
        cliPath: string;
        dbPath: string;
        mcpExists: boolean;
        cliExists: boolean;
      }>("get_agent_binary_paths")
    ),
  checkLatestRelease: () =>
    assertDesktop(() =>
      invoke<{
        currentVersion: string;
        latestVersion: string;
        updateAvailable: boolean;
        releaseUrl: string;
        notes: string;
      }>("check_latest_release")
    ),

  // v1.1 OTA Automatic Updates
  getOtaState: () => assertDesktop(() => invoke<OtaUpdateState>("get_ota_state")),
  checkForOtaUpdate: () => assertDesktop(() => invoke<OtaUpdateState>("check_for_ota_update")),
  downloadOtaUpdate: () => assertDesktop(() => invoke<OtaUpdateState>("download_ota_update")),
  installOtaUpdate: (force = false) =>
    assertDesktop(() => invoke<void>("install_ota_update", { force })),
  skipOtaVersion: (version: string) =>
    assertDesktop(() => invoke<OtaUpdateState>("skip_ota_version", { version })),

  // v1.1 Multi-Registrar DNS & Automated Let's Encrypt SSL
  listDnsProviderStatuses: () =>
    assertDesktop(() => invoke<DnsProviderStatus[]>("list_dns_provider_statuses")),
  saveDnsProviderCredentials: (provider: string, apiKey: string, apiSecret?: string | null) =>
    assertDesktop(() =>
      invoke<string>("save_dns_provider_credentials", {
        provider,
        apiKey,
        apiSecret: apiSecret ?? null,
      })
    ),
  listProviderDnsRecords: (provider: string, domain: string) =>
    assertDesktop(() =>
      invoke<ProviderDnsRecord[]>("list_provider_dns_records", { provider, domain })
    ),
  upsertProviderDnsRecord: (
    provider: string,
    domain: string,
    recordType: string,
    name: string,
    content: string,
    ttl?: number
  ) =>
    assertDesktop(() =>
      invoke<string>("upsert_provider_dns_record", {
        provider,
        domain,
        recordType,
        name,
        content,
        ttl: ttl ?? 600,
      })
    ),
  deleteProviderDnsRecord: (provider: string, domain: string, recordId: string) =>
    assertDesktop(() =>
      invoke<void>("delete_provider_dns_record", { provider, domain, recordId })
    ),
  buildManualDnsGuide: (
    provider: string,
    rootDomain: string,
    accessMode: string,
    hostnames: [string, number][],
    targetValue: string
  ) =>
    assertDesktop(() =>
      invoke<ManualDnsGuide>("build_manual_dns_guide", {
        provider,
        rootDomain,
        accessMode,
        hostnames,
        targetValue,
      })
    ),
  provisionDomainNginxAndSsl: (
    dropletId: string,
    rootDomain: string,
    hostnames: [string, number][],
    enableLetsEncrypt: boolean,
    certbotEmail?: string | null
  ) =>
    assertDesktop(() =>
      invoke<TlsCertResult>("provision_domain_nginx_and_ssl", {
        dropletId,
        rootDomain,
        hostnames,
        enableLetsEncrypt,
        certbotEmail: certbotEmail ?? null,
      })
    ),

  // v1.1 Zero-Cloudflare Tunnels & Local Custom Domains
  listExternalTunnels: () =>
    assertDesktop(() => invoke<ExternalTunnelRecord[]>("list_external_tunnels")),
  setupExternalTunnel: (params: {
    dropletId: string;
    provider: string;
    name: string;
    targetPort: number;
    customDomain?: string | null;
    authToken?: string | null;
    relayHost?: string | null;
    relayUser?: string | null;
    relayRemotePort?: number | null;
  }) =>
    assertDesktop(() => invoke<ExternalTunnelRecord>("setup_external_tunnel", params)),
  setExternalTunnelEnabled: (tunnelId: string, enabled: boolean) =>
    assertDesktop(() =>
      invoke<ExternalTunnelRecord>("set_external_tunnel_enabled", { tunnelId, enabled })
    ),
  deleteExternalTunnel: (tunnelId: string) =>
    assertDesktop(() => invoke<void>("delete_external_tunnel", { tunnelId })),
  getExternalTunnelLogs: (tunnelId: string) =>
    assertDesktop(() => invoke<string>("get_external_tunnel_logs", { tunnelId })),

  // v1.4 Mobile Companion Bridge
  getMobileBridgeConfig: () =>
    assertDesktop(() => invoke<MobileBridgeConfig>("get_mobile_bridge_config")),
  saveMobileBridgeConfig: (config: MobileBridgeConfig) =>
    assertDesktop(() => invoke<MobileBridgeStatus>("save_mobile_bridge_config", { config })),
  getMobileBridgeStatus: () =>
    assertDesktop(() => invoke<MobileBridgeStatus>("get_mobile_bridge_status")),
  createMobilePairingSession: (scope: string, allowSsh: boolean, allowDestructive: boolean) =>
    assertDesktop(() =>
      invoke<MobilePairingSessionInfo>("create_mobile_pairing_session", {
        scope,
        allowSsh,
        allowDestructive,
      })
    ),
  getPendingMobilePairing: () =>
    assertDesktop(() => invoke<MobilePairingApprovalPrompt | null>("get_pending_mobile_pairing")),
  resolveMobilePairing: (sessionId: string, approved: boolean) =>
    assertDesktop(() =>
      invoke<PairedMobileDevice | null>("resolve_mobile_pairing", { sessionId, approved })
    ),
  listPairedMobileDevices: () =>
    assertDesktop(() => invoke<PairedMobileDevice[]>("list_paired_mobile_devices")),
  updateMobileDevicePermissions: (
    deviceId: string,
    scope: string,
    allowSsh: boolean,
    allowDestructive: boolean
  ) =>
    assertDesktop(() =>
      invoke<PairedMobileDevice>("update_mobile_device_permissions", {
        deviceId,
        scope,
        allowSsh,
        allowDestructive,
      })
    ),
  revokeMobileDevice: (deviceId: string) =>
    assertDesktop(() => invoke<void>("revoke_mobile_device", { deviceId })),
};

export const events = {
  onDropletStatus: (cb: (e: DropletStatusEvent) => void): Promise<UnlistenFn> =>
    isTauriRuntime()
      ? listen<DropletStatusEvent>("droplet-status", (ev) => cb(ev.payload))
      : Promise.resolve(() => {}),
  onProvisionLog: (cb: (e: ProvisionLogEvent) => void): Promise<UnlistenFn> =>
    isTauriRuntime()
      ? listen<ProvisionLogEvent>("provision-log", (ev) => cb(ev.payload))
      : Promise.resolve(() => {}),
  onImageDownloadProgress: (
    cb: (e: ImageDownloadProgress) => void
  ): Promise<UnlistenFn> =>
    isTauriRuntime()
      ? listen<ImageDownloadProgress>("image-download-progress", (ev) =>
          cb(ev.payload)
        )
      : Promise.resolve(() => {}),
  onTerminalOutput: (cb: (e: TerminalOutputEvent) => void): Promise<UnlistenFn> =>
    isTauriRuntime()
      ? listen<TerminalOutputEvent>("terminal-output", (ev) => cb(ev.payload))
      : Promise.resolve(() => {}),
  onTerminalStatus: (cb: (e: TerminalStatusEvent) => void): Promise<UnlistenFn> =>
    isTauriRuntime()
      ? listen<TerminalStatusEvent>("terminal-status", (ev) => cb(ev.payload))
      : Promise.resolve(() => {}),
  onDeploymentLog: (cb: (e: DeploymentLogEvent) => void): Promise<UnlistenFn> =>
    isTauriRuntime()
      ? listen<DeploymentLogEvent>("deployment-log", (ev) => cb(ev.payload))
      : Promise.resolve(() => {}),
  onTransferProgress: (cb: (e: TransferProgressEvent) => void): Promise<UnlistenFn> =>
    isTauriRuntime()
      ? listen<TransferProgressEvent>("transfer-progress", (ev) => cb(ev.payload))
      : Promise.resolve(() => {}),
  onMetricsUpdated: (cb: (e: MetricsSample) => void): Promise<UnlistenFn> =>
    isTauriRuntime()
      ? listen<MetricsSample>("metrics-updated", (ev) => cb(ev.payload))
      : Promise.resolve(() => {}),
  onOtaUpdateState: (cb: (e: OtaUpdateState) => void): Promise<UnlistenFn> =>
    isTauriRuntime()
      ? listen<OtaUpdateState>("ota-update-state", (ev) => cb(ev.payload))
      : Promise.resolve(() => {}),
  onAiStreamEvent: (cb: (e: AiStreamEvent) => void): Promise<UnlistenFn> =>
    isTauriRuntime()
      ? listen<AiStreamEvent>("ai-stream-event", (ev) => cb(ev.payload))
      : Promise.resolve(() => {}),
  onMobilePairingRequest: (
    cb: (e: MobilePairingApprovalPrompt) => void
  ): Promise<UnlistenFn> =>
    isTauriRuntime()
      ? listen<MobilePairingApprovalPrompt>("mobile-pairing-request", (ev) => cb(ev.payload))
      : Promise.resolve(() => {}),
};
