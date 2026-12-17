package dev.cloudlab.companion;

import android.Manifest;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.media.AudioAttributes;
import android.media.RingtoneManager;
import android.net.Uri;
import android.os.Build;
import androidx.core.app.NotificationCompat;
import androidx.core.app.NotificationManagerCompat;
import com.getcapacitor.JSObject;
import com.getcapacitor.PermissionState;
import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.annotation.CapacitorPlugin;
import com.getcapacitor.annotation.Permission;
import com.getcapacitor.annotation.PermissionCallback;
import java.util.concurrent.atomic.AtomicInteger;

@CapacitorPlugin(
    name = "CloudLabNotifier",
    permissions = {
        @Permission(
            alias = "notifications",
            strings = { Manifest.permission.POST_NOTIFICATIONS }
        )
    }
)
public class AndroidNotifierPlugin extends Plugin {

    private static final String CHANNEL_EVENTS = "cloudlab_events";
    private static final String CHANNEL_ALERTS = "cloudlab_alerts";
    private static final String CHANNEL_AI = "cloudlab_ai";
    private static final String CHANNEL_SILENT = "cloudlab_silent";

    private final AtomicInteger nextId = new AtomicInteger(5000);

    @Override
    public void load() {
        super.load();
        createNotificationChannels();
    }

    private void createNotificationChannels() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return;
        Context ctx = getContext();
        NotificationManager nm = (NotificationManager) ctx.getSystemService(Context.NOTIFICATION_SERVICE);
        if (nm == null) return;

