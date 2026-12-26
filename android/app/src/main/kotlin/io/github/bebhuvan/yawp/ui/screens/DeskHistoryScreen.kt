@file:OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)

package io.github.bebhuvan.yawp.ui.screens

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.LifecycleResumeEffect
import io.github.bebhuvan.yawp.R
import io.github.bebhuvan.yawp.core.Dictation
import io.github.bebhuvan.yawp.core.ExportFormat
import io.github.bebhuvan.yawp.core.HistoryQuery
import io.github.bebhuvan.yawp.core.ModelCatalog
import io.github.bebhuvan.yawp.data.PageEntry
import io.github.bebhuvan.yawp.data.UnfinishedRecording
import io.github.bebhuvan.yawp.engine.EngineStatus
import io.github.bebhuvan.yawp.engine.YawpUiState
import io.github.bebhuvan.yawp.ui.components.FloatingMicConsent
import io.github.bebhuvan.yawp.ui.components.SpeakAction
import io.github.bebhuvan.yawp.ui.components.YawpButtonShape
import io.github.bebhuvan.yawp.ui.components.YawpConfirmDialog
import io.github.bebhuvan.yawp.ui.components.YawpHairline
import io.github.bebhuvan.yawp.ui.components.YawpInkButton
import io.github.bebhuvan.yawp.ui.components.YawpPillShape
import io.github.bebhuvan.yawp.ui.components.YawpSoftButton
import io.github.bebhuvan.yawp.ui.components.YawpSpeakButton
import io.github.bebhuvan.yawp.ui.components.YawpStarDot
import io.github.bebhuvan.yawp.ui.components.YawpTextButton
import io.github.bebhuvan.yawp.ui.components.YawpToolIconButton
import io.github.bebhuvan.yawp.ui.components.YawpWordmark
import io.github.bebhuvan.yawp.ui.components.speakActionOnPress
import io.github.bebhuvan.yawp.ui.components.speakActionOnRelease
import io.github.bebhuvan.yawp.ui.theme.AlbertSans
import io.github.bebhuvan.yawp.ui.theme.Formatters
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors
import java.time.LocalDate
import kotlinx.coroutines.delay

private const val MIDNIGHT_CHECK_MS = 60_000L
private const val PAGE_SIZE = 150

internal sealed interface HistoryListItem {
    val key: String

    data class DayHeader(override val key: String, val title: String, val subtitle: String) : HistoryListItem

    data class Entry(val dictation: Dictation) : HistoryListItem {
        override val key get() = "id_${dictation.id}"
    }

    data class Page(val page: PageEntry) : HistoryListItem {
        override val key get() = "page_${page.id}"
    }
}

/**
 * The newest [limit] of [items] and [pages], both newest first, under a heading for each day; a page
 * stands where it was last written. The list crashes on a repeated key, and a clock set back
 * can bring a day round twice, so a heading is keyed by what stands under it, not by its date.
 */
internal fun groupByDay(
    items: List<Dictation>,
    pages: List<PageEntry>,
    limit: Int,
    nowEpochSeconds: Long,
): List<HistoryListItem> {
    val rows = ArrayList<HistoryListItem>()
    var lastDay: LocalDate? = null
    var nextItem = 0
    var nextPage = 0
    repeat(minOf(limit, items.size + pages.size)) {
        val item = items.getOrNull(nextItem)
        val page = pages.getOrNull(nextPage)
        val pageFirst = page != null && (item == null || page.modifiedEpochSeconds > item.at)
        val row = if (pageFirst) HistoryListItem.Page(pages[nextPage++]) else HistoryListItem.Entry(items[nextItem++])
        val at = if (row is HistoryListItem.Page) row.page.modifiedEpochSeconds else items[nextItem - 1].at
        val day = Formatters.dayKey(at)
        if (day != lastDay) {
            val (title, subtitle) = Formatters.dayHeading(at, nowEpochSeconds)
            rows.add(HistoryListItem.DayHeader("day_${row.key}", title, subtitle))
            lastDay = day
        }
        rows.add(row)
    }
    return rows
}

