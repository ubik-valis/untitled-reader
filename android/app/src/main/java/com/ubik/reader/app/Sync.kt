package com.ubik.reader.app

import android.content.Context
import android.content.SharedPreferences
import android.content.pm.ApplicationInfo
import android.os.Handler
import android.os.Looper
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import android.util.Log
import com.ubik.reader.core.Core
import com.ubik.reader.core.HttpBridge
import com.ubik.reader.core.HttpResult
import okhttp3.CookieJar
import okhttp3.MediaType.Companion.toMediaTypeOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.security.KeyStore
import java.util.Locale
import java.util.UUID
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Sync of reading positions and the theme through the reader's own WebDAV server
 * (docs/SYNC.md, "Connecting an app"). One sync at a time, on one background thread.
 *
 * The core's sync handle lives as long as the process: it is opened the first time sync is
 * on and never freed, so no thread can ever use a freed handle.
 */
object Sync {
    enum class Mode(val key: String) { OFF("off"), WEBDAV("webdav") }

    /** What the settings screen shows. [message] is an error or null. */
    data class Status(
        val mode: Mode,
        val running: Boolean,
        val lastSynced: Long,
        val devices: Int,
        val newerApp: Boolean,
        val message: String?,
        val libraryChanged: Boolean,
        /** A connection test is running (Connect). */
        val checking: Boolean = false,
        /** Why the last connection test failed, in plain words; null if it worked or none ran. */
        val problem: String? = null,
    )

    /** A WebDAV provider people pick from (core/src/sync/setup.rs, `presets_json`). */
    data class Preset(val id: String, val name: String, val needsServer: Boolean, val userLabel: String, val help: String)

    /** The answer of [presetAddress]: the address, or why there is none. */
    data class Address(val address: String?, val message: String?)

    /** The preset for "Other WebDAV server": the full address is typed in. */
    const val OTHER = "webdav"

    /** Called on the main thread. */
    interface Listener {
        fun statusChanged(status: Status) {}

        /** Another device changed the theme; it is already saved in the settings. */
        fun themeChanged(theme: ReadingSettings.Theme) {}
    }

    const val THEME_KEY = "setting/theme"
    private const val TAG = "Sync"
    private const val EVERY_MS = 5 * 60 * 1000L

    private lateinit var app: Context
    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newSingleThreadExecutor { Thread(it, "sync").apply { isDaemon = true } }
    private val reader = Executors.newSingleThreadExecutor { Thread(it, "sync-read").apply { isDaemon = true } }
    private val queued = AtomicBoolean(false)
    private val listeners = mutableListOf<Listener>()
    private var debug = false
    private var visible = 0
    private var changing = false

    @Volatile private var handle = 0L

    @Volatile private var running = false

    @Volatile private var message: String? = null

    @Volatile private var newerApp = false

    @Volatile private var libraryChanged = false

    @Volatile private var checking = false

    @Volatile private var problem: String? = null

    private val prefs: SharedPreferences get() = app.getSharedPreferences("sync", Context.MODE_PRIVATE)
    private val readerPrefs: SharedPreferences get() = app.getSharedPreferences("reader", Context.MODE_PRIVATE)

    /** From [ReaderApp]: syncs when the app comes to the front, then every 5 minutes while it's visible. */
    fun start(application: android.app.Application) {
        app = application
        debug = application.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0
        application.registerActivityLifecycleCallbacks(object : android.app.Application.ActivityLifecycleCallbacks {
            override fun onActivityStarted(activity: android.app.Activity) {
                // A screen made again after rotating is not a return to the app.
                if (changing) {
                    changing = false
                } else if (visible++ == 0) {
                    syncSoon()
                    main.postDelayed(tick, EVERY_MS)
                }
            }

            override fun onActivityStopped(activity: android.app.Activity) {
                if (activity.isChangingConfigurations) {
                    changing = true
                } else if (--visible == 0) {
                    main.removeCallbacks(tick)
                }
            }

            override fun onActivityCreated(activity: android.app.Activity, savedInstanceState: android.os.Bundle?) {}
            override fun onActivityResumed(activity: android.app.Activity) {}
            override fun onActivityPaused(activity: android.app.Activity) {}
            override fun onActivitySaveInstanceState(activity: android.app.Activity, outState: android.os.Bundle) {}
            override fun onActivityDestroyed(activity: android.app.Activity) {}
        })
    }

