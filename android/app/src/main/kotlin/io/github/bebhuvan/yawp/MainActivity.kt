package io.github.bebhuvan.yawp

import android.Manifest
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle
import android.provider.Settings
import android.text.format.DateFormat
import android.view.WindowManager
import android.view.inputmethod.InputMethodManager
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.runtime.toMutableStateList
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.core.view.WindowCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import io.github.bebhuvan.yawp.core.Dictation
import io.github.bebhuvan.yawp.core.ExportFormat
import io.github.bebhuvan.yawp.core.HistoryExporter
import io.github.bebhuvan.yawp.core.ModelCatalog
import io.github.bebhuvan.yawp.data.Appearance
import io.github.bebhuvan.yawp.data.UnfinishedRecording
import io.github.bebhuvan.yawp.engine.DictationOutcome
import io.github.bebhuvan.yawp.engine.EngineStatus
import io.github.bebhuvan.yawp.engine.RecordingCallbacks
import io.github.bebhuvan.yawp.engine.YawpEngineCoordinator
import io.github.bebhuvan.yawp.ime.YawpInputMethodService
import io.github.bebhuvan.yawp.overlay.YawpAccessibilityService
import io.github.bebhuvan.yawp.ui.components.YawpConfirmDialog
import io.github.bebhuvan.yawp.ui.components.YawpToastPill
import io.github.bebhuvan.yawp.ui.components.toastMillis
import io.github.bebhuvan.yawp.ui.screens.AboutScreen
import io.github.bebhuvan.yawp.ui.screens.DeskHistoryScreen
import io.github.bebhuvan.yawp.ui.screens.ListeningScreen
import io.github.bebhuvan.yawp.ui.screens.ModelsScreen
import io.github.bebhuvan.yawp.ui.screens.PagesScreen
import io.github.bebhuvan.yawp.ui.screens.PagesState
import io.github.bebhuvan.yawp.ui.screens.PolishScreen
import io.github.bebhuvan.yawp.ui.screens.PreferencesScreen
import io.github.bebhuvan.yawp.ui.screens.WordsScreen
import io.github.bebhuvan.yawp.ui.theme.Formatters
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors
import io.github.bebhuvan.yawp.ui.theme.YawpTheme
import java.time.LocalDate
import kotlinx.coroutines.delay

private enum class YawpRoute {
    DESK,
    PAGES,
    PREFERENCES,
    MODELS,
    WORDS,
    POLISH,
    ABOUT,
}

/** Not a data class: the same words shown again are a new message, with their time from the start. */
private class ToastState(
    val message: String,
    val actionLabel: String? = null,
    val onAction: (() -> Unit)? = null,
)

class MainActivity : ComponentActivity() {
    private val appDictation: AppDictation by viewModels()
    private val pages: PagesState by viewModels {
        viewModelFactory { initializer { PagesState((application as YawpApplication).coordinator) } }
    }
    private val requestedRoute = mutableStateOf<String?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        requestedRoute.value = intent?.getStringExtra(EXTRA_ROUTE)

        val coordinator = (application as YawpApplication).coordinator
        coordinator.ensureLoaded()

