package io.github.bebhuvan.yawp.ui.components

import android.animation.ValueAnimator
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.math.hypot
import kotlin.math.max

/** What the line shows. */
enum class VoiceMode {
    /** Waiting: flat, with one loop in the middle. */
    RESTING,

    /** The pen follows the voice. */
    LISTENING,

    /** One loop runs along the line while the model writes. */
    WRITING,

    /** The line settles into a single loop. */
    DONE,

    /** Flat and still: nothing to listen with. */
    OFF,
}

/**
 * The voice line, yawp's one moving picture (DECISIONS.md D55): while you speak a pen writes
 * loops, and the louder you are the bigger they get. It is redrawn while something moves and not
 * at all once it is still. With the phone's animations switched off it keeps still.
 *
 * One that [bleeds] runs off the left edge. [onQuiet] hears true after a long silence while
 * listening, and false when the voice comes back.
 */
@Composable
fun VoiceLine(
    mode: VoiceMode,
    level: () -> Float,
    color: Color,
    height: Dp,
    modifier: Modifier = Modifier,
    bleeds: Boolean = false,
    onQuiet: (Boolean) -> Unit = {},
) {
    val squiggle = remember { Squiggle() }
    squiggle.setMode(mode)
    val latestLevel by rememberUpdatedState(level)
    val latestOnQuiet by rememberUpdatedState(onQuiet)
    val animated = remember(mode) { ValueAnimator.areAnimatorsEnabled() }

    var frame by remember { mutableLongStateOf(0L) }
    LaunchedEffect(mode) {
        var last = 0L
        var loudest = 0.0
        var quiet = false
        while (!squiggle.still) {
            withFrameNanos { now ->
                // A screen that was hidden for a while does not catch up all at once.
                val passed = if (last == 0L) 0.0 else ((now - last) / 1e9).coerceIn(0.0, 0.1)
                last = now
                // Falls away gently between readings, which come less often than frames.
                loudest = max(latestLevel().toDouble(), loudest * max(0.0, 1.0 - passed * 14.0))
                squiggle.advance(passed, loudest, animated)
                frame = now
            }
            if (squiggle.quiet != quiet) {
                quiet = squiggle.quiet
                latestOnQuiet(quiet)
            }
        }
    }

    val centre = remember { Points() }
    val above = remember { Points() }
    val below = remember { Points() }
    val path = remember { Path() }
    Canvas(modifier.fillMaxWidth().height(height)) {
        // Read so that every frame draws again.
        @Suppress("UNUSED_EXPRESSION")
        frame
        if (size.width <= 1f || size.height <= 1f) return@Canvas
        val page = Page(
            width = size.width.toDouble(),
            height = size.height.toDouble(),
            // A small line needs a relatively heavier pen to stay readable.
            nib = max(size.height * 0.037, 2.2.dp.toPx().toDouble()),
            bleeds = bleeds,
        )
        centre(page, squiggle.voice, squiggle.heard, squiggle.knot(page, animated), centre)
        edges(centre, page.nib, above, below)
        if (centre.count == 0) return@Canvas
        path.rewind()
        path.moveTo(above.xy[0], above.xy[1])
        for (i in 1 until above.count) path.lineTo(above.xy[i * 2], above.xy[i * 2 + 1])
        for (i in below.count - 1 downTo 0) path.lineTo(below.xy[i * 2], below.xy[i * 2 + 1])
        path.close()
        drawPath(path, color)
        // Round ends, each as wide as the line is there.
        for (i in intArrayOf(0, centre.count - 1)) {
            val radius = hypot(above.x(i) - centre.x(i), above.y(i) - centre.y(i)).toFloat()
            drawCircle(color, radius, Offset(centre.xy[i * 2], centre.xy[i * 2 + 1]))
        }
    }
}
