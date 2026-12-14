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
import android.widget.ProgressBar
import android.widget.RadioButton
import android.widget.RadioGroup
import android.widget.ScrollView
import android.widget.TextView

/**
 * The "Sync" screen (docs/SYNC.md): off, or a WebDAV server picked from the core's providers
 * (Nextcloud, MagentaCLOUD, …, "Other WebDAV server"). Connect tests the place before saving it.
 * No folder choice on Android: a folder picked through the system is not a path the core can use.
 */
class SyncSettingsActivity : Activity(), Sync.Listener {
    private lateinit var off: RadioButton
    private lateinit var webdav: RadioButton
    private lateinit var fields: LinearLayout
    private lateinit var providerButton: Button
    private lateinit var serverLabel: TextView
    private lateinit var serverField: EditText
    private lateinit var addressLabel: TextView
    private lateinit var address: EditText
    private lateinit var userLabel: TextView
    private lateinit var helpView: TextView
    private lateinit var problemView: TextView
    private lateinit var progressView: ProgressBar
    private lateinit var user: EditText
    private lateinit var password: EditText
    private lateinit var connect: Button
    private lateinit var syncNow: Button
    private lateinit var statusView: TextView

    private lateinit var look: Look

    /** The provider shown; saved only when Connect works. */
    private lateinit var chosen: Sync.Preset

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
        serverField = field(getString(R.string.sync_server_hint), InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI)
        user = field("", InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS)
        password = field("", InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD)
        user.setAutofillHints(View.AUTOFILL_HINT_USERNAME)
        password.setAutofillHints(View.AUTOFILL_HINT_PASSWORD)
        // The provider: looks like a field, opens the list (shown in the look's colours).
        providerButton = Button(this).apply {
            id = View.generateViewId()
            textSize = 15f
            isAllCaps = false
            stateListAnimator = null
            gravity = Gravity.CENTER_VERTICAL or Gravity.START
            minHeight = dp(48)
            minimumHeight = dp(48)
            setPadding(dp(12), 0, dp(12), 0)
            setTextColor(look.text)
            background = pressable(rounded(opaque(look.surfaceRaised), dpf(9), look.separator, dp(1)), look, dpf(9))
            setOnClickListener { pickProvider() }
        }
        serverLabel = label(R.string.sync_server, serverField)
        addressLabel = label(R.string.sync_address, address)
        userLabel = label(R.string.sync_user, user)
        helpView = TextView(this).apply {
            textSize = 13f
            setTextColor(look.secondary)
            setPadding(0, dp(6), 0, 0)
        }
        // A failed connection test, next to the fields; nothing is saved then.
        problemView = TextView(this).apply {
            textSize = 14f
            setTextColor(look.text)
            setPadding(0, dp(12), 0, 0)
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_ASSERTIVE
            visibility = View.GONE
        }
        progressView = ProgressBar(this).apply {
            isIndeterminate = true
            indeterminateTintList = ColorStateList.valueOf(look.accent)
            contentDescription = getString(R.string.sync_checking)
            visibility = View.GONE
        }
        connect = button(R.string.sync_connect, true) { connect() }
        syncNow = button(R.string.sync_now, false) {
            waitingForResult = true
            Sync.syncSoon()
        }
        fields = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            addView(label(R.string.sync_provider, providerButton))
            addView(providerButton)
            addView(serverLabel)
            addView(serverField)
            addView(addressLabel)
            addView(address)
            addView(userLabel)
            addView(user)
            addView(label(R.string.sync_password, password))
            addView(password)
            addView(helpView)
            addView(problemView)
            addView(LinearLayout(this@SyncSettingsActivity).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                setPadding(0, dp(16), 0, 0)
                addView(connect)
                addView(syncNow, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { marginStart = dp(12) })
                addView(progressView, LinearLayout.LayoutParams(dp(32), dp(32)).apply { marginStart = dp(12) })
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

        chosen = Sync.presets.firstOrNull { it.id == Sync.provider } ?: Sync.presets.last()
        if (chosen.id == Sync.OTHER) address.setText(Sync.address) else serverField.setText(Sync.server)
        user.setText(Sync.user)
        showProvider()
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

    private fun pickProvider() {
        val presets = Sync.presets
        AlertDialog.Builder(this).setTitle(R.string.sync_provider)
            .setSingleChoiceItems(presets.map { it.name }.toTypedArray(), presets.indexOf(chosen)) { d, which ->
                chosen = presets[which]
                showProvider()
                showProblem(null)
                d.dismiss()
            }
            .setNegativeButton(R.string.cancel, null)
            .showIn(look)
    }

    /** The fields this provider needs: the server only when it has none of its own, the full address for "Other". */
    private fun showProvider() {
        val other = chosen.id == Sync.OTHER
        val server = chosen.needsServer && !other
        providerButton.text = chosen.name
        providerButton.contentDescription = getString(R.string.sync_provider_chosen, chosen.name)
        for (v in listOf(serverLabel, serverField)) v.visibility = if (server) View.VISIBLE else View.GONE
        for (v in listOf(addressLabel, address)) v.visibility = if (other) View.VISIBLE else View.GONE
        userLabel.text = chosen.userLabel.ifEmpty { getString(R.string.sync_user) }
        helpView.text = chosen.help
        helpView.visibility = if (chosen.help.isEmpty()) View.GONE else View.VISIBLE
    }

    private fun showProblem(text: String?) {
        problemView.text = text ?: ""
        problemView.visibility = if (text.isNullOrEmpty()) View.GONE else View.VISIBLE
    }

    /** Works out the address, then tests it; Sync saves and syncs only when the test works. */
    private fun connect() {
        val other = chosen.id == Sync.OTHER
        val typed = (if (other) address else serverField).text.toString()
        val a = Sync.presetAddress(chosen.id, typed, user.text.toString())
        if (a.address == null) {
            showProblem(a.message)
            val focus = when {
                other -> address
                chosen.needsServer && (typed.isBlank() || user.text.isNotBlank()) -> serverField
                else -> user
            }
            focus.requestFocus()
            return
        }
        showProblem(null)
        waitingForResult = true
        Sync.connect(chosen.id, if (other) "" else typed, a.address, user.text.toString(), password.text.toString()) { saved ->
            // After a rotation this screen is gone; the new one reads the outcome from the status.
            if (!isDestroyed) {
                if (saved) {
                    password.text.clear()
                    if (Sync.hasPassword) password.hint = getString(R.string.sync_password_saved)
                } else {
                    waitingForResult = false
                }
                showFields()
            }
        }
        statusChanged(Sync.status)
    }

    override fun statusChanged(status: Sync.Status) {
        val others = if (status.mode == Sync.Mode.WEBDAV) Sync.otherDevices() else ""
        statusView.text = if (others.isEmpty()) describe(this, status) else describe(this, status) + "\n" + others
        showProblem(status.problem)
        progressView.visibility = if (status.checking || status.running) View.VISIBLE else View.GONE
        syncNow.isEnabled = status.mode == Sync.Mode.WEBDAV && !status.running && !status.checking
        connect.isEnabled = !status.running && !status.checking
        if (!status.running && waitingForResult) {
            waitingForResult = false
            if (status.libraryChanged) askLibraryChanged(this)
        }
    }

    companion object {
        /** The status line: "Last synced 14:02 · 2 devices", the error, or the newer-app note. */
        fun describe(activity: Activity, s: Sync.Status): String = when {
            s.checking -> activity.getString(R.string.sync_checking)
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
