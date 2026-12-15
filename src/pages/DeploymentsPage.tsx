import React from "react";
import {
  ExternalLink,
  GitBranch,
  Plus,
  Rocket,
  Trash2,
} from "lucide-react";
import {
  Button,
  Card,
  EmptyState,
  ScopeBadge,
  cn,
} from "@/components/ui/primitives";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import { api, formatApiError } from "@/lib/tauri";

const RUNTIME_PRESETS = {
  node: {
    label: "Node.js",
    buildCommand: "npm install && npm run build",
    startCommand: "npm start",
    appPort: 3000,
  },
  python: {
    label: "Python (Flask / FastAPI / Django)",
    buildCommand: "",
    startCommand: "uvicorn main:app --host 0.0.0.0 --port 8000",
    appPort: 8000,
  },
  docker: {
    label: "Docker / Docker Compose",
    buildCommand: "",
    startCommand: "",
    appPort: 8080,
  },
  static: {
    label: "Static Site (Git + Python/Nginx)",
    buildCommand: "",
    startCommand: "python3 -m http.server 8000",
    appPort: 8000,
  },
};

export function DeploymentsPage() {
  const { droplets, deployments, deploymentLogs, refreshDeployments, pushToast } =
    useCloudLabStore();

  const runningDroplets = droplets.filter((d) => d.status === "running");
  const [dropletId, setDropletId] = React.useState("");
  const [name, setName] = React.useState("my-web-app");
  const [runtime, setRuntime] = React.useState<"node" | "python" | "docker" | "static">("node");
  const [packageManager, setPackageManager] = React.useState("npm");
  const [repoUrl, setRepoUrl] = React.useState("");
  const [branch, setBranch] = React.useState("main");
  const [buildCommand, setBuildCommand] = React.useState(RUNTIME_PRESETS.node.buildCommand);
  const [startCommand, setStartCommand] = React.useState(RUNTIME_PRESETS.node.startCommand);
  const [appPort, setAppPort] = React.useState(String(RUNTIME_PRESETS.node.appPort));
  const [hostPort, setHostPort] = React.useState("");
  const [envPairs, setEnvPairs] = React.useState<{ key: string; value: string }[]>([
    { key: "NODE_ENV", value: "production" },
  ]);
  const [submitting, setSubmitting] = React.useState(false);
  const [selectedDepId, setSelectedDepId] = React.useState<string | null>(null);

  React.useEffect(() => {
    if (!dropletId && runningDroplets.length > 0) {
      setDropletId(runningDroplets[0].id);
    }
  }, [dropletId, runningDroplets]);

  const handleRuntimeChange = (next: "node" | "python" | "docker" | "static") => {
    setRuntime(next);
    setBuildCommand(RUNTIME_PRESETS[next].buildCommand);
    setStartCommand(RUNTIME_PRESETS[next].startCommand);
    setAppPort(String(RUNTIME_PRESETS[next].appPort));
  };

  const handleDeploy = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!dropletId) {
      pushToast({ title: "Select a running Ubuntu Droplet first", tone: "warning" });
      return;
    }
    setSubmitting(true);
    try {
      const created = await api.createDeployment({
        dropletId,
        name: name.trim(),
        runtime,
        packageManager: runtime === "node" ? packageManager : null,
        repoUrl: repoUrl.trim(),
        branch: branch.trim() || "main",
        envVars: envPairs
          .filter((p) => p.key.trim().length > 0)
          .map((p) => [p.key.trim(), p.value]),
        buildCommand: buildCommand.trim(),
        startCommand: startCommand.trim(),
        appPort: Number(appPort) || 3000,
        hostPort: hostPort.trim() ? Number(hostPort) : null,
      });
      setSelectedDepId(created.id);
      await refreshDeployments();
      pushToast({
        title: `Deploying '${created.name}' inside Ubuntu`,
        description: "Streaming live clone, build, service start, and HTTP health check.",
        tone: "info",
      });
    } catch (err) {
      pushToast({ title: "Deployment failed to start", description: formatApiError(err), tone: "error" });
    } finally {
      setSubmitting(false);
    }
  };

  const activeLogs = selectedDepId ? deploymentLogs[selectedDepId] ?? [] : [];

  return (
    <div className="mx-auto max-w-7xl space-y-6">
      <div>
        <div className="flex items-center gap-2.5">
          <h1 className="text-xl font-semibold tracking-tight text-ink">Deployment Center</h1>
          <ScopeBadge mode="real" />
        </div>
        <p className="mt-1 text-xs text-ink-secondary">
          Clone, build, and run Git, Node.js, Python, and Docker applications directly inside your Ubuntu Droplets—verified by a live HTTP health check before marking active.
        </p>
      </div>

      <div className="grid grid-cols-1 gap-5 xl:grid-cols-5">
        {/* Deployment Form */}
        <Card className="p-5 xl:col-span-2">
          <h2 className="text-xs font-semibold uppercase tracking-wider text-ink">
            New Application Deployment
          </h2>
          <form onSubmit={handleDeploy} className="mt-4 space-y-3.5 text-xs">
            <div>
              <label className="block text-ink-secondary">Target Ubuntu Droplet</label>
              <select
                value={dropletId}
                onChange={(e) => setDropletId(e.target.value)}
                className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs text-ink"
              >
                {runningDroplets.length === 0 ? (
                  <option value="">No running Droplets — start one first</option>
                ) : (
                  runningDroplets.map((d) => (
                    <option key={d.id} value={d.id}>
                      {d.name} (127.0.0.1:{d.sshPort})
                    </option>
                  ))
                )}
              </select>
            </div>

            <div className="grid grid-cols-2 gap-2.5">
              <div>
                <label className="block text-ink-secondary">Application Name</label>
                <input
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  required
                  className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                />
              </div>
              <div>
                <label className="block text-ink-secondary">Runtime Stack</label>
                <select
                  value={runtime}
                  onChange={(e) =>
                    handleRuntimeChange(e.target.value as "node" | "python" | "docker" | "static")
                  }
                  className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 text-xs"
                >
                  <option value="node">Node.js</option>
                  <option value="python">Python (venv / pip)</option>
                  <option value="docker">Docker / Compose</option>
                  <option value="static">Static Web</option>
                </select>
              </div>
            </div>

            {runtime === "node" && (
              <div>
                <label className="block text-ink-secondary">Node Package Manager</label>
                <div className="mt-1 flex gap-1.5">
                  {["npm", "pnpm", "yarn"].map((pm) => (
                    <button
                      type="button"
                      key={pm}
                      onClick={() => setPackageManager(pm)}
                      className={cn(
                        "rounded border px-2.5 py-1 font-mono text-[11px]",
                        packageManager === pm
                          ? "border-brand bg-brand-subtle text-brand"
                          : "border-border text-ink-secondary"
                      )}
                    >
                      {pm}
                    </button>
                  ))}
                </div>
              </div>
            )}

            <div className="grid grid-cols-3 gap-2.5">
              <div className="col-span-2">
                <label className="block text-ink-secondary">Git Repository URL</label>
                <input
                  value={repoUrl}
                  onChange={(e) => setRepoUrl(e.target.value)}
                  required
                  placeholder="https://github.com/org/repo.git"
                  className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                />
              </div>
              <div>
                <label className="block text-ink-secondary">Branch</label>
                <input
                  value={branch}
                  onChange={(e) => setBranch(e.target.value)}
                  className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                />
              </div>
            </div>

            <div>
              <label className="block text-ink-secondary">Build Command (runs in Ubuntu)</label>
              <input
                value={buildCommand}
                onChange={(e) => setBuildCommand(e.target.value)}
                placeholder="Optional build step"
                className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
              />
            </div>

            <div>
              <label className="block text-ink-secondary">Start Command (systemd / Docker)</label>
              <input
                value={startCommand}
                onChange={(e) => setStartCommand(e.target.value)}
                placeholder={runtime === "docker" ? "Auto-detects Dockerfile or compose.yml" : "npm start"}
                className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
              />
            </div>

            <div className="grid grid-cols-2 gap-2.5">
              <div>
                <label className="block text-ink-secondary">App Port (Inside Ubuntu)</label>
                <input
                  type="number"
                  value={appPort}
                  onChange={(e) => setAppPort(e.target.value)}
                  className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                />
              </div>
              <div>
                <label className="block text-ink-secondary">Windows Host Port (Auto)</label>
                <input
                  type="number"
                  value={hostPort}
                  onChange={(e) => setHostPort(e.target.value)}
                  placeholder="Auto forward"
                  className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                />
              </div>
            </div>

            {/* Environment Variables */}
            <div className="space-y-1.5">
              <div className="flex items-center justify-between">
                <label className="text-ink-secondary">Environment Variables (.env chmod 600)</label>
                <button
                  type="button"
                  onClick={() => setEnvPairs((p) => [...p, { key: "", value: "" }])}
                  className="inline-flex items-center gap-1 text-[11px] text-brand hover:underline"
                >
                  <Plus className="h-3 w-3" />
                  Add Var
                </button>
              </div>
              {envPairs.map((pair, idx) => (
                <div key={idx} className="grid grid-cols-11 gap-1.5">
                  <input
                    value={pair.key}
                    onChange={(e) =>
                      setEnvPairs((p) =>
                        p.map((x, i) => (i === idx ? { ...x, key: e.target.value } : x))
                      )
                    }
                    placeholder="KEY"
                    className="col-span-5 rounded border border-border bg-canvas px-2 py-1 font-mono text-[11px]"
                  />
                  <input
                    type="password"
                    value={pair.value}
                    onChange={(e) =>
                      setEnvPairs((p) =>
                        p.map((x, i) => (i === idx ? { ...x, value: e.target.value } : x))
                      )
                    }
                    placeholder="value"
                    className="col-span-5 rounded border border-border bg-canvas px-2 py-1 font-mono text-[11px]"
                  />
                  <button
                    type="button"
                    onClick={() => setEnvPairs((p) => p.filter((_, i) => i !== idx))}
                    className="col-span-1 flex items-center justify-center text-ink-muted hover:text-rose-400"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                  </button>
                </div>
              ))}
            </div>

            <Button
              variant="primary"
              className="w-full"
              type="submit"
              loading={submitting}
              disabled={runningDroplets.length === 0}
            >
              <Rocket className="h-3.5 w-3.5" />
              Deploy to Ubuntu Droplet
            </Button>
          </form>
        </Card>

        {/* Active Deployments & Live Pipeline Stream */}
        <div className="space-y-4 xl:col-span-3">
          <Card className="overflow-hidden">
            <div className="border-b border-border px-4 py-3 text-xs font-semibold uppercase tracking-wider text-ink">
              Deployed Applications ({deployments.length})
            </div>
            {deployments.length === 0 ? (
              <div className="p-4">
                <EmptyState
                  icon={<Rocket className="h-5 w-5" />}
                  title="No deployments yet"
                  description="Configure a Git repository on the left to deploy a real Node.js, Python, or Docker app into your local Ubuntu VM."
                />
              </div>
            ) : (
              <div className="divide-y divide-border">
                {deployments.map((dep) => (
                  <div
                    key={dep.id}
                    onClick={() => setSelectedDepId(dep.id)}
                    className={cn(
                      "cursor-pointer px-4 py-3 text-xs transition-colors hover:bg-surface-elevated/40",
                      selectedDepId === dep.id && "bg-surface-elevated/60"
                    )}
                  >
                    <div className="flex items-center justify-between gap-2">
                      <div>
                        <span className="font-semibold text-ink">{dep.name}</span>
                        <span className="ml-2 rounded bg-surface-elevated px-1.5 py-0.5 font-mono text-[10px] uppercase text-ink-muted">
                          {dep.runtime}
                        </span>
                      </div>
                      <div className="flex items-center gap-2">
                        <span
                          className={cn(
                            "rounded border px-2 py-0.5 text-[10px] font-medium",
                            dep.status === "running"
                              ? "border-emerald-500/30 bg-emerald-500/10 text-emerald-400"
                              : dep.status === "failed"
                              ? "border-rose-500/30 bg-rose-500/10 text-rose-400"
                              : "border-amber-500/30 bg-amber-500/10 text-amber-400"
                          )}
                        >
                          {dep.status}
                        </span>
                        {dep.status === "running" && (
                          <Button
                            variant="outline"
                            size="xs"
                            onClick={(e) => {
                              e.stopPropagation();
                              void api.openExternalUrl(dep.healthUrl);
                            }}
                          >
                            <ExternalLink className="h-3 w-3" />
                            Open
                          </Button>
                        )}
                        <Button
                          variant="ghost"
                          size="xs"
                          onClick={(e) => {
                            e.stopPropagation();
                            void api
                              .deleteDeployment(dep.id)
                              .then(() => refreshDeployments());
                          }}
                        >
                          <Trash2 className="h-3.5 w-3.5 text-rose-400" />
                        </Button>
                      </div>
                    </div>
                    <div className="mt-1 flex flex-wrap items-center gap-2 font-mono text-[11px] text-ink-muted">
                      <span>{dep.dropletName}</span>
                      <span>·</span>
                      <span className="inline-flex items-center gap-1">
                        <GitBranch className="h-3 w-3" />
                        {dep.branch}
                      </span>
                      <span>·</span>
                      <span className="text-brand">{dep.healthUrl}</span>
                    </div>
                    {dep.lastError && (
                      <div className="mt-1.5 text-[11px] text-rose-400">{dep.lastError}</div>
                    )}
                  </div>
                ))}
              </div>
            )}
          </Card>

          <Card className="p-4">
            <div className="text-xs font-semibold uppercase tracking-wider text-ink">
              Live Deployment Stream
            </div>
            <div className="mt-2.5 h-60 overflow-y-auto rounded bg-[#080b10] p-3 font-mono text-[11px] text-slate-300 space-y-1">
              {activeLogs.length === 0 ? (
                <div className="text-slate-500">
                  Start or select a deployment to inspect real-time clone, dependency install, build, systemd/Docker startup, and health check output.
                </div>
              ) : (
                activeLogs.map((l, i) => (
                  <div key={i} className={l.isError ? "text-rose-400" : "text-slate-200"}>
                    <span className="text-slate-500">
                      [{new Date(l.timestamp).toLocaleTimeString()}]
                    </span>{" "}
                    <span className="text-sky-400">[{l.stage}]</span> {l.line}
                  </div>
                ))
              )}
            </div>
          </Card>
        </div>
      </div>
    </div>
  );
}
