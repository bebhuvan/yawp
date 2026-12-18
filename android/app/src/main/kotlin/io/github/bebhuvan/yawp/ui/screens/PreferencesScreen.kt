package io.github.bebhuvan.yawp.ui.screens

import androidx.compose.animation.AnimatedVisibility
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
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.bebhuvan.yawp.R
import io.github.bebhuvan.yawp.data.Appearance
import io.github.bebhuvan.yawp.data.Keep
import io.github.bebhuvan.yawp.data.Settings
import io.github.bebhuvan.yawp.data.UnfinishedRecording
import io.github.bebhuvan.yawp.engine.YawpUiState
import io.github.bebhuvan.yawp.ui.components.YawpButtonShape
import io.github.bebhuvan.yawp.ui.components.YawpConfirmDialog
import io.github.bebhuvan.yawp.ui.components.YawpHairline
import io.github.bebhuvan.yawp.ui.components.YawpSoftButton
import io.github.bebhuvan.yawp.ui.components.YawpSectionTitle
import io.github.bebhuvan.yawp.ui.components.YawpSwitch
import io.github.bebhuvan.yawp.ui.components.YawpToolIconButton
import io.github.bebhuvan.yawp.ui.theme.Formatters
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors
import io.github.bebhuvan.yawp.ui.theme.NewsreaderFontFamily
import java.util.Locale
import kotlin.math.roundToInt

