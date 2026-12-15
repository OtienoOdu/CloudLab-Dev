import React from "react";
import { useNavigate } from "react-router-dom";
import {
  Activity,
  Cpu,
  ExternalLink,
  GraduationCap,
  HardDrive,
  Play,
  Plus,
  Rocket,
  Server,
  Square,
  Terminal,
} from "lucide-react";
import {
  Button,
  Card,
  DropletStatusBadge,
  EmptyState,
  ScopeBadge,
} from "@/components/ui/primitives";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import { api, formatApiError } from "@/lib/tauri";

export function OverviewPage() {
  const navigate = useNavigate();
  const {
    droplets,
    deployments,
    activities,
    diagnostics,
    openTerminalTab,
    refreshDroplets,
    pushToast,
  } = useCloudLabStore();
  const [busyId, setBusyId] = React.useState<string | null>(null);

  const running = droplets.filter((d) => d.status === "running");
  const stopped = droplets.filter((d) => d.status === "stopped");
  const totalVcpus = droplets.reduce((a, d) => a + d.vcpus, 0);
  const totalRamGb = droplets.reduce((a, d) => a + d.ramMb, 0) / 1024;
  const totalDiskGb = droplets.reduce((a, d) => a + d.diskGb, 0);
  const simCost = droplets.reduce((a, d) => a + d.monthlySimulatedCost, 0);

  const handleQuickPower = async (id: string, action: "start" | "stop") => {
    setBusyId(id);
    try {
      if (action === "start") {
        await api.startDroplet(id);
        pushToast({ title: "Booting Droplet", description: "Waiting for Ubuntu SSH readiness...", tone: "info" });
      } else {
        await api.stopDroplet(id, false);
        pushToast({ title: "Droplet stopped", tone: "success" });
      }
      await refreshDroplets(false);
    } catch (err) {
      pushToast({ title: "VM action failed", description: formatApiError(err), tone: "error" });
    } finally {
      setBusyId(null);
    }
  };

  return (
    <div className="mx-auto max-w-7xl space-y-6">
      {/* Page Header */}
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <div className="flex items-center gap-2.5">
            <h1 className="text-xl font-semibold tracking-tight text-ink">Infrastructure Overview</h1>
            <ScopeBadge mode="hybrid" />
          </div>
          <p className="mt-1 text-xs text-ink-secondary">
            Real VirtualBox Ubuntu Server instances running locally on your workstation.
          </p>
        </div>

        {/* Quick Actions */}
        <div className="flex flex-wrap items-center gap-2">
          <Button variant="primary" size="sm" onClick={() => navigate("/droplets/new")}>
            <Plus className="h-3.5 w-3.5" />
            Create Droplet
          </Button>
          <Button variant="secondary" size="sm" onClick={() => navigate("/deployments")}>
            <Rocket className="h-3.5 w-3.5" />
            Deploy App
          </Button>
          <Button variant="secondary" size="sm" onClick={() => navigate("/terminal")}>
            <Terminal className="h-3.5 w-3.5" />
            Open Terminal
          </Button>
          <Button variant="secondary" size="sm" onClick={() => navigate("/learning")}>
            <GraduationCap className="h-3.5 w-3.5" />
            Start Learning
          </Button>
        </div>
      </div>

      {/* Dense Metrics Bar */}
      <div className="grid grid-cols-2 gap-3 lg:grid-cols-5">
        <MetricTile
          label="Droplets"
          value={String(droplets.length)}
          detail={`${running.length} running · ${stopped.length} stopped`}
        />
        <MetricTile
          label="Allocated Compute"
          value={`${totalVcpus} vCPU`}
          detail={`${totalRamGb.toFixed(1)} GB RAM assigned`}
        />
        <MetricTile
          label="Virtual Disks"
          value={`${totalDiskGb} GB`}
          detail="Thin-provisioned VDI"
        />
        <MetricTile
          label="Active Deployments"
          value={String(deployments.filter((d) => d.status === "running").length)}
          detail={`${deployments.length} total configured`}
        />
        <MetricTile
          label="Simulated Cloud Cost"
          value={`$${simCost.toFixed(2)}/mo`}
          detail="$0.00 real local cost"
          simulated
        />
      </div>

      {/* Main Grid: Server List + Host/Activity */}
      <div className="grid grid-cols-1 gap-5 xl:grid-cols-3">
        <div className="space-y-5 xl:col-span-2">
          <Card className="overflow-hidden">
            <div className="flex items-center justify-between border-b border-border px-4 py-3">
              <div className="flex items-center gap-2">
                <Server className="h-4 w-4 text-brand" />
                <h2 className="text-xs font-semibold uppercase tracking-wider text-ink">
                  Droplets
                </h2>
              </div>
              <button
                onClick={() => navigate("/droplets")}
                className="text-xs font-medium text-brand hover:underline"
              >
                View all
              </button>
            </div>

            {droplets.length === 0 ? (
              <div className="p-4">
                <EmptyState
                  icon={<Server className="h-5 w-5" />}
                  title="No Ubuntu Droplets provisioned yet"
                  description="Create your first local Ubuntu Server 24.04 LTS VM inside VirtualBox. CloudLab automatically sets up SSH keys, cloud-init, and localhost port forwarding."
                  action={
                    <>
                      <Button variant="primary" size="sm" onClick={() => navigate("/droplets/new")}>
                        <Plus className="h-3.5 w-3.5" />
                        Create First Droplet
                      </Button>
                      <Button variant="outline" size="sm" onClick={() => navigate("/onboarding")}>
                        Run System Check
                      </Button>
                    </>
                  }
                />
              </div>
            ) : (
              <div className="overflow-x-auto">
                <table className="w-full text-left text-xs">
                  <thead>
                    <tr className="border-b border-border bg-surface-elevated/40 text-[11px] font-medium text-ink-muted">
                      <th className="px-4 py-2.5">Name / OS</th>
                      <th className="px-3 py-2.5">Status</th>
                      <th className="px-3 py-2.5">Specs</th>
                      <th className="px-3 py-2.5">Local / Sim IP</th>
                      <th className="px-4 py-2.5 text-right">Actions</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-border">
                    {droplets.map((d) => (
                      <tr
                        key={d.id}
                        className="hover:bg-surface-elevated/40 transition-colors"
                      >
                        <td className="px-4 py-3">
                          <button
                            onClick={() => navigate(`/droplets/${d.id}`)}
                            className="font-mono font-semibold text-ink hover:text-brand"
                          >
                            {d.name}
                          </button>
                          <div className="mt-0.5 text-[11px] text-ink-muted">
                            {d.osLabel.replace(" (Noble Numbat)", "").replace(" (Jammy Jellyfish)", "")} · {d.region.toUpperCase()}
                          </div>
                        </td>
                        <td className="px-3 py-3">
                          <DropletStatusBadge status={d.status} />
                        </td>
                        <td className="px-3 py-3 font-mono text-[11px] text-ink-secondary tabular-nums">
                          {d.vcpus}c · {(d.ramMb / 1024).toFixed(1)}G · {d.diskGb}G
                        </td>
        <td className="px-3 py-3 font-mono text-[11px] tabular-nums">
                          <div className="text-ink">127.0.0.1:{d.sshPort}</div>
                          <div className="text-[10px] text-ink-muted" title="Simulated Cloud Public IPv4 (not publicly routable)">
                            sim {d.simulatedPublicIp}
                          </div>
                        </td>
                        <td className="px-4 py-3">
                          <div className="flex items-center justify-end gap-1">
                            {d.status === "stopped" ? (
                              <Button
                                variant="ghost"
                                size="xs"
                                loading={busyId === d.id}
                                onClick={() => void handleQuickPower(d.id, "start")}
                                title="Start VM"
                              >
                                <Play className="h-3.5 w-3.5 text-emerald-400" />
                              </Button>
                            ) : d.status === "running" ? (
                              <>
                                <Button
                                  variant="ghost"
                                  size="xs"
                                  onClick={() => {
                                    openTerminalTab(d);
                                    navigate("/terminal");
                                  }}
                                  title="Open SSH Terminal"
                                >
                                  <Terminal className="h-3.5 w-3.5 text-brand" />
                                </Button>
                                <Button
                                  variant="ghost"
                                  size="xs"
                                  onClick={() =>
                                    void api.openExternalUrl(`http://localhost:${d.httpPort}`)
                                  }
                                  title={`Open http://localhost:${d.httpPort} in browser`}
                                >
                                  <ExternalLink className="h-3.5 w-3.5 text-ink-secondary" />
                                </Button>
                                <Button
                                  variant="ghost"
                                  size="xs"
                                  loading={busyId === d.id}
                                  onClick={() => void handleQuickPower(d.id, "stop")}
                                  title="Stop VM"
                                >
                                  <Square className="h-3 w-3 text-rose-400" />
                                </Button>
                              </>
                            ) : null}
                            <Button
                              variant="outline"
                              size="xs"
                              onClick={() => navigate(`/droplets/${d.id}`)}
                            >
                              Manage
                            </Button>
                          </div>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </Card>

          {/* Deployment Health */}
          <Card className="p-4">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2">
                <Rocket className="h-4 w-4 text-brand" />
                <h2 className="text-xs font-semibold uppercase tracking-wider text-ink">
                  Recent Deployments
                </h2>
              </div>
              <button
                onClick={() => navigate("/deployments")}
                className="text-xs font-medium text-brand hover:underline"
              >
                Deployment Center
              </button>
            </div>
            {deployments.length === 0 ? (
              <p className="mt-3 text-xs text-ink-muted">
                No applications deployed yet. Deploy Node.js, Python, or Docker repositories directly into your Ubuntu Droplets.
              </p>
            ) : (
              <div className="mt-3 divide-y divide-border">
                {deployments.slice(0, 4).map((dep) => (
                  <div key={dep.id} className="flex items-center justify-between py-2.5 text-xs">
                    <div>
                      <div className="font-medium text-ink">{dep.name}</div>
                      <div className="font-mono text-[11px] text-ink-muted">
                        {dep.dropletName} · {dep.runtime} · {dep.healthUrl}
                      </div>
                    </div>
                    <div className="flex items-center gap-2">
                      <span
                        className={
                          dep.status === "running"
                            ? "rounded border border-emerald-500/30 bg-emerald-500/10 px-2 py-0.5 text-[10px] font-medium text-emerald-400"
                            : dep.status === "failed"
                            ? "rounded border border-rose-500/30 bg-rose-500/10 px-2 py-0.5 text-[10px] font-medium text-rose-400"
                            : "rounded border border-amber-500/30 bg-amber-500/10 px-2 py-0.5 text-[10px] font-medium text-amber-400"
                        }
                      >
                        {dep.status}
                      </span>
                      {dep.status === "running" && (
                        <Button
                          variant="ghost"
                          size="xs"
                          onClick={() => void api.openExternalUrl(dep.healthUrl)}
                        >
                          <ExternalLink className="h-3.5 w-3.5" />
                        </Button>
                      )}
                    </div>
                  </div>
                ))}
              </div>
            )}
          </Card>
        </div>

        {/* Right Column: Local Host Resources + Activity */}
        <div className="space-y-5">
          <Card className="p-4">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2">
                <Cpu className="h-4 w-4 text-brand" />
                <h2 className="text-xs font-semibold uppercase tracking-wider text-ink">
                  Local Host Resources
                </h2>
              </div>
              <ScopeBadge mode="real" />
            </div>

            {diagnostics ? (
              <div className="mt-4 space-y-3 text-xs">
                <HostBar
                  label="Host RAM Usage"
                  used={(diagnostics.host.usedRamMb / 1024).toFixed(1)}
                  total={`${(diagnostics.host.totalRamMb / 1024).toFixed(0)} GB`}
                  pct={(diagnostics.host.usedRamMb / Math.max(diagnostics.host.totalRamMb, 1)) * 100}
                />
                <HostBar
                  label="Disk Capacity"
                  used={String(
                    Math.max(0, diagnostics.host.totalDiskGb - diagnostics.host.availableDiskGb)
                  )}
                  total={`${diagnostics.host.totalDiskGb} GB`}
                  pct={
                    ((diagnostics.host.totalDiskGb - diagnostics.host.availableDiskGb) /
                      Math.max(diagnostics.host.totalDiskGb, 1)) *
                    100
                  }
                />
                <div className="flex items-center justify-between border-t border-border pt-2.5 text-[11px] text-ink-secondary">
                  <span className="flex items-center gap-1.5">
                    <HardDrive className="h-3.5 w-3.5" />
                    CPU Threads
                  </span>
                  <span className="font-mono text-ink">
                    {diagnostics.host.physicalCores}C / {diagnostics.host.logicalCpus}T
                  </span>
                </div>
                <div className="flex items-center justify-between text-[11px] text-ink-secondary">
                  <span>VirtualBox</span>
                  <span className="font-mono text-ink">
                    {diagnostics.vbox.installed ? diagnostics.vbox.version : "Not installed"}
                  </span>
                </div>
              </div>
            ) : (
              <p className="mt-3 text-xs text-ink-muted">
                Host metrics load automatically inside the native Windows desktop runtime.
              </p>
            )}
          </Card>

          <Card className="p-4">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2">
                <Activity className="h-4 w-4 text-brand" />
                <h2 className="text-xs font-semibold uppercase tracking-wider text-ink">
                  Recent Activity
                </h2>
              </div>
              <button
                onClick={() => navigate("/activity")}
                className="text-xs font-medium text-brand hover:underline"
              >
                Logs
              </button>
            </div>
            {activities.length === 0 ? (
              <p className="mt-3 text-xs text-ink-muted">
                VM provisioning, lifecycle events, deployments, and snapshots will appear here.
              </p>
            ) : (
              <div className="mt-3 space-y-2.5">
                {activities.slice(0, 7).map((ev) => (
                  <div key={ev.id} className="border-l-2 border-border pl-3 text-xs">
                    <div className="font-medium text-ink">{ev.title}</div>
                    <div className="mt-0.5 text-[10px] font-mono text-ink-muted">
                      {new Date(ev.createdAt).toLocaleTimeString()}
                      {ev.dropletName ? ` · ${ev.dropletName}` : ""}
                    </div>
                  </div>
                ))}
              </div>
            )}
          </Card>
        </div>
      </div>
    </div>
  );
}

function MetricTile({
  label,
  value,
  detail,
  simulated,
}: {
  label: string;
  value: string;
  detail: string;
  simulated?: boolean;
}) {
  return (
    <Card className="px-4 py-3">
      <div className="flex items-center justify-between">
        <span className="text-[11px] font-medium text-ink-muted">{label}</span>
        {simulated && (
          <span className="font-mono text-[10px] text-ink-muted">
            Sim
          </span>
        )}
      </div>
      <div className="mt-1 font-mono text-lg font-semibold text-ink tabular-nums">{value}</div>
      <div className="mt-0.5 text-[11px] text-ink-secondary">{detail}</div>
    </Card>
  );
}

function HostBar({
  label,
  used,
  total,
  pct,
}: {
  label: string;
  used: string;
  total: string;
  pct: number;
}) {
  const clamped = Math.min(100, Math.max(0, pct));
  const barColor =
    clamped > 85 ? "bg-rose-500" : clamped > 70 ? "bg-amber-500" : "bg-brand";
  return (
    <div>
      <div className="flex justify-between text-[11px]">
        <span className="text-ink-secondary">{label}</span>
        <span className="font-mono text-ink tabular-nums">
          {used} / {total} ({clamped.toFixed(0)}%)
        </span>
      </div>
      <div className="mt-1 h-1.5 w-full overflow-hidden rounded-full bg-canvas">
        <div className={`h-full ${barColor}`} style={{ width: `${clamped}%` }} />
      </div>
    </div>
  );
}
