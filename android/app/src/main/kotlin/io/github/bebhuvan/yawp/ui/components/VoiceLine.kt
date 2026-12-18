package io.github.bebhuvan.yawp.ui.components

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors
import kotlin.math.PI
import kotlin.math.pow
import kotlin.math.sin

enum class VoiceMode {
    RESTING,
    LISTENING,
    WRITING,
    DONE,
    OFF,
}

private const val PACE_NANOS = 45_000_000L
private const val TICK_DURATION_SECONDS = 0.32
private const val TAU = 2.0 * PI

private class WaveState(
    points: Int,
    private val breath: Double,
) {
    var mode: VoiceMode = VoiceMode.RESTING
        private set
    private val targets = DoubleArray(points)
    val shown = DoubleArray(points)
    private var pending = 0.0
    private var lastPointNanos: Long? = null
    private var sinceSeconds: Double? = null
    private var nowSeconds = 0.0

    fun setMode(next: VoiceMode) {
        if (mode == next) return
        if (next == VoiceMode.LISTENING) {
            targets.fill(0.0)
            pending = 0.0
            lastPointNanos = null
        }
        mode = next
        sinceSeconds = null
    }

    fun pushLevel(level: Float) {
        val clamped = level.toDouble().coerceIn(0.0, 1.0)
        if (clamped > pending) pending = clamped
    }

    fun advance(frameNanos: Long) {
        val seconds = frameNanos.toDouble() / 1_000_000_000.0
        nowSeconds = seconds
        if (sinceSeconds == null) sinceSeconds = seconds

        if (mode == VoiceMode.LISTENING) {
            val last = lastPointNanos ?: frameNanos.also { lastPointNanos = it }
            if (frameNanos - last >= PACE_NANOS) {
                lastPointNanos = frameNanos
                val lifted = 0.78 * pending.coerceIn(0.0, 1.0).pow(0.85)
                pending = 0.0
                for (i in 0 until targets.size - 1) {
                    targets[i] = targets[i + 1]
                }
                targets[targets.lastIndex] = lifted
            }
        }

        val count = shown.size
        for (index in 0 until count) {
            val along = index.toDouble() / (count - 1).toDouble()
            val breathing = breath * (0.55 + 0.45 * sin(seconds * 1.6 - along * 4.0))
            val target = when (mode) {
                VoiceMode.RESTING -> breathing
                VoiceMode.LISTENING -> maxOf(targets[index], breathing * 0.8)
                VoiceMode.WRITING -> {
                    val swell = 0.5 + 0.5 * sin(seconds * TAU * 0.8 - along * 6.0)
                    0.05 + 0.32 * swell.pow(3)
                }

                VoiceMode.DONE, VoiceMode.OFF -> 0.0
            }
            val ease = if (target > shown[index]) 0.4 else 0.16
            shown[index] += (target - shown[index]) * ease
        }
    }

    fun tickProgress(): Double {
        if (mode != VoiceMode.DONE) return 0.0
        val start = sinceSeconds ?: nowSeconds
        val elapsed = nowSeconds - start - 0.12
        val t = (elapsed / TICK_DURATION_SECONDS).coerceIn(0.0, 1.0)
        return 1.0 - (1.0 - t).pow(3)
    }

    fun isSettled(): Boolean = when (mode) {
        VoiceMode.OFF -> shown.all { it < 0.001 }
        VoiceMode.DONE -> tickProgress() >= 1.0 && shown.all { it < 0.001 }
        VoiceMode.RESTING, VoiceMode.LISTENING, VoiceMode.WRITING -> false
    }
}

/**
 * yawp's signature voice line (`linux/src/ui/voice.rs`, DECISIONS.md D27, D32):
 * one smooth Catmull-Rom ribbon mirrored about its center, tapered at both ends,
 * faded toward older speech, with an animated completion tick. Never bar charts.
 */
