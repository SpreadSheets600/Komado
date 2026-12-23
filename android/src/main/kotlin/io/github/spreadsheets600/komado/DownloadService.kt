package io.github.spreadsheets600.komado

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log
import org.json.JSONObject

/** Keeps the app running while src/downloads.rs works, and says what it is working on. */
class DownloadService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val now = notification(this, intent?.getStringExtra("title"), intent?.getStringExtra("body"))
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(ID, now, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            startForeground(ID, now)
        }
        running = this
        // Everything was done before it had started.
        if (!wanted) stopSelf()
        return START_NOT_STICKY
    }

    /** Six hours a day is all Android 15 allows. The rest waits for the app to be opened. */
    override fun onTimeout(startId: Int, fgsType: Int) = stopSelf()

    override fun onDestroy() {
        running = null
    }

    companion object {
        private const val ID = 2
        private const val CHANNEL = "downloads"
        private var running: DownloadService? = null
        private var wanted = false

        /** On the main thread. An empty message: nothing is left to do. */
        fun tell(context: Context, message: String) {
            wanted = message.isNotEmpty()
            val service = running
            if (!wanted) {
                service?.stopSelf()
                return
            }
            val now = JSONObject(message)
            val (title, body) = now.getString("title") to now.getString("body")
            if (service != null) {
                context.getSystemService(NotificationManager::class.java).notify(ID, notification(context, title, body))
                return
            }
            try {
                context.startForegroundService(
                    Intent(context, DownloadService::class.java).putExtra("title", title).putExtra("body", body),
                )
            } catch (error: IllegalStateException) {
                // Not allowed out of sight. It goes on for as long as the system lets it.
                Log.w("komado", "downloading without a service", error)
            }
        }

        private fun notification(context: Context, title: String?, body: String?): Notification {
            val name = context.getString(R.string.downloads)
            context.getSystemService(NotificationManager::class.java)
                .createNotificationChannel(NotificationChannel(CHANNEL, name, NotificationManager.IMPORTANCE_LOW))
            val open = context.packageManager.getLaunchIntentForPackage(context.packageName)
                ?.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
            return Notification.Builder(context, CHANNEL)
                .setSmallIcon(R.drawable.notification)
                .setContentTitle(title ?: name)
                .setContentText(body)
                .setProgress(0, 0, true)
                .setOngoing(true)
                .setContentIntent(open?.let { PendingIntent.getActivity(context, 0, it, PendingIntent.FLAG_IMMUTABLE) })
                .build()
        }
    }
}
