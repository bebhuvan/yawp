package io.github.bebhuvan.yawp.ui

import io.github.bebhuvan.yawp.ui.theme.Formatters
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Test
import java.time.ZoneOffset

class ClockTest {
    private val afternoon = 15 * 3600L + 5 * 60L
    private val justAfterMidnight = 7 * 60L

    @After
    fun restore() {
        Formatters.twentyFourHour = true
    }

    @Test
    fun timesFollowThePhonesClock() {
        Formatters.twentyFourHour = true
        assertEquals("15:05", Formatters.clock(afternoon, ZoneOffset.UTC))
        assertEquals("00:07", Formatters.clock(justAfterMidnight, ZoneOffset.UTC))
        Formatters.twentyFourHour = false
        // Java's versions differ in the space and case of "PM".
        val shown = Formatters.clock(afternoon, ZoneOffset.UTC)
        assertEquals("3:05pm", shown.lowercase().filterNot { it.isWhitespace() || it == '.' })
        assertEquals("12:07", Formatters.clock(justAfterMidnight, ZoneOffset.UTC).take(5))
        assertEquals("1 January, $shown", Formatters.unfinishedTime(afternoon, ZoneOffset.UTC))
    }

    @Test
    fun exportsKeepOneForm() {
        Formatters.twentyFourHour = false
        assertEquals("1970-01-01 15:05", Formatters.fullTime(afternoon, ZoneOffset.UTC))
    }
}
