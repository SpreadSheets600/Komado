package io.github.spreadsheets600.komado

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.util.Log
import org.json.JSONObject

class PartyService : Service() {
    private lateinit var awake: PowerManager.WakeLock

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        awake = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "komado:party")
        awake.acquire(12 * 60 * 60 * 1000L)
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
        if (awake.isHeld) awake.release()
    }

    private fun show() {
        val shown = notification()
        if (Build.VERSION.SDK_INT < 30) {
            startForeground(ID, shown)
            return
        }
        val hears = checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        val media = ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
        try {
            startForeground(ID, shown, if (hears) media or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE else media)
        } catch (error: SecurityException) {
            Log.w("komado", "the microphone stays off in the background", error)
            startForeground(ID, shown, media)
        }
    }

    private fun notification(): Notification {
        val about = if (now.isEmpty()) JSONObject() else JSONObject(now)
        val name = getString(R.string.party)
        getSystemService(NotificationManager::class.java)
            .createNotificationChannel(NotificationChannel(CHANNEL, name, NotificationManager.IMPORTANCE_LOW))
        val open = packageManager.getLaunchIntentForPackage(packageName)?.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
        val muted = about.optBoolean("muted")
        val mic = press(if (muted) R.drawable.mic else R.drawable.mic_off, if (muted) R.string.unmute else R.string.mute, "mic")
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.notification)
            .setContentTitle(name)
            .setContentText(getString(R.string.together, about.optInt("members", 1)))
            .setOngoing(true)
            .setContentIntent(open?.let { PendingIntent.getActivity(this, 0, it, PendingIntent.FLAG_IMMUTABLE) })
            .addAction(mic)
            .addAction(press(R.drawable.back, R.string.leave, "leave"))
            .build()
    }

    private fun press(icon: Int, label: Int, what: String): Notification.Action {
        val ask = Intent(this, PartyService::class.java).setAction(what)
        val asks = PendingIntent.getService(this, 0, ask, PendingIntent.FLAG_IMMUTABLE)
        return Notification.Action.Builder(Icon.createWithResource(this, icon), getString(label), asks).build()
    }

    companion object {
        private const val ID = 4
        private const val CHANNEL = "party"
        private var running: PartyService? = null
        private var now = ""

        fun tell(context: Context, message: String) {
            now = message
            val service = running
            when {
                service != null && message.isEmpty() -> service.stopSelf()
                service != null -> service.show()
                message.isNotEmpty() -> try {
                    context.startForegroundService(Intent(context, PartyService::class.java))
                } catch (error: IllegalStateException) {
                    Log.w("komado", "a party without a service", error)
                }
            }
        }

        @JvmStatic
        private external fun event(name: String)
    }
}
