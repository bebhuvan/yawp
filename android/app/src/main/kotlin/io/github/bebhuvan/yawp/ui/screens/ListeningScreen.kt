package io.github.bebhuvan.yawp.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.bebhuvan.yawp.R
import io.github.bebhuvan.yawp.core.WavCodec
import io.github.bebhuvan.yawp.engine.YawpEngineCoordinator
import io.github.bebhuvan.yawp.ui.components.VoiceLine
import io.github.bebhuvan.yawp.ui.components.VoiceMode
import io.github.bebhuvan.yawp.ui.components.YawpTextButton
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors
import io.github.bebhuvan.yawp.ui.theme.NewsreaderFontFamily
import io.github.bebhuvan.yawp.ui.theme.YawpColors
import kotlinx.coroutines.delay

/** How long a note may run; the engine stops it here (DECISIONS.md D37). */
internal const val RECORDING_LIMIT_SECONDS = YawpEngineCoordinator.MAX_RECORDING_SAMPLES / WavCodec.SAMPLE_RATE

/** The line under the button: what a tap does, or, in the last minute, how long is left. */
internal fun listeningCaption(elapsedSeconds: Long, writing: Boolean): String {
    if (writing) return "Writing it down"
    val left = RECORDING_LIMIT_SECONDS - elapsedSeconds
    return if (left in 0..60) "Stops in %d:%02d".format(left / 60, left % 60) else "Tap to finish"
}

/**
 * While a note is recorded in the app (DECISIONS.md D42): the white page stays, the words
 * arrive at the top in the reading serif with only the newest ones coral, and everything you
 * act on sits where the thumb already is. The finish button takes the exact place of the
 * speak button, the ribbon lies just above it, Discard and the timer flank it.
 */
@Composable
fun ListeningScreen(
    writing: Boolean,
    livePreview: String,
    level: Float,
    onDone: () -> Unit,
    onDiscard: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    var elapsedSeconds by remember { mutableLongStateOf(0L) }
    LaunchedEffect(writing) {
        if (writing) return@LaunchedEffect
        val start = System.currentTimeMillis() - elapsedSeconds * 1000L
        while (true) {
            elapsedSeconds = (System.currentTimeMillis() - start) / 1000L
            delay(250)
        }
    }
    val caption = listeningCaption(elapsedSeconds, writing)
    val nearLimit = caption.startsWith("Stops")

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(colors.paper)
            .systemBarsPadding(),
    ) {
        Text(
            text = if (writing) "WRITING" else "LISTENING",
            fontSize = 12.sp,
            fontWeight = FontWeight.SemiBold,
            letterSpacing = 0.8.sp,
            color = if (writing) colors.dim else colors.coralText,
            modifier = Modifier.padding(start = 24.dp, top = 26.dp),
        )

        Column(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .padding(horizontal = 24.dp)
                .padding(top = 14.dp)
                .verticalScroll(rememberScrollState(), reverseScrolling = true),
        ) {
            Text(
                text = if (livePreview.isBlank()) {
                    AnnotatedString("Go ahead.")
                } else {
                    settlingText(livePreview, colors, writing)
                },
                fontFamily = NewsreaderFontFamily,
                fontSize = 28.sp,
                lineHeight = 37.sp,
                letterSpacing = (-0.01).sp,
                color = if (livePreview.isBlank()) colors.dim else colors.ink,
            )
        }

        VoiceLine(
            mode = if (writing) VoiceMode.WRITING else VoiceMode.LISTENING,
            level = level,
            height = 72.dp,
            points = 64,
            breath = 0.15,
            modifier = Modifier.padding(horizontal = 24.dp, vertical = 8.dp),
        )

        // Laid out like the speak dock (DeskHistoryScreen), so the finish button lands exactly
        // where the speak button was.
        Box(
            contentAlignment = Alignment.Center,
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 18.dp),
        ) {
            YawpTextButton(
                text = "Discard",
                onClick = onDiscard,
                color = colors.dim,
                fontSize = 15.sp,
                modifier = Modifier.align(Alignment.CenterStart),
            )
            FinishButton(enabled = !writing, onClick = onDone)
            Text(
                text = "%d:%02d".format(elapsedSeconds / 60, elapsedSeconds % 60),
                style = TextStyle(fontFeatureSettings = "tnum"),
                fontSize = 15.sp,
                color = colors.dim,
                modifier = Modifier
                    .align(Alignment.CenterEnd)
                    .padding(end = 6.dp),
            )
        }
        Spacer(Modifier.height(12.dp))
        Text(
            text = caption,
            fontSize = 13.sp,
            fontWeight = FontWeight.Medium,
            color = if (nearLimit) colors.coralText else colors.ink,
            textAlign = TextAlign.Center,
            modifier = Modifier
                .fillMaxWidth()
                .padding(bottom = 22.dp),
        )
    }
}

/** The speak button's twin: the same ink circle, now holding a tick. */
@Composable
private fun FinishButton(enabled: Boolean, onClick: () -> Unit) {
    val colors = LocalYawpColors.current
    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .size(72.dp)
            .alpha(if (enabled) 1f else 0.35f)
            .clip(CircleShape)
            .background(colors.ink)
            .clickable(enabled = enabled, role = Role.Button, onClickLabel = "Finish", onClick = onClick),
    ) {
        Icon(
            painter = painterResource(R.drawable.ic_check),
            contentDescription = "Finish",
            tint = colors.paper,
            modifier = Modifier.size(30.dp),
        )
    }
}

/**
 * The newest words are coral and older ones ink, so words visibly settle as speech
 * arrives behind them. While writing, everything has settled.
 */
fun settlingText(text: String, colors: YawpColors, settled: Boolean): AnnotatedString {
    val words = text.trim().split(Regex("\\s+"))
    val tiers = listOf(colors.heardVoice, colors.heardVoice, colors.settledMid, colors.settledMid, colors.settledOld)
    // At most half the words are coloured, so a short phrase never reads as all coral.
    val coloured = minOf(tiers.size, words.size / 2)
    return buildAnnotatedString {
        words.forEachIndexed { index, word ->
            if (index > 0) append(' ')
            val fromEnd = words.lastIndex - index
            val color = if (settled || fromEnd >= coloured) null else tiers[fromEnd]
            if (color == null) append(word) else withStyle(SpanStyle(color = color)) { append(word) }
        }
    }
}