@Composable
fun PreferencesScreen(
    state: YawpUiState,
    hasMicPermission: Boolean,
    isImeEnabled: Boolean,
    isImeSelected: Boolean,
    isAccessibilityEnabled: Boolean,
    onBack: () -> Unit,
    onRequestMicPermission: () -> Unit,
    onOpenImeSettings: () -> Unit,
    onShowImePicker: () -> Unit,
    onOpenAccessibilitySettings: () -> Unit,
    onOpenAppDetailsSettings: () -> Unit,
    onOpenModels: () -> Unit,
    onOpenWords: () -> Unit,
    onOpenPolish: () -> Unit,
    onUpdateSettings: ((Settings) -> Settings) -> Unit,
    onClearHistory: () -> Unit,
    onRetryUnfinished: (UnfinishedRecording) -> Unit,
    onDeleteUnfinished: (UnfinishedRecording) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    var confirmClear by remember { mutableStateOf(false) }
    var testFieldVisible by remember { mutableStateOf(false) }
    var testDraft by remember { mutableStateOf("") }

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(colors.paper),
    ) {
        SubpageTopBar(title = "Preferences", onBack = onBack)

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
                if (state.unfinished.isNotEmpty()) {
                    YawpSectionTitle("Unfinished recordings")
                    Spacer(Modifier.height(4.dp))
                    Text(
                        text = "Dictations that failed, kept so they are not lost. Trying again uses the model chosen now; the text goes to history.",
                        fontSize = 13.sp,
                        color = colors.dim,
                    )
                    Spacer(Modifier.height(10.dp))
                    YawpHairline()
                    for (rec in state.unfinished) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(vertical = 12.dp),
                        ) {
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    text = Formatters.unfinishedTime(rec.at),
                                    fontSize = 15.sp,
                                    color = colors.ink,
                                )
                                Text(
                                    text = Formatters.duration(rec.seconds),
                                    fontSize = 12.5.sp,
                                    color = colors.dim,
                                )
                            }
                            YawpSoftButton(
                                text = "Try again",
                                onClick = { onRetryUnfinished(rec) },
                            )
                            Spacer(Modifier.width(6.dp))
                            YawpToolIconButton(
                                iconRes = R.drawable.ic_delete,
                                description = "Delete recording",
                                onClick = { onDeleteUnfinished(rec) },
                            )
                        }
                        YawpHairline()
                    }
                    Spacer(Modifier.height(28.dp))
                }

                // Floating mic over Gboard (opt-in)
                YawpSectionTitle("Floating mic (over Gboard)")
                Spacer(Modifier.height(4.dp))
                Text(
                    text = "Shows a small draggable mic capsule above Gboard whenever a text field is open — tap or hold to dictate without switching keyboards.",
                    fontSize = 13.sp,
                    color = colors.dim,
                )
                Spacer(Modifier.height(10.dp))
                YawpHairline()
                SwitchSettingRow(
                    title = "Floating mic capsule",
                    subtitle = if (state.settings.floatingCapsule && isAccessibilityEnabled) {
                        "Active — appears automatically when typing"
                    } else if (state.settings.floatingCapsule) {
                        "Turn on yawp Floating Mic in Accessibility settings below"
                    } else {
                        "Off — enable for 1-tap dictation over Gboard"
                    },
                    checked = state.settings.floatingCapsule,
                    onCheckedChange = { checked ->
                        onUpdateSettings { it.copy(floatingCapsule = checked) }
                        if (checked && !isAccessibilityEnabled) {
                            onOpenAccessibilitySettings()
                        }
                    },
                )
                ActionSettingRow(
                    title = "Accessibility service",
                    subtitle = if (isAccessibilityEnabled) {
                        "Enabled (yawp Floating Mic)"
                    } else {
                        "Enable yawp Floating Mic in Accessibility. On sideloaded APKs, first open App info → ⋮ → Allow restricted settings."
                    },
                    buttonText = if (isAccessibilityEnabled) "Settings" else "Enable",
                    onClick = onOpenAccessibilitySettings,
                )
                if (!isAccessibilityEnabled) {
                    ActionSettingRow(
                        title = "Allow restricted settings",
                        subtitle = "One-time Android 14+ step for APK installs: open App info, tap ⋮ at top right, then Allow restricted settings",
                        buttonText = "App info",
                        onClick = onOpenAppDetailsSettings,
                    )
                }

                Spacer(Modifier.height(28.dp))

                // Keyboard setup
                YawpSectionTitle("Voice keyboard")
                Spacer(Modifier.height(10.dp))
                YawpHairline()
                ActionSettingRow(
                    title = "Microphone access",
                    subtitle = if (hasMicPermission) "Allowed" else "Needed before voice typing can listen",
                    buttonText = if (hasMicPermission) "Allowed" else "Allow",
                    buttonEnabled = !hasMicPermission,
                    onClick = onRequestMicPermission,
                )
                ActionSettingRow(
                    title = "yawp Voice keyboard",
                    subtitle = if (isImeEnabled) {
                        if (isImeSelected) {
                            "Enabled and active (keep Gboard as default and switch to yawp when dictating)"
                        } else {
                            "Enabled in Android settings — switch to it via the nav-bar keyboard icon"
                        }
                    } else {
                        "Not yet enabled in Android keyboard settings"
                    },
                    buttonText = "Settings",
                    onClick = onOpenImeSettings,
                )
                SwitchSettingRow(
                    title = "Auto-start listening",
                    subtitle = "Start listening the moment yawp Voice opens (skipped on passwords)",
                    checked = state.settings.autoStartListening,
                    onCheckedChange = { checked ->
                        onUpdateSettings { it.copy(autoStartListening = checked) }
                    },
                )
                SwitchSettingRow(
                    title = "Auto-return to keyboard",
                    subtitle = "Switch straight back to Gboard after tapping Done or Cancel",
                    checked = state.settings.autoReturnKeyboard,
                    onCheckedChange = { checked ->
                        onUpdateSettings { it.copy(autoReturnKeyboard = checked) }
                    },
                )
                ActionSettingRow(
                    title = "Switch keyboard",
                    subtitle = "Open Android's keyboard picker",
                    buttonText = "Choose",
                    onClick = onShowImePicker,
                )
                ActionSettingRow(
                    title = "Try voice typing",
                    subtitle = "Open a test line right here to test yawp Voice or the floating mic",
                    buttonText = if (testFieldVisible) "Hide" else "Try",
                    onClick = { testFieldVisible = !testFieldVisible },
                )
                AnimatedVisibility(visible = testFieldVisible) {
                    Column(modifier = Modifier.padding(vertical = 12.dp)) {
                        Box(
                            modifier = Modifier
                                .fillMaxWidth()
                                .background(colors.field, YawpButtonShape)
                                .border(1.dp, colors.line, YawpButtonShape)
                                .padding(12.dp),
                        ) {
                            if (testDraft.isEmpty()) {
                                Text(
                                    text = "Tap here, switch to yawp Voice, and speak…",
                                    fontSize = 14.5.sp,
                                    color = colors.dim,
                                )
                            }
                            BasicTextField(
                                value = testDraft,
                                onValueChange = { testDraft = it },
                                cursorBrush = SolidColor(colors.coral),
                                textStyle = TextStyle(fontSize = 15.sp, color = colors.ink),
                                modifier = Modifier.fillMaxWidth(),
                            )
                        }
                        YawpHairline(Modifier.padding(top = 12.dp))
                    }
                }

                Spacer(Modifier.height(28.dp))

                // Dictation
                YawpSectionTitle("Dictation")
                Spacer(Modifier.height(10.dp))
                YawpHairline()
                ActionSettingRow(
                    title = "Speech models",
                    subtitle = "Current: ${state.settings.model}",
                    buttonText = "Manage",
                    onClick = onOpenModels,
                )
                ActionSettingRow(
                    title = "Words",
                    subtitle = "${state.settings.replacements.size} custom replacements",
                    buttonText = "Edit",
                    onClick = onOpenWords,
                )
                ActionSettingRow(
                    title = "Pages & AI Polish",
                    subtitle = "Plain-Markdown folder and on-demand BYOK editing",
                    buttonText = "Configure",
                    onClick = onOpenPolish,
                )
                SwitchSettingRow(
                    title = "Spoken commands",
                    subtitle = "Say \"new paragraph\", \"new line\", or \"scratch that\"",
                    checked = state.settings.spokenCommands,
                    onCheckedChange = { checked ->
                        onUpdateSettings { it.copy(spokenCommands = checked) }
                    },
                )
                SwitchSettingRow(
                    title = "Drop filler words",
                    subtitle = "Remove um, uh, er, and hmm automatically",
                    checked = state.settings.dropFillers,
                    onCheckedChange = { checked ->
                        onUpdateSettings { it.copy(dropFillers = checked) }
                    },
                )
                StepperRow(
                    title = "Pause that ends a phrase",
                    subtitle = "Seconds. Shorter shows text sooner; longer keeps sentences whole",
                    valueLabel = String.format(Locale.US, "%.1f s", state.settings.pauseSeconds),
                    canDecrease = state.settings.pauseSeconds > Settings.PAUSE_MIN + 0.01f,
                    canIncrease = state.settings.pauseSeconds < Settings.PAUSE_MAX - 0.01f,
                    onDecrease = {
                        val next = ((state.settings.pauseSeconds - 0.1f) * 10f).roundToInt() / 10f
                        onUpdateSettings {
                            it.copy(pauseSeconds = next.coerceIn(Settings.PAUSE_MIN, Settings.PAUSE_MAX))
                        }
                    },
                    onIncrease = {
                        val next = ((state.settings.pauseSeconds + 0.1f) * 10f).roundToInt() / 10f
                        onUpdateSettings {
                            it.copy(pauseSeconds = next.coerceIn(Settings.PAUSE_MIN, Settings.PAUSE_MAX))
                        }
                    },
                )
                SwitchSettingRow(
                    title = "Sounds",
                    subtitle = "A soft chime when recording starts and stops",
                    checked = state.settings.sounds,
                    onCheckedChange = { checked ->
                        onUpdateSettings { it.copy(sounds = checked) }
                    },
                )
                StepperRow(
                    title = "Processor threads",
                    subtitle = "4 is fastest on most devices",
                    valueLabel = state.settings.threads.toString(),
                    canDecrease = state.settings.threads > Settings.THREADS_MIN,
                    canIncrease = state.settings.threads < Settings.THREADS_MAX,
                    onDecrease = {
                        onUpdateSettings {
                            it.copy(threads = (it.threads - 1).coerceIn(Settings.THREADS_MIN, Settings.THREADS_MAX))
                        }
                    },
                    onIncrease = {
                        onUpdateSettings {
                            it.copy(threads = (it.threads + 1).coerceIn(Settings.THREADS_MIN, Settings.THREADS_MAX))
                        }
                    },
                )

                Spacer(Modifier.height(28.dp))

                // History
                YawpSectionTitle("History")
                Spacer(Modifier.height(4.dp))
                Text(
                    text = "Kept privately on this device only",
                    fontSize = 13.sp,
                    color = colors.dim,
                )
                Spacer(Modifier.height(10.dp))
                YawpHairline()
                ChoiceGroupRow(
                    title = "Keep dictations",
                    subtitle = "Starred dictations are always kept",
                    options = Keep.entries.map { it to it.label },
                    selected = state.settings.keep,
                    onSelect = { keep -> onUpdateSettings { it.copy(keep = keep) } },
                )
                ActionSettingRow(
                    title = "Delete all dictations",
                    subtitle = "Starred ones too. This cannot be undone",
                    buttonText = "Delete all…",
                    destructive = true,
                    onClick = { confirmClear = true },
                )

                Spacer(Modifier.height(28.dp))

                // Appearance
                YawpSectionTitle("Appearance")
                Spacer(Modifier.height(10.dp))
                YawpHairline()
                ChoiceGroupRow(
                    title = "Theme",
                    subtitle = "Light, dark, or match the system",
                    options = Appearance.entries.map { it to it.label },
                    selected = state.settings.appearance,
                    onSelect = { appearance -> onUpdateSettings { it.copy(appearance = appearance) } },
                )
                Spacer(Modifier.height(28.dp))
            }
        }
    }

    if (confirmClear) {
        YawpConfirmDialog(
            title = "Delete all dictations?",
            body = "Every dictation in history, starred ones included, is deleted for good.",
            confirmLabel = "Delete all",
            destructive = true,
            onConfirm = {
                confirmClear = false
                onClearHistory()
            },
            onDismiss = { confirmClear = false },
        )
    }
}

