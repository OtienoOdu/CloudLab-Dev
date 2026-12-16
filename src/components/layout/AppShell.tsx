import React from "react";
import { NavLink, Outlet, useNavigate } from "react-router-dom";
import {
  Activity,
  AlertTriangle,
  Camera,
  Cpu,
  Download,
  FolderGit2,
  Globe,
  GraduationCap,
  HardDrive,
  HelpCircle,
  LayoutDashboard,
  Moon,
  Network,
  PauseCircle,
  Plus,
  RefreshCw,
  Rocket,
  Server,
  Settings,
  Shield,
  Sparkles,
  Sun,
  Terminal as TerminalIcon,
} from "lucide-react";
import { BrandLogo, Button, cn } from "@/components/ui/primitives";
import { AiChatPanel } from "@/components/ai/AiChatPanel";
import { UpdateDialog } from "@/components/updates/UpdateDialog";
import { api, events, formatApiError, isTauriRuntime } from "@/lib/tauri";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import type { CloudflareTunnelRecord, OtaUpdateState } from "@/types/cloudlab";

const NAV_GROUPS = [
  {
    label: "Infrastructure",
    items: [
      { to: "/", label: "Overview", icon: LayoutDashboard, end: true },
      { to: "/droplets", label: "Droplets", icon: Server },
      { to: "/networking", label: "Networking", icon: Network },
      { to: "/volumes", label: "Volumes", icon: HardDrive },
      { to: "/snapshots", label: "Snapshots", icon: Camera },
      { to: "/firewalls", label: "Firewalls", icon: Shield },
    ],
  },
  {
    label: "Deployment Center",
    items: [
      { to: "/deployments", label: "Deployments", icon: Rocket },
      { to: "/projects", label: "Projects", icon: FolderGit2 },
      { to: "/domains", label: "Domains & Tunnel", icon: Globe },
    ],
  },
  {
    label: "Practice & Tools",
    items: [
      { to: "/learning", label: "Learning Lab", icon: GraduationCap },
      { to: "/terminal", label: "Terminal", icon: TerminalIcon },
    ],
  },
  {
    label: "System",
    items: [
      { to: "/activity", label: "Activity", icon: Activity },
      { to: "/help", label: "Help & MCP", icon: HelpCircle },
      { to: "/settings", label: "Settings", icon: Settings },
    ],
  },
];

