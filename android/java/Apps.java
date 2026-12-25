package com.rustbox.phone;

import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.drawable.Drawable;
import android.os.SystemClock;
import android.util.Log;

import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/**
 * The phone's own apps for the widget "phoneapps": their names and icons, and opening one. Rust
 * asks while it draws, so everything slow happens on a thread of its own and is handed over by a
 * later call. Nothing of this leaves the phone.
 */
final class Apps {
    /** Side of an icon in pixels (ICON_PX in phoneapps.rs). */
    private static final int ICON = 96;
    /** Apps come and go: look again after this time. */
    private static final long FRESH_MS = 50_000;
    private static final String TAG = "RustBoxApps";

    private static final ExecutorService WORKER = Executors.newSingleThreadExecutor(r -> {
        Thread t = new Thread(r, "rustbox-apps");
        t.setDaemon(true);
        return t;
    });
    private static volatile byte[] list;
    private static long readAt;
    private static final Map<String, byte[]> ICONS = new ConcurrentHashMap<>();
    private static final Set<String> ASKED = ConcurrentHashMap.newKeySet();

    private Apps() {}

    /** Lines of "package, tab, name" in UTF-8; null until they are known. */
    static synchronized byte[] list(final Context context) {
        long now = SystemClock.elapsedRealtime();
        if (readAt == 0 || now - readAt > FRESH_MS) {
            readAt = now;
            WORKER.execute(() -> {
                try {
                    list = read(context);
                } catch (RuntimeException e) {
                    Log.w(TAG, "list", e);
                }
            });
        }
        return list;
    }

    private static byte[] read(Context context) {
        PackageManager pm = context.getPackageManager();
        Intent launcher = new Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER);
        StringBuilder out = new StringBuilder();
        for (ResolveInfo r : pm.queryIntentActivities(launcher, 0)) {
            String name = r.activityInfo.packageName;
            if (!name.equals(context.getPackageName())) {
                String label = String.valueOf(r.loadLabel(pm)).replace('\n', ' ').replace('\t', ' ');
                out.append(name).append('\t').append(label).append('\n');
            }
        }
        return out.toString().getBytes(StandardCharsets.UTF_8);
    }

    /** ICON x ICON pixels RGBA, once; null while it is drawn; empty when there is no icon. */
    static byte[] icon(final Context context, final String name) {
        byte[] done = ICONS.remove(name);
        if (done != null) {
            ASKED.remove(name);
        } else if (ASKED.add(name)) {
            WORKER.execute(() -> ICONS.put(name, paint(context, name)));
        }
        return done;
    }

    private static byte[] paint(Context context, String name) {
        try {
            Drawable icon = context.getPackageManager().getApplicationIcon(name);
            Bitmap picture = Bitmap.createBitmap(ICON, ICON, Bitmap.Config.ARGB_8888);
            icon.setBounds(0, 0, ICON, ICON);
            icon.draw(new Canvas(picture));
            ByteBuffer pixels = ByteBuffer.allocate(ICON * ICON * 4);
            picture.copyPixelsToBuffer(pixels);
            picture.recycle();
            return pixels.array();
        } catch (PackageManager.NameNotFoundException | RuntimeException e) {
            Log.w(TAG, "icon of " + name, e);
            return new byte[0];
        }
    }

    static void open(final Activity activity, final String name) {
        activity.runOnUiThread(() -> {
            try {
                Intent start = activity.getPackageManager().getLaunchIntentForPackage(name);
                if (start != null) {
                    activity.startActivity(start);
                }
            } catch (RuntimeException e) {
                Log.w(TAG, "open " + name, e);
            }
        });
    }
}
