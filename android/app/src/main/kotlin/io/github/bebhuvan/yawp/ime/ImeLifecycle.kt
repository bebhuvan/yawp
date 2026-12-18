package io.github.bebhuvan.yawp.ime

import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleRegistry

/**
 * Steps the keyboard's lifecycle down when its view is hidden.
 *
 * Android's InputMethodService.onDestroy calls onFinishInputView after our onDestroy has already
 * moved the lifecycle to DESTROYED. Pausing a destroyed lifecycle throws, and that exception killed
 * the whole yawp process (floating mic included) every time the user switched to another keyboard.
 */
internal fun LifecycleRegistry.pauseAndStopIfActive() {
    if (currentState.isAtLeast(Lifecycle.State.RESUMED)) {
        handleLifecycleEvent(Lifecycle.Event.ON_PAUSE)
    }
    if (currentState.isAtLeast(Lifecycle.State.STARTED)) {
        handleLifecycleEvent(Lifecycle.Event.ON_STOP)
    }
}