@Composable
fun DeskHistoryScreen(
    state: YawpUiState,
    pages: PagesState,
    hasMicPermission: Boolean,
    isImeEnabled: Boolean,
    isImeSelected: Boolean,
    isAccessibilityEnabled: Boolean,
    onToggleNote: () -> Unit,
    onRequestMicPermission: () -> Unit,
    onOpenImeSettings: () -> Unit,
    onShowImePicker: () -> Unit,
    onTurnOnFloatingMic: () -> Unit,
    onDeclineFloatingMic: () -> Unit,
    onOpenAccessibilitySettings: () -> Unit,
    onOpenAppDetailsSettings: () -> Unit,
    onOpenPages: () -> Unit,
    onOpenPage: (PageEntry) -> Unit,
    onOpenModels: () -> Unit,
    onOpenSettings: () -> Unit,
    onCopyDictation: (Dictation) -> Unit,
    onToggleStar: (Dictation) -> Unit,
    onFileAway: (Dictation, String) -> Unit,
    onDeleteDictation: (Dictation) -> Unit,
    onExport: (List<Dictation>, ExportFormat) -> Unit,
    onRetryUnfinished: (UnfinishedRecording) -> Unit,
    onDeleteUnfinished: (UnfinishedRecording) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    // Saveable, so opening something found and coming back does not lose the search.
    var searchOpen by rememberSaveable { mutableStateOf(false) }
    var searchText by rememberSaveable { mutableStateOf("") }
    var starredOnly by rememberSaveable { mutableStateOf(false) }
    var visibleLimit by rememberSaveable { mutableIntStateOf(PAGE_SIZE) }
    var exportDialogOpen by remember { mutableStateOf(false) }
    var floatingMicAsked by rememberSaveable { mutableStateOf(false) }
    // The keyboard comes up for a search just opened, not for one come back to.
    var searchJustOpened by remember { mutableStateOf(false) }

    val listState = rememberLazyListState()

    /** Another search is another list, read from its top. */
    fun search(text: String, starred: Boolean) {
        searchText = text
        starredOnly = starred
        visibleLimit = PAGE_SIZE
        listState.requestScrollToItem(0)
    }

    fun closeSearch() {
        searchOpen = false
        search("", starred = false)
    }

    // Over a note, Back finishes the note (MainActivity); the search lies hidden behind it.
    val noteOpen = state.recordingIsNote &&
        (state.status is EngineStatus.Recording || state.status is EngineStatus.Starting)
    BackHandler(enabled = searchOpen && !noteOpen, onBack = ::closeSearch)

    // Left open overnight, "Today" would go on meaning yesterday.
    var today by remember { mutableStateOf(LocalDate.now()) }
    LifecycleResumeEffect(Unit) {
        today = LocalDate.now()
        onPauseOrDispose {}
    }
    LaunchedEffect(today) {
        while (LocalDate.now() == today) delay(MIDNIGHT_CHECK_MS)
        today = LocalDate.now()
    }

    val query = remember(searchText) { HistoryQuery(searchText) }
    val selected = remember(state.history, query, starredOnly) {
        state.history.filter { item ->
            (!starredOnly || item.starred) && query.matches(item.text)
        }
    }
    // Searching looks through whole pages; a page has no star.
    LaunchedEffect(searchOpen, pages.pages) {
        if (searchOpen) pages.pages.forEach(pages::readWords)
    }
    val selectedPages = when {
        starredOnly -> emptyList()
        query.isEmpty -> pages.pages
        else -> pages.pages.filter { query.matches("${it.title}\n${Formatters.pageName(it)}\n${it.folder.orEmpty()}\n${pages.wordsOf(it)}") }
    }
    val found = selected.size + selectedPages.size
    val showDesk = query.isEmpty && !starredOnly
    val showSpeak = showDesk && !searchOpen
    val noModel = state.status is EngineStatus.Unavailable && !hasAnyModel(state)
    // Nothing said yet: the words and the button have the whole screen to themselves.
    val firstRun = state.history.isEmpty() && pages.pages.isEmpty() && state.unfinished.isEmpty()
    val showSheet = showSpeak && firstRun && !noModel
    val latestState by rememberUpdatedState(state)

    val groupedRows = remember(selected, selectedPages, visibleLimit, today) {
        groupByDay(selected, selectedPages, visibleLimit, System.currentTimeMillis() / 1000L)
    }
    // At its top, the list stays there when something new arrives. It would otherwise keep what was
    // first in place, with the newest out of sight above it.
    DisposableEffect(groupedRows) {
        if (listState.firstVisibleItemIndex == 0 && listState.firstVisibleItemScrollOffset == 0) {
            listState.requestScrollToItem(0)
        }
        onDispose {}
    }

    if (floatingMicAsked) {
        FloatingMicConsent(
            onAgree = {
                floatingMicAsked = false
                onTurnOnFloatingMic()
            },
            onDecline = {
                floatingMicAsked = false
                onDeclineFloatingMic()
            },
        )
    }

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(colors.paper),
    ) {
        // The name, then everywhere you can go from here (DECISIONS.md D55).
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .height(64.dp)
                .padding(start = 24.dp, end = 12.dp),
        ) {
            YawpWordmark()
            Spacer(Modifier.weight(1f))
            Text(
                text = "Pages",
                fontSize = 15.sp,
                fontWeight = FontWeight.Medium,
                color = colors.ink,
                modifier = Modifier
                    .clip(YawpPillShape)
                    .clickable(role = Role.Button, onClick = onOpenPages)
                    .padding(horizontal = 12.dp, vertical = 10.dp),
            )
            YawpToolIconButton(
                iconRes = R.drawable.ic_search,
                description = "Search",
                activeBackground = searchOpen,
                tint = colors.ink,
                onClick = {
                    if (searchOpen) {
                        closeSearch()
                    } else {
                        searchJustOpened = true
                        searchOpen = true
                    }
                },
            )
            YawpToolIconButton(
                iconRes = R.drawable.ic_menu,
                description = "Settings",
                tint = colors.ink,
                onClick = onOpenSettings,
            )
        }

        AnimatedVisibility(visible = searchOpen) {
            SearchLine(
                query = searchText,
                takeFocus = searchJustOpened,
                onQueryChange = { search(it, starredOnly) },
                starredOnly = starredOnly,
                onToggleStarred = { search(searchText, !starredOnly) },
            )
        }

        BoxWithConstraints(
            contentAlignment = Alignment.TopCenter,
            modifier = Modifier.fillMaxSize(),
        ) {
            val sheetHeight = minOf(330.dp, maxHeight * 0.52f)
            val bottomRoom = when {
                showSheet -> sheetHeight
                showSpeak -> 190.dp
                else -> 40.dp
            } + WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
            LazyColumn(
                state = listState,
                contentPadding = PaddingValues(start = 24.dp, end = 24.dp, bottom = bottomRoom),
                modifier = Modifier
                    .widthIn(max = 680.dp)
                    .fillMaxSize(),
            ) {
                if (showDesk) {
                    val notice = deskNotice(state, hasMicPermission, isImeEnabled, isAccessibilityEnabled)
                    if (firstRun) {
                        item(key = "first_run") {
                            FirstRunWords(needsModel = noModel, onOpenModels = onOpenModels)
                        }
                    }
                    if (notice != null && !searchOpen && !(firstRun && noModel)) {
                        item(key = "notice") {
                            DeskCard(title = notice.title, body = noticeBody(notice, state.status)) {
                                YawpInkButton(
                                    text = notice.action,
                                    onClick = when (notice) {
                                        DeskNotice.NO_MODEL, DeskNotice.MODEL_TROUBLE -> onOpenModels
                                        DeskNotice.NO_MICROPHONE -> onRequestMicPermission
                                        DeskNotice.NO_KEYBOARD -> onOpenImeSettings
                                        DeskNotice.BUTTON_ASKS_AGAIN -> ({ floatingMicAsked = true })
                                        DeskNotice.BUTTON_NEEDS_ACCESS -> onOpenAccessibilitySettings
                                        DeskNotice.LISTENING_ELSEWHERE -> onToggleNote
                                    },
                                )
                                if (notice == DeskNotice.NO_KEYBOARD) {
                                    YawpTextButton(
                                        text = "Floating button",
                                        onClick = { floatingMicAsked = true },
                                        fontSize = 15.sp,
                                    )
                                }
                                if (notice == DeskNotice.BUTTON_NEEDS_ACCESS) {
                                    YawpTextButton(
                                        text = "Greyed out there?",
                                        onClick = onOpenAppDetailsSettings,
                                        fontSize = 15.sp,
                                    )
                                }
                            }
                        }
                    }

                    if (state.unfinished.isNotEmpty() && !searchOpen) {
                        item(key = "unfinished_banner") {
                            UnfinishedCard(
                                items = state.unfinished,
                                onRetry = onRetryUnfinished,
                                onDelete = onDeleteUnfinished,
                            )
                        }
                    }
                }

                if (!showDesk && found > 0) {
                    item(key = "filtered") {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(top = 12.dp),
                        ) {
                            Text(
                                text = if (starredOnly && query.isEmpty) {
                                    "${selected.size} starred"
                                } else {
                                    "$found found"
                                },
                                fontSize = 13.5.sp,
                                color = colors.dim,
                                modifier = Modifier.weight(1f),
                            )
                            if (selected.isNotEmpty()) {
                                YawpTextButton(
                                    text = if (selectedPages.isEmpty()) "Export these" else "Export dictations",
                                    onClick = { exportDialogOpen = true },
                                    fontSize = 13.5.sp,
                                )
                            }
                        }
                    }
                }

                when {
                    state.history.isEmpty() && pages.pages.isEmpty() -> {
                        if (!showDesk) {
                            item(key = "empty") {
                                Text(
                                    text = "What you say is kept here, to search, copy and export.",
                                    fontSize = 15.sp,
                                    color = colors.dim,
                                    modifier = Modifier.padding(top = 24.dp),
                                )
                            }
                        }
                    }

                    found == 0 -> {
                        item(key = "no_matches") {
                            Column(modifier = Modifier.padding(top = 48.dp)) {
                                Text(
                                    text = if (starredOnly && query.isEmpty) "Nothing starred yet" else "You never said that.",
                                    fontSize = 28.sp,
                                    letterSpacing = (-0.035).em,
                                    fontWeight = FontWeight.Medium,
                                    color = colors.ink,
                                )
                                Spacer(Modifier.height(6.dp))
                                Text(
                                    text = if (starredOnly && query.isEmpty) {
                                        "Press and hold anything you said, then star it."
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
                            key = { row -> row.key },
                        ) { row ->
                            when (row) {
                                is HistoryListItem.DayHeader -> DayHeadingRow(row.title, row.subtitle)
                                is HistoryListItem.Page -> PageRow(
                                    page = row.page,
                                    pages = pages,
                                    onOpen = { onOpenPage(row.page) },
                                )
                                is HistoryListItem.Entry -> DictationRow(
                                    item = row.dictation,
                                    query = query,
                                    onCopy = { onCopyDictation(row.dictation) },
                                    onToggleStar = { onToggleStar(row.dictation) },
                                    pages = pages,
                                    onFileAway = { folder -> onFileAway(row.dictation, folder) },
                                    onDelete = { onDeleteDictation(row.dictation) },
                                )
                            }
                        }

                        if (found > visibleLimit) {
                            item(key = "show_more") {
                                Box(
                                    contentAlignment = Alignment.Center,
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .padding(top = 24.dp),
                                ) {
                                    YawpSoftButton(
                                        text = "Show more",
                                        onClick = { visibleLimit += PAGE_SIZE },
                                    )
                                }
                            }
                        }
                    }
                }
            }

            val enabled = state.status is EngineStatus.Ready || state.status is EngineStatus.Starting
            val onTap = { if (latestState.status is EngineStatus.Ready) onToggleNote() }
            val onPressDown = {
                if (speakActionOnPress(latestState.status) == SpeakAction.START) onToggleNote()
            }
            val onPressUp = { heldMs: Long ->
                if (speakActionOnRelease(latestState.status, heldMs) == SpeakAction.STOP) onToggleNote()
            }
            val caption = deskCaption(state.status, firstRun)
            if (showSheet) {
                SpeakSheet(
                    caption = caption,
                    enabled = enabled,
                    onTap = onTap,
                    onPressDown = onPressDown,
                    onPressUp = onPressUp,
                    height = sheetHeight,
                    modifier = Modifier.align(Alignment.BottomCenter),
                )
            } else if (showSpeak && !(firstRun && noModel)) {
                SpeakDock(
                    caption = caption,
                    enabled = enabled,
                    onTap = onTap,
                    onPressDown = onPressDown,
                    onPressUp = onPressUp,
                    modifier = Modifier.align(Alignment.BottomCenter),
                )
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
    takeFocus: Boolean,
    onQueryChange: (String) -> Unit,
    starredOnly: Boolean,
    onToggleStarred: () -> Unit,
) {
    val colors = LocalYawpColors.current
    var focused by remember { mutableStateOf(false) }
    val focusRequester = remember { FocusRequester() }

    LaunchedEffect(Unit) {
        if (takeFocus) focusRequester.requestFocus()
    }

    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 24.dp, vertical = 4.dp),
    ) {
        Column(modifier = Modifier.widthIn(max = 680.dp).fillMaxWidth()) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier
                    .fillMaxWidth()
                    .height(48.dp),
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
                            text = "What did you say?",
                            fontSize = 17.sp,
                            color = colors.dim,
                        )
                    }
                    BasicTextField(
                        value = query,
                        onValueChange = onQueryChange,
                        singleLine = true,
                        cursorBrush = SolidColor(colors.ink),
                        textStyle = TextStyle(fontFamily = AlbertSans, fontSize = 17.sp, color = colors.ink),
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
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(7.dp),
                modifier = Modifier
                    .padding(top = 12.dp)
                    .clip(YawpPillShape)
                    .background(if (starredOnly) colors.sun else colors.field)
                    .toggleable(value = starredOnly, role = Role.Checkbox) { onToggleStarred() }
                    .padding(horizontal = 14.dp, vertical = 9.dp),
            ) {
                YawpStarDot(Modifier.clearAndSetSemantics {})
                Text(
                    text = "Starred",
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                    color = if (starredOnly) colors.onSun else colors.ink,
                )
            }
        }
    }
}

