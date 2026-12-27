package io.github.bebhuvan.yawp.ui.screens

import android.os.SystemClock
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import io.github.bebhuvan.yawp.R
import io.github.bebhuvan.yawp.core.WavCodec
import io.github.bebhuvan.yawp.engine.YawpEngineCoordinator
import io.github.bebhuvan.yawp.ui.components.SPEAK_BUTTON
import io.github.bebhuvan.yawp.ui.components.VoiceLine
import io.github.bebhuvan.yawp.ui.components.VoiceMode
import io.github.bebhuvan.yawp.ui.theme.AlbertSans
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors
import io.github.bebhuvan.yawp.ui.theme.YawpColors
import kotlinx.coroutines.delay

/** How long a note may run, 60 minutes; the engine stops it here. */
internal const val RECORDING_LIMIT_SECONDS = YawpEngineCoordinator.MAX_RECORDING_SAMPLES / WavCodec.SAMPLE_RATE

/** The clock while listening: how long it has run or, in the last minute, how long is left. */
internal fun listeningClock(elapsedSeconds: Long): String {
    val left = RECORDING_LIMIT_SECONDS - elapsedSeconds
    return if (left in 0..60) "Stops in ${clock(left)}" else clock(elapsedSeconds)
}

private fun clock(seconds: Long) = "%d:%02d".format(seconds / 60, seconds % 60)

/**
 * While a note is recorded in the app (DECISIONS.md D55): the page turns yellow, the words arrive
 * at the top, the pen writes across the middle, and everything you act on sits where the thumb
 * already is. The finish button takes the exact place of the speak button.
 */
@Composable
fun ListeningScreen(
    writing: Boolean,
    livePreview: String,
    level: () -> Float,
    onDone: () -> Unit,
    onDiscard: () -> Unit,
    startedAtElapsedMs: Long? = null,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    var quiet by remember { mutableStateOf(false) }
    var elapsedSeconds by remember(startedAtElapsedMs) {
        mutableLongStateOf(
            startedAtElapsedMs?.let { ((SystemClock.elapsedRealtime() - it) / 1000L).coerceAtLeast(0L) } ?: 0L,
        )
    }
    LaunchedEffect(writing, startedAtElapsedMs) {
        if (writing) return@LaunchedEffect
        val start = startedAtElapsedMs ?: (SystemClock.elapsedRealtime() - elapsedSeconds * 1000L)
        while (true) {
            elapsedSeconds = ((SystemClock.elapsedRealtime() - start) / 1000L).coerceAtLeast(0L)
            delay(250)
        }
    }
    val clock = listeningClock(elapsedSeconds)
    // A phone on its side: everything draws closer together, so the words keep their room.
    val screenHeight = LocalConfiguration.current.screenHeightDp.dp
    val short = screenHeight < 480.dp

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(colors.heard)
            // The home screen is still underneath, and must not feel taps meant for this page.
            .pointerInput(Unit) {}
            .systemBarsPadding(),
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .height(if (short) 44.dp else 64.dp)
                .padding(horizontal = 24.dp),
        ) {
            Text(
                text = when {
                    writing -> "Writing it down"
                    quiet -> "Still here"
                    else -> "Listening"
                },
                fontSize = 15.sp,
                fontWeight = FontWeight.Medium,
                color = colors.ink,
                modifier = Modifier.weight(1f),
            )
            Text(
                // Words finished from outside this page were never timed here.
                text = if (writing && elapsedSeconds == 0L) "" else clock,
                style = TextStyle(fontFamily = AlbertSans, fontFeatureSettings = "tnum"),
                fontSize = 15.sp,
                fontWeight = if (clock.startsWith("Stops")) FontWeight.SemiBold else FontWeight.Medium,
                color = colors.ink,
            )
        }

        Column(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .widthIn(max = 680.dp)
                .padding(horizontal = 24.dp)
                .padding(top = if (short) 0.dp else 20.dp)
                .verticalScroll(rememberScrollState(), reverseScrolling = true),
        ) {
            Text(
                text = when {
                    livePreview.isNotBlank() -> settlingText(livePreview, colors, writing)
                    // Only while nothing is being said: the first words take a moment to arrive.
                    quiet || elapsedSeconds < 2 -> AnnotatedString("Go on, say something.")
                    else -> AnnotatedString("")
                },
                fontSize = if (short) 22.sp else 30.sp,
                lineHeight = if (short) 28.sp else 38.sp,
                fontWeight = FontWeight.Medium,
                letterSpacing = (-0.035).em,
                color = if (livePreview.isBlank()) colors.heardDim else colors.ink,
            )
        }

        VoiceLine(
            mode = if (writing) VoiceMode.WRITING else VoiceMode.LISTENING,
            level = level,
            color = colors.voice,
            height = minOf(190.dp, screenHeight * 0.22f),
            bleeds = true,
            onQuiet = { quiet = it },
            modifier = Modifier.padding(vertical = if (short) 4.dp else 12.dp),
        )

        // Laid out like the speak dock (DeskHistoryScreen), so the finish button lands exactly
        // where the speak button was.
        Box(
            contentAlignment = Alignment.Center,
            modifier = Modifier
                .fillMaxWidth()
                .height(if (short) FINISH_BUTTON else SPEAK_BUTTON)
                .padding(horizontal = 12.dp),
        ) {
            WordAction(
                text = "Discard",
                strong = false,
                onClick = onDiscard,
                modifier = Modifier.align(Alignment.CenterStart),
            )
            FinishButton(enabled = !writing, onClick = onDone)
            if (!writing) {
                WordAction(
                    text = "Done",
                    strong = true,
                    onClick = onDone,
                    modifier = Modifier.align(Alignment.CenterEnd),
                )
            }
        }
        Spacer(Modifier.height(if (short) 8.dp else SPEAK_DOCK_BELOW))
    }
}

@Composable
private fun WordAction(text: String, strong: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier) {
    Text(
        text = text,
        fontSize = 16.sp,
        fontWeight = if (strong) FontWeight.SemiBold else FontWeight.Normal,
        color = LocalYawpColors.current.ink,
        modifier = modifier
            .clip(CircleShape)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 14.dp),
    )
}

private val FINISH_BUTTON = 76.dp

/** The speak button's twin: a circle in the other colour, holding a stop square. */
@Composable
private fun FinishButton(enabled: Boolean, onClick: () -> Unit) {
    val colors = LocalYawpColors.current
    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .size(FINISH_BUTTON)
            .alpha(if (enabled) 1f else 0.35f)
            .clip(CircleShape)
            .background(colors.finish)
            .clickable(enabled = enabled, role = Role.Button, onClickLabel = "Finish", onClick = onClick),
    ) {
        Image(
            painter = painterResource(R.drawable.ic_stop),
            contentDescription = "Finish",
            colorFilter = ColorFilter.tint(colors.onFinish),
            modifier = Modifier.size(30.dp),
        )
    }
}

/**
 * The newest few words, which may still change as more is heard, are quieter than the rest. While
 * writing, everything has settled.
 */
fun settlingText(text: String, colors: YawpColors, settled: Boolean): AnnotatedString {
    val words = text.trim().split(Regex("\\s+"))
    // At most half the words, so a short phrase never looks switched off.
    val newest = if (settled) 0 else minOf(3, words.size / 2)
    val older = words.dropLast(newest).joinToString(" ")
    return buildAnnotatedString {
        append(older)
        if (newest > 0) {
            append(' ')
            withStyle(SpanStyle(color = colors.heardDim)) { append(words.takeLast(newest).joinToString(" ")) }
        }
    }
}
