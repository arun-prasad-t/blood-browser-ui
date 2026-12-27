package com.bloodkite.browser

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.drawable.Icon
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.Log
import com.bloodkite.browser.page.Media
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.Executors

/**
 * The notification for what a page plays, with its buttons, and the reason Android lets it go on playing while the
 * app is out of sight. Headphone buttons, watches and the lock screen reach the page through its media session.
 */
class MediaService : Service() {
    private val main = Handler(Looper.getMainLooper())
    private lateinit var session: MediaSession

    /** Between two songs nothing plays for a moment. A service that stepped back then couldn't return. */
    private val stepBack = Runnable { stopForeground(STOP_FOREGROUND_DETACH) }

    private val unplugged = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = control("pause")
    }

    override fun onBind(intent: Intent): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        running = this
        getSystemService(NotificationManager::class.java)
            .createNotificationChannel(NotificationChannel(CHANNEL, "Playing now", NotificationManager.IMPORTANCE_LOW).apply { setShowBadge(false) })
        session = MediaSession(this, "Bloodkite").apply {
            setCallback(object : MediaSession.Callback() {
                override fun onPlay() = control("play")
                override fun onPause() = control("pause")
                override fun onStop() = control("pause")
                override fun onSeekTo(pos: Long) = control("seek:${pos / 1000.0}")
                override fun onSkipToNext() = control("next")
                override fun onSkipToPrevious() = control("previous")
                override fun onRewind() = control("back")
                override fun onFastForward() = control("forward")
                override fun onCustomAction(action: String, extras: Bundle?) = control(action)
            })
            isActive = true
        }
        registerReceiver(unplugged, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY))
    }

    override fun onStartCommand(intent: Intent?, flags: Int, id: Int): Int {
        when (val action = intent?.action) {
            // Android closes an app that was asked to come to the front and didn't, even when it has nothing left to show.
            null -> {
                toFront()
                if (now == null) stopSelf() else update()
            }
            SWIPED -> {
                control("pause")
                end()
            }
            else -> if (now == null) stopSelf() else control(action)
        }
        return START_NOT_STICKY
    }

    private fun toFront() {
        val shown = notification()
        if (Build.VERSION.SDK_INT >= 29) startForeground(ID, shown, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK) else startForeground(ID, shown)
    }

    @SuppressLint("NotificationPermission") // Android shows media notifications without asking.
    private fun update() {
        val media = now ?: return
        session.setMetadata(MediaMetadata.Builder()
            .putString(MediaMetadata.METADATA_KEY_TITLE, media.title)
            .putString(MediaMetadata.METADATA_KEY_ARTIST, media.artist)
            .putLong(MediaMetadata.METADATA_KEY_DURATION, if (media.duration < 0) -1 else (media.duration * 1000).toLong())
            .apply { picture?.let { putBitmap(MediaMetadata.METADATA_KEY_ART, it) } }.build())
        var can = PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE or PlaybackState.ACTION_STOP or
            PlaybackState.ACTION_REWIND or PlaybackState.ACTION_FAST_FORWARD
        if (media.duration >= 0) can = can or PlaybackState.ACTION_SEEK_TO
        if (media.hasNext) can = can or PlaybackState.ACTION_SKIP_TO_NEXT
        if (media.hasPrevious) can = can or PlaybackState.ACTION_SKIP_TO_PREVIOUS
        session.setPlaybackState(PlaybackState.Builder().setActions(can)
            .setState(if (media.playing) PlaybackState.STATE_PLAYING else PlaybackState.STATE_PAUSED, (media.position * 1000).toLong(), media.rate.toFloat()).apply {
                // From Android 13 on, the buttons come from here and not from the notification.
                if (!media.hasPrevious) addCustomAction("back", "Back 10 seconds", R.drawable.ic_rotate_ccw)
                if (!media.hasNext) addCustomAction("forward", "Forward 10 seconds", R.drawable.ic_rotate_cw)
            }.build())
        main.removeCallbacks(stepBack)
        if (media.playing) {
            try {
                toFront()
                return
            } catch (e: IllegalStateException) {
                // Played again long after a pause, with the app out of sight. It plays on for as long as Android allows.
                Log.w("Browser", "Not in front", e)
            }
        } else main.postDelayed(stepBack, 30_000)
        getSystemService(NotificationManager::class.java).notify(ID, notification())
    }

    private fun notification(): Notification {
        val media = now
        fun press(action: String) = PendingIntent.getService(this, action.hashCode(), Intent(this, MediaService::class.java).setAction(action), PendingIntent.FLAG_IMMUTABLE)
        fun button(icon: Int, name: String, action: String) = Notification.Action.Builder(Icon.createWithResource(this, icon), name, press(action)).build()
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java).setAction(MainActivity.SHOW_PLAYING), PendingIntent.FLAG_IMMUTABLE)
        return Notification.Builder(this, CHANNEL).setSmallIcon(R.drawable.ic_play).setContentTitle(media?.title).setContentText(media?.artist)
            .setLargeIcon(picture).setContentIntent(open).setDeleteIntent(press(SWIPED)).setShowWhen(false).setOngoing(media?.playing == true)
            .setCategory(Notification.CATEGORY_TRANSPORT).setVisibility(Notification.VISIBILITY_PUBLIC)
            .addAction(if (media?.hasPrevious == true) button(R.drawable.ic_skip_back, "Previous", "previous") else button(R.drawable.ic_rotate_ccw, "Back 10 seconds", "back"))
            .addAction(if (media?.playing == true) button(R.drawable.ic_pause, "Pause", "pause") else button(R.drawable.ic_play, "Play", "play"))
            .addAction(if (media?.hasNext == true) button(R.drawable.ic_skip_forward, "Next", "next") else button(R.drawable.ic_rotate_cw, "Forward 10 seconds", "forward"))
            .setStyle(Notification.MediaStyle().setMediaSession(session.sessionToken).setShowActionsInCompactView(0, 1, 2)).build()
    }

    override fun onDestroy() {
        running = null
        main.removeCallbacks(stepBack)
        unregisterReceiver(unplugged)
        session.release()
        stopForeground(STOP_FOREGROUND_REMOVE)
        getSystemService(NotificationManager::class.java).cancel(ID)
        super.onDestroy()
    }

    /** All on the main thread. */
    companion object {
        const val CHANNEL = "media"
        private const val ID = 1
        private const val SWIPED = "swiped"
        private const val ART = 512

        private val main = Handler(Looper.getMainLooper())
        private val loader = Executors.newSingleThreadExecutor { Thread(it, "art").apply { isDaemon = true } }
        private var running: MediaService? = null
        private var now: Media? = null
        private var control: (String) -> Unit = {}
        private var picture: Bitmap? = null
        private var pictureOf = ""

        fun show(context: Context, media: Media, control: (String) -> Unit) {
            // A page that only paused gets no notification of its own.
            if (now == null && !media.playing) return
            now = media
            this.control = control
            loadPicture(media.art)
            running?.let { return it.update() }
            if (!media.playing) return
            try {
                context.startForegroundService(Intent(context, MediaService::class.java))
            } catch (e: IllegalStateException) {
                Log.w("Browser", "Android allows no media notification now", e)
            }
        }

        fun end() {
            now = null
            control = {}
            picture = null
            pictureOf = ""
            running?.stopSelf()
        }

        private fun loadPicture(url: String) {
            if (url == pictureOf) return
            pictureOf = url
            picture = null
            if (url.isEmpty()) return
            loader.execute {
                val loaded = runCatching { fetch(url) }.getOrNull()
                main.post {
                    if (pictureOf == url && loaded != null) {
                        picture = loaded
                        running?.update()
                    }
                }
            }
        }

        private fun fetch(url: String): Bitmap? {
            val c = URL(url).openConnection() as HttpURLConnection
            c.connectTimeout = 5000
            c.readTimeout = 5000
            val bytes = try {
                c.inputStream.use { from ->
                    val all = java.io.ByteArrayOutputStream()
                    val part = ByteArray(16 * 1024)
                    while (true) {
                        val n = from.read(part)
                        if (n < 0) break
                        all.write(part, 0, n)
                        if (all.size() > 4 * 1024 * 1024) return null
                    }
                    all.toByteArray()
                }
            } finally {
                c.disconnect()
            }
            val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, size)
            var less = 1
            while (minOf(size.outWidth, size.outHeight) / (less * 2) >= ART) less *= 2
            return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = less })
        }
    }
}
