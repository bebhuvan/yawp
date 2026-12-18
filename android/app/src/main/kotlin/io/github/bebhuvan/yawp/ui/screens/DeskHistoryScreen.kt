package io.github.bebhuvan.yawp.ui.screens

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.bebhuvan.yawp.R
import io.github.bebhuvan.yawp.core.Dictation
import io.github.bebhuvan.yawp.core.ExportFormat
import io.github.bebhuvan.yawp.core.HistoryQuery
import io.github.bebhuvan.yawp.core.ModelCatalog
import io.github.bebhuvan.yawp.data.UnfinishedRecording
import io.github.bebhuvan.yawp.engine.EngineStatus
import io.github.bebhuvan.yawp.engine.YawpUiState
import io.github.bebhuvan.yawp.ui.components.VoiceLine
import io.github.bebhuvan.yawp.ui.components.VoiceMode
import io.github.bebhuvan.yawp.ui.components.YawpButtonShape
import io.github.bebhuvan.yawp.ui.components.YawpConfirmDialog
import io.github.bebhuvan.yawp.ui.components.YawpHairline
import io.github.bebhuvan.yawp.ui.components.YawpInkButton
import io.github.bebhuvan.yawp.ui.components.YawpLineButton
import io.github.bebhuvan.yawp.ui.components.YawpToolIconButton
import io.github.bebhuvan.yawp.ui.theme.Formatters
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors
import io.github.bebhuvan.yawp.ui.theme.NewsreaderFontFamily
import java.time.LocalDate

private const val PAGE_SIZE = 150

private sealed interface HistoryListItem {
    data class DayHeader(val date: LocalDate, val title: String, val subtitle: String) : HistoryListItem
    data class Entry(val dictation: Dictation) : HistoryListItem
}

