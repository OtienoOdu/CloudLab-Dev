package dev.cloudlab.companion;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;
import androidx.core.app.NotificationCompat;

/**
 * Lightweight Android Foreground Service that keeps CloudLab's signed WebSocket alert
 * connection alive while the user switches to other apps or turns off the screen.
 * Uses a silent IMPORTANCE_MIN notification channel so it stays unobtrusive.
 */
public class CloudLabAlertService extends Service {

    public static final String CHANNEL_BG = "cloudlab_monitor_bg";
    public static final int NOTIFICATION_ID = 4401;
    public static volatile boolean isRunning = false;

    @Override
    public void onCreate() {
        super.onCreate();
        ensureBackgroundChannel();
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        String desktopName = intent != null ? intent.getStringExtra("desktopName") : null;
        if (desktopName == null || desktopName.trim().isEmpty()) {
            desktopName = "CloudLab Desktop";
        }

        Intent launchIntent = new Intent(this, MainActivity.class);
        launchIntent.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        PendingIntent pendingIntent = PendingIntent.getActivity(
            this,
            0,
            launchIntent,
            PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE
        );

        Notification notification = new NotificationCompat.Builder(this, CHANNEL_BG)
            .setSmallIcon(R.mipmap.ic_launcher)
            .setContentTitle("CloudLab Live Alerts Active")
            .setContentText("Connected to " + desktopName + " for instant Droplet & error alerts")
            .setOngoing(true)
            .setSilent(true)
            .setPriority(NotificationCompat.PRIORITY_MIN)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setContentIntent(pendingIntent)
            .build();

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(
                NOTIFICATION_ID,
                notification,
                ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC
            );
        } else {
            startForeground(NOTIFICATION_ID, notification);
        }

        isRunning = true;
        return START_STICKY;
    }

    @Override
    public void onDestroy() {
        isRunning = false;
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    private void ensureBackgroundChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            NotificationManager nm = (NotificationManager) getSystemService(Context.NOTIFICATION_SERVICE);
            if (nm == null) return;
            NotificationChannel ch = new NotificationChannel(
                CHANNEL_BG,
                "Background Alert Connection",
                NotificationManager.IMPORTANCE_MIN
            );
            ch.setDescription("Keeps CloudLab listening for real-time server notifications in the background.");
            ch.setSound(null, null);
            ch.enableVibration(false);
            ch.setShowBadge(false);
            nm.createNotificationChannel(ch);
        }
    }
}