        setContent {
            val state by coordinator.state.collectAsState()
            val pendingRoute by requestedRoute
            val dark = when (state.settings.appearance) {
                Appearance.SYSTEM -> isSystemInDarkTheme()
                Appearance.LIGHT -> false
                Appearance.DARK -> true
            }
            LaunchedEffect(dark) {
                WindowCompat.getInsetsController(window, window.decorView).apply {
                    isAppearanceLightStatusBars = !dark
                    isAppearanceLightNavigationBars = !dark
                }
            }
            // A phone that sleeps drops the network, and with it a half-finished model download.
            val keepAwake = state.status is EngineStatus.Recording ||
                state.status is EngineStatus.Transcribing ||
                state.downloads.isNotEmpty()
            LaunchedEffect(keepAwake) {
                if (keepAwake) {
                    window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                } else {
                    window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                }
            }

            YawpTheme(appearance = state.settings.appearance) {
                YawpRoot(
                    coordinator = coordinator,
                    appDictation = appDictation,
                    pages = pages,
                    pendingRoute = pendingRoute,
                    onConsumedPendingRoute = { requestedRoute.value = null },
                    onCopyText = ::copyToClipboard,
                    onOpenImeSettings = ::openInputMethodSettings,
                    onShowImePicker = ::showInputMethodPicker,
                    onOpenAccessibilitySettings = ::openAccessibilitySettings,
                    onOpenAppDetailsSettings = ::openAppDetailsSettings,
                    onOpenPrivacyPolicy = ::openPrivacyPolicy,
                )
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        requestedRoute.value = intent.getStringExtra(EXTRA_ROUTE)
    }

    override fun onStop() {
        super.onStop()
        // In-app voice notes run under RecordingForegroundService so locking the screen or
        // switching apps keeps recording cleanly with an ongoing microphone notification.
    }

    companion object {
        const val EXTRA_ROUTE = "route"
        const val ROUTE_MODELS = "models"
        private const val PRIVACY_POLICY = "https://bebhuvan.github.io/yawp/privacy.html"
    }

    private fun copyToClipboard(text: String) {
        val cm = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager ?: return
        cm.setPrimaryClip(ClipData.newPlainText("yawp dictation", text))
    }

    private fun openInputMethodSettings() {
        startActivity(
            Intent(Settings.ACTION_INPUT_METHOD_SETTINGS).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            },
        )
    }

    private fun showInputMethodPicker() {
        val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
        imm?.showInputMethodPicker()
    }

    private fun openAccessibilitySettings() {
        startActivity(
            Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            },
        )
    }

    private fun openPrivacyPolicy() {
        // A phone can be without a browser, or have it switched off.
        runCatching { startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(PRIVACY_POLICY))) }
            .onFailure { Toast.makeText(this, PRIVACY_POLICY, Toast.LENGTH_LONG).show() }
    }

    private fun openAppDetailsSettings() {
        startActivity(
            Intent(
                Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                Uri.fromParts("package", packageName, null),
            ).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            },
        )
    }
}

