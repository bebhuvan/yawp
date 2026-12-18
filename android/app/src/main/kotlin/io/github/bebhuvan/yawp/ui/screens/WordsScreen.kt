package io.github.bebhuvan.yawp.ui.screens

import androidx.compose.ui.text.withStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.SpanStyle
import io.github.bebhuvan.yawp.ui.theme.NewsreaderFontFamily
import io.github.bebhuvan.yawp.ui.components.YawpInkButton
import io.github.bebhuvan.yawp.ui.components.YawpPageHeader
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.bebhuvan.yawp.R
import io.github.bebhuvan.yawp.core.WordReplacement
import io.github.bebhuvan.yawp.data.Settings
import io.github.bebhuvan.yawp.ui.components.YawpSoftButton
import io.github.bebhuvan.yawp.ui.components.YawpSectionTitle
import io.github.bebhuvan.yawp.ui.components.YawpToolIconButton
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors

@Composable
fun WordsScreen(
    replacements: List<WordReplacement>,
    onBack: () -> Unit,
    onUpdateSettings: ((Settings) -> Settings) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    var heardAs by remember { mutableStateOf("") }
    var writeInstead by remember { mutableStateOf("") }

    fun submit() {
        val from = heardAs.trim()
        val to = writeInstead.trim()
        if (from.isEmpty()) return
        onUpdateSettings { settings ->
            val filtered = settings.replacements.filterNot { it.from.equals(from, ignoreCase = true) }
            settings.copy(replacements = filtered + WordReplacement(from, to))
        }
        heardAs = ""
        writeInstead = ""
    }

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(colors.paper),
    ) {
        Box(
            contentAlignment = Alignment.TopCenter,
            modifier = Modifier.fillMaxSize(),
        ) {
            Column(
                modifier = Modifier
                    .widthIn(max = 680.dp)
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .padding(bottom = 40.dp),
            ) {
                YawpPageHeader(
                    title = "Words",
                    onBack = onBack,
                    intro = "Teach yawp names and terms it gets wrong. When it hears the first, it writes the second. Leave the second empty to drop a word.",
                )
                Spacer(Modifier.height(22.dp))
                Column(modifier = Modifier.padding(horizontal = 24.dp)) {

                HairlineField(
                    label = "When yawp hears",
                    value = heardAs,
                    placeholder = "e.g. bhuvan",
                    onValueChange = { heardAs = it },
                )
                Spacer(Modifier.height(12.dp))
                HairlineField(
                    label = "Write",
                    value = writeInstead,
                    placeholder = "e.g. Bhuvanesh",
                    onValueChange = { writeInstead = it },
                )
                Spacer(Modifier.height(16.dp))
                YawpInkButton(
                    text = "Add word",
                    enabled = heardAs.trim().isNotEmpty(),
                    onClick = ::submit,
                )
                }

                YawpSectionTitle(
                    "Taught",
                    modifier = Modifier.padding(start = 24.dp, end = 24.dp, top = 34.dp, bottom = 4.dp),
                )
                if (replacements.isEmpty()) {
                    Text(
                        text = "Nothing yet.",
                        fontSize = 15.sp,
                        color = colors.dim,
                        modifier = Modifier.padding(horizontal = 24.dp, vertical = 10.dp),
                    )
                } else {
                    for (rule in replacements.asReversed()) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(start = 24.dp, end = 12.dp, top = 4.dp, bottom = 4.dp),
                        ) {
                            Text(
                                text = buildAnnotatedString {
                                    withStyle(SpanStyle(color = colors.dim)) { append(rule.from) }
                                    withStyle(SpanStyle(color = colors.dim)) { append("  →  ") }
                                    if (rule.to.isEmpty()) {
                                        withStyle(SpanStyle(color = colors.dim)) { append("left out") }
                                    } else {
                                        append(rule.to)
                                    }
                                },
                                fontFamily = NewsreaderFontFamily,
                                fontSize = 19.sp,
                                color = colors.ink,
                                modifier = Modifier.weight(1f),
                            )
                            YawpToolIconButton(
                                iconRes = R.drawable.ic_delete,
                                description = "Remove ${rule.from}",
                                onClick = {
                                    onUpdateSettings { settings ->
                                        settings.copy(
                                            replacements = settings.replacements.filterNot {
                                                it.from == rule.from
                                            },
                                        )
                                    }
                                },
                            )
                        }
                    }
                }
                Spacer(Modifier.height(28.dp))
            }
        }
    }
}

@Composable
private fun HairlineField(
    label: String,
    value: String,
    placeholder: String,
    onValueChange: (String) -> Unit,
) {
    val colors = LocalYawpColors.current
    var focused by remember { mutableStateOf(false) }

    Column(modifier = Modifier.fillMaxWidth()) {
        Text(label, fontSize = 12.sp, color = colors.dim)
        Spacer(Modifier.height(4.dp))
        Box(
            contentAlignment = Alignment.CenterStart,
            modifier = Modifier
                .fillMaxWidth()
                .height(38.dp),
        ) {
            if (value.isEmpty()) {
                Text(placeholder, fontSize = 14.5.sp, color = colors.dim.copy(alpha = 0.65f))
            }
            BasicTextField(
                value = value,
                onValueChange = onValueChange,
                singleLine = true,
                cursorBrush = SolidColor(colors.coral),
                textStyle = TextStyle(fontSize = 16.sp, color = colors.ink),
                modifier = Modifier
                    .fillMaxWidth()
                    .onFocusChanged { focused = it.isFocused },
            )
        }
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .height(1.dp)
                .background(if (focused) colors.ink else colors.line),
        )
    }
}
