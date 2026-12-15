package com.ubik.reader.app

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.content.res.ColorStateList
import android.graphics.Typeface
import android.graphics.drawable.ColorDrawable
import android.net.Uri
import android.os.Bundle
import android.provider.OpenableColumns
import android.text.Editable
import android.text.InputType
import android.text.TextUtils
import android.text.TextWatcher
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.PopupMenu
import android.widget.ProgressBar
import android.widget.ScrollView
import android.widget.TextView
import com.ubik.reader.core.Core
import java.io.File

/**
 * The books on this device: EPUB files copied into the app's own folder. A file comes in
 * through the system picker, which grants access to that one file; the app asks for no
 * storage permission.
 *
 * "Paper & Shelf" (design/STYLE.md, "Library"): on phones one column (title, the shelves as a
 * segmented choice, search and Add books, the Continue reading card, the cover grid); from
 * 840 dp wide the shelves and the sync status move into a sidebar.
 */
class LibraryActivity : Activity(), Sync.Listener {
    private enum class Shelf { ALL, READING, FINISHED }

    /** One book with what the library shows about it. */
    private class Entry(
        val file: File,
        val title: String,
        val authors: String,
        val cover: String?,
        val opened: Long,
        val progress: Float,
        val chapter: String,
        val finished: Boolean,
        val series: String = "",
        val seriesIndex: Double? = null,
        /** The first author, family name first ("pratchett terry"), for sorting. */
        val authorSort: String = "",
    ) {
        val key = "${file.name}|${file.length()}|${file.lastModified()}"
        val reading get() = opened > 0 && !finished
    }

    /** [cover]: where the small cover picture is kept (made once from the book), or null when it has none. */
    private data class Info(
        val title: String,
        val authors: String,
        val cover: String?,
        val series: String = "",
        val seriesIndex: Double? = null,
        val authorSort: String = "",
    )

    /** "These may be one series": spellings, and the name to show them all as. */
    private class Suggestion(val key: String, val names: List<String>, val into: String)

    /** Book file name → "Discworld · 3"; the order for Series; the open suggestion. */
    private var seriesLabels: Map<String, String> = emptyMap()
    private var seriesOrder: Map<String, Int> = emptyMap()
    private var suggestion: Suggestion? = null

    private lateinit var look: Look
    private var wide = false
    private lateinit var main: LinearLayout
    private lateinit var search: EditText
    private lateinit var emptyBox: LinearLayout
    private lateinit var emptyText: TextView
    private lateinit var emptyButtons: LinearLayout
    private lateinit var continueSection: LinearLayout
    private lateinit var gridSection: LinearLayout
    private lateinit var grid: LinearLayout
    private var syncStatus: TextView? = null
    private var syncDetail: TextView? = null
    private var glass: GlassBackground? = null
    private val shelfButtons = mutableListOf<Pair<Shelf, TextView>>()
    private var shelf = Shelf.ALL
    private var entries: List<Entry> = emptyList()
    private var columns = 0
    private var askedLibraryChanged = false

    private val folder by lazy { File(filesDir, "Books").apply { mkdirs() } }

    override fun onCreate(savedInstanceState: Bundle?) {
        look = Look.current(this)
        useLookTheme(look)
        super.onCreate(savedInstanceState)
        title = getString(R.string.library)
        savedInstanceState?.getString("shelf")?.let { s -> Shelf.entries.firstOrNull { it.name == s }?.let { shelf = it } }
        wide = resources.configuration.screenWidthDp >= 840

        val root = FrameLayout(this)
        root.background = if (look.glass) GlassBackground(look.background, look.accent).also { glass = it } else ColorDrawable(look.background)
        main = buildMain()
        val scroll = ScrollView(this).apply {
            isFillViewport = true
            clipToPadding = false
            background = ColorDrawable(look.surface)
            addView(main, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        }
        if (wide) {
            val sidebar = buildSidebar()
            val row = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                addView(sidebar, LinearLayout.LayoutParams(dp(260), ViewGroup.LayoutParams.MATCH_PARENT))
                addView(scroll, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.MATCH_PARENT, 1f))
            }
            root.addView(row)
            root.onInsets(ime = true) { l, t, r, b ->
                sidebar.setPadding(l + dp(12), t + dp(20), dp(12), b + dp(16))
                scroll.setPadding(0, t, r, b)
            }
        } else {
            root.addView(scroll)
            root.onInsets(ime = true) { l, t, r, b -> scroll.setPadding(l, t, r, b) }
        }
        setContentView(root)
        edgeToEdge(!look.dark)

