package com.ubik.reader.core

/**
 * The shared Rust core (libreader_core.so). The names match core/src/jni.rs.
 * A handle is a pointer owned by the core: free it exactly once with [free].
 */
object Core {
    init {
        System.loadLibrary("reader_core")
    }

    /** Opens the book at [path]; pages will be requested from [origin]. 0 on failure, see [lastError]. */
    external fun open(path: String, origin: String): Long
    external fun free(handle: Long)
    external fun lastError(): String?
    external fun metadataJson(handle: Long): String?

    /** The bytes for [path]; the media type goes into mimeOut[0]. Null when there is no such file. */
    external fun resource(handle: Long, path: String, mimeOut: Array<String?>): ByteArray?
    external fun setSettings(handle: Long, settings: String)
    external fun totalProgression(handle: Long, spineIndex: Int, progression: Double): Double

    /** The status line as JSON {"chapter":…,"status":"Page 4 of 54 · 27%"}; [page] counts from 0. */
    external fun statusJson(handle: Long, spineIndex: Int, page: Int, pages: Int, progression: Double): String?

    /** All themes with their names and colours, as JSON (design/STYLE.md). */
    external fun themesJson(): String?
}
