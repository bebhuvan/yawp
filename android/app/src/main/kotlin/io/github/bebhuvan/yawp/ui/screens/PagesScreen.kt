package io.github.bebhuvan.yawp.ui.screens

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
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
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import io.github.bebhuvan.yawp.AppDictation
import io.github.bebhuvan.yawp.R
import io.github.bebhuvan.yawp.data.PageChange
import io.github.bebhuvan.yawp.data.PageEntry
import io.github.bebhuvan.yawp.data.PagesRepository
import io.github.bebhuvan.yawp.data.SpokenTarget
import io.github.bebhuvan.yawp.data.TransformPreset
import io.github.bebhuvan.yawp.data.appendParagraph
import io.github.bebhuvan.yawp.engine.DictationOutcome
import io.github.bebhuvan.yawp.engine.EngineStatus
import io.github.bebhuvan.yawp.engine.RecordingCallbacks
import io.github.bebhuvan.yawp.engine.YawpEngineCoordinator
import io.github.bebhuvan.yawp.engine.YawpUiState
import io.github.bebhuvan.yawp.ui.components.VoiceLine
import io.github.bebhuvan.yawp.ui.components.VoiceMode
import io.github.bebhuvan.yawp.ui.components.YawpConfirmDialog
import io.github.bebhuvan.yawp.ui.components.YawpHairline
import io.github.bebhuvan.yawp.ui.components.YawpInkButton
import io.github.bebhuvan.yawp.ui.components.YawpPageHeader
import io.github.bebhuvan.yawp.ui.components.YawpPillShape
import io.github.bebhuvan.yawp.ui.components.YawpSoftButton
import io.github.bebhuvan.yawp.ui.components.YawpTextButton
import io.github.bebhuvan.yawp.ui.components.YawpToolIconButton
import io.github.bebhuvan.yawp.ui.theme.AlbertSans
import io.github.bebhuvan.yawp.ui.theme.Formatters
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors
import java.time.LocalDate
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Long-form plain-Markdown Pages (Library <-> Editor), written by voice at the cursor or over a
 * selection, with AI Polish; the last of either can be taken back (DECISIONS.md D36, D60).
 */
