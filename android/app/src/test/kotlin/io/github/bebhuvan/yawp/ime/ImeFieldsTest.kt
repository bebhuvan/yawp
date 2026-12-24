package io.github.bebhuvan.yawp.ime

import android.text.InputType
import android.view.inputmethod.EditorInfo
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ImeFieldsTest {
    private val plain = InputType.TYPE_CLASS_TEXT
    private val password = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
    private val pin = InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_VARIATION_PASSWORD

    @Test
    fun passwordsAndPrivateBrowsingAreKeptNowhere() {
        assertTrue(isPrivateField(password, 0))
        assertTrue(isPrivateField(pin, 0))
        assertTrue(isPrivateField(plain, EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING or EditorInfo.IME_ACTION_GO))
        assertFalse(isPrivateField(plain, EditorInfo.IME_ACTION_SEND))
    }

    @Test
    fun undoOnlyRemovesTheTextItTyped() {
        assertTrue(canUndoCommit("Hello there. ", "Hello there. "))
        assertFalse(canUndoCommit("Hello there. ", "lo there. Yes"))
        assertFalse(canUndoCommit("Hello there. ", ""))
        assertFalse(canUndoCommit("Hello there. ", null))
        assertFalse(canUndoCommit("", ""))
    }

    @Test
    fun longLivePreviewsStopRewritingComposingSpan() {
        assertTrue(shouldUpdateComposingPreview("short message"))
        assertTrue(shouldUpdateComposingPreview("a".repeat(MAX_COMPOSING_PREVIEW_CHARS)))
        assertFalse(shouldUpdateComposingPreview("a".repeat(MAX_COMPOSING_PREVIEW_CHARS + 1)))
    }
}
