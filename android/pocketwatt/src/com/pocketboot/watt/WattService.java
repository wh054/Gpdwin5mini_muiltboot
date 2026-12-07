package com.pocketboot.watt;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.Service;
import android.content.Intent;
import android.content.SharedPreferences;
import android.graphics.Color;
import android.graphics.PixelFormat;
import android.graphics.Typeface;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.provider.Settings;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.WindowManager;
import android.widget.TextView;

import java.io.BufferedReader;
import java.io.File;
import java.io.FileReader;
import java.util.Locale;

public class WattService extends Service {
    public static final String PREFS = "pocketwatt_prefs";
    public static final String KEY_OFFSET_X = "offset_x_center";
    public static final String KEY_OFFSET_Y = "offset_y";
    public static final String KEY_TEXT_SP = "text_sp";
    public static final String ACTION_UPDATE_LAYOUT = "com.pocketboot.watt.UPDATE_LAYOUT";

    private static final String CHANNEL_ID = "pocketwatt_channel";
    private static final int NOTIF_ID = 1001;

    private WindowManager wm;
    private TextView tv;
    private WindowManager.LayoutParams lp;
    private final Handler handler = new Handler(Looper.getMainLooper());
    private File batteryDir;

    private final Runnable ticker = new Runnable() {
        @Override
        public void run() {
            updateReading();
            handler.postDelayed(this, 2000);
        }
    };

    @Override
    public void onCreate() {
        super.onCreate();
        startForegroundSafe();
        batteryDir = findBatteryDir();
        if (Settings.canDrawOverlays(this)) {
            createOverlay();
            handler.post(ticker);
        }
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent != null && ACTION_UPDATE_LAYOUT.equals(intent.getAction())) {
            applyLayoutPrefs();
        } else if (tv == null && Settings.canDrawOverlays(this)) {
            createOverlay();
            handler.removeCallbacks(ticker);
            handler.post(ticker);
        }
        return START_STICKY;
    }

    @Override
    public void onDestroy() {
        handler.removeCallbacks(ticker);
        if (wm != null && tv != null) {
            try {
                wm.removeView(tv);
            } catch (Throwable ignored) {}
            tv = null;
        }
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    private void startForegroundSafe() {
        NotificationManager nm = (NotificationManager) getSystemService(NOTIFICATION_SERVICE);
        if (nm != null) {
            NotificationChannel ch = new NotificationChannel(
                    CHANNEL_ID, "PocketWatt Overlay", NotificationManager.IMPORTANCE_MIN);
            ch.setShowBadge(false);
            nm.createNotificationChannel(ch);
        }
        Notification notif = new Notification.Builder(this, CHANNEL_ID)
                .setContentTitle("PocketWatt")
                .setContentText("实时功耗显示运行中")
                .setSmallIcon(android.R.drawable.ic_lock_idle_charging)
                .setOngoing(true)
                .build();
        startForeground(NOTIF_ID, notif);
    }

    private void createOverlay() {
        wm = (WindowManager) getSystemService(WINDOW_SERVICE);
        if (wm == null) return;

        SharedPreferences sp = getSharedPreferences(PREFS, MODE_PRIVATE);
        int offX = sp.getInt(KEY_OFFSET_X, 0);
        int offY = sp.getInt(KEY_OFFSET_Y, 5);
        float textSp = sp.getFloat(KEY_TEXT_SP, 12.5f);

        tv = new TextView(this);
        tv.setTextColor(Color.WHITE);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, textSp);
        tv.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        tv.setShadowLayer(2.5f, 0f, 1f, 0xCC000000);
        tv.setSingleLine(true);
        tv.setText("--W");

        lp = new WindowManager.LayoutParams(
                WindowManager.LayoutParams.WRAP_CONTENT,
                WindowManager.LayoutParams.WRAP_CONTENT,
                WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE
                        | WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE
                        | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN
                        | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
                PixelFormat.TRANSLUCENT
        );
        lp.gravity = Gravity.TOP | Gravity.CENTER_HORIZONTAL;
        lp.x = offX;
        lp.y = offY;

        wm.addView(tv, lp);
    }

    private void applyLayoutPrefs() {
        if (wm == null || tv == null || lp == null) return;
        SharedPreferences sp = getSharedPreferences(PREFS, MODE_PRIVATE);
        lp.x = sp.getInt(KEY_OFFSET_X, 0);
        lp.y = sp.getInt(KEY_OFFSET_Y, 5);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, sp.getFloat(KEY_TEXT_SP, 12.5f));
        try {
            wm.updateViewLayout(tv, lp);
        } catch (Throwable ignored) {}
    }

    private File findBatteryDir() {
        File ps = new File("/sys/class/power_supply");
        File[] list = ps.listFiles();
        if (list != null) {
            for (File d : list) {
                String type = readLine(new File(d, "type"));
                if ("Battery".equalsIgnoreCase(type)) {
                    return d;
                }
            }
        }
        return new File("/sys/class/power_supply/BATT");
    }

    private void updateReading() {
        if (tv == null) return;
        if (batteryDir == null || !batteryDir.exists()) {
            batteryDir = findBatteryDir();
        }
        String status = readLine(new File(batteryDir, "status"));
        double watts = readWatts(batteryDir);
        if (Double.isNaN(watts)) {
            tv.setText("--W");
            tv.setTextColor(Color.WHITE);
            return;
        }
        boolean charging = "Charging".equalsIgnoreCase(status);
        if (charging) {
            tv.setText(String.format(Locale.US, "+%.1fW", Math.abs(watts)));
            tv.setTextColor(0xFFA7F3D0);
        } else {
            tv.setText(String.format(Locale.US, "%.1fW", Math.abs(watts)));
            tv.setTextColor(Color.WHITE);
        }
    }

    private double readWatts(File dir) {
        String p = readLine(new File(dir, "power_now"));
        if (p != null) {
            try {
                return Long.parseLong(p) / 1_000_000.0;
            } catch (NumberFormatException ignored) {}
        }
        String c = readLine(new File(dir, "current_now"));
        String v = readLine(new File(dir, "voltage_now"));
        if (c != null && v != null) {
            try {
                return (Long.parseLong(c) / 1_000_000.0) * (Long.parseLong(v) / 1_000_000.0);
            } catch (NumberFormatException ignored) {}
        }
        return Double.NaN;
    }

    private String readLine(File f) {
        if (!f.canRead()) return null;
        try (BufferedReader br = new BufferedReader(new FileReader(f))) {
            String s = br.readLine();
            return s == null ? null : s.trim();
        } catch (Throwable ignored) {
            return null;
        }
    }
}
