import React from "react";
import {
  Activity,
  AlertTriangle,
  ArrowLeft,
  Bell,
  Camera,
  CheckCircle2,
  Cpu,
  Download,
  ExternalLink,
  Globe,
  HardDrive,
  Loader2,
  Lock,
  PauseCircle,
  Play,
  Power,
  RefreshCw,
  RotateCcw,
  Send,
  Server,
  Shield,
  ShieldAlert,
  ShieldCheck,
  Smartphone,
  Sparkles,
  Terminal,
  Trash2,
  Wifi,
  WifiOff,
  XCircle,
} from "lucide-react";
import { AiMarkdown } from "@/components/ai/AiMarkdown";
import { QrScannerModal } from "@/mobile/QrScannerModal";
import {
  checkAndroidOtaUpdate,
  downloadAndInstallAndroidUpdate,
  getAndroidAppInfo,
  installDownloadedAndroidUpdate,
  isAndroidNativeUpdaterAvailable,
  listenAndroidUpdateProgress,
  type AndroidAppInfo,
  type AndroidUpdateCheckResult,
  type AndroidUpdateProgress,
} from "@/mobile/androidUpdater";
import {
  getMobileNotifStatus,
  isAndroidNativeNotifierAvailable,
  loadMobileNotifPrefs,
  requestMobileNotifPermission,
  saveMobileNotifPrefs,
  setAndroidBackgroundAlerts,
  showMobileNotification,
  type MobileNotifPrefs,
} from "@/mobile/androidNotifier";
import {
  buildSignedWsUrl,
  clearStoredPairing,
  computeSasCode,
  decodeBase64UrlJson,
  getOrCreateMobileIdentity,
  isDeviceRevokedError,
  loadStoredPairing,
  restoreStoredPairingAsync,
  saveStoredPairing,
  signedFetch,
  type QrPairingPayload,
  type StoredPairing,
} from "@/mobile/crypto";
import type {
  ActivityEvent,
  AiActionDecision,
  AiMessageRecord,
  AiRunResult,
  AiThreadRecord,
  CloudflareTunnelRecord,
  DomainRecord,
  DomainVerificationResult,
  Droplet,
  ExternalTunnelRecord,
  HostSystemInfo,
  MetricsSample,
  ProjectRecord,
  SnapshotRecord,
} from "@/types/cloudlab";

interface MobileOverviewResponse {
  desktopName: string;
  appVersion: string;
  device: {
    id: string;
    name: string;
    scope: "monitor" | "operator" | "admin" | string;
    allowSsh: boolean;
    allowDestructive: boolean;
  };
  host: HostSystemInfo;
  vbox: { installed: boolean; version: string | null };
  droplets: Droplet[];
  latestMetrics: Record<string, MetricsSample>;
  domains: DomainRecord[];
  cloudflareTunnels: CloudflareTunnelRecord[];
  externalTunnels: ExternalTunnelRecord[];
  projects: ProjectRecord[];
  activities: ActivityEvent[];
}

interface DropletDetailResponse {
  droplet: Droplet;
  liveMetrics: MetricsSample | null;
  metricsHistory: MetricsSample[];
  snapshots: SnapshotRecord[];
  ufw: { active?: boolean; output?: string } | null;
}

type MobileTab = "fleet" | "domains" | "ai" | "activity";

function detectMobilePlatform(): { name: string; platform: "ios" | "android" | "pwa" } {
  const ua = navigator.userAgent || "";
  if (/iPhone/i.test(ua)) return { name: "iPhone", platform: "ios" };
  if (/iPad/i.test(ua)) return { name: "iPad", platform: "ios" };
  if (/Android/i.test(ua)) return { name: "Android Phone", platform: "android" };
  return { name: "Mobile Browser", platform: "pwa" };
}

function formatUptime(secs?: number | null): string {
  if (!secs || secs <= 0) return "—";
  const d = Math.floor(secs / 86400);
  const h = Math.floor((secs % 86400) / 3600);
  const m = Math.floor((secs % 3600) / 60);
  if (d > 0) return `${d}d ${h}h`;
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}

// ==================== Pairing Onboarding Screen ====================

