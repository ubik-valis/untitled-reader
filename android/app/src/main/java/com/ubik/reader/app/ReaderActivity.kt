package com.ubik.reader.app

import android.annotation.SuppressLint
import android.app.Activity
import android.app.AlertDialog
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.Typeface
import android.net.Uri
import android.provider.OpenableColumns
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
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
import com.ubik.reader.core.Core
import org.json.JSONObject
import java.io.ByteArrayInputStream
import java.io.File

/**
 * The reading screen: the system WebView shows one chapter at a time; every request for
 * https://book.local/… is answered by the core from inside the book, and nothing else loads.
 * The shared page script (reader-js) turns pages and reports back through [Bridge].
 */
class ReaderActivity : Activity(), Sync.Listener {
    private lateinit var book: Book
    private lateinit var web: WebView
    private lateinit var statusRow: LinearLayout
    private lateinit var chapterView: TextView
    private lateinit var statusView: TextView
    private lateinit var topBar: LinearLayout
    private lateinit var bottomBar: LinearLayout
    private lateinit var titleView: TextView
    private lateinit var column: LinearLayout
    private lateinit var themes: LinearLayout
    private lateinit var look: Look
    private val barButtons = mutableListOf<Button>()
    private val themeButtons = mutableListOf<Pair<ReadingSettings.Theme, Button>>()
    private var bookId = ""
    private var positionKey = ""
    private var spine = 0
    // Reached by the reader (link, contents, next chapter), not by opening: counts as reading.
    private var movedThere = false
    private var page = 0
    private var pages = 1
    private var progression = 0.0
    private var settings = ReadingSettings()
    private val openedAt = SystemClock.elapsedRealtime()
    private var firstPageLogged = false