private fun hasAnyModel(state: YawpUiState): Boolean =
    state.customModels.isNotEmpty() || ModelCatalog.MODELS.any { it.name in state.installedModels }

/** Something that stands between you and speaking, with the one thing to do about it. */
internal enum class DeskNotice(val title: String, val body: String, val action: String) {
    NO_MODEL(
        "yawp has lost its ears",
        "It needs a speech model to listen with. It downloads once, then works without the internet.",
        "Get a model",
    ),
    MODEL_TROUBLE(
        "The speech model didn't open",
        "Open models to try it again or choose another.",
        "Open models",
    ),
    NO_MICROPHONE(
        "Let yawp hear you",
        "It needs the microphone, and only listens after you tap.",
        "Allow microphone",
    ),
    NO_KEYBOARD(
        "Talk in every app",
        "Turn on the yawp keyboard and it types what you say, wherever you are writing. Or keep your own keyboard, " +
            "with a small yawp button floating over it.",
        "Keyboard settings",
    ),
    BUTTON_ASKS_AGAIN(
        "The floating button needs your OK",
        "It is off until you have read what it sees on your screen, and agreed.",
        "Read it",
    ),
    BUTTON_NEEDS_ACCESS(
        "One more step",
        "Turn on “yawp Floating Mic” in Android's Accessibility settings, and the floating button is ready. If it is " +
            "greyed out, open App info, ⋮, Allow restricted settings. Changed your mind? Turn it off in yawp's Settings.",
        "Open settings",
    ),
    LISTENING_ELSEWHERE(
        "Listening",
        "Started outside this screen. Finish here and it is kept as a note.",
        "Finish",
    ),
}

