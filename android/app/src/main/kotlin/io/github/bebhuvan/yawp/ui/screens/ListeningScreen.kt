package io.github.bebhuvan.yawp.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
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
import io.github.bebhuvan.yawp.ui.components.VoiceLine
import io.github.bebhuvan.yawp.ui.components.VoiceMode
import io.github.bebhuvan.yawp.ui.components.YawpPillShape
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors
import io.github.bebhuvan.yawp.ui.theme.NewsreaderFontFamily
import io.github.bebhuvan.yawp.ui.theme.YawpColors
import kotlinx.coroutines.delay

/**
 * Full screen while a note is being recorded from the app (DECISIONS.md D38). The page
 * turns faintly coral, what you say arrives in large type with the newest words coral,
 * the voice ribbon sits right under the words, and two word buttons finish it.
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

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(colors.heard)
            .systemBarsPadding()
            .padding(horizontal = 24.dp),
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = 20.dp),
        ) {
            Text(
                text = if (writing) "Writing" else "Listening",
                fontSize = 13.sp,
                fontWeight = FontWeight.SemiBold,
                color = if (writing) colors.ink else colors.coralText,
            )
            Spacer(Modifier.width(10.dp))
            Text(
                text = "%d:%02d".format(elapsedSeconds / 60, elapsedSeconds % 60),
                style = TextStyle(fontFeatureSettings = "tnum"),
                fontSize = 13.sp,
                color = colors.heardDim,
                modifier = Modifier.weight(1f),
            )
            Text(text = "Saved as a note", fontSize = 13.sp, color = colors.heardDim)
        }

        Column(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .padding(top = 40.dp)
                .verticalScroll(rememberScrollState(), reverseScrolling = true),
        ) {
            Text(
                text = if (livePreview.isBlank()) {
                    AnnotatedString("Go ahead.")
                } else {
                    settlingText(livePreview, colors, writing)
                },
                fontFamily = NewsreaderFontFamily,
                fontSize = 30.sp,
                lineHeight = 39.sp,
                letterSpacing = (-0.01).sp,
                color = if (livePreview.isBlank()) colors.heardDim else colors.ink,
            )
            VoiceLine(
                mode = if (writing) VoiceMode.WRITING else VoiceMode.LISTENING,
                level = level,
                height = 64.dp,
                points = 64,
                breath = 0.15,
                modifier = Modifier.padding(top = 28.dp, bottom = 12.dp),
            )
        }

        Row(
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = 16.dp),
        ) {
            WordButton(
                text = "Discard",
                filled = false,
                enabled = !writing,
                onClick = onDiscard,
                modifier = Modifier.weight(1f),
            )
            WordButton(
                text = "Done",
                filled = true,
                enabled = !writing,
                onClick = onDone,
                modifier = Modifier.weight(1f),
            )
        }
        Text(
            text = "Stops on its own at 10 minutes",
            fontSize = 12.sp,
            color = colors.heardDim,
            textAlign = TextAlign.Center,
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = 14.dp, bottom = 24.dp),
        )
    }
}

/** A matched pair: Done is filled, Discard is outlined on the heard page. Nothing else differs. */
@Composable
private fun WordButton(
    text: String,
    filled: Boolean,
    enabled: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    Box(
        contentAlignment = Alignment.Center,
        modifier = modifier
            .height(56.dp)
            .alpha(if (enabled) 1f else 0.4f)
            .clip(YawpPillShape)
            .background(if (filled) colors.ink else colors.paper.copy(alpha = 0.6f))
            .then(if (filled) Modifier else Modifier.border(1.dp, colors.heardEdge, YawpPillShape))
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick),
    ) {
        Text(
            text = text,
            fontSize = 16.sp,
            fontWeight = FontWeight.Medium,
            color = if (filled) colors.paper else colors.ink,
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
    return buildAnnotatedString {
        words.forEachIndexed { index, word ->
            if (index > 0) append(' ')
            val fromEnd = words.lastIndex - index
            val color = if (settled) null else tiers.getOrNull(fromEnd)
            if (color == null) append(word) else withStyle(SpanStyle(color = color)) { append(word) }
        }
    }
}
