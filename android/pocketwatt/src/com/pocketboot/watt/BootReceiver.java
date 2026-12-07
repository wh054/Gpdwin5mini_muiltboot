package com.pocketboot.watt;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.provider.Settings;

public class BootReceiver extends BroadcastReceiver {
    @Override
    public void onReceive(Context context, Intent intent) {
        if (intent != null && Intent.ACTION_BOOT_COMPLETED.equals(intent.getAction())) {
            if (Settings.canDrawOverlays(context)) {
                context.startForegroundService(new Intent(context, WattService.class));
            }
        }
    }
}
