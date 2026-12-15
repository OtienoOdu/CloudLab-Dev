import React from "react";
import { Activity, RefreshCw, Search } from "lucide-react";
import { Button, Card, EmptyState, cn } from "@/components/ui/primitives";
import { useCloudLabStore } from "@/stores/useCloudLabStore";

export function ActivityPage() {
  const { activities, refreshActivities } = useCloudLabStore();
  const [query, setQuery] = React.useState("");
  const [severity, setSeverity] = React.useState("all");

  const filtered = activities.filter((ev) => {
    const matchQ =
      ev.title.toLowerCase().includes(query.toLowerCase()) ||
      (ev.details ?? "").toLowerCase().includes(query.toLowerCase()) ||
      (ev.dropletName ?? "").toLowerCase().includes(query.toLowerCase());
    const matchSev = severity === "all" || ev.severity === severity;
    return matchQ && matchSev;
  });

  return (
    <div className="mx-auto max-w-6xl space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-ink">Activity & Audit Log</h1>
          <p className="mt-1 text-xs text-ink-secondary">
            Persistent local SQLite timeline of VM provisioning, lifecycle actions, deployments, snapshots, and firewall changes.
          </p>
        </div>
        <div className="flex items-center gap-2">
          <div className="relative">
            <Search className="pointer-events-none absolute left-2.5 top-2 h-3.5 w-3.5 text-ink-muted" />
            <input
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Search events..."
              className="h-8 w-52 rounded-md border border-border bg-surface pl-8 pr-3 text-xs text-ink"
            />
          </div>
          <select
            value={severity}
            onChange={(e) => setSeverity(e.target.value)}
            className="h-8 rounded-md border border-border bg-surface px-2.5 text-xs text-ink"
          >
            <option value="all">All Severities</option>
            <option value="info">Info</option>
            <option value="success">Success</option>
            <option value="warning">Warning</option>
            <option value="error">Error</option>
          </select>
          <Button variant="secondary" size="sm" onClick={() => void refreshActivities()}>
            <RefreshCw className="h-3.5 w-3.5" />
            Refresh
          </Button>
        </div>
      </div>

      {filtered.length === 0 ? (
        <EmptyState
          icon={<Activity className="h-5 w-5" />}
          title="No recorded activity events"
          description="Provision a Droplet, deploy an app, or modify firewall rules to populate your audit timeline."
        />
      ) : (
        <Card className="divide-y divide-border overflow-hidden">
          {filtered.map((ev) => (
            <div key={ev.id} className="flex items-start justify-between gap-4 px-4 py-3 text-xs">
              <div className="flex items-start gap-3">
                <span
                  className={cn(
                    "mt-1 h-2 w-2 shrink-0 rounded-full",
                    ev.severity === "success"
                      ? "bg-emerald-400"
                      : ev.severity === "error"
                      ? "bg-rose-400"
                      : ev.severity === "warning"
                      ? "bg-amber-400"
                      : "bg-sky-400"
                  )}
                />
                <div>
                  <div className="font-medium text-ink">
                    {ev.title}
                    {ev.dropletName && (
                      <span className="ml-2 rounded bg-surface-elevated px-1.5 py-0.5 font-mono text-[10px] text-ink-secondary">
                        {ev.dropletName}
                      </span>
                    )}
                  </div>
                  {ev.details && (
                    <div className="mt-0.5 text-[11px] text-ink-secondary">{ev.details}</div>
                  )}
                </div>
              </div>
              <div className="shrink-0 font-mono text-[11px] text-ink-muted tabular-nums">
                {new Date(ev.createdAt).toLocaleString()}
              </div>
            </div>
          ))}
        </Card>
      )}
    </div>
  );
}
