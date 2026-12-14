package com.ubik.reader.app

import android.app.Activity
import android.app.AlertDialog
import android.app.UiModeManager
import android.content.Context
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ColorFilter
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.RadialGradient
import android.graphics.Shader
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.os.Build
import android.provider.Settings
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.accessibility.AccessibilityNodeInfo
import com.ubik.reader.core.Core
import org.json.JSONArray

/**
 * One of the app's four looks ("Paper & Shelf", design/STYLE.md): the colours of the library,
 * the settings and the reader's bars. The colours come from the core (`Core.looksJson`).
 */
data class Look(
    val key: String,
    val label: String,
    val dark: Boolean,
    val glass: Boolean,
    /** The page theme books open in with this look, until someone picks another. */
    val page: ReadingSettings.Theme,
    val background: Int,
    val surface: Int,
    val surfaceRaised: Int,
    val selected: Int,
    val text: Int,
    val secondary: Int,
    val accent: Int,
    val onAccent: Int,
    val separator: Int,
    val track: Int,
    val positive: Int,
) {
    /** Radii in dp (STYLE.md, "Shapes and spacing"). */
    val sheetRadius get() = if (glass) 22 else 14

    companion object {
        /** The stored choice that follows the system's light or dark mode. */
        const val AUTOMATIC = "automatic"
        private const val PREF = "appearance"

        /** "#rrggbb" or "#rrggbbaa" (alpha last) as Android's ARGB. */
        fun color(hex: String): Int =
            if (hex.length == 9) Color.parseColor("#" + hex.substring(7, 9) + hex.substring(1, 7)) else Color.parseColor(hex)

        val all: List<Look> by lazy {
            val a = JSONArray(Core.looksJson() ?: "[]")
            (0 until a.length()).map { i ->
                val o = a.getJSONObject(i)
                fun c(k: String) = color(o.getString(k))
                Look(
                    o.getString("key"), o.getString("label"), o.optBoolean("dark"), o.optBoolean("glass"),
                    ReadingSettings.Theme.entries.firstOrNull { it.key == o.optString("page") } ?: ReadingSettings.Theme.SEPIA,
                    c("background"), c("surface"), c("surfaceRaised"), c("selected"), c("text"), c("secondary"),
                    c("accent"), c("onAccent"), c("separator"), c("track"), c("positive"),
                )
            }
        }

        fun byKey(key: String): Look = all.firstOrNull { it.key == key } ?: all.first()

        /** The stored Appearance choice: [AUTOMATIC] or a look's key. */
        fun choice(context: Context): String =
            prefs(context).getString(PREF, AUTOMATIC)?.takeIf { it == AUTOMATIC || all.any { l -> l.key == it } } ?: AUTOMATIC

        fun setChoice(context: Context, choice: String) {
            prefs(context).edit().putString(PREF, choice).apply()
        }

        /** The look to draw now: Automatic follows the system, Glass falls back to Paper with high contrast on. */
        fun current(context: Context): Look {
            val choice = choice(context)
            val dark = context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
            val look = byKey(if (choice == AUTOMATIC) (if (dark) "night" else "paper") else choice)
            return if (look.glass && highContrast(context)) byKey("paper") else look
        }

        /** High-contrast text (all versions) or the system's contrast setting above standard (Android 14+). */
        private fun highContrast(context: Context): Boolean {
            val text = runCatching { Settings.Secure.getInt(context.contentResolver, "high_text_contrast_enabled", 0) == 1 }.getOrDefault(false)
            val ui = Build.VERSION.SDK_INT >= 34 && (context.getSystemService(UiModeManager::class.java)?.contrast ?: 0f) > 0f
            return text || ui
        }

        private fun prefs(context: Context) = context.getSharedPreferences("reader", Context.MODE_PRIVATE)
    }
}

/** The system theme (dialogs, text fields) that matches [look]: light or dark. Call before super.onCreate. */
fun Activity.useLookTheme(look: Look) = setTheme(if (look.dark) R.style.LookDark else R.style.LookLight)

fun Context.dp(v: Int) = (v * resources.displayMetrics.density).toInt()

fun Context.dpf(v: Int) = v * resources.displayMetrics.density

/** [color] without its see-through part, for things that must stay readable over anything. */
fun opaque(color: Int) = color or 0xff000000.toInt()

fun withAlpha(color: Int, alpha: Int) = (color and 0x00ffffff) or (alpha shl 24)

fun rounded(color: Int, radius: Float, stroke: Int = 0, strokeWidth: Int = 0) = GradientDrawable().apply {
    setColor(color)
    cornerRadius = radius
    if (strokeWidth > 0) setStroke(strokeWidth, stroke)
}

/** [background] with the system's touch ripple in the look's accent. */
fun pressable(background: Drawable?, look: Look, radius: Float): Drawable =
    RippleDrawable(ColorStateList.valueOf(withAlpha(look.accent, 0x33)), background, rounded(Color.WHITE, radius))

/**
 * Edge to edge: the app draws behind the status and navigation bars and pads its own content
 * with [onInsets]. [lightBackground] picks dark or light icons for the system bars.
 */
