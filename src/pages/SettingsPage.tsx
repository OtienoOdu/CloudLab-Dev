import React from "react";
import { useNavigate } from "react-router-dom";
import {
  Bell,
  CheckCircle2,
  Copy,
  Download,
  ExternalLink,
  Heart,
  KeyRound,
  Minus,
  Plus,
  RefreshCw,
  RotateCcw,
  Save,
  ShieldCheck,
  Trash2,
} from "lucide-react";
import { Button, Card, cn, formatBytes } from "@/components/ui/primitives";
import { Input } from "@/components/ui/input";
import { Progress } from "@/components/ui/progress";
import { Switch } from "@/components/ui/switch";
import { ChangelogRenderer } from "@/components/updates/UpdateDialog";
import { MobileCompanionSection } from "@/components/mobile/MobileCompanionSection";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import { api, events, formatApiError, isTauriRuntime } from "@/lib/tauri";
import type { AppSettings, OtaUpdateState } from "@/types/cloudlab";

export function SettingsPage() {
  const navigate = useNavigate();
  const {
    settings,
    osImages,
    cachedImages,
    sshKeys,
    imageProgress,
    updateSettings,
    refreshDiagnostics,
    refreshSshKeys,
    pushToast,
  } = useCloudLabStore();

  const [form, setForm] = React.useState<AppSettings | null>(settings);
  const [saving, setSaving] = React.useState(false);
  const [newKeyName, setNewKeyName] = React.useState("");
  const [importPubKey, setImportPubKey] = React.useState("");
  const [downloadingId, setDownloadingId] = React.useState<string | null>(null);
  const [checkingUpdate, setCheckingUpdate] = React.useState(false);
  const [installingUpdate, setInstallingUpdate] = React.useState(false);
  const [otaState, setOtaState] = React.useState<OtaUpdateState | null>(null);
  const [showChangelog, setShowChangelog] = React.useState(false);
  const [donationAmount, setDonationAmount] = React.useState<number>(10);
  const [customDonationInput, setCustomDonationInput] = React.useState<string>("10");

  React.useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    void api.getOtaState().then((st) => {
      if (active) setOtaState(st);
    }).catch(() => {});
    let unlisten: (() => void) | null = null;
    void events.onOtaUpdateState((st) => {
      if (active) setOtaState(st);
    }).then((fn) => {
      if (active) unlisten = fn;
      else fn();
    });
    return () => {
      active = false;
      if (unlisten) unlisten();
    };
  }, []);

  React.useEffect(() => {
    if (settings) setForm(settings);
  }, [settings]);

  if (!form) return null;

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    setSaving(true);
    try {
      await updateSettings(form);
      pushToast({ title: "Settings saved", tone: "success" });
    } catch (err) {
      pushToast({ title: "Save failed", description: formatApiError(err), tone: "error" });
    } finally {
      setSaving(false);
    }
  };

  const handleGenerateKey = async () => {
    if (!newKeyName.trim()) return;
    try {
      await api.generateSshKey(newKeyName.trim());
      setNewKeyName("");
      await refreshSshKeys();
      pushToast({
        title: "Generated Ed25519 SSH keypair",
        description: "Private key stored safely on host filesystem.",
        tone: "success",
      });
    } catch (err) {
      pushToast({ title: "Key generation failed", description: formatApiError(err), tone: "error" });
    }
  };

  const handleImportKey = async () => {
    if (!newKeyName.trim() || !importPubKey.trim()) return;
    try {
      await api.importSshKey(newKeyName.trim(), importPubKey.trim());
      setNewKeyName("");
      setImportPubKey("");
      await refreshSshKeys();
      pushToast({ title: "Imported SSH public key", tone: "success" });
    } catch (err) {
      pushToast({ title: "Key import failed", description: formatApiError(err), tone: "error" });
    }
  };

  const handleDownloadImage = async (imageId: string) => {
    setDownloadingId(imageId);
    try {
      await api.downloadOsImage(imageId);
      await refreshDiagnostics();
      pushToast({ title: "Image verified and cached", tone: "success" });
    } catch (err) {
      pushToast({ title: "Download failed", description: formatApiError(err), tone: "error" });
    } finally {
      setDownloadingId(null);
    }
  };

  return (
    <div className="mx-auto max-w-5xl space-y-6">
      <div className="flex items-center justify-between">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-ink">Settings</h1>
          <p className="mt-1 text-xs text-ink-secondary">
            Configure VirtualBox paths, local storage, host safety limits, Ubuntu image cache, and SSH keys.
          </p>
        </div>
        <Button variant="outline" size="sm" onClick={() => navigate("/onboarding")}>
          <RefreshCw className="h-3.5 w-3.5" />
          Open Setup Wizard
        </Button>
      </div>

      <form onSubmit={handleSave} className="space-y-5">
        {/* VirtualBox & Directories */}
        <Card className="p-5 space-y-4">
          <h2 className="text-xs font-semibold uppercase tracking-wider text-ink">
            VirtualBox & Storage Directories
          </h2>
          <div className="space-y-3 text-xs">
            <div>
              <label className="block text-ink-secondary">VBoxManage Executable Path</label>
              <input
                value={form.vboxManagePath}
                onChange={(e) => setForm({ ...form, vboxManagePath: e.target.value })}
                className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
              />
            </div>
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <div>
                <label className="block text-ink-secondary">VM Storage Directory</label>
                <input
                  value={form.vmStorageDir}
                  onChange={(e) => setForm({ ...form, vmStorageDir: e.target.value })}
                  className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                />
              </div>
              <div>
                <label className="block text-ink-secondary">Ubuntu Image Cache Directory</label>
                <input
                  value={form.imageCacheDir}
                  onChange={(e) => setForm({ ...form, imageCacheDir: e.target.value })}
                  className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                />
              </div>
            </div>
          </div>
        </Card>

        {/* Host Safety Resource Limits */}
        <Card className="p-5 space-y-4">
          <h2 className="text-xs font-semibold uppercase tracking-wider text-ink">
            Local Resource Guardrails
          </h2>
          <div className="grid grid-cols-2 gap-4 text-xs sm:grid-cols-4">
            <div>
              <label className="block text-ink-secondary">Max VM RAM (MB)</label>
              <input
                type="number"
                value={form.maxVmRamMb}
                onChange={(e) => setForm({ ...form, maxVmRamMb: Number(e.target.value) })}
                className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
              />
            </div>
            <div>
              <label className="block text-ink-secondary">Max VM vCPUs</label>
              <input
                type="number"
                value={form.maxVmCpus}
                onChange={(e) => setForm({ ...form, maxVmCpus: Number(e.target.value) })}
                className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
              />
            </div>
            <div>
              <label className="block text-ink-secondary">Max Disk (GB)</label>
              <input
                type="number"
                value={form.maxVmDiskGb}
                onChange={(e) => setForm({ ...form, maxVmDiskGb: Number(e.target.value) })}
                className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
              />
            </div>
            <div>
              <label className="block text-ink-secondary">Max Active VMs</label>
              <input
                type="number"
                value={form.maxActiveVms}
                onChange={(e) => setForm({ ...form, maxActiveVms: Number(e.target.value) })}
                className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
              />
            </div>
          </div>

          <div className="grid grid-cols-1 gap-4 border-t border-border pt-4 text-xs sm:grid-cols-3">
            <div>
              <label className="block text-ink-secondary">Monitoring Interval (sec)</label>
              <input
                type="number"
                min={5}
                max={120}
                value={form.monitoringIntervalSecs}
                onChange={(e) =>
                  setForm({ ...form, monitoringIntervalSecs: Number(e.target.value) })
                }
                className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
              />
            </div>
            <div>
              <label className="block text-ink-secondary">Terminal Font Size (px)</label>
              <input
                type="number"
                min={11}
                max={20}
                value={form.terminalFontSize}
                onChange={(e) => setForm({ ...form, terminalFontSize: Number(e.target.value) })}
                className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
              />
            </div>
            <div>
              <label className="block text-ink-secondary">Appearance Theme</label>
              <select
                value={form.theme}
                onChange={(e) => setForm({ ...form, theme: e.target.value })}
                className="mt-1 w-full rounded-md border border-border bg-canvas px-3 py-1.5 text-xs"
              >
                <option value="dark">Dark (Default)</option>
                <option value="light">Light</option>
              </select>
            </div>
          </div>

          {/* Desktop & Cross-Device OS Notifications */}
          <div className="border-t border-border pt-4 space-y-3 text-xs">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Bell className="h-3.5 w-3.5 text-brand-text" />
                <div>
                  <div className="font-semibold text-ink">
                    OS Notifications &amp; Sound (Windows + Paired Mobile)
                  </div>
                  <div className="text-[11px] text-ink-muted">
                    Send native Windows Action Center banners with sound and real-time Android alerts for Droplets, deployments, tunnels, AI approvals, and errors.
                  </div>
                </div>
              </div>
              <Button
                variant="outline"
                size="xs"
                type="button"
                onClick={() => {
                  void api
                    .sendTestNotification()
                    .then(() =>
                      pushToast({
                        title: "Test notification sent",
                        description: "Check Windows Action Center and your paired phone.",
                        tone: "success",
                      })
                    )
                    .catch((e) =>
                      pushToast({
                        title: "Test notification failed",
                        description: formatApiError(e),
                        tone: "error",
                      })
                    );
                }}
              >
                <Bell className="h-3 w-3" />
                Test Notification
              </Button>
            </div>
            <div className="grid grid-cols-1 gap-3 sm:grid-cols-3 rounded-md border border-border bg-canvas p-3">
              <div className="flex items-center justify-between gap-2 text-ink">
                <span>Windows OS Notifications</span>
                <Switch
                  checked={form.notificationsEnabled ?? true}
                  onCheckedChange={(checked) => {
                    const next = { ...form, notificationsEnabled: checked };
                    setForm(next);
                    void updateSettings(next);
                  }}
                />
              </div>
              <div className="flex items-center justify-between gap-2 text-ink">
                <span>Play Notification Sound</span>
                <Switch
                  checked={form.notificationSoundEnabled ?? true}
                  onCheckedChange={(checked) => {
                    const next = { ...form, notificationSoundEnabled: checked };
                    setForm(next);
                    void updateSettings(next);
                  }}
                />
              </div>
              <div className="flex items-center justify-between gap-2 text-ink">
                <span>Only when unfocused</span>
                <Switch
                  checked={form.notifyOnlyWhenUnfocused ?? false}
                  onCheckedChange={(checked) => {
                    const next = { ...form, notifyOnlyWhenUnfocused: checked };
                    setForm(next);
                    void updateSettings(next);
                  }}
                />
              </div>
            </div>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-3 pt-2">
            <label className="flex items-center gap-2 text-xs text-ink-secondary">
              <input
                type="checkbox"
                checked={form.autoCleanupFailed}
                onChange={(e) => setForm({ ...form, autoCleanupFailed: e.target.checked })}
                className="accent-sky-500"
              />
              Automatically delete partial VirtualBox VMs on failed provisioning
            </label>
            <Button variant="primary" size="sm" type="submit" loading={saving}>
              <Save className="h-3.5 w-3.5" />
              Save Settings
            </Button>
          </div>
        </Card>
      </form>

      {/* Ubuntu Image Cache */}
      <Card className="p-5 space-y-3">
        <h2 className="text-xs font-semibold uppercase tracking-wider text-ink">
          Ubuntu Cloud Image Cache
        </h2>
        <div className="divide-y divide-border">
          {osImages.map((img) => {
            const cached = cachedImages.find((c) => c.id === img.id);
            const prog = imageProgress[img.id];
            return (
              <div key={img.id} className="flex flex-wrap items-center justify-between gap-3 py-3 text-xs">
                <div>
                  <div className="font-semibold text-ink">{img.name}</div>
                  <div className="font-mono text-[11px] text-ink-muted">
                    {cached
                      ? `Cached & SHA-256 Verified · ${formatBytes(cached.sizeBytes)}`
                      : `Not cached (~${img.approxSizeMb} MB download)`}
                  </div>
                  {prog && prog.stage !== "ready" && (
                    <div className="mt-1 text-[11px] text-brand">
                      {prog.message} ({prog.percent.toFixed(0)}%)
                    </div>
                  )}
                </div>
                <div className="flex gap-2">
                  {cached ? (
                    <Button
                      variant="ghost"
                      size="xs"
                      onClick={() =>
                        void api.deleteCachedImage(img.id).then(() => refreshDiagnostics())
                      }
                    >
                      <Trash2 className="h-3.5 w-3.5 text-status-danger" />
                      Purge Cache
                    </Button>
                  ) : (
                    <Button
                      variant="secondary"
                      size="xs"
                      loading={downloadingId === img.id}
                      onClick={() => void handleDownloadImage(img.id)}
                    >
                      <Download className="h-3 w-3" />
                      Download & Verify
                    </Button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      </Card>

      {/* SSH Key Vault */}
      <Card className="p-5 space-y-4">
        <div className="flex items-center gap-2">
          <KeyRound className="h-4 w-4 text-brand" />
          <h2 className="text-xs font-semibold uppercase tracking-wider text-ink">
            SSH Key Management
          </h2>
        </div>

        <div className="grid grid-cols-12 gap-2 text-xs">
          <input
            value={newKeyName}
            onChange={(e) => setNewKeyName(e.target.value)}
            placeholder="Key name (e.g. dev-ed25519)"
            className="col-span-4 rounded-md border border-border bg-canvas px-3 py-1.5 text-xs"
          />
          <input
            value={importPubKey}
            onChange={(e) => setImportPubKey(e.target.value)}
            placeholder="Optional: paste public key to import instead of generating"
            className="col-span-5 rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
          />
          <Button
            variant="primary"
            size="sm"
            className="col-span-3"
            onClick={() =>
              void (importPubKey.trim() ? handleImportKey() : handleGenerateKey())
            }
          >
            <Plus className="h-3.5 w-3.5" />
            {importPubKey.trim() ? "Import Key" : "Generate Ed25519"}
          </Button>
        </div>

        <div className="divide-y divide-border">
          {sshKeys.length === 0 ? (
            <p className="text-xs text-ink-muted">No SSH keys stored yet.</p>
          ) : (
            sshKeys.map((k) => (
              <div key={k.id} className="flex items-center justify-between py-2.5 text-xs">
                <div>
                  <div className="font-semibold text-ink">
                    {k.name}{" "}
                    <span className="ml-1.5 rounded bg-surface-elevated px-1.5 py-0.5 text-[10px] text-ink-muted">
                      {k.managedPrivateKey ? "Managed Private Key" : "Public Key Only"}
                    </span>
                  </div>
                  <div className="font-mono text-[11px] text-ink-muted">{k.fingerprint}</div>
                </div>
                <div className="flex gap-1.5">
                  <Button
                    variant="ghost"
                    size="xs"
                    onClick={() => {
                      void navigator.clipboard.writeText(k.publicKey);
                      pushToast({ title: "Copied public key", tone: "info" });
                    }}
                  >
                    <Copy className="h-3.5 w-3.5" />
                  </Button>
                  <Button
                    variant="ghost"
                    size="xs"
                    onClick={() =>
                      void api.deleteSshKey(k.id).then(() => refreshSshKeys())
                    }
                  >
                    <Trash2 className="h-3.5 w-3.5 text-status-danger" />
                  </Button>
                </div>
              </div>
            ))
          )}
        </div>
      </Card>

      {/* Software Updates (OTA) & About */}
      <Card className="p-5 text-xs text-ink-secondary space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <div className="font-semibold text-ink">
              Software Updates (OTA) — CloudLab v{otaState?.currentVersion ?? "1.6.0"}
            </div>
            <div className="mt-0.5 text-[11px] text-ink-muted">
              Automatically checks <code className="font-mono">OtienoOdu/CloudLab</code> GitHub Releases with Ed25519 signature verification and in-place passive upgrades.
            </div>
          </div>
          <div className="flex items-center gap-2">
            <Button
              variant="outline"
              size="xs"
              loading={checkingUpdate || otaState?.status === "checking"}
              disabled={otaState?.status === "downloading" || installingUpdate}
              onClick={() => {
                setCheckingUpdate(true);
                void api
                  .checkForOtaUpdate()
                  .then((info) => {
                    setOtaState(info);
                    if (info.changelog) setShowChangelog(true);
                    const hasNewer =
                      info.status === "available" ||
                      info.status === "downloading" ||
                      info.status === "ready";
                    pushToast({
                      title: hasNewer && info.latestVersion
                        ? `CloudLab v${info.latestVersion} is available`
                        : `You are up to date (v${info.currentVersion})`,
                      tone: hasNewer ? "info" : "success",
                    });
                  })
                  .catch((e) =>
                    pushToast({ title: "Update check failed", description: formatApiError(e), tone: "error" })
                  )
                  .finally(() => setCheckingUpdate(false));
              }}
            >
              <RefreshCw className="h-3 w-3" />
              Check for Updates
            </Button>
            <Button
              variant="ghost"
              size="xs"
              onClick={() => void api.openExternalUrl("https://github.com/OtienoOdu/CloudLab/releases")}
            >
              <ExternalLink className="h-3 w-3" />
              GitHub Releases
            </Button>
          </div>
        </div>

        {/* Auto-Update Preferences */}
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 rounded-md border border-border bg-canvas p-3.5">
          <div className="flex items-center justify-between gap-3 text-ink">
            <span>Auto-check updates on launch &amp; every 6 hours</span>
            <Switch
              checked={form.autoCheckUpdates ?? true}
              onCheckedChange={(checked) => {
                const next = { ...form, autoCheckUpdates: checked };
                setForm(next);
                void updateSettings(next);
              }}
            />
          </div>
          <div className="flex items-center justify-between gap-3 text-ink">
            <span>Auto-download Ed25519-signed updates in background</span>
            <Switch
              checked={form.autoDownloadUpdates ?? true}
              onCheckedChange={(checked) => {
                const next = { ...form, autoDownloadUpdates: checked };
                setForm(next);
                void updateSettings(next);
              }}
            />
          </div>
        </div>

        {/* Live OTA Update Status Box */}
        {otaState && otaState.status !== "idle" && (
          <div className="rounded border border-border-strong bg-canvas p-3.5 space-y-3 text-ink">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                {otaState.status === "ready" || otaState.status === "up_to_date" ? (
                  <CheckCircle2 className="h-4 w-4 text-status-ok shrink-0" />
                ) : (
                  <ShieldCheck className="h-4 w-4 text-ink-secondary shrink-0" />
                )}
                <span className="font-medium">
                  {otaState.status === "checking" && "Checking GitHub Releases for updates..."}
                  {otaState.status === "up_to_date" &&
                    `CloudLab v${otaState.currentVersion} is the latest official release.`}
                  {otaState.status === "available" &&
                    `CloudLab v${otaState.latestVersion ?? ""} is available${
                      otaState.otaSigned ? " (Ed25519 Verified OTA)" : " (Manual GitHub Release)"
                    }.`}
                  {otaState.status === "downloading" &&
                    `Downloading CloudLab v${otaState.latestVersion ?? ""} (${otaState.percent.toFixed(0)}%)...`}
                  {otaState.status === "ready" &&
                    `CloudLab v${otaState.latestVersion ?? ""} downloaded & verified — ready to install.`}
                  {otaState.status === "installing" && "Launching updater and restarting CloudLab..."}
                  {otaState.status === "error" && (otaState.error ?? "Update error")}
                </span>
              </div>
              <div className="flex items-center gap-2">
                {otaState.changelog && (
                  <Button
                    variant="ghost"
                    size="xs"
                    onClick={() => setShowChangelog((v) => !v)}
                  >
                    {showChangelog ? "Hide Changelog" : "View Changelog"}
                  </Button>
                )}
                {otaState.status === "available" && otaState.otaSigned && (
                  <Button
                    variant="primary"
                    size="xs"
                    onClick={() =>
                      void api
                        .downloadOtaUpdate()
                        .then(setOtaState)
                        .catch((e) =>
                          pushToast({ title: "Download failed", description: formatApiError(e), tone: "error" })
                        )
                    }
                  >
                    <Download className="h-3 w-3" />
                    Download
                  </Button>
                )}
                {otaState.status === "available" && !otaState.otaSigned && (
                  <Button
                    variant="primary"
                    size="xs"
                    onClick={() => void api.openExternalUrl(otaState.releaseUrl)}
                  >
                    <ExternalLink className="h-3 w-3" />
                    Download Release
                  </Button>
                )}
                {otaState.status === "ready" && (
                  <Button
                    variant="primary"
                    size="xs"
                    loading={installingUpdate}
                    onClick={() => {
                      setInstallingUpdate(true);
                      void api
                        .installOtaUpdate(Boolean(otaState.activeTasksWarning))
                        .catch((e) => {
                          setInstallingUpdate(false);
                          pushToast({ title: "Install failed", description: formatApiError(e), tone: "error" });
                        });
                    }}
                  >
                    <RotateCcw className="h-3 w-3" />
                    Install & Restart
                  </Button>
                )}
              </div>
            </div>

            {otaState.status === "downloading" && (
              <div className="space-y-1">
                <div className="flex justify-between font-mono text-[11px] text-ink-muted">
                  <span>{formatBytes(otaState.downloadedBytes)}</span>
                  <span>
                    {otaState.totalBytes ? formatBytes(otaState.totalBytes) : "Streaming"} ({otaState.percent.toFixed(0)}%)
                  </span>
                </div>
                <Progress value={Math.max(4, otaState.percent)} />
              </div>
            )}

            {otaState.activeTasksWarning && (
              <div className="text-[11px] text-amber-500">{otaState.activeTasksWarning}</div>
            )}

            {showChangelog && otaState.changelog && (
              <div className="max-h-64 overflow-y-auto rounded border border-border bg-surface p-3">
                <ChangelogRenderer markdown={otaState.changelog} />
              </div>
            )}
          </div>
        )}

        <p>
          CloudLab is an independent native desktop cloud infrastructure platform built with Tauri 2, Rust, React, TypeScript, and xterm.js.
        </p>
        <p className="text-[11px] text-ink-muted">
          CloudLab is not affiliated with, endorsed by, or an official product of DigitalOcean, Oracle Corporation, Canonical Ltd., or Cloudflare.
        </p>
      </Card>

      {/* Mobile Companion Remote Access */}
      <MobileCompanionSection />

      {/* Support & Donate to CloudLab (Final Section) */}
      <Card className="p-5 text-xs space-y-4">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="flex items-start gap-2.5">
            <div className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-md border border-brand/40 bg-brand-subtle text-brand-text">
              <Heart className="h-4 w-4" />
            </div>
            <div>
              <h2 className="text-sm font-semibold text-ink">Support CloudLab Development</h2>
              <p className="mt-0.5 text-xs text-ink-secondary">
                CloudLab is free and open source. If it saves you cloud bills or helps you learn and stage projects faster, consider supporting ongoing development.
              </p>
            </div>
          </div>
          <span className="rounded border border-border-strong bg-surface-elevated px-2 py-1 font-mono text-[11px] text-ink-secondary">
            PayPal · ooduor20@gmail.com
          </span>
        </div>

        {/* Predefined Amounts starting from $5 */}
        <div className="space-y-2">
          <div className="text-[11px] font-medium text-ink-secondary">Choose a predefined amount (USD)</div>
          <div className="grid grid-cols-5 gap-2">
            {[5, 10, 25, 50, 100].map((preset) => {
              const selected = donationAmount === preset;
              return (
                <button
                  key={preset}
                  type="button"
                  onClick={() => {
                    setDonationAmount(preset);
                    setCustomDonationInput(String(preset));
                  }}
                  className={cn(
                    "h-9 rounded-md border font-mono text-xs font-semibold transition-colors",
                    selected
                      ? "border-brand bg-brand-subtle text-ink"
                      : "border-border-strong bg-canvas text-ink-secondary hover:border-brand/60 hover:text-ink"
                  )}
                >
                  ${preset}
                </button>
              );
            })}
          </div>
        </div>

        {/* Custom Amount Adjuster */}
        <div className="rounded-md border border-border bg-canvas p-3.5 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <div className="font-medium text-ink">Custom Amount</div>
              <div className="text-[11px] text-ink-muted">
                Use the slider, step buttons, or type any custom USD amount.
              </div>
            </div>
            <div className="flex items-center gap-1.5">
              <Button
                variant="outline"
                size="icon"
                type="button"
                aria-label="Decrease donation amount"
                onClick={() => {
                  const next = Math.max(1, Number((donationAmount - 5).toFixed(2)));
                  setDonationAmount(next);
                  setCustomDonationInput(String(next));
                }}
              >
                <Minus className="h-3.5 w-3.5" />
              </Button>
              <div className="relative w-28">
                <span className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 font-mono text-xs text-ink-muted">
                  $
                </span>
                <Input
                  type="number"
                  min={1}
                  max={10000}
                  step="any"
                  value={customDonationInput}
                  onChange={(e) => {
                    const raw = e.target.value;
                    setCustomDonationInput(raw);
                    const parsed = parseFloat(raw);
                    if (!Number.isNaN(parsed) && parsed >= 1) {
                      setDonationAmount(Math.min(10000, parsed));
                    }
                  }}
                  onBlur={() => {
                    const parsed = parseFloat(customDonationInput);
                    const safe =
                      Number.isNaN(parsed) || parsed < 1
                        ? 5
                        : Math.min(10000, Math.round(parsed * 100) / 100);
                    setDonationAmount(safe);
                    setCustomDonationInput(String(safe));
                  }}
                  className="pl-6 text-right font-mono font-semibold"
                />
              </div>
              <Button
                variant="outline"
                size="icon"
                type="button"
                aria-label="Increase donation amount"
                onClick={() => {
                  const next = Math.min(10000, Number((donationAmount + 5).toFixed(2)));
                  setDonationAmount(next);
                  setCustomDonationInput(String(next));
                }}
              >
                <Plus className="h-3.5 w-3.5" />
              </Button>
            </div>
          </div>

          <div className="space-y-1">
            <input
              type="range"
              min={5}
              max={200}
              step={5}
              value={Math.min(200, Math.max(5, Math.round(donationAmount / 5) * 5))}
              onChange={(e) => {
                const v = Number(e.target.value);
                setDonationAmount(v);
                setCustomDonationInput(String(v));
              }}
              className="w-full accent-violet-500"
            />
            <div className="flex justify-between font-mono text-[10px] text-ink-muted">
              <span>$5</span>
              <span>$50</span>
              <span>$100</span>
              <span>$150</span>
              <span>$200+</span>
            </div>
          </div>
        </div>

        <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
          <Button
            variant="outline"
            size="sm"
            type="button"
            onClick={() => {
              void navigator.clipboard.writeText("ooduor20@gmail.com");
              pushToast({
                title: "Copied PayPal account",
                description: "ooduor20@gmail.com copied to clipboard.",
                tone: "info",
              });
            }}
          >
            <Copy className="h-3.5 w-3.5" />
            Copy PayPal Email
          </Button>
          <Button
            variant="primary"
            size="sm"
            type="button"
            onClick={() => {
              const safeAmount = Math.max(1, Math.round(donationAmount * 100) / 100);
              const url = `https://www.paypal.com/donate/?business=ooduor20%40gmail.com&amount=${encodeURIComponent(
                safeAmount.toFixed(2)
              )}&currency_code=USD&item_name=Support+CloudLab+Development`;
              void api.openExternalUrl(url);
            }}
          >
            <Heart className="h-3.5 w-3.5" />
            Donate ${donationAmount % 1 === 0 ? donationAmount : donationAmount.toFixed(2)} via PayPal
            <ExternalLink className="h-3.5 w-3.5" />
          </Button>
        </div>
      </Card>
    </div>
  );
}