/** What the card says. The engine knows best why a model did not open, and what would help. */
internal fun noticeBody(notice: DeskNotice, status: EngineStatus): String =
    if (notice == DeskNotice.MODEL_TROUBLE && status is EngineStatus.Unavailable && status.reason.isNotBlank()) {
        status.reason
    } else {
        notice.body
    }

internal fun deskNotice(
    state: YawpUiState,
    hasMicPermission: Boolean,
    isImeEnabled: Boolean,
    isAccessibilityEnabled: Boolean,
): DeskNotice? {
    val status = state.status
    return when {
        status is EngineStatus.Recording && !state.recordingIsNote -> DeskNotice.LISTENING_ELSEWHERE
        status is EngineStatus.Unavailable -> if (hasAnyModel(state)) DeskNotice.MODEL_TROUBLE else DeskNotice.NO_MODEL
        else -> when {
            !hasMicPermission -> DeskNotice.NO_MICROPHONE
            state.settings.floatingCapsule && !isAccessibilityEnabled -> DeskNotice.BUTTON_NEEDS_ACCESS
            !state.settings.floatingCapsule && state.settings.floatingBeforeAgreement -> DeskNotice.BUTTON_ASKS_AGAIN
            // The floating button types everywhere too, so then the keyboard is not missing.
            // It waits until there is something to show for it: first run asks for one thing only.
            !isImeEnabled && !state.settings.floatingCapsule && state.history.isNotEmpty() -> DeskNotice.NO_KEYBOARD
            else -> null
        }
    }
}

