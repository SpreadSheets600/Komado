package com.mediumdev.scancore.host

import com.dokar.quickjs.QuickJs
import com.dokar.quickjs.QuickJsException
import com.dokar.quickjs.binding.asyncFunction
import com.dokar.quickjs.binding.function
import eu.kanade.tachiyomi.animesource.model.AnimeFilterList
import eu.kanade.tachiyomi.animesource.model.AnimesPage
import eu.kanade.tachiyomi.animesource.model.SAnime
import eu.kanade.tachiyomi.animesource.model.SAnimeEpisodeUpdate
import eu.kanade.tachiyomi.animesource.model.SEpisode
import eu.kanade.tachiyomi.animesource.model.Track
import eu.kanade.tachiyomi.animesource.model.Video
import eu.kanade.tachiyomi.animesource.online.AnimeHttpSource
import eu.kanade.tachiyomi.network.GET
import eu.kanade.tachiyomi.network.NetworkHelper
import eu.kanade.tachiyomi.network.await
import eu.kanade.tachiyomi.source.model.FilterList
import eu.kanade.tachiyomi.source.model.MangasPage
import eu.kanade.tachiyomi.source.model.Page
import eu.kanade.tachiyomi.source.model.SChapter
import eu.kanade.tachiyomi.source.model.SManga
import eu.kanade.tachiyomi.source.model.SMangaUpdate
import eu.kanade.tachiyomi.source.online.HttpSource
import eu.kanade.tachiyomi.source.sourcePreferences
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import okhttp3.Headers.Companion.toHeaders
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.MediaType.Companion.toMediaTypeOrNull
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.jsoup.Jsoup
import org.jsoup.nodes.DataNode
import org.jsoup.nodes.Element
import org.jsoup.nodes.TextNode
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get
import java.io.IOException
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec

private const val SITE_KEY = "komado.baseUrl"

internal object Mangayomi {
    fun load(
        entry: JsonObject,
        code: String,
    ): LoadedExtension {
        val script = MangayomiScript(entry, code)
        return if (script.anime) {
            LoadedExtension(anime = listOf(MangayomiAnime(script)))
        } else {
            LoadedExtension(sources = listOf(MangayomiManga(script)))
        }
    }
}

