package io.github.tome;

import android.Manifest;
import android.app.NativeActivity;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import android.provider.Settings;
import android.view.WindowInsets;

import java.util.ArrayList;

/**
 * The NativeActivity that runs Tome's Rust UI. The Rust side calls these
 * methods over JNI (see src/android/bridge.rs); none of them block.
 */
public class TomeActivity extends NativeActivity {
    static {
        // Registers the library with this class loader so the service's
        // native method resolves; NativeActivity loads it again by name.
        System.loadLibrary("tome_android");
    }

    /** Asks for the audio-reading and notification permissions once. */
    public void requestStorage() {
        runOnUiThread(() -> {
            ArrayList<String> wanted = new ArrayList<>();
            if (Build.VERSION.SDK_INT >= 33) {
                wanted.add(Manifest.permission.READ_MEDIA_AUDIO);
                wanted.add(Manifest.permission.POST_NOTIFICATIONS);
            } else {
                wanted.add(Manifest.permission.READ_EXTERNAL_STORAGE);
            }
            wanted.removeIf(p -> checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED);
            if (!wanted.isEmpty()) {
                requestPermissions(wanted.toArray(new String[0]), 1);
            }
        });
    }

    /** Whether Tome can read every file, not only audio, in shared storage. */
    public boolean hasAllFilesAccess() {
        if (Build.VERSION.SDK_INT >= 30) {
            return Environment.isExternalStorageManager();
        }
        return checkSelfPermission(Manifest.permission.READ_EXTERNAL_STORAGE)
                == PackageManager.PERMISSION_GRANTED;
    }

    /** Opens the "All files access" page for Tome (or the runtime prompt). */
    public void openAllFilesSettings() {
        runOnUiThread(() -> {
            if (Build.VERSION.SDK_INT < 30) {
                requestPermissions(new String[] {Manifest.permission.READ_EXTERNAL_STORAGE}, 2);
                return;
            }
            Uri app = Uri.parse("package:" + getPackageName());
            try {
                startActivity(new Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, app));
            } catch (RuntimeException e) {
                startActivity(new Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION));
            }
        });
    }

    /**
     * Pixels at the bottom of the window covered by the navigation bar or
     * the on-screen keyboard; NativeActivity draws underneath both.
     */
    public int bottomInset() {
        WindowInsets insets = getWindow().getDecorView().getRootWindowInsets();
        if (insets == null) {
            return 0;
        }
        if (Build.VERSION.SDK_INT >= 30) {
            int types = WindowInsets.Type.navigationBars() | WindowInsets.Type.ime();
            return insets.getInsets(types).bottom;
        }
        return insets.getSystemWindowInsetBottom();
    }

    /** Pixels at the top of the window covered by the status bar or a cutout. */
    public int topInset() {
        WindowInsets insets = getWindow().getDecorView().getRootWindowInsets();
        if (insets == null) {
            return 0;
        }
        if (Build.VERSION.SDK_INT >= 30) {
            int types = WindowInsets.Type.statusBars() | WindowInsets.Type.displayCutout();
            return insets.getInsets(types).top;
        }
        return insets.getSystemWindowInsetTop();
    }

    /** Back on the top-level page: leave Tome running, like the home button. */
    public void goHome() {
        runOnUiThread(() -> moveTaskToBack(true));
    }

    /** Starts, updates or stops the playback notification service. */
    public void updateSession(
            boolean active, boolean playing, String title, String text, String cover) {
        runOnUiThread(() -> {
            if (!active) {
                stopService(new Intent(this, PlaybackService.class));
                return;
            }
            PlaybackService running = PlaybackService.instance;
            if (running != null) {
                running.show(playing, title, text, cover);
                return;
            }
            Intent start = new Intent(this, PlaybackService.class)
                    .putExtra(PlaybackService.EXTRA_PLAYING, playing)
                    .putExtra(PlaybackService.EXTRA_TITLE, title)
                    .putExtra(PlaybackService.EXTRA_TEXT, text)
                    .putExtra(PlaybackService.EXTRA_COVER, cover);
            startForegroundService(start);
        });
    }
}
