export type DropletStatus =
  | "creating"
  | "downloading_image"
  | "provisioning"
  | "booting"
  | "waiting_for_ssh"
  | "installing_dependencies"
  | "running"
  | "stopped"
  | "rebooting"
  | "error"
  | "destroying";

export interface AppSettings {
  vboxManagePath: string;
  vmStorageDir: string;
  imageCacheDir: string;
  maxVmRamMb: number;
  maxVmCpus: number;
  maxVmDiskGb: number;
  maxActiveVms: number;
  monitoringIntervalSecs: number;
  theme: "dark" | "light" | string;
  terminalFontSize: number;
  notificationsEnabled: boolean;
  notificationSoundEnabled?: boolean;
  notifyOnlyWhenUnfocused?: boolean;
  autoCleanupFailed: boolean;
  onboardingCompleted: boolean;
  autoCheckUpdates?: boolean;
  autoDownloadUpdates?: boolean;
  skippedUpdateVersion?: string;
}

export interface HostSystemInfo {
  osName: string;
  osVersion: string;
  cpuBrand: string;
  physicalCores: number;
  logicalCpus: number;
  totalRamMb: number;
  availableRamMb: number;
  usedRamMb: number;
  storagePath: string;
  totalDiskGb: number;
  availableDiskGb: number;
  recommendedMaxVms: number;
}

export interface VirtualBoxStatus {
  installed: boolean;
  vboxManagePath: string | null;
  version: string | null;
  defaultMachineFolder: string | null;
  hwVirtualizationSupported: boolean | null;
  nestedPagingSupported: boolean | null;
  hostOnlyAdapters: string[];
  error: string | null;
}

export interface OsImageDefinition {
  id: string;
  name: string;
  family: string;
  version: string;
  arch: string;
  downloadUrl: string;
  sha256sumsUrl: string;
  filename: string;
  approxSizeMb: number;
  defaultUser: string;
  supported: boolean;
}

export interface CachedImageInfo {
  id: string;
  name: string;
  version: string;
  localVdiPath: string;
  sizeBytes: number;
  sha256: string;
  downloadedAt: string;
  verified: boolean;
}

export interface PreflightDiagnostics {
  host: HostSystemInfo;
  vbox: VirtualBoxStatus;
  cachedImages: CachedImageInfo[];
  canCreateVm: boolean;
  warnings: string[];
  blockers: string[];
}

export interface ImageDownloadProgress {
  imageId: string;
  stage: string;
  downloadedBytes: number;
  totalBytes: number;
  percent: number;
  message: string;
}

export interface PortForward {
  id: string;
  dropletId: string;
  name: string;
  protocol: string;
  hostIp: string;
  hostPort: number;
  guestPort: number;
}

export interface Droplet {
  id: string;
  name: string;
  vboxName: string;
  vboxUuid: string | null;
  region: string;
  osImageId: string;
  osLabel: string;
  planId: string;
  vcpus: number;
  ramMb: number;
  diskGb: number;
  status: DropletStatus;
  statusMessage: string | null;
  simulatedPublicIp: string;
  simulatedPrivateIp: string;
  sshUser: string;
  sshHost: string;
  sshPort: number;
  httpPort: number;
  httpsPort: number;
  sshKeyId: string | null;
  networkMode: string;
  hostOnlyEnabled: boolean;
  internalNetwork: string | null;
  monthlySimulatedCost: number;
  createdAt: string;
  updatedAt: string;
  portForwards: PortForward[];
}

export interface CustomPortSpec {
  name: string;
  protocol: string;
  hostPort: number;
  guestPort: number;
}

export interface CreateDropletRequest {
  name: string;
  region: string;
  osImageId: string;
  planId: string;
  vcpus: number;
  ramMb: number;
  diskGb: number;
  sshUser: string;
  sshKeyId: string | null;
  generateNewKey: boolean;
  importedPublicKey: string | null;
  importedKeyName: string | null;
  password: string | null;
  sshPort: number | null;
  httpPort: number | null;
  httpsPort: number | null;
  customPorts: CustomPortSpec[];
  hostOnlyEnabled: boolean;
  internalNetwork: string | null;
  preinstallDocker?: boolean;
}

