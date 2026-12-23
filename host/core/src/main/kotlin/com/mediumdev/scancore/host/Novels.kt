package com.mediumdev.scancore.host

import com.dokar.quickjs.QuickJs
import com.dokar.quickjs.QuickJsException
import com.dokar.quickjs.binding.asyncFunction
import com.dokar.quickjs.binding.function
import eu.kanade.tachiyomi.network.NetworkHelper
import eu.kanade.tachiyomi.network.await
import eu.kanade.tachiyomi.source.model.FilterList
import eu.kanade.tachiyomi.source.model.MangasPage
import eu.kanade.tachiyomi.source.model.SChapter
import eu.kanade.tachiyomi.source.model.SManga
import eu.kanade.tachiyomi.source.model.SMangaUpdate
import eu.kanade.tachiyomi.source.online.HttpSource
import eu.kanade.tachiyomi.source.sourcePreferences
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.supervisorScope
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.MediaType.Companion.toMediaTypeOrNull
import okhttp3.MultipartBody
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.RequestBody.Companion.toRequestBody
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get
import java.io.File
import java.io.IOException
import java.nio.charset.Charset
import java.security.MessageDigest
import java.util.Base64
import java.util.concurrent.ConcurrentHashMap

// LNReader's plugins: one compiled JavaScript file each. The app saves it as
// it does Mangayomi's, below a line with its entry in the repository's index.
internal object Novels {
    fun load(
        entry: JsonObject,
        code: String,
    ) = LoadedExtension(sources = listOf(NovelSource(entry, NovelPlugin(entry, code))))
}

