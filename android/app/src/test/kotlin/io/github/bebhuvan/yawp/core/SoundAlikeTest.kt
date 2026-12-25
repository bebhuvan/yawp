package io.github.bebhuvan.yawp.core

import org.junit.Assert.assertEquals
import org.junit.Test

/** The same cases as the tests in `core/src/sound.rs`. */
class SoundAlikeTest {
    private val names = SoundAlike(
        listOf("Yawp", "Zerodha", "Bhuvan", "Karthik", "OpenCode", "kubectl", "Bengaluru", "UPI", "Anna"),
    )

    @Test
    fun aNameThatSoundsTheSameIsSpelledAsListed() {
        for ((text, wanted) in listOf(
            "I work at Zeroda now." to "I work at Zerodha now.",
            "Ask Buvan's team, or Karthick." to "Ask Bhuvan's team, or Karthik.",
            "Open Yap, then speak." to "Open Yawp, then speak.",
            "Try open code or Open-Code today." to "Try OpenCode or OpenCode today.",
            "Run kube ctl on it." to "Run kubectl on it.",
            "I met Venkat Karthick there." to "I met Venkat Karthik there.",
        )) {
            assertEquals(wanted, names.apply(text))
        }
    }

    @Test
    fun ordinaryWordsAreLeftAlone() {
        for (text in listOf(
            "Yawn. I gave a yawn, a big Yawn, and a yap.",
            "Yap is how a sentence can start. Karthick too. Yep, said the Young One.",
            "He will open the code, and the open door coded it. The open core is open.",
            "Is there Any other? Only Will knows.",
            "We met on Monday in Bangalore with Kathy and Bevan.",
            "See zeroda.com, @Zeroda and my_Zeroda, or C:\\Zeroda.",
            "Don't. It's Parakeet's, isn't it?",
            "UPI, Yawp and Zerodha are right already.\n\nNaïve café, नमस्ते।",
            "",
        )) {
            assertEquals(text, names.apply(text))
        }
    }

    @Test
    fun twoNamesThatFitEquallyLeaveTheWordAlone() {
        assertEquals("I met Stacy.", SoundAlike(listOf("Stacey", "Stacie")).apply("I met Stacy."))
        assertEquals("I met Stacey.", SoundAlike(listOf("Stacey")).apply("I met Stacy."))
    }

    @Test
    fun withoutAVocabularyNothingChanges() {
        assertEquals("I met Stacy.", SoundAlike(emptyList()).apply("I met Stacy."))
    }

    @Test
    fun exactReplacementsGoFirst() {
        val tidied = TextProcessor.tidyText(
            raw = "I opened EAP at Zeroda",
            rules = listOf(WordReplacement("EAP", "Yawp")),
            spokenCommands = true,
            dropFillers = false,
            names = names,
        )
        assertEquals("I opened Yawp at Zerodha", tidied)
    }
}
