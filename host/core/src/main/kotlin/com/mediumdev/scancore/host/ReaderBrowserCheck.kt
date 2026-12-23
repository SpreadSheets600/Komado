package com.mediumdev.scancore.host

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
import java.util.concurrent.ConcurrentHashMap

class ReaderBrowserCheck(
    private val server: RpcServer,
) : BrowserCheckSolver {
    private val declined = ConcurrentHashMap<String, Long>()

    override fun solve(
        url: HttpUrl,
        userAgent: String,
        headers: Headers,
    ): Boolean {
        val now = System.currentTimeMillis()
        if ((declined[url.host] ?: 0) > now) return false
        val before = clearance(url)
        val site = url.newBuilder().encodedPath("/").query(null).fragment(null).build()
        val params =
            buildJsonObject {
                put("url", site.toString())
                put("userAgent", userAgent)
            }
        val answer = server.ask("readerBrowserCheck", params, 95_000) as? JsonObject
        val cookies = (answer?.get("cookies") as? JsonArray).orEmpty().mapNotNull { Cookie.parse(url, it.jsonPrimitive.content) }
        if (cookies.isNotEmpty()) HostNetwork.cookieJar.saveFromResponse(url, cookies)
        val after = clearance(url)
        val passed = !after.isNullOrBlank() && after != before
        val quiet = answer?.get("quiet")?.jsonPrimitive?.content == "true"
        if (!passed && !quiet) declined[url.host] = now + 10 * 60_000
        return passed
    }

    private fun clearance(url: HttpUrl) = HostNetwork.cookieJar.loadForRequest(url).firstOrNull { it.name == "cf_clearance" }?.value
}
