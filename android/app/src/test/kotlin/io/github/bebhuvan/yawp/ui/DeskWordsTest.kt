package io.github.bebhuvan.yawp.ui

import io.github.bebhuvan.yawp.core.Dictation
import io.github.bebhuvan.yawp.engine.EngineStatus
import io.github.bebhuvan.yawp.engine.YawpUiState
import io.github.bebhuvan.yawp.ui.screens.DeskNotice
import io.github.bebhuvan.yawp.ui.screens.deskCaption
import io.github.bebhuvan.yawp.ui.screens.deskNotice
import io.github.bebhuvan.yawp.ui.screens.noticeBody
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DeskWordsTest {
    private val said = listOf(Dictation(id = 1, at = 1, seconds = 1f, model = "parakeet-110m", text = "Hello"))
    private val ready = YawpUiState(status = EngineStatus.Ready("parakeet-110m"), history = said)

    private fun notice(state: YawpUiState, mic: Boolean = true, keyboard: Boolean = false, access: Boolean = false) =
        deskNotice(state, hasMicPermission = mic, isImeEnabled = keyboard, isAccessibilityEnabled = access)

    @Test
    fun aNoteStaysANoteWhileItIsWritten() {
        // The page used to vanish on stopping, because the state forgot it was a note.
        assertTrue(ready.writingDown(isNote = true).recordingIsNote)
        assertFalse(ready.writingDown(isNote = false).recordingIsNote)
    }

    @Test
    fun theKeyboardIsOfferedOnceSomethingHasBeenSaid() {
        assertEquals(DeskNotice.NO_KEYBOARD, notice(ready))
        assertNull(notice(ready.copy(history = emptyList())))
        assertNull(notice(ready, keyboard = true))
        assertNull(notice(ready.copy(settings = ready.settings.copy(floatingCapsule = true)), access = true))
    }

    @Test
    fun theFloatingButtonSaysWhatItStillNeeds() {
        val agreed = ready.copy(settings = ready.settings.copy(floatingCapsule = true))
        assertEquals(DeskNotice.BUTTON_NEEDS_ACCESS, notice(agreed, keyboard = true))
        assertNull(notice(agreed, keyboard = true, access = true))

        val fromBefore = ready.copy(settings = ready.settings.copy(floatingBeforeAgreement = true))
        assertEquals(DeskNotice.BUTTON_ASKS_AGAIN, notice(fromBefore, keyboard = true, access = true))
        val answeredNo = fromBefore.copy(settings = fromBefore.settings.copy(floatingBeforeAgreement = false))
        assertNull(notice(answeredNo, keyboard = true, access = true))
    }

    @Test
    fun theNoticeStaysPutWhileANoteRecordsAndIsWritten() {
        // Had it gone away meanwhile, the list would come back scrolled past it.
        val recording = ready.copy(status = EngineStatus.Recording, recordingIsNote = true)
        assertEquals(DeskNotice.NO_KEYBOARD, notice(recording))
        assertEquals(DeskNotice.NO_KEYBOARD, notice(recording.writingDown(isNote = true)))
        assertEquals(DeskNotice.LISTENING_ELSEWHERE, notice(recording.copy(recordingIsNote = false)))
    }

    @Test
    fun aMissingModelOrMicrophoneComesFirst() {
        val stuck = ready.copy(status = EngineStatus.Unavailable("no model"))
        assertEquals(DeskNotice.NO_MODEL, notice(stuck, mic = false))
        assertEquals(DeskNotice.MODEL_TROUBLE, notice(stuck.copy(installedModels = setOf("parakeet-110m"))))
        assertEquals(DeskNotice.NO_MICROPHONE, notice(ready, mic = false))
    }

    @Test
    fun aModelThatDidNotOpenSaysWhy() {
        val why = "Connect to the internet and open yawp again"
        assertEquals(why, noticeBody(DeskNotice.MODEL_TROUBLE, EngineStatus.Unavailable(why)))
        assertEquals(DeskNotice.NO_MODEL.body, noticeBody(DeskNotice.NO_MODEL, EngineStatus.Unavailable("no model")))
    }

    @Test
    fun theCaptionSaysWhatTheButtonDoes() {
        assertEquals("Tap, or hold to talk", deskCaption(ready.status, firstRun = true))
        assertEquals("Go on, say something", deskCaption(ready.status, firstRun = false))
        assertEquals("Waking up", deskCaption(EngineStatus.Loading("parakeet-110m"), firstRun = false))
    }
}
