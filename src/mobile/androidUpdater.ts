/**
 * Typed JavaScript bridge to CloudLab's native Android OTA Updater plugin (`CloudLabUpdater`).
 * Gracefully reports unavailable when running as a plain web PWA on iOS/desktop browsers.
 */

export interface AndroidAppInfo {
  versionName: string;
  versionCode: number;
  packageName: string;
}

export interface AndroidUpdateCheckResult {
  updateAvailable: boolean;
  currentVersion: string;
  currentVersionCode: number;
  latestVersion: string;
  latestVersionCode: number;
  downloadUrl: string;
  sha256: string;
  changelog: string;
  pubDate: string;
  releaseUrl: string;
}

export interface AndroidUpdateProgress {
  status: "downloading" | "verifying" | "ready" | "needs_permission" | "installing" | "error";
  downloadedBytes: number;
  totalBytes: number;
  percent: number;
}

interface NativeUpdaterPlugin {
  getAppInfo(): Promise<AndroidAppInfo>;
  checkUpdate(): Promise<AndroidUpdateCheckResult>;
  downloadAndInstall(opts: {
    url: string;
    sha256: string;
  }): Promise<{ status: string; message: string }>;
  installDownloaded(): Promise<{ status: string; message: string }>;
  addListener?(
    eventName: "updateProgress",
    cb: (data: AndroidUpdateProgress) => void
  ): Promise<{ remove: () => Promise<void> }>;
}

function getNativePlugin(): NativeUpdaterPlugin | null {
  const cap = (window as unknown as {
    Capacitor?: {
      isNativePlatform?: () => boolean;
      getPlatform?: () => string;
      Plugins?: { CloudLabUpdater?: NativeUpdaterPlugin };
    };
  }).Capacitor;

  if (!cap?.isNativePlatform?.() || cap.getPlatform?.() !== "android") {
    return null;
  }
  return cap.Plugins?.CloudLabUpdater ?? null;
}

export function isAndroidNativeUpdaterAvailable(): boolean {
  return getNativePlugin() !== null;
}

export async function getAndroidAppInfo(): Promise<AndroidAppInfo | null> {
  const plugin = getNativePlugin();
  if (!plugin) return null;
  try {
    return await plugin.getAppInfo();
  } catch {
    return null;
  }
}

export async function checkAndroidOtaUpdate(): Promise<AndroidUpdateCheckResult> {
  const plugin = getNativePlugin();
  if (!plugin) {
    throw new Error("In-app APK OTA updates are only available inside the native Android app.");
  }
  return await plugin.checkUpdate();
}

export async function downloadAndInstallAndroidUpdate(
  url: string,
  sha256: string
): Promise<{ status: string; message: string }> {
  const plugin = getNativePlugin();
  if (!plugin) {
    throw new Error("Native Android updater is unavailable.");
  }
  return await plugin.downloadAndInstall({ url, sha256 });
}

export async function installDownloadedAndroidUpdate(): Promise<{
  status: string;
  message: string;
}> {
  const plugin = getNativePlugin();
  if (!plugin) {
    throw new Error("Native Android updater is unavailable.");
  }
  return await plugin.installDownloaded();
}

export async function listenAndroidUpdateProgress(
  cb: (data: AndroidUpdateProgress) => void
): Promise<() => void> {
  const plugin = getNativePlugin();
  if (!plugin?.addListener) return () => {};
  try {
    const handle = await plugin.addListener("updateProgress", cb);
    return () => {
      void handle.remove();
    };
  } catch {
    return () => {};
  }
}
