package io.github.bebhuvan.yawp

import android.app.Application
import io.github.bebhuvan.yawp.engine.YawpEngineCoordinator

class YawpApplication : Application() {
    val coordinator: YawpEngineCoordinator by lazy {
        YawpEngineCoordinator(this)
    }

    override fun onCreate() {
        super.onCreate()
        // Trigger single-process model preload early so IME & desk start ready.
        coordinator
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        coordinator.onTrimMemory(level)
    }
}