private class NovelPlugin(
    entry: JsonObject,
    private val code: String,
) {
    // LNReader's are words; the app and the names of settings want numbers.
    val id: Long =
        MessageDigest.getInstance("SHA-256").digest("lnreader/${entry.string("id")}".toByteArray())
            .take(8).fold(0L) { id, byte -> (id shl 8) or (byte.toLong() and 0xff) } and Long.MAX_VALUE
    val name = entry.string("name")
    private val saved by lazy { sourcePreferences("source_$id") }

    fun save(
        key: String,
        value: JsonElement,
    ) = saved.edit().putString(key, buildJsonObject { put("value", value) }.toString()).apply()

    // One of __novels' functions. Every call starts the plugin anew.
    suspend fun call(
        method: String,
        vararg arguments: JsonElement,
    ): JsonElement {
        val answer = CompletableDeferred<JsonElement>()
        val waits = ConcurrentHashMap<Long, CompletableDeferred<Unit>>()
        val bodies = ConcurrentHashMap<Long, ByteArray>()
        var failure: IOException? = null
        val engine = QuickJs.create(Dispatchers.IO)
        try {
            // Under the stack of the threads it runs on, so runaway recursion is an error and not a crash.
            engine.maxStackSize = 512 * 1024
            engine.function("__host") {
                val request = Json.parseToJsonElement(it[0] as String).jsonArray
                if (request[0].jsonPrimitive.content == "stop") waits.remove(request[1].jsonPrimitive.content.toLong())?.complete(Unit)
                host(request, bodies).toString()
            }
            engine.function("__answer") { answer.complete(Json.parseToJsonElement(it[0] as String)) }
            // True when the time is up, false when it was stopped.
            engine.asyncFunction("__wait") {
                val stopped = CompletableDeferred<Unit>()
                waits[(it[0] as Number).toLong()] = stopped
                withTimeoutOrNull((it[1] as Number).toLong()) { stopped.await() } == null
            }
            engine.asyncFunction("__fetch") {
                try {
                    fetch(Json.parseToJsonElement(it[0] as String).jsonArray, bodies).toString()
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    if (e is IOException) failure = e
                    buildJsonObject { put("error", e.message ?: e.javaClass.simpleName) }.toString()
                }
            }
            for (part in runtime) engine.evaluate<Any?>(part)
            val script =
                """
                globalThis.__plugin = (function (require, module) {
                    var exports = module.exports = {};
                    $code
                    ;return exports.default || module.exports.default || module.exports;
                })(__require, {});
                (async () => __novels.$method(${arguments.joinToString()}))().then(
                    (value) => __answer(JSON.stringify([value ?? null])),
                    (error) => __answer(JSON.stringify({ error: String(error?.message ?? error) })),
                );
                null
                """
            val result =
                supervisorScope {
                    val running = async { engine.evaluate<Any?>(script, "$name.js", false) }
                    // Whatever the plugin leaves running (a request's time limit) is not waited for.
                    select {
                        answer.onAwait { it }
                        running.onAwait { if (answer.isCompleted) answer.await() else throw HostError("$name gave no answer.", 502) }
                    }.also { running.cancel() }
                }
            if (result is JsonArray) return result[0]
            throw failure ?: HostError("$name: ${result.jsonObject.string("error")}", 502)
        } catch (e: QuickJsException) {
            throw failure ?: HostError("$name did not work: ${e.message.orEmpty().lineSequence().first()}", 502)
        } finally {
            engine.close()
        }
    }

    private fun host(
        request: JsonArray,
        bodies: Map<Long, ByteArray>,
    ): JsonElement {
        fun text(at: Int) = request[at].jsonPrimitive.content
        return when (val what = text(0)) {
            "stop" -> JsonNull
            "bytes" -> JsonPrimitive(String(bodies[text(1).toLong()] ?: ByteArray(0), Charsets.ISO_8859_1))
            "url" -> url(text(1), text(2))
            "get" -> JsonPrimitive(saved.getString(text(1), null))
            "set" -> JsonNull.also { saved.edit().putString(text(1), text(2).ifEmpty { null }).apply() }
            "keys" -> JsonArray(saved.all.keys.map(::JsonPrimitive))
            "clear" -> JsonNull.also { saved.edit().clear().apply() }
            "decode" -> JsonPrimitive(String(text(1).toByteArray(Charsets.ISO_8859_1), charset(text(2)) ?: Charsets.UTF_8))
            "atob" -> JsonPrimitive(String(Base64.getMimeDecoder().decode(text(1)), Charsets.ISO_8859_1))
            "btoa" -> JsonPrimitive(Base64.getEncoder().encodeToString(text(1).toByteArray(Charsets.ISO_8859_1)))
            else -> throw IllegalArgumentException(what)
        }
    }

    private fun charset(name: String) = runCatching { Charset.forName(name) }.getOrNull()

    private fun url(
        address: String,
        base: String,
    ): JsonElement {
        val url = (if (base.isEmpty()) address.toHttpUrlOrNull() else base.toHttpUrlOrNull()?.resolve(address)) ?: return JsonNull
        return buildJsonObject {
            put("protocol", "${url.scheme}:")
            put("username", url.encodedUsername)
            put("password", url.encodedPassword)
            put("hostname", url.host)
            put("port", if (url.port == okhttp3.HttpUrl.defaultPort(url.scheme)) "" else url.port.toString())
            put("pathname", url.encodedPath)
            put("search", url.encodedQuery.orEmpty())
            put("hash", url.encodedFragment?.let { "#$it" }.orEmpty())
        }
    }

    private suspend fun fetch(
        request: JsonArray,
        bodies: MutableMap<Long, ByteArray>,
    ): JsonObject {
        val (id, url, method, headers, kind) = request
        val builder = Request.Builder().url(url.jsonPrimitive.content)
        // OkHttp only undoes the compression it asked for itself.
        val sent = headers.jsonObject.mapValues { it.value.jsonPrimitive.content }.filterKeys { it != "accept-encoding" }
        for ((name, value) in sent) builder.header(name, value)
        val verb = method.jsonPrimitive.content
        val body = body(kind.jsonPrimitive.content, request[5], sent["content-type"])
        builder.method(verb, body ?: ByteArray(0).toRequestBody().takeIf { verb in setOf("POST", "PUT", "PATCH") })
        return Injekt.get<NetworkHelper>().client.newCall(builder.build()).await().use { response ->
            val bytes = response.body.bytes()
            bodies[id.jsonPrimitive.content.toLong()] = bytes
            val charset = charset(request[6].jsonPrimitive.content) ?: response.body.contentType()?.charset() ?: Charsets.UTF_8
            buildJsonObject {
                put("status", response.code)
                put("statusText", response.message)
                put("url", response.request.url.toString())
                put("redirected", response.priorResponse != null)
                put("headers", buildJsonObject { response.headers.toMultimap().forEach { (name, values) -> put(name, values.joinToString()) } })
                put("body", String(bytes, charset))
            }
        }
    }

    private fun body(
        kind: String,
        data: JsonElement,
        type: String?,
    ): RequestBody? =
        when (kind) {
            "" -> null
            "form" ->
                MultipartBody.Builder().setType(MultipartBody.FORM).apply {
                    for (pair in data.jsonArray) addFormDataPart(pair.jsonArray[0].jsonPrimitive.content, pair.jsonArray[1].jsonPrimitive.content)
                }.build()
            "urlencoded" -> data.jsonPrimitive.content.toByteArray().toRequestBody("application/x-www-form-urlencoded;charset=UTF-8".toMediaType())
            "bytes" -> data.jsonPrimitive.content.toByteArray(Charsets.ISO_8859_1).toRequestBody(type?.toMediaTypeOrNull())
            else -> data.jsonPrimitive.content.toByteArray().toRequestBody((type ?: "text/plain;charset=UTF-8").toMediaTypeOrNull())
        }

    private companion object {
        // Compiled once: the libraries are long.
        val runtime: List<ByteArray> by lazy {
            QuickJs.create(Dispatchers.IO).use { engine ->
                listOf("bridge.js", "vendor.js", "runtime.js").map { name ->
                    val source = NovelPlugin::class.java.getResourceAsStream("/novels/$name")!!.reader().readText()
                    engine.compile("$source\n;null", name, false)
                }
            }
        }
    }
}

