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
import android.provider.Settings
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.WindowManager
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityWindowInfo
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.input.pointer.changedToUpIgnoreConsumed
import kotlin.math.hypot
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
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
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.platform.ViewCompositionStrategy
import androidx.compose.ui.res.painterResource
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
import io.github.bebhuvan.yawp.ui.components.VoiceLine
import io.github.bebhuvan.yawp.ui.components.VoiceMode
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors
import io.github.bebhuvan.yawp.ui.theme.NewsreaderFontFamily
import io.github.bebhuvan.yawp.ui.theme.YawpTheme
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

/**
 * Opt-in AccessibilityService that renders yawp's compact floating ink capsule directly above
 * Gboard (or any keyboard) using [WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY]
 * (no SYSTEM_ALERT_WINDOW nag notification, never steals keyboard focus) and inserts local
 * dictations directly into the focused non-password editable field.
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
    private val capsuleHolding = mutableStateOf(false)

    private var hasEditableFocus = false
    private var isPasswordFocused = false
    private var isOwnAppForeground = false
    private var imeVisible = false
    private var imeTopPx: Int? = null
    private var userCustomX: Int? = null
    private var userCustomY: Int? = null

    private var clearNoticeRunnable: Runnable? = null
    private var clipboardRestoreRunnable: Runnable? = null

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
        instance = this
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_START)
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_RESUME)
        coordinator.ensureLoaded()
        refreshWindowContext()
        syncOverlayVisibility()

        serviceScope.launch {
            coordinator.state.collectLatest { state ->
                if (!state.settings.floatingCapsule && capsuleHolding.value) {
                    capsuleHolding.value = false
                    coordinator.cancelDictation()
                    stopMicForeground()
                }
                syncOverlayVisibility()
                updateOverlayPosition(expanded = isCapsuleExpanded(state.status))
            }
        }
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {
        if (event == null) return
        val pkg = event.packageName?.toString()
        if (pkg != null && event.eventType == AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED) {
            isOwnAppForeground = pkg == packageName
        }
        refreshWindowContext()
        syncOverlayVisibility()
    }

    override fun onInterrupt() {
        if (capsuleHolding.value) {
            capsuleHolding.value = false
            coordinator.cancelDictation()
            stopMicForeground()
        }
    }

    override fun onDestroy() {
        instance = null
        clearNoticeRunnable?.let { mainHandler.removeCallbacks(it) }
        clipboardRestoreRunnable?.let { mainHandler.removeCallbacks(it) }
        if (capsuleHolding.value) {
            capsuleHolding.value = false
            coordinator.cancelDictation()
        }
        stopMicForeground()
        removeOverlay()
        serviceScope.cancel()
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_PAUSE)
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_STOP)
        lifecycleRegistry.handleLifecycleEvent(Lifecycle.Event.ON_DESTROY)
        super.onDestroy()
    }

    private fun refreshWindowContext() {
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

        val focused = runCatching { findFocus(AccessibilityNodeInfo.FOCUS_INPUT) }.getOrNull()
        if (focused != null) {
            hasEditableFocus = focused.isEditable
            isPasswordFocused = focused.isPassword
        } else if (!foundIme) {
            hasEditableFocus = false
            isPasswordFocused = false
        }
    }

    private fun isCapsuleExpanded(status: EngineStatus): Boolean =
        status is EngineStatus.Recording ||
            status is EngineStatus.Transcribing ||
            capsuleDoneMode.value ||
            capsuleNotice.value != null

    private fun shouldShowOverlay(): Boolean {
        val state = coordinator.state.value
        if (!state.settings.floatingCapsule) return false
        if (isCapsuleExpanded(state.status)) return true
        if (isOwnAppForeground) return false
        if (isPasswordFocused) return false
        return imeVisible || hasEditableFocus
    }

    private fun syncOverlayVisibility() {
        if (shouldShowOverlay()) {
            ensureOverlayAttached()
            updateOverlayPosition(expanded = isCapsuleExpanded(coordinator.state.value.status))
        } else {
            removeOverlay()
        }
    }

    private fun ensureOverlayAttached() {
        if (overlayView != null) return
        val metrics = resources.displayMetrics
        val density = metrics.density
        val defaultX = (metrics.widthPixels - (58f * density)).roundToInt().coerceAtLeast(0)
        val defaultY = computeDefaultY(expanded = false)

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
                val expanded = isCapsuleExpanded(state.status)

                YawpTheme(appearance = state.settings.appearance) {
                    FloatingCapsuleContent(
                        status = state.status,
                        level = state.level,
                        livePreview = state.livePreview,
                        notice = notice,
                        showDoneTick = doneMode,
                        expanded = expanded,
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

    private fun computeDefaultY(expanded: Boolean): Int {
        val metrics = resources.displayMetrics
        val density = metrics.density
        val capsuleHeightPx = ((if (expanded) 92f else 48f) * density).roundToInt()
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

    private fun updateOverlayPosition(expanded: Boolean) {
        val view = overlayView ?: return
        val params = overlayParams ?: return
        val metrics = resources.displayMetrics
        val density = metrics.density

        val targetX = if (expanded) {
            val estWidth = (296f * density).roundToInt()
            ((metrics.widthPixels - estWidth) / 2).coerceAtLeast((12f * density).roundToInt())
        } else {
            userCustomX ?: (metrics.widthPixels - (58f * density)).roundToInt().coerceAtLeast(0)
        }
        val targetY = if (expanded) {
            computeDefaultY(expanded = true)
        } else {
            userCustomY ?: computeDefaultY(expanded = false)
        }

        if (params.x != targetX || params.y != targetY) {
            params.x = targetX
            params.y = targetY
            runCatching { windowManager.updateViewLayout(view, params) }
        }
    }

    private fun dragCapsuleBy(dx: Float, dy: Float) {
        val view = overlayView ?: return
        val params = overlayParams ?: return
        val metrics = resources.displayMetrics
        val density = metrics.density
        val maxX = (metrics.widthPixels - (56f * density).roundToInt()).coerceAtLeast(0)
        val minY = (48f * density).roundToInt()
        val maxY = (metrics.heightPixels - (72f * density).roundToInt()).coerceAtLeast(minY)
        params.x = (params.x + dx.roundToInt()).coerceIn(0, maxX)
        params.y = (params.y + dy.roundToInt()).coerceIn(minY, maxY)
        userCustomX = params.x
        userCustomY = params.y
        runCatching { windowManager.updateViewLayout(view, params) }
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
            is EngineStatus.Ready -> startCapsuleRecording()
            // A tap must always answer: these two used to do nothing, which looked broken.
            is EngineStatus.Recording -> {
                if (!capsuleHolding.value) showTransientNotice("Already listening in yawp", delayMs = 1800L)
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
        if (!capsuleHolding.value) return
        if (wasLongHold) {
            tapStartedThisGesture = false
            coordinator.stopDictation()
        } else if (tapStartedThisGesture) {
            tapStartedThisGesture = false
        } else {
            coordinator.stopDictation()
        }
    }

    private fun finishCapsuleDictation() {
        if (!capsuleHolding.value) return
        tapStartedThisGesture = false
        performHaptic(confirm = false)
        coordinator.stopDictation()
    }

    private fun cancelCapsuleDictation() {
        capsuleHolding.value = false
        tapStartedThisGesture = false
        coordinator.cancelDictation()
        stopMicForeground()
        performHaptic(confirm = false)
        capsuleNotice.value = null
        capsuleDoneMode.value = false
        syncOverlayVisibility()
    }

    private fun startCapsuleRecording() {
        clearNoticeRunnable?.let { mainHandler.removeCallbacks(it) }
        capsuleNotice.value = null
        capsuleDoneMode.value = false
        capsuleHolding.value = true
        tapStartedThisGesture = true
        performHaptic(confirm = false)
        startMicForeground()
        updateOverlayPosition(expanded = true)

        coordinator.startDictation(
            isNote = false,
            callbacks = object : RecordingCallbacks {
                override fun onLivePreview(previewText: String) = Unit

                override fun onFinished(outcome: DictationOutcome) {
                    capsuleHolding.value = false
                    tapStartedThisGesture = false
                    stopMicForeground()
                    if (outcome.typingText.isEmpty()) {
                        showTransientNotice("Didn't catch that", delayMs = 1600L)
                        return
                    }
                    when (insertTextIntoFocusedField(outcome.typingText)) {
                        InjectionResult.INSERTED -> {
                            capsuleDoneMode.value = true
                            performHaptic(confirm = true)
                            showTransientNotice("Typed", delayMs = 1100L)
                        }

                        InjectionResult.COPIED_ONLY -> {
                            performHaptic(confirm = false)
                            showTransientNotice("Copied — tap paste", delayMs = 2200L)
                        }

                        InjectionResult.PASSWORD_BLOCKED -> {
                            showTransientNotice("Password field — kept in history", delayMs = 2200L)
                        }
                    }
                }

                override fun onCancelled() {
                    capsuleHolding.value = false
                    tapStartedThisGesture = false
                    stopMicForeground()
                    capsuleNotice.value = null
                    capsuleDoneMode.value = false
                    syncOverlayVisibility()
                }

                override fun onFailed(reason: String) {
                    capsuleHolding.value = false
                    tapStartedThisGesture = false
                    stopMicForeground()
                    showTransientNotice(reason, delayMs = 2400L)
                }
            },
        )
    }

    private fun showTransientNotice(message: String, delayMs: Long) {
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

    private fun insertTextIntoFocusedField(text: String): InjectionResult {
        val node = runCatching { findFocus(AccessibilityNodeInfo.FOCUS_INPUT) }.getOrNull()
        if (node == null || !node.isEditable) {
            copyToClipboard(text, sensitive = false)
            return InjectionResult.COPIED_ONLY
        }
        if (node.isPassword) {
            return InjectionResult.PASSWORD_BLOCKED
        }

        // Attempt 1: direct ACTION_SET_TEXT with cursor-aware splicing (does not touch clipboard).
        runCatching { node.refresh() }
        val existing = node.text?.toString().orEmpty()
        val isHint = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) node.isShowingHintText else false
        val splice = TextInjectionHelper.splice(
            existing = existing,
            isHintText = isHint,
            selectionStart = node.textSelectionStart,
            selectionEnd = node.textSelectionEnd,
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
            runCatching { node.refresh() }
            val updated = node.text?.toString().orEmpty()
            val trimmedTarget = text.trim()
            if (trimmedTarget.isEmpty() || updated.contains(trimmedTarget)) {
                return InjectionResult.INSERTED
            }
        }

        // Attempt 2: Clipboard + ACTION_PASTE with EXTRA_IS_SENSITIVE and delayed restore.
        val cm = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
        val previousClip = runCatching { cm?.primaryClip }.getOrNull()
        copyToClipboard(text, sensitive = true)
        val pasted = runCatching { node.performAction(AccessibilityNodeInfo.ACTION_PASTE) }.getOrDefault(false)
        if (pasted) {
            if (previousClip != null && cm != null) {
                clipboardRestoreRunnable?.let { mainHandler.removeCallbacks(it) }
                val restore = Runnable {
                    clipboardRestoreRunnable = null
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
            .setSmallIcon(R.drawable.ic_mic)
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

        @Volatile
        private var instance: YawpAccessibilityService? = null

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

        fun isRunning(): Boolean = instance != null
    }
}

@Composable
private fun FloatingCapsuleContent(
    status: EngineStatus,
    level: Float,
    livePreview: String,
    notice: String?,
    showDoneTick: Boolean,
    expanded: Boolean,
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

    if (!expanded) {
        // Resting compact floating pill tucked above Gboard (D27/D28/D32 ink capsule).
        // Tap = hands-free listening, Hold (>= 320ms still) = push-to-talk, Drag = reposition.
        Box(
            contentAlignment = Alignment.Center,
            modifier = Modifier
                .size(46.dp)
                .clip(RoundedCornerShape(23.dp))
                .background(colors.capsuleBg)
                .border(1.dp, colors.capsuleDim.copy(alpha = 0.28f), RoundedCornerShape(23.dp))
                .pointerInput(Unit) {
                    val slop = viewConfiguration.touchSlop
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false)
                        val downTime = System.currentTimeMillis()
                        var totalDx = 0f
                        var totalDy = 0f
                        var dragging = false
                        var holdStarted = false

                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id } ?: break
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
                            } else if (!holdStarted && System.currentTimeMillis() - downTime >= 320L) {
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
                },
        ) {
            Icon(
                painter = painterResource(R.drawable.ic_mic),
                contentDescription = "Dictate with yawp",
                tint = colors.capsuleVoice,
                modifier = Modifier.size(20.dp),
            )
        }
        return
    }

    val isListening = status is EngineStatus.Recording
    val isWriting = status is EngineStatus.Transcribing
    val voiceMode = when {
        isListening -> VoiceMode.LISTENING
        isWriting -> VoiceMode.WRITING
        showDoneTick -> VoiceMode.DONE
        else -> VoiceMode.RESTING
    }
    val label = when {
        isListening -> "Listening"
        isWriting -> "Writing"
        notice != null -> notice
        else -> "Ready"
    }

    Column(
        modifier = Modifier
            .widthIn(min = 250.dp, max = 312.dp)
            .clip(RoundedCornerShape(16.dp))
            .background(colors.capsuleBg)
            .border(1.dp, colors.capsuleDim.copy(alpha = 0.24f), RoundedCornerShape(16.dp))
            .padding(horizontal = 14.dp, vertical = 10.dp),
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                text = label,
                fontSize = 13.sp,
                fontWeight = FontWeight.SemiBold,
                color = if (isListening) colors.capsuleVoice else colors.capsuleFg,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            if (isListening || isWriting) {
                Box(
                    contentAlignment = Alignment.Center,
                    modifier = Modifier
                        .size(30.dp)
                        .clip(RoundedCornerShape(8.dp))
                        .background(colors.capsuleFg.copy(alpha = 0.1f))
                        .clickable(onClick = onCancel),
                ) {
                    Icon(
                        painter = painterResource(R.drawable.ic_close),
                        contentDescription = "Cancel",
                        tint = colors.capsuleFg,
                        modifier = Modifier.size(15.dp),
                    )
                }
            }
            if (isListening) {
                Box(
                    contentAlignment = Alignment.Center,
                    modifier = Modifier
                        .height(30.dp)
                        .clip(RoundedCornerShape(8.dp))
                        .background(colors.capsuleVoice)
                        .clickable(onClick = onFinish)
                        .padding(horizontal = 10.dp),
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        Icon(
                            painter = painterResource(R.drawable.ic_check),
                            contentDescription = "Done",
                            tint = colors.capsuleBg,
                            modifier = Modifier.size(15.dp),
                        )
                        Text(
                            text = "Done",
                            fontSize = 12.5.sp,
                            fontWeight = FontWeight.SemiBold,
                            color = colors.capsuleBg,
                        )
                    }
                }
            }
        }

        Spacer(Modifier.height(6.dp))

        VoiceLine(
            mode = voiceMode,
            level = level,
            height = 24.dp,
            points = 36,
            breath = 0.14,
            customColor = if (isListening || showDoneTick) colors.capsuleVoice else colors.capsuleFg,
        )

        if (livePreview.isNotEmpty() && (isListening || isWriting)) {
            Spacer(Modifier.height(4.dp))
            Text(
                text = livePreview,
                fontFamily = NewsreaderFontFamily,
                fontSize = 14.5.sp,
                color = colors.capsuleFg,
                maxLines = 2,
                overflow = TextOverflow.StartEllipsis,
            )
        }
    }
}
