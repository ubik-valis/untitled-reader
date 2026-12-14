package com.ubik.reader.app

import android.app.Activity
import android.app.AlertDialog
import android.content.res.ColorStateList
import android.graphics.Typeface
import android.graphics.drawable.ColorDrawable
import android.os.Bundle
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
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

    private lateinit var look: Look

    /** Set by Connect and Sync now, so the library-changed question follows the user's own tap. */
    private var waitingForResult = false

    override fun onCreate(savedInstanceState: Bundle?) {
        look = Look.current(this)
        useLookTheme(look)
        super.onCreate(savedInstanceState)
        title = getString(R.string.sync)
        val accent = look.accent
        val tint = ColorStateList(arrayOf(intArrayOf(android.R.attr.state_checked), intArrayOf()), intArrayOf(look.accent, look.secondary))

        fun label(textId: Int, field: View) = TextView(this).apply {
            text = getString(textId)
            textSize = 14f
            setTextColor(look.text)
            setPadding(0, dp(16), 0, dp(4))
            labelFor = field.id
        }

        fun field(hintText: String, type: Int) = EditText(this).apply {
            id = View.generateViewId()
            hint = hintText
            inputType = type
            isSingleLine = true
            textSize = 15f
            setTextColor(look.text)
            setHintTextColor(look.secondary)
            minHeight = dp(48)
            setPadding(dp(12), 0, dp(12), 0)
            background = rounded(opaque(look.surfaceRaised), dpf(9), look.separator, dp(1))
        }

        fun button(textId: Int, filled: Boolean, action: () -> Unit) = Button(this).apply {
            text = getString(textId)
            textSize = 15f
            isAllCaps = false
            stateListAnimator = null
            minHeight = dp(48)
            minimumHeight = dp(48)
            setPadding(dp(18), 0, dp(18), 0)
            val r = dpf(9)
            // Faded while it can't be used (Sync now before connecting, both while syncing).
            val color = if (filled) look.onAccent else accent
            setTextColor(ColorStateList(arrayOf(intArrayOf(-android.R.attr.state_enabled), intArrayOf()), intArrayOf(withAlpha(color, 0x80), color)))
            background = pressable(if (filled) rounded(look.accent, r) else rounded(0, r, look.separator, dp(1)), look, r)
            setOnClickListener { action() }
        }

        fun option(textId: Int) = RadioButton(this).apply {
            id = View.generateViewId()
            text = getString(textId)
            textSize = 15f
            setTextColor(look.text)
            buttonTintList = tint
            minHeight = dp(48)
        }

        off = option(R.string.sync_off)
        webdav = option(R.string.sync_webdav)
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
        connect = button(R.string.sync_connect, true) { connect() }
        syncNow = button(R.string.sync_now, false) {
            waitingForResult = true
            Sync.syncSoon()
        }
        fields = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            addView(label(R.string.sync_address, address))
            addView(address)
            addView(TextView(this@SyncSettingsActivity).apply {
                text = getString(R.string.sync_nextcloud_note)
                textSize = 13f
                setTextColor(look.secondary)
                setPadding(0, dp(4), 0, 0)
            })
            addView(label(R.string.sync_user, user))
            addView(user)
            addView(label(R.string.sync_password, password))
            addView(password)
            addView(LinearLayout(this@SyncSettingsActivity).apply {
                orientation = LinearLayout.HORIZONTAL
                setPadding(0, dp(16), 0, 0)
                addView(connect)
                addView(syncNow, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { marginStart = dp(12) })
            })
        }
        statusView = TextView(this).apply {
            textSize = 14f
            setTextColor(look.secondary)
            setPadding(0, dp(16), 0, 0)
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        }
        // Header: back to the library and the screen's title in serif (STYLE.md, "Type").
        val header = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            addView(Button(this@SyncSettingsActivity).apply {
                text = "‹"
                textSize = 22f
                isAllCaps = false
                stateListAnimator = null
                minWidth = dp(48)
                minimumWidth = dp(48)
                minHeight = dp(48)
                minimumHeight = dp(48)
                setPadding(0, 0, 0, 0)
                setTextColor(accent)
                background = pressable(null, look, dpf(24))
                contentDescription = getString(R.string.back)
                setOnClickListener { finish() }
            })
            addView(TextView(this@SyncSettingsActivity).apply {
                text = getString(R.string.sync)
                textSize = 28f
                setTextColor(look.text)
                typeface = Typeface.create(Typeface.SERIF, 600, false)
                isAccessibilityHeading = true
                setPadding(dp(4), 0, 0, 0)
            })
        }
        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(24), dp(8), dp(24), dp(24))
            addView(header)
            addView(TextView(this@SyncSettingsActivity).apply {
                text = getString(R.string.sync_explain)
                textSize = 15f
                setTextColor(look.text)
                setPadding(0, dp(12), 0, dp(8))
            })
            addView(choice)
            addView(fields)
            addView(statusView)
        }
        val scroll = ScrollView(this).apply {
            clipToPadding = false
            background = ColorDrawable(look.surface)
            addView(column, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        }
        val root = FrameLayout(this).apply {
            background = ColorDrawable(look.background)
            addView(scroll)
        }
        setContentView(root)
        edgeToEdge(!look.dark)
        root.onInsets(ime = true) { l, t, r, b -> scroll.setPadding(l, t, r, b) }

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
                .showIn(Look.current(activity))
        }
    }
}
