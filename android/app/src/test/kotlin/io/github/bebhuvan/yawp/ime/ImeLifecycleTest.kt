package io.github.bebhuvan.yawp.ime

import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import org.junit.Assert.assertEquals
import org.junit.Test

class ImeLifecycleTest {
    /** A registry holds its owner only weakly; without this, a garbage collection can end the test early. */
    private var owner: LifecycleOwner? = null

    private fun newRegistry(): LifecycleRegistry {
        val owner = object : LifecycleOwner {
            lateinit var registry: LifecycleRegistry
            override val lifecycle: Lifecycle get() = registry
        }
        owner.registry = LifecycleRegistry.createUnsafe(owner)
        this.owner = owner
        return owner.registry
    }

    @Test
    fun hidingAVisibleKeyboardStopsIt() {
        val registry = newRegistry()
        registry.handleLifecycleEvent(Lifecycle.Event.ON_CREATE)
        registry.handleLifecycleEvent(Lifecycle.Event.ON_START)
        registry.handleLifecycleEvent(Lifecycle.Event.ON_RESUME)

        registry.pauseAndStopIfActive()

        assertEquals(Lifecycle.State.CREATED, registry.currentState)
    }

    @Test
    fun hidingAfterDestroyDoesNotThrow() {
        // Android calls onFinishInputView from inside onDestroy, after we destroyed the lifecycle.
        val registry = newRegistry()
        registry.handleLifecycleEvent(Lifecycle.Event.ON_CREATE)
        registry.handleLifecycleEvent(Lifecycle.Event.ON_START)
        registry.handleLifecycleEvent(Lifecycle.Event.ON_RESUME)
        registry.handleLifecycleEvent(Lifecycle.Event.ON_DESTROY)

        registry.pauseAndStopIfActive()

        assertEquals(Lifecycle.State.DESTROYED, registry.currentState)
    }

    @Test
    fun hidingAnAlreadyStoppedKeyboardDoesNotRestartIt() {
        val registry = newRegistry()
        registry.handleLifecycleEvent(Lifecycle.Event.ON_CREATE)

        registry.pauseAndStopIfActive()

        assertEquals(Lifecycle.State.CREATED, registry.currentState)
    }
}
