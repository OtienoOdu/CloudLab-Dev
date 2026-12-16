import React from "react";
import { useNavigate } from "react-router-dom";
import {
  AlertTriangle,
  ArrowLeft,
  ArrowRight,
  CheckCircle2,
  KeyRound,
  Network,
  Plus,
  Server,
  ShieldAlert,
  Trash2,
} from "lucide-react";
import { Button, Card, ScopeBadge, cn } from "@/components/ui/primitives";
import { Switch } from "@/components/ui/switch";
import { DROPLET_PLANS, SIMULATED_REGIONS } from "@/data/catalog";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import { api, formatApiError, isTauriRuntime } from "@/lib/tauri";
import type { CustomPortSpec, ResourceValidationResult } from "@/types/cloudlab";

const WIZARD_STEPS = [
  "Name & Region",
  "Operating System",
  "Resources",
  "Authentication",
  "Networking",
  "Review & Create",
];

export function CreateDropletPage() {
  const navigate = useNavigate();
  const { osImages, cachedImages, sshKeys, diagnostics, refreshDroplets, refreshSshKeys, pushToast } =
    useCloudLabStore();

  const [step, setStep] = React.useState(0);
  const [name, setName] = React.useState("ubuntu-web-01");
  const [region, setRegion] = React.useState("nyc1");
  const [osImageId, setOsImageId] = React.useState("ubuntu-24.04");
  const [preinstallDocker, setPreinstallDocker] = React.useState(false);
  const [planId, setPlanId] = React.useState("starter");
  const [vcpus, setVcpus] = React.useState(1);
  const [ramMb, setRamMb] = React.useState(2048);
  const [diskGb, setDiskGb] = React.useState(25);

  // Auth
  const [sshUser, setSshUser] = React.useState("ubuntu");
  const [authMode, setAuthMode] = React.useState<"generate" | "existing" | "import">("generate");
  const [selectedKeyId, setSelectedKeyId] = React.useState<string>("");
  const [importedKeyName, setImportedKeyName] = React.useState("");
  const [importedPublicKey, setImportedPublicKey] = React.useState("");
  const [password, setPassword] = React.useState("");

  // Networking
  const [sshPort, setSshPort] = React.useState<string>("");
  const [httpPort, setHttpPort] = React.useState<string>("");
  const [httpsPort, setHttpsPort] = React.useState<string>("");
  const [customPorts, setCustomPorts] = React.useState<CustomPortSpec[]>([]);
  const [hostOnlyEnabled, setHostOnlyEnabled] = React.useState(false);
  const [internalNetwork, setInternalNetwork] = React.useState("");

  const [validation, setValidation] = React.useState<ResourceValidationResult | null>(null);
  const [submitting, setSubmitting] = React.useState(false);

  React.useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    void api
      .validateAllocation(vcpus, ramMb, diskGb)
      .then((res) => {
        if (active) setValidation(res);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [vcpus, ramMb, diskGb]);

  const selectPlan = (pid: string) => {
    setPlanId(pid);
    const p = DROPLET_PLANS.find((x) => x.id === pid);
    if (p) {
      setVcpus(p.vcpus);
      setRamMb(p.ramMb);
      setDiskGb(p.diskGb);
    }
  };

  const hostnameValid = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(name.trim().toLowerCase());
  const simCost = Math.max(4, vcpus * 3 + (ramMb / 1024) * 3 + diskGb * 0.05);

  const handleCreate = async () => {
    setSubmitting(true);
    try {
      const created = await api.createDroplet({
        name: name.trim().toLowerCase(),
        region,
        osImageId,
        planId,
        vcpus,
        ramMb,
        diskGb,
        sshUser: sshUser.trim() || "ubuntu",
        sshKeyId: authMode === "existing" && selectedKeyId ? selectedKeyId : null,
        generateNewKey: authMode === "generate",
        importedPublicKey: authMode === "import" ? importedPublicKey.trim() : null,
        importedKeyName: authMode === "import" ? importedKeyName.trim() || `${name}-key` : null,
        password: password.trim() ? password : null,
        sshPort: sshPort.trim() ? Number(sshPort) : null,
        httpPort: httpPort.trim() ? Number(httpPort) : null,
        httpsPort: httpsPort.trim() ? Number(httpsPort) : null,
        customPorts,
        hostOnlyEnabled,
        internalNetwork: internalNetwork.trim() ? internalNetwork.trim() : null,
        preinstallDocker,
      });

      await Promise.all([refreshDroplets(false), refreshSshKeys()]);
      pushToast({
        title: `Provisioning ${created.name}`,
        description: "VirtualBox VM creation started. Tracking real boot and SSH readiness.",
        tone: "info",
      });
      navigate(`/droplets/${created.id}`);
    } catch (err) {
      pushToast({
        title: "Cannot create Droplet",
        description: formatApiError(err),
        tone: "error",
      });
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="mx-auto max-w-4xl space-y-6">
      <div className="flex items-center justify-between">
        <div>
          <button
            onClick={() => navigate("/droplets")}
            className="mb-1 inline-flex items-center gap-1.5 text-xs text-ink-muted hover:text-ink"
          >
            <ArrowLeft className="h-3.5 w-3.5" />
            Back to Droplets
          </button>
          <div className="flex items-center gap-2.5">
            <h1 className="text-xl font-semibold tracking-tight text-ink">Create Droplet</h1>
            <ScopeBadge mode="real" />
          </div>
        </div>
      </div>

      {/* Stepper */}
      <div className="grid grid-cols-6 gap-2">
        {WIZARD_STEPS.map((label, idx) => (
          <button
            key={label}
            onClick={() => setStep(idx)}
            className="text-left"
          >
            <div
              className={cn(
                "h-1 rounded-full transition-colors",
                idx <= step ? "bg-brand" : "bg-border"
              )}
            />
            <div
              className={cn(
                "mt-1.5 truncate text-[11px] font-medium",
                idx === step ? "text-ink" : "text-ink-muted"
              )}
            >
              {idx + 1}. {label}
            </div>
          </button>
        ))}
      </div>

      <Card className="p-6">
        {/* Step 1: Name and Region */}
        {step === 0 && (
          <div className="space-y-6">
            <div>
              <h2 className="text-sm font-semibold text-ink">Hostname</h2>
              <p className="mt-0.5 text-xs text-ink-secondary">
                Applied directly to Ubuntu via cloud-init and used to identify the local VirtualBox VM.
              </p>
              <input
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="e.g. web-prod-01"
                className="mt-2.5 w-full max-w-md rounded-md border border-border bg-canvas px-3 py-2 font-mono text-xs text-ink focus:border-brand focus:outline-none"
              />
              {!hostnameValid && (
                <p className="mt-1.5 text-[11px] text-status-danger">
                  Use 2–63 lowercase letters, numbers, and hyphens (cannot start or end with a hyphen).
                </p>
              )}
            </div>

            <div>
              <div className="flex items-center gap-2">
                <h2 className="text-sm font-semibold text-ink">Simulated Region</h2>
                <ScopeBadge mode="simulated" />
              </div>
              <p className="mt-0.5 text-xs text-ink-secondary">
                Region metadata is simulated for learning cloud concepts. The actual VM always runs locally on your computer.
              </p>
              <div className="mt-3 grid grid-cols-2 gap-2.5 sm:grid-cols-3 lg:grid-cols-4">
                {SIMULATED_REGIONS.map((r) => (
                  <button
                    key={r.id}
                    type="button"
                    onClick={() => setRegion(r.id)}
                    className={cn(
                      "rounded-md border p-3 text-left transition-colors",
                      region === r.id
                        ? "border-brand bg-brand-subtle"
                        : "border-border bg-surface-elevated/30 hover:border-border-strong"
                    )}
                  >
                    <div className="flex items-center justify-between">
                      <span className="text-xs font-semibold text-ink">{r.name}</span>
                      <span className="font-mono text-[10px] uppercase text-ink-muted">{r.id}</span>
                    </div>
                    <div className="mt-0.5 text-[11px] text-ink-secondary">{r.country}</div>
                  </button>
                ))}
              </div>
            </div>
          </div>
        )}

        {/* Step 2: Operating System */}
        {step === 1 && (
          <div className="space-y-4">
            <div>
              <h2 className="text-sm font-semibold text-ink">Operating System</h2>
              <p className="mt-0.5 text-xs text-ink-secondary">
                Official Canonical Ubuntu Server LTS cloud images verified by SHA-256 and cached locally for fast cloning.
              </p>
            </div>
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              {osImages.map((img) => {
                const isCached = cachedImages.some((c) => c.id === img.id);
                return (
                  <button
                    key={img.id}
                    type="button"
                    onClick={() => setOsImageId(img.id)}
                    className={cn(
                      "rounded-md border p-4 text-left transition-colors",
                      osImageId === img.id
                        ? "border-brand bg-brand-subtle"
                        : "border-border bg-surface-elevated/30 hover:border-border-strong"
                    )}
                  >
                    <div className="flex items-center justify-between">
                      <span className="text-xs font-semibold text-ink">{img.name}</span>
                      {isCached ? (
                        <span className="rounded border border-border-strong bg-surface-elevated px-1.5 py-0.5 text-[10px] font-medium text-status-ok">
                          Cached
                        </span>
                      ) : (
                        <span className="rounded bg-surface-elevated px-1.5 py-0.5 text-[10px] font-mono text-ink-muted">
                          ~{img.approxSizeMb} MB
                        </span>
                      )}
                    </div>
                    <div className="mt-1.5 text-[11px] text-ink-secondary">
                      Architecture: <span className="font-mono">{img.arch}</span> · Cloud-init automated provisioning
                    </div>
                  </button>
                );
              })}
            </div>
            <div className="flex items-start justify-between gap-4 rounded-md border border-border bg-surface-elevated/40 p-3.5 text-xs">
              <div>
                <div className="font-medium text-ink">Pre-install Docker Engine &amp; Compose on first boot</div>
                <div className="mt-0.5 text-[11px] text-ink-secondary">
                  Installs signed Ubuntu <code className="font-mono text-ink">docker.io</code> + <code className="font-mono text-ink">docker-compose-v2</code> during cloud-init so Docker stacks deploy immediately (adds ~60s to first boot).
                </div>
              </div>
              <Switch checked={preinstallDocker} onCheckedChange={setPreinstallDocker} />
            </div>
            <div className="rounded-md border border-dashed border-border px-3.5 py-2.5 text-[11px] text-ink-muted">
              Architecture note: OS image registry supports adding Debian, AlmaLinux, Rocky, and Fedora cloud images in future releases without changing the provisioning pipeline.
            </div>
          </div>
        )}

        {/* Step 3: Resource Configuration */}
        {step === 2 && (
          <div className="space-y-5">
            <div>
              <h2 className="text-sm font-semibold text-ink">Compute & Virtual Disk Plan</h2>
              <p className="mt-0.5 text-xs text-ink-secondary">
                Maps directly to VirtualBox <code className="font-mono text-ink">--cpus</code>,{" "}
                <code className="font-mono text-ink">--memory</code>, and thin-provisioned VDI disk size.
              </p>
            </div>

            <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
              {DROPLET_PLANS.map((p) => (
                <button
                  key={p.id}
                  type="button"
                  onClick={() => selectPlan(p.id)}
                  className={cn(
                    "rounded-md border p-3.5 text-left transition-colors",
                    planId === p.id
                      ? "border-brand bg-brand-subtle"
                      : "border-border bg-surface-elevated/30 hover:border-border-strong"
                  )}
                >
                  <div className="flex items-baseline justify-between">
                    <span className="text-xs font-semibold text-ink">{p.name}</span>
                    <span className="font-mono text-[11px] text-brand-text">
                      ${p.simulatedMonthlyCost}/mo
                    </span>
                  </div>
                  <div className="mt-2 font-mono text-xs text-ink tabular-nums">
                    {p.vcpus} vCPU · {p.ramMb / 1024} GB RAM
                  </div>
                  <div className="font-mono text-[11px] text-ink-secondary tabular-nums">
                    {p.diskGb} GB VDI Disk
                  </div>
                  <p className="mt-2 text-[10px] leading-snug text-ink-muted">{p.tagline}</p>
                </button>
              ))}
            </div>

            {/* Custom Resource Controls */}
            <div className="rounded-md border border-border bg-surface-elevated/30 p-4">
              <div className="mb-3 flex items-center justify-between">
                <span className="text-xs font-semibold text-ink">Custom Resource Allocation</span>
                {diagnostics && (
                  <span className="font-mono text-[11px] text-ink-muted">
                    Host: {diagnostics.host.logicalCpus} threads ·{" "}
                    {(diagnostics.host.totalRamMb / 1024).toFixed(0)} GB RAM ·{" "}
                    {diagnostics.host.availableDiskGb} GB free
                  </span>
                )}
              </div>
              <div className="grid grid-cols-1 gap-4 sm:grid-cols-3">
                <div>
                  <label className="flex justify-between text-xs text-ink-secondary">
                    <span>vCPUs</span>
                    <span className="font-mono text-ink">{vcpus}</span>
                  </label>
                  <input
                    type="range"
                    min={1}
                    max={Math.min(8, Math.max(1, (diagnostics?.host.logicalCpus ?? 8) - 1))}
                    value={vcpus}
                    onChange={(e) => {
                      setPlanId("custom");
                      setVcpus(Number(e.target.value));
                    }}
                    className="mt-2 w-full accent-violet-500"
                  />
                </div>
                <div>
                  <label className="flex justify-between text-xs text-ink-secondary">
                    <span>RAM (MB)</span>
                    <span className="font-mono text-ink">{ramMb} MB</span>
                  </label>
                  <input
                    type="range"
                    min={512}
                    max={12288}
                    step={512}
                    value={ramMb}
                    onChange={(e) => {
                      setPlanId("custom");
                      setRamMb(Number(e.target.value));
                    }}
                    className="mt-2 w-full accent-violet-500"
                  />
                </div>
                <div>
                  <label className="flex justify-between text-xs text-ink-secondary">
                    <span>Virtual Disk (GB)</span>
                    <span className="font-mono text-ink">{diskGb} GB</span>
                  </label>
                  <input
                    type="range"
                    min={10}
                    max={120}
                    step={5}
                    value={diskGb}
                    onChange={(e) => {
                      setPlanId("custom");
                      setDiskGb(Number(e.target.value));
                    }}
                    className="mt-2 w-full accent-violet-500"
                  />
                </div>
              </div>
            </div>

            {validation && validation.errors.length > 0 && (
              <div className="space-y-1 rounded-md border border-destructive/40 bg-surface-elevated p-3 text-xs text-status-danger">
                <div className="flex items-center gap-2 font-semibold">
                  <ShieldAlert className="h-4 w-4" />
                  Allocation Blocked for Host Safety
                </div>
                {validation.errors.map((err, i) => (
                  <p key={i}>{err}</p>
                ))}
              </div>
            )}

            {validation && validation.warnings.length > 0 && (
              <div className="space-y-1 rounded-md border border-border-strong bg-surface-elevated p-3 text-xs text-status-warn">
                <div className="flex items-center gap-2 font-semibold">
                  <AlertTriangle className="h-4 w-4" />
                  Host Stability Advisory
                </div>
                {validation.warnings.map((w, i) => (
                  <p key={i}>{w}</p>
                ))}
              </div>
            )}
          </div>
        )}

        {/* Step 4: Authentication */}
        {step === 3 && (
          <div className="space-y-5">
            <div>
              <h2 className="text-sm font-semibold text-ink">SSH Key & Ubuntu User</h2>
              <p className="mt-0.5 text-xs text-ink-secondary">
                Private keys generated by CloudLab are stored with restricted permissions on your host and never logged or exposed to the UI.
              </p>
            </div>

            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div>
                <label className="block text-xs font-medium text-ink-secondary">
                  Initial Ubuntu Username
                </label>
                <input
                  value={sshUser}
                  onChange={(e) => setSshUser(e.target.value)}
                  className="mt-1.5 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs text-ink focus:border-brand focus:outline-none"
                />
              </div>
              <div>
                <label className="block text-xs font-medium text-ink-secondary">
                  Optional Sudo / Console Password
                </label>
                <input
                  type="password"
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  placeholder="Leave blank for SSH key-only login (recommended)"
                  className="mt-1.5 w-full rounded-md border border-border bg-canvas px-3 py-1.5 text-xs text-ink focus:border-brand focus:outline-none"
                />
              </div>
            </div>

            <div className="grid grid-cols-3 gap-2.5">
              {(
                [
                  { id: "generate", label: "Auto-generate Ed25519 Key", sub: "Recommended for integrated terminal & deployments" },
                  { id: "existing", label: "Use Existing Key", sub: `${sshKeys.length} key(s) in vault` },
                  { id: "import", label: "Import Public Key", sub: "Paste your ~/.ssh/id_ed25519.pub" },
                ] as const
              ).map((opt) => (
                <button
                  key={opt.id}
                  type="button"
                  onClick={() => setAuthMode(opt.id)}
                  className={cn(
                    "rounded-md border p-3 text-left transition-colors",
                    authMode === opt.id
                      ? "border-brand bg-brand-subtle"
                      : "border-border bg-surface-elevated/30 hover:border-border-strong"
                  )}
                >
                  <KeyRound className="h-4 w-4 text-brand" />
                  <div className="mt-2 text-xs font-semibold text-ink">{opt.label}</div>
                  <div className="mt-0.5 text-[11px] text-ink-secondary">{opt.sub}</div>
                </button>
              ))}
            </div>

            {authMode === "existing" && (
              <div>
                <label className="block text-xs font-medium text-ink-secondary">Select Key</label>
                <select
                  value={selectedKeyId}
                  onChange={(e) => setSelectedKeyId(e.target.value)}
                  className="mt-1.5 w-full rounded-md border border-border bg-canvas px-3 py-2 text-xs text-ink"
                >
                  <option value="">Choose a stored SSH key...</option>
                  {sshKeys.map((k) => (
                    <option key={k.id} value={k.id}>
                      {k.name} ({k.fingerprint}) {k.managedPrivateKey ? "— Managed" : "— Public Only"}
                    </option>
                  ))}
                </select>
              </div>
            )}

            {authMode === "import" && (
              <div className="space-y-3">
                <input
                  value={importedKeyName}
                  onChange={(e) => setImportedKeyName(e.target.value)}
                  placeholder="Key label (e.g. workstation-key)"
                  className="w-full rounded-md border border-border bg-canvas px-3 py-1.5 text-xs text-ink"
                />
                <textarea
                  rows={3}
                  value={importedPublicKey}
                  onChange={(e) => setImportedPublicKey(e.target.value)}
                  placeholder="ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI..."
                  className="w-full rounded-md border border-border bg-canvas p-3 font-mono text-xs text-ink"
                />
              </div>
            )}
          </div>
        )}

        {/* Step 5: Networking */}
        {step === 4 && (
          <div className="space-y-5">
            <div>
              <div className="flex items-center gap-2">
                <h2 className="text-sm font-semibold text-ink">VirtualBox NAT & Localhost Port Forwarding</h2>
                <ScopeBadge mode="real" />
              </div>
              <p className="mt-0.5 text-xs text-ink-secondary">
                Leave host ports blank to let CloudLab automatically pick conflict-free ports starting at 2222 (SSH), 8080 (HTTP), and 8443 (HTTPS). All ports bind safely to <code className="font-mono text-ink">127.0.0.1</code>.
              </p>
            </div>

            <div className="grid grid-cols-3 gap-3">
              <div>
                <label className="block text-xs text-ink-secondary">Host SSH Port → 22</label>
                <input
                  value={sshPort}
                  onChange={(e) => setSshPort(e.target.value)}
                  placeholder="Auto (2222+)"
                  className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs text-ink"
                />
              </div>
              <div>
                <label className="block text-xs text-ink-secondary">Host HTTP Port → 80</label>
                <input
                  value={httpPort}
                  onChange={(e) => setHttpPort(e.target.value)}
                  placeholder="Auto (8080+)"
                  className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs text-ink"
                />
              </div>
              <div>
                <label className="block text-xs text-ink-secondary">Host HTTPS Port → 443</label>
                <input
                  value={httpsPort}
                  onChange={(e) => setHttpsPort(e.target.value)}
                  placeholder="Auto (8443+)"
                  className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs text-ink"
                />
              </div>
            </div>

            {/* Custom Ports */}
            <div className="space-y-2">
              <div className="flex items-center justify-between">
                <span className="text-xs font-medium text-ink">Custom Port Forwards</span>
                <Button
                  variant="outline"
                  size="xs"
                  onClick={() =>
                    setCustomPorts((prev) => [
                      ...prev,
                      { name: `app-${prev.length + 1}`, protocol: "tcp", hostPort: 3000 + prev.length, guestPort: 3000 },
                    ])
                  }
                >
                  <Plus className="h-3 w-3" />
                  Add Port
                </Button>
              </div>
              {customPorts.map((cp, idx) => (
                <div key={idx} className="grid grid-cols-12 items-center gap-2">
                  <input
                    value={cp.name}
                    onChange={(e) =>
                      setCustomPorts((p) =>
                        p.map((item, i) => (i === idx ? { ...item, name: e.target.value } : item))
                      )
                    }
                    className="col-span-4 rounded border border-border bg-canvas px-2.5 py-1 font-mono text-xs"
                    placeholder="Rule name"
                  />
                  <input
                    type="number"
                    value={cp.hostPort}
                    onChange={(e) =>
                      setCustomPorts((p) =>
                        p.map((item, i) => (i === idx ? { ...item, hostPort: Number(e.target.value) } : item))
                      )
                    }
                    className="col-span-3 rounded border border-border bg-canvas px-2.5 py-1 font-mono text-xs"
                    placeholder="Host port"
                  />
                  <input
                    type="number"
                    value={cp.guestPort}
                    onChange={(e) =>
                      setCustomPorts((p) =>
                        p.map((item, i) => (i === idx ? { ...item, guestPort: Number(e.target.value) } : item))
                      )
                    }
                    className="col-span-3 rounded border border-border bg-canvas px-2.5 py-1 font-mono text-xs"
                    placeholder="Guest port"
                  />
                  <Button
                    variant="ghost"
                    size="xs"
                    className="col-span-2"
                    onClick={() => setCustomPorts((p) => p.filter((_, i) => i !== idx))}
                  >
                    <Trash2 className="h-3.5 w-3.5 text-status-danger" />
                  </Button>
                </div>
              ))}
            </div>

            {/* Optional Lab Networks */}
            <div className="grid grid-cols-1 gap-3 border-t border-border pt-4 sm:grid-cols-2">
              <label className="flex items-start gap-2.5 rounded-md border border-border bg-surface-elevated/30 p-3 text-xs cursor-pointer">
                <input
                  type="checkbox"
                  checked={hostOnlyEnabled}
                  onChange={(e) => setHostOnlyEnabled(e.target.checked)}
                  className="mt-0.5 accent-sky-500"
                />
                <div>
                  <div className="font-semibold text-ink">Enable Host-Only Adapter (NIC 2)</div>
                  <div className="mt-0.5 text-[11px] text-ink-secondary">
                    Attaches VirtualBox Host-Only Ethernet for direct local subnet communication.
                  </div>
                </div>
              </label>
              <div className="rounded-md border border-border bg-surface-elevated/30 p-3 text-xs">
                <label className="font-semibold text-ink">Internal Lab Network (Optional)</label>
                <input
                  value={internalNetwork}
                  onChange={(e) => setInternalNetwork(e.target.value)}
                  placeholder="e.g. cloudlab-vpc-1"
                  className="mt-1.5 w-full rounded border border-border bg-canvas px-2.5 py-1 font-mono text-xs text-ink"
                />
              </div>
            </div>

            <div className="flex items-start gap-2 rounded-md border border-border-strong bg-surface-elevated p-3 text-[11px] text-ink-secondary">
              <Network className="mt-0.5 h-4 w-4 shrink-0 text-brand-text" />
              <span>
                CloudLab assigns a simulated public IPv4 (RFC 5737 test range) for educational dashboards. Real connections from Windows always use <code className="font-mono">localhost:&lt;forwarded-port&gt;</code>.
              </span>
            </div>
          </div>
        )}

        {/* Step 6: Review & Create */}
        {step === 5 && (
          <div className="space-y-5">
            <h2 className="text-sm font-semibold text-ink">Review Droplet Configuration</h2>
            <div className="grid grid-cols-2 gap-3 text-xs">
              <SummaryRow label="Hostname" value={name.trim().toLowerCase()} mono />
              <SummaryRow
                label="Simulated Region"
                value={`${SIMULATED_REGIONS.find((r) => r.id === region)?.name ?? region} (${region.toUpperCase()}) — Simulated`}
              />
              <SummaryRow
                label="Operating System"
                value={osImages.find((i) => i.id === osImageId)?.name ?? osImageId}
              />
              <SummaryRow
                label="Local VM Allocation"
                value={`${vcpus} vCPU · ${(ramMb / 1024).toFixed(1)} GB RAM · ${diskGb} GB VDI`}
                mono
              />
              <SummaryRow
                label="SSH Access"
                value={`User: ${sshUser} · Key: ${authMode === "generate" ? "Auto-generated Ed25519" : authMode}`}
              />
              <SummaryRow
                label="Network"
                value={`VirtualBox NAT (127.0.0.1:${sshPort || "auto"} → 22, :${httpPort || "auto"} → 80)`}
                mono
              />
              <SummaryRow
                label="Simulated Cloud Cost"
                value={`$${simCost.toFixed(2)}/mo (Real cost: $0.00)`}
              />
              <SummaryRow
                label="Host Impact After Boot"
                value={
                  validation
                    ? `${validation.hostRamPercentAfter.toFixed(0)}% Host RAM · ${validation.hostCpuPercentAfter.toFixed(0)}% Host vCPUs`
                    : "Validated by desktop engine"
                }
              />
            </div>

            <div className="flex items-start gap-2.5 rounded-md border border-border-strong bg-surface-elevated p-3 text-xs text-ink-secondary">
              <CheckCircle2 className="mt-0.5 h-4 w-4 shrink-0 text-status-ok" />
              <span>
                Droplet status will advance through Image Verification → Disk Clone → Cloud-Init → Booting → Waiting for SSH, and will only become <strong>Running</strong> once real SSH authentication succeeds.
              </span>
            </div>
          </div>
        )}

        {/* Footer Controls */}
        <div className="mt-8 flex items-center justify-between border-t border-border pt-4">
          <Button
            variant="ghost"
            size="sm"
            disabled={step === 0}
            onClick={() => setStep((s) => Math.max(0, s - 1))}
          >
            <ArrowLeft className="h-3.5 w-3.5" />
            Previous
          </Button>
          {step < WIZARD_STEPS.length - 1 ? (
            <Button
              variant="primary"
              size="sm"
              disabled={step === 0 && !hostnameValid}
              onClick={() => setStep((s) => Math.min(WIZARD_STEPS.length - 1, s + 1))}
            >
              Continue
              <ArrowRight className="h-3.5 w-3.5" />
            </Button>
          ) : (
            <Button
              variant="primary"
              size="md"
              loading={submitting}
              disabled={!hostnameValid || (validation !== null && !validation.allowed)}
              onClick={() => void handleCreate()}
            >
              <Server className="h-4 w-4" />
              Create & Provision Droplet
            </Button>
          )}
        </div>
      </Card>
    </div>
  );
}

function SummaryRow({ label, value, mono }: { label: string; value: string; mono?: boolean }) {
  return (
    <div className="rounded-md border border-border bg-surface-elevated/30 px-3.5 py-2.5">
      <div className="text-[10px] font-medium uppercase tracking-wider text-ink-muted">{label}</div>
      <div className={cn("mt-1 text-ink", mono && "font-mono")}>{value}</div>
    </div>
  );
}