    private val tick = object : Runnable {
        override fun run() {
            syncSoon()
            main.postDelayed(this, EVERY_MS)
        }
    }

    val mode: Mode get() = if (prefs.getString("mode", null) == Mode.WEBDAV.key) Mode.WEBDAV else Mode.OFF
    val address: String get() = prefs.getString("url", "") ?: ""
    val user: String get() = prefs.getString("user", "") ?: ""
    val hasPassword: Boolean get() = prefs.contains("passwordData")

    /** The chosen provider's id. Set up before there were providers: "Other", so the address shows. */
    val provider: String get() = prefs.getString("provider", null) ?: if (address.isEmpty()) presets.first().id else OTHER

    /** What was typed as the server for the provider (empty for providers with a fixed address). */
    val server: String get() = prefs.getString("server", "") ?: ""

    val status: Status
        get() = Status(
            mode, running || queued.get(), prefs.getLong("lastSynced", 0), prefs.getInt("devices", 0), newerApp, message, libraryChanged,
            checking, problem,
        )

    /** The providers, "Other WebDAV server" last. Never empty. */
    val presets: List<Preset> by lazy {
        parsePresets(Core.syncPresetsJson()).ifEmpty { listOf(Preset(OTHER, "Other WebDAV server", true, "User name", "")) }
    }

    /** Reads the core's preset list; empty when it can't be read. */
    fun parsePresets(json: String?): List<Preset> = runCatching {
        val a = JSONArray(json ?: return emptyList())
        (0 until a.length()).map { i ->
            val o = a.getJSONObject(i)
            Preset(o.getString("id"), o.getString("name"), o.optBoolean("needsServer"), o.optString("userLabel"), o.optString("help"))
        }
    }.getOrDefault(emptyList())

    /** The WebDAV address for provider [id] and what was typed. Quick: fine on the main thread. */
    fun presetAddress(id: String, server: String, user: String): Address {
        val r = runCatching { JSONObject(Core.syncPresetAddress(id, server, user) ?: "{}") }.getOrNull()
        return if (r != null && r.optBoolean("ok")) {
            Address(r.optString("address"), null)
        } else {
            Address(null, r?.optString("message")?.ifEmpty { null } ?: "This address can't be used.")
        }
    }

    fun addListener(l: Listener) {
        listeners += l
    }

    fun removeListener(l: Listener) {
        listeners -= l
    }

    private fun notifyStatus() {
        main.post {
            val s = status
            listeners.toList().forEach { it.statusChanged(s) }
        }
    }

    /** The open sync state, or 0 when sync is off or the state can't be opened. */
    private fun session(): Long = if (mode == Mode.OFF) 0 else openHandle()

    /** The sync state, opened even while sync is off (the connection test needs this device's id). */
    @Synchronized
    private fun openHandle(): Long {
        if (handle == 0L) {
            var device = prefs.getString("device", null)
            if (device == null) {
                device = UUID.randomUUID().toString().lowercase(Locale.ROOT)
                prefs.edit().putString("device", device).apply()
            }
            handle = Core.syncOpen(File(app.filesDir, "sync-state.txt").path, device)
            if (handle == 0L) message = Core.lastError() ?: "The sync state can't be opened"
        }
        return handle
    }

    /** The key for a book's reading position. */
    fun bookKey(identifier: String, fileName: String): String =
        Core.syncBookKey(identifier, fileName) ?: "pos/file:$fileName"

    fun positionValue(spine: Int, progression: Double): String =
        String.format(Locale.ROOT, "%d %.5f", spine, progression.coerceIn(0.0, 1.0))

    /** "3 0.25000" → (3, 0.25), or null. */
    fun parsePosition(value: String?): Pair<Int, Double>? {
        val parts = value?.split(' ') ?: return null
        val spine = parts.getOrNull(0)?.toIntOrNull() ?: return null
        val progression = parts.getOrNull(1)?.toDoubleOrNull()?.takeIf { it.isFinite() } ?: return null
        return spine to progression.coerceIn(0.0, 1.0)
    }

    /** Records a change the user made now (nothing while sync is off). */
    fun set(key: String, value: String?) {
        val h = session()
        if (h != 0L) Core.syncSet(h, key, value, System.currentTimeMillis())
    }

