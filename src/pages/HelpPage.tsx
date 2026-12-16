import React from "react";
import { BookOpen, Copy, Cpu, ShieldCheck, Sliders, Terminal } from "lucide-react";
import { Button, Card, cn } from "@/components/ui/primitives";
import { api, isTauriRuntime } from "@/lib/tauri";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import type { DomainRecord, ProjectRecord } from "@/types/cloudlab";

const MCP_TOOLS = [
  { name: "cloudlab_host_diagnostics", desc: "Inspect Windows CPU, RAM, free disk, VirtualBox status, and cached Ubuntu images." },
  { name: "cloudlab_droplet_list", desc: "List all CloudLab Ubuntu Droplets, specs, statuses, and localhost SSH/HTTP ports." },
  { name: "cloudlab_droplet_create", desc: "Provision a pre-hardened Ubuntu Server LTS VirtualBox Droplet (UFW + host/LAN isolation, wait=true)." },
  { name: "cloudlab_droplet_power", desc: "Start, stop, or reboot a Droplet (accepts Droplet name or UUID)." },
  { name: "cloudlab_droplet_snapshot", desc: "Take a real VirtualBox snapshot before risky deployments." },
  { name: "cloudlab_vm_exec", desc: "Execute a Linux command strictly INSIDE an Ubuntu VM over SSH with automatic vault secret redaction." },
  { name: "cloudlab_harden_vm", desc: "Apply UFW inbound firewall, Host/Private-LAN egress isolation (blocks 10.0.2.2 & RFC1918), and Docker log caps." },
  { name: "cloudlab_project_list", desc: "List all imported projects and their detected services." },
  { name: "cloudlab_project_import", desc: "Import a Windows folder, ZIP archive, or Git repo with Compose-first detection (prefers docker-compose.prod.yml)." },
  { name: "cloudlab_project_configure", desc: "Update composeFile, envFileName, proxyMode, targetDropletId, or exclusions cleanly." },
  { name: "cloudlab_project_load_env_file", desc: "Load a .env* file from inside the project directory into CloudLab's DPAPI-encrypted vault (returns keys only)." },
  { name: "cloudlab_project_set_env_var", desc: "Set or override a single staging environment variable without overwriting other vault keys." },
  { name: "cloudlab_prebuild_doctor", desc: "Instant local check for missing Compose env vars, host bind-mounts, and React 19 npm ci conflicts." },
  { name: "cloudlab_project_deploy", desc: "Incremental SHA-256 sync + detached systemd-run Docker/native build (immune to SSH drops) + Host-header health check." },
  { name: "cloudlab_stage_app", desc: "One-shot full-stack staging pipeline: Droplet → swap → hardening → import → env → doctor → deploy → preflight." },
  { name: "cloudlab_cloudflare_zones", desc: "Discover Cloudflare DNS zones using the DPAPI-encrypted scoped Cloudflare API token." },
  { name: "cloudlab_cloudflare_setup_tunnel", desc: "Create a Cloudflare Tunnel, configure DNS CNAME records, and install static cloudflared (--token-file chmod 600)." },
  { name: "cloudlab_tunnel_toggle", desc: "Pause or resume public Cloudflare Tunnel exposure (1-click Public Access Kill Switch)." },
  { name: "cloudlab_cloudflare_optimize_csp", desc: "Disable Cloudflare Rocket Loader & Email Obfuscation on a zone for strict-CSP compatibility." },
  { name: "cloudlab_domain_verify", desc: "Run live DNS (1.1.1.1 DoH), proxy-aware origin, cloudflared, public HTTPS, and Cloudflare Edge/CSP checks." },
  { name: "cloudlab_do_preflight", desc: "Run DigitalOcean Readiness audit (swap, RAM, disk, UFW, host/LAN egress isolation, Docker socket advisory, DB isolation)." },
  { name: "cloudlab_provision_swapfile", desc: "Provision a persistent Linux swapfile (e.g. 2 GB) inside Ubuntu to prevent build OOM kills." },
  { name: "cloudlab_test_reboot_recovery", desc: "Reboot the VM and verify SSH, containers/services, and Host-header HTTP origin recover automatically." },
  { name: "cloudlab_export_digitalocean_script", desc: "Generate a secret-free deploy-digitalocean.sh production script after local verification passes." },
  { name: "cloudlab_dns_provider_records", desc: "List, upsert, or delete live DNS records on non-Cloudflare registrars (Porkbun, DigitalOcean DNS, GoDaddy)." },
  { name: "cloudlab_manual_dns_guide", desc: "Generate registrar-specific DNS records and NS-switch instructions for Namecheap, GoDaddy, Porkbun, Hostinger, Route 53, or Generic registrars." },
  { name: "cloudlab_provision_nginx_ssl", desc: "Configure validated Nginx virtual hosts for any registrar domain inside Ubuntu with optional Let's Encrypt Certbot HTTPS." },
  { name: "cloudlab_setup_external_tunnel", desc: "Expose a local Ubuntu Droplet without Cloudflare using local_domain (.nip.io/Nginx), tailscale_funnel, ngrok, pinggy, or a self-hosted SSH relay." },
];

