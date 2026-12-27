package io.github.bebhuvan.yawp.ime

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.inputmethodservice.InputMethodService
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.text.InputType
import android.view.HapticFeedbackConstants
import android.view.KeyEvent
import android.view.View
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.platform.ViewCompositionStrategy
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import androidx.core.view.WindowCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import androidx.lifecycle.setViewTreeLifecycleOwner
import androidx.savedstate.SavedStateRegistry
import androidx.savedstate.SavedStateRegistryController
import androidx.savedstate.SavedStateRegistryOwner
import androidx.savedstate.setViewTreeSavedStateRegistryOwner
import io.github.bebhuvan.yawp.MainActivity
import io.github.bebhuvan.yawp.R
import io.github.bebhuvan.yawp.YawpApplication
import io.github.bebhuvan.yawp.core.ModelCatalog
import io.github.bebhuvan.yawp.core.TextProcessor
import io.github.bebhuvan.yawp.engine.DictationOutcome
import io.github.bebhuvan.yawp.engine.EngineStatus
import io.github.bebhuvan.yawp.engine.RecordingCallbacks
import io.github.bebhuvan.yawp.engine.YawpEngineCoordinator
import io.github.bebhuvan.yawp.engine.concernsSurface
import io.github.bebhuvan.yawp.ui.components.HOLD_TO_TALK_MS
import io.github.bebhuvan.yawp.ui.components.VoiceLine
import io.github.bebhuvan.yawp.ui.components.VoiceMode
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors
import io.github.bebhuvan.yawp.ui.theme.YawpTheme
import kotlinx.coroutines.delay

/**
 * Compact Android voice bar IME:
 * - Auto-starts listening when opened (guarded against password fields and re-entry loops)
 * - Streams live composing previews via [android.view.inputmethod.InputConnection.setComposingText]
 * - Commits finalized text and automatically returns to the previous keyboard via
 *   [switchToPreviousInputMethod], unless pinned open for multi-sentence editing.
 */
