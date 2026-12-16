import React from "react";
import { useNavigate } from "react-router-dom";
import { Plus, Server, Terminal as TerminalIcon, X } from "lucide-react";
import { Button, Card, EmptyState, ScopeBadge, cn } from "@/components/ui/primitives";
import { XTermSession } from "@/components/terminal/XTermSession";
import { useCloudLabStore } from "@/stores/useCloudLabStore";

export function TerminalPage() {
  const navigate = useNavigate();
  const {
    droplets,
    terminalTabs,
    activeTerminalSessionId,
    openTerminalTab,
    closeTerminalTab,
    setActiveTerminalTab,
  } = useCloudLabStore();

  const runningDroplets = droplets.filter((d) => d.status === "running");
  const [selectedDropletId, setSelectedDropletId] = React.useState<string>("");

  React.useEffect(() => {
    if (!selectedDropletId && runningDroplets.length > 0) {
      setSelectedDropletId(runningDroplets[0].id);
    }
  }, [runningDroplets, selectedDropletId]);

  const handleOpenNew = () => {
    const target = runningDroplets.find((d) => d.id === selectedDropletId) ?? runningDroplets[0];
    if (target) {
      openTerminalTab(target);
    }
  };

  return (
    <div className="flex h-[calc(100vh-6.5rem)] flex-col gap-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <div className="flex items-center gap-2.5">
            <h1 className="text-xl font-semibold tracking-tight text-ink">Linux SSH Terminal</h1>
            <ScopeBadge mode="real" />
          </div>
          <p className="mt-0.5 text-xs text-ink-secondary">
            Real interactive Ubuntu shell over SSH. Commands execute strictly inside your VirtualBox VM—never on the Windows host.
          </p>
        </div>

        <div className="flex items-center gap-2">
          <select
            value={selectedDropletId}
            onChange={(e) => setSelectedDropletId(e.target.value)}
            disabled={runningDroplets.length === 0}
            className="h-8 rounded-md border border-border bg-surface px-3 font-mono text-xs text-ink focus:border-brand focus:outline-none disabled:opacity-50"
          >
            {runningDroplets.length === 0 ? (
              <option value="">No running Droplets</option>
            ) : (
              runningDroplets.map((d) => (
                <option key={d.id} value={d.id}>
                  {d.name} ({d.sshUser}@:{d.sshPort})
                </option>
              ))
            )}
          </select>
          <Button
            variant="primary"
            size="sm"
            disabled={runningDroplets.length === 0}
            onClick={handleOpenNew}
          >
            <Plus className="h-3.5 w-3.5" />
            New SSH Tab
          </Button>
        </div>
      </div>

      {terminalTabs.length === 0 ? (
        <div className="flex-1">
          <EmptyState
            icon={<TerminalIcon className="h-5 w-5" />}
            title="No active SSH terminal sessions"
            description={
              runningDroplets.length > 0
                ? "Select a running Ubuntu Droplet above and click New SSH Tab to launch a full interactive shell (supports nano, vim, apt, systemctl, docker, ufw, git, node, python)."
                : "Start or create an Ubuntu Droplet first to connect via SSH."
            }
            action={
              runningDroplets.length > 0 ? (
                <Button variant="primary" size="sm" onClick={handleOpenNew}>
                  <TerminalIcon className="h-3.5 w-3.5" />
                  Connect to {runningDroplets[0].name}
                </Button>
              ) : (
                <Button variant="primary" size="sm" onClick={() => navigate("/droplets/new")}>
                  <Server className="h-3.5 w-3.5" />
                  Create Ubuntu Droplet
                </Button>
              )
            }
          />
        </div>
      ) : (
        <Card className="flex min-h-0 flex-1 flex-col overflow-hidden">
          {/* Tab Strip */}
          <div className="flex items-center gap-1 overflow-x-auto border-b border-border bg-surface px-2 pt-1.5">
            {terminalTabs.map((tab) => {
              const isActive = tab.sessionId === activeTerminalSessionId;
              return (
                <div
                  key={tab.sessionId}
                  onClick={() => setActiveTerminalTab(tab.sessionId)}
                  className={cn(
                    "group flex cursor-pointer items-center gap-2 rounded-t-md border-x border-t px-3 py-1.5 font-mono text-xs transition-colors",
                    isActive
                      ? "border-border-strong bg-surface-elevated text-ink"
                      : "border-transparent text-ink-secondary hover:bg-surface-elevated hover:text-ink"
                  )}
                >
                  <span
                    className={cn(
                      "h-1.5 w-1.5 rounded-full",
                      tab.status === "connected"
                        ? "bg-emerald-500"
                        : tab.status === "connecting"
                        ? "bg-amber-400"
                        : "bg-red-500"
                    )}
                  />
                  <span>{tab.dropletName}</span>
                  <button
                    onClick={(e) => {
                      e.stopPropagation();
                      closeTerminalTab(tab.sessionId);
                    }}
                    className="rounded p-0.5 text-ink-muted hover:bg-surface-elevated hover:text-ink"
                  >
                    <X className="h-3 w-3" />
                  </button>
                </div>
              );
            })}
          </div>

          {/* Mounted Terminal Instances */}
          <div className="min-h-0 flex-1">
            {terminalTabs.map((tab) => (
              <XTermSession
                key={tab.sessionId}
                sessionId={tab.sessionId}
                dropletId={tab.dropletId}
                dropletName={tab.dropletName}
                sshUser={tab.sshUser}
                sshPort={tab.sshPort}
                active={tab.sessionId === activeTerminalSessionId}
              />
            ))}
          </div>
        </Card>
      )}
    </div>
  );
}
