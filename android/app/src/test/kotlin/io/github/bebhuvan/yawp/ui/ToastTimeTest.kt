package io.github.bebhuvan.yawp.ui

import io.github.bebhuvan.yawp.ui.components.toastMillis
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ToastTimeTest {
    @Test
    fun aMessageStaysLongEnoughToReadAndToUndo() {
        assertEquals(3_000L, toastMillis("Copied", hasAction = false))
        assertTrue(toastMillis("Dictation deleted", hasAction = true) >= 7_000L)
        val long = "Couldn't add to the page, so it is on Home: the folder was removed while yawp was writing"
        assertTrue(toastMillis(long, hasAction = false) > 5_000L)
    }
}
