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
import androidx.compose.ui.unit.sp
import io.github.bebhuvan.yawp.R
import io.github.bebhuvan.yawp.data.PageEntry
import io.github.bebhuvan.yawp.data.PagesRepository
import io.github.bebhuvan.yawp.data.TransformPreset
import io.github.bebhuvan.yawp.engine.DictationOutcome
import io.github.bebhuvan.yawp.engine.EngineStatus
import io.github.bebhuvan.yawp.engine.RecordingCallbacks
import io.github.bebhuvan.yawp.engine.YawpEngineCoordinator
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
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.time.LocalDate

/**
 * Long-form plain-Markdown Pages (Library <-> Editor) with append-by-voice and
 * non-destructive selection/page AI Polish + Revert (DECISIONS.md D36).
 */
@Composable
fun PagesScreen(
    state: YawpUiState,
    coordinator: YawpEngineCoordinator,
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
    var beforePolish by remember { mutableStateOf<String?>(null) }
    var polishing by remember { mutableStateOf(false) }

    val latestOpenPage by androidx.compose.runtime.rememberUpdatedState(openPage)
    val latestEditorValue by androidx.compose.runtime.rememberUpdatedState(editorValue)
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
            val loaded = withContext(Dispatchers.IO) {
                runCatching { repo.list() }.getOrDefault(emptyList())
            }
            pages = loaded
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
                beforePolish = null
            }.onFailure { err ->
                onShowToast("Could not open page: ${err.message}")
            }
        }
    }

    fun closeEditor() {
        openPage?.let { persistNow(it, editorValue.text) }
        openPage = null
        beforePolish = null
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
            canRevert = beforePolish != null,
            polishing = polishing,
            presets = state.settings.presets,
            hasMicPermission = hasMicPermission,
            onBack = ::closeEditor,
            onValueChange = { next ->
                if (next.text != editorValue.text) {
                    editorRevision += 1L
                }
                editorValue = next
            },
            onToggleVoiceAppend = {
                if (!hasMicPermission) {
                    onRequestMicPermission()
                    return@PageEditorView
                }
                val currentStatus = coordinator.state.value.status
                if (currentStatus is EngineStatus.Recording) {
                    coordinator.stopDictation(overrideAsNote = true)
                } else if (currentStatus is EngineStatus.Ready) {
                    val targetPage = activePage
                    coordinator.startDictation(
                        isNote = true,
                        callbacks = object : RecordingCallbacks {
                            override fun onLivePreview(previewText: String) = Unit
                            override fun onFinished(outcome: DictationOutcome) {
                                if (outcome.text.isEmpty()) {
                                    latestShowToast("Didn't catch that")
                                    return
                                }
                                if (latestOpenPage?.id != targetPage.id) {
                                    coordinator.runPageIo(
                                        action = {
                                            runCatching {
                                                val disk = repo.read(targetPage)
                                                val updated = if (disk.trim().isEmpty()) {
                                                    "${outcome.text.trim()}\n"
                                                } else {
                                                    "${disk.trimEnd()}\n\n${outcome.text.trim()}\n"
                                                }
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
                                // Append directly to current in-memory text so no typed edits are lost.
                                val current = latestEditorValue.text
                                val updated = if (current.trim().isEmpty()) {
                                    "${outcome.text.trim()}\n"
                                } else {
                                    "${current.trimEnd()}\n\n${outcome.text.trim()}\n"
                                }
                                editorRevision += 1L
                                editorValue = TextFieldValue(updated, TextRange(updated.length))
                                persistNow(targetPage, updated)
                            }

                            override fun onCancelled() = Unit
                            override fun onFailed(reason: String) {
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
                            beforePolish = fullText
                            val nextText = if (hasSelection) {
                                fullText.substring(0, sel.min) + edited + fullText.substring(sel.max)
                            } else {
                                edited
                            }
                            val nextCursor = if (hasSelection) sel.min + edited.length else nextText.length
                            editorRevision += 1L
                            editorValue = TextFieldValue(nextText, TextRange(nextCursor))
                            persistNow(targetPage, nextText)
                        }.onFailure { err ->
                            latestShowToast(err.message ?: "Polish failed")
                        }
                    }
                }
            },
            onRevert = {
                if (polishing) return@PageEditorView
                val previous = beforePolish ?: return@PageEditorView
                beforePolish = null
                editorRevision += 1L
                editorValue = TextFieldValue(previous, TextRange(previous.length))
                persistNow(activePage, previous)
                onShowToast("Reverted to raw draft")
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
        // Header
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
                    text = "Pages",
                    fontFamily = NewsreaderFontFamily,
                    fontSize = 22.sp,
                    fontWeight = FontWeight.Medium,
                    color = colors.ink,
                    modifier = Modifier.weight(1f),
                )
                YawpLineButton(
                    text = "New page",
                    onClick = { newPageDialogOpen = true },
                )
            }
            YawpHairline()
        }

        Box(
            contentAlignment = Alignment.TopCenter,
            modifier = Modifier.fillMaxSize(),
        ) {
            LazyColumn(
                contentPadding = PaddingValues(horizontal = 20.dp, vertical = 16.dp),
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
                            YawpInkButton(
                                text = "Today's journal",
                                onClick = onOpenTodayJournal,
                            )
                            Text(
                                text = "Folder settings",
                                fontSize = 13.sp,
                                fontWeight = FontWeight.Medium,
                                color = colors.dim,
                                modifier = Modifier
                                    .clip(YawpButtonShape)
                                    .clickable(onClick = onOpenPolishSettings)
                                    .padding(horizontal = 8.dp, vertical = 6.dp),
                            )
                        }
                        Spacer(Modifier.height(8.dp))
                        Text(
                            text = locationLabel,
                            fontSize = 12.5.sp,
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
                        Spacer(Modifier.height(16.dp))
                        YawpHairline()
                    }
                }

                if (visiblePages.isEmpty()) {
                    item(key = "empty_pages") {
                        Column(modifier = Modifier.padding(top = 36.dp)) {
                            Text(
                                text = "No pages yet",
                                fontFamily = NewsreaderFontFamily,
                                fontSize = 24.sp,
                                color = colors.ink,
                            )
                            Spacer(Modifier.height(6.dp))
                            Text(
                                text = "Open Today's journal or create a page for a blog post, essay, or book chapter. Saved as plain Markdown files.",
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
                                        fontFamily = NewsreaderFontFamily,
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
    canRevert: Boolean,
    polishing: Boolean,
    presets: List<TransformPreset>,
    hasMicPermission: Boolean,
    onBack: () -> Unit,
    onValueChange: (TextFieldValue) -> Unit,
    onToggleVoiceAppend: () -> Unit,
    onPolish: (TransformPreset) -> Unit,
    onRevert: () -> Unit,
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
                iconRes = if (isRecording) R.drawable.ic_stop else R.drawable.ic_mic,
                description = if (isRecording) "Stop and append paragraph" else "Dictate paragraph",
                tint = if (isRecording) colors.coral else colors.ink,
                enabled = canRecord && hasMicPermission && !polishing,
                onClick = onToggleVoiceAppend,
            )
            if (canRevert) {
                Spacer(Modifier.width(4.dp))
                TextButton(
                    onClick = onRevert,
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
                ) {
                    Text("Revert", color = colors.coralText, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                }
            }
            Spacer(Modifier.width(4.dp))
            Box {
                YawpLineButton(
                    text = if (polishing) "Polishing…" else "Polish",
                    enabled = !polishing && !isRecording && !isTranscribing,
                    onClick = { polishMenuOpen = true },
                )
                DropdownMenu(
                    expanded = polishMenuOpen,
                    onDismissRequest = { polishMenuOpen = false },
                    modifier = Modifier
                        .background(if (colors.isDark) colors.field else colors.paper)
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
                    .background(colors.field)
                    .padding(horizontal = 20.dp, vertical = 10.dp),
            ) {
                VoiceLine(
                    mode = if (isRecording) VoiceMode.LISTENING else VoiceMode.WRITING,
                    level = state.level,
                    height = 28.dp,
                    points = 44,
                    breath = 0.14,
                )
                Spacer(Modifier.height(4.dp))
                Text(
                    text = when {
                        isTranscribing -> "Writing paragraph…"
                        state.livePreview.isNotEmpty() -> state.livePreview
                        else -> "Listening — tap stop to append a paragraph."
                    },
                    fontSize = 12.5.sp,
                    color = if (isRecording) colors.coralText else colors.dim,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }

        // Distraction-free Newsreader Markdown editor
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
                        text = "Start writing, or tap the microphone to append spoken paragraphs…",
                        fontFamily = NewsreaderFontFamily,
                        fontSize = 17.sp,
                        lineHeight = 28.sp,
                        color = colors.dim.copy(alpha = 0.7f),
                    )
                }
                BasicTextField(
                    value = editorValue,
                    onValueChange = onValueChange,
                    cursorBrush = SolidColor(colors.coral),
                    textStyle = TextStyle(
                        fontFamily = NewsreaderFontFamily,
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
                text = if (hasSelection) "Selection active — Polish edits selection" else "Plain Markdown · auto-saved",
                fontSize = 12.sp,
                color = colors.dim,
                modifier = Modifier.weight(1f),
            )
            Text(
                text = Formatters.plural(wordCount, "word"),
                style = TextStyle(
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
            .clip(YawpButtonShape)
            .background(if (selected) colors.ink else colors.field)
            .border(1.dp, if (selected) colors.ink else colors.line, YawpButtonShape)
            .clickable(onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 6.dp),
    ) {
        Text(
            text = label,
            fontSize = 12.5.sp,
            fontWeight = FontWeight.Medium,
            color = if (selected) colors.paper else colors.ink,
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
        containerColor = if (colors.isDark) colors.field else colors.paper,
        title = {
            Text(
                text = "New page",
                fontFamily = NewsreaderFontFamily,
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
                cursorBrush = SolidColor(colors.coral),
                textStyle = TextStyle(fontSize = 15.sp, color = colors.ink),
                modifier = Modifier.fillMaxWidth(),
            )
        }
        YawpHairline()
    }
}
