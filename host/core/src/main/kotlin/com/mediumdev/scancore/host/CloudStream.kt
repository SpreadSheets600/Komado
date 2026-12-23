package com.mediumdev.scancore.host

import eu.kanade.tachiyomi.animesource.AnimeSource
import eu.kanade.tachiyomi.animesource.model.SAnime
import eu.kanade.tachiyomi.animesource.model.SEpisode
import okhttp3.OkHttpClient
import okhttp3.Response
import java.io.File
import java.security.MessageDigest

interface CloudStreamRuntime {
    fun start(
        context: Any,
        client: () -> OkHttpClient,
    )

    fun load(
        pkg: String,
        file: File,
        classes: ClassLoader,
    ): List<AnimeSource>
}

interface PluginAnimeSource : AnimeSource {
    val baseUrl: String

    suspend fun fetchCover(url: String): Response
}

class SourceTitle(
    val kind: String,
    val provider: String,
    val year: Int?,
    val language: String,
    val single: Boolean,
    val externalIds: Map<String, String> = emptyMap(),
) : SAnime by SAnime.create()

class SourceEpisode(
    val season: Int?,
    val episode: Int?,
    val language: String?,
) : SEpisode by SEpisode.create()

object CloudStream {
    private const val RUNTIME_CLASS = "com.mediumdev.scancore.host.cloudstream.Runtime"

    fun isPlugin(path: String) = path.endsWith(".cs3")

    @Volatile var runtimeClasses: (() -> ClassLoader?)? = null

    private var runtime: CloudStreamRuntime? = null

    @Synchronized
    fun runtime(
        context: Any,
        client: () -> OkHttpClient,
    ): CloudStreamRuntime {
        runtime?.let { return it }
        val classes =
            runtimeClasses?.invoke()
                ?: throw HostError("CloudStream support is not downloaded yet. Open Extensions to get it.", 503)
        val created = Class.forName(RUNTIME_CLASS, true, classes).getDeclaredConstructor().newInstance() as CloudStreamRuntime
        created.start(context, client)
        runtime = created
        return created
    }

    fun sourceId(pkg: String): Long {
        val bytes = MessageDigest.getInstance("MD5").digest("cloudstream/$pkg".toByteArray())
        return (0..7).map { bytes[it].toLong() and 0xff shl 8 * (7 - it) }.reduce(Long::or) and Long.MAX_VALUE
    }
}