class YawpInputMethodService :
    InputMethodService(),
    LifecycleOwner,
    SavedStateRegistryOwner {

    private val lifecycleRegistry = LifecycleRegistry(this)
    private val savedStateController = SavedStateRegistryController.create(this)

    override val lifecycle: Lifecycle get() = lifecycleRegistry
    override val savedStateRegistry: SavedStateRegistry get() = savedStateController.savedStateRegistry

    private lateinit var coordinator: YawpEngineCoordinator
    private val mainHandler = Handler(Looper.getMainLooper())

    private val imeNotice = mutableStateOf<String?>(null)
    private val imeDoneMode = mutableStateOf(false)
    /** The dictation this keyboard started; one from elsewhere in yawp is not its to stop. */
    private val ownDictation = mutableStateOf<Long?>(null)
    private val hasMicPermission = mutableStateOf(false)
    private val imePinnedOpen = mutableStateOf(false)
    private val lastCommitted = mutableStateOf("")

    @Volatile
    private var inputSessionId = 0L

    @Volatile
    private var tapStartedThisGesture = false

    @Volatile
    private var returnAfterCommit = false

    private var lastAutoReturnAtMs = 0L
    private var pendingAutoReturnRunnable: Runnable? = null

    override fun onCreate() {
        super.onCreate()
        savedStateController.performRestore(null)
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_CREATE)
        coordinator = (application as YawpApplication).coordinator
        refreshMicPermission()
        coordinator.ensureLoaded()
    }

    override fun onCreateInputView(): View {
        window?.window?.decorView?.let { decor ->
            decor.setViewTreeLifecycleOwner(this)
            decor.setViewTreeSavedStateRegistryOwner(this)
        }
        return ComposeView(this).apply {
            setViewTreeLifecycleOwner(this@YawpInputMethodService)
            setViewTreeSavedStateRegistryOwner(this@YawpInputMethodService)
            setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnDetachedFromWindow)
            setContent {
                val state by coordinator.state.collectAsState()
                val notice by imeNotice
                val doneMode by imeDoneMode
                val micOk by hasMicPermission
                val pinned by imePinnedOpen
                val committed by lastCommitted
                val own by ownDictation

                YawpTheme(appearance = state.settings.appearance) {
                    YawpImeKeyboard(
                        status = state.status,
                        level = { coordinator.level.value },
                        livePreview = state.livePreview,
                        lastDictationText = state.lastDictationText,
                        notice = notice,
                        showDoneTick = doneMode,
                        hasMicPermission = micOk,
                        pinnedOpen = pinned,
                        canUndo = committed.isNotEmpty(),
                        ownsDictation = own != null,
                        onPressDown = { handleDictatePressDown() },
                        onPressUp = { isHold -> handleDictatePressUp(isHold) },
                        onFinish = { finishDictation() },
                        onCancel = { cancelDictation() },
                        onTogglePin = { togglePin() },
                        onUndo = { undoLastCommit() },
                        onInsertLast = { insertLastDictation() },
                        onSwitchKeyboard = { handleSwitchKeyboard() },
                        onSpace = { insertPlainText(" ") },
                        onBackspace = { deleteOneBackward() },
                        onEnter = { performEnter() },
                        onOpenApp = { openCompanionApp() },
                    )
                }
            }
        }
    }

    override fun onStartInput(attribute: EditorInfo?, restarting: Boolean) {
        super.onStartInput(attribute, restarting)
        if (!restarting) {
            cancelPendingAutoReturn()
            inputSessionId += 1L
            lastCommitted.value = ""
            finishOwnDictation()
        }
    }

    /** Lets go of this keyboard's dictation, if it has one; its words still go to the history. */
    private fun finishOwnDictation() {
        val token = ownDictation.value ?: return
        ownDictation.value = null
        setKeepScreenOn(false)
        tapStartedThisGesture = false
        returnAfterCommit = false
        coordinator.stopDictation(token)
    }

    private fun setKeepScreenOn(keepOn: Boolean) {
        val imeWindow = window?.window ?: return
        if (keepOn) {
            imeWindow.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        } else {
            imeWindow.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
    }

    override fun onFinishInput() {
        cancelPendingAutoReturn()
        inputSessionId += 1L
        if (ownDictation.value != null) {
            clearComposingPreview()
            finishOwnDictation()
        }
        super.onFinishInput()
    }

    override fun onStartInputView(info: EditorInfo?, restarting: Boolean) {
        super.onStartInputView(info, restarting)
        cancelPendingAutoReturn()
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_START)
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_RESUME)
        refreshMicPermission()
        coordinator.ensureLoaded()
        imeDoneMode.value = false
        imeNotice.value = null
        returnAfterCommit = false
        syncImeNavBarAppearance()

        if (!restarting) {
            maybeAutoStartListening(info)
        }
    }

    private fun maybeAutoStartListening(info: EditorInfo?) {
        val state = coordinator.state.value
        if (!state.settings.autoStartListening) return
        if (imePinnedOpen.value) return
        if (!hasMicPermission.value) return
        if (info != null && isPasswordInputType(info.inputType)) {
            imeNotice.value = "Password field — tap Speak if needed"
            return
        }
        val elapsedSinceReturn = SystemClock.elapsedRealtime() - lastAutoReturnAtMs
        if (elapsedSinceReturn in 0L..AUTO_RETURN_COOLDOWN_MS) return
        if (state.status is EngineStatus.Ready) {
            startImeRecording(autoStarted = true)
        }
    }

    private fun syncImeNavBarAppearance() {
        val imeWindow = window?.window ?: return
        val appearance = coordinator.state.value.settings.appearance
        val isDark = when (appearance) {
            io.github.bebhuvan.yawp.data.Appearance.DARK -> true
            io.github.bebhuvan.yawp.data.Appearance.LIGHT -> false
            io.github.bebhuvan.yawp.data.Appearance.SYSTEM -> {
                val mask = resources.configuration.uiMode and android.content.res.Configuration.UI_MODE_NIGHT_MASK
                mask == android.content.res.Configuration.UI_MODE_NIGHT_YES
            }
        }
        WindowCompat.getInsetsController(imeWindow, imeWindow.decorView).isAppearanceLightNavigationBars = !isDark
    }

    override fun onFinishInputView(finishingInput: Boolean) {
        super.onFinishInputView(finishingInput)
        cancelPendingAutoReturn()
        if (ownDictation.value != null) {
            clearComposingPreview()
            finishOwnDictation()
        }
        lifecycleRegistry.pauseAndStopIfActive()
    }

    override fun onDestroy() {
        cancelPendingAutoReturn()
        // Android may shut the keyboard mid-sentence; what was said is kept in the history.
        finishOwnDictation()
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_DESTROY)
        super.onDestroy()
    }

    private fun refreshMicPermission() {
        hasMicPermission.value = ContextCompat.checkSelfPermission(
            this,
            Manifest.permission.RECORD_AUDIO,
        ) == PackageManager.PERMISSION_GRANTED
    }

    private fun performHaptic(confirm: Boolean = false) {
        val view = window?.window?.decorView ?: return
        val flag = if (confirm && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            HapticFeedbackConstants.CONFIRM
        } else {
            HapticFeedbackConstants.KEYBOARD_TAP
        }
        runCatching { view.performHapticFeedback(flag) }
    }

    private fun handleDictatePressDown() {
        cancelPendingAutoReturn()
        refreshMicPermission()
        if (!hasMicPermission.value) {
            imeNotice.value = "Allow microphone permission in yawp"
            openCompanionApp()
            return
        }
        val currentStatus = coordinator.state.value.status
        when (currentStatus) {
            is EngineStatus.Ready -> startImeRecording(autoStarted = false)
            // This keyboard's own recording is stopped on release, so the toggle is clean.
            is EngineStatus.Starting, is EngineStatus.Recording ->
                if (ownDictation.value == null) imeNotice.value = LISTENING_ELSEWHERE
            is EngineStatus.Unavailable -> {
                if (coordinator.state.value.installedModels.isEmpty()) {
                    imeNotice.value = "Download a speech model in yawp"
                    openCompanionApp(route = MainActivity.ROUTE_MODELS)
                } else {
                    imeNotice.value = currentStatus.reason
                    coordinator.ensureLoaded()
                }
            }

            is EngineStatus.Loading -> {
                imeNotice.value = "${ModelCatalog.displayTitle(currentStatus.model)} is loading…"
            }

            EngineStatus.Transcribing -> Unit
        }
    }

    private fun handleDictatePressUp(wasLongHold: Boolean) {
        val token = ownDictation.value ?: return
        // A short tap that started it leaves it listening hands-free; the next tap stops it.
        if (wasLongHold || !tapStartedThisGesture) coordinator.stopDictation(token)
        tapStartedThisGesture = false
    }

    private fun finishDictation() {
        val token = ownDictation.value ?: return
        tapStartedThisGesture = false
        performHaptic(confirm = false)
        coordinator.stopDictation(token)
    }

    private fun togglePin() {
        imePinnedOpen.value = !imePinnedOpen.value
        performHaptic(confirm = false)
    }

    private fun startImeRecording(autoStarted: Boolean) {
        cancelPendingAutoReturn()
        val sessionId = inputSessionId
        imeNotice.value = null
        imeDoneMode.value = false
        val field = currentInputEditorInfo
        val token = coordinator.startDictation(
            isNote = false,
            private = field != null && isPrivateField(field.inputType, field.imeOptions),
            callbacks = object : RecordingCallbacks {
                override fun onLivePreview(token: Long, previewText: String) {
                    // After Cancel a preview may still be on its way; it must not come back.
                    if (sessionId != inputSessionId || ownDictation.value != token) return
                    if (!shouldUpdateComposingPreview(previewText)) return
                    val ic = currentInputConnection ?: return
                    val info = currentInputEditorInfo
                    if (canUseComposingText(info)) {
                        runCatching {
                            ic.beginBatchEdit()
                            ic.setComposingText(previewText, 1)
                            ic.endBatchEdit()
                        }
                    }
                }

                override fun onFinished(token: Long, outcome: DictationOutcome) {
                    if (!concernsSurface(ownDictation.value, token)) return
                    ownDictation.value = null
                    setKeepScreenOn(false)
                    tapStartedThisGesture = false
                    val shouldReturn = returnAfterCommit ||
                        (coordinator.state.value.settings.autoReturnKeyboard && !imePinnedOpen.value)
                    returnAfterCommit = false

                    if (outcome.typingText.isEmpty()) {
                        if (sessionId == inputSessionId) {
                            clearComposingPreview()
                        }
                        imeDoneMode.value = false
                        imeNotice.value = "Nothing came through"
                        return
                    }
                    if (sessionId != inputSessionId) {
                        imeDoneMode.value = false
                        imeNotice.value = if (outcome.keptInHistory) {
                            "Switched field — kept in history"
                        } else {
                            "Switched field — text not inserted"
                        }
                        return
                    }
                    val ic = currentInputConnection
                    if (ic != null) {
                        val committed = runCatching {
                            ic.beginBatchEdit()
                            ic.commitText(outcome.typingText, 1)
                            ic.endBatchEdit()
                            true
                        }.getOrDefault(false)
                        if (committed) {
                            lastCommitted.value = outcome.typingText
                            imeDoneMode.value = true
                            imeNotice.value = "Typed"
                            performHaptic(confirm = true)
                            if (shouldReturn) {
                                scheduleAutoReturn()
                            }
                        } else {
                            imeNotice.value = notInserted(outcome)
                        }
                    } else {
                        imeNotice.value = notInserted(outcome)
                    }
                }

                override fun onCancelled(token: Long) {
                    if (!concernsSurface(ownDictation.value, token)) return
                    ownDictation.value = null
                    setKeepScreenOn(false)
                    if (sessionId == inputSessionId) {
                        val shouldReturn = returnAfterCommit
                        tapStartedThisGesture = false
                        returnAfterCommit = false
                        clearComposingPreview()
                        imeNotice.value = null
                        if (shouldReturn) returnToPreviousKeyboard()
                    }
                }

                override fun onFailed(token: Long, reason: String) {
                    if (!concernsSurface(ownDictation.value, token)) return
                    ownDictation.value = null
                    setKeepScreenOn(false)
                    if (sessionId == inputSessionId) {
                        tapStartedThisGesture = false
                        returnAfterCommit = false
                        clearComposingPreview()
                        imeNotice.value = reason
                    }
                }
            },
        )
        if (token == null) {
            imeNotice.value = LISTENING_ELSEWHERE
            return
        }
        ownDictation.value = token
        setKeepScreenOn(true)
        tapStartedThisGesture = !autoStarted
        performHaptic(confirm = false)
    }

    private fun notInserted(outcome: DictationOutcome): String =
        if (outcome.keptInHistory) "Couldn't insert here — kept in history" else "Couldn't insert here, and not kept"

    private fun cancelDictation() {
        val token = ownDictation.value ?: return
        cancelPendingAutoReturn()
        val shouldReturn = coordinator.state.value.settings.autoReturnKeyboard && !imePinnedOpen.value
        ownDictation.value = null
        setKeepScreenOn(false)
        tapStartedThisGesture = false
        returnAfterCommit = false
        clearComposingPreview()
        coordinator.cancelDictation(token)
        performHaptic(confirm = false)
        if (shouldReturn) {
            lastAutoReturnAtMs = SystemClock.elapsedRealtime()
            returnToPreviousKeyboard()
        }
    }

    private fun handleSwitchKeyboard() {
        cancelPendingAutoReturn()
        ownDictation.value?.let { token ->
            // Finish and commit in-progress speech before returning so nothing is lost.
            returnAfterCommit = true
            coordinator.stopDictation(token)
            return
        }
        returnToPreviousKeyboard()
    }

    private fun scheduleAutoReturn() {
        cancelPendingAutoReturn()
        val runnable = Runnable {
            pendingAutoReturnRunnable = null
            lastAutoReturnAtMs = SystemClock.elapsedRealtime()
            returnToPreviousKeyboard()
        }
        pendingAutoReturnRunnable = runnable
        mainHandler.postDelayed(runnable, AUTO_RETURN_DELAY_MS)
    }

    private fun cancelPendingAutoReturn() {
        pendingAutoReturnRunnable?.let { mainHandler.removeCallbacks(it) }
        pendingAutoReturnRunnable = null
    }

    private fun clearComposingPreview() {
        val ic = currentInputConnection ?: return
        runCatching {
            ic.beginBatchEdit()
            ic.setComposingText("", 0)
            ic.finishComposingText()
            ic.endBatchEdit()
        }
    }

    private fun canUseComposingText(info: EditorInfo?): Boolean {
        info ?: return false
        val cls = info.inputType and InputType.TYPE_MASK_CLASS
        if (cls != InputType.TYPE_CLASS_TEXT) return false
        return !isPasswordInputType(info.inputType)
    }

    private fun undoLastCommit() {
        val committed = lastCommitted.value
        val ic = currentInputConnection ?: return
        lastCommitted.value = ""
        val before = runCatching { ic.getTextBeforeCursor(committed.length, 0) }.getOrNull()
        if (!canUndoCommit(committed, before)) {
            imeDoneMode.value = false
            imeNotice.value = "The text has changed, so nothing was undone"
            return
        }
        val ok = runCatching {
            ic.beginBatchEdit()
            ic.finishComposingText()
            ic.deleteSurroundingText(committed.length, 0)
            ic.endBatchEdit()
            true
        }.getOrDefault(false)
        if (ok) {
            imeDoneMode.value = false
            imeNotice.value = "Undone"
            performHaptic(confirm = false)
        }
    }

    private fun insertLastDictation() {
        val last = coordinator.state.value.lastDictationText?.takeIf { it.isNotBlank() } ?: return
        val formatted = TextProcessor.forTyping(last)
        val ic = currentInputConnection
        if (ic == null) {
            imeNotice.value = "No active text field"
            return
        }
        val ok = runCatching {
            ic.beginBatchEdit()
            ic.finishComposingText()
            ic.commitText(formatted, 1)
            ic.endBatchEdit()
            true
        }.getOrDefault(false)
        if (ok) {
            lastCommitted.value = formatted
            imeDoneMode.value = true
            imeNotice.value = "Inserted last"
        }
    }

    private fun insertPlainText(text: String) {
        val ic = currentInputConnection ?: return
        runCatching {
            ic.beginBatchEdit()
            ic.finishComposingText()
            ic.commitText(text, 1)
            ic.endBatchEdit()
        }
        lastCommitted.value = ""
    }

    private fun deleteOneBackward() {
        val ic = currentInputConnection ?: return
        runCatching {
            val selected = ic.getSelectedText(0)
            if (!selected.isNullOrEmpty()) {
                ic.commitText("", 1)
            } else {
                // Code points, so an emoji goes whole instead of leaving half a character.
                ic.deleteSurroundingTextInCodePoints(1, 0)
            }
        }
        lastCommitted.value = ""
    }

    private fun performEnter() {
        val ic = currentInputConnection ?: return
        lastCommitted.value = ""
        val info = currentInputEditorInfo
        val action = (info?.imeOptions ?: 0) and EditorInfo.IME_MASK_ACTION
        val hasAction = info != null &&
            (info.imeOptions and EditorInfo.IME_FLAG_NO_ENTER_ACTION) == 0 &&
            action != EditorInfo.IME_ACTION_NONE &&
            action != EditorInfo.IME_ACTION_UNSPECIFIED

        if (hasAction) {
            if (ic.performEditorAction(action)) return
        }
        sendDownUpKeyEvents(KeyEvent.KEYCODE_ENTER)
    }

    private fun returnToPreviousKeyboard() {
        val switched = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            runCatching { switchToPreviousInputMethod() }.getOrDefault(false) ||
                runCatching { switchToNextInputMethod(false) }.getOrDefault(false)
        } else {
            @Suppress("DEPRECATION")
            val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
            val token = window?.window?.attributes?.token
            @Suppress("DEPRECATION")
            (imm?.switchToLastInputMethod(token) == true) ||
                (imm?.switchToNextInputMethod(token, false) == true)
        }
        if (!switched) {
            val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
            imm?.showInputMethodPicker()
        }
    }

    private fun openCompanionApp(route: String? = null) {
        val intent = Intent(this, MainActivity::class.java).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            if (route != null) {
                putExtra(MainActivity.EXTRA_ROUTE, route)
            }
        }
        startActivity(intent)
    }

    companion object {
        private const val AUTO_RETURN_DELAY_MS = 150L
        private const val AUTO_RETURN_COOLDOWN_MS = 800L
        private const val LISTENING_ELSEWHERE = "yawp is already listening elsewhere"
    }
}