export interface ResourceValidationResult {
  allowed: boolean;
  errors: string[];
  warnings: string[];
  totalAllocatedRamMb: number;
  totalAllocatedVcpus: number;
  hostRamPercentAfter: number;
  hostCpuPercentAfter: number;
}

export interface SshKeyRecord {
  id: string;
  name: string;
  fingerprint: string;
  publicKey: string;
  managedPrivateKey: boolean;
  createdAt: string;
}

export interface SnapshotRecord {
  id: string;
  dropletId: string;
  vboxSnapshotUuid: string;
  name: string;
  description: string;
  isCurrent: boolean;
  createdAt: string;
}

export interface DeploymentRecord {
  id: string;
  dropletId: string;
  dropletName: string;
  name: string;
  runtime: string;
  repoUrl: string;
  branch: string;
  buildCommand: string;
  startCommand: string;
  appPort: number;
  hostPort: number;
  envKeys: string[];
  status: string;
  healthUrl: string;
  lastError: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface CreateDeploymentRequest {
  dropletId: string;
  name: string;
  runtime: "node" | "python" | "docker" | "static";
  packageManager: string | null;
  repoUrl: string;
  branch: string;
  envVars: [string, string][];
  buildCommand: string;
  startCommand: string;
  appPort: number;
  hostPort: number | null;
}

export interface DeploymentLogEvent {
  deploymentId: string;
  stage: string;
  line: string;
  isError: boolean;
  timestamp: string;
}

export interface ProcessInfo {
  pid: number;
  command: string;
  cpuPercent: number;
  memPercent: number;
}

export interface MetricsSample {
  id: number | null;
  dropletId: string;
  timestamp: string;
  available: boolean;
  cpuPercent: number | null;
  memUsedMb: number | null;
  memTotalMb: number | null;
  diskUsedGb: number | null;
  diskTotalGb: number | null;
  netRxKbps: number | null;
  netTxKbps: number | null;
  uptimeSecs: number | null;
  load1m: number | null;
  load5m: number | null;
  load15m: number | null;
  processes: ProcessInfo[];
  reason: string | null;
}

export interface UfwRule {
  number: number;
  to: string;
  action: string;
  from: string;
}

export interface UfwStatus {
  active: boolean;
  rules: UfwRule[];
  raw: string;
}

export interface CloudFirewallRule {
  id: string;
  dropletId: string | null;
  name: string;
  direction: "inbound" | "outbound" | string;
  protocol: string;
  portRange: string;
  sourceCidr: string;
  action: "allow" | "deny" | string;
  appliedToUfw: boolean;
  createdAt: string;
}

export interface VolumeRecord {
  id: string;
  name: string;
  dropletId: string | null;
  sizeGb: number;
  filePath: string;
  filesystem: string;
  mountPath: string | null;
  realVdi: boolean;
  createdAt: string;
}

export interface ActivityEvent {
  id: string;
  dropletId: string | null;
  dropletName: string | null;
  eventType: string;
  severity: "info" | "success" | "warning" | "error" | string;
  title: string;
  details: string | null;
  createdAt: string;
}

export interface ProvisionLogEvent {
  dropletId: string;
  stage: string;
  message: string;
  timestamp: string;
}

export interface DropletStatusEvent {
  dropletId: string;
  status: DropletStatus;
  message: string | null;
}

export interface TerminalOutputEvent {
  sessionId: string;
  data: string;
}

export interface TerminalStatusEvent {
  sessionId: string;
  status: "connecting" | "connected" | "disconnected" | "error";
  message: string | null;
}

export interface ValidationCheckItem {
  label: string;
  passed: boolean;
  detail: string;
}

export interface LessonValidationResult {
  lessonId: string;
  passed: boolean;
  checks: ValidationCheckItem[];
}

export interface LearningProgressRecord {
  itemId: string;
  itemType: string;
  completed: boolean;
  score: number;
  elapsedSecs: number;
  completedAt: string | null;
}

export interface SimulatedResource {
  id: string;
  kind: string;
  name: string;
  region: string;
  targetDropletId: string | null;
  configJson: string;
  monthlyCost: number;
  createdAt: string;
}

export interface TerminalTab {
  sessionId: string;
  dropletId: string;
  dropletName: string;
  sshUser: string;
  sshPort: number;
  status: "connecting" | "connected" | "disconnected" | "error";
  statusMessage?: string;
}

// ==================== v0.2 Expansion Types ====================

export interface ImportFileEntry {
  path: string;
  sizeBytes: number;
  isDir: boolean;
}

export interface DetectedService {
  name: string;
  serviceType: string;
  framework: string;
  runtime: string;
  rootDir: string;
  installCommand: string;
  buildCommand: string;
  startCommand: string;
  outputDir: string;
  port: number;
  healthPath: string;
  deployMethod: string;
}

export interface ImportPreviewResult {
  suggestedName: string;
  sourceType: "zip" | "folder" | "git" | string;
  sourcePath: string;
  totalFiles: number;
  totalBytes: number;
  files: ImportFileEntry[];
  detectedServices: DetectedService[];
  detectedEnvKeys: string[];
  detectedFiles: string[];
  hasDockerCompose: boolean;
}

export interface ProjectServiceConfig {
  id: string;
  projectId: string;
  name: string;
  serviceType: string;
  framework: string;
  runtime: string;
  rootDir: string;
  installCommand: string;
  buildCommand: string;
  startCommand: string;
  outputDir: string;
  port: number;
  healthPath: string;
  deployMethod: string;
  routePath: string;
  status: string;
  sortOrder: number;
}

export interface ProjectEnvVar {
  id: string;
  projectId: string;
  serviceName: string | null;
  environment: "development" | "staging" | "production" | string;
  key: string;
  value: string;
  description: string;
  required: boolean;
  isSecret: boolean;
}

export interface ProjectRecord {
  id: string;
  name: string;
  slug: string;
  description: string;
  sourceType: string;
  sourcePath: string;
  gitUrl: string | null;
  gitBranch: string | null;
  gitCommit: string | null;
  targetDropletId: string | null;
  remoteBaseDir: string;
  exclusions: string[];
  composeFile: string;
  envFileName: string;
  proxyMode: "cloudlab_nginx" | "app_managed" | string;
  buildTimeoutSecs: number;
  status: string;
  lastDeployedAt: string | null;
  createdAt: string;
  updatedAt: string;
  services: ProjectServiceConfig[];
}

export interface CreateProjectRequest {
  name: string;
  description: string;
  sourceType: string;
  sourcePath: string;
  gitUrl: string | null;
  gitBranch: string | null;
  gitToken: string | null;
  targetDropletId: string | null;
  remoteBaseDir: string | null;
  exclusions: string[];
  composeFile?: string | null;
  envFileName?: string | null;
  proxyMode?: string | null;
  buildTimeoutSecs?: number | null;
  services: DetectedService[];
}

export interface UpdateProjectSettingsRequest {
  projectId: string;
  composeFile: string;
  envFileName: string;
  proxyMode: string;
  buildTimeoutSecs: number;
  exclusions: string[];
}

export interface DoPreflightCheckItem {
  id: string;
  label: string;
  status: "pass" | "warn" | "fail" | string;
  detail: string;
}

export interface DoPreflightResult {
  readyForDigitalocean: boolean;
  checks: DoPreflightCheckItem[];
  swapMb: number;
}

export interface TransferProgressEvent {
  projectId: string;
  totalFiles: number;
  transferredFiles: number;
  totalBytes: number;
  transferredBytes: number;
  currentFile: string;
  percent: number;
  stage: string;
}

export interface ProjectDeploymentRecord {
  id: string;
  projectId: string;
  dropletId: string;
  environment: string;
  status: string;
  stage: string;
  commitRef: string | null;
  diagnosis: string | null;
  errorMessage: string | null;
  startedAt: string;
  finishedAt: string | null;
}

export interface NginxRouteRule {
  path: string;
  targetType: "static" | "proxy" | string;
  targetValue: string;
  websocket: boolean;
}

export interface NginxConfigRequest {
  dropletId: string;
  siteName: string;
  serverNames: string[];
  listenPort: number;
  maxBodyMb: number;
  routes: NginxRouteRule[];
  rawOverride: string | null;
}

export interface NginxValidationResult {
  valid: boolean;
  applied: boolean;
  generatedConfig: string;
  testOutput: string;
  rolledBack: boolean;
}

export interface DomainRecord {
  id: string;
  domain: string;
  provider: string;
  accessMode: string;
  projectId: string | null;
  dropletId: string | null;
  zoneId: string | null;
  tunnelId: string | null;
  targetPort: number;
  sslStatus: string;
  dnsStatus: string;
  routesJson: string;
  createdAt: string;
}

export interface CloudflareZoneInfo {
  id: string;
  name: string;
  status: string;
  accountId: string;
  accountName: string;
}

export interface CloudflareDnsRecord {
  id: string;
  recordType: string;
  name: string;
  content: string;
  proxied: boolean;
  ttl: number;
}

export interface CloudflareTunnelRecord {
  id: string;
  dropletId: string;
  accountId: string;
  tunnelId: string;
  tunnelName: string;
  status: string;
  hostnamesJson: string;
  createdAt: string;
}

export interface DomainCheckItem {
  label: string;
  passed: boolean;
  detail: string;
}

export interface DomainVerificationResult {
  domain: string;
  allPassed: boolean;
  checks: DomainCheckItem[];
}

export interface AiConfig {
  provider:
    | "gemini"
    | "openai"
    | "anthropic"
    | "subq"
    | "openrouter"
    | "groq"
    | "ollama"
    | "openai_compatible"
    | string;
  model: string;
  endpoint: string;
  hasApiKey: boolean;
  keyPreview: string;
  localOnly: boolean;
  autoApproveSafe: boolean;
  maxSteps: number;
  configuredProviders: string[];
}

export interface AiChatMessage {
  role: "user" | "assistant";
  content: string;
}

export interface AiProposedAction {
  id: string;
  tool: string;
  summary: string;
  destructive: boolean;
  params: Record<string, unknown>;
}

export interface AiChatResponse {
  reply: string;
  proposedActions: AiProposedAction[];
}

export interface AiThreadRecord {
  id: string;
  title: string;
  provider: string;
  model: string;
  messageCount: number;
  createdAt: string;
  updatedAt: string;
}

export interface AiToolTraceItem {
  id: string;
  tool: string;
  label: string;
  category: string;
  risk: "read_only" | "mutating" | "destructive" | string;
  status: "running" | "success" | "error" | "rejected" | string;
  summary: string;
  durationMs: number;
  navigateHint?: string | null;
  refreshTargets?: string[];
}

export interface AiPendingAction {
  id: string;
  callId: string;
  tool: string;
  category: string;
  risk: "mutating" | "destructive" | string;
  title: string;
  detail: string;
  params: Record<string, unknown>;
  status: "pending" | "approved" | "rejected" | "executed" | "failed" | string;
  resultSummary?: string | null;
  navigateHint?: string | null;
}

export interface AiVaultCredentialRequest {
  provider: "cloudflare" | "porkbun" | "digitalocean" | "godaddy" | "ngrok" | string;
  label: string;
  reason: string;
  needsSecret: boolean;
  docsHint: string;
  resolved: boolean;
}

export interface AiTokenUsage {
  inputTokens: number;
  outputTokens: number;
  totalTokens: number;
  steps: number;
}

export interface AiMessageRecord {
  id: string;
  threadId: string;
  role: "user" | "assistant" | string;
  content: string;
  toolEvents: AiToolTraceItem[];
  pendingActions: AiPendingAction[];
  vaultRequest?: AiVaultCredentialRequest | null;
  usage?: AiTokenUsage | null;
  createdAt: string;
}

export interface AiActionDecision {
  actionId: string;
  approved: boolean;
}

export interface AiRunResult {
  threadId: string;
  message: AiMessageRecord;
  refreshTargets: string[];
  cancelled: boolean;
}

export interface AiStreamEvent {
  runId: string;
  threadId: string;
  kind:
    | "delta"
    | "step_reset"
    | "tool_start"
    | "tool_done"
    | "approval_needed"
    | "vault_needed"
    | "status"
    | "done"
    | string;
  text?: string | null;
  toolEvent?: AiToolTraceItem | null;
  pendingActions?: AiPendingAction[] | null;
  vaultRequest?: AiVaultCredentialRequest | null;
  refreshTargets?: string[] | null;
  usage?: AiTokenUsage | null;
}

export interface AiConnectionTestResult {
  ok: boolean;
  provider: string;
  model: string;
  latencyMs: number;
  message: string;
}

export interface OtaUpdateState {
  status: "idle" | "checking" | "up_to_date" | "available" | "downloading" | "ready" | "installing" | "error" | string;
  currentVersion: string;
  latestVersion: string | null;
  pubDate: string | null;
  releaseUrl: string;
  changelog: string;
  downloadedBytes: number;
  totalBytes: number | null;
  percent: number;
  otaSigned: boolean;
  autoDownload: boolean;
  lastCheckedAt: string | null;
  error: string | null;
  activeTasksWarning: string | null;
}

export interface DnsProviderStatus {
  provider: "porkbun" | "digitalocean" | "namecheap" | "godaddy" | string;
  connected: boolean;
  label: string;
}

export interface ProviderDnsRecord {
  id: string;
  provider: string;
  domain: string;
  recordType: string;
  name: string;
  content: string;
  ttl: number;
}

export interface ManualDnsRecordRow {
  recordType: string;
  host: string;
  fqdn: string;
  value: string;
  ttl: string;
  purpose: string;
}

export interface ManualDnsGuide {
  provider: string;
  providerLabel: string;
  dashboardUrl: string;
  accessMode: string;
  summary: string;
  steps: string[];
  nsSwitchTip: string;
  records: ManualDnsRecordRow[];
}

export interface ExternalTunnelRecord {
  id: string;
  dropletId: string;
  provider: "tailscale_funnel" | "ngrok" | "pinggy" | "custom_relay" | "local_domain" | string;
  name: string;
  customDomain: string | null;
  publicUrl: string;
  cnameTarget: string | null;
  targetPort: number;
  status: string;
  serviceName: string;
  notes: string;
  createdAt: string;
}

export interface TlsCertResult {
  domain: string;
  issued: boolean;
  issuer: string;
  validUntil: string | null;
  autoRenewEnabled: boolean;
  detail: string;
}

export interface MobileBridgeConfig {
  enabled: boolean;
  port: number;
  bindLan: boolean;
  customPublicUrl: string;
  relayUrl: string;
  desktopId: string;
  desktopName: string;
}

export interface MobileBridgeStatus {
  running: boolean;
  port: number;
  desktopId: string;
  desktopName: string;
  desktopPublicKeySpki: string;
  lanUrls: string[];
  tailscaleUrl: string | null;
  customPublicUrl: string;
  relayUrl: string;
  relayConnected: boolean;
  pairedCount: number;
  activeWsClients: number;
  lastError: string | null;
}

export interface PairedMobileDevice {
  id: string;
  name: string;
  platform: "ios" | "android" | "pwa" | string;
  publicKeySpki: string;
  scope: "monitor" | "operator" | "admin" | string;
  allowSsh: boolean;
  allowDestructive: boolean;
  lastIp: string | null;
  lastSeenAt: string | null;
  createdAt: string;
}

export interface MobilePairingSessionInfo {
  sessionId: string;
  pairingUrl: string;
  fallbackUrls: string[];
  scope: string;
  allowSsh: boolean;
  allowDestructive: boolean;
  expiresAt: string;
}

export interface MobilePairingApprovalPrompt {
  sessionId: string;
  deviceName: string;
  platform: string;
  sasCode: string;
  scope: string;
  allowSsh: boolean;
  allowDestructive: boolean;
  remoteIp: string;
  expiresAt: string;
}
