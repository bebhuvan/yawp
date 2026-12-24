package io.github.bebhuvan.yawp.ui

import io.github.bebhuvan.yawp.core.Dictation
import io.github.bebhuvan.yawp.data.PageEntry
import io.github.bebhuvan.yawp.ui.screens.HistoryListItem
import io.github.bebhuvan.yawp.ui.screens.groupByDay
import org.junit.Assert.assertEquals
import org.junit.Test

class DayHeadingsTest {
    private val day = 86_400L

    private fun said(id: Long, at: Long) = Dictation(id = id, at = at, seconds = 1f, model = "m", text = "t")

    @Test
    fun aDayThatComesRoundTwiceNeverRepeatsAKey() {
        val rows = groupByDay(listOf(said(3, 20 * day), said(2, 10 * day), said(1, 20 * day)), emptyList(), 9, 20 * day)
        assertEquals(3, rows.count { it is HistoryListItem.DayHeader })
        assertEquals(rows.size, rows.map { it.key }.toSet().size)
    }

    @Test
    fun oneHeadingStandsOverEachDay() {
        val rows = groupByDay(listOf(said(2, 20 * day), said(1, 20 * day)), emptyList(), 9, 20 * day)
        assertEquals(1, rows.count { it is HistoryListItem.DayHeader })
    }

    @Test
    fun aPageStandsOnceAmongTheDictationsWhereItWasLastWritten() {
        val page = PageEntry(id = "p", folder = null, title = "Plan", modifiedEpochSeconds = 20 * day + 5)
        val said = listOf(said(2, 20 * day + 9), said(1, 20 * day))
        fun kinds(limit: Int) = groupByDay(said, listOf(page), limit, 20 * day).map { it.key }.drop(1)
        assertEquals(listOf("id_2", "page_p", "id_1"), kinds(9))
        assertEquals(listOf("id_2", "page_p"), kinds(2))
    }
}
