package io.github.bebhuvan.yawp.overlay

import android.Manifest
import android.accessibilityservice.AccessibilityService
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.graphics.PixelFormat
import android.graphics.Rect
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.PersistableBundle
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.WindowManager
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityWindowInfo
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.input.pointer.changedToUpIgnoreConsumed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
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
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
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
import io.github.bebhuvan.yawp.engine.DictationOutcome
import io.github.bebhuvan.yawp.engine.EngineStatus
import io.github.bebhuvan.yawp.engine.RecordingCallbacks
import io.github.bebhuvan.yawp.engine.YawpEngineCoordinator
import io.github.bebhuvan.yawp.engine.concernsSurface
import io.github.bebhuvan.yawp.ui.components.VoiceLine
import io.github.bebhuvan.yawp.ui.components.VoiceMode
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors
import io.github.bebhuvan.yawp.ui.theme.YawpTheme
import kotlin.math.hypot
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

/**
 * Opt-in AccessibilityService that renders yawp's compact floating ink capsule directly above
 * Gboard (or any keyboard) using [WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY]
 * (no SYSTEM_ALERT_WINDOW nag notification, never steals keyboard focus) and inserts local
 * dictations directly into the focused non-password editable field. Android does not tell it which
 * fields ask not to be remembered, so unlike the keyboard it cannot recognise private browsing.
 */