@Composable
private fun YawpImeKeyboard(
    status: EngineStatus,
    level: () -> Float,
    livePreview: String,
    lastDictationText: String?,
    notice: String?,
    showDoneTick: Boolean,
    hasMicPermission: Boolean,
    pinnedOpen: Boolean,
    canUndo: Boolean,
    ownsDictation: Boolean,
    onPressDown: () -> Unit,
    onPressUp: (wasLongHold: Boolean) -> Unit,
    onFinish: () -> Unit,
    onCancel: () -> Unit,
    onTogglePin: () -> Unit,
    onUndo: () -> Unit,
    onInsertLast: () -> Unit,
    onSwitchKeyboard: () -> Unit,
    onSpace: () -> Unit,
    onBackspace: () -> Unit,
    onEnter: () -> Unit,
    onOpenApp: () -> Unit,
) {
    val colors = LocalYawpColors.current
    val isListening = status is EngineStatus.Recording && ownsDictation
    val isWriting = status is EngineStatus.Transcribing
    // The big zone stays while a finger is on it: swapping it out mid-press would lose the
    // release, and a hold would go on listening.
    var zonePressed by remember { mutableStateOf(false) }
    val isCompactSingleShot = ownsDictation && (isListening || isWriting) && !pinnedOpen && !zonePressed

    // Each voice line starts out hearing something and reports only changes, so this starts afresh with it.
    var quiet by remember(isListening, isCompactSingleShot) { mutableStateOf(false) }

    val mode = when {
        !hasMicPermission -> VoiceMode.OFF
        isListening -> VoiceMode.LISTENING
        isWriting -> VoiceMode.WRITING
        status is EngineStatus.Unavailable -> VoiceMode.OFF
        showDoneTick -> VoiceMode.DONE
        else -> VoiceMode.RESTING
    }

    val statusText = when {
        !hasMicPermission -> "Allow microphone in yawp"
        isListening -> if (quiet) "Still here" else "Listening"
        isWriting -> "Writing it down"
        status is EngineStatus.Recording -> "Listening elsewhere in yawp"
        status is EngineStatus.Starting -> "One moment"
        status is EngineStatus.Loading -> "Waking up"
        status is EngineStatus.Unavailable -> notice ?: status.reason
        notice != null -> notice
        else -> "Ready"
    }

    val statusColor = when {
        isListening -> colors.ink
        status is EngineStatus.Unavailable || !hasMicPermission -> colors.warn
        else -> colors.dim
    }

    Column(
        verticalArrangement = Arrangement.spacedBy(6.dp),
        modifier = Modifier
            .fillMaxWidth()
            .background(colors.tray)
            .navigationBarsPadding()
            .padding(horizontal = 8.dp, vertical = 8.dp),
    ) {
        // Status on the left in words; quiet actions on the right (DECISIONS.md D38).
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .height(40.dp)
                .padding(start = 8.dp),
        ) {
            Text(
                text = statusText,
                fontSize = 13.sp,
                fontWeight = if (isListening) FontWeight.SemiBold else FontWeight.Medium,
                color = statusColor,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )

            if (isCompactSingleShot) {
                ImeSmallIconButton(
                    iconRes = R.drawable.ic_pin,
                    description = "Keep voice bar open",
                    active = pinnedOpen,
                    onClick = onTogglePin,
                )
                ImeSmallIconButton(
                    iconRes = R.drawable.ic_close,
                    description = "Cancel recording",
                    active = false,
                    onClick = onCancel,
                )
                if (isListening) ImeDoneButton(onClick = onFinish)
            } else {
                if (canUndo && status is EngineStatus.Ready) {
                    ImeChipButton(label = "Undo", onClick = onUndo)
                } else if (!lastDictationText.isNullOrBlank() && status is EngineStatus.Ready) {
                    ImeChipButton(label = "Paste last", onClick = onInsertLast)
                }
                if (status is EngineStatus.Unavailable || !hasMicPermission) {
                    ImeChipButton(label = "Set up", emphasized = true, onClick = onOpenApp)
                }
                if (isListening && !zonePressed) ImeDoneButton(onClick = onFinish)
                ImeSmallIconButton(
                    iconRes = R.drawable.ic_pin,
                    description = if (pinnedOpen) "Unpin voice bar" else "Keep voice bar open",
                    active = pinnedOpen,
                    onClick = onTogglePin,
                )
            }
        }

        if (isCompactSingleShot) {
            VoiceLine(
                mode = mode,
                level = level,
                color = colors.voice,
                height = 60.dp,
                bleeds = true,
                onQuiet = { quiet = it },
                modifier = Modifier
                    .clip(RoundedCornerShape(16.dp))
                    .background(colors.zone)
                    .padding(vertical = 6.dp),
            )
            if (livePreview.isNotEmpty()) {
                Text(
                    text = livePreview,
                    fontSize = 15.sp,
                    color = colors.ink,
                    maxLines = 1,
                    overflow = TextOverflow.StartEllipsis,
                    modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
                )
            }
        } else {
            ImeVoiceZone(
                status = status,
                isListening = isListening,
                pressed = zonePressed,
                mode = mode,
                level = level,
                livePreview = livePreview,
                hasMicPermission = hasMicPermission,
                onQuiet = { quiet = it },
                onPressedChange = { zonePressed = it },
                onPressDown = onPressDown,
                onPressUp = onPressUp,
            )

            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                modifier = Modifier.fillMaxWidth(),
            ) {
                ImeIconKey(
                    iconRes = R.drawable.ic_keyboard_switch,
                    description = "Switch keyboard",
                    onClick = onSwitchKeyboard,
                )
                if (isListening) {
                    ImeLabelKey(label = "Cancel", onClick = onCancel, modifier = Modifier.weight(1f))
                } else {
                    ImeLabelKey(label = "space", onClick = onSpace, modifier = Modifier.weight(1f))
                }
                ImeRepeatableIconKey(
                    iconRes = R.drawable.ic_backspace,
                    description = "Backspace",
                    onTrigger = onBackspace,
                )
                ImeIconKey(
                    iconRes = R.drawable.ic_return,
                    description = "Enter",
                    onClick = onEnter,
                    strong = true,
                )
            }
        }
    }
}

