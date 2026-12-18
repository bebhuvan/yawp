package io.github.bebhuvan.yawp.ui.components

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.github.bebhuvan.yawp.engine.EngineStatus
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors

/** Held longer than this, a press is hold-to-talk: releasing it stops. Shorter is a tap. */
const val HOLD_TO_TALK_MS = 350L

enum class SpeakAction { START, STOP, NONE }

/** Pressing the speak button starts a note when the engine is ready. */
fun speakActionOnPress(status: EngineStatus): SpeakAction =
    if (status is EngineStatus.Ready) SpeakAction.START else SpeakAction.NONE

/** Releasing after a long hold stops; releasing a tap leaves it listening hands-free. */
fun speakActionOnRelease(status: EngineStatus, heldMs: Long): SpeakAction =
    if (heldMs >= HOLD_TO_TALK_MS && status is EngineStatus.Recording) SpeakAction.STOP else SpeakAction.NONE

/**
 * The one round button on yawp's phone screens (DECISIONS.md D38): ink, sitting in a soft
 * halo, at the bottom where the thumb rests. [content] draws what is inside it.
 */
@Composable
fun YawpRoundButton(
    description: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    size: Dp = 76.dp,
    container: Color = LocalYawpColors.current.ink,
    halo: Color = LocalYawpColors.current.halo,
    enabled: Boolean = true,
    borderColor: Color? = null,
    onPressDown: (() -> Unit)? = null,
    onPressUp: ((heldMs: Long) -> Unit)? = null,
    content: @Composable () -> Unit,
) {
    val latestClick by rememberUpdatedState(onClick)
    val latestDown by rememberUpdatedState(onPressDown)
    val latestUp by rememberUpdatedState(onPressUp)
    val latestEnabled by rememberUpdatedState(enabled)
    Box(
        contentAlignment = Alignment.Center,
        modifier = modifier
            .size(size + 14.dp)
            .clip(CircleShape)
            .background(halo)
            .semantics {
                contentDescription = description
                role = Role.Button
                onClick(label = description) {
                    if (enabled) latestClick()
                    enabled
                }
            },
    ) {
        Box(
            contentAlignment = Alignment.Center,
            modifier = Modifier
                .size(size)
                .alpha(if (enabled) 1f else 0.4f)
                .background(container, CircleShape)
                .then(if (borderColor != null) Modifier.border(1.dp, borderColor, CircleShape) else Modifier)
                .clip(CircleShape)
                // Keyed on Unit: starting a recording changes [enabled] mid-press, and
                // restarting the detector then would lose the release of a hold.
                .pointerInput(Unit) {
                    awaitEachGesture {
                        awaitFirstDown(requireUnconsumed = false)
                        if (!latestEnabled) return@awaitEachGesture
                        val down = System.currentTimeMillis()
                        val pressDown = latestDown
                        if (pressDown != null) pressDown()
                        val up = waitForUpOrCancellation()
                        val held = System.currentTimeMillis() - down
                        val pressUp = latestUp
                        when {
                            pressUp != null -> pressUp(held)
                            up != null -> latestClick()
                        }
                    }
                },
        ) {
            content()
        }
    }
}

/** Five rounded strokes, tallest in the middle: the voice mark inside the speak button. */
@Composable
fun VoiceGlyph(color: Color, modifier: Modifier = Modifier) {
    Canvas(modifier = modifier.size(30.dp)) {
        val stroke = 2.6.dp.toPx()
        val unit = size.width / 30f
        val bars = listOf(5f to 5f, 10f to 12f, 15f to 20f, 20f to 12f, 25f to 5f)
        for ((x, h) in bars) {
            drawLine(
                color = color,
                start = Offset(x * unit, (15f - h / 2f) * unit),
                end = Offset(x * unit, (15f + h / 2f) * unit),
                strokeWidth = stroke,
                cap = StrokeCap.Round,
            )
        }
    }
}
