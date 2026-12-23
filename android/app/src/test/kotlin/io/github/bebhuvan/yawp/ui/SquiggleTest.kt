package io.github.bebhuvan.yawp.ui

import io.github.bebhuvan.yawp.ui.components.Knot
import io.github.bebhuvan.yawp.ui.components.Page
import io.github.bebhuvan.yawp.ui.components.Points
import io.github.bebhuvan.yawp.ui.components.Squiggle
import io.github.bebhuvan.yawp.ui.components.Voice
import io.github.bebhuvan.yawp.ui.components.VoiceMode
import io.github.bebhuvan.yawp.ui.components.centre
import io.github.bebhuvan.yawp.ui.components.edges
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.hypot

/** The same rules as the tests in linux/src/ui/squiggle.rs. */
class SquiggleTest {
    private val page = Page(width = 400.0, height = 100.0, nib = 5.0, bleeds = false)
    private val noKnot = Knot(middle = 200.0, amount = 0.0)
    private val frame = 1.0 / 60.0

    private fun heard(seconds: Double, loudness: Double) = Voice().apply {
        repeat((seconds * 60).toInt()) { listen(frame, loudness) }
    }

    private fun drawn(voice: Voice, heard: Double = 1.0, knot: Knot = noKnot, page: Page = this.page) =
        Points().also { centre(page, voice, heard, knot, it) }

    private fun height(points: Points): Double {
        val ys = (0 until points.count).map(points::y)
        return ys.max() - ys.min()
    }

    /** A line that turns back on itself has written a loop. */
    private fun loops(points: Points) = (1 until points.count - 1).count {
        points.x(it) >= points.x(it - 1) && points.x(it + 1) < points.x(it)
    }

    @Test
    fun louderSpeechMakesBiggerLoops() {
        val quiet = drawn(heard(20.0, 0.2))
        val loud = drawn(heard(20.0, 0.9))
        assertTrue(loops(quiet) >= 4 && loops(loud) >= 4)
        assertTrue(height(loud) > height(quiet) * 1.3)
    }

    @Test
    fun silenceAndRoomNoiseLeaveARippleWithoutLoops() {
        for (loudness in listOf(0.0, 0.05)) {
            val points = drawn(heard(20.0, loudness))
            assertEquals(0, loops(points))
            assertTrue(height(points) > 0.5 && height(points) < 8.0)
        }
    }

    @Test
    fun stoppingLaysTheLineFlat() {
        assertEquals(0.0, height(drawn(heard(20.0, 0.9), heard = 0.0)), 1e-6)
    }

    @Test
    fun theKnotIsOneLoop() {
        assertEquals(1, loops(drawn(Voice(), heard = 0.0, knot = Knot(200.0, 1.0))))
    }

    @Test
    fun evenShoutingStaysOnThePage() {
        val above = Points()
        val below = Points()
        // The second is the listening page: narrow, tall and off the edge.
        for (page in listOf(page, page.copy(width = 215.0, bleeds = true))) {
            val voice = heard(3.0, 1.0)
            repeat(600) {
                voice.listen(frame, 1.0)
                edges(drawn(voice, page = page), page.nib, above, below)
                for (points in listOf(above, below)) {
                    for (i in 0 until points.count) {
                        assertTrue("x ${points.x(i)}", points.x(i) < page.width)
                        assertTrue("y ${points.y(i)}", points.y(i) > 0.0 && points.y(i) < page.height)
                    }
                }
            }
        }
    }

    @Test
    fun writingSlidesLeftWithoutJumping() {
        val voice = heard(12.0, 0.6)
        var before = drawn(voice)
        repeat(240) { n ->
            voice.listen(frame, if (n % 40 < 20) 0.9 else 0.0)
            val after = drawn(voice)
            for (i in 0 until minOf(before.count, after.count)) {
                assertTrue(hypot(before.x(i) - after.x(i), before.y(i) - after.y(i)) < 14.0)
            }
            before = after
        }
    }

    @Test
    fun anHourOfListeningForgetsTheStartAndStillDraws() {
        val voice = heard(3600.0, 0.6)
        assertTrue(loops(drawn(voice)) >= 4)
    }

    @Test
    fun aLongSilenceIsNoticedAndSpeechEndsIt() {
        val line = Squiggle().apply { setMode(VoiceMode.LISTENING) }
        repeat(60 * 3) { line.advance(frame, 0.0, animated = true) }
        assertFalse(line.quiet)
        repeat(60 * 2) { line.advance(frame, 0.0, animated = true) }
        assertTrue(line.quiet)
        repeat(30) { line.advance(frame, 0.8, animated = true) }
        assertFalse(line.quiet)
    }

    @Test
    fun aLineAtRestStopsBeingRedrawnAndWritingKeepsMoving() {
        val line = Squiggle()
        line.setMode(VoiceMode.LISTENING)
        repeat(60) { line.advance(frame, 0.8, animated = true) }
        assertFalse(line.still)
        line.setMode(VoiceMode.WRITING)
        repeat(300) { line.advance(frame, 0.0, animated = true) }
        assertFalse(line.still)
        line.setMode(VoiceMode.RESTING)
        repeat(300) { line.advance(frame, 0.0, animated = true) }
        assertTrue(line.still)
    }

    @Test
    fun withAnimationsOffNothingGlides() {
        val line = Squiggle()
        line.setMode(VoiceMode.LISTENING)
        line.advance(frame, 0.9, animated = false)
        assertEquals(0.0, line.heard, 0.0)
        line.setMode(VoiceMode.WRITING)
        line.advance(frame, 0.0, animated = false)
        assertTrue(line.still)
    }
}