/** The words under the speak button: what yawp is doing, or what the button does. */
internal fun deskCaption(status: EngineStatus, firstRun: Boolean): String = when (status) {
    is EngineStatus.Loading -> "Waking up"
    is EngineStatus.Starting -> "One moment"
    is EngineStatus.Recording -> "Listening"
    is EngineStatus.Transcribing -> "Writing it down"
    is EngineStatus.Unavailable -> "Needs a speech model"
    is EngineStatus.Ready -> if (firstRun) "Tap, or hold to talk" else "Go on, say something"
}

/** Before anything has been said: one invitation, large (DECISIONS.md D55). */
@Composable
private fun FirstRunWords(needsModel: Boolean, onOpenModels: () -> Unit) {
    val colors = LocalYawpColors.current
    Column(modifier = Modifier.padding(top = 36.dp, bottom = 20.dp)) {
        Text(
            text = if (needsModel) "First, yawp needs ears." else "Go on, say something.",
            fontSize = 46.sp,
            lineHeight = 48.sp,
            fontWeight = FontWeight.Medium,
            letterSpacing = (-0.05).em,
            color = colors.ink,
        )
        Spacer(Modifier.height(16.dp))
        Text(
            text = if (needsModel) {
                "Download a speech model once and yawp can listen, even without the internet. Your voice stays on this phone."
            } else {
                "It gets written down here, on this phone. Nobody else hears it."
            },
            fontSize = 17.sp,
            lineHeight = 25.sp,
            color = colors.ink,
        )
        if (needsModel) {
            Spacer(Modifier.height(26.dp))
            YawpInkButton(text = "Get a model", onClick = onOpenModels)
        }
    }
}

