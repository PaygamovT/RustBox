package com.rustbox.phone;

import android.app.Activity;
import android.app.PendingIntent;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInfo;
import android.content.pm.PackageInstaller;
import android.os.Build;
import android.system.Os;
import android.util.Log;
import android.widget.Toast;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;

/**
 * Starts the app's program (librustbox_phone.so): the newest one the PC sent, or the one inside
 * the APK. Rust downloads new versions (crates/phone/src/core/engine.rs explains the files).
 *
 * Raise SHELL when this folder's Java code or the manifest changes in a way the program can use.
 * The program goes on running in older shells down to NEEDS_SHELL (engine.rs); only when that is
 * raised too are all phones offered the whole APK. Otherwise the widget that needs it offers it.
 * 2: Apps.java.
 */
final class Engine {
    static final int SHELL = 2;

    private static final String TAG = "RustBoxEngine";
    private static final String BUNDLED = "rustbox_phone";
    private static final String INSTALL = "com.rustbox.phone.INSTALL";
    /** A version that never got as far as confirming itself in this many starts is given up. */
    private static final int MAX_TRIES = 2;

    private static boolean loaded;
    private static File dir;

    private Engine() {}

    static synchronized void load(Context context) {
        if (loaded) {
            return;
        }
        loaded = true;
        dir = new File(context.getFilesDir(), "engine");
        String file = new File(context.getApplicationInfo().nativeLibraryDir, "lib" + BUNDLED + ".so").getPath();
        forgetOnNewPackage(context);
        String next = read("next");
        File lib = new File(dir, next + ".so");
        boolean started = false;
        if (next.length() == 64 && lib.isFile()) {
            int tries = number(read("tries"));
            if (tries >= MAX_TRIES) {
                giveUp(next, lib, "did not start " + tries + " times");
            } else {
                write("tries", Integer.toString(tries + 1));
                environment(lib.getPath());
                try {
                    System.load(lib.getPath());
                    started = true;
                } catch (UnsatisfiedLinkError e) {
                    giveUp(next, lib, e.toString());
                }
            }
        }
        if (!started) {
            environment(file);
            System.loadLibrary(BUNDLED);
        }
        Log.i(TAG, "shell " + SHELL + ", program " + (started ? next : "of the package"));
    }

    /** Tells the program where it runs from. */
    private static void environment(String file) {
        try {
            Os.setenv("RUSTBOX_SHELL", Integer.toString(SHELL), true);
            Os.setenv("RUSTBOX_ENGINE_DIR", dir.getPath(), true);
            Os.setenv("RUSTBOX_ENGINE_FILE", file, true);
        } catch (android.system.ErrnoException e) {
            Log.w(TAG, "environment", e);
        }
    }

    private static void giveUp(String version, File lib, String why) {
        Log.w(TAG, "back to the program of the package: " + version + " " + why);
        write("bad", read("bad") + "\n" + version);
        new File(dir, "next").delete();
        new File(dir, "tries").delete();
        new File(dir, "updated").delete();
        lib.delete();
    }

    /** A freshly installed APK brings its own program: older downloads must not win over it. */
    private static void forgetOnNewPackage(Context context) {
        try {
            PackageInfo p = context.getPackageManager().getPackageInfo(context.getPackageName(), 0);
            String id = Long.toString(p.lastUpdateTime);
            if (!id.equals(read("package"))) {
                File[] files = dir.listFiles();
                if (files != null) {
                    for (File f : files) {
                        f.delete();
                    }
                }
                write("package", id);
            }
        } catch (android.content.pm.PackageManager.NameNotFoundException e) {
            Log.w(TAG, "package", e);
        }
    }

    /** The user left the app the normal way, so this version did start. */
    static void paused() {
        if (dir != null) {
            new File(dir, "tries").delete();
        }
    }

    /** Start the app in a new process: a loaded library cannot be replaced. */
    static void restart(final Activity activity) {
        activity.runOnUiThread(() -> {
            Intent i = Intent.makeRestartActivityTask(new ComponentName(activity, MainActivity.class));
            activity.startActivity(i);
            Runtime.getRuntime().exit(0);
        });
    }

    /** Hand the downloaded APK to Android. The user confirms, at least the first time. */
    static void install(final Activity activity, final String path) {
        new Thread(() -> {
            try {
                PackageInstaller installer = activity.getPackageManager().getPackageInstaller();
                PackageInstaller.SessionParams p =
                        new PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL);
                p.setAppPackageName(activity.getPackageName());
                if (Build.VERSION.SDK_INT >= 31) {
                    p.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED);
                }
                int id = installer.createSession(p);
                try (PackageInstaller.Session s = installer.openSession(id)) {
                    File apk = new File(path);
                    try (InputStream in = new FileInputStream(apk);
                            OutputStream out = s.openWrite("rustbox", 0, apk.length())) {
                        copy(in, out);
                        s.fsync(out);
                    }
                    Intent back = new Intent(activity, MainActivity.class).setAction(INSTALL);
                    int flags = PendingIntent.FLAG_UPDATE_CURRENT
                            | (Build.VERSION.SDK_INT >= 31 ? PendingIntent.FLAG_MUTABLE : 0);
                    s.commit(PendingIntent.getActivity(activity, id, back, flags).getIntentSender());
                }
            } catch (IOException | RuntimeException e) {
                Log.w(TAG, "install", e);
            }
        }, "rustbox-install").start();
    }

    /** Android's answer to {@link #install}. */
    static void result(Activity activity, Intent intent) {
        if (intent == null || !INSTALL.equals(intent.getAction())) {
            return;
        }
        int status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE);
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            Intent confirm = intent.getParcelableExtra(Intent.EXTRA_INTENT);
            if (confirm != null) {
                activity.startActivity(confirm);
            }
        } else if (status != PackageInstaller.STATUS_SUCCESS) {
            String why = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE);
            Log.w(TAG, "not installed: " + status + " " + why);
            Toast.makeText(activity, "RustBox: " + why, Toast.LENGTH_LONG).show();
        }
    }

    private static int number(String s) {
        try {
            return Integer.parseInt(s);
        } catch (NumberFormatException e) {
            return 0;
        }
    }

    private static void copy(InputStream in, OutputStream out) throws IOException {
        byte[] buf = new byte[64 * 1024];
        for (int n; (n = in.read(buf)) > 0; ) {
            out.write(buf, 0, n);
        }
    }

    private static String read(String name) {
        File f = new File(dir, name);
        if (!f.isFile()) {
            return "";
        }
        try (InputStream in = new FileInputStream(f)) {
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            copy(in, out);
            return out.toString("UTF-8").trim();
        } catch (IOException e) {
            return "";
        }
    }

    private static void write(String name, String text) {
        dir.mkdirs();
        try (OutputStream out = new FileOutputStream(new File(dir, name))) {
            out.write(text.getBytes("UTF-8"));
        } catch (IOException e) {
            Log.w(TAG, name, e);
        }
    }
}