class YawpAccessibilityService :
    AccessibilityService(),
    LifecycleOwner,
    SavedStateRegistryOwner {

    private val lifecycleRegistry = LifecycleRegistry(this)
    private val savedStateController = SavedStateRegistryController.create(this)
    private val serviceScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val mainHandler = Handler(Looper.getMainLooper())

    override val lifecycle: Lifecycle get() = lifecycleRegistry
    override val savedStateRegistry: SavedStateRegistry get() = savedStateController.savedStateRegistry

    private lateinit var coordinator: YawpEngineCoordinator
    private lateinit var windowManager: WindowManager

    private var overlayView: ComposeView? = null
    private var overlayParams: WindowManager.LayoutParams? = null
    private var isForegroundActive = false

    private val capsuleNotice = mutableStateOf<String?>(null)
    private val capsuleDoneMode = mutableStateOf(false)
    /** The dictation the capsule started; one from elsewhere in yawp is not its to stop. */
    private val ownDictation = mutableStateOf<Long?>(null)

    /** Turned on in yawp, which is where the disclosure is agreed to. Android's own switch alone is not enough (D88). */
    private var mayLook = false
    private var hasEditableFocus = false
    private var isPasswordFocused = false
    private var isOwnAppForeground = false
    private var imeVisible = false
    private var imeTopPx: Int? = null
    private var userCustomX: Int? = null
    private var userCustomY: Int? = null

    private var clearNoticeRunnable: Runnable? = null
    private var clipboardRestoreRunnable: Runnable? = null
    private var pendingPreviousClip: ClipData? = null

    @Volatile
    private var tapStartedThisGesture = false

    override fun onCreate() {
        super.onCreate()
        savedStateController.performRestore(null)
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_CREATE)
        coordinator = (application as YawpApplication).coordinator
        windowManager = getSystemService(Context.WINDOW_SERVICE) as WindowManager
    }

    override fun onServiceConnected() {
        super.onServiceConnected()
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_START)
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_RESUME)
        coordinator.ensureLoaded()

        serviceScope.launch {
            coordinator.state.collectLatest { state ->
                if (mayLook != state.settings.floatingCapsule) {
                    mayLook = state.settings.floatingCapsule
                    if (mayLook) {
                        refreshWindowContext()
                    } else {
                        forgetWindowContext()
                        stopOwnDictation()
                    }
                }
                syncOverlayVisibility()
            }
        }
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {
        if (event == null || !mayLook) return
        val pkg = event.packageName?.toString()
        if (pkg != null && event.eventType == AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED) {
            isOwnAppForeground = pkg == packageName
        }
        refreshWindowContext()
        syncOverlayVisibility()
    }

    override fun onInterrupt() {
        stopOwnDictation()
    }

    /** Finishes rather than discards: Android interrupts at any moment, and the words were said. */
    private fun stopOwnDictation() {
        ownDictation.value?.let { coordinator.stopDictation(it) }
    }

    override fun onDestroy() {
        clearNoticeRunnable?.let { mainHandler.removeCallbacks(it) }
        clipboardRestoreRunnable?.let { mainHandler.removeCallbacks(it) }
        clipboardRestoreRunnable = null
        pendingPreviousClip = null
        stopOwnDictation()
        stopMicForeground()
        removeOverlay()
        serviceScope.cancel()
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_PAUSE)
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_STOP)
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_DESTROY)
        super.onDestroy()
    }

    private fun forgetWindowContext() {
        hasEditableFocus = false
        isPasswordFocused = false
        isOwnAppForeground = false
        imeVisible = false
        imeTopPx = null
    }

    private data class WindowContext(
        val focused: AccessibilityNodeInfo?,
        val lookedInside: Boolean,
    )

    private fun refreshWindowContext(): WindowContext {
        var foundIme = false
        var foundImeTop: Int? = null
        var activeAppPkg: String? = null

        val currentWindows = runCatching { windows }.getOrNull().orEmpty()
        val rect = Rect()
        for (win in currentWindows) {
            when (win.type) {
                AccessibilityWindowInfo.TYPE_INPUT_METHOD -> {
                    win.getBoundsInScreen(rect)
                    if (rect.height() > 0) {
                        foundIme = true
                        foundImeTop = rect.top
                    }
                }

                AccessibilityWindowInfo.TYPE_APPLICATION -> {
                    if (win.isActive) {
                        activeAppPkg = runCatching { win.root?.packageName?.toString() }.getOrNull()
                    }
                }
            }
        }
        imeVisible = foundIme
        imeTopPx = foundImeTop
        if (activeAppPkg != null) {
            isOwnAppForeground = activeAppPkg == packageName
        }

        val focused = focusedNode(lookInside = foundIme)
        if (focused != null) {
            hasEditableFocus = focused.isEditable
            isPasswordFocused = focused.isPassword
        } else if (!foundIme) {
            hasEditableFocus = false
            isPasswordFocused = false
        }
        return WindowContext(focused = focused, lookedInside = foundIme)
    }

    private fun face(status: EngineStatus): CapsuleFace =
        capsuleFace(
            ownsDictation = ownDictation.value != null,
            status = status,
            showingNotice = capsuleDoneMode.value || capsuleNotice.value != null,
        )

    private fun shouldShowOverlay(): Boolean {
        val state = coordinator.state.value
        if (!state.settings.floatingCapsule) return false
        if (face(state.status) != CapsuleFace.BUBBLE) return true
        if (isOwnAppForeground) return false
        if (isPasswordFocused) return false
        return imeVisible || hasEditableFocus
    }

    private fun syncOverlayVisibility() {
        if (shouldShowOverlay()) {
            ensureOverlayAttached()
            updateOverlayPosition(face(coordinator.state.value.status))
        } else {
            removeOverlay()
        }
    }

    private fun ensureOverlayAttached() {
        if (overlayView != null) return
        val metrics = resources.displayMetrics
        val density = metrics.density
        val defaultX = (metrics.widthPixels - (58f * density)).roundToInt().coerceAtLeast(0)
        val defaultY = computeDefaultY()

        val params = WindowManager.LayoutParams(
            WindowManager.LayoutParams.WRAP_CONTENT,
            WindowManager.LayoutParams.WRAP_CONTENT,
            WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or
                WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
            PixelFormat.TRANSLUCENT,
        ).apply {
            gravity = Gravity.TOP or Gravity.START
            x = userCustomX ?: defaultX
            y = userCustomY ?: defaultY
        }

        val view = ComposeView(this).apply {
            setViewTreeLifecycleOwner(this@YawpAccessibilityService)
            setViewTreeSavedStateRegistryOwner(this@YawpAccessibilityService)
            setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnDetachedFromWindow)
            setContent {
                val state by coordinator.state.collectAsState()
                val notice by capsuleNotice
                val doneMode by capsuleDoneMode

                YawpTheme(appearance = state.settings.appearance) {
                    FloatingCapsuleContent(
                        face = face(state.status),
                        level = { coordinator.level.value },
                        notice = notice,
                        showDoneTick = doneMode,
                        onPressDown = { handleCapsulePressDown() },
                        onPressUp = { isHold -> handleCapsulePressUp(isHold) },
                        onFinish = { finishCapsuleDictation() },
                        onCancel = { cancelCapsuleDictation() },
                        onDragBy = { dx, dy -> dragCapsuleBy(dx, dy) },
                    )
                }
            }
        }

        runCatching {
            windowManager.addView(view, params)
            overlayView = view
            overlayParams = params
        }
    }

    private fun removeOverlay() {
        val view = overlayView ?: return
        overlayView = null
        overlayParams = null
        runCatching { windowManager.removeView(view) }
    }

    private fun computeDefaultY(): Int {
        val metrics = resources.displayMetrics
        val density = metrics.density
        val capsuleHeightPx = (BUBBLE_DP * density).roundToInt()
        val marginPx = (12f * density).roundToInt()
        val imeTop = imeTopPx
        val rawY = if (imeTop != null && imeTop > capsuleHeightPx + marginPx * 2) {
            imeTop - capsuleHeightPx - marginPx
        } else {
            (metrics.heightPixels * 0.62f).roundToInt()
        }
        val minY = (64f * density).roundToInt()
        val maxY = (metrics.heightPixels - capsuleHeightPx - (48f * density).roundToInt()).coerceAtLeast(minY)
        return rawY.coerceIn(minY, maxY)
    }

    private fun updateOverlayPosition(face: CapsuleFace) {
        val view = overlayView ?: return
        val params = overlayParams ?: return
        val metrics = resources.displayMetrics
        val density = metrics.density
        val placement = capsulePlacement(
            bubbleX = bubbleX(),
            bubbleWidth = (BUBBLE_DP * density).roundToInt(),
            screenWidth = metrics.widthPixels,
            expanded = face != CapsuleFace.BUBBLE,
        )
        // The pill is as tall as the bubble, so it stays on the bubble's row.
        val targetY = userCustomY ?: computeDefaultY()
        val targetGravity = Gravity.TOP or (if (placement.anchorEnd) Gravity.END else Gravity.START)

        if (params.x != placement.x || params.y != targetY || params.gravity != targetGravity) {
            params.x = placement.x
            params.y = targetY
            params.gravity = targetGravity
            runCatching { windowManager.updateViewLayout(view, params) }
        }
    }

    private fun bubbleX(): Int {
        val metrics = resources.displayMetrics
        return userCustomX ?: (metrics.widthPixels - (58f * metrics.density)).roundToInt().coerceAtLeast(0)
    }

    private fun dragCapsuleBy(dx: Float, dy: Float) {
        val params = overlayParams ?: return
        val metrics = resources.displayMetrics
        val density = metrics.density
        val maxX = (metrics.widthPixels - (BUBBLE_DP * density).roundToInt()).coerceAtLeast(0)
        val minY = (48f * density).roundToInt()
        val maxY = (metrics.heightPixels - (72f * density).roundToInt()).coerceAtLeast(minY)
        // From the bubble's place, not the window's: an open pill may be measured from the right.
        userCustomX = (bubbleX() + dx.roundToInt()).coerceIn(0, maxX)
        userCustomY = (params.y + dy.roundToInt()).coerceIn(minY, maxY)
        updateOverlayPosition(face(coordinator.state.value.status))
    }

    private fun performHaptic(confirm: Boolean = false) {
        val view = overlayView ?: return
        val flag = if (confirm && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            HapticFeedbackConstants.CONFIRM
        } else {
            HapticFeedbackConstants.KEYBOARD_TAP
        }
        runCatching { view.performHapticFeedback(flag) }
    }

    private fun handleCapsulePressDown() {
        val windowContext = refreshWindowContext()
        if (isPasswordFocused) {
            showTransientNotice("Not in password fields", delayMs = 1800L)
            return
        }
        val hasMic = ContextCompat.checkSelfPermission(
            this,
            Manifest.permission.RECORD_AUDIO,
        ) == PackageManager.PERMISSION_GRANTED
        if (!hasMic) {
            showTransientNotice("Allow microphone in yawp", delayMs = 2400L)
            openCompanionApp()
            return
        }
        when (val status = coordinator.state.value.status) {
            is EngineStatus.Ready -> startCapsuleRecording(windowContext)
            // A tap must always answer: these two used to do nothing, which looked broken.
            is EngineStatus.Starting, is EngineStatus.Recording -> {
                if (ownDictation.value == null) showTransientNotice(LISTENING_ELSEWHERE, delayMs = 1800L)
            }
            is EngineStatus.Unavailable -> {
                if (coordinator.state.value.installedModels.isEmpty()) {
                    showTransientNotice("Download a model in yawp", delayMs = 2400L)
                    openCompanionApp(MainActivity.ROUTE_MODELS)
                } else {
                    showTransientNotice(status.reason, delayMs = 2400L)
                    coordinator.ensureLoaded()
                }
            }

            is EngineStatus.Loading -> {
                showTransientNotice("Loading ${ModelCatalog.displayTitle(status.model)}…", delayMs = 1800L)
            }

            EngineStatus.Transcribing -> showTransientNotice("Still writing the last one…", delayMs = 1600L)
        }
    }

    private fun handleCapsulePressUp(wasLongHold: Boolean) {
        val token = ownDictation.value ?: return
        // A short tap that started it leaves it listening hands-free.
        if (wasLongHold || !tapStartedThisGesture) coordinator.stopDictation(token)
        tapStartedThisGesture = false
    }

    private fun finishCapsuleDictation() {
        val token = ownDictation.value ?: return
        tapStartedThisGesture = false
        performHaptic(confirm = false)
        coordinator.stopDictation(token)
    }

    private fun cancelCapsuleDictation() {
        val token = ownDictation.value ?: return
        ownDictation.value = null
        tapStartedThisGesture = false
        coordinator.cancelDictation(token)
        stopMicForeground()
        performHaptic(confirm = false)
        capsuleNotice.value = null
        capsuleDoneMode.value = false
        syncOverlayVisibility()
    }

    private fun startCapsuleRecording(windowContext: WindowContext) {
        clearNoticeRunnable?.let { mainHandler.removeCallbacks(it) }
        capsuleNotice.value = null
        capsuleDoneMode.value = false
        // The field that has the cursor now is the only one these words may be typed into.
        val focused = if (!windowContext.lookedInside && windowContext.focused != null && !windowContext.focused.isEditable) {
            runCatching { lookInsideNode(windowContext.focused) }.getOrNull()
        } else {
            windowContext.focused
        }
        if (focused != null && focused.isPassword) {
            hasEditableFocus = focused.isEditable
            isPasswordFocused = true
            showTransientNotice("Not in password fields", delayMs = 1800L)
            return
        }
        val targetField = focused?.takeIf { it.isEditable }?.let(::identityOf)
        // An app can hide a password field from yawp altogether, so what cannot be seen is treated as one.
        val private = targetField == null
        startMicForeground()

        val token = coordinator.startDictation(
            isNote = false,
            private = private,
            callbacks = object : RecordingCallbacks {
                override fun onLivePreview(token: Long, previewText: String) = Unit

                override fun onFinished(token: Long, outcome: DictationOutcome) {
                    if (!concernsSurface(ownDictation.value, token)) return
                    ownDictation.value = null
                    tapStartedThisGesture = false
                    stopMicForeground()
                    if (!mayLook || lifecycleRegistry.currentState == Lifecycle.State.DESTROYED) {
                        // Nothing left to type or show with, or no longer allowed to look for the field; the
                        // clipboard is the last resort.
                        if (!outcome.keptInHistory && outcome.typingText.isNotEmpty()) {
                            copyToClipboard(outcome.typingText, sensitive = true)
                        }
                        return
                    }
                    if (outcome.typingText.isEmpty()) {
                        showTransientNotice("Nothing came through", delayMs = 1600L)
                        return
                    }
                    when (insertTextIntoFocusedField(outcome.typingText, targetField)) {
                        InjectionResult.INSERTED -> {
                            performHaptic(confirm = true)
                            capsuleNotice.value = null
                            capsuleDoneMode.value = false
                            syncOverlayVisibility()
                        }

                        InjectionResult.COPIED_ONLY -> {
                            performHaptic(confirm = false)
                            showTransientNotice("Copied — tap paste", delayMs = 2200L)
                        }

                        InjectionResult.PASSWORD_BLOCKED -> {
                            val fate = if (outcome.keptInHistory) "kept in history" else "not typed"
                            showTransientNotice("Password field — $fate", delayMs = 2200L)
                        }
                    }
                }

                override fun onCancelled(token: Long) {
                    if (!concernsSurface(ownDictation.value, token)) return
                    ownDictation.value = null
                    tapStartedThisGesture = false
                    stopMicForeground()
                    capsuleNotice.value = null
                    capsuleDoneMode.value = false
                    syncOverlayVisibility()
                }

                override fun onFailed(token: Long, reason: String) {
                    if (!concernsSurface(ownDictation.value, token)) return
                    ownDictation.value = null
                    tapStartedThisGesture = false
                    stopMicForeground()
                    showTransientNotice(reason, delayMs = 2400L)
                }
            },
        )
        if (token == null) {
            stopMicForeground()
            showTransientNotice(LISTENING_ELSEWHERE, delayMs = 1800L)
            return
        }
        ownDictation.value = token
        tapStartedThisGesture = true
        performHaptic(confirm = false)
        updateOverlayPosition(CapsuleFace.OPENING)
    }

    private fun showTransientNotice(message: String, delayMs: Long) {
        if (lifecycleRegistry.currentState == Lifecycle.State.DESTROYED) return
        clearNoticeRunnable?.let { mainHandler.removeCallbacks(it) }
        capsuleNotice.value = message
        syncOverlayVisibility()
        val runnable = Runnable {
            clearNoticeRunnable = null
            capsuleNotice.value = null
            capsuleDoneMode.value = false
            syncOverlayVisibility()
        }
        clearNoticeRunnable = runnable
        mainHandler.postDelayed(runnable, delayMs)
    }

    private enum class InjectionResult {
        INSERTED,
        COPIED_ONLY,
        PASSWORD_BLOCKED,
    }

    /**
     * What has the cursor. Apps made with Compose, such as X, may name the page around the field until somebody has
     * looked through that page, so with [lookInside] this does. That costs time, and without a keyboard it is no use.
     */
    private fun focusedNode(lookInside: Boolean = true): AccessibilityNodeInfo? = runCatching {
        val named = findFocus(AccessibilityNodeInfo.FOCUS_INPUT)
        if (named == null || named.isEditable || !lookInside) return@runCatching named
        lookInsideNode(named)
    }.getOrNull()

    private fun lookInsideNode(named: AccessibilityNodeInfo): AccessibilityNodeInfo {
        val stopAt = SystemClock.uptimeMillis() + LONGEST_SEARCH_MS
        return firstInside(
            root = named,
            children = { node -> (0 until node.childCount).asSequence().mapNotNull(node::getChild) },
            mayGoOn = { SystemClock.uptimeMillis() < stopAt },
            wanted = { it.isEditable && it.isFocused },
        ) ?: named
    }

    private fun identityOf(node: AccessibilityNodeInfo) = FieldIdentity(
        packageName = node.packageName?.toString(),
        windowId = node.windowId,
        // Android hashes a node by the id of its view, the only part of that id it lets us see.
        viewId = node.hashCode(),
    )

    private fun insertTextIntoFocusedField(text: String, targetField: FieldIdentity?): InjectionResult {
        val node = focusedNode()
        if (node != null && node.isPassword) {
            return InjectionResult.PASSWORD_BLOCKED
        }
        // The cursor may have moved to another chat or app since the words were said.
        if (node == null || !node.isEditable || !sameField(targetField, identityOf(node))) {
            copyToClipboard(text, sensitive = targetField == null)
            return InjectionResult.COPIED_ONLY
        }

        // Attempt 1: direct ACTION_SET_TEXT with cursor-aware splicing (does not touch clipboard).
        runCatching { node.refresh() }
        val actionIds = runCatching { node.actionList.map { it.id } }.getOrDefault(emptyList())
        if (shouldTrySetText(actionIds, AccessibilityNodeInfo.ACTION_SET_TEXT)) {
            val existing = node.text?.toString().orEmpty()
            val field = ReportedText(
                packageName = node.packageName?.toString(),
                text = existing,
                showingHint = node.isShowingHintText,
                selectionStart = node.textSelectionStart,
                selectionEnd = node.textSelectionEnd,
                movementGranularities = node.movementGranularities,
                // With no list at all, nothing is known, so it counts as able to.
                canSetSelection = actionIds.isEmpty() || AccessibilityNodeInfo.ACTION_SET_SELECTION in actionIds,
            )
            val splice = TextInjectionHelper.splice(
                existing = existing,
                isHintText = isHint(field),
                selectionStart = field.selectionStart,
                selectionEnd = field.selectionEnd,
                insert = text,
            )
            val setArgs = Bundle().apply {
                putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, splice.text)
            }
            val setOk = runCatching {
                node.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, setArgs)
            }.getOrDefault(false)

            if (setOk) {
                val selArgs = Bundle().apply {
                    putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, splice.cursor)
                    putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, splice.cursor)
                }
                runCatching { node.performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, selArgs) }
                // Trust setOk == true: WebViews and Compose fields often apply ACTION_SET_TEXT
                // asynchronously, so a synchronous node.refresh() read-back sees stale text and
                // falling through to ACTION_PASTE duplicates the entire dictation.
                return InjectionResult.INSERTED
            }
        }

        // Attempt 2: Clipboard + ACTION_PASTE with EXTRA_IS_SENSITIVE and delayed restore.
        // Cancel any in-flight restore first so rapid back-to-back pastes preserve the
        // user's original clipboard and a COPIED_ONLY fallback is never overwritten.
        val cm = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
        val previousClip = if (clipboardRestoreRunnable != null) {
            clipboardRestoreRunnable?.let { mainHandler.removeCallbacks(it) }
            clipboardRestoreRunnable = null
            pendingPreviousClip
        } else {
            runCatching { cm?.primaryClip }.getOrNull()
        }
        pendingPreviousClip = null
        copyToClipboard(text, sensitive = true)
        val pasted = runCatching { node.performAction(AccessibilityNodeInfo.ACTION_PASTE) }.getOrDefault(false)
        if (pasted) {
            if (previousClip != null && cm != null) {
                pendingPreviousClip = previousClip
                val restore = Runnable {
                    clipboardRestoreRunnable = null
                    pendingPreviousClip = null
                    runCatching { cm.setPrimaryClip(previousClip) }
                }
                clipboardRestoreRunnable = restore
                mainHandler.postDelayed(restore, CLIPBOARD_RESTORE_DELAY_MS)
            }
            return InjectionResult.INSERTED
        }

        // Attempt 3: Leave plain clip on clipboard so user can tap Gboard's paste chip.
        copyToClipboard(text, sensitive = false)
        return InjectionResult.COPIED_ONLY
    }

    private fun copyToClipboard(text: String, sensitive: Boolean) {
        val cm = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager ?: return
        val clip = ClipData.newPlainText("yawp dictation", text)
        if (sensitive && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            clip.description.extras = PersistableBundle().apply {
                putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true)
            }
        }
        runCatching { cm.setPrimaryClip(clip) }
    }

    private fun startMicForeground() {
        if (isForegroundActive) return
        ensureNotificationChannel()
        val notification = buildRecordingNotification()
        runCatching {
            val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
            } else {
                0
            }
            ServiceCompat.startForeground(this, RECORDING_NOTIFICATION_ID, notification, type)
            isForegroundActive = true
        }.onFailure { err ->
            Log.w("yawp", "could not start floating mic foreground service: ${err.message}")
        }
    }

    private fun stopMicForeground() {
        if (!isForegroundActive) return
        isForegroundActive = false
        runCatching {
            ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        }
    }

    private fun ensureNotificationChannel() {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager ?: return
        if (nm.getNotificationChannel(NOTIFICATION_CHANNEL_ID) != null) return
        val channel = NotificationChannel(
            NOTIFICATION_CHANNEL_ID,
            "Voice dictation",
            NotificationManager.IMPORTANCE_LOW,
        ).apply {
            description = "Shown only while yawp is actively listening from the floating mic."
            setShowBadge(false)
        }
        nm.createNotificationChannel(channel)
    }

    private fun buildRecordingNotification(): Notification =
        NotificationCompat.Builder(this, NOTIFICATION_CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_yawp_mark)
            .setContentTitle("yawp is listening")
            .setContentText("Transcribing locally on this device")
            .setOngoing(true)
            .setSilent(true)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .build()

    private fun openCompanionApp(route: String? = null) {
        val intent = Intent(this, MainActivity::class.java).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            if (route != null) {
                putExtra(MainActivity.EXTRA_ROUTE, route)
            }
        }
        runCatching { startActivity(intent) }
    }

    companion object {
        private const val NOTIFICATION_CHANNEL_ID = "yawp_recording"
        private const val RECORDING_NOTIFICATION_ID = 4102
        private const val CLIPBOARD_RESTORE_DELAY_MS = 350L

        /** How long to look for a field: this is where the phone draws, and speech is about to start. */
        private const val LONGEST_SEARCH_MS = 300L
        private const val LISTENING_ELSEWHERE = "Already listening in yawp"

        fun isEnabledInSystem(context: Context): Boolean {
            val enabled = Settings.Secure.getString(
                context.contentResolver,
                Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES,
            ).orEmpty()
            val expected = ComponentName(context, YawpAccessibilityService::class.java).flattenToString()
            val expectedShort = ComponentName(context, YawpAccessibilityService::class.java).flattenToShortString()
            return enabled.split(':').any { entry ->
                entry.equals(expected, ignoreCase = true) || entry.equals(expectedShort, ignoreCase = true)
            }
        }

    }
}

