package io.github.bebhuvan.yawp.ime

import io.github.bebhuvan.yawp.ui.components.HOLD_TO_TALK_MS
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.graphics.Color
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.shape.CircleShape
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
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.platform.ViewCompositionStrategy
import androidx.compose.ui.res.painterResource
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
import io.github.bebhuvan.yawp.ui.components.VoiceLine
import io.github.bebhuvan.yawp.ui.components.VoiceMode
import io.github.bebhuvan.yawp.ui.components.YawpButtonShape
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors
import io.github.bebhuvan.yawp.ui.theme.NewsreaderFontFamily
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
    private val imeHoldingDictation = mutableStateOf(false)
    private val hasMicPermission = mutableStateOf(false)
    private val imePinnedOpen = mutableStateOf(false)
    private val lastCommittedLength = mutableIntStateOf(0)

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
                val undoLen by lastCommittedLength

                YawpTheme(appearance = state.settings.appearance) {
                    YawpImeKeyboard(
                        status = state.status,
                        level = state.level,
                        livePreview = state.livePreview,
                        lastDictationText = state.lastDictationText,
                        notice = notice,
                        showDoneTick = doneMode,
                        hasMicPermission = micOk,
                        pinnedOpen = pinned,
                        canUndo = undoLen > 0,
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
            lastCommittedLength.intValue = 0
            if (imeHoldingDictation.value) {
                imeHoldingDictation.value = false
                tapStartedThisGesture = false
                returnAfterCommit = false
                coordinator.stopDictation()
            }
        }
    }

    override fun onFinishInput() {
        cancelPendingAutoReturn()
        inputSessionId += 1L
        if (imeHoldingDictation.value) {
            imeHoldingDictation.value = false
            tapStartedThisGesture = false
            returnAfterCommit = false
            clearComposingPreview()
            coordinator.stopDictation()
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
        if (isPasswordField(info)) {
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
        if (imeHoldingDictation.value) {
            imeHoldingDictation.value = false
            tapStartedThisGesture = false
            returnAfterCommit = false
            clearComposingPreview()
            coordinator.stopDictation()
        }
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_PAUSE)
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_STOP)
    }

    override fun onDestroy() {
        cancelPendingAutoReturn()
        if (imeHoldingDictation.value) {
            imeHoldingDictation.value = false
            coordinator.cancelDictation()
        }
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
            is EngineStatus.Recording -> Unit // Handled on release to toggle stop cleanly.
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
        if (!imeHoldingDictation.value) return
        if (wasLongHold) {
            tapStartedThisGesture = false
            coordinator.stopDictation()
        } else if (tapStartedThisGesture) {
            // Short tap toggles into hands-free listening; next tap stops it.
            tapStartedThisGesture = false
        } else {
            coordinator.stopDictation()
        }
    }

    private fun finishDictation() {
        if (!imeHoldingDictation.value) return
        tapStartedThisGesture = false
        performHaptic(confirm = false)
        coordinator.stopDictation()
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
        imeHoldingDictation.value = true
        tapStartedThisGesture = !autoStarted
        performHaptic(confirm = false)
        coordinator.startDictation(
            isNote = false,
            callbacks = object : RecordingCallbacks {
                override fun onLivePreview(previewText: String) {
                    if (sessionId != inputSessionId) return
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

                override fun onFinished(outcome: DictationOutcome) {
                    imeHoldingDictation.value = false
                    tapStartedThisGesture = false
                    val shouldReturn = returnAfterCommit ||
                        (coordinator.state.value.settings.autoReturnKeyboard && !imePinnedOpen.value)
                    returnAfterCommit = false

                    val keptInHistory = coordinator.state.value.settings.keep !=
                        io.github.bebhuvan.yawp.data.Keep.NOTHING
                    if (outcome.typingText.isEmpty()) {
                        if (sessionId == inputSessionId) {
                            clearComposingPreview()
                        }
                        imeDoneMode.value = false
                        imeNotice.value = "Didn't catch that"
                        return
                    }
                    if (sessionId != inputSessionId) {
                        imeDoneMode.value = false
                        imeNotice.value = if (keptInHistory) {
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
                            lastCommittedLength.intValue = outcome.typingText.length
                            imeDoneMode.value = true
                            imeNotice.value = "Typed"
                            performHaptic(confirm = true)
                            if (shouldReturn) {
                                scheduleAutoReturn()
                            }
                        } else {
                            imeNotice.value = if (keptInHistory) {
                                "Couldn't insert here — kept in history"
                            } else {
                                "Couldn't insert here (history is off)"
                            }
                        }
                    } else {
                        imeNotice.value = if (keptInHistory) {
                            "Couldn't insert here — kept in history"
                        } else {
                            "Couldn't insert here (history is off)"
                        }
                    }
                }

                override fun onCancelled() {
                    if (sessionId == inputSessionId) {
                        imeHoldingDictation.value = false
                        tapStartedThisGesture = false
                        returnAfterCommit = false
                        clearComposingPreview()
                        imeNotice.value = null
                    }
                }

                override fun onFailed(reason: String) {
                    if (sessionId == inputSessionId) {
                        imeHoldingDictation.value = false
                        tapStartedThisGesture = false
                        returnAfterCommit = false
                        clearComposingPreview()
                        imeNotice.value = reason
                    }
                }
            },
        )
    }

    private fun cancelDictation() {
        cancelPendingAutoReturn()
        val shouldReturn = coordinator.state.value.settings.autoReturnKeyboard && !imePinnedOpen.value
        imeHoldingDictation.value = false
        tapStartedThisGesture = false
        returnAfterCommit = false
        clearComposingPreview()
        coordinator.cancelDictation()
        performHaptic(confirm = false)
        if (shouldReturn) {
            lastAutoReturnAtMs = SystemClock.elapsedRealtime()
            returnToPreviousKeyboard()
        }
    }

    private fun handleSwitchKeyboard() {
        cancelPendingAutoReturn()
        if (imeHoldingDictation.value) {
            // Finish and commit in-progress speech before returning so nothing is lost.
            returnAfterCommit = true
            coordinator.stopDictation()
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

    private fun isPasswordField(info: EditorInfo?): Boolean {
        info ?: return false
        val cls = info.inputType and InputType.TYPE_MASK_CLASS
        val variation = info.inputType and InputType.TYPE_MASK_VARIATION
        return when (cls) {
            InputType.TYPE_CLASS_TEXT ->
                variation == InputType.TYPE_TEXT_VARIATION_PASSWORD ||
                    variation == InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD ||
                    variation == InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD

            InputType.TYPE_CLASS_NUMBER ->
                variation == InputType.TYPE_NUMBER_VARIATION_PASSWORD

            else -> false
        }
    }

    private fun canUseComposingText(info: EditorInfo?): Boolean {
        info ?: return false
        val cls = info.inputType and InputType.TYPE_MASK_CLASS
        if (cls != InputType.TYPE_CLASS_TEXT) return false
        return !isPasswordField(info)
    }

    private fun undoLastCommit() {
        val len = lastCommittedLength.intValue
        if (len <= 0) return
        val ic = currentInputConnection ?: return
        val ok = runCatching {
            ic.beginBatchEdit()
            ic.finishComposingText()
            ic.deleteSurroundingText(len, 0)
            ic.endBatchEdit()
            true
        }.getOrDefault(false)
        if (ok) {
            lastCommittedLength.intValue = 0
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
            lastCommittedLength.intValue = formatted.length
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
        lastCommittedLength.intValue = 0
    }

    private fun deleteOneBackward() {
        val ic = currentInputConnection ?: return
        runCatching {
            val selected = ic.getSelectedText(0)
            if (!selected.isNullOrEmpty()) {
                ic.commitText("", 1)
            } else {
                ic.deleteSurroundingText(1, 0)
            }
        }
        lastCommittedLength.intValue = 0
    }

    private fun performEnter() {
        val ic = currentInputConnection ?: return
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
    }
}

@Composable
private fun YawpImeKeyboard(
    status: EngineStatus,
    level: Float,
    livePreview: String,
    lastDictationText: String?,
    notice: String?,
    showDoneTick: Boolean,
    hasMicPermission: Boolean,
    pinnedOpen: Boolean,
    canUndo: Boolean,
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
    val isListening = status is EngineStatus.Recording
    val isWriting = status is EngineStatus.Transcribing
    val isCompactSingleShot = (isListening || isWriting) && !pinnedOpen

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
        isListening -> "Listening"
        isWriting -> "Writing"
        status is EngineStatus.Loading -> "Getting ${ModelCatalog.displayTitle(status.model)} ready…"
        status is EngineStatus.Unavailable -> notice ?: status.reason
        notice != null -> notice
        status is EngineStatus.Ready -> ModelCatalog.displayTitle(status.model)
        else -> "Ready"
    }

    val statusColor = when {
        isListening -> colors.coralText
        status is EngineStatus.Unavailable || !hasMicPermission -> colors.coralText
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
            if (isListening) {
                Box(
                    Modifier
                        .size(7.dp)
                        .background(colors.coral, CircleShape),
                )
                Spacer(Modifier.width(8.dp))
            }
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
                if (isListening) {
                    Spacer(Modifier.width(4.dp))
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        modifier = Modifier
                            .height(36.dp)
                            .clip(CircleShape)
                            .background(colors.ink)
                            .clickable(onClickLabel = "Finish and type", onClick = onFinish)
                            .padding(horizontal = 14.dp),
                    ) {
                        Icon(
                            painter = painterResource(R.drawable.ic_check),
                            contentDescription = null,
                            tint = colors.paper,
                            modifier = Modifier.size(15.dp),
                        )
                        Text(text = "Done", fontSize = 13.sp, fontWeight = FontWeight.Medium, color = colors.paper)
                    }
                }
            } else {
                if (canUndo && status is EngineStatus.Ready) {
                    ImeChipButton(label = "Undo", onClick = onUndo)
                } else if (!lastDictationText.isNullOrBlank() && status is EngineStatus.Ready) {
                    ImeChipButton(label = "Paste last", onClick = onInsertLast)
                }
                if (status is EngineStatus.Unavailable || !hasMicPermission) {
                    ImeChipButton(label = "Set up", emphasized = true, onClick = onOpenApp)
                }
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
                height = 30.dp,
                points = 44,
                breath = 0.14,
                modifier = Modifier.padding(horizontal = 8.dp),
            )
            if (livePreview.isNotEmpty()) {
                Text(
                    text = livePreview,
                    fontFamily = NewsreaderFontFamily,
                    fontSize = 15.5.sp,
                    color = colors.ink,
                    maxLines = 1,
                    overflow = TextOverflow.StartEllipsis,
                    modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
                )
            }
        } else {
            ImeVoiceZone(
                status = status,
                mode = mode,
                level = level,
                livePreview = livePreview,
                hasMicPermission = hasMicPermission,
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
            color = if (emphasized) colors.coralText else colors.ink,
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
            .background(if (active) colors.ink else Color.Transparent)
            .clickable(onClick = onClick),
    ) {
        Icon(
            painter = painterResource(iconRes),
            contentDescription = description,
            tint = if (active) colors.paper else colors.ink,
            modifier = Modifier.size(17.dp),
        )
    }
}

/**
 * The big area of the keyboard is the speak control: tap to start and keep going, hold to
 * talk until release. It turns faintly coral while listening, like the app's own page.
 */
@Composable
private fun ImeVoiceZone(
    status: EngineStatus,
    mode: VoiceMode,
    level: Float,
    livePreview: String,
    hasMicPermission: Boolean,
    onPressDown: () -> Unit,
    onPressUp: (wasLongHold: Boolean) -> Unit,
) {
    val colors = LocalYawpColors.current
    val isListening = status is EngineStatus.Recording
    val label = when {
        !hasMicPermission -> "Allow the microphone in yawp"
        status is EngineStatus.Unavailable -> "Choose a speech model in yawp"
        status is EngineStatus.Loading -> "Getting ready…"
        status is EngineStatus.Transcribing -> "Writing…"
        isListening -> "Tap to finish"
        else -> "Tap to speak · hold to talk"
    }

    var pressed by remember { mutableStateOf(false) }
    val latestOnPressDown by rememberUpdatedState(onPressDown)
    val latestOnPressUp by rememberUpdatedState(onPressUp)

    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
        modifier = Modifier
            .fillMaxWidth()
            .height(136.dp)
            .clip(RoundedCornerShape(16.dp))
            .background(
                when {
                    isListening -> colors.heard
                    pressed -> colors.field
                    else -> colors.key
                },
            )
            .semantics { contentDescription = label }
            .pointerInput(Unit) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    val downTime = System.currentTimeMillis()
                    pressed = true
                    latestOnPressDown()
                    waitForUpOrCancellation()
                    pressed = false
                    latestOnPressUp(System.currentTimeMillis() - downTime >= HOLD_TO_TALK_MS)
                }
            }
            .padding(horizontal = 14.dp),
    ) {
        VoiceLine(
            mode = mode,
            level = level,
            height = 40.dp,
            points = 56,
            breath = 0.14,
        )
        Spacer(Modifier.height(10.dp))
        if (livePreview.isNotEmpty() && isListening) {
            Text(
                text = livePreview,
                fontFamily = NewsreaderFontFamily,
                fontSize = 16.sp,
                color = colors.ink,
                maxLines = 1,
                overflow = TextOverflow.StartEllipsis,
            )
        } else {
            Text(
                text = label,
                fontSize = 13.sp,
                fontWeight = FontWeight.Medium,
                color = if (isListening) colors.heardDim else colors.dim,
            )
        }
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
            fontSize = 14.sp,
            color = colors.dim,
        )
    }
}

private val ImeKeyShape = RoundedCornerShape(10.dp)

@Composable
private fun ImeRepeatableIconKey(
    iconRes: Int,
    description: String,
    onTrigger: () -> Unit,
) {
    val colors = LocalYawpColors.current
    var held by remember { mutableStateOf(false) }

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
            .semantics { contentDescription = description }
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
