package io.github.spreadsheets600.komado

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.widget.Button
import android.widget.ProgressBar
import android.widget.TextView
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.ForwardingPlayer
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.source.MergingMediaSource
import androidx.media3.ui.PlayerView
import org.json.JSONObject

/** Plays one episode at a time. src/android.rs decides which, and hears how far it got. */
@OptIn(UnstableApi::class)
class PlayerActivity : Activity() {
    private lateinit var player: ExoPlayer
    private lateinit var view: PlayerView
    private lateinit var episode: TextView
    private lateinit var message: TextView
    private lateinit var skip: Button
    private lateinit var busy: ProgressBar
    private var start = 0L
    private var hasPrevious = false
    private var hasNext = false
    private var parts = listOf<Part>()

    private class Part(val start: Long, val end: Long, val label: String)

    private val clock = Handler(Looper.getMainLooper())
    private var ticks = 0
    private val tick = object : Runnable {
        override fun run() {
            showSkip()
            if (ticks++ % 10 == 0 && player.isPlaying) report("at")
            clock.postDelayed(this, 500)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.player)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        window.setDecorFitsSystemWindowsCompat()

        view = findViewById(R.id.player)
        episode = findViewById(R.id.episode)
        message = findViewById(R.id.message)
        skip = findViewById(R.id.skip)
        busy = findViewById(R.id.busy)
        findViewById<TextView>(R.id.series).text = intent.getStringExtra("title")
        findViewById<View>(R.id.back).setOnClickListener { finish() }

        player = ExoPlayer.Builder(this).setHandleAudioBecomingNoisy(true).build()
        player.addListener(object : Player.Listener {
            override fun onPlaybackStateChanged(state: Int) {
                busy.visibility = if (state == Player.STATE_BUFFERING) View.VISIBLE else View.GONE
                if (state == Player.STATE_ENDED) {
                    report("at")
                    if (hasNext) event("next", "", 0.0, 0.0) else finish()
                }
            }

            override fun onPlayerError(error: PlaybackException) {
                start = maxOf(start, player.currentPosition)
                event("failed", error.message ?: error.errorCodeName, 0.0, 0.0)
            }
        })
        view.player = Neighbours(player)
        view.setShowSubtitleButton(true)
        view.setControllerVisibilityListener(
            PlayerView.ControllerVisibilityListener { visible ->
                findViewById<View>(R.id.header).visibility = visible
                hideSystemBars()
            },
        )
        current = this
        while (waiting.isNotEmpty()) waiting.removeFirst().let { (method, text) -> receive(method, text) }
        clock.post(tick)
    }

    /** The next and previous buttons, which lead to other episodes and not to a playlist. */
    private inner class Neighbours(player: Player) : ForwardingPlayer(player) {
        override fun getAvailableCommands(): Player.Commands =
            super.getAvailableCommands().buildUpon()
                .addIf(Player.COMMAND_SEEK_TO_NEXT, hasNext)
                .addIf(Player.COMMAND_SEEK_TO_PREVIOUS, hasPrevious)
                .build()

        override fun isCommandAvailable(command: Int) = availableCommands.contains(command)

        override fun seekToNext() = event("next", "", 0.0, 0.0)

        override fun seekToPrevious() = if (hasPrevious) event("previous", "", 0.0, 0.0) else super.seekToPrevious()
    }

    private fun receive(method: String, text: String) {
        when (method) {
            "prepare" -> {
                val about = JSONObject(text)
                report("at")
                player.stop()
                player.clearMediaItems()
                episode.text = about.getString("label")
                start = (about.getDouble("start") * 1000).toLong()
                hasPrevious = about.getBoolean("previous")
                hasNext = about.getBoolean("next")
                parts = emptyList()
                message.visibility = View.GONE
                busy.visibility = View.VISIBLE
            }
            "play" -> play(JSONObject(text))
            "fail" -> {
                busy.visibility = View.GONE
                message.text = text
                message.visibility = View.VISIBLE
            }
        }
    }