@Composable
fun PagesScreen(
    state: YawpUiState,
    coordinator: YawpEngineCoordinator,
    appDictation: AppDictation,
    hasMicPermission: Boolean,
    onRequestMicPermission: () -> Unit,
    onOpenPolishSettings: () -> Unit,
    onShowToast: (String) -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val scope = rememberCoroutineScope()
    val repo: PagesRepository = remember(state.settings.pagesTreeUri) {
        coordinator.pagesRepository()
    }

    var pages by remember { mutableStateOf<List<PageEntry>>(emptyList()) }
    var openPage by remember { mutableStateOf<PageEntry?>(null) }
    var editorValue by remember { mutableStateOf(TextFieldValue("")) }
    var editorRevision by remember(openPage?.id) { androidx.compose.runtime.mutableLongStateOf(0L) }
    var lastSavedText by remember { mutableStateOf("") }
    var lastChange by remember { mutableStateOf<PageChange?>(null) }
    var spokenTarget by remember { mutableStateOf<SpokenTarget?>(null) }
    var polishing by remember { mutableStateOf(false) }

    val latestOpenPage by androidx.compose.runtime.rememberUpdatedState(openPage)
    val latestEditorRevision by androidx.compose.runtime.rememberUpdatedState(editorRevision)
    val latestShowToast by androidx.compose.runtime.rememberUpdatedState(onShowToast)

    fun persistNow(entry: PageEntry, text: String) {
        if (text == lastSavedText) return
        coordinator.runPageIo(
            action = { runCatching { repo.write(entry, text) } },
            onDone = { result ->
                result.onSuccess {
                    if (latestOpenPage?.id == entry.id) {
                        lastSavedText = text
                    }
                }.onFailure { err ->
                    coordinator.emitToast("Couldn't save page: ${err.message}")
                }
            },
        )
    }

    /** Every change to an open page comes through here; [change] is what can be taken back after it. */
    fun edit(next: TextFieldValue, change: PageChange? = null) {
        if (next.text != editorValue.text) {
            editorRevision += 1L
            spokenTarget = spokenTarget?.after(editorValue.text, next.text)
            // Taking an older change back now would also throw away what was typed since.
            lastChange = change
        }
        editorValue = next
    }

    // Debounced sequential auto-save: avoids concurrent writes & SAF thrashing on every keystroke.
    LaunchedEffect(openPage?.id, editorValue.text) {
        val entry = openPage ?: return@LaunchedEffect
        val text = editorValue.text
        if (text == lastSavedText) return@LaunchedEffect
        delay(450)
        persistNow(entry, text)
    }

    DisposableEffect(openPage?.id) {
        onDispose {
            val entry = openPage
            val text = editorValue.text
            if (entry != null && text != lastSavedText) {
                persistNow(entry, text)
            }
        }
    }

    fun refreshLibrary() {
        scope.launch {
            withContext(Dispatchers.IO) { runCatching { repo.list() } }
                .onSuccess { pages = it }
                .onFailure { latestShowToast("Couldn't read your pages: ${it.message}") }
        }
    }

    LaunchedEffect(repo) {
        refreshLibrary()
    }

    fun openEntry(entry: PageEntry) {
        scope.launch {
            val content = withContext(Dispatchers.IO) {
                runCatching { repo.read(entry) }
            }
            content.onSuccess { text ->
                openPage = entry
                editorValue = TextFieldValue(text, TextRange(text.length))
                lastSavedText = text
                lastChange = null
                spokenTarget = null
            }.onFailure { err ->
                onShowToast("Could not open page: ${err.message}")
            }
        }
    }

    fun closeEditor() {
        appDictation.finish(coordinator)
        openPage?.let { persistNow(it, editorValue.text) }
        openPage = null
        lastChange = null
        spokenTarget = null
        refreshLibrary()
    }

    BackHandler(enabled = openPage != null) {
        closeEditor()
    }

    val activePage = openPage
    if (activePage == null) {
        PagesLibraryView(
            pages = pages,
            locationLabel = repo.displayLocation(),
            onBack = onBack,
            onOpenPolishSettings = onOpenPolishSettings,
            onOpenTodayJournal = {
                scope.launch {
                    val today = LocalDate.now().toString()
                    val result = withContext(Dispatchers.IO) {
                        runCatching { repo.todayJournal(today) }
                    }
                    result.onSuccess { openEntry(it) }
                        .onFailure { onShowToast("Could not open journal: ${it.message}") }
                }
            },
            onCreatePage = { folder, title ->
                scope.launch {
                    val result = withContext(Dispatchers.IO) {
                        runCatching {
                            val cleanTitle = title.trim()
                            repo.createOrOpen(
                                folder = folder.trim().ifEmpty { null },
                                title = cleanTitle,
                                initialContent = "# $cleanTitle\n\n",
                            )
                        }
                    }
                    result.onSuccess { entry ->
                        refreshLibrary()
                        openEntry(entry)
                    }.onFailure { err ->
                        onShowToast("Could not create page: ${err.message}")
                    }
                }
            },
            onOpenPage = ::openEntry,
            onDeletePage = { entry ->
                scope.launch {
                    val result = withContext(Dispatchers.IO) {
                        runCatching { repo.delete(entry) }
                    }
                    result.onSuccess {
                        refreshLibrary()
                        onShowToast("Page deleted")
                    }.onFailure { err ->
                        onShowToast("Could not delete page: ${err.message}")
                    }
                }
            },
            modifier = modifier,
        )
    } else {
        PageEditorView(
            page = activePage,
            state = state,
            editorValue = editorValue,
            lastChange = lastChange,
            polishing = polishing,
            presets = state.settings.presets,
            hasMicPermission = hasMicPermission,
            onBack = ::closeEditor,
            onValueChange = { next -> edit(next) },
            onToggleVoice = {
                if (!hasMicPermission) {
                    onRequestMicPermission()
                    return@PageEditorView
                }
                val currentStatus = coordinator.state.value.status
                if (currentStatus is EngineStatus.Recording || currentStatus is EngineStatus.Starting) {
                    coordinator.stopDictation(overrideAsNote = true)
                } else if (currentStatus is EngineStatus.Ready) {
                    val targetPage = activePage
                    val selection = editorValue.selection
                    spokenTarget = SpokenTarget(
                        selection.min,
                        selection.max,
                        editorValue.text.substring(selection.min, selection.max),
                    )
                    appDictation.start(
                        coordinator,
                        callbacks = object : RecordingCallbacks {
                            override fun onLivePreview(token: Long, previewText: String) = Unit
                            override fun onFinished(token: Long, outcome: DictationOutcome) {
                                if (outcome.text.isEmpty()) {
                                    latestShowToast("Nothing came through")
                                    return
                                }
                                if (latestOpenPage?.id != targetPage.id) {
                                    coordinator.runPageIo(
                                        action = {
                                            runCatching {
                                                val updated = appendParagraph(repo.read(targetPage), outcome.text)
                                                repo.write(targetPage, updated)
                                            }
                                        },
                                        onDone = { res ->
                                            res.onSuccess {
                                                coordinator.emitToast("Appended to ${targetPage.title}")
                                            }.onFailure { err ->
                                                coordinator.emitToast("Couldn't save page: ${err.message}")
                                            }
                                        },
                                    )
                                    return
                                }
                                // Into the text in memory, so no typed edits are lost. A page
                                // closed and opened again meanwhile has no target but its end.
                                val current = editorValue.text
                                val target = spokenTarget ?: SpokenTarget(current.length, current.length, "")
                                spokenTarget = null
                                val placed = target.place(current, outcome.text)
                                val updated = placed.applyTo(current)
                                edit(
                                    TextFieldValue(updated, TextRange(placed.caret)),
                                    PageChange.Spoken(placed, current.substring(placed.start, placed.end)),
                                )
                                persistNow(targetPage, updated)
                            }

                            override fun onCancelled(token: Long) = Unit
                            override fun onFailed(token: Long, reason: String) {
                                onShowToast(reason)
                            }
                        },
                    )
                }
            },
            onPolish = { preset ->
                val fullText = editorValue.text
                val sel = editorValue.selection
                val hasSelection = !sel.collapsed && sel.min >= 0 && sel.max <= fullText.length
                val targetText = if (hasSelection) {
                    fullText.substring(sel.min, sel.max)
                } else {
                    fullText
                }
                if (targetText.trim().isEmpty()) {
                    onShowToast("Nothing to polish yet")
                    return@PageEditorView
                }
                val startRevision = editorRevision
                val targetPage = activePage
                polishing = true
                coordinator.polishText(preset.instruction, targetText) { result ->
                    scope.launch {
                        polishing = false
                        result.onSuccess { edited ->
                            if (latestOpenPage?.id != targetPage.id ||
                                latestEditorRevision != startRevision
                            ) {
                                latestShowToast("Page changed while polishing — skipped overwrite")
                                return@onSuccess
                            }
                            val nextText = if (hasSelection) {
                                fullText.substring(0, sel.min) + edited + fullText.substring(sel.max)
                            } else {
                                edited
                            }
                            val nextCursor = if (hasSelection) sel.min + edited.length else nextText.length
                            edit(TextFieldValue(nextText, TextRange(nextCursor)), PageChange.Polished(fullText))
                            persistNow(targetPage, nextText)
                        }.onFailure { err ->
                            latestShowToast(err.message ?: "Polish failed")
                        }
                    }
                }
            },
            onTakeBack = {
                if (polishing) return@PageEditorView
                when (val change = lastChange) {
                    null -> return@PageEditorView
                    is PageChange.Polished -> {
                        edit(TextFieldValue(change.previous, TextRange(change.previous.length)))
                        onShowToast("Reverted to raw draft")
                    }
                    is PageChange.Spoken -> {
                        // Selected again, so it can be spoken over again at once.
                        val start = change.edit.start
                        val selection = TextRange(start, start + change.replaced.length)
                        edit(TextFieldValue(change.takenBack(editorValue.text), selection))
                    }
                }
                persistNow(activePage, editorValue.text)
            },
            onOpenPolishSettings = onOpenPolishSettings,
            modifier = modifier,
        )
    }
}

