package com.ubik.reader.app

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Matrix
import android.graphics.Outline
import android.graphics.Paint
import android.graphics.Typeface
import android.os.Handler
import android.os.Looper
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import android.text.TextUtils
import android.util.LruCache
import android.view.View
import android.view.ViewOutlineProvider
import java.util.concurrent.Executors

/**
 * Book covers: the book's own picture (`cover` in the book info, its bytes from the core),
 * else the plain cover from design/STYLE.md, the title in serif on one of six muted colours.
 */
object Covers {
    /** The plain covers' colours and title colour (STYLE.md, "Shapes and spacing"). */
    private val PLAIN = intArrayOf(
        Color.parseColor("#8c3b2e"), Color.parseColor("#3d5a6c"), Color.parseColor("#5b6b3a"),
        Color.parseColor("#b07a2a"), Color.parseColor("#6b4a6e"), Color.parseColor("#2b3a55"),
    )
    val PLAIN_TITLE = Color.parseColor("#fbf8f2")

    /** The same colour for a title on every device: the sum of its UTF-8 bytes, modulo 6. */
    fun plainColor(title: String): Int {
        val sum = title.toByteArray(Charsets.UTF_8).sumOf { it.toInt() and 0xff }
        return PLAIN[sum % PLAIN.size]
    }

    private val cache = object : LruCache<String, Bitmap>(16 * 1024) {
        override fun sizeOf(key: String, value: Bitmap) = value.byteCount / 1024
    }
    private val missing = HashSet<String>()
    private val worker = Executors.newSingleThreadExecutor { Thread(it, "covers").apply { isDaemon = true } }
    private val main = Handler(Looper.getMainLooper())

    /** A cover already decoded, or null. */
    fun cached(key: String): Bitmap? = cache.get(key)

    /** Whether the book is known to have no usable cover picture. */
    fun isMissing(key: String) = synchronized(missing) { key in missing }

    /**
     * The cover of the book at [path], about [width] pixels wide; [done] runs on the main thread.
     * Read from [thumb] when an earlier launch made it, otherwise from the book, then kept there.
     */
    fun load(key: String, path: String, thumb: String, width: Int, done: (Bitmap?) -> Unit) {
        cache.get(key)?.let { return done(it) }
        if (isMissing(key)) return done(null)
        worker.execute {
            val bitmap = runCatching { kept(thumb) ?: decode(path, width)?.also { keep(it, thumb) } }.getOrNull()
            if (bitmap != null) cache.put(key, bitmap) else synchronized(missing) { missing += key }
            main.post { done(bitmap) }
        }
    }

    private fun kept(thumb: String): Bitmap? = java.io.File(thumb).takeIf { it.isFile }?.let { BitmapFactory.decodeFile(it.path) }

    /** Kept small (the size it is shown at), written to a new file and then moved, so it is never half written. */
    private fun keep(bitmap: Bitmap, thumb: String) {
        val file = java.io.File(thumb)
        file.parentFile?.mkdirs()
        val tmp = java.io.File(file.path + ".tmp")
        runCatching {
            tmp.outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
            if (!tmp.renameTo(file)) tmp.delete()
        }.onFailure { tmp.delete() }
    }

    private fun decode(path: String, width: Int): Bitmap? {
        val bytes = Book.open(path).use { b -> b.cover?.let { b.resource(it)?.first } } ?: return null
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
        var sample = 1
        while (bounds.outWidth / (sample * 2) >= width) sample *= 2
        return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = sample })
    }

    /** The cover's average colour, for the Glass look's background. */
    fun averageColor(bitmap: Bitmap): Int = Bitmap.createScaledBitmap(bitmap, 1, 1, true).getPixel(0, 0) or 0xff000000.toInt()
}

/**
 * One cover at 2:3 with rounded corners (4 dp) and a soft shadow. Screen readers skip it: the
 * book's cell says the title.
 */
class CoverView(context: Context, private val title: String, dark: Boolean) : View(context) {
    var bitmap: Bitmap? = null
        set(value) {
            field = value
            invalidate()
        }

    private val radius = context.dpf(4)
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    private val matrix = Matrix()
    private val textPaint = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Covers.PLAIN_TITLE
        typeface = Typeface.create(Typeface.SERIF, 600, false)
    }
    private var layout: StaticLayout? = null

    init {
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        outlineProvider = object : ViewOutlineProvider() {
            override fun getOutline(view: View, outline: Outline) = outline.setRoundRect(0, 0, view.width, view.height, radius)
        }
        clipToOutline = true
        elevation = context.dpf(6)
        val shadow = if (dark) Color.argb(115, 0, 0, 0) else Color.argb(46, 0x2b, 0x26, 0x20)
        outlineAmbientShadowColor = shadow
        outlineSpotShadowColor = shadow
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val w = MeasureSpec.getSize(widthMeasureSpec)
        setMeasuredDimension(w, w * 3 / 2)
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        layout = null
    }

    override fun onDraw(canvas: Canvas) {
        val b = bitmap
        if (b != null) {
            // Fill the 2:3 frame, cutting off what sticks out (centre crop).
            val scale = maxOf(width.toFloat() / b.width, height.toFloat() / b.height)
            matrix.setScale(scale, scale)
            matrix.postTranslate((width - b.width * scale) / 2f, (height - b.height * scale) / 2f)
            canvas.drawBitmap(b, matrix, paint)
            return
        }
        canvas.drawColor(Covers.plainColor(title))
        val pad = width * 0.12f
        val inner = (width - 2 * pad).toInt()
        if (inner <= 0) return
        val l = layout ?: run {
            textPaint.textSize = width / 8f
            StaticLayout.Builder.obtain(title, 0, title.length, textPaint, inner)
                .setAlignment(Layout.Alignment.ALIGN_CENTER)
                .setMaxLines(6)
                .setEllipsize(TextUtils.TruncateAt.END)
                .build()
                .also { layout = it }
        }
        canvas.save()
        canvas.translate(pad, maxOf(pad, height * 0.22f))
        l.draw(canvas)
        canvas.restore()
    }
}
