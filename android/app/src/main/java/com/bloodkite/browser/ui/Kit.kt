package com.bloodkite.browser.ui

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView

/** The colours of the Foundations page of the design. */
class Palette(
    val frame: Int, val surface: Int, val text: Int, val quiet: Int, val line: Int,
    val accent: Int, val onAccent: Int, val selected: Int, val isDark: Boolean,
) {
    companion object {
        private fun of(frame: String, surface: String, text: String, quiet: String, line: String, accent: String, on: String, selected: String, dark: Boolean) =
            Palette(Color.parseColor(frame), Color.parseColor(surface), Color.parseColor(text), Color.parseColor(quiet), Color.parseColor(line),
                Color.parseColor(accent), Color.parseColor(on), Color.parseColor(selected), dark)

        val Light = of("#E9E5EB", "#FCFBFD", "#241A23", "#5F545E", "#CFC6D0", "#8E1231", "#FFFFFF", "#F4DDE2", false)
        val Dark = of("#1E171E", "#2B232B", "#F1EBF0", "#B6A9B4", "#4B3F4A", "#F28CA0", "#2B0A13", "#4C2631", true)
        val Private = of("#14233B", "#1E3150", "#E9EFF8", "#AEBDD3", "#3A5074", "#9CC3F5", "#0C1A30", "#2B4570", true)
    }
}

/** Small builders for the few kinds of view the app is made of. */
class Kit(val context: Context, val colors: Palette) {
    private val density = context.resources.displayMetrics.density

    fun dp(value: Int) = (value * density + 0.5f).toInt()

    fun column(vararg children: View?) = linear(LinearLayout.VERTICAL, children)
    fun row(vararg children: View?) = linear(LinearLayout.HORIZONTAL, children).apply { gravity = Gravity.CENTER_VERTICAL }

    private fun linear(direction: Int, children: Array<out View?>) = LinearLayout(context).apply {
        orientation = direction
        children.forEach { if (it != null) addView(it) }
    }

    fun text(value: CharSequence, size: Float = 16f, color: Int = colors.text, weight: Int = 400, lines: Int = 0) = TextView(context).apply {
        text = value
        setTextSize(TypedValue.COMPLEX_UNIT_SP, size)
        setTextColor(color)
        typeface = font(context, weight)
        if (lines > 0) {
            maxLines = lines
            ellipsize = TextUtils.TruncateAt.END
        }
    }

    fun heading(value: CharSequence) = text(value, 17f, weight = 600).apply { isAccessibilityHeading = true }

    fun icon(id: Int, size: Int = 20, color: Int = colors.quiet) = ImageView(context).apply {
        setImageResource(id)
        imageTintList = ColorStateList.valueOf(color)
        scaleType = ImageView.ScaleType.FIT_CENTER
        layoutParams = LinearLayout.LayoutParams(dp(size), dp(size))
    }

    /** A button that is only an icon, so it needs a name for screen readers. */
    fun iconButton(id: Int, name: String, size: Int = 22, color: Int = colors.text, click: () -> Unit) = icon(id, size, color).apply {
        contentDescription = name
        tooltipText = name
        val space = dp(48 - size) / 2
        setPadding(space, space, space, space)
        layoutParams = LinearLayout.LayoutParams(dp(48), dp(48))
        background = press(null, 10)
        setOnClickListener { click() }
    }

    fun button(label: String, main: Boolean = false, icon: Int? = null, click: () -> Unit): View {
        val color = if (main) colors.onAccent else colors.text
        return row(icon?.let { icon(it, 17, color).apply { (layoutParams as LinearLayout.LayoutParams).marginEnd = dp(8) } },
            text(label, 15f, color, 600, 1)).apply {
            gravity = Gravity.CENTER
            minimumHeight = dp(48)
            setPadding(dp(18), 0, dp(18), 0)
            background = press(shape(if (main) colors.accent else Color.TRANSPARENT, 10, if (main) 0 else colors.quiet), 10)
            contentDescription = label
            accessibilityDelegate = asButton
            setOnClickListener { click() }
        }
    }

    fun shape(fill: Int, radius: Int, stroke: Int = 0, width: Int = 1) = GradientDrawable().apply {
        setColor(fill)
        cornerRadius = dp(radius).toFloat()
        if (stroke != 0) setStroke(dp(width), stroke)
    }

    fun press(under: Drawable?, radius: Int): Drawable =
        RippleDrawable(ColorStateList.valueOf(colors.text and 0x00FFFFFF or 0x26000000), under, shape(Color.WHITE, radius))

    fun line() = View(context).apply {
        setBackgroundColor(colors.line)
        layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 1)
    }

    fun space(height: Int) = View(context).apply { layoutParams = LinearLayout.LayoutParams(1, dp(height)) }

    /** The first letter of a site's name, dashed while its tab sleeps. */
    fun letter(name: String, asleep: Boolean = false, size: Int = 28) =
        text(name.firstOrNull { it.isLetterOrDigit() }?.uppercase() ?: "•", size * 0.54f, if (asleep) colors.quiet else colors.onAccent, 700).apply {
            gravity = Gravity.CENTER
            includeFontPadding = false
            background = if (asleep) GradientDrawable().apply {
                cornerRadius = dp(6).toFloat()
                setStroke(dp(3) / 2, this@Kit.colors.quiet, dp(4).toFloat(), dp(3).toFloat())
            } else shape(colors.accent, 6)
            layoutParams = LinearLayout.LayoutParams(dp(size), dp(size))
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }

    /** A line in a list: something in front, a title, a detail below it and something at the end. */
    fun item(lead: View?, title: CharSequence, detail: CharSequence? = null, end: View? = null, height: Int = 56, click: (() -> Unit)?): LinearLayout {
        lead?.let { (it.layoutParams as LinearLayout.LayoutParams).marginEnd = dp(14) }
        val words = column(text(title, lines = if (detail == null) 2 else 1), detail?.let { text(it, 14f, colors.quiet, lines = 2) })
        return row(lead, words.weight(1f), end).apply {
            minimumHeight = dp(height)
            if (click != null) {
                background = press(null, 10)
                accessibilityDelegate = asButton
                setOnClickListener { click() }
            }
        }
    }

    companion object {
        private val fonts = HashMap<Int, Typeface>()

        fun font(context: Context, weight: Int): Typeface = fonts.getOrPut(weight) {
            Typeface.Builder(context.assets, "atkinson.ttf").setFontVariationSettings("'wght' $weight").setWeight(weight).build()
        }

        val asButton = object : View.AccessibilityDelegate() {
            override fun onInitializeAccessibilityNodeInfo(host: View, info: android.view.accessibility.AccessibilityNodeInfo) {
                super.onInitializeAccessibilityNodeInfo(host, info)
                info.className = "android.widget.Button"
            }
        }
    }
}

fun <T : View> T.weight(value: Float, height: Int = ViewGroup.LayoutParams.WRAP_CONTENT): T = apply { layoutParams = LinearLayout.LayoutParams(0, height, value) }

fun <T : View> T.margins(left: Int = 0, top: Int = 0, right: Int = 0, bottom: Int = 0): T = apply {
    val p = layoutParams as? LinearLayout.LayoutParams
        ?: LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
    val d = resources.displayMetrics.density
    p.setMargins((left * d).toInt(), (top * d).toInt(), (right * d).toInt(), (bottom * d).toInt())
    layoutParams = p
}

fun <T : View> T.fill(): T = apply { layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT) }
