import React from "react";
import { useNavigate } from "react-router-dom";
import {
  ExternalLink,
  Play,
  Plus,
  RotateCw,
  Search,
  Server,
  Square,
  Terminal,
  Trash2,
} from "lucide-react";
import {
  Button,
  Card,
  ConfirmDialog,
  DropletStatusBadge,
  EmptyState,
  ScopeBadge,
} from "@/components/ui/primitives";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import { api, formatApiError } from "@/lib/tauri";
import type { Droplet } from "@/types/cloudlab";

export function DropletsPage() {
  const navigate = useNavigate();
  const { droplets, refreshDroplets, openTerminalTab, pushToast } = useCloudLabStore();
  const [query, setQuery] = React.useState("");
  const [busyId, setBusyId] = React.useState<string | null>(null);
  const [deleteTarget, setDeleteTarget] = React.useState<Droplet | null>(null);

  const filtered = droplets.filter(
    (d) =>
      d.name.toLowerCase().includes(query.toLowerCase()) ||
      d.region.toLowerCase().includes(query.toLowerCase()) ||
      d.osLabel.toLowerCase().includes(query.toLowerCase())
  );

  const runAction = async (droplet: Droplet, action: "start" | "stop" | "reboot") => {
    setBusyId(droplet.id);
    try {
      if (action === "start") {
        await api.startDroplet(droplet.id);
        pushToast({ title: `Starting ${droplet.name}`, description: "Waiting for SSH readiness...", tone: "info" });
      } else if (action === "stop") {
        await api.stopDroplet(droplet.id, false);
        pushToast({ title: `Stopped ${droplet.name}`, tone: "success" });
      } else {
        await api.rebootDroplet(droplet.id);
        pushToast({ title: `Rebooting ${droplet.name}`, tone: "info" });
      }
      await refreshDroplets(false);
    } catch (err) {
      pushToast({ title: "VM lifecycle action failed", description: formatApiError(err), tone: "error" });
    } finally {
      setBusyId(null);
    }
  };

  const handleConfirmDelete = async () => {
    if (!deleteTarget) return;
    setBusyId(deleteTarget.id);
    try {
      await api.deleteDroplet(deleteTarget.id);
      pushToast({
        title: `Destroyed ${deleteTarget.name}`,
        description: "VirtualBox VM and virtual disk files have been deleted.",
        tone: "warning",
      });
      setDeleteTarget(null);
      await refreshDroplets(false);
    } catch (err) {
      pushToast({ title: "Delete failed", description: formatApiError(err), tone: "error" });
    } finally {
      setBusyId(null);
    }
  };

  return (
    <div className="mx-auto max-w-7xl space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <div className="flex items-center gap-2.5">
            <h1 className="text-xl font-semibold tracking-tight text-ink">Droplets</h1>
            <ScopeBadge mode="real" />
          </div>
          <p className="mt-1 text-xs text-ink-secondary">
            Manage real Ubuntu Server virtual machines running locally inside Oracle VirtualBox.
          </p>
        </div>
        <div className="flex items-center gap-2">
          <div className="relative">
            <Search className="pointer-events-none absolute left-2.5 top-2 h-3.5 w-3.5 text-ink-muted" />
            <input
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Filter droplets..."
              className="h-8 w-56 rounded-md border border-border bg-surface pl-8 pr-3 text-xs text-ink focus:border-brand focus:outline-none"
            />
          </div>
          <Button variant="primary" size="sm" onClick={() => navigate("/droplets/new")}>
            <Plus className="h-3.5 w-3.5" />
            Create Droplet
          </Button>
        </div>
      </div>

      {filtered.length === 0 ? (
        <EmptyState
          icon={<Server className="h-5 w-5" />}
          title={droplets.length === 0 ? "No Droplets yet" : "No matching Droplets"}
          description={
            droplets.length === 0
              ? "Spin up an automated Ubuntu 24.04 LTS Droplet in VirtualBox with SSH keys and localhost port forwarding ready out of the box."
              : "Try clearing your search query."
          }
          action={
            droplets.length === 0 ? (
              <Button variant="primary" size="sm" onClick={() => navigate("/droplets/new")}>
                <Plus className="h-3.5 w-3.5" />
                Create Droplet
              </Button>
            ) : undefined
          }
        />
      ) : (
        <Card className="overflow-hidden">
          <table className="w-full text-left text-xs">
            <thead>
              <tr className="border-b border-border bg-surface-elevated/40 text-[11px] font-medium text-ink-muted">
                <th className="px-4 py-2.5">Hostname</th>
                <th className="px-3 py-2.5">Operating System</th>
                <th className="px-3 py-2.5">Region (Sim)</th>
                <th className="px-3 py-2.5">Status</th>
                <th className="px-3 py-2.5">Compute & Disk</th>
                <th className="px-3 py-2.5">Access Endpoints</th>
                <th className="px-4 py-2.5 text-right">Actions</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-border">
              {filtered.map((d) => (
                <tr key={d.id} className="hover:bg-surface-elevated/40 transition-colors">
                  <td className="px-4 py-3">
                    <button
                      onClick={() => navigate(`/droplets/${d.id}`)}
                      className="font-mono font-semibold text-ink hover:text-brand"
                    >
                      {d.name}
                    </button>
                    <div className="mt-0.5 font-mono text-[10px] text-ink-muted">{d.vboxName}</div>
                  </td>
                  <td className="px-3 py-3 text-ink-secondary">{d.osLabel}</td>
                  <td className="px-3 py-3">
                    <span className="font-mono text-[11px] uppercase text-ink-secondary">
                      {d.region}
                    </span>
                  </td>
                  <td className="px-3 py-3">
                    <DropletStatusBadge status={d.status} />
                    {d.statusMessage && d.status !== "running" && (
                      <div className="mt-1 max-w-[180px] truncate text-[10px] text-ink-muted">
                        {d.statusMessage}
                      </div>
                    )}
                  </td>
                  <td className="px-3 py-3 font-mono text-[11px] text-ink-secondary tabular-nums">
                    {d.vcpus} vCPU · {(d.ramMb / 1024).toFixed(1)} GB · {d.diskGb} GB
                  </td>
                  <td className="px-3 py-3 font-mono text-[11px] tabular-nums">
                    <div className="text-ink">
                      SSH :{d.sshPort} · HTTP :{d.httpPort}
                    </div>
                    <div className="text-[10px] text-ink-muted">
                      sim {d.simulatedPublicIp}
                    </div>
                  </td>
                  <td className="px-4 py-3">
                    <div className="flex items-center justify-end gap-1">
                      {d.status === "stopped" && (
                        <Button
                          variant="ghost"
                          size="xs"
                          loading={busyId === d.id}
                          onClick={() => void runAction(d, "start")}
                          title="Start"
                        >
                          <Play className="h-3.5 w-3.5 text-emerald-400" />
                        </Button>
                      )}
                      {d.status === "running" && (
                        <>
                          <Button
                            variant="ghost"
                            size="xs"
                            onClick={() => {
                              openTerminalTab(d);
                              navigate("/terminal");
                            }}
                            title="SSH Terminal"
                          >
                            <Terminal className="h-3.5 w-3.5 text-brand" />
                          </Button>
                          <Button
                            variant="ghost"
                            size="xs"
                            onClick={() => void api.openExternalUrl(`http://localhost:${d.httpPort}`)}
                            title={`Open http://localhost:${d.httpPort}`}
                          >
                            <ExternalLink className="h-3.5 w-3.5" />
                          </Button>
                          <Button
                            variant="ghost"
                            size="xs"
                            loading={busyId === d.id}
                            onClick={() => void runAction(d, "reboot")}
                            title="Reboot"
                          >
                            <RotateCw className="h-3.5 w-3.5" />
                          </Button>
                          <Button
                            variant="ghost"
                            size="xs"
                            loading={busyId === d.id}
                            onClick={() => void runAction(d, "stop")}
                            title="Stop"
                          >
                            <Square className="h-3 w-3 text-amber-400" />
                          </Button>
                        </>
                      )}
                      <Button
                        variant="ghost"
                        size="xs"
                        onClick={() => setDeleteTarget(d)}
                        title="Destroy Droplet"
                      >
                        <Trash2 className="h-3.5 w-3.5 text-rose-400" />
                      </Button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </Card>
      )}

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        title={`Destroy Droplet "${deleteTarget?.name ?? ""}"?`}
        description="This permanently unregisters the VirtualBox VM and deletes its virtual disk (.vdi), snapshots, and cloud-init seed ISO from your disk. This action cannot be undone."
        confirmLabel="Destroy Droplet"
        confirmWord={deleteTarget?.name}
        loading={busyId === deleteTarget?.id}
        onCancel={() => setDeleteTarget(null)}
        onConfirm={() => void handleConfirmDelete()}
      />
    </div>
  );
}
