package io.github.bebhuvan.yawp.ui.screens

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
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
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import io.github.bebhuvan.yawp.AppDictation
import io.github.bebhuvan.yawp.R
import io.github.bebhuvan.yawp.data.PageChange
import io.github.bebhuvan.yawp.data.JOURNAL
import io.github.bebhuvan.yawp.data.PageEntry
import io.github.bebhuvan.yawp.data.journalOrder
import io.github.bebhuvan.yawp.data.TransformPreset
import io.github.bebhuvan.yawp.engine.DictationOutcome
import io.github.bebhuvan.yawp.engine.EngineStatus
import io.github.bebhuvan.yawp.engine.RecordingCallbacks
import io.github.bebhuvan.yawp.engine.YawpEngineCoordinator
import io.github.bebhuvan.yawp.engine.YawpUiState
import io.github.bebhuvan.yawp.ui.components.VoiceLine
import io.github.bebhuvan.yawp.ui.components.VoiceMode
import io.github.bebhuvan.yawp.ui.components.YawpConfirmDialog
import io.github.bebhuvan.yawp.ui.components.YawpHairline
import io.github.bebhuvan.yawp.ui.components.YawpPageHeader
import io.github.bebhuvan.yawp.ui.components.YawpPillShape
import io.github.bebhuvan.yawp.ui.components.YawpSoftButton
import io.github.bebhuvan.yawp.ui.components.YawpTextButton
import io.github.bebhuvan.yawp.ui.components.YawpToolIconButton
import io.github.bebhuvan.yawp.ui.theme.AlbertSans
import io.github.bebhuvan.yawp.ui.theme.Formatters
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors
import kotlinx.coroutines.delay

/**
 * Long-form plain-Markdown Pages (Library <-> Editor), written by voice at the cursor or over a
 * selection, with AI Polish; the last of either can be taken back (DECISIONS.md D36, D60).
 */
@Composable
fun PagesScreen(
    state: YawpUiState,
    coordinator: YawpEngineCoordinator,
    pages: PagesState,
    appDictation: AppDictation,
    hasMicPermission: Boolean,
    onRequestMicPermission: () -> Unit,
    onOpenPolishSettings: () -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    LaunchedEffect(Unit) { pages.refresh() }

    // Saved a moment after the typing stops, not at every key.
    val page = pages.open
    LaunchedEffect(page, pages.text.text) {
        delay(450)
        pages.save()
        // Later still, so half a word is not taken for the corrected name.
        delay(1_050)
        pages.offerCorrection()
    }
    DisposableEffect(Unit) {
        onDispose { pages.save() }
    }

    fun leavePage() {
        appDictation.finish(coordinator)
        val home = pages.fromHome
        pages.close()
        if (home) onBack()
    }

    BackHandler(enabled = page != null) { leavePage() }

    if (page == null) {
        PagesLibraryView(
            state = pages,
            locationLabel = remember(state.settings.pagesTreeUri) { coordinator.pagesRepository().displayLocation() },
            onBack = onBack,
            onOpenPolishSettings = onOpenPolishSettings,
            modifier = modifier,
        )
    } else {
        PageEditorView(
            pages = pages,
            state = state,
            level = { coordinator.level.value },
            presets = state.settings.presets,
            hasMicPermission = hasMicPermission,
            onBack = ::leavePage,
            onToggleVoice = {
                if (!hasMicPermission) {
                    onRequestMicPermission()
                    return@PageEditorView
                }
                val status = coordinator.state.value.status
                if (status is EngineStatus.Recording || status is EngineStatus.Starting) {
                    coordinator.stopDictation(overrideAsNote = true)
                } else if (status is EngineStatus.Ready) {
                    val put = pages.listen()
                    appDictation.start(
                        coordinator,
                        forPage = true,
                        callbacks = object : RecordingCallbacks {
                            override fun onLivePreview(token: Long, previewText: String) = Unit
                            override fun onFinished(token: Long, outcome: DictationOutcome) {
                                if (outcome.text.isEmpty()) {
                                    coordinator.emitToast("Nothing came through")
                                } else {
                                    put(outcome)
                                }
                            }

                            override fun onCancelled(token: Long) = Unit
                            override fun onFailed(token: Long, reason: String) = coordinator.emitToast(reason)
                        },
                    )
                }
            },
            onOpenPolishSettings = onOpenPolishSettings,
            modifier = modifier,
        )
    }
}

