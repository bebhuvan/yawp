package io.github.bebhuvan.yawp.core

import org.junit.Assert.assertEquals
import org.junit.Test

/** The same cases as the tests in `core/src/correction.rs`. */
class CorrectionsTest {
    private fun found(spoken: String, now: String, before: String = "", after: String = ""): List<Pair<String, String>> =
        Corrections.find(Passage(before, spoken, after), now).map { it.heard to it.word }

    @Test
    fun aCorrectedNameIsFound() {
        assertEquals(listOf("EAP" to "Yawp"), found("I opened EAP, and spoke.", "I opened Yawp, and spoke."))
        assertEquals(listOf("EAP" to "Yawp"), found("EAP", "Yawp"))
        assertEquals(listOf("car thick" to "Karthik"), found("ask car thick about it", "ask Karthik about it"))
        assertEquals(listOf("github" to "GitHub"), found("push it to github today", "push it to GitHub today"))
        assertEquals(listOf("git hub" to "Github"), found("push it to git hub today", "push it to Github today"))
        assertEquals(listOf("EAP" to "Yawp"), found("that is EAP's icon", "that is Yawp's icon"))
    }

    @Test
    fun eachOfSeveralIsFoundOnce() {
        assertEquals(
            listOf("EAP" to "Yawp", "Bhuvin" to "Bhuvan"),
            found("EAP by Bhuvin. EAP is free, says Bhuvin.", "Yawp by Bhuvan. Yawp is free, says Bhuvan."),
        )
        // Two words next to each other.
        assertEquals(
            listOf("Bhuvin" to "Bhuvan", "Kamat" to "Kamath"),
            found("met Bhuvin Kamat there", "met Bhuvan Kamath there"),
        )
    }

    @Test
    fun ordinaryEditingIsNotACorrection() {
        for ((spoken, now) in listOf(
            "the affect was small" to "the effect was small",
            "over there house" to "over their house",
            "There it is" to "Their it is",
            "we ran. then we ate" to "we ran. Then we ate",
            "the meeting is on" to "the meetings are on",
            "I like the app" to "I like Bengaluru",
            "I like it" to "I like it a lot, Karthik",
            "I like it a lot" to "I like it",
            "Yawp icon" to "Yawp's icon",
            "room 12 is free" to "room 13 is free",
            "nothing changed" to "nothing changed",
            "some words" to "",
            "" to "Yawp",
        )) {
            assertEquals("$spoken -> $now", emptyList<Pair<String, String>>(), found(spoken, now))
        }
    }

    @Test
    fun aCommonWordIsNeverSwappedEverywhere() {
        assertEquals(emptyList<Pair<String, String>>(), found("give it to them now", "give it to Theo now"))
        assertEquals(emptyList<Pair<String, String>>(), found("open you up now", "open Yup now"))
    }

    @Test
    fun onlyTheSpokenWordsCount() {
        val before = "About EAP.\n\n"
        val spoken = "I like EAP a lot."
        val after = "\n\nEAP again."
        assertEquals(
            emptyList<Pair<String, String>>(),
            found(spoken, "About Yawp.\n\nI like EAP a lot.\n\nYawp again.", before, after),
        )
        // Elsewhere the page may change as it likes.
        assertEquals(
            listOf("EAP" to "Yawp"),
            found(spoken, "All about EAP, for you.\n\nI like Yawp a lot.\n\nEAP again and again.", before, after),
        )
    }

    @Test
    fun aRewrittenPageIsLeftAlone() {
        assertEquals(emptyList<Pair<String, String>>(), found("one two ".repeat(400), "three four ".repeat(400)))
    }

    @Test
    fun likenessFollowsTheUsualMeasure() {
        assertEquals(0.961, Corrections.alike("martha", "marhta"), 0.001)
        assertEquals(0.813, Corrections.alike("dixon", "dicksonx"), 0.001)
        assertEquals(0.722, Corrections.alike("eap", "yawp"), 0.001)
        assertEquals(0.0, Corrections.alike("abc", "xyz"), 0.001)
        assertEquals(1.0, Corrections.alike("same", "same"), 0.001)
    }
}
