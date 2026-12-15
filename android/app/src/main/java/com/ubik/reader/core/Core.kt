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

    /** Searches the whole book: JSON for the page's reader.searchResults. Blocks: call it off the main thread. */
    external fun search(handle: Long, query: String): String?

    /** All themes with their names and colours, as JSON (design/STYLE.md). */
    external fun themesJson(): String?

    /** The app's four looks (Paper, Night, Nordic, Glass) with their colours, as JSON (design/STYLE.md). */
    external fun looksJson(): String?

    // ---- Sync (docs/SYNC.md, core/src/sync/session.rs). A sync handle is freed once with [syncFree]. ----

    /** Opens the sync state kept at [path], or starts one for [device]. 0 on failure, see [lastError]. */
    external fun syncOpen(path: String, device: String): Long
    external fun syncFree(handle: Long)

    /** Sets [key] (or deletes it when [value] is null); [time] in milliseconds since 1970. Never blocks for long. */
    external fun syncSet(handle: Long, key: String, value: String?, time: Long)

    /** A value known before sync was on; never replaces a newer value from another device. [time] 0 if unknown. */
    external fun syncImport(handle: Long, key: String, value: String, time: Long)

    /** The current value of [key], or null. Waits while a sync runs: keep it off the main thread then. */
    external fun syncGet(handle: Long, key: String): String?

    /**
     * Highlights, notes and bookmarks (docs/ANNOTATIONS.md): carries out one `annotations`
     * message from the page script for the book with position key [key], while chapter [spine]
     * is shown, and returns the JSON answer for `reader.annotations(…)`. [book] (may be 0) gives
     * chapter titles and the export's heading. Waits while a sync runs: keep it off the main thread.
     */
    external fun annotations(sync: Long, book: Long, key: String, spine: Int, message: String, timeMs: Long): String?

    /** After "libraryChanged": sync with the folder as it is. */
    external fun syncJoinLibrary(handle: Long)

    /** Device list: this device's kind ("Android phone"), never its own name; and the list as JSON. */
    external fun syncNameDevice(handle: Long, kind: String, nowMs: Long)
    external fun syncDevices(handle: Long, nowMs: Long): String?

    /** The position key for a book: its own identifier, else its file name. */
    external fun syncBookKey(identifier: String, fileName: String): String?

    /**
     * Dictionaries the person adds (StarDict), kept in [dir]. [dictInstall] adds files or archives
     * (one path a line) and answers what was added and what failed; [dictLookup] answers JSON for
     * the page's `reader.lookupResults`. Nothing is sent anywhere.
     */
    external fun dictInstall(dir: String, paths: String): String?
    external fun dictLookup(dir: String, word: String): String?
    external fun dictRemove(dir: String, id: String): Boolean

    /** The library's details for a book file, kept in [cacheDir]: title, authors, identifier, cover, thumb. */
    external fun shelfInfo(cacheDir: String, path: String): String?

    /**
     * The library in series order (crate::series). [books]: `[{"id","title","series","index"}]`;
     * [choices]: earlier answers `{"combine":{spelling:shown},"apart":[key]}`. Answers
     * `{"order":[ids],"labels":{id:"Discworld · 3"},"suggestion":{"key","names","into"}|null}`.
     */
    external fun seriesPlan(books: String, choices: String): String?

    /** This device's reading speed for "time left" ("wpm|turns"), learnt from page turns. Kept in the app's preferences; never sent. */
    external fun paceGet(): String?
    external fun paceSet(pace: String)

    /**
     * Syncs with a WebDAV server, sending each request through [bridge] on this thread. Blocks:
     * call it off the main thread. Returns JSON, see session.rs `Outcome::json`.
     */
    external fun syncRunWebDav(handle: Long, url: String, user: String, password: String, now: Long, bridge: HttpBridge): String?

    /**
     * The WebDAV providers people pick from, as JSON
     * `[{"id","name","needsServer","userLabel","help","documented"}]` (core/src/sync/setup.rs).
     */
    external fun syncPresetsJson(): String?

    /** The address for a provider: `{"ok":true,"address":…}` or `{"ok":false,"message":…}`. */
    external fun syncPresetAddress(id: String, server: String, user: String): String?

    /**
     * Tests a WebDAV place before it is saved: writes, reads and removes one test file in this
     * device's own folder. `{"ok":true,"createOnly":…}` or `{"ok":false,"message":…}`.
     * Blocks: call it off the main thread.
     */
    external fun syncCheckWebDav(handle: Long, url: String, user: String, password: String, bridge: HttpBridge): String?
}

/**
 * Sends one HTTP request for the core's WebDAV sync. [headers] are "Name: value\n" lines.
 * Returns null when there was no answer (no connection, timeout). Called from Rust by name.
 */
fun interface HttpBridge {
    fun send(method: String, url: String, headers: String, body: ByteArray): HttpResult?
}

/** An HTTP answer; Rust reads the fields by name. */
class HttpResult(@JvmField val status: Int, @JvmField val body: ByteArray)