@Composable
private fun ImeChipButton(
    label: String,
    emphasized: Boolean = false,
    onClick: () -> Unit,
) {
    val colors = LocalYawpColors.current
    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .height(40.dp)
            .clip(CircleShape)
            .clickable(onClick = onClick)
            .padding(horizontal = 12.dp),
    ) {
        Text(
            text = label,
            fontSize = 14.sp,
            fontWeight = FontWeight.Medium,
            color = if (emphasized) colors.warn else colors.ink,
        )
    }
}

@Composable
private fun ImeSmallIconButton(
    iconRes: Int,
    description: String,
    active: Boolean,
    onClick: () -> Unit,
) {
    val colors = LocalYawpColors.current
    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .size(40.dp)
            .clip(CircleShape)
            .background(if (active) colors.key else Color.Transparent)
            .clickable(onClick = onClick),
    ) {
        Icon(
            painter = painterResource(iconRes),
            contentDescription = description,
            tint = if (active) colors.ink else colors.dim,
            modifier = Modifier.size(18.dp),
        )
    }
}

/**
 * The big area of the keyboard is the speak control: tap to start and keep going, hold to
 * talk until release. It is yellow like the speak button, and the pen writes across it.
 */
@Composable
private fun ImeVoiceZone(
    status: EngineStatus,
    isListening: Boolean,
    pressed: Boolean,
    mode: VoiceMode,
    level: () -> Float,
    livePreview: String,
    hasMicPermission: Boolean,
    onQuiet: (Boolean) -> Unit,
    onPressedChange: (Boolean) -> Unit,
    onPressDown: () -> Unit,
    onPressUp: (wasLongHold: Boolean) -> Unit,
) {
    val colors = LocalYawpColors.current
    val label = when {
        !hasMicPermission -> "Allow the microphone in yawp"
        status is EngineStatus.Unavailable -> "Choose a speech model in yawp"
        status is EngineStatus.Loading -> "Waking up"
        status is EngineStatus.Transcribing -> "Writing it down"
        isListening && pressed -> "Release to finish"
        isListening -> "Tap to finish"
        status is EngineStatus.Recording -> "Finish the other recording first"
        else -> "Tap to speak, or hold to talk"
    }

    val latestOnPressedChange by rememberUpdatedState(onPressedChange)
    val latestOnPressDown by rememberUpdatedState(onPressDown)
    val latestOnPressUp by rememberUpdatedState(onPressUp)

    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
        modifier = Modifier
            .fillMaxWidth()
            .height(164.dp)
            .clip(RoundedCornerShape(20.dp))
            .background(colors.zone)
            .semantics {
                contentDescription = label
                role = Role.Button
                // TalkBack never touches the pointer code below; its double tap is a short tap.
                onClick(label = label) {
                    latestOnPressDown()
                    latestOnPressUp(false)
                    true
                }
            }
            .pointerInput(Unit) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    val downTime = System.currentTimeMillis()
                    latestOnPressedChange(true)
                    latestOnPressDown()
                    try {
                        waitForUpOrCancellation()
                    } finally {
                        latestOnPressedChange(false)
                    }
                    latestOnPressUp(System.currentTimeMillis() - downTime >= HOLD_TO_TALK_MS)
                }
            }
            .padding(vertical = 14.dp),
    ) {
        VoiceLine(
            mode = mode,
            level = level,
            color = colors.voice,
            height = 96.dp,
            bleeds = true,
            onQuiet = onQuiet,
        )
        Spacer(Modifier.height(10.dp))
        // What was heard takes the place of the hint, on the same line.
        val heardText = if (isListening) livePreview else ""
        Text(
            text = heardText.ifEmpty { label },
            fontSize = 15.sp,
            fontWeight = FontWeight.Medium,
            color = colors.ink,
            maxLines = 1,
            overflow = if (heardText.isEmpty()) TextOverflow.Ellipsis else TextOverflow.StartEllipsis,
            modifier = Modifier.padding(horizontal = 16.dp),
        )
    }
}

