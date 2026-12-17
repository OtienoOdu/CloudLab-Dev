import React from "react";
import { useNavigate, useParams } from "react-router-dom";
import {
  Activity,
  ArrowLeft,
  Camera,
  Cpu,
  ExternalLink,
  HardDrive,
  Network,
  Play,
  Plus,
  Power,
  RefreshCw,
  RotateCcw,
  RotateCw,
  Shield,
  Square,
  Terminal as TerminalIcon,
  Trash2,
  XCircle,
} from "lucide-react";
import {
  Area,
  AreaChart,
  CartesianGrid,
  ResponsiveContainer,
  Tooltip,
  XAxis,
  YAxis,
} from "recharts";
import {
  Button,
  Card,
  ConfirmDialog,
  DropletStatusBadge,
  ScopeBadge,
  cn,
  formatUptime,
} from "@/components/ui/primitives";
import { XTermSession } from "@/components/terminal/XTermSession";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import { api, events, formatApiError, isTauriRuntime } from "@/lib/tauri";
import type { ActivityEvent, MetricsSample, SnapshotRecord, UfwStatus } from "@/types/cloudlab";

type TabId =
  | "overview"
  | "console"
  | "monitoring"
  | "networking"
  | "storage"
  | "security"
  | "snapshots"
  | "activity";

const TABS: { id: TabId; label: string }[] = [
  { id: "overview", label: "Overview" },
  { id: "console", label: "Console" },
  { id: "monitoring", label: "Monitoring" },
  { id: "networking", label: "Networking" },
  { id: "storage", label: "Storage" },
  { id: "security", label: "Security" },
  { id: "snapshots", label: "Snapshots" },
  { id: "activity", label: "Activity" },
];

