import React from "react";
import type { ColumnDef } from "@tanstack/react-table";
import { RefreshCw } from "lucide-react";
import { Button, StatusDot } from "@/components/ui/primitives";
import { DataTable } from "@/components/ui/data-table";
import { SelectNative } from "@/components/ui/input";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import type { ActivityEvent } from "@/types/cloudlab";

export function ActivityPage() {
  const { activities, refreshActivities } = useCloudLabStore();
  const [severity, setSeverity] = React.useState("all");

  const filtered = React.useMemo(
    () =>
      activities.filter((ev) => severity === "all" || ev.severity === severity),
    [activities, severity]
  );

  const columns = React.useMemo<ColumnDef<ActivityEvent>[]>(
    () => [
      {
        accessorKey: "severity",
        header: "Level",
        cell: ({ row }) => {
          const sev = row.original.severity;
          const st =
            sev === "success"
              ? "ok"
              : sev === "error"
              ? "error"
              : sev === "warning"
              ? "warn"
              : "idle";
          return <StatusDot status={st} label={sev} />;
        },
      },
      {
        accessorKey: "title",
        header: "Event",
        cell: ({ row }) => {
          const ev = row.original;
          return (
            <div>
              <div className="font-medium text-ink">{ev.title}</div>
              {ev.details && (
                <div className="mt-0.5 text-[11px] text-ink-secondary">{ev.details}</div>
              )}
            </div>
          );
        },
      },
      {
        accessorKey: "dropletName",
        header: "Droplet",
        cell: ({ row }) =>
          row.original.dropletName ? (
            <span className="rounded border border-border bg-surface-elevated px-1.5 py-0.5 font-mono text-[11px] text-ink-secondary">
              {row.original.dropletName}
            </span>
          ) : (
            <span className="text-ink-muted">—</span>
          ),
      },
      {
        accessorKey: "createdAt",
        header: "Timestamp",
        cell: ({ row }) => (
          <span className="font-mono text-[11px] text-ink-muted tabular-nums whitespace-nowrap">
            {new Date(row.original.createdAt).toLocaleString()}
          </span>
        ),
      },
    ],
    []
  );

  return (
    <div className="mx-auto max-w-6xl space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-ink">Activity &amp; Audit Log</h1>
          <p className="mt-1 text-xs text-ink-secondary">
            Persistent local SQLite timeline of VM provisioning, lifecycle actions, deployments, snapshots, OTA updates, and firewall changes.
          </p>
        </div>
        <Button variant="secondary" size="sm" onClick={() => void refreshActivities()}>
          <RefreshCw className="h-3.5 w-3.5" />
          Refresh
        </Button>
      </div>

      <DataTable
        columns={columns}
        data={filtered}
        pageSize={25}
        searchPlaceholder="Search events, details, or Droplet name..."
        emptyMessage="No recorded activity events yet."
        toolbar={
          <SelectNative
            value={severity}
            onChange={(e) => setSeverity(e.target.value)}
            className="w-36"
          >
            <option value="all">All Severities</option>
            <option value="info">Info</option>
            <option value="success">Success</option>
            <option value="warning">Warning</option>
            <option value="error">Error</option>
          </SelectNative>
        }
      />
    </div>
  );
}
