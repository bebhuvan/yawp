package io.github.bebhuvan.yawp.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The same cases as the tests in `core/src/engine.rs`. */
class HotwordsTest {
    private val tokens = "<unk> 0\n\u2581Bh 1\nuvan 2\nB 3\nh 4\nu 5\nv 6\na 7\nn 8\n: 9\n"

    @Test
    fun keepsOnlyWhatTheModelCanSpell() {
        val terms = listOf(" Bhuvan ", "Bhuvan", "\u092d\u0941\u0935\u0928", "a/b", ":a", "Bhuvan  Ban", "")
        assertEquals("Bhuvan/Bhuvan Ban", Hotwords.from(terms, tokens))
        assertEquals("", Hotwords.from(listOf("\u092d\u0941\u0935\u0928"), tokens))
        assertEquals("", Hotwords.from(emptyList(), tokens))
    }

    @Test
    fun scoresPiecesByRank() {
        assertEquals("<unk>\t-0\n\u2581Bh\t-1\n", Hotwords.pieces("<unk> 0\n\u2581Bh 1\n"))
    }

    @Test
    fun updatesInPlaceOnlyWhenDecodingModeStaysTheSame() {
        // Non-transducer models have empty loadedTokens and never reload for vocabulary changes.
        assertEquals("", Hotwords.updateInPlace("", listOf("Bhuvan"), ""))

        // Greedy transducer: stays empty for unspellable words, returns null to reload into beam mode.
        assertEquals("", Hotwords.updateInPlace("", listOf("\u092d\u0941\u0935\u0928"), tokens))
        assertNull(Hotwords.updateInPlace("", listOf("Bhuvan"), tokens))

        // Beam transducer: updates non-empty vocabulary in place, returns null to reload back to greedy.
        assertEquals(
            "Bhuvan/Bhuvan Ban",
            Hotwords.updateInPlace("Bhuvan", listOf("Bhuvan", "Bhuvan Ban"), tokens),
        )
        assertNull(Hotwords.updateInPlace("Bhuvan", emptyList(), tokens))
    }
}
