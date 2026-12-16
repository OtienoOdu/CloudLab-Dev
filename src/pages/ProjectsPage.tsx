import React from "react";
import { useNavigate } from "react-router-dom";
import {
  FileArchive,
  FolderGit2,
  FolderOpen,
  GitBranch,
  Layers,
  Plus,
  Rocket,
  Server,
  Trash2,
} from "lucide-react";
import {
  Button,
  Card,
  EmptyState,
  StatusDot,
  cn,
  formatBytes,
} from "@/components/ui/primitives";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import { api, formatApiError, isTauriRuntime } from "@/lib/tauri";
import type { DetectedService, ImportPreviewResult, ProjectRecord } from "@/types/cloudlab";

const DEFAULT_EXCLUSIONS = [
  "node_modules",
  ".git",
  "dist",
  "dist-desktop",
  "build",
  ".next",
  ".venv",
  "venv",
  "__pycache__",
  ".cache",
  "target",
  "temp_builds",
  "desktop-artifacts",
  "desktop-package-*",
  ".tmp-*",
  "*.log",
  "*.zip",
];

const TEMPLATES: { id: string; name: string; desc: string; services: DetectedService[] }[] = [
  {
    id: "fullstack-web-api",
    name: "React/Vite + FastAPI + PostgreSQL (Full-Stack)",
    desc: "Static React/Vite frontend via Nginx + Python FastAPI backend + PostgreSQL + Redis.",
    services: [
      {
        name: "frontend",
        serviceType: "frontend",
        framework: "React / Vite",
        runtime: "node",
        rootDir: "frontend",
        installCommand: "npm install",
        buildCommand: "npm run build",
        startCommand: "",
        outputDir: "dist",
        port: 80,
        healthPath: "/",
        deployMethod: "static",
      },
      {
        name: "backend",
        serviceType: "backend",
        framework: "Python / FastAPI",
        runtime: "python",
        rootDir: "backend",
        installCommand: "pip install -r requirements.txt",
        buildCommand: "",
        startCommand: "uvicorn main:app --host 0.0.0.0 --port 8000",
        outputDir: "",
        port: 8000,
        healthPath: "/health",
        deployMethod: "native",
      },
      {
        name: "postgres",
        serviceType: "database",
        framework: "PostgreSQL",
        runtime: "postgres",
        rootDir: ".",
        installCommand: "",
        buildCommand: "",
        startCommand: "",
        outputDir: "",
        port: 5432,
        healthPath: "",
        deployMethod: "service",
      },
      {
        name: "redis",
        serviceType: "cache",
        framework: "Redis",
        runtime: "redis",
        rootDir: ".",
        installCommand: "",
        buildCommand: "",
        startCommand: "",
        outputDir: "",
        port: 6379,
        healthPath: "",
        deployMethod: "service",
      },
    ],
  },
  {
    id: "nextjs",
    name: "Next.js Production App",
    desc: "SSR/App Router Next.js build managed by systemd behind Nginx reverse proxy.",
    services: [
      {
        name: "web",
        serviceType: "frontend",
        framework: "Next.js",
        runtime: "node",
        rootDir: ".",
        installCommand: "npm install",
        buildCommand: "npm run build",
        startCommand: "npm run start",
        outputDir: ".next",
        port: 3000,
        healthPath: "/",
        deployMethod: "native",
      },
    ],
  },
  {
    id: "react-express",
    name: "React + Express API",
    desc: "React static frontend hosted on Nginx + Node.js Express API on port 4000.",
    services: [
      {
        name: "frontend",
        serviceType: "frontend",
        framework: "React / Vite",
        runtime: "node",
        rootDir: "client",
        installCommand: "npm install",
        buildCommand: "npm run build",
        startCommand: "",
        outputDir: "dist",
        port: 80,
        healthPath: "/",
        deployMethod: "static",
      },
      {
        name: "api",
        serviceType: "backend",
        framework: "Express / Node.js",
        runtime: "node",
        rootDir: "server",
        installCommand: "npm install",
        buildCommand: "",
        startCommand: "npm start",
        outputDir: "",
        port: 4000,
        healthPath: "/health",
        deployMethod: "native",
      },
    ],
  },
  {
    id: "django",
    name: "Django + PostgreSQL",
    desc: "Python virtual environment, Gunicorn systemd service, PostgreSQL, and Nginx.",
    services: [
      {
        name: "django",
        serviceType: "backend",
        framework: "Python / Django",
        runtime: "python",
        rootDir: ".",
        installCommand: "pip install -r requirements.txt",
        buildCommand: "python manage.py collectstatic --noinput",
        startCommand: "gunicorn config.wsgi:application --bind 0.0.0.0:8000",
        outputDir: "",
        port: 8000,
        healthPath: "/",
        deployMethod: "native",
      },
      {
        name: "postgres",
        serviceType: "database",
        framework: "PostgreSQL",
        runtime: "postgres",
        rootDir: ".",
        installCommand: "",
        buildCommand: "",
        startCommand: "",
        outputDir: "",
        port: 5432,
        healthPath: "",
        deployMethod: "service",
      },
    ],
  },
  {
    id: "docker-compose",
    name: "Docker Compose Full Stack",
    desc: "Builds and runs multi-container docker-compose.yml stack inside Ubuntu.",
    services: [
      {
        name: "compose-stack",
        serviceType: "docker",
        framework: "Docker Compose",
        runtime: "docker",
        rootDir: ".",
        installCommand: "",
        buildCommand: "docker compose build",
        startCommand: "docker compose up -d",
        outputDir: "",
        port: 8080,
        healthPath: "/",
        deployMethod: "docker",
      },
    ],
  },
];

