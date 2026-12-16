package dev.cloudlab.companion;

import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.provider.Settings;
import androidx.core.content.FileProvider;
import com.getcapacitor.JSObject;
import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.annotation.CapacitorPlugin;
import java.io.BufferedInputStream;
import java.io.BufferedReader;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.Locale;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import org.json.JSONObject;

@CapacitorPlugin(name = "CloudLabUpdater")
public class AndroidUpdaterPlugin extends Plugin {

    private static final String MANIFEST_URL =
        "https://github.com/OtienoOdu/CloudLab/releases/latest/download/android-latest.json";
    private static final String ALLOWED_DOWNLOAD_PREFIX =
        "https://github.com/OtienoOdu/CloudLab/releases/download/";
    private static final String RELEASES_PAGE_URL =
        "https://github.com/OtienoOdu/CloudLab/releases/latest";

    private final ExecutorService executor = Executors.newSingleThreadExecutor();
    private volatile String lastVerifiedSha256 = null;

    private long getCurrentVersionCode(Context ctx) {
        try {
            PackageInfo info = ctx.getPackageManager().getPackageInfo(ctx.getPackageName(), 0);
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                return info.getLongVersionCode();
            }
            @SuppressWarnings("deprecation")
            long code = info.versionCode;
            return code;
        } catch (Exception e) {
            return 0;
        }
    }

    private String getCurrentVersionName(Context ctx) {
        try {
            PackageInfo info = ctx.getPackageManager().getPackageInfo(ctx.getPackageName(), 0);
            return info.versionName != null ? info.versionName : "0.0.0";
        } catch (Exception e) {
            return "0.0.0";
        }
    }

    @PluginMethod
    public void getAppInfo(PluginCall call) {
        Context ctx = getContext();
        JSObject res = new JSObject();
        res.put("versionName", getCurrentVersionName(ctx));
        res.put("versionCode", getCurrentVersionCode(ctx));
        res.put("packageName", ctx.getPackageName());
        call.resolve(res);
    }

    @PluginMethod
    public void checkUpdate(PluginCall call) {
        executor.execute(() -> {
            HttpURLConnection conn = null;
            try {
                Context ctx = getContext();
                long currentCode = getCurrentVersionCode(ctx);
                String currentName = getCurrentVersionName(ctx);

                conn = openFollowingRedirects(MANIFEST_URL, 15000);
                int status = conn.getResponseCode();
                if (status < 200 || status >= 300) {
                    call.reject("Could not check GitHub Releases (HTTP " + status + ").");
                    return;
                }

                StringBuilder sb = new StringBuilder();
                try (BufferedReader br = new BufferedReader(
                    new InputStreamReader(conn.getInputStream(), StandardCharsets.UTF_8)
                )) {
                    String line;
                    while ((line = br.readLine()) != null) {
                        sb.append(line).append('\n');
                    }
                }

                JSONObject manifest = new JSONObject(sb.toString());
                String latestVersion = manifest.optString("version", currentName);
                long latestCode = manifest.optLong("versionCode", 0);
                String downloadUrl = manifest.optString("url", "");
                String sha256 = manifest.optString("sha256", "").trim().toLowerCase(Locale.US);
                String changelog = manifest.optString("notes", "");
                String pubDate = manifest.optString("pub_date", "");

                boolean available = latestCode > currentCode
                    && downloadUrl.startsWith(ALLOWED_DOWNLOAD_PREFIX)
                    && sha256.length() == 64;

                JSObject res = new JSObject();
                res.put("updateAvailable", available);
                res.put("currentVersion", currentName);
                res.put("currentVersionCode", currentCode);
                res.put("latestVersion", latestVersion);
                res.put("latestVersionCode", latestCode);
                res.put("downloadUrl", downloadUrl);
                res.put("sha256", sha256);
                res.put("changelog", changelog);
                res.put("pubDate", pubDate);
                res.put("releaseUrl", RELEASES_PAGE_URL);
                call.resolve(res);
            } catch (Exception e) {
                call.reject("Update check failed: " + e.getMessage());
            } finally {
                if (conn != null) conn.disconnect();
            }
        });
    }

    @PluginMethod
    public void downloadAndInstall(PluginCall call) {
        String downloadUrl = call.getString("url", "");
        String expectedSha256 = call.getString("sha256", "").trim().toLowerCase(Locale.US);

        if (downloadUrl == null || !downloadUrl.startsWith(ALLOWED_DOWNLOAD_PREFIX)) {
            call.reject("Blocked untrusted APK download URL (must originate from OtienoOdu/CloudLab releases).");
            return;
        }
        if (expectedSha256.length() != 64) {
            call.reject("Missing SHA-256 verification hash in update manifest.");
            return;
        }

        executor.execute(() -> {
            HttpURLConnection conn = null;
            File outFile = getUpdateApkFile();
            try {
                File parent = outFile.getParentFile();
                if (parent != null && !parent.exists()) {
                    //noinspection ResultOfMethodCallIgnored
                    parent.mkdirs();
                }

                emitProgress("downloading", 0, 0, 0);
                conn = openFollowingRedirects(downloadUrl, 30000);
                int status = conn.getResponseCode();
                if (status < 200 || status >= 300) {
                    emitProgress("error", 0, 0, 0);
                    call.reject("Failed to download APK (HTTP " + status + ").");
                    return;
                }

                long totalBytes = conn.getContentLengthLong();
                MessageDigest digest = MessageDigest.getInstance("SHA-256");

                long downloaded = 0;
                int lastPct = -1;
                byte[] buffer = new byte[16384];

                try (
                    InputStream in = new BufferedInputStream(conn.getInputStream());
                    FileOutputStream out = new FileOutputStream(outFile)
                ) {
                    int n;
                    while ((n = in.read(buffer)) != -1) {
                        out.write(buffer, 0, n);
                        digest.update(buffer, 0, n);
                        downloaded += n;
                        int pct = totalBytes > 0 ? (int) Math.min(100, (downloaded * 100L) / totalBytes) : 0;
                        if (pct != lastPct) {
                            lastPct = pct;
                            emitProgress("downloading", downloaded, totalBytes, pct);
                        }
                    }
                    out.flush();
                }

                emitProgress("verifying", downloaded, totalBytes, 100);
                String actualSha256 = bytesToHex(digest.digest());
                if (!actualSha256.equalsIgnoreCase(expectedSha256)) {
                    //noinspection ResultOfMethodCallIgnored
                    outFile.delete();
                    lastVerifiedSha256 = null;
                    emitProgress("error", downloaded, totalBytes, 0);
                    call.reject("SHA-256 verification failed! Downloaded APK was discarded for your safety.");
                    return;
                }

                lastVerifiedSha256 = actualSha256;
                JSObject installRes = triggerApkInstaller(outFile);
                call.resolve(installRes);
            } catch (Exception e) {
                if (outFile.exists()) {
                    //noinspection ResultOfMethodCallIgnored
                    outFile.delete();
                }
                emitProgress("error", 0, 0, 0);
                call.reject("APK download failed: " + e.getMessage());
            } finally {
                if (conn != null) conn.disconnect();
            }
        });
    }

    @PluginMethod
    public void installDownloaded(PluginCall call) {
        File outFile = getUpdateApkFile();
        if (!outFile.exists() || lastVerifiedSha256 == null) {
            call.reject("No verified update APK ready. Tap Download & Install first.");
            return;
        }
        try {
            call.resolve(triggerApkInstaller(outFile));
        } catch (Exception e) {
            call.reject("Could not launch Android installer: " + e.getMessage());
        }
    }

    private JSObject triggerApkInstaller(File apkFile) {
        Context ctx = getContext();
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            PackageManager pm = ctx.getPackageManager();
            if (!pm.canRequestPackageInstalls()) {
                Intent permIntent = new Intent(
                    Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                    Uri.parse("package:" + ctx.getPackageName())
                );
                permIntent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                ctx.startActivity(permIntent);
                emitProgress("needs_permission", apkFile.length(), apkFile.length(), 100);

                JSObject res = new JSObject();
                res.put("status", "needs_permission");
                res.put(
                    "message",
                    "Enable 'Allow from this source' for CloudLab in Android Settings, then return and tap Install Update."
                );
                return res;
            }
        }

        Uri apkUri = FileProvider.getUriForFile(
            ctx,
            ctx.getPackageName() + ".fileprovider",
            apkFile
        );
        Intent installIntent = new Intent(Intent.ACTION_VIEW);
        installIntent.setDataAndType(apkUri, "application/vnd.android.package-archive");
        installIntent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_ACTIVITY_NEW_TASK);
        ctx.startActivity(installIntent);

        emitProgress("installing", apkFile.length(), apkFile.length(), 100);
        JSObject res = new JSObject();
        res.put("status", "installing");
        res.put("message", "Android package installer opened for verified APK.");
        return res;
    }

    private File getUpdateApkFile() {
        return new File(new File(getContext().getCacheDir(), "updates"), "cloudlab-update.apk");
    }

    private void emitProgress(String status, long downloadedBytes, long totalBytes, int percent) {
        JSObject data = new JSObject();
        data.put("status", status);
        data.put("downloadedBytes", downloadedBytes);
        data.put("totalBytes", totalBytes);
        data.put("percent", percent);
        notifyListeners("updateProgress", data);
    }

    private HttpURLConnection openFollowingRedirects(String urlStr, int timeoutMs) throws Exception {
        String current = urlStr;
        for (int hops = 0; hops < 6; hops++) {
            URL url = new URL(current);
            if (!"https".equalsIgnoreCase(url.getProtocol())) {
                throw new SecurityException("Only HTTPS update URLs are allowed.");
            }
            HttpURLConnection conn = (HttpURLConnection) url.openConnection();
            conn.setInstanceFollowRedirects(false);
            conn.setConnectTimeout(timeoutMs);
            conn.setReadTimeout(timeoutMs);
            conn.setRequestProperty("User-Agent", "CloudLab-Android-Companion");
            int code = conn.getResponseCode();
            if (code == 301 || code == 302 || code == 303 || code == 307 || code == 308) {
                String loc = conn.getHeaderField("Location");
                conn.disconnect();
                if (loc == null || loc.isEmpty()) {
                    throw new IllegalStateException("Redirect missing Location header.");
                }
                current = new URL(url, loc).toString();
                continue;
            }
            return conn;
        }
        throw new IllegalStateException("Too many redirects while fetching update.");
    }

    private static String bytesToHex(byte[] bytes) {
        StringBuilder sb = new StringBuilder(bytes.length * 2);
        for (byte b : bytes) {
            sb.append(String.format(Locale.US, "%02x", b & 0xff));
        }
        return sb.toString();
    }
}