        main.addOnLayoutChangeListener { _, left, _, right, _, oldLeft, _, oldRight, _ ->
            if (right - left != oldRight - oldLeft) main.post { layoutGrid() }
        }
        reload()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString("shelf", shelf.name)
    }

    override fun onStart() {
        super.onStart()
        Sync.addListener(this)
        showSync(Sync.status)
    }

    override fun onRestart() {
        super.onRestart()
        // Back from a book: its place in the order and its progress changed.
        reload()
    }

    override fun onStop() {
        Sync.removeListener(this)
        super.onStop()
    }

    /** A sync in the background found another library on the server: ask once. */
    override fun statusChanged(status: Sync.Status) {
        showSync(status)
        if (!status.libraryChanged) {
            askedLibraryChanged = false
        } else if (!status.running && !askedLibraryChanged) {
            askedLibraryChanged = true
            SyncSettingsActivity.askLibraryChanged(this)
        }
    }

    // ---- Building blocks ----

    private fun label(size: Float, color: Int, serif: Boolean = false, weight: Int = 400) = TextView(this).apply {
        textSize = size
        setTextColor(color)
        typeface = Typeface.create(if (serif) Typeface.SERIF else Typeface.DEFAULT, weight, false)
    }

    /** A filled (accent) or outlined button, at least 48 dp. */
    private fun button(text: String, filled: Boolean, action: () -> Unit) = Button(this).apply {
        this.text = text
        textSize = 15f
        isAllCaps = false
        stateListAnimator = null
        minHeight = dp(48)
        minimumHeight = dp(48)
        minWidth = dp(48)
        minimumWidth = dp(48)
        setPadding(dp(18), 0, dp(18), 0)
        val r = dpf(9)
        setTextColor(if (filled) look.onAccent else look.accent)
        background = pressable(if (filled) rounded(look.accent, r) else rounded(0, r, look.separator, dp(1)), look, r)
        setOnClickListener { action() }
    }

    /** A button showing a symbol; [description] is what screen readers say. */
    private fun iconButton(symbol: String, description: String, action: (View) -> Unit) = Button(this).apply {
        text = symbol
        textSize = 20f
        isAllCaps = false
        stateListAnimator = null
        minHeight = dp(48)
        minimumHeight = dp(48)
        minWidth = dp(48)
        minimumWidth = dp(48)
        setPadding(dp(8), 0, dp(8), 0)
        setTextColor(look.accent)
        background = pressable(null, look, dpf(24))
        contentDescription = description
        setOnClickListener { action(it) }
    }

    private fun lp(w: Int = ViewGroup.LayoutParams.MATCH_PARENT, h: Int = ViewGroup.LayoutParams.WRAP_CONTENT, top: Int = 0) =
        LinearLayout.LayoutParams(w, h).apply { topMargin = top }

    private fun wrap(start: Int = 0) =
        LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { marginStart = start }

    // ---- Layout ----

    private fun buildMain(): LinearLayout {
        val side = if (wide) dp(32) else dp(20)
        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(side, dp(if (wide) 28 else 12), side, dp(28))
        }

        // Title row: "Library" in serif; on phones Sync sits here too; More has the rest.
        val heading = label(if (wide) 30f else 28f, look.text, serif = true, weight = 600).apply {
            text = getString(R.string.library)
            isAccessibilityHeading = true
            maxLines = 1
        }
        val titleRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            addView(heading, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        }
        if (!wide) titleRow.addView(button(getString(R.string.sync), false) { openSync() })
        titleRow.addView(iconButton("⋮", getString(R.string.more)) { showMore(it) }, wrap(dp(4)))
        column.addView(titleRow)

        if (!wide) column.addView(buildSegments(), lp(top = dp(12)))

        // Search and Add books.
        search = EditText(this).apply {
            hint = getString(R.string.search)
            textSize = 15f
            isSingleLine = true
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            imeOptions = EditorInfo.IME_ACTION_SEARCH
            setTextColor(look.text)
            setHintTextColor(look.secondary)
            minHeight = dp(48)
            setPadding(dp(14), 0, dp(14), 0)
            background = rounded(look.surfaceRaised, dpf(9), look.separator, dp(1))
        }
        search.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
            override fun afterTextChanged(s: Editable?) = show()
        })
        search.setOnEditorActionListener { v, _, _ ->
            getSystemService(InputMethodManager::class.java)?.hideSoftInputFromWindow(v.windowToken, 0)
            true
        }
        val actions = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            addView(search, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        }
        actions.addView(button(getString(R.string.add_books), true) { pickBooks() }, wrap(dp(12)))
        column.addView(actions, lp(top = dp(if (wide) 20 else 16)))

        // When there is nothing to show; with no books at all, both ways to add one.
        emptyText = label(16f, look.secondary).apply { accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE }
        emptyButtons = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        emptyButtons.addView(button(getString(R.string.add_books), true) { pickBooks() })
        emptyButtons.addView(button(getString(R.string.add_sample), false) { addSample() }, wrap(dp(12)))
        emptyBox = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(0, dp(32), 0, dp(16))
            addView(emptyText)
        }
        emptyBox.addView(emptyButtons, lp(top = dp(16)))
        column.addView(emptyBox)

        continueSection = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        column.addView(continueSection, lp(top = dp(20)))

        grid = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        gridSection = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        gridSection.addView(sectionHeading(R.string.books))
        gridSection.addView(grid, lp(top = dp(12)))
        column.addView(gridSection, lp(top = dp(22)))
        return column
    }

    private fun sectionHeading(id: Int) = label(15f, look.secondary, weight = 600).apply {
        text = getString(id)
        isAccessibilityHeading = true
    }

    /** Phones: Library · Reading · Finished, as one segmented choice. */
    private fun buildSegments(): View {
        val radius = dpf(9)
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(dp(3), dp(3), dp(3), dp(3))
            background = rounded(look.surfaceRaised, radius + dp(3), look.separator, dp(1))
            contentDescription = getString(R.string.shelves)
        }
        for ((s, id) in listOf(Shelf.ALL to R.string.shelf_all, Shelf.READING to R.string.shelf_reading, Shelf.FINISHED to R.string.shelf_finished)) {
            val b = label(14f, look.text).apply {
                text = getString(id)
                gravity = Gravity.CENTER
                minHeight = dp(44)
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
                isClickable = true
                isFocusable = true
                setOnClickListener { chooseShelf(s) }
                announceAsChoice { shelf == s }
            }
            shelfButtons += s to b
            box.addView(b, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        }
        showShelfChoice()
        return box
    }

    /** Wide screens: the shelves, then Appearance and the sync status at the bottom. */
    private fun buildSidebar(): LinearLayout {
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = ColorDrawable(look.surfaceRaised)
        }
        bar.addView(label(13f, look.secondary, weight = 600).apply {
            text = getString(R.string.shelves)
            isAccessibilityHeading = true
            setPadding(dp(12), 0, dp(12), dp(12))
        })
        for ((s, id) in listOf(Shelf.ALL to R.string.shelf_all, Shelf.READING to R.string.shelf_reading_now, Shelf.FINISHED to R.string.shelf_finished)) {
            val item = label(15f, look.text).apply {
                text = getString(id)
                gravity = Gravity.CENTER_VERTICAL
                minHeight = dp(48)
                setPadding(dp(12), 0, dp(12), 0)
                isClickable = true
                isFocusable = true
                setOnClickListener { chooseShelf(s) }
                announceAsChoice { shelf == s }
            }
            shelfButtons += s to item
            bar.addView(item, lp(top = dp(2)))
        }
        bar.addView(View(this), LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))
        bar.addView(label(15f, look.accent).apply {
            text = getString(R.string.appearance)
            gravity = Gravity.CENTER_VERTICAL
            minHeight = dp(48)
            setPadding(dp(12), 0, dp(12), 0)
            background = pressable(null, look, dpf(8))
            isClickable = true
            isFocusable = true
            setOnClickListener { chooseAppearance() }
        })
        // Sync status: tick + "Synced" + "Last synced 14:02 · 2 devices"; a tap opens the settings.
        val status = label(15f, look.text, weight = 600).also { syncStatus = it }
        val detail = label(12f, look.secondary).also { syncDetail = it }
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            minimumHeight = dp(48)
            setPadding(dp(12), dp(8), dp(12), dp(8))
            background = pressable(null, look, dpf(8))
            isClickable = true
            isFocusable = true
            setOnClickListener { openSync() }
            addView(status)
            addView(detail)
        }
        bar.addView(box, lp(top = dp(4)))
        showShelfChoice()
        return bar
    }

    private fun showShelfChoice() {
        val radius = if (!wide) dpf(9) else if (look.glass) dpf(24) else dpf(8)
        for ((s, v) in shelfButtons) {
            val on = s == shelf
            v.isSelected = on
            // Bold as well as the colour, so the choice never rests on colour alone.
            v.typeface = Typeface.create(Typeface.DEFAULT, if (on) 600 else 400, false)
            v.background = pressable(if (on) rounded(look.selected, radius) else null, look, radius)
        }
    }

    private fun showSync(status: Sync.Status) {
        val line = syncStatus ?: return
        val ok = status.mode == Sync.Mode.WEBDAV && !status.running && status.message == null && status.lastSynced > 0
        if (ok) {
            line.text = "✓ " + getString(R.string.synced)
            line.setTextColor(look.positive)
        } else {
            line.text = getString(R.string.sync)
            line.setTextColor(look.text)
        }
        val detail = SyncSettingsActivity.describe(this, status)
        syncDetail?.text = detail
        (line.parent as? View)?.contentDescription = "${if (ok) getString(R.string.synced) else getString(R.string.sync)}, $detail"
    }

    // ---- Actions ----

    private fun chooseShelf(s: Shelf) {
        shelf = s
        showShelfChoice()
        show()
    }

    /** Recently read (the default), title or author; kept in the preferences. */
    private fun chooseOrder() {
        val keys = arrayOf("recent", "title", "author", "series")
        val prefs = getSharedPreferences("reader", Context.MODE_PRIVATE)
        val now = keys.indexOf(prefs.getString("librarySort", "recent")).coerceAtLeast(0)
        val names = arrayOf(getString(R.string.sort_recent), getString(R.string.sort_title), getString(R.string.sort_author), getString(R.string.sort_series))
        AlertDialog.Builder(this).setTitle(R.string.sort_by)
            .setSingleChoiceItems(names, now) { d, which ->
                prefs.edit().putString("librarySort", keys[which]).apply()
                d.dismiss()
                show()
            }
            .setNegativeButton(android.R.string.cancel, null).showIn(look)
    }

    /**
     * Removes the app's copy of a book from this device. Highlights, notes and the reading
     * position are kept (they belong to the book, not the file).
     */
    private fun askRemove(e: Entry) {
        AlertDialog.Builder(this).setTitle(getString(R.string.remove_question, e.title)).setMessage(R.string.remove_details)
            .setPositiveButton(R.string.remove) { _, _ ->
                if (!e.file.delete() && e.file.exists()) {
                    AlertDialog.Builder(this).setMessage(R.string.remove_failed).setPositiveButton(android.R.string.ok, null).showIn(look)
                }
                reload()
            }
            .setNegativeButton(android.R.string.cancel, null).showIn(look)
    }

    private fun showMore(anchor: View) {
        val popup = PopupMenu(this, anchor)
        popup.menu.add(0, 1, 0, R.string.add_books)
        popup.menu.add(0, 2, 1, R.string.add_sample)
        popup.menu.add(0, 3, 2, R.string.appearance)
        popup.menu.add(0, 4, 3, R.string.sync)
        popup.menu.add(0, 5, 4, R.string.sort_by)
        popup.setOnMenuItemClickListener {
            when (it.itemId) {
                1 -> pickBooks()
                2 -> addSample()
                3 -> chooseAppearance()
                4 -> openSync()
                5 -> chooseOrder()
            }
            true
        }
        popup.show()
    }

    private fun chooseAppearance() = showAppearance(look) { recreate() }

    private fun openSync() = startActivity(Intent(this, SyncSettingsActivity::class.java))

    private fun open(e: Entry) =
        startActivity(Intent(this, ReaderActivity::class.java).putExtra(ReaderActivity.EXTRA_PATH, e.file.path))

    @Suppress("DEPRECATION")
    private fun pickBooks() = startActivityForResult(
        Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
            .setType("application/epub+zip")
            .putExtra(Intent.EXTRA_MIME_TYPES, arrayOf("application/epub+zip", "application/octet-stream"))
            .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true),
        PICK,
    )

    @Deprecated("Plain Activity API; fine without AndroidX")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != PICK || resultCode != RESULT_OK || data == null) return
        val uris = data.clipData?.let { c -> (0 until c.itemCount).map { c.getItemAt(it).uri } } ?: listOfNotNull(data.data)
        uris.forEach(::copyIn)
        reload()
    }

    private fun addSample() {
        copyStream("long-sample.epub") { assets.open("long-sample.epub") }
        reload()
    }

    private fun copyIn(uri: Uri) {
        val name = contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        } ?: "book.epub"
        copyStream(name) { contentResolver.openInputStream(uri) ?: error("Can't read the file") }
    }

    /** Copies next to the destination first, so a cut-off copy never looks like a book. */
    private fun copyStream(name: String, open: () -> java.io.InputStream) {
        val safe = name.replace(Regex("[^\\p{L}\\p{N} ._-]"), "_").let { if (it.endsWith(".epub", true)) it else "$it.epub" }
        val temp = File(folder, ".incoming-${System.nanoTime()}")
        try {
            open().use { input -> temp.outputStream().use { input.copyTo(it) } }
            if (!temp.renameTo(File(folder, safe))) error("Can't save the file")
        } catch (e: Exception) {
            temp.delete()
            AlertDialog.Builder(this).setTitle(R.string.cannot_open).setMessage(e.localizedMessage)
                .setPositiveButton(android.R.string.ok, null).showIn(look)
        }
    }

    // ---- Books ----

    /**
     * Title, authors and cover of each book. The core keeps them between launches (shelf.rs), by
     * path, size and date, so a big library shows without opening every book again.
     */
    private fun infoOf(f: File): Info = infos.getOrPut("${f.name}|${f.length()}|${f.lastModified()}") {
        val own = runCatching {
            val j = org.json.JSONObject(Core.shelfInfo(java.io.File(cacheDir, "shelf").path, f.path) ?: "{}")
            val authors = j.optJSONArray("authors")?.let { a -> (0 until a.length()).map { a.optString(it) } } ?: emptyList()
            Info(
                j.optString("title").trim(), authors.joinToString(", "), j.optString("thumb").takeIf { j.optBoolean("cover") && it.isNotEmpty() },
                j.optString("series").trim(), if (j.isNull("seriesIndex")) null else j.optDouble("seriesIndex").takeIf { it.isFinite() },
                j.optString("authorSort"),
            )
        }.getOrDefault(Info("", "", null))
        if (own.title.isEmpty()) own.copy(title = f.nameWithoutExtension) else own
    }

    /** Sorted by most recently read, then by title (STYLE.md, "Library details"). */
    private fun reload() {
        val p = getSharedPreferences("reader", Context.MODE_PRIVATE)
        val found = folder.listFiles { f -> f.name.endsWith(".epub", true) }?.map { f ->
            val info = infoOf(f)
            Entry(
                f, info.title, info.authors, info.cover,
                p.getLong("opened.${f.name}", 0),
                p.getFloat("progress.${f.name}", 0f),
                p.getString("chapter.${f.name}", "") ?: "",
                p.getBoolean("finished.${f.name}", false),
                info.series, info.seriesIndex, info.authorSort,
            )
        } ?: emptyList()
        val collator = java.text.Collator.getInstance()
        entries = found.sortedWith(compareByDescending<Entry> { it.opened }.then(compareBy<Entry, String>(collator) { it.title }))
        planSeries()
        show()
    }

    /** Series order, "Discworld · 3" lines and the open suggestion, with the person's earlier answers. */
    private fun planSeries() {
        val books = org.json.JSONArray()
        for (e in entries) {
            books.put(org.json.JSONObject().put("id", e.file.name).put("title", e.title).put("series", e.series).apply {
                e.seriesIndex?.let { put("index", it) }
            })
        }
        val choices = getSharedPreferences("reader", Context.MODE_PRIVATE).getString("seriesChoices", "{}") ?: "{}"
        val plan = runCatching { org.json.JSONObject(Core.seriesPlan(books.toString(), choices) ?: "{}") }.getOrNull()
        val order = plan?.optJSONArray("order")
        seriesOrder = if (order == null) emptyMap() else (0 until order.length()).associate { order.optString(it) to it }
        val labels = plan?.optJSONObject("labels")
        seriesLabels = labels?.keys()?.asSequence()?.associateWith { labels.optString(it) } ?: emptyMap()
        suggestion = plan?.optJSONObject("suggestion")?.let { s ->
            val names = s.optJSONArray("names") ?: return@let null
            Suggestion(s.optString("key"), (0 until names.length()).map { names.optString(it) }, s.optString("into"))
        }
    }

    /** The answer to a suggestion: show every spelling as one name, or stop asking. Books don't change. */
    private fun answer(s: Suggestion, combine: Boolean) {
        val prefs = getSharedPreferences("reader", Context.MODE_PRIVATE)
        val choices = runCatching { org.json.JSONObject(prefs.getString("seriesChoices", "{}") ?: "{}") }.getOrDefault(org.json.JSONObject())
        if (combine) {
            val map = choices.optJSONObject("combine") ?: org.json.JSONObject()
            for (n in s.names) if (n != s.into) map.put(n, s.into)
            choices.put("combine", map)
        } else {
            val apart = choices.optJSONArray("apart") ?: org.json.JSONArray()
            if ((0 until apart.length()).none { apart.optString(it) == s.key }) apart.put(s.key)
            choices.put("apart", apart)
        }
        prefs.edit().putString("seriesChoices", choices.toString()).apply()
        planSeries()
        show()
    }

    private fun meta(e: Entry): String = when {
        e.finished -> getString(R.string.book_finished)
        e.opened == 0L -> getString(R.string.book_new)
        else -> getString(R.string.percent, Math.round(e.progress * 100))
    }

    /** The books on the chosen shelf that match the search. */
    private fun visible(): List<Entry> {
        val q = search.text.toString().trim()
        return entries.filter {
            when (shelf) {
                Shelf.ALL -> true
                Shelf.READING -> it.reading
                Shelf.FINISHED -> it.finished
            }
        }.filter { q.isEmpty() || it.title.contains(q, ignoreCase = true) || it.authors.contains(q, ignoreCase = true) }
            .let { found ->
                // The same name in other letter case sorts together.
                val collator = java.text.Collator.getInstance().apply { strength = java.text.Collator.SECONDARY }
                when (getSharedPreferences("reader", Context.MODE_PRIVATE).getString("librarySort", "recent")) {
                    "title" -> found.sortedWith(compareBy(collator) { it.title })
                    // Books without an author last; then by family name ("Pratchett, Terry" = "Terry Pratchett"), then title.
                    "author" -> found.sortedWith(
                        compareBy<Entry> { it.authors.isEmpty() }.thenBy(collator) { it.authorSort.ifEmpty { it.authors } }.thenBy(collator) { it.title },
                    )
                    // Each series together in number order, then the books without one by title.
                    "series" -> found.sortedBy { seriesOrder[it.file.name] ?: Int.MAX_VALUE }
                    else -> found
                }
            }
    }

    private fun show() {
        val list = visible()
        val searching = search.text.isNotBlank()
        val current = if (shelf == Shelf.FINISHED || searching) null else entries.firstOrNull { it.reading }
        emptyBox.visibility = if (list.isEmpty()) View.VISIBLE else View.GONE
        emptyButtons.visibility = if (entries.isEmpty()) View.VISIBLE else View.GONE
        emptyText.text = getString(
            when {
                entries.isEmpty() -> R.string.empty
                searching -> R.string.search_none
                shelf == Shelf.READING -> R.string.reading_none
                else -> R.string.finished_none
            },
        )
        continueSection.removeAllViews()
        if (current != null) {
            continueSection.addView(sectionHeading(R.string.continue_reading))
            continueSection.addView(continueCard(current), lp(top = dp(12)))
        }
        val ask = suggestion.takeIf {
            !searching && getSharedPreferences("reader", Context.MODE_PRIVATE).getString("librarySort", "recent") == "series"
        }
        if (ask != null) continueSection.addView(seriesCard(ask), lp(top = dp(if (current != null) 16 else 0)))
        continueSection.visibility = if (current != null || ask != null) View.VISIBLE else View.GONE
        gridSection.visibility = if (list.isEmpty()) View.GONE else View.VISIBLE
        // Glass: the background takes the colour of the book being read.
        glass?.let { g ->
            val book = current ?: entries.firstOrNull()
            if (book != null) tintFrom(book, g) else g.blobColor = look.accent
        }
        columns = 0
        layoutGrid()
    }

    private fun tintFrom(e: Entry, g: GlassBackground) {
        g.blobColor = Covers.cached(e.key)?.let(Covers::averageColor) ?: Covers.plainColor(e.title)
        val thumb = e.cover ?: return
        Covers.load(e.key, e.file.path, thumb, dp(COVER_WIDTH) * 2) { b -> if (b != null) g.blobColor = Covers.averageColor(b) }
    }

    /** As many columns of covers as fit (each at least [COVER_WIDTH] dp, 18 dp apart), at least two. */
    private fun layoutGrid() {
        val width = main.width - main.paddingLeft - main.paddingRight
        if (width <= 0) return
        val gap = dp(18)
        val count = ((width + gap) / (dp(COVER_WIDTH) + gap)).coerceAtLeast(2)
        if (count == columns) return
        columns = count
        grid.removeAllViews()
        for (row in visible().chunked(count)) {
            val line = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
            for (i in 0 until count) {
                val cellLp = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply { if (i > 0) marginStart = gap }
                val e = row.getOrNull(i)
                line.addView(if (e != null) cell(e) else View(this), cellLp)
            }
            grid.addView(line, lp(top = if (grid.childCount > 0) dp(22) else 0))
        }
    }

    private fun coverOf(e: Entry): CoverView {
        val v = CoverView(this, e.title, look.dark)
        v.bitmap = Covers.cached(e.key)
        val thumb = e.cover
        if (v.bitmap == null && thumb != null) Covers.load(e.key, e.file.path, thumb, dp(COVER_WIDTH) * 2) { b -> v.bitmap = b }
        return v
    }

    /** One book in the grid: cover, title, one line of meta ("New", "62%", "Finished"). */
    private fun cell(e: Entry): View {
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            isClickable = true
            isFocusable = true
            minimumHeight = dp(48)
            background = pressable(null, look, dpf(12))
            contentDescription = listOf(e.title, seriesLabels[e.file.name] ?: "", e.authors, meta(e)).filter { it.isNotEmpty() }.joinToString(", ")
        }
        box.setOnClickListener { open(e) }
        box.setOnLongClickListener { askRemove(e); true }
        // TalkBack offers it as an action on the book.
        box.accessibilityDelegate = object : View.AccessibilityDelegate() {
            override fun onInitializeAccessibilityNodeInfo(host: View, info: android.view.accessibility.AccessibilityNodeInfo) {
                super.onInitializeAccessibilityNodeInfo(host, info)
                info.addAction(android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction(android.view.accessibility.AccessibilityNodeInfo.ACTION_LONG_CLICK, getString(R.string.remove_action)))
            }
        }
        box.addView(coverOf(e), lp())
        box.addView(label(14f, look.text, serif = true, weight = 600).apply {
            text = e.title
            maxLines = 2
            ellipsize = TextUtils.TruncateAt.END
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }, lp(top = dp(8)))
        seriesLabels[e.file.name]?.let { s ->
            box.addView(label(12f, look.secondary).apply {
                text = s
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
                importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            }, lp(top = dp(2)))
        }
        box.addView(label(12f, look.secondary).apply {
            text = meta(e)
            maxLines = 1
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }, lp(top = dp(2)))
        return box
    }

    /** "These may be one series": never combined without asking; the answer is kept. */
    private fun seriesCard(s: Suggestion): View {
        val r = dpf(12)
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(16), dp(16), dp(16))
            background = rounded(look.surfaceRaised, r, look.separator, if (look.glass) dp(1) else 0)
        }
        card.addView(label(16f, look.text, weight = 600).apply {
            text = getString(R.string.series_suggestion)
            isAccessibilityHeading = true
        })
        card.addView(label(13f, look.secondary).apply {
            text = s.names.joinToString(", ") { "“$it”" }
        }, lp(top = dp(4)))
        val buttons = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        buttons.addView(button(getString(R.string.series_combine, s.into), true) { answer(s, true) })
        buttons.addView(button(getString(R.string.series_apart), false) { answer(s, false) },
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { marginStart = dp(8) })
        card.addView(buttons, lp(w = ViewGroup.LayoutParams.WRAP_CONTENT, top = dp(12)))
        return card
    }

    /** Cover, title, "author · chapter · 62%", a progress bar and Open. */
    private fun continueCard(e: Entry): View {
        val metaLine = listOf(e.authors, e.chapter, getString(R.string.percent, Math.round(e.progress * 100)))
            .filter { it.isNotEmpty() }.joinToString(" · ")
        val details = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        details.addView(label(19f, look.text, serif = true, weight = 600).apply {
            text = e.title
            maxLines = 2
            ellipsize = TextUtils.TruncateAt.END
        })
        details.addView(label(13f, look.secondary).apply {
            text = metaLine
            maxLines = 2
            ellipsize = TextUtils.TruncateAt.END
        }, lp(top = dp(4)))
        details.addView(ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
            isIndeterminate = false
            max = 1000
            progress = (e.progress * 1000).toInt().coerceIn(0, 1000)
            progressTintList = ColorStateList.valueOf(look.accent)
            progressBackgroundTintList = ColorStateList.valueOf(look.track)
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }, lp(h = dp(6), top = dp(12)))
        details.addView(button(getString(R.string.open), true) { open(e) }.apply {
            contentDescription = "${getString(R.string.open)}, ${e.title}"
        }, lp(w = ViewGroup.LayoutParams.WRAP_CONTENT, top = dp(12)))

        val r = dpf(12)
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(dp(16), dp(16), dp(16), dp(16))
            background = pressable(rounded(look.surfaceRaised, r, look.separator, if (look.glass) dp(1) else 0), look, r)
            isClickable = true
            isFocusable = true
            contentDescription = "${e.title}, $metaLine"
        }
        card.setOnClickListener { open(e) }
        card.addView(coverOf(e), LinearLayout.LayoutParams(dp(76), ViewGroup.LayoutParams.WRAP_CONTENT))
        card.addView(details, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply { marginStart = dp(16) })
        return card
    }

    private companion object {
        const val PICK = 1
        const val COVER_WIDTH = 104

        /** Kept while the app runs, so coming back to the library opens no book again. */
        private val infos = HashMap<String, Info>()
    }
}