/** The room under the speak button, shared with the listening page so both buttons line up. */
internal val SPEAK_DOCK_BELOW = 60.dp

/**
 * The speak button in the thumb's reach, with the list fading out behind it. A tap starts
 * a note and keeps listening; a long hold talks until released (DECISIONS.md D38).
 */
@Composable
private fun SpeakDock(
    caption: String,
    enabled: Boolean,
    onTap: () -> Unit,
    onPressDown: () -> Unit,
    onPressUp: (heldMs: Long) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Bottom,
        modifier = modifier
            .fillMaxWidth()
            .background(
                Brush.verticalGradient(
                    0f to colors.paper.copy(alpha = 0f),
                    0.24f to colors.paper,
                ),
            )
            .navigationBarsPadding()
            .padding(top = 44.dp),
    ) {
        YawpSpeakButton(
            description = "Speak a note",
            onClick = onTap,
            onPressDown = onPressDown,
            onPressUp = onPressUp,
            enabled = enabled,
        )
        Box(contentAlignment = Alignment.TopCenter, modifier = Modifier.height(SPEAK_DOCK_BELOW)) {
            Text(
                text = caption,
                fontSize = 14.5.sp,
                color = colors.dim,
                modifier = Modifier.padding(top = 14.dp),
            )
        }
    }
}