    /**
     * The synced value of [key], on the main thread. A running sync holds the state, so this
     * gives up after [waitMs] and answers null; the caller then uses its own value.
     */
    fun get(key: String, waitMs: Long = 1500, done: (String?) -> Unit) {
        val h = session()
        if (h == 0L) return done(null)
        val answered = AtomicBoolean(false)
        reader.execute {
            val v = Core.syncGet(h, key)
            main.post { if (answered.compareAndSet(false, true)) done(v) }
        }
        main.postDelayed({ if (answered.compareAndSet(false, true)) done(null) }, waitMs)
    }

    /**
     * Highlights, notes and bookmarks: passes one message from the page script to the core and
     * gives the answer to [done] on the main thread (null if the core gave none). They live in
     * the sync state with sync on or off; with sync on they reach the other devices. Runs in
     * order on the reading thread, as a running sync holds the state.
     */
    fun annotations(book: Book, key: String, spine: Int, message: String, done: (String?) -> Unit) {
        val time = System.currentTimeMillis()
        reader.execute {
            val h = openHandle()
            val b = book.coreHandle
            val answer = if (h == 0L || b == 0L) null else Core.annotations(h, b, key, spine, message, time)
            main.post { done(answer) }
        }
    }

    /** Searches [book] on the reader thread (so it is never closed meanwhile); [done] runs on the main thread. */
    fun search(book: Book, query: String, done: (String?) -> Unit) {
        reader.execute {
            val b = book.coreHandle
            val answer = if (b == 0L) null else Core.search(b, query)
            main.post { done(answer) }
        }
    }

    /** Closes [book] after the annotation calls already queued for it, which still use it. */
    fun closeLater(book: Book) {
        reader.execute { book.close() }
    }

    /**
     * Tests the place first (on the sync thread); only when it works, saves the WebDAV settings,
     * turns sync on and syncs at once. A failed test saves nothing and shows in [Status.problem].
     * A blank [password] keeps the saved one, but only for the same address and user, so a saved
     * password is never sent to another server. [done] runs on the main thread with true when saved.
     */
    fun connect(provider: String, server: String, url: String, user: String, password: String, done: (Boolean) -> Unit) {
        val newUrl = url.trim()
        val newUser = user.trim()
        val samePlace = newUrl == address && newUser == this.user
        checking = true
        problem = null
        notifyStatus()
        worker.execute {
            var saved = false
            try {
                val (pw, lost) = when {
                    password.isNotEmpty() -> password to false
                    samePlace && hasPassword -> savedPassword().let { (it ?: "") to (it == null) }
                    else -> "" to false
                }
                problem = if (lost) app.getString(R.string.sync_password_lost) else checkPlace(newUrl, newUser, pw)
                if (problem == null) {
                    // Another place than before: this device's entries go up there again.
                    val moved = address.isNotEmpty() && newUrl != address
                    val e = prefs.edit().putString("mode", Mode.WEBDAV.key).putString("provider", provider)
                        .putString("server", server.trim()).putString("url", newUrl).putString("user", newUser)
                    if (password.isNotEmpty()) {
                        val (data, iv) = Secret.encrypt(password)
                        e.putString("passwordData", data).putString("passwordIv", iv)
                    } else if (!samePlace) {
                        e.remove("passwordData").remove("passwordIv")
                    }
                    e.commit()
                    saved = true
                    message = null
                    libraryChanged = false
                    if (moved) {
                        val h = session()
                        if (h != 0L) Core.syncJoinLibrary(h)
                    }
                }
            } catch (e: Exception) {
                if (debug) Log.d(TAG, "check failed: ${e.javaClass.simpleName}")
                problem = app.getString(R.string.sync_check_failed)
            }
            checking = false
            main.post { done(saved) }
            if (saved) syncOnce() else notifyStatus()
        }
    }

    /** On the worker thread: null when the place works, else the problem in plain words. */
    private fun checkPlace(url: String, user: String, password: String): String? {
        val h = openHandle()
        if (h == 0L) return message ?: app.getString(R.string.sync_check_failed)
        val json = Core.syncCheckWebDav(h, url, user, password, http) ?: return app.getString(R.string.sync_check_failed)
        val r = JSONObject(json)
        if (debug) Log.d(TAG, "check: ok=${r.optBoolean("ok")} createOnly=${r.optBoolean("createOnly")}")
        return if (r.optBoolean("ok")) null else r.optString("message").ifEmpty { app.getString(R.string.sync_check_failed) }
    }