private class NovelSource(
    entry: JsonObject,
    private val plugin: NovelPlugin,
) : HttpSource(),
    ScriptSource,
    TextSource {
    override val id = plugin.id
    override val name = plugin.name
    override val lang = entry.string("lang")
    override val baseUrl = entry.string("site").trimEnd('/')
    override val supportsLatest = true

    // Only pictures are asked for with these: plugins send their own with the rest.
    override fun headersBuilder() =
        super.headersBuilder().set("Referer", "$baseUrl/").apply {
            val own = runCatching { runBlocking { plugin.call("images") }.jsonObject }.getOrNull().orEmpty()
            for ((name, value) in own) set(name, value.jsonPrimitive.content)
        }

    override fun getMangaUrl(manga: SManga) = address(manga.url)

    override fun getChapterUrl(chapter: SChapter) = address(chapter.url)

    private fun address(path: String) = if (path.startsWith("http")) path else "$baseUrl/${path.trimStart('/')}"

    override suspend fun getPopularManga(page: Int) = list(page, latest = false, JsonArray(emptyList()))

    override suspend fun getLatestUpdates(page: Int) = list(page, latest = true, JsonArray(emptyList()))

    override suspend fun getSearchManga(
        page: Int,
        query: String,
        filters: FilterList,
    ) = search(page, query, JsonArray(emptyList()))

    // Filters shape a plugin's lists, not its search.
    override suspend fun search(
        page: Int,
        query: String,
        filters: JsonArray,
    ) = if (query.isBlank()) {
        list(page, latest = false, filters)
    } else {
        found(plugin.call("search", JsonPrimitive(query.trim()), JsonPrimitive(page)))
    }

    private suspend fun list(
        page: Int,
        latest: Boolean,
        filters: JsonArray,
    ) = found(plugin.call("list", JsonPrimitive(page), JsonPrimitive(latest), filters))

    // Plugins do not say whether there is more: an empty page is the end.
    private fun found(answer: JsonElement): MangasPage {
        val novels = (answer as? JsonArray).orEmpty().mapNotNull(::novel)
        return MangasPage(novels, novels.isNotEmpty())
    }

    private fun novel(json: JsonElement): SManga? {
        val path = json.text("path")?.ifBlank { null } ?: return null
        return SManga.create().apply {
            url = path
            title = json.text("name").orEmpty().trim()
            thumbnail_url = json.text("cover")
        }
    }

    override suspend fun getMangaUpdate(
        manga: SManga,
        chapters: List<SChapter>,
        fetchDetails: Boolean,
        fetchChapters: Boolean,
    ): SMangaUpdate {
        val answer = plugin.call("novel", JsonPrimitive(manga.url), JsonPrimitive(fetchChapters))
        val details =
            SManga.create().apply {
                url = manga.url
                title = answer.text("name")?.trim().orEmpty().ifEmpty { manga.title }
                thumbnail_url = answer.text("cover")
                description = answer.text("summary")
                author = answer.text("author")
                artist = answer.text("artist")
                genre = answer.text("genres")
                status =
                    when (answer.text("status")) {
                        "Ongoing" -> SManga.ONGOING
                        "Completed" -> SManga.COMPLETED
                        "Licensed" -> SManga.LICENSED
                        "Publishing Finished" -> SManga.PUBLISHING_FINISHED
                        "Cancelled" -> SManga.CANCELLED
                        "On Hiatus" -> SManga.ON_HIATUS
                        else -> SManga.UNKNOWN
                    }
            }
        val list =
            answer.rows("chapters").map { row ->
                SChapter.create().apply {
                    url = row.text("url").orEmpty()
                    name = row.text("name").orEmpty()
                    chapter_number = row.text("number")?.toFloatOrNull() ?: -1f
                    date_upload = row.text("uploaded")?.toDoubleOrNull()?.toLong() ?: 0
                }
            }
        // The app has the newest first, as Mihon's sources do.
        return SMangaUpdate(details, list.reversed())
    }

    override suspend fun text(chapter: SChapter): JsonArray {
        val html = (plugin.call("chapter", JsonPrimitive(chapter.url)) as? JsonPrimitive)?.contentOrNull.orEmpty()
        return ChapterText.blocks(html, address(chapter.url))
    }

    override suspend fun filters() = plugin.call("filters").jsonArray

    override suspend fun preferences() = plugin.call("preferences").jsonArray

    override fun setPreference(
        key: String,
        value: JsonElement,
    ) = plugin.save(key, value)
}