private class MangayomiScript(
    private val entry: JsonObject,
    private val code: String,
) {
    val id = entry.string("id").toLong()
    val name = entry.string("name")
    val lang = entry.string("lang")
    private val defaultBaseUrl = entry.string("baseUrl")
    val baseUrl: String get() = overrideBaseUrl() ?: defaultBaseUrl
    val anime = entry.text("itemType") == "1" || entry.text("isManga") == "false"

    @Volatile
    private var cachedHeaders: Pair<String, Map<String, String>>? = null

    val headers: Map<String, String>
        get() {
            val current = baseUrl
            val cached = cachedHeaders
            if (cached != null && cached.first == current) return cached.second
            val loaded = runCatching { runBlocking { call("getHeaders", current) }.strings() }.getOrDefault(emptyMap())
            cachedHeaders = current to loaded
            return loaded
        }

    private val saved by lazy { sourcePreferences("source_$id") }

    val latest by lazy { runCatching { runBlocking { call("__latest") } }.getOrNull() == JsonPrimitive(true) }

    suspend fun filters() = call("__sheet") as JsonArray

    suspend fun preferences(): JsonArray {
        val own = call("__settings") as JsonArray
        if (defaultBaseUrl.isEmpty() || own.any { it.text("key") == SITE_KEY }) return own
        return buildJsonArray {
            own.forEach(::add)
            add(
                buildJsonObject {
                    put("key", SITE_KEY)
                    put("type", "text")
                    put("title", "Site address")
                    put("summary", "Default: $defaultBaseUrl. Leave empty to reset.")
                    put("entries", JsonArray(emptyList()))
                    put("values", JsonArray(emptyList()))
                    put("value", overrideBaseUrl() ?: "")
                },
            )
        }
    }

    fun save(
        key: String,
        value: JsonElement,
    ) {
        if (key == SITE_KEY) {
            val text = (value as? JsonPrimitive)?.contentOrNull?.trim().orEmpty()
            if (text.isEmpty()) {
                saved.edit().remove("setting.$key").apply()
            } else {
                val valid = normalizedBaseUrl(text) ?: throw HostError("Site address must start with https:// or http://.", 400)
                saved.edit().putString("setting.$key", JsonPrimitive(valid).toString()).apply()
            }
            cachedHeaders = null
            return
        }
        saved.edit().putString("setting.$key", value.toString()).apply()
    }

    private fun normalizedBaseUrl(raw: String): String? {
        val trimmed = raw.trim().trimEnd('/')
        if (trimmed.isEmpty()) return null
        val parsed = trimmed.toHttpUrlOrNull() ?: return null
        return trimmed.takeIf { parsed.scheme == "http" || parsed.scheme == "https" }
    }

    private fun overrideBaseUrl(): String? {
        val raw = saved.getString("setting.$SITE_KEY", null) ?: return null
        val text = runCatching { (Json.parseToJsonElement(raw) as? JsonPrimitive)?.contentOrNull }.getOrNull() ?: raw
        return normalizedBaseUrl(text)
    }

    private fun effectiveEntry(): JsonObject {
        val current = baseUrl
        return if (defaultBaseUrl.isEmpty() || current == defaultBaseUrl) {
            entry
        } else {
            buildJsonObject {
                entry.forEach { (key, value) -> put(key, if (key == "baseUrl") JsonPrimitive(current) else value) }
            }
        }
    }

    suspend fun call(
        method: String,
        vararg arguments: Any,
    ): JsonElement {
        val passed = arguments.joinToString { if (it is String) JsonPrimitive(it).toString() else it.toString() }
        val page = ScriptPage(saved)
        var failure: IOException? = null
        val engine = QuickJs.create(Dispatchers.IO)
        try {
            engine.maxStackSize = 512 * 1024
            engine.memoryLimit = SCRIPT_MEMORY
            engine.function("__host") { page.answer(Json.parseToJsonElement(it[0] as String).jsonArray).toString() }
            engine.asyncFunction("__wait") { delay((it[0] as Number).toLong()) }
            engine.asyncFunction("__fetch") {
                val answer =
                    try {
                        fetch(Json.parseToJsonElement(it[0] as String).jsonArray)
                    } catch (e: CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        if (e is IOException) failure = e
                        buildJsonObject { put("error", e.message ?: e.javaClass.simpleName) }
                    }
                answer.toString()
            }
            val answer =
                engine.evaluate<String>(
                    """
                    globalThis.__source = ${effectiveEntry()};
                    $MANGAYOMI_RUNTIME
                    $code
                    ;globalThis.__extension = new DefaultExtension();
                    JSON.stringify((await __extension.$method($passed)) ?? null);
                    """,
                    "$name.js",
                    false,
                )
            return Json.parseToJsonElement(answer)
        } catch (e: QuickJsException) {
            throw failure ?: HostError("$name did not work: ${e.message.orEmpty().lineSequence().first()}", 502)
        } finally {
            engine.close()
        }
    }

    private suspend fun fetch(request: JsonArray): JsonObject {
        val (method, url, headers, type, body) = request
        val builder = Request.Builder().url(url.jsonPrimitive.content)
        for (header in headers.jsonArray) {
            val (name, value) = header.jsonArray.map { it.jsonPrimitive.content }
            if (!name.equals("Accept-Encoding", ignoreCase = true)) builder.header(name, value)
        }
        val verb = method.jsonPrimitive.content
        val text = body.jsonPrimitive.contentOrNull ?: "".takeIf { verb in setOf("POST", "PUT", "PATCH") }
        builder.method(verb, text?.toByteArray()?.toRequestBody(type.jsonPrimitive.contentOrNull?.toMediaTypeOrNull()))
        return Injekt.get<NetworkHelper>().client.newCall(builder.build()).await().use { response ->
            buildJsonObject {
                put("body", response.body.string())
                put("statusCode", response.code)
                put("reasonPhrase", response.message)
                put("headers", buildJsonObject { response.headers.toMultimap().forEach { (name, values) -> put(name, values.joinToString()) } })
                put("request", buildJsonObject { put("url", response.request.url.toString()) })
            }
        }
    }
}