    private fun play(video: JSONObject) {
        val headers = video.getJSONObject("headers").let { all -> all.keys().asSequence().associateWith(all::getString) }
        val http = DefaultHttpDataSource.Factory()
            .setAllowCrossProtocolRedirects(true)
            .setDefaultRequestProperties(headers)
        headers.entries.firstOrNull { it.key.equals("User-Agent", ignoreCase = true) }?.let { http.setUserAgent(it.value) }
        val sources = DefaultMediaSourceFactory(DefaultDataSource.Factory(this, http))

        val url = video.getString("url")
        val item = MediaItem.Builder()
            .setUri(url)
            .setMediaMetadata(MediaMetadata.Builder().setTitle(episode.text).build())
            .setSubtitleConfigurations(
                video.list("subtitles") { side ->
                    val address = Uri.parse(side.getString("url"))
                    val language = side.optString("lang")
                    MediaItem.SubtitleConfiguration.Builder(address)
                        .setMimeType(subtitleType(address))
                        .setLabel(language)
                        .setLanguage(language)
                        .build()
                },
            )
        // The name is not always at the end of the address, where Media3 looks.
        if (url.contains("m3u8")) item.setMimeType(MimeTypes.APPLICATION_M3U8)
        val audio = video.list("audio") { sources.createMediaSource(MediaItem.fromUri(it.getString("url"))) }
        val main = sources.createMediaSource(item.build())
        player.setMediaSource(if (audio.isEmpty()) main else MergingMediaSource(main, *audio.toTypedArray()), start)
        parts = video.list("timestamps") {
            Part((it.getDouble("start") * 1000).toLong(), (it.getDouble("end") * 1000).toLong(), skipLabel(it.optString("type")))
        }.filter { it.label.isNotEmpty() }
        message.visibility = View.GONE
        player.prepare()
        player.play()
    }

    private fun subtitleType(address: Uri): String {
        val path = address.path.orEmpty().lowercase()
        return when {
            path.endsWith(".srt") -> MimeTypes.APPLICATION_SUBRIP
            path.endsWith(".ass") || path.endsWith(".ssa") -> MimeTypes.TEXT_SSA
            path.endsWith(".ttml") || path.endsWith(".xml") -> MimeTypes.APPLICATION_TTML
            else -> MimeTypes.TEXT_VTT
        }
    }

    private fun skipLabel(type: String) = when (type) {
        "Opening", "MixedOp" -> "Skip opening"
        "Ending" -> "Skip ending"
        "Recap" -> "Skip recap"
        else -> ""
    }

    private fun showSkip() {
        val at = player.currentPosition
        val part = parts.firstOrNull { at >= it.start && at < it.end - 1000 }
        skip.visibility = if (part == null) View.GONE else View.VISIBLE
        if (part == null) return
        skip.text = part.label
        skip.setOnClickListener { player.seekTo(part.end) }
    }

    private fun report(name: String) {
        if (player.duration == C.TIME_UNSET) return
        event(name, "", player.currentPosition / 1000.0, player.duration / 1000.0)
    }

    private fun <T> JSONObject.list(name: String, read: (JSONObject) -> T): List<T> {
        val all = optJSONArray(name) ?: return emptyList()
        return List(all.length()) { read(all.getJSONObject(it)) }
    }

    private fun hideSystemBars() {
        if (android.os.Build.VERSION.SDK_INT >= 30) {
            window.insetsController?.run {
                systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                hide(WindowInsets.Type.systemBars())
            }
        } else {
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility =
                View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or View.SYSTEM_UI_FLAG_FULLSCREEN or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
        }
    }

    private fun android.view.Window.setDecorFitsSystemWindowsCompat() {
        if (android.os.Build.VERSION.SDK_INT >= 30) setDecorFitsSystemWindows(false)
        hideSystemBars()
    }

    override fun onStop() {
        super.onStop()
        report("at")
        player.pause()
    }

    override fun onDestroy() {
        clock.removeCallbacks(tick)
        if (current === this) current = null
        event("closed", "", 0.0, 0.0)
        player.release()
        super.onDestroy()
    }

    companion object {
        private var current: PlayerActivity? = null

        /** Messages that came before the activity was there. Main thread only. */
        private val waiting = ArrayDeque<Pair<String, String>>()

        @JvmStatic
        fun tell(context: Context, method: String, text: String) {
            Handler(Looper.getMainLooper()).post {
                if (method == "open") {
                    waiting.clear()
                    val title = JSONObject(text).getString("title")
                    context.startActivity(Intent(context, PlayerActivity::class.java).putExtra("title", title))
                } else {
                    current?.receive(method, text) ?: waiting.addLast(method to text)
                }
            }
        }

        @JvmStatic
        private external fun event(name: String, text: String, position: Double, duration: Double)
    }
}