/** Ends the dictation and types it. */
@Composable
private fun ImeDoneButton(onClick: () -> Unit) {
    val colors = LocalYawpColors.current
    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .padding(start = 4.dp)
            .height(38.dp)
            .clip(CircleShape)
            .background(colors.ink)
            .clickable(onClickLabel = "Finish and type", role = Role.Button, onClick = onClick)
            .padding(horizontal = 20.dp),
    ) {
        Text(text = "Done", fontSize = 14.5.sp, fontWeight = FontWeight.SemiBold, color = colors.paper)
    }
}

@Composable
private fun ImeIconKey(
    iconRes: Int,
    description: String,
    onClick: () -> Unit,
    strong: Boolean = false,
) {
    val colors = LocalYawpColors.current
    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .size(if (strong) 60.dp else 52.dp, 50.dp)
            .clip(ImeKeyShape)
            .background(if (strong) colors.ink else colors.key)
            .clickable(onClick = onClick),
    ) {
        Icon(
            painter = painterResource(iconRes),
            contentDescription = description,
            tint = if (strong) colors.paper else colors.ink,
            modifier = Modifier.size(19.dp),
        )
    }
}

@Composable
private fun ImeLabelKey(
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    Box(
        contentAlignment = Alignment.Center,
        modifier = modifier
            .height(50.dp)
            .clip(ImeKeyShape)
            .background(colors.key)
            .clickable(onClick = onClick),
    ) {
        Text(
            text = label,
            fontSize = 15.sp,
            color = colors.ink,
        )
    }
}

private val ImeKeyShape = RoundedCornerShape(14.dp)

@Composable
private fun ImeRepeatableIconKey(
    iconRes: Int,
    description: String,
    onTrigger: () -> Unit,
) {
    val colors = LocalYawpColors.current
    var held by remember { mutableStateOf(false) }
    val latestOnTrigger by rememberUpdatedState(onTrigger)

    androidx.compose.runtime.LaunchedEffect(held) {
        if (held) {
            onTrigger()
            delay(380)
            while (held) {
                onTrigger()
                delay(65)
            }
        }
    }

    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .size(52.dp, 50.dp)
            .clip(ImeKeyShape)
            .background(if (held) colors.field else colors.key)
            .semantics {
                contentDescription = description
                role = Role.Button
                onClick(label = description) {
                    latestOnTrigger()
                    true
                }
            }
            .pointerInput(Unit) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    held = true
                    waitForUpOrCancellation()
                    held = false
                }
            },
    ) {
        Icon(
            painter = painterResource(iconRes),
            contentDescription = null,
            tint = colors.ink,
            modifier = Modifier.size(19.dp),
        )
    }
}
