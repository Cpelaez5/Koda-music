package com.koda.player

import android.annotation.SuppressLint
import android.app.Activity
import android.graphics.Color
import android.os.Bundle
import android.util.TypedValue
import android.view.Gravity
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebStorage
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView

/**
 * Signing in to YouTube Music on Google's own page (see `ytm.rs`).
 *
 * The password is typed into accounts.google.com and never reaches Koda: once the page lands on
 * music.youtube.com signed in, only the session cookies are handed to Koda, which keeps them
 * sealed by the Android Keystore. Then every cookie and page store of this WebView is wiped:
 * a browser session that kept running would make Google rotate the cookies and invalidate
 * Koda's copy, and the next sign-in starts clean.
 *
 * The bar on top always shows the site on screen, like an address bar the page can't fake.
 */
class GoogleLoginActivity : Activity() {
    private var webView: WebView? = null
    private var delivered = false
    private var sentToMusic = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // No WebView (disabled, or updating right now): say so instead of closing in silence.
        runCatching { open() }.onFailure {
            finishWith("ERR:No se pudo abrir la página de Google: activa o actualiza «Android System WebView» en Play Store y vuelve a intentarlo")
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun open() {
        wipe()
        window.statusBarColor = Color.rgb(24, 24, 27)

        val dp = { v: Float -> TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v, resources.displayMetrics).toInt() }
        val address = TextView(this).apply {
            setTextColor(Color.rgb(212, 212, 216))
            textSize = 14f
            isSingleLine = true
            text = "accounts.google.com"
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        val close = Button(this).apply {
            text = "Cancelar"
            setTextColor(Color.WHITE)
            setBackgroundColor(Color.TRANSPARENT)
            setOnClickListener { finishWith("") }
        }
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundColor(Color.rgb(24, 24, 27))
            setPadding(dp(16f), dp(6f), dp(4f), dp(6f))
            addView(TextView(context).apply {
                text = "🔒"
                textSize = 14f
                setPadding(0, 0, dp(8f), 0)
            })
            addView(address)
            addView(close)
        }
        val web = WebView(this).apply {
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            settings.allowFileAccess = false
            settings.allowContentAccess = false
            settings.mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f)
            webViewClient = object : WebViewClient() {
                // Plain http could be tampered with on the way: only https pages.
                override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean =
                    request.url.scheme != "https"

                override fun onPageStarted(view: WebView, url: String?, favicon: android.graphics.Bitmap?) {
                    address.text = android.net.Uri.parse(url ?: "").host ?: ""
                }

                override fun onPageFinished(view: WebView, url: String?) {
                    address.text = android.net.Uri.parse(url ?: "").host ?: ""
                    val host = android.net.Uri.parse(url ?: "").host
                    // Google sometimes leaves a new session on another YouTube page: go on by itself.
                    if (host in STRAY_HOSTS && !sentToMusic) {
                        sentToMusic = true
                        view.loadUrl(MUSIC_ORIGIN)
                    }
                    if (host != "music.youtube.com") return
                    val cookie = CookieManager.getInstance().getCookie(MUSIC_ORIGIN).orEmpty()
                    val signedIn = cookie.split(';').map { it.trim().substringBefore('=') }
                        .any { it in AUTH_COOKIES }
                    if (signedIn) finishWith(cookie)
                }
            }
        }
        webView = web
        setContentView(LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.rgb(24, 24, 27))
            fitsSystemWindows = true
            addView(bar)
            addView(web)
        })
        web.loadUrl(LOGIN_URL)
    }

    @Deprecated("Back closes the sign-in like Cancel")
    override fun onBackPressed() {
        val web = webView
        if (web != null && web.canGoBack()) web.goBack() else finishWith("")
    }

    override fun onDestroy() {
        // Closed any other way (swiped away, killed): Koda still hears it was cancelled.
        finishWith("")
        webView?.destroy()
        webView = null
        super.onDestroy()
    }

    private fun finishWith(cookie: String) {
        if (delivered) return
        delivered = true
        KodaBridge.onGoogleSignIn(cookie)
        webView?.stopLoading()
        runCatching { wipe() }
        if (!isFinishing) finish()
    }

    private fun wipe() {
        CookieManager.getInstance().removeAllCookies(null)
        CookieManager.getInstance().flush()
        WebStorage.getInstance().deleteAllData()
    }

    companion object {
        private const val LOGIN_URL =
            "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F"
        private const val MUSIC_ORIGIN = "https://music.youtube.com"
        private val STRAY_HOSTS = setOf("www.youtube.com", "m.youtube.com", "myaccount.google.com")
        private val AUTH_COOKIES = setOf("SAPISID", "__Secure-3PAPISID", "__Secure-1PAPISID")
    }
}
