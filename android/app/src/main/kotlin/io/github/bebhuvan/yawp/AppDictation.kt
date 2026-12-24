package io.github.bebhuvan.yawp

import androidx.lifecycle.ViewModel
import io.github.bebhuvan.yawp.engine.RecordingCallbacks
import io.github.bebhuvan.yawp.engine.YawpEngineCoordinator

/**
 * The note or page paragraph last dictated in the app itself. Leaving finishes that one and never
 * the keyboard's or the floating mic's. Kept as a [ViewModel] so that a recreated screen still
 * knows it, while a new process, whose tokens start again, does not.
 */
class AppDictation : ViewModel() {
    private var token: Long? = null

    fun start(coordinator: YawpEngineCoordinator, forPage: Boolean = false, callbacks: RecordingCallbacks) {
        coordinator.startDictation(isNote = true, forPage = forPage, callbacks = callbacks)?.let { token = it }
    }

    /** Finishes it, keeping the words as a note. Does nothing once it is over. */
    fun finish(coordinator: YawpEngineCoordinator) {
        token?.let { coordinator.stopDictation(it, overrideAsNote = true) }
    }
}