export function AppShell() {
  const navigate = useNavigate();
  const {
    desktopReady,
    diagnostics,
    droplets,
    terminalTabs,
    settings,
    setTheme,
    refreshDroplets,
    refreshDiagnostics,
    pushToast,
  } = useCloudLabStore();
  const [syncing, setSyncing] = React.useState(false);
  const [aiOpen, setAiOpen] = React.useState(false);
  const [liveTunnels, setLiveTunnels] = React.useState<CloudflareTunnelRecord[]>([]);
  const [pausingTunnel, setPausingTunnel] = React.useState(false);
  const [otaState, setOtaState] = React.useState<OtaUpdateState | null>(null);
  const [updateModalOpen, setUpdateModalOpen] = React.useState(false);

  React.useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    void api.getOtaState().then((st) => {
      if (active) setOtaState(st);
    }).catch(() => {});
    let unlisten: (() => void) | null = null;
    void events.onOtaUpdateState((st) => {
      if (!active) return;
      setOtaState(st);
    }).then((fn) => {
      if (active) unlisten = fn;
      else fn();
    });
    return () => {
      active = false;
      if (unlisten) unlisten();
    };
  }, []);

  const runningCount = droplets.filter((d) => d.status === "running").length;
  const isDark = (settings?.theme ?? "dark") !== "light";

  const refreshLiveTunnels = React.useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const all = await api.listCloudflareTunnels();
      setLiveTunnels(all.filter((t) => t.status === "connected"));
    } catch {
      // ignore
    }
  }, []);

  React.useEffect(() => {
    void refreshLiveTunnels();
    const id = window.setInterval(() => void refreshLiveTunnels(), 20000);
    return () => window.clearInterval(id);
  }, [refreshLiveTunnels]);

  React.useEffect(() => {
    if (liveTunnels.length === 0) return;
    const onBeforeUnload = (e: BeforeUnloadEvent) => {
      e.preventDefault();
      e.returnValue =
        "A public Cloudflare Tunnel is active. Closing CloudLab keeps your Ubuntu VM and public tunnel running in VirtualBox.";
    };
    window.addEventListener("beforeunload", onBeforeUnload);
    return () => window.removeEventListener("beforeunload", onBeforeUnload);
  }, [liveTunnels.length]);

  const handlePauseAllPublicTunnels = async () => {
    if (liveTunnels.length === 0) return;
    setPausingTunnel(true);
    try {
      await Promise.all(
        liveTunnels.map((t) => api.setCloudflareTunnelEnabled(t.id, false))
      );
      pushToast({
        title: "Public tunnel access paused",
        description: "Stopped cloudflared inside Ubuntu. Your local VM & apps remain running.",
        tone: "info",
      });
      await refreshLiveTunnels();
    } catch (e) {
      pushToast({ title: "Failed to pause tunnel", description: formatApiError(e), tone: "error" });
    } finally {
      setPausingTunnel(false);
    }
  };

  React.useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.ctrlKey && e.shiftKey && e.code === "KeyA") {
        e.preventDefault();
        setAiOpen((v) => !v);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const handleSync = async () => {
    setSyncing(true);
    await Promise.all([refreshDroplets(true), refreshDiagnostics()]);
    setSyncing(false);
  };

  return (
    <div className="flex h-screen w-screen overflow-hidden bg-canvas text-ink">
      {/* Persistent Desktop Sidebar */}
      <aside className="flex w-60 shrink-0 flex-col border-r border-border bg-surface">
        <div className="flex h-14 items-center justify-between border-b border-border px-4">
          <BrandLogo />
          <span className="font-mono text-[10px] text-ink-muted">
            v{otaState?.currentVersion ?? "1.1.0"}
          </span>
        </div>

        <nav className="flex-1 overflow-y-auto px-2.5 py-3 space-y-5">
          {NAV_GROUPS.map((group) => (
            <div key={group.label}>
              <div className="px-2.5 pb-1.5 text-[10px] font-semibold uppercase tracking-wider text-ink-muted">
                {group.label}
              </div>
              <div className="space-y-0.5">
                {group.items.map((item) => {
                  const Icon = item.icon;
                  const badge =
                    item.to === "/droplets" && droplets.length > 0
                      ? `${runningCount}/${droplets.length}`
                      : item.to === "/terminal" && terminalTabs.length > 0
                      ? String(terminalTabs.length)
                      : null;

                  return (
                    <NavLink
                      key={item.to}
                      to={item.to}
                      end={item.end}
                      className={({ isActive }) =>
                        cn(
                          "group flex items-center justify-between rounded-md px-2.5 py-1.5 text-[13px] font-medium transition-colors",
                          isActive
                            ? "bg-surface-subtle text-ink"
                            : "text-ink-secondary hover:bg-surface-elevated hover:text-ink"
                        )
                      }
                    >
                      <span className="flex items-center gap-2.5">
                        <Icon className="h-4 w-4 shrink-0" strokeWidth={1.75} />
                        {item.label}
                      </span>
                      {badge && (
                        <span className="font-mono text-[11px] text-ink-muted tabular-nums">
                          {badge}
                        </span>
                      )}
                    </NavLink>
                  );
                })}
              </div>
            </div>
          ))}
        </nav>

        {/* Local Virtualization & Host Health Footer */}
        <div className="border-t border-border bg-surface-elevated/50 p-3 text-[11px]">
          <div className="flex items-center justify-between">
            <span className="flex items-center gap-1.5 font-medium text-ink">
              <Cpu className="h-3.5 w-3.5 text-ink-secondary" />
              VirtualBox
            </span>
            {diagnostics?.vbox.installed ? (
              <span className="flex items-center gap-1.5 font-mono text-[10px] text-ink-secondary">
                <span className="h-1.5 w-1.5 rounded-full bg-emerald-500" />
                {diagnostics.vbox.version?.split("r")[0] ?? "Ready"}
              </span>
            ) : (
              <span className="font-mono text-[10px] text-ink-muted">
                {desktopReady ? "Not Found" : "Preview"}
              </span>
            )}
          </div>
          {diagnostics?.host ? (
            <div className="mt-2 space-y-1 text-ink-secondary tabular-nums">
              <div className="flex justify-between">
                <span>RAM Free</span>
                <span className="font-mono text-ink">
                  {(diagnostics.host.availableRamMb / 1024).toFixed(1)} /{" "}
                  {(diagnostics.host.totalRamMb / 1024).toFixed(0)} GB
                </span>
              </div>
              <div className="flex justify-between">
                <span>Disk Free</span>
                <span className="font-mono text-ink">
                  {diagnostics.host.availableDiskGb} GB
                </span>
              </div>
            </div>
          ) : (
            <div className="mt-1.5 text-[10px] leading-snug text-ink-muted">
              {desktopReady
                ? "Inspecting local host..."
                : "Run via Tauri Desktop for local VirtualBox control."}
            </div>
          )}
        </div>
      </aside>

      {/* Main Content + Docked Ask AI Panel */}
      <div className="flex min-w-0 flex-1 flex-col overflow-hidden">
        {/* Top Desktop Action Bar */}
        <header className="flex h-14 shrink-0 items-center justify-between border-b border-border bg-surface px-6">
          <div className="flex items-center gap-3">
            {!desktopReady && (
              <div className="flex items-center gap-2 text-xs text-ink-secondary">
                <AlertTriangle className="h-3.5 w-3.5 text-amber-500 shrink-0" />
                <span>Browser Preview Mode — launch native app for VirtualBox & SSH.</span>
              </div>
            )}
            {desktopReady && diagnostics && !diagnostics.vbox.installed && (
              <button
                onClick={() => navigate("/onboarding")}
                className="flex items-center gap-2 text-xs text-red-500 hover:underline"
              >
                <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                <span>VirtualBox not detected — Open Setup Wizard</span>
              </button>
            )}
            {desktopReady && liveTunnels.length > 0 && (
              <div className="flex items-center gap-2 rounded-md border border-border-strong bg-surface-elevated px-2.5 py-1 text-xs">
                <span className="h-2 w-2 rounded-full bg-amber-500 shrink-0" />
                <button
                  onClick={() => navigate("/domains")}
                  className="font-medium text-ink hover:underline"
                  title="Local VM exposed publicly over Cloudflare Tunnel"
                >
                  {liveTunnels.length} Public Tunnel Live
                </button>
                <button
                  onClick={() => void handlePauseAllPublicTunnels()}
                  disabled={pausingTunnel}
                  className="inline-flex items-center gap-1 rounded border border-border px-1.5 py-0.5 text-[11px] text-red-500 hover:bg-surface-subtle disabled:opacity-50"
                  title="Stop cloudflared immediately without stopping your VM"
                >
                  <PauseCircle className="h-3 w-3" />
                  {pausingTunnel ? "Pausing..." : "Pause Public"}
                </button>
              </div>
            )}
          </div>

          <div className="flex items-center gap-2">
            {otaState &&
              (otaState.status === "available" ||
                otaState.status === "downloading" ||
                otaState.status === "ready") && (
                <button
                  type="button"
                  onClick={() => setUpdateModalOpen(true)}
                  className="inline-flex items-center gap-1.5 rounded-md border border-border-strong bg-surface-elevated px-2.5 py-1 text-xs font-medium text-ink hover:bg-surface-subtle"
                  title="View changelog and install CloudLab update"
                >
                  <Download className="h-3.5 w-3.5 text-emerald-500" />
                  {otaState.status === "downloading"
                    ? `Downloading v${otaState.latestVersion ?? ""} (${otaState.percent.toFixed(0)}%)`
                    : otaState.status === "ready"
                    ? `Restart to Update v${otaState.latestVersion ?? ""}`
                    : `Update v${otaState.latestVersion ?? ""}`}
                </button>
              )}
            <Button
              variant="ghost"
              size="sm"
              onClick={handleSync}
              loading={syncing}
              title="Sync VirtualBox VM states"
            >
              <RefreshCw className="h-3.5 w-3.5" />
              Sync VMs
            </Button>
            <Button
              variant={aiOpen ? "secondary" : "outline"}
              size="sm"
              onClick={() => setAiOpen((v) => !v)}
              title="Toggle Ask AI Assistant (Ctrl+Shift+A)"
            >
              <Sparkles className="h-3.5 w-3.5" />
              Ask AI
            </Button>
            <Button
              variant="ghost"
              size="sm"
              onClick={() => void setTheme(isDark ? "light" : "dark")}
              title={isDark ? "Switch to light theme" : "Switch to dark theme"}
            >
              {isDark ? <Sun className="h-3.5 w-3.5" /> : <Moon className="h-3.5 w-3.5" />}
            </Button>
            <Button
              variant="primary"
              size="sm"
              onClick={() => navigate("/droplets/new")}
            >
              <Plus className="h-3.5 w-3.5" />
              Create Droplet
            </Button>
          </div>
        </header>

        <div className="flex min-h-0 flex-1 overflow-hidden">
          <main className="min-w-0 flex-1 overflow-y-auto p-6">
            <Outlet />
          </main>
          <AiChatPanel open={aiOpen} onClose={() => setAiOpen(false)} />
        </div>
      </div>

      {otaState && (
        <UpdateDialog
          open={updateModalOpen}
          state={otaState}
          onClose={() => setUpdateModalOpen(false)}
          onStateChange={setOtaState}
          onNotify={(title, description, tone) =>
            pushToast({ title, description, tone: tone ?? "info" })
          }
        />
      )}
    </div>
  );
}
