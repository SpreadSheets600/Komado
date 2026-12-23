package com.mediumdev.scancore.host

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import okhttp3.OkHttpClient
import java.io.File
import java.security.MessageDigest

interface EchoRuntime {
    fun start(
        context: Any,
        client: () -> OkHttpClient,
        settings: File,
    )

    fun load(
        pkg: String,
        file: File,
        classes: ClassLoader,
        meta: Map<String, String>,
    ): List<MusicSource>
}

interface MusicSource {
    val id: Long
    val name: String
    val lang: String
    val baseUrl: String

    suspend fun search(
        query: String,
        page: Int,
    ): JsonArray

    suspend fun popular(page: Int): JsonArray

    suspend fun stream(song: JsonObject): JsonObject

    suspend fun lyrics(song: JsonObject): JsonObject

    suspend fun home(tab: String?): JsonObject = throw HostError("$name cannot do that.", 501)

    suspend fun open(
        item: JsonObject,
        tab: String?,
    ): JsonObject = throw HostError("$name cannot do that.", 501)

    suspend fun radio(song: JsonObject): JsonArray = throw HostError("$name cannot do that.", 501)
}

object Echo {
    private const val RUNTIME_CLASS = "com.mediumdev.scancore.host.echo.Runtime"

    fun isPlugin(path: String) = path.endsWith(".eapk")

    @Volatile var runtimeClasses: (() -> ClassLoader?)? = null

    private var runtime: EchoRuntime? = null

    @Synchronized
    fun runtime(
        context: Any,
        client: () -> OkHttpClient,
        settings: File,
    ): EchoRuntime {
        runtime?.let { return it }
        val classes =
            runtimeClasses?.invoke()
                ?: throw HostError("Echo support is not downloaded yet. Open Extensions to get it.", 503)
        val created = Class.forName(RUNTIME_CLASS, true, classes).getDeclaredConstructor().newInstance() as EchoRuntime
        created.start(context, client, settings)
        runtime = created
        return created
    }

    fun sourceId(pkg: String): Long {
        val bytes = MessageDigest.getInstance("MD5").digest("echo/$pkg".toByteArray())
        return (0..7).map { bytes[it].toLong() and 0xff shl 8 * (7 - it) }.reduce(Long::or) and Long.MAX_VALUE
    }
}
