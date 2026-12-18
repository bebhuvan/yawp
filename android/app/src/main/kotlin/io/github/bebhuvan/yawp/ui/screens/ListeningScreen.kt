package io.github.bebhuvan.yawp.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.bebhuvan.yawp.R
import io.github.bebhuvan.yawp.ui.components.VoiceLine
import io.github.bebhuvan.yawp.ui.components.VoiceMode
import io.github.bebhuvan.yawp.ui.components.YawpRoundButton
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors
import io.github.bebhuvan.yawp.ui.theme.NewsreaderFontFamily
import io.github.bebhuvan.yawp.ui.theme.YawpColors
import kotlinx.coroutines.delay

/** The recording cap from DECISIONS.md D37, shown beside the timer. */
private const val CAP_LABEL = "of 10:00"

/**
 * Full screen while a note is being recorded from the app (DECISIONS.md D38). The page
 * turns faintly coral, what you say arrives in large type, and the newest words are
 * coral, cooling to ink as more speech arrives behind them.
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
            Box(
                Modifier
                    .size(7.dp)
                    .background(if (writing) colors.dim else colors.coral, CircleShape),
            )
            Spacer(Modifier.size(8.dp))
            Text(
                text = if (writing) "Writing" else "Listening",
                fontSize = 13.sp,
                fontWeight = FontWeight.SemiBold,
                color = if (writing) colors.ink else colors.coralText,
                modifier = Modifier.weight(1f),
            )
            Text(text = "Saved as a note", fontSize = 13.sp, color = colors.heardDim)
        }

        Box(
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
        }

        VoiceLine(
            mode = if (writing) VoiceMode.WRITING else VoiceMode.LISTENING,
            level = level,
            height = 96.dp,
            points = 64,
            breath = 0.12,
            modifier = Modifier.padding(vertical = 24.dp),
        )

        Row(
            verticalAlignment = Alignment.Top,
            modifier = Modifier
                .fillMaxWidth()
                .padding(bottom = 24.dp),
        ) {
            ControlColumn(label = "Discard", modifier = Modifier.weight(1f)) {
                YawpRoundButton(
                    description = "Discard this recording",
                    onClick = onDiscard,
                    size = 52.dp,
                    container = colors.paper.copy(alpha = 0.55f),
                    halo = Color.Transparent,
                    borderColor = colors.heardEdge,
                    enabled = !writing,
                ) {
                    Icon(
                        painter = painterResource(R.drawable.ic_close),
                        contentDescription = null,
                        tint = colors.ink,
                        modifier = Modifier.size(18.dp),
                    )
                }
            }
            ControlColumn(label = "Done", strong = true, modifier = Modifier.weight(1f)) {
                YawpRoundButton(
                    description = "Done, save the note",
                    onClick = onDone,
                    halo = colors.coral.copy(alpha = 0.16f),
                    enabled = !writing,
                ) {
                    Icon(
                        painter = painterResource(R.drawable.ic_check),
                        contentDescription = null,
                        tint = colors.paper,
                        modifier = Modifier.size(26.dp),
                    )
                }
            }
            ControlColumn(label = CAP_LABEL, modifier = Modifier.weight(1f)) {
                Text(
                    text = "%d:%02d".format(elapsedSeconds / 60, elapsedSeconds % 60),
                    style = TextStyle(fontFeatureSettings = "tnum"),
                    fontSize = 17.sp,
                    fontWeight = FontWeight.Medium,
                    color = colors.ink,
                )
            }
        }
    }
}

/** Every control sits in a 90 dp tall slot so the three labels share one baseline. */
@Composable
private fun ControlColumn(
    label: String,
    modifier: Modifier = Modifier,
    strong: Boolean = false,
    control: @Composable () -> Unit,
) {
    val colors = LocalYawpColors.current
    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp),
        modifier = modifier,
    ) {
        Box(contentAlignment = Alignment.Center, modifier = Modifier.height(90.dp)) { control() }
        Text(
            text = label,
            fontSize = if (strong) 13.sp else 12.sp,
            fontWeight = if (strong) FontWeight.Medium else FontWeight.Normal,
            color = if (strong) colors.ink else colors.heardDim,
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
