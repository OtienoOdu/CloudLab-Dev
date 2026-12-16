import { create } from "zustand";
import { api, formatApiError, isTauriRuntime } from "@/lib/tauri";
import type {
  ActivityEvent,
  AppSettings,
  CachedImageInfo,
  DeploymentLogEvent,
  DeploymentRecord,
  Droplet,
  DropletStatus,
  ImageDownloadProgress,
  LearningProgressRecord,
  OsImageDefinition,
  PreflightDiagnostics,
  ProvisionLogEvent,
  SshKeyRecord,
  TerminalTab,
} from "@/types/cloudlab";

export interface ToastItem {
  id: string;
  title: string;
  description?: string;
  tone: "info" | "success" | "warning" | "error";
}

interface CloudLabState {
  desktopReady: boolean;
  initialized: boolean;
  loading: boolean;
  settings: AppSettings | null;
  diagnostics: PreflightDiagnostics | null;
  osImages: OsImageDefinition[];
  cachedImages: CachedImageInfo[];
  droplets: Droplet[];
  sshKeys: SshKeyRecord[];
  deployments: DeploymentRecord[];
  activities: ActivityEvent[];
  learningProgress: LearningProgressRecord[];
  terminalTabs: TerminalTab[];
  activeTerminalSessionId: string | null;
  provisionLogs: Record<string, ProvisionLogEvent[]>;
  deploymentLogs: Record<string, DeploymentLogEvent[]>;
  imageProgress: Record<string, ImageDownloadProgress>;
  toasts: ToastItem[];
  aiMutationTick: Record<string, number>;

  bootstrap: () => Promise<void>;
  notifyAiRefreshTargets: (targets: string[]) => Promise<void>;
  refreshDroplets: (syncVbox?: boolean) => Promise<void>;
  refreshDiagnostics: () => Promise<void>;
  refreshActivities: () => Promise<void>;
  refreshDeployments: () => Promise<void>;
  refreshSshKeys: () => Promise<void>;
  refreshLearningProgress: () => Promise<void>;
  updateSettings: (next: AppSettings) => Promise<void>;
  setTheme: (theme: "dark" | "light") => Promise<void>;

  handleDropletStatusEvent: (dropletId: string, status: DropletStatus, message: string | null) => void;
  appendProvisionLog: (ev: ProvisionLogEvent) => void;
  appendDeploymentLog: (ev: DeploymentLogEvent) => void;
  setImageProgress: (ev: ImageDownloadProgress) => void;

  openTerminalTab: (droplet: Droplet) => string;
  closeTerminalTab: (sessionId: string) => void;
  setActiveTerminalTab: (sessionId: string) => void;
  updateTerminalTabStatus: (
    sessionId: string,
    status: TerminalTab["status"],
    message?: string | null
  ) => void;

  pushToast: (toast: Omit<ToastItem, "id">) => void;
  dismissToast: (id: string) => void;
}

const FALLBACK_SETTINGS: AppSettings = {
  vboxManagePath: "C:\\Program Files\\Oracle\\VirtualBox\\VBoxManage.exe",
  vmStorageDir: "C:\\Users\\<user>\\AppData\\Local\\CloudLab\\vms",
  imageCacheDir: "C:\\Users\\<user>\\AppData\\Local\\CloudLab\\images",
  maxVmRamMb: 8192,
  maxVmCpus: 4,
  maxVmDiskGb: 100,
  maxActiveVms: 3,
  monitoringIntervalSecs: 10,
  theme: "dark",
  terminalFontSize: 13,
  notificationsEnabled: true,
  autoCleanupFailed: true,
  onboardingCompleted: true,
};

const FALLBACK_IMAGES: OsImageDefinition[] = [
  {
    id: "ubuntu-24.04",
    name: "Ubuntu Server 24.04 LTS (Noble Numbat)",
    family: "ubuntu",
    version: "24.04 LTS",
    arch: "amd64",
    downloadUrl: "https://cloud-images.ubuntu.com/noble/current/noble-server-cloudimg-amd64.vmdk",
    sha256sumsUrl: "https://cloud-images.ubuntu.com/noble/current/SHA256SUMS",
    filename: "noble-server-cloudimg-amd64.vmdk",
    approxSizeMb: 620,
    defaultUser: "ubuntu",
    supported: true,
  },
  {
    id: "ubuntu-22.04",
    name: "Ubuntu Server 22.04 LTS (Jammy Jellyfish)",
    family: "ubuntu",
    version: "22.04 LTS",
    arch: "amd64",
    downloadUrl: "https://cloud-images.ubuntu.com/jammy/current/jammy-server-cloudimg-amd64.vmdk",
    sha256sumsUrl: "https://cloud-images.ubuntu.com/jammy/current/SHA256SUMS",
    filename: "jammy-server-cloudimg-amd64.vmdk",
    approxSizeMb: 660,
    defaultUser: "ubuntu",
    supported: true,
  },
];

