package com.ubik.reader.app

import com.ubik.reader.core.Core
import org.json.JSONArray
import org.json.JSONObject
import java.io.Closeable

/** One open book in the core, with the parts of its metadata the screens need. */
class Book private constructor(private var handle: Long) : Closeable {
    data class TocEntry(val title: String, val href: String, val depth: Int)

    val title: String

    /** The book's own identifier (ISBN, UUID, …), empty when it has none; names its synced position. */
    val identifier: String

    /** The authors, in the book's order; may be empty. */
    val authors: List<String>

    /** The cover picture's path inside the book (for [resource]), or null. */
    val cover: String?
    val spine: List<String>
    val toc: List<TocEntry>

    init {
        val json = JSONObject(Core.metadataJson(handle) ?: "{}")
        title = json.optString("title")
        identifier = json.optString("identifier")
        val a = json.optJSONArray("authors") ?: JSONArray()
        authors = (0 until a.length()).map { a.optString(it).trim() }.filter { it.isNotEmpty() }
        cover = if (json.isNull("cover")) null else json.optString("cover").ifEmpty { null }
        val s = json.optJSONArray("spine") ?: JSONArray()
        spine = (0 until s.length()).map { s.getJSONObject(it).getString("href") }
        val flat = mutableListOf<TocEntry>()
        fun walk(a: JSONArray, depth: Int) {
            for (i in 0 until a.length()) {
                val e = a.getJSONObject(i)
                flat += TocEntry(e.optString("title"), e.optString("href"), depth)
                e.optJSONArray("children")?.let { walk(it, depth + 1) }
            }
        }
        walk(json.optJSONArray("toc") ?: JSONArray(), 0)
        toc = flat
    }

    fun resource(path: String): Pair<ByteArray, String>? {
        val mime = arrayOfNulls<String>(1)
        val bytes = Core.resource(handle, path, mime) ?: return null
        return bytes to (mime[0] ?: "application/octet-stream")
    }

    fun apply(settings: ReadingSettings) = Core.setSettings(handle, settings.coreString)

    fun totalProgression(spineIndex: Int, progression: Double) =
        Core.totalProgression(handle, spineIndex, progression)

    /** The spine position of [href] (any fragment ignored), or null. */
    fun spineIndex(href: String): Int? {
        val path = href.substringBefore('#')
        return spine.indexOf(path).takeIf { it >= 0 }
    }

    /** The chapter's title and the status line ("Page 4 of 54 · 27%"), from the core. */
    fun status(spineIndex: Int, page: Int, pages: Int, progression: Double): Pair<String, String> {
        val j = JSONObject(Core.statusJson(handle, spineIndex, page, pages, progression) ?: "{}")
        return j.optString("chapter") to j.optString("status")
    }

    /** The core's handle, for calls that need the book (0 once closed). */
    val coreHandle: Long get() = handle

    override fun close() {
        if (handle != 0L) Core.free(handle)
        handle = 0
    }

    companion object {
        /** Android's WebView needs an http(s) origin for its own security rules; nothing is fetched from it. */
        const val ORIGIN = "https://book.local"

        fun open(path: String): Book {
            val h = Core.open(path, ORIGIN)
            if (h == 0L) throw IllegalArgumentException(Core.lastError() ?: "Unknown error")
            return Book(h)
        }
    }
}

/** How pages look; the same keys and limits as core/src/settings.rs. */
/**
 * [typography] is what the page's "Aa" panel sent ("font_size=…;font=…;…"); empty until someone
 * changes it there, and then [fontSize] is only the old setting.
 */
data class ReadingSettings(val fontSize: Int = 19, val theme: Theme = Theme.PAPER, val typography: String = "") {
    enum class Theme(val key: String) { PAPER("paper"), SEPIA("sepia"), NIGHT("night"), NORDIC("nordic") }

    val coreString get() = (typography.ifEmpty { "font_size=$fontSize;justify=1;hyphenate=1" }) + ";theme=${theme.key}"

    companion object {
        /** The page's text settings, if they are the plain key=value form (the theme stays ours). */
        fun isTypography(v: String) =
            v.length in 1..300 && "theme=" !in v && v.all { it.code < 128 && (it.isLetterOrDigit() || it in "_=;.") }
    }
}

/** A theme's name and colours, from the core, so every platform looks the same (design/STYLE.md). */
data class ThemeStyle(
    val key: String,
    val label: String,
    val background: Int,
    val text: Int,
    val secondary: Int,
    val link: Int,
    val accent: Int,
    val bar: Int,
) {
    companion object {
        private val all: List<ThemeStyle> by lazy {
            val a = JSONArray(Core.themesJson() ?: "[]")
            (0 until a.length()).map { i ->
                val o = a.getJSONObject(i)
                fun c(k: String) = android.graphics.Color.parseColor(o.getString(k))
                ThemeStyle(o.getString("key"), o.getString("label"), c("background"), c("text"), c("secondary"), c("link"), c("accent"), c("bar"))
            }
        }

        fun of(theme: ReadingSettings.Theme): ThemeStyle = all.firstOrNull { it.key == theme.key } ?: all.first()
    }
}
