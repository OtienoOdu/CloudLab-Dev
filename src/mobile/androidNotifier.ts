/**
 * Typed JavaScript bridge to CloudLab's native Android Notification & Background Alert plugin
 * (`CloudLabNotifier`), with graceful Web Notifications API fallback for browser/PWA users.
 */

const PREFS_KEY = "cloudlab_mobile_notif_prefs_v1";

export interface MobileNotifPrefs {
  enabled: boolean;
  sound: boolean;
  backgroundMonitor: boolean;
}

export interface MobileNotifPayload {
  title: string;
  body: string;
  category?: string;
  severity?: string;
  playSound?: boolean;
}

interface NativeNotifierPlugin {
  getStatus(): Promise<{ granted: boolean; backgroundRunning: boolean }>;
  requestPermission(): Promise<{ granted: boolean }>;
  showNotification(opts: {
    title: string;
    body: string;
    category: string;
    severity: string;
    playSound: boolean;
  }): Promise<{ shown: boolean; id: number }>;
  setBackgroundMonitoring(opts: {
    enabled: boolean;
    desktopName: string;
  }): Promise<{ running: boolean }>;
}

function getNativeNotifier(): NativeNotifierPlugin | null {
  const cap = (window as unknown as {
    Capacitor?: {
      isNativePlatform?: () => boolean;
      getPlatform?: () => string;
      Plugins?: { CloudLabNotifier?: NativeNotifierPlugin };
    };
  }).Capacitor;

  if (!cap?.isNativePlatform?.() || cap.getPlatform?.() !== "android") {
    return null;
  }
  return cap.Plugins?.CloudLabNotifier ?? null;
}

export function isAndroidNativeNotifierAvailable(): boolean {
  return getNativeNotifier() !== null;
}

export function loadMobileNotifPrefs(): MobileNotifPrefs {
  try {
    const raw = localStorage.getItem(PREFS_KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as Partial<MobileNotifPrefs>;
      return {
        enabled: parsed.enabled ?? true,
        sound: parsed.sound ?? true,
        backgroundMonitor: parsed.backgroundMonitor ?? true,
      };
    }
  } catch {
    // ignore
  }
  return { enabled: true, sound: true, backgroundMonitor: true };
}

export function saveMobileNotifPrefs(prefs: MobileNotifPrefs): void {
  try {
    localStorage.setItem(PREFS_KEY, JSON.stringify(prefs));
  } catch {
    // ignore
  }
}

export async function getMobileNotifStatus(): Promise<{
  granted: boolean;
  backgroundRunning: boolean;
}> {
  const plugin = getNativeNotifier();
  if (plugin) {
    try {
      return await plugin.getStatus();
    } catch {
      return { granted: false, backgroundRunning: false };
    }
  }
  const webGranted =
    typeof Notification !== "undefined" && Notification.permission === "granted";
  return { granted: webGranted, backgroundRunning: false };
}

export async function requestMobileNotifPermission(): Promise<boolean> {
  const plugin = getNativeNotifier();
  if (plugin) {
    try {
      const res = await plugin.requestPermission();
      return Boolean(res.granted);
    } catch {
      return false;
    }
  }
  if (typeof Notification !== "undefined") {
    try {
      const res = await Notification.requestPermission();
      return res === "granted";
    } catch {
      return false;
    }
  }
  return false;
}

export async function setAndroidBackgroundAlerts(
  enabled: boolean,
  desktopName: string
): Promise<boolean> {
  const plugin = getNativeNotifier();
  if (!plugin) return false;
  try {
    const res = await plugin.setBackgroundMonitoring({ enabled, desktopName });
    return Boolean(res.running);
  } catch {
    return false;
  }
}

export async function showMobileNotification(payload: MobileNotifPayload): Promise<boolean> {
  const plugin = getNativeNotifier();
  if (plugin) {
    try {
      const res = await plugin.showNotification({
        title: payload.title || "CloudLab",
        body: payload.body || "",
        category: payload.category || "system",
        severity: payload.severity || "info",
        playSound: payload.playSound ?? true,
      });
      return Boolean(res.shown);
    } catch {
      return false;
    }
  }

  // Fallback for PWA in desktop/mobile browsers
  if (typeof Notification !== "undefined" && Notification.permission === "granted") {
    try {
      new Notification(payload.title || "CloudLab", {
        body: payload.body || "",
        icon: "/icon.svg",
        silent: payload.playSound === false,
      });
      return true;
    } catch {
      return false;
    }
  }
  return false;
}
