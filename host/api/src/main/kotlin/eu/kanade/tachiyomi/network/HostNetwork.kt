package eu.kanade.tachiyomi.network

import okhttp3.CookieJar
import okhttp3.Dns
import okhttp3.Headers
import okhttp3.HttpUrl
import java.io.File
import java.net.InetAddress

object HostNetwork {
    @Volatile
    var userAgent: String =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36"

    @Volatile
    var cookieJar: CookieJar = MemoryCookieJar()

    @Volatile
    var cacheDir: File? = null

    @Volatile
    var dns: Dns = Dns.SYSTEM

    @Volatile
    var browserCheckSolver: BrowserCheckSolver? = null

    @Volatile
    var readerBrowserCheck: BrowserCheckSolver? = null

    val loopbackForTestDomains =
        Dns { host ->
            if (host.endsWith(".test")) listOf(InetAddress.getLoopbackAddress()) else Dns.SYSTEM.lookup(host)
        }
}

fun interface BrowserCheckSolver {
    fun solve(
        url: HttpUrl,
        userAgent: String,
        headers: Headers,
    ): Boolean
}

class BrowserCheckException(
    val url: String,
    val userAgent: String = HostNetwork.userAgent,
) : java.io.IOException("$url asked for a browser check.")