/** The waiting bubble and the pill share one height, so the pill grows in place. */
private const val BUBBLE_DP = 44f

@Composable
private fun FloatingCapsuleContent(
    face: CapsuleFace,
    level: () -> Float,
    notice: String?,
    showDoneTick: Boolean,
    onPressDown: () -> Unit,
    onPressUp: (wasLongHold: Boolean) -> Unit,
    onFinish: () -> Unit,
    onCancel: () -> Unit,
    onDragBy: (dx: Float, dy: Float) -> Unit,
) {
    val colors = LocalYawpColors.current
    val latestOnPressDown by rememberUpdatedState(onPressDown)
    val latestOnPressUp by rememberUpdatedState(onPressUp)
    val latestOnDragBy by rememberUpdatedState(onDragBy)
    val latestFace by rememberUpdatedState(face)
    val latestOnFinish by rememberUpdatedState(onFinish)

    val isListening = face == CapsuleFace.LISTENING
    val canDiscard = isListening || face == CapsuleFace.OPENING
    val voiceMode = when (face) {
        CapsuleFace.LISTENING -> VoiceMode.LISTENING
        CapsuleFace.WRITING -> VoiceMode.WRITING
        CapsuleFace.NOTICE -> VoiceMode.DONE
        CapsuleFace.OPENING, CapsuleFace.BUBBLE -> VoiceMode.RESTING
    }
    // One node carries the touches for both shapes. If the bubble and the pill each had their own,
    // opening the pill mid-press would drop the release, and a hold would go on listening.
    // Tap = hands-free listening, Hold (>= 220ms still) = push-to-talk, Drag = reposition.
    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .pointerInput(Unit) {
                val slop = viewConfiguration.touchSlop
                val holdThresholdMs = 220L
                awaitEachGesture {
                    // A press the × has taken is not for the pill.
                    val down = awaitFirstDown()
                    if (latestFace.isOwnDictation) {
                        if (waitForUpOrCancellation() != null) latestOnFinish()
                        return@awaitEachGesture
                    }
                    val downTime = System.currentTimeMillis()
                    var totalDx = 0f
                    var totalDy = 0f
                    var dragging = false
                    var holdStarted = false

                    while (true) {
                        val event = if (!dragging && !holdStarted) {
                            val remaining = (holdThresholdMs - (System.currentTimeMillis() - downTime))
                                .coerceAtLeast(1L)
                            withTimeoutOrNull(remaining) { awaitPointerEvent() }
                        } else {
                            awaitPointerEvent()
                        }
                        if (event == null) {
                            holdStarted = true
                            latestOnPressDown()
                            continue
                        }
                        val change = event.changes.firstOrNull { it.id == down.id }
                        if (change == null) {
                            if (holdStarted) latestOnPressUp(true)
                            break
                        }
                        val delta = change.positionChange()
                        totalDx += delta.x
                        totalDy += delta.y

                        if (!dragging && !holdStarted && hypot(totalDx, totalDy) > slop) {
                            dragging = true
                        }
                        if (dragging) {
                            if (delta.x != 0f || delta.y != 0f) {
                                change.consume()
                                latestOnDragBy(delta.x, delta.y)
                            }
                        } else if (!holdStarted && System.currentTimeMillis() - downTime >= holdThresholdMs) {
                            holdStarted = true
                            latestOnPressDown()
                        }

                        if (change.changedToUpIgnoreConsumed() || !change.pressed) {
                            when {
                                dragging -> Unit
                                holdStarted -> latestOnPressUp(true)
                                else -> {
                                    latestOnPressDown()
                                    latestOnPressUp(false)
                                }
                            }
                            break
                        }
                    }
                }
            }
            .semantics {
                role = Role.Button
                if (face == CapsuleFace.BUBBLE) contentDescription = "Dictate with yawp"
                onClick(label = if (face.isOwnDictation) "Finish" else "Dictate") {
                    if (latestFace.isOwnDictation) {
                        latestOnFinish()
                    } else {
                        latestOnPressDown()
                        latestOnPressUp(false)
                    }
                    true
                }
            }
            .clip(CircleShape)
            .background(colors.pill)
            .border(1.dp, colors.pillEdge, CircleShape),
    ) {
        if (face == CapsuleFace.BUBBLE) {
            // Waiting: the mark on a small ink circle at the edge (DECISIONS.md D40, D55).
            Box(contentAlignment = Alignment.Center, modifier = Modifier.size(BUBBLE_DP.dp)) {
                Image(
                    painter = painterResource(R.drawable.ic_yawp_mark),
                    contentDescription = null,
                    colorFilter = ColorFilter.tint(colors.sun),
                    modifier = Modifier.size(32.dp),
                )
            }
        } else {
            // One small ink pill, mostly squiggle (DECISIONS.md D40, D55): × discards, a tap on the pill
            // finishes, and a notice takes the squiggle's place when there is something to say.
            Row(
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier
                    .height(BUBBLE_DP.dp)
                    .widthIn(max = 300.dp)
                    .padding(start = if (canDiscard) 4.dp else 18.dp, end = 18.dp),
            ) {
                if (canDiscard) {
                    Box(
                        contentAlignment = Alignment.Center,
                        modifier = Modifier
                            .size(36.dp)
                            .clip(CircleShape)
                            .clickable(onClick = onCancel),
                    ) {
                        Icon(
                            painter = painterResource(R.drawable.ic_close),
                            contentDescription = "Discard",
                            tint = colors.pillDim,
                            modifier = Modifier.size(15.dp),
                        )
                    }
                    Spacer(Modifier.width(4.dp))
                }
                if (face.isOwnDictation || showDoneTick || notice == null) {
                    VoiceLine(
                        mode = voiceMode,
                        level = level,
                        color = colors.sun,
                        height = 34.dp,
                        modifier = Modifier.width(118.dp),
                    )
                } else {
                    Text(
                        text = notice,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.Medium,
                        color = colors.pillInk,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }
    }
}
