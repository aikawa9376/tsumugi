package io.github.aikawa9376.tsumugi.android

import android.content.Context
import android.graphics.Typeface
import android.text.ParcelableSpan
import android.text.SpannableStringBuilder
import android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE
import android.text.style.BackgroundColorSpan
import android.text.style.ForegroundColorSpan
import android.text.style.LeadingMarginSpan
import android.text.style.QuoteSpan
import android.text.style.RelativeSizeSpan
import android.text.style.StrikethroughSpan
import android.text.style.StyleSpan
import android.text.style.TypefaceSpan
import android.text.style.UnderlineSpan
import kotlin.math.roundToInt

internal fun widgetText(context: Context, lines: List<WidgetLine>, singleView: Boolean = false): CharSequence =
    SpannableStringBuilder().apply {
        fun dp(value: Int) = (value * context.resources.displayMetrics.density).roundToInt()
        fun decorate(start: Int, style: ParcelableSpan) {
            if (length > start) setSpan(style, start, length, SPAN_EXCLUSIVE_EXCLUSIVE)
        }
        fun code(start: Int, highlight: Boolean) {
            decorate(start, TypefaceSpan("monospace"))
            decorate(start, RelativeSizeSpan(0.92f))
            if (highlight) decorate(start, BackgroundColorSpan(context.getColor(R.color.widget_code_bg)))
        }
        for ((index, line) in lines.withIndex()) {
            if (index > 0) append('\n')
            val start = length
            for (part in line.parts) {
                val at = length
                append(part.text)
                val style = when {
                    part.bold && part.italic -> Typeface.BOLD_ITALIC
                    part.bold -> Typeface.BOLD
                    part.italic -> Typeface.ITALIC
                    else -> Typeface.NORMAL
                }
                if (style != Typeface.NORMAL) decorate(at, StyleSpan(style))
                if (part.strike) decorate(at, StrikethroughSpan())
                if (part.code) code(at, true)
                if (part.link != null) {
                    decorate(at, ForegroundColorSpan(context.getColor(R.color.widget_link)))
                    decorate(at, UnderlineSpan())
                }
            }
            if (line.heading > 0) {
                decorate(start, StyleSpan(Typeface.BOLD))
                decorate(start, RelativeSizeSpan(when (line.heading) {
                    1 -> 1.3f
                    2 -> 1.2f
                    else -> 1.1f
                }))
            }
            if (line.code) code(start, singleView)
            val rule = context.getColor(R.color.widget_rule)
            if (line.rule) decorate(start, ForegroundColorSpan(rule))
            if (line.quote > 0) decorate(start, QuoteSpan(rule, dp(2), dp(6)))
            val depth = (line.indent - 1).coerceAtLeast(0) + (line.quote - 1).coerceAtLeast(0)
            if (depth > 0) decorate(start, LeadingMarginSpan.Standard(dp(8 * depth.coerceAtMost(6))))
        }
    }