function applyDomTheme(theme: string) {
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  if (theme === "light") {
    root.classList.remove("dark");
  } else {
    root.classList.add("dark");
  }
}

export const useCloudLabStore = create<CloudLabState>((set, get) => ({
  desktopReady: isTauriRuntime(),
  initialized: false,
  loading: false,
  settings: null,
  diagnostics: null,
  osImages: FALLBACK_IMAGES,
  cachedImages: [],
  droplets: [],
  sshKeys: [],
  deployments: [],
  activities: [],
  learningProgress: [],
  terminalTabs: [],
  activeTerminalSessionId: null,
  provisionLogs: {},
  deploymentLogs: {},
  imageProgress: {},
  toasts: [],
  aiMutationTick: {},

  notifyAiRefreshTargets: async (targets: string[]) => {
    if (!targets.length) return;
    const setTargets = new Set(targets);
    set((s) => {
      const next = { ...s.aiMutationTick };
      for (const t of setTargets) {
        next[t] = (next[t] ?? 0) + 1;
      }
      next["all"] = (next["all"] ?? 0) + 1;
      return { aiMutationTick: next };
    });
    const jobs: Promise<void>[] = [];
    if (setTargets.has("droplets")) jobs.push(get().refreshDroplets(false));
    if (setTargets.has("diagnostics")) jobs.push(get().refreshDiagnostics());
    if (setTargets.has("activities")) jobs.push(get().refreshActivities());
    if (setTargets.has("deployments")) jobs.push(get().refreshDeployments());
    if (setTargets.has("sshKeys")) jobs.push(get().refreshSshKeys());
    if (setTargets.has("learning")) jobs.push(get().refreshLearningProgress());
    await Promise.all(jobs);
  },

  bootstrap: async () => {
    if (!isTauriRuntime()) {
      applyDomTheme("dark");
      set({
        desktopReady: false,
        initialized: true,
        settings: FALLBACK_SETTINGS,
        osImages: FALLBACK_IMAGES,
      });
      return;
    }

    set({ loading: true });
    try {
      const [
        settings,
        diagnostics,
        osImages,
        cachedImages,
        droplets,
        sshKeys,
        deployments,
        activities,
        learningProgress,
      ] = await Promise.all([
        api.getSettings(),
        api.getPreflightDiagnostics(),
        api.listOsImages(),
        api.listCachedImages(),
        api.syncDropletsState(),
        api.listSshKeys(),
        api.listDeployments(),
        api.listActivities(undefined, 100),
        api.listLearningProgress(),
      ]);

      applyDomTheme(settings.theme);
      set({
        desktopReady: true,
        initialized: true,
        loading: false,
        settings,
        diagnostics,
        osImages,
        cachedImages,
        droplets,
        sshKeys,
        deployments,
        activities,
        learningProgress,
      });
    } catch (err) {
      set({ loading: false, initialized: true });
      get().pushToast({
        title: "Initialization failed",
        description: formatApiError(err),
        tone: "error",
      });
    }
  },

  refreshDroplets: async (syncVbox = false) => {
    if (!isTauriRuntime()) return;
    try {
      const droplets = syncVbox
        ? await api.syncDropletsState()
        : await api.listDroplets();
      set({ droplets });
    } catch (err) {
      get().pushToast({
        title: "Failed to refresh Droplets",
        description: formatApiError(err),
        tone: "error",
      });
    }
  },

  refreshDiagnostics: async () => {
    if (!isTauriRuntime()) return;
    try {
      const [diagnostics, cachedImages] = await Promise.all([
        api.getPreflightDiagnostics(),
        api.listCachedImages(),
      ]);
      set({ diagnostics, cachedImages });
    } catch {
      // ignore transient error
    }
  },

  refreshActivities: async () => {
    if (!isTauriRuntime()) return;
    try {
      const activities = await api.listActivities(undefined, 120);
      set({ activities });
    } catch {
      // ignore
    }
  },

  refreshDeployments: async () => {
    if (!isTauriRuntime()) return;
    try {
      const deployments = await api.listDeployments();
      set({ deployments });
    } catch {
      // ignore
    }
  },

  refreshSshKeys: async () => {
    if (!isTauriRuntime()) return;
    try {
      const sshKeys = await api.listSshKeys();
      set({ sshKeys });
    } catch {
      // ignore
    }
  },

  refreshLearningProgress: async () => {
    if (!isTauriRuntime()) return;
    try {
      const learningProgress = await api.listLearningProgress();
      set({ learningProgress });
    } catch {
      // ignore
    }
  },

  updateSettings: async (next: AppSettings) => {
    applyDomTheme(next.theme);
    if (!isTauriRuntime()) {
      set({ settings: next });
      return;
    }
    const saved = await api.saveSettings(next);
    set({ settings: saved });
    await get().refreshDiagnostics();
  },

  setTheme: async (theme: "dark" | "light") => {
    const current = get().settings ?? FALLBACK_SETTINGS;
    applyDomTheme(theme);
    set({ settings: { ...current, theme } });
    if (isTauriRuntime()) {
      try {
        await api.saveSettings({ ...current, theme });
      } catch {
        // non-fatal
      }
    }
  },

  handleDropletStatusEvent: (dropletId, status, message) => {
    set((s) => ({
      droplets: s.droplets.map((d) =>
        d.id === dropletId ? { ...d, status, statusMessage: message } : d
      ),
    }));
    if (status === "running" || status === "error" || status === "stopped") {
      void get().refreshActivities();
      void get().refreshDroplets(false);
    }
  },

  appendProvisionLog: (ev) => {
    set((s) => ({
      provisionLogs: {
        ...s.provisionLogs,
        [ev.dropletId]: [...(s.provisionLogs[ev.dropletId] ?? []), ev].slice(-200),
      },
    }));
  },

  appendDeploymentLog: (ev) => {
    set((s) => ({
      deploymentLogs: {
        ...s.deploymentLogs,
        [ev.deploymentId]: [...(s.deploymentLogs[ev.deploymentId] ?? []), ev].slice(-300),
      },
    }));
    if (ev.stage === "ready" || ev.stage === "failed") {
      void get().refreshDeployments();
      void get().refreshActivities();
    }
  },

  setImageProgress: (ev) => {
    set((s) => ({
      imageProgress: { ...s.imageProgress, [ev.imageId]: ev },
    }));
    if (ev.stage === "ready") {
      void get().refreshDiagnostics();
    }
  },

  openTerminalTab: (droplet) => {
    const sessionId = `term-${droplet.id}-${Date.now().toString(36)}`;
    const tab: TerminalTab = {
      sessionId,
      dropletId: droplet.id,
      dropletName: droplet.name,
      sshUser: droplet.sshUser,
      sshPort: droplet.sshPort,
      status: "connecting",
    };
    set((s) => ({
      terminalTabs: [...s.terminalTabs, tab],
      activeTerminalSessionId: sessionId,
    }));
    return sessionId;
  },

  closeTerminalTab: (sessionId) => {
    if (isTauriRuntime()) {
      void api.terminalClose(sessionId).catch(() => {});
    }
    set((s) => {
      const remaining = s.terminalTabs.filter((t) => t.sessionId !== sessionId);
      const nextActive =
        s.activeTerminalSessionId === sessionId
          ? remaining[remaining.length - 1]?.sessionId ?? null
          : s.activeTerminalSessionId;
      return { terminalTabs: remaining, activeTerminalSessionId: nextActive };
    });
  },

  setActiveTerminalTab: (sessionId) => set({ activeTerminalSessionId: sessionId }),

  updateTerminalTabStatus: (sessionId, status, message) => {
    set((s) => ({
      terminalTabs: s.terminalTabs.map((t) =>
        t.sessionId === sessionId
          ? { ...t, status, statusMessage: message ?? undefined }
          : t
      ),
    }));
  },

  pushToast: (toast) => {
    const id = `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    set((s) => ({ toasts: [...s.toasts, { ...toast, id }].slice(-4) }));
    setTimeout(() => {
      get().dismissToast(id);
    }, 5500);
  },

  dismissToast: (id) =>
    set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) })),
}));
