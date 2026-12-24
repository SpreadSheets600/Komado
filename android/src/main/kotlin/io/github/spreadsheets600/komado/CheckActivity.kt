package io.github.spreadsheets600.komado

import android.annotation.SuppressLint
import android.app.Activity
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.webkit.CookieManager
import android.webkit.WebView
import android.webkit.WebViewClient

class CheckActivity : Activity() {
    private val main = Handler(Looper.getMainLooper())
    private lateinit var web: WebView
    private var before: String? = null

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val url = intent.getStringExtra("url") ?: return finish()
        before = clearance(url)
        web = WebView(this)
        web.settings.javaScriptEnabled = true
        web.settings.domStorageEnabled = true
        web.settings.userAgentString =
            intent.getStringExtra("agent") ?: web.settings.userAgentString.replace("; wv", "")
        val until = intent.getStringExtra("until")
        web.webViewClient = object : WebViewClient() {
            override fun onPageFinished(view: WebView, now: String) {
                if (until != null && now.startsWith("$until?")) finish()
            }
        }
        web.setOnApplyWindowInsetsListener { view, insets ->
            view.setPadding(0, insets.systemWindowInsetTop, 0, insets.systemWindowInsetBottom)
            insets
        }
        setContentView(web)
        web.loadUrl(url)
        if (until == null) look(url)
    }

    @Suppress("OVERRIDE_DEPRECATION", "DEPRECATION")
    override fun onBackPressed() {
        if (web.canGoBack()) web.goBack() else super.onBackPressed()
    }

    private fun look(url: String) {
        main.postDelayed({
            val now = clearance(url)
            if (now != null && now != before) finish() else look(url)
        }, 700)
    }

    private fun clearance(url: String) =
        CookieManager.getInstance().getCookie(url)?.split("; ")?.firstOrNull { it.startsWith("cf_clearance=") }

    override fun onDestroy() {
        main.removeCallbacksAndMessages(null)
        CookieManager.getInstance().flush()
        if (::web.isInitialized) web.destroy()
        super.onDestroy()
    }
}
