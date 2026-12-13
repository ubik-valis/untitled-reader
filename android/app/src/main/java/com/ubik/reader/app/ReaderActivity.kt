package com.ubik.reader.app

import android.annotation.SuppressLint
import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.os.Bundle
import android.os.SystemClock
import android.util.Log
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import org.json.JSONObject
import java.io.ByteArrayInputStream

/**
 * The reading screen: the system WebView shows one chapter at a time; every request for
 * https://book.local/… is answered by the core from inside the book, and nothing else loads.
 * The shared page script (reader-js) turns pages and reports back through [Bridge].
 */
class ReaderActivity : Activity() {
    private lateinit var book: Book
    private lateinit var web: WebView
    private lateinit var footer: TextView
    private lateinit var controls: LinearLayout
    private var bookId = ""
    private var spine = 0
    private var page = 0
    private var pages = 1
    private var progression = 0.0
    private var settings = ReadingSettings()
    private val openedAt = SystemClock.elapsedRealtime()
    private var firstPageLogged = false

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val path = intent.getStringExtra(EXTRA_PATH) ?: return finish()
        book = try {
            Book.open(path)
        } catch (e: Exception) {
            AlertDialog.Builder(this).setTitle(R.string.cannot_open).setMessage(e.localizedMessage)
                .setPositiveButton(android.R.string.ok) { _, _ -> finish() }.setCancelable(false).show()
            return
        }
        bookId = path.substringAfterLast('/')
        title = book.title
        val prefs = getSharedPreferences("reader", Context.MODE_PRIVATE)
        settings = ReadingSettings(
            prefs.getInt("fontSize", 19),
            ReadingSettings.Theme.entries.firstOrNull { it.key == prefs.getString("theme", "paper") } ?: ReadingSettings.Theme.PAPER,
        )
        book.apply(settings)

