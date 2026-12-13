package com.ubik.reader.app

import com.ubik.reader.core.Core
import org.json.JSONArray
import org.json.JSONObject
import java.io.Closeable

/** One open book in the core, with the parts of its metadata the screens need. */
class Book private constructor(private var handle: Long) : Closeable {
    data class TocEntry(val title: String, val href: String, val depth: Int)

    val title: String
    val spine: List<String>
    val toc: List<TocEntry>

    init {
        val json = JSONObject(Core.metadataJson(handle) ?: "{}")
        title = json.optString("title")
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
data class ReadingSettings(val fontSize: Int = 19, val theme: Theme = Theme.PAPER) {
    enum class Theme(val key: String, val background: Int, val foreground: Int) {
        PAPER("paper", 0xFFFFFFFF.toInt(), 0xFF5C5C5C.toInt()),
        SEPIA("sepia", 0xFFF4ECD8.toInt(), 0xFF66543F.toInt()),
        NIGHT("night", 0xFF000000.toInt(), 0xFF9E9E9E.toInt()),
    }

    val coreString get() = "font_size=$fontSize;theme=${theme.key}"
}
