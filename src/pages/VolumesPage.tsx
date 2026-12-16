import React from "react";
import { HardDrive, Plus, Trash2 } from "lucide-react";
import { Button, Card, EmptyState, ScopeBadge } from "@/components/ui/primitives";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import { api, formatApiError, isTauriRuntime } from "@/lib/tauri";
import type { VolumeRecord } from "@/types/cloudlab";

export function VolumesPage() {
  const { droplets, pushToast } = useCloudLabStore();
  const [volumes, setVolumes] = React.useState<VolumeRecord[]>([]);
  const [name, setName] = React.useState("data-vol-01");
  const [sizeGb, setSizeGb] = React.useState("10");
  const [dropletId, setDropletId] = React.useState("");
  const [busy, setBusy] = React.useState(false);

  const load = React.useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      setVolumes(await api.listVolumes());
    } catch {
      // ignore
    }
  }, []);

  React.useEffect(() => {
    void load();
  }, [load]);

  const handleCreate = async (e: React.FormEvent) => {
    e.preventDefault();
    setBusy(true);
    try {
      await api.createVolume(name.trim(), Number(sizeGb) || 10, dropletId || null);
      pushToast({
        title: `Created ${sizeGb} GB VirtualBox VDI volume`,
        description: "Attach to a stopped Droplet and format inside Ubuntu with mkfs.ext4.",
        tone: "success",
      });
      await load();
    } catch (err) {
      pushToast({ title: "Volume creation failed", description: formatApiError(err), tone: "error" });
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="mx-auto max-w-6xl space-y-5">
      <div>
        <div className="flex items-center gap-2.5">
          <h1 className="text-xl font-semibold tracking-tight text-ink">Block Storage Volumes</h1>
          <ScopeBadge mode="real" />
        </div>
        <p className="mt-1 text-xs text-ink-secondary">
          Creates real dynamically-allocated VirtualBox <code className="font-mono text-ink">.vdi</code> secondary disks for practicing Linux partitioning, <code className="font-mono text-ink">mkfs.ext4</code>, and <code className="font-mono text-ink">/etc/fstab</code> mounts.
        </p>
      </div>

      <Card className="p-4">
        <form onSubmit={handleCreate} className="grid grid-cols-12 gap-2.5 text-xs">
          <input
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="Volume name"
            className="col-span-4 rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
          />
          <input
            type="number"
            min={1}
            max={200}
            value={sizeGb}
            onChange={(e) => setSizeGb(e.target.value)}
            placeholder="Size (GB)"
            className="col-span-2 rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
          />
          <select
            value={dropletId}
            onChange={(e) => setDropletId(e.target.value)}
            className="col-span-4 rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
          >
            <option value="">Unattached (create standalone VDI)</option>
            {droplets.map((d) => (
              <option key={d.id} value={d.id}>
                Attach to {d.name} ({d.status})
              </option>
            ))}
          </select>
          <Button variant="primary" size="sm" type="submit" loading={busy} className="col-span-2">
            <Plus className="h-3.5 w-3.5" />
            Create VDI
          </Button>
        </form>
      </Card>

      {volumes.length === 0 ? (
        <EmptyState
          icon={<HardDrive className="h-5 w-5" />}
          title="No block storage volumes yet"
          description="Create a real VirtualBox VDI volume above to practice mounting extra storage disks inside Ubuntu."
        />
      ) : (
        <Card className="overflow-hidden">
          <table className="w-full text-left text-xs">
            <thead>
              <tr className="border-b border-border bg-surface-elevated/40 text-[11px] text-ink-muted">
                <th className="px-4 py-2.5">Name</th>
                <th className="px-3 py-2.5">Size</th>
                <th className="px-3 py-2.5">Filesystem</th>
                <th className="px-3 py-2.5">Local VDI File</th>
                <th className="px-4 py-2.5 text-right">Action</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-border">
              {volumes.map((v) => (
                <tr key={v.id}>
                  <td className="px-4 py-3 font-mono font-semibold text-ink">{v.name}</td>
                  <td className="px-3 py-3 font-mono">{v.sizeGb} GB</td>
                  <td className="px-3 py-3 font-mono text-ink-secondary">{v.filesystem}</td>
                  <td className="px-3 py-3 font-mono text-[11px] text-ink-muted truncate max-w-sm">
                    {v.filePath}
                  </td>
                  <td className="px-4 py-3 text-right">
                    <Button
                      variant="ghost"
                      size="xs"
                      onClick={() => void api.deleteVolume(v.id).then(() => load())}
                    >
                      <Trash2 className="h-3.5 w-3.5 text-status-danger" />
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </Card>
      )}
    </div>
  );
}
