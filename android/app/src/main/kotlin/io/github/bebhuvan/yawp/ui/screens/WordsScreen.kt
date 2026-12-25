package io.github.bebhuvan.yawp.ui.screens

import androidx.compose.ui.text.withStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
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
import io.github.bebhuvan.yawp.data.Settings
import io.github.bebhuvan.yawp.ui.components.YawpSectionTitle
import io.github.bebhuvan.yawp.ui.components.YawpToolIconButton
import io.github.bebhuvan.yawp.ui.theme.AlbertSans
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors

@Composable
fun WordsScreen(
    settings: Settings,
    onBack: () -> Unit,
    onUpdateSettings: ((Settings) -> Settings) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    val vocabulary = settings.vocabulary
    val replacements = settings.looseReplacements()
    var vocabInput by remember { mutableStateOf("") }
    var misheardInput by remember { mutableStateOf("") }
    var heardAs by remember { mutableStateOf("") }
    var writeInstead by remember { mutableStateOf("") }

    val typedWords = separated(vocabInput)

    fun submitVocabulary() {
        // With several words, it would be unclear whose mishearings these are.
        val misheard = if (typedWords.size == 1) separated(misheardInput) else emptyList()
        if (typedWords.isEmpty()) return
        onUpdateSettings { typedWords.fold(it) { settings, word -> settings.remember(word, misheard) } }
        vocabInput = ""
        misheardInput = ""
    }

    fun submit() {
        val from = heardAs.trim()
        val to = writeInstead.trim()
        if (from.isEmpty()) return
        onUpdateSettings { it.replaceWith(from, to) }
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
                    intro = "Teach yawp names and terms you use. Parakeet listens for your vocabulary; exact replacements always swap one phrase for another.",
                )
                Spacer(Modifier.height(22.dp))
                Column(modifier = Modifier.padding(horizontal = 24.dp)) {
                    YawpSectionTitle("Personal vocabulary")
                    Spacer(Modifier.height(6.dp))
                    Text(
                        text = "Names, places and terms Parakeet listens for and Auto-clean spells right. If yawp still hears one as something else, say what: it then writes your word instead. Separate several with commas.",
                        fontSize = 13.5.sp,
                        lineHeight = 19.sp,
                        color = colors.dim,
                    )
                    Spacer(Modifier.height(10.dp))
                    HairlineField(
                        label = "Name or term",
                        value = vocabInput,
                        placeholder = "e.g. Bhuvan, Bengaluru, Sanskrit, Karthik",
                        onValueChange = { vocabInput = it },
                    )
                    if (typedWords.size <= 1) {
                        Spacer(Modifier.height(12.dp))
                        HairlineField(
                            label = "Also heard as (optional)",
                            value = misheardInput,
                            placeholder = "e.g. bhuvin, bhoo van",
                            onValueChange = { misheardInput = it },
                        )
                    }
                    Spacer(Modifier.height(14.dp))
                    YawpInkButton(
                        text = "Add to vocabulary",
                        enabled = vocabInput.trim().isNotEmpty(),
                        onClick = ::submitVocabulary,
                    )
                }
                if (vocabulary.isNotEmpty()) {
                    Spacer(Modifier.height(10.dp))
                    for (term in vocabulary.asReversed()) {
                        WordRow(
                            text = AnnotatedString(term),
                            removes = term,
                            onRemove = { onUpdateSettings { it.forget(term) } },
                        )
                        for (heard in settings.heardAs(term)) {
                            WordRow(
                                text = AnnotatedString("also heard as $heard"),
                                removes = heard,
                                onRemove = { onUpdateSettings { it.withoutReplacement(heard) } },
                                mishearing = true,
                            )
                        }
                    }
                }

                Spacer(Modifier.height(32.dp))
                Column(modifier = Modifier.padding(horizontal = 24.dp)) {
                YawpSectionTitle("Exact replacements")
                Spacer(Modifier.height(10.dp))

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
                        WordRow(
                            text = buildAnnotatedString {
                                withStyle(SpanStyle(color = colors.dim)) { append("${rule.from}  →  ") }
                                if (rule.to.isEmpty()) {
                                    withStyle(SpanStyle(color = colors.dim)) { append("left out") }
                                } else {
                                    append(rule.to)
                                }
                            },
                            removes = rule.from,
                            onRemove = { onUpdateSettings { it.withoutReplacement(rule.from) } },
                        )
                    }
                }
                Spacer(Modifier.height(28.dp))
            }
        }
    }
}

/** What is between the commas of [text]. */
private fun separated(text: String): List<String> =
    text.split(',', '\n').map { it.trim() }.filter { it.isNotEmpty() }

/** One thing taught, with a bin that takes it out. A [mishearing] sits under its word. */
@Composable
private fun WordRow(
    text: AnnotatedString,
    removes: String,
    onRemove: () -> Unit,
    mishearing: Boolean = false,
) {
    val colors = LocalYawpColors.current
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier
            .fillMaxWidth()
            .padding(start = if (mishearing) 40.dp else 24.dp, end = 12.dp, top = 2.dp, bottom = 2.dp),
    ) {
        Text(
            text = text,
            fontSize = if (mishearing) 15.sp else 19.sp,
            color = if (mishearing) colors.dim else colors.ink,
            modifier = Modifier.weight(1f),
        )
        YawpToolIconButton(
            iconRes = R.drawable.ic_delete,
            description = "Remove $removes",
            onClick = onRemove,
        )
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
                cursorBrush = SolidColor(colors.ink),
                textStyle = TextStyle(fontFamily = AlbertSans, fontSize = 16.sp, color = colors.ink),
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