/** On first run the button is as big as the invitation, on a yellow sheet. */
@Composable
private fun SpeakSheet(
    caption: String,
    enabled: Boolean,
    onTap: () -> Unit,
    onPressDown: () -> Unit,
    onPressUp: (heldMs: Long) -> Unit,
    height: Dp,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(topStart = 36.dp, topEnd = 36.dp))
            .background(colors.zone)
            .navigationBarsPadding()
            .height(height),
    ) {
        YawpSpeakButton(
            description = "Speak a note",
            onClick = onTap,
            onPressDown = onPressDown,
            onPressUp = onPressUp,
            enabled = enabled,
            size = minOf(172.dp, height * 0.56f),
            color = if (colors.isDark) colors.sun else colors.star,
        )
        Spacer(Modifier.height(22.dp))
        Text(text = caption, fontSize = 15.sp, fontWeight = FontWeight.Medium, color = colors.ink)
    }
}

/** A quiet grey card for the few things that need you, said plainly. */
@Composable
private fun DeskCard(title: String, body: String, actions: @Composable RowScope.() -> Unit) {
    val colors = LocalYawpColors.current
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(top = 14.dp, bottom = 6.dp)
            .clip(RoundedCornerShape(20.dp))
            .background(colors.field)
            .padding(horizontal = 18.dp, vertical = 16.dp),
    ) {
        Text(text = title, fontSize = 17.sp, fontWeight = FontWeight.SemiBold, letterSpacing = (-0.015).em, color = colors.ink)
        Text(
            text = body,
            fontSize = 15.sp,
            lineHeight = 21.sp,
            color = colors.dim,
            modifier = Modifier.padding(top = 4.dp, bottom = 10.dp),
        )
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(16.dp),
            content = actions,
        )
    }
}

/** A recording that was never turned into text: what it is, that it is safe, and two choices. */
@Composable
private fun UnfinishedCard(
    items: List<UnfinishedRecording>,
    onRetry: (UnfinishedRecording) -> Unit,
    onDelete: (UnfinishedRecording) -> Unit,
) {
    val colors = LocalYawpColors.current
    val first = items.firstOrNull() ?: return
    val which = "${Formatters.unfinishedTime(first.at)}, ${Formatters.duration(first.seconds)}."
    DeskCard(
        title = if (items.size == 1) "One recording isn't written yet" else "${items.size} recordings aren't written yet",
        body = "${if (items.size == 1) which else "The first: $which"} The sound is safe on this phone.",
    ) {
        YawpTextButton(text = "Try again", onClick = { onRetry(first) }, fontSize = 15.sp)
        YawpTextButton(text = "Delete", onClick = { onDelete(first) }, color = colors.dim, fontSize = 15.sp)
    }
}

@Composable
private fun DayHeadingRow(title: String, subtitle: String) {
    val colors = LocalYawpColors.current
    Row(
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        modifier = Modifier
            .fillMaxWidth()
            .padding(top = 28.dp, bottom = 8.dp),
    ) {
        Text(
            text = title,
            fontSize = 28.sp,
            fontWeight = FontWeight.Medium,
            letterSpacing = (-0.04).em,
            color = colors.ink,
            modifier = Modifier.alignByBaseline(),
        )
        if (subtitle.isNotEmpty()) {
            Text(text = subtitle, fontSize = 14.sp, color = colors.dim, modifier = Modifier.alignByBaseline())
        }
    }
}

