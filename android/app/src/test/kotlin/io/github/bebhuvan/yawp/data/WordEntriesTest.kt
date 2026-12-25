package io.github.bebhuvan.yawp.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

/** The same cases as the word tests in `linux/src/settings.rs`. */
class WordEntriesTest {
    @get:Rule
    val temp = TemporaryFolder()

    /** A settings file from before a word held its mishearings, in the format still used. */
    private fun taught(): Settings {
        val file = File(temp.root, "older.json")
        file.writeText(
            """{"vocabulary": ["Bhuvan", "Yawp"], "replacements": [
                {"from": "EAP", "to": "Yawp"}, {"from": "my address", "to": "12 Main Street"},
                {"from": "yap", "to": "Yawp"}, {"from": "basically", "to": ""}]}""",
        )
        val loaded = SettingsStore(file).load()
        assertNull(loaded.warning)
        return loaded.settings
    }

    @Test
    fun olderWordsAndReplacementsAreJoinedWhenTheyBelongTogether() {
        val settings = taught()
        assertEquals(listOf("EAP", "yap"), settings.heardAs("Yawp"))
        assertEquals(emptyList<String>(), settings.heardAs("Bhuvan"))
        assertEquals(listOf("my address", "basically"), settings.looseReplacements().map { it.from })
        assertTrue(settings.writes("Yawp", "eap"))
    }

    @Test
    fun rememberingAWordAddsItOnceWithWhatIsHeard() {
        var settings = taught().remember("Karthik", listOf("car thick", "Karthik"))
        assertEquals(listOf("Bhuvan", "Yawp", "Karthik"), settings.vocabulary)
        assertEquals(listOf("car thick"), settings.heardAs("Karthik"))
        // Known in another case: it keeps its spelling, and gains the mishearing.
        settings = settings.remember("yawp", listOf("yop", "eap"))
        assertEquals(listOf("Bhuvan", "Yawp", "Karthik"), settings.vocabulary)
        assertEquals(listOf("yap", "yop", "eap"), settings.heardAs("Yawp"))
        // What is heard belongs to one word only.
        settings = settings.remember("Bhuvan", listOf("yop"))
        assertEquals(listOf("yap", "eap"), settings.heardAs("Yawp"))
        assertNull(settings.validate())
    }

    @Test
    fun forgettingAWordForgetsWhatItIsHeardAs() {
        val settings = taught().forget("Yawp")
        assertEquals(listOf("Bhuvan"), settings.vocabulary)
        assertEquals(listOf("my address", "basically"), settings.replacements.map { it.from })
        assertEquals(listOf("basically"), settings.withoutReplacement("my address").replacements.map { it.from })
    }
}
