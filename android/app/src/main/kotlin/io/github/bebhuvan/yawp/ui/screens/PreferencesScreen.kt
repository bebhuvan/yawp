package io.github.bebhuvan.yawp.ui.screens

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
import androidx.compose.foundation.border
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
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.bebhuvan.yawp.BuildConfig
import io.github.bebhuvan.yawp.core.ModelCatalog
import io.github.bebhuvan.yawp.data.Appearance
import io.github.bebhuvan.yawp.core.Dictation
import io.github.bebhuvan.yawp.data.Keep
import io.github.bebhuvan.yawp.data.Settings
import io.github.bebhuvan.yawp.data.SpeedLog
import io.github.bebhuvan.yawp.data.TextTransformer
import io.github.bebhuvan.yawp.data.UnfinishedRecording
import io.github.bebhuvan.yawp.data.expiring
import io.github.bebhuvan.yawp.engine.YawpUiState
import io.github.bebhuvan.yawp.core.ExportFormat
import io.github.bebhuvan.yawp.ui.components.YawpButtonShape
import io.github.bebhuvan.yawp.ui.components.YawpChoiceRow
import io.github.bebhuvan.yawp.ui.components.YawpConfirmDialog
import io.github.bebhuvan.yawp.ui.components.YawpLinkRow
import io.github.bebhuvan.yawp.ui.components.YawpPageHeader
import io.github.bebhuvan.yawp.ui.components.YawpSectionTitle
import io.github.bebhuvan.yawp.ui.components.YawpStepperRow
import io.github.bebhuvan.yawp.ui.components.YawpSwitchRow
import io.github.bebhuvan.yawp.ui.components.YawpTextButton
import io.github.bebhuvan.yawp.ui.theme.Formatters
import io.github.bebhuvan.yawp.ui.theme.AlbertSans
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors
import java.util.Locale
import kotlin.math.roundToInt