/** A page among the dictations: its name and first words, once, however much was said into it. */
@Composable
private fun PageRow(page: PageEntry, pages: PagesState, onOpen: () -> Unit) {
    val colors = LocalYawpColors.current
    LaunchedEffect(page) { pages.readWords(page) }
    val preview = pages.previewOf(page)
    Column(
        verticalArrangement = Arrangement.spacedBy(4.dp),
        modifier = Modifier
            .fillMaxWidth()
            .clip(YawpButtonShape)
            .clickable(onClickLabel = "Open", onClick = onOpen)
            .padding(vertical = 12.dp),
    ) {
        Text(
            text = Formatters.pageName(page),
            fontSize = 18.sp,
            fontWeight = FontWeight.SemiBold,
            color = colors.ink,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        if (preview.isNotEmpty()) {
            Text(text = preview, fontSize = 15.sp, color = colors.dim, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Text(
            text = "${Formatters.clock(page.modifiedEpochSeconds)}   ${page.folder ?: "Page"}",
            style = TextStyle(
                fontFamily = AlbertSans,
                fontSize = 13.5.sp,
                color = colors.dim,
                fontFeatureSettings = "tnum",
            ),
        )
    }
}

@Composable
private fun DictationRow(
    item: Dictation,
    query: HistoryQuery,
    onCopy: () -> Unit,
    onToggleStar: () -> Unit,
    pages: PagesState,
    onFileAway: (String) -> Unit,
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

    var actionsOpen by remember { mutableStateOf(false) }
    Column {
        Column(
            verticalArrangement = Arrangement.spacedBy(5.dp),
            modifier = Modifier
                .fillMaxWidth()
                .clip(YawpButtonShape)
                .combinedClickable(
                    onClickLabel = "Copy",
                    onClick = onCopy,
                    onLongClickLabel = "More actions",
                    onLongClick = { actionsOpen = true },
                )
                .padding(vertical = 12.dp),
        ) {
            Text(
                text = annotated ?: AnnotatedString(item.text),
                fontSize = 17.sp,
                lineHeight = 25.sp,
                letterSpacing = (-0.005).em,
                color = colors.ink,
            )
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                val small = TextStyle(
                    fontFamily = AlbertSans,
                    fontSize = 13.5.sp,
                    color = colors.dim,
                    fontFeatureSettings = "tnum",
                )
                Text(text = Formatters.clock(item.at), style = small)
                Text(text = Formatters.duration(item.seconds), style = small)
                if (item.starred) YawpStarDot()
            }
        }
        // A long press shows the entry's actions as words under it, not a floating menu.
        AnimatedVisibility(visible = actionsOpen) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(18.dp),
                modifier = Modifier.padding(bottom = 6.dp),
            ) {
                YawpTextButton(text = "Copy", onClick = { actionsOpen = false; onCopy() })
                YawpTextButton(
                    text = if (item.starred) "Unstar" else "Star",
                    onClick = { actionsOpen = false; onToggleStar() },
                )
                Box {
                    var moving by remember { mutableStateOf(false) }
                    YawpTextButton(text = "Folder", onClick = { moving = true })
                    FolderMenu(
                        expanded = moving,
                        pages = pages,
                        current = null,
                        onDismiss = { moving = false },
                        onChoose = { folder ->
                            if (folder != null) {
                                actionsOpen = false
                                onFileAway(folder)
                            }
                        },
                    )
                }
                YawpTextButton(
                    text = "Delete",
                    color = colors.warn,
                    onClick = { actionsOpen = false; onDelete() },
                )
                Spacer(Modifier.weight(1f))
                YawpTextButton(text = "Close", color = colors.dim, onClick = { actionsOpen = false })
            }
        }
    }
}

@Composable
internal fun ExportFormatDialog(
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
        containerColor = colors.dialog,
        title = {
            Text(
                text = "Export ${Formatters.plural(itemCount, "dictation")}",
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
