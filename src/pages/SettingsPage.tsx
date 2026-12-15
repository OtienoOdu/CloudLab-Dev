import React from "react";
import { useNavigate } from "react-router-dom";
import {
  Copy,
  Download,
  KeyRound,
  Plus,
  RefreshCw,
  Save,
  Trash2,
} from "lucide-react";
import { Button, Card, formatBytes } from "@/components/ui/primitives";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import { api, formatApiError } from "@/lib/tauri";
import type { AppSettings } from "@/types/cloudlab";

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
  const [updateInfo, setUpdateInfo] = React.useState<{
    currentVersion: string;
    latestVersion: string;
    updateAvailable: boolean;
    releaseUrl: string;
  } | null>(null);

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
                      <Trash2 className="h-3.5 w-3.5 text-rose-400" />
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
                    <Trash2 className="h-3.5 w-3.5 text-rose-400" />
                  </Button>
                </div>
              </div>
            ))
          )}
        </div>
      </Card>

      {/* About & Public Release Updates */}
      <Card className="p-5 text-xs text-ink-secondary space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="font-semibold text-ink">About CloudLab v1.0.0</div>
          <div className="flex items-center gap-2">
            <Button
              variant="outline"
              size="xs"
              loading={checkingUpdate}
              onClick={() => {
                setCheckingUpdate(true);
                void api
                  .checkLatestRelease()
                  .then((info) => {
                    setUpdateInfo(info);
                    pushToast({
                      title: info.updateAvailable
                        ? `CloudLab v${info.latestVersion} is available`
                        : `You are up to date (v${info.currentVersion})`,
                      tone: info.updateAvailable ? "info" : "success",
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
              GitHub Releases
            </Button>
          </div>
        </div>
        {updateInfo && (
          <div className="rounded border border-border-strong bg-canvas px-3 py-2 text-[11px] text-ink">
            {updateInfo.updateAvailable ? (
              <span>
                New version <strong>v{updateInfo.latestVersion}</strong> available (current: v{updateInfo.currentVersion}).{" "}
                <button
                  type="button"
                  onClick={() => void api.openExternalUrl(updateInfo.releaseUrl)}
                  className="underline"
                >
                  Download Release
                </button>
              </span>
            ) : (
              <span>CloudLab v{updateInfo.currentVersion} is the latest official release.</span>
            )}
          </div>
        )}
        <p>
          CloudLab is an independent native desktop cloud infrastructure platform built with Tauri 2, Rust, React, TypeScript, and xterm.js.
        </p>
        <p className="text-[11px] text-ink-muted">
          CloudLab is not affiliated with, endorsed by, or an official product of DigitalOcean, Oracle Corporation, Canonical Ltd, or Cloudflare.
        </p>
      </Card>
    </div>
  );
}