    /** The saved WebDAV password, or null when it can't be read. */
    private fun savedPassword(): String? =
        Secret.decrypt(prefs.getString("passwordData", "") ?: "", prefs.getString("passwordIv", "") ?: "")

    fun turnOff() {
        prefs.edit().putString("mode", Mode.OFF.key).apply()
        message = null
        problem = null
        libraryChanged = false
        newerApp = false
        notifyStatus()
    }

    /** After "libraryChanged": sync with the folder as it is now. */
    /** The other devices sharing the library, one a line ("Mac · active 2 h ago"), or "". */
    fun otherDevices(): String {
        val h = handle
        if (h == 0L) return ""
        val list = try { org.json.JSONArray(Core.syncDevices(h, System.currentTimeMillis()) ?: "[]") } catch (_: org.json.JSONException) { return "" }
        return (0 until list.length()).map { list.getJSONObject(it) }.filter { !it.optBoolean("self") }
            .joinToString("\n") { "${it.optString("name")} · active ${it.optString("ago").lowercase()}" }
    }

    fun joinLibrary() {
        libraryChanged = false
        worker.execute {
            val h = session()
            if (h != 0L) Core.syncJoinLibrary(h)
            syncOnce()
        }
    }

    /** Queues a sync, unless one is already waiting to start. */
    fun syncSoon() {
        if (!::app.isInitialized || mode == Mode.OFF) return
        if (!queued.compareAndSet(false, true)) return
        worker.execute {
            queued.set(false)
            syncOnce()
        }
    }

    /** On the worker thread. */
    private fun syncOnce() {
        try {
            exchange()
        } catch (e: Exception) {
            if (debug) Log.d(TAG, "sync failed: ${e.javaClass.simpleName}")
            message = "Sync failed"
        }
        running = false
        notifyStatus()
    }

    private fun exchange() {
        if (mode != Mode.WEBDAV) return
        val h = session()
        if (h == 0L) return
        var password = ""
        if (hasPassword) {
            val saved = savedPassword()
            if (saved == null) {
                message = app.getString(R.string.sync_password_lost)
                return
            }
            password = saved
        }
        running = true
        notifyStatus()
        // For the other devices' lists: the kind of device only, never its own name.
        val tablet = app.resources.configuration.smallestScreenWidthDp >= 600
        Core.syncNameDevice(h, if (tablet) "Android tablet" else "Android phone", System.currentTimeMillis())
        val json = Core.syncRunWebDav(h, address, user, password, System.currentTimeMillis(), http)
        val r = JSONObject(json ?: """{"ok":false,"message":"Sync failed"}""")
        if (r.optBoolean("ok")) {
            message = null
            libraryChanged = false
            newerApp = r.optBoolean("newerApp")
            prefs.edit().putLong("lastSynced", System.currentTimeMillis()).putInt("devices", r.optInt("devices")).apply()
            if (debug) Log.d(TAG, "synced: read ${r.optInt("read")}, written ${r.optInt("written")}, waiting ${r.optInt("waiting")}")
            importPositions(h)
            applyTheme(h)
        } else {
            libraryChanged = r.optString("error") == "libraryChanged"
            message = r.optString("message").ifEmpty { "Sync failed" }
            if (debug) Log.d(TAG, "not synced: ${r.optString("error")}")
        }
    }

    /** Every position this device saved, with time 0, so it never replaces a newer one from another device. */
    private fun importPositions(h: Long) {
        val folder = File(app.filesDir, "Books")
        for ((k, v) in readerPrefs.all) {
            if (!k.startsWith("position.") || v !is String) continue
            val fileName = k.removePrefix("position.")
            val parts = v.split('|')
            val spine = parts.getOrNull(0)?.toIntOrNull() ?: continue
            val progression = parts.getOrNull(1)?.toDoubleOrNull()?.takeIf { it.isFinite() } ?: continue
            val identifier = identifierOf(File(folder, fileName)) ?: continue
            Core.syncImport(h, bookKey(identifier, fileName), positionValue(spine, progression), 0)
        }
    }

