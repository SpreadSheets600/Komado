package io.github.spreadsheets600.komado

import android.Manifest
import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.provider.MediaStore
import android.util.Log
import android.view.WindowManager
import org.json.JSONObject
import java.io.File
import java.io.IOException

/** What src/android.rs asks of the system itself. */
object Phone {
    private const val CHANNEL = "library"

    @JvmStatic
    fun tell(context: Context, method: String, message: String) {
        Handler(Looper.getMainLooper()).post {
            when (method) {
                "notify" -> JSONObject(message).let { notify(context, it.getString("title"), it.getString("body")) }
                "awake" -> (context as? Activity)?.window?.run {
                    val flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
                    if (message.isEmpty()) clearFlags(flag) else addFlags(flag)
                }
                "save" -> JSONObject(message).let {
                    save(context, File(it.getString("path")), it.getString("name"), Environment.DIRECTORY_PICTURES)
                }
                "keep" -> JSONObject(message).let {
                    val file = File(it.getString("path"))
                    save(context, file, it.getString("name"), Environment.DIRECTORY_DOWNLOADS)
                    file.delete()
                }
                "check" -> JSONObject(message).let {
                    val check = Intent(context, CheckActivity::class.java)
                    check.putExtra("url", it.getString("url")).putExtra("agent", it.getString("agent"))
                    context.startActivity(check)
                }
                "downloading" -> DownloadService.tell(context, message)
            }
        }
    }

    /** Into a folder of Komado's in Pictures or Download, or the app's own before Android 10. */
    private fun save(context: Context, from: File, name: String, folder: String) {
        try {
            if (Build.VERSION.SDK_INT < 29) {
                from.copyTo(File(context.getExternalFilesDir(folder), name), overwrite = true)
                return
            }
            val about = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, name)
                put(MediaStore.MediaColumns.RELATIVE_PATH, "$folder/Komado")
            }
            val resolver = context.contentResolver
            val pictures = folder == Environment.DIRECTORY_PICTURES
            val all = if (pictures) MediaStore.Images.Media.EXTERNAL_CONTENT_URI else MediaStore.Downloads.EXTERNAL_CONTENT_URI
            val target = resolver.insert(all, about) ?: return
            resolver.openOutputStream(target)?.use { out -> from.inputStream().use { it.copyTo(out) } }
        } catch (error: IOException) {
            Log.w("komado", "a file was not saved", error)
        }
    }

    private fun notify(context: Context, title: String, body: String) {
        if (Build.VERSION.SDK_INT >= 33 &&
            context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            // Not shown this time. The app says the same in its own window.
            (context as? Activity)?.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 1)
            return
        }
        val manager = context.getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL, context.getString(R.string.library), NotificationManager.IMPORTANCE_DEFAULT),
        )
        val open = context.packageManager.getLaunchIntentForPackage(context.packageName)
            ?.addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
        manager.notify(
            1,
            Notification.Builder(context, CHANNEL)
                .setSmallIcon(R.drawable.notification)
                .setContentTitle(title)
                .setContentText(body.lines().first())
                .setStyle(Notification.BigTextStyle().bigText(body))
                .setContentIntent(open?.let { PendingIntent.getActivity(context, 0, it, PendingIntent.FLAG_IMMUTABLE) })
                .setAutoCancel(true)
                .build(),
        )
    }
}
