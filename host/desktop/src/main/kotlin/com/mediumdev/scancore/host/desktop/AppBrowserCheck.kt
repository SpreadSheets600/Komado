package com.mediumdev.scancore.host.desktop

import com.mediumdev.scancore.host.RpcServer
import eu.kanade.tachiyomi.network.BrowserCheckSolver
import eu.kanade.tachiyomi.network.HostNetwork
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import okhttp3.Cookie
import okhttp3.Headers
import okhttp3.HttpUrl

class AppBrowserCheck(
    private val server: RpcServer,
) : BrowserCheckSolver {
    override fun solve(
        url: HttpUrl,
        userAgent: String,
        headers: Headers,
    ): Boolean {
        val params =
            buildJsonObject {
                put("url", url.toString())
                put("userAgent", userAgent)
                put(
                    "headers",
                    buildJsonObject {
                        for ((name, value) in headers) if (name.lowercase() !in skipped) put(name, value)
                    },
                )
            }
        val answer = server.ask("solveBrowserCheck", params, 40_000) as? JsonObject ?: return false
        val cookies = (answer["cookies"] as? JsonArray).orEmpty().mapNotNull { Cookie.parse(url, it.jsonPrimitive.content) }
        if (cookies.none { it.name == "cf_clearance" }) return false
        HostNetwork.cookieJar.saveFromResponse(url, cookies)
        return true
    }

    private val skipped = setOf("cookie", "host", "content-length", "accept-encoding", "connection", "user-agent")
}