@Composable
fun VoiceLine(
    mode: VoiceMode,
    level: Float,
    modifier: Modifier = Modifier,
    height: Dp = 44.dp,
    points: Int = 56,
    breath: Double = 0.16,
    customColor: Color? = null,
) {
    val colors = LocalYawpColors.current
    val targetColor = customColor ?: when (mode) {
        VoiceMode.RESTING, VoiceMode.LISTENING -> colors.coral
        VoiceMode.WRITING, VoiceMode.DONE -> colors.ink
        VoiceMode.OFF -> colors.line
    }
    val lineColor by animateColorAsState(
        targetValue = targetColor,
        animationSpec = tween(durationMillis = 320),
        label = "voiceLineColor",
    )

    val wave = remember(points, breath) { WaveState(points, breath) }
    wave.setMode(mode)
    wave.pushLevel(level)

    var frameTick by remember { mutableLongStateOf(0L) }
    LaunchedEffect(wave, mode) {
        while (true) {
            withFrameNanos { nanos ->
                wave.advance(nanos)
                frameTick = nanos
            }
            if (wave.isSettled()) break
        }
    }

    val path = remember { Path() }
    val upperPoints = remember(points) { FloatArray(points * 2) }
    val lowerPoints = remember(points) { FloatArray(points * 2) }

    Canvas(
        modifier = modifier
            .fillMaxWidth()
            .height(height),
    ) {
        // Read frameTick so Compose invalidates draw on each frame.
        @Suppress("UNUSED_EXPRESSION")
        frameTick

        val w = size.width
        val h = size.height
        if (w <= 1f || h <= 1f) return@Canvas

        val tick = wave.tickProgress().toFloat()
        val room = if (wave.mode == VoiceMode.DONE) h * 0.9f * tick else 0f
        val length = (w - room).coerceAtLeast(1f)
        val middle = h / 2f
        val count = wave.shown.size
        val minHalf = 0.8.dp.toPx()

        for (i in 0 until count) {
            val x = i.toFloat() * length / (count - 1).toFloat()
            val halfHeight = ((wave.shown[i] * taper(i, count)) * h.toDouble() / 2.0)
                .toFloat()
                .coerceAtLeast(minHalf)
            upperPoints[i * 2] = x
            upperPoints[i * 2 + 1] = middle - halfHeight

            val rev = count - 1 - i
            lowerPoints[rev * 2] = x
            lowerPoints[rev * 2 + 1] = middle + halfHeight
        }

        path.reset()
        path.moveTo(upperPoints[0], upperPoints[1])
        catmullRom(path, upperPoints, count)
        path.lineTo(lowerPoints[0], lowerPoints[1])
        catmullRom(path, lowerPoints, count)
        path.close()

        val leftAlpha = if (wave.mode == VoiceMode.LISTENING) 0.14f else 0.55f
        val midAlpha = (leftAlpha + 1f) / 2f
        val brush = Brush.horizontalGradient(
            0.0f to lineColor.copy(alpha = lineColor.alpha * leftAlpha),
            0.6f to lineColor.copy(alpha = lineColor.alpha * midAlpha),
            1.0f to lineColor,
            startX = 0f,
            endX = length,
        )
        drawPath(path = path, brush = brush)

        if (tick > 0f) {
            val tickSize = h * 0.42f
            val x0 = length + room * 0.25f
            val y0 = middle
            val x1 = x0 + tickSize * 0.35f
            val y1 = middle + tickSize * 0.35f
            val x2 = x0 + tickSize
            val y2 = middle - tickSize * 0.45f

            val first = (tick / 0.35f).coerceIn(0f, 1f)
            val tickPath = Path().apply {
                moveTo(x0, y0)
                lineTo(x0 + (x1 - x0) * first, y0 + (y1 - y0) * first)
                if (tick > 0.35f) {
                    val second = ((tick - 0.35f) / 0.65f).coerceIn(0f, 1f)
                    lineTo(x1 + (x2 - x1) * second, y1 + (y2 - y1) * second)
                }
            }
            drawPath(
                path = tickPath,
                color = lineColor,
                style = Stroke(
                    width = 1.8.dp.toPx(),
                    cap = StrokeCap.Round,
                    join = StrokeJoin.Round,
                ),
            )
        }
    }
}

private fun taper(index: Int, count: Int): Double {
    val along = index.toDouble() / (count - 1).toDouble()
    fun smoothStep(t: Double): Double {
        val x = t.coerceIn(0.0, 1.0)
        return x * x * (3.0 - 2.0 * x)
    }
    return smoothStep(along / 0.3) * smoothStep((1.0 - along) / 0.12)
}

private fun catmullRom(path: Path, xy: FloatArray, count: Int) {
    fun xAt(i: Int) = xy[i.coerceIn(0, count - 1) * 2]
    fun yAt(i: Int) = xy[i.coerceIn(0, count - 1) * 2 + 1]

    for (i in 0 until count - 1) {
        val bx = xAt(i - 1)
        val by = yAt(i - 1)
        val fx = xAt(i)
        val fy = yAt(i)
        val tx = xAt(i + 1)
        val ty = yAt(i + 1)
        val ax = xAt(i + 2)
        val ay = yAt(i + 2)

        path.cubicTo(
            fx + (tx - bx) / 6f,
            fy + (ty - by) / 6f,
            tx - (ax - fx) / 6f,
            ty - (ay - fy) / 6f,
            tx,
            ty,
        )
    }
}
