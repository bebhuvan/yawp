package io.github.bebhuvan.yawp.ui.components

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import io.github.bebhuvan.yawp.R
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

/** The finish button takes this exact place, so a tap to start and a tap to stop are one spot. */
val SPEAK_BUTTON = 92.dp

enum class SpeakAction { START, STOP, NONE }

/** Pressing the speak button starts a note when the engine is ready. */
fun speakActionOnPress(status: EngineStatus): SpeakAction =
    if (status is EngineStatus.Ready) SpeakAction.START else SpeakAction.NONE

/**
 * Releasing after a long hold stops, even if a slow microphone has not opened yet; releasing a
 * tap leaves it listening hands-free.
 */
fun speakActionOnRelease(status: EngineStatus, heldMs: Long): SpeakAction {
    val underWay = status is EngineStatus.Recording || status is EngineStatus.Starting
    return if (heldMs >= HOLD_TO_TALK_MS && underWay) SpeakAction.STOP else SpeakAction.NONE
}

/**
 * The speak button (DECISIONS.md D55): the mark, one inked loop, on a yellow circle where the
 * thumb rests. It presses in slightly while held.
 */
@Composable
fun YawpSpeakButton(
    description: String,
    onClick: () -> Unit,
    onPressDown: () -> Unit,
    onPressUp: (heldMs: Long) -> Unit,
    modifier: Modifier = Modifier,
    size: Dp = SPEAK_BUTTON,
    color: Color = LocalYawpColors.current.sun,
    enabled: Boolean = true,
) {
    val latestClick by rememberUpdatedState(onClick)
    val latestDown by rememberUpdatedState(onPressDown)
    val latestUp by rememberUpdatedState(onPressUp)
    val latestEnabled by rememberUpdatedState(enabled)
    var pressed by remember { mutableStateOf(false) }
    val scale by animateFloatAsState(if (pressed) 0.94f else 1f, label = "speakPress")
    Box(
        contentAlignment = Alignment.Center,
        modifier = modifier
            .size(size)
            .scale(scale)
            .alpha(if (enabled) 1f else 0.4f)
            .background(color, CircleShape)
            .clip(CircleShape)
            .semantics {
                contentDescription = description
                role = Role.Button
                onClick(label = description) {
                    if (enabled) latestClick()
                    enabled
                }
            }
            // Keyed on Unit: starting a recording changes [enabled] mid-press, and
            // restarting the detector then would lose the release of a hold.
            .pointerInput(Unit) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    if (!latestEnabled) return@awaitEachGesture
                    val down = System.currentTimeMillis()
                    pressed = true
                    latestDown()
                    waitForUpOrCancellation()
                    pressed = false
                    latestUp(System.currentTimeMillis() - down)
                }
            },
    ) {
        Image(
            painter = painterResource(R.drawable.ic_yawp_mark),
            contentDescription = null,
            modifier = Modifier.size(size * 0.72f),
        )
    }
}
