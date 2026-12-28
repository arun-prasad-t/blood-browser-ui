package com.bloodkite.browser.ui

import android.annotation.SuppressLint
import android.content.Context
import android.view.MotionEvent
import android.view.ViewConfiguration
import android.widget.LinearLayout
import kotlin.math.abs

/** A row that can be pushed sideways. What is in it keeps its taps, and long presses that don't move. */
class SwipeRow(context: Context, private val swiped: (toNext: Boolean) -> Unit) : LinearLayout(context) {
    /** Off while someone edits the address: there a drag moves the cursor. */
    var enabled: () -> Boolean = { true }

    private val slop = ViewConfiguration.get(context).scaledTouchSlop * 2
    private val far = 64 * resources.displayMetrics.density
    private var startX = 0f
    private var startY = 0f

    override fun onInterceptTouchEvent(e: MotionEvent): Boolean {
        if (e.actionMasked == MotionEvent.ACTION_DOWN) {
            startX = e.x
            startY = e.y
        }
        return e.actionMasked == MotionEvent.ACTION_MOVE && e.pointerCount == 1 && enabled() &&
            abs(e.x - startX) > slop && abs(e.x - startX) > 2 * abs(e.y - startY)
    }

    @SuppressLint("ClickableViewAccessibility") // The tabs button does the same for those who can't swipe.
    override fun onTouchEvent(e: MotionEvent): Boolean {
        val moved = e.x - startX
        when (e.actionMasked) {
            MotionEvent.ACTION_MOVE -> children { it.translationX = moved / 3 }
            MotionEvent.ACTION_UP -> {
                settle()
                if (abs(moved) > far) swiped((moved < 0) == (layoutDirection == LAYOUT_DIRECTION_LTR))
            }
            MotionEvent.ACTION_CANCEL -> settle()
        }
        return true
    }

    private fun settle() = children { it.animate().translationX(0f).setDuration(120).start() }

    private inline fun children(act: (android.view.View) -> Unit) = (0 until childCount).forEach { act(getChildAt(it)) }
}