private class ScriptPage(
    private val saved: android.content.SharedPreferences,
) {
    private val elements = ArrayList<Element>()

    fun answer(request: JsonArray): JsonElement {
        fun text(at: Int) = (request.getOrNull(at) as? JsonPrimitive)?.contentOrNull.orEmpty()
        val element = { text(1).toIntOrNull()?.let { elements.getOrNull(it) } }
        return when (val what = text(0)) {
            "parse" -> JsonPrimitive(keep(Jsoup.parse(text(1)).apply { outputSettings().prettyPrint(false) }))
            "find" -> JsonArray(element()?.let { find(it, text(2), text(3)) }.orEmpty().map { JsonPrimitive(keep(it)) })
            "read" -> JsonPrimitive(element()?.let { read(it, text(2)) }.orEmpty())
            "attr" -> JsonPrimitive(element()?.attr(text(2)).orEmpty())
            "hasAttr" -> JsonPrimitive(element()?.hasAttr(text(2)) ?: false)
            "saved" -> JsonPrimitive(saved.getString(text(1), null))
            "save" -> JsonNull.also { saved.edit().putString(text(1), text(2)).apply() }
            "aes" -> JsonPrimitive(ScriptCipher.aes(text(1), text(2), text(3), encrypt = text(4) == "true"))
            "cryptoJs" -> JsonPrimitive(ScriptCipher.cryptoJs(text(1), text(2), encrypt = text(3) == "true"))
            "atob" -> JsonPrimitive(String(Base64.getMimeDecoder().decode(text(1)), Charsets.ISO_8859_1))
            "btoa" -> JsonPrimitive(Base64.getEncoder().encodeToString(text(1).toByteArray(Charsets.ISO_8859_1)))
            "log" -> JsonNull.also { println(text(1)) }
            else -> throw IllegalArgumentException(what)
        }
    }

    private fun keep(element: Element): Int {
        elements.add(element)
        return elements.lastIndex
    }

    private fun find(
        element: Element,
        how: String,
        what: String,
    ): List<Element> =
        when (how) {
            "select" -> runCatching { element.select(what).filter { it !== element } }.getOrDefault(emptyList())
            "children" -> element.children()
            "getElementsByTagName" -> element.getElementsByTag(what)
            "getElementsByClassName" -> element.getElementsByClass(what)
            "getElementById" -> listOfNotNull(element.getElementById(what))
            "parent" -> listOfNotNull(element.parent())
            "nextElementSibling" -> listOfNotNull(element.nextElementSibling())
            "previousElementSibling" -> listOfNotNull(element.previousElementSibling())
            else -> throw IllegalArgumentException(how)
        }

    private fun read(
        element: Element,
        what: String,
    ): String =
        when (what) {
            "text" ->
                buildString {
                    element.traverse { node, _ ->
                        if (node is TextNode) append(node.wholeText) else if (node is DataNode) append(node.wholeData)
                    }
                }
            "innerHtml" -> element.html()
            "outerHtml" -> element.outerHtml()
            "className" -> element.className()
            "localName" -> element.normalName()
            "getHref" -> first(element, "href")
            "getSrc" -> first(element, "src")
            "getImg" -> first(element, "img")
            "getDataSrc" -> first(element, "data-src")
            else -> throw IllegalArgumentException(what)
        }

    private fun first(
        element: Element,
        name: String,
    ): String =
        element.allElements.firstNotNullOfOrNull { inside ->
            inside.attributes().firstOrNull { it.key.endsWith(name) && it.value.isNotEmpty() }?.value
        }.orEmpty()
}

private object ScriptCipher {
    private const val SALTED = "Salted__"

    fun aes(
        text: String,
        iv: String,
        key: String,
        encrypt: Boolean,
    ): String = runCatching { run(text, key.toByteArray(), iv.toByteArray(), encrypt) }.getOrDefault(text)

    fun cryptoJs(
        text: String,
        passphrase: String,
        encrypt: Boolean,
    ): String =
        runCatching {
            val bytes = if (encrypt) null else Base64.getMimeDecoder().decode(text)
            val salt = bytes?.copyOfRange(8, 16) ?: ByteArray(8).also(SecureRandom()::nextBytes)
            var block = ByteArray(0)
            var derived = ByteArray(0)
            while (derived.size < 48) {
                block = MessageDigest.getInstance("MD5").digest(block + passphrase.toByteArray() + salt)
                derived += block
            }
            val key = derived.copyOf(32)
            val iv = derived.copyOfRange(32, 48)
            if (bytes == null) {
                val sealed = cipher(key, iv, Cipher.ENCRYPT_MODE).doFinal(text.toByteArray())
                Base64.getEncoder().encodeToString(SALTED.toByteArray() + salt + sealed)
            } else {
                String(cipher(key, iv, Cipher.DECRYPT_MODE).doFinal(bytes, 16, bytes.size - 16))
            }
        }.getOrDefault(text)

