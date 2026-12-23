package com.mediumdev.scancore.host.android

import android.annotation.SuppressLint
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.webkit.CookieManager
import android.webkit.JavascriptInterface
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import eu.kanade.tachiyomi.network.BrowserCheckSolver
import eu.kanade.tachiyomi.network.PersistentCookieJar
import okhttp3.Cookie
import okhttp3.Headers
import okhttp3.HttpUrl
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class WebViewBrowserCheck(
    context: Context,
) : BrowserCheckSolver {
    private val context = context.applicationContext
    private val main = Handler(Looper.getMainLooper())

    private val listener =
        """
        addEventListener("message", ({data}) => {
            if (data && data.source === "cloudflare-challenge") scancore.postMessage(String(data.event));
        })
        """.trimIndent()

    @SuppressLint("SetJavaScriptEnabled")
    override fun solve(
        url: HttpUrl,
        userAgent: String,
        headers: Headers,
    ): Boolean {
        if (Looper.myLooper() == Looper.getMainLooper()) return false
        val target = url.toString()
        val cookies = CookieManager.getInstance()
        val previous = clearance(target)
        val latch = CountDownLatch(1)
        var web: WebView? = null
        var passed = false
        var gone = false
        var challenged = false
        main.post {
            try {
                cookies.setCookie(target, "cf_clearance=; Max-Age=0")
                web =
                    WebView(context).apply {
                        settings.javaScriptEnabled = true
                        settings.domStorageEnabled = true
                        settings.userAgentString = userAgent
                        cookies.setAcceptCookie(true)
                        cookies.setAcceptThirdPartyCookies(this, true)
                        addJavascriptInterface(
                            object {
                                @Suppress("unused")
                                @JavascriptInterface
                                fun postMessage(event: String) {
                                    if (event == "interactiveBegin" || event == "fail") latch.countDown()
                                }
                            },
                            "scancore",
                        )
                        webViewClient =
                            object : WebViewClient() {
                                override fun onPageFinished(
                                    view: WebView,
                                    finished: String,
                                ) {
                                    val now = clearance(target)
                                    if (!now.isNullOrBlank() && now != previous) {
                                        passed = true
                                        latch.countDown()
                                    } else if (!challenged) {
                                        latch.countDown()
                                    } else {
                                        view.evaluateJavascript(listener, null)
                                    }
                                }

                                override fun onReceivedHttpError(
                                    view: WebView,
                                    request: WebResourceRequest,
                                    response: WebResourceResponse,
                                ) {
                                    if (!request.isForMainFrame) return
                                    if (response.responseHeaders?.get("cf-mitigated") == "challenge" || response.statusCode in setOf(403, 503, 429)) {
                                        challenged = true
                                    } else {
                                        latch.countDown()
                                    }
                                }

                                override fun onRenderProcessGone(
                                    view: WebView,
                                    detail: RenderProcessGoneDetail,
                                ): Boolean {
                                    gone = true
                                    latch.countDown()
                                    return true
                                }
                            }
                        loadUrl(target, headers.toMap())
                    }
                val poll =
                    object : Runnable {
                        override fun run() {
                            if (latch.count == 0L) return
                            val now = clearance(target)
                            if (!now.isNullOrBlank() && now != previous) {
                                passed = true
                                latch.countDown()
                            } else {
                                main.postDelayed(this, 250)
                            }
                        }
                    }
                main.postDelayed(poll, 250)
            } catch (_: Throwable) {
                latch.countDown()
            }
        }
        latch.await(30, TimeUnit.SECONDS)
        main.post {
            web?.run {
                if (!gone) {
                    removeJavascriptInterface("scancore")
                    stopLoading()
                }
                destroy()
            }
            cookies.flush()
        }
        return passed || clearance(target).let { !it.isNullOrBlank() && it != previous }
    }

    private fun clearance(url: String): String? =
        CookieManager
            .getInstance()
            .getCookie(url)
            ?.split(';')
            ?.map { it.trim() }
            ?.firstOrNull { it.startsWith("cf_clearance=") }
            ?.substringAfter('=')

    private fun Headers.toMap(): Map<String, String> =
        names()
            .filter { it.lowercase() !in skipped }
            .associateWith { get(it).orEmpty() }

    private val skipped = setOf("cookie", "host", "content-length", "accept-encoding", "connection", "user-agent")
}

class WebViewCookieJar(
    file: File,
) : PersistentCookieJar(file) {
    private val manager by lazy { CookieManager.getInstance() }

    override fun add(list: List<Cookie>) {
        super.add(list)
        runCatching {
            for (cookie in list) manager.setCookie(cookie.url(), cookie.toString())
        }
    }

    override fun loadForRequest(url: HttpUrl): List<Cookie> {
        val own = super.loadForRequest(url)
        val web =
            runCatching {
                manager.getCookie(url.toString()).orEmpty().split(';').mapNotNull { Cookie.parse(url, it.trim()) }
            }.getOrDefault(emptyList())
        if (web.isEmpty()) return own
        val names = web.map { it.name }.toSet()
        return own.filter { it.name !in names } + web
    }

    private fun Cookie.url() = "${if (secure) "https" else "http"}://${domain.removePrefix(".")}$path"
}