@Composable
fun SubpageTopBar(
    title: String,
    onBack: () -> Unit,
) {
    val colors = LocalYawpColors.current
    Column(modifier = Modifier.fillMaxWidth()) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .height(56.dp)
                .padding(horizontal = 12.dp),
        ) {
            YawpToolIconButton(
                iconRes = R.drawable.ic_arrow_back,
                description = "Back",
                tint = colors.ink,
                onClick = onBack,
            )
            Spacer(Modifier.width(8.dp))
            Text(
                text = title,
                fontFamily = NewsreaderFontFamily,
                fontSize = 22.sp,
                fontWeight = FontWeight.Medium,
                color = colors.ink,
            )
        }
        YawpHairline()
    }
}

@Composable
private fun ActionSettingRow(
    title: String,
    subtitle: String,
    buttonText: String,
    buttonEnabled: Boolean = true,
    destructive: Boolean = false,
    onClick: () -> Unit,
) {
    val colors = LocalYawpColors.current
    Column(modifier = Modifier.fillMaxWidth()) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .padding(vertical = 13.dp),
        ) {
            Column(modifier = Modifier.weight(1f).padding(end = 12.dp)) {
                Text(title, fontSize = 15.sp, color = colors.ink)
                Spacer(Modifier.height(2.dp))
                Text(subtitle, fontSize = 12.5.sp, color = colors.dim, lineHeight = 18.sp)
            }
            YawpSoftButton(
                text = buttonText,
                enabled = buttonEnabled,
                destructive = destructive,
                onClick = onClick,
            )
        }
        YawpHairline()
    }
}