    private fun run(
        text: String,
        key: ByteArray,
        iv: ByteArray,
        encrypt: Boolean,
    ): String =
        if (encrypt) {
            Base64.getEncoder().encodeToString(cipher(key, iv, Cipher.ENCRYPT_MODE).doFinal(text.toByteArray()))
        } else {
            String(cipher(key, iv, Cipher.DECRYPT_MODE).doFinal(Base64.getMimeDecoder().decode(text)))
        }

    private fun cipher(
        key: ByteArray,
        iv: ByteArray,
        mode: Int,
    ): Cipher =
        Cipher.getInstance("AES/CBC/PKCS5Padding").apply { init(mode, SecretKeySpec(key, "AES"), IvParameterSpec(iv)) }
}

private class MangayomiManga(
    private val script: MangayomiScript,
) : HttpSource(),
    ScriptSource,
    TextSource {
    override val id = script.id
    override val name = script.name
    override val lang = script.lang
    override val baseUrl get() = script.baseUrl
    override val supportsLatest get() = script.latest

    override fun headersBuilder() = super.headersBuilder().apply { script.headers.forEach { (name, value) -> set(name, value) } }

    override suspend fun getPopularManga(page: Int) = found(script.call("getPopular", page))

    override suspend fun getSearchManga(
        page: Int,
        query: String,
        filters: FilterList,
    ) = search(page, query, JsonArray(emptyList()))

    override suspend fun getLatestUpdates(page: Int) = found(script.call("getLatestUpdates", page))

    override suspend fun search(
        page: Int,
        query: String,
        filters: JsonArray,
    ) = found(script.call("__search", query, page, filters))

    override suspend fun filters() = script.filters()

    override suspend fun preferences() = script.preferences()

    override fun setPreference(
        key: String,
        value: JsonElement,
    ) = script.save(key, value)

    override suspend fun text(chapter: SChapter): JsonArray {
        val html = (script.call("getHtmlContent", chapter.name, chapter.url) as? JsonPrimitive)?.contentOrNull.orEmpty()
        return ChapterText.blocks(html, baseUrl)
    }

    private fun found(answer: JsonElement) = MangasPage(answer.rows("list").map(::manga), answer.text("hasNextPage") == "true")

    private fun manga(json: JsonElement) =
        SManga.create().apply {
            url = json.text("link").orEmpty()
            title = json.text("title") ?: json.text("name").orEmpty()
            thumbnail_url = json.text("imageUrl")
        }

    override suspend fun getMangaUpdate(
        manga: SManga,
        chapters: List<SChapter>,
        fetchDetails: Boolean,
        fetchChapters: Boolean,
    ): SMangaUpdate {
        val answer = script.call("getDetail", manga.url)
        val details =
            manga(answer).apply {
                url = manga.url
                title = title.ifEmpty { manga.title }
                description = answer.text("description")
                author = answer.text("author")
                artist = answer.text("artist")
                genre = answer.rows("genre").joinToString { it.jsonPrimitive.content }
                status = status(answer)
            }
        val list =
            answer.rows("chapters").map { row ->
                SChapter.create().apply {
                    url = row.text("url").orEmpty()
                    name = row.text("name").orEmpty()
                    scanlator = row.text("scanlator")?.ifBlank { null }
                    date_upload = row.text("dateUpload")?.toLongOrNull() ?: 0
                }
            }
        return SMangaUpdate(details, list)
    }

    override suspend fun getPageList(chapter: SChapter) =
        (script.call("getPageList", chapter.url) as? JsonArray).orEmpty().map { page ->
            if (page is JsonPrimitive) {
                Page(imageUrl = page.content.trim())
            } else {
                Page(url = page.field("headers")?.toString().orEmpty(), imageUrl = page.text("url"))
            }
        }

    override fun imageRequest(page: Page): Request {
        val own = if (page.url.startsWith("{")) Json.parseToJsonElement(page.url).strings() else emptyMap()
        return GET(page.imageUrl!!, headers.newBuilder().apply { own.forEach { (name, value) -> set(name, value) } }.build())
    }
}