@Composable
fun DeskHistoryScreen(
    state: YawpUiState,
    hasMicPermission: Boolean,
    isImeEnabled: Boolean,
    isImeSelected: Boolean,
    onToggleNote: () -> Unit,
    onRequestMicPermission: () -> Unit,
    onOpenImeSettings: () -> Unit,
    onShowImePicker: () -> Unit,
    onOpenPages: () -> Unit,
    onOpenModels: () -> Unit,
    onOpenWords: () -> Unit,
    onOpenPolish: () -> Unit,
    onOpenPreferences: () -> Unit,
    onOpenAbout: () -> Unit,
    onCopyDictation: (Dictation) -> Unit,
    onToggleStar: (Dictation) -> Unit,
    onDeleteDictation: (Dictation) -> Unit,
    onExport: (List<Dictation>, ExportFormat) -> Unit,
    onRetryUnfinished: (UnfinishedRecording) -> Unit,
    onDeleteUnfinished: (UnfinishedRecording) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    var searchOpen by remember { mutableStateOf(false) }
    var searchText by remember { mutableStateOf("") }
    var starredOnly by remember { mutableStateOf(false) }
    var menuOpen by remember { mutableStateOf(false) }
    var exportDialogOpen by remember { mutableStateOf(false) }
    var visibleLimit by remember { mutableIntStateOf(PAGE_SIZE) }

    val query = remember(searchText) { HistoryQuery(searchText) }
    val selected = remember(state.history, query, starredOnly) {
        state.history.filter { item ->
            (!starredOnly || item.starred) && query.matches(item.text)
        }
    }
    val showDesk = query.isEmpty && !starredOnly

    val groupedRows = remember(selected, visibleLimit) {
        val list = ArrayList<HistoryListItem>()
        var lastDay: LocalDate? = null
        val now = System.currentTimeMillis() / 1000L
        for (item in selected.take(visibleLimit)) {
            val day = Formatters.dayKey(item.at)
            if (day != lastDay) {
                val (title, subtitle) = Formatters.dayHeading(item.at, now)
                list.add(HistoryListItem.DayHeader(day, title.uppercase(), subtitle))
                lastDay = day
            }
            list.add(HistoryListItem.Entry(item))
        }
        list
    }

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(colors.paper),
    ) {
        // Header bar matching linux/src/ui/window.rs
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .height(56.dp)
                .padding(horizontal = 16.dp),
        ) {
            Image(
                painter = painterResource(R.drawable.ic_yawp_mark),
                contentDescription = null,
                modifier = Modifier.size(22.dp),
            )
            Spacer(Modifier.width(9.dp))
            Text(
                text = "yawp",
                fontSize = 16.sp,
                fontWeight = FontWeight.SemiBold,
                letterSpacing = (-0.01).sp,
                color = colors.ink,
            )
            Spacer(Modifier.width(12.dp))
            Text(
                text = "Pages",
                fontSize = 13.5.sp,
                fontWeight = FontWeight.Medium,
                color = colors.dim,
                modifier = Modifier
                    .clip(YawpButtonShape)
                    .clickable(onClick = onOpenPages)
                    .padding(horizontal = 8.dp, vertical = 6.dp),
            )
            Spacer(Modifier.weight(1f))

            val isRecording = state.status is EngineStatus.Recording
            val canRecordNote = state.status is EngineStatus.Ready || isRecording
            YawpToolIconButton(
                iconRes = if (isRecording) R.drawable.ic_stop else R.drawable.ic_record,
                description = if (isRecording) "Stop and save the note" else "Record a note",
                tint = if (isRecording) colors.coral else null,
                enabled = canRecordNote && hasMicPermission,
                onClick = onToggleNote,
            )
            Spacer(Modifier.width(4.dp))
            YawpToolIconButton(
                iconRes = R.drawable.ic_search,
                description = "Search dictations",
                activeBackground = searchOpen,
                tint = if (searchOpen) colors.ink else null,
                onClick = {
                    searchOpen = !searchOpen
                    if (!searchOpen) {
                        searchText = ""
                        visibleLimit = PAGE_SIZE
                    }
                },
            )
            Spacer(Modifier.width(4.dp))
            YawpToolIconButton(
                iconRes = if (starredOnly) R.drawable.ic_star_filled else R.drawable.ic_star_outline,
                description = "Show starred only",
                activeBackground = starredOnly,
                tint = if (starredOnly) colors.coral else null,
                onClick = {
                    starredOnly = !starredOnly
                    visibleLimit = PAGE_SIZE
                },
            )
            Spacer(Modifier.width(4.dp))
            Box {
                YawpToolIconButton(
                    iconRes = R.drawable.ic_more_vert,
                    description = "Menu",
                    onClick = { menuOpen = true },
                )
                DropdownMenu(
                    expanded = menuOpen,
                    onDismissRequest = { menuOpen = false },
                    modifier = Modifier
                        .background(if (colors.isDark) colors.field else colors.paper)
                        .border(1.dp, colors.line, RoundedCornerShape(8.dp)),
                ) {
                    DropdownMenuItem(
                        text = { Text("Pages", color = colors.ink, fontSize = 14.sp) },
                        onClick = {
                            menuOpen = false
                            onOpenPages()
                        },
                    )
                    DropdownMenuItem(
                        text = { Text("Export…", color = colors.ink, fontSize = 14.sp) },
                        onClick = {
                            menuOpen = false
                            exportDialogOpen = true
                        },
                    )
                    YawpHairline(Modifier.padding(horizontal = 8.dp))
                    DropdownMenuItem(
                        text = { Text("Speech models", color = colors.ink, fontSize = 14.sp) },
                        onClick = {
                            menuOpen = false
                            onOpenModels()
                        },
                    )
                    DropdownMenuItem(
                        text = { Text("Words", color = colors.ink, fontSize = 14.sp) },
                        onClick = {
                            menuOpen = false
                            onOpenWords()
                        },
                    )
                    DropdownMenuItem(
                        text = { Text("Pages & Polish", color = colors.ink, fontSize = 14.sp) },
                        onClick = {
                            menuOpen = false
                            onOpenPolish()
                        },
                    )
                    DropdownMenuItem(
                        text = { Text("Preferences", color = colors.ink, fontSize = 14.sp) },
                        onClick = {
                            menuOpen = false
                            onOpenPreferences()
                        },
                    )
                    YawpHairline(Modifier.padding(horizontal = 8.dp))
                    DropdownMenuItem(
                        text = { Text("About yawp", color = colors.ink, fontSize = 14.sp) },
                        onClick = {
                            menuOpen = false
                            onOpenAbout()
                        },
                    )
                }
            }
        }

        AnimatedVisibility(visible = searchOpen) {
            SearchLine(
                query = searchText,
                onQueryChange = {
                    searchText = it
                    visibleLimit = PAGE_SIZE
                },
            )
        }

        Box(
            contentAlignment = Alignment.TopCenter,
            modifier = Modifier.fillMaxSize(),
        ) {
            LazyColumn(
                contentPadding = PaddingValues(start = 20.dp, end = 20.dp, bottom = 40.dp),
                modifier = Modifier
                    .widthIn(max = 680.dp)
                    .fillMaxSize(),
            ) {
                if (showDesk) {
                    item(key = "desk") {
                        DeskSection(
                            state = state,
                            hasMicPermission = hasMicPermission,
                            isImeEnabled = isImeEnabled,
                            isImeSelected = isImeSelected,
                            onRequestMicPermission = onRequestMicPermission,
                            onOpenImeSettings = onOpenImeSettings,
                            onShowImePicker = onShowImePicker,
                            onOpenModels = onOpenModels,
                            onToggleNote = onToggleNote,
                        )
                    }

                    if (state.unfinished.isNotEmpty()) {
                        item(key = "unfinished_banner") {
                            UnfinishedInlineBanner(
                                items = state.unfinished,
                                onRetry = onRetryUnfinished,
                                onDelete = onDeleteUnfinished,
                            )
                        }
                    }
                }

                when {
                    state.history.isEmpty() -> {
                        item(key = "empty") {
                            Text(
                                text = "What you say is kept here, to search, copy and export.",
                                fontSize = 14.sp,
                                color = colors.dim,
                                modifier = Modifier.padding(top = 24.dp),
                            )
                        }
                    }

                    selected.isEmpty() -> {
                        item(key = "no_matches") {
                            Column(modifier = Modifier.padding(top = 48.dp)) {
                                Text(
                                    text = "No matches",
                                    fontFamily = NewsreaderFontFamily,
                                    fontSize = 26.sp,
                                    fontWeight = FontWeight.Medium,
                                    color = colors.ink,
                                )
                                Spacer(Modifier.height(6.dp))
                                Text(
                                    text = if (starredOnly && query.isEmpty) {
                                        "Star a dictation to keep it easy to find."
                                    } else {
                                        "Try fewer or different words."
                                    },
                                    fontSize = 14.sp,
                                    color = colors.dim,
                                )
                            }
                        }
                    }

                    else -> {
                        items(
                            items = groupedRows,
                            key = { row ->
                                when (row) {
                                    is HistoryListItem.DayHeader -> "day_${row.date}"
                                    is HistoryListItem.Entry -> "id_${row.dictation.id}"
                                }
                            },
                        ) { row ->
                            when (row) {
                                is HistoryListItem.DayHeader -> DayHeadingRow(row.title, row.subtitle)
                                is HistoryListItem.Entry -> DictationRow(
                                    item = row.dictation,
                                    query = query,
                                    onCopy = { onCopyDictation(row.dictation) },
                                    onToggleStar = { onToggleStar(row.dictation) },
                                    onDelete = { onDeleteDictation(row.dictation) },
                                )
                            }
                        }

                        if (selected.size > visibleLimit) {
                            item(key = "show_more") {
                                Box(
                                    contentAlignment = Alignment.Center,
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .padding(top = 24.dp),
                                ) {
                                    YawpLineButton(
                                        text = "Show more",
                                        onClick = { visibleLimit += PAGE_SIZE },
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if (exportDialogOpen) {
        ExportFormatDialog(
            itemCount = selected.size,
            onSelect = { format ->
                exportDialogOpen = false
                onExport(selected, format)
            },
            onDismiss = { exportDialogOpen = false },
        )
    }
}

@Composable
private fun SearchLine(
    query: String,
    onQueryChange: (String) -> Unit,
) {
    val colors = LocalYawpColors.current
    var focused by remember { mutableStateOf(false) }
    val focusRequester = remember { FocusRequester() }

    LaunchedEffect(Unit) {
        focusRequester.requestFocus()
    }

    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 20.dp, vertical = 4.dp),
    ) {
        Column(modifier = Modifier.widthIn(max = 680.dp).fillMaxWidth()) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier
                    .fillMaxWidth()
                    .height(42.dp),
            ) {
                Icon(
                    painter = painterResource(R.drawable.ic_search),
                    contentDescription = null,
                    tint = colors.dim,
                    modifier = Modifier.size(16.dp),
                )
                Spacer(Modifier.width(10.dp))
                Box(modifier = Modifier.weight(1f)) {
                    if (query.isEmpty()) {
                        Text(
                            text = "Search dictations",
                            fontSize = 15.sp,
                            color = colors.dim,
                        )
                    }
                    BasicTextField(
                        value = query,
                        onValueChange = onQueryChange,
                        singleLine = true,
                        cursorBrush = SolidColor(colors.coral),
                        textStyle = TextStyle(fontSize = 15.sp, color = colors.ink),
                        modifier = Modifier
                            .fillMaxWidth()
                            .focusRequester(focusRequester)
                            .onFocusChanged { focused = it.isFocused },
                    )
                }
                if (query.isNotEmpty()) {
                    YawpToolIconButton(
                        iconRes = R.drawable.ic_close,
                        description = "Clear search",
                        onClick = { onQueryChange("") },
                    )
                }
            }
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(1.dp)
                    .background(if (focused) colors.ink else colors.line),
            )
        }
    }
}

@Composable
private fun DeskSection(
    state: YawpUiState,
    hasMicPermission: Boolean,
    isImeEnabled: Boolean,
    isImeSelected: Boolean,
    onRequestMicPermission: () -> Unit,
    onOpenImeSettings: () -> Unit,
    onShowImePicker: () -> Unit,
    onOpenModels: () -> Unit,
    onToggleNote: () -> Unit,
) {
    val colors = LocalYawpColors.current
    val noneInstalled = ModelCatalog.MODELS.all { it.name !in state.installedModels } &&
        state.customModels.isEmpty()

    data class DeskCopy(
        val mode: VoiceMode,
        val headline: String,
        val body: String,
        val actionLabel: String? = null,
        val primaryAction: Boolean = true,
        val onAction: (() -> Unit)? = null,
    )

    val desk = when (val s = state.status) {
        is EngineStatus.Loading -> DeskCopy(
            mode = VoiceMode.RESTING,
            headline = "Getting ready.",
            body = "Loading ${ModelCatalog.displayTitle(s.model)}.",
        )

        is EngineStatus.Recording -> DeskCopy(
            mode = VoiceMode.LISTENING,
            headline = "Listening.",
            body = if (state.livePreview.isNotEmpty()) {
                state.livePreview
            } else {
                "Tap the stop button when you're done. Saved as a note in history."
            },
            actionLabel = "Stop and save",
            primaryAction = true,
            onAction = onToggleNote,
        )

        is EngineStatus.Transcribing -> DeskCopy(
            mode = VoiceMode.WRITING,
            headline = "Writing.",
            body = "Turning what you said into text, on this device.",
        )

        is EngineStatus.Unavailable -> {
            if (noneInstalled) {
                DeskCopy(
                    mode = VoiceMode.OFF,
                    headline = "Say it. It's written.",
                    body = "yawp turns your voice into text across any Android app, completely offline. To begin, download a speech model.",
                    actionLabel = "Get a model",
                    primaryAction = true,
                    onAction = onOpenModels,
                )
            } else {
                DeskCopy(
                    mode = VoiceMode.OFF,
                    headline = "Choose a model.",
                    body = s.reason,
                    actionLabel = "Open models",
                    primaryAction = true,
                    onAction = onOpenModels,
                )
            }
        }

        is EngineStatus.Ready -> {
            val modelTitle = ModelCatalog.displayTitle(s.model)
            when {
                !hasMicPermission -> DeskCopy(
                    mode = VoiceMode.RESTING,
                    headline = "Allow the microphone.",
                    body = "$modelTitle is loaded and ready. Grant microphone permission to speak.",
                    actionLabel = "Allow microphone",
                    primaryAction = true,
                    onAction = onRequestMicPermission,
                )

                !isImeEnabled -> DeskCopy(
                    mode = VoiceMode.RESTING,
                    headline = "Enable the keyboard.",
                    body = "Turn on yawp Voice in Android keyboard settings to dictate directly into any app. $modelTitle, on this device.",
                    actionLabel = "Keyboard settings",
                    primaryAction = true,
                    onAction = onOpenImeSettings,
                )

                !isImeSelected -> DeskCopy(
                    mode = VoiceMode.RESTING,
                    headline = "Ready when you are.",
                    body = if (state.settings.floatingCapsule) {
                        "Tap the floating mic above your keyboard in any app, or record a note here. $modelTitle, on this device."
                    } else {
                        "Switch to yawp Voice in any text field (it starts listening and returns automatically), or turn on the floating mic in Preferences. $modelTitle, on this device."
                    },
                )

                else -> DeskCopy(
                    mode = VoiceMode.RESTING,
                    headline = "Ready when you are.",
                    body = "yawp Voice starts listening automatically when opened and returns to your keyboard on Done. $modelTitle, on this device.",
                )
            }
        }
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(top = 24.dp, bottom = 24.dp),
    ) {
        VoiceLine(
            mode = desk.mode,
            level = state.level,
            height = 48.dp,
            points = 60,
            breath = 0.16,
        )
        Spacer(Modifier.height(18.dp))
        Text(
            text = desk.headline,
            fontFamily = NewsreaderFontFamily,
            fontSize = 31.sp,
            lineHeight = 36.sp,
            fontWeight = FontWeight.Normal,
            letterSpacing = (-0.015).sp,
            color = if (desk.mode == VoiceMode.LISTENING) colors.coralText else colors.ink,
        )
        Spacer(Modifier.height(6.dp))
        Text(
            text = desk.body,
            fontSize = 13.5.sp,
            lineHeight = 20.sp,
            color = colors.dim,
        )
        if (desk.actionLabel != null && desk.onAction != null) {
            Spacer(Modifier.height(20.dp))
            if (desk.primaryAction) {
                YawpInkButton(text = desk.actionLabel, onClick = desk.onAction)
            } else {
                YawpLineButton(text = desk.actionLabel, onClick = desk.onAction)
            }
        }
        Spacer(Modifier.height(24.dp))
        YawpHairline()
    }
}

@Composable
private fun UnfinishedInlineBanner(
    items: List<UnfinishedRecording>,
    onRetry: (UnfinishedRecording) -> Unit,
    onDelete: (UnfinishedRecording) -> Unit,
) {
    val colors = LocalYawpColors.current
    val first = items.firstOrNull() ?: return
    Column(modifier = Modifier.fillMaxWidth()) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .padding(vertical = 12.dp),
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = if (items.size == 1) {
                        "Unfinished recording · ${Formatters.duration(first.seconds)}"
                    } else {
                        "${items.size} unfinished recordings"
                    },
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                    color = colors.coralText,
                )
                Text(
                    text = Formatters.unfinishedTime(first.at),
                    fontSize = 12.5.sp,
                    color = colors.dim,
                )
            }
            YawpLineButton(
                text = "Try again",
                onClick = { onRetry(first) },
            )
            Spacer(Modifier.width(6.dp))
            YawpToolIconButton(
                iconRes = R.drawable.ic_delete,
                description = "Delete unfinished recording",
                onClick = { onDelete(first) },
            )
        }
        YawpHairline()
    }
}