@Composable
private fun PagesLibraryView(
    state: PagesState,
    locationLabel: String,
    onBack: () -> Unit,
    onOpenPolishSettings: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    val pages = state.pages
    val folders = state.folders
    val shown = state.shownFolder
    var naming by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf(false) }
    var deletingFolder by remember { mutableStateOf(false) }
    var pendingDelete by remember { mutableStateOf<PageEntry?>(null) }

    val visiblePages = remember(pages, shown) {
        val inFolder = if (shown == null) pages else pages.filter { it.folder == shown }
        if (shown == JOURNAL) journalOrder(inFolder) else inFolder
    }

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(colors.paper),
    ) {
        YawpPageHeader(
            title = "Pages",
            onBack = onBack,
            action = { YawpTextButton(text = "New page", onClick = state::startNew, fontSize = 15.sp) },
        )

        Box(
            contentAlignment = Alignment.TopCenter,
            modifier = Modifier.fillMaxSize(),
        ) {
            LazyColumn(
                contentPadding = PaddingValues(start = 24.dp, end = 24.dp, top = 22.dp, bottom = 40.dp),
                modifier = Modifier
                    .widthIn(max = 680.dp)
                    .fillMaxSize(),
            ) {
                item(key = "library_controls") {
                    Column(modifier = Modifier.fillMaxWidth()) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            YawpSoftButton(
                                text = "Today's journal",
                                onClick = state::openToday,
                            )
                        }
                        Spacer(Modifier.height(10.dp))
                        Text(
                            text = locationLabel,
                            fontSize = 13.5.sp,
                            color = colors.dim,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        YawpTextButton(
                            text = "Where pages are kept",
                            onClick = onOpenPolishSettings,
                            color = colors.dim,
                            fontSize = 13.5.sp,
                        )
                        Spacer(Modifier.height(8.dp))
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            modifier = Modifier
                                .fillMaxWidth()
                                .horizontalScroll(rememberScrollState()),
                        ) {
                            FolderChip("All", selected = shown == null, onClick = { state.shownFolder = null })
                            // Always there, so the entries are never hidden behind today's.
                            for (folder in listOf(JOURNAL) + (folders - JOURNAL)) {
                                FolderChip(folder, selected = shown == folder, onClick = { state.shownFolder = folder })
                            }
                            FolderChip("New folder…", selected = null, onClick = { naming = true })
                        }
                        // Under another name, Today's journal would no longer find the journal.
                        if (shown != null && shown != JOURNAL) {
                            Row(horizontalArrangement = Arrangement.spacedBy(18.dp)) {
                                YawpTextButton("Rename folder", { renaming = true }, color = colors.dim, fontSize = 13.5.sp)
                                YawpTextButton(
                                    "Delete folder",
                                    { deletingFolder = true },
                                    color = colors.dim,
                                    fontSize = 13.5.sp,
                                )
                            }
                        }
                    }
                }

                if (visiblePages.isEmpty()) {
                    item(key = "empty_pages") {
                        Column(modifier = Modifier.padding(top = 36.dp)) {
                            Text(
                                text = if (shown == null) "No pages yet." else "Nothing in here yet.",
                                fontSize = 28.sp,
                                fontWeight = FontWeight.Medium,
                                letterSpacing = (-0.04).em,
                                color = colors.ink,
                            )
                            Spacer(Modifier.height(6.dp))
                            Text(
                                text = if (shown == JOURNAL) {
                                    "Your journal keeps a page for each day. Tap Today's journal to begin."
                                } else if (shown == null) {
                                    "A page is for something longer: a post, an essay, a chapter. Start one, or open today's journal, and talk. Kept as plain Markdown files."
                                } else {
                                    "A new page started here is kept in this folder. You can also move one in."
                                },
                                fontSize = 14.sp,
                                lineHeight = 20.sp,
                                color = colors.dim,
                            )
                        }
                    }
                } else {
                    items(visiblePages, key = { it.id }) { page ->
                        LaunchedEffect(page) { state.readWords(page) }
                        val preview = state.previewOf(page)
                        Column(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clickable { state.openPage(page) },
                        ) {
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(vertical = 13.dp),
                            ) {
                                Column(modifier = Modifier.weight(1f).padding(end = 10.dp)) {
                                    Text(
                                        text = Formatters.pageName(page),
                                        fontSize = 18.sp,
                                        color = colors.ink,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    if (preview.isNotEmpty()) {
                                        Text(
                                            text = preview,
                                            fontSize = 14.5.sp,
                                            color = colors.dim,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                    }
                                    Spacer(Modifier.height(2.dp))
                                    val written = page.modifiedEpochSeconds.takeIf { it > 0L }
                                    val meta = listOfNotNull(page.folder, written?.let { Formatters.unfinishedTime(it) })
                                        .joinToString(" · ")
                                    Text(
                                        text = meta,
                                        style = TextStyle(
                                            fontFamily = AlbertSans,
                                            fontSize = 12.5.sp,
                                            color = colors.dim,
                                            fontFeatureSettings = "tnum",
                                        ),
                                    )
                                }
                                Box {
                                    var moving by remember { mutableStateOf(false) }
                                    YawpToolIconButton(
                                        iconRes = R.drawable.ic_folder,
                                        description = "Move ${Formatters.pageName(page)} to a folder",
                                        onClick = { moving = true },
                                    )
                                    FolderMenu(
                                        expanded = moving,
                                        pages = state,
                                        current = page.folder,
                                        onDismiss = { moving = false },
                                        onChoose = { state.move(page, it) },
                                    )
                                }
                                YawpToolIconButton(
                                    iconRes = R.drawable.ic_delete,
                                    description = "Delete ${Formatters.pageName(page)}",
                                    onClick = { pendingDelete = page },
                                )
                            }
                            YawpHairline()
                        }
                    }
                }
            }
        }
    }

    if (naming) {
        FolderNameDialog(
            heading = "New folder",
            name = "",
            action = "Create",
            onDone = { name ->
                naming = false
                state.createFolder(name) { state.shownFolder = it }
            },
            onDismiss = { naming = false },
        )
    }
    if (renaming && shown != null) {
        FolderNameDialog(
            heading = "Rename folder",
            name = shown,
            action = "Rename",
            onDone = { name ->
                renaming = false
                state.renameFolder(shown, name)
            },
            onDismiss = { renaming = false },
        )
    }
    if (deletingFolder && shown != null) {
        YawpConfirmDialog(
            title = "Delete the folder “$shown”?",
            body = "Its pages are kept, without a folder.",
            confirmLabel = "Delete folder",
            destructive = true,
            onConfirm = {
                deletingFolder = false
                state.deleteFolder(shown)
            },
            onDismiss = { deletingFolder = false },
        )
    }

    val toDelete = pendingDelete
    if (toDelete != null) {
        YawpConfirmDialog(
            title = "Delete \"${Formatters.pageName(toDelete)}\"?",
            body = "This deletes its file for good.",
            confirmLabel = "Delete",
            destructive = true,
            onConfirm = {
                pendingDelete = null
                state.delete(toDelete)
            },
            onDismiss = { pendingDelete = null },
        )
    }
}

