package com.pocketboot.watt;

import android.app.Activity;
import android.content.Intent;
import android.content.SharedPreferences;
import android.net.Uri;
import android.os.Bundle;
import android.provider.Settings;
import android.view.Gravity;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;

public class MainActivity extends Activity {
    private TextView infoView;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setGravity(Gravity.CENTER_HORIZONTAL);
        root.setPadding(48, 64, 48, 48);

        TextView title = new TextView(this);
        title.setText("PocketWatt 状态栏实时功耗");
        title.setTextSize(20);
        root.addView(title);

        infoView = new TextView(this);
        infoView.setPadding(0, 24, 0, 24);
        root.addView(infoView);

        Button btnStart = new Button(this);
        btnStart.setText("启动 / 刷新显示");
        btnStart.setOnClickListener(v -> {
            if (!Settings.canDrawOverlays(this)) {
                startActivity(new Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION,
                        Uri.parse("package:" + getPackageName())));
                return;
            }
            startForegroundService(new Intent(this, WattService.class));
            refreshInfo();
        });
        root.addView(btnStart);

        Button btnStop = new Button(this);
        btnStop.setText("停止显示");
        btnStop.setOnClickListener(v -> {
            stopService(new Intent(this, WattService.class));
            refreshInfo();
        });
        root.addView(btnStop);

        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER);
        row.setPadding(0, 24, 0, 0);

        Button btnLeft = new Button(this);
        btnLeft.setText("左移 10px");
        btnLeft.setOnClickListener(v -> shift(-10, 0));
        row.addView(btnLeft);

        Button btnRight = new Button(this);
        btnRight.setText("右移 10px");
        btnRight.setOnClickListener(v -> shift(10, 0));
        row.addView(btnRight);

        Button btnUp = new Button(this);
        btnUp.setText("上移 2px");
        btnUp.setOnClickListener(v -> shift(0, -2));
        row.addView(btnUp);

        Button btnDown = new Button(this);
        btnDown.setText("下移 2px");
        btnDown.setOnClickListener(v -> shift(0, 2));
        row.addView(btnDown);

        root.addView(row);
        setContentView(root);

        if (Settings.canDrawOverlays(this)) {
            startForegroundService(new Intent(this, WattService.class));
        }
        refreshInfo();
    }

    private void shift(int dx, int dy) {
        SharedPreferences sp = getSharedPreferences(WattService.PREFS, MODE_PRIVATE);
        int x = sp.getInt(WattService.KEY_OFFSET_X, 0) + dx;
        int y = Math.max(0, sp.getInt(WattService.KEY_OFFSET_Y, 5) + dy);
        sp.edit().putInt(WattService.KEY_OFFSET_X, x).putInt(WattService.KEY_OFFSET_Y, y).apply();
        Intent i = new Intent(this, WattService.class);
        i.setAction(WattService.ACTION_UPDATE_LAYOUT);
        startForegroundService(i);
        refreshInfo();
    }

    private void refreshInfo() {
        SharedPreferences sp = getSharedPreferences(WattService.PREFS, MODE_PRIVATE);
        int x = sp.getInt(WattService.KEY_OFFSET_X, 0);
        int y = sp.getInt(WattService.KEY_OFFSET_Y, 5);
        infoView.setText("顶部居中偏移：水平 " + x + "px，顶距 " + y + "px\n悬浮窗权限：" +
                (Settings.canDrawOverlays(this) ? "已授权" : "未授权"));
    }
}
