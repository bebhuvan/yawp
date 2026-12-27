package io.github.bebhuvan.yawp.overlay

import io.github.bebhuvan.yawp.data.SettingsStore
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import kotlin.io.path.createTempDirectory

class TextInjectionHelperTest {

    @Test
    fun spliceIntoEmptyAndHintFieldReplacesHint() {
        val fromEmpty = TextInjectionHelper.splice(
            existing = "",
            isHintText = false,
            selectionStart = 0,
            selectionEnd = 0,
            insert = "Hello world ",
        )
        assertEquals("Hello world ", fromEmpty.text)
        assertEquals(12, fromEmpty.cursor)

        val fromHint = TextInjectionHelper.splice(
            existing = "Type a message",
            isHintText = true,
            selectionStart = 0,
            selectionEnd = 0,
            insert = "On my way ",
        )
        assertEquals("On my way ", fromHint.text)
        assertEquals(10, fromHint.cursor)
    }

    @Test
    fun theFieldWithTheCursorIsFoundInsideThePageAroundIt() {
        // As X's reply screen is built: the page is named, and the field is somewhere inside it.
        val inside = mapOf("page" to listOf("post", "reply"), "reply" to listOf("other field", "field"))
        var fetched = 0
        fun find(wanted: String, limit: Int = 10): String? {
            fetched = 0
            return firstInside(
                root = "page",
                children = { part -> inside[part].orEmpty().asSequence().onEach { fetched++ } },
                mayGoOn = { fetched < limit },
                wanted = { it == wanted },
            )
        }

        assertEquals("field", find("field"))
        assertEquals(null, find("nothing like it"))
        // The field is the fourth part fetched, and nothing is fetched past the limit.
        assertEquals("field", find("field", limit = 4))
        assertEquals(null, find("field", limit = 3))
        assertEquals(3, fetched)
        assertEquals(null, find("field", limit = 1))
        assertEquals(1, fetched)
    }

    @Test
    fun aHintTheAppDoesNotMarkIsNotText() {
        // As WhatsApp's empty message box describes itself on Android 16.
        val empty = ReportedText(
            packageName = "com.whatsapp",
            text = "Message",
            showingHint = false,
            selectionStart = -1,
            selectionEnd = -1,
            movementGranularities = 0,
            canSetSelection = false,
        )
        assertTrue(isHint(empty))
        assertTrue(isHint(empty.copy(showingHint = true, selectionStart = 0, selectionEnd = 0)))

        // Another app's field may say all this and hold real words.
        assertFalse(isHint(empty.copy(packageName = "org.example.notes")))
        assertFalse(isHint(empty.copy(packageName = null)))

        // Any sign that a cursor can be in the text means somebody wrote it.
        assertFalse(isHint(empty.copy(selectionStart = 7, selectionEnd = 7)))
        assertFalse(isHint(empty.copy(selectionStart = 0, selectionEnd = 0)))
        assertFalse(isHint(empty.copy(movementGranularities = 1)))
        assertFalse(isHint(empty.copy(canSetSelection = true)))
        assertFalse(isHint(empty.copy(text = "Two\nlines")))
        assertFalse(isHint(empty.copy(text = "A sentence too long to be the hint of an empty message box")))
    }

    @Test
    fun spliceInsertsAtCursorAndAddsLeadingSpaceWhenNeeded() {
        val mid = TextInjectionHelper.splice(
            existing = "Meet at noon",
            isHintText = false,
            selectionStart = 4,
            selectionEnd = 4,
            insert = "me ",
        )
        assertEquals("Meet me  at noon", mid.text)
        assertEquals(8, mid.cursor)

        val afterSpace = TextInjectionHelper.splice(
            existing = "Meet ",
            isHintText = false,
            selectionStart = 5,
            selectionEnd = 5,
            insert = "at five ",
        )
        assertEquals("Meet at five ", afterSpace.text)
        assertEquals(13, afterSpace.cursor)
    }

    @Test
    fun spliceReplacesSelectedRangeAndHandlesReversedSelection() {
        val replaced = TextInjectionHelper.splice(
            existing = "Hello bad world",
            isHintText = false,
            selectionStart = 9,
            selectionEnd = 6,
            insert = "good",
        )
        assertEquals("Hello good world", replaced.text)
        assertEquals(10, replaced.cursor)
    }

    @Test
    fun spliceAppendsWhenSelectionUnknown() {
        val appended = TextInjectionHelper.splice(
            existing = "First sentence.",
            isHintText = false,
            selectionStart = -1,
            selectionEnd = -1,
            insert = "Second sentence. ",
        )
        assertEquals("First sentence. Second sentence. ", appended.text)
        assertEquals(appended.text.length, appended.cursor)
    }

    @Test
    fun settingsStorePersistsNewVoiceUxDefaultsAndOverrides() {
        val dir = createTempDirectory("yawp-settings-ux").toFile()
        try {
            val store = SettingsStore(File(dir, "settings.json"))
            val defaults = store.load().settings
            assertTrue(defaults.autoStartListening)
            assertTrue(defaults.autoReturnKeyboard)
            assertFalse(defaults.floatingCapsule)

            val updated = defaults.copy(
                autoStartListening = false,
                autoReturnKeyboard = false,
                floatingCapsule = true,
            )
            store.save(updated)
            val reloaded = store.load().settings
            assertFalse(reloaded.autoStartListening)
            assertFalse(reloaded.autoReturnKeyboard)
            assertTrue(reloaded.floatingCapsule)
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun aFloatingButtonFromBeforeTheDisclosureHasToBeAgreedToAgain() {
        val dir = createTempDirectory("yawp-settings-agreed").toFile()
        try {
            val file = File(dir, "settings.json")
            file.writeText("""{"floating_capsule": true, "sounds": false}""")
            val settings = SettingsStore(file).load().settings
            assertFalse(settings.floatingCapsule)
            assertTrue(settings.floatingBeforeAgreement)
            assertFalse(settings.sounds)
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun textIsNeverTypedIntoAnotherFieldThanTheOneItWasSaidFor() {
        val chat = FieldIdentity("chat.app", windowId = 4, viewId = 11)
        assertTrue(sameField(chat, chat.copy()))
        assertFalse(sameField(chat, chat.copy(viewId = 12)))
        assertFalse(sameField(chat, FieldIdentity("mail.app", windowId = 5, viewId = 11)))
        assertFalse(sameField(null, chat))
    }

    @Test
    fun onlyTriesSetTextWhenNodeAdvertisesItOrListsNoActions() {
        val setText = 0x200000
        val paste = 0x8000
        assertTrue(shouldTrySetText(emptyList(), setText))
        assertTrue(shouldTrySetText(listOf(paste, setText), setText))
        assertFalse(shouldTrySetText(listOf(paste), setText))
    }
}
