import React from "react";
import { useNavigate, useParams } from "react-router-dom";
import {
  AlertTriangle,
  ArrowLeft,
  CheckCircle2,
  Copy,
  Eye,
  EyeOff,
  ExternalLink,
  Play,
  Plus,
  Rocket,
  RotateCw,
  Save,
  ShieldCheck,
  Square,
  Terminal,
  Trash2,
  XCircle,
} from "lucide-react";
import { Button, Card, StatusDot, cn, formatBytes } from "@/components/ui/primitives";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import { api, events, formatApiError, isTauriRuntime } from "@/lib/tauri";
import type {
  DoPreflightResult,
  NginxRouteRule,
  NginxValidationResult,
  ProjectDeploymentRecord,
  ProjectEnvVar,
  ProjectRecord,
  TransferProgressEvent,
} from "@/types/cloudlab";

type TabId =
  | "overview"
  | "services"
  | "deployments"
  | "environment"
  | "nginx"
  | "preflight"
  | "logs"
  | "settings";

export function ProjectDetailPage() {
  const { id } = useParams<{ id: string }>();
  const navigate = useNavigate();
  const { droplets, deploymentLogs, pushToast } = useCloudLabStore();

  const [project, setProject] = React.useState<ProjectRecord | null>(null);
  const [tab, setTab] = React.useState<TabId>("overview");
  const [dropletId, setDropletId] = React.useState("");
  const [environment, setEnvironment] = React.useState<"development" | "staging" | "production">("production");
  const [deployments, setDeployments] = React.useState<ProjectDeploymentRecord[]>([]);
  const [activeDepId, setActiveDepId] = React.useState<string | null>(null);
  const [transferProg, setTransferProg] = React.useState<TransferProgressEvent | null>(null);
  const [deploying, setDeploying] = React.useState(false);

  // Environment variables
  const [envVars, setEnvVars] = React.useState<ProjectEnvVar[]>([]);
  const [revealedKeys, setRevealedKeys] = React.useState<Record<string, boolean>>({});
  const [envImportText, setEnvImportText] = React.useState("");

  // Service logs
  const [serviceOutput, setServiceOutput] = React.useState("");

  // Nginx Editor
  const [nginxRoutes, setNginxRoutes] = React.useState<NginxRouteRule[]>([
    { path: "/", targetType: "static", targetValue: "/opt/cloudlab/projects/app/frontend/dist", websocket: false },
    { path: "/api", targetType: "proxy", targetValue: "http://127.0.0.1:8000", websocket: true },
  ]);
  const [nginxServerNames, setNginxServerNames] = React.useState("_");
  const [nginxRawOverride, setNginxRawOverride] = React.useState("");
  const [nginxResult, setNginxResult] = React.useState<NginxValidationResult | null>(null);
  const [applyingNginx, setApplyingNginx] = React.useState(false);

  // v0.2.1 Settings & DigitalOcean Pre-Flight
  const [composeFile, setComposeFile] = React.useState("docker-compose.yml");
  const [envFileName, setEnvFileName] = React.useState(".env");
  const [proxyMode, setProxyMode] = React.useState("cloudlab_nginx");
  const [buildTimeoutSecs, setBuildTimeoutSecs] = React.useState(1200);
  const [exclusionsText, setExclusionsText] = React.useState("");
  const [savingSettings, setSavingSettings] = React.useState(false);
  const [preflight, setPreflight] = React.useState<DoPreflightResult | null>(null);
  const [runningPreflight, setRunningPreflight] = React.useState(false);
  const [runningSwap, setRunningSwap] = React.useState(false);
  const [runningRebootTest, setRunningRebootTest] = React.useState(false);
  const [runningHarden, setRunningHarden] = React.useState(false);
  const [runningDoctor, setRunningDoctor] = React.useState(false);
  const [doctorReport, setDoctorReport] = React.useState<Record<string, unknown> | null>(null);
  const [doExportScript, setDoExportScript] = React.useState("");

  const loadAll = React.useCallback(async () => {
    if (!id || !isTauriRuntime()) return;
    try {
      const [allProjects, deps, vars] = await Promise.all([
        api.listProjects(),
        api.listProjectDeployments(id),
        api.listProjectEnvVars(id, environment),
      ]);
      const found = allProjects.find((p) => p.id === id) ?? null;
      setProject(found);
      setDeployments(deps);
      setEnvVars(vars);
      if (deps.length > 0 && !activeDepId) setActiveDepId(deps[0].id);
      if (found?.targetDropletId && !dropletId) {
        setDropletId(found.targetDropletId);
      } else if (!dropletId && droplets.length > 0) {
        setDropletId(droplets[0].id);
      }
      if (found) {
        setComposeFile(found.composeFile || "docker-compose.yml");
        setEnvFileName(found.envFileName || ".env");
        setProxyMode(found.proxyMode || "cloudlab_nginx");
        setBuildTimeoutSecs(found.buildTimeoutSecs || 1200);
        setExclusionsText((found.exclusions || []).join(", "));
        const autoRoutes: NginxRouteRule[] = found.services
          .filter((s) => s.deployMethod === "static" || s.port > 0)
          .filter((s) => s.runtime !== "postgres" && s.runtime !== "redis")
          .map((s) =>
            s.deployMethod === "static"
              ? {
                  path: s.routePath || "/",
                  targetType: "static",
                  targetValue: `${found.remoteBaseDir}/${s.rootDir === "." ? "" : s.rootDir + "/"}${s.outputDir}`.replace(/\/+/g, "/"),
                  websocket: false,
                }
              : {
                  path: s.routePath || (s.serviceType === "backend" ? "/api" : "/"),
                  targetType: "proxy",
                  targetValue: `http://127.0.0.1:${s.port}`,
                  websocket: true,
                }
          );
        if (autoRoutes.length > 0) setNginxRoutes(autoRoutes);
      }
    } catch {
      // ignore
    }
  }, [id, environment, droplets, dropletId, activeDepId]);

  React.useEffect(() => {
    void loadAll();
  }, [loadAll]);

  React.useEffect(() => {
    let unsub: (() => void) | null = null;
    void events
      .onTransferProgress((ev) => {
        if (ev.projectId === id) setTransferProg(ev);
      })
      .then((u) => {
        unsub = u;
      });
    return () => {
      if (unsub) unsub();
    };
  }, [id]);

  if (!project) {
    return (
      <div className="mx-auto max-w-5xl space-y-4">
        <Button variant="ghost" size="sm" onClick={() => navigate("/projects")}>
          <ArrowLeft className="h-3.5 w-3.5" />
          Back to Projects
        </Button>
        <Card className="p-6 text-xs text-ink-secondary">Project not found.</Card>
      </div>
    );
  }

  const targetDroplet = droplets.find((d) => d.id === dropletId);
  const liveLogs = activeDepId ? deploymentLogs[activeDepId] ?? [] : [];

  const handleDeploy = async () => {
    if (!dropletId) {
      pushToast({ title: "Select a running Ubuntu Droplet first", tone: "warning" });
      return;
    }
    setDeploying(true);
    setTransferProg(null);
    try {
      const rec = await api.deployProject(project.id, dropletId, environment);
      setActiveDepId(rec.id);
      setTab("deployments");
      await loadAll();
      pushToast({ title: `Deploying '${project.name}'`, description: "Streaming real Ubuntu deployment pipeline.", tone: "info" });
    } catch (err) {
      pushToast({ title: "Deployment failed to start", description: formatApiError(err), tone: "error" });
    } finally {
      setDeploying(false);
    }
  };

  const handleSaveEnv = async () => {
    try {
      const saved = await api.saveProjectEnvVars(project.id, environment, envVars);
      setEnvVars(saved);
      pushToast({ title: `Saved ${saved.length} ${environment} environment variable(s)`, tone: "success" });
    } catch (err) {
      pushToast({ title: "Save failed", description: formatApiError(err), tone: "error" });
    }
  };

  const handleImportEnvBlock = () => {
    const parsed: ProjectEnvVar[] = [];
    for (const line of envImportText.split("\n")) {
      const t = line.trim();
      if (!t || t.startsWith("#")) continue;
      const idx = t.indexOf("=");
      if (idx > 0) {
        parsed.push({
          id: "",
          projectId: project.id,
          serviceName: null,
          environment,
          key: t.slice(0, idx).trim(),
          value: t.slice(idx + 1).trim(),
          description: "",
          required: true,
          isSecret: true,
        });
      }
    }
    if (parsed.length > 0) {
      setEnvVars((prev) => [...prev, ...parsed]);
      setEnvImportText("");
      pushToast({ title: `Imported ${parsed.length} variables (click Save to persist)`, tone: "info" });
    }
  };

  const handleExportEnvTemplate = async () => {
    const template = envVars.map((v) => `${v.key}=`).join("\n");
    await navigator.clipboard.writeText(template);
    pushToast({ title: "Copied .env.example template (no secret values)", tone: "info" });
  };

  const handleServiceControl = async (
    svcName: string,
    action: "start" | "stop" | "restart" | "logs" | "status"
  ) => {
    if (!dropletId) return;
    try {
      const out = await api.controlProjectService(dropletId, project.slug, svcName, action);
      setServiceOutput(out);
      pushToast({ title: `Service '${svcName}': ${action}`, tone: "info" });
    } catch (err) {
      pushToast({ title: "Service action failed", description: formatApiError(err), tone: "error" });
    }
  };

  const handleApplyNginx = async () => {
    if (!dropletId) return;
    setApplyingNginx(true);
    try {
      const res = await api.applyNginxConfig({
        dropletId,
        siteName: project.slug,
        serverNames: nginxServerNames
          .split(/[,\s]+/)
          .map((s) => s.trim())
          .filter(Boolean),
        listenPort: 80,
        maxBodyMb: 50,
        routes: nginxRoutes,
        rawOverride: nginxRawOverride.trim() ? nginxRawOverride : null,
      });
      setNginxResult(res);
      pushToast({
        title: res.applied ? "Nginx validated (`nginx -t`) and reloaded" : "Nginx syntax error — rolled back",
        tone: res.applied ? "success" : "error",
      });
    } catch (err) {
      pushToast({ title: "Nginx apply failed", description: formatApiError(err), tone: "error" });
    } finally {
      setApplyingNginx(false);
    }
  };

  const handleSaveProjectSettings = async (e: React.FormEvent) => {
    e.preventDefault();
    setSavingSettings(true);
    try {
      const updated = await api.updateProjectSettings({
        projectId: project.id,
        composeFile: composeFile.trim() || "docker-compose.yml",
        envFileName: envFileName.trim() || ".env",
        proxyMode,
        buildTimeoutSecs: Number(buildTimeoutSecs) || 1200,
        exclusions: exclusionsText
          .split(",")
          .map((s) => s.trim())
          .filter(Boolean),
      });
      setProject(updated);
      pushToast({ title: "Project deployment settings saved", tone: "success" });
    } catch (err) {
      pushToast({ title: "Save failed", description: formatApiError(err), tone: "error" });
    } finally {
      setSavingSettings(false);
    }
  };

  const handleRunPreflight = async () => {
    if (!dropletId) return;
    setRunningPreflight(true);
    try {
      const res = await api.runDoPreflightCheck(dropletId, project.id);
      setPreflight(res);
      pushToast({
        title: res.readyForDigitalocean ? "DigitalOcean Pre-Flight Passed!" : "Pre-Flight found items to review",
        tone: res.readyForDigitalocean ? "success" : "warning",
      });
    } catch (err) {
      pushToast({ title: "Pre-flight check failed", description: formatApiError(err), tone: "error" });
    } finally {
      setRunningPreflight(false);
    }
  };

  const handleProvisionSwap = async () => {
    if (!dropletId) return;
    setRunningSwap(true);
    try {
      const msg = await api.provisionSwapfile(dropletId, 2);
      pushToast({ title: "Swapfile configured", description: msg, tone: "success" });
      await handleRunPreflight();
    } catch (err) {
      pushToast({ title: "Swapfile setup failed", description: formatApiError(err), tone: "error" });
    } finally {
      setRunningSwap(false);
    }
  };

  const handleRebootRecoveryTest = async () => {
    if (!dropletId) return;
    setRunningRebootTest(true);
    try {
      const res = await api.testRebootRecovery(dropletId);
      setPreflight(res);
      pushToast({
        title: res.readyForDigitalocean ? "Reboot recovery verified!" : "Reboot recovery found failures",
        tone: res.readyForDigitalocean ? "success" : "warning",
      });
    } catch (err) {
      pushToast({ title: "Reboot test failed", description: formatApiError(err), tone: "error" });
    } finally {
      setRunningRebootTest(false);
    }
  };

  const handleGenerateDoScript = async () => {
    try {
      const script = await api.generateDoExportScript(project.id);
      setDoExportScript(script);
    } catch (err) {
      pushToast({ title: "Export failed", description: formatApiError(err), tone: "error" });
    }
  };

  const activeDep = deployments.find((d) => d.id === activeDepId);
  const isDepActive =
    activeDep &&
    ["preparing", "transferring", "installing", "building", "configuring", "starting", "health_check"].includes(
      activeDep.status
    );

  return (
    <div className="mx-auto max-w-7xl space-y-5">
      {/* Header */}
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <button
            onClick={() => navigate("/projects")}
            className="mb-1 inline-flex items-center gap-1.5 text-xs text-ink-muted hover:text-ink"
          >
            <ArrowLeft className="h-3.5 w-3.5" />
            Projects
          </button>
          <div className="flex items-center gap-3">
            <h1 className="font-mono text-xl font-semibold text-ink">{project.name}</h1>
            <StatusDot
              status={project.status === "running" ? "ok" : project.status === "error" ? "error" : "idle"}
              label={project.status}
            />
          </div>
          <div className="mt-1 font-mono text-[11px] text-ink-muted">
            {project.sourceType.toUpperCase()} · {project.remoteBaseDir}
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <select
            value={dropletId}
            onChange={(e) => setDropletId(e.target.value)}
            className="h-8 rounded-md border border-border bg-surface px-2.5 font-mono text-xs"
          >
            {droplets.map((d) => (
              <option key={d.id} value={d.id}>
                {d.name} ({d.status})
              </option>
            ))}
          </select>
          <select
            value={environment}
            onChange={(e) =>
              setEnvironment(e.target.value as "development" | "staging" | "production")
            }
            className="h-8 rounded-md border border-border bg-surface px-2.5 text-xs"
          >
            <option value="production">Production</option>
            <option value="staging">Staging</option>
            <option value="development">Development</option>
          </select>
          {targetDroplet && (
            <Button
              variant="secondary"
              size="sm"
              onClick={() => void api.openExternalUrl(`http://localhost:${targetDroplet.httpPort}`)}
            >
              <ExternalLink className="h-3.5 w-3.5" />
              Open Local
            </Button>
          )}
          {isDepActive && activeDep && (
            <Button
              variant="danger"
              size="sm"
              onClick={() =>
                void api
                  .cancelProjectDeployment(activeDep.id)
                  .then(() => pushToast({ title: "Cancellation requested", tone: "warning" }))
              }
            >
              <XCircle className="h-3.5 w-3.5" />
              Cancel Deploy
            </Button>
          )}
          <Button variant="primary" size="sm" loading={deploying} onClick={() => void handleDeploy()}>
            <Rocket className="h-3.5 w-3.5" />
            Deploy / Redeploy
          </Button>
        </div>
      </div>

      {/* Live SSH File Transfer Progress Bar */}
      {transferProg && transferProg.stage !== "complete" && (
        <Card className="p-3.5 text-xs space-y-1.5">
          <div className="flex justify-between">
            <span className="font-medium text-ink">
              SSH Transfer ({transferProg.stage}): {transferProg.currentFile}
            </span>
            <span className="font-mono text-ink-secondary">
              {transferProg.transferredFiles}/{transferProg.totalFiles} files ·{" "}
              {formatBytes(transferProg.transferredBytes)} ({transferProg.percent.toFixed(0)}%)
            </span>
          </div>
          <div className="h-1.5 w-full overflow-hidden rounded-full bg-canvas">
            <div className="h-full bg-brand transition-all" style={{ width: `${transferProg.percent}%` }} />
          </div>
        </Card>
      )}

      {/* Tabs */}
      <div className="flex gap-1 overflow-x-auto border-b border-border">
        {(
          [
            { id: "overview", label: "Overview" },
            { id: "services", label: `Services (${project.services.length})` },
            { id: "deployments", label: "Deployments" },
            { id: "environment", label: "Environment" },
            { id: "nginx", label: "Nginx Proxy" },
            { id: "preflight", label: "DigitalOcean Pre-Flight" },
            { id: "logs", label: "Logs" },
            { id: "settings", label: "Settings" },
          ] as const
        ).map((t) => (
          <button
            key={t.id}
            onClick={() => setTab(t.id)}
            className={cn(
              "border-b-2 px-3.5 py-2 text-xs font-medium transition-colors",
              tab === t.id ? "border-brand text-ink" : "border-transparent text-ink-secondary hover:text-ink"
            )}
          >
            {t.label}
          </button>
        ))}
      </div>

      {tab === "overview" && (
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-3">
          <Card className="p-4 lg:col-span-2 space-y-3 text-xs">
            <h2 className="font-semibold uppercase tracking-wider text-ink">Architecture Summary</h2>
            <div className="divide-y divide-border">
              {project.services.map((s) => (
                <div key={s.id} className="flex items-center justify-between py-2.5">
                  <div>
                    <div className="font-mono font-semibold text-ink">{s.name}</div>
                    <div className="text-[11px] text-ink-muted">
                      {s.framework} · {s.deployMethod} · dir: {s.rootDir} · port: {s.port}
                    </div>
                  </div>
                  <span className="font-mono text-[11px] text-ink-secondary">{s.routePath || "/"}</span>
                </div>
              ))}
            </div>
          </Card>

          <Card className="p-4 space-y-2.5 text-xs">
            <h2 className="font-semibold uppercase tracking-wider text-ink">Next Steps</h2>
            <p className="text-ink-secondary">
              1. Configure secrets in the <strong>Environment</strong> tab.
            </p>
            <p className="text-ink-secondary">
              2. Click <strong>Deploy / Redeploy</strong> to transfer files over SSH, install dependencies, build, and start systemd/Docker services.
            </p>
            <p className="text-ink-secondary">
              3. Connect a real domain via <strong>Domains & Tunnel</strong> to expose your local VM securely over HTTPS.
            </p>
            <Button variant="outline" size="xs" className="w-full" onClick={() => navigate("/domains")}>
              Connect Domain & Cloudflare Tunnel
            </Button>
          </Card>
        </div>
      )}

      {tab === "services" && (
        <div className="space-y-4">
          <Card className="divide-y divide-border overflow-hidden">
            {project.services.map((s) => (
              <div key={s.id} className="flex flex-wrap items-center justify-between gap-3 p-4 text-xs">
                <div>
                  <div className="font-mono font-semibold text-ink">
                    {s.name} <span className="text-ink-muted">({s.framework})</span>
                  </div>
                  <div className="mt-0.5 font-mono text-[11px] text-ink-muted">
                    build: {s.buildCommand || "—"} · start: {s.startCommand || "—"} · port: {s.port}
                  </div>
                </div>
                {s.deployMethod === "native" && (
                  <div className="flex gap-1.5">
                    <Button variant="secondary" size="xs" onClick={() => void handleServiceControl(s.name, "start")}>
                      <Play className="h-3 w-3" />
                      Start
                    </Button>
                    <Button variant="secondary" size="xs" onClick={() => void handleServiceControl(s.name, "restart")}>
                      <RotateCw className="h-3 w-3" />
                      Restart
                    </Button>
                    <Button variant="secondary" size="xs" onClick={() => void handleServiceControl(s.name, "stop")}>
                      <Square className="h-3 w-3" />
                      Stop
                    </Button>
                    <Button variant="outline" size="xs" onClick={() => void handleServiceControl(s.name, "logs")}>
                      <Terminal className="h-3 w-3" />
                      journalctl
                    </Button>
                  </div>
                )}
              </div>
            ))}
          </Card>
          {serviceOutput && (
            <Card className="p-4">
              <div className="mb-2 text-xs font-semibold text-ink">Live Ubuntu Service Output</div>
              <pre className="max-h-72 overflow-auto rounded bg-[#0c0c11] p-3 font-mono text-[11px] text-[#e4e4ee] border border-border">
                {serviceOutput}
              </pre>
            </Card>
          )}
        </div>
      )}

      {tab === "deployments" && (
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
          <Card className="divide-y divide-border lg:col-span-5">
            {deployments.length === 0 ? (
              <div className="p-4 text-xs text-ink-muted">No deployments run yet.</div>
            ) : (
              deployments.map((dep) => (
                <div
                  key={dep.id}
                  onClick={() => setActiveDepId(dep.id)}
                  className={cn(
                    "cursor-pointer p-3.5 text-xs hover:bg-surface-elevated",
                    activeDepId === dep.id && "bg-surface-elevated"
                  )}
                >
                  <div className="flex items-center justify-between">
                    <StatusDot
                      status={dep.status === "running" ? "ok" : dep.status === "failed" ? "error" : "warn"}
                      label={`${dep.status} (${dep.stage})`}
                    />
                    <span className="font-mono text-[10px] text-ink-muted">
                      {new Date(dep.startedAt).toLocaleTimeString()}
                    </span>
                  </div>
                  {dep.diagnosis && (
                    <div className="mt-2 rounded border border-border-strong bg-canvas p-2 text-[11px] text-ink-secondary">
                      <strong className="text-ink">Diagnosis:</strong> {dep.diagnosis}
                    </div>
                  )}
                </div>
              ))
            )}
          </Card>

          <Card className="p-4 lg:col-span-7">
            <div className="mb-2 text-xs font-semibold uppercase tracking-wider text-ink">
              Live Pipeline Stream
            </div>
            <div className="h-80 overflow-y-auto rounded bg-[#0c0c11] p-3 font-mono text-[11px] text-[#e4e4ee] border border-border space-y-1">
              {liveLogs.length === 0 ? (
                <div className="text-zinc-500">Click Deploy / Redeploy to stream transfer, install, build, Nginx, and health check logs.</div>
              ) : (
                liveLogs.map((l, i) => (
                  <div key={i} className={l.isError ? "text-red-400" : "text-zinc-200"}>
                    <span className="text-zinc-500">[{new Date(l.timestamp).toLocaleTimeString()}]</span>{" "}
                    <span className="text-zinc-400">[{l.stage}]</span> {l.line}
                  </div>
                ))
              )}
            </div>
          </Card>
        </div>
      )}

      {tab === "environment" && (
        <Card className="p-5 space-y-4 text-xs">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div>
              <h2 className="font-semibold uppercase tracking-wider text-ink">
                Environment Variables ({environment})
              </h2>
              <p className="mt-0.5 text-ink-secondary">
                Secrets are masked by default, never printed in logs, and written to Ubuntu with <code className="font-mono">chmod 600</code>.
              </p>
            </div>
            <div className="flex gap-2">
              <Button variant="outline" size="xs" onClick={() => void handleExportEnvTemplate()}>
                <Copy className="h-3 w-3" />
                Copy .env.example
              </Button>
              <Button
                variant="secondary"
                size="xs"
                onClick={() =>
                  setEnvVars((p) => [
                    ...p,
                    {
                      id: "",
                      projectId: project.id,
                      serviceName: null,
                      environment,
                      key: "",
                      value: "",
                      description: "",
                      required: true,
                      isSecret: true,
                    },
                  ])
                }
              >
                <Plus className="h-3 w-3" />
                Add Variable
              </Button>
              <Button variant="primary" size="xs" onClick={() => void handleSaveEnv()}>
                <Save className="h-3 w-3" />
                Save
              </Button>
            </div>
          </div>

          <div className="space-y-2">
            {envVars.map((v, idx) => {
              const revealed = Boolean(revealedKeys[v.key || String(idx)]);
              return (
                <div key={idx} className="grid grid-cols-12 items-center gap-2">
                  <input
                    value={v.key}
                    onChange={(e) =>
                      setEnvVars((p) => p.map((x, i) => (i === idx ? { ...x, key: e.target.value } : x)))
                    }
                    placeholder="DATABASE_URL"
                    className="col-span-4 rounded border border-border bg-canvas px-2.5 py-1.5 font-mono text-xs"
                  />
                  <input
                    type={v.isSecret && !revealed ? "password" : "text"}
                    value={
                      v.value.startsWith("__CLOUDLAB_MASKED__:")
                        ? v.value.replace("__CLOUDLAB_MASKED__:", "")
                        : v.value
                    }
                    onChange={(e) =>
                      setEnvVars((p) => p.map((x, i) => (i === idx ? { ...x, value: e.target.value } : x)))
                    }
                    placeholder="value"
                    className="col-span-6 rounded border border-border bg-canvas px-2.5 py-1.5 font-mono text-xs"
                  />
                  <button
                    type="button"
                    onClick={async () => {
                      const rowKey = v.key || String(idx);
                      if (!revealed && v.id && v.value.startsWith("__CLOUDLAB_MASKED__:")) {
                        try {
                          const plain = await api.revealProjectEnvVar(v.id);
                          setEnvVars((p) => p.map((x, i) => (i === idx ? { ...x, value: plain } : x)));
                          setRevealedKeys((r) => ({ ...r, [rowKey]: true }));
                        } catch (err) {
                          pushToast({ title: "Failed to reveal secret", description: formatApiError(err), tone: "error" });
                        }
                      } else {
                        setRevealedKeys((r) => ({ ...r, [rowKey]: !revealed }));
                      }
                    }}
                    className="col-span-1 flex justify-center text-ink-muted hover:text-ink"
                    title="Deliberately decrypt & reveal secret value"
                  >
                    {revealed ? <EyeOff className="h-3.5 w-3.5" /> : <Eye className="h-3.5 w-3.5" />}
                  </button>
                  <button
                    type="button"
                    onClick={() => setEnvVars((p) => p.filter((_, i) => i !== idx))}
                    className="col-span-1 flex justify-center text-ink-muted hover:text-red-500"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                  </button>
                </div>
              );
            })}
          </div>

          <div className="border-t border-border pt-4 space-y-2">
            <label className="block font-medium text-ink-secondary">Bulk Import from .env</label>
            <textarea
              rows={3}
              value={envImportText}
              onChange={(e) => setEnvImportText(e.target.value)}
              placeholder={"DATABASE_URL=postgresql://...\nSECRET_KEY=...\nGEMINI_API_KEY=..."}
              className="w-full rounded border border-border bg-canvas p-2.5 font-mono text-xs"
            />
            <Button variant="secondary" size="xs" onClick={handleImportEnvBlock} disabled={!envImportText.trim()}>
              Parse & Append .env Lines
            </Button>
          </div>
        </Card>
      )}

      {tab === "nginx" && (
        <Card className="p-5 space-y-4 text-xs">
          <div className="flex items-center justify-between">
            <div>
              <h2 className="font-semibold uppercase tracking-wider text-ink">
                Nginx Reverse Proxy Editor (Validated via nginx -t)
              </h2>
              <p className="mt-0.5 text-ink-secondary">
                Invalid configurations are automatically rolled back before reloading Nginx.
              </p>
            </div>
            <Button variant="primary" size="sm" loading={applyingNginx} onClick={() => void handleApplyNginx()}>
              Validate (`nginx -t`) & Reload
            </Button>
          </div>

          <div>
            <label className="block text-ink-secondary">Server Names (domains separated by spaces)</label>
            <input
              value={nginxServerNames}
              onChange={(e) => setNginxServerNames(e.target.value)}
              placeholder="_ or example.com www.example.com"
              className="mt-1 w-full rounded border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
            />
          </div>

          <div className="space-y-2">
            <div className="flex items-center justify-between">
              <span className="font-medium text-ink">Routing Rules</span>
              <Button
                variant="outline"
                size="xs"
                onClick={() =>
                  setNginxRoutes((r) => [
                    ...r,
                    { path: "/api", targetType: "proxy", targetValue: "http://127.0.0.1:8000", websocket: true },
                  ])
                }
              >
                <Plus className="h-3 w-3" />
                Add Route
              </Button>
            </div>
            {nginxRoutes.map((rt, idx) => (
              <div key={idx} className="grid grid-cols-12 items-center gap-2">
                <input
                  value={rt.path}
                  onChange={(e) =>
                    setNginxRoutes((p) => p.map((x, i) => (i === idx ? { ...x, path: e.target.value } : x)))
                  }
                  className="col-span-2 rounded border border-border bg-canvas px-2 py-1 font-mono text-xs"
                  placeholder="/api"
                />
                <select
                  value={rt.targetType}
                  onChange={(e) =>
                    setNginxRoutes((p) => p.map((x, i) => (i === idx ? { ...x, targetType: e.target.value } : x)))
                  }
                  className="col-span-2 rounded border border-border bg-canvas px-2 py-1 text-xs"
                >
                  <option value="static">Static Root</option>
                  <option value="proxy">Reverse Proxy</option>
                </select>
                <input
                  value={rt.targetValue}
                  onChange={(e) =>
                    setNginxRoutes((p) => p.map((x, i) => (i === idx ? { ...x, targetValue: e.target.value } : x)))
                  }
                  className="col-span-6 rounded border border-border bg-canvas px-2 py-1 font-mono text-xs"
                />
                <label className="col-span-1 flex items-center gap-1 text-[10px] text-ink-muted">
                  <input
                    type="checkbox"
                    checked={rt.websocket}
                    onChange={(e) =>
                      setNginxRoutes((p) => p.map((x, i) => (i === idx ? { ...x, websocket: e.target.checked } : x)))
                    }
                  />
                  WS
                </label>
                <button
                  type="button"
                  onClick={() => setNginxRoutes((p) => p.filter((_, i) => i !== idx))}
                  className="col-span-1 flex justify-center text-ink-muted hover:text-red-500"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                </button>
              </div>
            ))}
          </div>

          <div>
            <label className="block text-ink-secondary">Optional Raw Nginx Config Override</label>
            <textarea
              rows={5}
              value={nginxRawOverride}
              onChange={(e) => setNginxRawOverride(e.target.value)}
              placeholder="Leave blank to auto-generate from the routes above..."
              className="mt-1 w-full rounded border border-border bg-canvas p-2.5 font-mono text-[11px]"
            />
          </div>

          {nginxResult && (
            <div className="rounded border border-border-strong bg-canvas p-3 space-y-2">
              <div className="flex items-center gap-2 font-semibold">
                {nginxResult.applied ? (
                  <CheckCircle2 className="h-4 w-4 text-status-ok" />
                ) : (
                  <XCircle className="h-4 w-4 text-red-500" />
                )}
                <span>
                  {nginxResult.applied
                    ? "Nginx syntax valid & reloaded"
                    : nginxResult.rolledBack
                    ? "Syntax invalid — rolled back automatically"
                    : "Validation failed"}
                </span>
              </div>
              <pre className="max-h-40 overflow-auto rounded bg-[#0c0c11] p-2 font-mono text-[11px] text-[#e4e4ee] border border-border">
                {nginxResult.testOutput}
              </pre>
            </div>
          )}
        </Card>
      )}

      {tab === "preflight" && (
        <div className="space-y-4 text-xs">
          <Card className="p-5 space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div>
                <h2 className="text-sm font-semibold text-ink">
                  DigitalOcean Droplet Readiness & Parity Suite
                </h2>
                <p className="mt-0.5 text-ink-secondary">
                  Verify swapfile headroom, boot recovery after full VM reboot, UFW & database isolation, and export a ready-to-run script for a real DigitalOcean Droplet.
                </p>
              </div>
              <div className="flex flex-wrap gap-2">
                <Button variant="primary" size="sm" loading={runningPreflight} onClick={() => void handleRunPreflight()}>
                  <ShieldCheck className="h-3.5 w-3.5" />
                  Run Pre-Flight Check
                </Button>
                <Button variant="secondary" size="sm" loading={runningSwap} onClick={() => void handleProvisionSwap()}>
                  Provision 2 GB Swapfile
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  loading={runningHarden}
                  onClick={() => {
                    if (!dropletId) return;
                    setRunningHarden(true);
                    void api
                      .applyVmSecurityHardening(dropletId)
                      .then((msg) => {
                        pushToast({ title: "VM Security Hardening Applied", description: msg, tone: "success" });
                        return handleRunPreflight();
                      })
                      .catch((e) =>
                        pushToast({ title: "Hardening failed", description: formatApiError(e), tone: "error" })
                      )
                      .finally(() => setRunningHarden(false));
                  }}
                >
                  <ShieldCheck className="h-3.5 w-3.5" />
                  Apply Host/LAN Isolation
                </Button>
                <Button
                  variant="outline"
                  size="sm"
                  loading={runningDoctor}
                  onClick={() => {
                    if (!project) return;
                    setRunningDoctor(true);
                    void api
                      .runPrebuildDoctor(project.id)
                      .then((rep) => {
                        setDoctorReport(rep);
                        pushToast({ title: "Pre-Build Doctor finished", tone: "info" });
                      })
                      .catch((e) =>
                        pushToast({ title: "Pre-Build Doctor failed", description: formatApiError(e), tone: "error" })
                      )
                      .finally(() => setRunningDoctor(false));
                  }}
                >
                  Pre-Build Doctor
                </Button>
                <Button variant="outline" size="sm" loading={runningRebootTest} onClick={() => void handleRebootRecoveryTest()}>
                  <RotateCw className="h-3.5 w-3.5" />
                  Test Full Reboot Recovery
                </Button>
                <Button variant="secondary" size="sm" onClick={() => void handleGenerateDoScript()}>
                  Export DigitalOcean Script
                </Button>
              </div>
            </div>

            {doctorReport && (
              <div className="rounded-md border border-border-strong bg-canvas p-3 space-y-1.5 font-mono text-[11px]">
                <div className="font-sans text-xs font-semibold text-ink">Pre-Build Doctor Report</div>
                <pre className="max-h-48 overflow-auto text-ink-secondary">
                  {JSON.stringify(doctorReport, null, 2)}
                </pre>
              </div>
            )}

            {preflight && (
              <div className="divide-y divide-border rounded-md border border-border bg-canvas">
                {preflight.checks.map((c) => (
                  <div key={c.id} className="flex items-start gap-2.5 p-3">
                    {c.status === "pass" ? (
                      <CheckCircle2 className="mt-0.5 h-4 w-4 shrink-0 text-status-ok" />
                    ) : c.status === "warn" ? (
                      <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-status-warn" />
                    ) : (
                      <XCircle className="mt-0.5 h-4 w-4 shrink-0 text-red-500" />
                    )}
                    <div>
                      <div className="font-medium text-ink">{c.label}</div>
                      <div className="font-mono text-[11px] text-ink-secondary">{c.detail}</div>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </Card>

          {doExportScript && (
            <Card className="p-4 space-y-2">
              <div className="flex items-center justify-between">
                <span className="font-semibold text-ink">deploy-digitalocean.sh (Secret-Free Production Bootstrap)</span>
                <Button
                  variant="outline"
                  size="xs"
                  onClick={() => {
                    void navigator.clipboard.writeText(doExportScript);
                    pushToast({ title: "Copied DigitalOcean deploy script", tone: "info" });
                  }}
                >
                  <Copy className="h-3 w-3" />
                  Copy Script
                </Button>
              </div>
              <pre className="max-h-72 overflow-auto rounded bg-[#0c0c11] p-3 font-mono text-[11px] text-[#e4e4ee] border border-border">
                {doExportScript}
              </pre>
            </Card>
          )}
        </div>
      )}

      {tab === "settings" && (
        <Card className="p-5">
          <form onSubmit={handleSaveProjectSettings} className="space-y-4 text-xs">
            <h2 className="text-sm font-semibold text-ink">Deployment & Compose Settings</h2>
            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label className="block text-ink-secondary">Docker Compose File</label>
                <input
                  value={composeFile}
                  onChange={(e) => setComposeFile(e.target.value)}
                  placeholder="docker-compose.prod.yml"
                  className="mt-1 w-full rounded border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                />
              </div>
              <div>
                <label className="block text-ink-secondary">Environment File Name (in Ubuntu)</label>
                <input
                  value={envFileName}
                  onChange={(e) => setEnvFileName(e.target.value)}
                  placeholder=".env.production"
                  className="mt-1 w-full rounded border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                />
              </div>
              <div>
                <label className="block text-ink-secondary">Reverse Proxy Mode</label>
                <select
                  value={proxyMode}
                  onChange={(e) => setProxyMode(e.target.value)}
                  className="mt-1 w-full rounded border border-border bg-canvas px-3 py-1.5 text-xs"
                >
                  <option value="cloudlab_nginx">CloudLab Managed Nginx (Port 80)</option>
                  <option value="app_managed">App-Managed Proxy (Caddy / Compose owns Port 80 & 443)</option>
                </select>
              </div>
              <div>
                <label className="block text-ink-secondary">Build Timeout (seconds)</label>
                <input
                  type="number"
                  min={120}
                  max={3600}
                  value={buildTimeoutSecs}
                  onChange={(e) => setBuildTimeoutSecs(Number(e.target.value))}
                  className="mt-1 w-full rounded border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                />
              </div>
            </div>
            <div>
              <label className="block text-ink-secondary">Transfer Exclusions (auto-merged with .dockerignore & .gitignore)</label>
              <textarea
                rows={2}
                value={exclusionsText}
                onChange={(e) => setExclusionsText(e.target.value)}
                className="mt-1 w-full rounded border border-border bg-canvas p-2.5 font-mono text-[11px]"
              />
            </div>
            <div className="flex justify-end">
              <Button variant="primary" size="sm" type="submit" loading={savingSettings}>
                <Save className="h-3.5 w-3.5" />
                Save Deployment Settings
              </Button>
            </div>
          </form>
        </Card>
      )}

      {tab === "logs" && (
        <Card className="p-4 space-y-3">
          <div className="flex items-center justify-between">
            <span className="text-xs font-semibold uppercase tracking-wider text-ink">
              Centralized Deployment Logs
            </span>
            <Button
              variant="outline"
              size="xs"
              onClick={() => {
                const text = liveLogs.map((l) => `[${l.timestamp}] [${l.stage}] ${l.line}`).join("\n");
                void navigator.clipboard.writeText(text);
                pushToast({ title: "Copied logs to clipboard", tone: "info" });
              }}
            >
              <Copy className="h-3 w-3" />
              Copy Logs
            </Button>
          </div>
          <div className="h-96 overflow-y-auto rounded bg-[#0c0c11] p-3 font-mono text-[11px] text-[#e4e4ee] border border-border space-y-1">
            {liveLogs.length === 0 ? (
              <div className="text-zinc-500">No log lines buffered for the selected deployment.</div>
            ) : (
              liveLogs.map((l, i) => (
                <div key={i} className={l.isError ? "text-red-400" : "text-zinc-200"}>
                  [{l.stage}] {l.line}
                </div>
              ))
            )}
          </div>
        </Card>
      )}
    </div>
  );
}
