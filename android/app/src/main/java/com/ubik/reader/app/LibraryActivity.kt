package com.ubik.reader.app

import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.provider.OpenableColumns
import android.view.Menu
import android.view.MenuItem
import android.view.View
import android.widget.ArrayAdapter
import android.widget.ListView
import android.widget.TextView
import java.io.File

/**
 * The books on this device: EPUB files copied into the app's own folder. A file comes in
 * through the system picker, which grants access to that one file; the app asks for no
 * storage permission.
 */
class LibraryActivity : Activity(), Sync.Listener {
    private lateinit var list: ListView
    private lateinit var empty: TextView
    private var books: List<File> = emptyList()
    private var askedLibraryChanged = false

    private val folder by lazy { File(filesDir, "Books").apply { mkdirs() } }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        title = getString(R.string.library)
        list = ListView(this)
        empty = TextView(this).apply {
            text = getString(R.string.empty)
            textSize = 17f
            setPadding(48, 48, 48, 48)
            setOnClickListener { addSample() }
        }
        list.emptyView = empty
        val root = android.widget.FrameLayout(this)
        root.addView(list)
        root.addView(empty)
        setContentView(root)
        root.fitsSystemWindows = true
        list.setOnItemClickListener { _, _, position, _ ->
            startActivity(Intent(this, ReaderActivity::class.java).putExtra(ReaderActivity.EXTRA_PATH, books[position].path))
        }
        reload()
    }

    override fun onStart() {
        super.onStart()
        Sync.addListener(this)
    }

    override fun onStop() {
        Sync.removeListener(this)
        super.onStop()
    }

    /** A sync in the background found another library on the server: ask once. */
    override fun statusChanged(status: Sync.Status) {
        if (!status.libraryChanged) {
            askedLibraryChanged = false
        } else if (!status.running && !askedLibraryChanged) {
            askedLibraryChanged = true
            SyncSettingsActivity.askLibraryChanged(this)
        }
    }

    override fun onCreateOptionsMenu(menu: Menu): Boolean {
        menu.add(0, 1, 0, R.string.import_epub).setShowAsAction(MenuItem.SHOW_AS_ACTION_ALWAYS)
        menu.add(0, 2, 1, R.string.add_sample)
        menu.add(0, 3, 2, R.string.sync)
        return true
    }

    override fun onOptionsItemSelected(item: MenuItem): Boolean {
        when (item.itemId) {
            1 -> startActivityForResult(
                Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
                    .setType("application/epub+zip")
                    .putExtra(Intent.EXTRA_MIME_TYPES, arrayOf("application/epub+zip", "application/octet-stream"))
                    .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true),
                PICK,
            )
            2 -> addSample()
            3 -> startActivity(Intent(this, SyncSettingsActivity::class.java))
            else -> return super.onOptionsItemSelected(item)
        }
        return true
    }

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
            AlertDialog.Builder(this).setTitle(R.string.cannot_open).setMessage(e.localizedMessage).setPositiveButton(android.R.string.ok, null).show()
        }
    }

    /** Titles already read, by file name, size and date, so each book is opened only once. */
    private val titles = HashMap<String, String>()

    private fun titleOf(f: File): String = titles.getOrPut("${f.name}|${f.length()}|${f.lastModified()}") {
        val own = runCatching { Book.open(f.path).use { it.title.trim() } }.getOrDefault("")
        own.ifEmpty { f.nameWithoutExtension }
    }

    private fun reload() {
        val found = folder.listFiles { f -> f.name.endsWith(".epub", true) }?.map { it to titleOf(it) } ?: emptyList()
        val sorted = found.sortedWith(compareBy(java.text.Collator.getInstance()) { it.second })
        books = sorted.map { it.first }
        list.adapter = ArrayAdapter(this, android.R.layout.simple_list_item_1, sorted.map { it.second })
        empty.visibility = if (books.isEmpty()) View.VISIBLE else View.GONE
    }

    private companion object {
        const val PICK = 1
    }
}