@Composable
private fun PageEditorView(
    pages: PagesState,
    state: YawpUiState,
    level: () -> Float,
    presets: List<TransformPreset>,
    hasMicPermission: Boolean,
    onBack: () -> Unit,
    onToggleVoice: () -> Unit,
    onOpenPolishSettings: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    var polishMenuOpen by remember { mutableStateOf(false) }
    val editorValue = pages.text
    val lastChange = pages.lastChange
    val polishing = pages.polishing
    val titleFocus = remember { FocusRequester() }
    val textFocus = remember { FocusRequester() }

    // A new page starts at its name, and the keyboard's Next goes on to the text.
    LaunchedEffect(pages.open) {
        when (pages.takeStart()) {
            PageField.TITLE -> titleFocus.requestFocus()
            PageField.TEXT -> textFocus.requestFocus()
            null -> Unit
        }
    }

    val isRecording = state.status is EngineStatus.Recording
    val isTranscribing = state.status is EngineStatus.Transcribing
    val canRecord = state.status is EngineStatus.Ready || isRecording

    val wordCount = remember(editorValue.text) {
        editorValue.text.trim().split(Regex("\\s+")).count { it.isNotEmpty() }
    }
    val hasSelection = !editorValue.selection.collapsed

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(colors.paper),
    ) {
        // Editor top bar
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .height(56.dp)
                .padding(horizontal = 10.dp),
        ) {
            YawpToolIconButton(
                iconRes = R.drawable.ic_arrow_back,
                description = "Back to pages",
                tint = colors.ink,
                onClick = onBack,
            )
            Spacer(Modifier.width(6.dp))
            Box(modifier = Modifier.weight(1f)) {
                var moving by remember { mutableStateOf(false) }
                Text(
                    text = pages.folder ?: "Add to a folder",
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                    color = colors.dim,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier
                        .clip(YawpPillShape)
                        .clickable(onClickLabel = "Move to a folder", role = Role.Button) { moving = true }
                        .padding(horizontal = 10.dp, vertical = 12.dp),
                )
                FolderMenu(
                    expanded = moving,
                    pages = pages,
                    current = pages.folder,
                    onDismiss = { moving = false },
                    onChoose = pages::moveOpen,
                )
            }
            YawpToolIconButton(
                iconRes = if (isRecording) R.drawable.ic_stop else R.drawable.ic_speak,
                description = if (isRecording) "Stop and add the words" else "Speak at the cursor or over the selection",
                tint = colors.ink,
                // Without the permission a tap still works: it asks for it.
                enabled = (canRecord || !hasMicPermission) && !polishing,
                onClick = onToggleVoice,
            )
            if (lastChange != null) {
                Spacer(Modifier.width(4.dp))
                TextButton(
                    onClick = pages::takeBack,
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                ) {
                    Text(
                        if (lastChange is PageChange.Spoken) "Undo" else "Revert",
                        color = colors.warn,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold,
                    )
                }
            }
            Spacer(Modifier.width(4.dp))
            Box {
                YawpSoftButton(
                    text = if (polishing) "Polishing…" else "Polish",
                    enabled = !polishing && !isRecording && !isTranscribing,
                    onClick = { polishMenuOpen = true },
                )
                DropdownMenu(
                    expanded = polishMenuOpen,
                    onDismissRequest = { polishMenuOpen = false },
                    modifier = Modifier
                        .background(colors.dialog)
                        .border(1.dp, colors.line, RoundedCornerShape(8.dp)),
                ) {
                    for (preset in presets) {
                        DropdownMenuItem(
                            text = { Text(preset.name, color = colors.ink, fontSize = 14.sp) },
                            onClick = {
                                polishMenuOpen = false
                                pages.polish(preset)
                            },
                        )
                    }
                    YawpHairline(Modifier.padding(horizontal = 8.dp))
                    DropdownMenuItem(
                        text = { Text("Configure Polish…", color = colors.dim, fontSize = 13.5.sp) },
                        onClick = {
                            polishMenuOpen = false
                            onOpenPolishSettings()
                        },
                    )
                }
            }
        }
        YawpHairline()

        AnimatedVisibility(visible = isRecording || isTranscribing) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(colors.zone)
                    .padding(vertical = 12.dp),
            ) {
                VoiceLine(
                    mode = if (isRecording) VoiceMode.LISTENING else VoiceMode.WRITING,
                    level = level,
                    color = colors.voice,
                    height = 56.dp,
                    bleeds = true,
                )
                Spacer(Modifier.height(4.dp))
                Text(
                    text = when {
                        isTranscribing -> "Writing it down"
                        state.livePreview.isNotEmpty() -> state.livePreview
                        else -> "Listening. Tap stop to add the words."
                    },
                    fontSize = 14.sp,
                    color = colors.ink,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.padding(horizontal = 22.dp),
                )
            }
        }

        // The name, then the Markdown text.
        BoxWithConstraints(
            contentAlignment = Alignment.TopCenter,
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth(),
        ) {
            // The text reaches down to the bottom, so a tap anywhere below it goes on writing.
            val roomForText = (maxHeight - 100.dp).coerceAtLeast(0.dp)
            val scroll = rememberScrollState()
            val margin = with(LocalDensity.current) { 18.dp.roundToPx() }
            var layout by remember { mutableStateOf<TextLayoutResult?>(null) }
            var textTop by remember { mutableIntStateOf(0) }
            var writing by remember { mutableStateOf(false) }

            // The page scrolls, not the text field, so keeping the cursor in sight is left to us:
            // while typing, when words are spoken in, and when the keyboard comes up.
            LaunchedEffect(layout, editorValue.selection, scroll.viewportSize, writing) {
                val laidOut = layout?.takeIf { it.layoutInput.text.text == editorValue.text } ?: return@LaunchedEffect
                if (!writing && lastChange == null) return@LaunchedEffect
                val cursor = laidOut.getCursorRect(editorValue.selection.end)
                val top = textTop + cursor.top.toInt() - margin
                val bottom = textTop + cursor.bottom.toInt() + margin
                if (bottom > scroll.value + scroll.viewportSize) {
                    scroll.scrollTo(bottom - scroll.viewportSize)
                } else if (top < scroll.value) {
                    scroll.scrollTo(top)
                }
            }
            Column(
                modifier = Modifier
                    .widthIn(max = 700.dp)
                    .fillMaxSize()
                    .verticalScroll(scroll)
                    .padding(horizontal = 22.dp, vertical = 18.dp),
            ) {
                val titleStyle = TextStyle(
                    fontFamily = AlbertSans,
                    fontSize = 27.sp,
                    lineHeight = 34.sp,
                    letterSpacing = (-0.03).em,
                    fontWeight = FontWeight.Medium,
                    color = colors.ink,
                )
                BasicTextField(
                    value = pages.title,
                    onValueChange = { pages.title = it },
                    singleLine = true,
                    cursorBrush = SolidColor(colors.ink),
                    textStyle = titleStyle,
                    keyboardOptions = KeyboardOptions(
                        capitalization = KeyboardCapitalization.Sentences,
                        imeAction = ImeAction.Next,
                    ),
                    keyboardActions = KeyboardActions(onNext = { textFocus.requestFocus() }),
                    decorationBox = { field ->
                        if (pages.title.isEmpty()) {
                            Text("Untitled", style = titleStyle, color = colors.dim.copy(alpha = 0.7f))
                        }
                        field()
                    },
                    modifier = Modifier
                        .fillMaxWidth()
                        .focusRequester(titleFocus)
                        .onFocusChanged { if (!it.isFocused) pages.save() }
                        .semantics { contentDescription = "Page title" },
                )
                Spacer(Modifier.height(14.dp))
                val textStyle = TextStyle(
                    fontFamily = AlbertSans,
                    fontSize = 17.sp,
                    lineHeight = 28.sp,
                    color = colors.ink,
                )
                BasicTextField(
                    value = editorValue,
                    onValueChange = { pages.type(it) },
                    onTextLayout = { layout = it },
                    cursorBrush = SolidColor(colors.ink),
                    textStyle = textStyle,
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
                    decorationBox = { field ->
                        if (editorValue.text.isEmpty()) {
                            Text(
                                "Write, or tap the microphone above and talk.",
                                style = textStyle,
                                color = colors.dim.copy(alpha = 0.7f),
                            )
                        }
                        field()
                    },
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = roomForText)
                        .onPlaced { textTop = it.positionInParent().y.toInt() + margin }
                        .focusRequester(textFocus)
                        .onFocusChanged { writing = it.isFocused }
                        .semantics { contentDescription = "Page text" },
                )
            }
        }

        YawpHairline()
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 20.dp, vertical = 8.dp),
        ) {
            Text(
                text = if (hasSelection) "Speak to replace the selection, or polish it" else "Saved as you go, as plain Markdown",
                fontSize = 12.sp,
                color = colors.dim,
                modifier = Modifier.weight(1f),
            )
            Text(
                text = Formatters.plural(wordCount, "word"),
                style = TextStyle(
                    fontFamily = AlbertSans,
                    fontSize = 12.sp,
                    color = colors.dim,
                    fontFeatureSettings = "tnum",
                ),
            )
        }
    }
}

/** A folder to show, or with [selected] null something to do. */
@Composable
private fun FolderChip(
    label: String,
    selected: Boolean?,
    onClick: () -> Unit,
) {
    val colors = LocalYawpColors.current
    val tap = if (selected == null) {
        Modifier.clickable(role = Role.Button, onClick = onClick)
    } else {
        Modifier.selectable(selected = selected, role = Role.RadioButton, onClick = onClick)
    }
    Box(
        modifier = Modifier
            .clip(YawpPillShape)
            .background(if (selected == true) colors.sun else colors.field)
            .then(tap)
            .padding(horizontal = 12.dp, vertical = 6.dp),
    ) {
        Text(
            text = label,
            fontSize = 12.5.sp,
            fontWeight = FontWeight.Medium,
            color = if (selected == true) colors.onSun else colors.ink,
        )
    }
}
