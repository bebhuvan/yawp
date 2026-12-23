package io.github.bebhuvan.yawp.data

import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.IOException
import java.util.concurrent.Executors

/** The same cases as the tests in `linux/src/clean.rs`. */
class EarlyCleanTest {
    private val executor = Executors.newFixedThreadPool(2)
    private val asIs: (String) -> String = { it }

    @After
    fun stop() {
        executor.shutdownNow()
    }

    @Test
    fun earlyPartsAndTheRestComeTogetherInOrder() {
        val early = EarlyClean(executor) { "<$it>" }
        early.hear("One. Two. Thr", asIs)
        early.hear("One. Two. Three. ", asIs)
        assertEquals(
            Cleaned("<One. Two.>\n\n<Three.> <Four.>"),
            early.finish("One. Two.\n\nThree. Four. "),
        )
    }

    @Test
    fun aPartTheSpeakerTookBackIsCleanedAgain() {
        val early = EarlyClean(executor) { "<$it>" }
        early.hear("Wrong. ", asIs)
        assertEquals(Cleaned("<Right.>"), early.finish("Right."))
    }

    @Test
    fun aFailureKeepsEveryWordAndSaysWhy() {
        val early = EarlyClean(executor) { if ("Two" in it) throw IOException("no such model") else "<$it>" }
        early.hear("One. ", asIs)
        assertEquals(Cleaned("<One.> Two. Three.", "no such model"), early.finish("One. Two. Three."))
    }

    @Test
    fun aFailedPartDoesNotSpoilTheOthers() {
        val early = EarlyClean(executor) { if ("One" in it) throw IOException("offline") else "<$it>" }
        early.hear("One. ", asIs)
        assertEquals(Cleaned("One. <Two.>", "offline"), early.finish("One. Two."))
    }

    @Test
    fun waitsLongerForLongerTextButNeverLong() {
        assertEquals(2_500L, EarlyClean.timeoutMs(""))
        assertEquals(3_500L, EarlyClean.timeoutMs("a".repeat(200)))
        assertEquals(6_000L, EarlyClean.timeoutMs("a".repeat(9_000)))
    }
}