type ClientId = "antigravity" | "claude" | "cursor" | "windsurf" | "cli";

export function HelpPage() {
  const { droplets, pushToast } = useCloudLabStore();
  const [clientTab, setClientTab] = React.useState<ClientId>("antigravity");
  const [projects, setProjects] = React.useState<ProjectRecord[]>([]);
  const [domains, setDomains] = React.useState<DomainRecord[]>([]);
  const [preset, setPreset] = React.useState<string>("generic");

  // Dynamic example / workspace customizer fields (generic defaults — never hardcoded to any specific user project)
  const [dropletName, setDropletName] = React.useState("my-app-staging");
  const [projectName, setProjectName] = React.useState("my-app");
  const [projectPath, setProjectPath] = React.useState("C:\\Projects\\my-app");
  const [envFileName, setEnvFileName] = React.useState(".env.production");
  const [domainName, setDomainName] = React.useState("staging.example.com");
  const [targetPort, setTargetPort] = React.useState("80");
  const [vcpus, setVcpus] = React.useState("4");
  const [ramMb, setRamMb] = React.useState("6144");
  const [diskGb, setDiskGb] = React.useState("50");

  const [paths, setPaths] = React.useState({
    mcpPath: "%LOCALAPPDATA%\\CloudLab\\cloudlab-mcp.exe",
    cliPath: "%LOCALAPPDATA%\\CloudLab\\cloudlab-cli.exe",
    dbPath: "%LOCALAPPDATA%\\CloudLab\\cloudlab.db",
    mcpExists: false,
    cliExists: false,
  });

  React.useEffect(() => {
    if (!isTauriRuntime()) return;
    void api.getAgentBinaryPaths().then(setPaths).catch(() => {});
    void api.listProjects().then(setProjects).catch(() => {});
    void api.listDomains().then(setDomains).catch(() => {});
  }, []);

  const applyPreset = (val: string) => {
    setPreset(val);
    if (val === "generic") {
      setDropletName("my-app-staging");
      setProjectName("my-app");
      setProjectPath("C:\\Projects\\my-app");
      setEnvFileName(".env.production");
      setDomainName("staging.example.com");
      setTargetPort("80");
      setVcpus("4");
      setRamMb("6144");
      setDiskGb("50");
      return;
    }
    const proj = projects.find((p) => p.id === val);
    if (proj) {
      const target = droplets.find((d) => d.id === proj.targetDropletId) ?? droplets[0];
      const linkedDom = domains.find(
        (d) => d.projectId === proj.id || (target && d.dropletId === target.id)
      );
      setProjectName(proj.slug || proj.name);
      setProjectPath(proj.sourcePath || `C:\\Projects\\${proj.slug}`);
      setEnvFileName(proj.envFileName || ".env.production");
      if (target) {
        setDropletName(target.name);
        setVcpus(String(target.vcpus));
        setRamMb(String(target.ramMb));
        setDiskGb(String(target.diskGb));
      } else {
        setDropletName(`${proj.slug}-staging`);
      }
      setDomainName(linkedDom?.domain ?? `staging.${proj.slug}.example.com`);
      setTargetPort(String(linkedDom?.targetPort ?? 80));
    }
  };

  const escapedMcp = paths.mcpPath.replace(/\\/g, "\\\\");
  const safePath = projectPath.trim() || "C:\\Projects\\my-app";
  const safeEnvPath = `${safePath.replace(/[\\/]+$/, "")}\\${envFileName.trim() || ".env.production"}`;
  const safeDroplet = dropletName.trim() || "my-app-staging";
  const safeProject = projectName.trim() || "my-app";
  const safeDomain = domainName.trim() || "staging.example.com";
  const safePort = targetPort.trim() || "80";

  const generatedPrompt = `Using the cloudlab MCP server:
1. Run cloudlab_stage_app (or step-by-step):
   - Droplet: "${safeDroplet}" (${vcpus} vCPU, ${ramMb} MB RAM, ${diskGb} GB disk, Ubuntu 24.04, 2 GB swapfile, UFW & host/LAN egress isolation).
   - Project: "${safeProject}" from "${safePath}".
   - Environment file: "${safeEnvPath}" (loaded directly into CloudLab's DPAPI vault).
2. Run cloudlab_prebuild_doctor and deploy "${safeProject}" to "${safeDroplet}" (detached build).
3. Configure Cloudflare Tunnel mapping "${safeDomain}" -> port ${safePort}.
4. Run cloudlab_domain_verify (includes Cloudflare Edge/CSP check) and cloudlab_do_preflight.`;

  const snippets: Record<ClientId, { title: string; fileHint: string; code: string }> = {
    antigravity: {
      title: "Antigravity MCP Configuration",
      fileHint: "Add to your Antigravity MCP servers config (mcp_config.json):",
      code: `{
  "mcpServers": {
    "cloudlab": {
      "command": "${escapedMcp}",
      "args": []
    }
  }
}`,
    },
    claude: {
      title: "Claude Code & Claude Desktop",
      fileHint: "Run in terminal for Claude Code, or paste JSON into claude_desktop_config.json:",
      code: `# Claude Code CLI:
claude mcp add cloudlab -- "${paths.mcpPath}"

# Or claude_desktop_config.json:
{
  "mcpServers": {
    "cloudlab": {
      "command": "${escapedMcp}",
      "args": []
    }
  }
}`,
    },
    cursor: {
      title: "Cursor MCP Configuration",
      fileHint: "Add to .cursor/mcp.json (project) or ~/.cursor/mcp.json (global):",
      code: `{
  "mcpServers": {
    "cloudlab": {
      "command": "${escapedMcp}",
      "args": []
    }
  }
}`,
    },
    windsurf: {
      title: "Windsurf / Cline / VS Code Copilot MCP",
      fileHint: "Standard stdio MCP server entry (protocol 2024-11-05):",
      code: `{
  "mcpServers": {
    "cloudlab": {
      "command": "${escapedMcp}",
      "args": []
    }
  }
}`,
    },
    cli: {
      title: "Headless JSON CLI (Any Terminal Agent or CI Script)",
      fileHint: "Generated dynamically from the Prompt & CLI Customizer below — every command outputs JSON:",
      code: `# 1. Create a pre-hardened Ubuntu Droplet and wait for SSH
"${paths.cliPath}" droplet create ${safeDroplet} --vcpus ${vcpus} --ram ${ramMb} --disk ${diskGb} --wait

# 2. Provision a 2 GB swapfile & enforce UFW + Host/LAN egress isolation
"${paths.cliPath}" swap ${safeDroplet} 2
"${paths.cliPath}" harden ${safeDroplet}

# 3. Import project (Compose-first), load .env into DPAPI vault, run Pre-Build Doctor & deploy
"${paths.cliPath}" project import ${safeProject} "${safePath}" --droplet ${safeDroplet}
"${paths.cliPath}" project load-env ${safeProject} "${safeEnvPath}"
"${paths.cliPath}" project doctor ${safeProject}
"${paths.cliPath}" project deploy ${safeProject} ${safeDroplet} --wait

# 4. Run DigitalOcean Pre-Flight + Live Domain & CSP Verification (or pause public tunnel anytime)
"${paths.cliPath}" preflight ${safeDroplet}
"${paths.cliPath}" domain verify ${safeDomain} --droplet ${safeDroplet}
"${paths.cliPath}" tunnel pause ${safeDroplet}`,
    },
  };

  const activeSnippet = snippets[clientTab];

  const copyText = async (text: string, label: string) => {
    await navigator.clipboard.writeText(text);
    pushToast({ title: `Copied ${label}`, tone: "info" });
  };

  return (
    <div className="mx-auto max-w-6xl space-y-6">
      <div>
        <h1 className="text-xl font-semibold tracking-tight text-ink">
          Help, MCP Server & Agent Automation Guide
        </h1>
        <p className="mt-1 text-xs text-ink-secondary">
          Connect any MCP-compatible AI agent (Antigravity, Claude Code, Claude Desktop, Cursor, Windsurf, Cline) or terminal script directly to CloudLab. Everything an agent creates shares your DPAPI-encrypted SQLite database and appears live in the CloudLab UI.
        </p>
      </div>

      {/* Detected Binary Paths */}
      <Card className="p-4 text-xs space-y-2">
        <div className="flex items-center gap-2 font-semibold text-ink">
          <Cpu className="h-4 w-4 text-ink-secondary" />
          Local Agent Binaries & Shared State
        </div>
        <div className="grid grid-cols-1 gap-2 sm:grid-cols-3 font-mono text-[11px]">
          <div className="rounded border border-border bg-canvas p-2.5">
            <div className="text-ink-muted">MCP Server (stdio)</div>
            <div className="mt-1 truncate text-ink" title={paths.mcpPath}>
              {paths.mcpPath}
            </div>
          </div>
          <div className="rounded border border-border bg-canvas p-2.5">
            <div className="text-ink-muted">Headless JSON CLI</div>
            <div className="mt-1 truncate text-ink" title={paths.cliPath}>
              {paths.cliPath}
            </div>
          </div>
          <div className="rounded border border-border bg-canvas p-2.5">
            <div className="text-ink-muted">Shared Encrypted SQLite State</div>
            <div className="mt-1 truncate text-ink" title={paths.dbPath}>
              {paths.dbPath}
            </div>
          </div>
        </div>
      </Card>

      {/* Client Setup Tabs */}
      <Card className="p-5 space-y-4 text-xs">
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border pb-3">
          <div className="flex flex-wrap gap-1.5">
            {(
              [
                { id: "antigravity", label: "Antigravity" },
                { id: "claude", label: "Claude Code / Desktop" },
                { id: "cursor", label: "Cursor" },
                { id: "windsurf", label: "Windsurf / Cline / VS Code" },
                { id: "cli", label: "Headless CLI" },
              ] as const
            ).map((t) => (
              <button
                key={t.id}
                onClick={() => setClientTab(t.id)}
                className={cn(
                  "rounded-md border px-3 py-1.5 text-xs font-medium",
                  clientTab === t.id
                    ? "border-border-strong bg-surface-subtle text-ink"
                    : "border-border text-ink-secondary hover:text-ink"
                )}
              >
                {t.label}
              </button>
            ))}
          </div>
          <Button
            variant="secondary"
            size="xs"
            onClick={() => void copyText(activeSnippet.code, activeSnippet.title)}
          >
            <Copy className="h-3 w-3" />
            Copy Config
          </Button>
        </div>

        <div>
          <div className="font-semibold text-ink">{activeSnippet.title}</div>
          <p className="mt-0.5 text-ink-secondary">{activeSnippet.fileHint}</p>
          <pre className="mt-2.5 overflow-x-auto rounded-md border border-border bg-[#0c0c11] p-3.5 font-mono text-[11px] text-[#e4e4ee]">
            {activeSnippet.code}
          </pre>
        </div>
      </Card>

      {/* Dynamic Interactive Agent Prompt & CLI Customizer */}
      <Card className="p-5 space-y-4 text-xs">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 font-semibold text-ink">
            <BookOpen className="h-4 w-4 text-ink-secondary" />
            Dynamic Agent Prompt Generator (Stage Any Full-Stack App)
          </div>
          <div className="flex items-center gap-2">
            <div className="flex items-center gap-1.5">
              <Sliders className="h-3.5 w-3.5 text-ink-muted" />
              <select
                value={preset}
                onChange={(e) => applyPreset(e.target.value)}
                className="rounded border border-border bg-canvas px-2.5 py-1 text-xs text-ink"
                title="Populate from generic example or an existing project in your workspace"
              >
                <option value="generic">Generic Example Project</option>
                {projects.map((p) => (
                  <option key={p.id} value={p.id}>
                    Workspace Project: {p.name}
                  </option>
                ))}
              </select>
            </div>
            <Button
              variant="outline"
              size="xs"
              onClick={() => void copyText(generatedPrompt, "agent prompt")}
            >
              <Copy className="h-3 w-3" />
              Copy Prompt
            </Button>
          </div>
        </div>

        <div className="grid grid-cols-2 gap-2.5 sm:grid-cols-6">
          <div className="sm:col-span-2">
            <label className="block text-[11px] text-ink-muted">Droplet Name</label>
            <input
              value={dropletName}
              onChange={(e) => setDropletName(e.target.value)}
              className="mt-1 w-full rounded border border-border bg-canvas px-2.5 py-1.5 font-mono text-xs"
            />
          </div>
          <div className="sm:col-span-2">
            <label className="block text-[11px] text-ink-muted">Project Name</label>
            <input
              value={projectName}
              onChange={(e) => setProjectName(e.target.value)}
              className="mt-1 w-full rounded border border-border bg-canvas px-2.5 py-1.5 font-mono text-xs"
            />
          </div>
          <div className="sm:col-span-2">
            <label className="block text-[11px] text-ink-muted">Staging Domain</label>
            <input
              value={domainName}
              onChange={(e) => setDomainName(e.target.value)}
              className="mt-1 w-full rounded border border-border bg-canvas px-2.5 py-1.5 font-mono text-xs"
            />
          </div>
          <div className="sm:col-span-3">
            <label className="block text-[11px] text-ink-muted">Local Project Folder</label>
            <input
              value={projectPath}
              onChange={(e) => setProjectPath(e.target.value)}
              className="mt-1 w-full rounded border border-border bg-canvas px-2.5 py-1.5 font-mono text-xs"
            />
          </div>
          <div className="sm:col-span-2">
            <label className="block text-[11px] text-ink-muted">Env File</label>
            <input
              value={envFileName}
              onChange={(e) => setEnvFileName(e.target.value)}
              className="mt-1 w-full rounded border border-border bg-canvas px-2.5 py-1.5 font-mono text-xs"
            />
          </div>
          <div className="sm:col-span-1">
            <label className="block text-[11px] text-ink-muted">Port</label>
            <input
              value={targetPort}
              onChange={(e) => setTargetPort(e.target.value)}
              className="mt-1 w-full rounded border border-border bg-canvas px-2.5 py-1.5 font-mono text-xs"
            />
          </div>
        </div>

        <pre className="whitespace-pre-wrap rounded-md border border-border bg-canvas p-3.5 font-mono text-[11px] text-ink-secondary">
          {generatedPrompt}
        </pre>
      </Card>

      {/* Complete MCP Tool Reference */}
      <Card className="overflow-hidden">
        <div className="flex items-center gap-2 border-b border-border px-4 py-3 text-xs font-semibold uppercase tracking-wider text-ink">
          <Terminal className="h-4 w-4 text-ink-secondary" />
          Available MCP Tools ({MCP_TOOLS.length})
        </div>
        <table className="w-full text-left text-xs">
          <thead>
            <tr className="border-b border-border bg-surface-elevated text-[11px] text-ink-muted">
              <th className="px-4 py-2">Tool Name</th>
              <th className="px-4 py-2">Description</th>
            </tr>
          </thead>
          <tbody className="divide-y divide-border">
            {MCP_TOOLS.map((t) => (
              <tr key={t.name}>
                <td className="px-4 py-2.5 font-mono font-medium text-ink whitespace-nowrap">
                  {t.name}
                </td>
                <td className="px-4 py-2.5 text-ink-secondary">{t.desc}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </Card>

      {/* Security Model */}
      <Card className="p-5 text-xs space-y-2">
        <div className="flex items-center gap-2 font-semibold text-ink">
          <ShieldCheck className="h-4 w-4 text-status-ok" />
          Security & Public Exposure Guardrails (v0.4.0)
        </div>
        <ul className="list-disc pl-5 space-y-1 text-ink-secondary">
          <li>
            <strong>Host & Private LAN Egress Isolation:</strong> Every VM blocks VirtualBox host loopback (<code className="font-mono">--nat-localhostreachable1 off</code> + <code className="font-mono">10.0.2.2</code>) and private RFC1918 LANs (<code className="font-mono">192.168.0.0/16</code>, <code className="font-mono">10.0.0.0/8</code>, <code className="font-mono">172.16.0.0/12</code>) in both <code className="font-mono">OUTPUT</code> and <code className="font-mono">DOCKER-USER</code>.
          </li>
          <li>
            <strong>Windows DPAPI At-Rest Encryption & Secret Redaction:</strong> All API tokens and secret <code className="font-mono">.env</code> values are encrypted with Windows DPAPI, masked by default in the UI, and automatically redacted from <code className="font-mono">cloudlab_vm_exec</code> and deployment logs.
          </li>
          <li>
            <strong>Strict Path & Tunnel Containment:</strong> Project imports block system/credential folders (<code className="font-mono">.ssh</code>, <code className="font-mono">CloudLab</code> vault, <code className="font-mono">C:\Windows</code>), <code className="font-mono">load_env_file</code> only accepts <code className="font-mono">.env*</code> files inside the project directory, and tunnels block exposing SSH, DBs, Docker API, or internal admin ports.
          </li>
          <li>
            <strong>Zero Windows Host Execution:</strong> All build and runtime commands execute strictly inside <code className="font-mono">cloudlab-</code> prefixed Ubuntu VMs over TOFU-pinned SSH.
          </li>
        </ul>
      </Card>
    </div>
  );
}