export function ProjectsPage() {
  const navigate = useNavigate();
  const { droplets, pushToast, aiMutationTick } = useCloudLabStore();
  const [projects, setProjects] = React.useState<ProjectRecord[]>([]);
  const [showImport, setShowImport] = React.useState(false);

  // Import Wizard State
  const [sourceType, setSourceType] = React.useState<"zip" | "folder" | "git">("zip");
  const [sourcePath, setSourcePath] = React.useState("");
  const [gitUrl, setGitUrl] = React.useState("");
  const [gitBranch, setGitBranch] = React.useState("main");
  const [gitToken, setGitToken] = React.useState("");
  const [exclusionsText, setExclusionsText] = React.useState(DEFAULT_EXCLUSIONS.join(", "));
  const [preview, setPreview] = React.useState<ImportPreviewResult | null>(null);
  const [projectName, setProjectName] = React.useState("");
  const [description, setDescription] = React.useState("");
  const [targetDropletId, setTargetDropletId] = React.useState("");
  const [composeFile, setComposeFile] = React.useState("docker-compose.yml");
  const [envFileName, setEnvFileName] = React.useState(".env");
  const [proxyMode, setProxyMode] = React.useState<"cloudlab_nginx" | "app_managed">("cloudlab_nginx");
  const [services, setServices] = React.useState<DetectedService[]>([]);
  const [scanning, setScanning] = React.useState(false);
  const [creating, setCreating] = React.useState(false);

  const loadProjects = React.useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      setProjects(await api.listProjects());
    } catch {
      // ignore
    }
  }, []);

  React.useEffect(() => {
    void loadProjects();
  }, [loadProjects, aiMutationTick.projects]);

  React.useEffect(() => {
    if (!targetDropletId && droplets.length > 0) {
      setTargetDropletId(droplets[0].id);
    }
  }, [droplets, targetDropletId]);

  const parsedExclusions = () =>
    exclusionsText
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);

  const handleBrowseZip = async () => {
    const picked = await api.pickZipFile();
    if (!picked) return;
    setSourcePath(picked);
    await scanSource("zip", picked);
  };

  const handleBrowseFolder = async () => {
    const picked = await api.pickProjectFolder();
    if (!picked) return;
    setSourcePath(picked);
    await scanSource("folder", picked);
  };

  const scanSource = async (kind: "zip" | "folder", path: string) => {
    setScanning(true);
    try {
      const res =
        kind === "zip"
          ? await api.previewZipProject(path, parsedExclusions(), 500)
          : await api.previewFolderProject(path, parsedExclusions());
      setPreview(res);
      setProjectName(res.suggestedName);
      setServices(res.detectedServices);
      const lowerFiles = res.detectedFiles.map((f) => f.toLowerCase());
      if (lowerFiles.some((f) => f.endsWith("docker-compose.prod.yml"))) {
        setComposeFile("docker-compose.prod.yml");
        setEnvFileName(".env.production");
      }
      if (lowerFiles.some((f) => f.endsWith("caddyfile"))) {
        setProxyMode("app_managed");
      }
      pushToast({
        title: `Scanned ${res.totalFiles} files`,
        description: `Detected ${res.detectedServices.length} service(s).`,
        tone: "success",
      });
    } catch (err) {
      pushToast({ title: "Scan failed", description: formatApiError(err), tone: "error" });
    } finally {
      setScanning(false);
    }
  };

  const applyTemplate = (tplId: string) => {
    const tpl = TEMPLATES.find((t) => t.id === tplId);
    if (!tpl) return;
    setServices(tpl.services.map((s) => ({ ...s })));
    if (!projectName.trim()) {
      setProjectName(tpl.id === "fullstack-web-api" ? "my-app" : tpl.id);
    }
  };

  const handleCreateProject = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!projectName.trim()) return;
    setCreating(true);
    try {
      const created = await api.createProject({
        name: projectName.trim(),
        description: description.trim(),
        sourceType,
        sourcePath: sourceType === "git" ? gitUrl.trim() : sourcePath.trim(),
        gitUrl: sourceType === "git" ? gitUrl.trim() : null,
        gitBranch: sourceType === "git" ? gitBranch.trim() || "main" : null,
        gitToken: sourceType === "git" && gitToken.trim() ? gitToken.trim() : null,
        targetDropletId: targetDropletId || null,
        remoteBaseDir: null,
        exclusions: parsedExclusions(),
        composeFile: composeFile.trim() || "docker-compose.yml",
        envFileName: envFileName.trim() || ".env",
        proxyMode,
        buildTimeoutSecs: 1200,
        services,
      });
      pushToast({ title: `Project '${created.name}' ready`, tone: "success" });
      setShowImport(false);
      await loadProjects();
      navigate(`/projects/${created.id}`);
    } catch (err) {
      pushToast({ title: "Failed to save project", description: formatApiError(err), tone: "error" });
    } finally {
      setCreating(false);
    }
  };

  return (
    <div className="mx-auto max-w-7xl space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-ink">Projects & Full-Stack Import</h1>
          <p className="mt-1 text-xs text-ink-secondary">
            Import ZIP archives, Windows project folders, or Git repositories, auto-detect services, and transfer securely to Ubuntu without running code on Windows.
          </p>
        </div>
        <div className="flex gap-2">
          <Button variant="primary" size="sm" onClick={() => setShowImport((v) => !v)}>
            <Plus className="h-3.5 w-3.5" />
            {showImport ? "Close Import Wizard" : "Import Project"}
          </Button>
        </div>
      </div>

      {/* Import & Architecture Wizard */}
      {showImport && (
        <Card className="p-5 space-y-5">
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border pb-3">
            <h2 className="text-sm font-semibold text-ink">Import & Detect Project Architecture</h2>
            <div className="flex gap-1.5">
              {(
                [
                  { id: "zip", label: "Upload ZIP", icon: FileArchive },
                  { id: "folder", label: "Upload Folder", icon: FolderOpen },
                  { id: "git", label: "Git Repository", icon: GitBranch },
                ] as const
              ).map((m) => (
                <button
                  key={m.id}
                  type="button"
                  onClick={() => {
                    setSourceType(m.id);
                    setPreview(null);
                  }}
                  className={cn(
                    "inline-flex items-center gap-1.5 rounded-md border px-3 py-1.5 text-xs font-medium",
                    sourceType === m.id
                      ? "border-border-strong bg-surface-subtle text-ink"
                      : "border-border text-ink-secondary hover:text-ink"
                  )}
                >
                  <m.icon className="h-3.5 w-3.5" />
                  {m.label}
                </button>
              ))}
            </div>
          </div>

          <form onSubmit={handleCreateProject} className="space-y-5 text-xs">
            {/* Source Picker */}
            {sourceType === "zip" && (
              <div className="space-y-2">
                <label className="block text-ink-secondary">Project ZIP Archive (ZIP-slip protected)</label>
                <div className="flex gap-2">
                  <input
                    value={sourcePath}
                    onChange={(e) => setSourcePath(e.target.value)}
                    placeholder="C:\Projects\my-app.zip"
                    className="flex-1 rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                  />
                  <Button type="button" variant="secondary" size="sm" onClick={handleBrowseZip}>
                    Browse ZIP
                  </Button>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    loading={scanning}
                    disabled={!sourcePath.trim()}
                    onClick={() => void scanSource("zip", sourcePath.trim())}
                  >
                    Scan Archive
                  </Button>
                </div>
              </div>
            )}

            {sourceType === "folder" && (
              <div className="space-y-2">
                <label className="block text-ink-secondary">Windows Project Folder (recursive scan)</label>
                <div className="flex gap-2">
                  <input
                    value={sourcePath}
                    onChange={(e) => setSourcePath(e.target.value)}
                    placeholder="C:\Projects\my-app"
                    className="flex-1 rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                  />
                  <Button type="button" variant="secondary" size="sm" onClick={handleBrowseFolder}>
                    Browse Folder
                  </Button>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    loading={scanning}
                    disabled={!sourcePath.trim()}
                    onClick={() => void scanSource("folder", sourcePath.trim())}
                  >
                    Scan Folder
                  </Button>
                </div>
              </div>
            )}

            {sourceType === "git" && (
              <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
                <div className="sm:col-span-2">
                  <label className="block text-ink-secondary">Repository URL (GitHub / GitLab / Bitbucket)</label>
                  <input
                    value={gitUrl}
                    onChange={(e) => setGitUrl(e.target.value)}
                    placeholder="https://github.com/org/my-app.git"
                    className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                  />
                </div>
                <div>
                  <label className="block text-ink-secondary">Branch</label>
                  <input
                    value={gitBranch}
                    onChange={(e) => setGitBranch(e.target.value)}
                    className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                  />
                </div>
                <div className="sm:col-span-3">
                  <label className="block text-ink-secondary">
                    Personal Access Token (optional for private repos — stored securely, never logged)
                  </label>
                  <input
                    type="password"
                    value={gitToken}
                    onChange={(e) => setGitToken(e.target.value)}
                    placeholder="ghp_... (optional)"
                    className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                  />
                </div>
              </div>
            )}

            {sourceType !== "git" && (
              <div>
                <label className="block text-ink-secondary">Excluded Directories / Files</label>
                <input
                  value={exclusionsText}
                  onChange={(e) => setExclusionsText(e.target.value)}
                  className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-[11px]"
                />
              </div>
            )}

            {/* Scan Preview Summary */}
            {preview && (
              <div className="rounded-md border border-border bg-canvas p-3.5 space-y-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="font-semibold text-ink">
                    Archive / Folder Preview: {preview.totalFiles} files ({formatBytes(preview.totalBytes)})
                  </span>
                  <span className="font-mono text-[11px] text-ink-muted">
                    {preview.detectedFiles.slice(0, 6).join(" · ")}
                  </span>
                </div>
                {preview.detectedEnvKeys.length > 0 && (
                  <div className="font-mono text-[11px] text-ink-secondary">
                    Detected .env keys: {preview.detectedEnvKeys.join(", ")}
                  </div>
                )}
              </div>
            )}

            {/* Project Metadata & Target Droplet */}
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
              <div>
                <label className="block text-ink-secondary">Project Name</label>
                <input
                  value={projectName}
                  onChange={(e) => setProjectName(e.target.value)}
                  required
                  placeholder="my-app"
                  className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                />
              </div>
              <div>
                <label className="block text-ink-secondary">Target Ubuntu Droplet</label>
                <select
                  value={targetDropletId}
                  onChange={(e) => setTargetDropletId(e.target.value)}
                  className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                >
                  <option value="">Assign later</option>
                  {droplets.map((d) => (
                    <option key={d.id} value={d.id}>
                      {d.name} ({d.status} · {d.vcpus}c/{(d.ramMb / 1024).toFixed(0)}G)
                    </option>
                  ))}
                </select>
              </div>
              <div>
                <label className="block text-ink-secondary">Description</label>
                <input
                  value={description}
                  onChange={(e) => setDescription(e.target.value)}
                  placeholder="Full-stack web application"
                  className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 text-xs"
                />
              </div>
            </div>

            {/* Deployment Templates */}
            <div className="space-y-2">
              <div className="flex items-center justify-between">
                <span className="font-semibold text-ink">
                  Application Services ({services.length}) — Load Template or Edit Manually
                </span>
                <Button
                  type="button"
                  variant="outline"
                  size="xs"
                  onClick={() =>
                    setServices((s) => [
                      ...s,
                      {
                        name: `service-${s.length + 1}`,
                        serviceType: "backend",
                        framework: "Node.js",
                        runtime: "node",
                        rootDir: ".",
                        installCommand: "npm install",
                        buildCommand: "",
                        startCommand: "npm start",
                        outputDir: "",
                        port: 3000 + s.length,
                        healthPath: "/",
                        deployMethod: "native",
                      },
                    ])
                  }
                >
                  <Plus className="h-3 w-3" />
                  Add Service
                </Button>
              </div>

              <div className="flex flex-wrap gap-1.5">
                {TEMPLATES.map((tpl) => (
                  <button
                    key={tpl.id}
                    type="button"
                    onClick={() => applyTemplate(tpl.id)}
                    className="rounded border border-border bg-surface-elevated px-2.5 py-1 text-[11px] text-ink-secondary hover:border-border-strong hover:text-ink"
                  >
                    {tpl.name}
                  </button>
                ))}
              </div>

              {services.map((svc, idx) => (
                <div
                  key={idx}
                  className="grid grid-cols-12 items-center gap-2 rounded-md border border-border bg-canvas p-2.5"
                >
                  <input
                    value={svc.name}
                    onChange={(e) =>
                      setServices((p) => p.map((x, i) => (i === idx ? { ...x, name: e.target.value } : x)))
                    }
                    className="col-span-2 rounded border border-border bg-surface px-2 py-1 font-mono text-xs"
                    placeholder="name"
                  />
                  <select
                    value={svc.runtime}
                    onChange={(e) =>
                      setServices((p) => p.map((x, i) => (i === idx ? { ...x, runtime: e.target.value } : x)))
                    }
                    className="col-span-2 rounded border border-border bg-surface px-2 py-1 font-mono text-xs"
                  >
                    <option value="node">Node.js</option>
                    <option value="python">Python</option>
                    <option value="php">PHP</option>
                    <option value="docker">Docker</option>
                    <option value="static">Static</option>
                    <option value="postgres">PostgreSQL</option>
                    <option value="redis">Redis</option>
                  </select>
                  <input
                    value={svc.rootDir}
                    onChange={(e) =>
                      setServices((p) => p.map((x, i) => (i === idx ? { ...x, rootDir: e.target.value } : x)))
                    }
                    className="col-span-2 rounded border border-border bg-surface px-2 py-1 font-mono text-xs"
                    placeholder="root dir (.)"
                  />
                  <input
                    value={svc.buildCommand}
                    onChange={(e) =>
                      setServices((p) => p.map((x, i) => (i === idx ? { ...x, buildCommand: e.target.value } : x)))
                    }
                    className="col-span-2 rounded border border-border bg-surface px-2 py-1 font-mono text-xs"
                    placeholder="build cmd"
                  />
                  <input
                    value={svc.startCommand}
                    onChange={(e) =>
                      setServices((p) => p.map((x, i) => (i === idx ? { ...x, startCommand: e.target.value } : x)))
                    }
                    className="col-span-2 rounded border border-border bg-surface px-2 py-1 font-mono text-xs"
                    placeholder="start cmd"
                  />
                  <input
                    type="number"
                    value={svc.port}
                    onChange={(e) =>
                      setServices((p) => p.map((x, i) => (i === idx ? { ...x, port: Number(e.target.value) } : x)))
                    }
                    className="col-span-1 rounded border border-border bg-surface px-2 py-1 font-mono text-xs"
                    placeholder="port"
                  />
                  <button
                    type="button"
                    onClick={() => setServices((p) => p.filter((_, i) => i !== idx))}
                    className="col-span-1 flex justify-center text-ink-muted hover:text-red-500"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                  </button>
                </div>
              ))}
            </div>

            <div className="flex justify-end gap-2 pt-2">
              <Button type="button" variant="secondary" size="sm" onClick={() => setShowImport(false)}>
                Cancel
              </Button>
              <Button type="submit" variant="primary" size="sm" loading={creating}>
                <Rocket className="h-3.5 w-3.5" />
                Save Project & Open Deployment Console
              </Button>
            </div>
          </form>
        </Card>
      )}

      {/* Projects List */}
      {projects.length === 0 ? (
        <EmptyState
          icon={<FolderGit2 className="h-5 w-5" />}
          title="No full-stack projects imported yet"
          description="Import a ZIP archive, select a Windows folder, or connect a Git repository (Docker Compose, React/Vite, Next.js, FastAPI, Django, or Node.js) to deploy to your local Ubuntu VM."
          action={
            <Button variant="primary" size="sm" onClick={() => setShowImport(true)}>
              <Plus className="h-3.5 w-3.5" />
              Import First Project
            </Button>
          }
        />
      ) : (
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
          {projects.map((p) => {
            const target = droplets.find((d) => d.id === p.targetDropletId);
            return (
              <Card
                key={p.id}
                onClick={() => navigate(`/projects/${p.id}`)}
                className="cursor-pointer p-4 space-y-3 hover:border-brand/60"
              >
                <div className="flex items-start justify-between gap-2">
                  <div>
                    <button
                      onClick={(e) => {
                        e.stopPropagation();
                        navigate(`/projects/${p.id}`);
                      }}
                      className="font-mono text-sm font-semibold text-ink hover:text-brand-text"
                    >
                      {p.name}
                    </button>
                    <div className="mt-0.5 text-xs text-ink-secondary">
                      {p.description || `${p.sourceType.toUpperCase()} project`}
                    </div>
                  </div>
                  <StatusDot
                    status={p.status === "running" ? "ok" : p.status === "error" ? "error" : "idle"}
                    label={p.status}
                  />
                </div>

                <div className="flex flex-wrap gap-2 text-[11px] font-mono text-ink-muted">
                  <span className="inline-flex items-center gap-1">
                    <Layers className="h-3 w-3" />
                    {p.services.length} service(s)
                  </span>
                  <span>·</span>
                  <span className="inline-flex items-center gap-1">
                    <Server className="h-3 w-3" />
                    {target ? target.name : "No target VM"}
                  </span>
                  <span>·</span>
                  <span>{p.remoteBaseDir}</span>
                </div>

                <div className="flex items-center justify-between border-t border-border pt-3">
                  <div className="flex flex-wrap gap-1.5">
                    {p.services.map((s) => (
                      <span
                        key={s.id}
                        className="rounded border border-border bg-surface-elevated px-2 py-0.5 font-mono text-[10px] text-ink-secondary"
                      >
                        {s.name} ({s.runtime})
                      </span>
                    ))}
                  </div>
                  <div className="flex gap-1.5">
                    <Button variant="secondary" size="xs" onClick={() => navigate(`/projects/${p.id}`)}>
                      Manage
                    </Button>
                    <Button
                      variant="ghost"
                      size="xs"
                      onClick={() =>
                        void api.deleteProject(p.id).then(() => {
                          pushToast({ title: `Removed project '${p.name}'`, tone: "info" });
                          return loadProjects();
                        })
                      }
                    >
                      <Trash2 className="h-3.5 w-3.5 text-status-danger" />
                    </Button>
                  </div>
                </div>
              </Card>
            );
          })}
        </div>
      )}
    </div>
  );
}
