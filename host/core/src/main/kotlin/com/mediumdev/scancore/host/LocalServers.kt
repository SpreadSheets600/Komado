package com.mediumdev.scancore.host

import eu.kanade.tachiyomi.animesource.AnimeSource
import eu.kanade.tachiyomi.animesource.model.HttpServer
import eu.kanade.tachiyomi.animesource.model.Video
import eu.kanade.tachiyomi.animesource.online.AnimeHttpSource
import java.util.concurrent.ConcurrentHashMap

object LocalServers {
    private val servers = ConcurrentHashMap<Long, HttpServer>()

    fun serve(
        source: AnimeSource,
        video: Video,
    ): Video {
        if (!video.usesHttpServer()) return video
        val http = source as? AnimeHttpSource ?: return video
        val server =
            synchronized(this) {
                servers[source.id]?.takeIf { it.isRunning() }
                    ?: http.createHttpServer()?.also {
                        it.start()
                        servers[source.id] = it
                    }
            } ?: return video
        if (!server.isRunning() || server.listeningPort <= 0) return video
        return video.copyHttpServer(server.listeningPort)
    }
}