/**
 * Settings: the one page behind the lines in the header (DECISIONS.md D42). Every row says what
 * it is set to, so you can see how yawp is set up without opening anything.
 */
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
    onOpenAbout: () -> Unit,
    onExport: (List<Dictation>, ExportFormat) -> Unit,
    onCopySpeeds: (String) -> Unit,
    onUpdateSettings: ((Settings) -> Settings) -> Unit,
    onClearHistory: () -> Unit,
    onRetryUnfinished: (UnfinishedRecording) -> Unit,
    onDeleteUnfinished: (UnfinishedRecording) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    val settings = state.settings
    var confirmClear by remember { mutableStateOf(false) }
    var shorter by remember { mutableStateOf<ShorterHistory?>(null) }
    var accessibilityDisclosureOpen by remember { mutableStateOf(false) }
    var exportOpen by remember { mutableStateOf(false) }
    var testFieldVisible by remember { mutableStateOf(false) }
    var testDraft by remember { mutableStateOf("") }

    Box(
        contentAlignment = Alignment.TopCenter,
        modifier = modifier
            .fillMaxSize()
            .background(colors.paper),
    ) {
        Column(
            modifier = Modifier
                .widthIn(max = 680.dp)
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(bottom = 40.dp),
        ) {
            YawpPageHeader(title = "Settings", onBack = onBack)

            if (state.unfinished.isNotEmpty()) {
                Group("Not written yet")
                for (rec in state.unfinished) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(14.dp),
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 24.dp, vertical = 4.dp),
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(Formatters.unfinishedTime(rec.at), fontSize = 16.sp, color = colors.ink)
                            Text(Formatters.duration(rec.seconds), fontSize = 13.5.sp, color = colors.dim)
                        }
                        YawpTextButton(text = "Try again", onClick = { onRetryUnfinished(rec) })
                        YawpTextButton(text = "Delete", onClick = { onDeleteUnfinished(rec) }, color = colors.dim)
                    }
                }
            }

            Group("Voice")
            YawpLinkRow(
                title = "Speech model",
                value = if (settings.model in state.installedModels) {
                    "${ModelCatalog.displayTitle(settings.model)}, on this phone"
                } else {
                    if (state.installedModels.isEmpty()) "None downloaded yet" else "Choose a model"
                },
                onClick = onOpenModels,
            )
            YawpLinkRow(
                title = "Words",
                value = run {
                    val vocab = settings.vocabulary.size
                    val taught = settings.looseReplacements().size
                    when {
                        vocab == 0 && taught == 0 -> "None yet. Teach yawp names and terms it mishears"
                        vocab > 0 && taught > 0 -> "${Formatters.plural(vocab, "name")}, ${Formatters.plural(taught, "replacement")}"
                        vocab > 0 -> "${Formatters.plural(vocab, "name")} in vocabulary"
                        else -> Formatters.plural(taught, "word") + " taught"
                    }
                },
                onClick = onOpenWords,
            )
            val autoCleanReady = TextTransformer.canAutoClean(settings.transform)
            YawpSwitchRow(
                title = "Auto-clean dictations",
                detail = when {
                    settings.autoClean && !autoCleanReady -> "Add your API key and model in Pages and Polish"
                    settings.autoClean -> "Uses ${settings.transform.model}, sentence by sentence as you speak; cancelling may not stop them"
                    else -> "Off. Tidies names, punctuation and questions with your AI model"
                },
                detailColor = if (settings.autoClean && !autoCleanReady) colors.warn else null,
                checked = settings.autoClean,
                onCheckedChange = { on ->
                    onUpdateSettings { it.copy(autoClean = on) }
                    if (on && !autoCleanReady) onOpenPolish()
                },
            )
            YawpSwitchRow(
                title = "Take orders",
                detail = "Say \"new paragraph\", \"new line\" or \"scratch that\"",
                checked = settings.spokenCommands,
                onCheckedChange = { on -> onUpdateSettings { it.copy(spokenCommands = on) } },
            )
            YawpSwitchRow(
                title = "Lose the ums",
                detail = "Um, uh, er and hmm",
                checked = settings.dropFillers,
                onCheckedChange = { on -> onUpdateSettings { it.copy(dropFillers = on) } },
            )
            YawpStepperRow(
                title = "Pause that ends a phrase",
                detail = "Shorter shows words sooner; longer keeps sentences whole",
                valueLabel = String.format(Locale.US, "%.1f s", settings.pauseSeconds),
                canDecrease = settings.pauseSeconds > Settings.PAUSE_MIN + 0.01f,
                canIncrease = settings.pauseSeconds < Settings.PAUSE_MAX - 0.01f,
                onDecrease = { onUpdateSettings { it.copy(pauseSeconds = stepPause(it.pauseSeconds, -1)) } },
                onIncrease = { onUpdateSettings { it.copy(pauseSeconds = stepPause(it.pauseSeconds, +1)) } },
            )

            Group("In other apps")
            if (!hasMicPermission) {
                YawpLinkRow(
                    title = "Microphone",
                    value = "Not allowed yet. Tap to allow",
                    valueColor = colors.warn,
                    onClick = onRequestMicPermission,
                )
            }
            YawpSwitchRow(
                title = "Floating mic",
                detail = when {
                    settings.floatingCapsule && !isAccessibilityEnabled -> "Needs Accessibility access, below"
                    settings.floatingCapsule -> "A small button over any keyboard while you type. " +
                        "It can't recognise private browsing: use the yawp keyboard there"
                    else -> "Off. A small button over any keyboard, to talk without switching"
                },
                detailColor = if (settings.floatingCapsule && !isAccessibilityEnabled) colors.warn else null,
                checked = settings.floatingCapsule,
                onCheckedChange = { on ->
                    if (on && !isAccessibilityEnabled) {
                        accessibilityDisclosureOpen = true
                    } else {
                        onUpdateSettings { it.copy(floatingCapsule = on) }
                    }
                },
            )
            if (settings.floatingCapsule && !isAccessibilityEnabled) {
                YawpLinkRow(
                    title = "Allow Accessibility access",
                    value = "Turn on \"yawp Floating Mic\" in Android's Accessibility settings",
                    onClick = { accessibilityDisclosureOpen = true },
                )
                YawpLinkRow(
                    title = "Greyed out there?",
                    value = "Installed from a file, Android asks once: App info, ⋮, Allow restricted settings",
                    onClick = onOpenAppDetailsSettings,
                )
            }
            YawpLinkRow(
                title = "yawp keyboard",
                value = when {
                    isImeEnabled && isImeSelected -> "On, and in use"
                    isImeEnabled -> "On. Switch to it with the keyboard button"
                    else -> "Not set up yet"
                },
                onClick = onOpenImeSettings,
            )
            YawpLinkRow(title = "Choose keyboard", value = null, onClick = onShowImePicker)
            YawpSwitchRow(
                title = "Listen as soon as it opens",
                detail = "The yawp keyboard starts listening right away, never in password fields",
                checked = settings.autoStartListening,
                onCheckedChange = { on -> onUpdateSettings { it.copy(autoStartListening = on) } },
            )
            YawpSwitchRow(
                title = "Back to your keyboard after",
                detail = "Returns to your usual keyboard after Done or Cancel",
                checked = settings.autoReturnKeyboard,
                onCheckedChange = { on -> onUpdateSettings { it.copy(autoReturnKeyboard = on) } },
            )
            YawpLinkRow(
                title = if (testFieldVisible) "Hide the test line" else "Try it here",
                value = if (testFieldVisible) null else "A line to talk into, right on this page",
                chevron = false,
                onClick = { testFieldVisible = !testFieldVisible },
            )
            AnimatedVisibility(visible = testFieldVisible) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 24.dp, vertical = 6.dp)
                        .clip(YawpButtonShape)
                        .background(colors.field)
                        .padding(14.dp),
                ) {
                    if (testDraft.isEmpty()) {
                        Text("Tap here, then talk", fontSize = 16.sp, color = colors.dim)
                    }
                    BasicTextField(
                        value = testDraft,
                        onValueChange = { testDraft = it },
                        cursorBrush = SolidColor(colors.ink),
                        textStyle = TextStyle(fontFamily = AlbertSans, fontSize = 16.sp, color = colors.ink),
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
            }

            Group("Pages")
            YawpLinkRow(
                title = "Pages and Polish",
                value = if (settings.pagesTreeUri == null) "Saved on this phone" else "Saved in your folder",
                onClick = onOpenPolish,
            )

            Group("History")
            YawpChoiceRow(
                title = "Keep dictations",
                detail = "Starred ones are always kept",
                options = Keep.entries.map { it to it.label },
                selected = settings.keep,
                onSelect = { keep ->
                    val count = expiring(state.history, keep, System.currentTimeMillis() / 1000L)
                    if (keep != settings.keep && count > 0) {
                        shorter = ShorterHistory(keep, count)
                    } else {
                        onUpdateSettings { it.copy(keep = keep) }
                    }
                },
            )
            YawpLinkRow(
                title = "Export all",
                value = Formatters.plural(state.history.size, "dictation"),
                onClick = { exportOpen = true },
            )
            YawpLinkRow(
                title = "Delete all dictations",
                value = "Starred ones too. This can't be undone",
                destructive = true,
                chevron = false,
                onClick = { confirmClear = true },
            )

            Group("Look and sound")
            YawpChoiceRow(
                title = "Theme",
                detail = null,
                options = Appearance.entries.map { it to it.label },
                selected = settings.appearance,
                onSelect = { appearance -> onUpdateSettings { it.copy(appearance = appearance) } },
            )
            YawpSwitchRow(
                title = "Make a little noise",
                detail = "A soft chime when listening starts and stops",
                checked = settings.sounds,
                onCheckedChange = { on -> onUpdateSettings { it.copy(sounds = on) } },
            )

            Group("Advanced")
            YawpLinkRow(
                title = "Speed",
                value = SpeedLog.summary(state.speeds, settings.model)
                    ?: "Shown after your first dictation with this model",
                chevron = false,
                onClick = { if (state.speeds.isNotEmpty()) onCopySpeeds(SpeedLog.table(state.speeds)) },
            )
            YawpStepperRow(
                title = "Processor threads",
                detail = "3 is a good start. Keep another number only if Speed gets better",
                valueLabel = settings.threads.toString(),
                canDecrease = settings.threads > Settings.THREADS_MIN,
                canIncrease = settings.threads < Settings.THREADS_MAX,
                onDecrease = { onUpdateSettings { it.copy(threads = (it.threads - 1).coerceIn(Settings.THREADS_MIN, Settings.THREADS_MAX)) } },
                onIncrease = { onUpdateSettings { it.copy(threads = (it.threads + 1).coerceIn(Settings.THREADS_MIN, Settings.THREADS_MAX)) } },
            )

            Spacer(Modifier.height(18.dp))
            YawpLinkRow(title = "About yawp", value = "Version ${BuildConfig.VERSION_NAME}", onClick = onOpenAbout)
        }
    }

    if (exportOpen) {
        ExportFormatDialog(
            itemCount = state.history.size,
            onSelect = { format ->
                exportOpen = false
                onExport(state.history, format)
            },
            onDismiss = { exportOpen = false },
        )
    }

    if (accessibilityDisclosureOpen) {
        YawpConfirmDialog(
            title = "Accessibility access for Floating Mic",
            body = "yawp uses Android's AccessibilityService API to show a floating hands-free voice " +
                "typing button over your keyboard and insert your dictated words at the cursor in the " +
                "focused text field.\n\n" +
                "Speech is recognised on this phone. To find that field, yawp may look through the page " +
                "around it, but it never stores or shares anything on your screen, and it refuses to operate in password fields. You can turn this off at " +
                "any time in Android's Accessibility settings.",
            confirmLabel = "Continue to Settings",
            destructive = false,
            onConfirm = {
                accessibilityDisclosureOpen = false
                onUpdateSettings { it.copy(floatingCapsule = true) }
                onOpenAccessibilitySettings()
            },
            onDismiss = { accessibilityDisclosureOpen = false },
        )
    }

    shorter?.let { (keep, count) ->
        YawpConfirmDialog(
            title = "Delete ${Formatters.plural(count, "dictation")}?",
            body = if (keep == Keep.NOTHING) {
                "Without history, all but the starred ones are deleted for good."
            } else {
                "Everything older than ${keep.label.lowercase()} is deleted for good, except what you starred."
            },
            confirmLabel = "Delete",
            destructive = true,
            onConfirm = {
                shorter = null
                onUpdateSettings { it.copy(keep = keep) }
            },
            onDismiss = { shorter = null },
        )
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

/** A time to keep dictations that would delete [count] at once, so it is asked about first (DECISIONS.md D75). */
private data class ShorterHistory(val keep: Keep, val count: Int)

/** The pause setting moves in tenths of a second and stays inside its range. */
internal fun stepPause(current: Float, direction: Int): Float {
    val next = ((current + 0.1f * direction) * 10f).roundToInt() / 10f
    return next.coerceIn(Settings.PAUSE_MIN, Settings.PAUSE_MAX)
}

@Composable
private fun Group(name: String) {
    YawpSectionTitle(name, modifier = Modifier.padding(start = 24.dp, end = 24.dp, top = 30.dp, bottom = 4.dp))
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
