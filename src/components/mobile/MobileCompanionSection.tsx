import React from "react";
import QRCode from "qrcode";
import {
  Check,
  CheckCircle2,
  Copy,
  Lock,
  QrCode,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  Smartphone,
  Trash2,
  Wifi,
  XCircle,
} from "lucide-react";
import { Button, Card, StatusDot } from "@/components/ui/primitives";
import { Switch } from "@/components/ui/switch";
import { api, events, formatApiError, isTauriRuntime } from "@/lib/tauri";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import type {
  MobileBridgeConfig,
  MobileBridgeStatus,
  MobilePairingApprovalPrompt,
  MobilePairingSessionInfo,
  PairedMobileDevice,
} from "@/types/cloudlab";

export function MobileCompanionSection() {
  const { pushToast } = useCloudLabStore();

  const [config, setConfig] = React.useState<MobileBridgeConfig>({
    enabled: false,
    port: 9443,
    bindLan: true,
    customPublicUrl: "",
    relayUrl: "",
    desktopId: "",
    desktopName: "CloudLab-PC",
  });
  const [status, setStatus] = React.useState<MobileBridgeStatus | null>(null);
  const [devices, setDevices] = React.useState<PairedMobileDevice[]>([]);
  const [saving, setSaving] = React.useState(false);

  // Pairing QR flow
  const [pairScope, setPairScope] = React.useState<"monitor" | "operator" | "admin">("operator");
  const [pairSsh, setPairSsh] = React.useState(false);
  const [pairDestructive, setPairDestructive] = React.useState(false);
  const [pairingSession, setPairingSession] = React.useState<MobilePairingSessionInfo | null>(null);
  const [qrDataUrl, setQrDataUrl] = React.useState<string>("");
  const [selectedUrlIdx, setSelectedUrlIdx] = React.useState(0);
  const [approvalPrompt, setApprovalPrompt] = React.useState<MobilePairingApprovalPrompt | null>(null);
  const [copiedUrl, setCopiedUrl] = React.useState(false);

  const loadAll = React.useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const [cfg, st, devs, pending] = await Promise.all([
        api.getMobileBridgeConfig(),
        api.getMobileBridgeStatus(),
        api.listPairedMobileDevices(),
        api.getPendingMobilePairing(),
      ]);
      setConfig(cfg);
      setStatus(st);
      setDevices(devs);
      if (pending) setApprovalPrompt(pending);
    } catch {
      // ignore
    }
  }, []);

  React.useEffect(() => {
    void loadAll();
    if (!isTauriRuntime()) return;
    let active = true;
    let unlisten: (() => void) | null = null;
    void events
      .onMobilePairingRequest((prompt) => {
        if (active) setApprovalPrompt(prompt);
      })
      .then((fn) => {
        if (active) unlisten = fn;
        else fn();
      });
    return () => {
      active = false;
      if (unlisten) unlisten();
    };
  }, [loadAll]);

  const allPairingUrls = React.useMemo(() => {
    if (!pairingSession) return [];
    return [pairingSession.pairingUrl, ...pairingSession.fallbackUrls];
  }, [pairingSession]);

  const activePairingUrl = allPairingUrls[selectedUrlIdx] || pairingSession?.pairingUrl || "";

  React.useEffect(() => {
    if (!activePairingUrl) {
      setQrDataUrl("");
      return;
    }
    void QRCode.toDataURL(activePairingUrl, {
      width: 280,
      margin: 3,
      errorCorrectionLevel: "L",
      color: { dark: "#000000", light: "#ffffff" },
    })
      .then(setQrDataUrl)
      .catch(() => setQrDataUrl(""));
  }, [activePairingUrl]);

  const handleSave = async (override?: MobileBridgeConfig) => {
    const next = override ?? config;
    setSaving(true);
    try {
      const st = await api.saveMobileBridgeConfig(next);
      setConfig(next);
      setStatus(st);
      pushToast({
        title: next.enabled ? "Mobile Companion Bridge running" : "Mobile Companion Bridge stopped",
        description: next.enabled
          ? `Listening on port ${st.port}. Generate a QR code to pair your phone.`
          : "All remote companion connections closed.",
        tone: "success",
      });
    } catch (e) {
      pushToast({
        title: "Could not update Mobile Companion",
        description: formatApiError(e),
        tone: "error",
      });
    } finally {
      setSaving(false);
    }
  };

  const handleGenerateQr = async () => {
    try {
      const sess = await api.createMobilePairingSession(pairScope, pairSsh, pairDestructive);
      setPairingSession(sess);
      setSelectedUrlIdx(0);
      setApprovalPrompt(null);
    } catch (e) {
      pushToast({
        title: "Could not start pairing",
        description: formatApiError(e),
        tone: "error",
      });
    }
  };

  const handleResolvePairing = async (approved: boolean) => {
    if (!approvalPrompt) return;
    try {
      const dev = await api.resolveMobilePairing(approvalPrompt.sessionId, approved);
      setApprovalPrompt(null);
      setPairingSession(null);
      await loadAll();
      pushToast({
        title: approved ? `Paired ${dev?.name ?? "mobile device"}` : "Pairing declined",
        description: approved
          ? `Authenticated via ECDSA P-256 with '${dev?.scope}' scope.`
          : "Rejected incoming mobile pairing request.",
        tone: approved ? "success" : "info",
      });
    } catch (e) {
      pushToast({
        title: "Pairing action failed",
        description: formatApiError(e),
        tone: "error",
      });
    }
  };

  const handleRevoke = async (dev: PairedMobileDevice) => {
    try {
      await api.revokeMobileDevice(dev.id);
      await loadAll();
      pushToast({
        title: `Revoked ${dev.name}`,
        description: "Device key deleted and active sessions terminated immediately.",
        tone: "info",
      });
    } catch (e) {
      pushToast({ title: "Revoke failed", description: formatApiError(e), tone: "error" });
    }
  };

  const handleScopeChange = async (dev: PairedMobileDevice, nextScope: string) => {
    try {
      await api.updateMobileDevicePermissions(
        dev.id,
        nextScope,
        dev.allowSsh,
        dev.allowDestructive
      );
      await loadAll();
    } catch (e) {
      pushToast({ title: "Update failed", description: formatApiError(e), tone: "error" });
    }
  };

  const handleCopyUrl = async () => {
    if (!activePairingUrl) return;
    try {
      await navigator.clipboard.writeText(activePairingUrl);
      setCopiedUrl(true);
      window.setTimeout(() => setCopiedUrl(false), 1600);
    } catch {
      // ignore
    }
  };

  return (
    <Card className="p-5 text-xs space-y-4">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="flex items-start gap-2.5">
          <div className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-md border border-brand/40 bg-brand-subtle text-brand-text">
            <Smartphone className="h-4 w-4" />
          </div>
          <div>
            <h2 className="text-sm font-semibold text-ink">
              Mobile Companion Remote Bridge (iOS &amp; Android PWA)
            </h2>
            <p className="mt-0.5 text-ink-secondary">
              Monitor Droplets, pause public tunnels in 1 tap, and chat with CloudLab AI from your phone using zero-trust ECDSA P-256 device keys — zero router port forwarding.
            </p>
          </div>
        </div>
        <div className="flex items-center gap-3">
          <StatusDot
            status={status?.running ? "ok" : "idle"}
            label={status?.running ? `Running :${status.port}` : "Disabled"}
          />
          <Switch
            checked={config.enabled}
            onCheckedChange={(checked) => {
              const next = { ...config, enabled: checked };
              setConfig(next);
              void handleSave(next);
            }}
          />
        </div>
      </div>

      {/* Security Summary Strip */}
      <div className="flex flex-wrap gap-2 text-[11px]">
        <span className="inline-flex items-center gap-1 rounded border border-border bg-canvas px-2 py-1 text-ink-secondary">
          <ShieldCheck className="h-3.5 w-3.5 text-status-ok" /> ECDSA P-256 Signed Requests
        </span>
        <span className="inline-flex items-center gap-1 rounded border border-border bg-canvas px-2 py-1 text-ink-secondary">
          <Lock className="h-3.5 w-3.5 text-status-ok" /> 6-Digit SAS QR Verification
        </span>
        <span className="inline-flex items-center gap-1 rounded border border-border bg-canvas px-2 py-1 text-ink-secondary">
          <Wifi className="h-3.5 w-3.5 text-brand-text" /> LAN Wi-Fi · Tailscale · Custom HTTPS · E2EE Relay
        </span>
      </div>

      {/* Bridge Network Settings */}
      <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
        <div>
          <label className="block text-[11px] text-ink-secondary">Desktop Display Name</label>
          <input
            value={config.desktopName}
            onChange={(e) => setConfig({ ...config, desktopName: e.target.value })}
            className="mt-1 w-full rounded border border-border-strong bg-canvas px-2.5 py-1.5 text-xs text-ink"
          />
        </div>
        <div>
          <label className="block text-[11px] text-ink-secondary">Bridge Port (1024–65535)</label>
          <input
            type="number"
            min={1024}
            max={65535}
            value={config.port}
            onChange={(e) => setConfig({ ...config, port: Number(e.target.value) || 9443 })}
            className="mt-1 w-full rounded border border-border-strong bg-canvas px-2.5 py-1.5 font-mono text-xs text-ink"
          />
        </div>
        <div className="flex items-end justify-between rounded border border-border bg-canvas px-3 py-2">
          <div>
            <div className="font-medium text-ink">Listen on LAN / Tailscale</div>
            <div className="text-[10.5px] text-ink-muted">Allow phones on same Wi-Fi</div>
          </div>
          <Switch
            checked={config.bindLan}
            onCheckedChange={(v) => setConfig({ ...config, bindLan: v })}
          />
        </div>
      </div>

      <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
        <div>
          <label className="block text-[11px] text-ink-secondary">
            Custom HTTPS / Cloudflare Tunnel URL (optional, for 4G/5G)
          </label>
          <input
            value={config.customPublicUrl}
            onChange={(e) => setConfig({ ...config, customPublicUrl: e.target.value })}
            placeholder="https://mobile.yourdomain.com"
            className="mt-1 w-full rounded border border-border-strong bg-canvas px-2.5 py-1.5 font-mono text-xs text-ink"
          />
        </div>
        <div>
          <label className="block text-[11px] text-ink-secondary">
            Zero-Knowledge E2EE Relay URL (optional Cloudflare Worker)
          </label>
          <input
            value={config.relayUrl}
            onChange={(e) => setConfig({ ...config, relayUrl: e.target.value })}
            placeholder="wss://cloudlab-relay.your-account.workers.dev"
            className="mt-1 w-full rounded border border-border-strong bg-canvas px-2.5 py-1.5 font-mono text-xs text-ink"
          />
        </div>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2 font-mono text-[11px] text-ink-muted">
          {status?.tailscaleUrl && (
            <span className="rounded bg-canvas px-2 py-0.5 text-status-ok">
              Tailscale: {status.tailscaleUrl}
            </span>
          )}
          {status?.lanUrls?.[0] && (
            <span className="rounded bg-canvas px-2 py-0.5">
              LAN: {status.lanUrls[0]}
            </span>
          )}
          {status?.relayUrl && (
            <span className="rounded bg-canvas px-2 py-0.5">
              Relay: {status.relayConnected ? "Connected" : "Reconnecting..."}
            </span>
          )}
        </div>
        <Button variant="secondary" size="xs" loading={saving} onClick={() => void handleSave()}>
          Save Bridge Settings
        </Button>
      </div>

      {status?.lastError && (
        <div className="rounded border border-danger/40 bg-danger/10 px-3 py-2 text-danger">
          {status.lastError}
        </div>
      )}

      {/* Incoming Pairing Approval Prompt (6-Digit SAS Match) */}
      {approvalPrompt && (
        <div className="rounded-lg border-2 border-brand bg-brand-subtle/30 p-4 space-y-3">
          <div className="flex items-start justify-between gap-2">
            <div>
              <div className="flex items-center gap-1.5 text-sm font-semibold text-ink">
                <ShieldAlert className="h-4 w-4 text-brand-text" />
                Incoming Mobile Pairing Request
              </div>
              <p className="mt-0.5 text-ink-secondary">
                <strong>{approvalPrompt.deviceName}</strong> ({approvalPrompt.platform}) from{" "}
                <code className="font-mono">{approvalPrompt.remoteIp}</code> wants to pair with{" "}
                <strong className="uppercase">{approvalPrompt.scope}</strong> permissions.
              </p>
            </div>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-4 rounded-md border border-border-strong bg-canvas px-4 py-3">
            <div>
              <div className="text-[10.5px] uppercase tracking-wider text-ink-muted">
                Confirm this 6-digit code matches your phone screen
              </div>
              <div className="mt-1 font-mono text-2xl font-bold tracking-[0.2em] text-ink">
                {approvalPrompt.sasCode}
              </div>
            </div>
            <div className="flex items-center gap-2">
              <Button variant="ghost" size="sm" onClick={() => void handleResolvePairing(false)}>
                <XCircle className="h-3.5 w-3.5" />
                Reject
              </Button>
              <Button variant="primary" size="sm" onClick={() => void handleResolvePairing(true)}>
                <CheckCircle2 className="h-3.5 w-3.5" />
                Approve Pairing
              </Button>
            </div>
          </div>
        </div>
      )}

      {/* Pair New Mobile Device (QR Generator) */}
      {status?.running && (
        <div className="rounded-lg border border-border bg-canvas p-4 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div>
              <div className="font-semibold text-ink">Pair a New iPhone or Android Phone</div>
              <div className="text-[11px] text-ink-muted">
                Scan with your phone camera, verify the 6-digit code, and tap &ldquo;Add to Home Screen&rdquo;.
              </div>
            </div>
            <Button variant="primary" size="xs" onClick={() => void handleGenerateQr()}>
              <QrCode className="h-3.5 w-3.5" />
              {pairingSession ? "Regenerate 120s QR" : "Generate Pairing QR"}
            </Button>
          </div>

          <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
            <div>
              <label className="block text-[11px] text-ink-secondary">Device Permission Scope</label>
              <select
                value={pairScope}
                onChange={(e) => setPairScope(e.target.value as "monitor" | "operator" | "admin")}
                className="mt-1 w-full rounded border border-border-strong bg-surface px-2.5 py-1.5 text-xs text-ink"
              >
                <option value="monitor">Monitor Only (Read-Only)</option>
                <option value="operator">Operator (Power, Kill Switch, Pocket AI)</option>
                <option value="admin">Admin (Full Control + UFW + Domains)</option>
              </select>
            </div>
            <div className="flex items-center justify-between rounded border border-border bg-surface px-3 py-2">
              <span className="text-ink-secondary">Allow Mobile SSH</span>
              <Switch checked={pairSsh} onCheckedChange={setPairSsh} />
            </div>
            <div className="flex items-center justify-between rounded border border-border bg-surface px-3 py-2">
              <span className="text-ink-secondary">Allow Destructive Actions</span>
              <Switch checked={pairDestructive} onCheckedChange={setPairDestructive} />
            </div>
          </div>

          {pairingSession && qrDataUrl && (
            <div className="flex flex-col items-center gap-4 rounded-md border border-border-strong bg-surface p-4 md:flex-row">
              <img
                src={qrDataUrl}
                alt="CloudLab Mobile Pairing QR"
                style={{ imageRendering: "pixelated" }}
                className="h-52 w-52 shrink-0 rounded-lg border border-border bg-white p-2"
              />
              <div className="min-w-0 flex-1 space-y-2.5">
                <div className="font-semibold text-ink">
                  Scan this QR code with your phone camera (expires in 120 seconds)
                </div>
                {allPairingUrls.length > 1 && (
                  <div className="flex flex-wrap gap-1.5">
                    {allPairingUrls.map((u, idx) => {
                      const host = (() => {
                        try {
                          return new URL(u).host;
                        } catch {
                          return `Endpoint ${idx + 1}`;
                        }
                      })();
                      return (
                        <button
                          key={idx}
                          type="button"
                          onClick={() => setSelectedUrlIdx(idx)}
                          className={`rounded border px-2 py-0.5 font-mono text-[10.5px] ${
                            idx === selectedUrlIdx
                              ? "border-brand bg-brand-subtle text-brand-text"
                              : "border-border bg-canvas text-ink-secondary"
                          }`}
                        >
                          {host}
                        </button>
                      );
                    })}
                  </div>
                )}
                <div className="flex items-center gap-2">
                  <input
                    readOnly
                    value={activePairingUrl}
                    className="flex-1 truncate rounded border border-border bg-canvas px-2.5 py-1.5 font-mono text-[10.5px] text-ink-secondary"
                  />
                  <Button variant="secondary" size="xs" onClick={() => void handleCopyUrl()}>
                    {copiedUrl ? <Check className="h-3 w-3 text-status-ok" /> : <Copy className="h-3 w-3" />}
                    {copiedUrl ? "Copied" : "Copy Link"}
                  </Button>
                </div>
                <p className="text-[11px] text-ink-muted">
                  Tip: Make sure Windows Firewall allows CloudLab on your Private Wi-Fi network, or connect over Tailscale / Cloudflare Tunnel for automatic HTTPS.
                </p>
              </div>
            </div>
          )}
        </div>
      )}

      {/* Paired Devices Management List */}
      <div className="space-y-2">
        <div className="flex items-center justify-between">
          <div className="font-semibold text-ink">
            Paired Mobile Devices ({devices.length})
          </div>
          <Button variant="ghost" size="xs" onClick={() => void loadAll()}>
            <RefreshCw className="h-3 w-3" /> Refresh
          </Button>
        </div>

        {devices.length === 0 ? (
          <div className="rounded border border-dashed border-border bg-canvas px-4 py-4 text-center text-ink-muted">
            No mobile devices paired yet.
          </div>
        ) : (
          <div className="divide-y divide-border rounded-md border border-border bg-canvas">
            {devices.map((dev) => (
              <div
                key={dev.id}
                className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2.5"
              >
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <span className="font-semibold text-ink">{dev.name}</span>
                    <span className="rounded bg-surface-elevated px-1.5 py-0.5 font-mono text-[10px] uppercase text-ink-muted">
                      {dev.platform}
                    </span>
                  </div>
                  <div className="mt-0.5 font-mono text-[10.5px] text-ink-muted">
                    Last seen: {dev.lastSeenAt ? dev.lastSeenAt.slice(0, 19).replace("T", " ") : "Never"}
                    {dev.lastIp ? ` · ${dev.lastIp}` : ""}
                  </div>
                </div>

                <div className="flex items-center gap-2">
                  <select
                    value={dev.scope}
                    onChange={(e) => void handleScopeChange(dev, e.target.value)}
                    className="rounded border border-border-strong bg-surface px-2 py-1 text-[11px] text-ink"
                  >
                    <option value="monitor">Monitor Only</option>
                    <option value="operator">Operator</option>
                    <option value="admin">Admin</option>
                  </select>
                  <Button variant="danger" size="xs" onClick={() => void handleRevoke(dev)}>
                    <Trash2 className="h-3 w-3" />
                    Revoke
                  </Button>
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
    </Card>
  );
}