@Composable
private fun SwitchSettingRow(
    title: String,
    subtitle: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
) {
    val colors = LocalYawpColors.current
    Column(modifier = Modifier.fillMaxWidth()) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .clickable { onCheckedChange(!checked) }
                .padding(vertical = 13.dp),
        ) {
            Column(modifier = Modifier.weight(1f).padding(end = 12.dp)) {
                Text(title, fontSize = 15.sp, color = colors.ink)
                Spacer(Modifier.height(2.dp))
                Text(subtitle, fontSize = 12.5.sp, color = colors.dim, lineHeight = 18.sp)
            }
            YawpSwitch(checked = checked, onCheckedChange = onCheckedChange)
        }
        YawpHairline()
    }
}

@Composable
private fun StepperRow(
    title: String,
    subtitle: String,
    valueLabel: String,
    canDecrease: Boolean,
    canIncrease: Boolean,
    onDecrease: () -> Unit,
    onIncrease: () -> Unit,
) {
    val colors = LocalYawpColors.current
    Column(modifier = Modifier.fillMaxWidth()) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .padding(vertical = 13.dp),
        ) {
            Column(modifier = Modifier.weight(1f).padding(end = 12.dp)) {
                Text(title, fontSize = 15.sp, color = colors.ink)
                Spacer(Modifier.height(2.dp))
                Text(subtitle, fontSize = 12.5.sp, color = colors.dim, lineHeight = 18.sp)
            }
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                StepButton("−", enabled = canDecrease, onClick = onDecrease)
                Text(
                    text = valueLabel,
                    style = TextStyle(
                        fontSize = 14.sp,
                        fontWeight = FontWeight.Medium,
                        color = colors.ink,
                        fontFeatureSettings = "tnum",
                    ),
                    modifier = Modifier.widthIn(min = 40.dp),
                )
                StepButton("+", enabled = canIncrease, onClick = onIncrease)
            }
        }
        YawpHairline()
    }
}

