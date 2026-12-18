package io.github.bebhuvan.yawp.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import kotlinx.coroutines.delay
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.bebhuvan.yawp.R
import io.github.bebhuvan.yawp.data.Settings
import io.github.bebhuvan.yawp.data.TextTransformer
import io.github.bebhuvan.yawp.data.TransformPreset
import io.github.bebhuvan.yawp.ui.components.YawpButtonShape
import io.github.bebhuvan.yawp.ui.components.YawpHairline
import io.github.bebhuvan.yawp.ui.components.YawpLineButton
import io.github.bebhuvan.yawp.ui.components.YawpSectionTitle
import io.github.bebhuvan.yawp.ui.components.YawpToolIconButton
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors

/**
 * Configures the Pages folder (app default or Obsidian/Syncthing SAF folder) and
 * on-demand BYOK OpenAI-compatible AI Polish presets (DECISIONS.md D36).
 */
@Composable
fun PolishScreen(
    settings: Settings,
    pagesLocation: String,
    onBack: () -> Unit,
    onPickPagesFolder: () -> Unit,
    onResetPagesFolder: () -> Unit,
    onUpdateSettings: ((Settings) -> Settings) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    var showApiKey by remember { mutableStateOf(false) }
    var newPresetName by remember { mutableStateOf("") }
    var newPresetInstruction by remember { mutableStateOf("") }

    var baseUrlDraft by remember(settings.transform.baseUrl) { mutableStateOf(settings.transform.baseUrl) }
    var modelDraft by remember(settings.transform.model) { mutableStateOf(settings.transform.model) }
    var apiKeyDraft by remember(settings.transform.apiKey) { mutableStateOf(settings.transform.apiKey) }

    fun flushTransformDraft() {
        val next = settings.transform.copy(
            baseUrl = baseUrlDraft,
            model = modelDraft,
            apiKey = apiKeyDraft,
        )
        if (next != settings.transform) {
            onUpdateSettings { it.copy(transform = next) }
        }
    }

    LaunchedEffect(baseUrlDraft, modelDraft, apiKeyDraft) {
        delay(400)
        flushTransformDraft()
    }

    val latestFlush by androidx.compose.runtime.rememberUpdatedState(::flushTransformDraft)
    DisposableEffect(Unit) {
        onDispose { latestFlush() }
    }

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(colors.paper),
    ) {
        SubpageTopBar(title = "Pages & Polish", onBack = onBack)

        Box(
            contentAlignment = Alignment.TopCenter,
            modifier = Modifier.fillMaxSize(),
        ) {
            Column(
                modifier = Modifier
                    .widthIn(max = 680.dp)
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 20.dp, vertical = 16.dp),
            ) {
                // Pages folder
                YawpSectionTitle("Pages folder")
                Spacer(Modifier.height(4.dp))
                Text(
                    text = "Long-form pages are stored as plain Markdown (.md) files. Point this at an Obsidian vault or Syncthing folder to sync with desktop yawp.",
                    fontSize = 13.sp,
                    lineHeight = 19.sp,
                    color = colors.dim,
                )
                Spacer(Modifier.height(10.dp))
                Text(
                    text = pagesLocation,
                    fontSize = 13.5.sp,
                    fontWeight = FontWeight.Medium,
                    color = colors.ink,
                )
                Spacer(Modifier.height(12.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    YawpLineButton(
                        text = "Choose folder…",
                        leadingIconRes = R.drawable.ic_folder,
                        onClick = onPickPagesFolder,
                    )
                    if (settings.pagesTreeUri != null) {
                        YawpLineButton(
                            text = "Reset to default",
                            onClick = onResetPagesFolder,
                        )
                    }
                }

                Spacer(Modifier.height(28.dp))
                YawpHairline()
                Spacer(Modifier.height(24.dp))

                // AI Polish (BYOK)
                YawpSectionTitle("AI Polish (BYOK)")
                Spacer(Modifier.height(4.dp))
                Text(
                    text = "Runs only when you tap Polish on a Page. Never used on the hot path of live voice typing. Works with OpenRouter, Gemini, OpenAI, or local Ollama.",
                    fontSize = 13.sp,
                    lineHeight = 19.sp,
                    color = colors.dim,
                )
                Spacer(Modifier.height(12.dp))

                Row(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    modifier = Modifier
                        .fillMaxWidth()
                        .horizontalScroll(rememberScrollState()),
                ) {
                    ProviderChip("OpenRouter") {
                        baseUrlDraft = "https://openrouter.ai/api/v1"
                        modelDraft = "google/gemini-2.5-flash"
                        onUpdateSettings {
                            it.copy(
                                transform = it.transform.copy(
                                    baseUrl = "https://openrouter.ai/api/v1",
                                    model = "google/gemini-2.5-flash",
                                    apiKey = apiKeyDraft,
                                ),
                            )
                        }
                    }
                    ProviderChip("Gemini") {
                        baseUrlDraft = "https://generativelanguage.googleapis.com/v1beta/openai"
                        modelDraft = "gemini-2.5-flash"
                        onUpdateSettings {
                            it.copy(
                                transform = it.transform.copy(
                                    baseUrl = "https://generativelanguage.googleapis.com/v1beta/openai",
                                    model = "gemini-2.5-flash",
                                    apiKey = apiKeyDraft,
                                ),
                            )
                        }
                    }
                    ProviderChip("OpenAI") {
                        baseUrlDraft = "https://api.openai.com/v1"
                        modelDraft = "gpt-4o-mini"
                        onUpdateSettings {
                            it.copy(
                                transform = it.transform.copy(
                                    baseUrl = "https://api.openai.com/v1",
                                    model = "gpt-4o-mini",
                                    apiKey = apiKeyDraft,
                                ),
                            )
                        }
                    }
                    ProviderChip("Local Ollama") {
                        baseUrlDraft = "http://127.0.0.1:11434/v1"
                        modelDraft = "llama3.2"
                        apiKeyDraft = ""
                        onUpdateSettings {
                            it.copy(
                                transform = it.transform.copy(
                                    baseUrl = "http://127.0.0.1:11434/v1",
                                    model = "llama3.2",
                                    apiKey = "",
                                ),
                            )
                        }
                    }
                }

                Spacer(Modifier.height(16.dp))
                PolishField(
                    label = "Base URL",
                    value = baseUrlDraft,
                    placeholder = "https://openrouter.ai/api/v1",
                    onValueChange = { baseUrlDraft = it },
                )
                Spacer(Modifier.height(12.dp))
                PolishField(
                    label = "Model",
                    value = modelDraft,
                    placeholder = "google/gemini-2.5-flash",
                    onValueChange = { modelDraft = it },
                )
                Spacer(Modifier.height(12.dp))
                Row(
                    verticalAlignment = Alignment.Bottom,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Box(modifier = Modifier.weight(1f)) {
                        PolishField(
                            label = "API key (stored privately on device; optional for localhost)",
                            value = apiKeyDraft,
                            placeholder = "sk-…",
                            masked = !showApiKey,
                            onValueChange = { apiKeyDraft = it },
                        )
                    }
                    Spacer(Modifier.width(8.dp))
                    Text(
                        text = if (showApiKey) "Hide" else "Show",
                        fontSize = 12.5.sp,
                        fontWeight = FontWeight.SemiBold,
                        color = colors.dim,
                        modifier = Modifier
                            .clip(YawpButtonShape)
                            .clickable { showApiKey = !showApiKey }
                            .padding(horizontal = 8.dp, vertical = 10.dp),
                    )
                }

                Spacer(Modifier.height(28.dp))
                YawpHairline()
                Spacer(Modifier.height(24.dp))

                // Presets
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    YawpSectionTitle("Polish presets", modifier = Modifier.weight(1f))
                    YawpLineButton(
                        text = "Restore defaults",
                        onClick = {
                            onUpdateSettings { it.copy(presets = TextTransformer.defaultPresets()) }
                        },
                    )
                }
                Spacer(Modifier.height(10.dp))
                YawpHairline()
                for (preset in settings.presets) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(vertical = 12.dp),
                    ) {
                        Column(modifier = Modifier.weight(1f).padding(end = 8.dp)) {
                            Text(preset.name, fontSize = 15.sp, color = colors.ink)
                            Spacer(Modifier.height(2.dp))
                            Text(
                                text = preset.instruction,
                                fontSize = 12.5.sp,
                                lineHeight = 18.sp,
                                color = colors.dim,
                            )
                        }
                        YawpToolIconButton(
                            iconRes = R.drawable.ic_delete,
                            description = "Remove ${preset.name}",
                            onClick = {
                                onUpdateSettings { s ->
                                    s.copy(presets = s.presets.filterNot { it.name == preset.name })
                                }
                            },
                        )
                    }
                    YawpHairline()
                }

                Spacer(Modifier.height(18.dp))
                PolishField(
                    label = "New preset name",
                    value = newPresetName,
                    placeholder = "e.g. Executive summary",
                    onValueChange = { newPresetName = it },
                )
                Spacer(Modifier.height(10.dp))
                PolishField(
                    label = "Instruction",
                    value = newPresetInstruction,
                    placeholder = "Summarize the key points in 3 bullets…",
                    singleLine = false,
                    onValueChange = { newPresetInstruction = it },
                )
                Spacer(Modifier.height(12.dp))
                Box(modifier = Modifier.fillMaxWidth(), contentAlignment = Alignment.CenterEnd) {
                    YawpLineButton(
                        text = "Add preset",
                        enabled = newPresetName.trim().isNotEmpty() && newPresetInstruction.trim().isNotEmpty(),
                        onClick = {
                            val name = newPresetName.trim()
                            val inst = newPresetInstruction.trim()
                            onUpdateSettings { s ->
                                val filtered = s.presets.filterNot { it.name.equals(name, ignoreCase = true) }
                                s.copy(presets = filtered + TransformPreset(name, inst))
                            }
                            newPresetName = ""
                            newPresetInstruction = ""
                        },
                    )
                }
                Spacer(Modifier.height(28.dp))
            }
        }
    }
}

@Composable
private fun ProviderChip(label: String, onClick: () -> Unit) {
    val colors = LocalYawpColors.current
    Box(
        modifier = Modifier
            .clip(YawpButtonShape)
            .background(colors.field)
            .border(1.dp, colors.line, YawpButtonShape)
            .clickable(onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 6.dp),
    ) {
        Text(text = label, fontSize = 12.5.sp, fontWeight = FontWeight.Medium, color = colors.ink)
    }
}

@Composable
private fun PolishField(
    label: String,
    value: String,
    placeholder: String,
    onValueChange: (String) -> Unit,
    masked: Boolean = false,
    singleLine: Boolean = true,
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
                .padding(vertical = 6.dp),
        ) {
            if (value.isEmpty()) {
                Text(placeholder, fontSize = 14.5.sp, color = colors.dim.copy(alpha = 0.6f))
            }
            BasicTextField(
                value = value,
                onValueChange = onValueChange,
                singleLine = singleLine,
                visualTransformation = if (masked) PasswordVisualTransformation() else VisualTransformation.None,
                cursorBrush = SolidColor(colors.coral),
                textStyle = TextStyle(fontSize = 14.5.sp, color = colors.ink, lineHeight = 20.sp),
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