@Composable
private fun YawpRoot(
    coordinator: YawpEngineCoordinator,
    appDictation: AppDictation,
    pages: PagesState,
    pendingRoute: String?,
    onConsumedPendingRoute: () -> Unit,
    onCopyText: (String) -> Unit,
    onOpenImeSettings: () -> Unit,
    onShowImePicker: () -> Unit,
    onOpenAccessibilitySettings: () -> Unit,
    onOpenAppDetailsSettings: () -> Unit,
    onOpenPrivacyPolicy: () -> Unit,
) {
    val context = LocalContext.current
    val state by coordinator.state.collectAsState()
    val colors = LocalYawpColors.current

    val backStack = rememberSaveable(
        saver = listSaver(
            save = { stack -> stack.map { it.name } },
            restore = { names -> names.map(YawpRoute::valueOf).toMutableStateList() },
        ),
    ) { mutableStateListOf(YawpRoute.DESK) }
    val currentRoute = backStack.lastOrNull() ?: YawpRoute.DESK

    fun navigate(route: YawpRoute) {
        if (backStack.lastOrNull() != route) {
            // Only the home screen and a page show that they are recording.
            appDictation.finish(coordinator)
            backStack.add(route)
        }
    }

    LaunchedEffect(pendingRoute) {
        if (pendingRoute == MainActivity.ROUTE_MODELS) {
            navigate(YawpRoute.MODELS)
            onConsumedPendingRoute()
        }
    }

    fun popBack() {
        if (backStack.size > 1) {
            backStack.removeAt(backStack.lastIndex)
        }
    }

    BackHandler(enabled = backStack.size > 1) {
        popBack()
    }

    // Home leaves the screen when something opens over it, and is found again as it was.
    val homeState = rememberSaveableStateHolder()
    var resumes by remember { mutableIntStateOf(0) }
    // Pages may be changed by a sync or another app, or the folder chosen anew.
    LaunchedEffect(currentRoute == YawpRoute.DESK, resumes, state.settings.pagesTreeUri) {
        pages.refresh()
    }

    var hasMicPermission by remember { mutableStateOf(checkMicPermission(context)) }
    var imeStatus by remember { mutableStateOf(checkImeStatus(context)) }
    var isAccessibilityEnabled by remember { mutableStateOf(YawpAccessibilityService.isEnabledInSystem(context)) }

    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                hasMicPermission = checkMicPermission(context)
                Formatters.twentyFourHour = DateFormat.is24HourFormat(context)
                imeStatus = checkImeStatus(context)
                isAccessibilityEnabled = YawpAccessibilityService.isEnabledInSystem(context)
                coordinator.refreshModelInventory()
                coordinator.ensureLoaded()
                pages.catchUp()
                resumes += 1
            }
            // The phone may close the app any time after this.
            if (event == Lifecycle.Event.ON_PAUSE) pages.save()
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    val micLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { granted ->
        hasMicPermission = granted
        if (!granted) {
            coordinator.emitToast("Microphone permission is needed to dictate")
        }
    }

    var forgetting by remember { mutableStateOf<UnfinishedRecording?>(null) }

    var pendingExport by remember { mutableStateOf<Pair<List<Dictation>, ExportFormat>?>(null) }
    val exportLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("*/*"),
    ) { uri: Uri? ->
        val payload = pendingExport
        pendingExport = null
        if (uri == null) return@rememberLauncherForActivityResult
        if (payload == null) {
            coordinator.emitToast("yawp was closed while you chose a place; export again")
            return@rememberLauncherForActivityResult
        }
        runCatching {
            val content = HistoryExporter.export(
                items = payload.first,
                format = payload.second,
                formatTime = { Formatters.fullTime(it) },
            )
            context.contentResolver.openOutputStream(uri)?.use { out ->
                out.write(content.toByteArray(Charsets.UTF_8))
            } ?: error("Cannot open destination")
            coordinator.emitToast("Exported ${Formatters.plural(payload.first.size, "dictation")}")
        }.onFailure { e ->
            coordinator.emitToast("Couldn't export: ${e.message}")
        }
    }

    val importModelLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.OpenDocumentTree(),
    ) { treeUri ->
        if (treeUri != null) {
            coordinator.importCustomModelTree(treeUri)
        }
    }

    val pagesFolderLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.OpenDocumentTree(),
    ) { treeUri ->
        if (treeUri != null) {
            coordinator.setPagesTreeUri(treeUri)
        }
    }

    var activeToast by remember { mutableStateOf<ToastState?>(null) }
    LaunchedEffect(Unit) {
        coordinator.toasts.collect { msg ->
            activeToast = ToastState(msg)
        }
    }
    LaunchedEffect(Unit) {
        coordinator.readyModels.collect { name ->
            activeToast = ToastState("${ModelCatalog.displayTitle(name)} is ready", "Use it") {
                activeToast = null
                coordinator.updateSettings { it.copy(model = name) }
            }
        }
    }
    val accessibility = LocalAccessibilityManager.current
    LaunchedEffect(activeToast) {
        val shown = activeToast ?: return@LaunchedEffect
        val hasAction = shown.onAction != null
        val millis = toastMillis(shown.message, hasAction)
        // Longer still for someone who asked Android for more time to act.
        delay(accessibility?.calculateRecommendedTimeoutMillis(millis, containsText = true, containsControls = hasAction) ?: millis)
        activeToast = null
    }

    fun showToast(
        message: String,
        actionLabel: String? = null,
        onAction: (() -> Unit)? = null,
    ) {
        activeToast = ToastState(message, actionLabel, onAction)
    }

    // A name corrected in a page: asked about wherever the user has gone since.
    val offer = pages.offer
    LaunchedEffect(offer) {
        val (heard, word) = pages.takeOffer() ?: return@LaunchedEffect
        showToast(
            message = "Always write “$word” for “$heard”?",
            actionLabel = "Remember",
            onAction = {
                coordinator.updateSettings { it.remember(word, listOf(heard)) }
                showToast("“$word” is in Preferences › Words now")
            },
        )
    }

    /** Only after its disclosure was agreed to; the setting is what lets the service look at the screen. */
    fun turnOnFloatingMic() {
        coordinator.updateSettings { it.copy(floatingCapsule = true, floatingBeforeAgreement = false) }
        if (!isAccessibilityEnabled) onOpenAccessibilitySettings()
    }

    fun toggleNoteRecording() {
        if (!hasMicPermission) {
            micLauncher.launch(Manifest.permission.RECORD_AUDIO)
            return
        }
        val currentStatus = coordinator.state.value.status
        if (currentStatus is EngineStatus.Recording || currentStatus is EngineStatus.Starting) {
            coordinator.stopDictation(overrideAsNote = true)
        } else if (currentStatus is EngineStatus.Ready) {
            appDictation.start(
                coordinator,
                callbacks = object : RecordingCallbacks {
                    override fun onLivePreview(token: Long, previewText: String) = Unit
                    override fun onFinished(token: Long, outcome: DictationOutcome) {
                        if (outcome.text.isEmpty()) {
                            showToast("Say again? Nothing came through")
                        } else {
                            showToast("Got it")
                        }
                    }

                    override fun onCancelled(token: Long) = Unit
                    override fun onFailed(token: Long, reason: String) {
                        showToast(reason)
                    }
                },
            )
        }
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(colors.paper),
    ) {
        // The home screen draws down to the bottom edge; the others stop above the system's bar.
        val sides = WindowInsetsSides.Horizontal + WindowInsetsSides.Top
        val room = if (currentRoute == YawpRoute.DESK) WindowInsets.systemBars.only(sides) else WindowInsets.systemBars
        // Android draws the keyboard over the app, so what is typed must be kept above it.
        val aboveKeyboard = if (currentRoute == YawpRoute.DESK) Modifier else Modifier.imePadding()
        Box(Modifier.fillMaxSize().windowInsetsPadding(room).then(aboveKeyboard)) {
            when (currentRoute) {
                YawpRoute.DESK -> homeState.SaveableStateProvider(YawpRoute.DESK.name) {
                    DeskHistoryScreen(
                        state = state,
                        pages = pages,
                        hasMicPermission = hasMicPermission,
                        isImeEnabled = imeStatus.first,
                        isImeSelected = imeStatus.second,
                        isAccessibilityEnabled = isAccessibilityEnabled,
                        onToggleNote = ::toggleNoteRecording,
                        onRequestMicPermission = { micLauncher.launch(Manifest.permission.RECORD_AUDIO) },
                        onOpenImeSettings = onOpenImeSettings,
                        onShowImePicker = onShowImePicker,
                        onTurnOnFloatingMic = ::turnOnFloatingMic,
                        onDeclineFloatingMic = {
                            coordinator.updateSettings { it.copy(floatingBeforeAgreement = false) }
                        },
                        onOpenAccessibilitySettings = onOpenAccessibilitySettings,
                        onOpenAppDetailsSettings = onOpenAppDetailsSettings,
                        onOpenPages = { navigate(YawpRoute.PAGES) },
                        onOpenPage = { page -> pages.openPage(page, fromHome = true) { navigate(YawpRoute.PAGES) } },
                        onOpenModels = { navigate(YawpRoute.MODELS) },
                        onOpenSettings = { navigate(YawpRoute.PREFERENCES) },
                        onCopyDictation = { item ->
                            onCopyText(item.text)
                            showToast("Copied")
                        },
                        onToggleStar = { item -> coordinator.setStarred(item.id, !item.starred) },
                        onFileAway = { item, folder ->
                            pages.fileAway(item, folder) { undo ->
                                showToast(
                                    message = "Now a page in “$folder”",
                                    actionLabel = "Undo",
                                    onAction = {
                                        undo()
                                        activeToast = null
                                    },
                                )
                            }
                        },
                        onDeleteDictation = { item ->
                            val removed = coordinator.removeHistory(item.id)
                            if (removed != null) {
                                showToast(
                                    message = "Dictation deleted",
                                    actionLabel = "Undo",
                                    onAction = {
                                        coordinator.restoreHistory(removed)
                                        activeToast = null
                                    },
                                )
                            }
                        },
                        onExport = { items, format ->
                            pendingExport = items to format
                            exportLauncher.launch("yawp-dictations-${LocalDate.now()}.${format.extension}")
                        },
                        onRetryUnfinished = { coordinator.retryUnfinished(it) },
                        onDeleteUnfinished = { forgetting = it },
                    )
                }

                YawpRoute.PAGES -> PagesScreen(
                    state = state,
                    coordinator = coordinator,
                    pages = pages,
                    appDictation = appDictation,
                    hasMicPermission = hasMicPermission,
                    onRequestMicPermission = { micLauncher.launch(Manifest.permission.RECORD_AUDIO) },
                    onOpenPolishSettings = { navigate(YawpRoute.POLISH) },
                    onBack = ::popBack,
                )

                YawpRoute.PREFERENCES -> PreferencesScreen(
                    state = state,
                    hasMicPermission = hasMicPermission,
                    isImeEnabled = imeStatus.first,
                    isImeSelected = imeStatus.second,
                    isAccessibilityEnabled = isAccessibilityEnabled,
                    onBack = ::popBack,
                    onRequestMicPermission = { micLauncher.launch(Manifest.permission.RECORD_AUDIO) },
                    onOpenImeSettings = onOpenImeSettings,
                    onShowImePicker = onShowImePicker,
                    onTurnOnFloatingMic = ::turnOnFloatingMic,
                    onOpenAppDetailsSettings = onOpenAppDetailsSettings,
                    onOpenModels = { navigate(YawpRoute.MODELS) },
                    onOpenWords = { navigate(YawpRoute.WORDS) },
                    onOpenPolish = { navigate(YawpRoute.POLISH) },
                    onOpenAbout = { navigate(YawpRoute.ABOUT) },
                    onExport = { items, format ->
                        pendingExport = items to format
                        exportLauncher.launch("yawp-dictations-${LocalDate.now()}.${format.extension}")
                    },
                    onCopySpeeds = { table ->
                        onCopyText(table)
                        showToast("Speed table copied")
                    },
                    onUpdateSettings = coordinator::updateSettings,
                    onClearHistory = coordinator::clearHistory,
                    onRetryUnfinished = coordinator::retryUnfinished,
                    onDeleteUnfinished = { forgetting = it },
                )

                YawpRoute.POLISH -> PolishScreen(
                    settings = state.settings,
                    pagesLocation = remember(state.settings.pagesTreeUri) {
                        coordinator.pagesRepository().displayLocation()
                    },
                    onBack = ::popBack,
                    onPickPagesFolder = { pagesFolderLauncher.launch(null) },
                    onResetPagesFolder = { coordinator.setPagesTreeUri(null) },
                    onUpdateSettings = coordinator::updateSettings,
                )

                YawpRoute.MODELS -> ModelsScreen(
                    state = state,
                    onBack = ::popBack,
                    onSelectModel = { modelName ->
                        if (modelName == state.settings.model && state.status is EngineStatus.Unavailable) {
                            coordinator.ensureLoaded()
                        } else {
                            coordinator.updateSettings { it.copy(model = modelName) }
                        }
                    },
                    onSelectLanguage = { lang ->
                        coordinator.updateSettings { it.copy(language = lang) }
                    },
                    onDownloadModel = coordinator::downloadModel,
                    onCancelDownload = coordinator::cancelDownload,
                    onDiscardDownload = coordinator::discardDownload,
                    onRemoveModel = coordinator::removeModel,
                    onImportFolder = { importModelLauncher.launch(null) },
                )

                YawpRoute.WORDS -> WordsScreen(
                    settings = state.settings,
                    onBack = ::popBack,
                    onUpdateSettings = coordinator::updateSettings,
                )

                YawpRoute.ABOUT -> AboutScreen(onBack = ::popBack, onOpenPrivacyPolicy = onOpenPrivacyPolicy)
            }
        }

        val noteInProgress = state.recordingIsNote &&
            (state.status is EngineStatus.Recording || state.status is EngineStatus.Transcribing)
        // Back while a note records finishes it and keeps the words; closing the app instead
        // would leave the microphone running unseen (DECISIONS.md D42).
        val noteOpening = state.recordingIsNote && state.status is EngineStatus.Starting
        val noteRecording = state.recordingIsNote && state.status is EngineStatus.Recording
        BackHandler(enabled = currentRoute == YawpRoute.DESK && (noteRecording || noteOpening)) {
            toggleNoteRecording()
        }
        if (currentRoute == YawpRoute.DESK && noteInProgress) {
            ListeningScreen(
                writing = state.status is EngineStatus.Transcribing,
                livePreview = state.livePreview,
                level = { coordinator.level.value },
                startedAtElapsedMs = state.recordingStartedAtMs,
                onDone = ::toggleNoteRecording,
                onDiscard = { coordinator.cancelDictation() },
            )
        }

        // Nothing else has its words, and there is no Undo (DECISIONS.md D75).
        forgetting?.let { recording ->
            YawpConfirmDialog(
                title = "Delete this recording?",
                body = "What you said in it was never written down, so it is gone for good.",
                confirmLabel = "Delete",
                destructive = true,
                onConfirm = {
                    forgetting = null
                    coordinator.deleteUnfinished(recording)
                },
                onDismiss = { forgetting = null },
            )
        }

        val toast = activeToast
        if (toast != null) {
            YawpToastPill(
                message = toast.message,
                actionLabel = toast.actionLabel,
                onAction = toast.onAction,
                // On the home screen it sits above the speak button and its caption, or on first
                // run above the tall yellow sheet that holds them.
                modifier = Modifier
                    .align(Alignment.BottomCenter)
                    .systemBarsPadding()
                    .then(aboveKeyboard)
                    .padding(horizontal = 20.dp)
                    .padding(
                        bottom = when {
                            currentRoute != YawpRoute.DESK -> 20.dp
                            state.history.isEmpty() && pages.pages.isEmpty() ->
                                minOf(345.dp, LocalConfiguration.current.screenHeightDp.dp * 0.54f)
                            else -> 170.dp
                        },
                    ),
            )
        }
    }
}

private fun checkMicPermission(context: Context): Boolean =
    ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) ==
        PackageManager.PERMISSION_GRANTED

private fun checkImeStatus(context: Context): Pair<Boolean, Boolean> {
    val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
        ?: return false to false
    val expectedId = ComponentName(context, YawpInputMethodService::class.java).flattenToShortString()
    val enabled = imm.enabledInputMethodList.any {
        it.packageName == context.packageName || it.id == expectedId
    }
    val currentId = Settings.Secure.getString(
        context.contentResolver,
        Settings.Secure.DEFAULT_INPUT_METHOD,
    )
    val selected = currentId == expectedId || currentId?.startsWith("${context.packageName}/") == true
    return enabled to selected
}
