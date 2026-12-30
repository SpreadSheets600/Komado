package io.github.spreadsheets600.komado

import android.app.Activity
import android.app.PictureInPictureParams
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.media.AudioManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.text.SpannableString
import android.text.Spanned
import android.text.style.ForegroundColorSpan
import android.util.Rational
import android.view.GestureDetector
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.view.inputmethod.InputMethodManager
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.ImageButton
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.Tracks
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.ForwardingRenderer
import androidx.media3.exoplayer.Renderer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.source.MergingMediaSource
import androidx.media3.exoplayer.text.TextOutput
import androidx.media3.exoplayer.text.TextRenderer
import androidx.media3.ui.AspectRatioFrameLayout
import androidx.media3.ui.CaptionStyleCompat
import androidx.media3.ui.DefaultTimeBar
import androidx.media3.ui.PlayerView
import androidx.media3.ui.SubtitleView
import androidx.media3.ui.TimeBar
import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlin.random.Random

@OptIn(UnstableApi::class)
class PlayerActivity : Activity() {
    private lateinit var player: ExoPlayer
    private lateinit var view: PlayerView
    private lateinit var controls: View
    private lateinit var episode: TextView
    private lateinit var message: TextView
    private lateinit var hint: TextView
    private lateinit var position: TextView
    private lateinit var duration: TextView
    private lateinit var bar: DefaultTimeBar
    private lateinit var playButton: ImageButton
    private lateinit var skip: Button
    private lateinit var unlock: View
    private lateinit var sheet: View
    private lateinit var choices: LinearLayout
    private lateinit var busy: View
    private lateinit var mic: ImageButton
    private lateinit var talk: View
    private lateinit var chat: View
    private lateinit var words: EditText

    private val bold by lazy { Typeface.createFromAsset(assets, "BricolageGrotesque-SemiBold.ttf") }
    private var accent = 0
    private var start = 0L
    private var hasPrevious = false
    private var hasNext = false
    private var speed = 1f
    private var style = JSONObject()
    private var step = 10

    @Volatile private var subtitleDelay = 0L
    private var goesOn = true

    private var party = false
    private var guest = false
    private var goes = true
    private var held = false
    private var entry = ""
    private var label = ""
    private var together = ""

    private var waits = true
    private var counting = 0
    private var alone = 0

    private var wanted = mutableMapOf<Int, String>()
    private var language = "en"
    private val looked = mutableSetOf<Int>()
    private var skips = "button"
    private var parts = listOf<Part>()
    private var servers = Choice()
    private var videos = Choice()

    private class Part(val start: Long, val end: Long, val label: String, val length: Long) {
        var skipped = false

        fun isAt(at: Long, duration: Long) =
            at >= start && at < end - 1000 && (length <= 0 || duration <= 0 || abs(length - duration) < 15_000)
    }

    private class Choice(val names: List<String> = emptyList(), val on: Int = 0)

    private var playing: JSONObject? = null
    private var shown = true
    private var locked = false
    private var scrubbing = false

