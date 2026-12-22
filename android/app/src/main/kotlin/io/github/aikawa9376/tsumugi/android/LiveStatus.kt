package io.github.aikawa9376.tsumugi.android

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import io.github.aikawa9376.tsumugi.core.elapsedWork
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlin.math.PI
import kotlin.math.cos

internal val StatusTone.pulses get() = this == StatusTone.Working
internal fun pulseEnabled(dots: Int, scale: Float) = dots > 0 && scale > 0f

/** The solid dot fades from full to a third and back over one period; at rest (phase 0) it is full. */
internal fun dotAlpha(phase: Float): Float = 1f - 0.7f * (0.5f - 0.5f * cos(2 * PI.toFloat() * phase))

/** How many times a period the dots are drawn. */
internal const val PULSE_STEPS = 12

/**
 * Tells each step of the pulse in turn. A dot moved on every frame keeps the whole screen drawing for as
 * long as any session works; a dot this small breathes as well in a few steps a second.
 */
internal suspend fun pulse(periodMs: Long, show: (Float) -> Unit): Nothing {
    while (true) {
        for (step in 0 until PULSE_STEPS) {
            show(step.toFloat() / PULSE_STEPS)
            delay((periodMs / PULSE_STEPS).coerceAtLeast(1))
        }
    }
}

private class StatusClock {
    var dots by mutableIntStateOf(0)
    var phase by mutableFloatStateOf(0f)
    var now by mutableLongStateOf(System.currentTimeMillis())
}

private val LocalClock = staticCompositionLocalOf { StatusClock() }

@Composable
internal fun LiveStatus(content: @Composable () -> Unit) {
    val clock = remember { StatusClock() }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(lifecycle) {
        val motion = coroutineContext[MotionDurationScale]
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            launch {
                while (true) {
                    clock.now = System.currentTimeMillis()
                    delay(60_000)
                }
            }
            snapshotFlow {
                val scale = motion?.scaleFactor ?: 1f
                if (pulseEnabled(clock.dots, scale)) scale else 0f
            }.collectLatest { scale ->
                if (scale == 0f) return@collectLatest
                try {
                    pulse((1500 * scale).toLong()) { clock.phase = it }
                } finally {
                    clock.phase = 0f
                }
            }
        }
    }
    CompositionLocalProvider(LocalClock provides clock, content = content)
}

@Composable
internal fun StatusDot(color: Color, pulse: Boolean, modifier: Modifier = Modifier, diameter: Dp = 6.dp) {
    val clock = LocalClock.current
    if (pulse) {
        DisposableEffect(clock) {
            clock.dots++
            onDispose { clock.dots-- }
        }
    }
    Box(modifier.size(diameter).drawBehind {
        val radius = size.minDimension / 2
        val phase = if (pulse) clock.phase else 0f
        drawCircle(color, radius, alpha = dotAlpha(phase))
        if (phase > 0f) {
            drawCircle(color, radius + 4.dp.toPx() * phase,
                alpha = 0.55f * (1f - phase), style = Stroke(1.dp.toPx()))
        }
    })
}

@Composable
internal fun WorkElapsed(since: ULong, format: (ULong, ULong) -> String = ::elapsedWork) {
    val now = LocalClock.current.now.toULong()
    Text(
        remember(since, now, format) { format(since, now) },
        style = MaterialTheme.typography.labelSmall.copy(fontFeatureSettings = "tnum"),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        maxLines = 1,
    )
}
