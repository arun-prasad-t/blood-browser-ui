package com.bloodkite.browser.page

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.text.InputType
import android.view.GestureDetector
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.OverScroller
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * Shows a page the engine drew. The page is cut into tiles, one below the other, and only those near the screen
 * are kept. Scrolling moves pictures that are already here, so it stays smooth while the engine works.
 */
@SuppressLint("ViewConstructor")
class FastView(context: Context, private val source: Source) : View(context) {
    interface Source {
        /** Draw the tile and hand it to [setTile]. */
        fun wantTile(index: Int)
        fun onTap(x: Float, y: Float)
        fun onHold(x: Float, y: Float)
        fun onScrolled(settled: Boolean)
        fun onDrag(x: Float, y: Float, dx: Float, dy: Float)
        fun onType(text: String)
        fun onKey(key: String, code: Int, text: String?)
        fun onResized()
    }

    private class Tile(var bitmap: Bitmap?, var stale: Boolean, var asked: Boolean)

    private val tiles = HashMap<Int, Tile>()
    private val scroller = OverScroller(context)
    private val paint = Paint(Paint.FILTER_BITMAP_FLAG)
    private val mark = Paint().apply { color = 0x66F2B200 }
    private val current = Paint().apply { color = 0x99E07000.toInt() }
    private val bar = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = 0x66808080 }
    private val from = Rect()
    private val to = RectF()

    /** Screen pixels in one CSS pixel. */
    var scale = resources.displayMetrics.density
    var pageWidth = 0f
        private set
    var pageHeight = 0f
        private set
    var pageColor = Color.WHITE
        set(value) {
            field = value
            invalidate()
        }

    /** Words found on the page, in CSS pixels from its top left corner. */
    var marks: List<RectF> = emptyList()
    var currentMark = -1

    var editing = false
        private set
    private var editorType = InputType.TYPE_CLASS_TEXT

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        // The engine's own accessibility tree isn't connected yet. Say at least what this is.
        contentDescription = "Page in fast mode"
    }

    val cssX get() = scrollX / scale
    val cssY get() = scrollY / scale
    val cssWidth get() = width / scale
    val cssHeight get() = height / scale

    private val maxX get() = max(0, (pageWidth * scale).roundToInt() - width)
    private val maxY get() = max(0, (pageHeight * scale).roundToInt() - height)

    /** A page no taller than the screen scrolls something inside itself, if anything. */
    private val scrollsInside get() = maxY < scale * 2

    fun setPageSize(w: Float, h: Float) {
        if (w == pageWidth && h == pageHeight) return
        pageWidth = w
        pageHeight = h
        val last = ((h - 0.01f) / TILE).toInt()
        tiles.keys.filter { it > last }.forEach(::drop)
        // The last tile ends where the page ends, so its picture has another height now.
        tiles.values.forEach { it.stale = true }
        scrollTo(scrollX.coerceIn(0, maxX), scrollY.coerceIn(0, maxY))
        invalidate()
    }

    /** The page changed. Old pictures stay until new ones come. */
    fun refresh() {
        tiles.values.forEach { it.stale = true }
        invalidate()
    }

    fun clear() {
        scroller.abortAnimation()
        tiles.keys.toList().forEach(::drop)
        marks = emptyList()
        scrollTo(0, 0)
        invalidate()
    }

    fun setTile(index: Int, bitmap: Bitmap?) {
        val tile = tiles[index] ?: return bitmap?.recycle() ?: Unit
        tile.asked = false
        if (bitmap == null) return
        tile.bitmap = bitmap
        invalidate()
    }

    private fun drop(index: Int) {
        tiles.remove(index)
    }

    /** Memory held by pictures of the page. */
    val pictureBytes get() = tiles.values.sumOf { it.bitmap?.allocationByteCount?.toLong() ?: 0 }

    fun scrollToCss(x: Float, y: Float, smooth: Boolean = false) {
        val tx = (x * scale).roundToInt().coerceIn(0, maxX)
        val ty = (y * scale).roundToInt().coerceIn(0, maxY)
        scroller.abortAnimation()
        if (smooth) {
            scroller.startScroll(scrollX, scrollY, tx - scrollX, ty - scrollY)
            postInvalidateOnAnimation()
        } else {
            scrollTo(tx, ty)
        }
    }

    override fun onSizeChanged(w: Int, h: Int, oldW: Int, oldH: Int) = source.onResized()

    override fun onDraw(canvas: Canvas) {
        canvas.drawColor(pageColor)
        if (pageHeight <= 0f || height == 0) return
        val side = TILE * scale
        val last = ((pageHeight - 0.01f) / TILE).toInt()
        val first = (scrollY / side).toInt().coerceIn(0, last)
        val end = ((scrollY + height) / side).toInt().coerceIn(first, last)
        val keep = max(0, first - 1)..min(last, end + 1)
        // What is on the screen first, then one tile more on each side.
        for (i in (first..end) + keep.filter { it < first || it > end }) {
            val tile = tiles.getOrPut(i) { Tile(null, stale = true, asked = false) }
            if (tile.stale && !tile.asked) {
                tile.stale = false
                tile.asked = true
                source.wantTile(i)
            }
        }
        for (i in first..end) {
            val bitmap = tiles[i]?.bitmap ?: continue
            val top = i * side
            from.set(0, 0, bitmap.width, bitmap.height)
            to.set(0f, top, max(pageWidth * scale, width.toFloat()), min(top + side, pageHeight * scale))
            canvas.drawBitmap(bitmap, from, to, paint)
        }
        tiles.keys.filter { it !in keep }.forEach(::drop)
        marks.forEachIndexed { i, r ->
            if (r.bottom * scale > scrollY && r.top * scale < scrollY + height) {
                canvas.drawRect(r.left * scale, r.top * scale, r.right * scale, r.bottom * scale, if (i == currentMark) current else mark)
            }
        }
        if (!scroller.isFinished && maxY > 0) {
            val length = max(48 * scale, height.toFloat() * height / (maxY + height))
            val y = scrollY + (height - length) * scrollY / maxY
            canvas.drawRoundRect(scrollX + width - 6 * scale, y, scrollX + width - 2 * scale, y + length, 2 * scale, 2 * scale, bar)
        }
    }

    override fun computeScroll() {
        if (!scroller.computeScrollOffset()) return
        scrollTo(scroller.currX.coerceIn(0, maxX), scroller.currY.coerceIn(0, maxY))
        source.onScrolled(scroller.isFinished)
        postInvalidateOnAnimation()
    }

    private val gestures = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        override fun onDown(e: MotionEvent): Boolean {
            scroller.abortAnimation()
            return true
        }

        override fun onSingleTapUp(e: MotionEvent): Boolean {
            performClick()
            source.onTap((scrollX + e.x) / scale, (scrollY + e.y) / scale)
            return true
        }

        override fun onLongPress(e: MotionEvent) = source.onHold((scrollX + e.x) / scale, (scrollY + e.y) / scale)

        override fun onScroll(start: MotionEvent?, e: MotionEvent, dx: Float, dy: Float): Boolean {
            if (scrollsInside) {
                source.onDrag(e.x / scale, e.y / scale, dx / scale, dy / scale)
            } else {
                scrollTo((scrollX + dx.roundToInt()).coerceIn(0, maxX), (scrollY + dy.roundToInt()).coerceIn(0, maxY))
                source.onScrolled(false)
            }
            return true
        }

        override fun onFling(start: MotionEvent?, e: MotionEvent, vx: Float, vy: Float): Boolean {
            if (scrollsInside) return true
            scroller.fling(scrollX, scrollY, -vx.toInt(), -vy.toInt(), 0, maxX, 0, maxY)
            postInvalidateOnAnimation()
            return true
        }
    })

    init {
        // Nothing here answers to a double tap, and waiting for one would swallow the second of two quick taps.
        gestures.setOnDoubleTapListener(null)
    }

    @SuppressLint("ClickableViewAccessibility") // performClick runs in onSingleTapUp.
    override fun onTouchEvent(event: MotionEvent): Boolean {
        val handled = gestures.onTouchEvent(event)
        if (event.actionMasked == MotionEvent.ACTION_UP && scroller.isFinished) source.onScrolled(true)
        return handled
    }

    override fun canScrollVertically(direction: Int) = if (direction < 0) scrollY > 0 else scrollY < maxY

    // Typing

    fun startEditing(type: String) {
        editorType = when (type) {
            "email" -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS
            "url" -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
            "number" -> InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_DECIMAL or InputType.TYPE_NUMBER_FLAG_SIGNED
            "tel" -> InputType.TYPE_CLASS_PHONE
            "textarea" -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE
            else -> InputType.TYPE_CLASS_TEXT
        }
        editing = true
        requestFocus()
        val keyboard = context.getSystemService(InputMethodManager::class.java)
        keyboard.restartInput(this)
        keyboard.showSoftInput(this, 0)
    }

    fun stopEditing() {
        if (!editing) return
        editing = false
        context.getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(windowToken, 0)
    }

    override fun onCheckIsTextEditor() = editing

    override fun onCreateInputConnection(info: EditorInfo): InputConnection? {
        if (!editing) return null
        info.inputType = editorType
        info.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN or
            if (editorType and InputType.TYPE_TEXT_FLAG_MULTI_LINE != 0) EditorInfo.IME_ACTION_NONE else EditorInfo.IME_ACTION_GO
        return Typing()
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        if (!editing) return super.onKeyDown(keyCode, event)
        when (keyCode) {
            KeyEvent.KEYCODE_DEL -> source.onKey("Backspace", 8, null)
            KeyEvent.KEYCODE_FORWARD_DEL -> source.onKey("Delete", 46, null)
            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> source.onKey("Enter", 13, "\r")
            KeyEvent.KEYCODE_TAB -> source.onKey("Tab", 9, null)
            KeyEvent.KEYCODE_DPAD_LEFT -> source.onKey("ArrowLeft", 37, null)
            KeyEvent.KEYCODE_DPAD_RIGHT -> source.onKey("ArrowRight", 39, null)
            else -> {
                val c = event.unicodeChar
                if (c == 0 || event.isCtrlPressed) return super.onKeyDown(keyCode, event)
                source.onType(String(Character.toChars(c)))
            }
        }
        return true
    }

    /** Keyboards rewrite the word being typed. Only the part that changed goes to the page. */
    private inner class Typing : BaseInputConnection(this, false) {
        private var composing = ""

        private fun replace(text: String) {
            val same = composing.commonPrefixWith(text).length
            repeat(composing.codePointCount(same, composing.length)) { source.onKey("Backspace", 8, null) }
            if (text.length > same) source.onType(text.substring(same))
        }

        override fun setComposingText(text: CharSequence, position: Int): Boolean {
            replace(text.toString())
            composing = text.toString()
            return true
        }

        override fun commitText(text: CharSequence, position: Int): Boolean {
            if (text.toString() == "\n") {
                composing = ""
                source.onKey("Enter", 13, "\r")
                return true
            }
            replace(text.toString())
            composing = ""
            return true
        }

        override fun finishComposingText(): Boolean {
            composing = ""
            return true
        }

        override fun deleteSurroundingText(before: Int, after: Int): Boolean {
            repeat(before) { source.onKey("Backspace", 8, null) }
            repeat(after) { source.onKey("Delete", 46, null) }
            return true
        }

        override fun performEditorAction(action: Int): Boolean {
            source.onKey("Enter", 13, "\r")
            return true
        }
    }

    companion object {
        /** Height of a tile in CSS pixels. */
        const val TILE = 512f
    }
}