@Composable
private fun PagesLibraryView(
    pages: List<PageEntry>,
    locationLabel: String,
    onBack: () -> Unit,
    onOpenPolishSettings: () -> Unit,
    onOpenTodayJournal: () -> Unit,
    onCreatePage: (folder: String, title: String) -> Unit,
    onOpenPage: (PageEntry) -> Unit,
    onDeletePage: (PageEntry) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    var selectedFolder by remember { mutableStateOf<String?>(null) }
    var newPageDialogOpen by remember { mutableStateOf(false) }
    var pendingDelete by remember { mutableStateOf<PageEntry?>(null) }

    val folders = remember(pages) {
        pages.mapNotNull { it.folder }.distinct().sorted()
    }
    val visiblePages = remember(pages, selectedFolder) {
        if (selectedFolder == null) pages else pages.filter { it.folder == selectedFolder }
    }

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(colors.paper),
    ) {
        YawpPageHeader(
            title = "Pages",
            onBack = onBack,
            action = { YawpTextButton(text = "New page", onClick = { newPageDialogOpen = true }, fontSize = 15.sp) },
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
                                onClick = onOpenTodayJournal,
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
                        if (folders.isNotEmpty()) {
                            Spacer(Modifier.height(12.dp))
                            Row(
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .horizontalScroll(rememberScrollState()),
                            ) {
                                FolderChip(
                                    label = "All",
                                    selected = selectedFolder == null,
                                    onClick = { selectedFolder = null },
                                )
                                for (folder in folders) {
                                    FolderChip(
                                        label = folder,
                                        selected = selectedFolder == folder,
                                        onClick = { selectedFolder = folder },
                                    )
                                }
                            }
                        }
                        YawpTextButton(
                            text = "Where pages are kept",
                            onClick = onOpenPolishSettings,
                            color = colors.dim,
                            fontSize = 13.5.sp,
                        )
                    }
                }

                if (visiblePages.isEmpty()) {
                    item(key = "empty_pages") {
                        Column(modifier = Modifier.padding(top = 36.dp)) {
                            Text(
                                text = "No pages yet.",
                                fontSize = 28.sp,
                                fontWeight = FontWeight.Medium,
                                letterSpacing = (-0.04).em,
                                color = colors.ink,
                            )
                            Spacer(Modifier.height(6.dp))
                            Text(
                                text = "A page is for something longer: a post, an essay, a chapter. Start one, or open today's journal, and talk. Kept as plain Markdown files.",
                                fontSize = 14.sp,
                                lineHeight = 20.sp,
                                color = colors.dim,
                            )
                        }
                    }
                } else {
                    items(visiblePages, key = { it.id }) { page ->
                        Column(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clickable { onOpenPage(page) },
                        ) {
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(vertical = 13.dp),
                            ) {
                                Column(modifier = Modifier.weight(1f).padding(end = 10.dp)) {
                                    Text(
                                        text = page.title,
                                        fontSize = 18.sp,
                                        color = colors.ink,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    Spacer(Modifier.height(2.dp))
                                    val meta = buildString {
                                        append(page.folder ?: "Root")
                                        if (page.modifiedEpochSeconds > 0L) {
                                            append(" · ")
                                            append(Formatters.unfinishedTime(page.modifiedEpochSeconds))
                                        }
                                    }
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
                                YawpToolIconButton(
                                    iconRes = R.drawable.ic_delete,
                                    description = "Delete ${page.title}",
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

    if (newPageDialogOpen) {
        NewPageDialog(
            onCreate = { folder, title ->
                newPageDialogOpen = false
                onCreatePage(folder, title)
            },
            onDismiss = { newPageDialogOpen = false },
        )
    }

    val toDelete = pendingDelete
    if (toDelete != null) {
        YawpConfirmDialog(
            title = "Delete \"${toDelete.title}\"?",
            body = "This removes the Markdown file from your Pages folder.",
            confirmLabel = "Delete",
            destructive = true,
            onConfirm = {
                pendingDelete = null
                onDeletePage(toDelete)
            },
            onDismiss = { pendingDelete = null },
        )
    }
}

@Composable
private fun PageEditorView(
    page: PageEntry,
    state: YawpUiState,
    editorValue: TextFieldValue,
    lastChange: PageChange?,
    polishing: Boolean,
    presets: List<TransformPreset>,
    hasMicPermission: Boolean,
    onBack: () -> Unit,
    onValueChange: (TextFieldValue) -> Unit,
    onToggleVoice: () -> Unit,
    onPolish: (TransformPreset) -> Unit,
    onTakeBack: () -> Unit,
    onOpenPolishSettings: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    var polishMenuOpen by remember { mutableStateOf(false) }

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
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = page.title,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = colors.ink,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (!page.folder.isNullOrBlank()) {
                    Text(
                        text = page.folder,
                        fontSize = 11.5.sp,
                        color = colors.dim,
                        maxLines = 1,
                    )
                }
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
                    onClick = onTakeBack,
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
                                onPolish(preset)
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
                    level = state.level,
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

        // The Markdown editor
        Box(
            contentAlignment = Alignment.TopCenter,
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth(),
        ) {
            Box(
                modifier = Modifier
                    .widthIn(max = 700.dp)
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 22.dp, vertical = 22.dp),
            ) {
                if (editorValue.text.isEmpty()) {
                    Text(
                        text = "Write, or tap the microphone above and talk.",
                        fontSize = 17.sp,
                        lineHeight = 28.sp,
                        color = colors.dim.copy(alpha = 0.7f),
                    )
                }
                BasicTextField(
                    value = editorValue,
                    onValueChange = onValueChange,
                    cursorBrush = SolidColor(colors.ink),
                    textStyle = TextStyle(
                        fontFamily = AlbertSans,
                        fontSize = 17.sp,
                        lineHeight = 28.sp,
                        color = colors.ink,
                    ),
                    modifier = Modifier.fillMaxSize(),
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

@Composable
private fun FolderChip(
    label: String,
    selected: Boolean,
    onClick: () -> Unit,
) {
    val colors = LocalYawpColors.current
    Box(
        modifier = Modifier
            .clip(YawpPillShape)
            .background(if (selected) colors.sun else colors.field)
            .clickable(onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 6.dp),
    ) {
        Text(
            text = label,
            fontSize = 12.5.sp,
            fontWeight = FontWeight.Medium,
            color = if (selected) colors.onSun else colors.ink,
        )
    }
}

@Composable
private fun NewPageDialog(
    onCreate: (folder: String, title: String) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalYawpColors.current
    var folder by remember { mutableStateOf("") }
    var title by remember { mutableStateOf("") }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.dialog,
        title = {
            Text(
                text = "New page",
                fontSize = 22.sp,
                color = colors.ink,
            )
        },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(
                    text = "Saved as a plain Markdown file in your Pages folder.",
                    fontSize = 13.5.sp,
                    color = colors.dim,
                )
                DialogHairlineInput(
                    label = "Folder (optional)",
                    value = folder,
                    placeholder = "Journal, Blog, Book…",
                    onValueChange = { folder = it },
                )
                DialogHairlineInput(
                    label = "Title",
                    value = title,
                    placeholder = "Chapter 1",
                    onValueChange = { title = it },
                )
            }
        },
        confirmButton = {
            YawpInkButton(
                text = "Create",
                enabled = title.trim().isNotEmpty(),
                onClick = { onCreate(folder, title) },
            )
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text("Cancel", color = colors.dim, fontWeight = FontWeight.SemiBold)
            }
        },
    )
}

@Composable
private fun DialogHairlineInput(
    label: String,
    value: String,
    placeholder: String,
    onValueChange: (String) -> Unit,
) {
    val colors = LocalYawpColors.current
    Column(modifier = Modifier.fillMaxWidth()) {
        Text(label, fontSize = 12.sp, color = colors.dim)
        Spacer(Modifier.height(4.dp))
        Box(
            contentAlignment = Alignment.CenterStart,
            modifier = Modifier
                .fillMaxWidth()
                .height(36.dp),
        ) {
            if (value.isEmpty()) {
                Text(placeholder, fontSize = 14.5.sp, color = colors.dim.copy(alpha = 0.6f))
            }
            BasicTextField(
                value = value,
                onValueChange = onValueChange,
                singleLine = true,
                cursorBrush = SolidColor(colors.ink),
                textStyle = TextStyle(fontFamily = AlbertSans, fontSize = 15.sp, color = colors.ink),
                modifier = Modifier.fillMaxWidth(),
            )
        }
        YawpHairline()
    }
}