@Composable
private fun DayHeadingRow(title: String, subtitle: String) {
    val colors = LocalYawpColors.current
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        modifier = Modifier
            .fillMaxWidth()
            .padding(top = 26.dp, bottom = 6.dp),
    ) {
        Text(
            text = title,
            fontSize = 11.5.sp,
            fontWeight = FontWeight.SemiBold,
            letterSpacing = 0.08.emOrSp(),
            color = colors.dim,
        )
        if (subtitle.isNotEmpty()) {
            Text(
                text = subtitle,
                fontSize = 11.5.sp,
                color = colors.dim,
            )
        }
    }
}

private fun Double.emOrSp() = (this * 11.5).sp

@Composable
private fun DictationRow(
    item: Dictation,
    query: HistoryQuery,
    onCopy: () -> Unit,
    onToggleStar: () -> Unit,
    onDelete: () -> Unit,
) {
    val colors = LocalYawpColors.current
    val annotated = remember(item.text, query.words, colors.matchHighlight) {
        if (query.isEmpty) {
            null
        } else {
            val spans = query.highlights(item.text)
            buildAnnotatedString {
                append(item.text)
                for (span in spans) {
                    addStyle(
                        style = SpanStyle(background = colors.matchHighlight),
                        start = span.start.coerceIn(0, item.text.length),
                        end = span.end.coerceIn(0, item.text.length),
                    )
                }
            }
        }
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onCopy),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(vertical = 14.dp),
        ) {
            if (annotated != null) {
                Text(
                    text = annotated,
                    fontSize = 15.sp,
                    lineHeight = 22.5.sp,
                    color = colors.ink,
                )
            } else {
                Text(
                    text = item.text,
                    fontSize = 15.sp,
                    lineHeight = 22.5.sp,
                    color = colors.ink,
                )
            }

            Spacer(Modifier.height(8.dp))

            Row(
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text(
                    text = "${Formatters.clock(item.at)} · ${Formatters.duration(item.seconds)}",
                    style = TextStyle(
                        fontSize = 12.5.sp,
                        color = colors.dim,
                        fontFeatureSettings = "tnum",
                    ),
                    modifier = Modifier.weight(1f),
                )
                YawpToolIconButton(
                    iconRes = R.drawable.ic_copy,
                    description = "Copy",
                    onClick = onCopy,
                )
                YawpToolIconButton(
                    iconRes = if (item.starred) R.drawable.ic_star_filled else R.drawable.ic_star_outline,
                    description = if (item.starred) "Unstar" else "Star",
                    tint = if (item.starred) colors.coral else colors.dim,
                    onClick = onToggleStar,
                )
                YawpToolIconButton(
                    iconRes = R.drawable.ic_delete,
                    description = "Delete",
                    onClick = onDelete,
                )
            }
        }
        YawpHairline()
    }
}