        Uri defaultSound = RingtoneManager.getDefaultUri(RingtoneManager.TYPE_NOTIFICATION);
        AudioAttributes audioAttrs = new AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_NOTIFICATION)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .build();

        NotificationChannel events = new NotificationChannel(
            CHANNEL_EVENTS,
            "Droplets & Deployments",
            NotificationManager.IMPORTANCE_HIGH
        );
        events.setDescription("Droplet startup/stop, provisioning ready, deployments, and tunnel status.");
        events.setSound(defaultSound, audioAttrs);
        events.enableVibration(true);
        events.setVibrationPattern(new long[] { 0, 140 });
        nm.createNotificationChannel(events);

        NotificationChannel alerts = new NotificationChannel(
            CHANNEL_ALERTS,
            "Errors & Critical Alerts",
            NotificationManager.IMPORTANCE_HIGH
        );
        alerts.setDescription("Provisioning failures, failed deployments, VM errors, and critical warnings.");
        alerts.setSound(defaultSound, audioAttrs);
        alerts.enableVibration(true);
        alerts.setVibrationPattern(new long[] { 0, 220, 120, 260 });
        nm.createNotificationChannel(alerts);

        NotificationChannel ai = new NotificationChannel(
            CHANNEL_AI,
            "CloudLab AI & Security",
            NotificationManager.IMPORTANCE_HIGH
        );
        ai.setDescription("CloudLab AI approval prompts, pairing alerts, and firewall changes.");
        ai.setSound(defaultSound, audioAttrs);
        ai.enableVibration(true);
        ai.setVibrationPattern(new long[] { 0, 120, 80, 120 });
        nm.createNotificationChannel(ai);

        NotificationChannel silent = new NotificationChannel(
            CHANNEL_SILENT,
            "Silent CloudLab Alerts",
            NotificationManager.IMPORTANCE_DEFAULT
        );
        silent.setDescription("CloudLab notifications when sound is muted inside the app.");
        silent.setSound(null, null);
        silent.enableVibration(false);
        nm.createNotificationChannel(silent);
    }

    private boolean hasNotificationPermission() {
        Context ctx = getContext();
        if (!NotificationManagerCompat.from(ctx).areNotificationsEnabled()) {
            return false;
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            return getPermissionState("notifications") == PermissionState.GRANTED;
        }
        return true;
    }

    @PluginMethod
    public void getStatus(PluginCall call) {
        JSObject res = new JSObject();
        res.put("granted", hasNotificationPermission());
        res.put("backgroundRunning", CloudLabAlertService.isRunning);
        call.resolve(res);
    }

    @PluginMethod
    public void requestPermission(PluginCall call) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
            && getPermissionState("notifications") != PermissionState.GRANTED) {
            requestPermissionForAlias("notifications", call, "notificationPermCallback");
            return;
        }
        JSObject res = new JSObject();
        res.put("granted", hasNotificationPermission());
        call.resolve(res);
    }

    @PermissionCallback
    private void notificationPermCallback(PluginCall call) {
        JSObject res = new JSObject();
        res.put("granted", hasNotificationPermission());
        call.resolve(res);
    }

    @PluginMethod
    public void showNotification(PluginCall call) {
        String title = call.getString("title", "CloudLab");
        String body = call.getString("body", "");
        String category = call.getString("category", "system");
        String severity = call.getString("severity", "info");
        boolean playSound = Boolean.TRUE.equals(call.getBoolean("playSound", true));

        if (!hasNotificationPermission()) {
            call.reject("Android notification permission not granted.");
            return;
        }

        createNotificationChannels();
        Context ctx = getContext();

        String channelId;
        if (!playSound) {
            channelId = CHANNEL_SILENT;
        } else if ("error".equalsIgnoreCase(severity) || "warning".equalsIgnoreCase(severity)) {
            channelId = CHANNEL_ALERTS;
        } else if ("ai".equalsIgnoreCase(category) || "security".equalsIgnoreCase(category)) {
            channelId = CHANNEL_AI;
        } else {
            channelId = CHANNEL_EVENTS;
        }

        Intent launchIntent = new Intent(ctx, MainActivity.class);
        launchIntent.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        int notifId = nextId.incrementAndGet();
        PendingIntent pendingIntent = PendingIntent.getActivity(
            ctx,
            notifId,
            launchIntent,
            PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE
        );

        NotificationCompat.Builder builder = new NotificationCompat.Builder(ctx, channelId)
            .setSmallIcon(R.mipmap.ic_launcher)
            .setContentTitle(title != null ? title : "CloudLab")
            .setContentText(body != null ? body : "")
            .setStyle(new NotificationCompat.BigTextStyle().bigText(body != null ? body : ""))
            .setAutoCancel(true)
            .setContentIntent(pendingIntent)
            .setPriority(
                playSound ? NotificationCompat.PRIORITY_HIGH : NotificationCompat.PRIORITY_DEFAULT
            );

        if (playSound) {
            Uri sound = RingtoneManager.getDefaultUri(RingtoneManager.TYPE_NOTIFICATION);
            builder.setSound(sound);
            if ("error".equalsIgnoreCase(severity)) {
                builder.setVibrate(new long[] { 0, 220, 120, 260 });
            } else {
                builder.setVibrate(new long[] { 0, 140 });
            }
        } else {
            builder.setSilent(true);
        }

        try {
            NotificationManagerCompat.from(ctx).notify(notifId, builder.build());
            JSObject res = new JSObject();
            res.put("shown", true);
            res.put("id", notifId);
            call.resolve(res);
        } catch (SecurityException se) {
            call.reject("Missing POST_NOTIFICATIONS permission: " + se.getMessage());
        }
    }

    @PluginMethod
    public void setBackgroundMonitoring(PluginCall call) {
        boolean enabled = Boolean.TRUE.equals(call.getBoolean("enabled", false));
        String desktopName = call.getString("desktopName", "CloudLab Desktop");
        Context ctx = getContext();

        try {
            Intent svcIntent = new Intent(ctx, CloudLabAlertService.class);
            if (enabled) {
                svcIntent.putExtra("desktopName", desktopName);
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                    ctx.startForegroundService(svcIntent);
                } else {
                    ctx.startService(svcIntent);
                }
            } else {
                ctx.stopService(svcIntent);
            }
            JSObject res = new JSObject();
            res.put("running", enabled);
            call.resolve(res);
        } catch (Exception e) {
            call.reject("Could not toggle background alert service: " + e.getMessage());
        }
    }
}