export function DropletDetailPage() {
  const { id } = useParams<{ id: string }>();
  const navigate = useNavigate();
  const { droplets, provisionLogs, refreshDroplets, pushToast } = useCloudLabStore();

  const droplet = droplets.find((d) => d.id === id);
  const [tab, setTab] = React.useState<TabId>("overview");
  const [busyAction, setBusyAction] = React.useState<string | null>(null);
  const [confirmDelete, setConfirmDelete] = React.useState(false);
  const [confirmPowerOff, setConfirmPowerOff] = React.useState(false);

  // Embedded terminal session id scoped to this detail page
  const [consoleSessionId] = React.useState(() => `detail-${id}-${Date.now().toString(36)}`);

  // Monitoring state
  const [metrics, setMetrics] = React.useState<MetricsSample[]>([]);
  const [latestMetric, setLatestMetric] = React.useState<MetricsSample | null>(null);
  const [loadingMetrics, setLoadingMetrics] = React.useState(false);

  // Port forward form
  const [pfName, setPfName] = React.useState("app");
  const [pfHostPort, setPfHostPort] = React.useState("3000");
  const [pfGuestPort, setPfGuestPort] = React.useState("3000");

  // Snapshots
  const [snapshots, setSnapshots] = React.useState<SnapshotRecord[]>([]);
  const [snapName, setSnapName] = React.useState("");
  const [snapDesc, setSnapDesc] = React.useState("");

  // UFW
  const [ufw, setUfw] = React.useState<UfwStatus | null>(null);
  const [ufwPort, setUfwPort] = React.useState("80/tcp");

  // Resize
  const [resizeCpus, setResizeCpus] = React.useState(droplet?.vcpus ?? 1);
  const [resizeRamMb, setResizeRamMb] = React.useState(droplet?.ramMb ?? 2048);

  // Droplet Activities
  const [eventsList, setEventsList] = React.useState<ActivityEvent[]>([]);

  React.useEffect(() => {
    if (droplet) {
      setResizeCpus(droplet.vcpus);
      setResizeRamMb(droplet.ramMb);
    }
  }, [droplet?.id, droplet?.vcpus, droplet?.ramMb]);

  const loadMonitoring = React.useCallback(async () => {
    if (!id || !isTauriRuntime()) return;
    setLoadingMetrics(true);
    try {
      const [sample, history] = await Promise.all([
        api.collectDropletMetrics(id),
        api.getMetricsHistory(id, 45),
      ]);
      setLatestMetric(sample);
      setMetrics(history);
    } catch {
      // ignore
    } finally {
      setLoadingMetrics(false);
    }
  }, [id]);

  const loadSnapshots = React.useCallback(async () => {
    if (!id || !isTauriRuntime()) return;
    try {
      setSnapshots(await api.listSnapshots(id));
    } catch {
      // ignore
    }
  }, [id]);

  const loadUfw = React.useCallback(async () => {
    if (!id || !isTauriRuntime() || droplet?.status !== "running") return;
    try {
      setUfw(await api.getUfwStatus(id));
    } catch {
      // ignore
    }
  }, [id, droplet?.status]);

  const loadActivities = React.useCallback(async () => {
    if (!id || !isTauriRuntime()) return;
    try {
      setEventsList(await api.listActivities(id, 60));
    } catch {
      // ignore
    }
  }, [id]);

  React.useEffect(() => {
    if (tab === "monitoring") {
      // Load existing history on mount, then subscribe to live backend telemetry events
      // (eliminates duplicate 10s SSH handshakes while keeping charts live!)
      void (async () => {
        if (!id || !isTauriRuntime()) return;
        try {
          const history = await api.getMetricsHistory(id, 45);
          setMetrics(history);
          if (history.length > 0) {
            setLatestMetric(history[history.length - 1]);
          } else {
            await loadMonitoring();
          }
        } catch {
          // ignore
        }
      })();
      let unsub: (() => void) | null = null;
      void events
        .onMetricsUpdated((sample) => {
          if (sample.dropletId === id) {
            setLatestMetric(sample);
            setMetrics((prev) => [...prev.slice(-44), sample]);
          }
        })
        .then((u) => {
          unsub = u;
        });
      return () => {
        if (unsub) unsub();
      };
    }
    if (tab === "snapshots") void loadSnapshots();
    if (tab === "security") void loadUfw();
    if (tab === "activity") void loadActivities();
  }, [tab, id, loadMonitoring, loadSnapshots, loadUfw, loadActivities]);

  if (!droplet) {
    return (
      <div className="mx-auto max-w-4xl space-y-4">
        <Button variant="ghost" size="sm" onClick={() => navigate("/droplets")}>
          <ArrowLeft className="h-3.5 w-3.5" />
          Back to Droplets
        </Button>
        <Card className="p-6 text-xs text-ink-secondary">
          Droplet not found. It may have been destroyed.
        </Card>
      </div>
    );
  }

  const isProvisioning = [
    "creating",
    "downloading_image",
    "provisioning",
    "booting",
    "waiting_for_ssh",
    "installing_dependencies",
  ].includes(droplet.status);

  const logs = provisionLogs[droplet.id] ?? [];

  const handleLifecycle = async (action: "start" | "stop" | "poweroff" | "reboot" | "cancel" | "sync") => {
    setBusyAction(action);
    try {
      if (action === "start") await api.startDroplet(droplet.id);
      if (action === "stop") await api.stopDroplet(droplet.id, false);
      if (action === "poweroff") {
        await api.stopDroplet(droplet.id, true);
        setConfirmPowerOff(false);
      }
      if (action === "reboot") await api.rebootDroplet(droplet.id);
      if (action === "cancel") await api.cancelDropletProvisioning(droplet.id);
      await refreshDroplets(action === "cancel" || action === "sync");
      pushToast({
        title:
          action === "cancel"
            ? "Cancelled and synced VM state with VirtualBox"
            : action === "sync"
            ? "Synced Droplet state with VirtualBox"
            : `Action '${action}' dispatched`,
        tone: "info",
      });
    } catch (err) {
      pushToast({ title: `Failed to ${action}`, description: formatApiError(err), tone: "error" });
    } finally {
      setBusyAction(null);
    }
  };

  const handleDelete = async () => {
    setBusyAction("delete");
    try {
      await api.deleteDroplet(droplet.id);
      await refreshDroplets(false);
      pushToast({ title: `Destroyed ${droplet.name}`, tone: "warning" });
      navigate("/droplets");
    } catch (err) {
      pushToast({ title: "Destroy failed", description: formatApiError(err), tone: "error" });
    } finally {
      setBusyAction(null);
      setConfirmDelete(false);
    }
  };

  const handleResize = async () => {
    setBusyAction("resize");
    try {
      await api.resizeDroplet(droplet.id, resizeCpus, resizeRamMb, "custom");
      await refreshDroplets(false);
      pushToast({ title: "Droplet compute resized in VirtualBox", tone: "success" });
    } catch (err) {
      pushToast({ title: "Resize failed", description: formatApiError(err), tone: "error" });
    } finally {
      setBusyAction(null);
    }
  };

  const handleAddPortForward = async (e: React.FormEvent) => {
    e.preventDefault();
    setBusyAction("pf");
    try {
      await api.addPortForward(
        droplet.id,
        pfName,
        "tcp",
        Number(pfHostPort),
        Number(pfGuestPort)
      );
      await refreshDroplets(false);
      pushToast({
        title: `Forwarded localhost:${pfHostPort} -> :${pfGuestPort}`,
        tone: "success",
      });
    } catch (err) {
      pushToast({ title: "Port forward failed", description: formatApiError(err), tone: "error" });
    } finally {
      setBusyAction(null);
    }
  };

  const handleRemovePortForward = async (ruleName: string) => {
    setBusyAction(`rm-${ruleName}`);
    try {
      await api.removePortForward(droplet.id, ruleName);
      await refreshDroplets(false);
      pushToast({ title: `Removed rule '${ruleName}'`, tone: "info" });
    } catch (err) {
      pushToast({ title: "Remove failed", description: formatApiError(err), tone: "error" });
    } finally {
      setBusyAction(null);
    }
  };

  const handleCreateSnapshot = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!snapName.trim()) return;
    setBusyAction("snap");
    try {
      const updated = await api.createSnapshot(droplet.id, snapName.trim(), snapDesc.trim());
      setSnapshots(updated);
      setSnapName("");
      setSnapDesc("");
      pushToast({ title: "VirtualBox snapshot created", tone: "success" });
    } catch (err) {
      pushToast({ title: "Snapshot failed", description: formatApiError(err), tone: "error" });
    } finally {
      setBusyAction(null);
    }
  };

  const handleUfw = async (action: string, target: string) => {
    setBusyAction(`ufw-${action}`);
    try {
      const st = await api.manageUfwRule(droplet.id, action, target);
      setUfw(st);
      pushToast({ title: `UFW updated (${action})`, tone: "success" });
    } catch (err) {
      pushToast({ title: "UFW operation failed", description: formatApiError(err), tone: "error" });
    } finally {
      setBusyAction(null);
    }
  };

  return (
    <div className="mx-auto max-w-7xl space-y-5">
      {/* Header */}
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <button
            onClick={() => navigate("/droplets")}
            className="mb-1 inline-flex items-center gap-1.5 text-xs text-ink-muted hover:text-ink"
          >
            <ArrowLeft className="h-3.5 w-3.5" />
            Droplets
          </button>
          <div className="flex items-center gap-3">
            <h1 className="font-mono text-xl font-semibold text-ink">{droplet.name}</h1>
            <DropletStatusBadge status={droplet.status} />
            <ScopeBadge mode="real" />
          </div>
          <div className="mt-1 flex flex-wrap items-center gap-3 font-mono text-[11px] text-ink-secondary">
            <span>{droplet.osLabel}</span>
            <span>·</span>
            <span>
              {droplet.vcpus} vCPU / {(droplet.ramMb / 1024).toFixed(1)} GB / {droplet.diskGb} GB
            </span>
            <span>·</span>
            <span>SSH 127.0.0.1:{droplet.sshPort}</span>
            <span>·</span>
            <button
              onClick={() => void api.openExternalUrl(`http://localhost:${droplet.httpPort}`)}
              className="inline-flex items-center gap-1 text-brand hover:underline"
            >
              http://localhost:{droplet.httpPort}
              <ExternalLink className="h-3 w-3" />
            </button>
          </div>
        </div>

        {/* VM Actions */}
        <div className="flex flex-wrap items-center gap-2">
          {isProvisioning && (
            <>
              <Button
                variant="secondary"
                size="sm"
                loading={busyAction === "sync"}
                onClick={() => void handleLifecycle("sync")}
              >
                <RotateCw className="h-3.5 w-3.5" />
                Sync State
              </Button>
              <Button
                variant="danger"
                size="sm"
                loading={busyAction === "cancel"}
                onClick={() => void handleLifecycle("cancel")}
              >
                <XCircle className="h-3.5 w-3.5" />
                Cancel Provisioning
              </Button>
            </>
          )}
          {(droplet.status === "stopped" || droplet.status === "error") && (
            <Button
              variant="primary"
              size="sm"
              loading={busyAction === "start"}
              onClick={() => void handleLifecycle("start")}
            >
              <Play className="h-3.5 w-3.5" />
              Start
            </Button>
          )}
          {droplet.status === "running" && (
            <>
              <Button variant="secondary" size="sm" onClick={() => setTab("console")}>
                <TerminalIcon className="h-3.5 w-3.5" />
                Console
              </Button>
              <Button
                variant="secondary"
                size="sm"
                loading={busyAction === "reboot"}
                onClick={() => void handleLifecycle("reboot")}
              >
                <RotateCw className="h-3.5 w-3.5" />
                Reboot
              </Button>
              <Button
                variant="secondary"
                size="sm"
                loading={busyAction === "stop"}
                onClick={() => void handleLifecycle("stop")}
              >
                <Square className="h-3.5 w-3.5" />
                Stop
              </Button>
              <Button
                variant="outline"
                size="sm"
                onClick={() => setConfirmPowerOff(true)}
              >
                <Power className="h-3.5 w-3.5 text-status-warn" />
                Power Off
              </Button>
            </>
          )}
          <Button variant="danger" size="sm" onClick={() => setConfirmDelete(true)}>
            <Trash2 className="h-3.5 w-3.5" />
            Delete
          </Button>
        </div>
      </div>

      {/* Live Provisioning Banner & Logs */}
      {(isProvisioning || droplet.status === "error") && (
        <Card className="p-4">
          <div className="flex items-center justify-between">
            <div className="text-xs font-semibold text-ink">
              Provisioning Pipeline: {droplet.statusMessage ?? droplet.status}
            </div>
            <span className="font-mono text-[11px] text-ink-muted">{droplet.vboxName}</span>
          </div>
          <div className="mt-3 max-h-48 overflow-y-auto rounded-md border border-border bg-[#0c0c11] p-3 font-mono text-[11px] text-[#e4e4ee] space-y-1">
            {logs.length === 0 ? (
              <div className="text-[#8c8ca4]">Waiting for provisioning telemetry...</div>
            ) : (
              logs.map((l, idx) => (
                <div key={idx}>
                  <span className="text-[#8c8ca4]">[{new Date(l.timestamp).toLocaleTimeString()}]</span>{" "}
                  <span className="text-[#a78bfa]">[{l.stage}]</span> {l.message}
                </div>
              ))
            )}
          </div>
        </Card>
      )}

      {/* Tabs */}
      <div className="flex gap-1 overflow-x-auto border-b border-border">
        {TABS.map((t) => (
          <button
            key={t.id}
            onClick={() => setTab(t.id)}
            className={cn(
              "border-b-2 px-3.5 py-2 text-xs font-medium transition-colors",
              tab === t.id
                ? "border-brand text-brand"
                : "border-transparent text-ink-secondary hover:text-ink"
            )}
          >
            {t.label}
          </button>
        ))}
      </div>

      {/* Tab Content */}
      {tab === "overview" && (
        <div className="grid grid-cols-1 gap-5 lg:grid-cols-3">
          <Card className="p-4 lg:col-span-2 space-y-4">
            <h2 className="text-xs font-semibold uppercase tracking-wider text-ink">
              Instance Specification
            </h2>
            <div className="grid grid-cols-2 gap-3 text-xs sm:grid-cols-3">
              <InfoCell label="VirtualBox VM Name" value={droplet.vboxName} mono />
              <InfoCell label="SSH Command" value={`ssh -p ${droplet.sshPort} ${droplet.sshUser}@127.0.0.1`} mono />
              <InfoCell label="Local Web URL" value={`http://localhost:${droplet.httpPort}`} mono />
              <InfoCell label="Simulated Public IPv4" value={`${droplet.simulatedPublicIp} (sim)`} mono />
              <InfoCell label="Simulated Private IP" value={`${droplet.simulatedPrivateIp} (sim)`} mono />
              <InfoCell label="Simulated Region" value={droplet.region.toUpperCase()} mono />
            </div>

            <div className="border-t border-border pt-4">
              <div className="flex items-center justify-between">
                <div>
                  <h3 className="text-xs font-semibold text-ink">Resize Compute (VirtualBox)</h3>
                  <p className="text-[11px] text-ink-muted">
                    Stop the Droplet first to modify VirtualBox CPU and RAM allocation.
                  </p>
                </div>
                <Button
                  variant="secondary"
                  size="xs"
                  disabled={droplet.status !== "stopped"}
                  loading={busyAction === "resize"}
                  onClick={() => void handleResize()}
                >
                  Apply Resize
                </Button>
              </div>
              <div className="mt-3 grid grid-cols-2 gap-4">
                <div>
                  <label className="flex justify-between text-xs text-ink-secondary">
                    <span>vCPUs</span>
                    <span className="font-mono text-ink">{resizeCpus}</span>
                  </label>
                  <input
                    type="range"
                    min={1}
                    max={8}
                    disabled={droplet.status !== "stopped"}
                    value={resizeCpus}
                    onChange={(e) => setResizeCpus(Number(e.target.value))}
                    className="mt-1.5 w-full accent-sky-500"
                  />
                </div>
                <div>
                  <label className="flex justify-between text-xs text-ink-secondary">
                    <span>RAM (MB)</span>
                    <span className="font-mono text-ink">{resizeRamMb} MB</span>
                  </label>
                  <input
                    type="range"
                    min={512}
                    max={8192}
                    step={512}
                    disabled={droplet.status !== "stopped"}
                    value={resizeRamMb}
                    onChange={(e) => setResizeRamMb(Number(e.target.value))}
                    className="mt-1.5 w-full accent-sky-500"
                  />
                </div>
              </div>
            </div>
          </Card>

          <Card className="p-4 space-y-3">
            <h2 className="text-xs font-semibold uppercase tracking-wider text-ink">
              Quick Links
            </h2>
            <Button
              variant="primary"
              className="w-full justify-start"
              disabled={droplet.status !== "running"}
              onClick={() => setTab("console")}
            >
              <TerminalIcon className="h-4 w-4" />
              Open Interactive Ubuntu Shell
            </Button>
            <Button
              variant="secondary"
              className="w-full justify-start"
              onClick={() => void api.openExternalUrl(`http://localhost:${droplet.httpPort}`)}
            >
              <ExternalLink className="h-4 w-4" />
              Open HTTP (localhost:{droplet.httpPort})
            </Button>
            <Button
              variant="secondary"
              className="w-full justify-start"
              onClick={() => setTab("snapshots")}
            >
              <Camera className="h-4 w-4" />
              Manage VirtualBox Snapshots
            </Button>
            <Button
              variant="secondary"
              className="w-full justify-start"
              onClick={() => navigate("/deployments")}
            >
              <Activity className="h-4 w-4" />
              Deploy Application to this VM
            </Button>
          </Card>
        </div>
      )}

      {tab === "console" && (
        <Card className="h-[520px] overflow-hidden">
          {droplet.status === "running" ? (
            <XTermSession
              sessionId={consoleSessionId}
              dropletId={droplet.id}
              dropletName={droplet.name}
              sshUser={droplet.sshUser}
              sshPort={droplet.sshPort}
              active={true}
            />
          ) : (
            <div className="flex h-full flex-col items-center justify-center p-6 text-center text-xs text-ink-secondary">
              <TerminalIcon className="h-6 w-6 text-ink-muted" />
              <p className="mt-2">Droplet is currently {droplet.status}. Start it to open a real SSH console.</p>
            </div>
          )}
        </Card>
      )}

      {tab === "monitoring" && (
        <div className="space-y-4">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2">
              <h2 className="text-xs font-semibold uppercase tracking-wider text-ink">
                Live Ubuntu Guest Telemetry
              </h2>
              <ScopeBadge mode="real" />
            </div>
            <Button variant="secondary" size="xs" loading={loadingMetrics} onClick={() => void loadMonitoring()}>
              <RefreshCw className="h-3 w-3" />
              Sample Now
            </Button>
          </div>

          {latestMetric && !latestMetric.available ? (
            <Card className="p-5 text-xs text-status-warn">
              Telemetry unavailable ({latestMetric.reason ?? "VM not reachable"}). CloudLab does not display fake zero usage when metrics cannot be collected.
            </Card>
          ) : (
            <>
              <div className="grid grid-cols-2 gap-3 lg:grid-cols-5">
                <InfoCell
                  label="CPU Usage"
                  value={latestMetric?.cpuPercent !== null && latestMetric?.cpuPercent !== undefined ? `${latestMetric.cpuPercent.toFixed(1)}%` : "Sampling..."}
                  mono
                />
                <InfoCell
                  label="Memory"
                  value={
                    latestMetric?.memUsedMb != null && latestMetric?.memTotalMb != null
                      ? `${latestMetric.memUsedMb} / ${latestMetric.memTotalMb} MB`
                      : "Unavailable"
                  }
                  mono
                />
                <InfoCell
                  label="Root Disk (/)"
                  value={
                    latestMetric?.diskUsedGb != null && latestMetric?.diskTotalGb != null
                      ? `${latestMetric.diskUsedGb} / ${latestMetric.diskTotalGb} GB`
                      : "Unavailable"
                  }
                  mono
                />
                <InfoCell
                  label="Load Average"
                  value={
                    latestMetric?.load1m != null
                      ? `${latestMetric.load1m} · ${latestMetric.load5m} · ${latestMetric.load15m}`
                      : "Unavailable"
                  }
                  mono
                />
                <InfoCell label="Uptime" value={formatUptime(latestMetric?.uptimeSecs ?? null)} mono />
              </div>

              <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
                <Card className="p-4">
                  <div className="mb-2 text-xs font-semibold text-ink">CPU Utilization (%)</div>
                  <div className="h-48">
                    <ResponsiveContainer width="100%" height="100%">
                      <AreaChart
                        data={metrics
                          .filter((m) => m.available && m.cpuPercent !== null)
                          .map((m) => ({
                            time: new Date(m.timestamp).toLocaleTimeString([], {
                              minute: "2-digit",
                              second: "2-digit",
                            }),
                            cpu: m.cpuPercent,
                          }))}
                      >
                        <CartesianGrid strokeDasharray="3 3" stroke="#1e293b" />
                        <XAxis dataKey="time" tick={{ fontSize: 10, fill: "#64748b" }} />
                        <YAxis domain={[0, 100]} tick={{ fontSize: 10, fill: "#64748b" }} />
                        <Tooltip />
                        <Area type="monotone" dataKey="cpu" stroke="#0ea5e9" fill="#0ea5e9" fillOpacity={0.18} />
                      </AreaChart>
                    </ResponsiveContainer>
                  </div>
                </Card>

                <Card className="p-4">
                  <div className="mb-2 text-xs font-semibold text-ink">Memory Used (MB)</div>
                  <div className="h-48">
                    <ResponsiveContainer width="100%" height="100%">
                      <AreaChart
                        data={metrics
                          .filter((m) => m.available && m.memUsedMb !== null)
                          .map((m) => ({
                            time: new Date(m.timestamp).toLocaleTimeString([], {
                              minute: "2-digit",
                              second: "2-digit",
                            }),
                            mem: m.memUsedMb,
                          }))}
                      >
                        <CartesianGrid strokeDasharray="3 3" stroke="#1e293b" />
                        <XAxis dataKey="time" tick={{ fontSize: 10, fill: "#64748b" }} />
                        <YAxis tick={{ fontSize: 10, fill: "#64748b" }} />
                        <Tooltip />
                        <Area type="monotone" dataKey="mem" stroke="#10b981" fill="#10b981" fillOpacity={0.18} />
                      </AreaChart>
                    </ResponsiveContainer>
                  </div>
                </Card>
              </div>

              {latestMetric && latestMetric.processes.length > 0 && (
                <Card className="overflow-hidden">
                  <div className="border-b border-border px-4 py-2.5 text-xs font-semibold text-ink">
                    Top Running Processes (Ubuntu)
                  </div>
                  <table className="w-full text-left font-mono text-xs">
                    <thead>
                      <tr className="border-b border-border bg-surface-elevated/40 text-[11px] text-ink-muted">
                        <th className="px-4 py-2">PID</th>
                        <th className="px-3 py-2">Command</th>
                        <th className="px-3 py-2 text-right">CPU %</th>
                        <th className="px-4 py-2 text-right">MEM %</th>
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-border">
                      {latestMetric.processes.map((p) => (
                        <tr key={p.pid}>
                          <td className="px-4 py-2 text-ink-secondary">{p.pid}</td>
                          <td className="px-3 py-2 text-ink">{p.command}</td>
                          <td className="px-3 py-2 text-right">{p.cpuPercent.toFixed(1)}%</td>
                          <td className="px-4 py-2 text-right">{p.memPercent.toFixed(1)}%</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </Card>
              )}
            </>
          )}
        </div>
      )}

      {tab === "networking" && (
        <div className="space-y-4">
          <Card className="p-4">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2">
                <Network className="h-4 w-4 text-brand" />
                <h2 className="text-xs font-semibold uppercase tracking-wider text-ink">
                  VirtualBox NAT Port Forwarding
                </h2>
                <ScopeBadge mode="real" />
              </div>
            </div>

            <form onSubmit={handleAddPortForward} className="mt-4 grid grid-cols-12 gap-2">
              <input
                value={pfName}
                onChange={(e) => setPfName(e.target.value)}
                placeholder="Rule name (e.g. api)"
                className="col-span-4 rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
              />
              <input
                type="number"
                value={pfHostPort}
                onChange={(e) => setPfHostPort(e.target.value)}
                placeholder="Host port"
                className="col-span-3 rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
              />
              <input
                type="number"
                value={pfGuestPort}
                onChange={(e) => setPfGuestPort(e.target.value)}
                placeholder="Ubuntu port"
                className="col-span-3 rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
              />
              <Button variant="primary" size="sm" type="submit" loading={busyAction === "pf"} className="col-span-2">
                <Plus className="h-3.5 w-3.5" />
                Forward
              </Button>
            </form>

            <table className="mt-4 w-full text-left font-mono text-xs">
              <thead>
                <tr className="border-b border-border text-[11px] text-ink-muted">
                  <th className="py-2">Rule</th>
                  <th className="py-2">Protocol</th>
                  <th className="py-2">Windows Host</th>
                  <th className="py-2">Ubuntu Guest</th>
                  <th className="py-2 text-right">Action</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-border">
                {droplet.portForwards.map((pf) => (
                  <tr key={pf.id}>
                    <td className="py-2 text-ink">{pf.name}</td>
                    <td className="py-2 uppercase text-ink-secondary">{pf.protocol}</td>
                    <td className="py-2 text-ink">
                      {pf.hostIp}:{pf.hostPort}
                    </td>
                    <td className="py-2 text-ink">:{pf.guestPort}</td>
                    <td className="py-2 text-right">
                      {pf.name !== "ssh" && (
                        <Button
                          variant="ghost"
                          size="xs"
                          loading={busyAction === `rm-${pf.name}`}
                          onClick={() => void handleRemovePortForward(pf.name)}
                        >
                          <Trash2 className="h-3.5 w-3.5 text-status-danger" />
                        </Button>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </Card>
        </div>
      )}

      {tab === "storage" && (
        <Card className="p-4 space-y-3 text-xs">
          <div className="flex items-center gap-2">
            <HardDrive className="h-4 w-4 text-brand" />
            <h2 className="font-semibold uppercase tracking-wider text-ink">Virtual Disk Storage</h2>
            <ScopeBadge mode="real" />
          </div>
          <div className="grid grid-cols-3 gap-3">
            <InfoCell label="Primary Root Disk" value={`${droplet.diskGb} GB VDI (SATA Port 0)`} mono />
            <InfoCell label="Auto Partition Resize" value="cloud-init growpart enabled" />
            <InfoCell label="Cloud-Init Seed Media" value="cidata.iso (SATA Port 1)" mono />
          </div>
          <Button variant="outline" size="xs" onClick={() => navigate("/volumes")}>
            Manage Additional VDI Volumes
          </Button>
        </Card>
      )}

      {tab === "security" && (
        <Card className="p-4 space-y-4">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2">
              <Shield className="h-4 w-4 text-brand" />
              <h2 className="text-xs font-semibold uppercase tracking-wider text-ink">
                Ubuntu Host Firewall (UFW)
              </h2>
              <ScopeBadge mode="real" />
            </div>
            <div className="flex items-center gap-2">
              <Button variant="secondary" size="xs" onClick={() => void loadUfw()}>
                <RefreshCw className="h-3 w-3" />
                Refresh UFW
              </Button>
              {ufw && !ufw.active ? (
                <Button variant="primary" size="xs" onClick={() => void handleUfw("enable", "22/tcp")}>
                  Enable UFW (Allows SSH 22)
                </Button>
              ) : ufw?.active ? (
                <Button variant="outline" size="xs" onClick={() => void handleUfw("disable", "")}>
                  Disable UFW
                </Button>
              ) : null}
            </div>
          </div>

          {droplet.status !== "running" ? (
            <p className="text-xs text-ink-muted">Start the Droplet to inspect and manage UFW rules inside Ubuntu.</p>
          ) : (
            <>
              <div className="flex gap-2">
                <input
                  value={ufwPort}
                  onChange={(e) => setUfwPort(e.target.value)}
                  placeholder="80/tcp or 443/tcp"
                  className="w-56 rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                />
                <Button variant="primary" size="xs" onClick={() => void handleUfw("allow", ufwPort)}>
                  Allow
                </Button>
                <Button variant="danger" size="xs" onClick={() => void handleUfw("deny", ufwPort)}>
                  Deny
                </Button>
              </div>
              <pre className="rounded-md border border-border bg-[#0c0c11] p-3 font-mono text-[11px] text-[#e4e4ee] overflow-x-auto">
                {ufw?.raw || "Click Refresh UFW to query `sudo ufw status numbered` inside Ubuntu."}
              </pre>
            </>
          )}
        </Card>
      )}

      {tab === "snapshots" && (
        <Card className="p-4 space-y-4">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2">
              <Camera className="h-4 w-4 text-brand" />
              <h2 className="text-xs font-semibold uppercase tracking-wider text-ink">
                VirtualBox Snapshots
              </h2>
              <ScopeBadge mode="real" />
            </div>
          </div>
          <p className="text-xs text-ink-secondary">
            Snapshots create real VirtualBox differencing disk images. Warning: multiple snapshots increase local disk consumption over time—delete old snapshots once you no longer need them.
          </p>
          <form onSubmit={handleCreateSnapshot} className="grid grid-cols-12 gap-2">
            <input
              value={snapName}
              onChange={(e) => setSnapName(e.target.value)}
              placeholder="Snapshot name (e.g. before-nginx-lab)"
              className="col-span-4 rounded-md border border-border bg-canvas px-3 py-1.5 text-xs"
            />
            <input
              value={snapDesc}
              onChange={(e) => setSnapDesc(e.target.value)}
              placeholder="Description (optional)"
              className="col-span-6 rounded-md border border-border bg-canvas px-3 py-1.5 text-xs"
            />
            <Button variant="primary" size="sm" type="submit" loading={busyAction === "snap"} className="col-span-2">
              Take Snapshot
            </Button>
          </form>

          {snapshots.length === 0 ? (
            <p className="text-xs text-ink-muted">No snapshots taken for this Droplet yet.</p>
          ) : (
            <div className="divide-y divide-border">
              {snapshots.map((s) => (
                <div key={s.vboxSnapshotUuid} className="flex items-center justify-between py-2.5 text-xs">
                  <div>
                    <div className="font-semibold text-ink">
                      {s.name}{" "}
                      {s.isCurrent && (
                        <span className="ml-1.5 rounded bg-brand-subtle px-1.5 py-0.5 text-[10px] text-brand">
                          Current
                        </span>
                      )}
                    </div>
                    <div className="text-[11px] text-ink-muted">
                      {s.description || "No description"} ·{" "}
                      <span className="font-mono">{s.vboxSnapshotUuid.slice(0, 8)}</span>
                    </div>
                  </div>
                  <div className="flex gap-1.5">
                    <Button
                      variant="secondary"
                      size="xs"
                      onClick={() =>
                        void api
                          .restoreSnapshot(droplet.id, s.vboxSnapshotUuid)
                          .then(() => {
                            pushToast({ title: `Restored snapshot '${s.name}'`, tone: "warning" });
                            return refreshDroplets(false);
                          })
                          .catch((e) =>
                            pushToast({ title: "Restore failed", description: formatApiError(e), tone: "error" })
                          )
                      }
                    >
                      <RotateCcw className="h-3 w-3" />
                      Restore
                    </Button>
                    <Button
                      variant="ghost"
                      size="xs"
                      onClick={() =>
                        void api
                          .deleteSnapshot(droplet.id, s.vboxSnapshotUuid)
                          .then(setSnapshots)
                          .catch((e) =>
                            pushToast({ title: "Delete failed", description: formatApiError(e), tone: "error" })
                          )
                      }
                    >
                      <Trash2 className="h-3.5 w-3.5 text-rose-400" />
                    </Button>
                  </div>
                </div>
              ))}
            </div>
          )}
        </Card>
      )}

      {tab === "activity" && (
        <Card className="p-4 space-y-3">
          <h2 className="text-xs font-semibold uppercase tracking-wider text-ink">
            Droplet Activity & Provisioning Log
          </h2>
          {eventsList.length === 0 ? (
            <p className="text-xs text-ink-muted">No recorded events for this Droplet yet.</p>
          ) : (
            <div className="divide-y divide-border">
              {eventsList.map((ev) => (
                <div key={ev.id} className="py-2.5 text-xs">
                  <div className="flex items-center justify-between">
                    <span className="font-medium text-ink">{ev.title}</span>
                    <span className="font-mono text-[10px] text-ink-muted">
                      {new Date(ev.createdAt).toLocaleString()}
                    </span>
                  </div>
                  {ev.details && <div className="mt-0.5 text-[11px] text-ink-secondary">{ev.details}</div>}
                </div>
              ))}
            </div>
          )}
        </Card>
      )}

      <ConfirmDialog
        open={confirmPowerOff}
        title={`Force Power Off "${droplet.name}"?`}
        description="Powering off abruptly is equivalent to unplugging power and may cause unsaved filesystem writes to be lost. Use Stop for a clean ACPI shutdown."
        confirmLabel="Force Power Off"
        loading={busyAction === "poweroff"}
        onCancel={() => setConfirmPowerOff(false)}
        onConfirm={() => void handleLifecycle("poweroff")}
      />

      <ConfirmDialog
        open={confirmDelete}
        title={`Destroy Droplet "${droplet.name}"?`}
        description="Permanently deletes this VirtualBox VM, its virtual disk (.vdi), and snapshots from your computer."
        confirmLabel="Destroy Permanently"
        confirmWord={droplet.name}
        loading={busyAction === "delete"}
        onCancel={() => setConfirmDelete(false)}
        onConfirm={() => void handleDelete()}
      />
    </div>
  );
}

function InfoCell({ label, value, mono }: { label: string; value: string; mono?: boolean }) {
  return (
    <div className="rounded-md border border-border bg-surface-elevated/30 px-3 py-2.5">
      <div className="text-[10px] font-medium uppercase tracking-wider text-ink-muted">{label}</div>
      <div className={cn("mt-1 truncate text-xs text-ink", mono && "font-mono")}>{value}</div>
    </div>
  );
}