@Composable
private fun ExportFormatDialog(
    itemCount: Int,
    onSelect: (ExportFormat) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalYawpColors.current
    if (itemCount == 0) {
        YawpConfirmDialog(
            title = "Nothing to export",
            body = "Record a dictation or clear your search filter first.",
            confirmLabel = "OK",
            onConfirm = onDismiss,
            onDismiss = onDismiss,
        )
        return
    }
    androidx.compose.material3.AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = if (colors.isDark) colors.field else colors.paper,
        title = {
            Text(
                text = "Export ${Formatters.plural(itemCount, "dictation")}",
                fontFamily = NewsreaderFontFamily,
                fontSize = 22.sp,
                color = colors.ink,
            )
        },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                for (format in ExportFormat.entries) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(YawpButtonShape)
                            .clickable { onSelect(format) }
                            .padding(vertical = 10.dp, horizontal = 8.dp),
                    ) {
                        Text(
                            text = format.label,
                            fontSize = 15.sp,
                            color = colors.ink,
                            modifier = Modifier.weight(1f),
                        )
                        Text(
                            text = ".${format.extension}",
                            fontSize = 12.5.sp,
                            color = colors.dim,
                        )
                    }
                    YawpHairline()
                }
            }
        },
        confirmButton = {},
        dismissButton = {
            androidx.compose.material3.TextButton(onClick = onDismiss) {
                Text("Cancel", color = colors.dim, fontWeight = FontWeight.SemiBold)
            }
        },
    )
}