    @SuppressLint("SetJavaScriptEnabled")
    override fun onCreate(savedInstanceState: Bundle?) {
        look = Look.current(this)
        useLookTheme(look)
        super.onCreate(savedInstanceState)
        val path = intent.getStringExtra(EXTRA_PATH) ?: return finish()
        book = try {
            Book.open(path)
        } catch (e: Exception) {
            AlertDialog.Builder(this).setTitle(R.string.cannot_open).setMessage(e.localizedMessage)
                .setPositiveButton(android.R.string.ok) { _, _ -> finish() }.setCancelable(false).showIn(look)
            return
        }
        bookId = path.substringAfterLast('/')
        title = book.title
        val prefs = getSharedPreferences("reader", Context.MODE_PRIVATE)
        // The look's page theme until someone picks one (STYLE.md, "Four looks").
        settings = ReadingSettings(
            prefs.getInt("fontSize", 19),
            ReadingSettings.Theme.entries.firstOrNull { it.key == prefs.getString("theme", null) } ?: look.page,
            prefs.getString("typography", null)?.takeIf { ReadingSettings.isTypography(it) } ?: "",
        )
        // The library lists the most recently read first.
        prefs.edit().putLong("opened.$bookId", System.currentTimeMillis()).apply()
        Core.paceSet(prefs.getString("pace", null) ?: "")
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
        // Status line: chapter on the left, "Page 4 of 54 · 27%" on the right (design/STYLE.md).
        chapterView = TextView(this).apply { textSize = 12f; maxLines = 1; ellipsize = android.text.TextUtils.TruncateAt.END }
        statusView = TextView(this).apply { textSize = 12f; maxLines = 1 }
        statusRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(dp(24), dp(4), dp(24), dp(8))
            addView(chapterView, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            addView(statusView)
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_YES
        }
        topBar = buildTopBar()
        bottomBar = buildBottomBar()
        column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            addView(web, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))
            addView(statusRow)
        }
        val root = FrameLayout(this).apply {
            addView(column)
            addView(topBar, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.TOP))
            addView(bottomBar, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM))
        }
        setContentView(root)
        // Edge to edge: the page colour runs behind the system bars, the text stays clear of them.
        edgeToEdge(Color.luminance(ThemeStyle.of(settings.theme).background) > 0.5f)
        root.onInsets { l, t, r, b ->
            column.setPadding(l, t, r, b)
            topBar.setPadding(l + dp(4), t + dp(4), r + dp(4), dp(4))
            bottomBar.setPadding(l + dp(4), dp(4), r + dp(4), b + dp(8))
        }
        arrangeBottomBar()
        applyColors()

        // The synced position is the newest from any device; otherwise this device's own.
        Sync.rememberIdentifier(bookId, book.identifier)
        positionKey = Sync.bookKey(book.identifier, bookId)
        Sync.addListener(this)
        Sync.get(positionKey) { synced ->
            if (isDestroyed) return@get
            val saved = prefs.getString("position.$bookId", null)?.split('|')
            val own = saved?.getOrNull(0)?.toIntOrNull()?.let { it to (saved?.getOrNull(1)?.toDoubleOrNull() ?: 0.0) }
            val (startSpine, startProgression) = Sync.parsePosition(synced) ?: own ?: (0 to 0.0)
            load(startSpine.coerceIn(0, book.spine.size - 1), "rp=$startProgression")
            movedThere = false
        }
    }

    // ---- Keep the screen on while reading: each page turn keeps it on for 10 more minutes ----
    private val awake = android.os.Handler(android.os.Looper.getMainLooper())
    private val sleepAgain = Runnable { window.clearFlags(android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) }

    private fun keepAwake() {
        window.addFlags(android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        awake.removeCallbacks(sleepAgain)
        awake.postDelayed(sleepAgain, 10 * 60 * 1000L)
    }

    override fun onPause() {
        super.onPause()
        awake.removeCallbacks(sleepAgain)
        sleepAgain.run()
        // Reading aloud is for while the book is on screen (no background service).
        if (tts?.isSpeaking == true || pendingSpeech != null) {
            pendingSpeech = null
            tts?.stop()
            if (::web.isInitialized) web.evaluateJavascript("reader.stopReading()", null)
        }
    }

    // ---- Read aloud: a system voice (TextToSpeech, on the device) speaks the sentences the page picks ----

    private var tts: TextToSpeech? = null
    private var ttsReady = false
    private var ttsLanguage: String? = null
    private var pendingSpeech: (() -> Unit)? = null

    private val spokenListener = object : UtteranceProgressListener() {
        override fun onStart(utteranceId: String?) {}
        override fun onDone(utteranceId: String?) {
            val id = utteranceId ?: return
            runOnUiThread { if (!isDestroyed) web.evaluateJavascript("reader.spoken(${JSONObject.quote(id)})", null) }
        }
        @Deprecated("Superseded by onError(String, Int)")
        override fun onError(utteranceId: String?) {
            runOnUiThread { stopReading(getString(R.string.voice_stopped)) }
        }
    }

    private fun stopReading(note: String) {
        if (!isDestroyed) web.evaluateJavascript("reader.stopReading(${JSONObject.quote(note)})", null)
    }

    private fun speak(text: String, id: String, lang: String, rate: Float) {
        val go = {
            tts?.let { t ->
                if (lang.isNotBlank() && lang != ttsLanguage) {
                    ttsLanguage = lang
                    // Without a voice for the book's language the engine keeps its own.
                    t.setLanguage(java.util.Locale.forLanguageTag(lang))
                }
                t.setSpeechRate(rate)
                t.speak(text, TextToSpeech.QUEUE_FLUSH, null, id)
            }
            Unit
        }
        if (ttsReady) {
            go()
            return
        }
        pendingSpeech = go
        if (tts != null) return
        tts = TextToSpeech(this) { status ->
            runOnUiThread {
                if (isDestroyed) return@runOnUiThread
                if (status == TextToSpeech.SUCCESS) {
                    ttsReady = true
                    tts?.setOnUtteranceProgressListener(spokenListener)
                    pendingSpeech?.invoke()
                } else {
                    tts = null
                    stopReading(getString(R.string.no_voice))
                }
                pendingSpeech = null
            }
        }
    }

    // ---- Dictionaries the person adds (Android has no system dictionary for apps) ----

    private val dictionaryFolder by lazy { File(filesDir, "dictionaries") }
    private val dictWorker = java.util.concurrent.Executors.newSingleThreadExecutor()
    private var dictionaryWord = ""

    /** Apps that take a word to look up (dictionary and translation apps). */
    private fun lookupApps(): Boolean =
        packageManager.queryIntentActivities(Intent(Intent.ACTION_PROCESS_TEXT).setType("text/plain"), 0).isNotEmpty()

    /** Looks [word] up in the added dictionaries and shows the answer in the page. */
    private fun lookUp(word: String, report: String?) {
        dictWorker.execute {
            val answer = Core.dictLookup(dictionaryFolder.path, word) ?: return@execute
            val elsewhere = lookupApps()
            runOnUiThread {
                if (isDestroyed) return@runOnUiThread
                // Both are JSON, so also JavaScript expressions.
                web.evaluateJavascript("reader.lookupResults($answer, ${report ?: "null"}, {elsewhere: $elsewhere})", null)
            }
        }
    }

    /** Hands [word] to an installed dictionary app, if there is one; the person picks which. */
    private fun lookUpElsewhere(word: String) {
        val send = Intent(Intent.ACTION_PROCESS_TEXT).setType("text/plain")
            .putExtra(Intent.EXTRA_PROCESS_TEXT, word).putExtra(Intent.EXTRA_PROCESS_TEXT_READONLY, true)
        runCatching { startActivity(Intent.createChooser(send, getString(R.string.look_up_with))) }
    }

    private fun addDictionary(word: String) {
        dictionaryWord = word
        @Suppress("DEPRECATION")
        startActivityForResult(
            Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
                .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true),
            ADD_DICTIONARY,
        )
    }

    /** Copies the picked files in (they keep their names, which say which part of a dictionary each is) and adds them. */
    private fun installDictionaries(uris: List<Uri>) {
        val word = dictionaryWord
        dictWorker.execute {
            val incoming = File(cacheDir, "dictionary-import-${System.nanoTime()}")
            incoming.mkdirs()
            val paths = uris.mapIndexedNotNull { i, uri ->
                runCatching {
                    val name = contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
                        if (it.moveToFirst()) it.getString(0) else null
                    } ?: "file$i"
                    val safe = name.replace(Regex("[^\\p{L}\\p{N} ._-]"), "_").ifBlank { "file$i" }
                    val target = File(incoming, safe)
                    contentResolver.openInputStream(uri)?.use { input -> target.outputStream().use { input.copyTo(it) } } ?: return@runCatching null
                    target.path
                }.getOrNull()
            }
            val report = Core.dictInstall(dictionaryFolder.path, paths.joinToString("\n"))
            incoming.deleteRecursively()
            runOnUiThread { if (!isDestroyed) lookUp(word, report) }
        }
    }

    /** The export waiting for the file picker's answer. */
    private var pendingExport: String? = null

    @Deprecated("Activity API")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        @Suppress("DEPRECATION")
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == ADD_DICTIONARY) {
            if (resultCode != RESULT_OK || data == null) return
            val uris = data.clipData?.let { c -> (0 until c.itemCount).map { c.getItemAt(it).uri } } ?: listOfNotNull(data.data)
            if (uris.isNotEmpty()) installDictionaries(uris)
            return
        }
        if (requestCode != SAVE_EXPORT) return
        val text = pendingExport ?: return
        pendingExport = null
        val uri = data?.data ?: return
        if (resultCode != RESULT_OK) return
        val written = runCatching {
            contentResolver.openOutputStream(uri, "wt")?.use { it.write(text.toByteArray(Charsets.UTF_8)) } != null
        }.getOrDefault(false)
        if (!written) AlertDialog.Builder(this).setMessage(R.string.save_failed).setPositiveButton(android.R.string.ok, null).showIn(look)
    }

    override fun onDestroy() {
        Sync.removeListener(this)
        dictWorker.shutdown()
        tts?.shutdown()
        tts = null
        if (::web.isInitialized) web.destroy()
        // After any annotation call still queued for the book.
        if (::book.isInitialized) Sync.closeLater(book)
        super.onDestroy()
        // Closing a book sends its position.
        if (isFinishing && positionKey.isNotEmpty()) Sync.syncSoon()
    }

    /** Another device chose a theme. */
    override fun themeChanged(theme: ReadingSettings.Theme) {
        if (theme != settings.theme) applySettings(settings.copy(theme = theme))
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        if (::bottomBar.isInitialized) arrangeBottomBar()
    }

    private fun barButton(label: String, description: String, action: () -> Unit) =
        Button(this, null, android.R.attr.borderlessButtonStyle).apply {
            text = label
            textSize = 18f
            isAllCaps = false
            minWidth = dp(48)
            minimumWidth = dp(48)
            minHeight = dp(48)
            minimumHeight = dp(48)
            contentDescription = description
            setOnClickListener { action() }
            barButtons += this
        }

    /** Library, the book's title, Bookmark, Notes, Contents. */
    private fun buildTopBar(): LinearLayout {
        titleView = TextView(this).apply {
            text = book.title
            textSize = 16f
            maxLines = 1
            ellipsize = android.text.TextUtils.TruncateAt.END
            gravity = Gravity.CENTER
            typeface = Typeface.create(Typeface.SERIF, 600, false)
        }
        return LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            visibility = View.GONE
            setPadding(dp(4), dp(4), dp(4), dp(4))
            addView(barButton("‹", getString(R.string.library)) { finish() })
            addView(titleView, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            addView(barButton(getString(R.string.search), getString(R.string.search_in_book)) {
                showControls(false)
                web.requestFocus()
                web.evaluateJavascript("reader.search()", null)
            }.apply { textSize = 15f })
            addView(barButton(getString(R.string.listen), getString(R.string.read_aloud)) {
                showControls(false)
                web.evaluateJavascript("reader.readAloud()", null)
            }.apply { textSize = 15f })
            addView(barButton(getString(R.string.bookmark), getString(R.string.bookmark_page)) {
                web.evaluateJavascript("reader.bookmark()", null)
            }.apply { textSize = 15f })
            addView(barButton(getString(R.string.notes), getString(R.string.notes_and_highlights)) {
                showControls(false)
                web.evaluateJavascript("reader.notebook()", null)
            }.apply { textSize = 15f })
            addView(barButton("☰", getString(R.string.contents)) { showContents() })
        }
    }

    /** Previous page, the four themes, text settings ("Aa"), next page. */
    private fun buildBottomBar(): LinearLayout {
        themes = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            contentDescription = getString(R.string.theme)
        }
        for (t in ReadingSettings.Theme.entries) {
            val b = Button(this, null, android.R.attr.borderlessButtonStyle).apply {
                text = ThemeStyle.of(t).label
                textSize = 14f
                isAllCaps = false
                minWidth = dp(64)
                minimumWidth = dp(64)
                minHeight = dp(48)
                minimumHeight = dp(48)
                setPadding(dp(8), 0, dp(8), 0)
                setOnClickListener { change(settings.copy(theme = t)) }
                announceAsChoice { settings.theme == t }
            }
            themeButtons += t to b
        }
        barButton("‹", getString(R.string.previous_page)) { web.evaluateJavascript("reader.prev()", null) }
        barButton("Aa", getString(R.string.text_settings)) {
            showControls(false)
            web.requestFocus()
            web.evaluateJavascript("reader.typography()", null)
        }
        barButton("›", getString(R.string.next_page)) { web.evaluateJavascript("reader.next()", null) }
        return LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            visibility = View.GONE
            setPadding(dp(4), dp(4), dp(4), dp(8))
        }
    }

    /**
     * One row on wide screens (‹ themes Aa ›); on phones the four themes get their own row
     * above the others, so every button keeps 48 dp and its whole word.
     */
    private fun arrangeBottomBar() {
        val (prev, text, next) = barButtons.takeLast(3)
        val all = listOf<View>(prev, text, next, themes) + themeButtons.map { it.second }
        all.forEach { (it.parent as? ViewGroup)?.removeView(it) }
        bottomBar.removeAllViews()
        val wideBar = resources.configuration.screenWidthDp >= 600
        val wrap = { LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT) }
        for ((_, b) in themeButtons) {
            themes.addView(b, if (wideBar) wrap() else LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        }
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER
        }
        row.addView(prev, wrap())
        if (wideBar) {
            row.addView(themes, wrap())
        } else {
            row.addView(View(this), LinearLayout.LayoutParams(0, 1, 1f))
            bottomBar.addView(themes, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        }
        row.addView(text, wrap())
        if (!wideBar) row.addView(View(this), LinearLayout.LayoutParams(0, 1, 1f))
        row.addView(next, wrap())
        bottomBar.addView(row, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
    }

    private fun showControls(show: Boolean) {
        val v = if (show) View.VISIBLE else View.GONE
        topBar.visibility = v
        bottomBar.visibility = v
        lightSystemBars(Color.luminance(if (show) opaque(look.surface) else ThemeStyle.of(settings.theme).background) > 0.5f)
    }

    private fun change(new: ReadingSettings) {
        if (new.theme != settings.theme) Sync.set(Sync.THEME_KEY, new.theme.key)
        getSharedPreferences("reader", Context.MODE_PRIVATE).edit()
            .putInt("fontSize", new.fontSize).putString("theme", new.theme.key).putString("typography", new.typography).apply()
        applySettings(new)
    }

    private fun applySettings(new: ReadingSettings) {
        settings = new
        book.apply(new)
        applyColors()
        web.evaluateJavascript("reader.restyle()", null)
    }

    /** The page in the theme's colours, the bars in the look's (both from the core, design/STYLE.md). */
    private fun applyColors() {
        val style = ThemeStyle.of(settings.theme)
        window.decorView.setBackgroundColor(style.background)
        web.setBackgroundColor(style.background)
        statusRow.setBackgroundColor(style.background)
        chapterView.setTextColor(style.secondary)
        statusView.setTextColor(style.secondary)
        // Glass: the see-through surface over the page (Android has no blur behind views).
        topBar.setBackgroundColor(look.surface)
        bottomBar.setBackgroundColor(look.surface)
        titleView.setTextColor(look.text)
        barButtons.forEach { it.setTextColor(look.accent) }
        for ((t, b) in themeButtons) {
            val selected = t == settings.theme
            b.isSelected = selected
            b.setTextColor(if (selected) look.onAccent else look.accent)
            // Filled and bold when chosen, so the choice never rests on colour alone.
            b.typeface = Typeface.create(Typeface.DEFAULT, if (selected) 600 else 400, false)
            b.background = pressable(if (selected) rounded(look.accent, dpf(9)) else null, look, dpf(9))
        }
        lightSystemBars(Color.luminance(if (topBar.visibility == View.VISIBLE) opaque(look.surface) else style.background) > 0.5f)
    }

    private fun showContents() {
        val entries = book.toc
        AlertDialog.Builder(this).setTitle(R.string.contents)
            .setItems(entries.map { "  ".repeat(it.depth) + it.title }.toTypedArray()) { _, i ->
                showControls(false)
                go(entries[i].href)
            }.showIn(look)
    }

    private fun load(index: Int, fragment: String) {
        if (index !in book.spine.indices) return
        spine = index
        movedThere = true
        web.loadUrl("${Book.ORIGIN}/${Uri.encode(book.spine[index], "/")}#$fragment")
    }

    private fun go(href: String) {
        val index = book.spineIndex(href) ?: return
        load(index, href.substringAfter('#', "rp=0"))
    }

    private fun updateFooter() {
        // Asking for the status line also teaches the reading speed (core pace.rs): keep it.
        val (chapter, status) = book.status(spine, page, pages, progression)
        getSharedPreferences("reader", Context.MODE_PRIVATE).edit()
            .putString("chapter.$bookId", chapter).putString("pace", Core.paceGet() ?: "").apply()
        chapterView.text = chapter
        statusView.text = status
        statusRow.contentDescription = "$chapter, $status"
    }

    /**
     * Highlights, notes and bookmarks: the message goes to the core unchanged, the answer (JSON,
     * which is valid JavaScript) back to the page (docs/ANNOTATIONS.md).
     */
    private fun annotations(message: String) {
        if (positionKey.isEmpty()) return
        Sync.annotations(book, positionKey, spine, message) { answer ->
            if (answer != null && !isDestroyed) web.evaluateJavascript("reader.annotations($answer)", null)
        }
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
                    .putString("position.$bookId", "$spine|$progression")
                    // For the library: progress, chapter, and whether the last page was reached.
                    .putFloat("progress.$bookId", book.totalProgression(spine, progression).toFloat().coerceIn(0f, 1f))
                    .putBoolean("finished.$bookId", spine == book.spine.size - 1 && page >= pages - 1)
                    .apply()
                // Only a real page change goes to the other devices, not opening the book.
                if (m.optString("type") == "page" || movedThere) Sync.set(positionKey, Sync.positionValue(spine, progression))
                if (m.optString("type") == "page") keepAwake()
                updateFooter()
                if (m.optString("type") == "ready") annotations("""{"op":"list"}""")
                if (!firstPageLogged && m.optString("type") == "ready") {
                    firstPageLogged = true
                    Log.i(TAG, "first page after ${SystemClock.elapsedRealtime() - openedAt} ms")
                }
            }
            "boundary" -> if (m.optBoolean("swapped")) {
                // The page turned into the neighbouring chapter itself; "ready" follows.
                val s = spine + if (m.optString("dir") == "next") 1 else -1
                if (s in book.spine.indices) { spine = s; movedThere = true }
            } else if (m.optString("dir") == "next") {
                if (spine + 1 < book.spine.size) load(spine + 1, "rp=0")
            } else if (spine > 0) {
                load(spine - 1, "rp=end")
            }
            "menu" -> showControls(topBar.visibility != View.VISIBLE)
            "link" -> go(m.optString("href"))
            "annotations" -> annotations(json)
            "settings" -> m.optString("value").takeIf { ReadingSettings.isTypography(it) && it != settings.typography }?.let { change(settings.copy(typography = it)) }
            "search" -> m.optString("query").takeIf { it.isNotEmpty() && it.length <= 200 }?.let { q ->
                Sync.search(book, q) { answer ->
                    if (answer != null && !isDestroyed) web.evaluateJavascript("reader.searchResults($answer)", null)
                }
            }
            "speak" -> {
                val text = m.optString("text")
                val id = m.optString("value")
                if (text.isNotBlank() && text.length <= 5000 && id.isNotEmpty()) {
                    keepAwake()
                    speak(text, id, m.optString("lang"), m.optDouble("rate", 1.0).toFloat().coerceIn(0.5f, 3f))
                }
            }
            "speakStop" -> {
                pendingSpeech = null
                tts?.stop()
            }
            "lookup" -> m.optString("text").takeIf { it.isNotBlank() && it.length <= 200 }?.let { lookUp(it, null) }
            "lookupElsewhere" -> m.optString("text").takeIf { it.isNotBlank() && it.length <= 200 }?.let { lookUpElsewhere(it) }
            "addDictionary" -> addDictionary(m.optString("text"))
            "removeDictionary" -> m.optString("value").takeIf { it.isNotEmpty() }?.let { id ->
                val word = m.optString("text")
                dictWorker.execute {
                    Core.dictRemove(dictionaryFolder.path, id)
                    runOnUiThread { lookUp(word, null) }
                }
            }
            "goto" -> if (m.has("spine")) load(m.optInt("spine"), "rp=${m.optDouble("progression", 0.0).takeIf { it.isFinite() } ?: 0.0}")
            // Notes and highlights as Markdown, CSV or JSON: the person picks where (system file picker).
            "save" -> {
                val name = m.optString("name")
                if (name.isNotEmpty() && m.has("text")) {
                    pendingExport = m.optString("text")
                    @Suppress("DEPRECATION")
                    startActivityForResult(
                        Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
                            .setType(m.optString("mime").ifEmpty { "text/plain" }).putExtra(Intent.EXTRA_TITLE, name),
                        SAVE_EXPORT,
                    )
                }
            }
            "copy" -> {
                val clipboard = getSystemService(ClipboardManager::class.java)
                clipboard?.setPrimaryClip(ClipData.newPlainText("Notes", m.optString("text")))
            }
            // "panel" needs nothing: this screen has no keyboard shortcuts of its own for page turns.
            "external" -> {
                val uri = Uri.parse(m.optString("href"))
                if (uri.scheme in setOf("http", "https", "mailto")) {
                    AlertDialog.Builder(this).setTitle(R.string.open_link).setMessage(uri.toString())
                        .setPositiveButton(R.string.open) { _, _ -> startActivity(Intent(Intent.ACTION_VIEW, uri)) }
                        .setNegativeButton(R.string.cancel, null).showIn(look)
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
        private const val SAVE_EXPORT = 41
        private const val ADD_DICTIONARY = 42
    }
}
