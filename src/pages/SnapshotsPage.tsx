import React from "react";
import { AlertTriangle, Camera, RotateCcw, Trash2 } from "lucide-react";
import { Button, Card, EmptyState, ScopeBadge } from "@/components/ui/primitives";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import { api, formatApiError, isTauriRuntime } from "@/lib/tauri";
import type { SnapshotRecord } from "@/types/cloudlab";

export function SnapshotsPage() {
  const { droplets, pushToast, refreshDroplets } = useCloudLabStore();
  const [selectedDropletId, setSelectedDropletId] = React.useState("");
  const [snapshots, setSnapshots] = React.useState<SnapshotRecord[]>([]);
  const [name, setName] = React.useState("");
  const [description, setDescription] = React.useState("");
  const [busy, setBusy] = React.useState(false);

  React.useEffect(() => {
    if (!selectedDropletId && droplets.length > 0) {
      setSelectedDropletId(droplets[0].id);
    }
  }, [droplets, selectedDropletId]);

  const load = React.useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      setSnapshots(await api.listSnapshots(selectedDropletId || undefined));
    } catch {
      // ignore
    }
  }, [selectedDropletId]);

  React.useEffect(() => {
    void load();
  }, [load]);

  const handleCreate = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!selectedDropletId || !name.trim()) return;
    setBusy(true);
    try {
      const next = await api.createSnapshot(selectedDropletId, name.trim(), description.trim());
      setSnapshots(next);
      setName("");
      setDescription("");
      pushToast({ title: "VirtualBox snapshot created", tone: "success" });
    } catch (err) {
      pushToast({ title: "Snapshot failed", description: formatApiError(err), tone: "error" });
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="mx-auto max-w-6xl space-y-5">
      <div>
        <div className="flex items-center gap-2.5">
          <h1 className="text-xl font-semibold tracking-tight text-ink">Snapshots</h1>
          <ScopeBadge mode="real" />
        </div>
        <p className="mt-1 text-xs text-ink-secondary">
          Point-in-time VirtualBox VM snapshots. Take a snapshot before risky firewall edits, upgrades, or Broken Server recovery exercises.
        </p>
      </div>

      <div className="flex items-start gap-2.5 rounded-md border border-border-strong bg-surface-elevated p-3 text-xs text-status-warn">
        <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
        <span>
          <strong>Storage Advisory:</strong> Each VirtualBox snapshot creates a differencing disk that grows as Ubuntu writes new blocks. Delete obsolete snapshots to reclaim host disk space.
        </span>
      </div>

      <Card className="p-4">
        <form onSubmit={handleCreate} className="grid grid-cols-12 gap-2.5">
          <select
            value={selectedDropletId}
            onChange={(e) => setSelectedDropletId(e.target.value)}
            className="col-span-3 rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
          >
            {droplets.length === 0 ? (
              <option value="">No Droplets</option>
            ) : (
              droplets.map((d) => (
                <option key={d.id} value={d.id}>
                  {d.name}
                </option>
              ))
            )}
          </select>
          <input
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="Snapshot name"
            className="col-span-3 rounded-md border border-border bg-canvas px-3 py-1.5 text-xs"
          />
          <input
            value={description}
            onChange={(e) => setDescription(e.target.value)}
            placeholder="Notes (e.g. clean Ubuntu + Nginx baseline)"
            className="col-span-4 rounded-md border border-border bg-canvas px-3 py-1.5 text-xs"
          />
          <Button
            variant="primary"
            size="sm"
            type="submit"
            loading={busy}
            disabled={!selectedDropletId || !name.trim()}
            className="col-span-2"
          >
            Create Snapshot
          </Button>
        </form>
      </Card>

      {snapshots.length === 0 ? (
        <EmptyState
          icon={<Camera className="h-5 w-5" />}
          title="No VirtualBox snapshots yet"
          description="Select a Droplet above to capture a live or offline snapshot that you can roll back to at any time."
        />
      ) : (
        <Card className="overflow-hidden">
          <table className="w-full text-left text-xs">
            <thead>
              <tr className="border-b border-border bg-surface-elevated/40 text-[11px] text-ink-muted">
                <th className="px-4 py-2.5">Snapshot</th>
                <th className="px-3 py-2.5">Droplet</th>
                <th className="px-3 py-2.5">Description</th>
                <th className="px-3 py-2.5">UUID</th>
                <th className="px-4 py-2.5 text-right">Actions</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-border">
              {snapshots.map((s) => {
                const dName = droplets.find((d) => d.id === s.dropletId)?.name ?? s.dropletId.slice(0, 8);
                return (
                  <tr key={s.vboxSnapshotUuid} className="hover:bg-surface-elevated/40">
                    <td className="px-4 py-3 font-semibold text-ink">
                      {s.name}
                      {s.isCurrent && (
                        <span className="ml-2 rounded bg-brand-subtle px-1.5 py-0.5 text-[10px] text-brand">
                          Current
                        </span>
                      )}
                    </td>
                    <td className="px-3 py-3 font-mono text-ink-secondary">{dName}</td>
                    <td className="px-3 py-3 text-ink-secondary">{s.description || "—"}</td>
                    <td className="px-3 py-3 font-mono text-[11px] text-ink-muted">
                      {s.vboxSnapshotUuid.slice(0, 12)}
                    </td>
                    <td className="px-4 py-3 text-right space-x-1.5">
                      <Button
                        variant="secondary"
                        size="xs"
                        onClick={() =>
                          void api
                            .restoreSnapshot(s.dropletId, s.vboxSnapshotUuid)
                            .then(() => {
                              pushToast({ title: `Restored '${s.name}'`, tone: "warning" });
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
                            .deleteSnapshot(s.dropletId, s.vboxSnapshotUuid)
                            .then(setSnapshots)
                            .catch((e) =>
                              pushToast({ title: "Delete failed", description: formatApiError(e), tone: "error" })
                            )
                        }
                      >
                        <Trash2 className="h-3.5 w-3.5 text-status-danger" />
                      </Button>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </Card>
      )}
    </div>
  );
}
