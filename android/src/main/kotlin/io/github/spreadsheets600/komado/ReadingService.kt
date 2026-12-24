package io.github.spreadsheets600.komado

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
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.util.Log
import org.json.JSONObject

class ReadingService : Service() {
    private lateinit var session: MediaSession
    private lateinit var awake: PowerManager.WakeLock
    private var focused = false
    private var interrupted = false

    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
        .setAudioAttributes(
            AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                .build(),
        )
        .setOnAudioFocusChangeListener { change ->
            when (change) {
                AudioManager.AUDIOFOCUS_GAIN -> if (interrupted) event("play")
                AudioManager.AUDIOFOCUS_LOSS_TRANSIENT, AudioManager.AUDIOFOCUS_LOSS -> if (!paused()) {
                    interrupted = change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT
                    focused = interrupted
                    event("pause")
                }
            }
        }
        .build()

    private val unplugged = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = event("pause")
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        session = MediaSession(this, "komado")
        session.setCallback(object : MediaSession.Callback() {
            override fun onPlay() = event("play")
            override fun onPause() = event("pause")
            override fun onStop() = event("stop")
            override fun onSkipToNext() = event("next")
            override fun onSkipToPrevious() = event("previous")
            override fun onFastForward() = event("next")
            override fun onRewind() = event("previous")
        })
        session.isActive = true
        awake = getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "komado:reading")
        registerReceiver(unplugged, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY))
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        intent?.action?.let(::event)
        running = this
        show()
        if (now.isEmpty()) stopSelf()
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        running = null
        unregisterReceiver(unplugged)
        getSystemService(AudioManager::class.java).abandonAudioFocusRequest(focus)
        if (awake.isHeld) awake.release()
        session.release()
    }

    private fun show() {
        val about = if (now.isEmpty()) JSONObject() else JSONObject(now)
        val paused = paused()
        val (title, body) = about.optString("title") to about.optString("body")
        val state = if (paused) PlaybackState.STATE_PAUSED else PlaybackState.STATE_PLAYING
        val can = PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE or
            PlaybackState.ACTION_STOP or PlaybackState.ACTION_SKIP_TO_NEXT or PlaybackState.ACTION_SKIP_TO_PREVIOUS
        session.setPlaybackState(
            PlaybackState.Builder()
                .setActions(can)
                .setState(state, PlaybackState.PLAYBACK_POSITION_UNKNOWN, 1f)
                .build(),
        )
        session.setMetadata(
            MediaMetadata.Builder()
                .putString(MediaMetadata.METADATA_KEY_TITLE, body)
                .putString(MediaMetadata.METADATA_KEY_ARTIST, title)
                .build(),
        )
        val shown = notification(title, body, paused)
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(ID, shown, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
        } else {
            startForeground(ID, shown)
        }
        if (paused) {
            if (awake.isHeld) awake.release()
            return
        }
        interrupted = false
        if (!awake.isHeld) awake.acquire(12 * 60 * 60 * 1000L)
        if (!focused) {
            val answer = getSystemService(AudioManager::class.java).requestAudioFocus(focus)
            focused = answer == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
        }
    }

    private fun notification(title: String, body: String, paused: Boolean): Notification {
        val name = getString(R.string.reading)
        getSystemService(NotificationManager::class.java)
            .createNotificationChannel(NotificationChannel(CHANNEL, name, NotificationManager.IMPORTANCE_LOW))
        val open = packageManager.getLaunchIntentForPackage(packageName)?.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
        val press = { icon: Int, label: Int, what: String ->
            Notification.Action.Builder(
                android.graphics.drawable.Icon.createWithResource(this, icon),
                getString(label),
                asked(what),
            ).build()
        }
        val toggle = if (paused) {
            press(android.R.drawable.ic_media_play, R.string.play, "play")
        } else {
            press(android.R.drawable.ic_media_pause, R.string.play, "pause")
        }
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.notification)
            .setContentTitle(body.ifEmpty { name })
            .setContentText(title)
            .setOngoing(!paused)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setContentIntent(open?.let { PendingIntent.getActivity(this, 0, it, PendingIntent.FLAG_IMMUTABLE) })
            .setDeleteIntent(asked("stop"))
            .addAction(press(android.R.drawable.ic_media_previous, R.string.sentence_before, "previous"))
            .addAction(toggle)
            .addAction(press(android.R.drawable.ic_media_next, R.string.sentence_after, "next"))
            .setStyle(
                Notification.MediaStyle().setMediaSession(session.sessionToken).setShowActionsInCompactView(0, 1, 2),
            )
            .build()
    }

    private fun asked(what: String): PendingIntent {
        val ask = Intent(this, ReadingService::class.java).setAction(what)
        return PendingIntent.getService(this, 0, ask, PendingIntent.FLAG_IMMUTABLE)
    }

    companion object {
        private const val ID = 3
        private const val CHANNEL = "reading"
        private var running: ReadingService? = null
        private var now = ""

        private fun paused() = now.isNotEmpty() && JSONObject(now).optBoolean("paused")

        fun tell(context: Context, message: String) {
            now = message
            val service = running
            when {
                service != null && message.isEmpty() -> service.stopSelf()
                service != null -> service.show()
                message.isNotEmpty() -> try {
                    context.startForegroundService(Intent(context, ReadingService::class.java))
                } catch (error: IllegalStateException) {
                    Log.w("komado", "reading without a service", error)
                }
            }
        }

        @JvmStatic
        private external fun event(name: String)
    }
}
