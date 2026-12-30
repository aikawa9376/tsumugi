package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.runtime.Composable

@Composable
internal fun DiagramBlock(source: String, fallback: @Composable () -> Unit) = fallback()

@Composable
internal fun MathBlock(tex: String, fallback: @Composable () -> Unit) = fallback()

@Composable
internal fun mathInline(tex: String): InlineTextContent? = null