    /** The book's identifier, remembered after the first look; null if the book is gone. */
    private fun identifierOf(file: File): String? {
        readerPrefs.getString("identifier.${file.name}", null)?.let { return it }
        if (!file.isFile) return null
        val id = runCatching { Book.open(file.path).use { it.identifier } }.getOrNull() ?: return null
        rememberIdentifier(file.name, id)
        return id
    }

    fun rememberIdentifier(fileName: String, identifier: String) {
        readerPrefs.edit().putString("identifier.$fileName", identifier).apply()
    }

    private fun applyTheme(h: Long) {
        val synced = Core.syncGet(h, THEME_KEY) ?: return
        val theme = ReadingSettings.Theme.entries.firstOrNull { it.key == synced } ?: return
        // Not yet chosen on this device (null): the look's page theme shows, so a synced one still applies.
        if (readerPrefs.getString("theme", null) == theme.key) return
        readerPrefs.edit().putString("theme", theme.key).apply()
        main.post { listeners.toList().forEach { it.themeChanged(theme) } }
    }

    // ---- HTTP for WebDAV: OkHttp, because the platform's HttpURLConnection can't send PROPFIND or MKCOL. ----

    private val client by lazy {
        OkHttpClient.Builder()
            .connectTimeout(30, TimeUnit.SECONDS)
            .readTimeout(30, TimeUnit.SECONDS)
            .writeTimeout(30, TimeUnit.SECONDS)
            .followRedirects(false)
            .followSslRedirects(false)
            .cookieJar(CookieJar.NO_COOKIES)
            .build()
    }

    private val userAgent by lazy {
        val version = runCatching { app.packageManager.getPackageInfo(app.packageName, 0).versionName }.getOrNull() ?: "0"
        "UntitledReader/$version"
    }

    private val http = HttpBridge { method, url, headers, body ->
        try {
            var type: okhttp3.MediaType? = null
            val b = Request.Builder().url(url).header("User-Agent", userAgent)
            for (line in headers.lineSequence()) {
                val name = line.substringBefore(':', "").trim()
                if (name.isEmpty()) continue
                val value = line.substringAfter(':').trim()
                if (name.equals("Content-Type", ignoreCase = true)) type = value.toMediaTypeOrNull() else b.header(name, value)
            }
            val requestBody = when {
                method == "GET" || method == "HEAD" -> null
                body.isEmpty() && method !in setOf("PUT", "POST", "PATCH", "PROPPATCH", "REPORT") -> null
                else -> body.toRequestBody(type)
            }
            client.newCall(b.method(method, requestBody).build()).execute().use { r ->
                if (debug) Log.d(TAG, "$method → ${r.code}")
                HttpResult(r.code, r.body?.bytes() ?: ByteArray(0))
            }
        } catch (e: IOException) {
            if (debug) Log.d(TAG, "$method → no answer (${e.javaClass.simpleName})")
            null
        } catch (e: IllegalArgumentException) {
            if (debug) Log.d(TAG, "$method → not sent (${e.javaClass.simpleName})")
            null
        }
    }

    /** The WebDAV password, encrypted with an AES-GCM key that never leaves the Android Keystore. */
    private object Secret {
        private const val ALIAS = "sync-password"
        private const val CIPHER = "AES/GCM/NoPadding"

        private fun key(): SecretKey {
            val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
            (store.getKey(ALIAS, null) as? SecretKey)?.let { return it }
            val g = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
            g.init(
                KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setKeySize(256)
                    .build(),
            )
            return g.generateKey()
        }

        /** (ciphertext, IV), both Base64. */
        fun encrypt(plain: String): Pair<String, String> {
            val c = Cipher.getInstance(CIPHER)
            c.init(Cipher.ENCRYPT_MODE, key())
            val data = c.doFinal(plain.toByteArray(Charsets.UTF_8))
            return Base64.encodeToString(data, Base64.NO_WRAP) to Base64.encodeToString(c.iv, Base64.NO_WRAP)
        }

        /** Null when it can't be read (for example, the key is gone). */
        fun decrypt(data: String, iv: String): String? = runCatching {
            val c = Cipher.getInstance(CIPHER)
            c.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, Base64.decode(iv, Base64.NO_WRAP)))
            String(c.doFinal(Base64.decode(data, Base64.NO_WRAP)), Charsets.UTF_8)
        }.getOrNull()
    }
}
