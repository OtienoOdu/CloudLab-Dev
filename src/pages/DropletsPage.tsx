import React from "react";
import { useNavigate } from "react-router-dom";
import type { ColumnDef } from "@tanstack/react-table";
import {
  ExternalLink,
  MoreHorizontal,
  Play,
  Plus,
  RotateCw,
  Server,
  Square,
  Terminal,
  Trash2,
} from "lucide-react";
import {
  Button,
  ConfirmDialog,
  DropletStatusBadge,
  EmptyState,
} from "@/components/ui/primitives";
import { DataTable } from "@/components/ui/data-table";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import { api, formatApiError } from "@/lib/tauri";
import type { Droplet } from "@/types/cloudlab";

export function DropletsPage() {
  const navigate = useNavigate();
  const { droplets, refreshDroplets, openTerminalTab, pushToast } = useCloudLabStore();
  const [busyId, setBusyId] = React.useState<string | null>(null);
  const [deleteTarget, setDeleteTarget] = React.useState<Droplet | null>(null);

  const runAction = React.useCallback(
    async (droplet: Droplet, action: "start" | "stop" | "reboot") => {
      setBusyId(droplet.id);
      try {
        if (action === "start") {
          await api.startDroplet(droplet.id);
          pushToast({
            title: `Starting ${droplet.name}`,
            description: "Waiting for SSH readiness...",
            tone: "info",
          });
        } else if (action === "stop") {
          await api.stopDroplet(droplet.id, false);
          pushToast({ title: `Stopped ${droplet.name}`, tone: "success" });
        } else {
          await api.rebootDroplet(droplet.id);
          pushToast({ title: `Rebooting ${droplet.name}`, tone: "info" });
        }
        await refreshDroplets(false);
      } catch (err) {
        pushToast({
          title: "VM lifecycle action failed",
          description: formatApiError(err),
          tone: "error",
        });
      } finally {
        setBusyId(null);
      }
    },
    [pushToast, refreshDroplets]
  );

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

  const columns = React.useMemo<ColumnDef<Droplet>[]>(
    () => [
      {
        accessorKey: "name",
        header: "Hostname",
        cell: ({ row }) => {
          const d = row.original;
          return (
            <div>
              <button
                onClick={(e) => {
                  e.stopPropagation();
                  navigate(`/droplets/${d.id}`);
                }}
                className="font-mono font-semibold text-ink hover:text-brand-text"
              >
                {d.name}
              </button>
              <div className="mt-0.5 font-mono text-[10px] text-ink-muted">{d.vboxName}</div>
            </div>
          );
        },
      },
      {
        accessorKey: "osLabel",
        header: "Operating System",
        cell: ({ row }) => (
          <span className="text-ink-secondary">{row.original.osLabel}</span>
        ),
      },
      {
        accessorKey: "region",
        header: "Region (Sim)",
        cell: ({ row }) => (
          <span className="font-mono text-[11px] uppercase text-ink-secondary">
            {row.original.region}
          </span>
        ),
      },
      {
        accessorKey: "status",
        header: "Status",
        cell: ({ row }) => {
          const d = row.original;
          return (
            <div>
              <DropletStatusBadge status={d.status} />
              {d.statusMessage && d.status !== "running" && (
                <div className="mt-0.5 max-w-[180px] truncate text-[10px] text-ink-muted">
                  {d.statusMessage}
                </div>
              )}
            </div>
          );
        },
      },
      {
        accessorKey: "ramMb",
        header: "Compute & Disk",
        cell: ({ row }) => {
          const d = row.original;
          return (
            <span className="font-mono text-[11px] text-ink-secondary tabular-nums">
              {d.vcpus} vCPU · {(d.ramMb / 1024).toFixed(1)} GB · {d.diskGb} GB
            </span>
          );
        },
      },
      {
        accessorKey: "sshPort",
        header: "Endpoints",
        cell: ({ row }) => {
          const d = row.original;
          return (
            <div className="font-mono text-[11px] tabular-nums">
              <div className="text-ink">
                SSH :{d.sshPort} · HTTP :{d.httpPort}
              </div>
              <div className="text-[10px] text-ink-muted">sim {d.simulatedPublicIp}</div>
            </div>
          );
        },
      },
      {
        id: "actions",
        header: () => <div className="text-right">Actions</div>,
        enableSorting: false,
        cell: ({ row }) => {
          const d = row.original;
          return (
            <div
              className="flex items-center justify-end gap-1"
              onClick={(e) => e.stopPropagation()}
            >
              {d.status === "running" && (
                <Button
                  variant="ghost"
                  size="xs"
                  onClick={() => {
                    openTerminalTab(d);
                    navigate("/terminal");
                  }}
                  title="Open SSH Terminal"
                >
                  <Terminal className="h-3.5 w-3.5 text-brand-text" />
                </Button>
              )}
              {d.status === "stopped" && (
                <Button
                  variant="ghost"
                  size="xs"
                  loading={busyId === d.id}
                  onClick={() => void runAction(d, "start")}
                  title="Start VM"
                >
                  <Play className="h-3.5 w-3.5 text-status-ok" />
                </Button>
              )}
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button variant="ghost" size="xs" title="More actions">
                    <MoreHorizontal className="h-4 w-4 text-ink-secondary" />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  <DropdownMenuItem onClick={() => navigate(`/droplets/${d.id}`)}>
                    <Server className="h-3.5 w-3.5 text-ink-muted" />
                    Manage Droplet
                  </DropdownMenuItem>
                  {d.status === "running" && (
                    <>
                      <DropdownMenuItem
                        onClick={() => {
                          openTerminalTab(d);
                          navigate("/terminal");
                        }}
                      >
                        <Terminal className="h-3.5 w-3.5 text-brand-text" />
                        Open SSH Terminal
                      </DropdownMenuItem>
                      <DropdownMenuItem
                        onClick={() =>
                          void api.openExternalUrl(`http://localhost:${d.httpPort}`)
                        }
                      >
                        <ExternalLink className="h-3.5 w-3.5 text-ink-muted" />
                        Open HTTP (:{d.httpPort})
                      </DropdownMenuItem>
                      <DropdownMenuSeparator />
                      <DropdownMenuItem onClick={() => void runAction(d, "reboot")}>
                        <RotateCw className="h-3.5 w-3.5 text-ink-muted" />
                        Reboot VM
                      </DropdownMenuItem>
                      <DropdownMenuItem onClick={() => void runAction(d, "stop")}>
                        <Square className="h-3.5 w-3.5 text-status-warn" />
                        Shut Down VM
                      </DropdownMenuItem>
                    </>
                  )}
                  {d.status === "stopped" && (
                    <DropdownMenuItem onClick={() => void runAction(d, "start")}>
                      <Play className="h-3.5 w-3.5 text-status-ok" />
                      Start VM
                    </DropdownMenuItem>
                  )}
                  <DropdownMenuSeparator />
                  <DropdownMenuItem
                    onClick={() => setDeleteTarget(d)}
                    className="text-status-danger focus:text-status-danger"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                    Destroy Droplet
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            </div>
          );
        },
      },
    ],
    [busyId, navigate, openTerminalTab, runAction]
  );

  return (
    <div className="mx-auto max-w-7xl space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-ink">Droplets</h1>
          <p className="mt-1 text-xs text-ink-secondary">
            Manage real Ubuntu Server virtual machines running locally inside Oracle VirtualBox.
          </p>
        </div>
        <Button variant="primary" size="sm" onClick={() => navigate("/droplets/new")}>
          <Plus className="h-3.5 w-3.5" />
          New Droplet
        </Button>
      </div>

      {droplets.length === 0 ? (
        <EmptyState
          icon={<Server className="h-5 w-5" />}
          title="No Droplets yet"
          description="Spin up an automated Ubuntu 24.04 LTS Droplet in VirtualBox with SSH keys and localhost port forwarding ready out of the box."
          action={
            <Button variant="primary" size="sm" onClick={() => navigate("/droplets/new")}>
              <Plus className="h-3.5 w-3.5" />
              Create Droplet
            </Button>
          }
        />
      ) : (
        <DataTable
          columns={columns}
          data={droplets}
          searchPlaceholder="Filter droplets by name, OS, region, status..."
          onRowClick={(d) => navigate(`/droplets/${d.id}`)}
        />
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
