import React from "react";
import { useNavigate } from "react-router-dom";
import {
  AlertTriangle,
  ArrowLeft,
  ArrowRight,
  CheckCircle2,
  Cpu,
  Download,
  ExternalLink,
  FolderOpen,
  HardDrive,
  RefreshCw,
  Server,
  ShieldCheck,
  Terminal,
  XCircle,
} from "lucide-react";
import { BrandLogo, Button, Card, cn, formatBytes } from "@/components/ui/primitives";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import { api, formatApiError } from "@/lib/tauri";

const STEPS = [
  "Welcome",
  "System Specs",
  "VirtualBox",
  "Virtualization",
  "Storage Paths",
  "Ubuntu Image",
  "First Droplet",
  "Ready",
];

export function OnboardingWizard() {
  const navigate = useNavigate();
  const {
    settings,
    diagnostics,
    cachedImages,
    imageProgress,
    refreshDiagnostics,
    updateSettings,
    pushToast,
  } = useCloudLabStore();

  const [step, setStep] = React.useState(0);
  const [vboxPath, setVboxPath] = React.useState(settings?.vboxManagePath ?? "");
  const [vmStorageDir, setVmStorageDir] = React.useState(settings?.vmStorageDir ?? "");
  const [imageCacheDir, setImageCacheDir] = React.useState(settings?.imageCacheDir ?? "");
  const [checking, setChecking] = React.useState(false);
  const [downloading, setDownloading] = React.useState(false);

  React.useEffect(() => {
    if (settings) {
      setVboxPath(settings.vboxManagePath);
      setVmStorageDir(settings.vmStorageDir);
      setImageCacheDir(settings.imageCacheDir);
    }
  }, [settings]);

  const handleSavePaths = async () => {
    if (!settings) return;
    try {
      await updateSettings({
        ...settings,
        vboxManagePath: vboxPath,
        vmStorageDir,
        imageCacheDir,
      });
      pushToast({ title: "Configuration saved", tone: "success" });
    } catch (err) {
      pushToast({
        title: "Invalid path configuration",
        description: formatApiError(err),
        tone: "error",
      });
    }
  };

  const handleRecheck = async () => {
    setChecking(true);
    if (settings && vboxPath !== settings.vboxManagePath) {
      await handleSavePaths();
    }
    await refreshDiagnostics();
    setChecking(false);
  };

  const handleDownloadUbuntu = async () => {
    setDownloading(true);
    try {
      await api.downloadOsImage("ubuntu-24.04");
      pushToast({
        title: "Ubuntu 24.04 LTS verified and cached",
        description: "SHA-256 matched official Canonical checksums.",
        tone: "success",
      });
    } catch (err) {
      pushToast({
        title: "Image download failed",
        description: formatApiError(err),
        tone: "error",
      });
    } finally {
      setDownloading(false);
    }
  };

  const completeOnboarding = async (targetRoute: string) => {
    if (settings) {
      try {
        await updateSettings({
          ...settings,
          vboxManagePath: vboxPath,
          vmStorageDir,
          imageCacheDir,
          onboardingCompleted: true,
        });
      } catch {
        // continue
      }
    }
    navigate(targetRoute);
  };

  const progress2404 = imageProgress["ubuntu-24.04"];
  const hasUbuntu2404 = cachedImages.some((i) => i.id === "ubuntu-24.04");

  return (
    <div className="flex min-h-screen flex-col items-center justify-center bg-canvas px-6 py-10 text-ink">
      <div className="w-full max-w-3xl">
        <div className="mb-6 flex items-center justify-between">
          <BrandLogo />
          <button
            onClick={() => void completeOnboarding("/")}
            className="text-xs text-ink-muted hover:text-ink"
          >
            Skip setup for now
          </button>
        </div>

        {/* Step Indicator */}
        <div className="mb-6 grid grid-cols-8 gap-1.5">
          {STEPS.map((label, idx) => (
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
                  "mt-1.5 truncate text-[10px] font-medium",
                  idx === step ? "text-ink" : "text-ink-muted"
                )}
              >
                {idx + 1}. {label}
              </div>
            </button>
          ))}
        </div>

        <Card className="p-6">
          {step === 0 && (
            <div className="space-y-4">
              <div className="inline-flex items-center gap-2 rounded border border-brand/30 bg-brand-subtle px-2.5 py-1 text-[11px] font-medium text-brand">
                <Server className="h-3.5 w-3.5" />
                First-Run Setup Wizard
              </div>
              <h1 className="text-2xl font-semibold tracking-tight text-ink">
                Welcome to CloudLab
              </h1>
              <p className="text-sm leading-relaxed text-ink-secondary">
                Practice real server administration and application deployment using virtual
                machines running on your computer. No cloud billing required.
              </p>
              <div className="grid grid-cols-3 gap-3 pt-2">
                {[
                  {
                    icon: Server,
                    title: "Real Ubuntu VMs",
                    body: "Every Droplet runs locally in Oracle VirtualBox using official Ubuntu Server LTS cloud images.",
                  },
                  {
                    icon: Terminal,
                    title: "Real SSH Shell",
                    body: "Full interactive xterm.js SSH sessions executing exclusively inside your Linux VMs.",
                  },
                  {
                    icon: ShieldCheck,
                    title: "Safe Host Guardrails",
                    body: "Validates CPU, RAM, and disk limits before allocating resources so Windows stays stable.",
                  },
                ].map((f) => (
                  <div
                    key={f.title}
                    className="rounded-md border border-border bg-surface-elevated/50 p-3.5"
                  >
                    <f.icon className="h-4 w-4 text-brand" />
                    <div className="mt-2 text-xs font-semibold text-ink">{f.title}</div>
                    <p className="mt-1 text-[11px] leading-relaxed text-ink-secondary">
                      {f.body}
                    </p>
                  </div>
                ))}
              </div>
            </div>
          )}

          {step === 1 && (
            <div className="space-y-4">
              <div className="flex items-center justify-between">
                <div>
                  <h2 className="text-lg font-semibold text-ink">System Specifications</h2>
                  <p className="mt-0.5 text-xs text-ink-secondary">
                    Detected local Windows hardware to compute safe VM allocation limits.
                  </p>
                </div>
                <Button variant="secondary" size="xs" onClick={handleRecheck} loading={checking}>
                  <RefreshCw className="h-3 w-3" />
                  Refresh
                </Button>
              </div>
              <div className="grid grid-cols-2 gap-3">
                <SpecBox
                  icon={<Cpu className="h-4 w-4 text-brand" />}
                  label="Processor"
                  value={diagnostics?.host.cpuBrand ?? "Desktop runtime required"}
                  sub={
                    diagnostics
                      ? `${diagnostics.host.physicalCores} cores / ${diagnostics.host.logicalCpus} logical threads`
                      : "—"
                  }
                />
                <SpecBox
                  icon={<Server className="h-4 w-4 text-brand" />}
                  label="Host Memory"
                  value={
                    diagnostics
                      ? `${(diagnostics.host.totalRamMb / 1024).toFixed(1)} GB Total`
                      : "—"
                  }
                  sub={
                    diagnostics
                      ? `${(diagnostics.host.availableRamMb / 1024).toFixed(1)} GB currently free`
                      : "—"
                  }
                />
                <SpecBox
                  icon={<HardDrive className="h-4 w-4 text-brand" />}
                  label="Storage Free"
                  value={diagnostics ? `${diagnostics.host.availableDiskGb} GB Free` : "—"}
                  sub={diagnostics ? `of ${diagnostics.host.totalDiskGb} GB total` : "—"}
                />
                <SpecBox
                  icon={<ShieldCheck className="h-4 w-4 text-status-ok" />}
                  label="Recommended Max Active VMs"
                  value={diagnostics ? `${diagnostics.host.recommendedMaxVms} Concurrent VMs` : "—"}
                  sub="Leaves headroom for Windows & desktop apps"
                />
              </div>
            </div>
          )}

          {step === 2 && (
            <div className="space-y-4">
              <h2 className="text-lg font-semibold text-ink">Oracle VirtualBox Detection</h2>
              <p className="text-xs text-ink-secondary">
                CloudLab uses VirtualBox&apos;s <code className="font-mono text-ink">VBoxManage</code> CLI as its real local virtualization engine. CloudLab never installs VirtualBox silently.
              </p>

              {diagnostics?.vbox.installed ? (
                <div className="flex items-start gap-3 rounded-md border border-border-strong bg-surface-elevated p-3.5">
                  <CheckCircle2 className="mt-0.5 h-4 w-4 shrink-0 text-status-ok" />
                  <div className="text-xs">
                    <div className="font-semibold text-status-ok">
                      VirtualBox {diagnostics.vbox.version} detected
                    </div>
                    <div className="mt-0.5 font-mono text-[11px] text-ink-secondary">
                      {diagnostics.vbox.vboxManagePath}
                    </div>
                  </div>
                </div>
              ) : (
                <div className="space-y-3 rounded-md border border-border-strong bg-surface-elevated p-4 text-xs">
                  <div className="flex items-center gap-2 font-semibold text-status-warn">
                    <XCircle className="h-4 w-4" />
                    VirtualBox not detected at default paths
                  </div>
                  <ol className="list-decimal space-y-1 pl-4 text-ink-secondary">
                    <li>Download the official Oracle VirtualBox Windows host installer.</li>
                    <li>Run the installer with default networking components enabled.</li>
                    <li>Click Re-check below or specify a custom VBoxManage.exe path.</li>
                  </ol>
                  <Button
                    variant="outline"
                    size="xs"
                    onClick={() => void api.openExternalUrl("https://www.virtualbox.org/wiki/Downloads")}
                  >
                    <ExternalLink className="h-3 w-3" />
                    Open Official VirtualBox Downloads
                  </Button>
                </div>
              )}

              <div>
                <label className="block text-xs font-medium text-ink-secondary">
                  VBoxManage Executable Path (optional manual override)
                </label>
                <div className="mt-1.5 flex gap-2">
                  <input
                    value={vboxPath}
                    onChange={(e) => setVboxPath(e.target.value)}
                    placeholder="C:\Program Files\Oracle\VirtualBox\VBoxManage.exe"
                    className="flex-1 rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs text-ink focus:border-brand focus:outline-none"
                  />
                  <Button variant="secondary" size="sm" onClick={handleRecheck} loading={checking}>
                    Re-check
                  </Button>
                </div>
              </div>
            </div>
          )}

          {step === 3 && (
            <div className="space-y-4">
              <h2 className="text-lg font-semibold text-ink">Hardware Virtualization Check</h2>
              <p className="text-xs text-ink-secondary">
                Running 64-bit Ubuntu Server VMs smoothly requires Intel VT-x or AMD-V hardware virtualization.
              </p>
              <div className="grid grid-cols-2 gap-3">
                <div className="rounded-md border border-border bg-surface-elevated/50 p-3.5">
                  <div className="text-[11px] text-ink-muted">VT-x / AMD-V Support</div>
                  <div className="mt-1 flex items-center gap-2 text-sm font-semibold">
                    {diagnostics?.vbox.hwVirtualizationSupported ? (
                      <>
                        <CheckCircle2 className="h-4 w-4 text-status-ok" />
                        <span className="text-status-ok">Enabled</span>
                      </>
                    ) : (
                      <>
                        <AlertTriangle className="h-4 w-4 text-status-warn" />
                        <span className="text-status-warn">Check BIOS / Hyper-V</span>
                      </>
                    )}
                  </div>
                </div>
                <div className="rounded-md border border-border bg-surface-elevated/50 p-3.5">
                  <div className="text-[11px] text-ink-muted">Host-Only Network Adapters</div>
                  <div className="mt-1 text-sm font-semibold text-ink">
                    {diagnostics?.vbox.hostOnlyAdapters.length ?? 0} detected
                  </div>
                </div>
              </div>
              <div className="rounded-md border border-border bg-canvas p-3.5 text-xs leading-relaxed text-ink-secondary">
                <div className="font-semibold text-ink">Windows Virtualization & Hyper-V Note</div>
                <p className="mt-1">
                  If VM boot is slow or VirtualBox reports VT-x/AMD-V errors: enable{" "}
                  <strong className="text-ink">SVM Mode (AMD)</strong> or{" "}
                  <strong className="text-ink">Intel Virtualization Technology</strong> in BIOS/UEFI.
                  On Windows 11 with WSL2 or Core Isolation (Memory Integrity) enabled, VirtualBox uses the Windows Hypervisor Platform (NEM) automatically, which works for Ubuntu Server but may boot slightly slower than native VT-x.
                </p>
              </div>
            </div>
          )}

          {step === 4 && (
            <div className="space-y-4">
              <h2 className="text-lg font-semibold text-ink">Local VM Storage & Image Cache</h2>
              <p className="text-xs text-ink-secondary">
                Choose where CloudLab stores VirtualBox virtual disks and verified Ubuntu Server base images.
              </p>
              <div className="space-y-3">
                <div>
                  <label className="block text-xs font-medium text-ink-secondary">
                    Virtual Machine Storage Directory
                  </label>
                  <input
                    value={vmStorageDir}
                    onChange={(e) => setVmStorageDir(e.target.value)}
                    className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs text-ink focus:border-brand focus:outline-none"
                  />
                </div>
                <div>
                  <label className="block text-xs font-medium text-ink-secondary">
                    Ubuntu Cloud Image Cache Directory
                  </label>
                  <input
                    value={imageCacheDir}
                    onChange={(e) => setImageCacheDir(e.target.value)}
                    className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs text-ink focus:border-brand focus:outline-none"
                  />
                </div>
                <Button variant="secondary" size="sm" onClick={handleSavePaths}>
                  <FolderOpen className="h-3.5 w-3.5" />
                  Save Storage Paths
                </Button>
              </div>
            </div>
          )}

          {step === 5 && (
            <div className="space-y-4">
              <h2 className="text-lg font-semibold text-ink">Download Official Ubuntu 24.04 LTS Image</h2>
              <p className="text-xs text-ink-secondary">
                CloudLab downloads Canonical&apos;s official Ubuntu Server 24.04 LTS cloud image (~620 MB), verifies its SHA-256 digest against official <code className="font-mono text-ink">SHA256SUMS</code>, and caches a reusable base VDI so future Droplets spin up in under a minute.
              </p>

              {hasUbuntu2404 ? (
                <div className="flex items-center gap-3 rounded-md border border-border-strong bg-surface-elevated p-4 text-xs text-status-ok">
                  <CheckCircle2 className="h-4 w-4 shrink-0" />
                  <div>
                    Ubuntu Server 24.04 LTS base image is verified and cached locally.
                  </div>
                </div>
              ) : (
                <div className="rounded-md border border-border bg-surface-elevated/40 p-4 space-y-3">
                  <div className="flex items-center justify-between">
                    <div>
                      <div className="text-xs font-semibold text-ink">
                        Ubuntu Server 24.04 LTS (Noble Numbat) — amd64
                      </div>
                      <div className="mt-0.5 text-[11px] text-ink-muted">
                        Official Canonical Cloud Image · ~620 MB download
                      </div>
                    </div>
                    <Button
                      variant="primary"
                      size="sm"
                      onClick={handleDownloadUbuntu}
                      loading={downloading}
                    >
                      <Download className="h-3.5 w-3.5" />
                      Download & Verify
                    </Button>
                  </div>
                  {progress2404 && (
                    <div className="space-y-1.5">
                      <div className="flex justify-between text-[11px] text-ink-secondary">
                        <span>{progress2404.message}</span>
                        <span className="font-mono tabular-nums">
                          {progress2404.percent.toFixed(0)}%
                        </span>
                      </div>
                      <div className="h-1.5 w-full overflow-hidden rounded-full bg-canvas">
                        <div
                          className="h-full bg-brand transition-all"
                          style={{ width: `${progress2404.percent}%` }}
                        />
                      </div>
                      {progress2404.totalBytes > 0 && (
                        <div className="text-[10px] font-mono text-ink-muted">
                          {formatBytes(progress2404.downloadedBytes)} /{" "}
                          {formatBytes(progress2404.totalBytes)}
                        </div>
                      )}
                    </div>
                  )}
                </div>
              )}
              <p className="text-[11px] text-ink-muted">
                You can also skip this step — CloudLab will download the image automatically when you create your first Droplet.
              </p>
            </div>
          )}

          {step === 6 && (
            <div className="space-y-4">
              <h2 className="text-lg font-semibold text-ink">Create Your First Droplet</h2>
              <p className="text-xs leading-relaxed text-ink-secondary">
                Your local environment is configured. When you create your first Ubuntu Droplet, CloudLab automatically generates an Ed25519 SSH key, builds a cloud-init seed ISO, configures localhost port forwarding (SSH 2222, HTTP 8080, HTTPS 8443), boots Ubuntu inside VirtualBox, and waits until real SSH authentication succeeds.
              </p>
              <div className="flex gap-2.5 pt-2">
                <Button variant="primary" onClick={() => void completeOnboarding("/droplets/new")}>
                  <Server className="h-4 w-4" />
                  Launch Create Droplet Wizard
                </Button>
                <Button variant="secondary" onClick={() => setStep(7)}>
                  Continue to Intro
                </Button>
              </div>
            </div>
          )}

          {step === 7 && (
            <div className="space-y-4">
              <h2 className="text-lg font-semibold text-ink">You&apos;re Ready to Practice</h2>
              <p className="text-xs leading-relaxed text-ink-secondary">
                Start with the <strong className="text-ink">Deploy Your First Website</strong> challenge in Learning Lab: spin up an Ubuntu Droplet, connect through the real SSH Terminal, install Nginx, customize your site, and open it in your Windows browser at <code className="font-mono text-brand">http://localhost:8080</code>.
              </p>
              <div className="flex gap-2.5 pt-2">
                <Button variant="primary" onClick={() => void completeOnboarding("/")}>
                  Open Dashboard
                </Button>
                <Button variant="outline" onClick={() => void completeOnboarding("/learning")}>
                  Start Beginner Challenge
                </Button>
              </div>
            </div>
          )}

          {/* Footer Navigation */}
          <div className="mt-8 flex items-center justify-between border-t border-border pt-4">
            <Button
              variant="ghost"
              size="sm"
              disabled={step === 0}
              onClick={() => setStep((s) => Math.max(0, s - 1))}
            >
              <ArrowLeft className="h-3.5 w-3.5" />
              Back
            </Button>
            {step < STEPS.length - 1 ? (
              <Button
                variant="primary"
                size="sm"
                onClick={() => setStep((s) => Math.min(STEPS.length - 1, s + 1))}
              >
                Next
                <ArrowRight className="h-3.5 w-3.5" />
              </Button>
            ) : (
              <Button variant="primary" size="sm" onClick={() => void completeOnboarding("/")}>
                Finish Setup
              </Button>
            )}
          </div>
        </Card>
      </div>
    </div>
  );
}

function SpecBox({
  icon,
  label,
  value,
  sub,
}: {
  icon: React.ReactNode;
  label: string;
  value: string;
  sub: string;
}) {
  return (
    <div className="rounded-md border border-border bg-surface-elevated/40 p-3.5">
      <div className="flex items-center gap-2 text-[11px] text-ink-muted">
        {icon}
        {label}
      </div>
      <div className="mt-1.5 truncate text-sm font-semibold text-ink">{value}</div>
      <div className="mt-0.5 text-[11px] text-ink-secondary">{sub}</div>
    </div>
  );
}
