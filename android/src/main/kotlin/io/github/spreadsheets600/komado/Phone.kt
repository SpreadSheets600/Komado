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
import androidx.core.content.FileProvider
import org.json.JSONObject
import java.io.File
import java.io.IOException

object Phone {
    private const val CHANNEL = "library"
    var link = ""

    @JvmStatic
    fun ask(context: Context, method: String): String {
        if (method == "link") return link.also { link = "" }
        val permission = Manifest.permission.RECORD_AUDIO
        if (context.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED) return "yes"
        if (method == "record") {
            (context as? Activity)?.run { runOnUiThread { requestPermissions(arrayOf(permission), 2) } }
        }
        return ""
    }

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
                    for (key in it.keys()) check.putExtra(key, it.getString(key))
                    context.startActivity(check)
                }
                "install" -> {
                    val apk = FileProvider.getUriForFile(context, "${context.packageName}.release", File(message))
                    val install = Intent(Intent.ACTION_VIEW)
                        .setDataAndType(apk, "application/vnd.android.package-archive")
                        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    context.startActivity(install)
                }
                "party" -> PartyService.tell(context, message)
                "share" -> {
                    val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, message)
                    context.startActivity(Intent.createChooser(send, null))
                }
                "reading" -> ReadingService.tell(context, message)
                "downloading" -> DownloadService.tell(context, message)
                "discord" -> Discord.tell(context, message)
            }
        }
    }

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