private class MangayomiAnime(
    private val script: MangayomiScript,
) : AnimeHttpSource(),
    ScriptSource {
    override val id = script.id
    override val name = script.name
    override val lang = script.lang
    override val baseUrl get() = script.baseUrl
    override val supportsLatest get() = script.latest

    override fun headersBuilder() = super.headersBuilder().apply { script.headers.forEach { (name, value) -> set(name, value) } }

    override suspend fun getPopularAnime(page: Int) = found(script.call("getPopular", page))

    override suspend fun getSearchAnime(
        page: Int,
        query: String,
        filters: AnimeFilterList,
    ) = search(page, query, JsonArray(emptyList()))

    override suspend fun getLatestUpdates(page: Int) = found(script.call("getLatestUpdates", page))

    override suspend fun search(
        page: Int,
        query: String,
        filters: JsonArray,
    ) = found(script.call("__search", query, page, filters))

    override suspend fun filters() = script.filters()

    override suspend fun preferences() = script.preferences()

    override fun setPreference(
        key: String,
        value: JsonElement,
    ) = script.save(key, value)

    private fun found(answer: JsonElement) = AnimesPage(answer.rows("list").map(::anime), answer.text("hasNextPage") == "true")

    private fun anime(json: JsonElement) =
        SAnime.create().apply {
            url = json.text("link").orEmpty()
            title = json.text("title") ?: json.text("name").orEmpty()
            thumbnail_url = json.text("imageUrl")
        }

    override suspend fun getAnimeEpisodeUpdate(
        anime: SAnime,
        episodes: List<SEpisode>,
        fetchDetails: Boolean,
        fetchEpisodes: Boolean,
    ): SAnimeEpisodeUpdate {
        val answer = script.call("getDetail", anime.url)
        val details =
            anime(answer).apply {
                url = anime.url
                title = title.ifEmpty { anime.title }
                description = answer.text("description")
                author = answer.text("author")
                artist = answer.text("artist")
                genre = answer.rows("genre").joinToString { it.jsonPrimitive.content }
                status = status(answer)
            }
        val list =
            answer.rows("chapters").ifEmpty { answer.rows("episodes") }.map { row ->
                SEpisode.create().apply {
                    url = row.text("url").orEmpty()
                    name = row.text("name").orEmpty()
                    scanlator = row.text("scanlator")?.ifBlank { null }
                    date_upload = row.text("dateUpload")?.toLongOrNull() ?: 0
                }
            }
        return SAnimeEpisodeUpdate(details, list)
    }

    @Deprecated("Aniyomi's extensions name hosters first; these have videos only")
    override suspend fun getVideoList(episode: SEpisode) =
        (script.call("getVideoList", episode.url) as? JsonArray).orEmpty().mapNotNull { row ->
            val address = row.text("originalUrl") ?: row.text("url") ?: return@mapNotNull null
            Video(
                videoUrl = address,
                videoTitle = row.text("quality").orEmpty(),
                headers = (row.field("headers") as? JsonObject)?.strings()?.toHeaders(),
                subtitleTracks = tracks(row.rows("subtitles")),
                audioTracks = tracks(row.rows("audios")),
                initialized = true,
            )
        }

    private fun tracks(rows: List<JsonElement>) =
        rows.mapNotNull { row -> row.text("file")?.takeIf { it.startsWith("http") }?.let { Track(it, row.text("label").orEmpty()) } }
}

private fun JsonElement.field(key: String) = (this as? JsonObject)?.get(key)

internal fun JsonElement.text(key: String) = (field(key) as? JsonPrimitive)?.contentOrNull

internal fun JsonElement.rows(key: String): List<JsonElement> = (field(key) as? JsonArray).orEmpty()

private fun JsonElement.strings() = (this as? JsonObject).orEmpty().mapValues { (_, value) -> (value as? JsonPrimitive)?.content.orEmpty() }

private fun status(answer: JsonElement) = listOf(1, 2, 6, 5, 4).getOrElse(answer.text("status")?.toIntOrNull() ?: -1) { 0 }