@Composable
private fun StepButton(label: String, enabled: Boolean, onClick: () -> Unit) {
    val colors = LocalYawpColors.current
    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .size(32.dp)
            .clip(YawpButtonShape)
            .border(1.dp, colors.line, YawpButtonShape)
            .clickable(enabled = enabled, onClick = onClick),
    ) {
        Text(
            text = label,
            fontSize = 16.sp,
            fontWeight = FontWeight.SemiBold,
            color = if (enabled) colors.ink else colors.dim.copy(alpha = 0.4f),
        )
    }
}

@Composable
private fun <T> ChoiceGroupRow(
    title: String,
    subtitle: String,
    options: List<Pair<T, String>>,
    selected: T,
    onSelect: (T) -> Unit,
) {
    val colors = LocalYawpColors.current
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 13.dp),
    ) {
        Text(title, fontSize = 15.sp, color = colors.ink)
        Spacer(Modifier.height(2.dp))
        Text(subtitle, fontSize = 12.5.sp, color = colors.dim)
        Spacer(Modifier.height(10.dp))
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            for ((value, label) in options) {
                val active = value == selected
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(YawpButtonShape)
                        .background(if (active) colors.field else colors.paper)
                        .clickable { onSelect(value) }
                        .padding(horizontal = 12.dp, vertical = 9.dp),
                ) {
                    RadioMark(selected = active, enabled = true)
                    Spacer(Modifier.width(10.dp))
                    Text(
                        text = label,
                        fontSize = 14.sp,
                        fontWeight = if (active) FontWeight.SemiBold else FontWeight.Normal,
                        color = colors.ink,
                    )
                }
            }
        }
    }
    YawpHairline()
}

@Composable
fun RadioMark(selected: Boolean, enabled: Boolean) {
    val colors = LocalYawpColors.current
    val ringColor = when {
        !enabled -> colors.line
        selected -> colors.ink
        else -> colors.dim.copy(alpha = 0.5f)
    }
    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .size(18.dp)
            .clip(RoundedCornerShape(9.dp))
            .background(if (selected && enabled) colors.ink else colors.paper)
            .border(1.5.dp, ringColor, RoundedCornerShape(9.dp)),
    ) {
        if (selected && enabled) {
            Box(
                modifier = Modifier
                    .size(6.dp)
                    .clip(RoundedCornerShape(3.dp))
                    .background(colors.paper),
            )
        }
    }
}