@Suppress("DEPRECATION")
fun Activity.edgeToEdge(lightBackground: Boolean) {
    if (Build.VERSION.SDK_INT >= 30) {
        window.setDecorFitsSystemWindows(false)
    } else {
        window.decorView.systemUiVisibility = window.decorView.systemUiVisibility or
            View.SYSTEM_UI_FLAG_LAYOUT_STABLE or View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
    }
    window.statusBarColor = Color.TRANSPARENT
    window.navigationBarColor = Color.TRANSPARENT
    window.isNavigationBarContrastEnforced = false
    lightSystemBars(lightBackground)
}

@Suppress("DEPRECATION")
fun Activity.lightSystemBars(light: Boolean) {
    if (Build.VERSION.SDK_INT >= 30) {
        val mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
        window.insetsController?.setSystemBarsAppearance(if (light) mask else 0, mask)
    } else {
        val flags = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR or View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
        val v = window.decorView
        v.systemUiVisibility = if (light) v.systemUiVisibility or flags else v.systemUiVisibility and flags.inv()
    }
}

/** Calls [block] with the space the system bars, cutouts and (with [ime]) the keyboard take. */
@Suppress("DEPRECATION")
fun View.onInsets(ime: Boolean = false, block: (left: Int, top: Int, right: Int, bottom: Int) -> Unit) {
    setOnApplyWindowInsetsListener { _, insets ->
        if (Build.VERSION.SDK_INT >= 30) {
            var types = WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()
            if (ime) types = types or WindowInsets.Type.ime()
            val i = insets.getInsets(types)
            block(i.left, i.top, i.right, i.bottom)
        } else {
            block(insets.systemWindowInsetLeft, insets.systemWindowInsetTop, insets.systemWindowInsetRight, insets.systemWindowInsetBottom)
        }
        insets
    }
}

/** Tells screen readers that [view] is one choice of a group, and whether it is the chosen one. */
fun View.announceAsChoice(checked: () -> Boolean) {
    accessibilityDelegate = object : View.AccessibilityDelegate() {
        override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
            super.onInitializeAccessibilityNodeInfo(host, info)
            info.className = android.widget.RadioButton::class.java.name
            info.isCheckable = true
            info.isChecked = checked()
        }
    }
}

/** Shows the dialog with its buttons in the look's accent. */
fun AlertDialog.Builder.showIn(look: Look): AlertDialog {
    val d = create()
    d.setOnShowListener {
        for (b in intArrayOf(AlertDialog.BUTTON_POSITIVE, AlertDialog.BUTTON_NEGATIVE, AlertDialog.BUTTON_NEUTRAL)) {
            d.getButton(b)?.setTextColor(look.accent)
        }
    }
    d.show()
    return d
}

/** The Appearance choice: Automatic, then the four looks. [changed] runs after a new choice. */
fun Activity.showAppearance(look: Look, changed: () -> Unit) {
    val keys = listOf(Look.AUTOMATIC) + Look.all.map { it.key }
    val labels = listOf(getString(R.string.appearance_automatic)) + Look.all.map { it.label }
    val current = keys.indexOf(Look.choice(this)).coerceAtLeast(0)
    AlertDialog.Builder(this).setTitle(R.string.appearance)
        .setSingleChoiceItems(labels.toTypedArray(), current) { d, i ->
            d.dismiss()
            if (i != current) {
                Look.setChoice(this, keys[i])
                changed()
            }
        }
        .setNegativeButton(R.string.cancel, null)
        .showIn(look)
}

/**
 * The Glass look's background on Android, which has no blur behind windows: the look's
 * background with soft blobs of the current book's cover colour (STYLE.md, "Four looks").
 */
class GlassBackground(private val base: Int, blobColor: Int) : Drawable() {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)

    var blobColor: Int = blobColor
        set(value) {
            field = value
            invalidateSelf()
        }

    override fun draw(canvas: Canvas) {
        canvas.drawColor(base)
        val w = bounds.width().toFloat()
        val h = bounds.height().toFloat()
        val r = maxOf(w, h)
        blob(canvas, bounds.left + w * 0.12f, bounds.top + h * 0.10f, r * 0.55f, 0x99)
        blob(canvas, bounds.left + w * 0.92f, bounds.top + h * 0.42f, r * 0.45f, 0x70)
        blob(canvas, bounds.left + w * 0.30f, bounds.top + h * 0.95f, r * 0.50f, 0x60)
    }

    private fun blob(canvas: Canvas, x: Float, y: Float, radius: Float, alpha: Int) {
        if (radius <= 0f) return
        paint.shader = RadialGradient(x, y, radius, withAlpha(blobColor, alpha), withAlpha(blobColor, 0), Shader.TileMode.CLAMP)
        canvas.drawCircle(x, y, radius, paint)
    }

    override fun setAlpha(alpha: Int) {}

    override fun setColorFilter(colorFilter: ColorFilter?) {}

    @Deprecated("Deprecated in Java")
    override fun getOpacity() = PixelFormat.OPAQUE
}