    private val clock = Handler(Looper.getMainLooper())
    private var ticks = 0
    private var stuck = 0
    private val tick = object : Runnable {
        override fun run() {
            if (counting > 0 && --counting == 0) event("next", "", 0.0, 0.0)
            showSkip()
            showTime()
            beat()
            if (ticks++ % 10 == 0 && player.isPlaying) report("at")
            val waits = player.playbackState == Player.STATE_BUFFERING && player.playWhenReady && !party && !away
            stuck = if (waits) stuck + 1 else 0
            if (stuck == 12) {
                start = player.currentPosition
                event("stuck", "", 0.0, 0.0)
            }
            clock.postDelayed(this, 500)
        }
    }
    private val pulse = object : Runnable {
        override fun run() {
            if (!party) return
            beat()
            clock.postDelayed(this, 100)
        }
    }
    private val hide = Runnable { if (player.isPlaying && sheet.visibility != View.VISIBLE) show(false) }
    private val quiet = Runnable { hint.visibility = View.GONE }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.player)
        val texts = listOf(R.id.message, R.id.hint, R.id.episode, R.id.position, R.id.duration, R.id.skip)
        for (id in texts) findViewById<TextView>(id).typeface = bold
        findViewById<TextView>(R.id.series).typeface = Typeface.createFromAsset(assets, "Jersey20-Regular.ttf")
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        if (Build.VERSION.SDK_INT >= 30) window.setDecorFitsSystemWindows(false)
        hideSystemBars()

        val about = JSONObject(intent.getStringExtra("about") ?: "{}")
        accent = runCatching { Color.parseColor(about.optString("accent")) }.getOrDefault(getColor(R.color.accent))
        speed = about.optDouble("speed", 1.0).toFloat()
        step = about.optInt("step", 10)
        goesOn = about.optBoolean("goesOn", true)
        skips = about.optString("skips", "button")
        subtitleDelay = (about.optDouble("subtitleDelay", 0.0) * 1000).toLong()
        waits = about.optBoolean("waits", true)
        language = about.optString("language", "en")
        wanted[C.TRACK_TYPE_TEXT] = about.optString("subtitles")
        wanted[C.TRACK_TYPE_AUDIO] = about.optString("audio")

        view = findViewById(R.id.player)
        controls = findViewById(R.id.controls)
        episode = findViewById(R.id.episode)
        message = findViewById(R.id.message)
        hint = findViewById(R.id.hint)
        position = findViewById(R.id.position)
        duration = findViewById(R.id.duration)
        bar = findViewById(R.id.bar)
        playButton = findViewById(R.id.play)
        skip = findViewById(R.id.skip)
        unlock = findViewById(R.id.unlock)
        sheet = findViewById(R.id.sheet)
        choices = findViewById(R.id.choices)
        busy = findViewById(R.id.busy)
        mic = findViewById(R.id.mic)
        talk = findViewById(R.id.talk)
        chat = findViewById(R.id.chat)
        words = findViewById(R.id.words)
        findViewById<TextView>(R.id.series).text = about.optString("title")
        party = about.optBoolean("party")
        guest = about.optBoolean("guest")
        if (guest) skips = "button"
        if (party) {
            mic.visibility = View.VISIBLE
            talk.visibility = View.VISIBLE
        }

        skip.backgroundTintList = ColorStateList.valueOf(accent)
        playButton.backgroundTintList = ColorStateList.valueOf(accent)
        playButton.imageTintList = ColorStateList.valueOf(getColor(R.color.background))
        bar.setPlayedColor(accent)
        bar.setScrubberColor(accent)

        player = ExoPlayer.Builder(this, renderers()).setHandleAudioBecomingNoisy(true).build()
        player.setAudioAttributes(androidx.media3.common.AudioAttributes.DEFAULT, true)
        player.setPlaybackSpeed(speed)
        player.addListener(listener)
        view.player = player
        dress(about.optJSONObject("style") ?: JSONObject())

        press(R.id.back) { finish() }
        press(R.id.play) { togglePlaying() }
        press(R.id.sooner) { jump(-step) }
        press(R.id.later) { jump(step) }
        press(R.id.previous) { beside("previous") }
        press(R.id.next) { beside("next") }
        press(R.id.mic) { event("mic", "", 0.0, 0.0) }
        press(R.id.talk) { openChat(true) }
        press(R.id.quiet) { openChat(false) }
        press(R.id.send) { write() }
        SIGNS.values.forEachIndexed { at, id -> press(id) { event("sign", "", at.toDouble(), 0.0) } }
        words.typeface = bold
        words.setOnEditorActionListener { _, _, _ ->
            write()
            true
        }
        chat.setOnApplyWindowInsetsListener { panel, insets ->
            val keys = if (Build.VERSION.SDK_INT >= 30) insets.getInsets(WindowInsets.Type.ime()).bottom else 0
            panel.setPadding(panel.paddingLeft, panel.paddingTop, panel.paddingRight, dp(10) + keys)
            insets
        }
        press(R.id.size) { changeSize() }
        press(R.id.lock) { lock(true) }
        press(R.id.unlock) { lock(false) }
        press(R.id.settings) { openSheet(true) }
        press(R.id.pip) { enterPictureInPicture() }
        val small = packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)
        if (!small) findViewById<View>(R.id.pip).visibility = View.GONE
        bar.addListener(object : TimeBar.OnScrubListener {
            override fun onScrubStart(timeBar: TimeBar, position: Long) {
                scrubbing = true
                clock.removeCallbacks(hide)
            }

            override fun onScrubMove(timeBar: TimeBar, position: Long) = say(time(position), 0)

            override fun onScrubStop(timeBar: TimeBar, position: Long, canceled: Boolean) {
                scrubbing = false
                if (!canceled) go(position)
                show(true)
            }
        })
        listenForTouches()

        current = this
        while (waiting.isNotEmpty()) waiting.removeFirst().let { (method, text) -> receive(method, text) }
        clock.post(tick)
        clock.post(pulse)
        show(true)
    }

    private fun dress(told: JSONObject) {
        style = told
        val words = view.subtitleView ?: return
        val file = if (told.isNull("file")) null else runCatching { Typeface.createFromFile(told.getString("file")) }.getOrNull()
        val edge = told.optString("edge", "outline")
        val bold = told.optBoolean("bold") || edge == "thick"
        val slant = told.optBoolean("italic")
        val letters = when {
            bold && slant -> Typeface.BOLD_ITALIC
            bold -> Typeface.BOLD
            slant -> Typeface.ITALIC
            else -> Typeface.NORMAL
        }
        val around = when (edge) {
            "none" -> CaptionStyleCompat.EDGE_TYPE_NONE
            "shadow" -> CaptionStyleCompat.EDGE_TYPE_DROP_SHADOW
            else -> CaptionStyleCompat.EDGE_TYPE_OUTLINE
        }
        fun color(name: String, or: Int) = runCatching { Color.parseColor(told.getString(name)) }.getOrDefault(or)
        val ground = Color.argb(told.optInt("ground") * 255 / 100, 0, 0, 0)
        val rim = if (edge == "shadow") Color.BLACK else color("edge_color", Color.BLACK)
        val face = Typeface.create(file ?: Typeface.DEFAULT, letters)
        words.setStyle(CaptionStyleCompat(color("color", Color.WHITE), ground, Color.TRANSPARENT, around, rim, face))
        words.setFractionalTextSize(SubtitleView.DEFAULT_TEXT_SIZE_FRACTION * told.optDouble("size", 1.0).toFloat())
        words.setBottomPaddingFraction(SubtitleView.DEFAULT_BOTTOM_PADDING_FRACTION + told.optInt("height") / 100f)
        words.setApplyEmbeddedStyles(!told.optBoolean("all"))
        words.setApplyEmbeddedFontSizes(!told.optBoolean("all"))
    }

    private fun renderers() = object : DefaultRenderersFactory(this) {
        override fun buildTextRenderers(
            context: Context,
            output: TextOutput,
            outputLooper: Looper,
            extensionRendererMode: Int,
            out: ArrayList<Renderer>,
        ) {
            out += object : ForwardingRenderer(TextRenderer(output, outputLooper)) {
                override fun render(positionUs: Long, elapsedRealtimeUs: Long) =
                    super.render(positionUs - subtitleDelay * 1000, elapsedRealtimeUs)
            }
        }
    }

    private val listener = object : Player.Listener {
        override fun onPlaybackStateChanged(state: Int) {
            load(state == Player.STATE_BUFFERING || held)
            beat()
            if (state != Player.STATE_ENDED) return
            report("at")
            when {
                guest -> show(true)
                hasNext && goesOn && ++alone < 4 -> if (waits) counting = 10 else event("next", "", 0.0, 0.0)
                hasNext -> show(true)
                else -> finish()
            }
        }

        override fun onIsPlayingChanged(isPlaying: Boolean) {
            if (!party) playButton.setImageResource(if (isPlaying) R.drawable.pause else R.drawable.play)
            if (isPlaying) hideSoon() else if (!locked) show(true)
        }

        override fun onPlayWhenReadyChanged(ready: Boolean, reason: Int) {
            val taken = reason == Player.PLAY_WHEN_READY_CHANGE_REASON_AUDIO_FOCUS_LOSS ||
                reason == Player.PLAY_WHEN_READY_CHANGE_REASON_AUDIO_BECOMING_NOISY
            if (party && !ready && taken) did("pause", player.currentPosition)
        }

        override fun onPlayerError(error: PlaybackException) {
            if (guest) {
                receive("fail", error.message ?: error.errorCodeName)
                return
            }
            start = maxOf(start, player.currentPosition)
            event("failed", error.message ?: error.errorCodeName, 0.0, 0.0)
        }

        override fun onTracksChanged(tracks: Tracks) {
            pickTracks(tracks)
            if (sheet.visibility == View.VISIBLE) fillSheet()
        }
    }

    private fun receive(method: String, text: String) {
        when (method) {
            "style" -> {
                dress(JSONObject(text))
                fillSheet()
            }
            "steer" -> steer(JSONObject(text))
            "scene" -> showScene(JSONObject(text))
            "hint" -> say(text, 0)
            "said" -> hear(JSONObject(text))
            "alone" -> {
                party = false
                held = false
                mic.visibility = View.GONE
                talk.visibility = View.GONE
                openChat(false)
                together = ""
                episode.text = label
                player.setPlaybackSpeed(speed)
                load(player.playbackState == Player.STATE_BUFFERING)
                playButton.setImageResource(if (player.isPlaying) R.drawable.pause else R.drawable.play)
            }
            "finish" -> finish()
            "prepare" -> {
                val about = JSONObject(text)
                if (about.has("title")) findViewById<TextView>(R.id.series).text = about.getString("title")
                report("at")
                player.stop()
                player.clearMediaItems()
                entry = about.optString("entry")
                label = about.getString("label")
                episode.text = label + together
                start = (about.getDouble("start") * 1000).toLong()
                hasPrevious = about.getBoolean("previous")
                hasNext = about.getBoolean("next")
                findViewById<View>(R.id.previous).visibility = if (hasPrevious) View.VISIBLE else View.INVISIBLE
                findViewById<View>(R.id.next).visibility = if (hasNext) View.VISIBLE else View.INVISIBLE
                parts = emptyList()
                counting = 0
                looked.clear()
                servers = Choice()
                videos = Choice()
                message.visibility = View.GONE
                load(true)
            }
            "play" -> play(JSONObject(text))
            "choices" -> {
                val about = JSONObject(text)
                servers = Choice(about.getJSONArray("servers").strings(), about.getInt("server"))
                videos = Choice(about.getJSONArray("videos").strings(), about.getInt("video"))
                if (sheet.visibility == View.VISIBLE) fillSheet()
            }
            "parts" -> readParts(JSONObject(text))
            "wait" -> {
                start = maxOf(start, player.currentPosition)
                player.stop()
                message.visibility = View.GONE
                load(true)
            }
            "fail" -> {
                load(false)
                message.text = text
                message.visibility = View.VISIBLE
                show(true)
            }
        }
    }

    private fun play(video: JSONObject) {
        playing = video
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
        if (url.contains("m3u8")) item.setMimeType(MimeTypes.APPLICATION_M3U8)
        val audio = video.list("audio") { sources.createMediaSource(MediaItem.fromUri(it.getString("url"))) }
        val main = sources.createMediaSource(item.build())
        player.setMediaSource(if (audio.isEmpty()) main else MergingMediaSource(main, *audio.toTypedArray()), start)
        readParts(video)
        message.visibility = View.GONE
        stuck = 0
        player.prepare()
        if (party || away) player.pause() else player.play()
    }

    private fun beat() {
        if (away || player.playbackState == Player.STATE_IDLE) return
        val busy = player.playbackState == Player.STATE_BUFFERING || player.playbackSuppressionReason != 0
        val total = if (player.duration == C.TIME_UNSET) 0 else player.duration
        val how = (if (player.playWhenReady) "" else "p") + if (busy) "b" else ""
        event("pulse", how, player.currentPosition / 1000.0, total / 1000.0)
    }

    private fun steer(told: JSONObject) {
        if (told.has("speed")) player.setPlaybackSpeed(told.getDouble("speed").toFloat())
        if (told.has("seek")) player.seekTo((told.getDouble("seek") * 1000).toLong())
        if (told.has("play") && !away) player.playWhenReady = told.getBoolean("play")
        beat()
    }

    private fun showScene(told: JSONObject) {
        goes = told.getBoolean("playing")
        held = told.getBoolean("held")
        speed = told.getDouble("speed").toFloat()
        val members = told.getInt("members")
        together = if (members > 1) " · $members together" else ""
        episode.text = label + together
        playButton.setImageResource(if (goes) R.drawable.pause else R.drawable.play)
        mic.setImageResource(if (told.getBoolean("muted")) R.drawable.mic_off else R.drawable.mic)
        load(held || player.playbackState == Player.STATE_BUFFERING)
    }

    private fun dp(value: Int) = (value * resources.displayMetrics.density).roundToInt()

    private fun openChat(open: Boolean) {
        val keyboard = getSystemService(InputMethodManager::class.java)
        if (open) {
            show(false)
            openSheet(false)
            findViewById<LinearLayout>(R.id.bubbles).removeAllViews()
            chat.visibility = View.VISIBLE
            toBottom()
        } else if (chat.visibility == View.VISIBLE) {
            keyboard.hideSoftInputFromWindow(words.windowToken, 0)
            words.clearFocus()
            chat.visibility = View.GONE
            hideSystemBars()
        }
    }

    private fun write() {
        val text = words.text.toString()
        if (text.isBlank()) return
        event("say", text, 0.0, 0.0)
        words.text.clear()
    }

    private fun toBottom() {
        val scroll = findViewById<ScrollView>(R.id.scroll)
        scroll.post { scroll.scrollTo(0, scroll.getChildAt(0).height) }
    }

    private fun hear(told: JSONObject) {
        val new = told.getBoolean("new") && !isInPictureInPictureMode
        if (!told.isNull("sign")) {
            if (new) SIGNS[told.getString("sign")]?.let { rise((findViewById<ImageButton>(it)).drawable) }
            return
        }
        val who = SpannableString("${told.getString("who")}  ${told.getString("text")}")
        val ink = if (told.getBoolean("mine")) accent else getColor(R.color.muted)
        who.setSpan(ForegroundColorSpan(ink), 0, told.getString("who").length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        fun line() = TextView(this).apply {
            text = who
            typeface = bold
            textSize = 15f
            setTextColor(getColor(R.color.text))
        }
        findViewById<View>(R.id.empty).visibility = View.GONE
        findViewById<LinearLayout>(R.id.lines).addView(line().apply { setPadding(0, dp(4), 0, dp(4)) })
        toBottom()
        if (!new || chat.visibility == View.VISIBLE) return
        val bubbles = findViewById<LinearLayout>(R.id.bubbles)
        val bubble = line().apply {
            maxWidth = dp(380)
            setBackgroundResource(R.drawable.bubble)
            setPadding(dp(14), dp(8), dp(14), dp(8))
        }
        val place = LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        bubbles.addView(bubble, place.apply { topMargin = dp(6) })
        if (bubbles.childCount > 3) bubbles.removeViewAt(0)
        clock.postDelayed({ bubbles.removeView(bubble) }, 7000)
    }

    private fun rise(sign: Drawable) {
        val sky = findViewById<FrameLayout>(R.id.rising)
        val view = ImageView(this).apply {
            setImageDrawable(sign.constantState?.newDrawable() ?: sign)
            imageTintList = ColorStateList.valueOf(accent)
        }
        val place = FrameLayout.LayoutParams(dp(48), dp(48), Gravity.BOTTOM or Gravity.START)
        place.leftMargin = Random.nextInt(dp(150))
        place.bottomMargin = dp(70)
        sky.addView(view, place)
        view.animate().translationY(-dp(220).toFloat()).alpha(0f).setDuration(2600).withEndAction { sky.removeView(view) }
    }

    private fun did(what: String, at: Long) = event("did", what, at / 1000.0, 0.0)

    private fun beside(which: String) = if (guest) did(which, 0) else event(which, "", 0.0, 0.0)

    private fun go(to: Long) {
        counting = 0
        if (party) did("seek", to) else player.seekTo(to)
    }

    private fun readParts(from: JSONObject) {
        val found = from.list("timestamps") {
            val label = skipLabel(it.optString("type"))
            Part((it.getDouble("start") * 1000).toLong(), (it.getDouble("end") * 1000).toLong(), label, (it.optDouble("length", 0.0) * 1000).toLong())
        }
        if (found.isNotEmpty()) parts = found.filter { it.label.isNotEmpty() }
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

    private fun press(id: Int, act: () -> Unit) = findViewById<View>(id).setOnClickListener {
        act()
        hideSoon()
    }

    private fun show(on: Boolean) {
        shown = on
        val target = if (locked) unlock else controls
        target.animate().cancel()
        if (on) target.visibility = View.VISIBLE
        target.animate().alpha(if (on) 1f else 0f).setDuration(180).withEndAction {
            if (!on) target.visibility = View.GONE
        }
        if (!on) hideSystemBars() else hideSoon()
    }

    private fun load(on: Boolean) {
        busy.visibility = if (on) View.VISIBLE else View.GONE
        findViewById<View>(R.id.dim).animate().alpha(if (on) 1f else 0f).setDuration(260)
        findViewById<View>(R.id.middle).visibility = if (on) View.INVISIBLE else View.VISIBLE
    }

    private fun hideSoon() {
        clock.removeCallbacks(hide)
        clock.postDelayed(hide, 3500)
    }

    private fun lock(on: Boolean) {
        show(false)
        locked = on
        show(true)
    }

    private fun togglePlaying() {
        counting = 0
        if (party) return did(if (goes) "pause" else "play", player.currentPosition)
        if (player.playbackState == Player.STATE_ENDED) player.seekTo(0)
        if (player.isPlaying) player.pause() else player.play()
    }

    private fun jump(seconds: Int) {
        val end = if (player.duration == C.TIME_UNSET) Long.MAX_VALUE else player.duration
        go((player.currentPosition + seconds * 1000L).coerceIn(0, end))
        showTime()
    }

    private fun changeSize() {
        val (mode, name) = when (view.resizeMode) {
            AspectRatioFrameLayout.RESIZE_MODE_FIT -> AspectRatioFrameLayout.RESIZE_MODE_ZOOM to "Fills the screen"
            AspectRatioFrameLayout.RESIZE_MODE_ZOOM -> AspectRatioFrameLayout.RESIZE_MODE_FILL to "Stretched"
            else -> AspectRatioFrameLayout.RESIZE_MODE_FIT to "The whole picture"
        }
        view.resizeMode = mode
        say(name, 0)
    }

    private fun say(text: String, picture: Int) {
        hint.text = text
        hint.setCompoundDrawablesRelativeWithIntrinsicBounds(picture, 0, 0, 0)
        hint.visibility = View.VISIBLE
        clock.removeCallbacks(quiet)
        clock.postDelayed(quiet, 900)
    }

    private fun showTime() {
        val total = if (player.duration == C.TIME_UNSET) 0 else player.duration
        if (!scrubbing) bar.setPosition(player.currentPosition)
        bar.setDuration(total)
        bar.setBufferedPosition(player.bufferedPosition)
        position.text = time(player.currentPosition)
        duration.text = time(total)
    }

    private fun time(ms: Long): String {
        val seconds = ms / 1000
        val (h, m, s) = Triple(seconds / 3600, seconds / 60 % 60, seconds % 60)
        return if (h > 0) "%d:%02d:%02d".format(h, m, s) else "%d:%02d".format(m, s)
    }

    private fun showSkip() {
        val at = player.currentPosition
        val part = parts.firstOrNull { it.isAt(at, player.duration) }
        val left = player.duration - at
        when {
            counting > 0 -> offer("Next episode in ${(counting + 1) / 2}") { event("next", "", 0.0, 0.0) }
            part != null && skips == "auto" && !part.skipped -> {
                part.skipped = true
                go(part.end)
                say(part.label.replace("Skip", "Skipped"), 0)
            }
            part != null && skips != "off" -> offer(part.label) { go(part.end) }
            hasNext && player.duration > 300_000 && left < 45_000 ->
                offer(getString(R.string.next)) { beside("next") }
            else -> skip.visibility = View.GONE
        }
        if (isInPictureInPictureMode || locked) skip.visibility = View.GONE
    }

    private fun offer(label: String, act: () -> Unit) {
        skip.text = label
        skip.setOnClickListener {
            skip.visibility = View.GONE
            act()
        }
        skip.visibility = View.VISIBLE
    }

    private fun listenForTouches() {
        val touch = findViewById<View>(R.id.touch)
        val sound = getSystemService(AudioManager::class.java)
        val loudest = sound.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
        var kind = ""
        var level = 0f
        var from = 0L
        val taps = GestureDetector(
            this,
            object : GestureDetector.SimpleOnGestureListener() {
                override fun onDown(event: MotionEvent): Boolean {
                    kind = ""
                    return true
                }

                override fun onSingleTapConfirmed(event: MotionEvent): Boolean {
                    when {
                        sheet.visibility == View.VISIBLE -> openSheet(false)
                        chat.visibility == View.VISIBLE -> openChat(false)
                        else -> show(!shown)
                    }
                    return true
                }

                override fun onDoubleTap(event: MotionEvent): Boolean {
                    if (locked) return true
                    val side = event.x / touch.width
                    when {
                        side < 0.35f -> {
                            jump(-step)
                            say("$step s", R.drawable.rewind)
                        }
                        side > 0.65f -> {
                            jump(step)
                            say("$step s", R.drawable.fast_forward)
                        }
                        else -> togglePlaying()
                    }
                    return true
                }

                override fun onLongPress(event: MotionEvent) {
                    if (locked || party || !player.isPlaying) return
                    kind = "fast"
                    player.setPlaybackSpeed(2f)
                    say("2× while you hold", R.drawable.fast_forward)
                }

                override fun onScroll(down: MotionEvent?, now: MotionEvent, dx: Float, dy: Float): Boolean {
                    if (locked || down == null || now.pointerCount > 1 || kind == "fast") return true
                    val edge = 32 * resources.displayMetrics.density
                    if (down.y < edge || down.y > touch.height - edge) return true
                    val (x, y) = now.x - down.x to down.y - now.y
                    if (kind == "") {
                        kind = if (abs(x) > abs(y)) "seek" else if (down.x < touch.width / 2) "light" else "sound"
                        from = player.currentPosition
                        level = if (kind == "light") brightness() else sound.getStreamVolume(AudioManager.STREAM_MUSIC) / loudest.toFloat()
                    }
                    val moved = (level + y / touch.height * 1.3f).coerceIn(0f, 1f)
                    when (kind) {
                        "seek" -> say(time(target(from, x / touch.width)), 0)
                        "light" -> {
                            window.attributes = window.attributes.apply { screenBrightness = moved.coerceAtLeast(0.01f) }
                            say("${(moved * 100).roundToInt()}%", R.drawable.sun)
                        }
                        "sound" -> {
                            sound.setStreamVolume(AudioManager.STREAM_MUSIC, (moved * loudest).roundToInt(), 0)
                            say("${(moved * 100).roundToInt()}%", R.drawable.volume_2)
                        }
                    }
                    return true
                }
            },
        )
        val pinch = ScaleGestureDetector(
            this,
            object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
                override fun onScaleEnd(detector: ScaleGestureDetector) = Unit

                override fun onScale(detector: ScaleGestureDetector): Boolean {
                    if (locked || abs(detector.scaleFactor - 1) < 0.08f) return false
                    val larger = detector.scaleFactor > 1
                    view.resizeMode =
                        if (larger) AspectRatioFrameLayout.RESIZE_MODE_ZOOM else AspectRatioFrameLayout.RESIZE_MODE_FIT
                    say(if (larger) "Fills the screen" else "The whole picture", 0)
                    return true
                }
            },
        )
        touch.setOnTouchListener { it, event ->
            alone = 0
            pinch.onTouchEvent(event)
            taps.onTouchEvent(event)
            if (event.actionMasked == MotionEvent.ACTION_UP) {
                if (kind == "seek") {
                    seekTo?.let(::go)
                } else if (kind == "fast") {
                    player.setPlaybackSpeed(speed)
                }
                it.performClick()
            }
            if (event.actionMasked == MotionEvent.ACTION_CANCEL && kind == "fast") player.setPlaybackSpeed(speed)
            if (event.actionMasked != MotionEvent.ACTION_MOVE) seekTo = null
            true
        }
    }

    private var seekTo: Long? = null

    private fun target(from: Long, part: Float): Long {
        val end = if (player.duration == C.TIME_UNSET) from else player.duration
        return (from + (part * 90_000).toLong()).coerceIn(0, end).also { seekTo = it }
    }

    private fun brightness(): Float {
        val own = window.attributes.screenBrightness
        if (own >= 0) return own
        return Settings.System.getInt(contentResolver, Settings.System.SCREEN_BRIGHTNESS, 128) / 255f
    }

    override fun onKeyDown(code: Int, event: KeyEvent): Boolean {
        when (code) {
            KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE, KeyEvent.KEYCODE_SPACE -> togglePlaying()
            KeyEvent.KEYCODE_MEDIA_PLAY -> if (party) did("play", 0) else player.play()
            KeyEvent.KEYCODE_MEDIA_PAUSE -> if (party) did("pause", player.currentPosition) else player.pause()
            KeyEvent.KEYCODE_MEDIA_FAST_FORWARD -> jump(step)
            KeyEvent.KEYCODE_MEDIA_REWIND -> jump(-step)
            KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_DPAD_UP, KeyEvent.KEYCODE_DPAD_DOWN -> {
                if (shown) return super.onKeyDown(code, event)
                show(true)
                playButton.requestFocus()
            }
            KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_DPAD_RIGHT -> {
                if (shown) return super.onKeyDown(code, event)
                jump(if (code == KeyEvent.KEYCODE_DPAD_LEFT) -step else step)
                say(time(player.currentPosition), 0)
            }
            else -> return super.onKeyDown(code, event)
        }
        return true
    }

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        when {
            sheet.visibility == View.VISIBLE -> openSheet(false)
            chat.visibility == View.VISIBLE -> openChat(false)
            locked -> show(true)
            else -> @Suppress("DEPRECATION") super.onBackPressed()
        }
    }

    private fun openSheet(open: Boolean) {
        if (open) {
            fillSheet()
            sheet.translationX = 60 * resources.displayMetrics.density
            sheet.alpha = 0f
            sheet.visibility = View.VISIBLE
            sheet.animate().alpha(1f).translationX(0f).setDuration(200)
            show(false)
        } else {
            sheet.visibility = View.GONE
        }
    }

    private fun fillSheet() {
        choices.removeAllViews()
        group("Server", servers.names, servers.on) { event("server", "", it.toDouble(), 0.0) }
        group("Quality", videos.names, videos.on) { event("video", "", it.toDouble(), 0.0) }
        tracks("Audio", C.TRACK_TYPE_AUDIO, false)
        tracks("Subtitles", C.TRACK_TYPE_TEXT, true)
        if (player.currentTracks.containsType(C.TRACK_TYPE_TEXT)) {
            style.optJSONArray("groups")?.let { groups ->
                for (at in 0 until groups.length()) {
                    val one = groups.getJSONObject(at)
                    val names = one.getJSONArray("names").let { all -> List(all.length()) { all.getString(it) } }
                    group(one.getString("title"), names, one.getInt("on")) { event("choice", "style=$at.$it", 0.0, 0.0) }
                }
            }
            val now = if (subtitleDelay == 0L) "In time" else "%+.1f s".format(subtitleDelay / 1000f)
            group("Subtitle timing", listOf("Sooner", now, "Later"), 1) {
                subtitleDelay = if (it == 1) 0 else subtitleDelay + (it - 1) * 500
                event("choice", "delay=${subtitleDelay / 1000f}", 0.0, 0.0)
                fillSheet()
            }
        }
        val speeds = listOf(0.5f, 0.75f, 1f, 1.25f, 1.5f, 1.75f, 2f)
        group("Speed", speeds.map { "${it.toString().removeSuffix(".0")}×" }, speeds.indexOf(speed)) {
            if (party) {
                event("did", "speed", speeds[it].toDouble(), 0.0)
                return@group
            }
            speed = speeds[it]
            player.setPlaybackSpeed(speed)
            event("choice", "speed=$speed", 0.0, 0.0)
            fillSheet()
        }
        playing?.takeIf { !party && it.getString("url").startsWith("http") }?.let { video ->
            group("Another player", listOf("Open in…"), -1) { openElsewhere(video) }
        }
    }

    private fun openElsewhere(video: JSONObject) {
        val headers = video.getJSONObject("headers")
        val open = Intent(Intent.ACTION_VIEW)
            .setDataAndType(Uri.parse(video.getString("url")), "video/*")
            .putExtra("title", episode.text.toString())
            .putExtra("position", player.currentPosition.toInt())
            .putExtra("headers", headers.keys().asSequence().flatMap { listOf(it, headers.getString(it)) }.toList().toTypedArray())
        player.pause()
        startActivity(Intent.createChooser(open, null))
    }

    private fun all(tracks: Tracks, type: Int) = tracks.groups.filter { it.type == type }
        .flatMap { group -> (0 until group.length).filter(group::isTrackSupported).map { group to it } }

    private fun name(track: Pair<Tracks.Group, Int>, or: String): String {
        val format = track.first.getTrackFormat(track.second)
        return format.label ?: format.language?.let { java.util.Locale.forLanguageTag(it).displayLanguage } ?: or
    }

    private fun pickTracks(tracks: Tracks) {
        for (type in listOf(C.TRACK_TYPE_TEXT, C.TRACK_TYPE_AUDIO)) {
            val all = all(tracks, type)
            if (all.isEmpty() || !looked.add(type)) continue
            val names = all.map { name(it, "") }
            fun like(wanted: String): Int {
                val same = names.indexOfFirst { it.equals(wanted, ignoreCase = true) }
                return if (same >= 0) same else names.indexOfFirst { it.take(2).equals(wanted.take(2), ignoreCase = true) }
            }
            val before = wanted[type].orEmpty()
            val at = if (before.isEmpty() || before == "off") -1 else like(before)
            when {
                before == "off" -> choose(type, null)
                at >= 0 -> choose(type, all[at])
                type == C.TRACK_TYPE_TEXT && all.none { it.first.isTrackSelected(it.second) } ->
                    choose(type, all[like(language).coerceAtLeast(0)])
            }
        }
    }

    private fun choose(type: Int, track: Pair<Tracks.Group, Int>?) {
        val choice = player.trackSelectionParameters.buildUpon()
            .clearOverridesOfType(type)
            .setTrackTypeDisabled(type, track == null)
        track?.let { (group, at) -> choice.setOverrideForType(TrackSelectionOverride(group.mediaTrackGroup, at)) }
        player.trackSelectionParameters = choice.build()
    }

    private fun tracks(title: String, type: Int, canBeOff: Boolean) {
        val all = all(player.currentTracks, type)
        if (all.size + (if (canBeOff && all.isNotEmpty()) 1 else 0) < 2) return
        val names = all.mapIndexed { at, track -> name(track, "${title.removeSuffix("s")} ${at + 1}") }
        val on = all.indexOfFirst { (group, track) -> group.isTrackSelected(track) }
        val off = if (canBeOff) 1 else 0
        group(title, (if (canBeOff) listOf("Off") else emptyList()) + names, on + off) { picked ->
            val track = all.getOrNull(picked - off)
            val chosen = if (track == null) "off" else names[picked - off]
            wanted[type] = chosen
            choose(type, track)
            event("choice", "${if (type == C.TRACK_TYPE_TEXT) "sub" else "audio"}=$chosen", 0.0, 0.0)
        }
    }

    private fun group(title: String, names: List<String>, on: Int, pick: (Int) -> Unit) {
        if (names.isEmpty() || names.size == 1 && on >= 0) return
        choices.addView(
            TextView(this).apply {
                text = title
                typeface = bold
                textSize = 13f
                setTextColor(getColor(R.color.muted))
                setPadding(dp(22), dp(10), dp(22), dp(8))
            },
        )
        val row = LinearLayout(this).apply { setPadding(dp(18), 0, dp(18), dp(8)) }
        var chosen: View? = null
        names.forEachIndexed { at, name ->
            val chip = TextView(this).apply {
                text = name.ifBlank { "Option ${at + 1}" }
                textSize = 14f
                typeface = bold
                isClickable = true
                isFocusable = true
                isSelected = at == on
                setTextColor(getColor(if (at == on) R.color.background else R.color.text))
                setBackgroundResource(R.drawable.round)
                if (at == on) backgroundTintList = ColorStateList.valueOf(accent)
                setPadding(dp(16), dp(9), dp(16), dp(9))
                setOnClickListener { pick(at) }
            }
            if (at == on) chosen = chip
            row.addView(
                chip,
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT)
                    .apply { marginEnd = dp(8) },
            )
        }
        val scroller = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            addView(row)
        }
        choices.addView(scroller)
        scroller.post { chosen?.let { scroller.scrollTo((it.left - dp(40)).coerceAtLeast(0), 0) } }
    }

    private fun enterPictureInPicture() {
        val size = player.videoSize
        val shape = if (size.height > 0) (size.width.toFloat() / size.height).coerceIn(0.42f, 2.38f) else 16f / 9
        val params = PictureInPictureParams.Builder().setAspectRatio(Rational((shape * 1000).toInt(), 1000)).build()
        runCatching { enterPictureInPictureMode(params) }
    }

    override fun onPictureInPictureModeChanged(small: Boolean, config: Configuration) {
        super.onPictureInPictureModeChanged(small, config)
        openSheet(false)
        openChat(false)
        show(!small)
    }

    private fun report(name: String) {
        if (player.duration == C.TIME_UNSET) return
        event(name, entry, player.currentPosition / 1000.0, player.duration / 1000.0)
    }

    private fun JSONArray.strings() = List(length(), ::getString)

    private fun <T> JSONObject.list(name: String, read: (JSONObject) -> T): List<T> {
        val all = optJSONArray(name) ?: return emptyList()
        return List(all.length()) { read(all.getJSONObject(it)) }
    }

    private fun hideSystemBars() {
        if (Build.VERSION.SDK_INT >= 30) {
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

    private var away = false

    override fun onStart() {
        super.onStart()
        away = false
    }

    override fun onStop() {
        super.onStop()
        away = true
        report("at")
        player.pause()
    }

    override fun onDestroy() {
        clock.removeCallbacksAndMessages(null)
        if (current === this) {
            current = null
            event("closed", "", 0.0, 0.0)
        }
        player.release()
        super.onDestroy()
    }

    companion object {
        private var current: PlayerActivity? = null

        private val SIGNS = linkedMapOf(
            "heart" to R.id.heart,
            "laugh" to R.id.laugh,
            "cry" to R.id.cry,
            "shock" to R.id.shock,
            "flame" to R.id.flame,
            "clap" to R.id.clap,
        )

        private val waiting = ArrayDeque<Pair<String, String>>()

        @JvmStatic
        fun tell(context: Context, method: String, text: String) {
            Handler(Looper.getMainLooper()).post {
                if (method == "open") {
                    waiting.clear()
                    current?.let {
                        current = null
                        it.finish()
                    }
                    context.startActivity(Intent(context, PlayerActivity::class.java).putExtra("about", text))
                } else {
                    current?.receive(method, text) ?: waiting.addLast(method to text)
                }
            }
        }

        @JvmStatic
        private external fun event(name: String, text: String, position: Double, duration: Double)
    }
}