function PairingScreen({
  initialQr,
  initialShortToken,
  initialBaseUrl,
  onPaired,
}: {
  initialQr: QrPairingPayload | null;
  initialShortToken: string | null;
  initialBaseUrl: string;
  onPaired: (p: StoredPairing) => void;
}) {
  const detected = React.useMemo(detectMobilePlatform, []);
  const [deviceName, setDeviceName] = React.useState(detected.name);
  const [manualUrl, setManualUrl] = React.useState("");
  const [qrPayload, setQrPayload] = React.useState<QrPairingPayload | null>(initialQr);
  const [baseUrl, setBaseUrl] = React.useState(initialBaseUrl);
  const [stage, setStage] = React.useState<"ready" | "waiting" | "error">("ready");
  const [sasCode, setSasCode] = React.useState("");
  const [errorMsg, setErrorMsg] = React.useState("");
  const [busy, setBusy] = React.useState(false);
  const [resolvingCode, setResolvingCode] = React.useState(false);
  const [scannerOpen, setScannerOpen] = React.useState(false);

  const resolveShortToken = React.useCallback(async (originUrl: string, shortToken: string) => {
    setResolvingCode(true);
    setErrorMsg("");
    try {
      const cleanBase = originUrl.replace(/\/$/, "");
      const resp = await fetch(`${cleanBase}/api/pair/info/${encodeURIComponent(shortToken.trim())}`);
      const data = await resp.json().catch(() => ({}));
      if (!resp.ok) {
        throw new Error(data.error || `Desktop rejected pairing code (${resp.status}).`);
      }
      if (!data?.s || !data?.t || !data?.k) {
        throw new Error("Desktop returned an incomplete pairing response.");
      }
      setBaseUrl(cleanBase);
      setQrPayload(data as QrPairingPayload);
      setStage("ready");
    } catch (e) {
      const msg = e instanceof Error ? e.message : "Could not reach CloudLab Desktop.";
      setErrorMsg(
        msg.toLowerCase().includes("fetch") || msg.toLowerCase().includes("network")
          ? `Could not reach ${originUrl}. Check that your phone is on the same Wi-Fi/Tailscale network and Windows Firewall allows CloudLab.`
          : msg
      );
    } finally {
      setResolvingCode(false);
    }
  }, []);

  React.useEffect(() => {
    if (initialShortToken && !qrPayload) {
      void resolveShortToken(initialBaseUrl, initialShortToken);
    }
  }, [initialShortToken, initialBaseUrl, qrPayload, resolveShortToken]);

  const parsePairingLink = async (rawInput: string) => {
    try {
      const u = new URL(rawInput.trim());
      const origin = `${u.protocol}//${u.host}`;
      const shortToken = u.searchParams.get("p");
      if (shortToken) {
        await resolveShortToken(origin, shortToken);
        return;
      }
      const raw = u.searchParams.get("pair");
      if (!raw) throw new Error("QR/URL does not contain a CloudLab pairing code (`?p=` or `?pair=`).");
      const decoded = decodeBase64UrlJson<QrPairingPayload>(raw);
      if (!decoded?.s || !decoded?.t || !decoded?.k) {
        throw new Error("Invalid CloudLab pairing payload.");
      }
      setBaseUrl(origin);
      setQrPayload(decoded);
      setStage("ready");
      setErrorMsg("");
    } catch (e) {
      setErrorMsg(e instanceof Error ? e.message : "Could not parse CloudLab pairing link.");
    }
  };

  const parseManualUrl = () => {
    void parsePairingLink(manualUrl);
  };

  const startHandshake = async () => {
    if (!qrPayload) return;
    setBusy(true);
    setErrorMsg("");
    try {
      const identity = await getOrCreateMobileIdentity();
      const pairMsg = new TextEncoder().encode(
        `pair:${qrPayload.s}:${qrPayload.t}:${deviceName.trim()}`
      );
      const signature = await identity.signBytes(pairMsg);
      const expectedSas = computeSasCode(qrPayload.k, identity.publicKeySpkiB64, qrPayload.t);
      setSasCode(expectedSas);

      const cleanBase = baseUrl.replace(/\/$/, "");
      const resp = await fetch(`${cleanBase}/api/pair/request`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          sessionId: qrPayload.s,
          token: qrPayload.t,
          deviceName: deviceName.trim() || detected.name,
          platform: detected.platform,
          mobilePubKeySpki: identity.publicKeySpkiB64,
          signature,
        }),
      });
      const data = await resp.json().catch(() => ({}));
      if (!resp.ok) {
        throw new Error(data.error || `Pairing request failed (${resp.status})`);
      }
      if (data.sasCode && data.sasCode !== expectedSas) {
        throw new Error("SAS security code mismatch! Possible MITM detected. Aborting pairing.");
      }
      setStage("waiting");

      // Poll Desktop approval status every 1.5s
      const pollId = window.setInterval(async () => {
        try {
          const stResp = await fetch(`${cleanBase}/api/pair/status/${qrPayload.s}`);
          const st = await stResp.json();
          if (st.status === "approved" && st.deviceId) {
            window.clearInterval(pollId);
            const stored: StoredPairing = {
              deviceId: st.deviceId,
              desktopId: qrPayload.d,
              desktopName: qrPayload.n,
              desktopPubSpki: qrPayload.k,
              baseUrl: cleanBase,
              scope: st.scope || qrPayload.sc || "operator",
              allowSsh: Boolean(st.allowSsh),
              allowDestructive: Boolean(st.allowDestructive),
              keyMode: identity.mode,
              pairedAt: new Date().toISOString(),
            };
            saveStoredPairing(stored);
            // Strip `?pair=` from browser URL bar cleanly
            window.history.replaceState({}, "", "/");
            onPaired(stored);
          } else if (st.status === "rejected" || st.status === "expired") {
            window.clearInterval(pollId);
            setStage("error");
            setErrorMsg(
              st.status === "rejected"
                ? "Pairing was declined on CloudLab Desktop."
                : "Pairing QR expired (120s). Generate a fresh QR code in CloudLab Desktop."
            );
          }
        } catch {
          // keep polling briefly
        }
      }, 1500);
    } catch (e) {
      setStage("error");
      setErrorMsg(e instanceof Error ? e.message : "Pairing handshake failed.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="min-h-screen bg-canvas bg-railway-grid px-4 py-8 text-ink flex flex-col items-center justify-center">
      <div className="w-full max-w-md space-y-5">
        <div className="flex flex-col items-center text-center">
          <img src="/icon.svg" alt="CloudLab" className="h-14 w-14 rounded-2xl shadow-lg" />
          <h1 className="mt-3 text-xl font-semibold tracking-tight text-ink">
            CloudLab Mobile Companion
          </h1>
          <p className="mt-1 text-xs text-ink-secondary">
            Zero-trust ECDSA P-256 pairing to monitor Droplets, pause public tunnels, and run CloudLab AI remotely.
          </p>
        </div>

        <div className="rounded-xl border border-border-strong bg-surface p-5 space-y-4">
          {!qrPayload ? (
            <>
              <div className="text-sm font-semibold text-ink">Connect to CloudLab Desktop</div>
              <p className="text-xs leading-relaxed text-ink-secondary">
                Open <strong>CloudLab Desktop → Settings → Mobile Companion</strong>, enable the Remote Bridge, and tap below to scan the QR code.
              </p>
              <button
                type="button"
                disabled={resolvingCode}
                onClick={() => setScannerOpen(true)}
                className="flex w-full items-center justify-center gap-2 rounded-lg bg-brand py-3 text-xs font-semibold text-white shadow-sm transition-colors hover:bg-brand-hover active:scale-[0.99] disabled:opacity-60"
              >
                {resolvingCode ? (
                  <Loader2 className="h-4 w-4 animate-spin" />
                ) : (
                  <Camera className="h-4 w-4" />
                )}
                {resolvingCode ? "Connecting to Desktop..." : "Scan Desktop QR Code"}
              </button>

              <div className="relative flex items-center py-1">
                <div className="flex-grow border-t border-border" />
                <span className="mx-3 shrink-0 text-[10px] uppercase tracking-wider text-ink-muted">
                  or paste pairing link
                </span>
                <div className="flex-grow border-t border-border" />
              </div>

              <div className="space-y-2">
                <input
                  value={manualUrl}
                  onChange={(e) => setManualUrl(e.target.value)}
                  placeholder="http://192.168.1.x:9443/?p=..."
                  className="w-full rounded-lg border border-border-strong bg-canvas px-3 py-2.5 font-mono text-xs text-ink focus:border-brand focus:outline-none"
                />
                <button
                  type="button"
                  onClick={parseManualUrl}
                  disabled={!manualUrl.trim() || resolvingCode}
                  className="w-full rounded-lg border border-border-strong bg-surface-elevated py-2.5 text-xs font-semibold text-ink transition-colors hover:border-brand/60 disabled:opacity-40"
                >
                  {resolvingCode ? "Connecting..." : "Continue with Pairing Link"}
                </button>
              </div>
            </>
          ) : stage === "waiting" ? (
            <div className="space-y-4 text-center">
              <div className="inline-flex items-center gap-1.5 rounded-full bg-brand-subtle px-3 py-1 text-xs font-medium text-brand-text">
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
                Waiting for approval on {qrPayload.n}
              </div>
              <div className="rounded-xl border border-brand/50 bg-canvas p-5">
                <div className="text-[11px] uppercase tracking-wider text-ink-muted">
                  Verify Matching Security Code
                </div>
                <div className="mt-2 font-mono text-3xl font-bold tracking-[0.2em] text-ink">
                  {sasCode}
                </div>
                <p className="mt-2 text-[11.5px] text-ink-secondary">
                  Confirm this exact 6-digit code appears on <strong>{qrPayload.n}</strong> and click <strong>Approve</strong>.
                </p>
              </div>
            </div>
          ) : (
            <div className="space-y-4">
              <div className="rounded-lg border border-border bg-canvas p-3 text-xs space-y-1">
                <div className="flex items-center justify-between">
                  <span className="text-ink-muted">Desktop Host</span>
                  <span className="font-semibold text-ink">{qrPayload.n}</span>
                </div>
                <div className="flex items-center justify-between">
                  <span className="text-ink-muted">Permission Scope</span>
                  <span className="rounded bg-brand-subtle px-1.5 py-0.5 font-mono text-[10.5px] uppercase text-brand-text">
                    {qrPayload.sc}
                  </span>
                </div>
                <div className="flex items-center justify-between">
                  <span className="text-ink-muted">Endpoint</span>
                  <span className="truncate max-w-[200px] font-mono text-[10.5px] text-ink-secondary">
                    {baseUrl}
                  </span>
                </div>
              </div>

              <div>
                <label className="block text-xs font-medium text-ink-secondary">
                  This Device Name
                </label>
                <input
                  value={deviceName}
                  onChange={(e) => setDeviceName(e.target.value)}
                  placeholder="My iPhone"
                  className="mt-1.5 w-full rounded-lg border border-border-strong bg-canvas px-3 py-2.5 text-sm text-ink focus:border-brand focus:outline-none"
                />
              </div>

              <div className="flex items-start gap-2 rounded-lg bg-surface-elevated p-2.5 text-[11px] text-ink-secondary">
                <ShieldCheck className="mt-0.5 h-4 w-4 shrink-0 text-status-ok" />
                <span>
                  Generates a unique ECDSA P-256 cryptographic keypair on this phone. No passwords are transmitted, and Desktop secrets never leave your PC.
                </span>
              </div>

              <button
                type="button"
                disabled={busy || !deviceName.trim()}
                onClick={() => void startHandshake()}
                className="flex w-full items-center justify-center gap-2 rounded-lg bg-brand py-3 text-sm font-semibold text-white transition-colors hover:bg-brand-hover disabled:opacity-50"
              >
                {busy ? <Loader2 className="h-4 w-4 animate-spin" /> : <Lock className="h-4 w-4" />}
                Pair Cryptographically
              </button>
            </div>
          )}

          {errorMsg && (
            <div className="rounded-lg border border-danger/50 bg-danger/10 p-3 text-xs text-danger">
              {errorMsg}
            </div>
          )}
        </div>
      </div>

      <QrScannerModal
        open={scannerOpen}
        onClose={() => setScannerOpen(false)}
        onScan={(raw) => {
          setScannerOpen(false);
          void parsePairingLink(raw);
        }}
      />
    </div>
  );
}

// ==================== Main Paired Mobile Companion App ====================

