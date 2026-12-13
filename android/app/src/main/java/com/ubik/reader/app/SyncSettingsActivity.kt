package com.ubik.reader.app

import android.app.Activity
import android.app.AlertDialog
import android.os.Bundle
import android.text.InputType
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.RadioButton
import android.widget.RadioGroup
import android.widget.ScrollView
import android.widget.TextView

/**
 * The "Sync" screen (docs/SYNC.md): off, or the reader's own WebDAV server. No folder choice on
 * Android: a folder picked through the system is not a path the core can use.
 */
class SyncSettingsActivity : Activity(), Sync.Listener {
    private lateinit var off: RadioButton
    private lateinit var webdav: RadioButton
    private lateinit var fields: LinearLayout
    private lateinit var address: EditText
    private lateinit var user: EditText
    private lateinit var password: EditText
    private lateinit var connect: Button
    private lateinit var syncNow: Button
    private lateinit var statusView: TextView

    /** Set by Connect and Sync now, so the library-changed question follows the user's own tap. */
    private var waitingForResult = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        title = getString(R.string.sync)
        val accent = getColor(R.color.accent)

        fun label(textId: Int, field: View) = TextView(this).apply {
            text = getString(textId)
            textSize = 14f
            setPadding(0, dp(16), 0, 0)
            labelFor = field.id
        }

        fun field(hintText: String, type: Int) = EditText(this).apply {
            id = View.generateViewId()
            hint = hintText
            inputType = type
            isSingleLine = true
        }

        fun button(textId: Int, action: () -> Unit) = Button(this, null, android.R.attr.borderlessButtonStyle).apply {
            text = getString(textId)
            textSize = 16f
            isAllCaps = false
            setTextColor(accent)
            minHeight = dp(48)
            setOnClickListener { action() }
        }

        off = RadioButton(this).apply { id = View.generateViewId(); text = getString(R.string.sync_off); minHeight = dp(48) }
        webdav = RadioButton(this).apply { id = View.generateViewId(); text = getString(R.string.sync_webdav); minHeight = dp(48) }
        val choice = RadioGroup(this).apply {
            contentDescription = getString(R.string.sync)
            addView(off)
            addView(webdav)
        }
        address = field(getString(R.string.sync_address_hint), InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI)
        user = field("", InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS)
        password = field("", InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD)
        user.setAutofillHints(View.AUTOFILL_HINT_USERNAME)
        password.setAutofillHints(View.AUTOFILL_HINT_PASSWORD)
        connect = button(R.string.sync_connect) { connect() }
        syncNow = button(R.string.sync_now) {
            waitingForResult = true
            Sync.syncSoon()
        }
        fields = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            addView(label(R.string.sync_address, address))
            addView(address)
            addView(TextView(this@SyncSettingsActivity).apply { text = getString(R.string.sync_nextcloud_note); textSize = 13f })
            addView(label(R.string.sync_user, user))
            addView(user)
            addView(label(R.string.sync_password, password))
            addView(password)
            addView(LinearLayout(this@SyncSettingsActivity).apply {
                orientation = LinearLayout.HORIZONTAL
                setPadding(0, dp(8), 0, 0)
                addView(connect)
                addView(syncNow)
            })
        }
        statusView = TextView(this).apply {
            textSize = 14f
            setPadding(0, dp(16), 0, 0)
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        }
        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(24), dp(16), dp(24), dp(24))
            addView(TextView(this@SyncSettingsActivity).apply { text = getString(R.string.sync_explain); textSize = 15f })
            addView(choice)
            addView(fields)
            addView(statusView)
        }
        val scroll = ScrollView(this).apply {
            fitsSystemWindows = true
            addView(column, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        }
        setContentView(scroll)

        address.setText(Sync.address)
        user.setText(Sync.user)
        if (Sync.hasPassword) password.hint = getString(R.string.sync_password_saved)
        choice.check(if (Sync.mode == Sync.Mode.WEBDAV) webdav.id else off.id)
        choice.setOnCheckedChangeListener { _, id ->
            if (id == off.id) Sync.turnOff()
            showFields()
        }
        showFields()
    }

    override fun onStart() {
        super.onStart()
        Sync.addListener(this)
        statusChanged(Sync.status)
    }

    override fun onStop() {
        Sync.removeListener(this)
        super.onStop()
    }

    private fun dp(v: Int) = (v * resources.displayMetrics.density).toInt()

    /** WebDAV fields only with WebDAV chosen; Sync now only once connected. */
    private fun showFields() {
        fields.visibility = if (webdav.isChecked) View.VISIBLE else View.GONE
        syncNow.isEnabled = Sync.mode == Sync.Mode.WEBDAV
    }

    private fun connect() {
        val url = address.text.toString().trim()
        if (url.isEmpty()) {
            statusView.text = getString(R.string.sync_need_address)
            address.requestFocus()
            return
        }
        waitingForResult = true
        Sync.connect(url, user.text.toString(), password.text.toString())
        password.text.clear()
        if (Sync.hasPassword) password.hint = getString(R.string.sync_password_saved)
        showFields()
        statusChanged(Sync.status)
    }

    override fun statusChanged(status: Sync.Status) {
        statusView.text = describe(this, status)
        syncNow.isEnabled = status.mode == Sync.Mode.WEBDAV && !status.running
        connect.isEnabled = !status.running
        if (!status.running && waitingForResult) {
            waitingForResult = false
            if (status.libraryChanged) askLibraryChanged(this)
        }
    }

    companion object {
        /** The status line: "Last synced 14:02 · 2 devices", the error, or the newer-app note. */
        fun describe(activity: Activity, s: Sync.Status): String = when {
            s.mode == Sync.Mode.OFF -> activity.getString(R.string.sync_status_off)
            s.running -> activity.getString(R.string.sync_status_running)
            s.message != null -> s.message
            s.newerApp -> activity.getString(R.string.sync_newer_app)
            s.lastSynced == 0L -> activity.getString(R.string.sync_status_never)
            else -> activity.getString(
                R.string.sync_last,
                android.text.format.DateFormat.getTimeFormat(activity).format(java.util.Date(s.lastSynced)),
                activity.resources.getQuantityString(R.plurals.sync_devices, s.devices, s.devices),
            )
        }

        /** The server holds another library: sync with it, or turn sync off. */
        fun askLibraryChanged(activity: Activity) {
            if (activity.isFinishing || activity.isDestroyed) return
            AlertDialog.Builder(activity).setMessage(R.string.sync_library_changed)
                .setPositiveButton(R.string.sync_join) { _, _ -> Sync.joinLibrary() }
                .setNegativeButton(R.string.sync_turn_off) { _, _ ->
                    Sync.turnOff()
                    if (activity is SyncSettingsActivity) activity.off.isChecked = true
                }
                .show()
        }
    }
}
