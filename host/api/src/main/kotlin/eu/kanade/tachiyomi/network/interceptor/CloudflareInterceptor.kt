package eu.kanade.tachiyomi.network.interceptor

import eu.kanade.tachiyomi.network.BrowserCheckException
import eu.kanade.tachiyomi.network.HostNetwork
import okhttp3.HttpUrl
import okhttp3.Interceptor
import okhttp3.Request
import okhttp3.Response
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.locks.ReentrantReadWriteLock
import kotlin.concurrent.read
import kotlin.concurrent.write

class CloudflareInterceptor : Interceptor {
    override fun intercept(chain: Interceptor.Chain): Response {
        val request = chain.request()
        val lock = hostLocks.computeIfAbsent(request.url.host) { ReentrantReadWriteLock() }
        val (response, clearance) =
            lock.read {
                val response = chain.proceed(request)
                if (!isChallenge(response)) return response
                response to clearance(request.url)
            }
        val sent = response.request
        val userAgent = sent.header("User-Agent") ?: HostNetwork.userAgent
        response.close()
        val solved =
            lock.write {
                isCleared(request.url, clearance) ||
                    listOfNotNull(HostNetwork.browserCheckSolver, HostNetwork.readerBrowserCheck).any { solver ->
                        runCatching { solver.solve(challengeUrl(request), userAgent, sent.headers) }.getOrDefault(false)
                    }
            }
        if (solved) {
            val again = chain.proceed(request)
            if (!isChallenge(again)) return again
            again.close()
        }
        throw BrowserCheckException(request.url.newBuilder().encodedPath("/").query(null).fragment(null).build().toString(), userAgent)
    }

    private fun clearance(url: HttpUrl): String? =
        HostNetwork.cookieJar.loadForRequest(url).firstOrNull { it.name == "cf_clearance" }?.value

    private fun isCleared(
        url: HttpUrl,
        previous: String?,
    ): Boolean = clearance(url).let { !it.isNullOrBlank() && it != previous }

    private fun challengeUrl(request: Request): HttpUrl =
        if (request.method == "GET") request.url else request.url.newBuilder().encodedPath("/").query(null).fragment(null).build()

    companion object {
        private val hostLocks = ConcurrentHashMap<String, ReentrantReadWriteLock>()

        fun isChallenge(response: Response): Boolean {
            if (response.code !in setOf(403, 503, 429)) return false
            if (response.header("Server")?.startsWith("cloudflare", true) != true) return false
            return response.header("cf-mitigated") == "challenge" ||
                response.peekBody(8192).string().let { "Just a moment" in it || "challenge-platform" in it }
        }
    }
}