        val debuggable = applicationInfo.flags and android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE != 0
        // Test builds only: inspect the page with chrome://inspect and see its console in logcat.
        WebView.setWebContentsDebuggingEnabled(debuggable)
        web = WebView(this).apply {
            settings.javaScriptEnabled = true
            settings.allowFileAccess = false
            settings.allowContentAccess = false
            settings.domStorageEnabled = false
            settings.cacheMode = WebSettings.LOAD_NO_CACHE
            settings.setSupportZoom(false)
            settings.mediaPlaybackRequiresUserGesture = true
            isVerticalScrollBarEnabled = false
            isHorizontalScrollBarEnabled = false
            overScrollMode = View.OVER_SCROLL_NEVER
            addJavascriptInterface(Bridge(), "ReaderBridge")
            webViewClient = Client()
            if (debuggable) {
                webChromeClient = object : android.webkit.WebChromeClient() {
                    override fun onConsoleMessage(m: android.webkit.ConsoleMessage): Boolean {
                        Log.d(TAG, "console: ${m.message()} (${m.sourceId()}:${m.lineNumber()})")
                        return true
                    }
                }
            }
        }
        footer = TextView(this).apply {
            textSize = 11f
            setPadding(48, 8, 48, 16)
        }
        controls = buildControls()
        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            addView(web, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))
            addView(footer)
        }
        val root = FrameLayout(this).apply {
            fitsSystemWindows = true
            addView(column)
            addView(controls, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM))
        }
        setContentView(root)
        applyColors()

        val saved = prefs.getString("position.$bookId", null)?.split('|')
        val startSpine = saved?.getOrNull(0)?.toIntOrNull()?.coerceIn(0, book.spine.size - 1) ?: 0
        load(startSpine, "rp=${saved?.getOrNull(1)?.toDoubleOrNull() ?: 0.0}")
    }

    override fun onDestroy() {
        if (::web.isInitialized) web.destroy()
        if (::book.isInitialized) book.close()
        super.onDestroy()
    }

    private fun buildControls(): LinearLayout {
        fun button(label: String, description: Int, action: () -> Unit) = Button(this).apply {
            text = label
            contentDescription = getString(description)
            setOnClickListener { action() }
        }
        return LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER
            visibility = View.GONE
            setBackgroundColor(Color.argb(235, 240, 240, 240))
            addView(button("☰", R.string.contents) { showContents() })
            addView(button("A−", R.string.smaller) { change(settings.copy(fontSize = (settings.fontSize - 1).coerceAtLeast(12))) })
            addView(button("A+", R.string.larger) { change(settings.copy(fontSize = (settings.fontSize + 1).coerceAtMost(40))) })
            addView(button("◐", R.string.theme) {
                val all = ReadingSettings.Theme.entries
                change(settings.copy(theme = all[(settings.theme.ordinal + 1) % all.size]))
            })
        }
    }

    private fun change(new: ReadingSettings) {
        settings = new
        getSharedPreferences("reader", Context.MODE_PRIVATE).edit()
            .putInt("fontSize", new.fontSize).putString("theme", new.theme.key).apply()
        book.apply(new)
        applyColors()
        web.evaluateJavascript("reader.restyle()", null)
    }

    private fun applyColors() {
        window.decorView.setBackgroundColor(settings.theme.background)
        web.setBackgroundColor(settings.theme.background)
        footer.setBackgroundColor(settings.theme.background)
        footer.setTextColor(settings.theme.foreground)
    }

    private fun showContents() {
        val entries = book.toc
        AlertDialog.Builder(this).setTitle(R.string.contents)
            .setItems(entries.map { "  ".repeat(it.depth) + it.title }.toTypedArray()) { _, i ->
                controls.visibility = View.GONE
                go(entries[i].href)
            }.show()
    }

    private fun load(index: Int, fragment: String) {
        if (index !in book.spine.indices) return
        spine = index
        web.loadUrl("${Book.ORIGIN}/${Uri.encode(book.spine[index], "/")}#$fragment")
    }

    private fun go(href: String) {
        val index = book.spineIndex(href) ?: return
        load(index, href.substringAfter('#', "rp=0"))
    }

    private fun updateFooter() {
        val total = (book.totalProgression(spine, progression) * 100).toInt()
        footer.text = "Page ${page + 1} of $pages  ·  $total %"
    }

    /** Messages from the page script; see reader-js/reader.js. */
    private fun handle(json: String) {
        if (applicationInfo.flags and android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE != 0) Log.d(TAG, "message $json")
        val m = JSONObject(json)
        when (m.optString("type")) {
            "ready", "page" -> {
                page = m.optInt("page")
                pages = m.optInt("pages", 1).coerceAtLeast(1)
                progression = m.optDouble("progression", 0.0)
                getSharedPreferences("reader", Context.MODE_PRIVATE).edit()
                    .putString("position.$bookId", "$spine|$progression").apply()
                updateFooter()
                if (!firstPageLogged && m.optString("type") == "ready") {
                    firstPageLogged = true
                    Log.i(TAG, "first page after ${SystemClock.elapsedRealtime() - openedAt} ms")
                }
            }
            "boundary" -> if (m.optString("dir") == "next") {
                if (spine + 1 < book.spine.size) load(spine + 1, "rp=0")
            } else if (spine > 0) {
                load(spine - 1, "rp=end")
            }
            "menu" -> controls.visibility = if (controls.visibility == View.VISIBLE) View.GONE else View.VISIBLE
            "link" -> go(m.optString("href"))
            "external" -> {
                val uri = Uri.parse(m.optString("href"))
                if (uri.scheme in setOf("http", "https", "mailto")) {
                    AlertDialog.Builder(this).setTitle(R.string.open_link).setMessage(uri.toString())
                        .setPositiveButton(R.string.open) { _, _ -> startActivity(Intent(Intent.ACTION_VIEW, uri)) }
                        .setNegativeButton(R.string.cancel, null).show()
                }
            }
        }
    }

    inner class Bridge {
        @JavascriptInterface
        fun post(json: String) {
            runOnUiThread { runCatching { handle(json) } }
        }
    }

    private inner class Client : WebViewClient() {
        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse {
            val url = request.url
            if (url.scheme != "https" || url.host != "book.local") return notFound()
            val found = book.resource(url.path ?: "") ?: return notFound()
            val (mime, charset) = found.second.split(';').let { parts ->
                parts[0].trim() to parts.getOrNull(1)?.substringAfter("charset=", "")?.trim()?.ifEmpty { null }
            }
            return WebResourceResponse(mime, charset, 200, "OK", mapOf("Cache-Control" to "no-store"), ByteArrayInputStream(found.first))
        }

        /** Only the book's own pages: everything else stays out of the web view. */
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) =
            request.url.host != "book.local"

        private fun notFound() = WebResourceResponse("text/plain", "utf-8", 404, "Not Found", emptyMap(), ByteArrayInputStream(ByteArray(0)))
    }

    companion object {
        const val EXTRA_PATH = "path"
        private const val TAG = "Reader"
    }
}