export function MobileApp() {
  const initialParams = React.useMemo(() => {
    const params = new URLSearchParams(window.location.search);
    const raw = params.get("pair");
    const shortToken = params.get("p");
    return {
      qr: raw ? decodeBase64UrlJson<QrPairingPayload>(raw) : null,
      shortToken: shortToken ? shortToken.trim() : null,
    };
  }, []);

  const [pairing, setPairing] = React.useState<StoredPairing | null>(() => loadStoredPairing());
  const [tab, setTab] = React.useState<MobileTab>("fleet");
  const [overview, setOverview] = React.useState<MobileOverviewResponse | null>(() => {
    try {
      const cached = localStorage.getItem("cloudlab_mobile_overview_cache_v1");
      return cached ? (JSON.parse(cached) as MobileOverviewResponse) : null;
    } catch {
      return null;
    }
  });
  const [loading, setLoading] = React.useState(false);
  const [offline, setOffline] = React.useState(false);
  const [wsLive, setWsLive] = React.useState(false);

  // Restore pairing from IndexedDB backup if Android WebView evicted localStorage
  React.useEffect(() => {
    if (pairing) return;
    void restoreStoredPairingAsync().then((restored) => {
      if (restored) setPairing(restored);
    });
  }, [pairing]);
  const [banner, setBanner] = React.useState<{ tone: "ok" | "err" | "info"; text: string } | null>(null);

  // Droplet Detail State
  const [selectedDropletId, setSelectedDropletId] = React.useState<string | null>(null);
  const [dropletDetail, setDropletDetail] = React.useState<DropletDetailResponse | null>(null);
  const [detailLoading, setDetailLoading] = React.useState(false);
  const [inspectOut, setInspectOut] = React.useState<{ check: string; stdout: string } | null>(null);
  const [actionBusy, setActionBusy] = React.useState<string | null>(null);

  // Domain Verification State
  const [verifyRes, setVerifyRes] = React.useState<DomainVerificationResult | null>(null);

  // Pocket CloudLab AI State
  const [aiThreads, setAiThreads] = React.useState<AiThreadRecord[]>([]);
  const [activeThreadId, setActiveThreadId] = React.useState<string | null>(null);
  const [aiMessages, setAiMessages] = React.useState<AiMessageRecord[]>([]);
  const [aiInput, setAiInput] = React.useState("");
  const [aiSending, setAiSending] = React.useState(false);
  const aiEndRef = React.useRef<HTMLDivElement | null>(null);
  const loadAiRef = React.useRef<(() => Promise<void>) | null>(null);
  const tabRef = React.useRef<MobileTab>(tab);
  tabRef.current = tab;

  // Native Android OTA Updater State
  const androidOtaSupported = React.useMemo(() => isAndroidNativeUpdaterAvailable(), []);
  const [androidInfo, setAndroidInfo] = React.useState<AndroidAppInfo | null>(null);
  const [otaResult, setOtaResult] = React.useState<AndroidUpdateCheckResult | null>(null);
  const [otaChecking, setOtaChecking] = React.useState(false);
  const [otaDownloading, setOtaDownloading] = React.useState(false);
  const [otaProgress, setOtaProgress] = React.useState<AndroidUpdateProgress | null>(null);
  const [otaShowChangelog, setOtaShowChangelog] = React.useState(false);
  const [otaMessage, setOtaMessage] = React.useState<string | null>(null);

  // Native Android / PWA Push Notification State
  const androidNotifSupported = React.useMemo(() => isAndroidNativeNotifierAvailable(), []);
  const [notifPrefs, setNotifPrefs] = React.useState<MobileNotifPrefs>(() => loadMobileNotifPrefs());
  const notifPrefsRef = React.useRef<MobileNotifPrefs>(notifPrefs);
  notifPrefsRef.current = notifPrefs;
  const [notifGranted, setNotifGranted] = React.useState(false);
  const [bgServiceActive, setBgServiceActive] = React.useState(false);
  const seenNotifIdsRef = React.useRef<Set<string>>(new Set());

  const updateNotifPrefs = React.useCallback(
    async (patch: Partial<MobileNotifPrefs>) => {
      const next: MobileNotifPrefs = { ...notifPrefsRef.current, ...patch };
      setNotifPrefs(next);
      notifPrefsRef.current = next;
      saveMobileNotifPrefs(next);

      if (next.enabled) {
        const granted = await requestMobileNotifPermission();
        setNotifGranted(granted);
        if (androidNotifSupported && pairing) {
          const running = await setAndroidBackgroundAlerts(
            granted && next.backgroundMonitor,
            overview?.desktopName || pairing.desktopName
          );
          setBgServiceActive(running);
        }
      } else if (androidNotifSupported) {
        await setAndroidBackgroundAlerts(false, pairing?.desktopName || "CloudLab Desktop");
        setBgServiceActive(false);
      }
    },
    [androidNotifSupported, overview?.desktopName, pairing]
  );

  // Sync notification permission & Android background alert service once paired
  React.useEffect(() => {
    if (!pairing) {
      if (androidNotifSupported) {
        void setAndroidBackgroundAlerts(false, "CloudLab Desktop");
        setBgServiceActive(false);
      }
      return;
    }
    let cancelled = false;
    void (async () => {
      let st = await getMobileNotifStatus();
      if (!st.granted && notifPrefsRef.current.enabled) {
        const granted = await requestMobileNotifPermission();
        st = { ...st, granted };
      }
      if (cancelled) return;
      setNotifGranted(st.granted);
      if (androidNotifSupported && st.granted && notifPrefsRef.current.enabled && notifPrefsRef.current.backgroundMonitor) {
        const running = await setAndroidBackgroundAlerts(true, pairing.desktopName);
        if (!cancelled) setBgServiceActive(running);
      } else if (androidNotifSupported) {
        setBgServiceActive(st.backgroundRunning);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [pairing, androidNotifSupported]);

  const runAndroidOtaCheck = React.useCallback(async (silent = false) => {
    if (!androidOtaSupported) return;
    setOtaChecking(true);
    if (!silent) setOtaMessage(null);
    try {
      const res = await checkAndroidOtaUpdate();
      setOtaResult(res);
      if (!silent && !res.updateAvailable) {
        setOtaMessage(`CloudLab v${res.currentVersion} is up to date.`);
      }
    } catch (e) {
      if (!silent) {
        setOtaMessage(e instanceof Error ? e.message : "Could not check for updates.");
      }
    } finally {
      setOtaChecking(false);
    }
  }, [androidOtaSupported]);

  React.useEffect(() => {
    if (!androidOtaSupported) return;
    void getAndroidAppInfo().then(setAndroidInfo);
    void runAndroidOtaCheck(true);
    let unsub: (() => void) | null = null;
    void listenAndroidUpdateProgress((p) => {
      setOtaProgress(p);
      if (p.status === "installing" || p.status === "needs_permission" || p.status === "error") {
        setOtaDownloading(false);
      }
    }).then((fn) => {
      unsub = fn;
    });
    return () => {
      unsub?.();
    };
  }, [androidOtaSupported, runAndroidOtaCheck]);

  const handleAndroidOtaDownload = async () => {
    if (!otaResult?.downloadUrl || !otaResult.sha256) return;
    setOtaDownloading(true);
    setOtaMessage(null);
    try {
      const res = await downloadAndInstallAndroidUpdate(otaResult.downloadUrl, otaResult.sha256);
      setOtaMessage(res.message);
    } catch (e) {
      setOtaMessage(e instanceof Error ? e.message : "Update download failed.");
    } finally {
      setOtaDownloading(false);
    }
  };

  const handleAndroidOtaRetryInstall = async () => {
    setOtaMessage(null);
    try {
      const res = await installDownloadedAndroidUpdate();
      setOtaMessage(res.message);
    } catch (e) {
      setOtaMessage(e instanceof Error ? e.message : "Could not launch Android installer.");
    }
  };

  const showNotice = React.useCallback((tone: "ok" | "err" | "info", text: string) => {
    setBanner({ tone, text });
    window.setTimeout(() => setBanner((cur) => (cur?.text === text ? null : cur)), 4500);
  }, []);

  const refreshOverview = React.useCallback(async () => {
    if (!pairing) return;
    setLoading(true);
    try {
      const data = await signedFetch<MobileOverviewResponse>(pairing, "GET", "/api/m/overview");
      setOverview(data);
      setOffline(false);
      try {
        localStorage.setItem("cloudlab_mobile_overview_cache_v1", JSON.stringify(data));
      } catch {
        // ignore quota
      }
    } catch (e) {
      if (isDeviceRevokedError(e)) {
        showNotice("err", "This device was revoked on CloudLab Desktop. Please pair again.");
        await clearStoredPairing();
        localStorage.removeItem("cloudlab_mobile_overview_cache_v1");
        setPairing(null);
      } else {
        // Never wipe pairing on transient network, offline, sleep, or clock jitter errors!
        setOffline(true);
        const err = e as Error;
        const msg = err.message || "Desktop unreachable";
        if (!document.hidden) {
          showNotice(
            "info",
            msg.toLowerCase().includes("fetch")
              ? "Desktop offline or away from LAN — session kept. Tap refresh when back in range."
              : msg
          );
        }
      }
    } finally {
      setLoading(false);
    }
  }, [pairing, showNotice]);

  // Initial load + background-safe polling + foreground auto-reconnect WebSocket
  React.useEffect(() => {
    if (!pairing) return;
    void refreshOverview();

    let ws: WebSocket | null = null;
    let reconnectTimer: number | null = null;
    let alive = true;

    const connectWs = async () => {
      const keepAliveInBg =
        androidNotifSupported && notifPrefsRef.current.enabled && notifPrefsRef.current.backgroundMonitor;
      if (!alive || (document.hidden && !keepAliveInBg)) return;
      if (ws && (ws.readyState === WebSocket.OPEN || ws.readyState === WebSocket.CONNECTING)) {
        return;
      }
      try {
        const url = await buildSignedWsUrl(pairing);
        if (!alive) return;
        ws = new WebSocket(url);
        ws.onopen = () => {
          setWsLive(true);
          setOffline(false);
        };
        ws.onclose = () => {
          setWsLive(false);
          ws = null;
          const bgOk =
            androidNotifSupported && notifPrefsRef.current.enabled && notifPrefsRef.current.backgroundMonitor;
          if (alive && (!document.hidden || bgOk)) {
            if (reconnectTimer !== null) window.clearTimeout(reconnectTimer);
            reconnectTimer = window.setTimeout(() => void connectWs(), 5000);
          }
        };
        ws.onerror = () => {
          setWsLive(false);
        };
        ws.onmessage = (ev) => {
          try {
            const msg = JSON.parse(String(ev.data));
            if (msg.type === "revoked") {
              if (androidNotifSupported) {
                void setAndroidBackgroundAlerts(false, pairing.desktopName);
              }
              void clearStoredPairing().then(() => {
                localStorage.removeItem("cloudlab_mobile_overview_cache_v1");
                setPairing(null);
              });
            } else if (msg.type === "notification") {
              const nid = String(msg.id || `${msg.eventType}-${msg.createdAt}`);
              if (!seenNotifIdsRef.current.has(nid)) {
                seenNotifIdsRef.current.add(nid);
                if (seenNotifIdsRef.current.size > 200) {
                  seenNotifIdsRef.current.clear();
                  seenNotifIdsRef.current.add(nid);
                }
                const prefs = notifPrefsRef.current;
                const title = String(msg.title || "CloudLab Alert");
                const body = String(msg.body || "");
                const severity = String(msg.severity || "info");
                const category = String(msg.category || "system");
                if (!document.hidden) {
                  showNotice(
                    severity === "error" ? "err" : severity === "success" ? "ok" : "info",
                    title
                  );
                }
                if (prefs.enabled) {
                  void showMobileNotification({
                    title,
                    body,
                    category,
                    severity,
                    playSound: prefs.sound && msg.playSound !== false,
                  });
                }
              }
            } else if (msg.type === "refresh") {
              if (!document.hidden) {
                void refreshOverview();
                const targets = Array.isArray(msg.targets) ? msg.targets : [];
                if (tabRef.current === "ai" || targets.includes("ai")) {
                  void loadAiRef.current?.();
                }
              }
            }
          } catch {
            // ignore
          }
        };
      } catch {
        setWsLive(false);
        const bgOk =
          androidNotifSupported && notifPrefsRef.current.enabled && notifPrefsRef.current.backgroundMonitor;
        if (alive && (!document.hidden || bgOk)) {
          if (reconnectTimer !== null) window.clearTimeout(reconnectTimer);
          reconnectTimer = window.setTimeout(() => void connectWs(), 6000);
        }
      }
    };

    void connectWs();

    // Pause full-overview HTTP polling while screen is off to save battery (live WS still delivers instant alerts)
    const poll = window.setInterval(() => {
      if (!document.hidden) {
        void refreshOverview();
      }
    }, 20000);

    const handleResume = () => {
      if (!document.hidden) {
        void refreshOverview();
        void connectWs();
      } else {
        const bgOk =
          androidNotifSupported && notifPrefsRef.current.enabled && notifPrefsRef.current.backgroundMonitor;
        if (!bgOk) {
          ws?.close();
          ws = null;
          setWsLive(false);
        }
      }
    };

    document.addEventListener("visibilitychange", handleResume);
    window.addEventListener("focus", handleResume);
    window.addEventListener("online", handleResume);

    return () => {
      alive = false;
      window.clearInterval(poll);
      if (reconnectTimer !== null) window.clearTimeout(reconnectTimer);
      document.removeEventListener("visibilitychange", handleResume);
      window.removeEventListener("focus", handleResume);
      window.removeEventListener("online", handleResume);
      ws?.close();
    };
  }, [pairing, refreshOverview]);

  // Load Pocket AI threads when switching to AI tab
  const loadAi = React.useCallback(async () => {
    if (!pairing) return;
    try {
      const threads = await signedFetch<AiThreadRecord[]>(pairing, "GET", "/api/m/ai/threads");
      setAiThreads(threads);
      const tid = activeThreadId || threads[0]?.id || null;
      if (tid) {
        setActiveThreadId(tid);
        const msgs = await signedFetch<AiMessageRecord[]>(
          pairing,
          "GET",
          `/api/m/ai/threads/${tid}/messages`
        );
        setAiMessages(msgs);
      }
    } catch {
      // ignore
    }
  }, [pairing, activeThreadId]);
  loadAiRef.current = loadAi;

  React.useEffect(() => {
    if (tab === "ai" && pairing) void loadAi();
  }, [tab, pairing, loadAi]);

  React.useEffect(() => {
    if (tab === "ai") aiEndRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [aiMessages, aiSending, tab]);

  const openDropletDetail = async (id: string) => {
    if (!pairing) return;
    setSelectedDropletId(id);
    setInspectOut(null);
    setDetailLoading(true);
    try {
      const d = await signedFetch<DropletDetailResponse>(
        pairing,
        "GET",
        `/api/m/droplets/${id}/detail`
      );
      setDropletDetail(d);
    } catch (e) {
      showNotice("err", e instanceof Error ? e.message : "Failed to load Droplet detail.");
    } finally {
      setDetailLoading(false);
    }
  };

  const handlePower = async (dropletId: string, action: "start" | "stop" | "reboot") => {
    if (!pairing) return;
    setActionBusy(`${dropletId}-${action}`);
    try {
      const res = await signedFetch<{ summary: string }>(
        pairing,
        "POST",
        `/api/m/droplets/${dropletId}/power`,
        { action }
      );
      showNotice("ok", res.summary);
      await refreshOverview();
      if (selectedDropletId === dropletId) await openDropletDetail(dropletId);
    } catch (e) {
      showNotice("err", e instanceof Error ? e.message : "Power action failed.");
    } finally {
      setActionBusy(null);
    }
  };

  const handleSnapshot = async (dropletId: string) => {
    if (!pairing) return;
    const snapName = `mobile-${new Date().toISOString().slice(0, 16).replace(/[:T]/g, "-")}`;
    setActionBusy(`snap-${dropletId}`);
    try {
      const res = await signedFetch<{ summary: string }>(
        pairing,
        "POST",
        `/api/m/droplets/${dropletId}/snapshot`,
        { name: snapName, description: "Taken from CloudLab Mobile Companion" }
      );
      showNotice("ok", res.summary);
      await openDropletDetail(dropletId);
    } catch (e) {
      showNotice("err", e instanceof Error ? e.message : "Snapshot failed.");
    } finally {
      setActionBusy(null);
    }
  };

  const handleInspect = async (dropletId: string, check: string) => {
    if (!pairing) return;
    setActionBusy(`inspect-${check}`);
    try {
      const res = await signedFetch<{ data: { stdout?: string; stderr?: string } }>(
        pairing,
        "POST",
        `/api/m/droplets/${dropletId}/inspect`,
        { check }
      );
      const out = [res.data?.stdout, res.data?.stderr].filter(Boolean).join("\n").trim();
      setInspectOut({ check, stdout: out || "(no output)" });
    } catch (e) {
      showNotice("err", e instanceof Error ? e.message : "Diagnostic check failed.");
    } finally {
      setActionBusy(null);
    }
  };

  const handleToggleTunnel = async (
    kind: "cloudflare" | "external",
    tunnelId: string,
    enabled: boolean
  ) => {
    if (!pairing) return;
    setActionBusy(`tun-${tunnelId}`);
    try {
      const res = await signedFetch<{ summary: string }>(
        pairing,
        "POST",
        "/api/m/tunnels/toggle",
        { kind, tunnelId, enabled }
      );
      showNotice("ok", res.summary);
      await refreshOverview();
    } catch (e) {
      showNotice("err", e instanceof Error ? e.message : "Tunnel toggle failed.");
    } finally {
      setActionBusy(null);
    }
  };

  const handleVerifyDomain = async (dom: DomainRecord) => {
    if (!pairing) return;
    setActionBusy(`ver-${dom.id}`);
    try {
      const res = await signedFetch<{ data: DomainVerificationResult }>(
        pairing,
        "POST",
        "/api/m/domains/verify",
        { domain: dom.domain, dropletId: dom.dropletId, accessMode: dom.accessMode }
      );
      setVerifyRes(res.data);
    } catch (e) {
      showNotice("err", e instanceof Error ? e.message : "Domain check failed.");
    } finally {
      setActionBusy(null);
    }
  };

  const handleSendAi = async () => {
    if (!pairing || !aiInput.trim() || aiSending) return;
    const text = aiInput.trim();
    setAiInput("");
    setAiSending(true);
    setAiMessages((prev) => [
      ...prev,
      {
        id: `tmp-${Date.now()}`,
        threadId: activeThreadId || "new",
        role: "user",
        content: text,
        toolEvents: [],
        pendingActions: [],
        createdAt: new Date().toISOString(),
      },
    ]);
    try {
      const res = await signedFetch<AiRunResult>(pairing, "POST", "/api/m/ai/send", {
        threadId: activeThreadId,
        message: text,
      });
      setActiveThreadId(res.threadId);
      const msgs = await signedFetch<AiMessageRecord[]>(
        pairing,
        "GET",
        `/api/m/ai/threads/${res.threadId}/messages`
      );
      setAiMessages(msgs);
      void refreshOverview();
    } catch (e) {
      showNotice("err", e instanceof Error ? e.message : "CloudLab AI request failed.");
    } finally {
      setAiSending(false);
    }
  };

  const handleResolveAiActions = async (
    messageId: string,
    decisions: AiActionDecision[]
  ) => {
    if (!pairing || !activeThreadId || aiSending) return;
    setAiSending(true);
    try {
      const res = await signedFetch<AiRunResult>(pairing, "POST", "/api/m/ai/resolve", {
        threadId: activeThreadId,
        messageId,
        decisions,
      });
      const msgs = await signedFetch<AiMessageRecord[]>(
        pairing,
        "GET",
        `/api/m/ai/threads/${res.threadId}/messages`
      );
      setAiMessages(msgs);
      void refreshOverview();
    } catch (e) {
      showNotice("err", e instanceof Error ? e.message : "Could not execute action.");
    } finally {
      setAiSending(false);
    }
  };

  if (!pairing) {
    return (
      <PairingScreen
        initialQr={initialParams.qr}
        initialShortToken={initialParams.shortToken}
        initialBaseUrl={window.location.origin}
        onPaired={(p) => setPairing(p)}
      />
    );
  }

  const activeCfTunnels = (overview?.cloudflareTunnels ?? []).filter((t) => t.status === "connected");
  const activeExtTunnels = (overview?.externalTunnels ?? []).filter((t) => t.status === "connected");
  const totalLiveTunnels = activeCfTunnels.length + activeExtTunnels.length;
  const hostRamPct = overview?.host
    ? Math.round((overview.host.usedRamMb / Math.max(1, overview.host.totalRamMb)) * 100)
    : 0;
  const hostDiskPct = overview?.host
    ? Math.round(
        ((overview.host.totalDiskGb - overview.host.availableDiskGb) /
          Math.max(1, overview.host.totalDiskGb)) *
          100
      )
    : 0;

  return (
    <div className="flex h-[100dvh] flex-col bg-canvas text-ink overflow-hidden">
      {/* Top Safe-Area Header */}
      <header
        className="flex shrink-0 items-center justify-between border-b border-border bg-surface px-4 pb-3"
        style={{ paddingTop: "max(0.75rem, env(safe-area-inset-top))" }}
      >
        <div className="flex items-center gap-2.5 min-w-0">
          {selectedDropletId ? (
            <button
              type="button"
              onClick={() => setSelectedDropletId(null)}
              className="rounded-md p-1.5 text-ink-secondary hover:bg-surface-elevated hover:text-ink"
            >
              <ArrowLeft className="h-4 w-4" />
            </button>
          ) : (
            <img src="/icon.svg" alt="CloudLab" className="h-7 w-7 rounded-md" />
          )}
          <div className="min-w-0">
            <div className="truncate text-sm font-semibold text-ink">
              {selectedDropletId
                ? dropletDetail?.droplet.name || "Droplet"
                : overview?.desktopName || pairing.desktopName}
            </div>
            <div className="flex items-center gap-1.5 text-[10.5px] text-ink-muted">
              {wsLive ? (
                <span className="inline-flex items-center gap-1 text-status-ok">
                  <Wifi className="h-3 w-3" /> Live
                </span>
              ) : offline ? (
                <span className="inline-flex items-center gap-1 text-ink-muted">
                  <WifiOff className="h-3 w-3" /> Reconnecting
                </span>
              ) : (
                <span className="inline-flex items-center gap-1 text-status-warn">
                  <WifiOff className="h-3 w-3" /> Polling
                </span>
              )}
              <span>·</span>
              <span className="font-mono uppercase">{overview?.device.scope || pairing.scope}</span>
            </div>
          </div>
        </div>
        <button
          type="button"
          onClick={() => void (selectedDropletId ? openDropletDetail(selectedDropletId) : refreshOverview())}
          className="rounded-lg border border-border bg-surface-elevated p-2 text-ink-secondary active:scale-95"
          title="Refresh"
        >
          <RefreshCw className={`h-4 w-4 ${loading || detailLoading ? "animate-spin" : ""}`} />
        </button>
      </header>

      {/* Android OTA Update Available Pill */}
      {otaResult?.updateAvailable && tab !== "activity" && (
        <button
          type="button"
          onClick={() => {
            setSelectedDropletId(null);
            setTab("activity");
            setOtaShowChangelog(true);
          }}
          className="mx-4 mt-3 flex items-center justify-between gap-2 rounded-lg border border-brand/50 bg-brand-subtle px-3 py-2 text-left text-xs text-ink"
        >
          <span className="flex items-center gap-2 font-medium">
            <Download className="h-3.5 w-3.5 text-brand-text shrink-0" />
            CloudLab Mobile v{otaResult.latestVersion} is available
          </span>
          <span className="font-semibold text-brand-text">Update →</span>
        </button>
      )}

      {/* Inline Toast Banner */}
      {banner && (
        <div
          className={`mx-4 mt-3 rounded-lg border px-3 py-2 text-xs font-medium ${
            banner.tone === "ok"
              ? "border-status-ok/40 bg-status-ok/10 text-status-ok"
              : banner.tone === "err"
              ? "border-danger/40 bg-danger/10 text-danger"
              : "border-brand/40 bg-brand-subtle text-brand-text"
          }`}
        >
          {banner.text}
        </div>
      )}

      {/* Main Scrollable Content */}
      <main className="flex-1 overflow-y-auto px-4 py-4 pb-24 space-y-4">
        {/* Droplet Detail Overlay */}
        {selectedDropletId ? (
          detailLoading && !dropletDetail ? (
            <div className="flex items-center justify-center py-16 text-xs text-ink-muted">
              <Loader2 className="mr-2 h-4 w-4 animate-spin" /> Loading live Ubuntu telemetry...
            </div>
          ) : dropletDetail ? (
            <div className="space-y-4">
              {/* Power & Snapshot Bar */}
              <div className="grid grid-cols-4 gap-2">
                {dropletDetail.droplet.status === "running" ? (
                  <>
                    <button
                      type="button"
                      disabled={Boolean(actionBusy)}
                      onClick={() => void handlePower(dropletDetail.droplet.id, "reboot")}
                      className="flex flex-col items-center gap-1 rounded-lg border border-border bg-surface p-2.5 text-[11px] font-medium text-ink active:scale-95"
                    >
                      <RotateCcw className="h-4 w-4 text-status-warn" />
                      Reboot
                    </button>
                    <button
                      type="button"
                      disabled={Boolean(actionBusy)}
                      onClick={() => void handlePower(dropletDetail.droplet.id, "stop")}
                      className="flex flex-col items-center gap-1 rounded-lg border border-border bg-surface p-2.5 text-[11px] font-medium text-ink active:scale-95"
                    >
                      <Power className="h-4 w-4 text-danger" />
                      Stop
                    </button>
                  </>
                ) : (
                  <button
                    type="button"
                    disabled={Boolean(actionBusy)}
                    onClick={() => void handlePower(dropletDetail.droplet.id, "start")}
                    className="col-span-2 flex items-center justify-center gap-1.5 rounded-lg bg-brand p-2.5 text-xs font-semibold text-white active:scale-95"
                  >
                    <Play className="h-4 w-4" />
                    Start Droplet
                  </button>
                )}
                <button
                  type="button"
                  disabled={Boolean(actionBusy)}
                  onClick={() => void handleSnapshot(dropletDetail.droplet.id)}
                  className="col-span-2 flex items-center justify-center gap-1.5 rounded-lg border border-border-strong bg-surface-elevated p-2.5 text-xs font-medium text-ink active:scale-95"
                >
                  <Camera className="h-4 w-4 text-brand-text" />
                  Take Snapshot
                </button>
              </div>

              {/* Live Metrics Card */}
              <div className="rounded-xl border border-border bg-surface p-4 space-y-3">
                <div className="flex items-center justify-between">
                  <span className="text-xs font-semibold text-ink">Live Ubuntu Telemetry</span>
                  <span className="font-mono text-[11px] text-ink-muted">
                    Uptime {formatUptime(dropletDetail.liveMetrics?.uptimeSecs)}
                  </span>
                </div>
                {dropletDetail.liveMetrics?.available ? (
                  <div className="grid grid-cols-3 gap-2 text-center">
                    <div className="rounded-lg bg-canvas p-2.5">
                      <div className="text-[10px] uppercase text-ink-muted">CPU</div>
                      <div className="mt-0.5 font-mono text-base font-semibold text-ink">
                        {(dropletDetail.liveMetrics.cpuPercent ?? 0).toFixed(1)}%
                      </div>
                    </div>
                    <div className="rounded-lg bg-canvas p-2.5">
                      <div className="text-[10px] uppercase text-ink-muted">RAM</div>
                      <div className="mt-0.5 font-mono text-base font-semibold text-ink">
                        {dropletDetail.liveMetrics.memUsedMb ?? 0}M
                      </div>
                    </div>
                    <div className="rounded-lg bg-canvas p-2.5">
                      <div className="text-[10px] uppercase text-ink-muted">Disk</div>
                      <div className="mt-0.5 font-mono text-base font-semibold text-ink">
                        {(dropletDetail.liveMetrics.diskUsedGb ?? 0).toFixed(1)}G
                      </div>
                    </div>
                  </div>
                ) : (
                  <div className="text-xs text-ink-muted">
                    {dropletDetail.liveMetrics?.reason || "Start Droplet to stream live Ubuntu metrics."}
                  </div>
                )}
              </div>

              {/* Safe Read-Only Ubuntu Diagnostics */}
              {dropletDetail.droplet.status === "running" && (
                <div className="rounded-xl border border-border bg-surface p-4 space-y-3">
                  <div className="flex items-center gap-1.5 text-xs font-semibold text-ink">
                    <Terminal className="h-3.5 w-3.5 text-brand-text" />
                    Quick Ubuntu Diagnostics (Read-Only)
                  </div>
                  <div className="flex flex-wrap gap-1.5">
                    {[
                      ["docker_ps", "Docker PS"],
                      ["nginx_test", "Nginx -t"],
                      ["disk_memory", "RAM & Disk"],
                      ["listening_ports", "Ports"],
                      ["journal_errors", "Errors"],
                    ].map(([id, label]) => (
                      <button
                        key={id}
                        type="button"
                        disabled={Boolean(actionBusy)}
                        onClick={() => void handleInspect(dropletDetail.droplet.id, id)}
                        className="rounded-md border border-border-strong bg-canvas px-2.5 py-1.5 font-mono text-[11px] text-ink-secondary active:bg-brand-subtle"
                      >
                        {actionBusy === `inspect-${id}` ? "..." : label}
                      </button>
                    ))}
                  </div>
                  {inspectOut && (
                    <pre className="max-h-56 overflow-auto rounded-lg border border-border bg-canvas p-2.5 font-mono text-[11px] leading-relaxed text-ink-secondary">
                      {inspectOut.stdout}
                    </pre>
                  )}
                </div>
              )}

              {/* UFW & Snapshots */}
              <div className="rounded-xl border border-border bg-surface p-4 space-y-2">
                <div className="flex items-center justify-between text-xs">
                  <span className="font-semibold text-ink">Snapshots</span>
                  <span className="font-mono text-ink-muted">{dropletDetail.snapshots.length}</span>
                </div>
                {dropletDetail.snapshots.length === 0 ? (
                  <div className="text-xs text-ink-muted">No VirtualBox snapshots yet.</div>
                ) : (
                  dropletDetail.snapshots.map((s) => (
                    <div
                      key={s.id}
                      className="flex items-center justify-between rounded-lg bg-canvas px-3 py-2 text-xs"
                    >
                      <span className="font-medium text-ink">{s.name}</span>
                      <span className="font-mono text-[10.5px] text-ink-muted">
                        {s.isCurrent ? "Current" : "Saved"}
                      </span>
                    </div>
                  ))
                )}
              </div>
            </div>
          ) : null
        ) : tab === "fleet" ? (
          <>
            {/* 1-Tap Public Access Kill Switch Banner */}
            {totalLiveTunnels > 0 && (
              <div className="rounded-xl border border-status-warn/50 bg-status-warn/10 p-3.5 space-y-2.5">
                <div className="flex items-start gap-2">
                  <ShieldAlert className="mt-0.5 h-4 w-4 shrink-0 text-status-warn" />
                  <div className="min-w-0 flex-1">
                    <div className="text-xs font-semibold text-ink">
                      {totalLiveTunnels} Public Tunnel{totalLiveTunnels === 1 ? "" : "s"} Active
                    </div>
                    <div className="text-[11px] text-ink-secondary">
                      Pause public internet exposure instantly without stopping your Ubuntu VM.
                    </div>
                  </div>
                </div>
                <div className="flex flex-wrap gap-2">
                  {activeCfTunnels.map((t) => (
                    <button
                      key={t.id}
                      type="button"
                      disabled={actionBusy === `tun-${t.id}`}
                      onClick={() => void handleToggleTunnel("cloudflare", t.id, false)}
                      className="inline-flex items-center gap-1.5 rounded-lg bg-danger px-3 py-1.5 text-xs font-semibold text-white active:scale-95"
                    >
                      <PauseCircle className="h-3.5 w-3.5" />
                      Pause {t.tunnelName}
                    </button>
                  ))}
                  {activeExtTunnels.map((t) => (
                    <button
                      key={t.id}
                      type="button"
                      disabled={actionBusy === `tun-${t.id}`}
                      onClick={() => void handleToggleTunnel("external", t.id, false)}
                      className="inline-flex items-center gap-1.5 rounded-lg bg-danger px-3 py-1.5 text-xs font-semibold text-white active:scale-95"
                    >
                      <PauseCircle className="h-3.5 w-3.5" />
                      Pause {t.name}
                    </button>
                  ))}
                </div>
              </div>
            )}

            {/* Host Workstation Headroom Card */}
            {overview?.host && (
              <div className="rounded-xl border border-border bg-surface p-4 space-y-3">
                <div className="flex items-center justify-between">
                  <div className="flex items-center gap-2 text-xs font-semibold text-ink">
                    <Cpu className="h-4 w-4 text-brand-text" />
                    Windows Host Resources
                  </div>
                  <span className="font-mono text-[10.5px] text-ink-muted">
                    VBox {overview.vbox.version || "—"}
                  </span>
                </div>
                <div className="grid grid-cols-2 gap-3 text-xs">
                  <div>
                    <div className="flex justify-between text-[11px] text-ink-secondary">
                      <span>RAM Used</span>
                      <span className="font-mono">{hostRamPct}%</span>
                    </div>
                    <div className="mt-1 h-1.5 overflow-hidden rounded-full bg-canvas">
                      <div
                        className="h-full rounded-full bg-brand"
                        style={{ width: `${Math.min(100, hostRamPct)}%` }}
                      />
                    </div>
                    <div className="mt-1 font-mono text-[10px] text-ink-muted">
                      {(overview.host.availableRamMb / 1024).toFixed(1)} GB free
                    </div>
                  </div>
                  <div>
                    <div className="flex justify-between text-[11px] text-ink-secondary">
                      <span>Disk Used</span>
                      <span className="font-mono">{hostDiskPct}%</span>
                    </div>
                    <div className="mt-1 h-1.5 overflow-hidden rounded-full bg-canvas">
                      <div
                        className="h-full rounded-full bg-brand"
                        style={{ width: `${Math.min(100, hostDiskPct)}%` }}
                      />
                    </div>
                    <div className="mt-1 font-mono text-[10px] text-ink-muted">
                      {overview.host.availableDiskGb} GB free
                    </div>
                  </div>
                </div>
              </div>
            )}

            {/* Droplets List */}
            <div className="space-y-2.5">
              <div className="flex items-center justify-between">
                <h2 className="text-xs font-semibold uppercase tracking-wider text-ink-muted">
                  Ubuntu Droplets ({overview?.droplets.length ?? 0})
                </h2>
              </div>
              {(overview?.droplets ?? []).length === 0 ? (
                <div className="rounded-xl border border-dashed border-border-strong bg-surface p-6 text-center text-xs text-ink-muted">
                  No Droplets created yet. Ask Pocket CloudLab AI to provision one!
                </div>
              ) : (
                (overview?.droplets ?? []).map((d) => {
                  const m = overview?.latestMetrics?.[d.id];
                  const isRunning = d.status === "running";
                  return (
                    <div
                      key={d.id}
                      onClick={() => void openDropletDetail(d.id)}
                      className="cursor-pointer rounded-xl border border-border bg-surface p-3.5 transition-colors active:bg-surface-elevated"
                    >
                      <div className="flex items-start justify-between gap-2">
                        <div className="min-w-0">
                          <div className="flex items-center gap-2">
                            <span
                              className={`h-2 w-2 rounded-full ${
                                isRunning
                                  ? "bg-emerald-500"
                                  : d.status === "error"
                                  ? "bg-red-500"
                                  : "bg-zinc-500"
                              }`}
                            />
                            <span className="truncate text-sm font-semibold text-ink">
                              {d.name}
                            </span>
                          </div>
                          <div className="mt-0.5 font-mono text-[11px] text-ink-muted">
                            {d.vcpus} vCPU · {(d.ramMb / 1024).toFixed(1)} GB · {d.diskGb} GB · :{d.httpPort}
                          </div>
                        </div>
                        <div
                          className="flex items-center gap-1.5"
                          onClick={(e) => e.stopPropagation()}
                        >
                          {isRunning ? (
                            <button
                              type="button"
                              disabled={Boolean(actionBusy)}
                              onClick={() => void handlePower(d.id, "stop")}
                              className="rounded-lg border border-border bg-canvas px-2.5 py-1.5 text-[11px] font-medium text-danger"
                            >
                              Stop
                            </button>
                          ) : (
                            <button
                              type="button"
                              disabled={Boolean(actionBusy)}
                              onClick={() => void handlePower(d.id, "start")}
                              className="rounded-lg bg-brand px-2.5 py-1.5 text-[11px] font-semibold text-white"
                            >
                              Start
                            </button>
                          )}
                        </div>
                      </div>
                      {isRunning && m?.available && (
                        <div className="mt-2.5 flex items-center gap-3 border-t border-border/60 pt-2 font-mono text-[11px] text-ink-secondary">
                          <span>CPU {(m.cpuPercent ?? 0).toFixed(1)}%</span>
                          <span>RAM {m.memUsedMb ?? 0}/{m.memTotalMb ?? d.ramMb} MB</span>
                          <span>Up {formatUptime(m.uptimeSecs)}</span>
                        </div>
                      )}
                    </div>
                  );
                })
              )}
            </div>
          </>
        ) : tab === "domains" ? (
          <div className="space-y-4">
            {/* Tunnels Kill Switch Controls */}
            <div className="space-y-2">
              <h2 className="text-xs font-semibold uppercase tracking-wider text-ink-muted">
                Public Tunnels
              </h2>
              {(overview?.cloudflareTunnels ?? []).map((t) => {
                const live = t.status === "connected";
                return (
                  <div
                    key={t.id}
                    className="flex items-center justify-between gap-2 rounded-xl border border-border bg-surface p-3.5"
                  >
                    <div className="min-w-0">
                      <div className="truncate text-sm font-semibold text-ink">{t.tunnelName}</div>
                      <div className="font-mono text-[11px] text-ink-muted">
                        Cloudflare Tunnel · {t.status}
                      </div>
                    </div>
                    <button
                      type="button"
                      disabled={actionBusy === `tun-${t.id}`}
                      onClick={() => void handleToggleTunnel("cloudflare", t.id, !live)}
                      className={`rounded-lg px-3 py-1.5 text-xs font-semibold ${
                        live
                          ? "bg-danger text-white"
                          : "bg-brand text-white"
                      }`}
                    >
                      {live ? "Pause" : "Resume"}
                    </button>
                  </div>
                );
              })}
              {(overview?.externalTunnels ?? []).map((t) => {
                const live = t.status === "connected";
                return (
                  <div
                    key={t.id}
                    className="flex items-center justify-between gap-2 rounded-xl border border-border bg-surface p-3.5"
                  >
                    <div className="min-w-0">
                      <div className="truncate text-sm font-semibold text-ink">{t.name}</div>
                      <div className="truncate font-mono text-[11px] text-ink-muted">
                        {t.provider} · {t.publicUrl}
                      </div>
                    </div>
                    <button
                      type="button"
                      disabled={actionBusy === `tun-${t.id}`}
                      onClick={() => void handleToggleTunnel("external", t.id, !live)}
                      className={`rounded-lg px-3 py-1.5 text-xs font-semibold ${
                        live ? "bg-danger text-white" : "bg-brand text-white"
                      }`}
                    >
                      {live ? "Pause" : "Resume"}
                    </button>
                  </div>
                );
              })}
              {(overview?.cloudflareTunnels.length ?? 0) +
                (overview?.externalTunnels.length ?? 0) ===
                0 && (
                <div className="rounded-xl border border-dashed border-border bg-surface p-4 text-center text-xs text-ink-muted">
                  No active tunnels configured yet.
                </div>
              )}
            </div>

            {/* Configured Domains */}
            <div className="space-y-2">
              <h2 className="text-xs font-semibold uppercase tracking-wider text-ink-muted">
                Domains ({overview?.domains.length ?? 0})
              </h2>
              {(overview?.domains ?? []).map((dom) => (
                <div
                  key={dom.id}
                  className="rounded-xl border border-border bg-surface p-3.5 space-y-2.5"
                >
                  <div className="flex items-start justify-between gap-2">
                    <div className="min-w-0">
                      <div className="truncate font-mono text-sm font-semibold text-ink">
                        {dom.domain}
                      </div>
                      <div className="text-[11px] text-ink-muted">
                        {dom.provider} · {dom.accessMode} · port {dom.targetPort}
                      </div>
                    </div>
                    <a
                      href={`https://${dom.domain}`}
                      target="_blank"
                      rel="noopener noreferrer"
                      className="inline-flex items-center gap-1 rounded-lg border border-border-strong bg-canvas px-2.5 py-1.5 text-xs font-medium text-brand-text"
                    >
                      Open <ExternalLink className="h-3 w-3" />
                    </a>
                  </div>
                  <div className="flex items-center justify-between border-t border-border/60 pt-2">
                    <span className="font-mono text-[10.5px] text-ink-secondary">
                      DNS: {dom.dnsStatus} · SSL: {dom.sslStatus}
                    </span>
                    <button
                      type="button"
                      disabled={actionBusy === `ver-${dom.id}`}
                      onClick={() => void handleVerifyDomain(dom)}
                      className="rounded-md border border-border bg-surface-elevated px-2.5 py-1 text-[11px] font-medium text-ink"
                    >
                      {actionBusy === `ver-${dom.id}` ? "Checking..." : "Verify Live"}
                    </button>
                  </div>
                </div>
              ))}
            </div>

            {verifyRes && (
              <div className="rounded-xl border border-border-strong bg-surface p-4 space-y-2">
                <div className="flex items-center justify-between">
                  <span className="font-mono text-xs font-semibold text-ink">
                    Verification: {verifyRes.domain}
                  </span>
                  <button
                    type="button"
                    onClick={() => setVerifyRes(null)}
                    className="text-xs text-ink-muted"
                  >
                    Dismiss
                  </button>
                </div>
                {verifyRes.checks.map((c, idx) => (
                  <div key={idx} className="flex items-start gap-2 text-xs">
                    {c.passed ? (
                      <CheckCircle2 className="mt-0.5 h-3.5 w-3.5 shrink-0 text-status-ok" />
                    ) : (
                      <XCircle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-danger" />
                    )}
                    <div>
                      <div className="font-medium text-ink">{c.label}</div>
                      <div className="text-[11px] text-ink-secondary">{c.detail}</div>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
        ) : tab === "ai" ? (
          <div className="flex flex-col space-y-3">
            <div className="flex items-center justify-between rounded-lg border border-border bg-surface px-3 py-2 text-xs">
              <div className="flex items-center gap-1.5 text-ink-secondary">
                <Sparkles className="h-3.5 w-3.5 text-brand-text" />
                <span>Pocket CloudLab AI (34 tools · Desktop DPAPI key)</span>
              </div>
              {aiThreads.length > 0 && (
                <button
                  type="button"
                  onClick={() => {
                    setActiveThreadId(null);
                    setAiMessages([]);
                  }}
                  className="font-medium text-brand-text"
                >
                  New
                </button>
              )}
            </div>

            {aiMessages.length === 0 && (
              <div className="space-y-2 py-4">
                {[
                  "Summarize my Droplets, host capacity, and active domains in a table",
                  "Check live metrics and Docker containers on my running Droplet",
                  "Pause my public Cloudflare Tunnel right now",
                ].map((q) => (
                  <button
                    key={q}
                    type="button"
                    onClick={() => setAiInput(q)}
                    className="block w-full rounded-xl border border-border bg-surface p-3 text-left text-xs text-ink-secondary"
                  >
                    {q}
                  </button>
                ))}
              </div>
            )}

            {aiMessages.map((msg) => (
              <div
                key={msg.id}
                className={`flex flex-col ${msg.role === "user" ? "items-end" : "items-start"}`}
              >
                {msg.role === "user" ? (
                  <div className="max-w-[85%] rounded-2xl bg-brand px-3.5 py-2.5 text-[13px] text-white">
                    {msg.content}
                  </div>
                ) : (
                  <div className="w-full rounded-xl border border-border bg-surface p-3.5 space-y-2.5">
                    {msg.toolEvents && msg.toolEvents.length > 0 && (
                      <details className="rounded-lg border border-border bg-canvas/80 text-[11px]">
                        <summary className="flex cursor-pointer list-none items-center justify-between gap-2 px-2.5 py-1.5 font-medium text-ink-secondary">
                          <span className="flex items-center gap-1.5">
                            <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-status-ok" />
                            <span>
                              Executed {msg.toolEvents.length} real CloudLab tool
                              {msg.toolEvents.length === 1 ? "" : "s"}
                            </span>
                          </span>
                          <span className="text-[10px] text-ink-muted">Details</span>
                        </summary>
                        <div className="divide-y divide-border/70 border-t border-border px-2.5 py-1.5 space-y-1">
                          {msg.toolEvents.map((t) => (
                            <div key={t.id} className="pt-1 first:pt-0">
                              <div className="flex items-center gap-1.5">
                                <span
                                  className={`h-1.5 w-1.5 rounded-full ${
                                    t.status === "success"
                                      ? "bg-status-ok"
                                      : t.status === "error"
                                      ? "bg-danger"
                                      : "bg-status-warn"
                                  }`}
                                />
                                <span className="font-mono text-[10px] font-medium text-ink">
                                  {t.tool}
                                </span>
                              </div>
                              <div className="pl-3 text-[10.5px] text-ink-secondary break-words">
                                {t.summary}
                              </div>
                            </div>
                          ))}
                        </div>
                      </details>
                    )}
                    {msg.content && <AiMarkdown content={msg.content} />}
                    {msg.pendingActions?.map((act) => {
                      const isDestr = act.risk === "destructive";
                      return (
                        <div
                          key={act.id}
                          className={`rounded-lg border p-3 text-xs space-y-2 ${
                            isDestr
                              ? "border-danger/60 bg-danger/5"
                              : "border-border-strong bg-canvas"
                          }`}
                        >
                          <div className="flex items-center gap-1.5">
                            <span
                              className={`rounded px-1.5 py-0.5 font-mono text-[10px] font-semibold uppercase ${
                                isDestr
                                  ? "bg-danger/15 text-danger"
                                  : "bg-brand-subtle text-brand-text"
                              }`}
                            >
                              {isDestr ? "Destructive" : "Mutating"}
                            </span>
                            <span className="font-mono text-[10.5px] text-ink-muted">
                              {act.tool}
                            </span>
                          </div>
                          <div className="font-semibold text-ink">{act.title}</div>
                          <div className="text-[11px] text-ink-secondary">{act.detail}</div>
                          {act.status === "pending" ? (
                            <div className="flex justify-end gap-2 pt-1">
                              <button
                                type="button"
                                disabled={aiSending}
                                onClick={() =>
                                  void handleResolveAiActions(msg.id, [
                                    { actionId: act.id, approved: false },
                                  ])
                                }
                                className="rounded-lg border border-border px-3 py-1.5 text-xs text-ink-secondary"
                              >
                                Decline
                              </button>
                              <button
                                type="button"
                                disabled={aiSending}
                                onClick={() =>
                                  void handleResolveAiActions(msg.id, [
                                    { actionId: act.id, approved: true },
                                  ])
                                }
                                className={`rounded-lg px-3 py-1.5 text-xs font-semibold text-white ${
                                  isDestr ? "bg-danger" : "bg-brand"
                                }`}
                              >
                                Approve &amp; Run
                              </button>
                            </div>
                          ) : (
                            <div className="text-[11px] font-medium text-status-ok">
                              {act.status}: {act.resultSummary || "Done"}
                            </div>
                          )}
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            ))}

            {aiSending && (
              <div className="flex items-center gap-2 rounded-xl border border-brand/40 bg-surface p-3 text-xs text-ink-secondary">
                <Loader2 className="h-4 w-4 animate-spin text-brand-text" />
                CloudLab AI is working on your workstation...
              </div>
            )}
            <div ref={aiEndRef} />
          </div>
        ) : (
          /* Activity & Device Security Tab */
          <div className="space-y-4">
            {/* Mobile Alerts & Sound Settings Card */}
            <div className="rounded-xl border border-border bg-surface p-4 space-y-3 text-xs">
              <div className="flex items-center justify-between gap-2">
                <div>
                  <div className="flex items-center gap-2 font-semibold text-ink">
                    <Bell className="h-4 w-4 text-brand-text" />
                    Notifications &amp; Sound
                  </div>
                  <div className="mt-0.5 text-[11px] text-ink-muted">
                    {notifGranted
                      ? bgServiceActive
                        ? "Active in foreground & background"
                        : "Permission granted"
                      : "Grant notification permission for alerts"}
                  </div>
                </div>
                <button
                  type="button"
                  onClick={async () => {
                    const ok = await requestMobileNotifPermission();
                    setNotifGranted(ok);
                    if (!ok) {
                      showNotice("err", "Enable Notifications for CloudLab in Android App Settings.");
                      return;
                    }
                    const shown = await showMobileNotification({
                      title: "CloudLab Mobile Alerts Active",
                      body: "You will now receive Droplet, deployment, tunnel, AI, and error alerts with sound.",
                      category: "system",
                      severity: "success",
                      playSound: notifPrefs.sound,
                    });
                    if (shown) showNotice("ok", "Test notification triggered!");
                  }}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-border-strong bg-surface-elevated px-2.5 py-1.5 text-[11px] font-medium text-ink"
                >
                  <Bell className="h-3 w-3" />
                  Test Alert
                </button>
              </div>

              <div className="space-y-2 rounded-lg border border-border bg-canvas p-3">
                <label className="flex items-center justify-between gap-3">
                  <span className="text-ink">System Notifications</span>
                  <input
                    type="checkbox"
                    checked={notifPrefs.enabled}
                    onChange={(e) => void updateNotifPrefs({ enabled: e.target.checked })}
                    className="h-4 w-4 accent-brand"
                  />
                </label>
                <label className="flex items-center justify-between gap-3">
                  <span className="text-ink">Sound &amp; Vibration</span>
                  <input
                    type="checkbox"
                    disabled={!notifPrefs.enabled}
                    checked={notifPrefs.sound}
                    onChange={(e) => void updateNotifPrefs({ sound: e.target.checked })}
                    className="h-4 w-4 accent-brand disabled:opacity-40"
                  />
                </label>
                {androidNotifSupported && (
                  <label className="flex items-center justify-between gap-3">
                    <div>
                      <div className="text-ink">Background Alerts</div>
                      <div className="text-[10.5px] text-ink-muted">
                        Receive alerts with sound while in other apps or screen off
                      </div>
                    </div>
                    <input
                      type="checkbox"
                      disabled={!notifPrefs.enabled}
                      checked={notifPrefs.backgroundMonitor}
                      onChange={(e) =>
                        void updateNotifPrefs({ backgroundMonitor: e.target.checked })
                      }
                      className="h-4 w-4 accent-brand disabled:opacity-40"
                    />
                  </label>
                )}
              </div>
            </div>

            {/* Native Android OTA Updates Card */}
            {androidOtaSupported && (
              <div className="rounded-xl border border-border bg-surface p-4 space-y-3 text-xs">
                <div className="flex items-center justify-between gap-2">
                  <div>
                    <div className="flex items-center gap-2 font-semibold text-ink">
                      <Download className="h-4 w-4 text-brand-text" />
                      App Updates (OTA)
                    </div>
                    <div className="mt-0.5 text-[11px] text-ink-muted">
                      Installed: CloudLab v{androidInfo?.versionName ?? otaResult?.currentVersion ?? "1.5.0"} (SHA-256 verified)
                    </div>
                  </div>
                  <button
                    type="button"
                    disabled={otaChecking || otaDownloading}
                    onClick={() => void runAndroidOtaCheck(false)}
                    className="inline-flex items-center gap-1.5 rounded-lg border border-border-strong bg-surface-elevated px-2.5 py-1.5 text-[11px] font-medium text-ink disabled:opacity-50"
                  >
                    <RefreshCw className={`h-3 w-3 ${otaChecking ? "animate-spin" : ""}`} />
                    {otaChecking ? "Checking..." : "Check"}
                  </button>
                </div>

                {otaResult?.updateAvailable && (
                  <div className="rounded-lg border border-brand/40 bg-canvas p-3 space-y-2.5">
                    <div className="flex items-center justify-between gap-2">
                      <span className="font-semibold text-ink">
                        v{otaResult.latestVersion} Ready
                      </span>
                      {otaResult.changelog && (
                        <button
                          type="button"
                          onClick={() => setOtaShowChangelog((v) => !v)}
                          className="text-[11px] font-medium text-brand-text"
                        >
                          {otaShowChangelog ? "Hide Changelog" : "View Changelog"}
                        </button>
                      )}
                    </div>

                    {otaDownloading && otaProgress && (
                      <div className="space-y-1">
                        <div className="flex justify-between text-[10.5px] text-ink-muted">
                          <span>
                            {otaProgress.status === "verifying"
                              ? "Verifying SHA-256..."
                              : "Downloading APK..."}
                          </span>
                          <span>{otaProgress.percent}%</span>
                        </div>
                        <div className="h-1.5 w-full overflow-hidden rounded-full bg-surface-elevated">
                          <div
                            className="h-full rounded-full bg-brand transition-all"
                            style={{ width: `${Math.max(4, otaProgress.percent)}%` }}
                          />
                        </div>
                      </div>
                    )}

                    {otaShowChangelog && otaResult.changelog && (
                      <div className="max-h-48 overflow-y-auto rounded-lg border border-border bg-surface p-2.5 text-[11.5px]">
                        <AiMarkdown content={otaResult.changelog} />
                      </div>
                    )}

                    <div className="flex gap-2">
                      {otaProgress?.status === "needs_permission" ? (
                        <button
                          type="button"
                          onClick={() => void handleAndroidOtaRetryInstall()}
                          className="flex flex-1 items-center justify-center gap-1.5 rounded-lg bg-brand py-2 text-xs font-semibold text-white"
                        >
                          <Download className="h-3.5 w-3.5" />
                          Install Downloaded Update
                        </button>
                      ) : (
                        <button
                          type="button"
                          disabled={otaDownloading}
                          onClick={() => void handleAndroidOtaDownload()}
                          className="flex flex-1 items-center justify-center gap-1.5 rounded-lg bg-brand py-2 text-xs font-semibold text-white disabled:opacity-50"
                        >
                          {otaDownloading ? (
                            <Loader2 className="h-3.5 w-3.5 animate-spin" />
                          ) : (
                            <Download className="h-3.5 w-3.5" />
                          )}
                          {otaDownloading ? "Downloading..." : `Download & Install v${otaResult.latestVersion}`}
                        </button>
                      )}
                    </div>
                  </div>
                )}

                {otaMessage && (
                  <div className="rounded-lg border border-border bg-canvas px-3 py-2 text-[11px] text-ink-secondary">
                    {otaMessage}
                  </div>
                )}
              </div>
            )}

            <div className="rounded-xl border border-border bg-surface p-4 space-y-2.5 text-xs">
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2 font-semibold text-ink">
                  <Smartphone className="h-4 w-4 text-brand-text" />
                  Paired Device Security
                </div>
                <span className="inline-flex items-center gap-1 rounded bg-canvas px-2 py-0.5 font-mono text-[10px] text-status-ok">
                  <ShieldCheck className="h-3 w-3" /> ECDSA P-256
                </span>
              </div>
              <div className="grid grid-cols-2 gap-2 pt-1 text-[11px]">
                <div className="rounded-lg bg-canvas p-2.5">
                  <div className="text-ink-muted">Permission Scope</div>
                  <div className="mt-0.5 font-mono font-semibold uppercase text-ink">
                    {overview?.device.scope || pairing.scope}
                  </div>
                </div>
                <div className="rounded-lg bg-canvas p-2.5">
                  <div className="text-ink-muted">Key Storage</div>
                  <div className="mt-0.5 font-mono font-semibold text-ink">
                    {pairing.keyMode === "webcrypto" ? "WebCrypto IDB" : "LAN P-256"}
                  </div>
                </div>
              </div>
              <button
                type="button"
                onClick={() => {
                  if (androidNotifSupported) {
                    void setAndroidBackgroundAlerts(false, pairing.desktopName);
                  }
                  localStorage.removeItem("cloudlab_mobile_overview_cache_v1");
                  void clearStoredPairing().then(() => setPairing(null));
                }}
                className="flex w-full items-center justify-center gap-1.5 rounded-lg border border-danger/40 bg-danger/10 py-2 text-xs font-semibold text-danger"
              >
                <Trash2 className="h-3.5 w-3.5" />
                Unpair This Phone
              </button>
            </div>

            <div className="space-y-2">
              <h2 className="text-xs font-semibold uppercase tracking-wider text-ink-muted">
                Recent CloudLab Activity
              </h2>
              {(overview?.activities ?? []).map((ev) => (
                <div
                  key={ev.id}
                  className="rounded-xl border border-border bg-surface p-3 text-xs space-y-0.5"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="font-medium text-ink">{ev.title}</span>
                    <span className="shrink-0 font-mono text-[10px] text-ink-muted">
                      {ev.createdAt.slice(11, 19)}
                    </span>
                  </div>
                  <div className="font-mono text-[10.5px] text-ink-muted">
                    {ev.eventType} {ev.dropletName ? `· ${ev.dropletName}` : ""}
                  </div>
                </div>
              ))}
            </div>
          </div>
        )}
      </main>

      {/* AI Floating Composer (when on AI Tab) */}
      {tab === "ai" && !selectedDropletId && (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void handleSendAi();
          }}
          className="shrink-0 border-t border-border bg-surface/95 px-3 py-2.5 backdrop-blur"
        >
          <div className="flex items-center gap-2">
            <input
              value={aiInput}
              onChange={(e) => setAiInput(e.target.value)}
              placeholder="Instruct CloudLab AI..."
              className="flex-1 rounded-xl border border-border-strong bg-canvas px-3.5 py-2 text-sm text-ink focus:border-brand focus:outline-none"
            />
            <button
              type="submit"
              disabled={aiSending || !aiInput.trim()}
              className="rounded-xl bg-brand p-2.5 text-white disabled:opacity-40"
            >
              <Send className="h-4 w-4" />
            </button>
          </div>
        </form>
      )}

      {/* Bottom Tab Navigation Bar */}
      <nav
        className="flex shrink-0 items-center justify-around border-t border-border bg-surface/95 px-2 pt-2 backdrop-blur"
        style={{ paddingBottom: "max(0.5rem, env(safe-area-inset-bottom))" }}
      >
        {[
          { id: "fleet" as const, label: "Fleet", icon: Server },
          { id: "domains" as const, label: "Domains", icon: Globe },
          { id: "ai" as const, label: "AI", icon: Sparkles },
          { id: "activity" as const, label: "Activity", icon: Activity },
        ].map((item) => {
          const Icon = item.icon;
          const active = tab === item.id && !selectedDropletId;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => {
                setSelectedDropletId(null);
                setTab(item.id);
              }}
              className={`flex flex-col items-center gap-1 rounded-lg px-4 py-1.5 text-[11px] font-medium transition-colors ${
                active ? "text-brand-text" : "text-ink-muted"
              }`}
            >
              <Icon className="h-5 w-5" />
              <span>{item.label}</span>
            </button>
          );
        })}
      </nav>
    </div>
  );
}
