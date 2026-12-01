package io.github.tome;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.os.Build;
import android.os.IBinder;

/**
 * Foreground service that keeps Tome alive while it plays, with a media
 * notification and a MediaSession for lock screen, headset and Bluetooth
 * controls. Controls go to Rust through {@link #nativeCommand}.
 */
public class PlaybackService extends Service {
    static final String EXTRA_PLAYING = "playing";
    static final String EXTRA_TITLE = "title";
    static final String EXTRA_TEXT = "text";
    static final String EXTRA_COVER = "cover";
    private static final String EXTRA_COMMAND = "command";
    private static final String ACTION_COMMAND = "io.github.tome.COMMAND";
    private static final String CHANNEL = "playback";
    private static final int NOTIFICATION = 1;

    // Codes understood by src/android/media.rs.
    private static final int CMD_PLAY_PAUSE = 0;
    private static final int CMD_PLAY = 1;
    private static final int CMD_PAUSE = 2;
    private static final int CMD_NEXT = 3;
    private static final int CMD_PREVIOUS = 4;
    private static final int CMD_REWIND = 5;
    private static final int CMD_FORWARD = 6;
    private static final int CMD_STOP = 7;

    /** The running service, touched on the main thread only. */
    static PlaybackService instance;

    private MediaSession session;
    private boolean foreground;

    static native void nativeCommand(int code);

    @Override
    public void onCreate() {
        super.onCreate();
        instance = this;
        NotificationChannel channel = new NotificationChannel(
                CHANNEL, "Playback", NotificationManager.IMPORTANCE_LOW);
        channel.setShowBadge(false);
        getSystemService(NotificationManager.class).createNotificationChannel(channel);
        session = new MediaSession(this, "Tome");
        session.setCallback(new MediaSession.Callback() {
            @Override public void onPlay() { nativeCommand(CMD_PLAY); }
            @Override public void onPause() { nativeCommand(CMD_PAUSE); }
            @Override public void onSkipToNext() { nativeCommand(CMD_NEXT); }
            @Override public void onSkipToPrevious() { nativeCommand(CMD_PREVIOUS); }
            @Override public void onRewind() { nativeCommand(CMD_REWIND); }
            @Override public void onFastForward() { nativeCommand(CMD_FORWARD); }
            @Override public void onStop() { nativeCommand(CMD_STOP); }
        });
        session.setActive(true);
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent != null && ACTION_COMMAND.equals(intent.getAction())) {
            nativeCommand(intent.getIntExtra(EXTRA_COMMAND, CMD_PLAY_PAUSE));
            return START_NOT_STICKY;
        }
        if (intent != null) {
            show(intent.getBooleanExtra(EXTRA_PLAYING, false),
                    intent.getStringExtra(EXTRA_TITLE),
                    intent.getStringExtra(EXTRA_TEXT),
                    intent.getStringExtra(EXTRA_COVER));
        }
        return START_NOT_STICKY;
    }

    /** Updates the session and notification; the first call goes foreground. */
    void show(boolean playing, String title, String text, String cover) {
        long actions = PlaybackState.ACTION_PLAY | PlaybackState.ACTION_PAUSE
                | PlaybackState.ACTION_PLAY_PAUSE | PlaybackState.ACTION_SKIP_TO_NEXT
                | PlaybackState.ACTION_SKIP_TO_PREVIOUS | PlaybackState.ACTION_REWIND
                | PlaybackState.ACTION_FAST_FORWARD | PlaybackState.ACTION_STOP;
        int state = playing ? PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED;
        session.setPlaybackState(new PlaybackState.Builder()
                .setActions(actions)
                .setState(state, PlaybackState.PLAYBACK_POSITION_UNKNOWN, playing ? 1f : 0f)
                .build());
        Bitmap art = cover == null || cover.isEmpty() ? null : BitmapFactory.decodeFile(cover);
        session.setMetadata(new MediaMetadata.Builder()
                .putString(MediaMetadata.METADATA_KEY_TITLE, text)
                .putString(MediaMetadata.METADATA_KEY_ARTIST, title)
                .putString(MediaMetadata.METADATA_KEY_ALBUM, title)
                .putBitmap(MediaMetadata.METADATA_KEY_ART, art)
                .build());
        Notification notification = build(playing, title, text, art);
        if (!foreground) {
            if (Build.VERSION.SDK_INT >= 29) {
                startForeground(NOTIFICATION, notification,
                        ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
            } else {
                startForeground(NOTIFICATION, notification);
            }
            foreground = true;
            return;
        }
        getSystemService(NotificationManager.class).notify(NOTIFICATION, notification);
    }

    private Notification build(boolean playing, String title, String text, Bitmap art) {
        Intent open = new Intent(this, TomeActivity.class)
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP);
        PendingIntent content = PendingIntent.getActivity(
                this, 0, open, PendingIntent.FLAG_IMMUTABLE);
        Notification.Action toggle = playing
                ? action(android.R.drawable.ic_media_pause, "Pause", CMD_PAUSE)
                : action(android.R.drawable.ic_media_play, "Play", CMD_PLAY);
        return new Notification.Builder(this, CHANNEL)
                .setSmallIcon(android.R.drawable.ic_media_play)
                .setContentTitle(title)
                .setContentText(text)
                .setLargeIcon(art)
                .setContentIntent(content)
                .setOngoing(playing)
                .setVisibility(Notification.VISIBILITY_PUBLIC)
                .addAction(action(android.R.drawable.ic_media_rew, "Rewind", CMD_REWIND))
                .addAction(toggle)
                .addAction(action(android.R.drawable.ic_media_ff, "Forward", CMD_FORWARD))
                .setStyle(new Notification.MediaStyle()
                        .setMediaSession(session.getSessionToken())
                        .setShowActionsInCompactView(0, 1, 2))
                .build();
    }

    private Notification.Action action(int icon, String label, int command) {
        Intent intent = new Intent(this, PlaybackService.class)
                .setAction(ACTION_COMMAND)
                .putExtra(EXTRA_COMMAND, command);
        PendingIntent pending = PendingIntent.getService(
                this, command, intent, PendingIntent.FLAG_IMMUTABLE);
        return new Notification.Action.Builder(icon, label, pending).build();
    }

    @Override
    public void onTaskRemoved(Intent rootIntent) {
        nativeCommand(CMD_PAUSE);
        stopSelf();
    }

    @Override
    public void onDestroy() {
        instance = null;
        session.release();
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
